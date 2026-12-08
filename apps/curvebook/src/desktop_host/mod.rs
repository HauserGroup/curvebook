#![forbid(unsafe_code)]

//! Desktop host event loop, multi-window runtime, HiDPI Retina backing store coordination,
//! OS chrome/menu dispatch, IME text composition, trackpad gesture inertia, file drop routing,
//! clipboard pasteboard integration, isolated crash-recovery journals, and JSONL playback.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use curvebook_doc::{SheetId, SheetSection};
use curvebook_engine::{CommandOutcome, Session};
use curvebook_format::{
    CrashRecoveryJournal, DirectoryJournalBackend, JournalBackend, JournalRecoveryWarning, RecoveryReport, find_concurrent_document_leases,
    is_unpacked_project_dir, scan_recovery_root,
};
use curvebook_ui_egui::control_io::host_routing::{
    HostPrefFingerprint, capture_pref_fingerprint, is_read_only_control_method, resolve_renderable_sheet_id,
};

/// Snapshot of user-persisted desktop preferences used to detect mutations across UI and control commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopPrefFingerprint {
    pub host: HostPrefFingerprint,
    pub compact_toolbar: bool,
}

/// Capture the current desktop preference fingerprint for `app`.
#[must_use]
pub fn capture_desktop_pref_fingerprint(app: &UiApp) -> DesktopPrefFingerprint {
    DesktopPrefFingerprint { host: capture_pref_fingerprint(app), compact_toolbar: app.compact_toolbar }
}
use curvebook_ui_egui::egui_shell::{PendingUiIntents, UiIntent, UiIntentBatchResult};
use curvebook_ui_egui::interaction::{InlineEditorTarget, ViewportMetrics};
use curvebook_ui_egui::menus::{CuratedMenuNode, curated_menu_bar};
use curvebook_ui_egui::theme::UiThemeMode;
use curvebook_ui_egui::{
    ClipboardBundle, ControlAuth, ControlPostRequestContext, FIGURE_CLIPBOARD_DPI, OsAdapterStatus, SystemPlatformClipboardAdapter, UiApp,
    dispatch_ui_command, is_http_request_line, normalize_beta_gui_locale, serve_control_stream_with_quit_and_hook, tr,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod file_ops;
mod recovery;
mod routing;

pub(crate) use file_ops::plan_all_tables_export_paths;
pub use file_ops::{
    DEFAULT_TEMPLATE_FILE_NAME, NATIVE_IMAGE_FILE_EXTENSIONS, NATIVE_OPEN_FILE_EXTENSIONS, NATIVE_TEMPLATE_FILE_EXTENSIONS, StartupImportWarnings,
    execute_native_import_at_path, execute_native_import_at_path_with_params, menu_action_triggers_native_file_dialog,
    native_import_replaces_project_file_path, open_document_from_files, open_document_from_files_with_warnings,
};
#[cfg(test)]
use file_ops::{ExportBatchStep, MAX_EXPORT_TABLE_FILENAME_BYTES, export_name_collision_key, is_windows_reserved_device_name};
use file_ops::{
    IMPORT_BLOCKED_BY_DIALOG_MESSAGE, ImportModePrompt, InterchangeExportKind, LoadedPathPayload, NativeExportTargetKind,
    OPEN_BLOCKED_BY_DIALOG_MESSAGE, classify_and_load_path, drop_import_mode_command_for_path, export_path_is_occupied, file_dialog_req,
    has_unpacked_dir_suffix, interchange_import_command_for_extension, is_unpacked_project_target, native_export_spec_for_command,
    open_import_mode_prompt_if_needed, resolve_native_export_sheet_id_with_hint, session_from_loaded_project, write_staged_export_batch_with_hook,
};
use recovery::{
    BoxedJournalBackend, DEFAULT_RECOVERY_LOCK_TTL_MS, abort_journal_lease_best_effort, format_concurrent_open_notice,
    is_recovery_lease_contention_message, maybe_renew_journal_lease_periodically, paths_contain_equivalent, paths_equal, recovery_owner_for_window,
    renew_journal_lease_on_command, session_has_document, sync_journal_document_path, validate_path_with_policy,
};
pub use recovery::{
    CONCURRENT_OPEN_NOTICE_PREFIX, allocate_fresh_isolated_journal_dir, claim_isolated_journal_dir, current_epoch_ms, default_recovery_ttl_ms,
    dir_has_active_lease, dir_has_unrecovered_crash, find_stale_recovery_dirs, format_recovery_failure_warning, open_dir_with_policy_safe_recovery,
    open_fresh_journal_for_seeded_session,
};
use routing::open_desktop_dialog;
pub use routing::{DesktopCommandRoute, DesktopDialogOpener, match_routed_desktop_shortcut, resolve_desktop_command_route};

const BASE_LOGICAL_DPI: u16 = 72;
const IN_WINDOW_MENU_BAR_HEIGHT_PT: f64 = 24.0;

/// Stable identifier of an open desktop window hosted by [`DesktopHostRuntime`].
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

/// Observed menu bar chrome state for a [`DesktopWindowSession`].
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

/// Native windowing / OS input events processed by [`DesktopHostRuntime::dispatch`].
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
    fn window_action(handled: bool, window_id: DesktopWindowId, action: impl Into<String>) -> Self {
        Self { handled, action: action.into(), window_id: Some(window_id), ..Default::default() }
    }

    fn command(window_id: DesktopWindowId, action: impl Into<String>, command_id: impl Into<String>, result: Option<Value>) -> Self {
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
                    localized_label: item.localized_label.to_owned(),
                    shortcut: item.shortcut,
                    menu_path: item.menu_path.to_owned(),
                    enabled: item.enabled,
                    summary: item.summary.to_owned(),
                    beginner: item.beginner.to_owned(),
                };
                flat_items.push(desktop_item.clone());
                DesktopMenuNode::Action(desktop_item)
            }
            CuratedMenuNode::Separator => DesktopMenuNode::Separator,
            CuratedMenuNode::Submenu { id, title, children, .. } => {
                let child_nodes = build_desktop_menu_nodes(children, flat_items);
                DesktopMenuNode::Submenu { id: id.to_owned(), title, children: child_nodes }
            }
        })
        .collect()
}

fn build_menu_sections(app: &UiApp) -> Vec<DesktopMenuSection> {
    curated_menu_bar(app)
        .into_iter()
        .map(|sec| {
            let mut items = Vec::new();
            let nodes = build_desktop_menu_nodes(sec.nodes, &mut items);
            DesktopMenuSection { menu_key: sec.menu_key.to_owned(), title: sec.title.to_owned(), nodes, items }
        })
        .collect()
}

fn is_readonly_control_method(method: &str) -> bool {
    is_read_only_control_method(method) || method == "app.quit"
}

fn checkpoint_session_into_journal(
    session: &Session,
    journal: &mut CrashRecoveryJournal<BoxedJournalBackend>,
    recovery_warnings: &mut Vec<JournalRecoveryWarning>,
    context: &str,
) -> Result<(), String> {
    let snapshot_bytes = curvebook_format::save_project_bytes(session.document()).map_err(|err| format!("failed to {context}: {err}"))?;
    let outcome = journal.checkpoint(&snapshot_bytes).map_err(|err| format!("failed to {context}: {err}"))?;
    if !outcome.warnings.is_empty() {
        for warning in &outcome.warnings {
            eprintln!("curvebook recovery checkpoint warning: {}", warning.message);
        }
        recovery_warnings.extend(outcome.warnings);
    }
    Ok(())
}

fn apply_control_journal_steps(
    app: &UiApp,
    recovery_journal: &mut Option<CrashRecoveryJournal<BoxedJournalBackend>>,
    dirty_commands: &mut Vec<String>,
    recovery_warnings: &mut Vec<JournalRecoveryWarning>,
    ctx: &ControlPostRequestContext<'_>,
) -> Result<(), String> {
    if let Some(journal) = recovery_journal.as_mut() {
        renew_journal_lease_on_command(journal)?;
    }

    let mut next_dirty_commands = dirty_commands.clone();
    let mut recorded_any_step = false;
    let mut requires_final_checkpoint = false;
    let mut mutating_step_count = 0usize;
    if !ctx.rolled_back {
        for step in ctx.steps {
            if step.mutated {
                recorded_any_step = true;
                mutating_step_count += 1;
                next_dirty_commands.push(step.command_id.clone());
                if Session::command_requires_wal_checkpoint(&step.command_id) || step.command_id.starts_with("ui.") {
                    requires_final_checkpoint = true;
                }
            } else if step.command_id == "project.save" && extract_project_save_path(&step.params).is_some() {
                recorded_any_step = true;
                if !app.session().is_dirty() {
                    next_dirty_commands.clear();
                }
                requires_final_checkpoint = true;
            }
        }
        if mutating_step_count > 1 {
            // Persist multi-step control batches atomically via one snapshot checkpoint so a
            // failure mid-batch can never leave partial WAL lines behind after rollback (`R17.11`).
            requires_final_checkpoint = true;
        }

        if !is_readonly_control_method(ctx.method) {
            let recorded_mutating_steps = u64::try_from(mutating_step_count).unwrap_or(u64::MAX);
            let seq_delta = app.mutation_seq().wrapping_sub(ctx.prev_mutation_seq);
            let now_dirty = app.session().is_dirty();
            let stack_changed = app.session().undo_depth() != ctx.prev_undo_depth || app.session().redo_depth() != ctx.prev_redo_depth;
            let became_dirty = !ctx.prev_dirty && now_dirty;
            let unrecorded_mutation = seq_delta > recorded_mutating_steps || (!recorded_any_step && (seq_delta > 0 || stack_changed || became_dirty));
            if unrecorded_mutation {
                recorded_any_step = true;
                requires_final_checkpoint = true;
                if now_dirty {
                    next_dirty_commands.push(ctx.method.to_owned());
                }
            }
        }

        if !app.session().is_dirty() {
            next_dirty_commands.clear();
        }
    }

    if recorded_any_step && let Some(journal) = recovery_journal.as_mut() {
        if requires_final_checkpoint {
            // A batch containing any checkpoint-requiring step (`edit.undo`, `edit.redo`,
            // `READS_FILESYSTEM`, `project.save`, a UI command, multi-step batch, or an unrecorded
            // mutation) must snapshot the final post-batch state ONCE without also appending
            // subsequent steps that would double-replay or partially persist on crash recovery.
            checkpoint_session_into_journal(app.session(), journal, recovery_warnings, &format!("checkpoint control WAL batch `{}`", ctx.method))?;
        } else {
            for step in ctx.steps {
                if step.mutated {
                    app.session()
                        .record_outcome_to_journal(journal, &step.command_id, &step.params, true)
                        .map_err(|err| format!("failed to record control WAL entry `{}`: {err}", step.command_id))?;
                }
            }
        }
    }
    *dirty_commands = next_dirty_commands;
    Ok(())
}

/// Classification of one incoming control-protocol line before dispatching against [`DesktopWindowSession`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlFrameKind {
    Empty,
    InvalidUtf8,
    Http,
    Auth,
    Command,
}

/// Output produced by [`DesktopWindowSession::dispatch_live_control_frame_with_hook`].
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

fn is_auth_handshake_line(trimmed: &str) -> bool {
    serde_json::from_str::<Value>(trimmed)
        .ok()
        .and_then(|val| {
            val.as_object().and_then(|obj| obj.get("method").or_else(|| obj.get("op"))).and_then(Value::as_str).map(|m| m.trim() == "auth")
        })
        .unwrap_or(false)
}

/// Build an internal single-line `"auth"` handshake frame for preserving authenticated connection state.
///
/// # Errors
/// Returns an error if serializing the bearer token fails.
pub fn build_control_reauth_line(auth: &ControlAuth) -> Result<String, String> {
    let tok_json = serde_json::to_string(auth.as_str()).map_err(|err| format!("failed to serialize reauth token: {err}"))?;
    Ok(format!("{{\"id\":\"__reauth__\",\"method\":\"auth\",\"params\":{{\"token\":{tok_json}}}}}\n"))
}

fn strip_first_control_response_line(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let Some(nl_pos) = bytes.iter().position(|&b| b == b'\n') else {
        return Err(String::from("missing reauth response delimiter"));
    };
    Ok(bytes.get(nl_pos + 1..).unwrap_or_default().to_vec())
}

fn parse_auth_response_ok(response_bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(response_bytes).ok().and_then(|val| val.get("ok").and_then(Value::as_bool)).unwrap_or(false)
}

fn extract_project_save_path(params: &Value) -> Option<PathBuf> {
    const PATH_KEYS: &[&str] = &[
        "path",
        "file_path",
        "filePath",
        "output_path",
        "outputPath",
        "destination_path",
        "destinationPath",
        "unpacked_dir",
        "unpackedDir",
        "dir",
        "directory",
    ];
    PATH_KEYS.iter().find_map(|k| params.get(*k)).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from)
}

fn frame_has_valid_per_request_token(raw_bytes: &[u8], auth: &ControlAuth) -> bool {
    let Ok(text) = std::str::from_utf8(raw_bytes) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(text.trim()) else {
        return false;
    };
    val.as_object().and_then(|obj| obj.get("token")).and_then(Value::as_str).is_some_and(|tok| auth.verify(tok))
}

fn dispatch_live_control_frame_with_hook<F>(
    win: &mut DesktopWindowSession,
    raw_bytes: &[u8],
    auth: &ControlAuth,
    conn_authenticated: bool,
    on_post_request: &mut F,
) -> Result<LiveControlFrameOutput, String>
where
    F: FnMut(&UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>,
{
    let kind = classify_control_frame(raw_bytes);
    if kind == ControlFrameKind::Empty {
        return Ok(LiveControlFrameOutput { response_bytes: Vec::new(), quit: false, close_connection: false, auth_succeeded: None });
    }

    let prepended_reauth = conn_authenticated && kind == ControlFrameKind::Command;
    let reauth_line = if prepended_reauth { Some(build_control_reauth_line(auth)?) } else { None };
    let mut out_bytes = Vec::new();
    let mut last_saved_path: Option<PathBuf> = None;
    let mut clean_after_save = false;
    let mut journal_hook_ok = true;
    let quit = win
        .with_control_journal_hook(|app, journal_hook| {
            let mut combined_hook = |app_ref: &UiApp, ctx: &ControlPostRequestContext<'_>| -> Result<(), String> {
                if let Err(err) = journal_hook(app_ref, ctx) {
                    journal_hook_ok = false;
                    return Err(err);
                }
                if !ctx.rolled_back {
                    for step in ctx.steps {
                        if step.command_id == "project.save" {
                            // Only record a saved path / clean transition when `project.save`
                            // actually wrote to a file destination (recorded from `outcome.payload["path"]`).
                            // Pathless `return_bytes: true` saves must leave dirty file-backed state intact.
                            if let Some(path) = extract_project_save_path(&step.params) {
                                last_saved_path = Some(path);
                                clean_after_save = true;
                            }
                        } else if step.mutated {
                            clean_after_save = false;
                        }
                    }
                    let recorded_mutating_steps = u64::try_from(ctx.steps.iter().filter(|s| s.mutated).count()).unwrap_or(u64::MAX);
                    if app_ref.mutation_seq().wrapping_sub(ctx.prev_mutation_seq) > recorded_mutating_steps {
                        clean_after_save = false;
                    }
                }
                on_post_request(app_ref, ctx)
            };
            if let Some(ref prefix) = reauth_line {
                let mut reader = BufReader::new(Cursor::new(prefix.as_bytes()).chain(Cursor::new(raw_bytes)));
                serve_control_stream_with_quit_and_hook(app, &mut reader, &mut out_bytes, auth, &mut combined_hook)
            } else {
                let mut reader = BufReader::new(Cursor::new(raw_bytes));
                serve_control_stream_with_quit_and_hook(app, &mut reader, &mut out_bytes, auth, &mut combined_hook)
            }
        })
        .map_err(|err| format!("control dispatch I/O error: {err}"))?;
    if journal_hook_ok && let Some(saved_path) = last_saved_path {
        let final_path = win.app().session().file_path().map(Path::to_path_buf).unwrap_or(saved_path);
        win.app_mut().session_mut().set_file_path(Some(final_path), clean_after_save);
        if clean_after_save {
            win.dirty_commands.clear();
            win.recovered_unsaved_checkpoint = false;
            win.checkpoint_recovery_journal()?;
        }
    }
    win.app_mut().sync_views();

    let response_bytes = if prepended_reauth { strip_first_control_response_line(&out_bytes)? } else { out_bytes };
    let auth_succeeded = if kind == ControlFrameKind::Auth {
        Some(parse_auth_response_ok(&response_bytes))
    } else if kind == ControlFrameKind::Command && !conn_authenticated && frame_has_valid_per_request_token(raw_bytes, auth) {
        Some(true)
    } else {
        None
    };
    let close_connection = quit || kind == ControlFrameKind::Http;
    Ok(LiveControlFrameOutput { response_bytes, quit, close_connection, auth_succeeded })
}

fn configure_app_overrides(app: &mut UiApp, cfg: &DesktopHostConfig) -> Result<(), String> {
    if let Some(locale) = cfg.locale_override.as_deref() {
        let _ = app.set_locale(normalize_beta_gui_locale(locale));
    }
    if let Some(theme_raw) = cfg.theme_override.as_deref() {
        let mode = parse_theme_mode(theme_raw)?;
        app.set_theme_mode(mode);
    }
    app.session_mut().set_path_policy(cfg.path_policy.clone());
    app.set_human_path_only(cfg.human_path_only);
    if let Some(adapter) = cfg.clipboard_adapter.as_ref() {
        app.set_clipboard_adapter(Arc::clone(adapter));
    }
    app.sync_views();
    Ok(())
}

/// Per-window desktop UI + engine + HiDPI viewport + WAL recovery state.
#[derive(Debug)]
pub struct DesktopWindowSession {
    id: DesktopWindowId,
    app: UiApp,
    viewport: ViewportMetrics,
    focused: bool,
    in_window_menus: bool,
    active_menu_key: Option<String>,
    chrome_dispatched_actions: Vec<String>,
    dirty_commands: Vec<String>,
    recovery_dir: Option<PathBuf>,
    recovery_journal: Option<CrashRecoveryJournal<BoxedJournalBackend>>,
    recovered_from_crash: bool,
    recovered_unsaved_checkpoint: bool,
    recovery_warnings: Vec<JournalRecoveryWarning>,
    concurrent_open_notice: Option<String>,
    concurrent_open_remediation: Option<String>,
    hovered_files: Vec<PathBuf>,
    last_frame: Option<DesktopFrameOutput>,
    /// Export All Data Tables batch waiting for the user to decide what to do about files that
    /// already exist in the chosen folder. The folder is held here, never taken from UI params.
    pending_all_tables_export: Option<PendingAllTablesExport>,
}

/// Folder and options of an Export All Data Tables batch paused at the existing-files prompt.
#[derive(Debug, Clone)]
struct PendingAllTablesExport {
    dir: PathBuf,
    delimiter: String,
    decimal_separator: String,
}

/// How Export All Data Tables treats a planned file name that already exists in the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExistingExportFilePolicy {
    /// Overwrite the existing file.
    Replace,
    /// Leave the existing file untouched and write the table under the next free numbered name.
    KeepBoth,
}

impl DesktopWindowSession {
    /// Window identifier.
    #[must_use]
    pub const fn id(&self) -> DesktopWindowId {
        self.id
    }

    /// Borrow the underlying UI application state for this window.
    #[must_use]
    pub const fn app(&self) -> &UiApp {
        &self.app
    }

    /// Mutably borrow the underlying UI application state for this window.
    pub fn app_mut(&mut self) -> &mut UiApp {
        &mut self.app
    }

    /// Current HiDPI logical + physical viewport metrics for this window.
    #[must_use]
    pub const fn viewport(&self) -> ViewportMetrics {
        self.viewport
    }

    /// Whether this window currently holds focus in [`DesktopHostRuntime`].
    #[must_use]
    pub const fn is_focused(&self) -> bool {
        self.focused
    }

    /// Whether this window has unsaved edits that should trigger [`CloseDisposition::PromptUnsaved`].
    #[must_use]
    pub fn has_unsaved_changes(&self) -> bool {
        self.app.session().is_dirty() || !self.dirty_commands.is_empty() || self.recovered_unsaved_checkpoint
    }

    /// Recorded mutating command IDs since the window was created or last saved/loaded cleanly.
    #[must_use]
    pub fn dirty_commands(&self) -> &[String] {
        &self.dirty_commands
    }

    /// Isolated crash-recovery journal directory bound to this window, if active.
    #[must_use]
    pub fn recovery_dir(&self) -> Option<&Path> {
        self.recovery_dir.as_deref()
    }

    /// Whether opening this window recovered a stale lock, WAL commands, or damaged entries from a previous crash.
    #[must_use]
    pub const fn recovered_from_crash(&self) -> bool {
        self.recovered_from_crash
    }

    /// Whether an active crash-recovery journal is attached to this window.
    #[must_use]
    pub const fn has_recovery_journal(&self) -> bool {
        self.recovery_journal.is_some()
    }

    /// Replace this window's attached crash-recovery journal with a custom [`JournalBackend`]
    /// (for example an injectable failing backend in integration tests; `R17.11`).
    pub fn attach_recovery_journal<B: JournalBackend + Send + 'static>(&mut self, journal: CrashRecoveryJournal<B>) {
        if let Some(prev) = self.recovery_journal.take() {
            abort_journal_lease_best_effort(prev);
        }
        self.recovery_journal = Some(journal.map_backend(BoxedJournalBackend::new));
    }

    /// Structured WAL recovery warnings recorded when opening this window, if any.
    #[must_use]
    pub fn recovery_warnings(&self) -> &[JournalRecoveryWarning] {
        &self.recovery_warnings
    }

    /// Concurrent-instance notice shown when this window opened a project already open in another
    /// active CurveBook instance (`R30.7`), if any.
    #[must_use]
    pub fn concurrent_open_notice(&self) -> Option<&str> {
        self.concurrent_open_notice.as_deref()
    }

    /// Actionable remediation paired with [`Self::concurrent_open_notice`], if any (`R30.7`).
    #[must_use]
    pub fn concurrent_open_remediation(&self) -> Option<&str> {
        self.concurrent_open_remediation.as_deref()
    }

    fn sync_journal_document_path(&mut self) {
        let file_path = self.app.session().file_path().map(Path::to_path_buf);
        if let Some(journal) = &mut self.recovery_journal {
            sync_journal_document_path(journal, file_path.as_deref());
        }
    }

    /// Paths currently hovering over this window between `FileHovered` and `FileDropped`/`FileHoverCancelled`.
    #[must_use]
    pub fn hovered_files(&self) -> &[PathBuf] {
        &self.hovered_files
    }

    /// Last rendered software `egui` frame, if [`DesktopHostEvent::RedrawRequested`] has run.
    #[must_use]
    pub fn last_frame(&self) -> Option<&DesktopFrameOutput> {
        self.last_frame.as_ref()
    }

    /// Native window title combining document filename/untitled status, dirty marker, and `CurveBook` brand.
    #[must_use]
    pub fn window_title(&self) -> String {
        let base = self
            .app
            .session()
            .file_path()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Untitled");
        let dirty_marker = if self.has_unsaved_changes() { " *" } else { "" };
        format!("{base}{dirty_marker} — CurveBook")
    }

    /// Whether menu bars are drawn inside the window chrome rather than in a global native bar.
    #[must_use]
    pub const fn in_window_menus(&self) -> bool {
        self.in_window_menus
    }

    /// Current menu chrome configuration (`InWindowMenuBar` vs `NativeMenuBar`) and localized sections.
    #[must_use]
    pub fn chrome_state(&self) -> DesktopMenuChromeState {
        let mode = if self.in_window_menus { MenuChromeMode::InWindowMenuBar } else { MenuChromeMode::NativeMenuBar };
        DesktopMenuChromeState {
            mode,
            in_window_menus: self.in_window_menus,
            menu_bar_visible: mode.is_in_window(),
            menu_bar_height_pt: if mode.is_in_window() { IN_WINDOW_MENU_BAR_HEIGHT_PT } else { 0.0 },
            active_menu_key: self.active_menu_key.clone(),
            locale: self.app.locale.clone(),
            sections: build_menu_sections(&self.app),
            dispatched_actions: self.chrome_dispatched_actions.clone(),
        }
    }

    /// Execute an engine command against this window, persisting to the crash-recovery WAL journal
    /// atomically via [`UiApp::execute_command_with_journal`] so failed journal writes roll back
    /// the document, undo/redo history, `mutation_seq`, recent files, and `dirty_commands` (`R17.11`).
    ///
    /// # Errors
    /// Returns an error if lease renewal, command execution, or WAL journaling fails.
    pub fn execute_and_journal(&mut self, command_id: &str, params: Value) -> Result<CommandOutcome, String> {
        self.execute_and_journal_engine(command_id, params).map_err(|err| err.to_string())
    }

    pub(crate) fn execute_and_journal_engine(&mut self, command_id: &str, params: Value) -> Result<CommandOutcome, curvebook_engine::EngineError> {
        if let Some(journal) = &mut self.recovery_journal {
            renew_journal_lease_on_command(journal)
                .map_err(|msg| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::IoError, msg))?;
        }
        let outcome = self.app.execute_command_with_journal(self.recovery_journal.as_mut(), command_id, params)?;
        self.finish_desktop_command_bookkeeping(command_id, outcome)
            .map_err(|msg| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::IoError, msg))
    }

    /// Execute a typed [`curvebook_engine::EngineCommand`] through
    /// [`UiApp::execute_typed_with_journal`] so failed journal writes roll back the document,
    /// undo/redo history, `mutation_seq`, recent files, and `dirty_commands` (`R17.11`).
    ///
    /// # Errors
    /// Returns an error if lease renewal, command serialization, execution, or WAL journaling fails.
    pub fn execute_typed_and_journal(&mut self, cmd: curvebook_engine::EngineCommand) -> Result<CommandOutcome, String> {
        self.execute_typed_and_journal_engine(cmd).map_err(|err| err.to_string())
    }

    pub(crate) fn execute_typed_and_journal_engine(
        &mut self,
        cmd: curvebook_engine::EngineCommand,
    ) -> Result<CommandOutcome, curvebook_engine::EngineError> {
        if let Some(journal) = &mut self.recovery_journal {
            renew_journal_lease_on_command(journal)
                .map_err(|msg| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::IoError, msg))?;
        }
        let command_id = cmd.command_id();
        let outcome = self.app.execute_typed_with_journal(self.recovery_journal.as_mut(), cmd)?;
        self.finish_desktop_command_bookkeeping(command_id, outcome)
            .map_err(|msg| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::IoError, msg))
    }

    fn finish_desktop_command_bookkeeping(&mut self, command_id: &str, outcome: CommandOutcome) -> Result<CommandOutcome, String> {
        if outcome.mutated {
            if self.app.session().is_dirty() {
                self.dirty_commands.push(command_id.to_owned());
            } else {
                self.dirty_commands.clear();
                self.recovered_unsaved_checkpoint = false;
            }
        } else if command_id == "project.save"
            && let Some(saved_path) = outcome.payload.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from)
        {
            if self.app.session().file_path().is_none() {
                self.app.session_mut().set_file_path(Some(saved_path), true);
            }
            if !self.app.session().is_dirty() {
                self.checkpoint_recovery_journal()?;
                self.dirty_commands.clear();
                self.recovered_unsaved_checkpoint = false;
            }
        }
        self.sync_journal_document_path();
        self.app.sync_views();
        Ok(outcome)
    }

    /// Run a transport-supplied control server closure against this window's [`UiApp`] while
    /// recording every mutating engine/UI step into this window's crash-recovery journal before
    /// responding.
    pub fn with_control_journal_hook<T>(
        &mut self,
        runner: impl FnOnce(&mut UiApp, &mut dyn FnMut(&UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>) -> T,
    ) -> T {
        let app = &mut self.app;
        let recovery_journal = &mut self.recovery_journal;
        let dirty_commands = &mut self.dirty_commands;
        let recovery_warnings = &mut self.recovery_warnings;
        let mut on_post_request = |app_ref: &UiApp, hook_ctx: &ControlPostRequestContext<'_>| {
            apply_control_journal_steps(app_ref, recovery_journal, dirty_commands, recovery_warnings, hook_ctx)
        };
        runner(app, &mut on_post_request)
    }

    /// Serve authenticated stream control requests (`BufRead`/`Write`) while recording every
    /// mutating engine/UI step into this window's crash-recovery journal before responding.
    ///
    /// # Errors
    /// Propagates underlying stream I/O errors or oversized control-line rejections.
    pub fn serve_control_stream_with_quit<R: BufRead, W: Write>(
        &mut self,
        reader: &mut R,
        writer: &mut W,
        auth: &ControlAuth,
    ) -> std::io::Result<bool> {
        self.with_control_journal_hook(|app, on_post_request| serve_control_stream_with_quit_and_hook(app, reader, writer, auth, on_post_request))
    }

    /// Dispatch one raw JSON-lines control frame against this window while invoking both WAL
    /// journaling and `on_post_request`, preserving `conn_authenticated` session state cleanly.
    ///
    /// # Errors
    /// Returns an error if serializing auth framing fails, running the control handler hits an
    /// unrecoverable stream I/O failure, or extracting the response line fails.
    pub fn dispatch_live_control_frame_with_hook<F>(
        &mut self,
        raw_bytes: &[u8],
        auth: &ControlAuth,
        conn_authenticated: bool,
        mut on_post_request: F,
    ) -> Result<LiveControlFrameOutput, String>
    where
        F: FnMut(&UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>,
    {
        dispatch_live_control_frame_with_hook(self, raw_bytes, auth, conn_authenticated, &mut on_post_request)
    }

    /// Persist a full `.curvebook` recovery snapshot and truncate replayed WAL entries.
    ///
    /// # Errors
    /// Returns an error if writing or publishing the snapshot fails before recovery recognizes it.
    pub fn checkpoint_recovery_journal(&mut self) -> Result<(), String> {
        let file_path = self.app.session().file_path().map(Path::to_path_buf);
        let session = self.app.session();
        if let Some(journal) = &mut self.recovery_journal {
            renew_journal_lease_on_command(journal)?;
            checkpoint_session_into_journal(session, journal, &mut self.recovery_warnings, "checkpoint recovery journal")?;
            sync_journal_document_path(journal, file_path.as_deref());
        }
        Ok(())
    }

    pub(crate) fn commit_ui_intent_batch(&mut self, intents: &mut PendingUiIntents) -> Result<UiIntentBatchResult, String> {
        let app_snap = self.recovery_journal.is_some().then(|| self.app.snapshot_for_rollback());
        let prev_dirty_commands = self.dirty_commands.clone();
        let prev_undo = self.app.session().undo_depth();
        let prev_redo = self.app.session().redo_depth();
        let prev_dirty = self.app.session().is_dirty();
        let prev_mutation_seq = self.app.mutation_seq();
        let fallback_command_hint = intents.intents().iter().find_map(|intent| match intent {
            UiIntent::Exec(cmd) => Some(cmd.command_id().to_owned()),
            UiIntent::EngineCommand { command_id, .. } | UiIntent::UiCommand { command_id, .. } => Some(command_id.clone()),
            _ => None,
        });
        let batch = intents.commit_all_if_settled(&mut self.app, false);
        let command_hint = batch.first_succeeded_command_id().map(str::to_owned).or(fallback_command_hint);
        if let Err(err) = self.record_ui_mutation_checkpoint(command_hint.as_deref(), prev_undo, prev_redo, prev_dirty, prev_mutation_seq) {
            if let Some(snap) = app_snap {
                self.app.restore_rollback_snapshot(snap);
            }
            self.dirty_commands = prev_dirty_commands;
            return Err(err);
        }
        self.sync_journal_document_path();
        Ok(batch)
    }

    pub(crate) fn run_direct_live_mutation<T>(
        &mut self,
        method: &str,
        f: impl FnOnce(&mut UiApp) -> Result<T, curvebook_engine::EngineError>,
    ) -> Result<T, curvebook_engine::EngineError> {
        let app_snap = self.recovery_journal.is_some().then(|| self.app.snapshot_for_rollback());
        let prev_dirty_commands = self.dirty_commands.clone();
        let prev_undo = self.app.session().undo_depth();
        let prev_redo = self.app.session().redo_depth();
        let prev_dirty = self.app.session().is_dirty();
        let prev_mutation_seq = self.app.mutation_seq();
        let out = f(&mut self.app)?;
        self.app.sync_views();
        if let Err(err) = self.record_ui_mutation_checkpoint(Some(method), prev_undo, prev_redo, prev_dirty, prev_mutation_seq) {
            if let Some(snap) = app_snap {
                self.app.restore_rollback_snapshot(snap);
            }
            self.dirty_commands = prev_dirty_commands;
            return Err(curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::IoError, err));
        }
        Ok(out)
    }

    pub(crate) fn record_ui_mutation_checkpoint(
        &mut self,
        command_id: Option<&str>,
        prev_undo: usize,
        prev_redo: usize,
        prev_dirty: bool,
        prev_mutation_seq: u64,
    ) -> Result<(), String> {
        if let Some(journal) = &mut self.recovery_journal {
            maybe_renew_journal_lease_periodically(journal);
            if journal.has_pending_journal_cleanup() {
                let _ = journal.retry_pending_cleanup();
            }
        }
        let now_dirty = self.app.session().is_dirty();
        let mutated = self.app.mutation_seq() != prev_mutation_seq;
        let stack_changed = self.app.session().undo_depth() != prev_undo || self.app.session().redo_depth() != prev_redo;
        let became_dirty = !prev_dirty && now_dirty;
        if mutated || stack_changed || became_dirty {
            self.checkpoint_recovery_journal()?;
            if now_dirty {
                let label = command_id.unwrap_or("ui.edit").to_owned();
                self.dirty_commands.push(label);
            } else {
                self.dirty_commands.clear();
                self.recovered_unsaved_checkpoint = false;
            }
        } else if !now_dirty && (prev_dirty || !self.dirty_commands.is_empty()) {
            if prev_dirty || command_id == Some("project.save") {
                self.checkpoint_recovery_journal()?;
            }
            self.dirty_commands.clear();
            self.recovered_unsaved_checkpoint = false;
        }
        Ok(())
    }

    /// Render a single RGBA frame matching `self.viewport` (`physical_width = logical * scale_factor`).
    ///
    /// # Errors
    /// Returns an error if the software `egui` rasterizer fails.
    pub fn render_frame(&mut self) -> Result<DesktopFrameOutput, String> {
        if let Some(journal) = &mut self.recovery_journal {
            maybe_renew_journal_lease_periodically(journal);
            if journal.has_pending_journal_cleanup() {
                let _ = journal.retry_pending_cleanup();
            }
        }
        let started = Instant::now();
        let target = self.viewport.to_render_target_spec(BASE_LOGICAL_DPI);
        let raster = self
            .app
            .render_egui_shell_rgba(target, curvebook_ui_egui::ScreenshotRegionTarget::FullWindow)
            .map_err(|err| format!("egui rasterize failed: {err}"))?;
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        #[allow(clippy::cast_possible_truncation)]
        let scale_factor = self.viewport.clamped_scale_factor() as f32;

        let output = DesktopFrameOutput {
            window_id: self.id,
            width_px: raster.width_px,
            height_px: raster.height_px,
            scale_factor,
            rgba_bytes: Arc::from(raster.rgba),
            frame_ms: elapsed_ms,
            window_title: self.window_title(),
        };
        self.last_frame = Some(output.clone());
        Ok(output)
    }

    fn close_journal_cleanly(&mut self) -> Result<(), String> {
        if let Some(journal) = self.recovery_journal.take() {
            let _backend =
                self.app.session_mut().close_journal_cleanly(journal).map_err(|err| format!("failed to close recovery journal cleanly: {err}"))?;
        }
        Ok(())
    }
}

macro_rules! define_debug_hook {
    ($name:ident, $inner:ty) => {
        struct $name($inner);
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($name), "(..)"))
            }
        }
    };
}

define_debug_hook!(PreferencesPersistHook, Box<dyn FnMut(&UiApp)>);
define_debug_hook!(PreferencesInitHook, Box<dyn FnMut(&mut UiApp)>);
define_debug_hook!(OpenFileDialogHook, Box<dyn FnMut(DesktopWindowId) -> Result<Option<PathBuf>, String>>);

pub use curvebook_ui_egui::os_integration::{
    NativeFileDialogKind, NativeFileDialogRequest, PlatformClipboardAdapter as OsClipboardAdapter,
    PlatformFileDialogAdapter as NativeFileDialogAdapter, StubPlatformFileDialogAdapter as StubNativeFileDialogAdapter,
};

fn isolated_clipboard_status() -> Result<OsAdapterStatus, String> {
    Ok(OsAdapterStatus::unavailable("os-pasteboard", "OS clipboard access is isolated in human-path-only mode"))
}

/// Multi-window desktop host managing event loop dispatch, HiDPI scaling, IME composition,
/// inertial trackpad coasting, file drops, clipboard pasteboard sync, and crash recovery.
#[derive(Debug)]
pub struct DesktopHostRuntime {
    config: DesktopHostConfig,
    next_window_id: u64,
    windows: BTreeMap<DesktopWindowId, DesktopWindowSession>,
    focused_window: Option<DesktopWindowId>,
    clipboard_text: Option<String>,
    clipboard_bundle: Option<ClipboardBundle>,
    clipboard_adapter: Arc<dyn OsClipboardAdapter>,
    has_custom_clipboard_adapter: bool,
    preferences_init_hook: Option<PreferencesInitHook>,
    preferences_persist_hook: Option<PreferencesPersistHook>,
    open_file_dialog_hook: Option<OpenFileDialogHook>,
    file_dialog_adapter: Option<Arc<dyn NativeFileDialogAdapter>>,
    url_opener: Option<Arc<dyn curvebook_ui_egui::PlatformUrlOpener>>,
    allow_live_os_print_dialog: bool,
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
            open_file_dialog_hook: None,
            file_dialog_adapter: None,
            url_opener: None,
            allow_live_os_print_dialog: false,
        }
    }

    /// Replace the OS clipboard backend (used in deterministic tests to simulate
    /// external OS pasteboard changes or OS pasteboard failures).
    pub fn set_clipboard_adapter(&mut self, adapter: Box<dyn OsClipboardAdapter>) {
        self.clipboard_adapter = Arc::from(adapter);
        self.has_custom_clipboard_adapter = true;
    }

    fn is_os_clipboard_isolated(&self, window_id: DesktopWindowId) -> bool {
        !self.has_custom_clipboard_adapter
            && (self.config.human_path_only || self.windows.get(&window_id).is_some_and(|w| w.app.is_human_path_only()))
    }

    fn validate_host_path_for_window(&self, window_id: Option<DesktopWindowId>, path: &Path) -> Result<PathBuf, String> {
        let policy = window_id
            .and_then(|id| self.windows.get(&id))
            .map(|w| w.app.session().path_policy())
            .filter(|p| p.is_constrained())
            .unwrap_or(&self.config.path_policy);
        validate_path_with_policy(policy, path)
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
    pub fn dispatch_native_file_command(&mut self, window_id: DesktopWindowId, command_id: &str) -> Result<Option<DesktopEventOutcome>, String> {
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
    /// Returns an error if another blocking modal dialog is open, the file chooser fails, the path
    /// is rejected by policy, or the file cannot be read or decoded.
    pub fn handle_spreadsheet_import_request(
        &mut self,
        window_id: DesktopWindowId,
        request: curvebook_ui_egui::SpreadsheetImportRequest,
    ) -> Result<DesktopEventOutcome, String> {
        {
            let win = self.window(window_id)?;
            let replacing_own_preview =
                matches!(win.app().canvas_dialogs.active_dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportDataPreview);
            if win.app().has_open_modal() && !replacing_own_preview {
                return Err(String::from(IMPORT_BLOCKED_BY_DIALOG_MESSAGE));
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
                match adapter.pick(&req)? {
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
    /// Returns an error if the adapter fails, no export target sheet exists, or loading/saving/exporting fails.
    pub fn dispatch_native_file_command_with_params(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        params: &Value,
    ) -> Result<Option<DesktopEventOutcome>, String> {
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
        if matches!(command_id, "project.open" | "file.open" | "project.instantiateTemplate" | "project.merge")
            && let Some(explicit_path) = explicit_path
        {
            if wants_new_window {
                return self.open_interchange_in_new_window(window_id, command_id, PathBuf::from(explicit_path)).map(Some);
            }
            if command_id == "project.merge" {
                let path = PathBuf::from(explicit_path);
                let win = self.window_mut(window_id)?;
                let answering_import_prompt =
                    matches!(win.app().canvas_dialogs.active_dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportProjectMode { .. });
                if win.app().has_open_modal() && !answering_import_prompt {
                    return Err(String::from(IMPORT_BLOCKED_BY_DIALOG_MESSAGE));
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
                return Err(String::from(OPEN_BLOCKED_BY_DIALOG_MESSAGE));
            }
        }
        if matches!(command_id, "table.importPrism" | "table.importPzfx" | "table.importXlsx")
            && let Some(explicit_path) = explicit_path
        {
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
        if command_id == "project.open"
            && let Some(mut hook) = self.open_file_dialog_hook.take()
        {
            if self.window(window_id)?.app().has_open_modal() {
                self.open_file_dialog_hook = Some(hook);
                return Err(String::from(OPEN_BLOCKED_BY_DIALOG_MESSAGE));
            }
            let picked = (hook.0)(window_id);
            self.open_file_dialog_hook = Some(hook);
            return match picked? {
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
        let cancel = || Self::cancelled_file_dialog_outcome(window_id, command_id);
        let outcome = match command_id {
            "project.open" | "file.open" => {
                if self.window(window_id)?.app().has_open_modal() {
                    return Err(String::from(OPEN_BLOCKED_BY_DIALOG_MESSAGE));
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
                match adapter.pick(&req)? {
                    Some(path) => self.open_or_prompt_interchange_in_window(window_id, path)?,
                    None => cancel(),
                }
            }
            "project.merge" => {
                if self.window(window_id)?.app().has_open_modal() {
                    return Err(String::from(IMPORT_BLOCKED_BY_DIALOG_MESSAGE));
                }
                let req = file_dialog_req(
                    "project.merge",
                    NativeFileDialogKind::OpenFile,
                    tr(&win_locale, "w6.view.shell.filter_project"),
                    &["curvebook", "cbtemplate"],
                    None,
                );
                match adapter.pick(&req)? {
                    Some(path) => {
                        let win = self.window_mut(window_id)?;
                        execute_native_import_at_path_with_params(win, "project.merge", &path, true, params)?;
                        Self::completed_file_dialog_outcome(window_id, "project.merge", &path)
                    }
                    None => cancel(),
                }
            }
            "file.open_unpacked_dir" => {
                if self.window(window_id)?.app().has_open_modal() {
                    return Err(String::from(OPEN_BLOCKED_BY_DIALOG_MESSAGE));
                }
                let req = file_dialog_req(command_id, NativeFileDialogKind::PickFolder, "CurveBook Unpacked Project", &[], None);
                match adapter.pick(&req)? {
                    Some(path) => self.open_path_in_window(window_id, path)?,
                    None => cancel(),
                }
            }
            "project.save" | "file.save" => self.execute_native_save_with_adapter(window_id, command_id, false, adapter.as_ref())?,
            "project.saveAs" | "file.save_as" => self.execute_native_save_with_adapter(window_id, command_id, true, adapter.as_ref())?,
            "project.saveTemplate" => {
                let req = file_dialog_req(
                    command_id,
                    NativeFileDialogKind::SaveFile,
                    tr(&win_locale, "w6.view.shell.filter_template"),
                    NATIVE_TEMPLATE_FILE_EXTENSIONS,
                    Some(String::from(DEFAULT_TEMPLATE_FILE_NAME)),
                );
                match adapter.pick(&req)? {
                    Some(path) => {
                        let path_str = path.to_string_lossy().into_owned();
                        self.window_mut(window_id)?.execute_typed_and_journal(curvebook_engine::EngineCommand::ProjectSaveTemplate(
                            curvebook_engine::cmd::project::SaveTemplateParams { path: Some(path_str), return_bytes: None },
                        ))?;
                        Self::completed_file_dialog_outcome(window_id, "project.saveTemplate", &path)
                    }
                    None => cancel(),
                }
            }
            "ui.export.pzfx.open" => self.dispatch_interchange_export_open(window_id, InterchangeExportKind::Pzfx, &win_locale, adapter.as_ref())?,
            "project.exportPzfx" => self.dispatch_interchange_export_direct(window_id, InterchangeExportKind::Pzfx, &win_locale, adapter.as_ref())?,
            "ui.export.archive.open" => {
                self.dispatch_interchange_export_open(window_id, InterchangeExportKind::Archive, &win_locale, adapter.as_ref())?
            }
            "project.exportPrism" => {
                self.dispatch_interchange_export_direct(window_id, InterchangeExportKind::Archive, &win_locale, adapter.as_ref())?
            }
            "project.instantiateTemplate" | "table.importCsv" | "table.importPrism" | "table.importPzfx" | "table.importXlsx" => {
                // Refuse before showing the picker: neither replace-or-merge prompts nor file
                // imports/templates may open behind an active modal dialog (`R0.36`).
                if merge_param.is_none() && self.window(window_id)?.app().has_open_modal() {
                    return Err(String::from(IMPORT_BLOCKED_BY_DIALOG_MESSAGE));
                }
                let (filter_key, extensions): (&str, &[&str]) = match command_id {
                    "project.instantiateTemplate" => ("w6.view.shell.filter_template", NATIVE_TEMPLATE_FILE_EXTENSIONS),
                    "table.importCsv" => ("w6.view.shell.filter_delimited", &["csv", "tsv", "txt"]),
                    "table.importPrism" => ("w6.view.shell.filter_archive", &["prism"]),
                    "table.importXlsx" => ("cmd.table.importXlsx", &["xlsx"]),
                    _ => ("w6.view.shell.filter_xml_project", &["pzfx"]),
                };
                let req = file_dialog_req(command_id, NativeFileDialogKind::OpenFile, tr(&win_locale, filter_key), extensions, None);
                match adapter.pick(&req)? {
                    Some(path) => {
                        let win = self.window_mut(window_id)?;
                        if matches!(command_id, "table.importPrism" | "table.importPzfx" | "table.importXlsx") && merge_param.is_none() {
                            match open_import_mode_prompt_if_needed(win, command_id, &path) {
                                ImportModePrompt::Opened => DesktopEventOutcome::command(
                                    window_id,
                                    format!("native_file_dialog.confirm_import_mode:{command_id}"),
                                    command_id,
                                    Some(json!({ "path": path.to_string_lossy(), "prompted": true })),
                                ),
                                ImportModePrompt::Blocked => return Err(String::from(IMPORT_BLOCKED_BY_DIALOG_MESSAGE)),
                                ImportModePrompt::NotNeeded => {
                                    execute_native_import_at_path_with_params(win, command_id, &path, false, params)?;
                                    Self::completed_file_dialog_outcome(window_id, command_id, &path)
                                }
                            }
                        } else {
                            execute_native_import_at_path_with_params(win, command_id, &path, merge_param.unwrap_or(false), params)?;
                            Self::completed_file_dialog_outcome(window_id, command_id, &path)
                        }
                    }
                    None => cancel(),
                }
            }
            "ui.export.allTablesCsv" => {
                let win = self.window_mut(window_id)?;
                win.pending_all_tables_export = None;
                if win.app().document().data_sheets.is_empty() {
                    return Err(String::from("no data tables available to export"));
                }
                let req = file_dialog_req("ui.export.allTablesCsv", NativeFileDialogKind::PickFolder, "Export All Data Tables", &[], None);
                match adapter.pick(&req)? {
                    Some(dir) => {
                        let delimiter = params.get("delimiter").and_then(Value::as_str).unwrap_or(",").to_owned();
                        let default_decimal =
                            self.window(window_id).map(|w| w.app().locale_preset.decimal_separator.to_string()).unwrap_or_else(|_| String::from("."));
                        let decimal_separator = params.get("decimal_separator").and_then(Value::as_str).map_or(default_decimal, ToOwned::to_owned);
                        self.export_all_tables_to_dir(window_id, PendingAllTablesExport { dir, delimiter, decimal_separator }, None)?
                    }
                    None => cancel(),
                }
            }
            "graph.insertImage" | "layout.insertImage" => {
                let target_kind = if command_id == "graph.insertImage" { NativeExportTargetKind::Graph } else { NativeExportTargetKind::Layout };
                let sheet_hint = Self::extract_native_export_sheet_hint(params, false)?;
                let target_sheet_id = {
                    let win = self.window(window_id)?;
                    resolve_native_export_sheet_id_with_hint(win.app().document(), target_kind, sheet_hint, command_id)?
                };
                let req = file_dialog_req(command_id, NativeFileDialogKind::OpenFile, "Images (PNG, JPEG, TIFF)", NATIVE_IMAGE_FILE_EXTENSIONS, None);
                match adapter.pick(&req)? {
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
                        Self::completed_file_dialog_outcome(window_id, command_id, &path)
                    }
                    None => cancel(),
                }
            }
            _ => {
                let spec = native_export_spec_for_command(command_id).ok_or_else(|| format!("unhandled file command `{command_id}`"))?;
                let sheet_hint = Self::extract_native_export_sheet_hint(params, true)?;
                let target_sheet_id = {
                    let win = self.window(window_id)?;
                    resolve_native_export_sheet_id_with_hint(win.app().document(), spec.target_kind, sheet_hint, spec.command)?
                };
                let default_file_name = if spec.command == "result.generateReport" {
                    match params.get("format").and_then(Value::as_str).map(str::trim) {
                        Some("latex" | "tex") => String::from("methods-report.tex"),
                        Some("plain" | "text" | "txt") => String::from("methods-report.txt"),
                        _ => spec.default_name.to_owned(),
                    }
                } else {
                    spec.default_name.to_owned()
                };
                let req = file_dialog_req(spec.command, NativeFileDialogKind::SaveFile, spec.filter_label, spec.extensions, Some(default_file_name));
                match adapter.pick(&req)? {
                    Some(path) => {
                        let path_str = path.to_string_lossy().into_owned();
                        let export_params = Self::build_native_export_params(spec.command, &target_sheet_id, &path, &path_str, params);
                        let mut export_outcome = self.window_mut(window_id)?.execute_and_journal(spec.command, export_params)?;
                        if self.window(window_id)?.app().canvas_dialogs.export_figure.open_folder_after_export
                            && matches!(
                                spec.command,
                                "export.svg"
                                    | "graph.exportSvg"
                                    | "export.pdf"
                                    | "graph.exportPdf"
                                    | "export.png"
                                    | "graph.exportPng"
                                    | "export.tiff"
                                    | "export.jpg"
                                    | "graph.exportEmf"
                                    | "layout.exportEmf"
                            )
                            && let Err(err) = curvebook_platform::reveal_in_file_manager(&path)
                        {
                            export_outcome
                                .warnings
                                .push(format!("Exported `{}` successfully, but could not reveal it in the file manager: {err}", path.display()));
                        }
                        Self::completed_file_dialog_outcome_with_warnings(window_id, spec.command, &path, &export_outcome.warnings)
                    }
                    None => Self::cancelled_file_dialog_outcome(window_id, spec.command),
                }
            }
        };
        Ok(Some(outcome))
    }

    fn extract_native_export_sheet_hint(params: &Value, allow_result_sheet_id: bool) -> Result<Option<&str>, String> {
        let raw_val = params
            .get("sheet_id")
            .filter(|v| !v.is_null())
            .or_else(|| if allow_result_sheet_id { params.get("result_sheet_id").filter(|v| !v.is_null()) } else { None });
        match raw_val {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.as_str())),
            Some(other) => Err(format!("invalid target sheet identifier `{other}`: expected string")),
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

    fn allowed_native_export_keys(command: &str) -> &'static [&'static str] {
        match command {
            "export.svg" | "graph.exportSvg" => {
                &["pretty", "include_xml_declaration", "include_metadata", "embed_fonts", "precision", "outline_text", "transparent_bg"]
            }
            "export.pdf" | "graph.exportPdf" => &["color_space", "compress_streams", "title", "outline_text", "sheet_ids"],
            "export.png" | "graph.exportPng" => &["width_px", "height_px", "dpi", "transparent_bg", "grayscale"],
            "export.tiff" => &["width_px", "height_px", "dpi", "compression", "transparent_bg", "grayscale"],
            "export.jpg" => &["width_px", "height_px", "dpi", "quality", "grayscale"],
            "table.exportCsv" => &["delimiter", "decimal_separator"],
            "analysis.exportJson" => &["pretty"],
            "analysis.exportCsv" => &["tab_id", "tab_index", "delimiter", "decimal_separator"],
            _ => &[],
        }
    }

    fn build_native_export_params(
        command: &str,
        target_sheet_id: &curvebook_doc::SheetId,
        path: &std::path::Path,
        path_str: &str,
        caller_params: &Value,
    ) -> Value {
        let mut map = serde_json::Map::new();
        if command == "result.generateReport" {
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
            map.insert(String::from("result_sheet_id"), Value::String(target_sheet_id.as_str().to_owned()));
            map.insert(String::from("format"), Value::String(report_fmt.to_owned()));
            if let Some(scope) = caller_params.get("scope").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                map.insert(String::from("scope"), Value::String(scope.to_owned()));
            }
            map.insert(String::from("path"), Value::String(path_str.to_owned()));
            return Value::Object(map);
        }

        Self::copy_present_params(&mut map, caller_params, Self::allowed_native_export_keys(command));
        if matches!(command, "table.exportCsv" | "analysis.exportCsv")
            && path.extension().and_then(|e| e.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("tsv"))
        {
            map.insert(String::from("delimiter"), Value::String(String::from("\t")));
        }
        let has_multi_pdf =
            matches!(command, "export.pdf" | "graph.exportPdf") && map.get("sheet_ids").and_then(Value::as_array).is_some_and(|arr| !arr.is_empty());
        if !has_multi_pdf {
            map.insert(String::from("sheet_id"), Value::String(target_sheet_id.as_str().to_owned()));
        }
        map.insert(String::from("path"), Value::String(path_str.to_owned()));
        Value::Object(map)
    }

    /// Save the active window's project to `target_path` with explicit overwrite confirmation
    /// after the user resolves an external-modification conflict prompt (`R30.1`, `CB-179`).
    ///
    /// # Errors
    /// Returns an error if the window is unknown or saving/checkpointing fails.
    pub fn dispatch_native_save_overwrite(&mut self, window_id: DesktopWindowId, target_path: PathBuf) -> Result<DesktopEventOutcome, String> {
        self.execute_native_save_at_path(window_id, "project.save", target_path, true)
    }

    fn execute_native_save_with_adapter(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        force_dialog: bool,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, String> {
        let existing_path = self.window(window_id).ok().and_then(|win| win.app().session().file_path().map(Path::to_path_buf));
        let target_path = if !force_dialog && let Some(path) = existing_path {
            path
        } else {
            let req = file_dialog_req(
                command_id,
                NativeFileDialogKind::SaveFile,
                "CurveBook Project",
                &["curvebook"],
                Some(String::from("untitled.curvebook")),
            );
            match adapter.pick(&req)? {
                Some(path) => path,
                None => return Ok(Self::cancelled_file_dialog_outcome(window_id, command_id)),
            }
        };
        self.execute_native_save_at_path(window_id, command_id, target_path, false)
    }

    fn execute_native_save_at_path(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        target_path: PathBuf,
        allow_overwrite: bool,
    ) -> Result<DesktopEventOutcome, String> {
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
        if let Err(err) = save_res {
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
                        Some(json!({
                            "conflict_kind": kind_slug,
                            "path": path_str,
                            "message": err.message(),
                        })),
                    ));
                }
            }
            return Err(err.to_string());
        }
        let final_path = win.app().session().file_path().map_or_else(|| target_path.clone(), Path::to_path_buf);
        let final_path_str = final_path.to_string_lossy().into_owned();
        win.app_mut().session_mut().set_file_path(Some(final_path), true);
        win.app_mut().record_recent_file(&final_path_str);
        win.dirty_commands.clear();
        win.recovered_unsaved_checkpoint = false;
        win.checkpoint_recovery_journal()?;
        self.notify_preferences_changed(window_id);
        Ok(Self::completed_file_dialog_outcome(window_id, command_id, &target_path))
    }

    fn completed_file_dialog_outcome(window_id: DesktopWindowId, command_id: &str, path: &Path) -> DesktopEventOutcome {
        Self::completed_file_dialog_outcome_with_warnings(window_id, command_id, path, &[])
    }

    fn dispatch_interchange_export_open(
        &mut self,
        window_id: DesktopWindowId,
        kind: InterchangeExportKind,
        win_locale: &str,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, String> {
        if self.window(window_id)?.app().has_open_modal() {
            return Err(String::from(kind.blocked_error()));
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

    fn dispatch_interchange_export_direct(
        &mut self,
        window_id: DesktopWindowId,
        kind: InterchangeExportKind,
        win_locale: &str,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, String> {
        let win_app = self.window(window_id)?.app();
        if win_app.has_open_modal() && !kind.is_own_confirm_dialog(&win_app.canvas_dialogs.active_dialog) {
            return Err(String::from(kind.blocked_error()));
        }
        self.execute_native_interchange_export_with_adapter(window_id, kind, win_locale, adapter)
    }

    fn execute_native_interchange_export_with_adapter(
        &mut self,
        window_id: DesktopWindowId,
        kind: InterchangeExportKind,
        win_locale: &str,
        adapter: &dyn NativeFileDialogAdapter,
    ) -> Result<DesktopEventOutcome, String> {
        let cmd = kind.export_command();
        let req = file_dialog_req(
            cmd,
            NativeFileDialogKind::SaveFile,
            tr(win_locale, kind.filter_key()),
            &[kind.extension()],
            Some(String::from(kind.default_file_name())),
        );
        let Some(path) = adapter.pick(&req)? else {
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

    fn completed_file_dialog_outcome_with_warnings(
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

    fn cancelled_file_dialog_outcome(window_id: DesktopWindowId, command_id: &str) -> DesktopEventOutcome {
        DesktopEventOutcome::command(window_id, format!("native_file_dialog.cancelled:{command_id}"), command_id, None)
    }

    /// Write one delimited file per data table into the batch folder (Export All Data Tables, `R10.29`).
    ///
    /// With no `policy`, nothing is written when any planned file already exists in the folder:
    /// the batch is held on the window and the existing-files prompt opens instead, so a repeat
    /// export never silently replaces earlier files.
    fn export_all_tables_to_dir(
        &mut self,
        window_id: DesktopWindowId,
        mut batch: PendingAllTablesExport,
        policy: Option<ExistingExportFilePolicy>,
    ) -> Result<DesktopEventOutcome, String> {
        const COMMAND_ID: &str = "ui.export.allTablesCsv";
        let dir = self.validate_host_path_for_window(Some(window_id), &batch.dir)?;
        batch.dir = dir.clone();
        let win = self.window_mut(window_id)?;
        let sheets: Vec<(SheetId, String)> = win.app().document().data_sheets.iter().map(|ds| (ds.id.clone(), ds.title.clone())).collect();
        if sheets.is_empty() {
            return Err(String::from("no data tables available to export"));
        }
        std::fs::create_dir_all(&dir).map_err(|err| format!("failed to prepare export folder `{}`: {err}", dir.display()))?;
        let ext = if batch.delimiter == "\t" { "tsv" } else { "csv" };
        let planned = plan_all_tables_export_paths(&dir, sheets, ext, policy == Some(ExistingExportFilePolicy::KeepBoth));

        if policy.is_none() {
            let existing_files: Vec<String> = planned
                .iter()
                .filter(|(_, path)| export_path_is_occupied(path))
                .map(|(_, path)| path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |name| name.to_string_lossy().into_owned()))
                .collect();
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
        let mut staged_entries: Vec<(PathBuf, Vec<u8>)> = Vec::with_capacity(planned.len());
        for (sheet_id, file_path) in planned {
            let outcome =
                win.execute_typed_and_journal(curvebook_engine::EngineCommand::TableExportCsv(curvebook_engine::cmd::table::ExportCsvParams {
                    sheet_id: sheet_id.as_str().to_owned(),
                    path: None,
                    delimiter: Some(batch.delimiter.clone()),
                    decimal_separator: Some(batch.decimal_separator.clone()),
                    neutralize_formulas: None,
                }))?;
            let csv_text = outcome
                .payload
                .get("csv")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("table `{}` export did not produce CSV payload", sheet_id.as_str()))?;
            staged_entries.push((file_path, csv_text.as_bytes().to_vec()));
        }
        let report = write_staged_export_batch_with_hook(&dir, &staged_entries, |_| Ok(()))?;
        let count = report.exported_files.len();
        let mut payload = json!({
            "path": dir.to_string_lossy(),
            "exported_files": report.exported_files,
            "count": count,
            "leftover_files": report.leftover_files,
        });
        if !report.leftover_files.is_empty()
            && let Some(obj) = payload.as_object_mut()
        {
            obj.insert(String::from("warnings"), json!(report.leftover_files));
        }
        Ok(DesktopEventOutcome::command(window_id, format!("native_file_dialog.completed:{COMMAND_ID}"), COMMAND_ID, Some(payload)))
    }

    /// Finish or drop the Export All Data Tables batch held at the existing-files prompt.
    ///
    /// `choice` is `replace`, `keep_both`, or `cancel`. The folder comes from the held batch, never
    /// from the caller, so this path cannot be used to write into a folder the user did not pick.
    fn resume_all_tables_export(&mut self, window_id: DesktopWindowId, choice: &str) -> Result<DesktopEventOutcome, String> {
        const COMMAND_ID: &str = "ui.export.allTablesCsv";
        let policy = match choice {
            "replace" => Some(ExistingExportFilePolicy::Replace),
            "keep_both" => Some(ExistingExportFilePolicy::KeepBoth),
            "cancel" => None,
            other => return Err(format!("unknown `on_existing` choice `{other}`; expected `replace`, `keep_both`, or `cancel`")),
        };
        let pending = self.window_mut(window_id)?.pending_all_tables_export.take();
        let Some(policy) = policy else {
            return Ok(Self::cancelled_file_dialog_outcome(window_id, COMMAND_ID));
        };
        let Some(batch) = pending else {
            return Err(String::from("no Export All Data Tables batch is waiting for a decision about existing files"));
        };
        self.export_all_tables_to_dir(window_id, batch, Some(policy))
    }

    fn sync_preferences_from_window(&mut self, source_id: DesktopWindowId) {
        let Some((locale, theme_mode, ui_scale, shortcuts, desc_default, workspace_layout, recent_items, compact_toolbar)) =
            self.windows.get(&source_id).map(|w| {
                (
                    w.app.locale.clone(),
                    w.app.theme.mode,
                    w.app.ui_scale(),
                    w.app.shortcuts.clone(),
                    w.app.saved_descriptive_default().cloned(),
                    w.app.workspace_layout_preferences(),
                    w.app.recent_items().clone(),
                    w.app.compact_toolbar,
                )
            })
        else {
            return;
        };
        for (&win_id, win) in &mut self.windows {
            if win_id == source_id {
                continue;
            }
            if win.app.locale != locale {
                let _ = win.app.set_locale(normalize_beta_gui_locale(&locale));
            }
            if win.app.theme.mode != theme_mode {
                win.app.set_theme_mode(theme_mode);
            }
            if (win.app.ui_scale() - ui_scale).abs() > 0.001 {
                let _ = win.app.set_ui_scale(ui_scale);
            }
            if win.app.shortcuts != shortcuts {
                win.app.shortcuts = shortcuts.clone();
            }
            if win.app.saved_descriptive_default() != desc_default.as_ref() {
                win.app.set_saved_descriptive_default(desc_default.clone());
            }
            if win.app.workspace_layout_preferences().fingerprint() != workspace_layout.fingerprint() {
                win.app.apply_workspace_layout_preferences(workspace_layout);
            }
            if win.app.recent_items() != &recent_items {
                win.app.set_recent_items(recent_items.clone());
            }
            if win.app.compact_toolbar != compact_toolbar {
                win.app.compact_toolbar = compact_toolbar;
            }
            win.app.sync_views();
        }
    }

    fn persist_window_preferences(&mut self, window_id: DesktopWindowId) {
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
    pub fn focus_window(&mut self, window_id: DesktopWindowId) -> Result<bool, String> {
        let changed = self.focused_window != Some(window_id);
        let _ = self.handle_window_focused(window_id)?;
        Ok(changed)
    }

    /// Close all clean windows or prompt on the first dirty window (`preferred_window` first if dirty).
    ///
    /// Returns [`CloseDisposition::Closed`] once every open window has closed cleanly.
    ///
    /// # Errors
    /// Returns an error if closing a window fails.
    pub fn request_app_quit(&mut self, preferred_window: Option<DesktopWindowId>, force: bool) -> Result<DesktopEventOutcome, String> {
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
    pub fn window(&self, window_id: DesktopWindowId) -> Result<&DesktopWindowSession, String> {
        self.windows.get(&window_id).ok_or_else(|| format!("unknown desktop window `{window_id}`"))
    }

    /// Mutable reference to an open window session.
    ///
    /// # Errors
    /// Returns an error if `window_id` is not open.
    pub fn window_mut(&mut self, window_id: DesktopWindowId) -> Result<&mut DesktopWindowSession, String> {
        self.windows.get_mut(&window_id).ok_or_else(|| format!("unknown desktop window `{window_id}`"))
    }

    /// Immutable reference to the currently focused window, if any.
    #[must_use]
    pub fn focused_window(&self) -> Option<&DesktopWindowSession> {
        self.focused_window.and_then(|id| self.windows.get(&id))
    }

    /// Last plain/TSV/SVG text copied via [`DesktopHostEvent::ClipboardCopy`].
    #[must_use]
    pub fn clipboard_text(&self) -> Option<&str> {
        self.clipboard_text.as_deref()
    }

    /// Last multi-flavor [`ClipboardBundle`] built from a graph/layout [`DesktopHostEvent::ClipboardCopy`].
    #[must_use]
    pub fn clipboard_bundle(&self) -> Option<&ClipboardBundle> {
        self.clipboard_bundle.as_ref()
    }

    /// Return the ID of an already-open window whose active project path refers to the same file
    /// as `path`, if any (`R30.1`, `CB-179`).
    #[must_use]
    pub fn find_open_window_for_path(&self, path: &Path) -> Option<DesktopWindowId> {
        self.windows.iter().find_map(|(&id, win)| {
            win.app().session().file_path().filter(|open_path| curvebook_platform::paths_refer_to_same_file(open_path, path)).map(|_| id)
        })
    }

    /// Open a new desktop window with an optional initial project/template/CSV file.
    ///
    /// If `initial_file` is already open in an existing window, focuses and returns that window
    /// instead of opening a duplicate editor on the same file (`R30.1`, `CB-179`).
    ///
    /// # Errors
    /// Returns an error if loading `initial_file` or initializing crash recovery fails.
    pub fn open_window(&mut self, initial_file: Option<PathBuf>, viewport: ViewportMetrics) -> Result<DesktopWindowId, String> {
        let files: Vec<PathBuf> = match initial_file {
            Some(path) => {
                let validated = validate_path_with_policy(&self.config.path_policy, &path)?;
                if let Some(existing_id) = self.find_open_window_for_path(&validated) {
                    self.focused_window = Some(existing_id);
                    return Ok(existing_id);
                }
                vec![validated]
            }
            None => Vec::new(),
        };
        let (session, startup_warnings) = open_document_from_files_with_warnings(&files)?;
        let attach_recovery = self.config.recovery_root.is_some();
        let id = self.open_window_with_session(session, viewport, attach_recovery)?;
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

    /// Open a new desktop window wrapping a pre-constructed [`Session`].
    ///
    /// # Errors
    /// Returns an error if theme/locale configuration or crash-recovery attachment fails.
    pub fn open_window_with_session(
        &mut self,
        session: Session,
        viewport: ViewportMetrics,
        attach_recovery: bool,
    ) -> Result<DesktopWindowId, String> {
        self.open_window_internal(session, None, viewport, attach_recovery, current_epoch_ms())
    }

    /// Open a new desktop window wrapping a pre-constructed [`Session`] and an already-opened
    /// [`CrashRecoveryJournal`] (for example single-instance startup recovery).
    ///
    /// # Errors
    /// Returns an error if theme/locale configuration fails.
    pub fn open_window_with_recovery(
        &mut self,
        session: Session,
        viewport: ViewportMetrics,
        recovery_dir: PathBuf,
        journal: CrashRecoveryJournal<DirectoryJournalBackend>,
        report: Option<RecoveryReport>,
    ) -> Result<DesktopWindowId, String> {
        let id = DesktopWindowId(self.next_window_id);
        self.install_window_session(id, session, viewport, Some((recovery_dir, journal, report)))
    }

    /// Re-open and crash-recover a window directly from an abandoned journal directory `recovery_dir`.
    ///
    /// # Errors
    /// Returns an error if lease recovery or WAL replay fails.
    pub fn recover_window_from_dir(
        &mut self,
        recovery_dir: PathBuf,
        viewport: ViewportMetrics,
        now_epoch_ms: u64,
    ) -> Result<DesktopWindowId, String> {
        let id = DesktopWindowId(self.next_window_id);
        let owner_id = recovery_owner_for_window(id);
        std::fs::create_dir_all(&recovery_dir).map_err(|err| format!("failed to access recovery dir `{}`: {err}", recovery_dir.display()))?;
        let (session, journal, report) =
            open_dir_with_policy_safe_recovery(&recovery_dir, owner_id, DEFAULT_RECOVERY_LOCK_TTL_MS, now_epoch_ms, &self.config.path_policy)
                .map_err(|err| format!("failed to recover journal in `{}`: {err}", recovery_dir.display()))?;
        self.install_window_session(id, session, viewport, Some((recovery_dir, journal, Some(report))))
    }

    /// Scan `config.recovery_root` for stale crashed journals (`win-*`, `instance-*`, or an
    /// unopened root) and reopen each one into its own recovered desktop window.
    ///
    /// Active leases owned by live concurrent instances are never evicted or cross-replayed, and
    /// stale directories concurrently claimed by another launching instance are skipped cleanly (`R30.7`).
    /// Damaged recovery directories are preserved untouched and reported in the returned failure list
    /// so they never abort startup or hide other windows' recovered work (`CB-257`).
    #[must_use]
    pub fn recover_stale_journals_with_failures(&mut self, viewport: ViewportMetrics, now_epoch_ms: u64) -> (Vec<DesktopWindowId>, Vec<String>) {
        let Some(root) = self.config.recovery_root.clone() else {
            return (Vec::new(), Vec::new());
        };
        let mut open_dirs: Vec<PathBuf> = self.windows.values().filter_map(|win| win.recovery_dir.clone()).collect();
        let candidates = scan_recovery_root(&root, now_epoch_ms).stale_crash_dirs;

        let mut recovered_ids = Vec::new();
        let mut failures = Vec::new();
        for dir in candidates {
            if paths_contain_equivalent(&open_dirs, &dir) {
                continue;
            }
            match self.recover_window_from_dir(dir.clone(), viewport, now_epoch_ms) {
                Ok(win_id) => {
                    open_dirs.push(dir);
                    recovered_ids.push(win_id);
                }
                Err(err) if is_recovery_lease_contention_message(&err) => {
                    // Another concurrent instance claimed this stale journal between scan and open.
                    continue;
                }
                Err(err) => {
                    // Preserve the failing recovery directory and continue scanning remaining
                    // journals so one damaged snapshot never blocks startup or hides other
                    // windows' recovered work (CB-257).
                    failures.push(err);
                }
            }
        }
        (recovered_ids, failures)
    }

    /// Scan `config.recovery_root` for stale crashed journals (`win-*`, `instance-*`, or an
    /// unopened root) and reopen each one into its own recovered desktop window.
    ///
    /// Any damaged recovery directories are preserved and surfaced as warnings on the focused (or
    /// first) window rather than aborting startup (`CB-257`).
    ///
    /// # Errors
    /// Retained as `Result` for API compatibility; damaged recovery directories are reported as
    /// non-fatal warnings rather than returning `Err`.
    pub fn recover_stale_journals(&mut self, viewport: ViewportMetrics, now_epoch_ms: u64) -> Result<Vec<DesktopWindowId>, String> {
        let (recovered_ids, failures) = self.recover_stale_journals_with_failures(viewport, now_epoch_ms);
        if !failures.is_empty()
            && let Some(target_id) = self.focused_window_id().or_else(|| self.window_ids().first().copied())
        {
            let root_path = self.config.recovery_root.clone().unwrap_or_else(|| PathBuf::from("recovery"));
            if let Ok(win) = self.window_mut(target_id) {
                let import_warnings: Vec<curvebook_format::ImportWarning> = failures
                    .into_iter()
                    .map(|msg| {
                        curvebook_format::ImportWarning::new(
                            curvebook_format::ImportWarningKind::MissingMetadata,
                            "recovery",
                            format_recovery_failure_warning(&msg),
                        )
                    })
                    .collect();
                Self::record_loaded_project_import_warnings(win.app_mut(), &root_path, Some("recovery.scan"), &import_warnings);
            }
        }
        Ok(recovered_ids)
    }

    fn open_window_internal(
        &mut self,
        session: Session,
        explicit_recovery_dir: Option<PathBuf>,
        viewport: ViewportMetrics,
        attach_recovery: bool,
        now_epoch_ms: u64,
    ) -> Result<DesktopWindowId, String> {
        let id = DesktopWindowId(self.next_window_id);
        let recovery = if attach_recovery {
            if let Some(dir) = explicit_recovery_dir.or_else(|| self.config.recovery_root.clone()) {
                let has_doc = session_has_document(&session);
                let journal_dir = self.choose_window_journal_dir(&dir, id, has_doc, now_epoch_ms)?;
                let owner_id = recovery_owner_for_window(id);
                if !has_doc {
                    let (final_dir, recovered_session, journal, report, recovery_failure) = match open_dir_with_policy_safe_recovery(
                        &journal_dir,
                        &owner_id,
                        DEFAULT_RECOVERY_LOCK_TTL_MS,
                        now_epoch_ms,
                        &self.config.path_policy,
                    ) {
                        Ok((recovered_session, journal, report)) => (journal_dir.clone(), recovered_session, journal, report, None),
                        Err(err) if is_recovery_lease_contention_message(&err) => {
                            let fallback_dir = allocate_fresh_isolated_journal_dir(&dir, id, now_epoch_ms)?;
                            let (fresh_session, fresh_journal, fresh_report) = open_dir_with_policy_safe_recovery(
                                &fallback_dir,
                                &owner_id,
                                DEFAULT_RECOVERY_LOCK_TTL_MS,
                                now_epoch_ms,
                                &self.config.path_policy,
                            )?;
                            (fallback_dir, fresh_session, fresh_journal, fresh_report, None)
                        }
                        Err(err) => {
                            eprintln!("curvebook recovery warning: {err}");
                            let fallback_dir = allocate_fresh_isolated_journal_dir(&dir, id, now_epoch_ms)?;
                            let (fresh_session, fresh_journal, fresh_report) = open_dir_with_policy_safe_recovery(
                                &fallback_dir,
                                &owner_id,
                                DEFAULT_RECOVERY_LOCK_TTL_MS,
                                now_epoch_ms,
                                &self.config.path_policy,
                            )?;
                            (fallback_dir, fresh_session, fresh_journal, fresh_report, Some(err))
                        }
                    };
                    let win_id = self.install_window_session(id, recovered_session, viewport, Some((final_dir, journal, Some(report))))?;
                    if let Some(err) = recovery_failure
                        && let Ok(win) = self.window_mut(win_id)
                    {
                        let warning = curvebook_format::ImportWarning::new(
                            curvebook_format::ImportWarningKind::MissingMetadata,
                            "recovery",
                            format_recovery_failure_warning(&err),
                        );
                        Self::record_loaded_project_import_warnings(win.app_mut(), &journal_dir, Some("recovery.scan"), &[warning]);
                    }
                    return Ok(win_id);
                }
                let (final_dir, final_journal) =
                    open_fresh_journal_for_seeded_session(&dir, &journal_dir, id, &owner_id, DEFAULT_RECOVERY_LOCK_TTL_MS, now_epoch_ms, &session)?;
                return self.install_window_session(id, session, viewport, Some((final_dir, final_journal, None)));
            }
            None
        } else {
            None
        };
        self.install_window_session(id, session, viewport, recovery)
    }

    fn choose_window_journal_dir(&self, root: &Path, id: DesktopWindowId, has_doc: bool, now_epoch_ms: u64) -> Result<PathBuf, String> {
        let candidate = claim_isolated_journal_dir(root, self.config.new_instance, id, now_epoch_ms)?;
        let already_open = self.windows.values().any(|win| win.recovery_dir.as_deref().is_some_and(|p| paths_equal(p, &candidate)));
        let preserve_existing_crash = has_doc && dir_has_unrecovered_crash(&candidate, now_epoch_ms);
        let active_lease = dir_has_active_lease(&candidate, now_epoch_ms);
        if already_open || preserve_existing_crash || active_lease {
            return allocate_fresh_isolated_journal_dir(root, id, now_epoch_ms);
        }
        Ok(candidate)
    }

    fn refresh_concurrent_open_notice(&mut self, window_id: DesktopWindowId) {
        let Some(root) = self.config.recovery_root.clone() else {
            if let Some(win) = self.windows.get_mut(&window_id) {
                win.concurrent_open_notice = None;
                win.concurrent_open_remediation = None;
            }
            return;
        };
        let (doc_path, exclude_dir) = match self.windows.get(&window_id) {
            Some(win) => (win.app.session().file_path().map(Path::to_path_buf), win.recovery_dir.clone()),
            None => return,
        };
        let Some(doc_path) = doc_path else {
            if let Some(win) = self.windows.get_mut(&window_id) {
                win.concurrent_open_notice = None;
                win.concurrent_open_remediation = None;
            }
            return;
        };
        let active_others = find_concurrent_document_leases(&root, &doc_path, exclude_dir.as_deref(), current_epoch_ms());
        if let Some(win) = self.windows.get_mut(&window_id) {
            if active_others.is_empty() {
                win.concurrent_open_notice = None;
                win.concurrent_open_remediation = None;
            } else {
                let (message, remediation) = format_concurrent_open_notice(&doc_path, &active_others);
                win.concurrent_open_notice = Some(message.clone());
                win.concurrent_open_remediation = Some(remediation.clone());
                win.app.canvas_dialogs.publish_notice(curvebook_ui_egui::NoticeSeverity::Warning, message, Some(remediation), None);
            }
        }
    }

    fn install_window_session(
        &mut self,
        id: DesktopWindowId,
        session: Session,
        viewport: ViewportMetrics,
        recovery: Option<(PathBuf, CrashRecoveryJournal<DirectoryJournalBackend>, Option<RecoveryReport>)>,
    ) -> Result<DesktopWindowId, String> {
        let effective_viewport = if viewport.logical_width > 0.0 && viewport.logical_height > 0.0 { viewport } else { self.config.initial_viewport };

        let mut app = UiApp::from_session(session);
        if let Some(opener) = self.url_opener.as_ref() {
            app.set_url_opener(Arc::clone(opener));
        }
        app.set_live_os_print_dialog(self.allow_live_os_print_dialog);
        // Hydrate persisted user preferences on every new window, then inherit any live
        // in-session tweaks from the active sibling window so closing a secondary window never
        // overwrites preferences.json with factory defaults (`AUD-06-04`).
        if let Some(hook) = self.preferences_init_hook.as_mut() {
            (hook.0)(&mut app);
        }
        if let Some(donor) = self.focused_window.and_then(|fid| self.windows.get(&fid)).or_else(|| self.windows.values().next()) {
            let _ = app.set_locale(normalize_beta_gui_locale(&donor.app.locale));
            app.set_theme_mode(donor.app.theme.mode);
            let _ = app.set_ui_scale(donor.app.ui_scale());
            app.shortcuts = donor.app.shortcuts.clone();
            app.set_saved_descriptive_default(donor.app.saved_descriptive_default().cloned());
            app.apply_workspace_layout_preferences(donor.app.workspace_layout_preferences());
            app.set_recent_items(donor.app.recent_items().clone());
            app.compact_toolbar = donor.app.compact_toolbar;
        }
        if let Err(err) = configure_app_overrides(&mut app, &self.config) {
            if let Some((_, journal, _)) = recovery {
                abort_journal_lease_best_effort(journal);
            }
            return Err(err);
        }
        self.next_window_id = self.next_window_id.saturating_add(1);

        let (recovery_dir, recovery_journal, recovered_from_crash, recovery_warnings, recovered_cmds) = match recovery {
            Some((dir, journal, report_opt)) => {
                let recovered = report_opt.as_ref().is_some_and(|r| {
                    r.recovered_from_stale_lock.is_some()
                        || !r.recovered_commands.is_empty()
                        || r.total_discarded_corrupt_lines() > 0
                        || !r.warnings.is_empty()
                });
                let warnings = report_opt.as_ref().map(|r| r.warnings.clone()).unwrap_or_default();
                let cmds: Vec<String> = report_opt
                    .as_ref()
                    .map(|r| r.recovered_commands.iter().filter_map(|v| v.get("command_id").and_then(Value::as_str).map(ToOwned::to_owned)).collect())
                    .unwrap_or_default();
                (Some(dir), Some(journal.map_backend(BoxedJournalBackend::new)), recovered, warnings, cmds)
            }
            None => (None, None, false, Vec::new(), Vec::new()),
        };

        for win in self.windows.values_mut() {
            win.focused = false;
        }
        self.focused_window = Some(id);

        let recovered_unsaved_checkpoint = recovered_from_crash && session_has_document(app.session()) && app.session().file_path().is_none();

        let mut win = DesktopWindowSession {
            id,
            app,
            viewport: effective_viewport,
            focused: true,
            in_window_menus: self.config.in_window_menus,
            active_menu_key: None,
            chrome_dispatched_actions: Vec::new(),
            dirty_commands: recovered_cmds,
            recovery_dir,
            recovery_journal,
            recovered_from_crash,
            recovered_unsaved_checkpoint,
            recovery_warnings,
            concurrent_open_notice: None,
            concurrent_open_remediation: None,
            hovered_files: Vec::new(),
            last_frame: None,
            pending_all_tables_export: None,
        };
        win.sync_journal_document_path();
        self.windows.insert(id, win);
        self.refresh_concurrent_open_notice(id);
        Ok(id)
    }

    /// Force-close all open windows and finalize any attached crash-recovery journals cleanly.
    ///
    /// # Errors
    /// Returns an error if closing any window's recovery journal fails.
    pub fn close_all_force(&mut self) -> Result<(), String> {
        let ids: Vec<DesktopWindowId> = self.windows.keys().copied().collect();
        let mut errors = Vec::new();
        for id in ids {
            self.persist_window_preferences(id);
            if let Err(err) = self.handle_window_close_requested(id, true) {
                errors.push(format!("window {id}: {err}"));
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
    }

    /// Dispatch a single [`DesktopHostEvent`] into the multi-window desktop host state machine.
    ///
    /// # Errors
    /// Returns an error if the target window is unknown or a triggered engine/UI operation fails.
    pub fn dispatch(&mut self, event: DesktopHostEvent) -> Result<DesktopEventOutcome, String> {
        match event {
            DesktopHostEvent::WindowOpened { initial_file, viewport } => self.handle_window_opened(initial_file, viewport),
            DesktopHostEvent::WindowCloseRequested { window_id, force } => {
                self.persist_window_preferences(window_id);
                self.handle_window_close_requested(window_id, force)
            }
            DesktopHostEvent::WindowFocused { window_id } => self.handle_window_focused(window_id),
            DesktopHostEvent::Resized { window_id, width_px, height_px } => self.handle_resized(window_id, width_px, height_px),
            DesktopHostEvent::ScaleFactorChanged { window_id, scale_factor } => self.handle_scale_factor_changed(window_id, scale_factor),
            DesktopHostEvent::FileHovered { window_id, paths } => self.handle_file_hovered(window_id, paths),
            DesktopHostEvent::FileHoverCancelled { window_id } => self.handle_file_hover_cancelled(window_id),
            DesktopHostEvent::FileDropped { window_id, path } => self.handle_file_dropped(window_id, path),
            DesktopHostEvent::MenuAction { window_id, command_id } => self.handle_menu_action(window_id, command_id),
            DesktopHostEvent::ClipboardCopy { window_id } => self.handle_clipboard_copy(window_id),
            DesktopHostEvent::ClipboardPaste { window_id, text_override } => self.handle_clipboard_paste(window_id, text_override),
            DesktopHostEvent::AnimationTick { dt_sec } => self.handle_animation_tick(dt_sec),
            DesktopHostEvent::RedrawRequested { window_id } => self.handle_redraw_requested(window_id),
        }
    }

    /// Deterministically replay a newline-delimited JSONL script of [`DesktopHostEvent`] lines.
    ///
    /// Blank lines and `#` / `//` comment lines are skipped cleanly.
    ///
    /// # Errors
    /// Returns an error naming the 1-based line number if parsing or dispatching any event fails.
    pub fn run_event_script_jsonl(&mut self, jsonl: &str) -> Result<Vec<DesktopEventOutcome>, String> {
        let mut outcomes = Vec::new();
        for (idx, raw_line) in jsonl.lines().enumerate() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
                continue;
            }
            let event: DesktopHostEvent =
                serde_json::from_str(trimmed).map_err(|err| format!("event script JSON error on line {}: {err}", idx.saturating_add(1)))?;
            let outcome = self.dispatch(event).map_err(|err| format!("event script error on line {}: {err}", idx.saturating_add(1)))?;
            outcomes.push(outcome);
        }
        Ok(outcomes)
    }

    fn handle_window_opened(&mut self, initial_file: Option<PathBuf>, viewport: ViewportMetrics) -> Result<DesktopEventOutcome, String> {
        let id = self.open_window(initial_file, viewport)?;
        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from("window.opened"),
            window_id: Some(id),
            opened_window_id: Some(id),
            ..Default::default()
        })
    }

    fn handle_window_close_requested(&mut self, window_id: DesktopWindowId, force: bool) -> Result<DesktopEventOutcome, String> {
        let prompt = {
            let win = self.window(window_id)?;
            if !force && win.has_unsaved_changes() {
                let dirty_commands = if win.dirty_commands.is_empty() { vec![String::from("unsaved.edits")] } else { win.dirty_commands.clone() };
                Some(CloseDisposition::PromptUnsaved { window_id, dirty_commands })
            } else {
                None
            }
        };

        if let Some(disp) = prompt {
            return Ok(DesktopEventOutcome {
                handled: true,
                action: String::from("window.close_prompt_unsaved"),
                window_id: Some(window_id),
                close_disposition: Some(disp),
                ..Default::default()
            });
        }

        let close_res = if let Some(mut removed) = self.windows.remove(&window_id) { removed.close_journal_cleanly() } else { Ok(()) };
        if self.focused_window == Some(window_id) {
            self.focused_window = self.windows.keys().next_back().copied();
            if let Some(next_id) = self.focused_window
                && let Some(next_win) = self.windows.get_mut(&next_id)
            {
                next_win.focused = true;
            }
        }
        close_res?;
        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from("window.closed"),
            window_id: Some(window_id),
            close_disposition: Some(CloseDisposition::Closed),
            ..Default::default()
        })
    }

    fn handle_window_focused(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, String> {
        if !self.windows.contains_key(&window_id) {
            return Err(format!("unknown desktop window `{window_id}`"));
        }
        for (id, win) in &mut self.windows {
            win.focused = *id == window_id;
        }
        self.focused_window = Some(window_id);
        Ok(DesktopEventOutcome::window_action(true, window_id, "window.focused"))
    }

    fn handle_resized(&mut self, window_id: DesktopWindowId, width_px: u32, height_px: u32) -> Result<DesktopEventOutcome, String> {
        let win = self.window_mut(window_id)?;
        if width_px == 0 || height_px == 0 {
            return Ok(DesktopEventOutcome::window_action(false, window_id, "window.resize_ignored_zero"));
        }
        let scale = win.viewport.clamped_scale_factor();
        win.viewport = ViewportMetrics::from_physical(width_px, height_px, scale);
        Ok(DesktopEventOutcome::window_action(true, window_id, "window.resized"))
    }

    fn handle_scale_factor_changed(&mut self, window_id: DesktopWindowId, scale_factor: f32) -> Result<DesktopEventOutcome, String> {
        let win = self.window_mut(window_id)?;
        let scale = f64::from(scale_factor);
        if !scale.is_finite() || scale <= 0.0 {
            return Ok(DesktopEventOutcome::window_action(false, window_id, "window.scale_factor_ignored"));
        }
        win.viewport = ViewportMetrics::new(win.viewport.logical_width, win.viewport.logical_height, scale);
        Ok(DesktopEventOutcome::window_action(true, window_id, "window.scale_factor_changed"))
    }

    fn handle_file_hovered(&mut self, window_id: DesktopWindowId, paths: Vec<PathBuf>) -> Result<DesktopEventOutcome, String> {
        let win = self.window_mut(window_id)?;
        win.hovered_files = paths;
        Ok(DesktopEventOutcome::window_action(true, window_id, "file.hovered"))
    }

    fn handle_file_hover_cancelled(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, String> {
        let win = self.window_mut(window_id)?;
        win.hovered_files.clear();
        Ok(DesktopEventOutcome::window_action(true, window_id, "file.hover_cancelled"))
    }

    /// Handle an OS file drop onto `window_id`.
    ///
    /// Rejects drops while any modal dialog is active (`GAP-07-04`). When `--new-instance` is
    /// requested, opens interchange files directly in a new window (`GAP-07-03`); otherwise
    /// `.prism`, `.pzfx`, and `.xlsx` drops onto a window whose document has sheets or unsaved
    /// changes open the same replace-or-merge-or-new-window prompt as File › Import (see
    /// [`open_import_mode_prompt_if_needed`]); every other drop goes through [`Self::open_path_in_window`].
    fn handle_file_dropped(&mut self, window_id: DesktopWindowId, path: PathBuf) -> Result<DesktopEventOutcome, String> {
        {
            let win = self.window_mut(window_id)?;
            win.hovered_files.clear();
            if win.app().has_open_modal() {
                return Err(String::from("cannot drop files while a dialog is open; close or finish the current dialog first"));
            }
        }
        let resolved_path = self.validate_host_path_for_window(Some(window_id), &path)?;
        if !is_unpacked_project_target(&resolved_path) && curvebook_ui_egui::SpreadsheetFileKind::from_path(&resolved_path).is_some() {
            return self.handle_spreadsheet_import_request(
                window_id,
                curvebook_ui_egui::SpreadsheetImportRequest::for_path(
                    resolved_path.to_string_lossy().into_owned(),
                    curvebook_ui_egui::SpreadsheetImportTrigger::FileDrop,
                ),
            );
        }
        if !self.config.new_instance
            && let Some(command_id) = drop_import_mode_command_for_path(&resolved_path)
        {
            let win = self.window_mut(window_id)?;
            match open_import_mode_prompt_if_needed(win, command_id, &resolved_path) {
                ImportModePrompt::Opened => {
                    return Ok(DesktopEventOutcome::command(
                        window_id,
                        format!("file.dropped_confirm_import_mode:{command_id}"),
                        command_id,
                        Some(json!({ "path": resolved_path.to_string_lossy(), "prompted": true })),
                    ));
                }
                ImportModePrompt::Blocked => return Err(String::from(IMPORT_BLOCKED_BY_DIALOG_MESSAGE)),
                ImportModePrompt::NotNeeded => {}
            }
        }
        self.open_path_in_window(window_id, resolved_path)
    }

    /// Open `path` into `window_id`, opening directly in a new window when `--new-instance` is set
    /// (`GAP-07-03`) or prompting replace/merge/new-window first when `path` is a `.prism`, `.pzfx`,
    /// or `.xlsx` interchange file and the window already has sheets or unsaved changes (`R10.29`).
    fn open_or_prompt_interchange_in_window(&mut self, window_id: DesktopWindowId, path: PathBuf) -> Result<DesktopEventOutcome, String> {
        if self.window(window_id)?.app().has_open_modal() {
            let msg = if interchange_import_command_for_extension(&path).is_some() && !is_unpacked_project_target(&path) {
                IMPORT_BLOCKED_BY_DIALOG_MESSAGE
            } else {
                OPEN_BLOCKED_BY_DIALOG_MESSAGE
            };
            return Err(String::from(msg));
        }
        let resolved_path = self.validate_host_path_for_window(Some(window_id), &path)?;
        if !self.config.new_instance
            && !is_unpacked_project_target(&resolved_path)
            && curvebook_ui_egui::SpreadsheetFileKind::from_path(&resolved_path).is_some()
        {
            return self.handle_spreadsheet_import_request(
                window_id,
                curvebook_ui_egui::SpreadsheetImportRequest::for_path(
                    resolved_path.to_string_lossy().into_owned(),
                    curvebook_ui_egui::SpreadsheetImportTrigger::MenuOrCommand,
                ),
            );
        }
        if !self.config.new_instance
            && let Some(command_id) = interchange_import_command_for_extension(&resolved_path)
            && !is_unpacked_project_target(&resolved_path)
        {
            let win = self.window_mut(window_id)?;
            win.hovered_files.clear();
            match open_import_mode_prompt_if_needed(win, command_id, &resolved_path) {
                ImportModePrompt::Opened => {
                    return Ok(DesktopEventOutcome::command(
                        window_id,
                        format!("native_file_dialog.confirm_import_mode:{command_id}"),
                        command_id,
                        Some(json!({ "path": resolved_path.to_string_lossy(), "prompted": true })),
                    ));
                }
                ImportModePrompt::Blocked => return Err(String::from(IMPORT_BLOCKED_BY_DIALOG_MESSAGE)),
                ImportModePrompt::NotNeeded => {}
            }
        }
        self.open_path_in_window(window_id, resolved_path)
    }

    fn record_loaded_project_import_warnings(
        app: &mut UiApp,
        path: &Path,
        import_command_id: Option<&'static str>,
        import_warnings: &[curvebook_format::ImportWarning],
    ) {
        if let Some(cmd_id) = import_command_id {
            let source_label = path.file_name().and_then(|n| n.to_str()).map_or_else(|| path.to_string_lossy().into_owned(), str::to_owned);
            let mut synthetic = CommandOutcome::mutated(cmd_id, "imported file", json!({ "warnings": import_warnings }));
            synthetic.warnings = import_warnings
                .iter()
                .map(|w| {
                    if w.source.trim().is_empty() {
                        format!("[{:?}] {}", w.kind, w.message)
                    } else {
                        format!("[{:?}] {}: {}", w.kind, w.source, w.message)
                    }
                })
                .collect();
            app.record_import_warnings(cmd_id, &source_label, &synthetic);
        }
    }

    /// Open a `.prism`, `.pzfx`, or `.xlsx` interchange file in a brand-new desktop window from the
    /// `ImportProjectMode` modal without altering the originating window's document or dirty state (`GAP-07-03`).
    fn open_interchange_in_new_window(&mut self, window_id: DesktopWindowId, command_id: &str, path: PathBuf) -> Result<DesktopEventOutcome, String> {
        let resolved_path = self.validate_host_path_for_window(Some(window_id), &path)?;
        let viewport = self.window(window_id)?.viewport;
        let LoadedPathPayload::Project { doc, archive_path, clean_archive, import_warnings, import_command_id } =
            classify_and_load_path(&resolved_path)?
        else {
            return Err(format!("file `{}` did not yield a project document", resolved_path.display()));
        };
        let session = session_from_loaded_project(*doc, archive_path, clean_archive);
        let new_id = self.open_window_with_session(session, viewport, self.config.recovery_root.is_some())?;
        if let Ok(new_win) = self.window_mut(new_id) {
            Self::record_loaded_project_import_warnings(new_win.app_mut(), &resolved_path, import_command_id, &import_warnings);
            new_win.app_mut().record_recent_file(&resolved_path.to_string_lossy());
        }
        self.notify_preferences_changed(new_id);
        if let Ok(orig_win) = self.window_mut(window_id)
            && matches!(orig_win.app().canvas_dialogs.active_dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::ImportProjectMode { .. })
        {
            orig_win.app_mut().canvas_dialogs.close_dialog();
        }
        Ok(DesktopEventOutcome {
            opened_window_id: Some(new_id),
            ..DesktopEventOutcome::command(
                window_id,
                format!("native_file_dialog.opened_new_window:{command_id}"),
                command_id,
                Some(json!({ "path": resolved_path.to_string_lossy(), "new_window": true })),
            )
        })
    }

    /// Open or import `path` into `window_id` without an import-mode prompt: CSV/TSV become a new
    /// table, and projects, templates, and interchange files load in place (or in a new window when
    /// the target has unsaved changes or `new_instance` is set). Used by File › Open (for non-interchange
    /// files or empty windows) and by drops that need no prompt.
    fn find_window_by_file_path(&self, target: &Path) -> Option<DesktopWindowId> {
        let canon_target = std::fs::canonicalize(target).ok();
        self.windows.iter().find_map(|(&id, win)| {
            let open_path = win.app().session().file_path()?;
            if open_path == target || (canon_target.is_some() && std::fs::canonicalize(open_path).ok() == canon_target) { Some(id) } else { None }
        })
    }

    /// Route an OS open-file request (macOS Finder double-click / Open With / Dock drop) for
    /// `path` against `window_id` (`R30.4` / `CB-183`).
    ///
    /// - If another open window already has `path` open, focuses that window without duplicating it.
    /// - If `window_id` is clean and has no blocking modal (and `!force_new_window`), routes through
    ///   the canonical drop/open pipeline (loading `.curvebook`/`.cbtemplate` in place, or prompting
    ///   on `.pzfx`/`.prism`/`.xlsx`/`.csv`/`.tsv` when sheets already exist).
    /// - If `window_id` has unsaved changes, an open blocking modal, or `force_new_window` is set,
    ///   opens project/interchange files in a new window without discarding dirty edits or
    ///   disturbing the open modal, and prompts (`CB-018`) for tabular imports when applicable.
    ///
    /// # Errors
    /// Returns an error if `path` fails policy validation, cannot be loaded, or is a tabular file
    /// opened while a modal dialog is blocking `window_id`.
    pub fn handle_os_open_file(&mut self, window_id: DesktopWindowId, path: PathBuf, force_new_window: bool) -> Result<DesktopEventOutcome, String> {
        let resolved_path = self.validate_host_path_for_window(Some(window_id), &path)?;
        if let Some(existing_id) = self.find_window_by_file_path(&resolved_path) {
            let _ = self.focus_window(existing_id)?;
            return Ok(DesktopEventOutcome::window_action(true, existing_id, "os_open_file.focused_existing"));
        }
        let is_native_project_or_template = is_unpacked_project_target(&resolved_path)
            || resolved_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("curvebook") || ext.eq_ignore_ascii_case("cbtemplate"));
        if is_native_project_or_template {
            return self.open_path_in_window_with_policy(window_id, resolved_path, force_new_window);
        }
        let modal_open = self.window(window_id)?.app().has_open_modal();
        if force_new_window || modal_open {
            let is_delimited = matches!(
                curvebook_ui_egui::SpreadsheetFileKind::from_path(&resolved_path),
                Some(curvebook_ui_egui::SpreadsheetFileKind::Csv | curvebook_ui_egui::SpreadsheetFileKind::Tsv)
            );
            if is_delimited && modal_open {
                return Err(String::from("cannot open tabular file while a dialog is open; close or finish the current dialog first"));
            }
            if !is_delimited {
                return self.open_path_in_window_with_policy(window_id, resolved_path, true);
            }
        }
        self.handle_file_dropped(window_id, resolved_path)
    }

    fn open_path_in_window(&mut self, window_id: DesktopWindowId, path: PathBuf) -> Result<DesktopEventOutcome, String> {
        self.open_path_in_window_with_policy(window_id, path, false)
    }

    fn open_path_in_window_with_policy(
        &mut self,
        window_id: DesktopWindowId,
        path: PathBuf,
        force_new_window: bool,
    ) -> Result<DesktopEventOutcome, String> {
        let path = self.validate_host_path_for_window(Some(window_id), &path)?;
        {
            let win = self.window_mut(window_id)?;
            win.hovered_files.clear();
        }
        if let Some(existing_id) = self.find_open_window_for_path(&path)
            && existing_id != window_id
        {
            self.focused_window = Some(existing_id);
            return Ok(DesktopEventOutcome {
                opened_window_id: Some(existing_id),
                ..DesktopEventOutcome::window_action(true, existing_id, "file.focused_existing_window")
            });
        }
        match classify_and_load_path(&path)? {
            LoadedPathPayload::DelimitedTable { title, is_tsv, .. } => {
                let mut params = json!({
                    "path": path.to_string_lossy(),
                    "title": title,
                    "archetype": "column",
                });
                if is_tsv && let Some(obj) = params.as_object_mut() {
                    obj.insert(String::from("delimiter"), json!("\t"));
                }
                let win = self.window_mut(window_id)?;
                let outcome = win.execute_and_journal("table.importCsv", params)?;
                if let Some(sheet_id) = outcome.payload.get("sheet_id").and_then(Value::as_str) {
                    let _ = win.app.execute_command("sheet.select", json!({ "sheet_id": sheet_id }));
                    win.app.sync_views();
                }
                Ok(DesktopEventOutcome::command(window_id, "file.dropped_imported_table", "table.importCsv", Some(outcome.payload)))
            }
            LoadedPathPayload::Project { doc, archive_path, clean_archive, import_warnings, import_command_id } => {
                let (open_new, viewport) = {
                    let win = self.window(window_id)?;
                    (force_new_window || self.config.new_instance || win.has_unsaved_changes() || win.app().has_open_modal(), win.viewport)
                };
                let session = session_from_loaded_project(*doc, archive_path, clean_archive);
                if open_new {
                    let new_id = self.open_window_with_session(session, viewport, self.config.recovery_root.is_some())?;
                    if let Ok(new_win) = self.window_mut(new_id) {
                        Self::record_loaded_project_import_warnings(new_win.app_mut(), &path, import_command_id, &import_warnings);
                        new_win.app_mut().record_recent_file(&path.to_string_lossy());
                    }
                    self.notify_preferences_changed(new_id);
                    return Ok(DesktopEventOutcome {
                        opened_window_id: Some(new_id),
                        ..DesktopEventOutcome::window_action(true, window_id, "file.dropped_opened_new_window")
                    });
                }

                let inherited_url_opener = self.url_opener.clone();
                let inherited_live_print = self.allow_live_os_print_dialog;
                let cfg_path_policy = self.config.path_policy.clone();
                let cfg_human_path_only = self.config.human_path_only;
                let cfg_clipboard_adapter = self.config.clipboard_adapter.clone();
                let win = self.window_mut(window_id)?;
                win.app.replace_session_preserving_policies(session);
                if let Some(opener) = inherited_url_opener {
                    win.app.set_url_opener(opener);
                }
                win.app.set_live_os_print_dialog(inherited_live_print);
                if cfg_path_policy != curvebook_engine::ExternalPathPolicy::default() {
                    win.app.session_mut().set_path_policy(cfg_path_policy);
                }
                if cfg_human_path_only {
                    win.app.set_human_path_only(true);
                }
                if let Some(adapter) = cfg_clipboard_adapter
                    && !win.app.has_custom_clipboard_adapter()
                {
                    win.app.set_clipboard_adapter(adapter);
                }
                Self::record_loaded_project_import_warnings(win.app_mut(), &path, import_command_id, &import_warnings);
                win.app_mut().record_recent_file(&path.to_string_lossy());
                win.dirty_commands.clear();
                win.recovered_unsaved_checkpoint = false;
                win.checkpoint_recovery_journal()?;
                win.sync_journal_document_path();
                self.refresh_concurrent_open_notice(window_id);
                self.notify_preferences_changed(window_id);
                Ok(DesktopEventOutcome::window_action(true, window_id, "file.dropped_loaded_in_window"))
            }
        }
    }

    fn handle_menu_action(&mut self, window_id: DesktopWindowId, command_id: String) -> Result<DesktopEventOutcome, String> {
        let trimmed = command_id.trim();
        if trimmed.is_empty() {
            return Err(String::from("MenuAction command_id must not be empty"));
        }
        {
            let win = self.window_mut(window_id)?;
            win.chrome_dispatched_actions.push(trimmed.to_owned());
        }

        if matches!(trimmed, "ui.import.data.open" | "table.importCsv" | "table.importXlsx") {
            return self.handle_spreadsheet_import_request(
                window_id,
                curvebook_ui_egui::SpreadsheetImportRequest::choose_file(curvebook_ui_egui::SpreadsheetImportTrigger::MenuOrCommand),
            );
        }

        let route = {
            let win = self.window(window_id)?;
            resolve_desktop_command_route(&win.app, win.app.session().file_path(), trimmed)?
        };

        match route {
            DesktopCommandRoute::HostAction { action } => match action {
                "window.new" => {
                    let viewport = self.window(window_id)?.viewport;
                    let new_id = self.open_window(None, viewport)?;
                    Ok(DesktopEventOutcome {
                        opened_window_id: Some(new_id),
                        ..DesktopEventOutcome::command(window_id, "menu.new_window", trimmed, None)
                    })
                }
                "window.close" => {
                    self.persist_window_preferences(window_id);
                    self.handle_window_close_requested(window_id, false)
                }
                "app.quit" => self.request_app_quit(Some(window_id), false),
                "edit.cut" => self.cut_selection(window_id),
                "edit.copy" => self.handle_clipboard_copy(window_id),
                "ui.clipboard.copyForSlides" => self.handle_clipboard_copy_for_slides(window_id, FIGURE_CLIPBOARD_DPI),
                "edit.paste" => self.handle_clipboard_paste(window_id, None),
                "table.pasteTranspose" => self.handle_clipboard_paste_with_transpose(window_id, None, true),
                other => Err(format!("unhandled host action `{other}`")),
            },
            DesktopCommandRoute::UiCommand { ui_command_id, params } => {
                let win = self.window_mut(window_id)?;
                let prev_prefs = capture_desktop_pref_fingerprint(&win.app);
                let prev_undo = win.app.session().undo_depth();
                let prev_redo = win.app.session().redo_depth();
                let prev_dirty = win.app.session().is_dirty();
                let prev_mutation_seq = win.app.mutation_seq();
                let ui_res = dispatch_ui_command(&mut win.app, &ui_command_id, &params)?
                    .ok_or_else(|| format!("UI command `{ui_command_id}` is not registered in dispatcher"))?;
                win.app.sync_views();
                win.record_ui_mutation_checkpoint(Some(trimmed), prev_undo, prev_redo, prev_dirty, prev_mutation_seq)?;
                if prev_prefs != capture_desktop_pref_fingerprint(&win.app) {
                    self.notify_preferences_changed(window_id);
                }
                Ok(DesktopEventOutcome::command(window_id, "menu.ui_command", trimmed, Some(ui_res)))
            }
            DesktopCommandRoute::UiDialogOpener { kind, target_sheet_id, query } => {
                let win = self.window_mut(window_id)?;
                let prev_undo = win.app.session().undo_depth();
                let prev_redo = win.app.session().redo_depth();
                let prev_dirty = win.app.session().is_dirty();
                let prev_mutation_seq = win.app.mutation_seq();
                let payload = open_desktop_dialog(&mut win.app, kind, target_sheet_id.as_deref(), query.as_deref())?;
                win.app.sync_views();
                win.record_ui_mutation_checkpoint(Some(trimmed), prev_undo, prev_redo, prev_dirty, prev_mutation_seq)?;
                Ok(DesktopEventOutcome::command(window_id, "menu.dialog_opened", trimmed, Some(payload)))
            }
            DesktopCommandRoute::EngineCommand { engine_command_id, params } => {
                let win = self.window_mut(window_id)?;
                let prev_prefs = capture_desktop_pref_fingerprint(&win.app);
                let outcome = win.execute_and_journal(&engine_command_id, params)?;
                if prev_prefs != capture_desktop_pref_fingerprint(&win.app) {
                    self.notify_preferences_changed(window_id);
                }
                Ok(DesktopEventOutcome::command(window_id, "menu.engine_command", trimmed, Some(outcome.payload)))
            }
        }
    }

    /// Copy from the active inline editor, selected table cells, or active graph/layout into both
    /// the OS pasteboard and the host's fallback clipboard state.
    ///
    /// # Errors
    /// Returns an error if `window_id` is unknown or clipboard serialization fails.
    pub fn cut_selection(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, String> {
        let copy_out = self.handle_clipboard_copy(window_id)?;
        if !copy_out.handled {
            return Ok(copy_out);
        }
        let win = self.window_mut(window_id)?;
        if win.app.inline_editor.active {
            win.app.inline_editor.buffer.clear();
            win.app.inline_editor.caret_byte = 0;
        } else if let Some(sheet_id) = win.app.document().active_sheet_id.clone()
            && let Some(ds) = win.app.document().data_sheet(&sheet_id).cloned()
            && !ds.frozen
        {
            for params in win.app.grid.clipboard_target(&ds).clear_cells_requests(&ds) {
                let _ = win.execute_and_journal("table.clearCells", params)?;
            }
        }
        Ok(DesktopEventOutcome { action: copy_out.action.replacen("copied", "cut", 1), ..copy_out })
    }

    fn format_os_clipboard_write(base_action: &str, write_res: Result<OsAdapterStatus, String>) -> Result<(String, Value), String> {
        match write_res {
            Ok(status) => {
                let action = if status.available { base_action.to_owned() } else { format!("{base_action}_os_unavailable") };
                let payload = serde_json::to_value(&status).map_err(|err| format!("failed to serialize clipboard status: {err}"))?;
                Ok((action, json!({ "os_clipboard": payload })))
            }
            Err(err) => Ok((format!("{base_action}_os_failed"), json!({ "os_clipboard": { "available": false, "synced": false, "error": err } }))),
        }
    }

    fn read_paste_text_from_os_or_cache(
        &mut self,
        window_id: DesktopWindowId,
        inline_active: bool,
    ) -> Result<Result<(String, Option<Value>), DesktopEventOutcome>, String> {
        let os_read = if self.is_os_clipboard_isolated(window_id) { isolated_clipboard_status() } else { self.clipboard_adapter.read_text() };
        let fallback_or_err = |this: &Self, fallback_action: &str, note: Option<Value>, err_payload: Value| {
            if let Some(cached) = this.clipboard_text.clone() {
                return Ok(Ok((cached, note)));
            }
            let action = if this.clipboard_bundle.is_some() { "clipboard.paste_bundle_not_tabular" } else { fallback_action };
            Ok(Err(DesktopEventOutcome {
                command_result: Some(json!({ "os_clipboard": err_payload })),
                ..DesktopEventOutcome::window_action(false, window_id, action)
            }))
        };
        match os_read {
            Ok(status) if status.available => {
                let Some(os_text) = status.text.clone().filter(|t| !t.is_empty()) else {
                    let action = if !inline_active && self.clipboard_bundle.is_some() {
                        String::from("clipboard.paste_bundle_not_tabular")
                    } else {
                        String::from("clipboard.paste_empty")
                    };
                    return Ok(Err(DesktopEventOutcome {
                        command_result: Some(json!({ "os_clipboard": status })),
                        ..DesktopEventOutcome::window_action(false, window_id, action)
                    }));
                };
                let is_own_bundle_markup = !inline_active
                    && self
                        .clipboard_bundle
                        .as_ref()
                        .is_some_and(|b| (!b.svg.is_empty() && os_text == b.svg) || (!b.html.is_empty() && os_text == b.html));
                if is_own_bundle_markup {
                    return Ok(Err(DesktopEventOutcome::window_action(false, window_id, "clipboard.paste_bundle_not_tabular")));
                }
                Ok(Ok((os_text, None)))
            }
            Ok(status) => {
                let status_val = serde_json::to_value(&status).ok();
                let payload = status_val.clone().unwrap_or_else(|| json!(status));
                fallback_or_err(self, "clipboard.paste_os_unavailable", status_val, payload)
            }
            Err(err) => {
                let err_val = json!({ "available": false, "synced": false, "error": err });
                fallback_or_err(self, "clipboard.paste_os_failed", Some(err_val.clone()), err_val)
            }
        }
    }

    fn handle_clipboard_copy(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, String> {
        enum CopyTarget {
            InlineText(String),
            TableTsv(String),
            Bundle { sheet_id: SheetId, bundle: Box<ClipboardBundle> },
            NothingSelected,
        }

        let target = {
            let win = self.window_mut(window_id)?;
            if win.app.inline_editor.active {
                CopyTarget::InlineText(win.app.inline_editor.buffer.clone())
            } else {
                let doc = win.app.document().clone();
                let active_id = doc.active_sheet_id.as_ref();
                if let Some(sheet_id) = active_id
                    && let Some(ds) = doc.data_sheet(sheet_id)
                {
                    let dec = win.app.locale_preset.decimal_separator;
                    CopyTarget::TableTsv(win.app.grid.prepare_clipboard_selection(ds, dec)?.tsv)
                } else if active_id.is_some_and(|id| doc.result_sheet(id).is_some()) {
                    win.app.copy_active_result_selection_tsv().map_or(CopyTarget::NothingSelected, CopyTarget::TableTsv)
                } else if let Some(sheet_id) = active_id
                    && matches!(doc.sheet_section(sheet_id), Some(SheetSection::Graphs | SheetSection::Layouts))
                {
                    CopyTarget::Bundle {
                        sheet_id: sheet_id.clone(),
                        bundle: Box::new(ClipboardBundle::from_sheet(win.app.session(), sheet_id, FIGURE_CLIPBOARD_DPI)?),
                    }
                } else {
                    CopyTarget::NothingSelected
                }
            }
        };

        let isolated = self.is_os_clipboard_isolated(window_id);
        let mut bundle_meta: Option<serde_json::Map<String, Value>> = None;
        let (copied_text, copied_bundle, base_action, write_res) = match target {
            CopyTarget::InlineText(text) => {
                let res = if isolated { isolated_clipboard_status() } else { self.clipboard_adapter.write_text(&text) };
                (Some(text), None, "clipboard.copied_inline_text", res)
            }
            CopyTarget::TableTsv(tsv) => {
                let res = if isolated { isolated_clipboard_status() } else { self.clipboard_adapter.write_text(&tsv) };
                (Some(tsv), None, "clipboard.copied_tsv", res)
            }
            CopyTarget::Bundle { sheet_id, bundle } => {
                let mut meta = serde_json::Map::new();
                meta.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
                meta.insert(String::from("dpi"), json!(bundle.dpi));
                meta.insert(String::from("width_px"), json!(bundle.width_px));
                meta.insert(String::from("height_px"), json!(bundle.height_px));
                meta.insert(String::from("flavors"), json!(bundle.available_flavors()));
                meta.insert(String::from("pdf_bytes"), json!(bundle.pdf_bytes.len()));
                meta.insert(String::from("svg_bytes"), json!(bundle.svg.len()));
                meta.insert(String::from("png_bytes"), json!(bundle.png_bytes.len()));
                meta.insert(String::from("tiff_bytes"), json!(bundle.tiff_bytes.as_ref().map_or(0, Vec::len)));
                meta.insert(String::from("emf_bytes"), json!(bundle.emf_bytes.as_ref().map_or(0, Vec::len)));
                meta.insert(String::from("omits_plain_text_svg"), json!(true));
                bundle_meta = Some(meta);
                let res = if isolated { isolated_clipboard_status() } else { self.clipboard_adapter.write_bundle(&bundle) };
                (None, Some(*bundle), "clipboard.copied_bundle", res)
            }
            CopyTarget::NothingSelected => {
                return Ok(DesktopEventOutcome::window_action(false, window_id, "clipboard.copy_nothing_selected"));
            }
        };

        self.clipboard_text = copied_text;
        self.clipboard_bundle = copied_bundle;
        let (action, mut result_json) = Self::format_os_clipboard_write(base_action, write_res)?;
        if let (Some(obj), Some(meta)) = (result_json.as_object_mut(), bundle_meta) {
            for (k, v) in meta {
                obj.insert(k, v);
            }
        }
        Ok(DesktopEventOutcome::command(window_id, action, "edit.copy", Some(result_json)))
    }

    /// Deprecated compatibility alias for ordinary figure Copy (`ui.clipboard.copyForSlides`, `PR121-01`).
    ///
    /// # Errors
    /// Returns an error if the window does not exist or vector/raster clipboard generation fails.
    pub fn handle_clipboard_copy_for_slides(&mut self, window_id: DesktopWindowId, dpi: u16) -> Result<DesktopEventOutcome, String> {
        let sheet_id = {
            let doc = self.window(window_id)?.app.document();
            doc.active_sheet_id
                .as_ref()
                .filter(|id| matches!(doc.sheet_section(id), Some(SheetSection::Graphs | SheetSection::Layouts)))
                .cloned()
                .or_else(|| resolve_renderable_sheet_id(doc))
        };
        let Some(sheet_id) = sheet_id else {
            return Ok(DesktopEventOutcome::window_action(false, window_id, "clipboard.copy_nothing_selected"));
        };
        let bundle = ClipboardBundle::from_sheet(self.window(window_id)?.app.session(), &sheet_id, dpi)?;
        let write_res =
            if self.is_os_clipboard_isolated(window_id) { isolated_clipboard_status() } else { self.clipboard_adapter.write_bundle(&bundle) };
        let mut meta = serde_json::Map::new();
        meta.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
        meta.insert(String::from("dpi"), json!(bundle.dpi));
        meta.insert(String::from("width_px"), json!(bundle.width_px));
        meta.insert(String::from("height_px"), json!(bundle.height_px));
        meta.insert(String::from("flavors"), json!(bundle.available_flavors()));
        meta.insert(String::from("pdf_bytes"), json!(bundle.pdf_bytes.len()));
        meta.insert(String::from("svg_bytes"), json!(bundle.svg.len()));
        meta.insert(String::from("png_bytes"), json!(bundle.png_bytes.len()));
        meta.insert(String::from("tiff_bytes"), json!(bundle.tiff_bytes.as_ref().map_or(0, Vec::len)));
        meta.insert(String::from("emf_bytes"), json!(bundle.emf_bytes.as_ref().map_or(0, Vec::len)));
        meta.insert(String::from("omits_plain_text_svg"), json!(true));
        meta.insert(String::from("deprecated_alias_for"), json!("edit.copy"));
        self.clipboard_text = None;
        self.clipboard_bundle = Some(bundle);
        let (action, mut result_json) = Self::format_os_clipboard_write("clipboard.copied_bundle", write_res)?;
        if let Some(obj) = result_json.as_object_mut() {
            for (k, v) in meta {
                obj.insert(k, v);
            }
        }
        Ok(DesktopEventOutcome::command(window_id, action, "ui.clipboard.copyForSlides", Some(result_json)))
    }

    /// Copy plain text (for example an error or warning banner message) into both the internal
    /// clipboard mirror and the configured OS clipboard adapter.
    ///
    /// # Errors
    /// Returns an error if `window_id` is unknown or the clipboard adapter fails unexpectedly.
    pub fn copy_plain_text(&mut self, window_id: DesktopWindowId, text: &str) -> Result<DesktopEventOutcome, String> {
        let _ = self.window(window_id)?;
        let write_res = if self.is_os_clipboard_isolated(window_id) { isolated_clipboard_status() } else { self.clipboard_adapter.write_text(text) };
        self.clipboard_text = Some(text.to_owned());
        self.clipboard_bundle = None;
        let (action, result_json) = Self::format_os_clipboard_write("clipboard.copied_notice_text", write_res)?;
        Ok(DesktopEventOutcome { command_result: Some(result_json), ..DesktopEventOutcome::window_action(true, window_id, action) })
    }

    fn attach_os_clipboard_note(command_result: &mut Option<Value>, note: Value) {
        match command_result {
            Some(Value::Object(map)) => {
                map.insert(String::from("os_clipboard"), note);
            }
            _ => {
                *command_result = Some(json!({ "os_clipboard": note }));
            }
        }
    }

    fn handle_clipboard_paste(&mut self, window_id: DesktopWindowId, text_override: Option<String>) -> Result<DesktopEventOutcome, String> {
        self.handle_clipboard_paste_with_transpose(window_id, text_override, false)
    }

    fn handle_clipboard_paste_with_transpose(
        &mut self,
        window_id: DesktopWindowId,
        text_override: Option<String>,
        transpose: bool,
    ) -> Result<DesktopEventOutcome, String> {
        let inline_active = !transpose && self.window(window_id)?.app.inline_editor.active;
        let (paste_text, os_note) = match text_override {
            Some(explicit) => (explicit, None),
            None => match self.read_paste_text_from_os_or_cache(window_id, inline_active)? {
                Ok(pair) => pair,
                Err(outcome) => return Ok(outcome),
            },
        };

        if inline_active {
            let win = self.window_mut(window_id)?;
            win.app.inline_editor.insert_text(&paste_text);
            if matches!(win.app.inline_editor.target, Some(InlineEditorTarget::GridCell { .. } | InlineEditorTarget::GridXCell { .. })) {
                win.app.grid.tool.editing_buffer = Some(win.app.inline_editor.buffer.clone());
            }
            let mut command_result = Some(json!({ "text": win.app.inline_editor.buffer }));
            if let Some(note) = os_note {
                Self::attach_os_clipboard_note(&mut command_result, note);
            }
            return Ok(DesktopEventOutcome {
                handled: true,
                action: String::from("inline_edit.text_input"),
                window_id: Some(window_id),
                command_result,
                ..Default::default()
            });
        }

        let win = self.window_mut(window_id)?;
        let target_sheet_id = win
            .app
            .document()
            .active_sheet_id
            .as_ref()
            .filter(|id| win.app.document().data_sheet(id).is_some())
            .cloned()
            .or_else(|| win.app.document().data_sheets.first().map(|ds| ds.id.clone()));

        let Some(sheet_id) = target_sheet_id else {
            return Ok(DesktopEventOutcome {
                handled: false,
                action: String::from("clipboard.paste_no_datasheet"),
                window_id: Some(window_id),
                ..Default::default()
            });
        };

        let anchor = win
            .app
            .grid
            .tool
            .active
            .map_or_else(|| json!({ "row": 0, "col": 0, "subcol": 0 }), |c| json!({ "row": c.row, "col": c.col, "subcol": c.subcol }));
        let dec_char = win.app.locale_preset.decimal_separator;
        let clean_paste = paste_text.strip_prefix('\u{FEFF}').unwrap_or(&paste_text).replace('\0', "");
        let mut params = json!({
            "sheet_id": sheet_id.as_str(),
            "text": clean_paste,
            "decimal_separator": if dec_char == ',' { "," } else { "auto" },
            "anchor": anchor,
        });
        if dec_char == ','
            && !clean_paste.contains(';')
            && (clean_paste.contains('\t') || clean_paste.lines().all(|line| line.matches(',').count() <= 1))
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert(String::from("delimiter"), json!("\t"));
        }
        let cmd_id = if transpose { "table.pasteTranspose" } else { "table.paste" };
        let outcome = win.execute_and_journal(cmd_id, params)?;
        let mut command_result = Some(outcome.payload);
        if let Some(note) = os_note {
            Self::attach_os_clipboard_note(&mut command_result, note);
        }
        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from(if transpose { "clipboard.pasted_table_transpose" } else { "clipboard.pasted_table" }),
            window_id: Some(window_id),
            command_id: Some(String::from(cmd_id)),
            command_result,
            ..Default::default()
        })
    }

    fn handle_animation_tick(&mut self, dt_sec: f64) -> Result<DesktopEventOutcome, String> {
        for win in self.windows.values_mut() {
            if let Some(journal) = &mut win.recovery_journal {
                maybe_renew_journal_lease_periodically(journal);
            }
        }
        let _ = dt_sec;
        Ok(DesktopEventOutcome { handled: false, action: String::from("animation.idle"), ..Default::default() })
    }

    fn handle_redraw_requested(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, String> {
        let win = self.window_mut(window_id)?;
        let frame = win.render_frame()?;
        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from("window.redrawn"),
            window_id: Some(window_id),
            frame: Some(frame),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod desktop_host_tests {
    use super::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};
    use curvebook_doc::{Cell, CellCoord, CellValue, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, ProjectDocument, SheetId, TableArchetype};
    use curvebook_engine::Session;
    use curvebook_ui_egui::interaction::ViewportMetrics;
    use serde_json::json;

    fn cell_number(ds: &DataSheet, row: usize, col: usize) -> Option<f64> {
        match ds.cell(CellCoord::new(row, col, 0))?.value {
            CellValue::Number(v) => Some(v),
            _ => None,
        }
    }

    #[test]
    fn desktop_host_large_2x5000_copy_and_cut_do_not_truncate_at_4096_cells() -> Result<(), String> {
        let rows = 5_000usize;
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, rows).map_err(|e| e.to_string())?;
        for r in 0..rows {
            col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
            col.data_sets[1].cells[r][0] = Cell::number((10_000 + r + 1) as f64);
        }
        let mut doc = ProjectDocument::new("Host Large Clipboard").map_err(|e| e.to_string())?;
        let ds = DataSheet::new("ds-large", "Large", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("ds-large"));

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
        {
            let win = rt.window_mut(wid)?;
            let ds = win.app.document().data_sheet(&SheetId::new("ds-large")).ok_or("missing ds-large")?.clone();
            win.app.grid.select_single_for_sheet(&ds.id, CellCoord::new(0, 0, 0).into());
            win.app.grid.extend_shift_range(&ds, CellCoord::new(rows - 1, 1, 0).into());
        }

        let out = rt.cut_selection(wid)?;
        assert!(out.handled);
        let tsv = rt.clipboard_text.as_deref().ok_or("missing host clipboard_text")?;
        let lines: Vec<&str> = tsv.lines().collect();
        assert_eq!(lines.len(), rows);
        assert_eq!(lines.first().copied(), Some("1\t10001"));
        assert_eq!(lines.last().copied(), Some("5000\t15000"));

        let ds = rt.window(wid)?.app.document().data_sheet(&SheetId::new("ds-large")).ok_or("missing ds-large")?;
        assert!(ds.cell(CellCoord::new(rows - 1, 1, 0)).is_some_and(Cell::is_empty));
        Ok(())
    }

    #[test]
    fn desktop_host_discontiguous_cut_leaves_unselected_interior_cells_intact() -> Result<(), String> {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 6).map_err(|e| e.to_string())?;
        for r in 0..6 {
            for c in 0..3 {
                col.data_sets[c].cells[r][0] = Cell::number(((r + 1) * 10 + (c + 1)) as f64);
            }
        }
        let mut doc = ProjectDocument::new("Host Discontiguous Cut").map_err(|e| e.to_string())?;
        let ds = DataSheet::new("ds-1", "Table", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("ds-1"));

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
        {
            let win = rt.window_mut(wid)?;
            let ds = win.app.document().data_sheet(&SheetId::new("ds-1")).ok_or("missing ds-1")?.clone();
            win.app.grid.select_single_for_sheet(&ds.id, CellCoord::new(0, 0, 0).into());
            win.app.grid.toggle_cmd_selection(&ds, CellCoord::new(4, 2, 0).into());
        }

        let out = rt.cut_selection(wid)?;
        assert!(out.handled);
        let tsv = rt.clipboard_text.as_deref().ok_or("missing host clipboard_text")?;
        assert!(tsv.contains("11") && tsv.contains("53") && !tsv.contains("22"), "unexpected TSV: {tsv:?}");

        let ds = rt.window(wid)?.app.document().data_sheet(&SheetId::new("ds-1")).ok_or("missing ds-1")?;
        assert!(ds.cell(CellCoord::new(0, 0, 0)).is_some_and(Cell::is_empty));
        assert!(ds.cell(CellCoord::new(4, 2, 0)).is_some_and(Cell::is_empty));
        assert_eq!(cell_number(ds, 1, 1), Some(22.0));
        Ok(())
    }

    #[test]
    fn desktop_host_paste_link_opener_sets_target_sheet_id_without_clobbering_source_sheet_id() -> Result<(), String> {
        let mut doc = ProjectDocument::new("Host Import Opener").map_err(|e| e.to_string())?;
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).map_err(|e| e.to_string())?;
        let ds_a = DataSheet::new("ds-a", "A", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
        let graph = GraphSheet::new_uninitialized_for_data("g-1", &ds_a).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds_a).map_err(|e| e.to_string())?;
        doc.add_graph_sheet(graph).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("ds-a"));

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
        let _ = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("table.pasteLink") })?;
        let wiz = &rt.window(wid)?.app.grid.import;
        assert!(wiz.open && wiz.is_live_link);
        assert_eq!(wiz.target_sheet_id, Some(SheetId::new("ds-a")));
        assert_eq!(wiz.source_sheet_id, None, "desktop opener must not overwrite source_sheet_id with target");

        // When a Graph is active, opening Paste Link must leave target_sheet_id = None (never defaulting to source A).
        rt.window_mut(wid)?.app.execute_command("sheet.select", json!({ "sheet_id": "g-1" })).map_err(|e| e.to_string())?;
        let _ = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("table.pasteLink") })?;
        let wiz2 = &rt.window(wid)?.app.grid.import;
        assert_eq!(wiz2.target_sheet_id, None, "graph-active opener must not silently target primary source sheet");
        Ok(())
    }

    #[test]
    fn desktop_host_menu_cut_and_result_sheet_copy_work_cleanly() -> Result<(), String> {
        let mut doc = ProjectDocument::new("Host Cut & Result Copy").map_err(|e| e.to_string())?;
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).map_err(|e| e.to_string())?;
        col.data_sets[0].cells[0][0] = Cell::number(10.0);
        col.data_sets[1].cells[0][0] = Cell::number(20.0);
        col.data_sets[0].cells[1][0] = Cell::number(30.0);
        col.data_sets[1].cells[1][0] = Cell::number(40.0);
        let ds = DataSheet::new("ds-1", "Table", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("ds-1"));

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
        rt.window_mut(wid)?.app.grid.select_single_for_sheet(&SheetId::new("ds-1"), CellCoord::new(0, 0, 0).into());

        // `edit.cut` via host menu action copies and clears cell.
        let cut_out = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("edit.cut") })?;
        assert!(cut_out.handled, "edit.cut host menu action should handle DataSheet selection");
        assert!(rt.clipboard_text.as_deref().is_some_and(|t| t.contains("10")));
        let ds_after = rt.window(wid)?.app.document().data_sheet(&SheetId::new("ds-1")).ok_or("missing ds-1")?;
        assert!(ds_after.cell(CellCoord::new(0, 0, 0)).is_some_and(Cell::is_empty));

        // Paste back and run analysis, then test `edit.copy` on ResultSheet.
        let _ = rt.window_mut(wid)?.app.execute_command("table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "value": 10.0 }));
        let res = rt
            .window_mut(wid)?
            .app
            .execute_command(
                "analysis.run",
                json!({
                    "source_sheet_id": "ds-1",
                    "kind": {
                        "DescriptiveStats": {
                            "aggregation": "PerSubcolumn",
                            "custom_upper_percentile": null,
                            "run_normality_battery": false,
                            "hypothetical_value": null
                        }
                    }
                }),
            )
            .map_err(|e| e.to_string())?;
        let rs_id = res.payload["sheet_id"].as_str().ok_or("missing result sheet_id")?.to_owned();
        let _ = rt.window_mut(wid)?.app.execute_command("sheet.select", json!({ "sheet_id": rs_id }));

        rt.clipboard_text = None;
        let copy_out = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("edit.copy") })?;
        assert!(copy_out.handled, "edit.copy on ResultSheet should copy active tab TSV");
        assert!(rt.clipboard_text.as_deref().is_some_and(|t| !t.trim().is_empty()), "expected non-empty ResultSheet TSV");
        Ok(())
    }

    #[test]
    fn gap_07_05_plan_all_tables_export_paths_unicode_length_and_windows_reserved_names() {
        let dir = std::path::PathBuf::from("nonexistent-plan-dir");

        // 1. Unicode case-folding deduplicates `"Überblick"` and `"überblick"`.
        let unicode_plan = super::plan_all_tables_export_paths(
            &dir,
            vec![(SheetId::new("u1"), String::from("Überblick")), (SheetId::new("u2"), String::from("überblick"))],
            "csv",
            false,
        );
        let u_names: Vec<String> = unicode_plan.iter().map(|(_, p)| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(u_names.len(), 2);
        assert_ne!(u_names[0].to_lowercase(), u_names[1].to_lowercase(), "Unicode case pairs must not collide: {u_names:?}");
        assert_eq!(u_names[0], "Überblick.csv");
        assert_eq!(u_names[1], "überblick-2.csv");

        // 2. 4096-byte ASCII & multi-byte UTF-8 titles are capped safely below 255 bytes on UTF-8 boundaries.
        let long_ascii = "A".repeat(4096);
        let long_utf8 = "α".repeat(2048); // 4096 bytes
        let long_plan = super::plan_all_tables_export_paths(
            &dir,
            vec![
                (SheetId::new("l1"), long_ascii.clone()),
                (SheetId::new("l2"), long_ascii),
                (SheetId::new("l3"), long_utf8.clone()),
                (SheetId::new("l4"), long_utf8),
            ],
            "csv",
            false,
        );
        let mut seen_lower = std::collections::HashSet::new();
        for (_, p) in &long_plan {
            let fname = p.file_name().unwrap().to_str().expect("valid UTF-8 filename");
            assert!(fname.len() <= super::MAX_EXPORT_TABLE_FILENAME_BYTES && fname.len() < 255, "filename too long ({} B): {fname}", fname.len());
            assert!(fname.ends_with(".csv"));
            assert!(seen_lower.insert(fname.to_lowercase()), "duplicate folded filename: {fname}");
        }

        // 3. Windows reserved device names (bare or with extension, any case) are guarded.
        let reserved_inputs = ["CON", "con", "PRN", "AUX", "NUL", "nul.csv", "COM1", "com9.txt", "LPT1", "lpt9.backup"];
        let reserved_plan = super::plan_all_tables_export_paths(
            &dir,
            reserved_inputs.iter().enumerate().map(|(i, t)| (SheetId::new(format!("r{i}")), (*t).to_owned())).collect(),
            "csv",
            false,
        );
        let mut seen_reserved = std::collections::HashSet::new();
        for (_, p) in &reserved_plan {
            let fname = p.file_name().unwrap().to_str().expect("valid UTF-8");
            assert!(!super::is_windows_reserved_device_name(fname), "planned filename must not be Windows reserved device name: {fname}");
            assert!(fname.starts_with("table_"), "expected table_ prefix on reserved name, got: {fname}");
            assert!(seen_reserved.insert(fname.to_lowercase()), "duplicate reserved filename: {fname}");
        }
    }

    #[test]
    fn gap_07_05_staged_batch_export_rolls_back_cleanly_on_mid_batch_error() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("cb-gap0705-rollback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let existing = dir.join("TableA.csv");
        let created = dir.join("TableB.csv");
        let failing = dir.join("TableC.csv");
        let orig_bytes = b"precious,original\n1,2\n";
        std::fs::write(&existing, orig_bytes).map_err(|e| e.to_string())?;

        let entries = vec![
            (existing.clone(), b"new,a\n9,9\n".to_vec()),
            (created.clone(), b"new,b\n8,8\n".to_vec()),
            (failing.clone(), b"new,c\n7,7\n".to_vec()),
        ];
        let err = super::write_staged_export_batch_with_hook(&dir, &entries, |step| match step {
            super::ExportBatchStep::Commit { idx: 2, .. } => Err(String::from("simulated mid-batch I/O error")),
            _ => Ok(()),
        })
        .expect_err("mid-batch error must abort and roll back");
        assert!(err.contains("simulated mid-batch I/O error"));

        assert_eq!(std::fs::read(&existing).map_err(|e| e.to_string())?, orig_bytes, "earlier replaced file must be restored byte-for-byte");
        assert!(!created.exists(), "earlier newly created file must be rolled back");
        assert!(!failing.exists(), "failing target must not exist");
        // Staged files and backups use platform-generated names, so check the whole folder.
        let remaining = sorted_dir_names(&dir)?;
        assert_eq!(remaining, vec![String::from("TableA.csv")], "staging/backup temp files leaked");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    fn sorted_dir_names(dir: &std::path::Path) -> Result<Vec<String>, String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).map_err(|e| e.to_string())?.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        Ok(names)
    }

    fn fresh_test_dir(tag: &str) -> Result<std::path::PathBuf, String> {
        let dir = std::env::temp_dir().join(format!("cb-r036-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(dir)
    }

    /// `R0.36`: replacing files never moves the original away, so every replaced target exists at
    /// every step of commit and rollback, and a backup the rollback cannot restore is named in the error.
    #[test]
    fn r0_36_batch_export_never_leaves_replaced_target_missing_and_names_leftover_backup() -> Result<(), String> {
        let dir = fresh_test_dir("export-missing")?;
        let first = dir.join("First.csv");
        let second = dir.join("Second.csv");
        let third = dir.join("Third.csv");
        std::fs::write(&first, b"first,original\n").map_err(|e| e.to_string())?;
        std::fs::write(&second, b"second,original\n").map_err(|e| e.to_string())?;
        let entries =
            vec![(first.clone(), b"first,new\n".to_vec()), (second.clone(), b"second,new\n".to_vec()), (third.clone(), b"third,new\n".to_vec())];

        let mut missing_seen: Vec<String> = Vec::new();
        let mut restore_targets: Vec<std::path::PathBuf> = Vec::new();
        let err = super::write_staged_export_batch_with_hook(&dir, &entries, |step| {
            for target in [&first, &second] {
                if !target.exists() {
                    missing_seen.push(format!("{step:?}: {} missing", target.display()));
                }
            }
            if let super::ExportBatchStep::Restore { backup, .. } = step
                && !backup.is_file()
            {
                missing_seen.push(format!("{step:?}: backup missing"));
            }
            match step {
                super::ExportBatchStep::Commit { idx: 2, .. } => Err(String::from("simulated commit failure")),
                super::ExportBatchStep::Restore { idx: 0, target, .. } => {
                    restore_targets.push(target.to_path_buf());
                    Err(String::from("simulated restore failure"))
                }
                super::ExportBatchStep::Restore { target, .. } => {
                    restore_targets.push(target.to_path_buf());
                    Ok(())
                }
                super::ExportBatchStep::Commit { .. } => Ok(()),
            }
        })
        .expect_err("batch must fail");
        assert!(missing_seen.is_empty(), "a replaced target went missing mid-batch: {missing_seen:?}");
        assert_eq!(restore_targets, vec![second.clone(), first.clone()], "rollback restores committed entries in reverse order");
        assert!(err.contains("simulated commit failure") && err.contains("simulated restore failure"), "{err}");

        // `Second.csv` was restored; `First.csv` still exists (with the new bytes) and its previous
        // contents survive in a backup file that the error names.
        assert_eq!(std::fs::read(&second).map_err(|e| e.to_string())?, b"second,original\n");
        assert_eq!(std::fs::read(&first).map_err(|e| e.to_string())?, b"first,new\n");
        assert!(!third.exists());
        let leftovers: Vec<String> = sorted_dir_names(&dir)?.into_iter().filter(|n| n.starts_with('.')).collect();
        assert_eq!(leftovers.len(), 1, "exactly one backup must remain: {leftovers:?}");
        let backup = dir.join(leftovers.first().ok_or("no backup left")?);
        assert!(err.contains(&backup.display().to_string()), "error must name leftover backup `{}`: {err}", backup.display());
        assert_eq!(std::fs::read(&backup).map_err(|e| e.to_string())?, b"first,original\n");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// `R0.36`: a destination that was free when the batch started but exists at commit time (for
    /// example because an earlier entry wrote it under a name the disk folds together) is a
    /// conflict, never an overwrite.
    #[test]
    fn r0_36_batch_export_refuses_destination_written_during_the_batch() -> Result<(), String> {
        let dir = fresh_test_dir("export-appeared")?;
        let first = dir.join("One.csv");
        let second = dir.join("Two.csv");
        let entries = vec![(first.clone(), b"one\n".to_vec()), (second.clone(), b"two\n".to_vec())];
        let err = super::write_staged_export_batch_with_hook(&dir, &entries, |step| {
            if let super::ExportBatchStep::Commit { idx: 1, target } = step {
                std::fs::write(target, b"someone else's data\n").map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .expect_err("destination that appeared mid-batch must abort the batch");
        assert!(err.contains("Two.csv") && err.contains("not overwritten"), "{err}");
        assert_eq!(std::fs::read(&second).map_err(|e| e.to_string())?, b"someone else's data\n");
        assert!(!first.exists(), "earlier entry must be rolled back");
        assert_eq!(sorted_dir_names(&dir)?, vec![String::from("Two.csv")]);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// `R0.36`: NFC and NFD spellings of one title are the same file name on APFS, so the planner
    /// suffixes the second one and the writer refuses two entries with equivalent names.
    #[test]
    fn r0_36_export_names_compare_nfc_and_nfd_as_the_same_file() -> Result<(), String> {
        let nfc = "Caf\u{e9}";
        let nfd = "Cafe\u{301}";
        assert_ne!(nfc, nfd);
        assert_eq!(super::export_name_collision_key(nfc), super::export_name_collision_key(nfd));
        assert_eq!(super::export_name_collision_key("CAF\u{c9}"), super::export_name_collision_key(nfd));

        let plan = super::plan_all_tables_export_paths(
            std::path::Path::new("nonexistent-plan-dir"),
            vec![(SheetId::new("n1"), String::from(nfc)), (SheetId::new("n2"), String::from(nfd))],
            "csv",
            false,
        );
        let names: Vec<String> = plan.iter().map(|(_, p)| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
        assert_eq!(names, vec![format!("{nfc}.csv"), format!("{nfd}-2.csv")]);

        let dir = fresh_test_dir("export-nfc-nfd")?;
        let entries = vec![(dir.join(format!("{nfc}.csv")), b"1\n".to_vec()), (dir.join(format!("{nfd}.csv")), b"2\n".to_vec())];
        let err = super::write_staged_export_batch_with_hook(&dir, &entries, |_| Ok(())).expect_err("equivalent names must be refused");
        assert!(err.contains("same file name"), "{err}");
        assert!(sorted_dir_names(&dir)?.is_empty(), "nothing may be written when names collide");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn r20_22_zoom_shortcut_targets_canvas_only_on_graph_or_layout_unless_custom() -> Result<(), String> {
        let mut doc = ProjectDocument::new("Zoom Routing").map_err(|e| e.to_string())?;
        let ds = DataSheet::new(
            "ds-1",
            "Table",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).map_err(|e| e.to_string())?),
        )
        .map_err(|e| e.to_string())?;
        let graph = GraphSheet::new_uninitialized_for_data("g-1", &ds).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.add_graph_sheet(graph).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("ds-1"));

        let mut app = curvebook_ui_egui::UiApp::from_session(Session::from_document(doc));
        let cmd_mods = curvebook_ui_egui::KeyModifiers { meta: true, ..Default::default() };
        assert_eq!(super::match_routed_desktop_shortcut(&app, "=", cmd_mods), None);
        assert_eq!(super::match_routed_desktop_shortcut(&app, "-", cmd_mods), None);

        app.execute_command("sheet.select", json!({ "sheet_id": "g-1" })).map_err(|e| e.to_string())?;
        assert_eq!(super::match_routed_desktop_shortcut(&app, "=", cmd_mods).as_deref(), Some("ui.zoom.in"));
        assert_eq!(super::match_routed_desktop_shortcut(&app, "-", cmd_mods).as_deref(), Some("ui.zoom.out"));

        app.execute_command("sheet.select", json!({ "sheet_id": "ds-1" })).map_err(|e| e.to_string())?;
        app.shortcuts.set_shortcut("ui.zoom.in", "Alt+=")?;
        assert_eq!(
            super::match_routed_desktop_shortcut(&app, "=", curvebook_ui_egui::KeyModifiers { alt: true, ..Default::default() }).as_deref(),
            Some("ui.zoom.in")
        );
        Ok(())
    }

    #[test]
    fn n13_3_delta_ui_5_sort_rows_and_pzfx_opener_guards() -> Result<(), String> {
        let mut doc = ProjectDocument::new("Host Guards").map_err(|e| e.to_string())?;
        let ds = DataSheet::new(
            "ds-1",
            "Table",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).map_err(|e| e.to_string())?),
        )
        .map_err(|e| e.to_string())?;
        let graph = GraphSheet::new_uninitialized_for_data("g-1", &ds).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.add_graph_sheet(graph).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("g-1"));

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        rt.set_file_dialog_adapter(std::sync::Arc::new(super::StubNativeFileDialogAdapter::new()));
        let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;

        let sort_err = rt
            .dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("table.sortRows") })
            .expect_err("table.sortRows must reject non-Data active sheet");
        assert!(sort_err.contains("Select a Data table first"), "unexpected error: {sort_err}");

        rt.window_mut(wid)?.app.canvas_dialogs.active_dialog =
            curvebook_ui_egui::dialogs_canvas::ActiveDialog::ExportFigure { sheet_id: SheetId::new("g-1") };
        let pzfx_err = rt
            .dispatch_native_file_command(wid, "ui.export.pzfx.open")
            .expect_err("ui.export.pzfx.open must be blocked when another modal is active");
        assert!(pzfx_err.contains("Close the active dialog"), "unexpected error: {pzfx_err}");
        Ok(())
    }

    #[test]
    fn r16_24_pin_event_script_deserializes_all_desktop_host_event_variants() -> Result<(), String> {
        let script_jsonl = [
            r#"{"WindowOpened":{"initial_file":null,"viewport":{"logical_width":1280.0,"logical_height":800.0,"scale_factor":1.0}}}"#,
            r#"{"WindowCloseRequested":{"window_id":1,"force":false}}"#,
            r#"{"WindowFocused":{"window_id":1}}"#,
            r#"{"Resized":{"window_id":1,"width_px":1024,"height_px":768}}"#,
            r#"{"ScaleFactorChanged":{"window_id":1,"scale_factor":2.0}}"#,
            r#"{"FileHovered":{"window_id":1,"paths":["/tmp/sample.csv"]}}"#,
            r#"{"FileHoverCancelled":{"window_id":1}}"#,
            r#"{"FileDropped":{"window_id":1,"path":"/tmp/sample.csv"}}"#,
            r#"{"MenuAction":{"window_id":1,"command_id":"edit.undo"}}"#,
            r#"{"ClipboardCopy":{"window_id":1}}"#,
            r#"{"ClipboardPaste":{"window_id":1,"text_override":"1\t2\n"}}"#,
            r#"{"AnimationTick":{"dt_sec":0.016}}"#,
            r#"{"RedrawRequested":{"window_id":1}}"#,
        ];

        let mut parsed = Vec::with_capacity(script_jsonl.len());
        for line in script_jsonl {
            let ev: DesktopHostEvent = serde_json::from_str(line).map_err(|e| format!("failed to deserialize `{line}`: {e}"))?;
            let roundtrip_json = serde_json::to_string(&ev).map_err(|e| e.to_string())?;
            let roundtrip: DesktopHostEvent = serde_json::from_str(&roundtrip_json).map_err(|e| e.to_string())?;
            assert_eq!(ev, roundtrip);
            parsed.push(ev);
        }

        assert!(parsed.iter().any(|e| matches!(e, DesktopHostEvent::WindowOpened { .. })));
        assert!(parsed.iter().any(|e| matches!(e, DesktopHostEvent::WindowFocused { .. })));
        assert!(parsed.iter().any(|e| matches!(e, DesktopHostEvent::AnimationTick { dt_sec } if (*dt_sec - 0.016).abs() < 1e-12)));
        assert!(parsed.iter().any(|e| matches!(e, DesktopHostEvent::RedrawRequested { .. })));

        // Pin that AnimationTick still dispatches cleanly through DesktopHostRuntime.
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let _wid = rt.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?;
        let out = rt.dispatch(DesktopHostEvent::AnimationTick { dt_sec: 0.016 })?;
        assert_eq!(out.action, "animation.idle");
        assert!(!out.handled);
        Ok(())
    }

    #[test]
    fn r16_22_desktop_execute_typed_and_journal_matches_wire_bookkeeping() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_engine::EngineCommand;
        use curvebook_engine::cmd::{project, sheet, table};

        let base = std::env::temp_dir().join(format!("cb-desktop-r16-22-parity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir_wire = base.join("wire");
        let dir_typed = base.join("typed");
        std::fs::create_dir_all(&dir_wire)?;
        std::fs::create_dir_all(&dir_typed)?;
        let cfg_wire = DesktopHostConfig { recovery_root: Some(dir_wire.join("recovery")), ..Default::default() };
        let cfg_typed = DesktopHostConfig { recovery_root: Some(dir_typed.join("recovery")), ..Default::default() };

        let mut rt_wire = DesktopHostRuntime::new(cfg_wire);
        let mut rt_typed = DesktopHostRuntime::new(cfg_typed);
        let wid_w = rt_wire.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?;
        let wid_t = rt_typed.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?;

        let win_w = rt_wire.window_mut(wid_w)?;
        let win_t = rt_typed.window_mut(wid_t)?;

        win_w.execute_and_journal(
            "sheet.createData",
            json!({ "sheet_id": "d1", "title": "Parity", "kind": "column", "rows": 3, "cols": 1, "auto_graph": false }),
        )?;
        win_t.execute_typed_and_journal(EngineCommand::SheetCreateData(sheet::CreateDataParams {
            sheet_id: Some(String::from("d1")),
            title: Some(String::from("Parity")),
            kind: Some(String::from("column")),
            rows: Some(3),
            cols: Some(1),
            auto_graph: Some(false),
            ..Default::default()
        }))?;

        win_w.execute_and_journal("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 12.5 }))?;
        win_t.execute_typed_and_journal(EngineCommand::TableSetCell(table::SetCellParams {
            sheet_id: String::from("d1"),
            coord: table::CoordInput { coord: None, row: Some(0), col: Some(0), subcol: None },
            cell: table::CellPayloadFields { value: json!(12.5), decimal_separator: None, parse_asterisk_exclusion: None, excluded: None },
        }))?;

        assert_eq!(win_t.dirty_commands(), win_w.dirty_commands());
        assert_eq!(win_t.app().mutation_seq(), win_w.app().mutation_seq());
        assert_eq!(win_t.app().document().total_sheet_count(), win_w.app().document().total_sheet_count());
        assert_eq!(win_t.app().session().is_dirty(), win_w.app().session().is_dirty());

        let save_w = dir_wire.join("saved.curvebook");
        let save_t = dir_typed.join("saved.curvebook");
        win_w.execute_and_journal("project.save", json!({ "path": save_w.to_string_lossy() }))?;
        win_t.execute_typed_and_journal(EngineCommand::ProjectSave(project::SaveProjectParams {
            path: Some(save_t.to_string_lossy().into_owned()),
            ..Default::default()
        }))?;

        assert!(win_w.dirty_commands().is_empty());
        assert!(win_t.dirty_commands().is_empty());
        assert!(!win_w.app().session().is_dirty());
        assert!(!win_t.app().session().is_dirty());
        assert_eq!(win_t.app().recent_items().files.len(), win_w.app().recent_items().files.len());
        let _ = std::fs::remove_dir_all(&base);
        Ok(())
    }
}

#[cfg(test)]
mod sheet_delete_confirm_tests {
    use curvebook_doc::SheetId;
    use curvebook_engine::Session;
    use curvebook_ui_egui::interaction::ViewportMetrics;
    use serde_json::json;

    use super::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};

    #[test]
    fn native_menu_sheet_delete_routes_through_confirmation_opener() -> Result<(), String> {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        let wid = rt.open_window_with_session(Session::new(), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
        rt.window_mut(wid)?
            .app
            .execute_command(
                "sheet.createData",
                json!({ "sheet_id": "ds-1", "title": "Table 1", "kind": "column", "cols": 1, "rows": 2, "auto_family": true }),
            )
            .map_err(|e| e.to_string())?;
        rt.window_mut(wid)?
            .app
            .execute_command(
                "sheet.createData",
                json!({ "sheet_id": "ds-leaf", "title": "Leaf", "kind": "column", "cols": 1, "rows": 2, "auto_family": false, "auto_graph": false }),
            )
            .map_err(|e| e.to_string())?;
        rt.window_mut(wid)?.app.execute_command("sheet.select", json!({ "sheet_id": "ds-1" })).map_err(|e| e.to_string())?;

        let route = super::resolve_desktop_command_route(&rt.window(wid)?.app, None, "sheet.delete")?;
        assert_eq!(
            route,
            super::DesktopCommandRoute::UiDialogOpener {
                kind: super::DesktopDialogOpener::DeleteSheetConfirm,
                target_sheet_id: Some(String::from("ds-1")),
                query: None,
            }
        );

        // Dispatching native MenuAction for a sheet with dependents opens the confirmation modal without mutating the doc.
        let outcome = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("sheet.delete") })?;
        assert!(outcome.handled);
        assert!(rt.window(wid)?.app.egui_views.leading_dock.delete_confirm.is_some());
        assert!(rt.window(wid)?.app.document().data_sheet(&SheetId::new("ds-1")).is_some());

        // Clear modal, switch to leaf sheet, and verify leaf deletes directly with cascade: false.
        rt.window_mut(wid)?.app.egui_views.leading_dock.delete_confirm = None;
        rt.window_mut(wid)?.app.execute_command("sheet.select", json!({ "sheet_id": "ds-leaf" })).map_err(|e| e.to_string())?;
        let leaf_out = rt.dispatch(DesktopHostEvent::MenuAction { window_id: wid, command_id: String::from("sheet.delete") })?;
        assert!(leaf_out.handled);
        assert!(rt.window(wid)?.app.egui_views.leading_dock.delete_confirm.is_none());
        assert!(rt.window(wid)?.app.document().data_sheet(&SheetId::new("ds-leaf")).is_none());

        // With no active sheet (even while ds-1 still exists), native route refuses rather than falling back.
        let mut no_active_doc = rt.window(wid)?.app.document().clone();
        no_active_doc.active_sheet_id = None;
        *rt.window_mut(wid)?.app.session_mut() = Session::from_document(no_active_doc);
        let err = super::resolve_desktop_command_route(&rt.window(wid)?.app, None, "sheet.delete")
            .expect_err("sheet.delete must refuse when active_sheet_id is None");
        assert!(err.contains("no active sheet"), "unexpected error: {err}");
        Ok(())
    }
}

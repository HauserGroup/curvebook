#![forbid(unsafe_code)]

//! Interactive `eframe` + `egui` + `wgpu` native desktop window host for CurveBook.

use curvebook_math::SafeClamp;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_text::TrueTypeFont;
#[cfg(test)]
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::rasterizer::EguiScreenshotRegions;
use curvebook_ui_egui::egui_shell::{FrameInspectMeta, GeometryStamp, PendingUiIntents, Tokens, UiIntent, UiIntentOutcome, inspect_bridge};
use curvebook_ui_egui::i18n;
use curvebook_ui_egui::interaction::KeyModifiers;
use curvebook_ui_egui::{NoticeKey, NoticeSeverity, StatusNotice, is_desktop_host_routed_command, notice_key_for_command};
use eframe::egui;

use crate::desktop_host::{
    CloseDisposition, DesktopEventOutcome, DesktopHostEvent, DesktopHostRuntime, DesktopWindowId, match_routed_desktop_shortcut,
};
pub use crate::desktop_host::{
    DEFAULT_TEMPLATE_FILE_NAME, NATIVE_OPEN_FILE_EXTENSIONS, NATIVE_TEMPLATE_FILE_EXTENSIONS, NativeFileDialogAdapter, NativeFileDialogKind,
    NativeFileDialogRequest, execute_native_import_at_path, menu_action_triggers_native_file_dialog, native_import_replaces_project_file_path,
};

/// Production OS file-dialog backend powered by [`rfd::FileDialog`].
#[derive(Debug, Default)]
pub struct RfdNativeFileDialogAdapter;

impl NativeFileDialogAdapter for RfdNativeFileDialogAdapter {
    fn pick(&self, request: &NativeFileDialogRequest) -> Result<Option<PathBuf>, String> {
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

const MIN_WINDOW_WIDTH_PT: f32 = 640.0;
const MIN_WINDOW_HEIGHT_PT: f32 = 420.0;
const DEFAULT_WINDOW_WIDTH_PT: f32 = 1280.0;
const DEFAULT_WINDOW_HEIGHT_PT: f32 = 800.0;

type CleanupHook = Box<dyn FnOnce(&mut DesktopHostRuntime) -> Result<(), String>>;

use crate::live_control::{DeferredLiveRequest, PendingLiveUiAction};
pub use crate::live_control::{LiveControlChannel, LiveControlPostHook, LiveControlRequest};

/// Build `egui` font definitions using `curvebook_ui_egui::egui_shell::fonts`, optionally prepending an extra CLI TTF override.
#[must_use]
pub fn build_egui_font_definitions(extra_ttf: Option<&[u8]>) -> egui::FontDefinitions {
    let mut defs = curvebook_ui_egui::egui_shell::fonts::build_egui_font_definitions().definitions;
    if let Some(bytes) = extra_ttf
        && TrueTypeFont::parse(bytes).is_some()
    {
        let key = String::from("cli-ttf-override");
        let mut font_data = egui::FontData::from_owned(bytes.to_vec());
        font_data.tweak = curvebook_ui_egui::egui_shell::fonts::primary_face_tweaks(bytes, 0).0;
        defs.font_data.insert(key.clone(), Arc::new(font_data));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            defs.families.entry(family).or_default().insert(0, key.clone());
        }
    }
    defs
}

/// Build and install CurveBook's desktop font definitions (including `BOLD_FONT_FAMILY` and
/// `ALIGNED_NUMERAL_FONT_FAMILY` metadata) into `ctx`.
pub fn install_desktop_font_definitions(ctx: &egui::Context, extra_ttf: Option<&[u8]>) {
    let fonts = build_egui_font_definitions(extra_ttf);
    curvebook_ui_egui::egui_shell::fonts::install_font_definitions(ctx, fonts);
    ctx.all_styles_mut(|style| {
        style.visuals.text_options.font_hinting = curvebook_ui_egui::egui_shell::Tokens::platform_font_hinting_for(cfg!(target_os = "macos"));
    });
}

/// Interactive `eframe::App` wrapping a [`DesktopHostRuntime`] session.
fn has_non_null_field(params: &serde_json::Value, key: &str) -> bool {
    params.get(key).is_some_and(|v| !v.is_null())
}

pub(crate) fn should_bypass_native_file_picker(command_id: &str, params: &serde_json::Value) -> bool {
    match command_id {
        "project.merge" => has_non_null_field(params, "bytes_base64"),
        "project.exportPzfx" | "project.exportPrism" => has_non_null_field(params, "path") || has_non_null_field(params, "return_bytes"),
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
        "export.svg"
        | "file.export_svg"
        | "graph.exportSvg"
        | "export.pdf"
        | "file.export_pdf"
        | "graph.exportPdf"
        | "export.png"
        | "file.export_png"
        | "graph.exportPng"
        | "export.tiff"
        | "export.jpg"
        | "graph.exportEmf"
        | "layout.exportEmf"
        | "table.exportCsv"
        | "analysis.exportJson"
        | "analysis.exportCsv"
        | "result.generateReport"
        | "project.saveTemplate" => has_non_null_field(params, "path"),
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PendingPostSaveAction {
    CloseWindow { quit_in_progress: bool },
    UnsavedPrompt(curvebook_ui_egui::egui_shell::app_modals::UnsavedChangesPromptContext),
}

pub struct CurveBookNativeApp {
    pub(crate) runtime: DesktopHostRuntime,
    pub(crate) primary_window_id: DesktopWindowId,
    last_active_sheet_id: Option<curvebook_doc::SheetId>,
    pub(crate) last_frame_size: [u32; 2],
    pub(crate) last_scale_factor: f32,
    last_title: String,
    hovered_paths_active: bool,
    pub(crate) close_dialog_open: bool,
    pub(crate) quit_in_progress: bool,
    pending_post_save_action: Option<(DesktopWindowId, PendingPostSaveAction)>,
    window_switcher_rects: std::collections::BTreeMap<DesktopWindowId, (egui::Rect, egui::Rect)>,
    pub(crate) close_confirmed: bool,
    graphics_device_notice: Option<StatusNotice>,
    mounted_live_notice_event_id: Option<u64>,
    last_non_toast_focus_id: Option<egui::Id>,
    on_exit_cleanup: Option<CleanupHook>,
    pub(crate) live_control: Option<LiveControlChannel>,
    pub(crate) frame_seq: u64,
    pub(crate) last_geometry_stamp: Option<GeometryStamp>,
    pub(crate) inspect_meta: FrameInspectMeta,
    pub(crate) last_regions: EguiScreenshotRegions,
    pub(crate) pending_intents: PendingUiIntents,
    discarded_carry_passes: u8,
    pub(crate) deferred_live_requests: Vec<DeferredLiveRequest>,
    pub(crate) pending_synthetic_egui_batches: VecDeque<Vec<egui::Event>>,
    pub(crate) pending_live_action: Option<PendingLiveUiAction>,
    pub(crate) pending_live_outcomes: Vec<UiIntentOutcome>,
    pub(crate) pending_live_error: Option<curvebook_engine::EngineError>,
    pub(crate) pending_live_ever_wanted_kb: bool,
    pub(crate) last_egui_wants_kb: bool,
    menu_popup_was_open: bool,
    pending_workspace_layout_persist: bool,
    logic_ran_for_pass: bool,
    pending_device_lost: Option<Arc<curvebook_platform::sync::Mutex<Option<String>>>>,
    interactive_graphics_dialogs: bool,
    pending_os_open_files: crate::mac_menu::OsOpenFileQueue,
    #[cfg(target_os = "macos")]
    mac_menu_host: crate::mac_menu::MacNativeMenuHost,
    #[cfg(target_os = "macos")]
    last_mac_menu_fingerprint: Option<MacMenuFingerprint>,
}

#[cfg(target_os = "macos")]
type MacMenuFingerprint = (
    DesktopWindowId,
    u64,
    String,
    curvebook_ui_egui::menus::ShortcutRegistry,
    bool,
    Option<curvebook_doc::SheetId>,
    bool,
    usize,
    usize,
    bool,
    bool,
    bool,
);

#[cfg(target_os = "macos")]
fn mac_menu_fingerprint(win: &crate::desktop_host::DesktopWindowSession) -> MacMenuFingerprint {
    let app = win.app();
    (
        win.id(),
        app.mutation_seq(),
        app.locale.clone(),
        app.shortcuts.clone(),
        win.in_window_menus(),
        app.document().active_sheet_id.clone(),
        app.inline_editor.active,
        app.session().undo_depth(),
        app.session().redo_depth(),
        app.session().is_dirty(),
        app.grid.tool.active.is_some(),
        app.egui_views.trailing_studio.has_effective_pending_edit(app.document()),
    )
}

struct RemainingUiIntentOutcome {
    committed: bool,
    unsaved_action: Option<curvebook_ui_egui::egui_shell::app_modals::UnsavedCloseAction>,
    unsaved_context: Option<curvebook_ui_egui::egui_shell::app_modals::UnsavedChangesPromptContext>,
    write_conflict_action:
        Option<(curvebook_ui_egui::egui_shell::app_modals::WriteConflictAction, curvebook_ui_egui::egui_shell::app_modals::WriteConflictPrompt)>,
}

impl CurveBookNativeApp {
    /// Construct a native app host wrapping an already-initialized [`DesktopHostRuntime`].
    pub fn new(mut runtime: DesktopHostRuntime, primary_window_id: DesktopWindowId, on_exit_cleanup: Option<CleanupHook>) -> Self {
        if !runtime.has_file_dialog_adapter() {
            runtime.set_file_dialog_adapter(Arc::new(RfdNativeFileDialogAdapter));
        }
        for win_id in runtime.window_ids() {
            if let Ok(win) = runtime.window_mut(win_id) {
                win.app_mut().host_draws_status_toast = true;
            }
        }
        Self {
            runtime,
            primary_window_id,
            last_active_sheet_id: None,
            last_frame_size: [0, 0],
            last_scale_factor: 0.0,
            last_title: String::new(),
            hovered_paths_active: false,
            close_dialog_open: false,
            quit_in_progress: false,
            pending_post_save_action: None,
            window_switcher_rects: std::collections::BTreeMap::new(),
            close_confirmed: false,
            graphics_device_notice: None,
            mounted_live_notice_event_id: None,
            last_non_toast_focus_id: None,
            on_exit_cleanup,
            live_control: None,
            frame_seq: 0,
            last_geometry_stamp: None,
            inspect_meta: FrameInspectMeta::default(),
            last_regions: EguiScreenshotRegions::default(),
            pending_intents: PendingUiIntents::default(),
            discarded_carry_passes: 0,
            deferred_live_requests: Vec::new(),
            pending_synthetic_egui_batches: VecDeque::new(),
            pending_live_action: None,
            pending_live_outcomes: Vec::new(),
            pending_live_error: None,
            pending_live_ever_wanted_kb: false,
            last_egui_wants_kb: false,
            menu_popup_was_open: false,
            pending_workspace_layout_persist: false,
            logic_ran_for_pass: false,
            pending_device_lost: None,
            interactive_graphics_dialogs: false,
            pending_os_open_files: crate::mac_menu::OsOpenFileQueue::new(),
            #[cfg(target_os = "macos")]
            mac_menu_host: crate::mac_menu::MacNativeMenuHost::new(),
            #[cfg(target_os = "macos")]
            last_mac_menu_fingerprint: None,
        }
    }

    /// Borrow the macOS native menu host mirror (for headless parity inspection and windowed sync).
    #[cfg(target_os = "macos")]
    #[must_use]
    pub const fn mac_menu_host(&self) -> &crate::mac_menu::MacNativeMenuHost {
        &self.mac_menu_host
    }

    /// Synchronize macOS `muda` menu descriptors (and live `NSMenu` only if attached on main thread).
    #[cfg(target_os = "macos")]
    pub fn sync_macos_menu_for_window(&mut self, window_id: DesktopWindowId) {
        if let Ok(win) = self.runtime.window(window_id) {
            let chrome = win.chrome_state();
            if let Err(err) = self.mac_menu_host.sync_from_chrome(&chrome) {
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("macos.menu_sync"))));
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn attach_macos_menus_on_windowed_startup(&mut self) {
        let win_id = self.active_window_id();
        if let Ok(win) = self.runtime.window(win_id) {
            let chrome = win.chrome_state();
            if !chrome.menu_bar_visible
                && let Err(err) = self.mac_menu_host.attach_to_nsapp_for_windowed_host(&chrome)
            {
                self.set_window_notice(win_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("macos.menu_attach"))));
            }
        }
    }

    /// Attach a [`LiveControlChannel`] so inbound control requests share this live desktop window.
    #[must_use]
    pub fn with_live_control(mut self, control: LiveControlChannel) -> Self {
        self.live_control = Some(control);
        self
    }

    fn with_device_lost_slot(mut self, slot: Arc<curvebook_platform::sync::Mutex<Option<String>>>, interactive_dialogs: bool) -> Self {
        self.pending_device_lost = Some(slot);
        self.interactive_graphics_dialogs = interactive_dialogs;
        self
    }

    fn poll_pending_device_lost(&mut self) {
        let diagnostic = self.pending_device_lost.as_ref().and_then(|slot| slot.lock().ok().and_then(|mut guard| guard.take()));
        if let Some(msg) = diagnostic {
            self.graphics_device_notice =
                Some(StatusNotice::new(NoticeSeverity::Error, msg.clone(), None, Some(NoticeKey::Operation(String::from("graphics.device_lost")))));
            if self.interactive_graphics_dialogs {
                show_native_graphics_error_dialog("CurveBook Graphics Device Lost", &msg);
            }
        }
    }

    /// Queue a filesystem path on this host instance for OS open-file routing on the next
    /// [`Self::step_logic`] pass (`R30.4`).
    pub fn enqueue_os_open_file(&mut self, path: PathBuf) -> bool {
        self.pending_os_open_files.enqueue_path(path)
    }

    /// Parse and queue `file://` URLs or filesystem paths on this host instance (`R30.4`).
    pub fn enqueue_os_open_file_urls<'a, I: IntoIterator<Item = &'a str>>(&mut self, urls: I) -> usize {
        self.pending_os_open_files.enqueue_file_urls(urls)
    }

    /// Drain any queued cold-launch or warm-launch OS open-file paths and route them against the
    /// active desktop window without silently discarding unsaved edits (`R30.4` / `CB-183`).
    pub fn drain_os_open_files(&mut self, ctx: Option<&egui::Context>) -> bool {
        let global_paths = crate::mac_menu::drain_pending_os_open_files();
        if !global_paths.is_empty() {
            self.pending_os_open_files.enqueue_paths(global_paths);
        }
        let paths = self.pending_os_open_files.drain_all();
        if paths.is_empty() {
            return false;
        }
        let mut target_window_id = self.active_window_id();
        let mut opened_project_in_batch = false;
        let mut open_errors: Vec<String> = Vec::new();
        for path in paths {
            if let Err(err) = self.flush_pending_studio_edit(target_window_id) {
                open_errors.push(err);
                break;
            }
            let force_new_window = self.close_dialog_open || opened_project_in_batch;
            match self.runtime.handle_os_open_file(target_window_id, path, force_new_window) {
                Ok(outcome) => {
                    if let Some(opened_id) = outcome.opened_window_id {
                        target_window_id = opened_id;
                        self.on_active_window_switched();
                        opened_project_in_batch = true;
                    } else if outcome.action == "os_open_file.focused_existing"
                        && let Some(existing_id) = outcome.window_id
                        && existing_id != target_window_id
                    {
                        target_window_id = existing_id;
                        self.on_active_window_switched();
                    } else if outcome.action == "file.dropped_loaded_in_window" {
                        opened_project_in_batch = true;
                    }
                }
                Err(err) => {
                    open_errors.push(err);
                }
            }
        }
        if !open_errors.is_empty() {
            self.set_window_status_banner(target_window_id, open_errors.join("; "));
        }
        if let Some(ctx_ref) = ctx {
            ctx_ref.request_repaint();
        }
        true
    }

    /// Borrow the underlying [`DesktopHostRuntime`].
    #[must_use]
    pub const fn runtime(&self) -> &DesktopHostRuntime {
        &self.runtime
    }

    /// Mutably borrow the underlying [`DesktopHostRuntime`].
    pub fn runtime_mut(&mut self) -> &mut DesktopHostRuntime {
        &mut self.runtime
    }

    /// Whether shutdown was confirmed (for example via `app.quit` over `--control`).
    #[must_use]
    pub const fn close_confirmed(&self) -> bool {
        self.close_confirmed
    }

    /// Whether the unsaved-changes confirmation modal is currently open.
    #[must_use]
    pub const fn close_dialog_open(&self) -> bool {
        self.close_dialog_open
    }

    /// Whether OS files are currently hovered over the desktop window drop target.
    #[must_use]
    pub const fn is_drop_hover_active(&self) -> bool {
        self.hovered_paths_active
    }

    /// Currently visible structured notice (host graphics-device notice if active, else active window's notice; `R10.58`).
    #[must_use]
    pub fn active_notice(&self) -> Option<&StatusNotice> {
        self.graphics_device_notice
            .as_ref()
            .or_else(|| self.runtime.window(self.active_window_id()).ok().and_then(|w| w.app().canvas_dialogs.active_notice()))
    }

    /// Structured notice currently owned by `window_id`, if any (`R10.58`).
    #[must_use]
    pub fn window_notice(&self, window_id: DesktopWindowId) -> Option<&StatusNotice> {
        self.runtime.window(window_id).ok().and_then(|w| w.app().canvas_dialogs.active_notice())
    }

    /// Host-owned graphics-device notice, if any (`R10.58`).
    #[must_use]
    pub const fn graphics_device_notice(&self) -> Option<&StatusNotice> {
        self.graphics_device_notice.as_ref()
    }

    /// Current top-bar error or warning banner text for the active window (or host graphics error), if any.
    #[must_use]
    pub fn status_banner(&self) -> Option<&str> {
        self.active_notice().map(|n| n.message.as_str())
    }

    /// Optional actionable remediation paired with [`Self::status_banner`], if any (`R10.48`).
    #[must_use]
    pub fn status_banner_remediation(&self) -> Option<&str> {
        self.active_notice().and_then(|n| n.remediation.as_deref())
    }

    /// Most recent frame geometry synchronization stamp (`GeometryStamp`).
    #[must_use]
    pub const fn geometry_stamp(&self) -> Option<GeometryStamp> {
        self.last_geometry_stamp
    }

    /// Borrow the latest settled [`FrameInspectMeta`] captured by the `egui` shell pass.
    #[must_use]
    pub const fn inspect_meta(&self) -> &FrameInspectMeta {
        &self.inspect_meta
    }

    fn clear_window_status_banner(&mut self, window_id: DesktopWindowId) {
        if let Ok(win) = self.runtime.window_mut(window_id) {
            win.app_mut().canvas_dialogs.clear_notice();
        }
    }

    fn clear_window_notice_if_key(&mut self, window_id: DesktopWindowId, key: &NoticeKey) {
        if let Ok(win) = self.runtime.window_mut(window_id) {
            win.app_mut().canvas_dialogs.clear_notice_if_key(key);
        }
    }

    pub(crate) fn set_window_notice(
        &mut self,
        window_id: DesktopWindowId,
        severity: NoticeSeverity,
        message: String,
        remediation: Option<String>,
        key: Option<NoticeKey>,
    ) {
        if let Ok(win) = self.runtime.window_mut(window_id) {
            win.app_mut().canvas_dialogs.publish_notice(severity, message, remediation, key);
        }
    }

    pub(crate) fn set_window_status_banner(&mut self, window_id: DesktopWindowId, message: String) {
        self.set_window_notice(window_id, NoticeSeverity::Error, message, None, None);
    }

    fn dispatch_spreadsheet_import_requests(&mut self, window_id: DesktopWindowId, requests: Vec<curvebook_ui_egui::SpreadsheetImportRequest>) {
        for req in requests {
            if let Err(err) = self.runtime.handle_spreadsheet_import_request(window_id, req) {
                self.set_window_status_banner(window_id, err);
            }
        }
    }

    fn dispatch_host_clipboard_intents(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        host_copy: bool,
        host_cut: bool,
        host_paste: bool,
    ) {
        if host_copy {
            self.dispatch_clipboard_copy(ctx, window_id);
        }
        if host_cut {
            self.dispatch_clipboard_cut(ctx, window_id);
        }
        if host_paste {
            match self.runtime.dispatch(DesktopHostEvent::ClipboardPaste { window_id, text_override: None }) {
                Ok(_) => self.clear_window_notice_if_key(window_id, &NoticeKey::Operation(String::from("clipboard"))),
                Err(err) => {
                    self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("clipboard"))))
                }
            }
        }
    }

    fn flush_pending_studio_edit(&mut self, window_id: DesktopWindowId) -> Result<(), String> {
        self.flush_studio_edits_at(window_id, None, false)
    }

    fn flush_studio_edits_at(&mut self, window_id: DesktopWindowId, now_secs: Option<f64>, queued_only: bool) -> Result<(), String> {
        let mut flushed_any = false;
        let flush_res: Result<(), (String, Option<String>)> = {
            let Ok(win) = self.runtime.window_mut(window_id) else {
                return Ok(());
            };
            let mut result = Ok(());
            for _ in 0..64 {
                let has_pending = if queued_only {
                    win.app().egui_views.trailing_studio.has_queued_pending_edits(win.app().document())
                } else {
                    win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document())
                };
                if !has_pending {
                    break;
                }
                let pending = {
                    let doc = win.app().document().clone();
                    if queued_only {
                        win.app_mut().egui_views.trailing_studio.take_next_queued_buffered_command(&doc)
                    } else {
                        win.app_mut().egui_views.trailing_studio.take_pending_buffered_command(&doc)
                    }
                };
                let Some((cmd_id, params)) = pending else {
                    break;
                };
                match win.execute_and_journal_engine(cmd_id, params) {
                    Ok(_) => {
                        flushed_any = true;
                        win.app_mut().egui_views.trailing_studio.acknowledge_flushed_edits();
                    }
                    Err(err) => {
                        win.app_mut().egui_views.trailing_studio.restore_failed_flush(now_secs);
                        result = Err((err.to_string(), err.remediation));
                        break;
                    }
                }
            }
            result
        };
        if let Err((message, remediation)) = flush_res {
            let key = if message.contains("recovery journal") || message.contains("recovery lease") {
                NoticeKey::RecoveryJournal
            } else {
                NoticeKey::Operation(String::from("studio.flush"))
            };
            self.set_window_notice(window_id, NoticeSeverity::Error, message.clone(), remediation, Some(key));
            return Err(message);
        }
        if flushed_any {
            self.clear_window_notice_if_key(window_id, &NoticeKey::RecoveryJournal);
            self.clear_window_notice_if_key(window_id, &NoticeKey::Operation(String::from("studio.flush")));
        }
        Ok(())
    }

    fn commit_remaining_ui_intents(
        &mut self,
        window_id: DesktopWindowId,
        mut remaining_intents: PendingUiIntents,
        now_secs: f64,
    ) -> RemainingUiIntentOutcome {
        if remaining_intents.is_empty() {
            return RemainingUiIntentOutcome { committed: false, unsaved_action: None, unsaved_context: None, write_conflict_action: None };
        }
        let Ok(win) = self.runtime.window_mut(window_id) else {
            return RemainingUiIntentOutcome { committed: false, unsaved_action: None, unsaved_context: None, write_conflict_action: None };
        };
        match win.commit_ui_intent_batch(&mut remaining_intents) {
            Ok(batch) => {
                win.app_mut().egui_views.trailing_studio.acknowledge_flushed_edits();
                if self.pending_live_action.is_some() {
                    self.pending_live_outcomes.extend(batch.outcomes().iter().cloned());
                    if self.pending_live_error.is_none()
                        && let Some(err) = batch.first_error()
                    {
                        self.pending_live_error = Some(err.clone());
                    }
                }
                let batch_had_error = batch.first_error().is_some();
                let unsaved_action = win.app_mut().egui_views.app_modals.pending_unsaved_action.take();
                let unsaved_context = win.app_mut().egui_views.app_modals.pending_unsaved_context.take();
                let write_conflict_action = win.app_mut().egui_views.app_modals.pending_write_conflict_action.take();
                if !batch_had_error {
                    // `commit_ui_intent_batch` already published any new notice (errors, export summaries,
                    // warnings, analysis failures) directly onto this window's `UiApp`. Only clear a prior
                    // recovery-journal failure once a journaled commit succeeds; never re-publish unchanged
                    // notices so Copied state and AccessKit event IDs remain stable (`R10.58`).
                    self.clear_window_notice_if_key(window_id, &NoticeKey::RecoveryJournal);
                }
                RemainingUiIntentOutcome { committed: true, unsaved_action, unsaved_context, write_conflict_action }
            }
            Err(journal_err) => {
                win.app_mut().egui_views.trailing_studio.restore_failed_flush(Some(now_secs));
                if self.pending_live_action.is_some() && self.pending_live_error.is_none() {
                    self.pending_live_error = Some(curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::IoError, journal_err.clone()));
                }
                self.set_window_notice(window_id, NoticeSeverity::Error, journal_err, None, Some(NoticeKey::RecoveryJournal));
                RemainingUiIntentOutcome { committed: false, unsaved_action: None, unsaved_context: None, write_conflict_action: None }
            }
        }
    }

    fn commit_pending_intents(&mut self, ctx: &egui::Context, window_id: DesktopWindowId, will_discard: bool) -> bool {
        if self.pending_intents.is_empty() || will_discard {
            // Preserve pass-0 intents across discarded layout passes (`R15-GUI-05`) until settled.
            return false;
        }
        let now_secs = ctx.input(|i| i.time);
        let staged_this_frame =
            self.runtime.window_mut(window_id).ok().is_some_and(|win| win.app_mut().egui_views.trailing_studio.take_staged_this_frame());
        if self.flush_studio_edits_at(window_id, Some(now_secs), staged_this_frame).is_err() {
            if let Ok(win) = self.runtime.window_mut(window_id) {
                win.app_mut().egui_views.trailing_studio.restore_failed_flush(Some(now_secs));
            }
            self.pending_intents = PendingUiIntents::default();
            return true;
        }
        let raw_intents = std::mem::take(&mut self.pending_intents);

        let mut remaining_intents = PendingUiIntents::default();
        let mut host_commands: Vec<(String, serde_json::Value)> = Vec::new();
        let mut spreadsheet_import_requests: Vec<curvebook_ui_egui::SpreadsheetImportRequest> = Vec::new();
        let mut close_modals_after_host_commands = false;
        let mut host_copy = false;
        let mut host_cut = false;
        let mut host_paste = false;
        let active_is_result = self.runtime.window(window_id).ok().is_some_and(|w| {
            let doc = w.app().document();
            doc.active_sheet_id.as_ref().is_some_and(|id| doc.result_sheet(id).is_some())
        });
        for intent in raw_intents.intents().iter().cloned() {
            match &intent {
                UiIntent::RequestSpreadsheetImport(req) => {
                    spreadsheet_import_requests.push(req.clone());
                }
                UiIntent::Exec(cmd)
                    if is_desktop_host_routed_command(cmd.command_id())
                        && cmd.to_wire_json().ok().is_some_and(|p| !should_bypass_native_file_picker(cmd.command_id(), &p)) =>
                {
                    if let Ok(params) = cmd.to_wire_json() {
                        host_commands.push((cmd.command_id().to_owned(), params));
                    }
                }
                UiIntent::Exec(cmd)
                    if matches!(
                        cmd.as_ref(),
                        curvebook_engine::EngineCommand::GraphInsertImage(p)
                            if p.path.is_none() && p.bytes_base64.is_none() && p.asset_id.is_none()
                    ) || matches!(
                        cmd.as_ref(),
                        curvebook_engine::EngineCommand::LayoutInsertImage(p)
                            if p.path.is_none() && p.bytes_base64.is_none() && p.asset_id.is_none()
                    ) =>
                {
                    if let Ok(params) = cmd.to_wire_json() {
                        host_commands.push((cmd.command_id().to_owned(), params));
                    }
                }
                UiIntent::UiCommand { command_id, params } | UiIntent::EngineCommand { command_id, params }
                    if is_desktop_host_routed_command(command_id) && !should_bypass_native_file_picker(command_id, params) =>
                {
                    host_commands.push((command_id.clone(), params.clone()));
                }
                UiIntent::EngineCommand { command_id, params }
                    if (command_id == "graph.insertImage" || command_id == "layout.insertImage")
                        && params.get("path").is_none()
                        && params.get("bytes_base64").is_none()
                        && params.get("asset_id").is_none() =>
                {
                    host_commands.push((command_id.clone(), params.clone()));
                }
                UiIntent::CloseAllModals if !host_commands.is_empty() => {
                    // Defer modal dismissal until after host-routed commands finish cleanly
                    // (`AUD-10-22` ExportFigure / CsvExportOptions error & cancel preservation).
                    close_modals_after_host_commands = true;
                }
                UiIntent::OpenProjectFile { initial_directory } => {
                    let params = match initial_directory {
                        Some(dir) if !dir.trim().is_empty() => serde_json::json!({ "directory": dir }),
                        _ => serde_json::json!({}),
                    };
                    host_commands.push((String::from("project.open"), params));
                }
                UiIntent::WorkspaceCopy { .. } if !active_is_result => {
                    host_copy = true;
                }
                UiIntent::GridCopySelection => {
                    host_copy = true;
                }
                UiIntent::GridCutSelection => {
                    host_cut = true;
                }
                UiIntent::GridPasteFromClipboard { .. } => {
                    host_paste = true;
                }
                _ => remaining_intents.push(intent),
            }
        }

        let prev_prefs = self.runtime.window(window_id).ok().map(|w| {
            (
                crate::desktop_host::capture_desktop_pref_fingerprint(w.app()),
                w.app().saved_descriptive_default().cloned(),
                w.app().saved_export_figure_default().cloned(),
            )
        });
        let RemainingUiIntentOutcome { committed: intent_committed, unsaved_action, unsaved_context, write_conflict_action } =
            self.commit_remaining_ui_intents(window_id, remaining_intents, now_secs);
        self.flush_changed_window_preferences(ctx, window_id, prev_prefs, intent_committed);
        if let Some(action) = unsaved_action {
            self.apply_egui_unsaved_close_action(ctx, window_id, action, unsaved_context);
        }
        if let Some((action, prompt)) = write_conflict_action {
            self.apply_egui_write_conflict_action(Some(ctx), window_id, action, prompt);
        }
        self.dispatch_spreadsheet_import_requests(window_id, spreadsheet_import_requests);
        self.dispatch_host_clipboard_intents(ctx, window_id, host_copy, host_cut, host_paste);
        let dialog_before_host = if close_modals_after_host_commands {
            self.runtime.window(window_id).ok().map(|w| w.app().canvas_dialogs.active_dialog.clone())
        } else {
            None
        };
        let mut all_host_cmds_completed = true;
        for (cmd_id, params) in host_commands {
            if !self.execute_menu_command_with_params(Some(ctx), window_id, &cmd_id, &params) {
                all_host_cmds_completed = false;
            }
        }
        if close_modals_after_host_commands
            && all_host_cmds_completed
            && let Ok(win) = self.runtime.window_mut(window_id)
            && dialog_before_host.as_ref().is_none_or(|before| win.app().canvas_dialogs.active_dialog == *before)
        {
            let mut close_intents = PendingUiIntents::default();
            close_intents.push(UiIntent::CloseAllModals);
            let _ = close_intents.commit_all_if_settled(win.app_mut(), false);
        }
        true
    }

    fn flush_changed_window_preferences(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        prev_prefs: Option<(
            crate::desktop_host::DesktopPrefFingerprint,
            Option<curvebook_doc::DescriptiveSpec>,
            Option<curvebook_ui_egui::dialogs_canvas::ExportFigureState>,
        )>,
        intent_committed: bool,
    ) {
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        let mut notify_now = false;
        if intent_committed && let (Some((prev_fp, prev_desc, prev_export)), Ok(win)) = (prev_prefs, self.runtime.window(window_id)) {
            let cur_fp = crate::desktop_host::capture_desktop_pref_fingerprint(win.app());
            let other_changed = cur_fp.host.locale != prev_fp.host.locale
                || cur_fp.host.theme_mode != prev_fp.host.theme_mode
                || cur_fp.host.ui_scale_bits != prev_fp.host.ui_scale_bits
                || cur_fp.host.shortcuts_json != prev_fp.host.shortcuts_json
                || cur_fp.host.recent_items != prev_fp.host.recent_items
                || cur_fp.compact_toolbar != prev_fp.compact_toolbar
                || win.app().saved_descriptive_default() != prev_desc.as_ref()
                || win.app().saved_export_figure_default() != prev_export.as_ref();
            let workspace_changed = cur_fp.host.workspace_layout != prev_fp.host.workspace_layout;
            if workspace_changed && pointer_down && !other_changed {
                self.pending_workspace_layout_persist = true;
            } else if other_changed || workspace_changed {
                self.pending_workspace_layout_persist = false;
                notify_now = true;
            }
        }
        if self.pending_workspace_layout_persist && !pointer_down {
            self.pending_workspace_layout_persist = false;
            notify_now = true;
        }
        if notify_now {
            self.runtime.notify_preferences_changed(window_id);
        }
    }

    fn apply_egui_unsaved_close_action(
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
                                self.pending_post_save_action = Some((window_id, PendingPostSaveAction::UnsavedPrompt(prompt_ctx)));
                            }
                        } else if !still_dirty {
                            self.resume_unsaved_prompt_context(window_id, prompt_context);
                        }
                    }
                    Err(err) => {
                        self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("project.save"))));
                    }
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
                        let quit = self.quit_in_progress;
                        self.pending_post_save_action = Some((window_id, PendingPostSaveAction::CloseWindow { quit_in_progress: quit }));
                    } else if still_dirty {
                        self.quit_in_progress = false;
                    } else {
                        self.resume_window_close_after_save(Some(ctx), window_id);
                    }
                }
                Err(err) => {
                    self.quit_in_progress = false;
                    self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("project.save"))));
                }
            },
            UnsavedCloseAction::DontSave => match self.runtime.dispatch(DesktopHostEvent::WindowCloseRequested { window_id, force: true }) {
                Ok(outcome) => self.apply_close_outcome(Some(ctx), &outcome),
                Err(err) => {
                    self.quit_in_progress = false;
                    self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("window.close"))));
                }
            },
            UnsavedCloseAction::Cancel => {
                self.close_dialog_open = false;
                self.quit_in_progress = false;
            }
        }
    }

    /// Execute one UI frame (polling live control requests, handling OS events, and rendering).
    /// Run once-per-frame non-rendering host logic (device-lost polling, live control intake,
    /// close arbitration, macOS native menu polling, export warnings, and deferred preference
    /// persistence). Called by [`eframe::App::logic`] before `ui()` (and even when minimized).
    pub fn step_logic(&mut self, ctx: &egui::Context) {
        self.frame_seq = self.frame_seq.wrapping_add(1);
        self.poll_pending_device_lost();
        let _ = self.poll_live_control(ctx);
        let initial_window_id = self.active_window_id();
        self.handle_close_request(ctx, initial_window_id);
        #[cfg(target_os = "macos")]
        if self.mac_menu_host.is_installed_for_nsapp() {
            let bar_window_id = self.active_window_id();
            let fp = self.runtime.window(bar_window_id).ok().map(mac_menu_fingerprint);
            if fp.is_some() && fp != self.last_mac_menu_fingerprint {
                self.sync_macos_menu_for_window(bar_window_id);
                self.last_mac_menu_fingerprint = fp;
            }
            while let Some(cmd_id) = self.mac_menu_host.poll_triggered_command_id() {
                self.execute_menu_command(Some(ctx), bar_window_id, &cmd_id);
            }
        }
        let _ = self.drain_os_open_files(Some(ctx));
        let active_window_id = self.active_window_id();
        if self.pending_workspace_layout_persist && !ctx.input(|i| i.pointer.any_down()) {
            self.pending_workspace_layout_persist = false;
            self.runtime.notify_preferences_changed(active_window_id);
        }
        self.logic_ran_for_pass = true;
    }

    /// Render one `egui` UI pass, ensuring [`Self::step_logic`] runs once on pass 0 when driven
    /// directly by headless tests outside [`eframe::App`].
    pub fn step_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if !std::mem::take(&mut self.logic_ran_for_pass) && ctx.current_pass_index() == 0 {
            self.step_logic(&ctx);
            self.logic_ran_for_pass = false;
        }
        self.step_ui_only(ui);
    }

    fn step_ui_only(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let initial_window_id = self.active_window_id();

        if let Ok(win) = self.runtime.window(initial_window_id) {
            let tokens = Tokens::from_theme_spec(&win.app().theme, &win.app().locale);
            tokens.apply_to_ctx_and_ui(&ctx, ui);
        }
        ctx.options_mut(|o| o.zoom_with_keyboard = false);

        self.menu_popup_was_open = egui::Popup::is_any_open(&ctx);
        let bar_window_id = self.active_window_id();
        if let Ok(win) = self.runtime.window_mut(bar_window_id) {
            let in_window_menus = win.in_window_menus();
            win.app_mut().host_draws_menu_bar = !in_window_menus;
            win.app_mut().host_draws_status_toast = true;
        }
        self.render_window_switcher_strip(ui);
        if !self.close_dialog_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Q)) {
            let quit_win_id = self.active_window_id();
            self.execute_menu_command(Some(&ctx), quit_win_id, "app.quit");
        }

        let input_window_id = self.active_window_id();
        let ppp = ctx.pixels_per_point().max(1.0);
        let available_rect = ui.available_rect_before_wrap();
        let active_sheet_id = self.runtime.window(input_window_id).map(|w| w.app().document().active_sheet_id.clone()).unwrap_or(None);

        if active_sheet_id != self.last_active_sheet_id {
            self.last_active_sheet_id = active_sheet_id;
            ctx.request_repaint();
        }

        let frame_had_scroll_input = ctx.input(|i| i.smooth_scroll_delta.length_sq() > 0.01);
        let prev_grid_scroll = self
            .runtime
            .window(input_window_id)
            .ok()
            .map(|w| (w.app().egui_views.column_grid.scroll_offset_pt, w.app().egui_views.center_stage.secondary_column_grid.scroll_offset_pt));
        let mut next_intents = PendingUiIntents::default();
        self.inspect_meta.clear();
        let report = if let Ok(win) = self.runtime.window_mut(input_window_id) {
            let mut views = std::mem::take(&mut win.app_mut().egui_views);
            let rep = inspect_bridge::render_egui_shell_frame_with_host(
                ui,
                win.app(),
                &mut views,
                &mut self.inspect_meta,
                &mut next_intents,
                self.close_dialog_open,
            );
            win.app_mut().egui_views = views;
            rep
        } else {
            inspect_bridge::ShellAboutFrameReport::default()
        };
        let post_grid_scroll = self
            .runtime
            .window(input_window_id)
            .ok()
            .map(|w| (w.app().egui_views.column_grid.scroll_offset_pt, w.app().egui_views.center_stage.secondary_column_grid.scroll_offset_pt));
        let scroll_active_this_frame = frame_had_scroll_input || (prev_grid_scroll.is_some() && post_grid_scroll != prev_grid_scroll);
        self.last_regions = report.regions;
        self.pending_intents.merge_pass(next_intents);
        self.menu_popup_was_open |= report.menu_popup_open;

        let canvas_rect = report.regions.canvas_rect_pt.unwrap_or(available_rect);
        self.sync_canvas_viewport(input_window_id, canvas_rect, ppp);
        if self.process_canvas_input_inner(ui, input_window_id) {
            ctx.request_repaint();
        }
        self.render_dnd_hover_overlay(ui);
        self.render_status_banner_toast(&ctx, input_window_id);

        let post_window_id = self.active_window_id();
        let will_discard = ctx.will_discard();
        let force_commit = will_discard && self.discarded_carry_passes >= 7;
        if will_discard && !force_commit {
            self.discarded_carry_passes = self.discarded_carry_passes.saturating_add(1);
            let _ = self.commit_pending_intents(&ctx, post_window_id, true);
            ctx.request_repaint();
        } else {
            self.discarded_carry_passes = 0;
            if self.commit_pending_intents(&ctx, post_window_id, false) {
                ctx.request_repaint();
            }
            if will_discard {
                ctx.request_repaint();
            }
        }
        let content_rect = ctx.content_rect();
        let ppp = ctx.pixels_per_point().clamp_or_lo(0.5, 8.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let phys_w = (content_rect.width() * ppp).round().max(1.0) as u32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let phys_h = (content_rect.height() * ppp).round().max(1.0) as u32;
        self.last_geometry_stamp = Some(GeometryStamp::from_context(self.frame_seq, &ctx, [phys_w, phys_h], !will_discard));
        let now_wants_kb = ctx.egui_wants_keyboard_input();
        if self.pending_live_action.is_some() {
            self.pending_live_ever_wanted_kb |= now_wants_kb;
        }
        if !will_discard {
            let had_pending = self.pending_live_action.is_some();
            self.flush_deferred_live_requests(&ctx, scroll_active_this_frame);
            if !had_pending && let Ok(win) = self.runtime.window_mut(post_window_id) {
                inspect_bridge::clear_stale_non_grid_textbox_focus(win.app_mut(), &self.inspect_meta, self.last_egui_wants_kb, now_wants_kb);
            }
            self.last_egui_wants_kb = now_wants_kb;
        }
        // Sync native window title AFTER post-render intent commits and deferred live-control
        // actions so title/dirty-marker updates take effect on the same frame (`AUD-06-06`).
        let final_window_id = self.active_window_id();
        self.sync_window_title(&ctx, final_window_id);
        if !self.pending_synthetic_egui_batches.is_empty() || self.pending_live_action.is_some() {
            ctx.request_repaint();
        }
    }

    /// Run shutdown cleanup, signal any attached live-control server to stop, and close all windows.
    pub fn finish_exit(&mut self) {
        crate::mac_menu::clear_os_open_file_repaint_ctx();
        self.drain_pending_control_on_exit();
        if let Some(cleanup) = self.on_exit_cleanup.take()
            && let Err(err) = cleanup(&mut self.runtime)
        {
            eprintln!("curvebook shutdown cleanup warning: {err}");
        }
        let _ = self.runtime.close_all_force();
    }

    pub(crate) fn active_window_id(&self) -> DesktopWindowId {
        self.runtime.focused_window_id().unwrap_or(self.primary_window_id)
    }

    pub(crate) fn sync_window_title(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        let Ok(win) = self.runtime.window(window_id) else {
            return;
        };
        let title = win.window_title();
        if title != self.last_title {
            self.last_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    fn on_active_window_switched(&mut self) {
        self.last_frame_size = [0, 0];
        self.last_scale_factor = 0.0;
        self.last_title.clear();
        self.hovered_paths_active = false;
        self.close_dialog_open = false;
        self.pending_workspace_layout_persist = false;
        self.pending_intents = PendingUiIntents::default();
        self.discarded_carry_passes = 0;
        #[cfg(target_os = "macos")]
        {
            self.last_mac_menu_fingerprint = None;
        }
    }

    /// Returns `true` when the multi-window switcher strip is currently displayed (`window_count() > 1`).
    #[must_use]
    pub fn is_window_switcher_visible(&self) -> bool {
        self.runtime.window_count() > 1
    }

    /// Returns `(switch_button_rect, close_button_rect)` in logical points for `window_id` from the last rendered frame.
    #[must_use]
    pub fn window_switcher_button_rects(&self, window_id: DesktopWindowId) -> Option<(egui::Rect, egui::Rect)> {
        self.window_switcher_rects.get(&window_id).copied()
    }

    fn window_switcher_labels(win: &crate::desktop_host::DesktopWindowSession, win_id: DesktopWindowId) -> (String, String) {
        let base_name = win
            .app()
            .session()
            .file_path()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map_or_else(|| format!("Untitled {}", win_id.0), ToOwned::to_owned);
        let dirty_mark = if win.has_unsaved_changes() { " *" } else { "" };
        let recovered_mark = if win.recovered_from_crash() { " [Recovered]" } else { "" };
        (format!("{base_name}{dirty_mark}{recovered_mark}"), base_name)
    }

    fn apply_window_switcher_action(&mut self, ctx: &egui::Context, switch_target: Option<DesktopWindowId>, close_target: Option<DesktopWindowId>) {
        if let Some(target_id) = switch_target {
            if let Some(prev_id) = self.runtime.focused_window_id()
                && prev_id != target_id
                && self.flush_pending_studio_edit(prev_id).is_err()
            {
                ctx.request_repaint();
                return;
            }
            if let Ok(changed) = self.runtime.focus_window(target_id)
                && changed
            {
                self.close_dialog_open = false;
                self.quit_in_progress = false;
                self.on_active_window_switched();
            }
            ctx.request_repaint();
        }
        if let Some(target_id) = close_target {
            self.quit_in_progress = false;
            if self.flush_pending_studio_edit(target_id).is_err() {
                ctx.request_repaint();
                return;
            }
            match self.runtime.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: target_id, force: false }) {
                Ok(outcome) => self.apply_close_outcome(Some(ctx), &outcome),
                Err(err) => {
                    self.set_window_notice(target_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("window.close"))))
                }
            }
            ctx.request_repaint();
        }
    }

    fn render_window_switcher_strip(&mut self, ui: &mut egui::Ui) {
        self.window_switcher_rects.clear();
        if self.runtime.window_count() <= 1 {
            return;
        }
        let ids = self.runtime.window_ids();
        let focused_id = self.runtime.focused_window_id();
        let mut switch_target: Option<DesktopWindowId> = None;
        let mut close_target: Option<DesktopWindowId> = None;

        egui::Panel::top("desktop.window_switcher").exact_size(26.0).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(egui::RichText::new(format!("Windows ({}):", ids.len())).small().strong());
                for win_id in ids {
                    let Ok(win) = self.runtime.window(win_id) else {
                        continue;
                    };
                    let (label, base_name) = Self::window_switcher_labels(win, win_id);
                    let is_focused = focused_id == Some(win_id);

                    let switch_btn = egui::Button::new(egui::RichText::new(&label).small()).selected(is_focused);
                    let switch_resp = ui.add(switch_btn);
                    if switch_resp.clicked() {
                        switch_target = Some(win_id);
                    }
                    let close_resp = ui.small_button("×").on_hover_text(format!("Close {base_name}"));
                    if close_resp.clicked() {
                        close_target = Some(win_id);
                    }
                    self.window_switcher_rects.insert(win_id, (switch_resp.rect, close_resp.rect));
                }
            });
        });

        self.apply_window_switcher_action(ui.ctx(), switch_target, close_target);
    }

    fn focus_and_prompt_unsaved(&mut self, ctx: Option<&egui::Context>, window_id: DesktopWindowId) {
        if self.runtime.focused_window_id() != Some(window_id) && self.runtime.focus_window(window_id).unwrap_or(false) {
            self.on_active_window_switched();
        }
        if let Some(ctx) = ctx {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.close_dialog_open = true;
    }

    pub(crate) fn apply_close_outcome(&mut self, ctx: Option<&egui::Context>, outcome: &DesktopEventOutcome) {
        if let Some(CloseDisposition::PromptUnsaved { window_id, .. }) = outcome.close_disposition {
            self.focus_and_prompt_unsaved(ctx, window_id);
            return;
        }
        if !matches!(outcome.close_disposition, Some(CloseDisposition::Closed)) {
            return;
        }
        self.close_dialog_open = false;
        if self.runtime.window_count() > 0 && self.quit_in_progress {
            match self.runtime.request_app_quit(None, false) {
                Ok(next_outcome) => {
                    if let Some(CloseDisposition::PromptUnsaved { window_id, .. }) = next_outcome.close_disposition {
                        self.focus_and_prompt_unsaved(ctx, window_id);
                        return;
                    }
                }
                Err(err) => {
                    self.quit_in_progress = false;
                    let active_id = self.active_window_id();
                    self.set_window_notice(active_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("app.quit"))));
                }
            }
        }
        if self.runtime.window_count() > 0 {
            if let Some(ctx) = ctx {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            self.close_confirmed = false;
            self.on_active_window_switched();
        } else {
            self.quit_in_progress = false;
            self.close_confirmed = true;
            if let Some(ctx) = ctx {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn handle_close_request(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.close_confirmed {
            return;
        }
        self.quit_in_progress = false;
        if self.flush_pending_studio_edit(window_id).is_err() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            return;
        }
        match self.runtime.dispatch(DesktopHostEvent::WindowCloseRequested { window_id, force: false }) {
            Ok(outcome) => {
                self.apply_close_outcome(Some(ctx), &outcome);
            }
            Err(err) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("window.close"))));
                self.close_dialog_open = true;
            }
        }
    }

    /// Dispatch a desktop host or UI menu command for the currently active window inside a live frame.
    pub fn trigger_menu_action(&mut self, ctx: &egui::Context, command_id: &str) {
        let win_id = self.active_window_id();
        self.execute_menu_command(Some(ctx), win_id, command_id);
    }

    fn execute_menu_command(&mut self, ctx: Option<&egui::Context>, window_id: DesktopWindowId, command_id: &str) {
        let _ = self.execute_menu_command_with_params(ctx, window_id, command_id, &serde_json::json!({}));
    }

    fn execute_menu_command_with_params(
        &mut self,
        ctx: Option<&egui::Context>,
        window_id: DesktopWindowId,
        command_id: &str,
        params: &serde_json::Value,
    ) -> bool {
        if command_id == "edit.copy"
            && let Some(ctx_ref) = ctx
            && (ctx_ref.text_edit_focused() || curvebook_ui_egui::egui_shell::has_label_text_selection(ctx_ref))
        {
            self.pending_synthetic_egui_batches.push_back(vec![egui::Event::Copy]);
            ctx_ref.request_repaint();
            return true;
        }
        if self.flush_pending_studio_edit(window_id).is_err() {
            return false;
        }
        if command_id == "app.preferences" {
            if let Ok(win) = self.runtime.window_mut(window_id) {
                let shortcuts = win.app().shortcuts.clone();
                win.app_mut().egui_views.app_modals.open_preferences(&shortcuts, None);
            }
            return true;
        }
        if let Some(native_result) = self.try_handle_native_file_command_with_params(window_id, command_id, params) {
            match native_result {
                Ok(completed) => {
                    return completed;
                }
                Err(err) => {
                    self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(notice_key_for_command(command_id)));
                    return false;
                }
            }
        }
        if matches!(command_id, "app.quit" | "file.quit") {
            for win_id in self.runtime.window_ids() {
                if self.flush_pending_studio_edit(win_id).is_err() {
                    return false;
                }
            }
            self.quit_in_progress = true;
        } else if matches!(command_id, "window.close" | "file.close") {
            self.quit_in_progress = false;
        }
        match self.runtime.dispatch(DesktopHostEvent::MenuAction { window_id, command_id: command_id.to_string() }) {
            Ok(outcome) => {
                if outcome.close_disposition.is_some() {
                    self.apply_close_outcome(ctx, &outcome);
                } else if outcome.opened_window_id.is_some() {
                    self.quit_in_progress = false;
                    self.on_active_window_switched();
                }
                if outcome.command_id.as_deref().is_some_and(|c| matches!(c, "edit.copy" | "edit.cut")) {
                    self.apply_clipboard_outcome_status(window_id, &outcome);
                    if let Some(ctx_ref) = ctx {
                        self.maybe_sync_plain_text_fallback(ctx_ref, &outcome);
                    }
                } else if outcome.handled {
                    self.clear_window_notice_if_key(window_id, &notice_key_for_command(command_id));
                }
                true
            }
            Err(err) => {
                self.quit_in_progress = false;
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(notice_key_for_command(command_id)));
                false
            }
        }
    }

    fn try_handle_native_file_command_with_params(
        &mut self,
        window_id: DesktopWindowId,
        command_id: &str,
        params: &serde_json::Value,
    ) -> Option<Result<bool, String>> {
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
                if let Some(warn_banner) = curvebook_ui_egui::format_figure_export_warnings_banner(&warning_lines) {
                    let already_published = self
                        .window_notice(target_window)
                        .is_some_and(|n| n.severity == NoticeSeverity::Warning && n.message == warn_banner && n.key == Some(NoticeKey::FigureExport));
                    if !already_published {
                        self.set_window_notice(target_window, NoticeSeverity::Warning, warn_banner, None, Some(NoticeKey::FigureExport));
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

    fn resume_unsaved_prompt_context(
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
                _ => {
                    commit.push(UiIntent::CommitImportDataPreview);
                }
            }
            if let Err(err) = win.commit_ui_intent_batch(&mut commit) {
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::RecoveryJournal));
            }
        }
    }

    fn resume_window_close_after_save(&mut self, ctx: Option<&egui::Context>, window_id: DesktopWindowId) {
        match self.runtime.dispatch(DesktopHostEvent::WindowCloseRequested { window_id, force: false }) {
            Ok(outcome) => self.apply_close_outcome(ctx, &outcome),
            Err(err) => {
                self.quit_in_progress = false;
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("window.close"))));
            }
        }
    }

    fn clear_pending_post_save_action_for(&mut self, window_id: DesktopWindowId) {
        if self.pending_post_save_action.as_ref().is_some_and(|(wid, _)| *wid == window_id) {
            self.pending_post_save_action = None;
        }
    }

    fn apply_egui_write_conflict_action(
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
                self.quit_in_progress = false;
            }
            WriteConflictAction::SaveAs => match self.handle_native_save(window_id, true) {
                Ok(()) => self.maybe_resume_pending_post_save_action(ctx, window_id),
                Err(err) => {
                    self.clear_pending_post_save_action_for(window_id);
                    self.quit_in_progress = false;
                    self.set_window_status_banner(window_id, err);
                }
            },
            WriteConflictAction::Overwrite => match self.runtime.dispatch_native_save_overwrite(window_id, PathBuf::from(&prompt.path)) {
                Ok(_) => self.maybe_resume_pending_post_save_action(ctx, window_id),
                Err(err) => {
                    self.clear_pending_post_save_action_for(window_id);
                    self.quit_in_progress = false;
                    self.set_window_status_banner(window_id, err);
                }
            },
        }
    }

    fn maybe_resume_pending_post_save_action(&mut self, ctx: Option<&egui::Context>, window_id: DesktopWindowId) {
        let conflict_open = self.runtime.window(window_id).is_ok_and(|w| w.app().egui_views.app_modals.write_conflict_prompt.is_some());
        if conflict_open {
            // Save As hit another write conflict; keep the pending action until resolved or cancelled.
            return;
        }
        let still_dirty = self.runtime.window(window_id).map(|w| w.has_unsaved_changes()).unwrap_or(true);
        let pending = if self.pending_post_save_action.as_ref().is_some_and(|(wid, _)| *wid == window_id) {
            self.pending_post_save_action.take().map(|(_, action)| action)
        } else {
            None
        };
        if still_dirty {
            self.quit_in_progress = false;
            return;
        }
        match pending {
            Some(PendingPostSaveAction::CloseWindow { quit_in_progress }) => {
                self.quit_in_progress = self.quit_in_progress || quit_in_progress;
                self.resume_window_close_after_save(ctx, window_id);
            }
            Some(PendingPostSaveAction::UnsavedPrompt(prompt_ctx)) => {
                self.resume_unsaved_prompt_context(window_id, Some(prompt_ctx));
            }
            None => {}
        }
    }

    fn handle_native_save(&mut self, window_id: DesktopWindowId, force_dialog: bool) -> Result<(), String> {
        let cmd = if force_dialog { "file.save_as" } else { "project.save" };
        let _ = self.runtime.dispatch_native_file_command(window_id, cmd)?;
        Ok(())
    }

    fn sync_canvas_viewport(&mut self, window_id: DesktopWindowId, canvas_rect: egui::Rect, ppp: f32) {
        let clamped_ppp = ppp.max(1.0);
        if (clamped_ppp - self.last_scale_factor).abs() > 0.001 {
            self.last_scale_factor = clamped_ppp;
            let _ = self.runtime.dispatch(DesktopHostEvent::ScaleFactorChanged { window_id, scale_factor: clamped_ppp });
        }

        let width_px = ((canvas_rect.width() * clamped_ppp).round().max(1.0)) as u32;
        let height_px = ((canvas_rect.height() * clamped_ppp).round().max(1.0)) as u32;
        if [width_px, height_px] != self.last_frame_size {
            self.last_frame_size = [width_px, height_px];
            let _ = self.runtime.dispatch(DesktopHostEvent::Resized { window_id, width_px, height_px });
        }
    }

    /// Process host-level `egui` file drag-and-drop and global desktop shortcut events.
    pub fn process_canvas_input(&mut self, ui: &egui::Ui, window_id: DesktopWindowId) {
        let _ = self.process_canvas_input_inner(ui, window_id);
    }

    fn process_canvas_input_inner(&mut self, ui: &egui::Ui, window_id: DesktopWindowId) -> bool {
        let (events, raw_hovered, raw_dropped) = ui.ctx().input(|i| (i.events.clone(), i.raw.hovered_files.clone(), i.raw.dropped_files.clone()));

        let dnd_acted = self.dispatch_file_dnd(window_id, &raw_hovered, &raw_dropped);
        let key_acted = self.dispatch_egui_events(ui.ctx(), window_id, &events);
        dnd_acted || key_acted
    }

    fn window_has_blocking_modal(&self, window_id: DesktopWindowId) -> bool {
        self.close_dialog_open || self.runtime.window(window_id).is_ok_and(|w| w.app().has_open_modal())
    }

    fn dispatch_file_dnd(&mut self, window_id: DesktopWindowId, hovered: &[egui::HoveredFile], dropped: &[egui::DroppedFileHandle]) -> bool {
        let mut acted = false;
        let modal_open_before = self.window_has_blocking_modal(window_id);
        let hovered_paths: Vec<PathBuf> = hovered.iter().filter_map(|f| f.path.clone()).collect();
        if !hovered.is_empty() && !modal_open_before {
            self.hovered_paths_active = true;
            let _ = self.runtime.dispatch(DesktopHostEvent::FileHovered { window_id, paths: hovered_paths });
            acted = true;
        } else if self.hovered_paths_active {
            self.hovered_paths_active = false;
            let _ = self.runtime.dispatch(DesktopHostEvent::FileHoverCancelled { window_id });
            acted = true;
        }

        if dropped.is_empty() {
            return acted;
        }
        self.hovered_paths_active = false;
        let _ = self.runtime.dispatch(DesktopHostEvent::FileHoverCancelled { window_id });
        if modal_open_before {
            self.set_window_notice(
                window_id,
                NoticeSeverity::Error,
                String::from("Cannot drop files while a dialog is open. Close or finish the current dialog first."),
                None,
                Some(NoticeKey::Operation(String::from("file.drop"))),
            );
            return true;
        }

        acted = true;
        // Track the active drop target across a multi-file batch so dropping a project + CSV
        // routes follow-up files into the newly opened project window, join all errors rather than
        // overwriting earlier failures (`AUD-06-13`), and stop immediately if an earlier drop opens
        // a modal prompt so subsequent files are never imported behind an active modal (`GAP-07-04`).
        let mut target_window_id = window_id;
        let mut drop_errors: Vec<String> = Vec::new();
        for (idx, file) in dropped.iter().enumerate() {
            if idx > 0 && self.window_has_blocking_modal(target_window_id) {
                let skipped: Vec<String> = dropped
                    .get(idx..)
                    .unwrap_or_default()
                    .iter()
                    .map(|f| f.path().file_name().and_then(|n| n.to_str()).map_or_else(|| f.path().display().to_string(), str::to_owned))
                    .collect();
                drop_errors.push(format!(
                    "Skipped {} while an import dialog is open; finish the dialog before dropping additional files.",
                    skipped.join(", ")
                ));
                break;
            }
            if let Err(err) = self.flush_pending_studio_edit(target_window_id) {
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
                    drop_errors.push(err);
                }
            }
        }
        if !drop_errors.is_empty() {
            self.set_window_notice(
                target_window_id,
                NoticeSeverity::Error,
                drop_errors.join("; "),
                None,
                Some(NoticeKey::Operation(String::from("file.drop"))),
            );
        } else {
            self.clear_window_notice_if_key(target_window_id, &NoticeKey::Operation(String::from("file.drop")));
        }
        acted
    }

    fn render_dnd_hover_overlay(&self, ui: &egui::Ui) {
        if !self.hovered_paths_active || self.window_has_blocking_modal(self.active_window_id()) {
            return;
        }
        let ctx = ui.ctx();
        let rect = ctx.content_rect();
        let hovered_names: Vec<String> = self
            .runtime
            .window(self.active_window_id())
            .map(|w| w.hovered_files().iter().filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_owned)).collect())
            .unwrap_or_default();
        let detail = if hovered_names.is_empty() {
            String::from("Drop .curvebook, .cbtemplate, .pzfx, .prism, .xlsx, .csv, or .tsv files to open or import")
        } else {
            format!("Drop to open or import: {}", hovered_names.join(", "))
        };
        egui::Area::new(egui::Id::unique("desktop.dnd_hover_overlay")).order(egui::Order::Foreground).interactable(false).fixed_pos(rect.min).show(
            ctx,
            |area_ui| {
                area_ui.set_min_size(rect.size());
                let painter = area_ui.painter();
                painter.rect_filled(rect, 0.0, egui::Color32::from_rgba_unmultiplied(15, 23, 42, 110));
                let card_rect = rect.shrink2(egui::vec2((rect.width() * 0.15).min(80.0), (rect.height() * 0.25).min(100.0)));
                painter.rect_filled(card_rect, 12.0, egui::Color32::from_rgba_unmultiplied(248, 250, 252, 240));
                painter.rect_stroke(card_rect, 12.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(37, 99, 235)), egui::StrokeKind::Inside);
                painter.text(
                    card_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    detail,
                    egui::FontId::proportional(15.0),
                    egui::Color32::from_rgb(15, 23, 42),
                );
            },
        );
    }

    fn render_status_banner_toast(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        let is_host_graphics_notice = self.graphics_device_notice.is_some();
        let notice = if is_host_graphics_notice {
            self.graphics_device_notice.clone()
        } else {
            self.runtime.window(window_id).ok().and_then(|w| w.app().canvas_dialogs.active_notice().cloned())
        };
        let Some(notice) = notice else {
            if let Some(focused) = ctx.memory(|m| m.focused()) {
                self.last_non_toast_focus_id = Some(focused);
            }
            self.mounted_live_notice_event_id = None;
            return;
        };

        let copy_payload = notice.copy_text();
        let (locale, tokens) = self.runtime.window(window_id).ok().map_or_else(
            || (String::from("en"), Tokens::default()),
            |w| (w.app().locale.clone(), Tokens::from_theme_spec(&w.app().theme, &w.app().locale)),
        );
        let rect = ctx.content_rect();
        let mut dismiss = false;
        let mut copy_clicked = false;
        let mut copy_btn_id = None;
        let mut dismiss_btn_id = None;
        let mut toast_visible = false;

        let (fill_color, stroke_color, message_color, remediation_color) = match notice.severity {
            NoticeSeverity::Error => (tokens.error_bg, tokens.error, tokens.text_primary, tokens.error),
            NoticeSeverity::Warning => (tokens.warning_bg, tokens.warning, tokens.text_primary, tokens.warning),
            NoticeSeverity::Info => (tokens.surface_card, tokens.accent, tokens.text_primary, tokens.text_muted),
        };
        let copy_lbl = if notice.copied { i18n::tr(&locale, "status.toast.copied") } else { i18n::tr(&locale, "status.toast.copy") };
        let copy_tip = i18n::tr(&locale, "status.toast.copy_tooltip");
        let dismiss_lbl = i18n::tr(&locale, "status.toast.dismiss");
        let should_announce_live = !notice.announced || self.mounted_live_notice_event_id == Some(notice.event_id);

        // Render above `Order::Foreground` (where `egui::Modal` and its scrim live) so notices are
        // never shadowed behind open dialogs and remain selectable, copyable, keyboard-reachable,
        // and dismissible (`R10.58`).
        egui::Area::new(egui::Id::unique("desktop.status_banner"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -14.0))
            .show(ctx, |ui| {
                toast_visible = ui.is_visible();
                ui.style_mut().interaction.selectable_labels = true;
                ui.visuals_mut().selection.bg_fill = tokens.accent;
                ui.visuals_mut().selection.stroke = egui::Stroke::new(1.0, tokens.on_accent);
                let frame_resp = egui::Frame::window(ui.style())
                    .fill(fill_color)
                    .stroke(egui::Stroke::new(1.0, stroke_color))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |row| {
                        let max_toast_w = (rect.width() - 48.0).max(220.0);
                        row.set_max_width(max_toast_w);
                        row.horizontal(|h| {
                            let text_max_w = (max_toast_w - 108.0).max(120.0);
                            h.scope(|text_ui| {
                                text_ui.set_max_width(text_max_w);
                                text_ui.vertical(|col| {
                                    col.spacing_mut().item_spacing.y = 2.0;
                                    col.add(
                                        egui::Label::new(egui::RichText::new(&notice.message).color(message_color).small()).wrap().selectable(true),
                                    );
                                    if let Some(rem) = notice.remediation.as_deref() {
                                        col.add(egui::Label::new(egui::RichText::new(rem).color(remediation_color).small()).wrap().selectable(true));
                                    }
                                });
                            });
                            let copy_resp = h.small_button(copy_lbl).on_hover_text(copy_tip);
                            copy_btn_id = Some(copy_resp.id);
                            ctx.accesskit_node_builder(copy_resp.id, |node| {
                                node.set_label(copy_lbl);
                            });
                            if copy_resp.clicked() {
                                copy_clicked = true;
                            }
                            let dismiss_resp = h.small_button("×").on_hover_text(dismiss_lbl);
                            dismiss_btn_id = Some(dismiss_resp.id);
                            ctx.accesskit_node_builder(dismiss_resp.id, |node| {
                                node.set_label(dismiss_lbl);
                            });
                            if dismiss_resp.clicked() {
                                dismiss = true;
                            }
                        });
                    });
                let live_id = egui::Id::unique(("desktop.status_banner.live", notice.event_id));
                let live_resp =
                    ui.interact(egui::Rect::from_min_size(frame_resp.response.rect.min, egui::Vec2::splat(1.0)), live_id, egui::Sense::hover());
                live_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, copy_payload.clone()));
                ctx.accesskit_node_builder(live_resp.id, |node| {
                    let (role, live) = match notice.severity {
                        NoticeSeverity::Error => (egui::accesskit::Role::Alert, egui::accesskit::Live::Assertive),
                        NoticeSeverity::Warning | NoticeSeverity::Info => (egui::accesskit::Role::Status, egui::accesskit::Live::Polite),
                    };
                    node.set_role(role);
                    node.set_label(copy_payload.clone());
                    if should_announce_live {
                        node.set_live(live);
                    } else {
                        node.set_live(egui::accesskit::Live::Off);
                    }
                });
            });

        if let Some(focused) = ctx.memory(|m| m.focused())
            && Some(focused) != copy_btn_id
            && Some(focused) != dismiss_btn_id
        {
            self.last_non_toast_focus_id = Some(focused);
        }

        if toast_visible && !ctx.will_discard() {
            self.mounted_live_notice_event_id = should_announce_live.then_some(notice.event_id);
            if is_host_graphics_notice {
                if let Some(n) = self.graphics_device_notice.as_mut()
                    && n.event_id == notice.event_id
                {
                    n.announced = true;
                }
            } else if let Ok(win) = self.runtime.window_mut(window_id)
                && let Some(n) = win.app_mut().canvas_dialogs.active_notice_mut()
                && n.event_id == notice.event_id
            {
                n.announced = true;
            }
        }

        if copy_clicked {
            match self.runtime.copy_plain_text(window_id, &copy_payload) {
                Ok(outcome) => {
                    self.maybe_sync_plain_text_fallback(ctx, &outcome);
                }
                Err(_) => {
                    ctx.copy_text(copy_payload.clone());
                }
            }
            if is_host_graphics_notice {
                if let Some(n) = self.graphics_device_notice.as_mut()
                    && n.event_id == notice.event_id
                {
                    n.copied = true;
                }
            } else if let Ok(win) = self.runtime.window_mut(window_id)
                && let Some(n) = win.app_mut().canvas_dialogs.active_notice_mut()
                && n.event_id == notice.event_id
            {
                n.copied = true;
            }
        }
        if dismiss {
            if is_host_graphics_notice {
                self.graphics_device_notice = None;
            } else {
                self.clear_window_status_banner(window_id);
            }
            self.mounted_live_notice_event_id = None;
            if let Some(prev_id) = self.last_non_toast_focus_id
                && ctx.read_response(prev_id).is_some()
            {
                ctx.memory_mut(|m| m.request_focus(prev_id));
            } else {
                if let Some(id) = dismiss_btn_id {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
                self.last_non_toast_focus_id = None;
            }
        }
    }

    fn dispatch_egui_events(&mut self, ctx: &egui::Context, window_id: DesktopWindowId, events: &[egui::Event]) -> bool {
        let popup_open = self.menu_popup_was_open || egui::Popup::is_any_open(ctx);
        let mut acted = false;

        for event in events {
            if let egui::Event::Key { key, pressed, modifiers, .. } = event {
                let is_menu_nav_key = matches!(
                    key,
                    egui::Key::ArrowLeft
                        | egui::Key::ArrowRight
                        | egui::Key::ArrowUp
                        | egui::Key::ArrowDown
                        | egui::Key::Enter
                        | egui::Key::Space
                        | egui::Key::Escape
                        | egui::Key::Tab
                );
                if popup_open && is_menu_nav_key {
                    continue;
                }
                acted |= self.dispatch_key_event(ctx, window_id, *key, *pressed, *modifiers);
            }
        }
        acted
    }

    fn apply_clipboard_outcome_status(&mut self, window_id: DesktopWindowId, outcome: &DesktopEventOutcome) {
        let os_status = outcome.command_result.as_ref().and_then(|v| v.get("os_clipboard"));
        let key = NoticeKey::Operation(String::from("clipboard"));
        if let Some(err) = os_status.and_then(|s| s.get("error")).and_then(serde_json::Value::as_str) {
            self.set_window_notice(window_id, NoticeSeverity::Error, format!("OS clipboard error: {err}"), None, Some(key));
        } else if os_status.and_then(|s| s.get("available")).and_then(serde_json::Value::as_bool) == Some(false)
            && let Some(detail) = os_status.and_then(|s| s.get("detail")).and_then(serde_json::Value::as_str)
        {
            self.set_window_notice(window_id, NoticeSeverity::Warning, format!("OS clipboard unavailable: {detail}"), None, Some(key));
        } else {
            self.clear_window_notice_if_key(window_id, &key);
        }
    }

    fn maybe_sync_plain_text_fallback(&self, ctx: &egui::Context, outcome: &DesktopEventOutcome) {
        let win_id = outcome.window_id.unwrap_or_else(|| self.active_window_id());
        if self.runtime.config().human_path_only || self.runtime.window(win_id).is_ok_and(|w| w.app().is_human_path_only()) {
            return;
        }
        let os_available =
            outcome.command_result.as_ref().and_then(|v| v.get("os_clipboard")).and_then(|s| s.get("available")).and_then(serde_json::Value::as_bool)
                == Some(true);
        // Never overwrite multi-flavor ClipboardBundle flavors on the OS pasteboard with `ctx.copy_text`,
        // and avoid redundant `ctx.copy_text` clobbering whenever OS write succeeded cleanly.
        if !os_available
            && self.runtime.clipboard_bundle().is_none()
            && let Some(copied) = self.runtime.clipboard_text()
        {
            ctx.copy_text(copied.to_owned());
        }
    }

    fn dispatch_clipboard_copy(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        match self.runtime.dispatch(DesktopHostEvent::ClipboardCopy { window_id }) {
            Ok(outcome) => {
                self.apply_clipboard_outcome_status(window_id, &outcome);
                self.maybe_sync_plain_text_fallback(ctx, &outcome);
            }
            Err(err) => {
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("clipboard"))));
            }
        }
    }

    fn dispatch_clipboard_cut(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        match self.runtime.cut_selection(window_id) {
            Ok(outcome) => {
                self.apply_clipboard_outcome_status(window_id, &outcome);
                self.maybe_sync_plain_text_fallback(ctx, &outcome);
            }
            Err(err) => {
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("clipboard"))));
            }
        }
    }

    fn dispatch_key_event(
        &mut self,
        ctx: &egui::Context,
        window_id: DesktopWindowId,
        key: egui::Key,
        pressed: bool,
        modifiers: egui::Modifiers,
    ) -> bool {
        if !pressed || ctx.text_edit_focused() {
            return false;
        }
        let Some(key_name) = egui_key_to_name(key) else {
            return false;
        };
        let (dialog_inactive, inline_active, shortcut_cmd, should_fit_sheet_on_cmd_zero) =
            self.runtime.window(window_id).ok().map_or((false, false, None, false), |w| {
                let app = w.app();
                let dialog_ok = !self.close_dialog_open && !app.has_open_modal() && !app.nav.welcome.open;
                if !dialog_ok {
                    return (false, app.inline_editor.active, None, false);
                }
                let cmd = match_routed_desktop_shortcut(app, &key_name, to_key_modifiers(modifiers));
                let fit_sheet = if cmd.as_deref() == Some("ui.zoom.fitSheet")
                    && (modifiers.command || modifiers.mac_cmd || modifiers.ctrl)
                    && !modifiers.shift
                    && !modifiers.alt
                    && key == egui::Key::Num0
                {
                    let doc = app.document();
                    let canvas_moved = (app.canvas_dialogs.canvas.zoom - 1.0).abs() > 0.001
                        || app.canvas_dialogs.canvas.pan_pt.x.abs() > 0.001
                        || app.canvas_dialogs.canvas.pan_pt.y.abs() > 0.001;
                    let ui_zoomed = (app.ui_scale() - 1.0).abs() > 0.001;
                    doc.total_sheet_count() > 0 && (canvas_moved || !ui_zoomed)
                } else {
                    true
                };
                (true, app.inline_editor.active, cmd, fit_sheet)
            });
        if !dialog_inactive || inline_active {
            return false;
        }

        let primary_cmd = modifiers.command || modifiers.mac_cmd || modifiers.ctrl;
        let is_cmd_zero_reset = primary_cmd && !modifiers.alt && !modifiers.shift && key == egui::Key::Num0;

        // 1. Consult customizable `app.shortcuts` BEFORE hardcoded fallbacks (supporting F-keys and Alt bindings too).
        if let Some(cmd) = shortcut_cmd {
            if cmd == "edit.copy" && curvebook_ui_egui::egui_shell::has_label_text_selection(ctx) {
                return false;
            }
            if cmd == "ui.zoom.fitSheet" && is_cmd_zero_reset && !should_fit_sheet_on_cmd_zero {
                self.apply_ui_scale_adjustment(ctx, window_id, UiScaleAdjust::Reset);
                return true;
            }
            let already_queued_edit_params = cmd == "ui.editParams.open"
                && self.pending_intents.intents().iter().any(|intent| {
                    matches!(intent, curvebook_ui_egui::egui_shell::UiIntent::UiCommand { command_id, .. } if command_id == "ui.editParams.open")
                });
            if !already_queued_edit_params
                && (menu_action_triggers_native_file_dialog(&cmd)
                    || matches!(
                        cmd.as_str(),
                        "window.close"
                            | "file.close"
                            | "app.quit"
                            | "file.quit"
                            | "window.new"
                            | "file.newWindow"
                            | "app.preferences"
                            | "ui.editParams.open"
                            | "ui.analyze.open"
                            | "ui.print.open"
                            | "ui.changeGraphType.open"
                            | "ui.zoom.fitSheet"
                    ))
            {
                self.execute_menu_command(Some(ctx), window_id, &cmd);
                return true;
            }
            if cmd != "ui.editParams.open" {
                self.execute_menu_command(Some(ctx), window_id, &cmd);
                return true;
            }
        }

        // 2. Hardcoded fallbacks when `app.shortcuts` did not claim this combination.
        if primary_cmd && !modifiers.alt {
            if key == egui::Key::Plus || key == egui::Key::Equals {
                self.apply_ui_scale_adjustment(ctx, window_id, UiScaleAdjust::In);
                return true;
            }
            if key == egui::Key::Minus {
                self.apply_ui_scale_adjustment(ctx, window_id, UiScaleAdjust::Out);
                return true;
            }
            if key == egui::Key::Num0 && !modifiers.shift {
                self.apply_ui_scale_adjustment(ctx, window_id, UiScaleAdjust::Reset);
                return true;
            }
            if key == egui::Key::O && !modifiers.shift {
                self.execute_menu_command(Some(ctx), window_id, "project.open");
                return true;
            }
            if key == egui::Key::S {
                let cmd = if modifiers.shift { "project.saveAs" } else { "project.save" };
                self.execute_menu_command(Some(ctx), window_id, cmd);
                return true;
            }
        }
        false
    }
}

impl Drop for CurveBookNativeApp {
    fn drop(&mut self) {
        self.drain_pending_control_on_exit();
    }
}

impl eframe::App for CurveBookNativeApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.drain_synthetic_events_into(raw_input);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.step_logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        {
            let win_id = self.active_window_id();
            let in_window_menus = self.runtime.window(win_id).is_ok_and(|w| w.in_window_menus());
            if !in_window_menus {
                let top_strip_h = curvebook_ui_egui::egui_shell::LayoutMetrics::CANONICAL.top_strip_h;
                frame.set_traffic_lights_position(ui.ctx(), egui::Rangef::new(0.0, top_strip_h), 14.0);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = frame;
        self.step_ui(ui);
    }

    fn on_exit(&mut self) {
        self.finish_exit();
    }
}

#[derive(Debug, Clone, Copy)]
enum UiScaleAdjust {
    In,
    Out,
    Reset,
}

impl CurveBookNativeApp {
    fn apply_ui_scale_adjustment(&mut self, ctx: &egui::Context, window_id: DesktopWindowId, adjust: UiScaleAdjust) {
        let mut applied_scale = None;
        let changed = if let Ok(win) = self.runtime.window_mut(window_id) {
            let prev = win.app().ui_scale();
            let next = match adjust {
                UiScaleAdjust::In => win.app_mut().zoom_ui_scale_in(),
                UiScaleAdjust::Out => win.app_mut().zoom_ui_scale_out(),
                UiScaleAdjust::Reset => win.app_mut().reset_ui_scale(),
            };
            applied_scale = Some(next);
            (next - prev).abs() > 0.001
        } else {
            false
        };
        if let Some(next_scale) = applied_scale {
            ctx.set_zoom_factor(next_scale);
        }
        if changed {
            self.runtime.notify_preferences_changed(window_id);
        }
        ctx.request_repaint();
    }
}

fn to_key_modifiers(modifiers: egui::Modifiers) -> KeyModifiers {
    KeyModifiers {
        shift: modifiers.shift,
        ctrl: modifiers.ctrl,
        alt: modifiers.alt,
        meta: modifiers.mac_cmd || (modifiers.command && !modifiers.ctrl),
    }
}

fn egui_key_to_name(key: egui::Key) -> Option<String> {
    let literal = match key {
        egui::Key::Enter => "Enter",
        egui::Key::Escape => "Escape",
        egui::Key::Backspace => "Backspace",
        egui::Key::Delete => "Delete",
        egui::Key::Tab => "Tab",
        egui::Key::ArrowLeft => "ArrowLeft",
        egui::Key::ArrowRight => "ArrowRight",
        egui::Key::ArrowUp => "ArrowUp",
        egui::Key::ArrowDown => "ArrowDown",
        egui::Key::Home => "Home",
        egui::Key::End => "End",
        egui::Key::PageUp => "PageUp",
        egui::Key::PageDown => "PageDown",
        egui::Key::Space => " ",
        egui::Key::F1 => "F1",
        egui::Key::F2 => "F2",
        egui::Key::F3 => "F3",
        egui::Key::F4 => "F4",
        egui::Key::F5 => "F5",
        egui::Key::F6 => "F6",
        egui::Key::F7 => "F7",
        egui::Key::F8 => "F8",
        egui::Key::F9 => "F9",
        egui::Key::F10 => "F10",
        egui::Key::F11 => "F11",
        egui::Key::F12 => "F12",
        egui::Key::Plus => "+",
        egui::Key::Minus => "-",
        egui::Key::Period => ".",
        egui::Key::Comma => ",",
        egui::Key::Slash => "/",
        egui::Key::Backslash => "\\",
        egui::Key::Equals => "=",
        egui::Key::Num0 => "0",
        egui::Key::Num1 => "1",
        egui::Key::Num2 => "2",
        egui::Key::Num3 => "3",
        egui::Key::Num4 => "4",
        egui::Key::Num5 => "5",
        egui::Key::Num6 => "6",
        egui::Key::Num7 => "7",
        egui::Key::Num8 => "8",
        egui::Key::Num9 => "9",
        _ => return Some(key.symbol_or_name().to_owned()),
    };
    Some(String::from(literal))
}

/// Launch the interactive native desktop window for a prepared [`DesktopHostRuntime`].
///
/// # Errors
/// Returns an error if no open window is present or `eframe` window startup fails.
pub fn run_native_desktop(runtime: DesktopHostRuntime, extra_ttf: Option<Vec<u8>>, on_exit_cleanup: CleanupHook) -> Result<(), String> {
    run_native_desktop_with_control(runtime, extra_ttf, on_exit_cleanup, None)
}

/// Runtime window, macOS Dock, taskbar, and app-switcher icon (`assets/app-icon/`, see its README).
///
/// macOS uses `curvebook-macos-512.png` (which carries Apple's icon-grid inset); other platforms
/// use the full-bleed 256 px hicolor PNG.
fn app_icon() -> egui::IconData {
    #[cfg(target_os = "macos")]
    let png: &[u8] = include_bytes!("../../../assets/app-icon/curvebook-macos-512.png");
    #[cfg(not(target_os = "macos"))]
    let png: &[u8] = include_bytes!("../../../assets/app-icon/hicolor/256x256/apps/org.curvebook.CurveBook.png");
    eframe::icon_data::from_png_bytes(png).unwrap_or_default()
}

/// Detect whether `exe_path` is running from inside a packaged macOS `.app` bundle whose
/// `Contents/Resources/curvebook.icns` is already active via `CFBundleIconFile`.
#[cfg(any(target_os = "macos", test))]
fn is_macos_app_bundle_exe(exe_path: &std::path::Path) -> bool {
    let Some(macos_dir) = exe_path.parent() else {
        return false;
    };
    if macos_dir.file_name().and_then(std::ffi::OsStr::to_str) != Some("MacOS") {
        return false;
    }
    let Some(contents_dir) = macos_dir.parent() else {
        return false;
    };
    if contents_dir.file_name().and_then(std::ffi::OsStr::to_str) != Some("Contents") {
        return false;
    }
    let Some(bundle_dir) = contents_dir.parent() else {
        return false;
    };
    bundle_dir.extension().and_then(std::ffi::OsStr::to_str) == Some("app") && contents_dir.join("Resources").join("curvebook.icns").is_file()
}

/// Select the `ViewportBuilder::with_icon` payload for native desktop launch.
///
/// Inside a packaged macOS `.app` bundle, passing [`egui::IconData::default`] instructs `eframe`
/// not to override the bundle's native `curvebook.icns` (whereas omitting `.with_icon` would fall
/// back to egui's default icon). Unbundled launches (`cargo run` / bare binary) and non-macOS
/// platforms use [`app_icon`].
fn viewport_icon_for_launch() -> egui::IconData {
    #[cfg(target_os = "macos")]
    if std::env::current_exe().ok().is_some_and(|exe| is_macos_app_bundle_exe(&exe)) {
        return egui::IconData::default();
    }
    app_icon()
}

const GRAPHICS_TROUBLESHOOTING_HINT: &str =
    "See docs/reference/troubleshooting.md#gpu-graphics for GPU/Metal driver compatibility and fallback guidance.";

fn format_graphics_init_diagnostic_for_platform(is_macos: bool, stage: &str, detail: &str) -> String {
    let backend_step = if is_macos {
        "- On macOS, CurveBook compiles wgpu with Metal only (`WGPU_BACKEND=metal`; OpenGL is unavailable on macOS builds). Try `WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1` if a legacy or virtualized GPU adapter is rejected."
    } else {
        "- Try launching with an explicit backend override: WGPU_BACKEND=vulkan, WGPU_BACKEND=dx12 (Windows), or WGPU_BACKEND=gl (Linux/Windows), or WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1."
    };
    format!(
        "CurveBook could not initialize GPU graphics ({stage}): {detail}\n\
         Cause: Your system's GPU or graphics driver (such as older macOS / non-native Metal, virtualized GPUs, or incomplete Vulkan/DirectX 12 drivers) may not support the required wgpu features.\n\
         Next steps:\n\
         - Update your OS and GPU drivers (on macOS, ensure native Metal GPU support is available).\n\
         {backend_step}\n\
         - For CPU-only statistical analysis and SVG/PDF/PNG/TIFF figure export without a GPU, use `curvebook-cli` or `curvebook-cli mcp` (`curvebook --headless-once` renders a single discarded 800x520 smoke frame and exits).\n\
         {GRAPHICS_TROUBLESHOOTING_HINT}"
    )
}

fn format_graphics_init_diagnostic(stage: &str, detail: &str) -> String {
    format_graphics_init_diagnostic_for_platform(cfg!(target_os = "macos"), stage, detail)
}

fn format_graphics_runtime_diagnostic_for_platform(is_macos: bool, event: &str, detail: &str) -> String {
    let recovery_step = if is_macos {
        "If the window becomes unresponsive, relaunch with WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1 (macOS builds use Metal only), or use `curvebook-cli` for CPU-only analysis and export."
    } else {
        "If the window becomes unresponsive, relaunch with WGPU_BACKEND=vulkan/dx12/gl or WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1, or use `curvebook-cli` for CPU-only analysis and export."
    };
    format!(
        "CurveBook graphics runtime warning ({event}): {detail}\n\
         This can occur on older macOS / non-native Metal GPUs, virtualized displays, or after a GPU driver reset.\n\
         {recovery_step}\n\
         {GRAPHICS_TROUBLESHOOTING_HINT}"
    )
}

fn format_graphics_runtime_diagnostic(event: &str, detail: &str) -> String {
    format_graphics_runtime_diagnostic_for_platform(cfg!(target_os = "macos"), event, detail)
}

fn format_graphics_init_error(err: &eframe::Error) -> String {
    match err {
        eframe::Error::Wgpu(wgpu_err) => {
            let stage = match wgpu_err {
                eframe::egui_wgpu::WgpuError::RequestAdapterError(_) => "GPU adapter selection failed",
                eframe::egui_wgpu::WgpuError::CustomNativeAdapterSelectionError(_) => "custom GPU adapter selection failed",
                eframe::egui_wgpu::WgpuError::NoSurfaceFormatsAvailable => "no compatible GPU surface format found",
                eframe::egui_wgpu::WgpuError::RequestDeviceError(_) => "GPU device creation failed",
                eframe::egui_wgpu::WgpuError::CreateSurfaceError(_) => "GPU surface creation failed",
                eframe::egui_wgpu::WgpuError::HandleError(_) => "native window handle unavailable for GPU surface",
            };
            format_graphics_init_diagnostic(stage, &wgpu_err.to_string())
        }
        eframe::Error::Winit(os_err) => format_graphics_init_diagnostic("native window creation failed", &os_err.to_string()),
        eframe::Error::WinitEventLoop(loop_err) => format_graphics_init_diagnostic("window event loop initialization failed", &loop_err.to_string()),
        eframe::Error::AppCreation(app_err) => format!("failed to start CurveBook desktop session: {app_err}"),
    }
}

fn classify_wgpu_surface_status(
    status: &eframe::egui_wgpu::wgpu::CurrentSurfaceTexture,
) -> (eframe::egui_wgpu::SurfaceErrorAction, Option<&'static str>) {
    use eframe::egui_wgpu::{SurfaceErrorAction, wgpu::CurrentSurfaceTexture};
    match status {
        CurrentSurfaceTexture::Outdated => (SurfaceErrorAction::Reconfigure, None),
        CurrentSurfaceTexture::Occluded => (SurfaceErrorAction::SkipFrame, None),
        CurrentSurfaceTexture::Lost => (SurfaceErrorAction::RecreateSurface, Some("GPU surface lost; attempting to recreate rendering surface")),
        CurrentSurfaceTexture::Timeout => (SurfaceErrorAction::SkipFrame, Some("GPU surface frame acquisition timed out")),
        CurrentSurfaceTexture::Validation => (SurfaceErrorAction::SkipFrame, Some("GPU surface validation error while acquiring frame")),
        CurrentSurfaceTexture::Success(_) | CurrentSurfaceTexture::Suboptimal(_) => (SurfaceErrorAction::SkipFrame, None),
    }
}

fn build_wgpu_configuration() -> eframe::egui_wgpu::WgpuConfiguration {
    let logged_surface_diagnostic = Arc::new(AtomicBool::new(false));
    eframe::egui_wgpu::WgpuConfiguration {
        on_surface_status: Arc::new(move |status| {
            let (action, detail) = classify_wgpu_surface_status(status);
            if let Some(reason) = detail {
                if !logged_surface_diagnostic.swap(true, Ordering::AcqRel) {
                    eprintln!("{}", format_graphics_runtime_diagnostic("surface error", reason));
                } else {
                    eprintln!("curvebook graphics warning: {reason}");
                }
            }
            action
        }),
        ..eframe::egui_wgpu::WgpuConfiguration::default()
    }
}

fn should_show_native_error_dialog() -> bool {
    let has_display = {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
        }
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        {
            true
        }
    };
    has_display && std::env::var_os("CI").is_none()
}

fn show_native_graphics_error_dialog(title: &str, message: &str) {
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(title)
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

fn install_wgpu_device_error_handlers(
    render_state: &eframe::egui_wgpu::RenderState,
    egui_ctx: egui::Context,
    pending_device_lost: Arc<curvebook_platform::sync::Mutex<Option<String>>>,
) {
    let device_lost_reported = Arc::new(AtomicBool::new(false));
    render_state.device.set_device_lost_callback(move |reason, message| {
        if reason == eframe::egui_wgpu::wgpu::DeviceLostReason::Destroyed {
            return;
        }
        let detail = if message.trim().is_empty() { format!("{reason:?}") } else { format!("{reason:?}: {message}") };
        let diagnostic = format_graphics_runtime_diagnostic("GPU device lost", &detail);
        eprintln!("{diagnostic}");
        // Never invoke AppKit/OS dialogs from a background wgpu/Metal callback thread; queue onto the main UI thread instead.
        if !device_lost_reported.swap(true, Ordering::AcqRel) {
            if let Ok(mut slot) = pending_device_lost.lock() {
                *slot = Some(diagnostic);
            }
            egui_ctx.request_repaint();
        }
    });

    let uncaptured_error_reported = Arc::new(AtomicBool::new(false));
    render_state.device.on_uncaptured_error(Arc::new(move |err| {
        if !uncaptured_error_reported.swap(true, Ordering::AcqRel) {
            eprintln!("{}", format_graphics_runtime_diagnostic("uncaptured GPU error", &err.to_string()));
        } else {
            eprintln!("curvebook graphics warning (uncaptured GPU error): {err}");
        }
    }));
}

pub(crate) fn configure_native_viewport_builder(
    builder: egui::ViewportBuilder,
    initial_title: String,
    is_macos: bool,
    in_window_menus: bool,
) -> egui::ViewportBuilder {
    let mut vp = builder
        .with_app_id("org.curvebook.CurveBook")
        .with_icon(viewport_icon_for_launch())
        .with_inner_size([DEFAULT_WINDOW_WIDTH_PT, DEFAULT_WINDOW_HEIGHT_PT])
        .with_min_inner_size([MIN_WINDOW_WIDTH_PT, MIN_WINDOW_HEIGHT_PT])
        .with_title(initial_title);
    if is_macos && !in_window_menus {
        vp = vp.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    }
    vp
}

/// Launch the interactive native desktop window while optionally attaching a [`LiveControlChannel`]
/// so external `--control` automation and human window input share the same live `UiApp` session.
///
/// # Errors
/// Returns an error if no open window is present or `eframe` window startup fails.
pub fn run_native_desktop_with_control(
    mut runtime: DesktopHostRuntime,
    extra_ttf: Option<Vec<u8>>,
    on_exit_cleanup: CleanupHook,
    control: Option<LiveControlChannel>,
) -> Result<(), String> {
    let interactive_dialogs = control.is_none() && should_show_native_error_dialog();
    if control.is_none() {
        runtime.set_url_opener(std::sync::Arc::new(curvebook_ui_egui::SystemPlatformUrlOpener::live()));
        runtime.set_live_os_print_dialog(true);
    }
    let primary_window_id = runtime
        .focused_window_id()
        .or_else(|| runtime.window_ids().into_iter().next())
        .ok_or_else(|| String::from("no open window available for interactive desktop launch"))?;
    let initial_title = runtime.window(primary_window_id).map(|w| w.window_title()).unwrap_or_else(|_| String::from("CurveBook"));
    let in_window_menus = runtime.window(primary_window_id).is_ok_and(|w| w.in_window_menus());

    let native_options = eframe::NativeOptions {
        viewport: configure_native_viewport_builder(egui::ViewportBuilder::default(), initial_title, cfg!(target_os = "macos"), in_window_menus),
        wgpu_options: build_wgpu_configuration(),
        ..Default::default()
    };

    let font_bytes = extra_ttf;
    eframe::run_native(
        "CurveBook",
        native_options,
        Box::new(move |cc| {
            let pending_device_lost = Arc::new(curvebook_platform::sync::Mutex::new(None));
            if let Some(ref render_state) = cc.wgpu_render_state {
                install_wgpu_device_error_handlers(render_state, cc.egui_ctx.clone(), Arc::clone(&pending_device_lost));
            }
            install_desktop_font_definitions(&cc.egui_ctx, font_bytes.as_deref());
            let mut app = CurveBookNativeApp::new(runtime, primary_window_id, Some(on_exit_cleanup))
                .with_device_lost_slot(pending_device_lost, interactive_dialogs);
            crate::mac_menu::install_os_open_file_repaint_ctx(cc.egui_ctx.clone());
            #[cfg(target_os = "macos")]
            {
                app.attach_macos_menus_on_windowed_startup();
                crate::mac_menu::install_egui_repaint_event_handler(cc.egui_ctx.clone());
            }
            if let Some(ctrl) = control {
                let _ = ctrl.egui_ctx_cell.set(cc.egui_ctx.clone());
                cc.egui_ctx.request_repaint();
                app = app.with_live_control(ctrl);
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|err| {
        let diagnostic = format_graphics_init_error(&err);
        eprintln!("{diagnostic}");
        if interactive_dialogs {
            show_native_graphics_error_dialog("CurveBook Graphics Initialization Error", &diagnostic);
        }
        diagnostic
    })
}

#[cfg(test)]
mod tests;

#![forbid(unsafe_code)]

//! Interactive `eframe` + `egui` + `wgpu` native desktop window host for CurveBook.

use curvebook_math::SafeClamp;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(test)]
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
#[cfg(test)]
use curvebook_ui_egui::egui_shell::UiIntent;
use curvebook_ui_egui::egui_shell::rasterizer::EguiScreenshotRegions;
use curvebook_ui_egui::egui_shell::ui_kit::{self, ButtonSpec, ButtonWidth};
use curvebook_ui_egui::egui_shell::{FrameInspectMeta, GeometryStamp, PendingUiIntents, Tokens, UiIntentOutcome, inspect_bridge};
use curvebook_ui_egui::i18n;
use curvebook_ui_egui::{NoticeKey, NoticeSeverity, StatusNotice, ZLayer};
use eframe::egui;

use crate::desktop_host::{CloseDisposition, DesktopEventOutcome, DesktopHostEvent, DesktopHostRuntime, DesktopWindowId};
pub use crate::desktop_host::{
    DEFAULT_TEMPLATE_FILE_NAME, NATIVE_OPEN_FILE_EXTENSIONS, NATIVE_TEMPLATE_FILE_EXTENSIONS, NativeFileDialogAdapter, NativeFileDialogKind,
    NativeFileDialogRequest, execute_native_import_at_path, menu_action_triggers_native_file_dialog, native_import_replaces_project_file_path,
};

mod background_task;
#[cfg(any(target_os = "linux", test))]
mod compositor_gpu;
mod file_dialog_adapter;
mod gpu_startup;
mod intent_dispatch;
mod lifecycle;
mod scale_and_app;
pub mod screen_density;
mod window_switcher;
#[cfg(any(target_os = "windows", test))]
mod windows_display_gpu;

pub use file_dialog_adapter::RfdNativeFileDialogAdapter;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub use gpu_startup::maybe_reexec_for_software_gl_before_guards;
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
pub use gpu_startup::should_reexec_software_gl_at_path;
#[cfg(test)]
use gpu_startup::{
    CURRENT_GPU_STARTUP_STATE_VERSION, GPU_STARTUP_STATE_FILE, GpuFallbackRung, GpuStartupLoadOutcome, GpuStartupSentinel, GpuStartupState,
    load_gpu_startup_state, plan_gpu_startup, resolve_wgpu_backends, resolve_windows_wgpu_backends,
};
pub use lifecycle::NativeDesktopGuards;
pub(crate) use lifecycle::NativeLifecycleState;
#[cfg(test)]
pub(crate) use scale_and_app::configure_native_viewport_builder;
#[cfg(test)]
use scale_and_app::{
    AdapterCandidate, app_icon, build_wgpu_configuration, classify_wgpu_surface_status, format_graphics_init_diagnostic_for_platform,
    format_graphics_init_error, format_graphics_runtime_diagnostic, format_graphics_runtime_diagnostic_for_platform,
    format_no_compatible_windows_adapter_error, is_macos_app_bundle_exe, queue_runtime_graphics_error, rank_windows_adapter_indices,
    select_windows_adapter_index_with,
};
pub use scale_and_app::{
    NativeDesktopLaunchError, build_egui_font_definitions, install_desktop_font_definitions, run_native_desktop, run_native_desktop_with_control,
    run_native_desktop_with_control_and_presentation, run_native_desktop_with_guards,
};

type CleanupHook = Box<dyn FnOnce(&mut DesktopHostRuntime) -> Result<(), String>>;

use crate::live_control::{DeferredLiveRequest, PendingLiveUiAction};
pub use crate::live_control::{LiveControlChannel, LiveControlPostHook, LiveControlRequest};

/// Interactive `eframe::App` wrapping a [`DesktopHostRuntime`] session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PendingPostSaveAction {
    CloseWindow { quit_in_progress: bool },
    UnsavedPrompt(curvebook_ui_egui::egui_shell::app_modals::UnsavedChangesPromptContext),
}

/// Per-frame viewport, geometry, focus, and window-chrome state for [`CurveBookNativeApp`].
#[derive(Default)]
pub(crate) struct NativeFrameState {
    pub(super) last_active_sheet_id: Option<curvebook_doc::SheetId>,
    pub(crate) last_frame_size: [u32; 2],
    pub(crate) last_scale_factor: f32,
    pub(super) last_title: String,
    pub(super) hovered_paths_active: bool,
    pub(super) window_switcher_rects: std::collections::BTreeMap<DesktopWindowId, (egui::Rect, egui::Rect)>,
    pub(crate) frame_seq: u64,
    pub(crate) last_geometry_stamp: Option<GeometryStamp>,
    pub(crate) inspect_meta: FrameInspectMeta,
    pub(crate) last_regions: EguiScreenshotRegions,
    pub(crate) last_egui_wants_kb: bool,
    pub(super) menu_popup_was_open: bool,
    pub(super) pending_workspace_layout_persist: bool,
    pub(super) logic_ran_for_pass: bool,
    pub(super) last_non_toast_focus_id: Option<egui::Id>,
    pub(super) interactive_accesskit_gating: bool,
    pub(super) bg_inline_edit_snapshot: Option<background_task::BackgroundInlineEditSnapshot>,
}

/// Live-control RPC channel, synthetic input batches, and deferred intent state.
#[derive(Default)]
pub(crate) struct NativeLiveControlState {
    pub(crate) live_control: Option<LiveControlChannel>,
    pub(crate) pending_intents: PendingUiIntents,
    pub(super) discarded_carry_passes: u8,
    pub(crate) deferred_live_requests: Vec<DeferredLiveRequest>,
    pub(crate) pending_synthetic_egui_batches: VecDeque<Vec<egui::Event>>,
    pub(crate) pending_live_action: Option<PendingLiveUiAction>,
    pub(crate) pending_live_outcomes: Vec<UiIntentOutcome>,
    pub(crate) pending_live_error: Option<curvebook_engine::EngineError>,
    pub(crate) pending_live_ever_wanted_kb: bool,
    pub(super) mounted_live_notice_event_id: Option<u64>,
}

/// GPU device-loss recovery, startup sentinel, and graphics notice state.
#[derive(Default)]
pub(crate) struct NativeGraphicsState {
    pub(super) graphics_device_notice: Option<StatusNotice>,
    pub(super) pending_device_lost: Option<Arc<curvebook_platform::sync::Mutex<Option<String>>>>,
    pub(super) pending_uncaptured_gpu_error: Option<Arc<curvebook_platform::sync::Mutex<Option<String>>>>,
    gpu_startup_sentinel: Option<Arc<gpu_startup::GpuStartupSentinel>>,
    pub(super) first_frame_seq: Option<Arc<std::sync::atomic::AtomicU64>>,
    pub(super) window_hidden: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub(super) screen_density: screen_density::ScreenDensityTracker,
    pub(super) interactive_graphics_dialogs: bool,
    pub(super) device_lost_recovered: bool,
    pub(super) device_lost_recovered_flag: Option<Arc<std::sync::atomic::AtomicBool>>,
}

#[cfg(target_os = "macos")]
struct NativeMacMenuState {
    mac_menu_host: crate::mac_menu::MacNativeMenuHost,
    last_mac_menu_fingerprint: Option<MacMenuFingerprint>,
}

pub struct CurveBookNativeApp {
    pub(crate) runtime: DesktopHostRuntime,
    pub(crate) primary_window_id: DesktopWindowId,
    pub(crate) frame: NativeFrameState,
    pub(crate) lifecycle: NativeLifecycleState,
    pub(crate) live: NativeLiveControlState,
    pub(crate) graphics: NativeGraphicsState,
    pub(crate) background: background_task::NativeBackgroundTaskState,
    #[cfg(target_os = "macos")]
    mac_menu: NativeMacMenuState,
}

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct MacMenuFingerprint {
    window_id: DesktopWindowId,
    mutation_seq: u64,
    locale: String,
    shortcuts_revision: u64,
    active_sheet_id: Option<curvebook_doc::SheetId>,
    focused_sheet_id: Option<curvebook_doc::SheetId>,
    selection_sheet_id: Option<curvebook_doc::SheetId>,
    undo_depth: usize,
    redo_depth: usize,
    layout_panel_reorder_enabled: bool,
    flags: u32,
}

#[cfg(any(target_os = "macos", test))]
impl MacMenuFingerprint {
    fn pack_flags(
        win: &crate::desktop_host::DesktopWindowSession,
        gating: crate::mac_menu::MacMenuGating,
        focused: Option<&curvebook_doc::SheetId>,
    ) -> (bool, u32) {
        let app = win.app();
        let cs = &app.egui_views.center_stage;
        let live = curvebook_ui_egui::egui_shell::top_chrome::TopChromeLiveViews::from_app_and_views(app, &app.egui_views);
        let bits = [
            win.in_window_menus(),
            app.inline_editor.active,
            app.session().is_dirty(),
            app.grid.tool.active.is_some(),
            app.egui_views.has_pending_edit(app.document()),
            gating.text_edit_focused,
            gating.has_blocking_modal,
            app.split.enabled,
            cs.focused_split_pane == curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot::Secondary,
            focused.is_some_and(|id| app.grid.active_x_cell_for_sheet(id).is_some())
                || cs.secondary_column_grid.inline_edit.is_some()
                || cs.secondary_results_view.selected_cell.is_some(),
            app.nav.welcome.open,
            app.nav.gallery.open,
            app.egui_views.launcher_open,
            live.info_remove_constant_enabled,
            app.copied_graph_style.is_some(),
        ];
        (live.layout_panel_reorder_enabled, bits.iter().enumerate().fold(0u32, |acc, (i, &b)| acc | (u32::from(b) << i)))
    }

    fn capture(win: &crate::desktop_host::DesktopWindowSession, gating: crate::mac_menu::MacMenuGating) -> Self {
        let app = win.app();
        let focused_sheet_id = win.focused_visible_sheet_id();
        let (layout_panel_reorder_enabled, flags) = Self::pack_flags(win, gating, focused_sheet_id.as_ref());
        Self {
            window_id: win.id(),
            mutation_seq: app.mutation_seq(),
            locale: app.locale.clone(),
            shortcuts_revision: app.shortcuts.revision(),
            active_sheet_id: app.document().active_sheet_id.clone(),
            focused_sheet_id,
            selection_sheet_id: app.grid.selection_sheet_id().cloned(),
            undo_depth: app.session().undo_depth(),
            redo_depth: app.session().redo_depth(),
            layout_panel_reorder_enabled,
            flags,
        }
    }

    fn matches_window(&self, win: &crate::desktop_host::DesktopWindowSession, gating: crate::mac_menu::MacMenuGating) -> bool {
        let app = win.app();
        let focused = win.focused_visible_sheet_id();
        let (reorder, flags) = Self::pack_flags(win, gating, focused.as_ref());
        self.window_id == win.id()
            && self.mutation_seq == app.mutation_seq()
            && self.locale == app.locale
            && self.shortcuts_revision == app.shortcuts.revision()
            && self.active_sheet_id.as_ref() == app.document().active_sheet_id.as_ref()
            && self.focused_sheet_id == focused
            && self.selection_sheet_id.as_ref() == app.grid.selection_sheet_id()
            && self.undo_depth == app.session().undo_depth()
            && self.redo_depth == app.session().redo_depth()
            && self.layout_panel_reorder_enabled == reorder
            && self.flags == flags
    }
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
            frame: NativeFrameState::default(),
            lifecycle: NativeLifecycleState::new(on_exit_cleanup),
            live: NativeLiveControlState::default(),
            graphics: NativeGraphicsState::default(),
            background: background_task::NativeBackgroundTaskState::default(),
            #[cfg(target_os = "macos")]
            mac_menu: NativeMacMenuState { mac_menu_host: crate::mac_menu::MacNativeMenuHost::new(), last_mac_menu_fingerprint: None },
        }
    }

    /// Borrow the macOS native menu host mirror (for headless parity inspection and windowed sync).
    #[cfg(target_os = "macos")]
    #[must_use]
    pub const fn mac_menu_host(&self) -> &crate::mac_menu::MacNativeMenuHost {
        &self.mac_menu.mac_menu_host
    }

    /// Compute live focus and modal gating context for native macOS menu synchronization.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn mac_menu_gating(&self, ctx: &egui::Context, window_id: DesktopWindowId) -> crate::mac_menu::MacMenuGating {
        crate::mac_menu::MacMenuGating { text_edit_focused: ctx.text_edit_focused(), has_blocking_modal: self.window_has_blocking_modal(window_id) }
    }

    /// Synchronize macOS `muda` menu descriptors (and live `NSMenu` only if attached on main thread).
    #[cfg(target_os = "macos")]
    pub fn sync_macos_menu_for_window(&mut self, window_id: DesktopWindowId) {
        self.sync_macos_menu_for_window_with_gating(window_id, crate::mac_menu::MacMenuGating::default());
    }

    /// Synchronize macOS `muda` menu descriptors with explicit modal/text-edit gating.
    #[cfg(target_os = "macos")]
    pub fn sync_macos_menu_for_window_with_gating(&mut self, window_id: DesktopWindowId, gating: crate::mac_menu::MacMenuGating) {
        if let Ok(win) = self.runtime.window(window_id) {
            let chrome = win.chrome_state();
            if let Err(err) = self.mac_menu.mac_menu_host.sync_from_chrome_with_gating(&chrome, gating) {
                self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("macos.menu_sync"))));
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn sync_macos_menu_if_needed(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        if !self.mac_menu.mac_menu_host.is_installed_for_nsapp() {
            return;
        }
        let gating = self.mac_menu_gating(ctx, window_id);
        let needs_sync = self
            .runtime
            .window(window_id)
            .ok()
            .is_some_and(|win| !self.mac_menu.last_mac_menu_fingerprint.as_ref().is_some_and(|fp| fp.matches_window(win, gating)));
        if needs_sync {
            self.sync_macos_menu_for_window_with_gating(window_id, gating);
            self.mac_menu.last_mac_menu_fingerprint = self.runtime.window(window_id).ok().map(|win| MacMenuFingerprint::capture(win, gating));
        }
    }

    #[cfg(target_os = "macos")]
    fn attach_macos_menus_on_windowed_startup(&mut self) {
        let win_id = self.active_window_id();
        if let Ok(win) = self.runtime.window(win_id) {
            let chrome = win.chrome_state();
            if !chrome.menu_bar_visible
                && let Err(err) = self.mac_menu.mac_menu_host.attach_to_nsapp_for_windowed_host(&chrome)
            {
                self.set_window_notice(win_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("macos.menu_attach"))));
            }
        }
    }

    /// Attach a [`LiveControlChannel`] so inbound control requests share this live desktop window.
    #[must_use]
    pub fn with_live_control(mut self, control: LiveControlChannel) -> Self {
        self.live.live_control = Some(control);
        self
    }

    /// Gate unconditional `ctx.enable_accesskit()` and retained `FrameInspectMeta` on active
    /// live-control / inspect consumers during interactive desktop sessions (`CB-1215`).
    #[must_use]
    pub const fn with_interactive_accesskit_gating(mut self, enabled: bool) -> Self {
        self.frame.interactive_accesskit_gating = enabled;
        self
    }

    /// Attach the fatal GPU device-lost diagnostic slot (and native dialog toggle).
    #[must_use]
    pub fn with_device_lost_slot(mut self, slot: Arc<curvebook_platform::sync::Mutex<Option<String>>>, interactive_dialogs: bool) -> Self {
        self.graphics.pending_device_lost = Some(slot);
        self.graphics.interactive_graphics_dialogs = interactive_dialogs;
        self
    }

    /// Attach the non-fatal uncaptured GPU error slot (`CB-1256`).
    #[must_use]
    pub fn with_uncaptured_gpu_error_slot(mut self, slot: Arc<curvebook_platform::sync::Mutex<Option<String>>>) -> Self {
        self.graphics.pending_uncaptured_gpu_error = Some(slot);
        self
    }

    /// Whether a fatal GPU device-loss event flushed recovery checkpoints cleanly.
    #[must_use]
    pub const fn is_device_lost_recovered(&self) -> bool {
        self.graphics.device_lost_recovered
    }

    fn with_gpu_startup_sentinel(mut self, sentinel: Arc<gpu_startup::GpuStartupSentinel>) -> Self {
        if let Some(msg) = sentinel.compatibility_notice() {
            self.graphics.graphics_device_notice =
                Some(StatusNotice::new(NoticeSeverity::Warning, msg, None, Some(NoticeKey::Operation(String::from("graphics.compatibility_mode")))));
        }
        self.graphics.gpu_startup_sentinel = Some(sentinel);
        self
    }

    pub(super) fn with_device_lost_recovered_flag(mut self, flag: Arc<std::sync::atomic::AtomicBool>) -> Self {
        self.graphics.device_lost_recovered_flag = Some(flag);
        self
    }

    pub(super) fn with_first_frame_trackers(
        mut self,
        first_frame_seq: Arc<std::sync::atomic::AtomicU64>,
        window_hidden: Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        self.graphics.first_frame_seq = Some(first_frame_seq);
        self.graphics.window_hidden = Some(window_hidden);
        self
    }

    pub(super) fn with_hang_watchdog(mut self, watchdog: Option<crate::hang_watch::HangWatchdog>, prior_hang_notice: Option<String>) -> Self {
        self.lifecycle.hang_watchdog = watchdog;
        if let Some(msg) = prior_hang_notice {
            let win_id = self.primary_window_id;
            self.set_window_notice(win_id, NoticeSeverity::Warning, msg, None, Some(NoticeKey::Operation(String::from("hang_watch.prior_hang"))));
        }
        self
    }

    /// Surface any unread crash log from a prior session as a quiet window notice and advance the
    /// persisted cursor.
    pub(crate) fn queue_unread_crash_notice(&mut self, data_dir: &std::path::Path) {
        if let Some(notice) = crate::crash_notice::check_and_consume_unread_notice(data_dir) {
            self.set_window_notice(self.primary_window_id, notice.severity, notice.message, notice.remediation, notice.key);
        }
    }

    /// Queue a filesystem path on this host instance for OS open-file routing on the next
    /// [`Self::step_logic`] pass (`R30.4`).
    pub fn enqueue_os_open_file(&mut self, path: PathBuf) -> bool {
        self.lifecycle.pending_os_open_files.enqueue_path(path)
    }

    /// Parse and queue `file://` URLs or filesystem paths on this host instance (`R30.4`).
    pub fn enqueue_os_open_file_urls<'a, I: IntoIterator<Item = &'a str>>(&mut self, urls: I) -> usize {
        self.lifecycle.pending_os_open_files.enqueue_file_urls(urls)
    }

    /// Drain any queued cold-launch or warm-launch OS open-file paths and route them against the
    /// active desktop window without silently discarding unsaved edits (`R30.4` / `CB-183`).
    pub fn drain_os_open_files(&mut self, ctx: Option<&egui::Context>) -> bool {
        let global_paths = crate::os_open_file::drain_pending_os_open_files();
        if !global_paths.is_empty() {
            self.lifecycle.pending_os_open_files.enqueue_paths(global_paths);
        }
        let paths = self.lifecycle.pending_os_open_files.drain_all();
        if paths.is_empty() {
            return false;
        }
        let mut target_window_id = self.active_window_id();
        let mut opened_project_in_batch = false;
        let mut open_errors: Vec<String> = Vec::new();
        let mut first_remediation: Option<String> = None;
        let mut processed_any = false;
        let mut iter = paths.into_iter();
        while let Some(path) = iter.next() {
            if self.flush_open_edits(ctx, target_window_id).is_err() {
                // Keep the unconsumed paths in order so they open once the invalid side-panel edit
                // is corrected or discarded (`CB-1971`). `flush_pending_studio_edit` already surfaced
                // the studio edit error notice.
                let mut remaining = Vec::with_capacity(iter.len().saturating_add(1));
                remaining.push(path);
                remaining.extend(iter);
                self.lifecycle.pending_os_open_files.prepend_paths(remaining);
                break;
            }
            processed_any = true;
            let force_new_window = self.lifecycle.close_dialog_open || opened_project_in_batch;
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
                    first_remediation = first_remediation.or_else(|| err.remediation());
                    open_errors.push(err.to_string());
                }
            }
        }
        if !open_errors.is_empty() {
            let key = Some(NoticeKey::Operation(String::from("project.open")));
            self.set_window_notice(target_window_id, NoticeSeverity::Error, open_errors.join("; "), first_remediation, key);
        }
        if processed_any && let Some(ctx_ref) = ctx {
            ctx_ref.request_repaint();
        }
        processed_any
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
        self.lifecycle.close_confirmed
    }

    /// Whether the unsaved-changes confirmation modal is currently open.
    #[must_use]
    pub const fn close_dialog_open(&self) -> bool {
        self.lifecycle.close_dialog_open
    }

    /// Whether OS files are currently hovered over the desktop window drop target.
    #[must_use]
    pub const fn is_drop_hover_active(&self) -> bool {
        self.frame.hovered_paths_active
    }

    /// Currently visible structured notice (host graphics-device notice if active, else active window's notice; `R10.58`).
    #[must_use]
    pub fn active_notice(&self) -> Option<&StatusNotice> {
        self.graphics
            .graphics_device_notice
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
        self.graphics.graphics_device_notice.as_ref()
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
        self.frame.last_geometry_stamp
    }

    /// Borrow the latest settled [`FrameInspectMeta`] captured by the `egui` shell pass.
    #[must_use]
    pub const fn inspect_meta(&self) -> &FrameInspectMeta {
        &self.frame.inspect_meta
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
        message: impl Into<String>,
        remediation: Option<String>,
        key: Option<NoticeKey>,
    ) {
        if let Ok(win) = self.runtime.window_mut(window_id) {
            win.app_mut().canvas_dialogs.publish_notice(severity, message.into(), remediation, key);
        }
    }

    pub(crate) fn set_window_status_banner(&mut self, window_id: DesktopWindowId, message: impl Into<String>) {
        self.set_window_notice(window_id, NoticeSeverity::Error, message, None, None);
    }

    /// Execute one UI frame (polling live control requests, handling OS events, and rendering).
    /// Run once-per-frame non-rendering host logic (device-lost polling, live control intake,
    /// close arbitration, macOS native menu polling, export warnings, and deferred preference
    /// persistence). Called by [`eframe::App::logic`] before `ui()` (and even when minimized).
    pub fn step_logic(&mut self, ctx: &egui::Context) {
        self.frame.frame_seq = self.frame.frame_seq.wrapping_add(1);
        self.maintain_recovery_journals_throttled();
        self.poll_pending_graphics_errors();
        self.poll_background_task(ctx);
        let _ = self.poll_live_control(ctx);
        let initial_window_id = self.active_window_id();
        self.handle_close_request(ctx, initial_window_id);
        #[cfg(target_os = "macos")]
        if self.mac_menu.mac_menu_host.is_installed_for_nsapp() {
            let bar_window_id = self.active_window_id();
            self.sync_macos_menu_if_needed(ctx, bar_window_id);
            while let Some(cmd_id) = self.mac_menu.mac_menu_host.poll_triggered_command_id() {
                if !self.dispatch_queued_mac_menu_command(Some(ctx), &cmd_id) {
                    break;
                }
            }
        }
        self.drain_macos_apple_events(Some(ctx));
        let _ = self.drain_os_open_files(Some(ctx));
        let active_window_id = self.active_window_id();
        if self.frame.pending_workspace_layout_persist && !ctx.input(|i| i.pointer.any_down()) {
            self.frame.pending_workspace_layout_persist = false;
            self.runtime.notify_preferences_changed(active_window_id);
        }
        self.frame.logic_ran_for_pass = true;
    }

    /// Render one `egui` UI pass, ensuring [`Self::step_logic`] runs once on pass 0 when driven
    /// directly by headless tests outside [`eframe::App`].
    pub fn step_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if !std::mem::take(&mut self.frame.logic_ran_for_pass) && ctx.current_pass_index() == 0 {
            self.step_logic(&ctx);
            self.frame.logic_ran_for_pass = false;
        }
        self.step_ui_only(ui);
    }

    fn step_ui_only(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let initial_window_id = self.active_window_id();

        if let Ok(win) = self.runtime.window(initial_window_id) {
            let _ = curvebook_ui_egui::egui_shell::fonts::follow_locale(&ctx, &win.app().locale);
            let tokens = Tokens::from_theme_spec(&win.app().theme, &win.app().locale);
            tokens.apply_to_ctx_and_ui(&ctx, ui);
        }
        ctx.options_mut(|o| o.zoom_with_keyboard = false);

        self.frame.menu_popup_was_open = egui::Popup::is_any_open(&ctx);
        let bar_window_id = self.active_window_id();
        if let Ok(win) = self.runtime.window_mut(bar_window_id) {
            let in_window_menus = win.in_window_menus();
            win.app_mut().host_draws_menu_bar = !in_window_menus;
            win.app_mut().host_draws_status_toast = true;
        }
        self.render_window_switcher_strip(ui);
        if curvebook_ui_egui::egui_shell::ui_kit::consume_key_if_ctx(&ctx, !self.lifecycle.close_dialog_open, egui::Modifiers::COMMAND, egui::Key::Q)
        {
            let quit_win_id = self.active_window_id();
            self.execute_menu_command(Some(&ctx), quit_win_id, "app.quit");
        }

        let input_window_id = self.active_window_id();
        let ppp = ctx.pixels_per_point().clamp_or_lo(0.5, 8.0);
        let ui_scale = ctx.zoom_factor().clamp_or_lo(0.5, 4.0);
        let native_ppp = ctx.native_pixels_per_point().unwrap_or(ppp / ui_scale).clamp_or_lo(0.5, 8.0);
        let ppi_override = self.runtime.window(input_window_id).ok().and_then(|w| w.app().display_ppi_override());
        self.graphics.screen_density.maybe_refresh_for_ui_scale(native_ppp, ui_scale, ppi_override);
        let screen_ppi = self.graphics.screen_density.effective_ppi();
        if let Ok(win) = self.runtime.window_mut(input_window_id) {
            win.app_mut().egui_views.canvas_view.screen_ppi = screen_ppi;
            win.app_mut().egui_views.center_stage.secondary_canvas_view.screen_ppi = screen_ppi;
        }
        let available_rect = ui.available_rect_before_wrap();
        let active_sheet_id = self.runtime.window(input_window_id).map(|w| w.app().document().active_sheet_id.clone()).unwrap_or(None);

        if active_sheet_id != self.frame.last_active_sheet_id {
            self.frame.last_active_sheet_id = active_sheet_id;
            ctx.request_repaint();
        }

        let frame_had_scroll_input = ctx.input(|i| i.smooth_scroll_delta.length_sq() > 0.01);
        let prev_grid_scroll = self
            .runtime
            .window(input_window_id)
            .ok()
            .map(|w| (w.app().egui_views.column_grid.scroll_offset_pt, w.app().egui_views.center_stage.secondary_column_grid.scroll_offset_pt));
        let mut next_intents = PendingUiIntents::default();
        self.frame.inspect_meta.clear();
        let needs_inspect = !self.frame.interactive_accesskit_gating
            || self.live.live_control.is_some()
            || self.live.pending_live_action.is_some()
            || !self.live.deferred_live_requests.is_empty();
        self.frame.inspect_meta.set_recording(needs_inspect);
        ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("cb.interactive_accesskit_gated"), !needs_inspect));
        ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("cb.desktop_host_owns_status_live_region"), true));
        // A repeated layout pass keeps the snapshot of the discarded one, whose commits are still queued.
        let carried_snapshot = self.frame.bg_inline_edit_snapshot.take().filter(|_| self.live.discarded_carry_passes > 0);
        self.frame.bg_inline_edit_snapshot = if self.has_active_background_task_on(input_window_id) {
            carried_snapshot
                .or_else(|| self.runtime.window(input_window_id).ok().and_then(|win| background_task::capture_inline_edit_snapshot(win.app())))
        } else {
            None
        };
        let report = if let Ok(win) = self.runtime.window_mut(input_window_id) {
            let mut views = std::mem::take(&mut win.app_mut().egui_views);
            let rep = inspect_bridge::render_egui_shell_frame_with_host(
                ui,
                win.app(),
                &mut views,
                &mut self.frame.inspect_meta,
                &mut next_intents,
                self.lifecycle.close_dialog_open,
            );
            win.app_mut().egui_views = views;
            rep
        } else {
            inspect_bridge::ShellAboutFrameReport::default()
        };
        if !needs_inspect {
            self.frame.inspect_meta.clear();
        }
        let post_grid_scroll = self
            .runtime
            .window(input_window_id)
            .ok()
            .map(|w| (w.app().egui_views.column_grid.scroll_offset_pt, w.app().egui_views.center_stage.secondary_column_grid.scroll_offset_pt));
        let scroll_active_this_frame = frame_had_scroll_input || (prev_grid_scroll.is_some() && post_grid_scroll != prev_grid_scroll);
        self.frame.last_regions = report.regions;
        self.live.pending_intents.merge_pass(next_intents);
        self.frame.menu_popup_was_open |= report.menu_popup_open;

        let canvas_rect = report.regions.canvas_rect_pt.unwrap_or(available_rect);
        self.sync_canvas_viewport(input_window_id, canvas_rect, ppp);
        if self.process_canvas_input_inner(ui, input_window_id) {
            ctx.request_repaint();
        }
        self.render_dnd_hover_overlay(ui);
        self.render_status_banner_toast(&ctx, input_window_id);
        self.render_busy_card(&ctx, input_window_id);

        let post_window_id = self.active_window_id();
        let will_discard = ctx.will_discard();
        let force_commit = will_discard && self.live.discarded_carry_passes >= 7;
        if will_discard && !force_commit {
            self.live.discarded_carry_passes = self.live.discarded_carry_passes.saturating_add(1);
            let _ = self.commit_pending_intents(&ctx, post_window_id, true);
            ctx.request_repaint();
        } else {
            self.live.discarded_carry_passes = 0;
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
        self.frame.last_geometry_stamp = Some(GeometryStamp::from_context(self.frame.frame_seq, &ctx, [phys_w, phys_h], !will_discard));
        let now_wants_kb = ctx.egui_wants_keyboard_input();
        if self.live.pending_live_action.is_some() {
            self.live.pending_live_ever_wanted_kb |= now_wants_kb;
        }
        if !will_discard {
            let had_pending = self.live.pending_live_action.is_some();
            self.flush_deferred_live_requests(&ctx, scroll_active_this_frame);
            if !had_pending && let Ok(win) = self.runtime.window_mut(post_window_id) {
                inspect_bridge::clear_stale_non_grid_textbox_focus(
                    win.app_mut(),
                    &self.frame.inspect_meta,
                    self.frame.last_egui_wants_kb,
                    now_wants_kb,
                );
            }
            self.frame.last_egui_wants_kb = now_wants_kb;
        }
        // Sync native window title AFTER post-render intent commits and deferred live-control
        // actions so title/dirty-marker updates take effect on the same frame (`AUD-06-06`).
        let final_window_id = self.active_window_id();
        self.sync_window_title(&ctx, final_window_id);
        #[cfg(target_os = "macos")]
        self.sync_macos_menu_if_needed(&ctx, final_window_id);
        if !self.live.pending_synthetic_egui_batches.is_empty() || self.live.pending_live_action.is_some() {
            ctx.request_repaint();
        }
    }

    pub(crate) fn active_window_id(&self) -> DesktopWindowId {
        self.runtime.focused_window_id().unwrap_or(self.primary_window_id)
    }

    pub(crate) fn sync_window_title(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        let Ok(win) = self.runtime.window(window_id) else {
            return;
        };
        let title = win.window_title();
        if title != self.frame.last_title {
            self.frame.last_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    fn on_active_window_switched(&mut self) {
        self.frame.last_frame_size = [0, 0];
        self.frame.last_scale_factor = 0.0;
        self.frame.last_title.clear();
        self.frame.hovered_paths_active = false;
        self.lifecycle.close_dialog_open = false;
        self.frame.pending_workspace_layout_persist = false;
        self.live.pending_intents = PendingUiIntents::default();
        self.live.discarded_carry_passes = 0;
        #[cfg(target_os = "macos")]
        {
            self.mac_menu.last_mac_menu_fingerprint = None;
        }
    }

    fn focus_and_prompt_unsaved(&mut self, ctx: Option<&egui::Context>, window_id: DesktopWindowId) {
        if self.runtime.focused_window_id() != Some(window_id) && self.runtime.focus_window(window_id).unwrap_or(false) {
            self.on_active_window_switched();
        }
        if let Some(ctx) = ctx {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.lifecycle.close_dialog_open = true;
    }

    pub(crate) fn apply_close_outcome(&mut self, ctx: Option<&egui::Context>, outcome: &DesktopEventOutcome) {
        if let Some(CloseDisposition::PromptUnsaved { window_id, .. }) = outcome.close_disposition {
            self.focus_and_prompt_unsaved(ctx, window_id);
            return;
        }
        if !matches!(outcome.close_disposition, Some(CloseDisposition::Closed)) {
            return;
        }
        if let Some(closed_id) = outcome.window_id {
            self.cancel_background_tasks_for_window(closed_id);
        }
        self.cancel_orphaned_background_tasks();
        self.lifecycle.close_dialog_open = false;
        if self.runtime.window_count() > 0 && self.lifecycle.quit_in_progress {
            match self.runtime.request_app_quit(None, false) {
                Ok(next_outcome) => {
                    self.cancel_orphaned_background_tasks();
                    if let Some(CloseDisposition::PromptUnsaved { window_id, .. }) = next_outcome.close_disposition {
                        self.focus_and_prompt_unsaved(ctx, window_id);
                        return;
                    }
                }
                Err(err) => {
                    self.cancel_orphaned_background_tasks();
                    self.lifecycle.quit_in_progress = false;
                    let active_id = self.active_window_id();
                    self.set_window_notice(active_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("app.quit"))));
                }
            }
        }
        if self.runtime.window_count() > 0 {
            if let Some(ctx) = ctx {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            self.lifecycle.close_confirmed = false;
            self.on_active_window_switched();
        } else {
            self.lifecycle.quit_in_progress = false;
            self.lifecycle.close_confirmed = true;
            if let Some(ctx) = ctx {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn handle_close_request(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.lifecycle.close_confirmed {
            return;
        }
        if self.graphics.device_lost_recovered {
            // Confirming close closes the root viewport holding EVERY logical window, so flush
            // and verify recovery across all windows before bypassing unsaved prompts (`CB-1368`).
            let all_window_ids = self.runtime.window_ids();
            for id in &all_window_ids {
                if self.flush_open_edits(Some(ctx), *id).is_err() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    return;
                }
            }
            let all_recovered = !all_window_ids.is_empty()
                && all_window_ids.iter().all(|id| {
                    self.runtime.window_mut(*id).is_ok_and(|win| {
                        !win.has_unsaved_changes() || win.is_journal_checkpoint_current() || matches!(win.checkpoint_recovery_journal(), Ok(true))
                    })
                });
            if all_recovered {
                self.lifecycle.close_dialog_open = false;
                self.lifecycle.quit_in_progress = false;
                self.lifecycle.close_confirmed = true;
                return;
            }
            self.graphics.device_lost_recovered = false;
        }
        self.lifecycle.quit_in_progress = false;
        if self.flush_open_edits(Some(ctx), window_id).is_err() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            return;
        }
        match self.runtime.dispatch(DesktopHostEvent::WindowCloseRequested { window_id, force: false }) {
            Ok(outcome) => {
                self.apply_close_outcome(Some(ctx), &outcome);
            }
            Err(err) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                if matches!(err, crate::desktop_host::DesktopHostError::RecoveryJournal(_)) {
                    if let Ok(win) = self.runtime.window_mut(window_id) {
                        win.app_mut().egui_views.app_modals.recovery_lock_lost_detail = Some(err.to_string());
                        win.app_mut().egui_views.app_modals.unsaved_changes_context =
                            curvebook_ui_egui::egui_shell::app_modals::UnsavedChangesPromptContext::RecoveryLockLost;
                        win.app_mut().egui_views.app_modals.unsaved_changes_open = true;
                    }
                    self.lifecycle.close_dialog_open = true;
                } else {
                    self.set_window_notice(window_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("window.close"))));
                    self.lifecycle.close_dialog_open = true;
                }
            }
        }
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn dispatch_queued_mac_menu_command(&mut self, ctx: Option<&egui::Context>, cmd_id: &str) -> bool {
        if self.lifecycle.close_confirmed || self.runtime.window_count() == 0 {
            return false;
        }
        let target_window_id = self.active_window_id();
        self.execute_menu_command(ctx, target_window_id, cmd_id);
        !self.lifecycle.close_confirmed && self.runtime.window_count() > 0
    }

    fn sync_canvas_viewport(&mut self, window_id: DesktopWindowId, canvas_rect: egui::Rect, ppp: f32) {
        let clamped_ppp = ppp.clamp_or_lo(0.5, 8.0);
        if (clamped_ppp - self.frame.last_scale_factor).abs() > 0.001 {
            self.frame.last_scale_factor = clamped_ppp;
            let _ = self.runtime.dispatch(DesktopHostEvent::ScaleFactorChanged { window_id, scale_factor: clamped_ppp });
        }

        let width_px = ((canvas_rect.width() * clamped_ppp).round().max(1.0)) as u32;
        let height_px = ((canvas_rect.height() * clamped_ppp).round().max(1.0)) as u32;
        if [width_px, height_px] != self.frame.last_frame_size {
            self.frame.last_frame_size = [width_px, height_px];
            let _ = self.runtime.dispatch(DesktopHostEvent::Resized { window_id, width_px, height_px });
        }
    }

    /// Process host-level `egui` file drag-and-drop and global desktop shortcut events.
    pub fn process_canvas_input(&mut self, ui: &egui::Ui, window_id: DesktopWindowId) {
        let _ = self.process_canvas_input_inner(ui, window_id);
    }

    fn process_canvas_input_inner(&mut self, ui: &egui::Ui, window_id: DesktopWindowId) -> bool {
        let (key_events, raw_hovered, raw_dropped) = ui.ctx().input(|i| {
            let mut keys = Vec::new();
            for event in &i.events {
                if let egui::Event::Key { key, pressed, modifiers, .. } = *event {
                    keys.push((key, pressed, modifiers));
                }
            }
            let hovered = if i.raw.hovered_files.is_empty() { Vec::new() } else { i.raw.hovered_files.clone() };
            let dropped = if i.raw.dropped_files.is_empty() { Vec::new() } else { i.raw.dropped_files.clone() };
            (keys, hovered, dropped)
        });

        let dnd_acted = if raw_hovered.is_empty() && raw_dropped.is_empty() && !self.frame.hovered_paths_active {
            false
        } else {
            // The canvas under the pointer has already queued the images it places at the drop point.
            let host_dropped: Vec<_> = raw_dropped.iter().filter(|f| !self.canvas_inserts_dropped_image(f.path())).cloned().collect();
            self.dispatch_file_dnd(window_id, &raw_hovered, &host_dropped)
        };
        let key_acted = if key_events.is_empty() { false } else { self.dispatch_key_events(ui.ctx(), window_id, &key_events) };
        dnd_acted || key_acted
    }

    fn canvas_inserts_dropped_image(&self, path: &std::path::Path) -> bool {
        self.live.pending_intents.intents().iter().any(|intent| {
            matches!(intent, curvebook_ui_egui::egui_shell::UiIntent::EngineCommand { command_id, params }
                if matches!(command_id.as_str(), "graph.insertImage" | "layout.insertImage")
                    && params.get("path").and_then(serde_json::Value::as_str) == path.to_str())
        })
    }

    fn window_has_blocking_modal(&self, window_id: DesktopWindowId) -> bool {
        self.lifecycle.close_dialog_open || self.runtime.window(window_id).is_ok_and(|w| w.app().has_open_modal())
    }

    fn render_status_banner_toast(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        let is_host_graphics_notice = self.graphics.graphics_device_notice.is_some();
        let notice = if is_host_graphics_notice {
            self.graphics.graphics_device_notice.clone()
        } else {
            self.runtime.window(window_id).ok().and_then(|w| w.app().canvas_dialogs.active_notice().cloned())
        };
        let Some(notice) = notice else {
            if let Some(focused) = ctx.memory(|m| m.focused()) {
                self.frame.last_non_toast_focus_id = Some(focused);
            }
            self.live.mounted_live_notice_event_id = None;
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

        let (fill_color, stroke_color, message_color, remediation_color, status_icon) = match notice.severity {
            NoticeSeverity::Error => {
                (tokens.error_bg, tokens.error, tokens.text_primary, tokens.error, curvebook_ui_egui::egui_shell::icons::IconId::XCircle)
            }
            NoticeSeverity::Warning => (
                tokens.warning_bg,
                tokens.warning,
                tokens.text_primary,
                tokens.warning,
                curvebook_ui_egui::egui_shell::icons::IconId::WarningTriangle,
            ),
            NoticeSeverity::Info => {
                (tokens.surface_card, tokens.accent, tokens.text_primary, tokens.text_muted, curvebook_ui_egui::egui_shell::icons::IconId::InfoCircle)
            }
        };
        let copy_lbl = if notice.copied { i18n::tr(&locale, "status.toast.copied") } else { i18n::tr(&locale, "status.toast.copy") };
        let copy_tip = i18n::tr(&locale, "status.toast.copy_tooltip");
        let dismiss_lbl = i18n::tr(&locale, "status.toast.dismiss");
        let should_announce_live = !notice.announced || self.live.mounted_live_notice_event_id == Some(notice.event_id);

        // Render above `Order::Foreground` (where `egui::Modal` and its scrim live) so notices are
        // never shadowed behind open dialogs and remain selectable, copyable, keyboard-reachable,
        // and dismissible (`R10.58`).
        egui::Area::new(egui::Id::unique("desktop.status_banner"))
            .order(egui::Order::Tooltip)
            .fade_in(false)
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -tokens.metrics.space_lg))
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
                        let m = &tokens.metrics;
                        let max_toast_w = (rect.width() - 48.0).clamp_or_lo(220.0, ui_kit::PROSE_MAX_WIDTH_PT + 180.0);
                        row.set_max_width(max_toast_w);
                        let body_font = egui::FontId::proportional(m.font_ui_body_pt);
                        let btn_h = m.min_hit_target_pt;
                        row.with_layout(egui::Layout::left_to_right(egui::Align::Center), |h| {
                            h.spacing_mut().item_spacing.x = m.space_md;
                            let icon_sz = curvebook_ui_egui::egui_shell::icons::ICON_INLINE_PT;
                            let (icon_rect, _) = h.allocate_exact_size(egui::vec2(icon_sz, icon_sz), egui::Sense::hover());
                            curvebook_ui_egui::egui_shell::icons::paint_icon(
                                h.painter(),
                                icon_rect,
                                status_icon,
                                curvebook_ui_egui::egui_shell::icons::IconWeight::Regular,
                                stroke_color,
                            );
                            let text_max_w = (max_toast_w - 168.0).clamp_or_lo(120.0, ui_kit::PROSE_MAX_WIDTH_PT);
                            h.scope(|text_ui| {
                                text_ui.set_max_width(text_max_w);
                                text_ui.vertical(|col| {
                                    col.spacing_mut().item_spacing.y = m.space_xxs;
                                    col.add(
                                        egui::Label::new(egui::RichText::new(&notice.message).font(body_font.clone()).color(message_color))
                                            .wrap()
                                            .selectable(true),
                                    );
                                    if let Some(rem) = notice.remediation.as_deref() {
                                        col.add(
                                            egui::Label::new(
                                                egui::RichText::new(rem)
                                                    .font(egui::FontId::proportional(m.font_ui_small_pt))
                                                    .color(remediation_color),
                                            )
                                            .wrap()
                                            .selectable(true),
                                        );
                                    }
                                });
                            });
                            h.add_space(m.space_xs);
                            let mut copy_spec = ButtonSpec::new(copy_lbl).with_widget_id("status.toast.copy");
                            copy_spec.width = ButtonWidth::FitText { min_w: 64.0, max_w: 160.0, pad_x: 20.0 };
                            copy_spec.height = btn_h;
                            copy_spec.font_size = m.font_ui_body_pt;
                            copy_spec.tooltip = Some(copy_tip);
                            copy_spec.z_layer = ZLayer::Tooltip;
                            let (copy_resp, copy_hit) = ui_kit::ghost_button(h, &tokens, None, copy_spec);
                            if let Some(resp) = copy_resp.as_ref() {
                                copy_btn_id = Some(resp.id);
                                ctx.accesskit_node_builder(resp.id, |node| {
                                    node.set_label(copy_lbl);
                                });
                            }
                            copy_clicked |= copy_hit;
                            let mut dismiss_spec = ButtonSpec::new("×").with_widget_id("status.toast.dismiss");
                            dismiss_spec.width = ButtonWidth::Fixed(btn_h);
                            dismiss_spec.height = btn_h;
                            dismiss_spec.font_size = m.font_ui_body_pt;
                            dismiss_spec.tooltip = Some(dismiss_lbl);
                            dismiss_spec.a11y_label_override = Some(dismiss_lbl);
                            dismiss_spec.z_layer = ZLayer::Tooltip;
                            let (dismiss_resp, dismiss_hit) = ui_kit::ghost_button(h, &tokens, None, dismiss_spec);
                            if let Some(resp) = dismiss_resp.as_ref() {
                                dismiss_btn_id = Some(resp.id);
                                ctx.accesskit_node_builder(resp.id, |node| {
                                    node.set_label(dismiss_lbl);
                                });
                            }
                            dismiss |= dismiss_hit;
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
            self.frame.last_non_toast_focus_id = Some(focused);
        }

        if toast_visible && !ctx.will_discard() {
            self.live.mounted_live_notice_event_id = should_announce_live.then_some(notice.event_id);
            if is_host_graphics_notice {
                if let Some(n) = self.graphics.graphics_device_notice.as_mut()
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
                if let Some(n) = self.graphics.graphics_device_notice.as_mut()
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
                self.graphics.graphics_device_notice = None;
            } else {
                self.clear_window_status_banner(window_id);
            }
            self.live.mounted_live_notice_event_id = None;
            if let Some(prev_id) = self.frame.last_non_toast_focus_id
                && ctx.read_response(prev_id).is_some()
            {
                ctx.memory_mut(|m| m.request_focus(prev_id));
            } else {
                if let Some(id) = dismiss_btn_id {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
                self.frame.last_non_toast_focus_id = None;
            }
        }
    }
}

#[cfg(test)]
mod tests;

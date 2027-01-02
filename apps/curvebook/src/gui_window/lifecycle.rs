#![forbid(unsafe_code)]

//! Native desktop lifecycle guards, throttled journal maintenance, and ordered clean exit teardown
//! (including macOS `-[NSApplication terminate:]` / Dock › Quit where `eframe::run_native` never
//! returns).

use std::any::Any;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::{CleanupHook, CurveBookNativeApp, PendingPostSaveAction, gpu_startup};
use crate::desktop_host::DesktopWindowId;

/// Minimum interval between in-memory recovery lease/cleanup checks during `step_logic` frames.
const JOURNAL_MAINTENANCE_CHECK_INTERVAL: Duration = Duration::from_secs(5);

/// Pre-launch host guards transferred into [`CurveBookNativeApp`] so both normal exit, macOS
/// Dock › Quit (`eframe::App::on_exit`), and pre-window graphics initialization failures tear them
/// down in strict order.
#[derive(Default)]
pub struct NativeDesktopGuards {
    /// Single-instance loopback handoff listener (`instance.json`); stopped first on exit and
    /// before any blocking graphics initialization error dialog.
    pub single_instance: Option<crate::single_instance::PrimaryInstanceGuard>,
    /// Opaque live-control server + auto-generated token-file guard; stopped/dropped during
    /// `finish_exit()` even when `eframe::run_native` does not return.
    pub live_control_server: Option<Box<dyn Any + Send>>,
}

/// Window close/quit confirmation, exit cleanup, host lifecycle guards, and OS open-file queue state.
pub(crate) struct NativeLifecycleState {
    pub(crate) close_dialog_open: bool,
    pub(crate) quit_in_progress: bool,
    pub(super) pending_post_save_action: Option<(DesktopWindowId, PendingPostSaveAction)>,
    pub(crate) close_confirmed: bool,
    pub(super) on_exit_cleanup: Option<CleanupHook>,
    pub(super) pending_os_open_files: crate::os_open_file::OsOpenFileQueue,
    pub(super) single_instance_guard: Option<crate::single_instance::PrimaryInstanceGuard>,
    pub(super) macos_apple_events: Option<crate::macos_apple_events::MacOsAppleEventBridge>,
    pub(super) first_frame_guard: Option<gpu_startup::FirstFrameHangGuard>,
    pub(super) live_control_guards: Option<Box<dyn Any + Send>>,
    pub(super) hang_watchdog: Option<crate::hang_watch::HangWatchdog>,
    pub(super) last_journal_maintenance: Option<Instant>,
}

impl NativeLifecycleState {
    pub(super) fn new(on_exit_cleanup: Option<CleanupHook>) -> Self {
        Self {
            close_dialog_open: false,
            quit_in_progress: false,
            pending_post_save_action: None,
            close_confirmed: false,
            on_exit_cleanup,
            pending_os_open_files: crate::os_open_file::OsOpenFileQueue::new(),
            single_instance_guard: None,
            macos_apple_events: None,
            first_frame_guard: None,
            live_control_guards: None,
            hang_watchdog: None,
            last_journal_maintenance: None,
        }
    }
}

impl CurveBookNativeApp {
    /// Attach the single-instance loopback handoff guard so `finish_exit()` stops it first.
    #[must_use]
    pub fn with_single_instance_guard(mut self, guard: Option<crate::single_instance::PrimaryInstanceGuard>) -> Self {
        self.lifecycle.single_instance_guard = guard;
        self
    }

    /// Attach the live-control server + token guard so `finish_exit()` stops and unlinks it even
    /// on macOS Dock › Quit where `eframe::run_native` does not return.
    #[must_use]
    pub fn with_live_control_guards(mut self, guards: Option<Box<dyn Any + Send>>) -> Self {
        self.lifecycle.live_control_guards = guards;
        self
    }

    pub(super) fn with_macos_apple_events(mut self, bridge: Option<crate::macos_apple_events::MacOsAppleEventBridge>) -> Self {
        self.lifecycle.macos_apple_events = bridge;
        self
    }

    pub(super) fn drain_macos_apple_events(&mut self, ctx: Option<&eframe::egui::Context>) {
        let Some(bridge) = self.lifecycle.macos_apple_events.as_ref() else {
            return;
        };
        let outcome = bridge.drain_into_host();
        if outcome.quit_requested && !self.lifecycle.close_confirmed && self.runtime.window_count() > 0 {
            let quit_win_id = self.active_window_id();
            self.execute_menu_command(ctx, quit_win_id, "app.quit");
            if self.lifecycle.close_dialog_open {
                crate::macos_apple_events::activate_for_unsaved_quit_prompt();
            }
        }
    }

    pub(super) fn with_first_frame_guard(mut self, guard: Option<gpu_startup::FirstFrameHangGuard>) -> Self {
        self.lifecycle.first_frame_guard = guard;
        self
    }

    /// Perform throttled in-memory recovery lease renewal and retry pending `ops.journal`
    /// truncation during active `step_logic` frames without requesting repaints or doing per-frame
    /// disk I/O.
    pub(super) fn maintain_recovery_journals_throttled(&mut self) {
        let due = self.lifecycle.last_journal_maintenance.is_none_or(|prev| prev.elapsed() >= JOURNAL_MAINTENANCE_CHECK_INTERVAL);
        if !due {
            return;
        }
        self.lifecycle.last_journal_maintenance = Some(Instant::now());
        self.runtime.maintain_recovery_journals();
    }

    /// Run ordered clean shutdown cleanup (also invoked from `eframe::App::on_exit` on macOS
    /// `-[NSApplication terminate:]` where `eframe::run_native` never returns):
    ///
    /// 1. Stop `single_instance_guard` first so no secondary-launch handoffs are accepted & lost.
    /// 2. Flush open inline edits across all windows before persisting preferences & closing journals.
    /// 3. Disarm `gpu_startup_sentinel` on clean exit (when not device-lost).
    /// 4. Stop/drop `live_control_guards` (closing listener & unlinking auto-generated token file).
    /// 5. Shut down OS integration background workers (clipboard + Linux XDG print-portal watchers).
    /// 6. Clear both `ActiveBackgroundTask` and `PendingDonorLoad`.
    pub fn finish_exit(&mut self) {
        // 1. Stop accepting secondary-launch handoffs immediately and drop Apple Event & first-frame guards.
        let _ = self.lifecycle.single_instance_guard.take();
        let _ = self.lifecycle.macos_apple_events.take();
        let _ = self.lifecycle.first_frame_guard.take();
        self.clear_background_tasks();
        crate::os_open_file::clear_os_open_file_repaint_ctx();
        #[cfg(target_os = "macos")]
        crate::mac_menu::clear_egui_repaint_event_handler();
        self.drain_pending_control_on_exit();

        // 2. Flush open inline edits across all open windows before preferences & journal close.
        for win_id in self.runtime.window_ids() {
            let _ = self.flush_open_edits(None, win_id);
        }
        if let Some(cleanup) = self.lifecycle.on_exit_cleanup.take()
            && let Err(err) = cleanup(&mut self.runtime)
        {
            eprintln!("curvebook shutdown cleanup warning: {err}");
        }
        if self.graphics.device_lost_recovered {
            if let Some(flag) = self.graphics.device_lost_recovered_flag.as_ref() {
                flag.store(true, Ordering::Release);
            }
            let _ = self.runtime.close_clean_windows_force();
        } else {
            let _ = self.runtime.close_all_force();
        }

        // 3. Disarm GPU startup sentinel on clean exit (when not device-lost).
        if !self.graphics.device_lost_recovered
            && let Some(sentinel) = self.graphics.gpu_startup_sentinel.as_ref()
        {
            sentinel.disarm_on_clean_exit();
        }

        // 4. Stop live-control server & unlink auto-generated token file, then stop hang watchdog.
        let _ = self.lifecycle.live_control_guards.take();
        self.runtime.lease_keepalive_registry().clear();
        let _ = self.lifecycle.hang_watchdog.take();

        // 5. Shut down background OS integration workers (clipboard + XDG print portal watchers).
        curvebook_ui_egui::os_integration::shutdown_os_integration_workers();

        // 6. Ensure both ActiveBackgroundTask and PendingDonorLoad are cleared.
        self.clear_background_tasks();
    }
}

impl Drop for CurveBookNativeApp {
    fn drop(&mut self) {
        let _ = self.lifecycle.single_instance_guard.take();
        let _ = self.lifecycle.macos_apple_events.take();
        let _ = self.lifecycle.first_frame_guard.take();
        self.clear_background_tasks();
        crate::os_open_file::clear_os_open_file_repaint_ctx();
        #[cfg(target_os = "macos")]
        crate::mac_menu::clear_egui_repaint_event_handler();
        self.drain_pending_control_on_exit();
        let _ = self.runtime.close_clean_windows_force();
        self.runtime.lease_keepalive_registry().clear();
        let _ = self.lifecycle.live_control_guards.take();
        let _ = self.lifecycle.hang_watchdog.take();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use curvebook_format::recovery::JournalLockLease;
    use curvebook_format::{CrashRecoveryJournal, DirectoryJournalBackend, JournalBackend as _};
    use curvebook_ui_egui::egui_shell::DonorPickerTarget;
    use curvebook_ui_egui::interaction::ViewportMetrics;
    use eframe::egui;
    use serde_json::json;

    use super::*;
    use crate::desktop_host::{DesktopHostConfig, DesktopHostRuntime, current_epoch_ms};
    use crate::gui_window::background_task::{PendingDonorLoad, test_dummy_active_task};
    use crate::gui_window::gpu_startup::{GpuStartupLoadOutcome, GpuStartupSentinel, load_gpu_startup_state};

    #[test]
    fn finish_exit_runs_ordered_teardown_flushes_inline_edits_disarms_sentinel_and_drops_guards() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("cb-finish-exit-order-{}-{}", std::process::id(), current_epoch_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        curvebook_platform::ensure_private_secret_dir(&dir)?;

        let rec_root = dir.join("recovery");
        let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(rec_root.clone()), ..DesktopHostConfig::default() });
        let w1 = rt.open_window(None, vp)?;
        rt.window_mut(w1)?
            .execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "cols": 1, "rows": 2 }))?;

        // Open an uncommitted inline grid edit that finish_exit() must flush before close_all_force().
        {
            let win = rt.window_mut(w1)?;
            win.app_mut().egui_views.column_grid.inline_edit = Some(curvebook_ui_egui::egui_shell::data_grid::GridInlineEditBuffer {
                sheet_id: curvebook_doc::SheetId::new("ds-1"),
                target: curvebook_ui_egui::egui_shell::data_grid::GridInlineEditTarget::Cell(curvebook_ui_egui::GridCellCoord::new(0, 0, 0)),
                draft: String::from("42.5"),
                focused_once: true,
            });
        }

        let single_guard = crate::single_instance::PrimaryInstanceGuard::start_with_handler(&dir, |_| {}).map_err(std::io::Error::other)?;
        let inst_path = crate::single_instance::instance_file_path(&dir);
        assert!(inst_path.is_file());

        let state_path = dir.join("gpu-startup-state.json");
        let sentinel = Arc::new(GpuStartupSentinel::from_state_path(Some(state_path.clone()), "macos", "0.1.0", false));
        sentinel.arm();
        assert!(sentinel.is_armed());

        let live_guard_dropped = Arc::new(AtomicBool::new(false));
        let live_guard_flag = Arc::clone(&live_guard_dropped);
        let live_drop_sentinel = std::mem::DropGuard::new((), move |()| {
            live_guard_flag.store(true, Ordering::Release);
        });

        let single_dropped_before_cleanup = Arc::new(AtomicBool::new(false));
        let single_check_flag = Arc::clone(&single_dropped_before_cleanup);
        let inst_path_check = inst_path.clone();
        let cleanup: CleanupHook = Box::new(move |_rt| {
            single_check_flag.store(!inst_path_check.exists(), Ordering::Release);
            Ok(())
        });

        let mut app = CurveBookNativeApp::new(rt, w1, Some(cleanup))
            .with_gpu_startup_sentinel(Arc::clone(&sentinel))
            .with_single_instance_guard(Some(single_guard))
            .with_live_control_guards(Some(Box::new(live_drop_sentinel)));

        let (dummy_task, _keep_tx) = test_dummy_active_task(w1);
        let task_cancel = Arc::clone(&dummy_task.cancel_flag);
        app.background.active = Some(dummy_task);
        let (_donor_tx, donor_rx) = std::sync::mpsc::channel();
        let donor_cancel = Arc::new(AtomicBool::new(false));
        app.background.pending_donor_load = Some(PendingDonorLoad {
            window_id: w1,
            target: DonorPickerTarget::ApplyStyle,
            path: String::from("/lab/donor.curvebook"),
            cancel_flag: Arc::clone(&donor_cancel),
            rx: donor_rx,
            join_handle: None,
        });

        app.finish_exit();

        assert!(single_dropped_before_cleanup.load(Ordering::Acquire), "single_instance_guard must drop BEFORE on_exit_cleanup/close_all_force");
        assert!(!inst_path.exists(), "finish_exit must stop single_instance_guard and unlink instance.json");
        assert!(!sentinel.is_armed(), "finish_exit must disarm gpu_startup_sentinel on clean exit");
        assert!(matches!(load_gpu_startup_state(&state_path), GpuStartupLoadOutcome::Loaded(ref s) if !s.in_progress));
        assert!(live_guard_dropped.load(Ordering::Acquire), "finish_exit must drop live_control_guards (critical for macOS Dock > Quit)");
        assert!(task_cancel.load(Ordering::Relaxed) && app.background.active.is_none());
        assert!(donor_cancel.load(Ordering::Relaxed) && app.background.pending_donor_load.is_none());

        // Flushed inline edit (42.5) must have been saved into the kept recovery snapshot!
        let snap_bytes = std::fs::read(rec_root.join(curvebook_format::SNAPSHOT_FILE_NAME))?;
        let doc = curvebook_format::open_project_bytes(&snap_bytes)?;
        let cell = doc.data_sheet(&curvebook_doc::SheetId::new("ds-1")).and_then(|s| s.cell(curvebook_doc::CellCoord::new(0, 0, 0)));
        assert_eq!(cell.and_then(|c| c.active_number()), Some(42.5), "finish_exit must flush open inline edit before close_all_force");

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn drop_clears_global_os_open_file_repaint_ctx_even_without_finish_exit() -> Result<(), Box<dyn std::error::Error>> {
        let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
        let w1 = rt.open_window(None, vp)?;
        let ctx = egui::Context::default();
        let repaints = Arc::new(AtomicUsize::new(0));
        let repaints_cb = Arc::clone(&repaints);
        ctx.set_request_repaint_callback(move |_| {
            repaints_cb.fetch_add(1, Ordering::AcqRel);
        });
        crate::os_open_file::install_os_open_file_repaint_ctx(ctx);
        {
            let _app = CurveBookNativeApp::new(rt, w1, None);
        }
        // After Drop (without calling finish_exit), waking global repaint ctx must NOT fire repaints.
        let before = repaints.load(Ordering::Acquire);
        crate::os_open_file::raise_and_wake_os_open_file_window();
        assert_eq!(repaints.load(Ordering::Acquire), before, "CurveBookNativeApp::drop must clear global repaint egui::Context");
        Ok(())
    }

    #[test]
    fn step_logic_renews_due_recovery_lease_with_zero_idle_repaints() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("cb-step-logic-lease-{}-{}", std::process::id(), current_epoch_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;

        let old_ts = current_epoch_ms().saturating_sub(120_000);
        let backend = DirectoryJournalBackend::open_dir(&dir)?;
        let (journal, _) = CrashRecoveryJournal::open_or_recover(backend.clone(), "curvebook-pid-step-logic", 300_000, old_ts)?;
        assert_eq!(backend.read_lease()?.as_ref().map(|l: &JournalLockLease| l.acquired_epoch_ms), Some(old_ts));

        let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
        let w1 = rt.open_window(None, vp)?;
        rt.window_mut(w1)?.attach_recovery_journal(journal);

        let ctx = egui::Context::default();
        let repaints = Arc::new(AtomicUsize::new(0));
        let repaints_cb = Arc::clone(&repaints);
        ctx.set_request_repaint_callback(move |_| {
            repaints_cb.fetch_add(1, Ordering::AcqRel);
        });
        let mut app = CurveBookNativeApp::new(rt, w1, None);
        app.step_logic(&ctx);

        let renewed_ts = backend.read_lease()?.map(|l| l.acquired_epoch_ms).unwrap_or(0);
        assert!(renewed_ts > old_ts, "step_logic must renew due recovery lease on disk");
        assert_eq!(repaints.load(Ordering::Acquire), 0, "step_logic lease renewal must NEVER call ctx.request_repaint()");

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}

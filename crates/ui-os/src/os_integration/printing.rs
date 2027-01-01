#[cfg(all(unix, not(target_os = "macos")))]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(all(unix, not(target_os = "macos")))]
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;
#[cfg(all(unix, not(target_os = "macos")))]
use std::time::Instant;

use curvebook_math::SafeClamp;
use curvebook_platform::process::DEFAULT_MAX_OUTPUT_BYTES;
#[cfg(all(unix, not(target_os = "macos")))]
use curvebook_platform::sync::Mutex;
use serde::{Deserialize, Serialize};

use super::{
    CandidateOutcome, OsAdapterStatus, OsCommandCandidate, ProcessBounds, StageDirGuard, run_candidate, run_candidate_with_stdio,
    run_first_available_candidate, sanitize_filename_stem,
};
#[cfg(all(unix, not(target_os = "macos")))]
use super::{STAGE_DIR_COUNTER, stage_dir_nonce};

/// Generated print spool artifact returned by `PrintJobSpec::spool_pdf`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrintSpoolOutput {
    pub pdf_bytes: Vec<u8>,
    pub page_count: usize,
    pub page_sizes_pt: Vec<(f64, f64)>,
    pub scale_percent: f64,
}

/// Discover configured OS print queue names (`lpstat -a` on Unix/macOS, `Get-Printer` on Windows),
/// returning an empty `Vec` gracefully when no spooler is available.
#[must_use]
pub fn discover_os_printers() -> Vec<String> {
    #[cfg(unix)]
    {
        let bounds =
            ProcessBounds { wall_timeout: Duration::from_secs(3), idle_timeout: Duration::from_secs(2), max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES };
        for prog in ["lpstat", "/usr/bin/lpstat"] {
            let candidate = OsCommandCandidate::new(prog, &["-a"]);
            if let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, bounds) {
                let parsed = parse_lpstat_printers(&String::from_utf8_lossy(&output.stdout));
                if !parsed.is_empty() {
                    return parsed;
                }
                return Vec::new();
            }
        }
        Vec::new()
    }
    #[cfg(target_os = "windows")]
    {
        let bounds =
            ProcessBounds { wall_timeout: Duration::from_secs(4), idle_timeout: Duration::from_secs(3), max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES };
        let candidate =
            OsCommandCandidate::new("powershell", &["-NoProfile", "-NonInteractive", "-Command", "Get-Printer | ForEach-Object { $_.Name }"]);
        if let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, bounds) {
            return parse_windows_printers(&String::from_utf8_lossy(&output.stdout));
        }
        Vec::new()
    }
}

#[cfg(any(unix, test))]
pub(super) fn parse_lpstat_printers(stdout: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("lpstat:") || lower.starts_with("no destinations") {
            continue;
        }
        if let Some(name) = trimmed.split_whitespace().next()
            && validate_printer_name_value(name).is_ok()
            && !out.iter().any(|existing: &String| existing == name)
        {
            out.push(name.to_owned());
        }
    }
    out
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn parse_windows_printers(stdout: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let name = line.trim();
        if !name.is_empty() && validate_printer_name_value(name).is_ok() && !out.iter().any(|existing: &String| existing == name) {
            out.push(name.to_owned());
        }
    }
    out
}

pub(super) fn validate_printer_name_value(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(String::from("printer name must not be empty"));
    }
    if trimmed.starts_with('-') {
        return Err(String::from("printer name must not begin with '-'"));
    }
    if trimmed.chars().any(|ch| ch.is_control() || matches!(ch, '\n' | '\r' | '\0')) {
        return Err(String::from("printer name contains invalid control characters"));
    }
    Ok(trimmed)
}

pub(super) fn sanitize_print_title(raw: &str) -> String {
    sanitize_filename_stem(raw, '-', 64, "curvebook-print")
}

/// Stage a print spool PDF cleanly via `curvebook_platform::write_atomic` and launch OS print preview
/// only when `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is set in the environment.
///
/// # Errors
/// Returns an error if `spool` does not contain a valid `%PDF-` payload or if atomic staging fails.
pub fn open_os_print_preview_dialog(spool: &crate::PrintSpoolOutput) -> Result<OsAdapterStatus, String> {
    open_os_print_preview_dialog_titled(spool, "curvebook-print")
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn build_windows_preview_candidate(stage_dir: &std::path::Path, pdf_path: &std::path::Path) -> Result<OsCommandCandidate, String> {
    const PS_OPEN_PREVIEW: &str = "param([Parameter(Mandatory=$true)][string]$PdfPath)\nStart-Process -FilePath $PdfPath\n";
    let ps1_path = stage_dir.join("open_preview.ps1");
    curvebook_platform::write_atomic(&ps1_path, PS_OPEN_PREVIEW.as_bytes())
        .map_err(|err| format!("failed to stage PowerShell preview launcher: {err}"))?;
    Ok(OsCommandCandidate::from_args(
        "powershell",
        vec![
            String::from("-NoProfile"),
            String::from("-NonInteractive"),
            String::from("-ExecutionPolicy"),
            String::from("Bypass"),
            String::from("-File"),
            ps1_path.to_string_lossy().into_owned(),
            String::from("-PdfPath"),
            pdf_path.to_string_lossy().into_owned(),
        ],
    ))
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn run_windows_preview_with<F>(
    stage_dir: &mut Option<StageDirGuard>,
    pdf_path: &std::path::Path,
    runner: F,
) -> Result<CandidateOutcome, String>
where
    F: FnOnce(&OsCommandCandidate) -> Result<CandidateOutcome, String>,
{
    let Some(stage_root) = stage_dir.as_ref().map(|g| g.path().to_path_buf()) else {
        return Err(String::from("failed to resolve print staging directory"));
    };
    let candidate = build_windows_preview_candidate(&stage_root, pdf_path)?;
    let ps1_path = stage_root.join("open_preview.ps1");
    let ps1_cleanup = std::mem::DropGuard::new(ps1_path, |path| {
        let _ = std::fs::remove_file(&path);
    });
    let outcome = runner(&candidate)?;
    // Remove `open_preview.ps1` immediately after `powershell` exits and BEFORE disarming
    // `stage_dir`, so only the staged PDF remains for the detached viewer.
    drop(ps1_cleanup);
    if matches!(outcome, CandidateOutcome::Completed(_))
        && let Some(guard) = stage_dir.as_mut()
    {
        guard.disarm();
    }
    Ok(outcome)
}

/// Stage a print spool PDF cleanly under `<safe_title>.pdf` and open host print preview when enabled.
///
/// # Errors
/// Returns an error if `spool` does not contain a valid `%PDF-` payload or if atomic staging fails.
pub fn open_os_print_preview_dialog_titled(spool: &crate::PrintSpoolOutput, title: &str) -> Result<OsAdapterStatus, String> {
    open_os_print_preview_dialog_titled_with_launch(spool, title, false)
}

/// Stage a print spool PDF cleanly under `<safe_title>.pdf` and open host print preview.
///
/// Interactive desktop sessions pass `allow_live_launch = true`; headless and test sessions pass
/// `false` so OS preview apps never spawn unless `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is explicitly set.
///
/// # Errors
/// Returns an error if `spool` does not contain a valid `%PDF-` payload or if atomic staging fails.
pub fn open_os_print_preview_dialog_titled_with_launch(
    spool: &crate::PrintSpoolOutput,
    title: &str,
    allow_live_launch: bool,
) -> Result<OsAdapterStatus, String> {
    open_os_print_dialog_impl(spool, title, allow_live_launch, false)
}

/// Stage a print spool PDF cleanly under `<safe_title>.pdf` and open the Linux XDG Print Portal
/// dialog when available, or open the staged PDF in the OS viewer (`Preview` on macOS, default PDF
/// app on Windows, `xdg-open` fallback on Linux) for printing.
///
/// Interactive desktop sessions pass `allow_live_launch = true`; headless and test sessions pass
/// `false` so OS dialogs/viewers never spawn unless `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is explicitly set.
///
/// # Errors
/// Returns an error if `spool` does not contain a valid `%PDF-` payload or if atomic staging fails.
pub fn open_os_system_print_dialog_titled(spool: &crate::PrintSpoolOutput, title: &str, allow_live_launch: bool) -> Result<OsAdapterStatus, String> {
    open_os_print_dialog_impl(spool, title, allow_live_launch, true)
}

#[cfg(all(unix, not(target_os = "macos")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum XdgPortalPrintOutcome {
    Submitted,
    Cancelled,
    Failed,
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) const MAX_CONCURRENT_XDG_PRINT_PORTALS: usize = 4;

#[cfg(all(unix, not(target_os = "macos")))]
const XDG_PORTAL_RESPONSE_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[cfg(all(unix, not(target_os = "macos")))]
const XDG_PORTAL_SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

#[cfg(all(unix, not(target_os = "macos")))]
const XDG_PORTAL_METHOD_TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) trait XdgPrintPortalAdapter {
    fn sender_segment(&self) -> String;
    fn subscribe_response(&mut self, request_path: &str) -> bool;
    fn call_print(&mut self, pdf_file: &std::fs::File, title: &str, handle_token: &str) -> Option<String>;
    fn await_response(&mut self, actual_handle_path: &str, predicted_path: &str) -> Option<u32>;
    /// Optional cancellation callback invoked on response timeout or process shutdown to unblock
    /// an in-progress [`Self::await_response`] call.
    fn cancel_handle(&self) -> Option<Box<dyn FnOnce() + Send>> {
        None
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
struct ZbusPrintPortalAdapter {
    conn: zbus::blocking::Connection,
    destination: &'static str,
    predicted_signals: Option<zbus::blocking::proxy::SignalIterator<'static>>,
}

#[cfg(all(unix, not(target_os = "macos")))]
impl ZbusPrintPortalAdapter {
    fn connect_session() -> Option<Self> {
        let conn = zbus::blocking::connection::Builder::session().ok()?.method_timeout(XDG_PORTAL_METHOD_TIMEOUT).build().ok()?;
        Some(Self { conn, destination: "org.freedesktop.portal.Desktop", predicted_signals: None })
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
impl XdgPrintPortalAdapter for ZbusPrintPortalAdapter {
    fn sender_segment(&self) -> String {
        self.conn.unique_name().map_or_else(|| String::from("peer"), |name| name.as_str().trim_start_matches(':').replace('.', "_"))
    }

    fn subscribe_response(&mut self, request_path: &str) -> bool {
        let Ok(path) = zbus::zvariant::OwnedObjectPath::try_from(request_path) else {
            return false;
        };
        let Ok(proxy) = zbus::blocking::Proxy::new(&self.conn, self.destination, path, "org.freedesktop.portal.Request") else {
            return false;
        };
        let Ok(signals) = proxy.receive_signal("Response") else {
            return false;
        };
        self.predicted_signals = Some(signals);
        true
    }

    fn call_print(&mut self, pdf_file: &std::fs::File, title: &str, handle_token: &str) -> Option<String> {
        use std::collections::HashMap;
        use zbus::zvariant::{Fd, OwnedObjectPath, Value};

        let mut options: HashMap<&str, Value<'_>> = HashMap::new();
        options.insert("modal", Value::from(false));
        options.insert("handle_token", Value::from(handle_token));
        let fd = Fd::from(pdf_file);
        let reply = self
            .conn
            .call_method(
                Some(self.destination),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Print"),
                "Print",
                &("", title, fd, options),
            )
            .ok()?;
        let actual_handle: OwnedObjectPath = reply.body().deserialize().ok()?;
        Some(actual_handle.as_str().to_owned())
    }

    fn await_response(&mut self, actual_handle_path: &str, predicted_path: &str) -> Option<u32> {
        use std::collections::HashMap;
        use zbus::zvariant::{OwnedObjectPath, OwnedValue};

        let signal = if actual_handle_path == predicted_path {
            self.predicted_signals.as_mut()?.next()?
        } else {
            let path = OwnedObjectPath::try_from(actual_handle_path).ok()?;
            let proxy = zbus::blocking::Proxy::new(&self.conn, self.destination, path, "org.freedesktop.portal.Request").ok()?;
            let mut signals = proxy.receive_signal("Response").ok()?;
            signals.next()?
        };
        let (response_code, _results): (u32, HashMap<String, OwnedValue>) = signal.body().deserialize().ok()?;
        Some(response_code)
    }

    fn cancel_handle(&self) -> Option<Box<dyn FnOnce() + Send>> {
        let conn = self.conn.clone();
        Some(Box::new(move || {
            let _ = conn.close();
        }))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
struct ActivePortalSlot {
    id: u64,
    deadline: Option<Instant>,
    cancelled: Arc<AtomicBool>,
    cancel_fn: Option<Box<dyn FnOnce() + Send>>,
}

#[cfg(all(unix, not(target_os = "macos")))]
type PortalWorkerHandle = std::thread::JoinHandle<Option<OsAdapterStatus>>;

#[cfg(all(unix, not(target_os = "macos")))]
struct PortalLaunchHandle {
    status: OsAdapterStatus,
    slot_id: u64,
    handle: PortalWorkerHandle,
}

#[cfg(all(unix, not(target_os = "macos")))]
struct XdgPortalWatchersState {
    max_concurrent: usize,
    response_timeout: Duration,
    shutting_down: bool,
    next_id: u64,
    active: Vec<ActivePortalSlot>,
    empty_waiters: Vec<mpsc::SyncSender<()>>,
    timer_tx: Option<mpsc::SyncSender<()>>,
    timer_done_rx: Option<mpsc::Receiver<()>>,
    timer_handle: Option<std::thread::JoinHandle<()>>,
    timer_gen: u64,
    worker_handles: Vec<(u64, PortalWorkerHandle)>,
}

#[cfg(all(unix, not(target_os = "macos")))]
fn take_finished_worker_handles(state: &mut XdgPortalWatchersState, include_exited_slots: bool) -> Vec<PortalWorkerHandle> {
    let current_tid = std::thread::current().id();
    let mut reapable = Vec::new();
    let mut kept = Vec::with_capacity(state.worker_handles.len());
    for (id, handle) in state.worker_handles.drain(..) {
        let slot_inactive = include_exited_slots && !state.active.iter().any(|s| s.id == id);
        if handle.thread().id() != current_tid && (handle.is_finished() || slot_inactive) {
            reapable.push(handle);
        } else {
            kept.push((id, handle));
        }
    }
    state.worker_handles = kept;
    reapable
}

#[cfg(all(unix, not(target_os = "macos")))]
fn join_worker_handles(handles: Vec<PortalWorkerHandle>) {
    let current_tid = std::thread::current().id();
    for handle in handles {
        if handle.thread().id() != current_tid {
            let _ = handle.join();
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn join_timer_handle(handle: Option<std::thread::JoinHandle<()>>) {
    if let Some(h) = handle
        && h.thread().id() != std::thread::current().id()
    {
        let _ = h.join();
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
#[derive(Clone)]
pub(super) struct XdgPortalWatchers {
    state: Arc<Mutex<XdgPortalWatchersState>>,
}

#[cfg(all(unix, not(target_os = "macos")))]
struct PortalSlotGuard {
    watchers: XdgPortalWatchers,
    id: u64,
}

#[cfg(all(unix, not(target_os = "macos")))]
impl Drop for PortalSlotGuard {
    fn drop(&mut self) {
        self.watchers.release_slot(self.id);
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
enum ReserveSlotOutcome {
    Reserved(PortalSlotGuard, Arc<AtomicBool>),
    AtCapacity,
    ShuttingDown,
}

#[cfg(all(unix, not(target_os = "macos")))]
enum ArmSlotOutcome {
    Armed,
    ShuttingDown,
    MissingSlot,
}

#[cfg(all(unix, not(target_os = "macos")))]
impl XdgPortalWatchers {
    pub(super) fn new(max_concurrent: usize, response_timeout: Duration) -> Self {
        Self {
            state: Arc::new(Mutex::named(
                "ui.xdg_print_portal_watchers",
                XdgPortalWatchersState {
                    max_concurrent: max_concurrent.max(1),
                    response_timeout,
                    shutting_down: false,
                    next_id: 0,
                    active: Vec::new(),
                    empty_waiters: Vec::new(),
                    timer_tx: None,
                    timer_done_rx: None,
                    timer_handle: None,
                    timer_gen: 0,
                    worker_handles: Vec::new(),
                },
            )),
        }
    }

    fn reserve_slot(&self) -> ReserveSlotOutcome {
        let (outcome, reaped_workers, reaped_timer) = {
            let Ok(mut guard) = self.state.lock() else {
                return ReserveSlotOutcome::AtCapacity;
            };
            let reaped_workers = take_finished_worker_handles(&mut guard, false);
            let reaped_timer = if guard.timer_tx.is_none() && guard.timer_handle.as_ref().is_some_and(std::thread::JoinHandle::is_finished) {
                let _ = guard.timer_done_rx.take();
                guard.timer_handle.take()
            } else {
                None
            };
            let outcome = if guard.shutting_down {
                ReserveSlotOutcome::ShuttingDown
            } else if guard.active.len() >= guard.max_concurrent {
                ReserveSlotOutcome::AtCapacity
            } else {
                guard.next_id = guard.next_id.saturating_add(1);
                let id = guard.next_id;
                let cancelled = Arc::new(AtomicBool::new(false));
                guard.active.push(ActivePortalSlot { id, deadline: None, cancelled: Arc::clone(&cancelled), cancel_fn: None });
                ReserveSlotOutcome::Reserved(PortalSlotGuard { watchers: self.clone(), id }, cancelled)
            };
            (outcome, reaped_workers, reaped_timer)
        };
        join_worker_handles(reaped_workers);
        join_timer_handle(reaped_timer);
        outcome
    }

    fn arm_slot(&self, id: u64, cancel_fn: Option<Box<dyn FnOnce() + Send>>) -> ArmSlotOutcome {
        let mut reject_cancel: Option<Box<dyn FnOnce() + Send>> = None;
        let mut wake_timer: Option<mpsc::SyncSender<()>> = None;
        let mut spawn_timer: Option<(u64, mpsc::Receiver<()>, mpsc::SyncSender<()>)> = None;
        let mut stale_timer_handle: Option<std::thread::JoinHandle<()>> = None;

        let outcome = if let Ok(mut guard) = self.state.lock() {
            if guard.shutting_down {
                if let Some(slot) = guard.active.iter_mut().find(|s| s.id == id) {
                    slot.cancelled.store(true, Ordering::Release);
                }
                reject_cancel = cancel_fn;
                ArmSlotOutcome::ShuttingDown
            } else {
                let response_timeout = guard.response_timeout;
                if let Some(slot) = guard.active.iter_mut().find(|s| s.id == id) {
                    let deadline = Instant::now() + response_timeout;
                    slot.deadline = Some(deadline);
                    slot.cancel_fn = cancel_fn;
                    if let Some(tx) = guard.timer_tx.as_ref() {
                        wake_timer = Some(tx.clone());
                    } else {
                        stale_timer_handle = guard.timer_handle.take();
                        let (tx, rx) = mpsc::sync_channel::<()>(1);
                        let (done_tx, done_rx) = mpsc::sync_channel::<()>(1);
                        guard.timer_gen = guard.timer_gen.saturating_add(1);
                        let spawned_gen = guard.timer_gen;
                        guard.timer_tx = Some(tx);
                        guard.timer_done_rx = Some(done_rx);
                        spawn_timer = Some((spawned_gen, rx, done_tx));
                    }
                    ArmSlotOutcome::Armed
                } else {
                    reject_cancel = cancel_fn;
                    ArmSlotOutcome::MissingSlot
                }
            }
        } else {
            reject_cancel = cancel_fn;
            ArmSlotOutcome::MissingSlot
        };

        join_timer_handle(stale_timer_handle);
        if let Some(cancel) = reject_cancel {
            cancel();
        }
        if let Some(tx) = wake_timer {
            let _ = tx.try_send(());
        }
        if let Some((spawned_gen, rx, done_tx)) = spawn_timer {
            let state_ref = Arc::clone(&self.state);
            match std::thread::Builder::new().name(String::from("cb-xdg-portal-timer")).spawn(move || {
                let _done_guard = std::mem::DropGuard::new(done_tx, |signal| {
                    let _ = signal.try_send(());
                });
                xdg_portal_timer_loop(&state_ref, &rx);
            }) {
                Ok(handle) => {
                    let join_now = if let Ok(mut guard) = self.state.lock() {
                        if guard.shutting_down || guard.timer_gen != spawned_gen {
                            Some(handle)
                        } else {
                            guard.timer_handle = Some(handle);
                            None
                        }
                    } else {
                        Some(handle)
                    };
                    join_timer_handle(join_now);
                }
                Err(_) => {
                    if let Ok(mut guard) = self.state.lock()
                        && guard.timer_gen == spawned_gen
                    {
                        guard.timer_tx = None;
                        guard.timer_done_rx = None;
                    }
                }
            }
        }
        outcome
    }

    fn retain_worker_handle(&self, id: u64, handle: PortalWorkerHandle) {
        let mut to_join = Vec::new();
        if let Ok(mut guard) = self.state.lock() {
            to_join = take_finished_worker_handles(&mut guard, false);
            let slot_still_active = guard.active.iter().any(|s| s.id == id);
            if handle.is_finished() || (guard.shutting_down && !slot_still_active) {
                to_join.push(handle);
            } else {
                guard.worker_handles.push((id, handle));
            }
        } else {
            to_join.push(handle);
        }
        join_worker_handles(to_join);
    }

    fn disarm_slot(&self, id: u64) -> bool {
        if let Ok(mut guard) = self.state.lock()
            && let Some(slot) = guard.active.iter_mut().find(|s| s.id == id)
        {
            slot.deadline = None;
            let _ = slot.cancel_fn.take();
            return slot.cancelled.load(Ordering::Acquire);
        }
        false
    }

    fn release_slot(&self, id: u64) {
        let (waiters, timer_tx, reaped_workers, reaped_timer) = if let Ok(mut guard) = self.state.lock() {
            if let Some(pos) = guard.active.iter().position(|s| s.id == id) {
                let _ = guard.active.try_remove(pos);
            }
            let waiters = if guard.active.is_empty() { std::mem::take(&mut guard.empty_waiters) } else { Vec::new() };
            let timer_tx = guard.timer_tx.clone();
            let reaped_workers = take_finished_worker_handles(&mut guard, false);
            let reaped_timer = if guard.timer_tx.is_none() && guard.timer_handle.as_ref().is_some_and(std::thread::JoinHandle::is_finished) {
                let _ = guard.timer_done_rx.take();
                guard.timer_handle.take()
            } else {
                None
            };
            (waiters, timer_tx, reaped_workers, reaped_timer)
        } else {
            (Vec::new(), None, Vec::new(), None)
        };
        if let Some(tx) = timer_tx {
            let _ = tx.try_send(());
        }
        for waiter in waiters {
            let _ = waiter.try_send(());
        }
        join_worker_handles(reaped_workers);
        join_timer_handle(reaped_timer);
    }

    pub(super) fn shutdown(&self, max_wait: Duration) -> bool {
        let start = Instant::now();
        let (cancels, done_rx, timer_done_rx) = {
            let Ok(mut guard) = self.state.lock() else {
                return false;
            };
            guard.shutting_down = true;
            let mut cancels = Vec::new();
            for slot in &mut guard.active {
                slot.cancelled.store(true, Ordering::Release);
                slot.deadline = None;
                if let Some(cancel) = slot.cancel_fn.take() {
                    cancels.push(cancel);
                }
            }
            let _ = guard.timer_tx.take();
            let timer_done_rx = guard.timer_done_rx.take();
            let done_rx = if guard.active.is_empty() {
                None
            } else {
                let (tx, rx) = mpsc::sync_channel::<()>(1);
                guard.empty_waiters.push(tx);
                Some(rx)
            };
            (cancels, done_rx, timer_done_rx)
        };

        for cancel in cancels {
            cancel();
        }
        if let Some(rx) = done_rx {
            let _ = rx.recv_timeout(max_wait);
        }
        let timer_finished = match timer_done_rx {
            Some(rx) => {
                let remaining = max_wait.saturating_sub(start.elapsed());
                matches!(rx.recv_timeout(remaining), Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected))
            }
            None => true,
        };

        let (joinable_workers, timer_handle, all_drained) = if let Ok(mut guard) = self.state.lock() {
            let joinable_workers = take_finished_worker_handles(&mut guard, true);
            let timer_handle = if timer_finished || guard.timer_handle.as_ref().is_some_and(std::thread::JoinHandle::is_finished) {
                guard.timer_handle.take()
            } else {
                None
            };
            (joinable_workers, timer_handle, guard.active.is_empty())
        } else {
            (Vec::new(), None, false)
        };
        join_worker_handles(joinable_workers);
        join_timer_handle(timer_handle);
        all_drained
    }

    #[cfg(test)]
    pub(super) fn active_count(&self) -> usize {
        self.state.lock().map_or(0, |guard| guard.active.len())
    }

    #[cfg(test)]
    pub(super) fn retained_worker_count(&self) -> usize {
        self.state.lock().map_or(0, |guard| guard.worker_handles.len())
    }

    #[cfg(test)]
    pub(super) fn has_timer_handle(&self) -> bool {
        self.state.lock().is_ok_and(|guard| guard.timer_handle.is_some())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn xdg_portal_timer_loop(state: &Mutex<XdgPortalWatchersState>, rx: &mpsc::Receiver<()>) {
    loop {
        let (expired_cancels, next_wait) = {
            let Ok(mut guard) = state.lock() else {
                return;
            };
            if guard.shutting_down {
                guard.timer_tx = None;
                return;
            }
            let now = Instant::now();
            let mut expired_cancels = Vec::new();
            let mut earliest: Option<Instant> = None;
            for slot in &mut guard.active {
                let Some(deadline) = slot.deadline else {
                    continue;
                };
                if now >= deadline {
                    slot.cancelled.store(true, Ordering::Release);
                    slot.deadline = None;
                    if let Some(cancel) = slot.cancel_fn.take() {
                        expired_cancels.push(cancel);
                    }
                } else {
                    earliest = Some(match earliest {
                        Some(prev) => prev.min(deadline),
                        None => deadline,
                    });
                }
            }
            let next_wait = earliest.map(|t| t.saturating_duration_since(now));
            if next_wait.is_none() && expired_cancels.is_empty() {
                guard.timer_tx = None;
                return;
            }
            (expired_cancels, next_wait)
        };

        for cancel in expired_cancels {
            cancel();
        }
        match next_wait {
            Some(wait) => {
                if matches!(rx.recv_timeout(wait), Err(mpsc::RecvTimeoutError::Disconnected)) {
                    return;
                }
            }
            None => continue,
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
static XDG_PORTAL_WATCHERS: OnceLock<XdgPortalWatchers> = OnceLock::new();

#[cfg(all(unix, not(target_os = "macos")))]
fn global_xdg_portal_watchers() -> &'static XdgPortalWatchers {
    XDG_PORTAL_WATCHERS.get_or_init(|| XdgPortalWatchers::new(MAX_CONCURRENT_XDG_PRINT_PORTALS, XDG_PORTAL_RESPONSE_TIMEOUT))
}

/// Signal all active Linux XDG Print Portal watchers to cancel and wait briefly for them to clean
/// up their staged PDF directories. Does not initialize global state if no portal was opened.
#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn shutdown_xdg_print_portal_watchers() {
    if let Some(watchers) = XDG_PORTAL_WATCHERS.get() {
        let _ = watchers.shutdown(XDG_PORTAL_SHUTDOWN_WAIT);
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn xdg_portal_status_from_response_code(response_code: u32, title: &str) -> Option<OsAdapterStatus> {
    let outcome = match response_code {
        0 => XdgPortalPrintOutcome::Submitted,
        1 => XdgPortalPrintOutcome::Cancelled,
        _ => XdgPortalPrintOutcome::Failed,
    };
    match outcome {
        XdgPortalPrintOutcome::Submitted => {
            Some(OsAdapterStatus::submitted("org.freedesktop.portal.Print", format!("printed `{title}` via system print dialog")))
        }
        XdgPortalPrintOutcome::Cancelled => {
            Some(OsAdapterStatus::cancelled("org.freedesktop.portal.Print", format!("system print dialog cancelled for `{title}`")))
        }
        XdgPortalPrintOutcome::Failed => None,
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn initiate_xdg_print_portal_request<A: XdgPrintPortalAdapter>(adapter: &mut A, pdf_path: &std::path::Path, title: &str) -> Option<(String, String)> {
    let file = curvebook_platform::open_regular_file_readonly(pdf_path).ok()?;
    let seq = STAGE_DIR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let handle_token = format!("curvebook_print_{}_{:016x}", std::process::id(), stage_dir_nonce(seq));
    let sender_seg = adapter.sender_segment();
    let predicted_path = format!("/org/freedesktop/portal/desktop/request/{sender_seg}/{handle_token}");

    // Subscribe to `org.freedesktop.portal.Request.Response` BEFORE invoking `Print` so fast
    // portal responses cannot race ahead of the match rule, and keep the connection alive until completion.
    if !adapter.subscribe_response(&predicted_path) {
        return None;
    }
    let actual_handle = adapter.call_print(&file, title, &handle_token)?;
    Some((actual_handle, predicted_path))
}

#[cfg(all(unix, not(target_os = "macos"), test))]
pub(super) fn try_open_xdg_print_portal_with<A: XdgPrintPortalAdapter>(
    adapter: &mut A,
    pdf_path: &std::path::Path,
    title: &str,
) -> Option<OsAdapterStatus> {
    let (actual_handle, predicted_path) = initiate_xdg_print_portal_request(adapter, pdf_path, title)?;
    let response_code = adapter.await_response(&actual_handle, &predicted_path)?;
    xdg_portal_status_from_response_code(response_code, title)
}

#[cfg(all(unix, not(target_os = "macos"), test))]
pub(super) type XdgPortalAsyncLaunch = (OsAdapterStatus, std::thread::JoinHandle<Option<OsAdapterStatus>>);

#[cfg(all(unix, not(target_os = "macos")))]
fn launch_xdg_open_print_preview(stage_dir: &mut Option<StageDirGuard>, pdf_path: &std::path::Path, title: &str) -> Result<OsAdapterStatus, String> {
    let candidate = OsCommandCandidate::from_args("xdg-open", vec![pdf_path.to_string_lossy().into_owned()]);
    // Use `discard_output()` so detached viewers launched by `xdg-open` do not inherit captured
    // pipes (preventing idle-timeout kills and post-close SIGPIPE).
    match run_candidate_with_stdio(&candidate, None, ProcessBounds::default(), false)? {
        CandidateOutcome::Completed(_output) => {
            if let Some(guard) = stage_dir.as_mut() {
                guard.disarm();
            }
            Ok(OsAdapterStatus::submitted(candidate.program, format!("opened print preview `{title}.pdf`")))
        }
        CandidateOutcome::NotFound => {
            Ok(OsAdapterStatus::unavailable(candidate.program, format!("OS print preview launcher not found after staging `{title}.pdf`")))
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
struct PortalWorkerStart<A, F> {
    adapter: A,
    actual_handle: String,
    predicted_path: String,
    stage_guard: Option<StageDirGuard>,
    worker_pdf_path: std::path::PathBuf,
    worker_title: String,
    fallback: F,
}

#[cfg(all(unix, not(target_os = "macos")))]
fn launch_xdg_print_portal_async_core<A, F>(
    watchers: &XdgPortalWatchers,
    mut adapter: A,
    stage_dir: &mut Option<StageDirGuard>,
    pdf_path: &std::path::Path,
    title: &str,
    fallback: F,
) -> Result<Option<PortalLaunchHandle>, String>
where
    A: XdgPrintPortalAdapter + Send + 'static,
    F: FnOnce(&mut Option<StageDirGuard>, &std::path::Path, &str) -> Option<OsAdapterStatus> + Send + 'static,
{
    let (slot_guard, cancelled) = match watchers.reserve_slot() {
        ReserveSlotOutcome::Reserved(guard, flag) => (guard, flag),
        ReserveSlotOutcome::AtCapacity => return Ok(None),
        ReserveSlotOutcome::ShuttingDown => {
            return Err(String::from("XDG print portal launch aborted: application is shutting down"));
        }
    };
    let slot_id = slot_guard.id;
    let watchers_for_worker = watchers.clone();
    let (start_tx, start_rx) = mpsc::sync_channel::<PortalWorkerStart<A, F>>(1);

    // Spawn the watcher thread BEFORE calling D-Bus `Print` so spawn failures or capacity caps
    // never open an orphaned system print dialog.
    let handle = std::thread::Builder::new()
        .name(String::from("cb-xdg-print-portal"))
        .spawn(move || {
            let _slot_guard = slot_guard;
            let Ok(mut payload) = start_rx.recv() else {
                return None;
            };
            // Keep the staged PDF directory alive until the portal finishes (or fallback disarms it).
            let response_code = payload.adapter.await_response(&payload.actual_handle, &payload.predicted_path);
            let was_cancelled = watchers_for_worker.disarm_slot(slot_id) || cancelled.load(Ordering::Acquire);
            if let Some(status) = response_code.and_then(|code| xdg_portal_status_from_response_code(code, &payload.worker_title)) {
                return Some(status);
            }
            if was_cancelled {
                // Process shutdown or bounded response timeout: drop `stage_guard` cleanly without
                // launching a surprise fallback viewer window.
                return None;
            }
            (payload.fallback)(&mut payload.stage_guard, &payload.worker_pdf_path, &payload.worker_title)
        })
        .map_err(|err| format!("failed to spawn XDG print portal worker thread: {err}"))?;

    let Some((actual_handle, predicted_path)) = initiate_xdg_print_portal_request(&mut adapter, pdf_path, title) else {
        drop(start_tx);
        let _ = handle.join();
        return Ok(None);
    };

    let cancel_fn = adapter.cancel_handle();
    match watchers.arm_slot(slot_id, cancel_fn) {
        ArmSlotOutcome::Armed => {}
        ArmSlotOutcome::ShuttingDown => {
            drop(start_tx);
            let _ = handle.join();
            return Err(String::from("XDG print portal launch cancelled: application is shutting down"));
        }
        ArmSlotOutcome::MissingSlot => {
            drop(start_tx);
            let _ = handle.join();
            return Ok(None);
        }
    }

    let payload = PortalWorkerStart {
        adapter,
        actual_handle,
        predicted_path,
        stage_guard: stage_dir.take(),
        worker_pdf_path: pdf_path.to_path_buf(),
        worker_title: title.to_owned(),
        fallback,
    };
    if start_tx.send(payload).is_err() {
        let _ = handle.join();
        return Err(String::from("XDG print portal worker thread exited before receiving request"));
    }

    let status = OsAdapterStatus::submitted("org.freedesktop.portal.Print", format!("opened system print dialog for `{title}`"));
    Ok(Some(PortalLaunchHandle { status, slot_id, handle }))
}

#[cfg(all(unix, not(target_os = "macos"), test))]
pub(super) fn launch_xdg_print_portal_async_in<A, F>(
    watchers: &XdgPortalWatchers,
    adapter: A,
    stage_dir: &mut Option<StageDirGuard>,
    pdf_path: &std::path::Path,
    title: &str,
    fallback: F,
) -> Result<Option<XdgPortalAsyncLaunch>, String>
where
    A: XdgPrintPortalAdapter + Send + 'static,
    F: FnOnce(&mut Option<StageDirGuard>, &std::path::Path, &str) -> Option<OsAdapterStatus> + Send + 'static,
{
    Ok(launch_xdg_print_portal_async_core(watchers, adapter, stage_dir, pdf_path, title, fallback)?.map(|launch| (launch.status, launch.handle)))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn launch_xdg_print_portal_async_tracked_in<A, F>(
    watchers: &XdgPortalWatchers,
    adapter: A,
    stage_dir: &mut Option<StageDirGuard>,
    pdf_path: &std::path::Path,
    title: &str,
    fallback: F,
) -> Result<Option<OsAdapterStatus>, String>
where
    A: XdgPrintPortalAdapter + Send + 'static,
    F: FnOnce(&mut Option<StageDirGuard>, &std::path::Path, &str) -> Option<OsAdapterStatus> + Send + 'static,
{
    let Some(launch) = launch_xdg_print_portal_async_core(watchers, adapter, stage_dir, pdf_path, title, fallback)? else {
        return Ok(None);
    };
    watchers.retain_worker_handle(launch.slot_id, launch.handle);
    Ok(Some(launch.status))
}

#[cfg(all(unix, not(target_os = "macos"), test))]
pub(super) fn launch_xdg_print_portal_async_with_fallback<A, F>(
    adapter: A,
    stage_dir: &mut Option<StageDirGuard>,
    pdf_path: &std::path::Path,
    title: &str,
    fallback: F,
) -> Result<Option<XdgPortalAsyncLaunch>, String>
where
    A: XdgPrintPortalAdapter + Send + 'static,
    F: FnOnce(&mut Option<StageDirGuard>, &std::path::Path, &str) -> Option<OsAdapterStatus> + Send + 'static,
{
    launch_xdg_print_portal_async_in(global_xdg_portal_watchers(), adapter, stage_dir, pdf_path, title, fallback)
}

/// Submit the XDG Print Portal request and offload the blocking `Request.Response` wait onto a
/// background worker thread so the main UI loop never freezes while the system print dialog is
/// open.
#[cfg(all(unix, not(target_os = "macos"), test))]
pub(super) fn launch_xdg_print_portal_async_with<A: XdgPrintPortalAdapter + Send + 'static>(
    adapter: A,
    stage_dir: &mut Option<StageDirGuard>,
    pdf_path: &std::path::Path,
    title: &str,
) -> Result<Option<XdgPortalAsyncLaunch>, String> {
    launch_xdg_print_portal_async_with_fallback(adapter, stage_dir, pdf_path, title, |guard, path, title| {
        launch_xdg_open_print_preview(guard, path, title).ok()
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn try_launch_xdg_print_portal_async(
    stage_dir: &mut Option<StageDirGuard>,
    pdf_path: &std::path::Path,
    title: &str,
) -> Result<Option<OsAdapterStatus>, String> {
    let Some(adapter) = ZbusPrintPortalAdapter::connect_session() else {
        return Ok(None);
    };
    launch_xdg_print_portal_async_tracked_in(global_xdg_portal_watchers(), adapter, stage_dir, pdf_path, title, |guard, path, title| {
        launch_xdg_open_print_preview(guard, path, title).ok()
    })
}

fn open_os_print_dialog_impl(
    spool: &crate::PrintSpoolOutput,
    title: &str,
    allow_live_launch: bool,
    prefer_native_portal: bool,
) -> Result<OsAdapterStatus, String> {
    if !spool.pdf_bytes.starts_with(b"%PDF-") {
        return Err(String::from("print preview payload must start with `%PDF-` signature"));
    }
    let safe_title = sanitize_print_title(title);
    let mut stage_dir = Some(StageDirGuard::create(if prefer_native_portal { "print-dialog" } else { "print-preview" })?);
    let Some(stage_root) = stage_dir.as_ref().map(|g| g.path().to_path_buf()) else {
        return Err(String::from("failed to resolve print staging directory"));
    };
    let pdf_path = stage_root.join(format!("{safe_title}.pdf"));
    curvebook_platform::write_atomic(&pdf_path, &spool.pdf_bytes)
        .map_err(|err| format!("failed to stage print preview PDF '{}': {err}", pdf_path.display()))?;

    if !allow_live_launch && std::env::var_os("CURVEBOOK_ALLOW_OS_GUI_DIALOG").is_none() {
        let backend = if prefer_native_portal { "os-print-dialog" } else { "os-print-preview" };
        return Ok(OsAdapterStatus::unavailable(
            backend,
            format!(
                "staged {} PDF bytes as `{safe_title}.pdf` (GUI launch disabled unless CURVEBOOK_ALLOW_OS_GUI_DIALOG is set)",
                spool.pdf_bytes.len()
            ),
        ));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    if prefer_native_portal && let Some(status) = try_launch_xdg_print_portal_async(&mut stage_dir, &pdf_path, &safe_title)? {
        return Ok(status);
    }

    // On macOS and Windows (and Linux when the XDG Print Portal is unavailable), open the staged
    // PDF in the OS viewer (Preview on macOS, default PDF app on Windows, `xdg-open` on Linux)
    // so the user can print from there.
    #[cfg(target_os = "windows")]
    {
        match run_windows_preview_with(&mut stage_dir, &pdf_path, |candidate| {
            run_candidate_with_stdio(candidate, None, ProcessBounds::default(), false)
        })? {
            CandidateOutcome::Completed(_output) => {
                Ok(OsAdapterStatus::submitted("powershell", format!("opened print preview `{safe_title}.pdf` ({} bytes)", spool.pdf_bytes.len())))
            }
            CandidateOutcome::NotFound => {
                Ok(OsAdapterStatus::unavailable("powershell", format!("OS print preview launcher not found after staging `{safe_title}.pdf`")))
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        #[cfg(target_os = "macos")]
        let candidate = {
            let path_str = pdf_path.to_string_lossy().into_owned();
            OsCommandCandidate::from_args("/usr/bin/open", vec![String::from("-a"), String::from("Preview"), path_str])
        };
        #[cfg(all(unix, not(target_os = "macos")))]
        let candidate = {
            let path_str = pdf_path.to_string_lossy().into_owned();
            OsCommandCandidate::from_args("xdg-open", vec![path_str])
        };

        // Use `discard_output()` so detached viewers launched by `xdg-open` / `open`
        // do not inherit captured pipes (preventing idle-timeout kills and post-close SIGPIPE).
        match run_candidate_with_stdio(&candidate, None, ProcessBounds::default(), false)? {
            CandidateOutcome::Completed(_output) => {
                if let Some(guard) = stage_dir.as_mut() {
                    guard.disarm();
                }
                Ok(OsAdapterStatus::submitted(
                    candidate.program,
                    format!("opened print preview `{safe_title}.pdf` ({} bytes)", spool.pdf_bytes.len()),
                ))
            }
            CandidateOutcome::NotFound => {
                Ok(OsAdapterStatus::unavailable(candidate.program, format!("OS print preview launcher not found after staging `{safe_title}.pdf`")))
            }
        }
    }
}

/// Submit a physical-scale [`crate::PrintSpoolOutput`] PDF payload to the host OS print spooler
/// (`lp` / `lpr`).
///
/// Missing print-spool binaries return
/// `Ok(OsAdapterStatus { available: false, availability: OsAdapterAvailability::Unavailable, .. })`
/// without panicking.
///
/// # Errors
/// Returns a structured error string if `spool.pdf_bytes` is not a valid PDF payload, `printer` is
/// invalid, or an available print-spool binary rejects the job.
pub fn submit_os_print_job(spool: &crate::PrintSpoolOutput, printer: Option<&str>) -> Result<OsAdapterStatus, String> {
    submit_os_print_job_with_copies(spool, printer, 1)
}

/// Submit a physical-scale [`crate::PrintSpoolOutput`] PDF payload to the host OS print spooler
/// (`lp` / `lpr`) with an explicit copy count (`1..=999`).
///
/// # Errors
/// Returns a structured error string if `spool.pdf_bytes` is not a valid PDF payload, `printer` is
/// invalid, or an available print-spool binary rejects the job.
pub fn submit_os_print_job_with_copies(spool: &crate::PrintSpoolOutput, printer: Option<&str>, copies: u16) -> Result<OsAdapterStatus, String> {
    submit_os_print_pdf_bytes_with_copies(&spool.pdf_bytes, printer, copies)
}

/// Submit raw `%PDF-` bytes to the host OS print spooler (`lp` / `lpr`).
///
/// # Errors
/// Returns a structured error string if `pdf_bytes` is not a valid PDF payload, `printer` is
/// invalid, or an available print-spool binary fails.
pub fn submit_os_print_pdf_bytes(pdf_bytes: &[u8], printer: Option<&str>) -> Result<OsAdapterStatus, String> {
    submit_os_print_pdf_bytes_with_copies(pdf_bytes, printer, 1)
}

/// Submit raw `%PDF-` bytes to the host OS print spooler (`lp` / `lpr`) with an explicit copy count
/// (`1..=999`, forwarded via `-n <copies>` for `lp` and `-# <copies>` for `lpr` when `copies > 1`).
///
/// # Errors
/// Returns a structured error string if `pdf_bytes` is not a valid PDF payload, `printer` is
/// invalid, or an available print-spool binary fails.
pub fn submit_os_print_pdf_bytes_with_copies(pdf_bytes: &[u8], printer: Option<&str>, copies: u16) -> Result<OsAdapterStatus, String> {
    let clean_printer = validate_printer_name(printer)?;
    let candidates = os_print_candidates(clean_printer, copies.clamp_or_lo(1, 999));
    submit_os_print_bytes_with(&candidates, pdf_bytes)
}

fn validate_printer_name(printer: Option<&str>) -> Result<Option<&str>, String> {
    let Some(raw) = printer else {
        return Ok(None);
    };
    validate_printer_name_value(raw).map(Some)
}

pub(super) fn submit_os_print_bytes_with(candidates: &[OsCommandCandidate], pdf_bytes: &[u8]) -> Result<OsAdapterStatus, String> {
    if !pdf_bytes.starts_with(b"%PDF-") {
        return Err(String::from("print spool payload must start with `%PDF-` signature"));
    }
    run_first_available_candidate(candidates, Some(pdf_bytes), true, "no OS print spooler binary (`lp`/`lpr`) found on PATH", |candidate, output| {
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let job_id = (!stdout.is_empty()).then_some(stdout.clone());
        let detail = if stdout.is_empty() { format!("submitted {} PDF bytes to print spool", pdf_bytes.len()) } else { stdout };
        Ok(OsAdapterStatus::submitted(candidate.program.clone(), detail).with_job_id(job_id))
    })
}

pub(super) fn os_print_candidates(printer: Option<&str>, copies: u16) -> Vec<OsCommandCandidate> {
    let clamped_copies = copies.clamp_or_lo(1, 999);
    let copies_str = clamped_copies.to_string();

    let mut lp_args: Vec<String> = Vec::new();
    if let Some(p) = printer {
        lp_args.push(String::from("-d"));
        lp_args.push(p.to_owned());
    }
    if clamped_copies > 1 {
        lp_args.push(String::from("-n"));
        lp_args.push(copies_str.clone());
    }
    let lp = OsCommandCandidate::from_args("lp", lp_args);

    let mut lpr_args: Vec<String> = Vec::new();
    if let Some(p) = printer {
        lpr_args.push(String::from("-P"));
        lpr_args.push(p.to_owned());
    }
    if clamped_copies > 1 {
        lpr_args.push(String::from("-#"));
        lpr_args.push(copies_str);
    }
    let lpr = OsCommandCandidate::from_args("lpr", lpr_args);

    #[cfg(target_os = "windows")]
    {
        vec![lpr, lp]
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![lp, lpr]
    }
}

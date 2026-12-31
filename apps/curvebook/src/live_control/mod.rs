#![forbid(unsafe_code)]

//! Non-blocking stream control bridge for live `eframe`/`egui` desktop windows (`R7.3`).

mod transport;
mod ui_dispatch;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, SyncView, mpsc};
use std::time::{Duration, Instant};

use curvebook_platform::sync::Mutex;

pub use curvebook_ui_egui::control_io::{
    CONTROL_LINE_READ_DEADLINE, ControlLineReadStatus as LiveReadStatus, MAX_PRE_AUTH_CONTROL_LINE_BYTES, read_bounded_control_line_with_deadlines,
    read_bounded_control_line_with_shutdown,
};
use curvebook_ui_egui::control_io::{CONTROL_REQUEST_QUEUE_CAPACITY, MAX_AUTHENTICATED_CONTROL_CLIENTS, recv_control_reply_bounded};
#[cfg(test)]
use curvebook_ui_egui::egui_shell::control_bridge;
use curvebook_ui_egui::{ControlAuth, ControlPostRequestContext, ControlResponse, UiApp};
use eframe::egui;
use serde_json::Value;

use crate::desktop_host::LiveControlFrameOutput;

pub(crate) use transport::is_fatal_unix_accept_errno;
#[cfg(test)]
use transport::{promote_current_live_control_slot, serve_live_control_io_with_slot};
pub use transport::{
    serve_live_control_io, spawn_live_control_accept_loop, spawn_live_control_accept_loop_with_reject,
    spawn_live_control_accept_loop_with_reject_and_on_exit, write_busy_control_error, write_oversized_control_error,
    write_oversized_control_error_with_limit,
};
#[cfg(test)]
pub(crate) use ui_dispatch::finalize_live_screenshot_payload_with_limit;
pub(crate) use ui_dispatch::{DeferredLiveRequest, PendingLiveUiAction};

pub(crate) struct LiveScreenshotPayloadInput<'a> {
    pub(crate) request_id: &'a Value,
    pub(crate) region_raw: &'a str,
    pub(crate) width_px: u32,
    pub(crate) height_px: u32,
    pub(crate) dpi: u16,
    pub(crate) png: &'a [u8],
    pub(crate) validated_path: Option<&'a str>,
    pub(crate) max_line_bytes: usize,
}

/// Hard bound on concurrent authenticated live-window control client connections (`RV-10`).
pub const MAX_CONCURRENT_CONTROL_CLIENTS: usize = MAX_AUTHENTICATED_CONTROL_CLIENTS;

/// Graceful wait for active client threads to flush in-flight replies (such as `app.quit`) before
/// forcibly shutting down any remaining stalled client sockets.
const CLIENT_GRACEFUL_DRAIN_TIMEOUT: Duration = Duration::from_millis(200);
/// Additional bounded wait after shutting down stalled client sockets.
const CLIENT_FORCE_DRAIN_TIMEOUT: Duration = Duration::from_millis(300);
/// Maximum wall-clock wait for an authenticated live-control request to enter the UI queue
/// while the queue is saturated (separate from waiting for long-running replies).
pub(super) const AUTHENTICATED_SEND_DEADLINE: Duration = Duration::from_secs(2);

pub(super) type ClientShutdownHookMap = Arc<Mutex<BTreeMap<u64, Box<dyn FnOnce() + Send>>>>;

/// RAII guard that stops and joins the live-window control accept thread (and drains active client
/// response flushes up to a bounded timeout) on drop.
pub struct LiveControlServerGuard {
    shutdown: Arc<AtomicBool>,
    accept_thread: Option<std::thread::JoinHandle<()>>,
    active_clients: Arc<AtomicUsize>,
    drain_rx: SyncView<mpsc::Receiver<()>>,
    active_shutdown_hooks: ClientShutdownHookMap,
}

impl LiveControlServerGuard {
    /// Wrap an already-spawned accept thread handle and its shared shutdown flag.
    #[must_use]
    pub fn new(shutdown: Arc<AtomicBool>, accept_thread: std::thread::JoinHandle<()>) -> Self {
        let (_tx, rx) = mpsc::channel();
        Self {
            shutdown,
            accept_thread: Some(accept_thread),
            active_clients: Arc::new(AtomicUsize::new(0)),
            drain_rx: SyncView::new(rx),
            active_shutdown_hooks: Arc::new(Mutex::named("live_control.active_shutdown_hooks", BTreeMap::new())),
        }
    }

    pub(super) fn with_client_tracking(
        mut self,
        active_clients: Arc<AtomicUsize>,
        drain_rx: mpsc::Receiver<()>,
        active_shutdown_hooks: ClientShutdownHookMap,
    ) -> Self {
        self.active_clients = active_clients;
        self.drain_rx = SyncView::new(drain_rx);
        self.active_shutdown_hooks = active_shutdown_hooks;
        self
    }

    fn wait_for_active_clients(&mut self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let rx = self.drain_rx.as_mut();
        while self.active_clients.load(Ordering::Acquire) > 0 {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            if remaining.is_zero() {
                break;
            }
            if rx.recv_timeout(remaining).is_err() {
                break;
            }
        }
    }

    fn shutdown_remaining_clients(&self) {
        let hooks: Vec<Box<dyn FnOnce() + Send>> = match self.active_shutdown_hooks.lock() {
            Ok(mut map) => std::mem::take(&mut *map).into_values().collect(),
            Err(_) => Vec::new(),
        };
        for hook in hooks {
            hook();
        }
    }

    /// Signal shutdown, join the accept thread, wait briefly for in-flight replies to flush,
    /// then forcibly shut down any stalled active client sockets so teardown never stalls for
    /// `CONTROL_CLIENT_IDLE_TIMEOUT`.
    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        self.wait_for_active_clients(CLIENT_GRACEFUL_DRAIN_TIMEOUT);
        if self.active_clients.load(Ordering::Acquire) > 0 {
            self.shutdown_remaining_clients();
            self.wait_for_active_clients(CLIENT_FORCE_DRAIN_TIMEOUT);
        }
    }

    /// Shared shutdown signal observed by the accept loop, client threads, and live window.
    #[must_use]
    pub fn shutdown_flag(&self) -> &Arc<AtomicBool> {
        &self.shutdown
    }

    #[cfg(test)]
    pub(crate) fn active_client_count(&self) -> usize {
        self.active_clients.load(Ordering::Acquire)
    }
}

impl Drop for LiveControlServerGuard {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Cloneable thread-safe bridge forwarding control frames into a live [`LiveControlChannel`].
#[derive(Clone)]
pub struct LiveControlBridge {
    pub(super) auth: ControlAuth,
    pub(super) request_tx: mpsc::SyncSender<LiveControlRequest>,
    pub(super) egui_ctx_cell: Arc<OnceLock<egui::Context>>,
    shutdown: Arc<AtomicBool>,
}

impl LiveControlBridge {
    /// Construct a paired [`LiveControlBridge`] and [`LiveControlChannel`].
    #[must_use]
    pub fn new(auth: ControlAuth) -> (Self, LiveControlChannel) {
        let (request_tx, request_rx) = mpsc::sync_channel::<LiveControlRequest>(CONTROL_REQUEST_QUEUE_CAPACITY);
        let egui_ctx_cell = Arc::new(OnceLock::new());
        let shutdown = Arc::new(AtomicBool::new(false));
        let bridge = Self { auth, request_tx, egui_ctx_cell: Arc::clone(&egui_ctx_cell), shutdown: Arc::clone(&shutdown) };
        let channel = LiveControlChannel { request_rx, egui_ctx_cell, shutdown, post_hook: None };
        (bridge, channel)
    }

    /// Shared shutdown signal observed by the accept loop, client threads, and live window.
    #[must_use]
    pub fn shutdown_flag(&self) -> &Arc<AtomicBool> {
        &self.shutdown
    }

    /// Whether shutdown has already been requested.
    #[must_use]
    pub fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }

    /// Request shutdown across the accept loop and active client connections.
    pub fn signal_shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
    }

    /// Queue one bounded raw frame onto the live UI window thread and await its response.
    #[must_use]
    pub fn dispatch_frame(&self, raw_bytes: Vec<u8>, conn_authenticated: bool) -> Option<LiveControlFrameOutput> {
        self.dispatch_frame_with_limits(raw_bytes, conn_authenticated, None, None)
    }

    /// Queue one bounded raw frame onto the live UI window thread and await its response while
    /// observing eviction, pre-auth deadlines, and server shutdown.
    #[must_use]
    pub fn dispatch_frame_with_limits(
        &self,
        raw_bytes: Vec<u8>,
        conn_authenticated: bool,
        evicted: Option<Arc<AtomicBool>>,
        deadline: Option<Instant>,
    ) -> Option<LiveControlFrameOutput> {
        self.dispatch_frame_with_options(
            raw_bytes,
            LiveDispatchOptions {
                conn_authenticated,
                queue_authenticated: conn_authenticated,
                evicted,
                reply_deadline: deadline,
                send_timeout: AUTHENTICATED_SEND_DEADLINE,
            },
        )
    }

    pub(super) fn dispatch_frame_with_options(&self, raw_bytes: Vec<u8>, opts: LiveDispatchOptions) -> Option<LiveControlFrameOutput> {
        if self.is_shutdown()
            || opts.evicted.as_deref().is_some_and(|flag| flag.load(Ordering::Acquire))
            || opts.reply_deadline.is_some_and(|limit| Instant::now() >= limit)
        {
            return None;
        }
        let (reply_tx, reply_rx) = mpsc::channel::<Result<LiveControlFrameOutput, String>>();
        let request = LiveControlRequest {
            raw_bytes,
            auth: self.auth.clone(),
            conn_authenticated: opts.conn_authenticated,
            evicted: opts.evicted.clone(),
            reply_tx,
        };
        if !self.enqueue_live_request(request, &opts) {
            return None;
        }
        if let Some(egui_ctx) = self.egui_ctx_cell.get() {
            egui_ctx.request_repaint();
        }
        match recv_control_reply_bounded(&reply_rx, &self.shutdown, opts.evicted.as_deref(), opts.reply_deadline) {
            Some(Ok(out)) => Some(out),
            Some(Err(err)) => Some(closing_window_error_output(&err)),
            None => None,
        }
    }

    fn enqueue_live_request(&self, request: LiveControlRequest, opts: &LiveDispatchOptions) -> bool {
        if !opts.queue_authenticated {
            if self.request_tx.try_send(request).is_err() {
                if let Some(egui_ctx) = self.egui_ctx_cell.get() {
                    egui_ctx.request_repaint();
                }
                return false;
            }
            return true;
        }
        let send_deadline = match opts.reply_deadline {
            Some(limit) => (Instant::now() + opts.send_timeout).min(limit),
            None => Instant::now() + opts.send_timeout,
        };
        let mut pending_request = request;
        loop {
            if self.is_shutdown() || opts.evicted.as_deref().is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return false;
            }
            match self.request_tx.try_send(pending_request) {
                Ok(()) => return true,
                Err(mpsc::TrySendError::Full(returned)) => {
                    pending_request = returned;
                    if let Some(egui_ctx) = self.egui_ctx_cell.get() {
                        egui_ctx.request_repaint();
                    }
                    let remaining = send_deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(5).min(remaining));
                }
                Err(mpsc::TrySendError::Disconnected(_)) => return false,
            }
        }
    }
}

pub(super) struct LiveDispatchOptions {
    pub(super) conn_authenticated: bool,
    pub(super) queue_authenticated: bool,
    pub(super) evicted: Option<Arc<AtomicBool>>,
    pub(super) reply_deadline: Option<Instant>,
    pub(super) send_timeout: Duration,
}

fn closing_window_error_output(err: &str) -> LiveControlFrameOutput {
    let resp = ControlResponse { id: Value::String(String::new()), ok: false, result: Value::Null, error: Some(err.to_owned()), error_detail: None };
    let mut response_bytes =
        serde_json::to_vec(&resp).unwrap_or_else(|_| b"{\"id\":\"\",\"ok\":false,\"result\":null,\"error\":\"closing\"}".to_vec());
    response_bytes.push(b'\n');
    LiveControlFrameOutput { response_bytes, quit: true, close_connection: true, auth_succeeded: None }
}

/// UI-thread callback invoked after each live-control request executes, carrying the active
/// window's stable `preference_baseline_id`.
pub type LiveControlPostHook = Box<dyn FnMut(u64, &UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>>;

/// One inbound control request queued for execution on the live UI thread.
pub struct LiveControlRequest {
    pub raw_bytes: Vec<u8>,
    pub auth: ControlAuth,
    pub conn_authenticated: bool,
    pub evicted: Option<Arc<AtomicBool>>,
    pub reply_tx: mpsc::Sender<Result<LiveControlFrameOutput, String>>,
}

/// Non-blocking channel and repaint/shutdown handles wiring a live control server into `CurveBookNativeApp`.
pub struct LiveControlChannel {
    pub request_rx: mpsc::Receiver<LiveControlRequest>,
    pub egui_ctx_cell: Arc<OnceLock<egui::Context>>,
    pub shutdown: Arc<AtomicBool>,
    pub post_hook: Option<LiveControlPostHook>,
}

impl LiveControlChannel {
    /// Attach a UI-thread post-request hook invoked after each live-control request executes.
    #[must_use]
    pub fn with_post_hook(mut self, hook: LiveControlPostHook) -> Self {
        self.post_hook = Some(hook);
        self
    }
}

pub(super) fn live_request_blocked_by_background_task(method: &str, params: &Value) -> bool {
    match method {
        "command_batch" => true,
        "command" | "ui.invoke_menu" => params
            .get("command_id")
            .or_else(|| params.get("id"))
            .and_then(Value::as_str)
            .is_some_and(crate::desktop_host::command_may_mutate_for_background_guard),
        _ => false,
    }
}

impl crate::gui_window::CurveBookNativeApp {
    pub(crate) fn fail_deferred_live_requests(&mut self, reason: &str) {
        if let Some(pending) = self.live.pending_live_action.take() {
            let _ = pending.req.reply_tx.send(Err(String::from(reason)));
        }
        for deferred in self.live.deferred_live_requests.drain(..) {
            let _ = deferred.req.reply_tx.send(Err(String::from(reason)));
        }
    }

    pub(crate) fn drain_pending_control_on_exit(&mut self) {
        self.fail_deferred_live_requests("desktop window is closing");
        let Some(ctrl) = self.live.live_control.take() else {
            return;
        };
        ctrl.shutdown.store(true, Ordering::Release);
        while let Ok(req) = ctrl.request_rx.try_recv() {
            let _ = req.reply_tx.send(Err(String::from("desktop window is closing")));
        }
    }
}

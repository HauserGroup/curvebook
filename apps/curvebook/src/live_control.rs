#![forbid(unsafe_code)]

//! Non-blocking stream control bridge for live `eframe`/`egui` desktop windows (`R7.3`).

use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use curvebook_math::SafeClamp;
use curvebook_platform::sync::Mutex;
use curvebook_render::RenderTargetSpec;
use curvebook_ui_egui::control_io::{
    CONTROL_AUTH_FAILURE_DELAY, CONTROL_CLIENT_IDLE_TIMEOUT, CONTROL_HTTP_FORBIDDEN_RESPONSE, CONTROL_PRE_AUTH_LIFETIME,
    CONTROL_REQUEST_QUEUE_CAPACITY, ControlClientPool, ControlClientSlotGuard, MAX_AUTHENTICATED_CONTROL_CLIENTS, MAX_PRE_AUTH_EMPTY_LINES,
    MAX_PRE_AUTH_FAILURES, drain_oversized_control_reader_briefly, is_http_request_line, read_bounded_control_line_with_eviction,
    recv_control_reply_bounded,
};
pub use curvebook_ui_egui::control_io::{
    CONTROL_LINE_READ_DEADLINE, ControlLineReadStatus as LiveReadStatus, MAX_PRE_AUTH_CONTROL_LINE_BYTES, read_bounded_control_line_with_deadlines,
    read_bounded_control_line_with_shutdown,
};
use curvebook_ui_egui::egui_shell::{GeometryStamp, UiIntentOutcome, control_bridge};
use curvebook_ui_egui::{
    ControlAuth, ControlPostRequestContext, ControlRequest, ControlResponse, MAX_CONTROL_LINE_BYTES, ScreenshotRegionTarget, UiApp,
    parse_control_request,
};
use eframe::egui;
use serde_json::Value;

use crate::desktop_host::{ControlFrameKind, LiveControlFrameOutput, classify_control_frame};
use crate::gui_window::CurveBookNativeApp;

/// Hard bound on concurrent authenticated live-window control client connections (`RV-10`).
pub const MAX_CONCURRENT_CONTROL_CLIENTS: usize = MAX_AUTHENTICATED_CONTROL_CLIENTS;

const TRANSIENT_ACCEPT_BACKOFF: Duration = Duration::from_millis(25);
const ACCEPT_ERROR_LOG_INTERVAL: Duration = Duration::from_secs(1);
const CLIENT_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
/// Maximum wall-clock wait for an authenticated live-control request to enter the UI queue
/// while the queue is saturated (separate from waiting for long-running replies).
const AUTHENTICATED_SEND_DEADLINE: Duration = Duration::from_secs(2);

/// RAII guard that stops and joins the live-window control accept thread (and drains active client
/// response flushes up to a bounded timeout) on drop.
pub struct LiveControlServerGuard {
    shutdown: Arc<AtomicBool>,
    accept_thread: Option<std::thread::JoinHandle<()>>,
    active_clients: Arc<AtomicUsize>,
    drain_rx: Mutex<mpsc::Receiver<()>>,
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
            drain_rx: Mutex::named("live_control_client_drain", rx),
        }
    }

    fn with_client_tracking(mut self, active_clients: Arc<AtomicUsize>, drain_rx: mpsc::Receiver<()>) -> Self {
        self.active_clients = active_clients;
        self.drain_rx = Mutex::named("live_control_client_drain", drain_rx);
        self
    }

    /// Signal shutdown, join the accept thread, and wait (bounded) for active client handlers to flush replies.
    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        let deadline = Instant::now() + CLIENT_DRAIN_TIMEOUT;
        let Ok(rx) = self.drain_rx.lock() else {
            return;
        };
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
    auth: ControlAuth,
    request_tx: mpsc::SyncSender<LiveControlRequest>,
    egui_ctx_cell: Arc<OnceLock<egui::Context>>,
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

    fn dispatch_frame_with_options(&self, raw_bytes: Vec<u8>, opts: LiveDispatchOptions) -> Option<LiveControlFrameOutput> {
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

struct LiveDispatchOptions {
    conn_authenticated: bool,
    queue_authenticated: bool,
    evicted: Option<Arc<AtomicBool>>,
    reply_deadline: Option<Instant>,
    send_timeout: Duration,
}

struct ActiveClientGuard {
    active_clients: Arc<AtomicUsize>,
    drain_tx: mpsc::Sender<()>,
}

impl Drop for ActiveClientGuard {
    fn drop(&mut self) {
        if self.active_clients.fetch_sub(1, Ordering::AcqRel) == 1 {
            let _ = self.drain_tx.send(());
        }
    }
}

thread_local! {
    static CURRENT_LIVE_CONTROL_SLOT: std::cell::RefCell<Option<ControlClientSlotGuard>> = const { std::cell::RefCell::new(None) };
}

struct ThreadSlotGuard;

impl ThreadSlotGuard {
    fn install(slot: ControlClientSlotGuard) -> Self {
        CURRENT_LIVE_CONTROL_SLOT.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                *guard = Some(slot);
            }
        });
        Self
    }
}

impl Drop for ThreadSlotGuard {
    fn drop(&mut self) {
        CURRENT_LIVE_CONTROL_SLOT.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                let _ = guard.take();
            }
        });
    }
}

#[cfg(test)]
fn promote_current_live_control_slot() -> bool {
    CURRENT_LIVE_CONTROL_SLOT.with(|cell| {
        cell.try_borrow_mut().ok().and_then(|mut guard| guard.as_mut().map(ControlClientSlotGuard::promote_to_authenticated)).unwrap_or(false)
    })
}

fn sleep_live_auth_failure_delay(bridge: &LiveControlBridge, slot: Option<&ControlClientSlotGuard>, pre_auth_deadline: Instant) {
    if bridge.is_shutdown() || slot.is_some_and(ControlClientSlotGuard::is_evicted) {
        return;
    }
    let remaining = pre_auth_deadline.saturating_duration_since(Instant::now());
    let delay = CONTROL_AUTH_FAILURE_DELAY.min(remaining);
    if !delay.is_zero() {
        std::thread::sleep(delay);
    }
}

/// Spawn the background non-blocking accept loop dispatching accepted streams via `serve_client`.
///
/// Connections beyond [`MAX_CONCURRENT_CONTROL_CLIENTS`] are dropped immediately without blocking
/// the accept thread.
///
/// # Errors
/// Returns an error if spawning the accept thread fails.
pub fn spawn_live_control_accept_loop<S, A, F>(bridge: LiveControlBridge, accept_next: A, serve_client: F) -> Result<LiveControlServerGuard, String>
where
    S: Send + 'static,
    A: FnMut() -> io::Result<S> + Send + 'static,
    F: Fn(S, &LiveControlBridge) -> io::Result<()> + Clone + Send + Sync + 'static,
{
    spawn_live_control_accept_loop_with_reject(bridge, accept_next, serve_client, |_stream| {})
}

/// Spawn the background non-blocking accept loop with an explicit rejection hook invoked on the
/// accept thread whenever [`MAX_CONCURRENT_CONTROL_CLIENTS`] slots are already occupied.
///
/// `on_rejected` must be bounded and non-blocking (never serving requests inline).
///
/// # Errors
/// Returns an error if spawning the accept thread fails.
pub fn spawn_live_control_accept_loop_with_reject<S, A, F, R>(
    bridge: LiveControlBridge,
    mut accept_next: A,
    serve_client: F,
    mut on_rejected: R,
) -> Result<LiveControlServerGuard, String>
where
    S: Send + 'static,
    A: FnMut() -> io::Result<S> + Send + 'static,
    F: Fn(S, &LiveControlBridge) -> io::Result<()> + Clone + Send + Sync + 'static,
    R: FnMut(S) + Send + 'static,
{
    let shutdown = Arc::clone(bridge.shutdown_flag());
    let active_clients = Arc::new(AtomicUsize::new(0));
    let pool = ControlClientPool::new();
    let (drain_tx, drain_rx) = mpsc::channel();
    let loop_clients = Arc::clone(&active_clients);
    let accept_thread = std::thread::Builder::new()
        .name(String::from("curvebook-control-accept"))
        .spawn(move || {
            let mut last_error_log: Option<Instant> = None;
            while !bridge.is_shutdown() {
                match accept_next() {
                    Ok(stream) => dispatch_accepted_stream(stream, &bridge, &pool, &loop_clients, &drain_tx, &serve_client, &mut on_rejected),
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(err)
                        if matches!(
                            err.kind(),
                            io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset | io::ErrorKind::TimedOut
                        ) => {}
                    Err(err) => {
                        if !bridge.is_shutdown() {
                            let should_log = last_error_log.is_none_or(|prev| prev.elapsed() >= ACCEPT_ERROR_LOG_INTERVAL);
                            if should_log {
                                eprintln!("live control listener transient accept error: {err}");
                                last_error_log = Some(Instant::now());
                            }
                            std::thread::sleep(TRANSIENT_ACCEPT_BACKOFF);
                        }
                    }
                }
            }
        })
        .map_err(|err| format!("failed to spawn live control accept thread: {err}"))?;
    Ok(LiveControlServerGuard::new(shutdown, accept_thread).with_client_tracking(active_clients, drain_rx))
}

fn dispatch_accepted_stream<S, F, R>(
    stream: S,
    bridge: &LiveControlBridge,
    pool: &ControlClientPool,
    active_clients: &Arc<AtomicUsize>,
    drain_tx: &mpsc::Sender<()>,
    serve_client: &F,
    on_rejected: &mut R,
) where
    S: Send + 'static,
    F: Fn(S, &LiveControlBridge) -> io::Result<()> + Clone + Send + Sync + 'static,
    R: FnMut(S),
{
    let evict_hook = curvebook_ui_egui::build_control_stream_evict_hook(&stream);
    if let Ok(slot) = pool.admit_pre_auth(evict_hook) {
        active_clients.fetch_add(1, Ordering::AcqRel);
        let guard = ActiveClientGuard { active_clients: Arc::clone(active_clients), drain_tx: drain_tx.clone() };
        let client_bridge = bridge.clone();
        let client_serve = serve_client.clone();
        let spawned = std::thread::Builder::new().name(String::from("curvebook-control-client")).spawn(move || {
            let _guard = guard;
            let _slot_guard = ThreadSlotGuard::install(slot);
            if let Err(err) = client_serve(stream, &client_bridge) {
                eprintln!("live control connection closed after error: {err}");
            }
        });
        if spawned.is_err() {
            eprintln!("live control client thread spawn failed; rejecting client");
        }
    } else {
        on_rejected(stream);
    }
}

/// Serve one bounded JSON-lines control connection over generic `reader` and `writer`.
///
/// Before authentication succeeds on the connection (either via an `"auth"` handshake or a valid
/// per-request `"token"` on a command frame), lines are capped at [`MAX_PRE_AUTH_CONTROL_LINE_BYTES`]
/// (64 KiB); authenticated connections permit up to [`MAX_CONTROL_LINE_BYTES`] (16 MiB) for
/// subsequent frames. Clients whose very first command exceeds 64 KiB must send an `"auth"`
/// handshake first.
///
/// # Errors
/// Propagates underlying stream read/write failures.
pub fn serve_live_control_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    bridge: &LiveControlBridge,
    on_oversized: impl FnOnce(&mut W),
) -> io::Result<()> {
    let mut thread_slot = CURRENT_LIVE_CONTROL_SLOT.with(|cell| cell.try_borrow_mut().ok().and_then(|mut guard| guard.take()));
    serve_live_control_io_with_slot(reader, writer, bridge, thread_slot.as_mut(), on_oversized)
}

struct LiveConnState {
    conn_authenticated: bool,
    slot_promoted: bool,
    pre_auth_deadline: Instant,
    pre_auth_failures: usize,
    pre_auth_empty_lines: usize,
}

impl LiveConnState {
    fn is_authed(&self) -> bool {
        self.conn_authenticated || self.slot_promoted
    }

    fn record_failure(&mut self, bridge: &LiveControlBridge, slot: Option<&ControlClientSlotGuard>) -> bool {
        self.pre_auth_failures = self.pre_auth_failures.saturating_add(1);
        if self.pre_auth_failures >= MAX_PRE_AUTH_FAILURES || Instant::now() >= self.pre_auth_deadline {
            return true;
        }
        sleep_live_auth_failure_delay(bridge, slot, self.pre_auth_deadline);
        false
    }
}

enum LivePreAuthStep {
    Continue,
    Close,
    Dispatch,
}

enum LivePreAuthVerdict {
    Unauthorized(ControlResponse),
    AuthHandshakeOk(ControlResponse),
    InlineTokenCommandOk,
}

fn extract_live_auth_handshake_token(obj: &serde_json::Map<String, Value>) -> Option<&str> {
    let top = obj.get("token");
    let nested = obj.get("params").and_then(Value::as_object).and_then(|params| params.get("token"));
    match (top, nested) {
        (Some(a), Some(b)) => {
            let sa = a.as_str()?;
            let sb = b.as_str()?;
            if sa == sb { Some(sa) } else { None }
        }
        (Some(val), None) | (None, Some(val)) => val.as_str(),
        (None, None) => None,
    }
}

fn unauthorized_live_control_response(id: Value, detail: &str) -> ControlResponse {
    let message = format!("unauthorized: {detail}");
    ControlResponse {
        id,
        ok: false,
        result: Value::Null,
        error: Some(message.clone()),
        error_detail: Some(serde_json::json!({
            "code": "unauthorized",
            "category": "policy",
            "message": message,
            "retryable": false,
            "remediation": "Authenticate with `{\"method\":\"auth\",\"params\":{\"token\":\"<token>\"}}` or include top-level `\"token\"`.",
        })),
    }
}

fn write_live_control_response<W: Write>(writer: &mut W, resp: &ControlResponse) -> io::Result<()> {
    let mut bytes =
        serde_json::to_vec(resp).unwrap_or_else(|_| b"{\"id\":\"\",\"ok\":false,\"result\":null,\"error\":\"serialization failure\"}".to_vec());
    bytes.push(b'\n');
    writer.write_all(&bytes)?;
    writer.flush()
}

fn evaluate_live_pre_auth_line(trimmed: &str, auth: &ControlAuth) -> LivePreAuthVerdict {
    let Ok(raw) = serde_json::from_str::<Value>(trimmed) else {
        return LivePreAuthVerdict::Unauthorized(unauthorized_live_control_response(Value::String(String::new()), "authentication required"));
    };
    let Some(obj) = raw.as_object() else {
        return LivePreAuthVerdict::Unauthorized(unauthorized_live_control_response(Value::String(String::new()), "authentication required"));
    };
    let id = obj.get("id").cloned().unwrap_or_else(|| Value::String(String::new()));
    let raw_method = obj.get("method").or_else(|| obj.get("op")).and_then(Value::as_str).map(str::trim);
    if raw_method == Some("auth") {
        let valid = extract_live_auth_handshake_token(obj).is_some_and(|tok| auth.verify(tok));
        if valid {
            return LivePreAuthVerdict::AuthHandshakeOk(ControlResponse {
                id,
                ok: true,
                result: serde_json::json!({ "authenticated": true }),
                error: None,
                error_detail: None,
            });
        }
        return LivePreAuthVerdict::Unauthorized(unauthorized_live_control_response(id, "invalid or missing control authentication token"));
    }
    if let Some(token_val) = obj.get("token") {
        if token_val.as_str().is_some_and(|candidate| auth.verify(candidate)) {
            return LivePreAuthVerdict::InlineTokenCommandOk;
        }
        return LivePreAuthVerdict::Unauthorized(unauthorized_live_control_response(id, "invalid control authentication token"));
    }
    LivePreAuthVerdict::Unauthorized(unauthorized_live_control_response(id, "authentication required"))
}

fn is_possible_auth_handshake_frame(raw_bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(raw_bytes) else {
        return false;
    };
    let trimmed = text.trim();
    if !trimmed.contains("auth") && !trimmed.contains("\\u") {
        return false;
    }
    classify_control_frame(raw_bytes) == ControlFrameKind::Auth
}

fn handle_live_pre_auth_frame<W: Write>(
    raw_bytes: &[u8],
    writer: &mut W,
    bridge: &LiveControlBridge,
    slot: &mut Option<&mut ControlClientSlotGuard>,
    state: &mut LiveConnState,
) -> io::Result<LivePreAuthStep> {
    let line = match std::str::from_utf8(raw_bytes) {
        Ok(text) => text,
        Err(err) => {
            let resp = ControlResponse {
                id: Value::String(String::new()),
                ok: false,
                result: Value::Null,
                error: Some(format!("control line is not valid UTF-8: {err}")),
                error_detail: None,
            };
            write_live_control_response(writer, &resp)?;
            return Ok(if state.record_failure(bridge, slot.as_deref()) { LivePreAuthStep::Close } else { LivePreAuthStep::Continue });
        }
    };
    let trimmed = line.trim();
    if trimmed.is_empty() {
        state.pre_auth_empty_lines = state.pre_auth_empty_lines.saturating_add(1);
        if state.pre_auth_empty_lines >= MAX_PRE_AUTH_EMPTY_LINES || Instant::now() >= state.pre_auth_deadline {
            return Ok(LivePreAuthStep::Close);
        }
        return Ok(LivePreAuthStep::Continue);
    }
    if is_http_request_line(trimmed) {
        writer.write_all(CONTROL_HTTP_FORBIDDEN_RESPONSE.as_bytes())?;
        writer.flush()?;
        return Ok(LivePreAuthStep::Close);
    }
    match evaluate_live_pre_auth_line(trimmed, &bridge.auth) {
        LivePreAuthVerdict::Unauthorized(resp) => {
            write_live_control_response(writer, &resp)?;
            Ok(if state.record_failure(bridge, slot.as_deref()) { LivePreAuthStep::Close } else { LivePreAuthStep::Continue })
        }
        LivePreAuthVerdict::AuthHandshakeOk(resp) => {
            if bridge.is_shutdown() {
                return Ok(LivePreAuthStep::Close);
            }
            if let Some(s) = slot.as_deref_mut()
                && !s.promote_to_authenticated()
            {
                write_busy_control_error(writer);
                return Ok(LivePreAuthStep::Close);
            }
            state.slot_promoted = true;
            state.conn_authenticated = true;
            write_live_control_response(writer, &resp)?;
            Ok(LivePreAuthStep::Continue)
        }
        LivePreAuthVerdict::InlineTokenCommandOk => {
            if bridge.is_shutdown() {
                return Ok(LivePreAuthStep::Close);
            }
            if let Some(s) = slot.as_deref_mut()
                && !s.promote_to_authenticated()
            {
                write_busy_control_error(writer);
                return Ok(LivePreAuthStep::Close);
            }
            state.slot_promoted = true;
            Ok(LivePreAuthStep::Dispatch)
        }
    }
}

fn handle_live_authed_preflight<W: Write>(raw_bytes: &[u8], writer: &mut W) -> io::Result<LivePreAuthStep> {
    let line = match std::str::from_utf8(raw_bytes) {
        Ok(text) => text,
        Err(err) => {
            let resp = ControlResponse {
                id: Value::String(String::new()),
                ok: false,
                result: Value::Null,
                error: Some(format!("control line is not valid UTF-8: {err}")),
                error_detail: None,
            };
            write_live_control_response(writer, &resp)?;
            return Ok(LivePreAuthStep::Continue);
        }
    };
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(LivePreAuthStep::Continue);
    }
    if is_http_request_line(trimmed) {
        writer.write_all(CONTROL_HTTP_FORBIDDEN_RESPONSE.as_bytes())?;
        writer.flush()?;
        return Ok(LivePreAuthStep::Close);
    }
    Ok(LivePreAuthStep::Dispatch)
}

fn serve_live_control_io_with_slot<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    bridge: &LiveControlBridge,
    mut slot: Option<&mut ControlClientSlotGuard>,
    on_oversized: impl FnOnce(&mut W),
) -> io::Result<()> {
    let mut state = LiveConnState {
        conn_authenticated: false,
        slot_promoted: slot.as_deref().is_some_and(ControlClientSlotGuard::is_authenticated),
        pre_auth_deadline: Instant::now() + CONTROL_PRE_AUTH_LIFETIME,
        pre_auth_failures: 0,
        pre_auth_empty_lines: 0,
    };

    loop {
        let is_authed = state.is_authed();
        if !is_authed && (slot.as_deref().is_some_and(ControlClientSlotGuard::is_evicted) || Instant::now() >= state.pre_auth_deadline) {
            return Ok(());
        }
        let line_cap = if is_authed { MAX_CONTROL_LINE_BYTES } else { MAX_PRE_AUTH_CONTROL_LINE_BYTES };
        let (idle_timeout, line_deadline, hard_deadline, evicted_flag) = if is_authed {
            (CONTROL_CLIENT_IDLE_TIMEOUT, CONTROL_LINE_READ_DEADLINE, None, None)
        } else {
            let remaining = state.pre_auth_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            (
                CONTROL_CLIENT_IDLE_TIMEOUT.min(remaining),
                CONTROL_LINE_READ_DEADLINE.min(remaining),
                Some(state.pre_auth_deadline),
                slot.as_deref().map(|s| s.evicted_flag().as_ref()),
            )
        };
        let raw_bytes = match read_bounded_control_line_with_eviction(
            reader,
            line_cap,
            idle_timeout,
            line_deadline,
            hard_deadline,
            bridge.shutdown_flag(),
            evicted_flag,
        )? {
            LiveReadStatus::Line(bytes) => bytes,
            LiveReadStatus::Eof | LiveReadStatus::IdleTimeout | LiveReadStatus::Shutdown => return Ok(()),
            LiveReadStatus::Oversized => {
                write_oversized_control_error_with_limit(writer, line_cap);
                on_oversized(writer);
                drain_oversized_control_reader_briefly(reader);
                return Ok(());
            }
        };
        let step = if is_authed {
            handle_live_authed_preflight(&raw_bytes, writer)?
        } else {
            handle_live_pre_auth_frame(&raw_bytes, writer, bridge, &mut slot, &mut state)?
        };
        match step {
            LivePreAuthStep::Continue => continue,
            LivePreAuthStep::Close => return Ok(()),
            LivePreAuthStep::Dispatch => {}
        }
        let is_auth_frame = !state.conn_authenticated && is_possible_auth_handshake_frame(&raw_bytes);
        let Some(out) = bridge.dispatch_frame_with_options(
            raw_bytes,
            LiveDispatchOptions {
                conn_authenticated: state.conn_authenticated,
                queue_authenticated: true,
                evicted: None,
                reply_deadline: None,
                send_timeout: AUTHENTICATED_SEND_DEADLINE,
            },
        ) else {
            return Ok(());
        };
        if out.quit {
            writer.write_all(&out.response_bytes)?;
            writer.flush()?;
            bridge.signal_shutdown();
            return Ok(());
        }
        if let Some(auth_ok) = out.auth_succeeded
            && (is_auth_frame || !auth_ok)
        {
            state.conn_authenticated = auth_ok;
        }
        writer.write_all(&out.response_bytes)?;
        writer.flush()?;
        if out.close_connection {
            return Ok(());
        }
    }
}

/// Write a structured oversized-line JSON error response onto `writer` citing [`MAX_CONTROL_LINE_BYTES`].
pub fn write_oversized_control_error<W: Write>(writer: &mut W) {
    write_oversized_control_error_with_limit(writer, MAX_CONTROL_LINE_BYTES);
}

/// Write a structured oversized-line JSON error response onto `writer` citing `max_bytes`.
pub fn write_oversized_control_error_with_limit<W: Write>(writer: &mut W, max_bytes: usize) {
    let error_msg = if max_bytes == MAX_PRE_AUTH_CONTROL_LINE_BYTES {
        format!(
            "control line exceeds {max_bytes} bytes (unauthenticated pre-auth cap; send an {{\"id\":\"auth\",\"method\":\"auth\",\"params\":{{\"token\":\"<token>\"}}}} handshake first before sending frames up to {MAX_CONTROL_LINE_BYTES} bytes)"
        )
    } else {
        format!("control line exceeds {max_bytes} bytes")
    };
    let resp = ControlResponse { id: Value::String(String::new()), ok: false, result: Value::Null, error: Some(error_msg), error_detail: None };
    if let Ok(encoded) = serde_json::to_string(&resp) {
        let _ = writer.write_all(encoded.as_bytes());
        let _ = writer.write_all(b"\n");
        let _ = writer.flush();
    }
}

/// Write a bounded server-busy JSON error response onto `writer` when all client slots are full.
pub fn write_busy_control_error<W: Write>(writer: &mut W) {
    let resp = ControlResponse {
        id: Value::String(String::new()),
        ok: false,
        result: Value::Null,
        error: Some(format!("control server busy: maximum concurrent clients ({MAX_CONCURRENT_CONTROL_CLIENTS}) reached")),
        error_detail: None,
    };
    if let Ok(encoded) = serde_json::to_string(&resp) {
        let _ = writer.write_all(encoded.as_bytes());
        let _ = writer.write_all(b"\n");
        let _ = writer.flush();
    }
}

fn closing_window_error_output(err: &str) -> LiveControlFrameOutput {
    let resp = ControlResponse { id: Value::String(String::new()), ok: false, result: Value::Null, error: Some(err.to_owned()), error_detail: None };
    let mut response_bytes =
        serde_json::to_vec(&resp).unwrap_or_else(|_| b"{\"id\":\"\",\"ok\":false,\"result\":null,\"error\":\"closing\"}".to_vec());
    response_bytes.push(b'\n');
    LiveControlFrameOutput { response_bytes, quit: true, close_connection: true, auth_succeeded: None }
}

/// UI-thread callback invoked after each live-control request executes.
pub type LiveControlPostHook = Box<dyn FnMut(&UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>>;

/// One inbound control request queued for execution on the live UI thread.
pub struct LiveControlRequest {
    pub raw_bytes: Vec<u8>,
    pub auth: ControlAuth,
    pub conn_authenticated: bool,
    pub evicted: Option<Arc<AtomicBool>>,
    pub reply_tx: mpsc::Sender<Result<LiveControlFrameOutput, String>>,
}

/// Non-blocking channel and repaint/shutdown handles wiring a live control server into [`CurveBookNativeApp`].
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

pub(crate) struct DeferredLiveRequest {
    req: LiveControlRequest,
    scroll_attempted: bool,
}

pub(crate) enum PendingLiveUiActionKind {
    PointerGesture {
        action: String,
        widget_id: Option<String>,
        pos: egui::Pos2,
        power_hover_meta: Option<(f64, Option<f64>, Option<f64>)>,
        is_right_click_coords: bool,
    },
    TypeText {
        text: String,
        widget_id: Option<String>,
        submit: bool,
    },
    PressKey {
        key_raw: String,
    },
    SwitchTab {
        response_payload: serde_json::Value,
    },
}

pub(crate) struct PendingLiveUiAction {
    req: LiveControlRequest,
    request_id: serde_json::Value,
    method: String,
    kind: PendingLiveUiActionKind,
    scroll_settle_budget: u8,
    prev_undo_depth: usize,
    prev_redo_depth: usize,
    prev_dirty: bool,
    prev_mutation_seq: u64,
}

enum LiveActionDispatch {
    ImmediateReply,
    EguiQueued,
    YieldFrame,
    NeedsScrollRetry(DeferredLiveRequest),
}

fn parse_control_request_from_bytes(raw_bytes: &[u8]) -> Option<ControlRequest> {
    let text = std::str::from_utf8(raw_bytes).ok()?;
    parse_control_request(text.trim()).ok()
}

fn is_request_authorized(req: &LiveControlRequest) -> bool {
    if req.conn_authenticated {
        return true;
    }
    let Ok(text) = std::str::from_utf8(&req.raw_bytes) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(text.trim()) else {
        return false;
    };
    let Some(token) = val.get("token").and_then(serde_json::Value::as_str) else {
        return false;
    };
    req.auth.verify(token)
}

fn should_defer_to_settled_frame(req: &LiveControlRequest) -> bool {
    if !is_request_authorized(req) || classify_control_frame(&req.raw_bytes) != ControlFrameKind::Command {
        return false;
    }
    let Some(parsed) = parse_control_request_from_bytes(&req.raw_bytes) else {
        return false;
    };
    matches!(parsed.method.as_str(), "ui.inspect" | "ui.screenshot" | "ui.pointer_gesture" | "ui.type_text" | "ui.press_key" | "ui.switch_tab")
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn finalize_live_screenshot_payload_with_limit(
    request_id: &serde_json::Value,
    region_raw: &str,
    width_px: u32,
    height_px: u32,
    dpi: u16,
    png: &[u8],
    validated_path: Option<&str>,
    max_line_bytes: usize,
) -> Result<serde_json::Value, curvebook_engine::EngineError> {
    control_bridge::finalize_screenshot_payload_with_contract(
        region_raw,
        width_px,
        height_px,
        dpi,
        png,
        validated_path,
        max_line_bytes,
        control_bridge::ScreenshotWireContract::LiveReplyEnvelope { request_id },
        |_, _| Ok(()),
    )
}

fn ensure_params_object(params: &mut serde_json::Value) -> Option<&mut serde_json::Map<String, serde_json::Value>> {
    if params.is_null() {
        *params = serde_json::Value::Object(serde_json::Map::new());
    }
    params.as_object_mut()
}

impl CurveBookNativeApp {
    /// Drain and process all currently queued live-control requests without blocking rendering.
    pub fn poll_live_control(&mut self, ctx: &egui::Context) -> usize {
        let mut pending = Vec::new();
        if let Some(ref ctrl) = self.live_control {
            let _ = ctrl.egui_ctx_cell.set(ctx.clone());
            while let Ok(req) = ctrl.request_rx.try_recv() {
                if req.evicted.as_deref().is_some_and(|flag| flag.load(Ordering::Acquire)) {
                    continue;
                }
                pending.push(req);
            }
        }
        if pending.is_empty() {
            return 0;
        }
        let count = pending.len();
        let mut defer_subsequent_commands =
            !self.deferred_live_requests.is_empty() || !self.pending_synthetic_egui_batches.is_empty() || self.pending_live_action.is_some();
        let mut immediate = Vec::new();
        for req in pending {
            if should_defer_to_settled_frame(&req)
                || (defer_subsequent_commands && is_request_authorized(&req) && classify_control_frame(&req.raw_bytes) == ControlFrameKind::Command)
            {
                self.deferred_live_requests.push(DeferredLiveRequest { req, scroll_attempted: false });
                defer_subsequent_commands = true;
            } else {
                immediate.push(req);
            }
        }
        let quit_requested = self.dispatch_pending_live_requests(immediate);
        if quit_requested {
            self.finish_live_quit(ctx);
        } else if !self.deferred_live_requests.is_empty() || !self.pending_synthetic_egui_batches.is_empty() || self.pending_live_action.is_some() {
            ctx.request_repaint();
        }
        count
    }

    fn finish_live_quit(&mut self, ctx: &egui::Context) {
        self.fail_deferred_live_requests("desktop window is closing");
        self.close_confirmed = true;
        self.close_dialog_open = false;
        if let Some(ref ctrl) = self.live_control {
            ctrl.shutdown.store(true, Ordering::Release);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn dispatch_pending_live_requests(&mut self, pending: Vec<LiveControlRequest>) -> bool {
        let mut quit_requested = false;
        let mut post_hook = self.live_control.as_mut().and_then(|ctrl| ctrl.post_hook.take());
        for req in pending {
            if quit_requested {
                let _ = req.reply_tx.send(Err(String::from("desktop window is closing")));
                continue;
            }
            if self.close_dialog_open
                && is_request_authorized(&req)
                && let Some(parsed) = parse_control_request_from_bytes(&req.raw_bytes)
                && parsed.method == "ui.invoke_menu"
            {
                let _ = Self::send_live_engine_error(
                    req,
                    parsed.id,
                    curvebook_doc::ErrorCode::Conflict,
                    "cannot invoke menu command while unsaved changes dialog is open",
                );
                continue;
            }
            let res = self.dispatch_single_live_request(&req.raw_bytes, &req.auth, req.conn_authenticated, &mut post_hook);
            if res.as_ref().is_ok_and(|out| out.quit) {
                quit_requested = true;
            }
            let _ = req.reply_tx.send(res);
        }
        if let Some(ref mut ctrl) = self.live_control {
            ctrl.post_hook = post_hook;
        }
        quit_requested
    }

    fn dispatch_single_live_request(
        &mut self,
        raw_bytes: &[u8],
        auth: &ControlAuth,
        conn_authenticated: bool,
        post_hook: &mut Option<LiveControlPostHook>,
    ) -> Result<LiveControlFrameOutput, String> {
        let win_id = self.active_window_id();
        self.runtime.window_mut(win_id)?.dispatch_live_control_frame_with_hook(raw_bytes, auth, conn_authenticated, |app, hook_ctx| {
            if let Some(ref mut hook) = *post_hook {
                hook(app, hook_ctx)?;
            }
            Ok(())
        })
    }

    /// Pop the next queued synthetic `egui` event batch into `raw_input` for headless or live frame stepping.
    pub fn drain_synthetic_events_into(&mut self, raw_input: &mut egui::RawInput) {
        if let Some(batch) = self.pending_synthetic_egui_batches.pop_front() {
            raw_input.events.extend(batch);
        }
    }

    fn send_live_control_reply(req: LiveControlRequest, id: serde_json::Value, result: Result<serde_json::Value, curvebook_engine::EngineError>) {
        // Promote socket framing cap from 64 KiB to 16 MiB when a deferred GUI command authenticates
        // via per-request `"token"` (`AUD-13-21`).
        let auth_succeeded = (!req.conn_authenticated && is_request_authorized(&req)).then_some(true);
        let reply = curvebook_ui_egui::encode_egui_control_response(id, result);
        let bytes = serde_json::to_vec(&reply).map(|mut b| {
            b.push(b'\n');
            LiveControlFrameOutput { response_bytes: b, quit: false, close_connection: false, auth_succeeded }
        });
        let _ = req.reply_tx.send(bytes.map_err(|e| e.to_string()));
    }

    fn send_live_engine_error(
        req: LiveControlRequest,
        id: serde_json::Value,
        code: curvebook_doc::ErrorCode,
        msg: impl Into<String>,
    ) -> LiveActionDispatch {
        Self::send_live_control_reply(req, id, Err(curvebook_engine::EngineError::with_code(code, msg)));
        LiveActionDispatch::ImmediateReply
    }

    fn send_live_engine_err_val(req: LiveControlRequest, id: serde_json::Value, err: curvebook_engine::EngineError) -> LiveActionDispatch {
        Self::send_live_control_reply(req, id, Err(err));
        LiveActionDispatch::ImmediateReply
    }

    fn capture_mutation_baseline(&self) -> (usize, usize, bool, u64) {
        let win_id = self.active_window_id();
        self.runtime.window(win_id).ok().map_or((0, 0, false, 0), |w| {
            (w.app().session().undo_depth(), w.app().session().redo_depth(), w.app().session().is_dirty(), w.app().mutation_seq())
        })
    }

    fn invoke_live_post_hook(
        &self,
        post_hook: &mut Option<LiveControlPostHook>,
        method: &str,
        baseline: (usize, usize, bool, u64),
        request_ok: bool,
    ) {
        let Some(ref mut hook) = *post_hook else {
            return;
        };
        let win_id = self.active_window_id();
        let Ok(win) = self.runtime.window(win_id) else {
            return;
        };
        let (prev_undo_depth, prev_redo_depth, prev_dirty, prev_mutation_seq) = baseline;
        let mutated = win.app().mutation_seq() != prev_mutation_seq
            || win.app().session().undo_depth() != prev_undo_depth
            || win.app().session().redo_depth() != prev_redo_depth
            || (!prev_dirty && win.app().session().is_dirty());
        let steps = if mutated {
            vec![curvebook_ui_egui::ControlRecordedStep { command_id: method.to_owned(), params: serde_json::Value::Null, mutated: true }]
        } else {
            Vec::new()
        };
        let hook_ctx = ControlPostRequestContext {
            method,
            steps: &steps,
            prev_undo_depth,
            prev_redo_depth,
            prev_dirty,
            prev_mutation_seq,
            rolled_back: false,
            request_ok,
        };
        let _ = hook(win.app(), &hook_ctx);
    }

    fn begin_pending_live_action(
        &mut self,
        req: LiveControlRequest,
        request_id: serde_json::Value,
        method: &str,
        kind: PendingLiveUiActionKind,
        batches: Vec<Vec<egui::Event>>,
    ) -> LiveActionDispatch {
        let baseline = self.capture_mutation_baseline();
        self.pending_live_outcomes.clear();
        self.pending_live_error = None;
        self.pending_live_ever_wanted_kb = false;
        self.pending_synthetic_egui_batches.extend(batches);
        // Append one empty settle pass so post-event layout & `PendingUiIntents` commit before reply/inspect.
        self.pending_synthetic_egui_batches.push_back(Vec::new());
        let scroll_settle_budget = match &kind {
            PendingLiveUiActionKind::PointerGesture { action, .. } if action == "scroll" || action == "wheel" => 96,
            _ => 0,
        };
        self.pending_live_action = Some(PendingLiveUiAction {
            req,
            request_id,
            method: method.to_owned(),
            kind,
            scroll_settle_budget,
            prev_undo_depth: baseline.0,
            prev_redo_depth: baseline.1,
            prev_dirty: baseline.2,
            prev_mutation_seq: baseline.3,
        });
        LiveActionDispatch::EguiQueued
    }

    pub(crate) fn complete_pending_live_action(&mut self, ctx: &egui::Context, post_hook: &mut Option<LiveControlPostHook>) -> bool {
        let Some(pending) = self.pending_live_action.take() else {
            return false;
        };
        let outcomes = std::mem::take(&mut self.pending_live_outcomes);
        let pending_err = self.pending_live_error.take();
        let ever_wanted_kb = std::mem::take(&mut self.pending_live_ever_wanted_kb);
        let baseline = (pending.prev_undo_depth, pending.prev_redo_depth, pending.prev_dirty, pending.prev_mutation_seq);

        let win_id = self.active_window_id();
        if let Ok(win) = self.runtime.window_mut(win_id) {
            control_bridge::clear_stale_non_grid_textbox_focus(
                win.app_mut(),
                &self.inspect_meta,
                ever_wanted_kb || self.last_egui_wants_kb,
                ctx.egui_wants_keyboard_input(),
            );
            win.app_mut().sync_views();
        }

        if let Some(err) = pending_err {
            Self::send_live_control_reply(pending.req, pending.request_id, Err(err));
            self.invoke_live_post_hook(post_hook, &pending.method, baseline, false);
            return true;
        }

        let result_val = match pending.kind {
            PendingLiveUiActionKind::PointerGesture { action, widget_id, pos, power_hover_meta, is_right_click_coords } => {
                if is_right_click_coords
                    && !outcomes.iter().any(|o| !matches!(o, UiIntentOutcome::ShellUpdated))
                    && let Ok(win) = self.runtime.window_mut(win_id)
                {
                    control_bridge::clear_right_click_miss_context_menu(win.app_mut());
                }
                let mut payload = control_bridge::format_pointer_gesture_result(&action, widget_id.as_deref(), pos, &outcomes);
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert(String::from("egui_dispatched"), serde_json::json!(true));
                    if let Some((frac, hn, hp)) = power_hover_meta {
                        obj.insert(String::from("hover_fraction_x"), serde_json::json!(frac));
                        obj.insert(String::from("hover_n"), serde_json::json!(hn));
                        obj.insert(String::from("hover_power"), serde_json::json!(hp));
                    }
                }
                payload
            }
            PendingLiveUiActionKind::TypeText { text, widget_id, submit } => {
                let Ok(win) = self.runtime.window(win_id) else {
                    Self::send_live_control_reply(
                        pending.req,
                        pending.request_id,
                        Err(curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::InternalError, "missing active window")),
                    );
                    return true;
                };
                control_bridge::format_type_text_result(win.app(), &text, widget_id.as_deref(), submit, &outcomes)
            }
            PendingLiveUiActionKind::PressKey { key_raw } => control_bridge::format_press_key_result(&key_raw, &outcomes),
            PendingLiveUiActionKind::SwitchTab { response_payload } => response_payload,
        };

        Self::send_live_control_reply(pending.req, pending.request_id, Ok(result_val));
        self.invoke_live_post_hook(post_hook, &pending.method, baseline, true);
        true
    }

    pub(crate) fn flush_deferred_live_requests(&mut self, ctx: &egui::Context, scroll_active_this_frame: bool) {
        if ctx.will_discard() {
            return;
        }
        let Some(stamp) = self.last_geometry_stamp.filter(|s| s.settled) else {
            return;
        };
        if !self.pending_synthetic_egui_batches.is_empty() {
            ctx.request_repaint();
            return;
        }
        if let Some(ref mut pending) = self.pending_live_action
            && pending.scroll_settle_budget > 0
            && scroll_active_this_frame
        {
            pending.scroll_settle_budget = pending.scroll_settle_budget.saturating_sub(1);
            ctx.request_repaint();
            return;
        }

        let mut post_hook = self.live_control.as_mut().and_then(|ctrl| ctrl.post_hook.take());
        let completed_pending = self.complete_pending_live_action(ctx, &mut post_hook);
        if completed_pending {
            ctx.request_repaint();
        }

        if self.deferred_live_requests.is_empty() {
            if let Some(ref mut ctrl) = self.live_control {
                ctrl.post_hook = post_hook;
            }
            return;
        }

        let queued = std::mem::take(&mut self.deferred_live_requests);
        let mut iter = queued.into_iter();
        let mut quit_requested = false;
        let mut needs_repaint = false;
        while let Some(deferred) = iter.next() {
            if deferred.req.evicted.as_deref().is_some_and(|flag| flag.load(Ordering::Acquire)) {
                continue;
            }
            if quit_requested {
                let _ = deferred.req.reply_tx.send(Err(String::from("desktop window is closing")));
                continue;
            }
            if !is_request_authorized(&deferred.req) {
                let res =
                    self.dispatch_single_live_request(&deferred.req.raw_bytes, &deferred.req.auth, deferred.req.conn_authenticated, &mut post_hook);
                let _ = deferred.req.reply_tx.send(res);
                continue;
            }
            let Some(parsed) = parse_control_request_from_bytes(&deferred.req.raw_bytes) else {
                let res =
                    self.dispatch_single_live_request(&deferred.req.raw_bytes, &deferred.req.auth, deferred.req.conn_authenticated, &mut post_hook);
                if res.as_ref().is_ok_and(|out| out.quit) {
                    quit_requested = true;
                }
                let _ = deferred.req.reply_tx.send(res);
                needs_repaint = true;
                continue;
            };

            if self.close_dialog_open && parsed.method == "ui.invoke_menu" {
                let _ = Self::send_live_engine_error(
                    deferred.req,
                    parsed.id,
                    curvebook_doc::ErrorCode::Conflict,
                    "cannot invoke menu command while unsaved changes dialog is open",
                );
                continue;
            }

            let dispatch = match parsed.method.as_str() {
                "ui.inspect" => {
                    let res = self.handle_live_ui_inspect(ctx, stamp, &parsed.params);
                    Self::send_live_control_reply(deferred.req, parsed.id, res);
                    LiveActionDispatch::ImmediateReply
                }
                "ui.screenshot" => {
                    let settled_bytes = self.prepare_settled_live_request_bytes(&deferred.req.raw_bytes, stamp);
                    let settled_params = parse_control_request_from_bytes(&settled_bytes).map_or(parsed.params, |req| req.params);
                    let res = self.handle_live_ui_screenshot(&parsed.id, stamp, &settled_params);
                    Self::send_live_control_reply(deferred.req, parsed.id, res);
                    LiveActionDispatch::ImmediateReply
                }
                "ui.pointer_gesture" => self.try_enqueue_live_pointer_gesture(ctx, deferred, parsed, &mut post_hook),
                "ui.type_text" => self.try_enqueue_live_type_text(ctx, deferred, parsed),
                "ui.press_key" => self.try_enqueue_live_press_key(ctx, deferred.req, parsed),
                "ui.switch_tab" => self.try_dispatch_live_switch_tab(deferred, parsed, &mut post_hook),
                _ => {
                    let res = self.dispatch_single_live_request(
                        &deferred.req.raw_bytes,
                        &deferred.req.auth,
                        deferred.req.conn_authenticated,
                        &mut post_hook,
                    );
                    if res.as_ref().is_ok_and(|out| out.quit) {
                        quit_requested = true;
                    }
                    let _ = deferred.req.reply_tx.send(res);
                    needs_repaint = true;
                    if !iter.as_slice().is_empty() { LiveActionDispatch::YieldFrame } else { LiveActionDispatch::ImmediateReply }
                }
            };

            match dispatch {
                LiveActionDispatch::ImmediateReply => {}
                LiveActionDispatch::EguiQueued | LiveActionDispatch::YieldFrame => {
                    self.deferred_live_requests.extend(iter);
                    ctx.request_repaint();
                    break;
                }
                LiveActionDispatch::NeedsScrollRetry(retry_req) => {
                    self.deferred_live_requests.push(retry_req);
                    self.deferred_live_requests.extend(iter);
                    ctx.request_repaint();
                    break;
                }
            }
        }
        if needs_repaint {
            ctx.request_repaint();
        }
        if let Some(ref mut ctrl) = self.live_control {
            ctrl.post_hook = post_hook;
        }
        if quit_requested {
            self.finish_live_quit(ctx);
        }
    }

    fn handle_live_ui_screenshot(
        &mut self,
        request_id: &serde_json::Value,
        stamp: GeometryStamp,
        params: &serde_json::Value,
    ) -> Result<serde_json::Value, curvebook_engine::EngineError> {
        use curvebook_doc::ErrorCode;
        use curvebook_engine::EngineError;

        let empty_map = serde_json::Map::new();
        let obj = match params {
            serde_json::Value::Null => &empty_map,
            serde_json::Value::Object(map) => map,
            _ => return Err(EngineError::with_code(ErrorCode::BadInput, "`ui.screenshot` params must be a JSON object")),
        };

        let region_raw = match obj.get("region").or_else(|| obj.get("target")) {
            None | Some(serde_json::Value::Null) => "full_window",
            Some(v) => v
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "`region`/`target` must be a non-empty string"))?,
        };
        let region = match region_raw.to_ascii_lowercase().as_str() {
            "full_window" | "full" | "window" | "workspace" | "viewport" => ScreenshotRegionTarget::FullWindow,
            "canvas" => ScreenshotRegionTarget::Canvas,
            "dialog" => ScreenshotRegionTarget::Dialog,
            other => {
                return Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported screenshot region `{other}`")));
            }
        };

        let parse_dim = |key: &str, default_val: u32| -> Result<u32, EngineError> {
            match obj.get(key) {
                None | Some(serde_json::Value::Null) => Ok(default_val),
                Some(v) => {
                    let n = v
                        .as_u64()
                        .and_then(|u| u32::try_from(u).ok())
                        .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("`{key}` must be a positive integer")))?;
                    if !(64..=4096).contains(&n) {
                        return Err(EngineError::with_code(ErrorCode::BadInput, format!("`{key}` must be in 64..=4096 (got {n})")));
                    }
                    Ok(n)
                }
            }
        };
        let width_px = parse_dim("width_px", stamp.physical_width_px.clamp_or_lo(64, 4096))?;
        let height_px = parse_dim("height_px", stamp.physical_height_px.clamp_or_lo(64, 4096))?;
        let dpi = if let Some(v) = obj.get("dpi").filter(|v| !v.is_null()) {
            let n = v
                .as_u64()
                .and_then(|u| u16::try_from(u).ok())
                .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "`dpi` must be an integer in 72..=600"))?;
            if !(72..=600).contains(&n) {
                return Err(EngineError::with_code(ErrorCode::BadInput, format!("`dpi` must be in 72..=600 (got {n})")));
            }
            n
        } else if let Some(v) = obj.get("scale_factor").filter(|v| !v.is_null()) {
            let sf = v
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "`scale_factor` must be a finite number"))?;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let computed = (96.0 * sf.clamp_or_lo(0.5, 6.0)).round().clamp_or_lo(72.0, 600.0) as u16;
            computed
        } else {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let computed = (96.0 * f64::from(stamp.scale_factor()).clamp_or_lo(0.5, 6.0)).round().clamp_or_lo(72.0, 600.0) as u16;
            computed
        };

        let raw_dest_path = match obj.get("path") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => {
                let s = v
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "`path` must be a non-empty string"))?;
                if s.contains('\0') {
                    return Err(EngineError::with_code(ErrorCode::BadInput, "`path` must not contain NUL bytes"));
                }
                Some(s.to_owned())
            }
        };

        let win_id = self.active_window_id();
        let win = self.runtime.window_mut(win_id).map_err(|e| EngineError::with_code(ErrorCode::InternalError, e))?;

        let validated_path = if let Some(raw) = raw_dest_path.as_deref() {
            let validated = win.app().session().validate_host_write_path(raw)?;
            if let Ok(meta) = std::fs::symlink_metadata(&validated)
                && (meta.file_type().is_symlink() || meta.is_dir())
            {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    format!("refusing to write screenshot to symlink or directory `{validated}`"),
                ));
            }
            Some(validated)
        } else {
            None
        };

        let (png, actual_w, actual_h) =
            win.app_mut().render_egui_shell_screenshot_png(RenderTargetSpec { width_px, height_px, dpi }, region).map_err(|err| {
                let msg = err.to_string();
                if msg.contains("no modal dialog") || msg.contains("unavailable") {
                    EngineError::with_code(ErrorCode::Conflict, msg)
                } else {
                    EngineError::with_code(ErrorCode::BadInput, msg)
                }
            })?;

        let final_payload = finalize_live_screenshot_payload_with_limit(
            request_id,
            region_raw,
            actual_w,
            actual_h,
            dpi,
            &png,
            validated_path.as_deref(),
            MAX_CONTROL_LINE_BYTES,
        )?;

        if let Some(ref dest) = validated_path {
            win.app().session().write_host_file_atomic(dest, &png)?;
        }

        Ok(final_payload)
    }

    fn handle_live_ui_inspect(
        &self,
        ctx: &egui::Context,
        stamp: GeometryStamp,
        params: &serde_json::Value,
    ) -> Result<serde_json::Value, curvebook_engine::EngineError> {
        let mut parsed_params = control_bridge::parse_inspect_params(params)?;
        if params.get("metrics").is_none() && params.get("viewport").is_none() {
            let scale = f64::from(stamp.scale_factor());
            let logical_w = (f64::from(stamp.physical_width_px) / scale).max(160.0);
            let logical_h = (f64::from(stamp.physical_height_px) / scale).max(120.0);
            parsed_params.metrics = curvebook_ui_egui::interaction::ViewportMetrics::new(logical_w, logical_h, scale);
        }
        let win = self
            .runtime
            .window(self.active_window_id())
            .map_err(|e| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::InternalError, e))?;
        let focused_egui_id = ctx.memory(|m| m.focused());
        let snap = control_bridge::build_live_ui_tree_snapshot(control_bridge::LiveInspectSnapshotInput {
            app: win.app(),
            views: &win.app().egui_views,
            meta: &self.inspect_meta,
            focused_egui_id,
            host_close_dialog_open: self.close_dialog_open,
            scope: parsed_params.scope,
            include_bounds: parsed_params.include_bounds,
            metrics: parsed_params.metrics,
        });
        serde_json::to_value(snap).map_err(|e| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::InternalError, e.to_string()))
    }

    fn try_enqueue_live_pointer_gesture(
        &mut self,
        _ctx: &egui::Context,
        mut deferred: DeferredLiveRequest,
        parsed: ControlRequest,
        post_hook: &mut Option<LiveControlPostHook>,
    ) -> LiveActionDispatch {
        let params = &parsed.params;
        let target = match control_bridge::parse_pointer_gesture_params(params, if params.get("delta_x").is_none() { -120.0 } else { 0.0 }) {
            Ok(p) => p,
            Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
        };

        let win_id = self.active_window_id();
        let is_human_path_only = self.runtime.window(win_id).is_ok_and(|w| w.app().is_human_path_only());
        if is_human_path_only && (target.widget_id.is_some() || target.to_widget_id.is_some()) {
            return Self::send_live_engine_err_val(
                deferred.req,
                parsed.id,
                curvebook_engine::EngineError::with_code(
                    curvebook_doc::ErrorCode::Conflict,
                    "direct `ui.pointer_gesture(widget_id)` is blocked in human-path-only mode",
                )
                .with_details(serde_json::json!({ "code": "human_path_only_policy" })),
            );
        }

        if let Some(wid) = target.widget_id
            && target.explicit_xy.is_none()
            && !wid.starts_with("formula_bar.open_col.")
            && !wid.starts_with("canvas.point.")
            && control_bridge::resolve_widget_rect_in_meta(&self.inspect_meta, wid).is_none()
            && !deferred.scroll_attempted
            && let Ok(win) = self.runtime.window_mut(win_id)
            && control_bridge::ensure_widget_scrolled_into_view_state(win.app_mut(), target.metrics, wid)
        {
            deferred.scroll_attempted = true;
            return LiveActionDispatch::NeedsScrollRetry(deferred);
        }

        if let Some(wid) = target.widget_id
            && let Some(col_str) = wid.strip_prefix("formula_bar.open_col.")
            && let Ok(col) = col_str.parse::<usize>()
        {
            return self.try_open_live_formula_bar(deferred.req, parsed.id, wid, col, &target, post_hook);
        }

        let mut power_hover_meta: Option<(f64, Option<f64>, Option<f64>)> = None;
        let pos = if target.widget_id == Some("power.curve_hover") {
            let Ok(win) = self.runtime.window_mut(win_id) else {
                return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
            };
            match control_bridge::resolve_power_curve_hover_target(win.app_mut(), &self.inspect_meta, params) {
                Ok(hover) => {
                    power_hover_meta = Some((hover.fraction_x, hover.hovered_pair.map(|(n, _)| n), hover.hovered_pair.map(|(_, p)| p)));
                    hover.pos
                }
                Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
            }
        } else if let Some((x, y)) = target.explicit_xy {
            #[allow(clippy::cast_possible_truncation)]
            egui::pos2(x as f32, y as f32)
        } else if let Some(wid) = target.widget_id {
            let Ok(win) = self.runtime.window(win_id) else {
                return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
            };
            match control_bridge::resolve_widget_center_in_meta(win.app(), &self.inspect_meta, target.metrics, wid) {
                Ok((center, enabled, reason)) => {
                    if !enabled && !matches!(target.kind.as_str(), "hover" | "move") {
                        let msg = reason.unwrap_or_else(|| format!("widget `{wid}` is disabled"));
                        return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::Conflict, msg);
                    }
                    center
                }
                Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
            }
        } else {
            return Self::send_live_engine_error(
                deferred.req,
                parsed.id,
                curvebook_doc::ErrorCode::BadInput,
                "ui.pointer_gesture requires either `widget_id` or finite `x`/`y` coordinates",
            );
        };

        if !pos.x.is_finite() || !pos.y.is_finite() {
            return Self::send_live_engine_error(
                deferred.req,
                parsed.id,
                curvebook_doc::ErrorCode::BadInput,
                "resolved pointer coordinates must be finite",
            );
        }

        let end_pos = if target.kind == "drag" {
            if let Some((tx, ty)) = target.to_xy {
                #[allow(clippy::cast_possible_truncation)]
                Some(egui::pos2(tx as f32, ty as f32))
            } else if let Some(to_wid) = target.to_widget_id {
                let Ok(win) = self.runtime.window(win_id) else {
                    return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
                };
                match control_bridge::resolve_widget_center_in_meta(win.app(), &self.inspect_meta, target.metrics, to_wid) {
                    Ok((center, _, _)) => Some(center),
                    Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
                }
            } else {
                None
            }
        } else {
            None
        };

        if let Ok(win) = self.runtime.window_mut(win_id) {
            let tracked = end_pos.unwrap_or(pos);
            win.app_mut().interaction.last_logical_pos = Some([f64::from(tracked.x), f64::from(tracked.y)]);
        }

        let batches = control_bridge::build_pointer_gesture_batches(&target, pos, end_pos);
        let is_right_click_coords = target.kind == "right_click" && target.widget_id.is_none();
        let widget_id = target.widget_id.map(str::to_owned);
        let action = target.kind;
        self.begin_pending_live_action(
            deferred.req,
            parsed.id,
            &parsed.method,
            PendingLiveUiActionKind::PointerGesture { action, widget_id, pos, power_hover_meta, is_right_click_coords },
            batches,
        )
    }

    fn is_live_modal_backdrop_active(&self, win_id: crate::desktop_host::DesktopWindowId) -> bool {
        self.close_dialog_open
            || self.runtime.window(win_id).ok().is_some_and(|w| {
                control_bridge::HybridCoexistenceArbiter::evaluate_with_views(w.app(), &w.app().egui_views, self.close_dialog_open)
                    .modal_backdrop_active
            })
    }

    fn try_open_live_formula_bar(
        &mut self,
        req: LiveControlRequest,
        request_id: serde_json::Value,
        wid: &str,
        col: usize,
        target: &control_bridge::ParsedPointerGestureParams<'_>,
        post_hook: &mut Option<LiveControlPostHook>,
    ) -> LiveActionDispatch {
        let win_id = self.active_window_id();
        if self.is_live_modal_backdrop_active(win_id) {
            return Self::send_live_engine_error(
                req,
                request_id,
                curvebook_doc::ErrorCode::Conflict,
                format!("cannot interact with `{wid}` while a modal dialog is open"),
            );
        }
        let baseline = self.capture_mutation_baseline();
        let badge_wid = format!("mv_formula.role_badge.{col}");
        if let Some(entry) = control_bridge::resolve_widget_rect_in_meta(&self.inspect_meta, &badge_wid)
            && !entry.enabled
        {
            let msg = entry.disabled_reason.clone().unwrap_or_else(|| format!("widget `{wid}` is disabled"));
            return Self::send_live_engine_error(req, request_id, curvebook_doc::ErrorCode::Conflict, msg);
        }
        let Ok(win) = self.runtime.window_mut(win_id) else {
            return Self::send_live_engine_error(req, request_id, curvebook_doc::ErrorCode::InternalError, "missing active window");
        };
        let active = match win.run_direct_live_ui_action(|app| {
            if !app.grid.formula_bar.active {
                curvebook_ui_egui::dispatch_ui_command(app, "ui.table.openFormulaBar", &serde_json::json!({ "col": col }))
                    .map_err(|err| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::Conflict, err))?;
            }
            Ok(app.grid.formula_bar.active)
        }) {
            Ok(active) => active,
            Err(err) => {
                self.invoke_live_post_hook(post_hook, "ui.pointer_gesture", baseline, false);
                return Self::send_live_engine_err_val(req, request_id, err);
            }
        };
        Self::send_live_control_reply(
            req,
            request_id,
            Ok(serde_json::json!({
                "handled": true,
                "kind": target.kind,
                "action": target.kind,
                "widget_id": wid,
                "formula_bar_active": active,
                "egui_dispatched": true,
            })),
        );
        self.invoke_live_post_hook(post_hook, "ui.pointer_gesture", baseline, true);
        LiveActionDispatch::YieldFrame
    }

    fn try_enqueue_live_type_text(&mut self, ctx: &egui::Context, mut deferred: DeferredLiveRequest, parsed: ControlRequest) -> LiveActionDispatch {
        let type_params = match control_bridge::parse_type_text_params(&parsed.params) {
            Ok(p) => p,
            Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
        };
        let text = type_params.text.to_owned();
        let clear_param = type_params.clear_param;
        let submit = type_params.submit;
        let widget_id = type_params.widget_id.map(str::to_owned);
        let metrics = type_params.metrics;

        let win_id = self.active_window_id();
        let egui_wants_kb = ctx.egui_wants_keyboard_input();
        let focused_egui_id = ctx.memory(|m| m.focused());
        let live_focus_wid: Option<String> = focused_egui_id
            .and_then(|eid| self.inspect_meta.find_by_egui_id(eid))
            .map(|e| e.widget_id.clone())
            .or_else(|| self.runtime.window(win_id).ok().and_then(|w| w.app().focus_widget_id.clone()));

        let is_human_path_only = self.runtime.window(win_id).is_ok_and(|w| w.app().is_human_path_only());
        if is_human_path_only
            && let Some(ref wid) = widget_id
            && live_focus_wid.as_deref() != Some(wid.as_str())
        {
            return Self::send_live_engine_err_val(
                deferred.req,
                parsed.id,
                curvebook_engine::EngineError::with_code(
                    curvebook_doc::ErrorCode::Conflict,
                    format!("focus-jumping `ui.type_text(widget_id = {wid})` is blocked in human-path-only mode"),
                )
                .with_details(serde_json::json!({ "code": "human_path_only_policy" })),
            );
        }

        if let Some(ref wid) = widget_id
            && !is_human_path_only
            && control_bridge::resolve_widget_rect_in_meta(&self.inspect_meta, wid).is_none()
            && !deferred.scroll_attempted
            && let Ok(win) = self.runtime.window_mut(win_id)
            && control_bridge::ensure_widget_scrolled_into_view_state(win.app_mut(), metrics, wid)
        {
            deferred.scroll_attempted = true;
            return LiveActionDispatch::NeedsScrollRetry(deferred);
        }

        let modal_backdrop_active = self.runtime.window(win_id).ok().is_some_and(|w| {
            control_bridge::HybridCoexistenceArbiter::evaluate_with_views(w.app(), &w.app().egui_views, self.close_dialog_open).modal_backdrop_active
        });

        let mut click_prefix_batches: Vec<Vec<egui::Event>> = Vec::new();
        if let Some(ref wid) = widget_id {
            if is_human_path_only {
                if let Ok(win) = self.runtime.window(win_id)
                    && let Some(pos) = control_bridge::find_non_grid_textbox_focus_center(win.app(), &self.inspect_meta, metrics, egui_wants_kb)
                {
                    click_prefix_batches.extend(control_bridge::click_pos_batches(pos, egui::PointerButton::Primary, egui::Modifiers::NONE));
                    click_prefix_batches.push(Vec::new());
                }
            } else {
                let Ok(win) = self.runtime.window(win_id) else {
                    return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
                };
                let already_selected_grid_cell =
                    control_bridge::is_grid_cell_widget_selected_without_inline_edit(win.app(), wid) && !egui_wants_kb && !modal_backdrop_active;
                if !already_selected_grid_cell {
                    match control_bridge::resolve_widget_center_in_meta(win.app(), &self.inspect_meta, metrics, wid) {
                        Ok((pos, enabled, reason)) => {
                            if !enabled {
                                let msg = reason.unwrap_or_else(|| format!("widget `{wid}` is disabled"));
                                return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::Conflict, msg);
                            }
                            click_prefix_batches.extend(control_bridge::click_pos_batches(pos, egui::PointerButton::Primary, egui::Modifiers::NONE));
                            click_prefix_batches.push(Vec::new());
                        }
                        Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
                    }
                }
            }
        } else if let Ok(win) = self.runtime.window(win_id)
            && let Some(pos) = control_bridge::find_non_grid_textbox_focus_center(win.app(), &self.inspect_meta, metrics, egui_wants_kb)
        {
            click_prefix_batches.extend(control_bridge::click_pos_batches(pos, egui::PointerButton::Primary, egui::Modifiers::NONE));
            click_prefix_batches.push(Vec::new());
        }

        let Ok(win) = self.runtime.window_mut(win_id) else {
            return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
        };
        let (is_x_cell_target, is_y_cell_target) = match control_bridge::prepare_grid_type_text_target(
            win.app_mut(),
            widget_id.as_deref(),
            live_focus_wid.as_deref(),
            modal_backdrop_active,
            egui_wants_kb,
        ) {
            Ok(pair) => pair,
            Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
        };
        let clear_first = clear_param.unwrap_or_else(|| widget_id.is_some() && !(is_x_cell_target || is_y_cell_target));
        let inline_open = win.app().egui_views.column_grid.inline_edit.is_some();
        let mut batches = click_prefix_batches;
        batches.extend(control_bridge::build_type_text_batches(&text, clear_first, submit, is_x_cell_target, is_y_cell_target, inline_open));
        self.begin_pending_live_action(
            deferred.req,
            parsed.id,
            &parsed.method,
            PendingLiveUiActionKind::TypeText { text, widget_id, submit },
            batches,
        )
    }

    fn try_enqueue_live_press_key(&mut self, ctx: &egui::Context, req: LiveControlRequest, parsed: ControlRequest) -> LiveActionDispatch {
        let key_params = match control_bridge::parse_press_key_params(&parsed.params) {
            Ok(p) => p,
            Err(err) => return Self::send_live_engine_err_val(req, parsed.id, err),
        };
        let key_raw = key_params.key_raw.to_owned();
        let mut batches = Vec::new();
        let win_id = self.active_window_id();
        if let Ok(win) = self.runtime.window(win_id)
            && let Some(pos) =
                control_bridge::find_non_grid_textbox_focus_center(win.app(), &self.inspect_meta, key_params.metrics, ctx.egui_wants_keyboard_input())
        {
            batches.extend(control_bridge::click_pos_batches(pos, egui::PointerButton::Primary, egui::Modifiers::NONE));
            batches.push(Vec::new());
        }
        batches.extend(control_bridge::build_press_key_batches(key_params.key, key_params.modifiers, key_params.repeat));
        self.begin_pending_live_action(req, parsed.id, &parsed.method, PendingLiveUiActionKind::PressKey { key_raw }, batches)
    }

    fn try_dispatch_live_switch_tab(
        &mut self,
        deferred: DeferredLiveRequest,
        parsed: ControlRequest,
        post_hook: &mut Option<LiveControlPostHook>,
    ) -> LiveActionDispatch {
        let win_id = self.active_window_id();
        if self.runtime.window(win_id).is_ok_and(|w| w.app().is_human_path_only()) {
            return Self::send_live_engine_err_val(
                deferred.req,
                parsed.id,
                curvebook_engine::EngineError::with_code(
                    curvebook_doc::ErrorCode::Conflict,
                    "direct `ui.switch_tab` is blocked in human-path-only mode",
                )
                .with_details(serde_json::json!({ "code": "human_path_only_policy" })),
            );
        }
        let (normalized_params, numeric_tab_index) = match control_bridge::normalize_indexed_switch_tab_params(&parsed.params) {
            Ok(pair) => pair,
            Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
        };
        let tab_params = match control_bridge::parse_switch_tab_params(&normalized_params) {
            Ok(p) => p,
            Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
        };
        if self.close_dialog_open {
            return Self::send_live_engine_error(
                deferred.req,
                parsed.id,
                curvebook_doc::ErrorCode::Conflict,
                "cannot switch tab while unsaved changes dialog is open",
            );
        }
        let modal_backdrop_active = self.is_live_modal_backdrop_active(win_id);
        if modal_backdrop_active && matches!(tab_params.target, control_bridge::ParsedSwitchTabTarget::Sheet(_)) {
            return Self::send_live_engine_error(
                deferred.req,
                parsed.id,
                curvebook_doc::ErrorCode::Conflict,
                "cannot switch sheet while a modal dialog is open",
            );
        }
        let baseline = self.capture_mutation_baseline();

        if matches!(tab_params.target, control_bridge::ParsedSwitchTabTarget::Sheet(_))
            && let Ok(win) = self.runtime.window_mut(win_id)
            && win.app().inline_editor.active
            && let Err(err) = win.run_direct_live_mutation("ui.switch_tab", |app| {
                control_bridge::commit_active_grid_inline_edit(app);
                Ok(())
            })
        {
            self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, false);
            return Self::send_live_engine_err_val(deferred.req, parsed.id, err);
        }

        if let control_bridge::ParsedSwitchTabTarget::Tab(tab_id) = tab_params.target {
            let pw_res = self
                .runtime
                .window_mut(win_id)
                .ok()
                .filter(|win| matches!(win.app().canvas_dialogs.active_dialog, curvebook_ui_egui::ActiveDialog::PowerAndSampleSize))
                .map(|win| win.run_direct_live_ui_action(|app| control_bridge::try_switch_power_wizard_stage(app, tab_id)));
            match pw_res {
                Some(Ok(Some(res_json))) => {
                    Self::send_live_control_reply(deferred.req, parsed.id, Ok(res_json));
                    self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, true);
                    return LiveActionDispatch::YieldFrame;
                }
                Some(Err(err)) => {
                    self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, false);
                    return Self::send_live_engine_err_val(deferred.req, parsed.id, err);
                }
                _ => {}
            }
        }

        if let Some(entry) = control_bridge::find_switch_tab_widget_in_meta(&self.inspect_meta, &tab_params.target)
            .or_else(|| numeric_tab_index.and_then(|idx| control_bridge::find_indexed_tab_widget_in_meta(&self.inspect_meta, idx)))
        {
            if !entry.enabled {
                let tab_label = match tab_params.target {
                    control_bridge::ParsedSwitchTabTarget::Sheet(s) => s,
                    control_bridge::ParsedSwitchTabTarget::Tab(t) => t,
                };
                let msg = entry.disabled_reason.clone().unwrap_or_else(|| format!("tab `{tab_label}` is disabled"));
                return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::Conflict, msg);
            }
            if modal_backdrop_active
                && (entry.widget_id.starts_with("result.tab.")
                    || entry.widget_id.starts_with("nav.sheet.")
                    || entry.widget_id.starts_with("studio.tab.")
                    || entry.widget_id.starts_with("inspector.tab."))
            {
                return Self::send_live_engine_error(
                    deferred.req,
                    parsed.id,
                    curvebook_doc::ErrorCode::Conflict,
                    format!("cannot switch background tab `{}` while a modal dialog is open", entry.widget_id),
                );
            }
            let pos = entry.clipped_rect.center();
            let wid = entry.widget_id.clone();
            let response_payload = match tab_params.target {
                control_bridge::ParsedSwitchTabTarget::Sheet(sheet_id) => {
                    serde_json::json!({ "switched": true, "sheet_id": sheet_id, "widget_id": wid })
                }
                control_bridge::ParsedSwitchTabTarget::Tab(tab_id) => {
                    let resolved_tab_id = wid
                        .strip_prefix("result.tab.")
                        .or_else(|| wid.strip_prefix("edit.tab."))
                        .or_else(|| wid.strip_prefix("fit.tab."))
                        .filter(|s| !s.is_empty())
                        .unwrap_or(tab_id);
                    serde_json::json!({ "switched": true, "tab_id": resolved_tab_id, "widget_id": wid })
                }
            };
            let batches = control_bridge::click_pos_batches(pos, egui::PointerButton::Primary, egui::Modifiers::NONE);
            return self.begin_pending_live_action(
                deferred.req,
                parsed.id,
                &parsed.method,
                PendingLiveUiActionKind::SwitchTab { response_payload },
                batches,
            );
        }

        if modal_backdrop_active {
            return Self::send_live_engine_error(
                deferred.req,
                parsed.id,
                curvebook_doc::ErrorCode::Conflict,
                "cannot switch tab while a modal dialog is open",
            );
        }

        let Ok(win) = self.runtime.window_mut(win_id) else {
            return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
        };
        // Support 0-based numeric tab indices on active `ResultSheet` sub-tabs (`AUD-13-11`).
        if let Some(idx) = numeric_tab_index
            && let Some(rs_id) = win.app().document().active_sheet_id.clone()
            && let Some(tab_id) = win.app().document().result_sheet(&rs_id).and_then(|rs| rs.tabs.get(idx)).map(|t| t.id.clone())
        {
            match win.run_direct_live_ui_action(|app| {
                app.canvas_dialogs.result_view.active_tab_index = idx;
                Ok(())
            }) {
                Ok(()) => {
                    let out = serde_json::json!({
                        "switched": true,
                        "tab_id": tab_id,
                        "tab_index": idx,
                        "widget_id": format!("result.tab.{tab_id}"),
                    });
                    Self::send_live_control_reply(deferred.req, parsed.id, Ok(out));
                    self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, true);
                    return LiveActionDispatch::YieldFrame;
                }
                Err(err) => {
                    self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, false);
                    return Self::send_live_engine_err_val(deferred.req, parsed.id, err);
                }
            }
        }
        match win.run_direct_live_mutation("ui.switch_tab", |app| control_bridge::execute_switch_tab_fallback(app, &tab_params.target)) {
            Ok(out) => {
                Self::send_live_control_reply(deferred.req, parsed.id, Ok(out));
                self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, true);
                LiveActionDispatch::YieldFrame
            }
            Err(err) => {
                self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, false);
                Self::send_live_engine_err_val(deferred.req, parsed.id, err)
            }
        }
    }

    fn prepare_settled_live_request_bytes(&self, raw_bytes: &[u8], stamp: GeometryStamp) -> Vec<u8> {
        // Mutate the raw JSON Value in place so per-request `"token"` and all top-level envelope
        // fields are preserved verbatim (`AUD-06-03`).
        let Ok(text) = std::str::from_utf8(raw_bytes) else {
            return raw_bytes.to_vec();
        };
        let Ok(mut val) = serde_json::from_str::<serde_json::Value>(text.trim()) else {
            return raw_bytes.to_vec();
        };
        let Some(obj) = val.as_object_mut() else {
            return raw_bytes.to_vec();
        };
        let method = obj.get("method").or_else(|| obj.get("op")).and_then(serde_json::Value::as_str).map(str::trim);
        if method != Some("ui.screenshot") {
            return raw_bytes.to_vec();
        }
        let scale = f64::from(stamp.scale_factor());
        let mut updated = false;
        let params_entry = obj.entry(String::from("params")).or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if let Some(map) = ensure_params_object(params_entry) {
            if !map.contains_key("width_px") {
                map.insert(String::from("width_px"), serde_json::json!(stamp.physical_width_px.clamp_or_lo(64, 4096)));
                updated = true;
            }
            if !map.contains_key("height_px") {
                map.insert(String::from("height_px"), serde_json::json!(stamp.physical_height_px.clamp_or_lo(64, 4096)));
                updated = true;
            }
            let has_dpi = map.get("dpi").is_some_and(|v| !v.is_null());
            let has_scale = map.get("scale_factor").is_some_and(|v| !v.is_null());
            if !has_dpi && !has_scale {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let dpi = (scale * 96.0).round().clamp_or_lo(72.0, 600.0) as u16;
                map.insert(String::from("dpi"), serde_json::json!(dpi));
                updated = true;
            }
        }
        if !updated {
            return raw_bytes.to_vec();
        }
        serde_json::to_vec(&val).map_or_else(
            |_| raw_bytes.to_vec(),
            |mut bytes| {
                bytes.push(b'\n');
                bytes
            },
        )
    }

    pub(crate) fn fail_deferred_live_requests(&mut self, reason: &str) {
        if let Some(pending) = self.pending_live_action.take() {
            let _ = pending.req.reply_tx.send(Err(String::from(reason)));
        }
        for deferred in self.deferred_live_requests.drain(..) {
            let _ = deferred.req.reply_tx.send(Err(String::from(reason)));
        }
    }

    pub(crate) fn drain_pending_control_on_exit(&mut self) {
        self.fail_deferred_live_requests("desktop window is closing");
        let Some(ctrl) = self.live_control.take() else {
            return;
        };
        ctrl.shutdown.store(true, Ordering::Release);
        while let Ok(req) = ctrl.request_rx.try_recv() {
            let _ = req.reply_tx.send(Err(String::from("desktop window is closing")));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::io::{self, BufRead, BufReader, BufWriter, Cursor, ErrorKind, Read, Write};
    use std::net::{Shutdown, SocketAddr, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use curvebook_ui_egui::{ControlAuth, UiApp, bind_control_tcp_listener, serve_control_listener};
    use serde_json::{Value, json};

    use super::{
        LiveControlBridge, LiveReadStatus, MAX_CONCURRENT_CONTROL_CLIENTS, MAX_PRE_AUTH_CONTROL_LINE_BYTES, read_bounded_control_line_with_deadlines,
        serve_live_control_io, spawn_live_control_accept_loop_with_reject, write_busy_control_error,
    };
    use crate::desktop_host::LiveControlFrameOutput;

    fn probe_loopback_listener() -> Result<Option<(std::net::TcpListener, SocketAddr)>, Box<dyn std::error::Error>> {
        let listener = match bind_control_tcp_listener(SocketAddr::from(([127, 0, 0, 1], 0))) {
            Err(err) if err.kind() == ErrorKind::PermissionDenied => return Ok(None),
            other => other?,
        };
        let addr = listener.local_addr()?;
        match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
            Ok(probe) => {
                drop(probe);
                let _ = listener.accept();
                Ok(Some((listener, addr)))
            }
            Err(err) if matches!(err.kind(), ErrorKind::PermissionDenied | ErrorKind::TimedOut) => Ok(None),
            Err(err) => Err(Box::new(err)),
        }
    }

    #[test]
    fn rv10_32_idle_clients_plus_33rd_rejects_without_blocking_and_34th_succeeds_after_slot_release() -> Result<(), Box<dyn std::error::Error>> {
        let auth = ControlAuth::from_token("rv10-slot-secret")?;
        let (bridge, channel) = LiveControlBridge::new(auth.clone());

        // Channel-driven synthetic streams prove exact 32-slot concurrency without requiring OS sockets.
        let (accept_tx, accept_rx) = mpsc::channel::<mpsc::Receiver<u8>>();
        let rejected_count = Arc::new(AtomicUsize::new(0));
        let rejected_bg = Arc::clone(&rejected_count);
        let served_count = Arc::new(AtomicUsize::new(0));
        let served_bg = Arc::clone(&served_count);

        let mut guard = spawn_live_control_accept_loop_with_reject(
            bridge.clone(),
            move || match accept_rx.recv_timeout(Duration::from_millis(10)) {
                Ok(client_rx) => Ok(client_rx),
                Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(ErrorKind::WouldBlock, "idle")),
                Err(mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::new(ErrorKind::WouldBlock, "closed")),
            },
            move |client_rx: mpsc::Receiver<u8>, client_bridge: &LiveControlBridge| {
                if !super::promote_current_live_control_slot() {
                    return Ok(());
                }
                served_bg.fetch_add(1, Ordering::AcqRel);
                while !client_bridge.is_shutdown() {
                    match client_rx.recv_timeout(Duration::from_millis(20)) {
                        Ok(_) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                Ok(())
            },
            move |_excess_rx| {
                rejected_bg.fetch_add(1, Ordering::AcqRel);
            },
        )?;

        let mut idle_senders = Vec::with_capacity(MAX_CONCURRENT_CONTROL_CLIENTS);
        let wait_deadline = Instant::now() + Duration::from_secs(5);
        for expected in 1..=MAX_CONCURRENT_CONTROL_CLIENTS {
            let (tx, rx) = mpsc::channel::<u8>();
            accept_tx.send(rx)?;
            idle_senders.push(tx);
            // Wait for this synthetic client to promote out of the 16-slot pre-auth pool
            // before enqueueing more, so the accept loop never evicts unpromoted test slots.
            while served_count.load(Ordering::Acquire) < expected && Instant::now() < wait_deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(served_count.load(Ordering::Acquire), MAX_CONCURRENT_CONTROL_CLIENTS);

        // 33rd connection arrives while all 32 slots are idle: must be rejected immediately (never served inline!).
        let (_tx33, rx33) = mpsc::channel::<u8>();
        accept_tx.send(rx33)?;
        let rej_deadline = Instant::now() + Duration::from_millis(500);
        while rejected_count.load(Ordering::Acquire) == 0 && Instant::now() < rej_deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(rejected_count.load(Ordering::Acquire), 1, "33rd client must be rejected immediately without blocking accept loop");
        assert_eq!(served_count.load(Ordering::Acquire), MAX_CONCURRENT_CONTROL_CLIENTS);

        // Drop 1 idle slot -> 34th connection must immediately acquire the freed slot and be served.
        drop(idle_senders.pop());
        std::thread::sleep(Duration::from_millis(40));
        let (tx34, rx34) = mpsc::channel::<u8>();
        accept_tx.send(rx34)?;
        let slot_deadline = Instant::now() + Duration::from_secs(1);
        while served_count.load(Ordering::Acquire) < MAX_CONCURRENT_CONTROL_CLIENTS + 1 && Instant::now() < slot_deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(served_count.load(Ordering::Acquire), MAX_CONCURRENT_CONTROL_CLIENTS + 1, "closing 1 slot must let next client succeed");

        let _ = tx34.send(1);
        drop(idle_senders);
        drop(channel);
        guard.stop();

        // Also run over real loopback TCP sockets whenever permitted by the execution environment.
        let Some((listener, addr)) = probe_loopback_listener()? else {
            return Ok(());
        };
        listener.set_nonblocking(true)?;
        let (tcp_bridge, tcp_channel) = LiveControlBridge::new(auth.clone());
        let responder = std::thread::spawn(move || {
            while !tcp_channel.shutdown.load(Ordering::Acquire) {
                if let Ok(req) = tcp_channel.request_rx.recv_timeout(Duration::from_millis(20)) {
                    let body = b"{\"id\":\"ok\",\"ok\":true,\"result\":{\"pong\":true},\"error\":null}\n".to_vec();
                    let _ = req.reply_tx.send(Ok(LiveControlFrameOutput {
                        response_bytes: body,
                        quit: false,
                        close_connection: false,
                        auth_succeeded: Some(true),
                    }));
                }
            }
        });
        let mut tcp_guard = spawn_live_control_accept_loop_with_reject(
            tcp_bridge.clone(),
            move || listener.accept().map(|(s, _)| s),
            |mut s: TcpStream, b: &LiveControlBridge| {
                s.set_nonblocking(false)?;
                s.set_read_timeout(Some(Duration::from_millis(100)))?;
                s.set_write_timeout(Some(Duration::from_secs(2)))?;
                let mut reader = BufReader::new(s.try_clone()?);
                serve_live_control_io(&mut reader, &mut s, b, |_| {})
            },
            |mut busy: TcpStream| {
                let _ = busy.set_nonblocking(false);
                let _ = busy.set_write_timeout(Some(Duration::from_millis(50)));
                write_busy_control_error(&mut busy);
                let _ = busy.shutdown(Shutdown::Both);
            },
        )?;

        let mut tcp_authed = Vec::with_capacity(MAX_CONCURRENT_CONTROL_CLIENTS);
        let auth_line = format!("{{\"id\":\"auth\",\"method\":\"auth\",\"params\":{{\"token\":\"{}\"}}}}\n", auth.as_str());
        for _ in 0..MAX_CONCURRENT_CONTROL_CLIENTS {
            let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
            s.set_read_timeout(Some(Duration::from_secs(2)))?;
            s.write_all(auth_line.as_bytes())?;
            s.flush()?;
            let mut r = BufReader::new(s.try_clone()?);
            let mut reply = String::new();
            r.read_line(&mut reply)?;
            let parsed: Value = serde_json::from_str(&reply)?;
            assert_eq!(parsed["ok"], json!(true));
            tcp_authed.push(s);
        }
        std::thread::sleep(Duration::from_millis(40));

        // 33rd TCP connection arrives while all 32 authenticated slots are occupied: immediate busy error.
        let busy_conn = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
        busy_conn.set_read_timeout(Some(Duration::from_millis(500)))?;
        let mut busy_line = String::new();
        let _ = BufReader::new(busy_conn).read_line(&mut busy_line)?;
        if !busy_line.is_empty() {
            let busy_json: Value = serde_json::from_str(&busy_line)?;
            assert_eq!(busy_json["ok"], json!(false));
            assert!(busy_json["error"].as_str().is_some_and(|m| m.contains("busy")));
        }

        // Closing 1 authenticated TCP slot immediately lets a legitimate client succeed.
        drop(tcp_authed.pop());
        std::thread::sleep(Duration::from_millis(80));
        let legit = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
        legit.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut legit_r = BufReader::new(legit.try_clone()?);
        let mut legit_w = BufWriter::new(legit);
        legit_w.write_all(format!("{{\"id\":\"ok\",\"method\":\"ping\",\"token\":\"{}\"}}\n", auth.as_str()).as_bytes())?;
        legit_w.flush()?;
        let mut legit_reply = String::new();
        legit_r.read_line(&mut legit_reply)?;
        let legit_json: Value = serde_json::from_str(&legit_reply)?;
        assert_eq!(legit_json["ok"], json!(true));

        drop(tcp_authed);
        tcp_bridge.signal_shutdown();
        tcp_guard.stop();
        let _ = responder.join();
        Ok(())
    }

    #[test]
    fn rv11_accept_loop_continues_past_transient_and_fd_exhaustion_errors() -> Result<(), Box<dyn std::error::Error>> {
        let auth = ControlAuth::from_token("rv11-transient-secret")?;
        let (bridge, _channel) = LiveControlBridge::new(auth);

        let mut events: VecDeque<io::Result<usize>> = VecDeque::from(vec![
            Err(io::Error::new(ErrorKind::WouldBlock, "would block")),
            Err(io::Error::new(ErrorKind::Interrupted, "EINTR")),
            Err(io::Error::new(ErrorKind::ConnectionAborted, "ECONNABORTED")),
            Err(io::Error::new(ErrorKind::ConnectionReset, "ECONNRESET")),
            Err(io::Error::new(ErrorKind::TimedOut, "ETIMEDOUT")),
            Err(io::Error::from_raw_os_error(24)), // EMFILE on Unix
            Err(io::Error::other("simulated ENFILE fd exhaustion")),
            Ok(99usize),
        ]);

        let accepted_stream_id = Arc::new(AtomicUsize::new(0));
        let accepted_bg = Arc::clone(&accepted_stream_id);
        let mut guard = super::spawn_live_control_accept_loop(
            bridge.clone(),
            move || events.pop_front().unwrap_or_else(|| Err(io::Error::new(ErrorKind::WouldBlock, "done"))),
            move |stream_id: usize, b: &LiveControlBridge| {
                accepted_bg.store(stream_id, Ordering::Release);
                b.signal_shutdown();
                Ok(())
            },
        )?;

        let deadline = Instant::now() + Duration::from_secs(2);
        while accepted_stream_id.load(Ordering::Acquire) != 99 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(accepted_stream_id.load(Ordering::Acquire), 99, "accept loop must survive all transient errors and serve subsequent stream");
        guard.stop();
        Ok(())
    }

    struct TrickleReader {
        delay: Duration,
        byte: [u8; 1],
    }

    impl Read for TrickleReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(self.delay);
            if let Some(slot) = buf.first_mut() {
                *slot = b'a';
                Ok(1)
            } else {
                Ok(0)
            }
        }
    }

    impl BufRead for TrickleReader {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            std::thread::sleep(self.delay);
            self.byte = *b"a";
            Ok(&self.byte)
        }

        fn consume(&mut self, _amt: usize) {}
    }

    #[test]
    fn rv12_slowloris_trickle_hits_wall_clock_deadline_and_pre_auth_cap_is_enforced() -> Result<(), Box<dyn std::error::Error>> {
        // 1. Trickling 1 byte every 15ms (faster than idle timeout) must still hit the per-line wall-clock deadline.
        let shutdown = AtomicBool::new(false);
        let mut trickle = TrickleReader { delay: Duration::from_millis(15), byte: [0] };
        let start = Instant::now();
        let outcome = read_bounded_control_line_with_deadlines(
            &mut trickle,
            MAX_PRE_AUTH_CONTROL_LINE_BYTES,
            Duration::from_millis(200),
            Duration::from_millis(65),
            &shutdown,
        )?;
        assert_eq!(outcome, LiveReadStatus::IdleTimeout, "slowloris trickle must time out at per-line deadline");
        assert!(start.elapsed() < Duration::from_secs(1), "deadline should trip promptly");

        // 2. Unauthenticated client sending > MAX_PRE_AUTH_CONTROL_LINE_BYTES (64 KiB) is rejected at 64 KiB,
        //    whereas an authenticated connection succeeds with > 64 KiB frames.
        let auth = ControlAuth::from_token("rv12-preauth-secret")?;
        let (bridge, channel) = LiveControlBridge::new(auth.clone());
        let worker = std::thread::spawn(move || {
            while let Ok(req) = channel.request_rx.recv() {
                let text = String::from_utf8_lossy(&req.raw_bytes);
                let is_auth = text.contains("\"method\":\"auth\"");
                let out = LiveControlFrameOutput {
                    response_bytes: b"{\"id\":1,\"ok\":true,\"result\":{\"ok\":true},\"error\":null}\n".to_vec(),
                    quit: text.contains("\"app.quit\""),
                    close_connection: false,
                    auth_succeeded: is_auth.then_some(true),
                };
                let _ = req.reply_tx.send(Ok(out));
            }
        });

        // Unauthenticated 70 KiB line -> rejected with 65536-byte error.
        let unauth_big = format!("{{\"id\":1,\"method\":\"ping\",\"pad\":\"{}\"}}\n", "x".repeat(MAX_PRE_AUTH_CONTROL_LINE_BYTES + 1024));
        let mut unauth_reader = Cursor::new(unauth_big.into_bytes());
        let mut unauth_out = Vec::new();
        let mut oversized_called = false;
        serve_live_control_io(&mut unauth_reader, &mut unauth_out, &bridge, |_| {
            oversized_called = true;
        })?;
        assert!(oversized_called, "pre-auth >64 KiB line must trigger oversized rejection");
        let unauth_resp: Value = serde_json::from_slice(&unauth_out)?;
        assert_eq!(unauth_resp["ok"], json!(false));
        assert!(unauth_resp["error"].as_str().is_some_and(|e| e.contains(&MAX_PRE_AUTH_CONTROL_LINE_BYTES.to_string())));

        // Authenticated connection -> 90 KiB (> 64 KiB) command line succeeds!
        let mut authed_wire = format!("{{\"id\":1,\"method\":\"auth\",\"params\":{{\"token\":\"{}\"}}}}\n", auth.as_str());
        authed_wire.push_str(&format!("{{\"id\":2,\"method\":\"ping\",\"pad\":\"{}\"}}\n", "y".repeat(MAX_PRE_AUTH_CONTROL_LINE_BYTES + 24 * 1024)));
        let mut authed_reader = Cursor::new(authed_wire.into_bytes());
        let mut authed_out = Vec::new();
        serve_live_control_io(&mut authed_reader, &mut authed_out, &bridge, |_| {})?;
        let lines: Vec<Value> = String::from_utf8(authed_out)?.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
        assert_eq!(lines.len(), 2, "both auth and >64 KiB post-auth command must succeed");
        assert_eq!(lines[0]["ok"], json!(true));
        assert_eq!(lines[1]["ok"], json!(true));

        drop(bridge);
        let _ = worker.join();
        Ok(())
    }

    #[test]
    fn rv54_headless_control_listener_serves_concurrent_clients_while_stalled_clients_hold_sockets() -> Result<(), Box<dyn std::error::Error>> {
        let Some((listener, addr)) = probe_loopback_listener()? else {
            return Ok(());
        };

        let auth = ControlAuth::generate()?;
        let server_auth = auth.clone();
        let server = std::thread::spawn(move || -> io::Result<usize> {
            let mut app = UiApp::new();
            serve_control_listener(&mut app, &listener, &server_auth)?;
            Ok(app.document().data_sheets.len())
        });

        // Open 4 stalled connections writing partial JSON without a newline.
        let mut stalled_conns = Vec::new();
        for _ in 0..4 {
            let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
            s.write_all(b"{\"id\":\"stalled\"")?;
            s.flush()?;
            stalled_conns.push(s);
        }

        // Legitimate client must succeed IMMEDIATELY (< 500ms, well below the 2s idle timeout!).
        let fast_start = Instant::now();
        let tok = auth.as_str();
        {
            let client = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
            client.set_read_timeout(Some(Duration::from_secs(2)))?;
            let mut r = BufReader::new(client.try_clone()?);
            let mut w = BufWriter::new(client);
            w.write_all(
                format!("{{\"id\":1,\"method\":\"sheet.createData\",\"token\":\"{tok}\",\"params\":{{\"sheet_id\":\"rv54-1\",\"title\":\"Concurrent\"}}}}\n")
                    .as_bytes(),
            )?;
            w.flush()?;
            let mut reply = String::new();
            r.read_line(&mut reply)?;
            let parsed: Value = serde_json::from_str(&reply)?;
            assert_eq!(parsed["ok"], json!(true));
            assert!(fast_start.elapsed() < Duration::from_millis(1200), "stalled clients must not block concurrent headless control clients");

            w.write_all(format!("{{\"id\":2,\"method\":\"app.quit\",\"token\":\"{tok}\"}}\n").as_bytes())?;
            w.flush()?;
            reply.clear();
            let _ = r.read_line(&mut reply);
        }

        let sheet_count = server.join().map_err(|_| "headless server panicked")??;
        assert_eq!(sheet_count, 1);
        drop(stalled_conns);
        Ok(())
    }

    #[test]
    fn r16_24_pin_live_screenshot_reply_envelope_exact_boundary() {
        let req_id = json!("live-shot-pin");
        let png = vec![0x89u8; 512];
        let dest = "/tmp/live_shot_pin.png";

        // Compute exact serialized control reply envelope length with inline data_base64.
        let inline_payload = super::finalize_live_screenshot_payload_with_limit(&req_id, "full_window", 640, 480, 144, &png, Some(dest), 16 * 1024)
            .expect("inline fits within generous limit");
        let exact_inline_len = super::control_bridge::serialized_control_reply_len(&req_id, &inline_payload).expect("envelope len");

        // 1. At exact reply-envelope length -> inline succeeds with `data_base64` and no `inline_omitted`.
        let at_limit = super::finalize_live_screenshot_payload_with_limit(&req_id, "full_window", 640, 480, 144, &png, Some(dest), exact_inline_len)
            .expect("inline fits at exact reply envelope length");
        assert!(at_limit["data_base64"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(at_limit.get("inline_omitted").is_none());
        assert!(at_limit.get("data_base64_omitted").is_none());

        // 2. One byte below reply-envelope length WITH `path` -> falls back with `inline_omitted: true`
        //    (and NOT offscreen `data_base64_omitted` / `omitted_reason`).
        let fallback =
            super::finalize_live_screenshot_payload_with_limit(&req_id, "full_window", 640, 480, 144, &png, Some(dest), exact_inline_len - 1)
                .expect("fallback metadata fits within limit");
        assert_eq!(fallback["inline_omitted"], json!(true));
        assert!(fallback.get("data_base64").is_none());
        assert!(fallback.get("data_base64_omitted").is_none());
        assert!(fallback.get("omitted_reason").is_none());

        // 3. Exact metadata reply-envelope boundary.
        let exact_meta_len = super::control_bridge::serialized_control_reply_len(&req_id, &fallback).expect("meta envelope len");
        let at_meta_limit =
            super::finalize_live_screenshot_payload_with_limit(&req_id, "full_window", 640, 480, 144, &png, Some(dest), exact_meta_len)
                .expect("metadata fits at exact reply envelope length");
        assert_eq!(at_meta_limit["inline_omitted"], json!(true));
        let over_meta_limit =
            super::finalize_live_screenshot_payload_with_limit(&req_id, "full_window", 640, 480, 144, &png, Some(dest), exact_meta_len - 1)
                .expect_err("metadata 1 byte over reply envelope length must fail");
        assert_eq!(over_meta_limit.code, curvebook_doc::ErrorCode::ResourceLimit);
    }

    #[test]
    fn r16_24_pin_live_indexed_tab_switch_normalization_and_lookup() {
        let (norm, idx) = super::control_bridge::normalize_indexed_switch_tab_params(&json!({ "tab": 1 })).expect("numeric tab");
        assert_eq!(idx, Some(1));
        assert_eq!(norm["tab"], json!("1"));

        let (norm_str, idx_str) =
            super::control_bridge::normalize_indexed_switch_tab_params(&json!({ "tab_id": "2" })).expect("string numeric tab_id");
        assert_eq!(idx_str, Some(2));
        assert_eq!(norm_str["tab_id"], json!("2"));

        let neg_err = super::control_bridge::normalize_indexed_switch_tab_params(&json!({ "tab": -1 })).expect_err("negative index rejected");
        assert_eq!(neg_err.code, curvebook_doc::ErrorCode::BadInput);

        let mut meta = curvebook_ui_egui::egui_shell::FrameInspectMeta::default();
        let rect = eframe::egui::Rect::from_min_size(eframe::egui::pos2(0.0, 0.0), eframe::egui::vec2(60.0, 20.0));
        for id in ["edit.tab.model", "edit.tab.options", "result.tab.0"] {
            let egui_id = eframe::egui::Id::unique(id);
            meta.entries.push(curvebook_ui_egui::egui_shell::FrameInspectNodeMeta {
                egui_id,
                accesskit_id: egui_id.accesskit_id(),
                widget_id: id.to_owned(),
                role: String::from("tab"),
                label: id.to_owned(),
                command_id: None,
                value: None,
                enabled: true,
                disabled_reason: None,
                unclipped_rect: rect,
                clipped_rect: rect,
                z_layer: curvebook_ui_egui::inspect::ZLayer::ModalDialog,
                ellipsized: false,
                full_label: None,
                action_rank: None,
            });
        }
        let hit = super::control_bridge::find_indexed_tab_widget_in_meta(&meta, 1).expect("index 1 in edit.tab.*");
        assert_eq!(hit.widget_id, "edit.tab.options");
        assert!(super::control_bridge::find_indexed_tab_widget_in_meta(&meta, 2).is_none());
    }

    #[test]
    fn pre_auth_flood_with_stalled_ui_consumer_bounds_threads_and_queue_and_skips_evicted_frames() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_ui_egui::control_io::{CONTROL_REQUEST_QUEUE_CAPACITY, MAX_LIVE_PRE_AUTH_CONTROL_THREADS, MAX_PRE_AUTH_CONTROL_CLIENTS};
        use curvebook_ui_egui::interaction::ViewportMetrics;

        use crate::desktop_host::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};
        use crate::gui_window::CurveBookNativeApp;

        let auth = ControlAuth::from_token("preauth-flood-windowed-secret")?;
        let (bridge, channel) = LiveControlBridge::new(auth.clone());

        let viewport = ViewportMetrics::new(800.0, 600.0, 1.0);
        let mut runtime = DesktopHostRuntime::new(DesktopHostConfig {
            in_window_menus: true,
            new_instance: true,
            recovery_root: None,
            initial_viewport: viewport,
            ..DesktopHostConfig::default()
        });
        let outcome = runtime.dispatch(DesktopHostEvent::WindowOpened { initial_file: None, viewport })?;
        let win_id = outcome.window_id.ok_or("missing opened window id")?;
        let mut app = CurveBookNativeApp::new(runtime, win_id, None).with_live_control(channel);
        let ctx = eframe::egui::Context::default();

        let (accept_tx, accept_rx) = mpsc::channel::<(Vec<u8>, mpsc::Sender<Vec<u8>>)>();
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let completed_count = Arc::new(AtomicUsize::new(0));
        let in_flight_bg = Arc::clone(&in_flight);
        let max_in_flight_bg = Arc::clone(&max_in_flight);
        let completed_serve = Arc::clone(&completed_count);
        let completed_reject = Arc::clone(&completed_count);

        let mut guard = spawn_live_control_accept_loop_with_reject(
            bridge.clone(),
            move || match accept_rx.recv_timeout(Duration::from_millis(5)) {
                Ok(item) => Ok(item),
                Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::new(ErrorKind::WouldBlock, "idle")),
            },
            move |(wire_bytes, reply_tx): (Vec<u8>, mpsc::Sender<Vec<u8>>), client_bridge: &LiveControlBridge| {
                let current = in_flight_bg.fetch_add(1, Ordering::AcqRel) + 1;
                max_in_flight_bg.fetch_max(current, Ordering::AcqRel);
                let mut reader = Cursor::new(wire_bytes);
                let mut out = Vec::new();
                let res = serve_live_control_io(&mut reader, &mut out, client_bridge, |_| {});
                let _ = reply_tx.send(out);
                in_flight_bg.fetch_sub(1, Ordering::AcqRel);
                completed_serve.fetch_add(1, Ordering::AcqRel);
                res
            },
            move |(_wire_bytes, reply_tx)| {
                let _ = reply_tx.send(Vec::new());
                completed_reject.fetch_add(1, Ordering::AcqRel);
            },
        )?;

        // Flood 64 unauthenticated connections sending complete frames while the UI consumer is stalled.
        let mut flood_receivers = Vec::with_capacity(64);
        for i in 0..64usize {
            let (out_tx, out_rx) = mpsc::channel();
            let frame = format!("{{\"id\":\"flood-{i}\",\"method\":\"ping\"}}\n").into_bytes();
            accept_tx.send((frame, out_tx))?;
            flood_receivers.push(out_rx);
            // Pace slightly so the accept loop processes admissions and FIFO evictions continuously.
            if i % 8 == 7 {
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        // Wait up to 500 ms for all evicted/rejected pre-auth handlers (>= 48 of 64) to exit promptly;
        // active clients must stay <= 32 throughout and settle to <= MAX_PRE_AUTH_CONTROL_CLIENTS (16).
        let min_exited = 64 - MAX_PRE_AUTH_CONTROL_CLIENTS;
        let settle_deadline = Instant::now() + Duration::from_millis(500);
        let mut max_guard_clients = 0usize;
        while Instant::now() < settle_deadline {
            let active = guard.active_client_count();
            max_guard_clients = max_guard_clients.max(active);
            assert!(
                active <= MAX_LIVE_PRE_AUTH_CONTROL_THREADS,
                "active_clients ({active}) exceeded MAX_LIVE_PRE_AUTH_CONTROL_THREADS ({MAX_LIVE_PRE_AUTH_CONTROL_THREADS})"
            );
            if completed_count.load(Ordering::Acquire) >= min_exited && active <= MAX_PRE_AUTH_CONTROL_CLIENTS {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(
            completed_count.load(Ordering::Acquire) >= min_exited,
            "evicted/rejected pre-auth handlers must finish within 500ms: completed {} < {min_exited}",
            completed_count.load(Ordering::Acquire)
        );
        assert!(
            max_in_flight.load(Ordering::Acquire) <= MAX_LIVE_PRE_AUTH_CONTROL_THREADS,
            "max in-flight pre-auth threads ({}) exceeded ceiling ({MAX_LIVE_PRE_AUTH_CONTROL_THREADS})",
            max_in_flight.load(Ordering::Acquire)
        );
        assert!(
            max_guard_clients <= MAX_LIVE_PRE_AUTH_CONTROL_THREADS,
            "max guard active_clients ({max_guard_clients}) exceeded ceiling ({MAX_LIVE_PRE_AUTH_CONTROL_THREADS})"
        );
        assert!(
            guard.active_client_count() <= MAX_PRE_AUTH_CONTROL_CLIENTS,
            "evicted pre-auth threads must exit promptly (< 500ms); still active: {}",
            guard.active_client_count()
        );
        drop(flood_receivers);

        // Now run poll_live_control: evicted frames must be skipped, so processed count <= 16 (and <= 48).
        let processed = app.poll_live_control(&ctx);
        assert!(
            processed <= CONTROL_REQUEST_QUEUE_CAPACITY,
            "queued requests ({processed}) must never exceed CONTROL_REQUEST_QUEUE_CAPACITY ({CONTROL_REQUEST_QUEUE_CAPACITY})"
        );
        assert!(
            processed <= MAX_PRE_AUTH_CONTROL_CLIENTS,
            "evicted pre-auth frames must be skipped by poll_live_control; processed {processed} > {MAX_PRE_AUTH_CONTROL_CLIENTS}"
        );

        // A legitimate authenticated request arriving immediately afterward must succeed.
        let (legit_tx, legit_rx) = mpsc::channel();
        let legit_frame = format!("{{\"id\":\"legit-1\",\"method\":\"ping\",\"token\":\"{}\"}}\n", auth.as_str()).into_bytes();
        accept_tx.send((legit_frame, legit_tx))?;
        let legit_deadline = Instant::now() + Duration::from_secs(2);
        let mut legit_bytes = None;
        while Instant::now() < legit_deadline {
            let _ = app.poll_live_control(&ctx);
            if let Ok(bytes) = legit_rx.try_recv() {
                legit_bytes = Some(bytes);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let legit_out = legit_bytes.ok_or("timed out waiting for legitimate authenticated request reply")?;
        let legit_json: Value = serde_json::from_slice(&legit_out)?;
        assert_eq!(legit_json["ok"], json!(true), "legitimate authenticated client must succeed after pre-auth flood: {legit_json}");
        assert_eq!(legit_json["id"], json!("legit-1"));

        bridge.signal_shutdown();
        guard.stop();
        Ok(())
    }

    fn build_test_live_window(channel: super::LiveControlChannel) -> Result<crate::gui_window::CurveBookNativeApp, Box<dyn std::error::Error>> {
        use curvebook_format::{CrashRecoveryJournal, MemoryJournalBackend};
        use curvebook_ui_egui::interaction::ViewportMetrics;

        use crate::desktop_host::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};
        use crate::gui_window::CurveBookNativeApp;

        let viewport = ViewportMetrics::new(800.0, 600.0, 1.0);
        let mut runtime = DesktopHostRuntime::new(DesktopHostConfig {
            in_window_menus: true,
            new_instance: true,
            recovery_root: None,
            initial_viewport: viewport,
            ..DesktopHostConfig::default()
        });
        let outcome = runtime.dispatch(DesktopHostEvent::WindowOpened { initial_file: None, viewport })?;
        let win_id = outcome.window_id.ok_or("missing opened window id")?;
        let (journal, _) = CrashRecoveryJournal::open_or_recover(MemoryJournalBackend::new(), "live-slot-test", 60_000, 1_000)?;
        runtime.window_mut(win_id)?.attach_recovery_journal(journal);
        Ok(CurveBookNativeApp::new(runtime, win_id, None).with_live_control(channel))
    }

    #[test]
    fn live_pre_auth_slot_cap_rejects_inline_token_mutation_and_quit_before_dispatch() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_ui_egui::control_io::ControlClientPool;

        let auth = ControlAuth::from_token("live-slot-cap-preauth-secret")?;
        let tok = auth.as_str().to_owned();
        let (bridge, channel) = LiveControlBridge::new(auth.clone());
        let mut app = build_test_live_window(channel)?;
        let ctx = eframe::egui::Context::default();

        // Fill 31 authenticated slots, pre-admit 5 clients while 1 slot remains, then promote slot 32.
        let pool = ControlClientPool::new();
        let mut held_slots = Vec::with_capacity(MAX_CONCURRENT_CONTROL_CLIENTS);
        for _ in 0..(MAX_CONCURRENT_CONTROL_CLIENTS - 1) {
            let mut slot = pool.admit_pre_auth(None).map_err(|()| "admit failed")?;
            assert!(slot.promote_to_authenticated());
            held_slots.push(slot);
        }
        let mut slot_32 = pool.admit_pre_auth(None).map_err(|()| "admit 32 failed")?;
        let mut slot_bad = pool.admit_pre_auth(None).map_err(|()| "admit bad failed")?;
        let mut slot_mut = pool.admit_pre_auth(None).map_err(|()| "admit mut failed")?;
        let mut slot_quit = pool.admit_pre_auth(None).map_err(|()| "admit quit failed")?;
        let mut slot_auth = pool.admit_pre_auth(None).map_err(|()| "admit auth failed")?;
        assert!(slot_32.promote_to_authenticated());
        assert_eq!(pool.authenticated_count(), MAX_CONCURRENT_CONTROL_CLIENTS);

        // 1. Bad inline token while 32 slots are full replies unauthorized without touching pool or UI queue.
        let mut bad_reader =
            Cursor::new(b"{\"id\":\"bad\",\"method\":\"sheet.createData\",\"token\":\"wrong\",\"params\":{\"sheet_id\":\"bad-s\"}}\n".to_vec());
        let mut bad_out = Vec::new();
        super::serve_live_control_io_with_slot(&mut bad_reader, &mut bad_out, &bridge, Some(&mut slot_bad), |_| {})?;
        let bad_json: Value = serde_json::from_slice(&bad_out)?;
        assert_eq!(bad_json["ok"], json!(false));
        assert_eq!(bad_json.pointer("/error_detail/code"), Some(&json!("unauthorized")));
        assert_eq!(app.poll_live_control(&ctx), 0);

        // 2. Valid inline token on mutating command while 32 slots are full replies busy without UI mutation or WAL write.
        let mut mut_reader = Cursor::new(
            format!(
                "{{\"id\":\"mut\",\"method\":\"sheet.createData\",\"token\":\"{tok}\",\"params\":{{\"sheet_id\":\"blocked\",\"title\":\"No\"}}}}\n"
            )
            .into_bytes(),
        );
        let mut mut_out = Vec::new();
        super::serve_live_control_io_with_slot(&mut mut_reader, &mut mut_out, &bridge, Some(&mut slot_mut), |_| {})?;
        let mut_json: Value = serde_json::from_slice(&mut_out)?;
        assert_eq!(mut_json["ok"], json!(false));
        assert!(mut_json["error"].as_str().is_some_and(|e| e.contains("busy")));
        assert_eq!(app.poll_live_control(&ctx), 0);
        let win_id = app.active_window_id();
        let win = app.runtime.window(win_id)?;
        assert!(win.app().document().data_sheets.is_empty(), "blocked inline-token mutation must not modify UiApp");
        assert!(!win.has_unsaved_changes(), "blocked inline-token mutation must not dirty window or WAL");

        // 3. Valid inline token on `app.quit` while 32 slots are full replies busy without shutting down.
        let mut quit_reader = Cursor::new(format!("{{\"id\":\"q33\",\"method\":\"app.quit\",\"token\":\"{tok}\"}}\n").into_bytes());
        let mut quit_out = Vec::new();
        super::serve_live_control_io_with_slot(&mut quit_reader, &mut quit_out, &bridge, Some(&mut slot_quit), |_| {})?;
        let quit_json: Value = serde_json::from_slice(&quit_out)?;
        assert_eq!(quit_json["ok"], json!(false));
        assert!(quit_json["error"].as_str().is_some_and(|e| e.contains("busy")));
        assert_eq!(app.poll_live_control(&ctx), 0);
        assert!(!bridge.is_shutdown());
        assert!(!app.close_confirmed());

        // 4. Valid `"auth"` handshake while 32 slots are full also replies busy without touching UI queue.
        let mut auth_reader = Cursor::new(format!("{{\"id\":\"a33\",\"method\":\"auth\",\"params\":{{\"token\":\"{tok}\"}}}}\n").into_bytes());
        let mut auth_out = Vec::new();
        super::serve_live_control_io_with_slot(&mut auth_reader, &mut auth_out, &bridge, Some(&mut slot_auth), |_| {})?;
        let auth_json: Value = serde_json::from_slice(&auth_out)?;
        assert_eq!(auth_json["ok"], json!(false));
        assert!(auth_json["error"].as_str().is_some_and(|e| e.contains("busy")));
        assert_eq!(app.poll_live_control(&ctx), 0);

        drop((slot_32, held_slots));
        Ok(())
    }

    #[test]
    fn live_promoted_inline_token_quit_and_conn_auth_semantics() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_ui_egui::control_io::ControlClientPool;

        let auth = ControlAuth::from_token("live-promoted-quit-auth-secret")?;
        let tok = auth.as_str().to_owned();
        let ctx = eframe::egui::Context::default();

        // 1. CB-290: One-shot promoted inline-token `app.quit` writes ack, flushes, and signals shutdown.
        let (bridge, channel) = LiveControlBridge::new(auth.clone());
        let mut app = build_test_live_window(channel)?;
        let pool = ControlClientPool::new();
        let mut slot_ok_quit = pool.admit_pre_auth(None).map_err(|()| "admit ok quit failed")?;
        let bridge_bg = bridge.clone();
        let quit_wire = format!("{{\"id\":\"q-ok\",\"method\":\"app.quit\",\"token\":\"{tok}\"}}\n").into_bytes();
        let quit_thread = std::thread::spawn(move || -> io::Result<Vec<u8>> {
            let mut r = Cursor::new(quit_wire);
            let mut w = Vec::new();
            super::serve_live_control_io_with_slot(&mut r, &mut w, &bridge_bg, Some(&mut slot_ok_quit), |_| {})?;
            Ok(w)
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        while !quit_thread.is_finished() && Instant::now() < deadline {
            let _ = app.poll_live_control(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        let ok_quit_bytes = quit_thread.join().map_err(|_| "quit thread panicked")??;
        let ok_quit_json: Value = serde_json::from_slice(&ok_quit_bytes)?;
        assert_eq!(ok_quit_json["id"], json!("q-ok"));
        assert_eq!(ok_quit_json["ok"], json!(true));
        assert_eq!(ok_quit_json.pointer("/result/quit"), Some(&json!(true)));
        assert!(bridge.is_shutdown());
        assert!(app.close_confirmed());

        // 2. Inline-token promotion preserves `conn_authenticated = false` on subsequent tokenless frames.
        let (bridge2, channel2) = LiveControlBridge::new(auth);
        let mut app2 = build_test_live_window(channel2)?;
        let script = format!(
            "{{\"id\":\"i1\",\"method\":\"ping\",\"token\":\"{tok}\"}}\n\
             {{\"id\":\"i2\",\"method\":\"ping\"}}\n\
             {{\"id\":\"i3\",\"method\":\"auth\",\"params\":{{\"token\":\"{tok}\"}}}}\n\
             {{\"id\":\"i4\",\"method\":\"ping\"}}\n\
             {{\"id\":\"i5\",\"method\":\"auth\",\"params\":{{\"token\":\"wrong\"}}}}\n\
             {{\"id\":\"i6\",\"method\":\"ping\"}}\n"
        );
        let bridge2_bg = bridge2.clone();
        let seq_thread = std::thread::spawn(move || -> io::Result<Vec<u8>> {
            let mut r = Cursor::new(script.into_bytes());
            let mut w = Vec::new();
            serve_live_control_io(&mut r, &mut w, &bridge2_bg, |_| {})?;
            Ok(w)
        });
        let seq_deadline = Instant::now() + Duration::from_secs(2);
        while !seq_thread.is_finished() && Instant::now() < seq_deadline {
            let _ = app2.poll_live_control(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        let seq_bytes = seq_thread.join().map_err(|_| "seq thread panicked")??;
        let seq_replies: Vec<Value> = String::from_utf8(seq_bytes)?.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
        assert_eq!(seq_replies.len(), 6);
        assert_eq!(seq_replies[0]["ok"], json!(true));
        assert_eq!(seq_replies[1].pointer("/error_detail/code"), Some(&json!("unauthorized")));
        assert_eq!(seq_replies[2]["result"]["authenticated"], json!(true));
        assert_eq!(seq_replies[3]["ok"], json!(true));
        assert_eq!(seq_replies[4].pointer("/error_detail/code"), Some(&json!("unauthorized")));
        assert_eq!(seq_replies[5].pointer("/error_detail/code"), Some(&json!("unauthorized")));
        Ok(())
    }

    #[test]
    fn live_authenticated_send_respects_deadline_requests_repaint_and_preserves_slow_reply_wait() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_ui_egui::control_io::CONTROL_REQUEST_QUEUE_CAPACITY;

        let auth = ControlAuth::from_token("live-send-deadline-secret")?;
        let (bridge, channel) = LiveControlBridge::new(auth.clone());
        let ctx = eframe::egui::Context::default();
        let repaints = Arc::new(AtomicUsize::new(0));
        let repaints_cb = Arc::clone(&repaints);
        ctx.set_request_repaint_callback(move |_| {
            repaints_cb.fetch_add(1, Ordering::AcqRel);
        });
        let _ = channel.egui_ctx_cell.set(ctx);

        // Saturate the 48-entry inbound queue while the UI loop does not drain.
        for _ in 0..CONTROL_REQUEST_QUEUE_CAPACITY {
            let (tx, _rx) = mpsc::channel();
            bridge
                .request_tx
                .try_send(super::LiveControlRequest {
                    raw_bytes: b"{\"id\":\"fill\",\"method\":\"ping\"}\n".to_vec(),
                    auth: auth.clone(),
                    conn_authenticated: true,
                    evicted: None,
                    reply_tx: tx,
                })
                .map_err(|_| "failed to fill live control queue")?;
        }

        let start = Instant::now();
        let timed_out = bridge.dispatch_frame_with_options(
            b"{\"id\":\"sat\",\"method\":\"ping\"}\n".to_vec(),
            super::LiveDispatchOptions {
                conn_authenticated: true,
                queue_authenticated: true,
                evicted: None,
                reply_deadline: None,
                send_timeout: Duration::from_millis(60),
            },
        );
        let elapsed = start.elapsed();
        assert!(timed_out.is_none(), "saturated live queue must fail cleanly at send deadline");
        assert!(elapsed >= Duration::from_millis(45) && elapsed < Duration::from_millis(500), "unexpected send deadline elapsed {elapsed:?}");
        assert!(repaints.load(Ordering::Acquire) > 0, "TrySendError::Full must request an egui repaint");

        // Drain the queue and verify a slow reply (> send_timeout) still completes without timing out.
        while channel.request_rx.try_recv().is_ok() {}
        let slow_worker = std::thread::spawn(move || {
            if let Ok(req) = channel.request_rx.recv_timeout(Duration::from_secs(1)) {
                std::thread::sleep(Duration::from_millis(120));
                let _ = req.reply_tx.send(Ok(LiveControlFrameOutput {
                    response_bytes: b"{\"id\":\"slow\",\"ok\":true,\"result\":{\"done\":true},\"error\":null}\n".to_vec(),
                    quit: false,
                    close_connection: false,
                    auth_succeeded: None,
                }));
            }
        });
        let slow_out = bridge
            .dispatch_frame_with_options(
                b"{\"id\":\"slow\",\"method\":\"fit.run\"}\n".to_vec(),
                super::LiveDispatchOptions {
                    conn_authenticated: true,
                    queue_authenticated: true,
                    evicted: None,
                    reply_deadline: None,
                    send_timeout: Duration::from_millis(50),
                },
            )
            .ok_or("slow reply after successful enqueue must not be cut short by send deadline")?;
        let slow_json: Value = serde_json::from_slice(&slow_out.response_bytes)?;
        assert_eq!(slow_json["ok"], json!(true));
        assert_eq!(slow_json["id"], json!("slow"));
        let _ = slow_worker.join();
        Ok(())
    }
}

#![forbid(unsafe_code)]

//! Socket-thread live-control accept loop, pre-auth verification, slot promotion, and line framing.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use curvebook_platform::PendingControlChallenge;
use curvebook_platform::sync::Mutex;
use curvebook_ui_egui::control_io::{
    CONTROL_AUTH_FAILURE_DELAY, CONTROL_CLIENT_IDLE_TIMEOUT, CONTROL_HTTP_FORBIDDEN_RESPONSE, CONTROL_PRE_AUTH_LIFETIME, ControlClientPool,
    ControlClientSlotGuard, MAX_PRE_AUTH_EMPTY_LINES, MAX_PRE_AUTH_FAILURES, drain_oversized_control_reader_briefly, is_http_request_line,
    read_bounded_control_line_with_eviction,
};
use curvebook_ui_egui::{ControlAuth, ControlResponse, MAX_CONTROL_LINE_BYTES};
use serde_json::Value;

use super::{
    AUTHENTICATED_SEND_DEADLINE, CONTROL_LINE_READ_DEADLINE, ClientShutdownHookMap, LiveControlBridge, LiveControlServerGuard, LiveDispatchOptions,
    LiveReadStatus, MAX_CONCURRENT_CONTROL_CLIENTS, MAX_PRE_AUTH_CONTROL_LINE_BYTES,
};
use crate::desktop_host::{ControlFrameKind, classify_control_frame};

const TRANSIENT_ACCEPT_BACKOFF: Duration = Duration::from_millis(25);
const ACCEPT_ERROR_LOG_INTERVAL: Duration = Duration::from_secs(1);

thread_local! {
    static CURRENT_LIVE_CONTROL_SLOT: std::cell::RefCell<Option<ControlClientSlotGuard>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn promote_current_live_control_slot() -> bool {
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

/// Returns `true` when `raw` matches a non-recoverable `accept(2)` errno on the current OS.
///
/// Linux and macOS assign different integers to `ENOTSOCK` (`88` vs `38`) and `EOPNOTSUPP`
/// (`95` vs `45`), so matching a union under a single `#[cfg(unix)]` would misclassify unrelated
/// transient errors across platforms.
pub(crate) const fn is_fatal_unix_accept_errno(raw: Option<i32>) -> bool {
    #[cfg(target_os = "linux")]
    {
        // EBADF, EINVAL, ENOTSOCK, EOPNOTSUPP
        matches!(raw, Some(9 | 22 | 88 | 95))
    }
    #[cfg(target_os = "macos")]
    {
        // EBADF, EINVAL, ENOTSOCK, EOPNOTSUPP
        matches!(raw, Some(9 | 22 | 38 | 45))
    }
    #[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
    {
        // EBADF, EINVAL
        matches!(raw, Some(9 | 22))
    }
    #[cfg(not(unix))]
    {
        let _ = raw;
        false
    }
}

fn is_fatal_accept_error(err: &io::Error) -> bool {
    // Note: `PermissionDenied` is intentionally omitted because Linux `accept(2)` can return
    // `EPERM` per-connection due to firewall rules without invalidating the listener socket.
    if matches!(
        err.kind(),
        io::ErrorKind::InvalidInput
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::NotConnected
            | io::ErrorKind::AddrNotAvailable
            | io::ErrorKind::AddrInUse
            | io::ErrorKind::Unsupported
    ) {
        return true;
    }
    is_fatal_unix_accept_errno(err.raw_os_error())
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
    accept_next: A,
    serve_client: F,
    on_rejected: R,
) -> Result<LiveControlServerGuard, String>
where
    S: Send + 'static,
    A: FnMut() -> io::Result<S> + Send + 'static,
    F: Fn(S, &LiveControlBridge) -> io::Result<()> + Clone + Send + Sync + 'static,
    R: FnMut(S) + Send + 'static,
{
    spawn_live_control_accept_loop_with_reject_and_on_exit(bridge, accept_next, serve_client, on_rejected, || {})
}

/// Like [`spawn_live_control_accept_loop_with_reject`], plus an `on_accept_exit` hook invoked
/// whenever the accept loop terminates (including on a fatal `accept` error), allowing callers to
/// clean up associated token files immediately.
///
/// # Errors
/// Returns an error if spawning the accept thread fails.
pub fn spawn_live_control_accept_loop_with_reject_and_on_exit<S, A, F, R, E>(
    bridge: LiveControlBridge,
    mut accept_next: A,
    serve_client: F,
    mut on_rejected: R,
    on_accept_exit: E,
) -> Result<LiveControlServerGuard, String>
where
    S: Send + 'static,
    A: FnMut() -> io::Result<S> + Send + 'static,
    F: Fn(S, &LiveControlBridge) -> io::Result<()> + Clone + Send + Sync + 'static,
    R: FnMut(S) + Send + 'static,
    E: FnOnce() + Send + 'static,
{
    let shutdown = Arc::clone(bridge.shutdown_flag());
    let active_clients = Arc::new(AtomicUsize::new(0));
    let active_shutdown_hooks: ClientShutdownHookMap = Arc::new(Mutex::named("live_control.active_shutdown_hooks", BTreeMap::new()));
    let (drain_tx, drain_rx) = mpsc::channel();
    let dispatch_ctx = AcceptDispatchCtx {
        bridge,
        pool: ControlClientPool::new(),
        active_clients: Arc::clone(&active_clients),
        active_shutdown_hooks: Arc::clone(&active_shutdown_hooks),
        next_client_id: AtomicU64::new(1),
        drain_tx,
    };
    let accept_thread = std::thread::Builder::new()
        .name(String::from("curvebook-control-accept"))
        .spawn(move || {
            let _on_exit_guard = std::mem::DropGuard::new(on_accept_exit, |cb| cb());
            let mut last_error_log: Option<Instant> = None;
            while !dispatch_ctx.bridge.is_shutdown() {
                match accept_next() {
                    Ok(stream) => dispatch_accepted_stream(stream, &dispatch_ctx, &serve_client, &mut on_rejected),
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(err)
                        if matches!(
                            err.kind(),
                            io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset | io::ErrorKind::TimedOut
                        ) => {}
                    Err(err) if is_fatal_accept_error(&err) => {
                        if !dispatch_ctx.bridge.is_shutdown() {
                            eprintln!("live control listener stopping on non-recoverable accept error: {err}");
                        }
                        break;
                    }
                    Err(err) => {
                        if !dispatch_ctx.bridge.is_shutdown() {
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
    Ok(LiveControlServerGuard::new(shutdown, accept_thread).with_client_tracking(active_clients, drain_rx, active_shutdown_hooks))
}

struct AcceptDispatchCtx {
    bridge: LiveControlBridge,
    pool: ControlClientPool,
    active_clients: Arc<AtomicUsize>,
    active_shutdown_hooks: ClientShutdownHookMap,
    next_client_id: AtomicU64,
    drain_tx: mpsc::Sender<()>,
}

fn dispatch_accepted_stream<S, F, R>(stream: S, ctx: &AcceptDispatchCtx, serve_client: &F, on_rejected: &mut R)
where
    S: Send + 'static,
    F: Fn(S, &LiveControlBridge) -> io::Result<()> + Clone + Send + Sync + 'static,
    R: FnMut(S),
{
    let evict_hook = curvebook_ui_egui::build_control_stream_evict_hook(&stream);
    let stop_shutdown_hook = curvebook_ui_egui::build_control_stream_evict_hook(&stream);
    if let Ok(slot) = ctx.pool.admit_pre_auth(evict_hook) {
        let client_id = ctx.next_client_id.fetch_add(1, Ordering::Relaxed);
        if let Some(hook) = stop_shutdown_hook {
            if let Ok(mut map) = ctx.active_shutdown_hooks.lock() {
                map.insert(client_id, hook);
            }
            if ctx.bridge.is_shutdown()
                && let Ok(mut map) = ctx.active_shutdown_hooks.lock()
                && let Some(early_hook) = map.remove(&client_id)
            {
                drop(map);
                early_hook();
            }
        }
        ctx.active_clients.fetch_add(1, Ordering::AcqRel);
        let hooks_for_cleanup = Arc::clone(&ctx.active_shutdown_hooks);
        let guard = std::mem::DropGuard::new(
            (Arc::clone(&ctx.active_clients), ctx.drain_tx.clone(), hooks_for_cleanup, client_id),
            |(active_clients, drain_tx, hooks, cid)| {
                if let Ok(mut map) = hooks.lock() {
                    let _ = map.remove(&cid);
                }
                if active_clients.fetch_sub(1, Ordering::AcqRel) == 1 {
                    let _ = drain_tx.send(());
                }
            },
        );
        let client_bridge = ctx.bridge.clone();
        let client_serve = serve_client.clone();
        let spawned = std::thread::Builder::new().name(String::from("curvebook-control-client")).spawn(move || {
            let _guard = guard;
            CURRENT_LIVE_CONTROL_SLOT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    *guard = Some(slot);
                }
            });
            let _slot_guard = std::mem::DropGuard::new((), |()| {
                CURRENT_LIVE_CONTROL_SLOT.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        let _ = guard.take();
                    }
                });
            });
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
    pre_auth_challenges: usize,
    pending_challenge: Option<PendingControlChallenge>,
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
    ChallengeIssued(ControlResponse),
    AuthHandshakeOk(ControlResponse),
    InlineTokenCommandOk,
}

fn extract_live_param_str<'a>(obj: &'a serde_json::Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get("params").and_then(Value::as_object).and_then(|params| params.get(key)).and_then(Value::as_str)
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

fn evaluate_live_pre_auth_line(trimmed: &str, auth: &ControlAuth, pending_challenge: &mut Option<PendingControlChallenge>) -> LivePreAuthVerdict {
    let Ok(raw) = serde_json::from_str::<Value>(trimmed) else {
        *pending_challenge = None;
        return LivePreAuthVerdict::Unauthorized(unauthorized_live_control_response(Value::String(String::new()), "authentication required"));
    };
    let Some(obj) = raw.as_object() else {
        *pending_challenge = None;
        return LivePreAuthVerdict::Unauthorized(unauthorized_live_control_response(Value::String(String::new()), "authentication required"));
    };
    let id = obj.get("id").cloned().unwrap_or_else(|| Value::String(String::new()));
    let raw_method = obj.get("method").or_else(|| obj.get("op")).and_then(Value::as_str).map(str::trim);
    if raw_method == Some("auth_challenge") {
        let Some(client_nonce) = extract_live_param_str(obj, "client_nonce") else {
            *pending_challenge = None;
            return LivePreAuthVerdict::Unauthorized(unauthorized_live_control_response(id, "invalid or missing auth_challenge client_nonce"));
        };
        return match auth.begin_server_challenge(client_nonce) {
            Ok(Some((pending, server_nonce, server_proof))) => {
                *pending_challenge = Some(pending);
                LivePreAuthVerdict::ChallengeIssued(ControlResponse {
                    id,
                    ok: true,
                    result: serde_json::json!({ "server_nonce": server_nonce, "server_proof": server_proof }),
                    error: None,
                    error_detail: None,
                })
            }
            Ok(None) => {
                *pending_challenge = None;
                LivePreAuthVerdict::Unauthorized(unauthorized_live_control_response(id, "invalid or missing auth_challenge client_nonce"))
            }
            Err(_) => {
                *pending_challenge = None;
                LivePreAuthVerdict::Unauthorized(ControlResponse {
                    id,
                    ok: false,
                    result: Value::Null,
                    error: Some(String::from("control authentication entropy unavailable")),
                    error_detail: None,
                })
            }
        };
    }
    if raw_method == Some("auth_response") {
        // Consume the single-use challenge before verifying so it is cleared on both success and failure.
        let Some(pending) = pending_challenge.take() else {
            return LivePreAuthVerdict::Unauthorized(unauthorized_live_control_response(id, "missing or already-used auth_challenge"));
        };
        let valid = extract_live_param_str(obj, "client_proof").is_some_and(|proof| auth.verify_challenge_response(pending, proof));
        if valid {
            return LivePreAuthVerdict::AuthHandshakeOk(ControlResponse {
                id,
                ok: true,
                result: serde_json::json!({ "authenticated": true }),
                error: None,
                error_detail: None,
            });
        }
        return LivePreAuthVerdict::Unauthorized(unauthorized_live_control_response(id, "invalid or missing auth_response client_proof"));
    }
    *pending_challenge = None;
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
    match evaluate_live_pre_auth_line(trimmed, &bridge.auth, &mut state.pending_challenge) {
        LivePreAuthVerdict::Unauthorized(resp) => {
            write_live_control_response(writer, &resp)?;
            Ok(if state.record_failure(bridge, slot.as_deref()) { LivePreAuthStep::Close } else { LivePreAuthStep::Continue })
        }
        LivePreAuthVerdict::ChallengeIssued(resp) => {
            if bridge.is_shutdown() {
                return Ok(LivePreAuthStep::Close);
            }
            state.pre_auth_challenges = state.pre_auth_challenges.saturating_add(1);
            if state.pre_auth_challenges > MAX_PRE_AUTH_FAILURES || Instant::now() >= state.pre_auth_deadline {
                return Ok(LivePreAuthStep::Close);
            }
            write_live_control_response(writer, &resp)?;
            Ok(LivePreAuthStep::Continue)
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

fn handle_live_authed_preflight<W: Write>(
    raw_bytes: &[u8],
    writer: &mut W,
    auth: &ControlAuth,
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
    if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(trimmed) {
        let raw_method = obj.get("method").or_else(|| obj.get("op")).and_then(Value::as_str).map(str::trim);
        if matches!(raw_method, Some("auth_challenge" | "auth_response")) {
            match evaluate_live_pre_auth_line(trimmed, auth, &mut state.pending_challenge) {
                LivePreAuthVerdict::ChallengeIssued(resp) => {
                    write_live_control_response(writer, &resp)?;
                    return Ok(LivePreAuthStep::Continue);
                }
                LivePreAuthVerdict::AuthHandshakeOk(resp) => {
                    state.conn_authenticated = true;
                    write_live_control_response(writer, &resp)?;
                    return Ok(LivePreAuthStep::Continue);
                }
                LivePreAuthVerdict::Unauthorized(resp) => {
                    if raw_method == Some("auth_response") {
                        state.conn_authenticated = false;
                    }
                    write_live_control_response(writer, &resp)?;
                    return Ok(LivePreAuthStep::Continue);
                }
                LivePreAuthVerdict::InlineTokenCommandOk => {}
            }
        }
    }
    state.pending_challenge = None;
    Ok(LivePreAuthStep::Dispatch)
}

pub(super) fn serve_live_control_io_with_slot<R: BufRead, W: Write>(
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
        pre_auth_challenges: 0,
        pending_challenge: None,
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
            handle_live_authed_preflight(&raw_bytes, writer, &bridge.auth, &mut state)?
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn live_control_accept_loop_breaks_immediately_on_fatal_error() {
        let auth = curvebook_ui_egui::ControlAuth::generate().expect("auth");
        let (bridge, _channel) = LiveControlBridge::new(auth);
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_bg = Arc::clone(&attempts);
        let mut guard = spawn_live_control_accept_loop_with_reject(
            bridge,
            move || -> io::Result<()> {
                let n = attempts_bg.fetch_add(1, Ordering::AcqRel) + 1;
                if n == 1 {
                    Err(io::Error::new(io::ErrorKind::Interrupted, "transient eintr"))
                } else {
                    Err(io::Error::new(io::ErrorKind::InvalidInput, "fatal einval"))
                }
            },
            |_s, _b| Ok(()),
            |_s| {},
        )
        .expect("spawn accept loop");

        let deadline = Instant::now() + Duration::from_secs(2);
        while attempts.load(Ordering::Acquire) < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(attempts.load(Ordering::Acquire), 2, "accept loop must break after fatal error without spinning");
        guard.stop();
    }

    #[test]
    fn live_control_accept_loop_invokes_on_exit_cleanup_on_fatal_error() {
        let auth = curvebook_ui_egui::ControlAuth::generate().expect("auth");
        let (bridge, _channel) = LiveControlBridge::new(auth);
        let cleaned_up = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cleaned_bg = Arc::clone(&cleaned_up);
        let mut guard = spawn_live_control_accept_loop_with_reject_and_on_exit(
            bridge,
            || -> io::Result<()> { Err(io::Error::new(io::ErrorKind::InvalidInput, "fatal accept error")) },
            |_s, _b| Ok(()),
            |_s| {},
            move || {
                cleaned_bg.store(true, Ordering::Release);
            },
        )
        .expect("spawn accept loop");

        let deadline = Instant::now() + Duration::from_secs(2);
        while !cleaned_up.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(cleaned_up.load(Ordering::Acquire), "fatal accept error must invoke on_accept_exit cleanup immediately");
        guard.stop();
    }

    #[test]
    fn accept_error_classification_respects_os_errnos_and_perm_denied() {
        assert!(!is_fatal_accept_error(&io::Error::from(io::ErrorKind::PermissionDenied)));
        #[cfg(target_os = "linux")]
        {
            for errno in [9, 22, 88, 95] {
                assert!(is_fatal_unix_accept_errno(Some(errno)), "Linux errno {errno} should be fatal");
            }
            for errno in [38, 45] {
                assert!(!is_fatal_unix_accept_errno(Some(errno)), "macOS-only errno {errno} must not be fatal on Linux");
            }
        }
        #[cfg(target_os = "macos")]
        {
            for errno in [9, 22, 38, 45] {
                assert!(is_fatal_unix_accept_errno(Some(errno)), "macOS errno {errno} should be fatal");
            }
            for errno in [88, 95] {
                assert!(!is_fatal_unix_accept_errno(Some(errno)), "Linux-only errno {errno} must not be fatal on macOS");
            }
        }
    }
}

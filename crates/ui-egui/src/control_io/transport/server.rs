//! Loopback TCP listener accept loop, headless client handler threads, and synchronous stream serving.

use std::io::{self, BufRead, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_platform::ControlAuth;
use serde_json::Value;

use crate::UiApp;
use crate::control_io::dispatch::{dispatch_request, dispatch_request_with_hook};
use crate::control_io::{ControlLoopAction, ControlPostRequestContext, ControlRequest, ControlResponse};

use super::auth_protocol::{
    ControlConnAuthState, PreAuthFrameVerdict, evaluate_pre_auth_line, handle_authenticated_control_line, handle_authenticated_control_line_outcome,
    serialize_response,
};
use super::client_pool::{ControlClientPool, ControlClientSlotGuard};
use super::limits::{
    CONTROL_AUTH_FAILURE_DELAY, CONTROL_CLIENT_IDLE_TIMEOUT, CONTROL_HTTP_FORBIDDEN_RESPONSE, CONTROL_LINE_READ_DEADLINE, CONTROL_PRE_AUTH_LIFETIME,
    CONTROL_REQUEST_QUEUE_CAPACITY, MAX_AUTHENTICATED_CONTROL_CLIENTS, MAX_CONTROL_LINE_BYTES, MAX_PRE_AUTH_CONTROL_LINE_BYTES,
    MAX_PRE_AUTH_EMPTY_LINES, MAX_PRE_AUTH_FAILURES, bind_control_tcp_listener, build_control_stream_evict_hook, is_http_request_line,
    validate_loopback_addr,
};
use super::line_reader::{
    ControlLineReadStatus, drain_oversized_control_reader_briefly, read_bounded_control_line, read_bounded_control_line_with_eviction,
};

/// A failure on one connection (invalid UTF-8, an oversized line, a client that disconnects
/// mid-response) closes only that connection. It must not end the server: returning the error
/// here would make the app exit and lose the researcher's unsaved session.
///
/// # Errors
/// Propagates listener accept errors.
pub fn serve_control_listener(app: &mut UiApp, listener: &TcpListener, auth: &ControlAuth) -> io::Result<()> {
    serve_control_listener_with_handler(app, listener, auth, dispatch_request)
}

/// Serve authenticated loopback JSON-lines requests from `listener` while invoking `on_post_request`
/// before each response is flushed (for example to flush WAL entries or checkpoints).
///
/// # Errors
/// Propagates listener accept errors.
pub fn serve_control_listener_with_hook<F>(app: &mut UiApp, listener: &TcpListener, auth: &ControlAuth, mut on_post_request: F) -> io::Result<()>
where
    F: FnMut(&UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>,
{
    serve_control_listener_with_handler(app, listener, auth, |app_ref, req| dispatch_request_with_hook(app_ref, req, &mut on_post_request))
}

pub(super) struct HeadlessClientRequest {
    pub(super) line: String,
    pub(super) auth_state: ControlConnAuthState,
    pub(super) reply_tx: std::sync::mpsc::Sender<HeadlessClientReply>,
}

pub(super) struct HeadlessClientReply {
    response_json: String,
    auth_state: ControlConnAuthState,
    quit: bool,
}

struct ListenerBlockingGuard<'a>(&'a TcpListener);

impl Drop for ListenerBlockingGuard<'_> {
    fn drop(&mut self) {
        let _ = self.0.set_nonblocking(false);
    }
}

pub(in crate::control_io) fn serve_control_listener_with_handler<F>(
    app: &mut UiApp,
    listener: &TcpListener,
    auth: &ControlAuth,
    mut handler: F,
) -> io::Result<()>
where
    F: FnMut(&mut UiApp, ControlRequest) -> (ControlResponse, ControlLoopAction),
{
    use std::sync::mpsc;
    use std::time::Duration;

    listener.set_nonblocking(true)?;
    let _restore_blocking = ListenerBlockingGuard(listener);
    let shutdown = Arc::new(AtomicBool::new(false));
    let pool = ControlClientPool::new();
    let (req_tx, req_rx) = mpsc::sync_channel::<HeadlessClientRequest>(CONTROL_REQUEST_QUEUE_CAPACITY);

    std::thread::scope(|scope| {
        let accept_shutdown = Arc::clone(&shutdown);
        let accept_pool = pool.clone();
        scope.spawn(move || run_headless_accept_loop(scope, listener, auth, req_tx, accept_shutdown, accept_pool));

        while !shutdown.load(Ordering::Acquire) {
            match req_rx.recv_timeout(Duration::from_millis(25)) {
                Ok(req) => {
                    let mut auth_state = req.auth_state;
                    let outcome = handle_authenticated_control_line_outcome(app, &req.line, auth, &mut auth_state, &mut handler);
                    let quit = outcome.action == ControlLoopAction::Quit;
                    let _ = req.reply_tx.send(HeadlessClientReply { response_json: outcome.response_json, auth_state, quit });
                    if quit {
                        shutdown.store(true, Ordering::Release);
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        drop(req_rx);
    });
    Ok(())
}

fn run_headless_accept_loop<'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    listener: &'scope TcpListener,
    auth: &'scope ControlAuth,
    req_tx: std::sync::mpsc::SyncSender<HeadlessClientRequest>,
    shutdown: Arc<AtomicBool>,
    pool: ControlClientPool,
) {
    use std::time::{Duration, Instant};

    let mut last_err_log: Option<Instant> = None;
    while !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let evict_hook = build_control_stream_evict_hook(&stream);
                if let Ok(slot) = pool.admit_pre_auth(evict_hook) {
                    let client_tx = req_tx.clone();
                    let client_shutdown = Arc::clone(&shutdown);
                    scope.spawn(move || {
                        if let Err(err) = serve_headless_tcp_client(stream, slot, auth, &client_tx, &client_shutdown) {
                            eprintln!("control connection closed after error: {err}");
                        }
                    });
                } else {
                    reject_busy_headless_tcp_client(stream);
                }
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset | io::ErrorKind::TimedOut
                ) => {}
            Err(err) => {
                if !shutdown.load(Ordering::Acquire) {
                    if last_err_log.is_none_or(|prev| prev.elapsed() >= Duration::from_secs(1)) {
                        eprintln!("control listener transient accept error: {err}");
                        last_err_log = Some(Instant::now());
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    }
}

fn write_control_line<W: Write>(writer: &mut W, text: &str) -> io::Result<()> {
    writer.write_all(text.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn reject_busy_headless_tcp_client(mut stream: std::net::TcpStream) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(50)));
    let resp = ControlResponse::err(
        Value::String(String::new()),
        format!("control server busy: maximum concurrent clients ({MAX_AUTHENTICATED_CONTROL_CLIENTS}) reached"),
    );
    let _ = write_control_line(&mut stream, &serialize_response(&resp));
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

fn sleep_auth_failure_delay(shutdown: &AtomicBool, evicted: Option<&AtomicBool>, pre_auth_deadline: std::time::Instant) {
    if shutdown.load(Ordering::Acquire) || evicted.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return;
    }
    let remaining = pre_auth_deadline.saturating_duration_since(std::time::Instant::now());
    let delay = CONTROL_AUTH_FAILURE_DELAY.min(remaining);
    if !delay.is_zero() {
        std::thread::sleep(delay);
    }
}

const REPLY_WAIT_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(25);

/// Wait for a control-plane reply while observing eviction, server shutdown, and an optional
/// pre-auth deadline.
///
/// When `shutdown` has already been signalled (for example immediately after the consumer sends
/// an `app.quit` acknowledgement and sets `shutdown.store(true, Ordering::Release)`), any reply
/// already queued on `reply_rx` is drained and returned instead of being dropped.
#[must_use]
pub fn recv_control_reply_bounded<T>(
    reply_rx: &std::sync::mpsc::Receiver<T>,
    shutdown: &AtomicBool,
    evicted: Option<&AtomicBool>,
    deadline: Option<std::time::Instant>,
) -> Option<T> {
    loop {
        if evicted.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            return None;
        }
        if shutdown.load(Ordering::Acquire) {
            return reply_rx.try_recv().ok();
        }
        let wait = if let Some(limit) = deadline {
            let remaining = limit.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return reply_rx.try_recv().ok();
            }
            REPLY_WAIT_POLL_INTERVAL.min(remaining)
        } else {
            REPLY_WAIT_POLL_INTERVAL
        };
        match reply_rx.recv_timeout(wait) {
            Ok(reply) => return Some(reply),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// Maximum wall-clock wait for an authenticated control request to enter the inbound queue
/// while the consumer queue is saturated (separate from waiting for long-running replies).
const AUTHENTICATED_SEND_DEADLINE: std::time::Duration = std::time::Duration::from_secs(2);

fn write_busy_headless_control_error<W: Write>(writer: &mut W) {
    let busy = ControlResponse::err(
        Value::String(String::new()),
        format!("control server busy: maximum concurrent clients ({MAX_AUTHENTICATED_CONTROL_CLIENTS}) reached"),
    );
    let _ = write_control_line(writer, &serialize_response(&busy));
}

fn record_pre_auth_failure(
    pre_auth_failures: &mut usize,
    shutdown: &AtomicBool,
    evicted: &AtomicBool,
    pre_auth_deadline: std::time::Instant,
) -> bool {
    *pre_auth_failures = pre_auth_failures.saturating_add(1);
    if *pre_auth_failures >= MAX_PRE_AUTH_FAILURES || std::time::Instant::now() >= pre_auth_deadline {
        return true;
    }
    sleep_auth_failure_delay(shutdown, Some(evicted), pre_auth_deadline);
    false
}

fn send_headless_request_authenticated(
    req_tx: &std::sync::mpsc::SyncSender<HeadlessClientRequest>,
    msg: HeadlessClientRequest,
    shutdown: &AtomicBool,
) -> bool {
    send_headless_request_authenticated_with_deadline(req_tx, msg, shutdown, AUTHENTICATED_SEND_DEADLINE)
}

pub(super) fn send_headless_request_authenticated_with_deadline(
    req_tx: &std::sync::mpsc::SyncSender<HeadlessClientRequest>,
    mut msg: HeadlessClientRequest,
    shutdown: &AtomicBool,
    send_timeout: std::time::Duration,
) -> bool {
    let send_deadline = std::time::Instant::now() + send_timeout;
    loop {
        if shutdown.load(Ordering::Acquire) {
            return false;
        }
        match req_tx.try_send(msg) {
            Ok(()) => return true,
            Err(std::sync::mpsc::TrySendError::Full(returned)) => {
                msg = returned;
                let remaining = send_deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    return false;
                }
                std::thread::sleep(std::time::Duration::from_millis(5).min(remaining));
            }
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => return false,
        }
    }
}

fn serve_headless_tcp_client(
    mut stream: std::net::TcpStream,
    mut slot: ControlClientSlotGuard,
    auth: &ControlAuth,
    req_tx: &std::sync::mpsc::SyncSender<HeadlessClientRequest>,
    shutdown: &AtomicBool,
) -> io::Result<()> {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_millis(100)))?;
    stream.set_write_timeout(Some(CONTROL_CLIENT_IDLE_TIMEOUT))?;
    let reader_stream = stream.try_clone()?;
    let mut reader = io::BufReader::new(reader_stream);
    let mut auth_state = ControlConnAuthState::default();
    let pre_auth_deadline = Instant::now() + CONTROL_PRE_AUTH_LIFETIME;
    let mut pre_auth_failures: usize = 0;
    let mut pre_auth_empty_lines: usize = 0;
    let mut pre_auth_challenges: usize = 0;

    loop {
        let is_authed = auth_state.authenticated || slot.is_authenticated();
        if !is_authed && (slot.is_evicted() || Instant::now() >= pre_auth_deadline) {
            return Ok(());
        }
        let line_cap = if is_authed { MAX_CONTROL_LINE_BYTES } else { MAX_PRE_AUTH_CONTROL_LINE_BYTES };
        let (idle_timeout, line_deadline, hard_deadline, evicted_flag) = if is_authed {
            (CONTROL_CLIENT_IDLE_TIMEOUT, CONTROL_LINE_READ_DEADLINE, None, None)
        } else {
            let remaining = pre_auth_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            (
                CONTROL_CLIENT_IDLE_TIMEOUT.min(remaining),
                CONTROL_LINE_READ_DEADLINE.min(remaining),
                Some(pre_auth_deadline),
                Some(slot.evicted_flag().as_ref()),
            )
        };
        let raw_bytes =
            match read_bounded_control_line_with_eviction(&mut reader, line_cap, idle_timeout, line_deadline, hard_deadline, shutdown, evicted_flag)?
            {
                ControlLineReadStatus::Line(bytes) => bytes,
                ControlLineReadStatus::Eof | ControlLineReadStatus::IdleTimeout | ControlLineReadStatus::Shutdown => return Ok(()),
                ControlLineReadStatus::Oversized => {
                    let resp = ControlResponse::err(Value::String(String::new()), format!("control line exceeds {line_cap} bytes"));
                    let _ = write_control_line(&mut stream, &serialize_response(&resp));
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                    drain_oversized_control_reader_briefly(&mut reader);
                    return Ok(());
                }
            };
        let line = match std::str::from_utf8(&raw_bytes) {
            Ok(text) => text,
            Err(err) => {
                let resp = ControlResponse::err(Value::String(String::new()), format!("control line is not valid UTF-8: {err}"));
                write_control_line(&mut stream, &serialize_response(&resp))?;
                if !is_authed && record_pre_auth_failure(&mut pre_auth_failures, shutdown, slot.evicted_flag().as_ref(), pre_auth_deadline) {
                    return Ok(());
                }
                continue;
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !is_authed {
                pre_auth_empty_lines = pre_auth_empty_lines.saturating_add(1);
                if pre_auth_empty_lines >= MAX_PRE_AUTH_EMPTY_LINES || Instant::now() >= pre_auth_deadline {
                    return Ok(());
                }
            }
            continue;
        }
        if is_http_request_line(trimmed) {
            stream.write_all(CONTROL_HTTP_FORBIDDEN_RESPONSE.as_bytes())?;
            stream.flush()?;
            return Ok(());
        }
        if !is_authed {
            match evaluate_pre_auth_line(trimmed, auth, &mut auth_state.pending_challenge) {
                PreAuthFrameVerdict::Unauthorized(response_json) => {
                    write_control_line(&mut stream, &response_json)?;
                    if record_pre_auth_failure(&mut pre_auth_failures, shutdown, slot.evicted_flag().as_ref(), pre_auth_deadline) {
                        return Ok(());
                    }
                    continue;
                }
                PreAuthFrameVerdict::ChallengeIssued(response_json) => {
                    if shutdown.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    pre_auth_challenges = pre_auth_challenges.saturating_add(1);
                    if pre_auth_challenges > MAX_PRE_AUTH_FAILURES || Instant::now() >= pre_auth_deadline {
                        return Ok(());
                    }
                    write_control_line(&mut stream, &response_json)?;
                    continue;
                }
                PreAuthFrameVerdict::AuthHandshakeOk(response_json) => {
                    if shutdown.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    if !slot.promote_to_authenticated() {
                        write_busy_headless_control_error(&mut stream);
                        return Ok(());
                    }
                    auth_state.authenticated = true;
                    write_control_line(&mut stream, &response_json)?;
                    continue;
                }
                PreAuthFrameVerdict::InlineTokenCommandOk => {
                    if shutdown.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    if !slot.promote_to_authenticated() {
                        write_busy_headless_control_error(&mut stream);
                        return Ok(());
                    }
                }
            }
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        let req_auth_state = ControlConnAuthState { authenticated: auth_state.authenticated, pending_challenge: auth_state.pending_challenge.take() };
        let msg = HeadlessClientRequest { line: trimmed.to_owned(), auth_state: req_auth_state, reply_tx };
        if !send_headless_request_authenticated(req_tx, msg, shutdown) {
            return Ok(());
        }
        let Some(reply) = recv_control_reply_bounded(&reply_rx, shutdown, None, None) else {
            return Ok(());
        };
        auth_state = reply.auth_state;
        if reply.quit {
            let _ = write_control_line(&mut stream, &reply.response_json);
            return Ok(());
        }
        write_control_line(&mut stream, &reply.response_json)?;
    }
}

/// Bind `addr` (loopback-only) and run the authenticated JSON-lines TCP control server until `app.quit`.
///
/// # Errors
/// Returns an error if `addr` is non-loopback or socket bind/accept fails.
pub fn run_control_tcp_server(app: &mut UiApp, addr: SocketAddr, auth: &ControlAuth) -> Result<(), String> {
    let checked = validate_loopback_addr(addr)?;
    let listener = bind_control_tcp_listener(checked).map_err(|err| format!("failed to bind control socket {checked}: {err}"))?;
    serve_control_listener(app, &listener, auth).map_err(|err| format!("control server I/O error: {err}"))
}

/// Serve authenticated JSON-lines control requests from `reader` and emit serialized responses to `writer`,
/// stopping cleanly on EOF, HTTP `403` rejection, or `app.quit`.
///
/// # Errors
/// Returns an I/O error if reading, exceeding [`MAX_CONTROL_LINE_BYTES`], or writing fails.
pub fn serve_control_stream<R: BufRead, W: Write>(app: &mut UiApp, reader: &mut R, writer: &mut W, auth: &ControlAuth) -> io::Result<()> {
    let _ = serve_control_stream_with_quit(app, reader, writer, auth)?;
    Ok(())
}

/// Serve authenticated JSON-lines requests over `reader`/`writer` and return `Ok(true)` when `app.quit` stopped the stream.
///
/// # Errors
/// Returns an I/O error on underlying stream failure or oversized lines exceeding [`MAX_CONTROL_LINE_BYTES`].
pub fn serve_control_stream_with_quit<R: BufRead, W: Write>(app: &mut UiApp, reader: &mut R, writer: &mut W, auth: &ControlAuth) -> io::Result<bool> {
    serve_control_stream_with_handler(app, reader, writer, auth, dispatch_request)
}

/// Serve authenticated JSON-lines requests over `reader`/`writer` while invoking `on_post_request`
/// before emitting each response, returning `Ok(true)` when `app.quit` stopped the stream.
///
/// # Errors
/// Returns an I/O error on underlying stream failure or oversized lines exceeding [`MAX_CONTROL_LINE_BYTES`].
pub fn serve_control_stream_with_quit_and_hook<R: BufRead, W: Write, F>(
    app: &mut UiApp,
    reader: &mut R,
    writer: &mut W,
    auth: &ControlAuth,
    mut on_post_request: F,
) -> io::Result<bool>
where
    F: FnMut(&UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>,
{
    serve_control_stream_with_handler(app, reader, writer, auth, |app_ref, req| dispatch_request_with_hook(app_ref, req, &mut on_post_request))
}

/// Convenience wrapper around [`serve_control_stream_with_quit`] that validates a raw token string.
///
/// # Errors
/// Returns `InvalidInput` if `token` is invalid, or any underlying stream I/O error.
pub fn serve_control_stream_with_quit_and_token<R: BufRead, W: Write>(
    app: &mut UiApp,
    reader: &mut R,
    writer: &mut W,
    token: &str,
) -> io::Result<bool> {
    let auth = ControlAuth::from_token(token).map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    serve_control_stream_with_quit(app, reader, writer, &auth)
}

pub(in crate::control_io) fn serve_control_stream_with_handler<R, W, F>(
    app: &mut UiApp,
    reader: &mut R,
    writer: &mut W,
    auth: &ControlAuth,
    handler: F,
) -> io::Result<bool>
where
    R: BufRead,
    W: Write,
    F: FnMut(&mut UiApp, ControlRequest) -> (ControlResponse, ControlLoopAction),
{
    match serve_control_stream_loop(app, reader, writer, auth, handler) {
        Ok(quit) => Ok(quit),
        // Drop only the stalled/idle client connection so subsequent clients can connect promptly.
        Err(err) if matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Ok(false),
        Err(err) => Err(err),
    }
}

fn serve_control_stream_loop<R, W, F>(app: &mut UiApp, reader: &mut R, writer: &mut W, auth: &ControlAuth, mut handler: F) -> io::Result<bool>
where
    R: BufRead,
    W: Write,
    F: FnMut(&mut UiApp, ControlRequest) -> (ControlResponse, ControlLoopAction),
{
    let mut auth_state = ControlConnAuthState::default();
    loop {
        let max_line_bytes = if auth_state.authenticated { MAX_CONTROL_LINE_BYTES } else { MAX_PRE_AUTH_CONTROL_LINE_BYTES };
        let raw_bytes = match read_bounded_control_line(reader, max_line_bytes) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Ok(false),
            Err(err) => {
                if err.kind() == io::ErrorKind::InvalidData {
                    let resp = ControlResponse::err(Value::String(String::new()), err.to_string());
                    let _ = write_control_line(writer, &serialize_response(&resp));
                }
                return Err(err);
            }
        };
        let line = match std::str::from_utf8(&raw_bytes) {
            Ok(line) => line,
            Err(err) => {
                let resp = ControlResponse::err(Value::String(String::new()), format!("control line is not valid UTF-8: {err}"));
                write_control_line(writer, &serialize_response(&resp))?;
                continue;
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_http_request_line(trimmed) {
            writer.write_all(CONTROL_HTTP_FORBIDDEN_RESPONSE.as_bytes())?;
            writer.flush()?;
            return Ok(false);
        }
        let (response_json, action) = handle_authenticated_control_line(app, trimmed, auth, &mut auth_state, &mut handler);
        write_control_line(writer, &response_json)?;
        if action == ControlLoopAction::Quit {
            return Ok(true);
        }
    }
}

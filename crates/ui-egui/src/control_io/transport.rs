//! Loopback TCP listener, bounded JSON-lines framing, HTTP rejection, and auth handshake.

use std::collections::VecDeque;
use std::io::{self, BufRead, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use curvebook_doc::ErrorCode;
use curvebook_engine::EngineError;
use curvebook_platform::ControlAuth;
use serde_json::{Map, Value, json};

use crate::UiApp;

use super::dispatch::{dispatch_request, dispatch_request_with_hook};
use super::host_routing;
use super::{ControlLoopAction, ControlPostRequestContext, ControlRequest, ControlResponse};

/// Maximum concurrent authenticated control client connections.
pub const MAX_AUTHENTICATED_CONTROL_CLIENTS: usize = 32;

/// Maximum concurrent unauthenticated (pre-auth) control client connections before oldest is evicted.
pub const MAX_PRE_AUTH_CONTROL_CLIENTS: usize = 16;

/// Hard ceiling on live unauthenticated (pre-auth) client handler threads across active and draining evicted slots.
pub const MAX_LIVE_PRE_AUTH_CONTROL_THREADS: usize = MAX_PRE_AUTH_CONTROL_CLIENTS * 2;

/// Bounded capacity of the inbound control request queue shared between client threads and the consumer loop.
pub const CONTROL_REQUEST_QUEUE_CAPACITY: usize = MAX_AUTHENTICATED_CONTROL_CLIENTS + MAX_PRE_AUTH_CONTROL_CLIENTS;

/// Connection-wide wall-clock lifetime permitted for an unauthenticated control client to authenticate.
pub const CONTROL_PRE_AUTH_LIFETIME: std::time::Duration = std::time::Duration::from_secs(2);

/// Maximum authentication failures permitted on a pre-auth control connection before closing it.
pub const MAX_PRE_AUTH_FAILURES: usize = 3;

/// Maximum empty or whitespace-only lines permitted on a pre-auth control connection before closing it.
pub const MAX_PRE_AUTH_EMPTY_LINES: usize = 8;

/// Brief backoff delay applied after a failed pre-auth attempt before reading the next frame.
pub const CONTROL_AUTH_FAILURE_DELAY: std::time::Duration = std::time::Duration::from_millis(25);

/// Hard bound per JSON-lines control request/response frame (16 MiB).
pub const MAX_CONTROL_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum bytes buffered for a single control line before a connection completes authentication
/// (`RV-12`, 64 KiB; caps 32 unauthenticated connections to <= 2 MiB total).
pub const MAX_PRE_AUTH_CONTROL_LINE_BYTES: usize = 64 * 1024;

/// Idle read/write timeout applied to each accepted local control TCP connection so stalled clients
/// cannot starve subsequent callers (`R1-S10-04`).
pub const CONTROL_CLIENT_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Maximum wall-clock time permitted to finish reading a started newline-delimited control frame
/// regardless of 1-byte slowloris trickle progress (`RV-12`).
pub const CONTROL_LINE_READ_DEADLINE: std::time::Duration = CONTROL_CLIENT_IDLE_TIMEOUT;

const OVERSIZED_READER_DRAIN_WINDOW: std::time::Duration = std::time::Duration::from_millis(50);

/// HTTP 403 response emitted immediately when an HTTP client hits the raw control socket.
pub const CONTROL_HTTP_FORBIDDEN_RESPONSE: &str = "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nForbidden\n";

const HTTP_REQUEST_METHODS: &[&str] = &["POST", "GET", "PUT", "DELETE", "HEAD", "OPTIONS", "PATCH", "TRACE", "CONNECT", "PRI"];

fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    let n = needle.as_bytes();
    !n.is_empty() && haystack.as_bytes().windows(n.len()).any(|win| win.eq_ignore_ascii_case(n))
}

fn has_http_method_prefix(trimmed: &str) -> bool {
    let bytes = trimmed.as_bytes();
    HTTP_REQUEST_METHODS.iter().any(|method| {
        let len = method.len();
        bytes.get(..len).is_some_and(|head| head.eq_ignore_ascii_case(method.as_bytes()))
            && bytes.get(len).is_some_and(|next| *next == b' ' || *next == b'\t')
    })
}

/// Detect whether `line` looks like an HTTP request line (e.g. `POST / HTTP/1.1` from browser `fetch`/form).
#[must_use]
pub fn is_http_request_line(line: &str) -> bool {
    let trimmed = line.trim();
    if has_http_method_prefix(trimmed) {
        return true;
    }
    if trimmed.starts_with('{') {
        return false;
    }
    contains_ascii_case_insensitive(trimmed, "HTTP/1.")
        || contains_ascii_case_insensitive(trimmed, "HTTP/2.")
        || contains_ascii_case_insensitive(trimmed, "HTTP/0.")
        || contains_ascii_case_insensitive(trimmed, "HTTP/2 ")
        || trimmed.eq_ignore_ascii_case("HTTP/2")
}

/// Parse a CLI or environment TCP control port (`1..=65535`).
///
/// # Errors
/// Returns a descriptive error string when `raw` is not an integer in `1..=65535`.
pub fn parse_control_port(raw: &str) -> Result<u16, String> {
    let trimmed = raw.trim();
    let port: u16 = trimmed.parse().map_err(|_| format!("invalid TCP port `{raw}`: expected 1..=65535"))?;
    if port == 0 {
        return Err(String::from("control port must be in 1..=65535 (port 0 is not valid for --control)"));
    }
    Ok(port)
}

/// Validate that `addr` targets a loopback interface (`127.0.0.1` / `::1`) only.
///
/// # Errors
/// Returns an error if `addr.ip()` is non-loopback (such as `0.0.0.0` or a LAN IP).
pub fn validate_loopback_addr(addr: SocketAddr) -> Result<SocketAddr, String> {
    if !addr.ip().is_loopback() {
        return Err(format!("refusing non-loopback control bind address {addr}; only loopback addresses are permitted"));
    }
    Ok(addr)
}

/// Bind a loopback-only TCP listener for `--control` JSON-lines automation.
///
/// # Errors
/// Returns `InvalidInput` if `addr` is non-loopback, or any underlying socket bind error.
pub fn bind_control_tcp_listener(addr: SocketAddr) -> io::Result<TcpListener> {
    if !addr.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("refusing non-loopback control bind address {addr}; only loopback addresses are permitted"),
        ));
    }
    TcpListener::bind(addr)
}

/// Build an eviction shutdown callback for an accepted loopback control [`TcpStream`].
///
/// Returns `None` for non-TCP test streams or any stream whose local address is not loopback.
#[must_use]
pub fn build_control_stream_evict_hook<S: 'static>(stream: &S) -> Option<Box<dyn FnOnce() + Send>> {
    let tcp = (stream as &dyn std::any::Any).downcast_ref::<TcpStream>()?;
    if !tcp.local_addr().is_ok_and(|addr| addr.ip().is_loopback()) {
        return None;
    }
    let clone = tcp.try_clone().ok()?;
    Some(Box::new(move || {
        let _ = clone.shutdown(Shutdown::Both);
    }))
}

/// Accept and process JSON-lines control connections from `listener` until `app.quit` or accept error.
///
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

struct PreAuthEntry {
    id: u64,
    evicted: Arc<AtomicBool>,
    evict_hook: Option<Box<dyn FnOnce() + Send>>,
}

struct ControlClientPoolInner {
    max_authenticated: usize,
    max_pre_auth: usize,
    max_live_pre_auth_threads: usize,
    next_id: AtomicU64,
    authenticated_count: AtomicUsize,
    live_pre_auth_threads: AtomicUsize,
    pre_auth_queue: curvebook_platform::sync::Mutex<VecDeque<PreAuthEntry>>,
}

/// Separate pre-auth (bounded FIFO eviction) and authenticated client pool manager for control servers.
#[derive(Clone)]
pub struct ControlClientPool {
    inner: Arc<ControlClientPoolInner>,
}

impl Default for ControlClientPool {
    fn default() -> Self {
        Self::new()
    }
}

impl ControlClientPool {
    /// Create a pool with default limits ([`MAX_AUTHENTICATED_CONTROL_CLIENTS`] and [`MAX_PRE_AUTH_CONTROL_CLIENTS`]).
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(MAX_AUTHENTICATED_CONTROL_CLIENTS, MAX_PRE_AUTH_CONTROL_CLIENTS)
    }

    /// Create a pool with explicit authenticated and pre-auth caps.
    #[must_use]
    pub fn with_limits(max_authenticated: usize, max_pre_auth: usize) -> Self {
        Self {
            inner: Arc::new(ControlClientPoolInner {
                max_authenticated,
                max_pre_auth,
                max_live_pre_auth_threads: max_pre_auth.saturating_mul(2),
                next_id: AtomicU64::new(1),
                authenticated_count: AtomicUsize::new(0),
                live_pre_auth_threads: AtomicUsize::new(0),
                pre_auth_queue: curvebook_platform::sync::Mutex::named("control_client_pool.pre_auth", VecDeque::new()),
            }),
        }
    }

    /// Current number of active authenticated clients.
    #[must_use]
    pub fn authenticated_count(&self) -> usize {
        self.inner.authenticated_count.load(Ordering::Acquire)
    }

    /// Current number of active unauthenticated (pre-auth) clients.
    #[must_use]
    pub fn pre_auth_count(&self) -> usize {
        self.inner.pre_auth_queue.lock().map_or(0, |q| q.len())
    }

    /// Current number of live unauthenticated (pre-auth) client handler threads, including draining evicted slots.
    #[must_use]
    pub fn live_pre_auth_thread_count(&self) -> usize {
        self.inner.live_pre_auth_threads.load(Ordering::Acquire)
    }
}

/// Failure reason when admitting a new pre-auth control-plane client slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlAdmissionError {
    /// Authenticated client pool is already at `max_authenticated`.
    AuthenticatedPoolFull,
    /// Pre-auth admission is disabled (`max_pre_auth == 0`).
    PreAuthDisabled,
    /// Live pre-auth handler threads (including draining evicted handlers) reached `max_live_pre_auth_threads`.
    LiveThreadCeilingReached,
    /// Internal pre-auth queue lock was poisoned.
    QueueLockPoisoned,
}

impl std::fmt::Display for ControlAdmissionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AuthenticatedPoolFull => f.write_str("authenticated control client pool is full"),
            Self::PreAuthDisabled => f.write_str("pre-auth control client admission is disabled"),
            Self::LiveThreadCeilingReached => f.write_str("live pre-auth control client thread ceiling reached"),
            Self::QueueLockPoisoned => f.write_str("control client pre-auth queue lock poisoned"),
        }
    }
}

impl std::error::Error for ControlAdmissionError {}

impl ControlClientPool {
    /// Admit a new pre-auth client slot.
    ///
    /// Returns [`ControlAdmissionError`] when the authenticated pool is already at capacity,
    /// pre-auth admission is disabled, or live pre-auth client threads (including draining evicted
    /// handlers) have reached the ceiling. When the pre-auth pool is full and below the live thread
    /// ceiling, the oldest unauthenticated connection is evicted (its `evicted` flag is set and its
    /// `evict_hook` is invoked outside the lock) before admitting the new connection.
    ///
    /// # Errors
    /// Returns [`ControlAdmissionError`] when the pool cannot admit a new pre-auth slot.
    pub fn admit_pre_auth(&self, evict_hook: Option<Box<dyn FnOnce() + Send>>) -> Result<ControlClientSlotGuard, ControlAdmissionError> {
        if self.inner.authenticated_count.load(Ordering::Acquire) >= self.inner.max_authenticated {
            return Err(ControlAdmissionError::AuthenticatedPoolFull);
        }
        if self.inner.max_pre_auth == 0 {
            return Err(ControlAdmissionError::PreAuthDisabled);
        }
        if self.inner.live_pre_auth_threads.load(Ordering::Acquire) >= self.inner.max_live_pre_auth_threads {
            return Err(ControlAdmissionError::LiveThreadCeilingReached);
        }
        let mut evicted_hooks: Vec<Box<dyn FnOnce() + Send>> = Vec::new();
        let (id, evicted) = {
            let Ok(mut queue) = self.inner.pre_auth_queue.lock() else {
                return Err(ControlAdmissionError::QueueLockPoisoned);
            };
            if self.inner.authenticated_count.load(Ordering::Acquire) >= self.inner.max_authenticated {
                return Err(ControlAdmissionError::AuthenticatedPoolFull);
            }
            if self.inner.live_pre_auth_threads.load(Ordering::Acquire) >= self.inner.max_live_pre_auth_threads {
                return Err(ControlAdmissionError::LiveThreadCeilingReached);
            }
            while queue.len() >= self.inner.max_pre_auth {
                if let Some(mut oldest) = queue.pop_front() {
                    oldest.evicted.store(true, Ordering::Release);
                    if let Some(hook) = oldest.evict_hook.take() {
                        evicted_hooks.push(hook);
                    }
                }
            }
            let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
            let evicted = Arc::new(AtomicBool::new(false));
            queue.push_back(PreAuthEntry { id, evicted: Arc::clone(&evicted), evict_hook });
            self.inner.live_pre_auth_threads.fetch_add(1, Ordering::AcqRel);
            (id, evicted)
        };
        for hook in evicted_hooks {
            hook();
        }
        Ok(ControlClientSlotGuard { pool: self.clone(), id, evicted, state: ControlClientSlotState::PreAuth })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlClientSlotState {
    PreAuth,
    Authenticated,
    Released,
}

/// RAII slot guard representing one client connection in either the pre-auth or authenticated pool.
pub struct ControlClientSlotGuard {
    pool: ControlClientPool,
    id: u64,
    evicted: Arc<AtomicBool>,
    state: ControlClientSlotState,
}

impl ControlClientSlotGuard {
    /// Whether this pre-auth slot has been evicted to make room for a newer connection.
    #[must_use]
    pub fn is_evicted(&self) -> bool {
        self.evicted.load(Ordering::Acquire)
    }

    /// Shared eviction flag observed by bounded pre-auth read loops.
    #[must_use]
    pub fn evicted_flag(&self) -> &Arc<AtomicBool> {
        &self.evicted
    }

    /// Whether this slot has already been promoted to the authenticated pool.
    #[must_use]
    pub fn is_authenticated(&self) -> bool {
        self.state == ControlClientSlotState::Authenticated
    }

    /// Promote this slot from the pre-auth queue into the authenticated pool.
    ///
    /// Idempotent once promoted. Returns `false` if the slot was already evicted or if the
    /// authenticated pool reached capacity concurrently.
    pub fn promote_to_authenticated(&mut self) -> bool {
        match self.state {
            ControlClientSlotState::Authenticated => return true,
            ControlClientSlotState::Released => return false,
            ControlClientSlotState::PreAuth => {}
        }
        if let Ok(mut queue) = self.pool.inner.pre_auth_queue.lock()
            && let Some(pos) = queue.iter().position(|entry| entry.id == self.id)
        {
            let _ = queue.remove(pos);
        }
        self.pool.inner.live_pre_auth_threads.fetch_sub(1, Ordering::AcqRel);
        if self.is_evicted() {
            self.state = ControlClientSlotState::Released;
            return false;
        }
        let max_auth = self.pool.inner.max_authenticated;
        let reserved =
            self.pool.inner.authenticated_count.try_update(Ordering::AcqRel, Ordering::Acquire, |c| (c < max_auth).then_some(c + 1)).is_ok();
        if reserved {
            self.state = ControlClientSlotState::Authenticated;
            true
        } else {
            self.state = ControlClientSlotState::Released;
            false
        }
    }
}

impl Drop for ControlClientSlotGuard {
    fn drop(&mut self) {
        match self.state {
            ControlClientSlotState::PreAuth => {
                if let Ok(mut queue) = self.pool.inner.pre_auth_queue.lock()
                    && let Some(pos) = queue.iter().position(|entry| entry.id == self.id)
                {
                    let _ = queue.remove(pos);
                }
                self.pool.inner.live_pre_auth_threads.fetch_sub(1, Ordering::AcqRel);
            }
            ControlClientSlotState::Authenticated => {
                self.pool.inner.authenticated_count.fetch_sub(1, Ordering::AcqRel);
            }
            ControlClientSlotState::Released => {}
        }
        self.state = ControlClientSlotState::Released;
    }
}

struct HeadlessClientRequest {
    line: String,
    conn_authenticated: bool,
    reply_tx: std::sync::mpsc::Sender<HeadlessClientReply>,
}

struct HeadlessClientReply {
    response_json: String,
    conn_authenticated: bool,
    quit: bool,
}

struct AuthenticatedLineOutcome {
    response_json: String,
    action: ControlLoopAction,
}

struct ListenerBlockingGuard<'a>(&'a TcpListener);

impl Drop for ListenerBlockingGuard<'_> {
    fn drop(&mut self) {
        let _ = self.0.set_nonblocking(false);
    }
}

pub(super) fn serve_control_listener_with_handler<F>(app: &mut UiApp, listener: &TcpListener, auth: &ControlAuth, mut handler: F) -> io::Result<()>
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
                    let mut conn_auth = req.conn_authenticated;
                    let outcome = handle_authenticated_control_line_outcome(app, &req.line, auth, &mut conn_auth, &mut handler);
                    let quit = outcome.action == ControlLoopAction::Quit;
                    let _ = req.reply_tx.send(HeadlessClientReply { response_json: outcome.response_json, conn_authenticated: conn_auth, quit });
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

fn guard_control_line(line: &str, f: impl FnOnce() -> (String, ControlLoopAction)) -> (String, ControlLoopAction) {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(output) => output,
        Err(payload) => (serialize_response(&panic_control_response(extract_best_effort_request_id(line), &*payload)), ControlLoopAction::Continue),
    }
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

enum PreAuthFrameVerdict {
    Unauthorized(String),
    AuthHandshakeOk(String),
    InlineTokenCommandOk,
}

fn evaluate_pre_auth_line(trimmed: &str, auth: &ControlAuth) -> PreAuthFrameVerdict {
    let Ok(raw) = serde_json::from_str::<Value>(trimmed) else {
        return PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(
            Value::String(String::new()),
            "authentication required",
        )));
    };
    let Some(obj) = raw.as_object() else {
        return PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(
            Value::String(String::new()),
            "authentication required",
        )));
    };
    let id = obj.get("id").cloned().unwrap_or_else(|| Value::String(String::new()));
    let raw_method = obj.get("method").or_else(|| obj.get("op")).and_then(Value::as_str).map(str::trim);
    if raw_method == Some("auth") {
        let valid = extract_auth_handshake_token(obj).is_some_and(|tok| auth.verify(tok));
        if valid {
            return PreAuthFrameVerdict::AuthHandshakeOk(serialize_response(&ControlResponse::ok(id, json!({ "authenticated": true }))));
        }
        return PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(
            id,
            "invalid or missing control authentication token",
        )));
    }
    if let Err(reason) = authorize_request_envelope(obj, auth, false) {
        return PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(id, reason)));
    }
    PreAuthFrameVerdict::InlineTokenCommandOk
}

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

fn send_headless_request_authenticated_with_deadline(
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
    let mut conn_authenticated = false;
    let pre_auth_deadline = Instant::now() + CONTROL_PRE_AUTH_LIFETIME;
    let mut pre_auth_failures: usize = 0;
    let mut pre_auth_empty_lines: usize = 0;

    loop {
        let is_authed = conn_authenticated || slot.is_authenticated();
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
            match evaluate_pre_auth_line(trimmed, auth) {
                PreAuthFrameVerdict::Unauthorized(response_json) => {
                    write_control_line(&mut stream, &response_json)?;
                    if record_pre_auth_failure(&mut pre_auth_failures, shutdown, slot.evicted_flag().as_ref(), pre_auth_deadline) {
                        return Ok(());
                    }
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
                    conn_authenticated = true;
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
        let msg = HeadlessClientRequest { line: trimmed.to_owned(), conn_authenticated, reply_tx };
        if !send_headless_request_authenticated(req_tx, msg, shutdown) {
            return Ok(());
        }
        let Some(reply) = recv_control_reply_bounded(&reply_rx, shutdown, None, None) else {
            return Ok(());
        };
        conn_authenticated = reply.conn_authenticated;
        if reply.quit {
            let _ = write_control_line(&mut stream, &reply.response_json);
            return Ok(());
        }
        write_control_line(&mut stream, &reply.response_json)?;
    }
}

/// Outcome of reading one bounded newline-delimited control frame while observing shutdown and deadlines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlLineReadStatus {
    Line(Vec<u8>),
    Eof,
    Oversized,
    IdleTimeout,
    Shutdown,
}

/// Read one bounded newline-terminated control frame while observing `shutdown`, idle timeout
/// ([`CONTROL_CLIENT_IDLE_TIMEOUT`]), and a hard per-line wall-clock deadline ([`CONTROL_LINE_READ_DEADLINE`]).
///
/// # Errors
/// Propagates underlying non-timeout `BufRead` errors.
pub fn read_bounded_control_line_with_shutdown<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
    shutdown: &std::sync::atomic::AtomicBool,
) -> io::Result<ControlLineReadStatus> {
    read_bounded_control_line_with_deadlines(reader, max_bytes, CONTROL_CLIENT_IDLE_TIMEOUT, CONTROL_LINE_READ_DEADLINE, shutdown)
}

/// Read one bounded newline-terminated control frame with explicit `idle_timeout` (before the first byte)
/// and `line_deadline` (total wall-clock budget once the first byte of the line arrives).
///
/// # Errors
/// Propagates underlying non-timeout `BufRead` errors.
pub fn read_bounded_control_line_with_deadlines<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
    idle_timeout: std::time::Duration,
    line_deadline: std::time::Duration,
    shutdown: &AtomicBool,
) -> io::Result<ControlLineReadStatus> {
    read_bounded_control_line_with_eviction(reader, max_bytes, idle_timeout, line_deadline, None, shutdown, None)
}

/// Read one bounded newline-terminated control frame with explicit `idle_timeout`, `line_deadline`,
/// optional connection-wide `hard_deadline`, `shutdown`, and optional per-slot `evicted` flag.
///
/// # Errors
/// Propagates underlying non-timeout `BufRead` errors.
pub fn read_bounded_control_line_with_eviction<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
    idle_timeout: std::time::Duration,
    line_deadline: std::time::Duration,
    hard_deadline: Option<std::time::Instant>,
    shutdown: &AtomicBool,
    evicted: Option<&AtomicBool>,
) -> io::Result<ControlLineReadStatus> {
    read_bounded_control_line_core(reader, max_bytes, Some(BoundedLineTimeout { idle_timeout, line_deadline, hard_deadline, shutdown, evicted }))
}

struct BoundedLineTimeout<'a> {
    idle_timeout: std::time::Duration,
    line_deadline: std::time::Duration,
    hard_deadline: Option<std::time::Instant>,
    shutdown: &'a AtomicBool,
    evicted: Option<&'a AtomicBool>,
}

fn read_bounded_control_line_core<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
    timeout: Option<BoundedLineTimeout<'_>>,
) -> io::Result<ControlLineReadStatus> {
    use std::time::Instant;

    let mut line = Vec::new();
    let idle_start = Instant::now();
    let mut line_start: Option<Instant> = None;
    loop {
        if let Some(ref t) = timeout {
            if t.shutdown.load(Ordering::Acquire) || t.evicted.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return Ok(ControlLineReadStatus::Shutdown);
            }
            if t.hard_deadline.is_some_and(|d| Instant::now() >= d)
                || has_control_line_deadline_expired(idle_start, line_start, t.idle_timeout, t.line_deadline)
            {
                return Ok(ControlLineReadStatus::IdleTimeout);
            }
        }
        match reader.fill_buf() {
            Ok([]) => {
                return Ok(if line.is_empty() { ControlLineReadStatus::Eof } else { ControlLineReadStatus::Line(line) });
            }
            Ok(avail) => {
                let started = *line_start.get_or_insert_with(Instant::now);
                if let Some(newline_pos) = avail.iter().position(|&b| b == b'\n') {
                    let take = newline_pos + 1;
                    if line.len().saturating_add(take) > max_bytes {
                        return Ok(ControlLineReadStatus::Oversized);
                    }
                    let Some(slice) = avail.get(..take) else {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "line take slice out of bounds"));
                    };
                    line.extend_from_slice(slice);
                    reader.consume(take);
                    return Ok(ControlLineReadStatus::Line(line));
                }
                if line.len().saturating_add(avail.len()) > max_bytes {
                    return Ok(ControlLineReadStatus::Oversized);
                }
                line.extend_from_slice(avail);
                let consumed = avail.len();
                reader.consume(consumed);
                if let Some(ref t) = timeout
                    && (started.elapsed() >= t.line_deadline || t.hard_deadline.is_some_and(|d| Instant::now() >= d))
                {
                    return Ok(ControlLineReadStatus::IdleTimeout);
                }
            }
            Err(err) if matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                let Some(ref t) = timeout else {
                    return Err(err);
                };
                if t.shutdown.load(Ordering::Acquire) || t.evicted.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                    return Ok(ControlLineReadStatus::Shutdown);
                }
                if t.hard_deadline.is_some_and(|d| Instant::now() >= d)
                    || has_control_line_deadline_expired(idle_start, line_start, t.idle_timeout, t.line_deadline)
                {
                    return Ok(ControlLineReadStatus::IdleTimeout);
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}

fn has_control_line_deadline_expired(
    idle_start: std::time::Instant,
    line_start: Option<std::time::Instant>,
    idle_timeout: std::time::Duration,
    line_deadline: std::time::Duration,
) -> bool {
    match line_start {
        Some(started) => started.elapsed() >= line_deadline,
        None => idle_start.elapsed() >= idle_timeout,
    }
}

/// Briefly drain remaining bytes of an oversized control frame so the peer can observe the error response cleanly.
pub fn drain_oversized_control_reader_briefly<R: BufRead>(reader: &mut R) {
    let deadline = std::time::Instant::now() + OVERSIZED_READER_DRAIN_WINDOW;
    let mut drained = 0usize;
    while drained <= MAX_CONTROL_LINE_BYTES && std::time::Instant::now() < deadline {
        match reader.fill_buf() {
            Ok([]) | Err(_) => break,
            Ok(avail) => {
                if let Some(nl_pos) = avail.iter().position(|&b| b == b'\n') {
                    reader.consume(nl_pos + 1);
                    break;
                }
                let n = avail.len();
                drained = drained.saturating_add(n);
                reader.consume(n);
            }
        }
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

pub(super) fn serve_control_stream_with_handler<R, W, F>(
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
    let mut connection_authenticated = false;
    loop {
        let max_line_bytes = if connection_authenticated { MAX_CONTROL_LINE_BYTES } else { MAX_PRE_AUTH_CONTROL_LINE_BYTES };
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
        let (response_json, action) = handle_authenticated_control_line(app, trimmed, auth, &mut connection_authenticated, &mut handler);
        write_control_line(writer, &response_json)?;
        if action == ControlLoopAction::Quit {
            return Ok(true);
        }
    }
}

fn handle_authenticated_control_line<F>(
    app: &mut UiApp,
    line: &str,
    auth: &ControlAuth,
    connection_authenticated: &mut bool,
    handler: &mut F,
) -> (String, ControlLoopAction)
where
    F: FnMut(&mut UiApp, ControlRequest) -> (ControlResponse, ControlLoopAction),
{
    let outcome = handle_authenticated_control_line_outcome(app, line, auth, connection_authenticated, handler);
    (outcome.response_json, outcome.action)
}

fn handle_authenticated_control_line_outcome<F>(
    app: &mut UiApp,
    line: &str,
    auth: &ControlAuth,
    connection_authenticated: &mut bool,
    handler: &mut F,
) -> AuthenticatedLineOutcome
where
    F: FnMut(&mut UiApp, ControlRequest) -> (ControlResponse, ControlLoopAction),
{
    match catch_unwind(AssertUnwindSafe(|| process_authenticated_line(app, line, auth, connection_authenticated, handler))) {
        Ok(outcome) => outcome,
        Err(payload) => AuthenticatedLineOutcome {
            response_json: serialize_response(&panic_control_response(extract_best_effort_request_id(line), &*payload)),
            action: ControlLoopAction::Continue,
        },
    }
}

fn process_authenticated_line<F>(
    app: &mut UiApp,
    line: &str,
    auth: &ControlAuth,
    connection_authenticated: &mut bool,
    handler: &mut F,
) -> AuthenticatedLineOutcome
where
    F: FnMut(&mut UiApp, ControlRequest) -> (ControlResponse, ControlLoopAction),
{
    let raw: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(err) => {
            let resp = if *connection_authenticated {
                ControlResponse::err(Value::String(String::new()), format!("invalid control JSON: {err}"))
            } else {
                unauthorized_control_response(Value::String(String::new()), "authentication required")
            };
            return AuthenticatedLineOutcome { response_json: serialize_response(&resp), action: ControlLoopAction::Continue };
        }
    };
    let Some(obj) = raw.as_object() else {
        let resp = if *connection_authenticated {
            ControlResponse::err(Value::String(String::new()), "control request must be a JSON object")
        } else {
            unauthorized_control_response(Value::String(String::new()), "authentication required")
        };
        return AuthenticatedLineOutcome { response_json: serialize_response(&resp), action: ControlLoopAction::Continue };
    };

    let id = obj.get("id").cloned().unwrap_or_else(|| Value::String(String::new()));
    let raw_method = obj.get("method").or_else(|| obj.get("op")).and_then(Value::as_str).map(str::trim);

    if raw_method == Some("auth") {
        let valid = extract_auth_handshake_token(obj).is_some_and(|tok| auth.verify(tok));
        *connection_authenticated = valid;
        let resp = if valid {
            ControlResponse::ok(id, json!({ "authenticated": true }))
        } else {
            unauthorized_control_response(id, "invalid or missing control authentication token")
        };
        return AuthenticatedLineOutcome { response_json: serialize_response(&resp), action: ControlLoopAction::Continue };
    }

    if let Err(reason) = authorize_request_envelope(obj, auth, *connection_authenticated) {
        return AuthenticatedLineOutcome {
            response_json: serialize_response(&unauthorized_control_response(id, reason)),
            action: ControlLoopAction::Continue,
        };
    }

    let Some(method) = raw_method.filter(|s| !s.is_empty()) else {
        let resp = ControlResponse::err(id, "missing non-empty 'method' or 'op' field");
        return AuthenticatedLineOutcome { response_json: serialize_response(&resp), action: ControlLoopAction::Continue };
    };

    let params = host_routing::normalize_control_request_params(method, obj);
    let req = ControlRequest { id, method: method.to_owned(), params };
    let (response, action) = handler(app, req);
    AuthenticatedLineOutcome { response_json: serialize_response(&response), action }
}

fn extract_auth_handshake_token(obj: &Map<String, Value>) -> Option<&str> {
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

fn authorize_request_envelope(obj: &Map<String, Value>, auth: &ControlAuth, connection_authenticated: bool) -> Result<(), &'static str> {
    if let Some(token_val) = obj.get("token") {
        let matched = token_val.as_str().is_some_and(|candidate| auth.verify(candidate));
        if matched {
            return Ok(());
        }
        return Err("invalid control authentication token");
    }
    if connection_authenticated {
        return Ok(());
    }
    Err("authentication required")
}

fn unauthorized_control_response(id: Value, detail: &str) -> ControlResponse {
    let message = format!("unauthorized: {detail}");
    ControlResponse {
        id,
        ok: false,
        result: Value::Null,
        error: Some(message.clone()),
        error_detail: Some(json!({
            "code": "unauthorized",
            "category": "policy",
            "message": message,
            "retryable": false,
            "remediation": "Authenticate with `{\"method\":\"auth\",\"params\":{\"token\":\"<token>\"}}` or include top-level `\"token\"`.",
        })),
    }
}

fn extract_panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(msg) = payload.downcast_ref::<&str>() {
        if msg.trim().is_empty() { String::from("empty panic payload") } else { (*msg).to_owned() }
    } else if let Some(msg) = payload.downcast_ref::<String>() {
        if msg.trim().is_empty() { String::from("empty panic payload") } else { msg.clone() }
    } else {
        String::from("unknown panic payload")
    }
}

fn panic_control_response(id: Value, payload: &(dyn std::any::Any + Send)) -> ControlResponse {
    let panic_msg = extract_panic_message(payload);
    let err = EngineError::with_code(ErrorCode::InternalPanic, format!("internal control panic: {panic_msg}"))
        .with_remediation("Inspect application state before retrying the control command.");
    ControlResponse::err_with_detail(id, err.into())
}

fn extract_best_effort_request_id(line: &str) -> Value {
    serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|val| val.as_object().and_then(|obj| obj.get("id")).cloned())
        .unwrap_or_else(|| Value::String(String::new()))
}

/// Handle a single in-process JSON-lines request against `app` and return serialized JSON response text.
///
/// Always emits a structured JSON [`ControlResponse`] even on parse, validation, or handler-panic failures.
#[must_use]
pub fn handle_control_line(app: &mut UiApp, line: &str) -> String {
    handle_control_line_with_action(app, line).0
}

/// Handle a single in-process JSON-lines request against `app` and return `(response_json, loop_action)`.
#[must_use]
pub fn handle_control_line_with_action(app: &mut UiApp, line: &str) -> (String, ControlLoopAction) {
    guard_control_line(line, || match parse_control_request(line) {
        Ok(req) => {
            let (response, action) = dispatch_request(app, req);
            (serialize_response(&response), action)
        }
        Err((id, message)) => (serialize_response(&ControlResponse::err(id, message)), ControlLoopAction::Continue),
    })
}

/// Parse a raw JSON-lines control request into a normalized [`ControlRequest`].
///
/// # Errors
/// Returns `(request_id, error_message)` if `line` is not valid JSON, not a JSON object,
/// or lacks a non-empty `method`/`op` field.
pub fn parse_control_request(line: &str) -> Result<ControlRequest, (Value, String)> {
    let raw: Value = serde_json::from_str(line).map_err(|err| (Value::String(String::new()), format!("invalid control JSON: {err}")))?;
    let Some(obj) = raw.as_object() else {
        return Err((Value::String(String::new()), String::from("control request must be a JSON object")));
    };
    let id = obj.get("id").cloned().unwrap_or_else(|| Value::String(String::new()));
    let Some(method) = obj.get("method").or_else(|| obj.get("op")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
        return Err((id, String::from("missing non-empty 'method' or 'op' field")));
    };

    let params = host_routing::normalize_control_request_params(method, obj);
    Ok(ControlRequest { id, method: method.to_owned(), params })
}

pub(super) fn serialize_response(resp: &ControlResponse) -> String {
    const FALLBACK: &str = "{\"id\":\"\",\"ok\":false,\"result\":null,\"error\":\"serialization failure\"}";
    let max_json_bytes = MAX_CONTROL_LINE_BYTES.saturating_sub(1);
    let Ok(encoded) = serde_json::to_string(resp) else {
        return String::from(FALLBACK);
    };
    if encoded.len() <= max_json_bytes {
        return encoded;
    }

    let bounded_id = match serde_json::to_string(&resp.id) {
        Ok(id_json) if id_json.len() <= 1024 => resp.id.clone(),
        _ => Value::String(String::new()),
    };
    let overflow = ControlResponse::err(
        bounded_id,
        format!("control response ({} bytes) exceeds maximum control line size of {MAX_CONTROL_LINE_BYTES} bytes", encoded.len()),
    );
    match serde_json::to_string(&overflow) {
        Ok(text) if text.len() <= max_json_bytes => text,
        _ => String::from(FALLBACK),
    }
}

fn read_bounded_control_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> io::Result<Option<Vec<u8>>> {
    match read_bounded_control_line_core(reader, max_bytes, None)? {
        ControlLineReadStatus::Line(bytes) => Ok(Some(bytes)),
        ControlLineReadStatus::Eof | ControlLineReadStatus::Shutdown | ControlLineReadStatus::IdleTimeout => Ok(None),
        ControlLineReadStatus::Oversized => Err(io::Error::new(io::ErrorKind::InvalidData, format!("control line exceeds {max_bytes} bytes"))),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, BufRead, BufReader, BufWriter, ErrorKind, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use curvebook_platform::ControlAuth;
    use serde_json::{Value, json};

    use super::{
        CONTROL_REQUEST_QUEUE_CAPACITY, ControlClientPool, MAX_LIVE_PRE_AUTH_CONTROL_THREADS, MAX_PRE_AUTH_CONTROL_CLIENTS,
        bind_control_tcp_listener, recv_control_reply_bounded, serve_control_listener_with_handler,
    };
    use crate::UiApp;
    use crate::control_io::{ControlLoopAction, ControlResponse};

    #[test]
    fn pre_auth_live_thread_ceiling_rejects_beyond_double_pre_auth_cap_until_evicted_guard_drops() {
        let pool = ControlClientPool::new();
        assert_eq!(MAX_LIVE_PRE_AUTH_CONTROL_THREADS, MAX_PRE_AUTH_CONTROL_CLIENTS * 2);

        // Wave 1: fill the 16 active pre-auth slots.
        let mut first_wave = Vec::with_capacity(MAX_PRE_AUTH_CONTROL_CLIENTS);
        for _ in 0..MAX_PRE_AUTH_CONTROL_CLIENTS {
            let slot = pool.admit_pre_auth(None).expect("wave 1 pre-auth admission must succeed");
            assert!(!slot.is_evicted());
            first_wave.push(slot);
        }
        assert_eq!(pool.pre_auth_count(), MAX_PRE_AUTH_CONTROL_CLIENTS);
        assert_eq!(pool.live_pre_auth_thread_count(), MAX_PRE_AUTH_CONTROL_CLIENTS);

        // Wave 2: admit 16 more while wave 1 guards remain alive (evicting wave 1, hitting ceiling 32).
        let mut second_wave = Vec::with_capacity(MAX_PRE_AUTH_CONTROL_CLIENTS);
        for _ in 0..MAX_PRE_AUTH_CONTROL_CLIENTS {
            let slot = pool.admit_pre_auth(None).expect("wave 2 pre-auth admission must succeed below live thread ceiling");
            assert!(!slot.is_evicted());
            second_wave.push(slot);
        }
        assert!(first_wave.iter().all(|slot| slot.is_evicted()));
        assert!(second_wave.iter().all(|slot| !slot.is_evicted()));
        assert_eq!(pool.pre_auth_count(), MAX_PRE_AUTH_CONTROL_CLIENTS);
        assert_eq!(pool.live_pre_auth_thread_count(), MAX_LIVE_PRE_AUTH_CONTROL_THREADS);

        // 33rd admission must be rejected immediately without evicting wave 2.
        assert!(pool.admit_pre_auth(None).is_err(), "33rd pre-auth admission must fail at live thread ceiling");
        assert!(!second_wave[0].is_evicted(), "rejected admission must not evict an active pre-auth slot");
        assert_eq!(pool.live_pre_auth_thread_count(), MAX_LIVE_PRE_AUTH_CONTROL_THREADS);

        // Dropping one evicted guard frees one live-thread slot and allows admission again.
        drop(first_wave.pop());
        assert_eq!(pool.live_pre_auth_thread_count(), MAX_LIVE_PRE_AUTH_CONTROL_THREADS - 1);
        let replacement = pool.admit_pre_auth(None).expect("dropping one evicted guard must allow a new admission");
        assert_eq!(pool.live_pre_auth_thread_count(), MAX_LIVE_PRE_AUTH_CONTROL_THREADS);
        assert!(second_wave[0].is_evicted());

        drop(replacement);
        drop(second_wave);
        drop(first_wave);
        assert_eq!(pool.live_pre_auth_thread_count(), 0);
        assert_eq!(pool.pre_auth_count(), 0);
    }

    #[test]
    fn headless_evicted_waiter_exits_promptly_and_authenticated_client_succeeds() -> Result<(), Box<dyn std::error::Error>> {
        // 1. Evicted waiter wakes from recv_control_reply_bounded within < 200 ms without receiving a reply.
        let (_reply_tx, reply_rx) = mpsc::channel::<u32>();
        let shutdown = Arc::new(AtomicBool::new(false));
        let evicted = Arc::new(AtomicBool::new(false));
        let evict_bg = Arc::clone(&evicted);
        let evictor = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            evict_bg.store(true, Ordering::Release);
        });
        let start = Instant::now();
        let reply = recv_control_reply_bounded(&reply_rx, &shutdown, Some(evicted.as_ref()), Some(Instant::now() + Duration::from_secs(2)));
        let elapsed = start.elapsed();
        let _ = evictor.join();
        assert!(reply.is_none(), "evicted waiter must return None without waiting for reply");
        assert!(elapsed < Duration::from_millis(200), "evicted waiter took {elapsed:?}, expected < 200ms");

        // 2. Deadline expiration also wakes promptly without waiting for a reply.
        let (_deadline_tx, deadline_rx) = mpsc::channel::<u32>();
        let dl_start = Instant::now();
        let dl_reply = recv_control_reply_bounded(&deadline_rx, &shutdown, None, Some(Instant::now() + Duration::from_millis(20)));
        assert!(dl_reply.is_none());
        assert!(dl_start.elapsed() < Duration::from_millis(200));

        // 2b. A reply queued immediately before shutdown (e.g. `app.quit`) must still be delivered,
        //     while an empty channel under shutdown returns None immediately.
        let (quit_tx, quit_rx) = mpsc::channel::<u32>();
        quit_tx.send(42)?;
        let shutdown_set = AtomicBool::new(true);
        assert_eq!(recv_control_reply_bounded(&quit_rx, &shutdown_set, None, None), Some(42));
        let (_empty_tx, empty_rx) = mpsc::channel::<u32>();
        let empty_start = Instant::now();
        assert_eq!(recv_control_reply_bounded(&empty_rx, &shutdown_set, None, None), None);
        assert!(empty_start.elapsed() < Duration::from_millis(100));

        // 3. End-to-end headless loopback server: flood pre-auth connections while consumer is briefly
        //    busy, verify evicted frames are skipped and a legitimate authenticated client succeeds.
        assert_eq!(CONTROL_REQUEST_QUEUE_CAPACITY, 48);
        let listener = match bind_control_tcp_listener(SocketAddr::from(([127, 0, 0, 1], 0))) {
            Err(err) if err.kind() == ErrorKind::PermissionDenied => return Ok(()),
            other => other?,
        };
        let addr = listener.local_addr()?;
        match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
            Ok(probe) => {
                drop(probe);
                let _ = listener.accept();
            }
            Err(err) if matches!(err.kind(), ErrorKind::PermissionDenied | ErrorKind::TimedOut) => return Ok(()),
            Err(err) => return Err(Box::new(err)),
        }

        let auth = ControlAuth::from_token("headless-eviction-bounds-secret")?;
        let server_auth = auth.clone();
        let release_gate = Arc::new(AtomicBool::new(false));
        let gate_bg = Arc::clone(&release_gate);
        let handler_calls = Arc::new(AtomicUsize::new(0));
        let calls_bg = Arc::clone(&handler_calls);
        let server = std::thread::spawn(move || -> std::io::Result<()> {
            let mut app = UiApp::new();
            serve_control_listener_with_handler(&mut app, &listener, &server_auth, move |_app, req| {
                calls_bg.fetch_add(1, Ordering::AcqRel);
                if req.method == "gate.hold" {
                    let deadline = Instant::now() + Duration::from_secs(2);
                    while !gate_bg.load(Ordering::Acquire) && Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    return (ControlResponse::ok(req.id, json!({ "released": true })), ControlLoopAction::Continue);
                }
                if req.method == "app.quit" {
                    return (ControlResponse::ok(req.id, json!({ "quit": true })), ControlLoopAction::Quit);
                }
                (ControlResponse::ok(req.id, json!({ "method": req.method })), ControlLoopAction::Continue)
            })
        });

        // Hold the consumer inside one authenticated request so queued pre-auth frames pile up and get evicted.
        let tok = auth.as_str().to_owned();
        let gate_tok = tok.clone();
        let gate_client = std::thread::spawn(move || -> std::io::Result<Value> {
            let conn = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
            conn.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut r = BufReader::new(conn.try_clone()?);
            let mut w = BufWriter::new(conn);
            w.write_all(format!("{{\"id\":\"gate\",\"method\":\"gate.hold\",\"token\":\"{gate_tok}\"}}\n").as_bytes())?;
            w.flush()?;
            let mut line = String::new();
            r.read_line(&mut line)?;
            serde_json::from_str(&line).map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e))
        });

        let wait_gate = Instant::now() + Duration::from_secs(1);
        while handler_calls.load(Ordering::Acquire) == 0 && Instant::now() < wait_gate {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(handler_calls.load(Ordering::Acquire), 1);

        // Open 24 pre-auth connections sending complete frames; the oldest 8 are FIFO-evicted while consumer is gated.
        let mut flood_conns = Vec::new();
        for i in 0..24usize {
            if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
                let _ = s.write_all(format!("{{\"id\":\"evict-{i}\",\"method\":\"ping\"}}\n").as_bytes());
                let _ = s.flush();
                flood_conns.push(s);
            }
        }
        // Release the gate and immediately send a legitimate authenticated request + quit.
        release_gate.store(true, Ordering::Release);
        let gate_resp = gate_client.join().map_err(|_| "gate client panicked")??;
        assert_eq!(gate_resp["ok"], json!(true));

        let legit = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
        legit.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut r = BufReader::new(legit.try_clone()?);
        let mut w = BufWriter::new(legit);
        w.write_all(format!("{{\"id\":\"ok-1\",\"method\":\"ping\",\"token\":\"{tok}\"}}\n").as_bytes())?;
        w.flush()?;
        let mut reply = String::new();
        r.read_line(&mut reply)?;
        let parsed: Value = serde_json::from_str(&reply)?;
        assert_eq!(parsed["ok"], json!(true));
        assert_eq!(parsed["id"], json!("ok-1"));

        w.write_all(format!("{{\"id\":\"bye\",\"method\":\"app.quit\",\"token\":\"{tok}\"}}\n").as_bytes())?;
        w.flush()?;
        reply.clear();
        let _ = r.read_line(&mut reply);

        drop(flood_conns);
        server.join().map_err(|_| "headless server panicked")??;
        Ok(())
    }

    fn connect_headless_rw(addr: SocketAddr) -> io::Result<(BufReader<TcpStream>, BufWriter<TcpStream>)> {
        let conn = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
        conn.set_read_timeout(Some(Duration::from_secs(2)))?;
        conn.set_write_timeout(Some(Duration::from_secs(2)))?;
        let r = BufReader::new(conn.try_clone()?);
        Ok((r, BufWriter::new(conn)))
    }

    fn send_headless_json(w: &mut BufWriter<TcpStream>, r: &mut BufReader<TcpStream>, req: &Value) -> io::Result<Value> {
        w.write_all(req.to_string().as_bytes())?;
        w.write_all(b"\n")?;
        w.flush()?;
        let mut line = String::new();
        r.read_line(&mut line)?;
        serde_json::from_str(&line).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))
    }

    fn assert_tcp_eof(r: &mut BufReader<TcpStream>) -> Result<(), Box<dyn std::error::Error>> {
        let mut extra = String::new();
        match r.read_line(&mut extra) {
            Ok(0) => Ok(()),
            Err(err) if matches!(err.kind(), ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof) => Ok(()),
            Ok(n) => Err(format!("expected closed socket after busy rejection, got {n} bytes: {extra:?}").into()),
            Err(err) => Err(Box::new(err)),
        }
    }

    #[test]
    fn headless_pre_auth_slot_cap_rejects_inline_token_mutation_and_quit_before_dispatch() -> Result<(), Box<dyn std::error::Error>> {
        use super::{MAX_AUTHENTICATED_CONTROL_CLIENTS, dispatch_request};

        let listener = match bind_control_tcp_listener(SocketAddr::from(([127, 0, 0, 1], 0))) {
            Err(err) if err.kind() == ErrorKind::PermissionDenied => return Ok(()),
            other => other?,
        };
        let addr = listener.local_addr()?;
        match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
            Ok(probe) => {
                drop(probe);
                let _ = listener.accept();
            }
            Err(err) if matches!(err.kind(), ErrorKind::PermissionDenied | ErrorKind::TimedOut) => return Ok(()),
            Err(err) => return Err(Box::new(err)),
        }

        let auth = ControlAuth::from_token("headless-slot-cap-preauth-secret")?;
        let server_auth = auth.clone();
        let handler_calls = Arc::new(AtomicUsize::new(0));
        let calls_bg = Arc::clone(&handler_calls);
        let server = std::thread::spawn(move || -> io::Result<usize> {
            let mut app = UiApp::new();
            serve_control_listener_with_handler(&mut app, &listener, &server_auth, move |ui, req| {
                calls_bg.fetch_add(1, Ordering::AcqRel);
                dispatch_request(ui, req)
            })?;
            Ok(app.document().data_sheets.len())
        });

        let tok = auth.as_str().to_owned();
        // Fill 31 authenticated slots via socket-thread `"auth"` handshakes.
        let mut held = Vec::with_capacity(MAX_AUTHENTICATED_CONTROL_CLIENTS);
        for i in 0..(MAX_AUTHENTICATED_CONTROL_CLIENTS - 1) {
            let (mut r, mut w) = connect_headless_rw(addr)?;
            let resp = send_headless_json(&mut w, &mut r, &json!({"id": format!("a-{i}"), "method": "auth", "params": {"token": tok}}))?;
            assert_eq!(resp["ok"], json!(true));
            held.push((r, w));
        }

        // Pre-admit 4 clients while 1 authenticated slot remains free; synchronize each with a bad probe
        // so all 4 are guaranteed inside `serve_headless_tcp_client` before slot 32 promotes.
        let (mut r32, mut w32) = connect_headless_rw(addr)?;
        let (mut r_bad, mut w_bad) = connect_headless_rw(addr)?;
        let (mut r_mut, mut w_mut) = connect_headless_rw(addr)?;
        let (mut r_quit, mut w_quit) = connect_headless_rw(addr)?;
        for (r, w) in [(&mut r_bad, &mut w_bad), (&mut r_mut, &mut w_mut), (&mut r_quit, &mut w_quit)] {
            let probe = send_headless_json(w, r, &json!({"id": "probe", "method": "ping", "token": "wrong"}))?;
            assert_eq!(probe.pointer("/error_detail/code"), Some(&json!("unauthorized")));
        }

        // Promote client 32 -> all 32 authenticated slots are now occupied; consumer handler still untouched.
        let auth32 = send_headless_json(&mut w32, &mut r32, &json!({"id": "a-31", "method": "auth", "params": {"token": tok}}))?;
        assert_eq!(auth32["ok"], json!(true));
        assert_eq!(handler_calls.load(Ordering::Acquire), 0, "pre-auth handshakes and failures must not touch consumer queue");

        // 1. Bad inline token while 32 slots are full returns unauthorized (never leaks busy slot state).
        let bad_resp = send_headless_json(
            &mut w_bad,
            &mut r_bad,
            &json!({"id": "bad-full", "method": "sheet.createData", "token": "still-wrong", "params": {"sheet_id": "bad-s"}}),
        )?;
        assert_eq!(bad_resp["ok"], json!(false));
        assert_eq!(bad_resp.pointer("/error_detail/code"), Some(&json!("unauthorized")));

        // 2. Valid inline token on a mutating command while 32 slots are full returns busy + closes without dispatch.
        let mut_resp = send_headless_json(
            &mut w_mut,
            &mut r_mut,
            &json!({"id": "mut-33", "method": "sheet.createData", "token": tok, "params": {"sheet_id": "blocked-s", "title": "Blocked"}}),
        )?;
        assert_eq!(mut_resp["ok"], json!(false));
        assert!(mut_resp["error"].as_str().is_some_and(|m| m.contains("busy")));
        assert_tcp_eof(&mut r_mut)?;

        // 3. Valid inline token on `app.quit` while 32 slots are full returns busy + closes without stopping server.
        let quit_resp = send_headless_json(&mut w_quit, &mut r_quit, &json!({"id": "quit-33", "method": "app.quit", "token": tok}))?;
        assert_eq!(quit_resp["ok"], json!(false));
        assert!(quit_resp["error"].as_str().is_some_and(|m| m.contains("busy")));
        assert_tcp_eof(&mut r_quit)?;
        assert_eq!(handler_calls.load(Ordering::Acquire), 0, "rejected inline-token frames must never execute on consumer");

        // Server is still alive: slot 32 responds to ping.
        let alive = send_headless_json(&mut w32, &mut r32, &json!({"id": "alive", "method": "ping"}))?;
        assert_eq!(alive["ok"], json!(true));

        // Release slot 32 and verify an inline-token connection keeps `conn_authenticated = false` on subsequent frames.
        drop((r32, w32));
        std::thread::sleep(Duration::from_millis(60));
        let (mut r_in, mut w_in) = connect_headless_rw(addr)?;
        let in1 = send_headless_json(&mut w_in, &mut r_in, &json!({"id": "in-1", "method": "ping", "token": tok}))?;
        assert_eq!(in1["ok"], json!(true));
        let in2 = send_headless_json(&mut w_in, &mut r_in, &json!({"id": "in-2", "method": "ping"}))?;
        assert_eq!(in2["ok"], json!(false));
        assert_eq!(in2.pointer("/error_detail/code"), Some(&json!("unauthorized")));
        let bye = send_headless_json(&mut w_in, &mut r_in, &json!({"id": "in-quit", "method": "app.quit", "token": tok}))?;
        assert_eq!(bye.pointer("/result/quit"), Some(&json!(true)));

        drop((r_bad, w_bad, r_mut, w_mut, r_quit, w_quit, r_in, w_in, held));
        let sheet_count = server.join().map_err(|_| "headless server panicked")??;
        assert_eq!(sheet_count, 0, "blocked inline-token sheet.createData must never mutate UiApp");
        Ok(())
    }

    #[test]
    fn headless_authenticated_send_respects_deadline_when_queue_saturated() -> Result<(), Box<dyn std::error::Error>> {
        use super::{HeadlessClientRequest, send_headless_request_authenticated_with_deadline};

        let (req_tx, req_rx) = mpsc::sync_channel::<HeadlessClientRequest>(1);
        let shutdown = AtomicBool::new(false);
        let (tx0, _rx0) = mpsc::channel();
        req_tx.try_send(HeadlessClientRequest { line: String::from("{}"), conn_authenticated: true, reply_tx: tx0 })?;

        let (tx1, _rx1) = mpsc::channel();
        let start = Instant::now();
        let sent = send_headless_request_authenticated_with_deadline(
            &req_tx,
            HeadlessClientRequest { line: String::from("{\"id\":1}"), conn_authenticated: true, reply_tx: tx1 },
            &shutdown,
            Duration::from_millis(60),
        );
        let elapsed = start.elapsed();
        assert!(!sent, "saturated queue must time out at send deadline");
        assert!(elapsed >= Duration::from_millis(45) && elapsed < Duration::from_millis(500), "unexpected send timeout elapsed {elapsed:?}");

        // When the consumer drains one slot before the deadline, send succeeds cleanly.
        let drainer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            let _ = req_rx.recv();
            req_rx.recv_timeout(Duration::from_millis(500)).ok().map(|r| r.line)
        });
        let (tx2, _rx2) = mpsc::channel();
        let delivered = send_headless_request_authenticated_with_deadline(
            &req_tx,
            HeadlessClientRequest { line: String::from("{\"id\":2}"), conn_authenticated: true, reply_tx: tx2 },
            &shutdown,
            Duration::from_millis(300),
        );
        assert!(delivered, "draining one queue slot before send deadline must allow delivery");
        let received = drainer.join().map_err(|_| "drainer panicked")?;
        assert_eq!(received.as_deref(), Some("{\"id\":2}"));
        Ok(())
    }
}

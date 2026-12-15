//! Loopback control transport limits, HTTP rejection heuristics, and TCP listener binding.

use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};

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

pub(super) const OVERSIZED_READER_DRAIN_WINDOW: std::time::Duration = std::time::Duration::from_millis(50);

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

/// Loopback-only (`127.0.0.1`) TCP listener wrapper for local IPC (e.g. single-instance handoff).
pub struct LoopbackListener {
    inner: TcpListener,
}

impl LoopbackListener {
    /// Bind an ephemeral `127.0.0.1:0` listener and return `(listener, bound_port)`.
    ///
    /// # Errors
    /// Returns any underlying OS socket bind or `local_addr` error.
    pub fn bind_ephemeral() -> io::Result<(Self, u16)> {
        let addr = SocketAddr::from(([127, 0, 0, 1], 0));
        let inner = bind_control_tcp_listener(addr)?;
        let port = inner.local_addr()?.port();
        Ok((Self { inner }, port))
    }

    /// Accept the next incoming loopback connection.
    ///
    /// # Errors
    /// Returns any underlying OS `accept` error.
    pub fn accept_stream(&self) -> io::Result<LoopbackStream> {
        let (stream, _) = self.inner.accept()?;
        Ok(LoopbackStream { inner: stream })
    }
}

/// Loopback-only (`127.0.0.1`) TCP stream wrapper for local IPC.
pub struct LoopbackStream {
    inner: TcpStream,
}

impl LoopbackStream {
    /// Connect to `127.0.0.1:<port>` with an explicit connect timeout.
    ///
    /// # Errors
    /// Returns any underlying OS connect or timeout error.
    pub fn connect(port: u16, timeout: std::time::Duration) -> io::Result<Self> {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let inner = TcpStream::connect_timeout(&addr, timeout)?;
        Ok(Self { inner })
    }

    /// Set read and write timeouts on this loopback stream.
    ///
    /// # Errors
    /// Returns any underlying OS socket option error.
    pub fn set_timeouts(&self, timeout: std::time::Duration) -> io::Result<()> {
        self.inner.set_read_timeout(Some(timeout))?;
        self.inner.set_write_timeout(Some(timeout))
    }

    /// Clone the underlying loopback socket handle for concurrent read/write use.
    ///
    /// # Errors
    /// Returns any underlying OS socket duplication error.
    pub fn try_clone(&self) -> io::Result<Self> {
        self.inner.try_clone().map(|inner| Self { inner })
    }
}

impl io::Read for LoopbackStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl io::Write for LoopbackStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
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

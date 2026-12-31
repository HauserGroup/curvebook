#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

//! Single-instance loopback file handoff for Windows and Linux desktop launches.
//!
//! When interactive desktop launches are active without `--new-instance`, `--control`,
//! `CURVEBOOK_CONTROL_PORT`, `CURVEBOOK_NO_PREFS`, or headless/test modes:
//!
//! - The primary instance binds a loopback-only TCP listener on `127.0.0.1:0`, generates a fresh
//!   256-bit hex secret via [`curvebook_platform::ControlAuth`], and atomically writes an
//!   owner-only `instance.json` (`{ version, port, token, pid }`) in `<data_dir>`.
//! - A secondary launch carrying file arguments reads `instance.json`, connects with a 1 s
//!   timeout, and sends a fresh `{ client_nonce }`. The primary answers with
//!   `{ server_nonce, server_proof }`. Only after verifying that proof does the secondary send
//!   `{ client_proof, paths }` (capped at 64 KiB and 128 paths), wait for `{"ok":true}`, and exit
//!   cleanly. The token itself never crosses the socket, and no reply is valid for another
//!   connection.
//! - Stale or unresponsive `instance.json` files are ignored and atomically replaced by the new
//!   primary instance.
//! - Accepted paths are enqueued into [`crate::os_open_file`] and raise/focus the active window.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use curvebook_platform::{ControlAuth, decode_hex_32, encode_hex_32};
use curvebook_ui_egui::control_io::{ControlLineReadStatus, LoopbackListener, LoopbackStream, read_bounded_control_line_with_eviction};
use serde::{Deserialize, Serialize};

/// Persisted schema version for `<data_dir>/instance.json`.
pub const CURRENT_INSTANCE_FILE_VERSION: u32 = 3;
/// Filename stored inside CurveBook's `<data_dir>`.
pub const INSTANCE_FILE_NAME: &str = "instance.json";
/// Hard cap on `instance.json` size read from disk (`16 KiB`).
const MAX_INSTANCE_FILE_BYTES: usize = 16 * 1024;
/// Hard cap on a single handoff JSON payload (`64 KiB`).
pub const MAX_HANDOFF_PAYLOAD_BYTES: usize = 64 * 1024;
/// Hard cap on file paths accepted in a single handoff request.
pub const MAX_HANDOFF_PATHS: usize = 128;
/// Hard cap on each server reply line and on the opening challenge line (`1 KiB`).
const MAX_HANDOFF_REPLY_BYTES: usize = 1024;
/// Connect, read, and write timeout for secondary-to-primary handoff (`1 s`).
pub const HANDOFF_IO_TIMEOUT: Duration = Duration::from_secs(1);
/// Short socket poll timeout inside `handle_handoff_connection` so total deadlines and shutdown
/// signals interrupt slow-loris peers promptly.
const HANDOFF_POLL_TIMEOUT: Duration = Duration::from_millis(50);
/// Bounded server-side write timeout inside `handle_handoff_connection` so a stalled peer can
/// never hold the listener past [`HANDOFF_SHUTDOWN_WAIT`] during shutdown.
const HANDOFF_WRITE_TIMEOUT: Duration = Duration::from_millis(100);
/// Maximum time `PrimaryInstanceGuard::drop` waits for the handoff thread to join.
const HANDOFF_SHUTDOWN_WAIT: Duration = Duration::from_millis(500);
/// Wakeup retry step used by `PrimaryInstanceGuard::drop` while waiting for the accept loop.
const HANDOFF_SHUTDOWN_WAKE_STEP: Duration = Duration::from_millis(50);

/// Persisted owner-only instance descriptor in `<data_dir>/instance.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceDescriptor {
    pub version: u32,
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HandoffOpening {
    client_nonce: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HandoffChallenge {
    server_nonce: String,
    server_proof: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HandoffRequest {
    client_proof: String,
    paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HandoffReply {
    ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Decide whether single-instance loopback handoff should be active for this launch.
///
/// Automatically disabled for `--new-instance`, `--control` / `CURVEBOOK_CONTROL_PORT`,
/// `CURVEBOOK_NO_PREFS`, headless/non-windowed modes, and macOS (which uses `NSApplicationDelegate`).
#[must_use]
pub fn should_enable_single_instance(new_instance: bool, has_control_port: bool, no_prefs: bool, launch_window: bool, target_os: &str) -> bool {
    if new_instance || has_control_port || no_prefs || !launch_window {
        return false;
    }
    matches!(target_os, "windows" | "linux" | "freebsd")
}

/// Compute `<data_dir>/instance.json`.
#[must_use]
pub fn instance_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join(INSTANCE_FILE_NAME)
}

fn load_instance_descriptor(path: &Path) -> Option<InstanceDescriptor> {
    let bytes = curvebook_platform::read_private_secret_file(path, MAX_INSTANCE_FILE_BYTES).ok()??;
    let desc: InstanceDescriptor = serde_json::from_slice(&bytes).ok()?;
    if desc.version != CURRENT_INSTANCE_FILE_VERSION || desc.port == 0 {
        return None;
    }
    let _ = ControlAuth::from_token(desc.token.clone()).ok()?;
    Some(desc)
}

fn absolutize_handoff_paths(paths: &[PathBuf]) -> Vec<String> {
    let cwd = std::env::current_dir().ok();
    let mut out = Vec::with_capacity(paths.len().min(MAX_HANDOFF_PATHS));
    for path in paths.iter().take(MAX_HANDOFF_PATHS) {
        if path.as_os_str().is_empty() {
            continue;
        }
        let resolved = if path.is_relative() { cwd.as_ref().map_or_else(|| path.clone(), |dir| dir.join(path)) } else { path.clone() };
        if let Some(s) = resolved.to_str()
            && !s.is_empty()
            && !s.contains('\0')
        {
            out.push(s.to_owned());
        }
    }
    out
}

struct AuthenticatedPrimary {
    stream: LoopbackStream,
    reader: BufReader<std::io::Take<LoopbackStream>>,
    auth: ControlAuth,
    client_nonce: [u8; 32],
    server_nonce: [u8; 32],
}

fn connect_and_authenticate_primary(data_dir: &Path, timeout: Duration) -> Option<AuthenticatedPrimary> {
    let path = instance_file_path(data_dir);
    let desc = load_instance_descriptor(&path)?;
    let auth = ControlAuth::from_token(desc.token).ok()?;
    let client_nonce = ControlAuth::generate_nonce().ok()?;
    let mut stream = LoopbackStream::connect(desc.port, timeout).ok()?;
    let _ = stream.set_timeouts(timeout);
    let read_stream = stream.try_clone().ok()?;
    let mut reader = BufReader::new(read_stream.take(MAX_HANDOFF_REPLY_BYTES as u64));

    // Mutual authentication: the listener must prove knowledge of the token for this connection's
    // fresh nonce before the file paths are transmitted. The token itself is never sent.
    if !write_json_line(&mut stream, &HandoffOpening { client_nonce: encode_hex_32(&client_nonce) }, MAX_HANDOFF_REPLY_BYTES) {
        return None;
    }
    let mut challenge_buf = String::new();
    if reader.read_line(&mut challenge_buf).is_err() {
        return None;
    }
    let challenge = serde_json::from_str::<HandoffChallenge>(challenge_buf.trim()).ok()?;
    let (Some(server_nonce), Some(server_proof)) = (decode_hex_32(&challenge.server_nonce), decode_hex_32(&challenge.server_proof)) else {
        return None;
    };
    if !auth.verify_server_proof(&client_nonce, &server_nonce, &server_proof) {
        return None;
    }
    Some(AuthenticatedPrimary { stream, reader, auth, client_nonce, server_nonce })
}

/// Probe whether `<data_dir>/instance.json` currently points to a live, authenticated primary
/// instance without delivering any files (`CB-1972`).
#[must_use]
pub fn is_primary_instance_alive(data_dir: &Path, timeout: Duration) -> bool {
    connect_and_authenticate_primary(data_dir, timeout).is_some()
}

/// Attempt to hand off `files` to an already-running primary instance described by
/// `<data_dir>/instance.json`.
///
/// Returns `true` when the primary instance authenticated the request, accepted the paths, and
/// replied with `{"ok":true}` (so the secondary process should exit cleanly). Returns `false`
/// when no live primary instance exists, `instance.json` is missing/stale/corrupt, or the
/// request exceeds size/path caps.
#[must_use]
pub fn try_handoff_to_primary(data_dir: &Path, files: &[PathBuf]) -> bool {
    try_handoff_to_primary_with_timeout(data_dir, files, HANDOFF_IO_TIMEOUT)
}

/// Same as [`try_handoff_to_primary`] with an explicit I/O timeout (useful for tests).
#[must_use]
pub fn try_handoff_to_primary_with_timeout(data_dir: &Path, files: &[PathBuf], timeout: Duration) -> bool {
    if files.is_empty() || files.len() > MAX_HANDOFF_PATHS {
        return false;
    }
    let resolved_paths = absolutize_handoff_paths(files);
    if resolved_paths.is_empty() {
        return false;
    }
    let Some(mut primary) = connect_and_authenticate_primary(data_dir, timeout) else {
        return false;
    };

    let req = HandoffRequest {
        client_proof: encode_hex_32(&primary.auth.client_proof(&primary.client_nonce, &primary.server_nonce)),
        paths: resolved_paths,
    };
    if !write_json_line(&mut primary.stream, &req, MAX_HANDOFF_PAYLOAD_BYTES) {
        return false;
    }

    primary.reader.get_mut().set_limit(MAX_HANDOFF_REPLY_BYTES as u64);
    let mut reply_buf = String::new();
    if primary.reader.read_line(&mut reply_buf).is_err() {
        return false;
    }
    matches!(serde_json::from_str::<HandoffReply>(reply_buf.trim()), Ok(HandoffReply { ok: true, .. }))
}

/// Write `value` as one JSON line. Returns `false` without sending anything when the encoded line
/// exceeds `max_bytes`, and `false` on any encoding or socket error.
fn write_json_line<T: Serialize>(stream: &mut LoopbackStream, value: &T, max_bytes: usize) -> bool {
    let Ok(mut bytes) = serde_json::to_vec(value) else {
        return false;
    };
    bytes.push(b'\n');
    bytes.len() <= max_bytes && stream.write_all(&bytes).is_ok() && stream.flush().is_ok()
}

fn write_error_reply(stream: &mut LoopbackStream, error: &str, stop_flag: &AtomicBool) {
    if stop_flag.load(Ordering::Acquire) {
        return;
    }
    let _ = stream.set_timeouts(HANDOFF_WRITE_TIMEOUT);
    let _ = write_json_line(stream, &HandoffReply { ok: false, error: Some(error.to_owned()) }, MAX_HANDOFF_REPLY_BYTES);
}

/// Read one bounded handoff line before the connection-wide `deadline`, replying with a typed error
/// on oversized, late, or failed reads. Returns `None` when the connection should close.
fn read_handoff_line(
    stream: &mut LoopbackStream,
    reader: &mut BufReader<LoopbackStream>,
    max_bytes: usize,
    deadline: Instant,
    stop_flag: &AtomicBool,
) -> Option<Vec<u8>> {
    let _ = stream.set_timeouts(HANDOFF_POLL_TIMEOUT);
    let error =
        match read_bounded_control_line_with_eviction(reader, max_bytes, HANDOFF_IO_TIMEOUT, HANDOFF_IO_TIMEOUT, Some(deadline), stop_flag, None) {
            Ok(ControlLineReadStatus::Line(bytes)) => {
                let _ = stream.set_timeouts(HANDOFF_WRITE_TIMEOUT);
                return Some(bytes);
            }
            Ok(ControlLineReadStatus::Eof | ControlLineReadStatus::Shutdown) => return None,
            Ok(ControlLineReadStatus::Oversized) => "payload_too_large",
            Ok(ControlLineReadStatus::IdleTimeout) => "read_timeout",
            Err(_) => "read_failed",
        };
    write_error_reply(stream, error, stop_flag);
    None
}

fn handle_handoff_connection<F>(mut stream: LoopbackStream, auth: &ControlAuth, on_paths: &F, stop_flag: &AtomicBool)
where
    F: Fn(Vec<PathBuf>) -> Result<(), &'static str> + Send + Sync + 'static,
{
    let Ok(read_stream) = stream.try_clone() else {
        write_error_reply(&mut stream, "read_failed", stop_flag);
        return;
    };
    let mut reader = BufReader::new(read_stream);
    // One budget covers both lines, so a slow peer cannot hold the accept thread for longer.
    let deadline = Instant::now() + HANDOFF_IO_TIMEOUT;

    let Some(raw) = read_handoff_line(&mut stream, &mut reader, MAX_HANDOFF_REPLY_BYTES, deadline, stop_flag) else {
        return;
    };
    let Ok(opening) = serde_json::from_slice::<HandoffOpening>(&raw) else {
        write_error_reply(&mut stream, "invalid_json", stop_flag);
        return;
    };
    let (pending, server_nonce, server_proof) = match auth.begin_server_challenge(&opening.client_nonce) {
        Ok(Some(challenge)) => challenge,
        Ok(None) => {
            write_error_reply(&mut stream, "invalid_nonce", stop_flag);
            return;
        }
        Err(_) => {
            write_error_reply(&mut stream, "challenge_failed", stop_flag);
            return;
        }
    };
    if stop_flag.load(Ordering::Acquire) || !write_json_line(&mut stream, &HandoffChallenge { server_nonce, server_proof }, MAX_HANDOFF_REPLY_BYTES) {
        return;
    }

    let Some(raw) = read_handoff_line(&mut stream, &mut reader, MAX_HANDOFF_PAYLOAD_BYTES, deadline, stop_flag) else {
        return;
    };
    let Ok(req) = serde_json::from_slice::<HandoffRequest>(&raw) else {
        write_error_reply(&mut stream, "invalid_json", stop_flag);
        return;
    };
    if !auth.verify_challenge_response(pending, &req.client_proof) {
        write_error_reply(&mut stream, "unauthorized", stop_flag);
        return;
    }
    if req.paths.len() > MAX_HANDOFF_PATHS {
        write_error_reply(&mut stream, "too_many_paths", stop_flag);
        return;
    }

    let mut valid_paths = Vec::with_capacity(req.paths.len());
    for raw_path in req.paths {
        if raw_path.is_empty() || raw_path.contains('\0') {
            continue;
        }
        valid_paths.push(PathBuf::from(raw_path));
    }

    if stop_flag.load(Ordering::Acquire) {
        return;
    }
    match on_paths(valid_paths) {
        Ok(()) => {
            let _ = write_json_line(&mut stream, &HandoffReply { ok: true, error: None }, MAX_HANDOFF_REPLY_BYTES);
        }
        Err(code) => {
            write_error_reply(&mut stream, code, stop_flag);
        }
    }
}

const ACCEPT_TRANSIENT_BACKOFF: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AcceptErrorAction {
    Backoff(Duration),
    Break,
}

fn classify_accept_error(err: &std::io::Error) -> AcceptErrorAction {
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::InvalidInput
        | ErrorKind::BrokenPipe
        | ErrorKind::NotConnected
        | ErrorKind::AddrNotAvailable
        | ErrorKind::AddrInUse
        | ErrorKind::Unsupported => AcceptErrorAction::Break,
        ErrorKind::PermissionDenied
        | ErrorKind::Interrupted
        | ErrorKind::WouldBlock
        | ErrorKind::TimedOut
        | ErrorKind::ConnectionAborted
        | ErrorKind::ConnectionReset
        | ErrorKind::OutOfMemory
        | ErrorKind::ResourceBusy => AcceptErrorAction::Backoff(ACCEPT_TRANSIENT_BACKOFF),
        _ => {
            if crate::live_control::is_fatal_unix_accept_errno(err.raw_os_error()) {
                return AcceptErrorAction::Break;
            }
            AcceptErrorAction::Backoff(ACCEPT_TRANSIENT_BACKOFF)
        }
    }
}

fn run_accept_loop_with<F, H>(stop_flag: &AtomicBool, mut accept_next: F, mut on_stream: H)
where
    F: FnMut() -> std::io::Result<LoopbackStream>,
    H: FnMut(LoopbackStream),
{
    loop {
        if stop_flag.load(Ordering::Acquire) {
            break;
        }
        match accept_next() {
            Ok(stream) => {
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                on_stream(stream);
            }
            Err(err) => {
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                match classify_accept_error(&err) {
                    AcceptErrorAction::Backoff(delay) => std::thread::sleep(delay),
                    AcceptErrorAction::Break => {
                        crate::startup_log::log_line("single_instance", &format!("stopping listener on non-recoverable accept error: {err}"));
                        break;
                    }
                }
            }
        }
    }
}

fn remove_own_instance_file(instance_path: &Path, pid: u32, port: u16, token: &str) {
    if let Some(current) = load_instance_descriptor(instance_path)
        && current.pid == pid
        && current.port == port
        && current.token == token
    {
        let _ = std::fs::remove_file(instance_path);
    }
}

/// Active loopback single-instance listener guard; stops the listener thread and removes its own
/// `instance.json` cleanly on [`Drop`].
pub struct PrimaryInstanceGuard {
    port: u16,
    token: String,
    pid: u32,
    instance_path: PathBuf,
    stop_flag: Arc<AtomicBool>,
    done_rx: Option<mpsc::Receiver<()>>,
    join: Option<JoinHandle<()>>,
}

impl PrimaryInstanceGuard {
    /// Bind `127.0.0.1:0`, write owner-only `<data_dir>/instance.json`, and spawn the background
    /// handoff listener forwarding incoming paths into [`crate::os_open_file`].
    ///
    /// # Errors
    /// Returns a descriptive error string if binding loopback, generating entropy, writing
    /// `instance.json`, or spawning the listener thread fails.
    pub fn start(data_dir: &Path) -> Result<Self, String> {
        Self::start_with_handler(data_dir, |paths| {
            if !paths.is_empty() {
                let _ = crate::os_open_file::enqueue_os_open_files(paths);
            }
            crate::os_open_file::raise_and_wake_os_open_file_window();
        })
    }

    /// Bind `127.0.0.1:0`, write owner-only `<data_dir>/instance.json`, and spawn the listener
    /// with a custom callback (used by integration tests).
    ///
    /// # Errors
    /// Returns a descriptive error string if setup fails.
    pub fn start_with_handler<F>(data_dir: &Path, on_paths: F) -> Result<Self, String>
    where
        F: Fn(Vec<PathBuf>) + Send + Sync + 'static,
    {
        Self::start_with_handler_and_spawner(data_dir, on_paths, |name, task| std::thread::Builder::new().name(name.to_owned()).spawn(task))
    }

    fn start_with_handler_and_spawner<F, S>(data_dir: &Path, on_paths: F, mut spawn_thread: S) -> Result<Self, String>
    where
        F: Fn(Vec<PathBuf>) + Send + Sync + 'static,
        S: FnMut(&str, Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<JoinHandle<()>>,
    {
        // Leave `instance.json` untouched while its existing owner is still alive so launching a
        // second copy without file arguments never hijacks or deletes the primary listener (`CB-1972`).
        if is_primary_instance_alive(data_dir, HANDOFF_IO_TIMEOUT) {
            return Err(String::from("primary instance listener is already active; leaving existing instance.json untouched"));
        }
        let (listener, port) =
            LoopbackListener::bind_ephemeral().map_err(|err| format!("failed to bind single-instance loopback listener: {err}"))?;
        let auth = ControlAuth::generate().map_err(|err| format!("failed to generate single-instance token: {err}"))?;
        let pid = std::process::id();
        let desc = InstanceDescriptor { version: CURRENT_INSTANCE_FILE_VERSION, port, token: auth.as_str().to_owned(), pid };
        let instance_path = instance_file_path(data_dir);
        let bytes = serde_json::to_vec_pretty(&desc).map_err(|err| format!("failed to encode instance.json: {err}"))?;
        curvebook_platform::write_private_secret_file(&instance_path, &bytes)
            .map_err(|err| format!("failed to write owner-only `{}`: {err}", instance_path.display()))?;

        let token_copy = auth.as_str().to_owned();
        // Clean up `instance.json` automatically if spawning either background thread fails.
        let startup_file_guard = std::mem::DropGuard::new((instance_path.clone(), pid, port, token_copy.clone()), |(path, pid, port, token)| {
            remove_own_instance_file(&path, pid, port, &token);
        });

        let stop_flag = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop_flag);
        let (done_tx, done_rx) = mpsc::channel();
        // Decouple caller callbacks from the accept thread via a bounded channel so a slow or
        // blocked `on_paths` handler can never stall shutdown or leave the listener bound after
        // `instance.json` is unlinked.
        let (dispatch_tx, dispatch_rx) = mpsc::sync_channel::<Vec<PathBuf>>(16);
        let _dispatch_join = spawn_thread(
            "curvebook-single-instance-dispatch",
            Box::new(move || {
                while let Ok(paths) = dispatch_rx.recv() {
                    on_paths(paths);
                }
            }),
        )
        .map_err(|err| format!("failed to spawn single-instance dispatch thread: {err}"))?;
        let enqueue_paths = move |paths: Vec<PathBuf>| -> Result<(), &'static str> {
            match dispatch_tx.try_send(paths) {
                Ok(()) => Ok(()),
                Err(mpsc::TrySendError::Full(_)) => {
                    crate::startup_log::log_line("single_instance", "rejecting handoff paths (dispatch queue full)");
                    Err("queue_full")
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    crate::startup_log::log_line("single_instance", "rejecting handoff paths (dispatch queue closed)");
                    Err("queue_closed")
                }
            }
        };
        let fatal_cleanup_path = instance_path.clone();
        let fatal_cleanup_token = token_copy.clone();
        let join = spawn_thread(
            "curvebook-single-instance",
            Box::new(move || {
                let _exit_signal = std::mem::DropGuard::new(done_tx, |tx| {
                    let _ = tx.send(());
                });
                let fatal_stop = Arc::clone(&thread_stop);
                let _fatal_cleanup =
                    std::mem::DropGuard::new((fatal_cleanup_path, pid, port, fatal_cleanup_token), move |(path, pid, port, token)| {
                        if !fatal_stop.load(Ordering::Acquire) {
                            remove_own_instance_file(&path, pid, port, &token);
                        }
                    });
                run_accept_loop_with(
                    &thread_stop,
                    || listener.accept_stream(),
                    |stream| handle_handoff_connection(stream, &auth, &enqueue_paths, &thread_stop),
                );
            }),
        )
        .map_err(|err| format!("failed to spawn single-instance listener thread: {err}"))?;

        std::mem::DropGuard::dismiss(startup_file_guard);
        Ok(Self { port, token: token_copy, pid, instance_path, stop_flag, done_rx: Some(done_rx), join: Some(join) })
    }

    /// Loopback port bound by this primary instance.
    #[must_use]
    pub const fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for PrimaryInstanceGuard {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        let mut listener_exited = self.join.is_none();
        if let Some(handle) = self.join.take() {
            let deadline = Instant::now() + HANDOFF_SHUTDOWN_WAIT;
            let done_rx = self.done_rx.take();
            let mut exited = false;
            loop {
                let _ = LoopbackStream::connect(self.port, HANDOFF_SHUTDOWN_WAKE_STEP);
                let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                    break;
                };
                let step = remaining.min(HANDOFF_SHUTDOWN_WAKE_STEP);
                if let Some(ref rx) = done_rx {
                    match rx.recv_timeout(step) {
                        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            exited = true;
                            break;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                } else {
                    break;
                }
                if Instant::now() >= deadline {
                    break;
                }
            }
            if exited {
                let _ = handle.join();
            }
            listener_exited = exited;
        }
        // Only remove instance.json once the accept thread has exited (closing the socket) and
        // only if instance.json still points to this process and token.
        if listener_exited {
            remove_own_instance_file(&self.instance_path, self.pid, self.port, &self.token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn fresh_private_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cb_single_inst_{tag}_{}_{}", std::process::id(), crate::hang_watch::now_epoch_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        curvebook_platform::ensure_private_secret_dir(&dir).expect("create private dir");
        dir
    }

    #[test]
    fn single_instance_enable_policy_respects_all_disable_flags() {
        assert!(should_enable_single_instance(false, false, false, true, "linux"));
        assert!(should_enable_single_instance(false, false, false, true, "windows"));
        assert!(!should_enable_single_instance(true, false, false, true, "linux"), "--new-instance must disable");
        assert!(!should_enable_single_instance(false, true, false, true, "linux"), "--control / CURVEBOOK_CONTROL_PORT must disable");
        assert!(!should_enable_single_instance(false, false, true, true, "linux"), "CURVEBOOK_NO_PREFS must disable");
        assert!(!should_enable_single_instance(false, false, false, false, "linux"), "headless/non-windowed must disable");
        assert!(!should_enable_single_instance(false, false, false, true, "macos"), "macOS uses NSApplicationDelegate");
    }

    #[test]
    fn loopback_handoff_delivers_paths_and_rejects_bad_token() {
        let dir = fresh_private_dir("handoff");
        let (tx, rx) = mpsc::channel::<Vec<PathBuf>>();
        let guard = PrimaryInstanceGuard::start_with_handler(&dir, move |paths| {
            let _ = tx.send(paths);
        })
        .expect("start primary instance");

        // Valid handoff succeeds and delivers paths.
        let files = vec![dir.join("alpha.curvebook"), dir.join("beta.csv")];
        assert!(try_handoff_to_primary(&dir, &files));
        let received = rx.recv_timeout(Duration::from_secs(2)).expect("receive handed-off paths");
        assert_eq!(received, files);

        // A peer that cannot prove the token is rejected with ok=false and delivers nothing.
        let mut stream = LoopbackStream::connect(guard.port(), Duration::from_secs(1)).expect("connect");
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let client_nonce = ControlAuth::generate_nonce().expect("nonce");
        assert!(write_json_line(&mut stream, &HandoffOpening { client_nonce: encode_hex_32(&client_nonce) }, MAX_HANDOFF_REPLY_BYTES));
        let mut line = String::new();
        reader.read_line(&mut line).expect("read challenge");
        let challenge: HandoffChallenge = serde_json::from_str(line.trim()).expect("parse challenge");
        // Echoing the server's own proof must not count as the client's proof.
        let bad_req = HandoffRequest { client_proof: challenge.server_proof, paths: vec![String::from("/lab/evil.curvebook")] };
        assert!(write_json_line(&mut stream, &bad_req, MAX_HANDOFF_PAYLOAD_BYTES));
        let mut reply = String::new();
        reader.read_line(&mut reply).expect("read reply");
        let parsed: HandoffReply = serde_json::from_str(reply.trim()).expect("parse reply");
        assert!(!parsed.ok);
        assert_eq!(parsed.error.as_deref(), Some("unauthorized"));
        assert!(rx.try_recv().is_err(), "unauthorized request must not enqueue paths");

        drop(guard);
        assert!(!instance_file_path(&dir).exists(), "drop must clean up own instance.json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_unresponsive_instance_file_is_ignored_and_replaced() {
        let dir = fresh_private_dir("stale");
        // Bind and immediately drop a listener to grab a closed local port.
        let closed_port = {
            let (_l, p) = LoopbackListener::bind_ephemeral().expect("bind temp");
            p
        };
        let stale = InstanceDescriptor {
            version: CURRENT_INSTANCE_FILE_VERSION,
            port: closed_port,
            token: String::from("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            pid: 999_999,
        };
        let stale_bytes = serde_json::to_vec_pretty(&stale).expect("encode stale");
        curvebook_platform::write_private_secret_file(&instance_file_path(&dir), &stale_bytes).expect("write stale");

        // Secondary handoff to stale port returns false quickly.
        assert!(!try_handoff_to_primary_with_timeout(&dir, &[PathBuf::from("/lab/test.curvebook")], Duration::from_millis(200)));

        // New primary replaces instance.json atomically and accepts handoff.
        let (tx, rx) = mpsc::channel::<Vec<PathBuf>>();
        let guard = PrimaryInstanceGuard::start_with_handler(&dir, move |paths| {
            let _ = tx.send(paths);
        })
        .expect("replace stale primary");
        assert_ne!(guard.port(), 0);
        let recovered = vec![dir.join("recovered.curvebook")];
        assert!(try_handoff_to_primary(&dir, &recovered));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).expect("recv"), recovered);

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cb_1275_accept_loop_backs_off_on_transient_errors_and_breaks_on_fatal_error() {
        let stop = AtomicBool::new(false);
        let mut calls = 0usize;
        let started = std::time::Instant::now();
        run_accept_loop_with(
            &stop,
            || {
                calls += 1;
                match calls {
                    1 => Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "would block")),
                    2 => Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "eintr")),
                    3 => Err(std::io::Error::other("emfile")),
                    _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad socket")),
                }
            },
            |_| panic!("no stream expected"),
        );
        let elapsed = started.elapsed();
        assert_eq!(calls, 4, "3 transient errors should back off and 4th fatal error must break immediately");
        assert!(elapsed >= Duration::from_millis(120), "CB-1275: transient errors must sleep backoff instead of busy-spinning (elapsed={elapsed:?})");
    }

    #[cfg(unix)]
    #[test]
    fn cb_1275_accept_loop_treats_ebadf_as_fatal() {
        let err = std::io::Error::from_raw_os_error(9);
        assert_eq!(classify_accept_error(&err), AcceptErrorAction::Break);
    }

    #[test]
    fn slow_loris_peer_hits_deadline_and_drop_returns_promptly() {
        let dir = fresh_private_dir("slowloris");
        let (tx, rx) = mpsc::channel();
        let guard = PrimaryInstanceGuard::start_with_handler(&dir, move |paths| {
            let _ = tx.send(paths);
        })
        .expect("start primary");
        let port = guard.port();

        // 1. Slow-loris peer trickling 1 byte every 120 ms must hit total HANDOFF_IO_TIMEOUT (~1s)
        // instead of holding the accept loop indefinitely, allowing subsequent valid handoffs.
        let mut slow_peer = LoopbackStream::connect(port, Duration::from_secs(1)).expect("connect slow peer");
        let _ = slow_peer.set_timeouts(Duration::from_secs(2));
        let slow_thread = std::thread::spawn(move || {
            let read_clone = slow_peer.try_clone().expect("clone slow peer");
            let mut reader = BufReader::new(read_clone);
            for _ in 0..16 {
                if slow_peer.write_all(b"{").is_err() {
                    break;
                }
                let _ = slow_peer.flush();
                std::thread::sleep(Duration::from_millis(120));
            }
            let mut reply = String::new();
            let _ = reader.read_line(&mut reply);
            reply
        });
        let reply = slow_thread.join().expect("slow peer thread");
        assert!(reply.contains("read_timeout") || reply.contains("read_failed") || reply.is_empty(), "unexpected slow-loris reply: {reply:?}");

        // Legitimate handoff succeeds right after slow-loris peer is evicted.
        let after_slowloris = vec![dir.join("after_slowloris.curvebook")];
        assert!(try_handoff_to_primary(&dir, &after_slowloris));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).expect("recv"), after_slowloris);

        // 2. Stalled peer connected during Drop must not hang shutdown.
        let mut stalled = LoopbackStream::connect(port, Duration::from_secs(1)).expect("connect stalled peer");
        let _ = stalled.write_all(b"{\"partial\":");
        let _ = stalled.flush();
        std::thread::sleep(Duration::from_millis(30));

        let drop_started = std::time::Instant::now();
        drop(guard);
        let drop_elapsed = drop_started.elapsed();
        drop(stalled);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(drop_elapsed < Duration::from_millis(700), "PrimaryInstanceGuard::drop hung on stalled peer ({drop_elapsed:?})");
    }

    #[test]
    fn drop_closes_listener_and_unlinks_instance_json_when_callback_blocks() {
        let dir = fresh_private_dir("blocked_cb");
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = curvebook_platform::sync::Mutex::named("test_single_instance_release", release_rx);
        let guard = PrimaryInstanceGuard::start_with_handler(&dir, move |_paths| {
            let _ = entered_tx.send(());
            if let Ok(rx) = release_rx.lock_long_job() {
                let _ = rx.recv_timeout(Duration::from_secs(5));
            }
        })
        .expect("start primary");
        let port = guard.port();
        let inst_path = instance_file_path(&dir);

        assert!(try_handoff_to_primary(&dir, &[PathBuf::from("/lab/slow.curvebook")]));
        entered_rx.recv_timeout(Duration::from_secs(2)).expect("handler entered");

        let started = std::time::Instant::now();
        drop(guard);
        let elapsed = started.elapsed();
        assert!(elapsed < Duration::from_millis(500), "drop must not block on callback ({elapsed:?})");
        assert!(!inst_path.exists(), "instance.json must be removed once listener exits");
        assert!(LoopbackStream::connect(port, Duration::from_millis(200)).is_err(), "listener port must be closed after drop");

        let _ = release_tx.send(());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn impostor_listener_without_valid_proof_never_receives_token_or_paths() {
        let dir = fresh_private_dir("impostor");
        let (listener, port) = LoopbackListener::bind_ephemeral().expect("bind impostor");
        let bearer = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let desc = InstanceDescriptor { version: CURRENT_INSTANCE_FILE_VERSION, port, token: String::from(bearer), pid: std::process::id() };
        let bytes = serde_json::to_vec_pretty(&desc).expect("encode descriptor");
        curvebook_platform::write_private_secret_file(&instance_file_path(&dir), &bytes).expect("write descriptor");

        // Test 1: Impostor sends a well-formed challenge with a wrong proof.
        // Test 2: Impostor sends non-JSON banner.
        // Test 3: Impostor stays silent (hits read timeout).
        let (leaked_tx, leaked_rx) = mpsc::channel::<Vec<u8>>();
        let wrong_proof = format!("{}\n", serde_json::json!({ "server_nonce": "0".repeat(64), "server_proof": "1".repeat(64) }));
        let impostor_thread = std::thread::spawn(move || {
            for greeting in [Some(wrong_proof), Some(String::from("SSH-2.0-Impostor\n")), None] {
                let mut stream = listener.accept_stream().expect("accept impostor conn");
                let _ = stream.set_timeouts(Duration::from_millis(250));
                if let Some(banner) = greeting {
                    let _ = stream.write_all(banner.as_bytes());
                    let _ = stream.flush();
                }
                let mut received = Vec::new();
                let _ = stream.read_to_end(&mut received);
                let _ = leaked_tx.send(received);
            }
        });

        for _ in 0..3 {
            assert!(
                !try_handoff_to_primary_with_timeout(&dir, &[PathBuf::from("/lab/secret.curvebook")], Duration::from_millis(150)),
                "secondary must abort when listener fails the challenge"
            );
            let received = leaked_rx.recv_timeout(Duration::from_secs(2)).expect("impostor read result");
            // The opening nonce is the only thing an unverified listener may learn.
            let received = String::from_utf8(received).expect("utf-8 opening line");
            assert_eq!(received.lines().count(), 1, "secondary must stop after the opening line: {received:?}");
            let opening: serde_json::Value = serde_json::from_str(received.trim()).expect("parse opening line");
            let keys: Vec<&str> = opening.as_object().expect("opening object").keys().map(String::as_str).collect();
            assert_eq!(keys, ["client_nonce"], "secondary must send nothing but its nonce before verifying the listener");
            assert!(!received.contains(bearer), "secondary must never transmit the token");
        }

        impostor_thread.join().expect("impostor thread");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replaying_a_primary_reply_never_reveals_token_or_paths() {
        let dir = fresh_private_dir("replay");
        let path = instance_file_path(&dir);
        let guard = PrimaryInstanceGuard::start_with_handler(&dir, |_| {}).expect("start primary");
        let descriptor = std::fs::read(&path).expect("read descriptor");
        let mut stale: serde_json::Value = serde_json::from_slice(&descriptor).expect("parse descriptor");
        let token = stale["token"].as_str().expect("descriptor token").to_owned();

        // An unauthenticated local peer collects the first line the live primary sends.
        let mut peer = LoopbackStream::connect(guard.port(), Duration::from_secs(1)).expect("connect peer");
        let _ = peer.set_timeouts(Duration::from_secs(2));
        let opening = serde_json::json!({ "client_nonce": "ab".repeat(32) });
        peer.write_all(format!("{opening}\n").as_bytes()).expect("send opening line");
        let mut collected = String::new();
        BufReader::new(peer).read_line(&mut collected).expect("collect primary reply");
        assert!(!collected.trim().is_empty(), "primary must answer the opening line");
        assert!(!collected.contains(&token), "primary must not send its token");
        drop(guard);

        // The primary is gone, but its descriptor is left behind and now leads to the peer.
        let (listener, port) = LoopbackListener::bind_ephemeral().expect("bind replaying listener");
        stale["port"] = serde_json::json!(port);
        curvebook_platform::write_private_secret_file(&path, &serde_json::to_vec(&stale).expect("encode stale")).expect("write stale descriptor");
        let replay = std::thread::spawn(move || {
            let mut stream = listener.accept_stream().expect("accept secondary");
            let _ = stream.set_timeouts(Duration::from_millis(500));
            let _ = stream.write_all(collected.as_bytes());
            let _ = stream.flush();
            let mut received = Vec::new();
            let _ = stream.read_to_end(&mut received);
            String::from_utf8_lossy(&received).into_owned()
        });
        assert!(!try_handoff_to_primary_with_timeout(&dir, &[PathBuf::from("/lab/secret.curvebook")], Duration::from_millis(300)));
        let received = replay.join().expect("replay thread");
        assert!(!received.contains(&token), "replayed reply obtained the token");
        assert!(!received.contains("secret.curvebook"), "replayed reply obtained the opened file paths");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn instance_descriptor_version_and_token_compatibility() {
        let dir = fresh_private_dir("compat");
        let path = instance_file_path(&dir);

        // Descriptors from older handshakes (v1 without `hello`, v2 with it) must be rejected cleanly.
        for version in [1, 2] {
            let mut legacy = serde_json::json!({
                "version": version,
                "port": 45678,
                "token": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "pid": 12345
            });
            if version == 2 {
                legacy["hello"] = serde_json::json!("fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210");
            }
            curvebook_platform::write_private_secret_file(&path, &serde_json::to_vec(&legacy).expect("legacy json")).expect("write legacy");
            assert!(load_instance_descriptor(&path).is_none(), "legacy v{version} descriptor must be rejected");
            assert!(!try_handoff_to_primary_with_timeout(&dir, &[PathBuf::from("/lab/a.curvebook")], Duration::from_millis(100)));
        }

        // Current version with an empty token must be rejected cleanly.
        let empty_token = InstanceDescriptor { version: CURRENT_INSTANCE_FILE_VERSION, port: 45678, token: String::new(), pid: 12345 };
        curvebook_platform::write_private_secret_file(&path, &serde_json::to_vec(&empty_token).expect("empty token")).expect("write empty token");
        assert!(load_instance_descriptor(&path).is_none(), "descriptor with an empty token must be rejected");

        // Future version must be rejected cleanly and not overwritten by Drop of an older guard.
        let guard = PrimaryInstanceGuard::start_with_handler(&dir, |_| {}).expect("start primary");
        let future_json = serde_json::json!({
            "version": CURRENT_INSTANCE_FILE_VERSION + 1,
            "port": 45679,
            "token": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "pid": 54321
        });
        curvebook_platform::write_private_secret_file(&path, &serde_json::to_vec(&future_json).expect("future json")).expect("write future");
        assert!(load_instance_descriptor(&path).is_none(), "future version descriptor must be rejected");
        drop(guard);
        assert!(path.exists(), "PrimaryInstanceGuard::drop must not remove a newer-version instance.json");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cb_1573_handoff_replies_error_when_queue_rejects() {
        let (listener, port) = LoopbackListener::bind_ephemeral().expect("bind loopback");
        let auth = ControlAuth::generate().expect("auth");
        let server_auth = auth.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let server_stop = Arc::clone(&stop);

        let server = std::thread::spawn(move || {
            let stream = listener.accept_stream().expect("accept");
            handle_handoff_connection(stream, &server_auth, &|_paths| Err("queue_full"), &server_stop);
        });

        let mut client = LoopbackStream::connect(port, Duration::from_secs(1)).expect("connect");
        let _ = client.set_timeouts(Duration::from_secs(2));
        let mut reader = BufReader::new(client.try_clone().expect("clone"));
        let client_nonce = ControlAuth::generate_nonce().expect("nonce");
        assert!(write_json_line(&mut client, &HandoffOpening { client_nonce: encode_hex_32(&client_nonce) }, MAX_HANDOFF_REPLY_BYTES));

        let mut challenge_line = String::new();
        reader.read_line(&mut challenge_line).expect("read challenge");
        let challenge: HandoffChallenge = serde_json::from_str(challenge_line.trim()).expect("parse challenge");
        let server_nonce = decode_hex_32(&challenge.server_nonce).expect("server nonce hex");
        let server_proof = decode_hex_32(&challenge.server_proof).expect("server proof hex");
        assert!(auth.verify_server_proof(&client_nonce, &server_nonce, &server_proof));
        let client_proof = encode_hex_32(&auth.client_proof(&client_nonce, &server_nonce));
        let req = HandoffRequest { client_proof, paths: vec![String::from("/lab/dropped.curvebook")] };
        assert!(write_json_line(&mut client, &req, MAX_HANDOFF_PAYLOAD_BYTES));

        let mut reply_line = String::new();
        reader.read_line(&mut reply_line).expect("read reply");
        let reply: HandoffReply = serde_json::from_str(reply_line.trim()).expect("parse reply");
        assert!(!reply.ok, "rejected enqueue must not report ok=true");
        assert_eq!(reply.error.as_deref(), Some("queue_full"));
        server.join().expect("server thread");
    }

    #[test]
    fn second_instance_without_files_leaves_running_primary_instance_json_intact() {
        let dir = fresh_private_dir("second_copy");
        let (tx, rx) = mpsc::channel::<Vec<PathBuf>>();
        let primary = PrimaryInstanceGuard::start_with_handler(&dir, move |paths| {
            let _ = tx.send(paths);
        })
        .expect("start primary instance");

        assert!(is_primary_instance_alive(&dir, Duration::from_secs(1)), "primary instance must respond to liveness probe");

        // CB-1972: Starting a second copy without files must not replace or delete the live primary's instance.json.
        let second_res = PrimaryInstanceGuard::start_with_handler(&dir, |_| {});
        assert!(second_res.is_err(), "second instance must not overwrite live primary's instance.json");
        let desc = load_instance_descriptor(&instance_file_path(&dir)).expect("primary instance.json must remain intact");
        assert_eq!(desc.port, primary.port());

        // File handoff still reaches the original primary instance.
        let files = vec![dir.join("keep_primary.curvebook")];
        assert!(try_handoff_to_primary(&dir, &files));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).expect("receive handoff"), files);

        drop(primary);
        assert!(!instance_file_path(&dir).exists(), "dropping primary cleans up its own instance.json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_unlinks_instance_json_if_thread_spawn_fails() {
        let dir = fresh_private_dir("spawn_fail");
        let path = instance_file_path(&dir);

        // 1. Dispatch thread spawn failure must unlink newly written instance.json.
        let err1 = PrimaryInstanceGuard::start_with_handler_and_spawner(
            &dir,
            |_| {},
            |_name, _task| Err(std::io::Error::new(std::io::ErrorKind::ResourceBusy, "simulated dispatch spawn failure")),
        );
        assert!(err1.is_err());
        assert!(!path.exists(), "instance.json must be removed if dispatch thread spawn fails");

        // 2. Listener thread spawn failure (after dispatch thread succeeded) must also unlink instance.json.
        let mut spawned = 0usize;
        let err2 = PrimaryInstanceGuard::start_with_handler_and_spawner(
            &dir,
            |_| {},
            |name, task| {
                spawned += 1;
                if spawned == 1 {
                    std::thread::Builder::new().name(name.to_owned()).spawn(task)
                } else {
                    Err(std::io::Error::new(std::io::ErrorKind::ResourceBusy, "simulated listener spawn failure"))
                }
            },
        );
        assert!(err2.is_err());
        assert!(!path.exists(), "instance.json must be removed if listener thread spawn fails");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drop_unlinks_instance_json_even_when_peer_stalls_mid_handshake() {
        let dir = fresh_private_dir("stalled_handshake_unlink");
        let path = instance_file_path(&dir);
        let guard = PrimaryInstanceGuard::start_with_handler(&dir, |_| {}).expect("start primary");
        let port = guard.port();

        let mut peer = LoopbackStream::connect(port, Duration::from_secs(1)).expect("connect peer");
        let _ = peer.write_all(b"{\"client_nonce\":\"ab");
        let _ = peer.flush();
        std::thread::sleep(Duration::from_millis(30));

        let started = Instant::now();
        drop(guard);
        let elapsed = started.elapsed();
        drop(peer);

        assert!(elapsed < Duration::from_millis(500), "drop must finish within shutdown wait (elapsed={elapsed:?})");
        assert!(!path.exists(), "drop must reliably join listener and unlink instance.json");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

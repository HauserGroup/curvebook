#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

//! Single-instance loopback file handoff for Windows and Linux desktop launches.
//!
//! When interactive desktop launches are active without `--new-instance`, `--control`,
//! `CURVEBOOK_CONTROL_PORT`, `CURVEBOOK_NO_PREFS`, or headless/test modes:
//!
//! - The primary instance binds a loopback-only TCP listener on `127.0.0.1:0`, generates a fresh
//!   256-bit hex bearer token via [`curvebook_platform::ControlAuth`], and atomically writes an
//!   owner-only `instance.json` (`{ version, port, token, pid }`) in `<data_dir>`.
//! - A secondary launch carrying file arguments reads `instance.json`, connects with a 1 s
//!   timeout, sends `{ token, paths }` (capped at 64 KiB and 128 paths), waits for `{"ok":true}`,
//!   and exits cleanly.
//! - Stale or unresponsive `instance.json` files are ignored and atomically replaced by the new
//!   primary instance.
//! - Accepted paths are enqueued into [`crate::os_open_file`] and raise/focus the active window.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use curvebook_platform::ControlAuth;
use curvebook_ui_egui::control_io::{ControlLineReadStatus, LoopbackListener, LoopbackStream, read_bounded_control_line_with_deadlines};
use serde::{Deserialize, Serialize};

/// Persisted schema version for `<data_dir>/instance.json`.
pub const CURRENT_INSTANCE_FILE_VERSION: u32 = 1;
/// Filename stored inside CurveBook's `<data_dir>`.
pub const INSTANCE_FILE_NAME: &str = "instance.json";
/// Hard cap on `instance.json` size read from disk (`16 KiB`).
const MAX_INSTANCE_FILE_BYTES: usize = 16 * 1024;
/// Hard cap on a single handoff JSON payload (`64 KiB`).
pub const MAX_HANDOFF_PAYLOAD_BYTES: usize = 64 * 1024;
/// Hard cap on file paths accepted in a single handoff request.
pub const MAX_HANDOFF_PATHS: usize = 128;
/// Hard cap on the server reply payload (`1 KiB`).
const MAX_HANDOFF_REPLY_BYTES: usize = 1024;
/// Connect, read, and write timeout for secondary-to-primary handoff (`1 s`).
pub const HANDOFF_IO_TIMEOUT: Duration = Duration::from_secs(1);
/// Short socket poll timeout inside `handle_handoff_connection` so total deadlines and shutdown
/// signals interrupt slow-loris peers promptly.
const HANDOFF_POLL_TIMEOUT: Duration = Duration::from_millis(50);
/// Maximum time `PrimaryInstanceGuard::drop` waits for the handoff thread to join.
const HANDOFF_SHUTDOWN_WAIT: Duration = Duration::from_millis(500);

/// Persisted owner-only instance descriptor in `<data_dir>/instance.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceDescriptor {
    pub version: u32,
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HandoffRequest {
    token: String,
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
    let path = instance_file_path(data_dir);
    let Some(desc) = load_instance_descriptor(&path) else {
        return false;
    };
    let resolved_paths = absolutize_handoff_paths(files);
    if resolved_paths.is_empty() {
        return false;
    }
    let req = HandoffRequest { token: desc.token, paths: resolved_paths };
    let Ok(mut payload) = serde_json::to_vec(&req) else {
        return false;
    };
    payload.push(b'\n');
    if payload.len() > MAX_HANDOFF_PAYLOAD_BYTES {
        return false;
    }

    let Ok(mut stream) = LoopbackStream::connect(desc.port, timeout) else {
        return false;
    };
    let _ = stream.set_timeouts(timeout);
    if stream.write_all(&payload).is_err() || stream.flush().is_err() {
        return false;
    }

    let mut reply_buf = String::new();
    let mut reader = BufReader::new(stream.take(MAX_HANDOFF_REPLY_BYTES as u64));
    if reader.read_line(&mut reply_buf).is_err() {
        return false;
    }
    matches!(serde_json::from_str::<HandoffReply>(reply_buf.trim()), Ok(HandoffReply { ok: true, .. }))
}

fn write_reply(stream: &mut LoopbackStream, reply: &HandoffReply) {
    if let Ok(mut bytes) = serde_json::to_vec(reply) {
        bytes.push(b'\n');
        let _ = stream.write_all(&bytes);
        let _ = stream.flush();
    }
}

fn handle_handoff_connection<F>(mut stream: LoopbackStream, auth: &ControlAuth, on_paths: &F, stop_flag: &AtomicBool)
where
    F: Fn(Vec<PathBuf>) + Send + Sync + 'static,
{
    let _ = stream.set_timeouts(HANDOFF_POLL_TIMEOUT);

    let Ok(read_stream) = stream.try_clone() else {
        let _ = stream.set_timeouts(HANDOFF_IO_TIMEOUT);
        write_reply(&mut stream, &HandoffReply { ok: false, error: Some(String::from("read_failed")) });
        return;
    };
    let mut reader = BufReader::new(read_stream);
    let raw =
        match read_bounded_control_line_with_deadlines(&mut reader, MAX_HANDOFF_PAYLOAD_BYTES, HANDOFF_IO_TIMEOUT, HANDOFF_IO_TIMEOUT, stop_flag) {
            Ok(ControlLineReadStatus::Line(bytes)) => bytes,
            Ok(ControlLineReadStatus::Eof | ControlLineReadStatus::Shutdown) => return,
            Ok(ControlLineReadStatus::Oversized) => {
                let _ = stream.set_timeouts(HANDOFF_IO_TIMEOUT);
                write_reply(&mut stream, &HandoffReply { ok: false, error: Some(String::from("payload_too_large")) });
                return;
            }
            Ok(ControlLineReadStatus::IdleTimeout) => {
                let _ = stream.set_timeouts(HANDOFF_IO_TIMEOUT);
                write_reply(&mut stream, &HandoffReply { ok: false, error: Some(String::from("read_timeout")) });
                return;
            }
            Err(_) => {
                let _ = stream.set_timeouts(HANDOFF_IO_TIMEOUT);
                write_reply(&mut stream, &HandoffReply { ok: false, error: Some(String::from("read_failed")) });
                return;
            }
        };
    let _ = stream.set_timeouts(HANDOFF_IO_TIMEOUT);
    if raw.is_empty() {
        return;
    }

    let Ok(req) = serde_json::from_slice::<HandoffRequest>(&raw) else {
        write_reply(&mut stream, &HandoffReply { ok: false, error: Some(String::from("invalid_json")) });
        return;
    };
    if !auth.verify(&req.token) {
        write_reply(&mut stream, &HandoffReply { ok: false, error: Some(String::from("unauthorized")) });
        return;
    }
    if req.paths.len() > MAX_HANDOFF_PATHS {
        write_reply(&mut stream, &HandoffReply { ok: false, error: Some(String::from("too_many_paths")) });
        return;
    }

    let mut valid_paths = Vec::with_capacity(req.paths.len());
    for raw_path in req.paths {
        if raw_path.is_empty() || raw_path.contains('\0') {
            continue;
        }
        valid_paths.push(PathBuf::from(raw_path));
    }

    on_paths(valid_paths);
    write_reply(&mut stream, &HandoffReply { ok: true, error: None });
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

struct ThreadExitSignal(mpsc::Sender<()>);

impl Drop for ThreadExitSignal {
    fn drop(&mut self) {
        let _ = self.0.send(());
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
        let (listener, port) =
            LoopbackListener::bind_ephemeral().map_err(|err| format!("failed to bind single-instance loopback listener: {err}"))?;
        let auth = ControlAuth::generate().map_err(|err| format!("failed to generate single-instance token: {err}"))?;
        let pid = std::process::id();
        let desc = InstanceDescriptor { version: CURRENT_INSTANCE_FILE_VERSION, port, token: auth.as_str().to_owned(), pid };
        let instance_path = instance_file_path(data_dir);
        let bytes = serde_json::to_vec_pretty(&desc).map_err(|err| format!("failed to encode instance.json: {err}"))?;
        curvebook_platform::write_private_secret_file(&instance_path, &bytes)
            .map_err(|err| format!("failed to write owner-only `{}`: {err}", instance_path.display()))?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop_flag);
        let token_copy = auth.as_str().to_owned();
        let (done_tx, done_rx) = mpsc::channel();
        // Decouple caller callbacks from the accept thread via a bounded channel so a slow or
        // blocked `on_paths` handler can never stall shutdown or leave the listener bound after
        // `instance.json` is unlinked.
        let (dispatch_tx, dispatch_rx) = mpsc::sync_channel::<Vec<PathBuf>>(16);
        let _dispatch_join = std::thread::Builder::new()
            .name(String::from("curvebook-single-instance-dispatch"))
            .spawn(move || {
                while let Ok(paths) = dispatch_rx.recv() {
                    on_paths(paths);
                }
            })
            .map_err(|err| format!("failed to spawn single-instance dispatch thread: {err}"))?;
        let enqueue_paths = move |paths: Vec<PathBuf>| {
            if let Err(err) = dispatch_tx.try_send(paths) {
                crate::startup_log::log_line("single_instance", &format!("dropping handoff paths (dispatch queue unavailable): {err}"));
            }
        };
        let join = std::thread::Builder::new()
            .name(String::from("curvebook-single-instance"))
            .spawn(move || {
                let _exit_signal = ThreadExitSignal(done_tx);
                run_accept_loop_with(
                    &thread_stop,
                    || listener.accept_stream(),
                    |stream| handle_handoff_connection(stream, &auth, &enqueue_paths, &thread_stop),
                );
            })
            .map_err(|err| format!("failed to spawn single-instance listener thread: {err}"))?;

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
        let _ = LoopbackStream::connect(self.port, Duration::from_millis(100));
        let mut listener_exited = self.join.is_none();
        if let Some(handle) = self.join.take() {
            let exited = self.done_rx.take().is_some_and(|rx| rx.recv_timeout(HANDOFF_SHUTDOWN_WAIT).is_ok());
            if exited {
                let _ = handle.join();
            }
            listener_exited = exited;
        }
        // Only remove instance.json once the accept thread has exited (closing the socket) and
        // only if instance.json still points to this process and token.
        if listener_exited
            && let Some(current) = load_instance_descriptor(&self.instance_path)
            && current.pid == self.pid
            && current.port == self.port
            && current.token == self.token
        {
            let _ = std::fs::remove_file(&self.instance_path);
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
        let files = vec![PathBuf::from("/lab/alpha.curvebook"), PathBuf::from("/lab/beta.csv")];
        assert!(try_handoff_to_primary(&dir, &files));
        let received = rx.recv_timeout(Duration::from_secs(2)).expect("receive handed-off paths");
        assert_eq!(received, files);

        // Bad token is rejected with ok=false and delivers nothing.
        let mut stream = LoopbackStream::connect(guard.port(), Duration::from_secs(1)).expect("connect");
        let bad_req = serde_json::json!({ "token": "wrong-token", "paths": ["/lab/evil.curvebook"] });
        let mut bytes = serde_json::to_vec(&bad_req).expect("encode");
        bytes.push(b'\n');
        stream.write_all(&bytes).expect("write bad req");
        stream.flush().expect("flush");
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply).expect("read reply");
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
        assert!(try_handoff_to_primary(&dir, &[PathBuf::from("/lab/recovered.curvebook")]));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).expect("recv"), vec![PathBuf::from("/lab/recovered.curvebook")]);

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
            for _ in 0..16 {
                if slow_peer.write_all(b"{").is_err() {
                    break;
                }
                let _ = slow_peer.flush();
                std::thread::sleep(Duration::from_millis(120));
            }
            let mut reply = String::new();
            let _ = BufReader::new(slow_peer).read_line(&mut reply);
            reply
        });
        let reply = slow_thread.join().expect("slow peer thread");
        assert!(reply.contains("read_timeout") || reply.contains("read_failed") || reply.is_empty(), "unexpected slow-loris reply: {reply:?}");

        // Legitimate handoff succeeds right after slow-loris peer is evicted.
        assert!(try_handoff_to_primary(&dir, &[PathBuf::from("/lab/after_slowloris.curvebook")]));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).expect("recv"), vec![PathBuf::from("/lab/after_slowloris.curvebook")]);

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
}

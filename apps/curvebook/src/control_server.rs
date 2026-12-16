#![forbid(unsafe_code)]

//! Loopback control socket lifecycle, bearer token file management, and preference-persistence hooks.

use std::ffi::OsString;
use std::io::{BufReader, Read};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use curvebook::desktop_host::{DesktopPrefFingerprint, DesktopWindowSession, LiveControlFrameOutput, capture_desktop_pref_fingerprint};
use curvebook::gui_window::{LiveControlChannel, LiveControlPostHook};
use curvebook::live_control::{
    LiveControlBridge, LiveControlServerGuard, serve_live_control_io, spawn_live_control_accept_loop_with_reject, write_busy_control_error,
};
use curvebook_ui_egui::control_io::CONTROL_CLIENT_IDLE_TIMEOUT;
use curvebook_ui_egui::{ControlAuth, ControlPostRequestContext, UiApp, bind_control_tcp_listener, validate_loopback_addr};

use crate::cli::LaunchConfig;
use crate::paths_and_prefs::{AppPaths, persist_window_preferences_best_effort};

#[cfg(test)]
pub(crate) use curvebook_platform::private_fs::MAX_CONTROL_TOKEN_FILE_BYTES;
pub(crate) use curvebook_platform::private_fs::read_control_token_file;

pub(crate) struct ControlTokenFileGuard {
    pub(crate) path: PathBuf,
}

impl Drop for ControlTokenFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub(crate) fn control_token_file_path(config_dir: &Path, port: u16) -> PathBuf {
    curvebook_platform::private_fs::control_token_file_path(config_dir, port)
}

pub(crate) fn resolve_control_token_dir_with_env(env_get: &impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, String> {
    curvebook_platform::private_fs::resolve_control_token_dir_with_env(env_get).map(|resolved| resolved.path).map_err(|err| err.to_string())
}

pub(crate) fn resolve_control_auth(cfg: &LaunchConfig) -> Result<ControlAuth, String> {
    if let Some(path) = cfg.control_token_file.as_deref() {
        return read_control_token_file(path).map_err(|err| err.to_string());
    }
    match cfg.control_token.as_deref() {
        Some(token) => ControlAuth::from_token(token).map_err(|err| format!("invalid control token: {err}")),
        None => ControlAuth::generate().map_err(|err| format!("failed to generate control authentication token: {err}")),
    }
}

pub(crate) fn write_control_token_file(path: &Path, auth: &ControlAuth) -> Result<(), String> {
    curvebook_platform::private_fs::write_private_secret_file(path, auth.as_str().as_bytes()).map_err(|err| err.to_string())
}

fn maybe_persist_changed_control_prefs(
    app: &UiApp,
    ctx: &ControlPostRequestContext<'_>,
    prev_prefs: &mut Option<DesktopPrefFingerprint>,
    app_paths: &AppPaths,
    no_prefs: bool,
) {
    if no_prefs {
        return;
    }
    let baseline = prev_prefs.get_or_insert_with(|| capture_desktop_pref_fingerprint(app));
    if ctx.request_ok && !ctx.rolled_back {
        let current = capture_desktop_pref_fingerprint(app);
        if *baseline != current {
            *baseline = current;
            persist_window_preferences_best_effort(app, app_paths, false);
        }
    }
}

fn make_control_pref_persist_hook(app_paths: &AppPaths, no_prefs: bool) -> Option<LiveControlPostHook> {
    if no_prefs {
        return None;
    }
    let paths = app_paths.clone();
    let mut prev_prefs = None;
    Some(Box::new(move |app: &UiApp, ctx: &ControlPostRequestContext<'_>| {
        maybe_persist_changed_control_prefs(app, ctx, &mut prev_prefs, &paths, false);
        Ok(())
    }))
}

#[cfg(test)]
pub(crate) fn serve_control_with_pref_persistence<F>(
    win: &mut DesktopWindowSession,
    app_paths: &AppPaths,
    no_prefs: bool,
    mut runner: F,
) -> Result<(), String>
where
    F: FnMut(&mut UiApp, &mut dyn FnMut(&UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>) -> std::io::Result<()>,
{
    let mut prev_prefs: Option<DesktopPrefFingerprint> = None;
    win.with_control_journal_hook(|app, on_post_request| {
        if !no_prefs && prev_prefs.is_none() {
            prev_prefs = Some(capture_desktop_pref_fingerprint(app));
        }
        let mut persist_after_control = |app: &UiApp, ctx: &ControlPostRequestContext<'_>| -> Result<(), String> {
            on_post_request(app, ctx)?;
            maybe_persist_changed_control_prefs(app, ctx, &mut prev_prefs, app_paths, no_prefs);
            Ok(())
        };
        runner(app, &mut persist_after_control)
    })
    .map_err(|err| format!("control server I/O error: {err}"))
}

pub(crate) fn run_authenticated_control_server(
    win: &mut DesktopWindowSession,
    port: u16,
    cfg: &LaunchConfig,
    app_paths: &AppPaths,
    control_token_dir: &Path,
    no_prefs: bool,
) -> Result<(), String> {
    let (mut guards, mut channel) = start_live_window_control_server(port, cfg, app_paths, control_token_dir, no_prefs)?;
    let mut post_hook = channel.post_hook.take();
    while let Ok(req) = channel.request_rx.recv() {
        let res: Result<LiveControlFrameOutput, String> = win
            .dispatch_live_control_frame_with_hook(&req.raw_bytes, &req.auth, req.conn_authenticated, |app, hook_ctx| {
                if let Some(ref mut hook) = post_hook {
                    hook(app, hook_ctx)?;
                }
                Ok(())
            })
            .map_err(String::from);
        let quit = res.as_ref().is_ok_and(|out| out.quit);
        let _ = req.reply_tx.send(res);
        if quit {
            channel.shutdown.store(true, std::sync::atomic::Ordering::Release);
            break;
        }
    }
    drop(channel);
    guards._server_guard.stop();
    Ok(())
}

pub(crate) struct LiveControlServerGuards {
    _server_guard: LiveControlServerGuard,
    _token_guard: ControlTokenFileGuard,
}

pub(crate) fn start_live_window_control_server(
    port: u16,
    cfg: &LaunchConfig,
    app_paths: &AppPaths,
    control_token_dir: &Path,
    no_prefs: bool,
) -> Result<(LiveControlServerGuards, LiveControlChannel), String> {
    let auth = resolve_control_auth(cfg)?;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let checked = validate_loopback_addr(addr)?;
    let listener = bind_control_tcp_listener(checked).map_err(|err| format!("failed to bind control socket {checked}: {err}"))?;
    let token_path = control_token_file_path(control_token_dir, port);
    write_control_token_file(&token_path, &auth)?;
    let token_guard = ControlTokenFileGuard { path: token_path };
    start_live_window_control_on_listener(listener, auth, app_paths, no_prefs, token_guard)
}

pub(crate) fn start_live_window_control_on_listener(
    listener: TcpListener,
    auth: ControlAuth,
    app_paths: &AppPaths,
    no_prefs: bool,
    token_guard: ControlTokenFileGuard,
) -> Result<(LiveControlServerGuards, LiveControlChannel), String> {
    listener.set_nonblocking(true).map_err(|err| format!("failed to configure nonblocking control listener: {err}"))?;
    let (bridge, mut channel) = LiveControlBridge::new(auth);
    if let Some(hook) = make_control_pref_persist_hook(app_paths, no_prefs) {
        channel = channel.with_post_hook(hook);
    }
    let server_guard = spawn_live_control_accept_loop_with_reject(
        bridge,
        move || listener.accept().map(|(stream, _)| stream),
        serve_live_control_tcp_stream,
        reject_busy_control_tcp_stream,
    )?;
    let guards = LiveControlServerGuards { _server_guard: server_guard, _token_guard: token_guard };
    Ok((guards, channel))
}

fn reject_busy_control_tcp_stream(mut stream: TcpStream) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_millis(50)));
    write_busy_control_error(&mut stream);
    let _ = stream.shutdown(Shutdown::Both);
}

fn serve_live_control_tcp_stream(mut stream: TcpStream, bridge: &LiveControlBridge) -> std::io::Result<()> {
    // Accepted sockets inherit non-blocking mode from the listener on macOS/BSD.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_millis(100)))?;
    stream.set_write_timeout(Some(CONTROL_CLIENT_IDLE_TIMEOUT))?;
    let reader_stream = stream.try_clone()?;
    let mut reader = BufReader::new(reader_stream);
    serve_live_control_io(&mut reader, &mut stream, bridge, drain_oversized_tcp_stream)
}

fn drain_oversized_tcp_stream(tcp: &mut TcpStream) {
    let _ = tcp.shutdown(Shutdown::Write);
    // Drain bounded trailing frame bytes briefly after FIN so BSD/macOS sockets do not send TCP RST
    // and discard the JSON error response still in the client's receive buffer.
    let _ = tcp.set_read_timeout(Some(Duration::from_millis(20)));
    let mut discard = [0u8; 8192];
    let mut drained = 0usize;
    let deadline = Instant::now() + Duration::from_millis(50);
    while drained < 2 * 1024 * 1024 && Instant::now() < deadline {
        match tcp.read(&mut discard) {
            Ok(0) | Err(_) => break,
            Ok(n) => drained += n,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::time::Duration;

    use super::{drain_oversized_tcp_stream, reject_busy_control_tcp_stream};

    #[test]
    fn reject_busy_control_tcp_stream_writes_busy_error_and_closes() -> Result<(), String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let mut client = TcpStream::connect(addr).map_err(|e| e.to_string())?;
        client.set_read_timeout(Some(Duration::from_millis(500))).map_err(|e| e.to_string())?;
        let (server, _) = listener.accept().map_err(|e| e.to_string())?;

        reject_busy_control_tcp_stream(server);

        let mut response = String::new();
        client.read_to_string(&mut response).map_err(|e| e.to_string())?;
        assert!(!response.trim().is_empty(), "expected busy JSON error response, got empty stream");
        let parsed: serde_json::Value = serde_json::from_str(response.trim()).map_err(|e| e.to_string())?;
        assert_eq!(parsed.get("ok").and_then(serde_json::Value::as_bool), Some(false));
        Ok(())
    }

    #[test]
    fn drain_oversized_tcp_stream_shuts_down_write_and_drains_buffered_bytes() -> Result<(), String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let mut client = TcpStream::connect(addr).map_err(|e| e.to_string())?;
        client.set_read_timeout(Some(Duration::from_millis(300))).map_err(|e| e.to_string())?;
        let (mut server, _) = listener.accept().map_err(|e| e.to_string())?;

        client.write_all(&vec![b'x'; 4096]).map_err(|e| e.to_string())?;
        client.shutdown(Shutdown::Write).map_err(|e| e.to_string())?;

        drain_oversized_tcp_stream(&mut server);

        // Server must have sent FIN on its write half so client observes EOF immediately.
        let mut client_buf = [0u8; 16];
        let client_read = client.read(&mut client_buf).map_err(|e| format!("expected EOF on client after write shutdown: {e}"))?;
        assert_eq!(client_read, 0);

        // Trailing bytes sent by the client must have been drained from the server's receive buffer.
        server.set_read_timeout(Some(Duration::from_millis(100))).map_err(|e| e.to_string())?;
        let mut server_buf = [0u8; 16];
        let remaining = server.read(&mut server_buf).map_err(|e| e.to_string())?;
        assert_eq!(remaining, 0, "expected trailing bytes to be drained");
        Ok(())
    }
}

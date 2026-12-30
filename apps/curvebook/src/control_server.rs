#![forbid(unsafe_code)]

//! Loopback control socket lifecycle, bearer token file management, and preference-persistence hooks.

use std::ffi::OsString;
use std::io::{BufReader, Read};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use curvebook::desktop_host::{DesktopWindowSession, LiveControlFrameOutput};
use curvebook::gui_window::{LiveControlChannel, LiveControlPostHook};
use curvebook::live_control::{
    LiveControlBridge, LiveControlServerGuard, serve_live_control_io, spawn_live_control_accept_loop_with_reject, write_busy_control_error,
};
use curvebook_ui_egui::control_io::CONTROL_CLIENT_IDLE_TIMEOUT;
use curvebook_ui_egui::{ControlAuth, ControlPostRequestContext, UiApp, bind_control_tcp_listener, validate_loopback_addr};

use crate::cli::LaunchConfig;
use crate::paths_and_prefs::{AppPaths, persist_window_preferences_best_effort_for_window, window_preferences_differ_from_baseline};

#[cfg(test)]
pub(crate) use curvebook_platform::private_fs::MAX_CONTROL_TOKEN_FILE_BYTES;
pub(crate) use curvebook_platform::private_fs::read_control_token_file;

pub(crate) struct ControlTokenFileGuard {
    pub(crate) path: PathBuf,
    pub(crate) expected_token: String,
}

impl Drop for ControlTokenFileGuard {
    fn drop(&mut self) {
        if let Ok(on_disk) = read_control_token_file(&self.path)
            && on_disk.verify(&self.expected_token)
        {
            let _ = std::fs::remove_file(&self.path);
        }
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

fn maybe_persist_changed_control_prefs(baseline_id: u64, app: &UiApp, ctx: &ControlPostRequestContext<'_>, app_paths: &AppPaths, no_prefs: bool) {
    if no_prefs {
        return;
    }
    if ctx.request_ok && !ctx.rolled_back && window_preferences_differ_from_baseline(baseline_id, app, app_paths) {
        persist_window_preferences_best_effort_for_window(baseline_id, app, app_paths, false);
    }
}

fn make_control_pref_persist_hook(app_paths: &AppPaths, no_prefs: bool) -> Option<LiveControlPostHook> {
    if no_prefs {
        return None;
    }
    let paths = app_paths.clone();
    Some(Box::new(move |baseline_id: u64, app: &UiApp, ctx: &ControlPostRequestContext<'_>| {
        maybe_persist_changed_control_prefs(baseline_id, app, ctx, &paths, false);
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
    let baseline_id = win.preference_baseline_id();
    let mut post_hook = make_control_pref_persist_hook(app_paths, no_prefs);
    win.with_control_journal_hook(|app, on_post_request| {
        let mut persist_after_control = |app: &UiApp, ctx: &ControlPostRequestContext<'_>| -> Result<(), String> {
            on_post_request(app, ctx)?;
            if let Some(ref mut hook) = post_hook {
                hook(baseline_id, app, ctx)?;
            }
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
    let baseline_id = win.preference_baseline_id();
    while let Ok(req) = channel.request_rx.recv() {
        let res: Result<LiveControlFrameOutput, String> = win
            .dispatch_live_control_frame_with_hook(&req.raw_bytes, &req.auth, req.conn_authenticated, |app, hook_ctx| {
                if let Some(ref mut hook) = post_hook {
                    hook(baseline_id, app, hook_ctx)?;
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
    let token_guard = ControlTokenFileGuard { path: token_path, expected_token: auth.as_str().to_owned() };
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
        // (`drain_oversized_tcp_stream` already configured a short read timeout; avoid calling
        // `setsockopt(SO_RCVTIMEO)` after both sides have sent FIN, which returns `EINVAL` on macOS.)
        let mut server_buf = [0u8; 16];
        let remaining = server.read(&mut server_buf).map_err(|e| e.to_string())?;
        assert_eq!(remaining, 0, "expected trailing bytes to be drained");
        Ok(())
    }

    #[test]
    fn control_pref_persistence_uses_window_id_baseline_and_preserves_concurrent_edits() -> Result<(), Box<dyn std::error::Error>> {
        use super::{ControlPostRequestContext, LaunchConfig, serve_control_with_pref_persistence};
        use crate::paths_and_prefs::{configure_window_preferences_for_window, persist_window_preferences_best_effort_for_window, resolve_app_paths};
        use curvebook::desktop_host::{DesktopHostConfig, DesktopHostRuntime};
        use curvebook_format::versioned::load_preferences_file;
        use curvebook_ui_egui::{UiThemeMode, ViewportMetrics};

        let dir = std::env::temp_dir().join(format!(
            "cb-ctrl-prefs-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir)?;
        let app_paths = resolve_app_paths(None, Some(&dir))?;
        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { initial_viewport: vp, ..DesktopHostConfig::default() });
        let win1 = rt.open_window(None, vp)?;
        let win2 = rt.open_window(None, vp)?;

        // Both windows load initial baseline under their WindowId keys.
        {
            let w1 = rt.window_mut(win1)?;
            configure_window_preferences_for_window(w1.preference_baseline_id(), w1.app_mut(), &app_paths, &LaunchConfig::default(), false);
            let w2 = rt.window_mut(win2)?;
            configure_window_preferences_for_window(w2.preference_baseline_id(), w2.app_mut(), &app_paths, &LaunchConfig::default(), false);
        }

        // Window 2 saves theme = Dark to disk concurrently.
        {
            let w2 = rt.window_mut(win2)?;
            w2.app_mut().set_theme_mode(UiThemeMode::Dark);
            persist_window_preferences_best_effort_for_window(w2.preference_baseline_id(), w2.app(), &app_paths, false);
        }

        // Window 1 receives a control command that only changes locale to "de"; it must NOT clobber
        // Window 2's concurrent theme=Dark edit.
        {
            let w1 = rt.window_mut(win1)?;
            serve_control_with_pref_persistence(w1, &app_paths, false, |app, on_post| {
                let _ = app.set_locale("de");
                let ctx = ControlPostRequestContext {
                    method: "ui.locale.set",
                    steps: &[],
                    prev_undo_depth: 0,
                    prev_redo_depth: 0,
                    prev_dirty: false,
                    prev_mutation_seq: app.mutation_seq(),
                    rolled_back: false,
                    request_ok: true,
                };
                on_post(app, &ctx).map_err(std::io::Error::other)
            })?;
        }

        let saved = load_preferences_file(&app_paths.preferences_file)?;
        assert_eq!(saved.locale.as_deref(), Some("de"));
        assert_eq!(saved.theme.as_deref(), Some("dark"), "Window 1 control save must preserve Window 2's concurrent dark theme edit");

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn stale_control_token_guard_does_not_unlink_newer_instance_token() -> Result<(), Box<dyn std::error::Error>> {
        use super::{ControlTokenFileGuard, LaunchConfig, control_token_file_path, resolve_control_auth, write_control_token_file};
        use crate::paths_and_prefs::resolve_app_paths;

        let dir = std::env::temp_dir().join(format!(
            "cb-ctrl-tok-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir)?;
        let paths = resolve_app_paths(None, Some(&dir))?;
        let token_path = control_token_file_path(&paths.config_dir, 9129);
        let old_auth = resolve_control_auth(&LaunchConfig::default())?;
        let new_auth = resolve_control_auth(&LaunchConfig::default())?;

        write_control_token_file(&token_path, &new_auth)?;
        {
            let _stale = ControlTokenFileGuard { path: token_path.clone(), expected_token: old_auth.as_str().to_owned() };
        }
        assert!(token_path.exists(), "stale guard must not unlink a newer instance's token file");
        assert_eq!(std::fs::read_to_string(&token_path)?, new_auth.as_str());

        {
            let _owner = ControlTokenFileGuard { path: token_path.clone(), expected_token: new_auth.as_str().to_owned() };
        }
        assert!(!token_path.exists(), "matching owner guard must unlink its own token file on drop");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn cb_1561_first_control_command_pref_change_persists_immediately() -> Result<(), Box<dyn std::error::Error>> {
        use super::{ControlPostRequestContext, LaunchConfig, make_control_pref_persist_hook};
        use crate::paths_and_prefs::{configure_window_preferences_for_window, resolve_app_paths};
        use curvebook::desktop_host::{DesktopHostConfig, DesktopHostRuntime};
        use curvebook_format::versioned::load_preferences_file;
        use curvebook_ui_egui::{UiThemeMode, ViewportMetrics};

        let dir = std::env::temp_dir().join(format!(
            "cb-ctrl-first-pref-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir)?;
        let app_paths = resolve_app_paths(None, Some(&dir))?;
        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { initial_viewport: vp, ..DesktopHostConfig::default() });
        let win_id = rt.open_window(None, vp)?;
        let baseline_id = {
            let win = rt.window_mut(win_id)?;
            let bid = win.preference_baseline_id();
            configure_window_preferences_for_window(bid, win.app_mut(), &app_paths, &LaunchConfig::default(), false);
            bid
        };

        let mut hook = make_control_pref_persist_hook(&app_paths, false).ok_or("expected production hook")?;
        let win = rt.window_mut(win_id)?;
        win.app_mut().set_theme_mode(UiThemeMode::Dark);
        let ctx = ControlPostRequestContext {
            method: "ui.theme.set",
            steps: &[],
            prev_undo_depth: 0,
            prev_redo_depth: 0,
            prev_dirty: false,
            prev_mutation_seq: win.app().mutation_seq(),
            rolled_back: false,
            request_ok: true,
        };
        // Very first hook invocation on this window must persist immediately without a prior warmup command.
        hook(baseline_id, win.app(), &ctx)?;

        let saved = load_preferences_file(&app_paths.preferences_file)?;
        assert_eq!(saved.theme.as_deref(), Some("dark"));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}

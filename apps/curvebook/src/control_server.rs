#![forbid(unsafe_code)]

//! Loopback control socket lifecycle, bearer token file management, and preference-persistence hooks.

use std::ffi::OsString;
use std::io::{BufReader, Read};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use curvebook::desktop_host::{DesktopWindowSession, LiveControlFrameOutput};
use curvebook::gui_window::{LiveControlChannel, LiveControlPostHook};
use curvebook::live_control::{
    LiveControlBridge, LiveControlServerGuard, serve_live_control_io, spawn_live_control_accept_loop_with_reject_and_on_exit,
    write_busy_control_error,
};
use curvebook_platform::sync::Mutex;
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
    pub(crate) unlink_on_drop: bool,
}

impl ControlTokenFileGuard {
    pub(crate) fn owned(path: PathBuf, expected_token: String) -> Self {
        Self { path, expected_token, unlink_on_drop: true }
    }

    pub(crate) fn borrowed(path: PathBuf, expected_token: String) -> Self {
        Self { path, expected_token, unlink_on_drop: false }
    }
}

impl Drop for ControlTokenFileGuard {
    fn drop(&mut self) {
        if !self.unlink_on_drop {
            return;
        }
        if let Ok(on_disk) = read_control_token_file(&self.path)
            && on_disk.verify(&self.expected_token)
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn token_paths_equivalent(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(abs_a), Ok(abs_b)) = (std::path::absolute(a), std::path::absolute(b))
        && abs_a == abs_b
    {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b))
            && ma.dev() == mb.dev()
            && ma.ino() == mb.ino()
        {
            return true;
        }
    }
    curvebook_format::recovery::canonicalize_document_path_string(a) == curvebook_format::recovery::canonicalize_document_path_string(b)
}

fn parse_control_token_port(file_name: &str) -> Option<u16> {
    let digits = file_name.strip_prefix("control-")?.strip_suffix(".token")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port = digits.parse::<u16>().ok()?;
    (port > 0).then_some(port)
}

fn is_loopback_control_port_live(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    match bind_control_tcp_listener(addr) {
        Ok(probe) => {
            drop(probe);
            false
        }
        Err(_) => true,
    }
}

/// Sweep stale auto-generated `control-<port>.token` regular non-symlink files left behind by
/// prior crashes, `SIGTERM`, or macOS quits in `token_dir`.
///
/// Skips live listening loopback ports, `active_port`, and any explicit `user_token_file`.
pub(crate) fn sweep_stale_control_token_files(token_dir: &Path, active_port: Option<u16>, user_token_file: Option<&Path>) -> usize {
    sweep_stale_control_token_files_with(token_dir, active_port, user_token_file, &is_loopback_control_port_live)
}

fn sweep_stale_control_token_files_with(
    token_dir: &Path,
    active_port: Option<u16>,
    user_token_file: Option<&Path>,
    is_port_live: &dyn Fn(u16) -> bool,
) -> usize {
    let Ok(dir_meta) = std::fs::symlink_metadata(token_dir) else {
        return 0;
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
        return 0;
    }
    if curvebook_platform::private_fs::verify_private_secret_dir(token_dir, "control token directory", false).is_err() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(token_dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let os_name = entry.file_name();
        let Some(name) = os_name.to_str() else {
            continue;
        };
        let Some(port) = parse_control_token_port(name) else {
            continue;
        };
        if active_port == Some(port) {
            continue;
        }
        let path = entry.path();
        if user_token_file.is_some_and(|user_path| token_paths_equivalent(user_path, &path)) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            continue;
        }
        if is_port_live(port) {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            removed = removed.saturating_add(1);
        }
    }
    removed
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
    _token_guard: Arc<Mutex<Option<ControlTokenFileGuard>>>,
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
    let user_supplied_same_file = cfg.control_token_file.as_deref().is_some_and(|user_path| token_paths_equivalent(user_path, &token_path));
    let token_guard = if user_supplied_same_file {
        ControlTokenFileGuard::borrowed(token_path, auth.as_str().to_owned())
    } else {
        write_control_token_file(&token_path, &auth)?;
        ControlTokenFileGuard::owned(token_path, auth.as_str().to_owned())
    };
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
    let shared_token_guard = Arc::new(Mutex::named("control_server.token_guard", Some(token_guard)));
    let token_guard_for_accept_exit = Arc::clone(&shared_token_guard);
    let server_guard = spawn_live_control_accept_loop_with_reject_and_on_exit(
        bridge,
        move || listener.accept().map(|(stream, _)| stream),
        serve_live_control_tcp_stream,
        reject_busy_control_tcp_stream,
        move || {
            if let Ok(mut guard) = token_guard_for_accept_exit.lock() {
                let _ = guard.take();
            }
        },
    )?;
    let guards = LiveControlServerGuards { _server_guard: server_guard, _token_guard: shared_token_guard };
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
            let _stale = ControlTokenFileGuard::owned(token_path.clone(), old_auth.as_str().to_owned());
        }
        assert!(token_path.exists(), "stale guard must not unlink a newer instance's token file");
        assert_eq!(std::fs::read_to_string(&token_path)?, new_auth.as_str());

        {
            let _owner = ControlTokenFileGuard::owned(token_path.clone(), new_auth.as_str().to_owned());
        }
        assert!(!token_path.exists(), "matching owner guard must unlink its own token file on drop");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn user_supplied_control_token_file_is_never_unlinked_on_drop() -> Result<(), Box<dyn std::error::Error>> {
        use super::{LaunchConfig, control_token_file_path, start_live_window_control_server, write_control_token_file};
        use crate::paths_and_prefs::resolve_app_paths;

        let dir = std::env::temp_dir().join(format!(
            "cb-ctrl-user-tok-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        curvebook_platform::private_fs::ensure_private_secret_dir(&dir)?;
        let probe = match TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(_) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Ok(());
            }
        };
        let port = probe.local_addr()?.port();
        drop(probe);

        let paths = resolve_app_paths(None, Some(&dir))?;
        let user_token_path = control_token_file_path(&dir, port);
        let auth = curvebook_ui_egui::ControlAuth::generate()?;
        write_control_token_file(&user_token_path, &auth)?;

        let cfg = LaunchConfig { control_token_file: Some(user_token_path.clone()), ..LaunchConfig::default() };
        let (guards, channel) = start_live_window_control_server(port, &cfg, &paths, &dir, true)?;
        drop(channel);
        drop(guards);

        assert!(user_token_path.is_file(), "user-supplied --control-token-file must never be unlinked on server stop");
        assert_eq!(std::fs::read_to_string(&user_token_path)?, auth.as_str());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn sweep_stale_control_token_files_removes_dead_ports_and_skips_live_active_and_symlinks() -> Result<(), Box<dyn std::error::Error>> {
        use super::{control_token_file_path, sweep_stale_control_token_files_with, write_control_token_file};

        let dir = std::env::temp_dir().join(format!(
            "cb-ctrl-sweep-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        curvebook_platform::private_fs::ensure_private_secret_dir(&dir)?;

        let auth = curvebook_ui_egui::ControlAuth::generate()?;
        let stale_tok = control_token_file_path(&dir, 41_101);
        let live_tok = control_token_file_path(&dir, 41_102);
        let active_tok = control_token_file_path(&dir, 41_103);
        let user_tok = control_token_file_path(&dir, 41_104);
        let unrelated = dir.join("preferences.json");
        write_control_token_file(&stale_tok, &auth)?;
        write_control_token_file(&live_tok, &auth)?;
        write_control_token_file(&active_tok, &auth)?;
        write_control_token_file(&user_tok, &auth)?;
        std::fs::write(&unrelated, b"{}")?;

        #[cfg(unix)]
        let sym_tok = {
            let outside = dir.join("outside.txt");
            std::fs::write(&outside, b"keep")?;
            let sym = control_token_file_path(&dir, 41_105);
            std::os::unix::fs::symlink(&outside, &sym)?;
            sym
        };

        let removed = sweep_stale_control_token_files_with(&dir, Some(41_103), Some(&user_tok), &|port| port == 41_102);
        assert_eq!(removed, 1, "only stale port 41101 token should be removed");
        assert!(!stale_tok.exists(), "stale token must be removed");
        assert!(live_tok.is_file(), "live listening port token must be preserved");
        assert!(active_tok.is_file(), "active_port token must be preserved");
        assert!(user_tok.is_file(), "explicit user_token_file must be preserved");
        assert!(unrelated.is_file(), "unrelated files must be untouched");
        #[cfg(unix)]
        assert!(sym_tok.symlink_metadata()?.file_type().is_symlink(), "symlink token file must never be removed");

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

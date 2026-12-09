//! Native desktop entry point for CurveBook.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use curvebook::desktop_host::{
    DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime, DesktopWindowId, DesktopWindowSession, LiveControlFrameOutput, StartupImportWarnings,
    allocate_fresh_isolated_journal_dir, dir_has_active_lease, dir_has_unrecovered_crash, format_recovery_failure_warning,
    open_dir_with_policy_safe_recovery, open_document_from_files_with_warnings, open_fresh_journal_for_seeded_session,
};
use curvebook::gui_window::{LiveControlChannel, LiveControlPostHook, NativeDesktopLaunchError, run_native_desktop_with_control};
use curvebook::live_control::{
    LiveControlBridge, LiveControlServerGuard, serve_live_control_io, spawn_live_control_accept_loop_with_reject, write_busy_control_error,
};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::recovery::{CrashRecoveryJournal, DirectoryJournalBackend, RecoveryReport};
use curvebook_format::versioned::{
    CURRENT_PREFERENCES_VERSION, MAX_PREFERENCES_FILE_BYTES, PreferencesFile, load_preferences_file, save_preferences_file,
};
use curvebook_render::RenderTargetSpec;
use curvebook_text::{TrueTypeFontInfo, parse_truetype_font_info};
use curvebook_ui_egui::control_io::CONTROL_CLIENT_IDLE_TIMEOUT;
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::theme::install_fonts;
use curvebook_ui_egui::{
    ControlAuth, ControlPostRequestContext, DEFAULT_UI_SCALE, ScreenshotRegionTarget, UiApp, UiThemeMode, WorkspaceLayoutPreferences,
    bind_control_tcp_listener, extract_compact_toolbar_from_preferences_extra, extract_descriptive_default_from_preferences_extra,
    extract_export_figure_default_from_preferences_extra, extract_recent_items_from_preferences_extra, extract_ui_scale_from_preferences_extra,
    extract_workspace_layout_from_preferences_extra, normalize_beta_gui_locale, normalize_locale, parse_control_port, validate_loopback_addr,
    write_compact_toolbar_to_preferences_extra, write_descriptive_default_to_preferences_extra, write_export_figure_default_to_preferences_extra,
    write_recent_items_to_preferences_extra, write_ui_scale_to_preferences_extra, write_workspace_layout_to_preferences_extra,
};

const RECOVERY_LOCK_TTL_MS: u64 = 300_000;
const MAX_FONT_FILE_BYTES: usize = 64 * 1024 * 1024;
const MAX_EVENT_SCRIPT_BYTES: usize = 64 * 1024 * 1024;

const USAGE: &str = "\
usage: curvebook [options] [--] [file...]

options:
  --control <port>         listen on 127.0.0.1:<port> for authenticated JSON-lines automation (or CURVEBOOK_CONTROL_PORT; headless unless --window)
  --control-token <token>  bearer token for --control authentication (prefer CURVEBOOK_CONTROL_TOKEN on multi-user systems; CLI args are visible in ps)
  --window                 attach a visible desktop window to --control <port> or CURVEBOOK_CONTROL_PORT
  --ui-backend <name>      select UI backend (`egui` sole desktop backend; `legacy` is rejected; overrides CURVEBOOK_UI_BACKEND)
  --in-window-menus     render the menu bar inside the window on macOS
  --new-instance        open files in a separate application window
  --headless-once       render one discarded 800x520 egui software smoke frame and exit
  --portable-dir <dir>  store config, shortcuts, and crash-recovery journal under <dir>/curvebook-data
  --ttf-font <path>     load and validate an external TrueType/SFNT (.ttf) font file
  --rulers              show physical canvas rulers on startup
  --event-script <path> replay newline-delimited DesktopHostEvent JSONL commands
  --                    stop parsing options; treat remaining arguments as file paths
  -V, --version         print version and exit
  -h, --help            print this help message and exit
";

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliAction {
    PrintVersion,
    PrintHelp,
    Launch(LaunchConfig),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct LaunchConfig {
    control_port: Option<u16>,
    control_token: Option<String>,
    window: bool,
    in_window_menus: bool,
    new_instance: bool,
    headless_once: bool,
    portable_dir: Option<PathBuf>,
    ttf_font: Option<PathBuf>,
    rulers: bool,
    event_script: Option<PathBuf>,
    files: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AppPaths {
    portable: bool,
    config_dir: PathBuf,
    data_dir: PathBuf,
    preferences_file: PathBuf,
    shortcuts_file: PathBuf,
    recovery_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StartupError {
    message: String,
    dialog_already_shown: bool,
}

impl std::fmt::Display for StartupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StartupError {}

impl From<String> for StartupError {
    fn from(message: String) -> Self {
        Self { message, dialog_already_shown: false }
    }
}

impl From<NativeDesktopLaunchError> for StartupError {
    fn from(err: NativeDesktopLaunchError) -> Self {
        Self { message: err.message, dialog_already_shown: err.dialog_shown }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let env_port = std::env::var("CURVEBOOK_CONTROL_PORT").ok();
    let env_token = std::env::var("CURVEBOOK_CONTROL_TOKEN").ok();
    curvebook::startup_log::install_panic_hook(should_show_native_startup_error_dialog(&args, env_port.as_deref(), &|key| std::env::var_os(key)));
    match run_with_process_env(&args, env_port.as_deref(), env_token.as_deref(), |key| std::env::var_os(key)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            curvebook::startup_log::log_line("startup_error", &err.message);
            if !err.dialog_already_shown {
                eprintln!("error: {}", err.message);
            }
            if should_show_native_startup_error_dialog_for_error(&err, &args, env_port.as_deref(), &|key| std::env::var_os(key)) {
                let _ = rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title("CurveBook Could Not Open")
                    .set_description(format!("CurveBook encountered a startup error and could not open:\n\n{}", err.message))
                    .set_buttons(rfd::MessageButtons::Ok)
                    .show();
            }
            ExitCode::FAILURE
        }
    }
}

fn has_native_display_server(env_get: &impl Fn(&str) -> Option<OsString>) -> bool {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        env_get("DISPLAY").is_some_and(|v| !v.is_empty()) || env_get("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        let _ = env_get;
        true
    }
}

fn should_show_native_startup_error_dialog(args: &[String], env_port: Option<&str>, env_get: &impl Fn(&str) -> Option<OsString>) -> bool {
    if parse_env_truthy(env_get("CI").as_deref()) || !has_native_display_server(env_get) {
        return false;
    }
    match parse_args_with_env_and_backend(args, env_port, None, None) {
        Ok(CliAction::Launch(cfg)) => should_launch_window(&cfg),
        Ok(CliAction::PrintVersion | CliAction::PrintHelp) | Err(_) => false,
    }
}

fn should_show_native_startup_error_dialog_for_error(
    err: &StartupError,
    args: &[String],
    env_port: Option<&str>,
    env_get: &impl Fn(&str) -> Option<OsString>,
) -> bool {
    !err.dialog_already_shown && should_show_native_startup_error_dialog(args, env_port, env_get)
}

#[cfg(test)]
fn run(args: &[String]) -> Result<(), String> {
    run_with_process_env(args, None, None, |_| None).map_err(|err| err.message)
}

fn run_with_process_env(
    args: &[String],
    env_port: Option<&str>,
    env_token: Option<&str>,
    env_get: impl Fn(&str) -> Option<OsString>,
) -> Result<(), StartupError> {
    let mut stderr = std::io::stderr();
    run_with_process_env_and_stderr(args, env_port, env_token, env_get, &mut stderr)
}

fn run_with_process_env_and_stderr(
    args: &[String],
    env_port: Option<&str>,
    env_token: Option<&str>,
    env_get: impl Fn(&str) -> Option<OsString>,
    stderr: &mut dyn Write,
) -> Result<(), StartupError> {
    let env_backend_os = env_get("CURVEBOOK_UI_BACKEND");
    let env_backend = match env_backend_os {
        Some(raw) => Some(raw.into_string().map_err(|_| String::from("non-UTF-8 CURVEBOOK_UI_BACKEND environment variable"))?),
        None => None,
    };
    let action = parse_args_with_env_and_backend(args, env_port, env_token, env_backend.as_deref())?;
    match action {
        CliAction::PrintVersion => {
            println!("CurveBook {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        CliAction::PrintHelp => {
            print!("{USAGE}");
            Ok(())
        }
        CliAction::Launch(cfg) => {
            if args_contain_cli_control_token(args) {
                let _ = writeln!(
                    stderr,
                    "curvebook warning: --control-token exposes the secret in process arguments (ps); prefer CURVEBOOK_CONTROL_TOKEN on multi-user systems"
                );
            }
            warn_or_reject_non_utf8_control_env(&cfg, env_port, env_token, &env_get)?;
            launch_application_with_env(&cfg, env_get)
        }
    }
}

fn args_contain_cli_control_token(args: &[String]) -> bool {
    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "--" => return false,
            "--control-token" => return true,
            "--control" | "--portable-dir" | "--ttf-font" | "--event-script" | "--ui-backend" => i += 2,
            _ => i += 1,
        }
    }
    false
}

fn warn_or_reject_non_utf8_control_env(
    cfg: &LaunchConfig,
    env_port: Option<&str>,
    env_token: Option<&str>,
    env_get: &impl Fn(&str) -> Option<OsString>,
) -> Result<(), String> {
    if cfg.control_port.is_none()
        && env_port.is_none()
        && let Some(raw_os) = env_get("CURVEBOOK_CONTROL_PORT")
        && raw_os.to_str().is_none()
    {
        eprintln!("curvebook warning: ignoring non-UTF-8 CURVEBOOK_CONTROL_PORT");
    }
    if cfg.control_token.is_none()
        && env_token.is_none()
        && let Some(raw_os) = env_get("CURVEBOOK_CONTROL_TOKEN")
        && raw_os.to_str().is_none()
    {
        if cfg.control_port.is_some() {
            return Err(String::from("invalid CURVEBOOK_CONTROL_TOKEN: must be valid UTF-8"));
        }
        eprintln!("curvebook warning: ignoring non-UTF-8 CURVEBOOK_CONTROL_TOKEN");
    }
    Ok(())
}

#[cfg(test)]
fn parse_args(args: &[String], env_port: Option<&str>) -> Result<CliAction, String> {
    parse_args_with_env(args, env_port, None)
}

#[cfg(test)]
fn parse_args_with_env(args: &[String], env_port: Option<&str>, env_token: Option<&str>) -> Result<CliAction, String> {
    parse_args_with_env_and_backend(args, env_port, env_token, None)
}

fn parse_args_with_env_and_backend(
    args: &[String],
    env_port: Option<&str>,
    env_token: Option<&str>,
    env_ui_backend: Option<&str>,
) -> Result<CliAction, String> {
    let mut cfg = LaunchConfig::default();
    let mut cli_ui_backend: Option<String> = None;
    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-V" | "--version" => return Ok(CliAction::PrintVersion),
            "-h" | "--help" => return Ok(CliAction::PrintHelp),
            "--control" => {
                let raw = args.get(i + 1).ok_or_else(|| String::from("--control requires a TCP port (1..=65535)"))?;
                cfg.control_port = Some(parse_port(raw)?);
                i += 2;
            }
            "--control-token" => {
                let raw = args.get(i + 1).ok_or_else(|| String::from("--control-token requires a non-empty token"))?;
                let validated = ControlAuth::from_token(raw.as_str()).map_err(|err| format!("invalid --control-token: {err}"))?;
                cfg.control_token = Some(validated.as_str().to_owned());
                i += 2;
            }
            "--window" => {
                cfg.window = true;
                i += 1;
            }
            "--ui-backend" => {
                let raw = args.get(i + 1).ok_or_else(|| String::from("--ui-backend requires `egui` (`legacy` has been removed)"))?;
                cli_ui_backend = Some(raw.clone());
                i += 2;
            }
            flag if flag.starts_with("--ui-backend=") => {
                let raw = flag.trim_start_matches("--ui-backend=");
                cli_ui_backend = Some(raw.to_owned());
                i += 1;
            }
            "--in-window-menus" => {
                cfg.in_window_menus = true;
                i += 1;
            }
            "--new-instance" => {
                cfg.new_instance = true;
                i += 1;
            }
            "--headless-once" => {
                cfg.headless_once = true;
                i += 1;
            }
            "--portable-dir" => {
                let raw = args.get(i + 1).ok_or_else(|| String::from("--portable-dir requires a directory path"))?;
                if raw.trim().is_empty() {
                    return Err(String::from("--portable-dir requires a non-empty directory path"));
                }
                cfg.portable_dir = Some(PathBuf::from(raw));
                i += 2;
            }
            "--ttf-font" => {
                let raw = args.get(i + 1).ok_or_else(|| String::from("--ttf-font requires a .ttf font file path"))?;
                if raw.trim().is_empty() {
                    return Err(String::from("--ttf-font requires a non-empty file path"));
                }
                cfg.ttf_font = Some(PathBuf::from(raw));
                i += 2;
            }
            "--rulers" => {
                cfg.rulers = true;
                i += 1;
            }
            "--event-script" => {
                let raw = args.get(i + 1).ok_or_else(|| String::from("--event-script requires a JSONL file path"))?;
                if raw.trim().is_empty() {
                    return Err(String::from("--event-script requires a non-empty file path"));
                }
                cfg.event_script = Some(PathBuf::from(raw));
                i += 2;
            }
            "--" => {
                if let Some(rest) = args.get(i + 1..) {
                    cfg.files.extend(rest.iter().map(PathBuf::from));
                }
                break;
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown option `{flag}` (use `--` before file paths starting with `-`)\n\n{USAGE}"));
            }
            path => {
                cfg.files.push(PathBuf::from(path));
                i += 1;
            }
        }
    }

    validate_retired_ui_backend_flag(env_ui_backend, cli_ui_backend.as_deref())?;
    apply_env_control_overrides(&mut cfg, env_port, env_token)?;
    validate_launch_config(&cfg)?;

    Ok(CliAction::Launch(cfg))
}

fn validate_retired_ui_backend_flag(env_val: Option<&str>, cli_val: Option<&str>) -> Result<(), String> {
    if let Some(cli) = cli_val.map(str::trim).filter(|s| !s.is_empty()) {
        if cli.eq_ignore_ascii_case("legacy") {
            return Err(String::from("invalid --ui-backend value `legacy`: legacy UI backend has been retired; use `egui`"));
        }
        if !cli.eq_ignore_ascii_case("egui") {
            return Err(format!("invalid --ui-backend value `{cli}`; expected `egui`"));
        }
        return Ok(());
    }
    if let Some(env_raw) = env_val.map(str::trim).filter(|s| !s.is_empty()) {
        if env_raw.eq_ignore_ascii_case("legacy") {
            return Err(String::from("invalid CURVEBOOK_UI_BACKEND value `legacy`: legacy UI backend has been retired; use `egui`"));
        }
        if !env_raw.eq_ignore_ascii_case("egui") {
            return Err(format!("invalid CURVEBOOK_UI_BACKEND value `{env_raw}`; expected `egui`"));
        }
    }
    Ok(())
}

fn validate_launch_config(cfg: &LaunchConfig) -> Result<(), String> {
    if cfg.window && cfg.headless_once {
        return Err(String::from("--window cannot be combined with --headless-once"));
    }
    Ok(())
}

fn apply_env_control_overrides(cfg: &mut LaunchConfig, env_port: Option<&str>, env_token: Option<&str>) -> Result<(), String> {
    if cfg.control_port.is_none()
        && let Some(raw_env) = env_port.map(str::trim).filter(|s| !s.is_empty())
    {
        match parse_port(raw_env) {
            Ok(port) => cfg.control_port = Some(port),
            Err(err) => {
                eprintln!("curvebook warning: ignoring invalid CURVEBOOK_CONTROL_PORT `{raw_env}`: {err}");
            }
        }
    }
    if cfg.control_token.is_none()
        && let Some(raw_tok) = env_token.map(str::trim).filter(|s| !s.is_empty())
    {
        match ControlAuth::from_token(raw_tok) {
            Ok(validated) => cfg.control_token = Some(validated.as_str().to_owned()),
            Err(err) if cfg.control_port.is_some() => {
                return Err(format!("invalid CURVEBOOK_CONTROL_TOKEN: {err}"));
            }
            Err(err) => {
                eprintln!("curvebook warning: ignoring invalid CURVEBOOK_CONTROL_TOKEN: {err}");
            }
        }
    }
    Ok(())
}

fn can_create_recovery_root(path: &Path) -> Result<bool, String> {
    if path.exists() {
        return Ok(true);
    }
    match std::fs::create_dir_all(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Ok(false),
        Err(err) => Err(format!("failed to create recovery directory `{}`: {err}", path.display())),
    }
}

struct RuntimeShutdownGuard {
    runtime: Option<DesktopHostRuntime>,
}

impl RuntimeShutdownGuard {
    fn new(runtime: DesktopHostRuntime) -> Self {
        Self { runtime: Some(runtime) }
    }

    fn get_mut(&mut self) -> Result<&mut DesktopHostRuntime, String> {
        self.runtime.as_mut().ok_or_else(|| String::from("desktop runtime already consumed"))
    }

    fn take(&mut self) -> Result<DesktopHostRuntime, String> {
        self.runtime.take().ok_or_else(|| String::from("desktop runtime already consumed"))
    }

    fn close_cleanly(&mut self) -> Result<(), String> {
        match self.runtime.take() {
            Some(mut rt) => rt.close_all_force(),
            None => Ok(()),
        }
    }
}

impl Drop for RuntimeShutdownGuard {
    fn drop(&mut self) {
        if let Some(mut rt) = self.runtime.take() {
            let _ = rt.close_all_force();
        }
    }
}

fn configure_window_preferences(app: &mut UiApp, app_paths: &AppPaths, cfg: &LaunchConfig, no_prefs: bool) {
    if !no_prefs && let Err(err) = load_shortcut_preferences(app, app_paths) {
        eprintln!("curvebook preferences warning: {err}; using default preferences");
        app.shortcuts.reset_all();
    }
    if cfg.rulers {
        app.canvas_dialogs.rulers_visible = true;
    }
    app.sync_views();
}

fn persist_window_preferences_best_effort(app: &UiApp, app_paths: &AppPaths, no_prefs: bool) {
    if no_prefs {
        return;
    }
    match should_persist_preferences(app, app_paths) {
        Ok(true) => {
            if let Err(err) = save_shortcut_preferences(app, app_paths) {
                eprintln!("curvebook preferences warning: {err}; leaving preferences untouched");
            }
        }
        Ok(false) => {}
        Err(err) => {
            eprintln!("curvebook preferences warning: {err}; leaving preferences untouched");
        }
    }
}

#[cfg(test)]
fn launch_application(cfg: &LaunchConfig) -> Result<(), String> {
    launch_application_with_env(cfg, |_| None).map_err(|err| err.message)
}

fn should_launch_window(cfg: &LaunchConfig) -> bool {
    !cfg.headless_once && (cfg.window || (cfg.event_script.is_none() && cfg.control_port.is_none()))
}

fn is_delimited_startup_file(path: &Path) -> bool {
    path.extension().and_then(OsStr::to_str).is_some_and(|ext| ext.eq_ignore_ascii_case("csv") || ext.eq_ignore_ascii_case("tsv"))
}

/// Merge CLI file arguments with any cold-launch OS open-file paths queued before session
/// initialization (`R30.4`). Keeps at most one project file plus any delimited tables in the
/// initial window startup slice and returns extra project files to be opened in additional
/// windows once the host event loop starts.
fn merge_startup_files(cli_files: &[PathBuf], queued_os_files: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut initial = cli_files.to_vec();
    let mut deferred = Vec::new();
    let mut has_project = initial.iter().any(|p| !is_delimited_startup_file(p));
    for path in queued_os_files {
        if is_delimited_startup_file(&path) {
            initial.push(path);
        } else if !has_project {
            has_project = true;
            initial.push(path);
        } else {
            deferred.push(path);
        }
    }
    (initial, deferred)
}

fn launch_application_with_env(cfg: &LaunchConfig, env_get: impl Fn(&str) -> Option<OsString>) -> Result<(), StartupError> {
    validate_launch_config(cfg)?;
    let _loaded_fonts = install_fonts();
    let _ = curvebook_ui_egui::bundled_fonts_enabled();
    let _ = curvebook_format::EXTENSION;

    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let no_prefs = is_no_prefs_enabled(&env_get);
    let app_paths = resolve_app_paths_with_env(exe_dir.as_deref(), cfg.portable_dir.as_deref(), &env_get)?;
    if !no_prefs && !cfg.headless_once {
        curvebook::startup_log::init_startup_log(app_paths.data_dir.join("startup.log"));
    }
    let _validated_font = cfg.ttf_font.as_deref().map(load_validated_ttf_font).transpose()?;

    let launch_window = should_launch_window(cfg);
    let enable_recovery = !no_prefs && (app_paths.portable || !cfg.headless_once);
    let initial_viewport = if launch_window { ViewportMetrics::new(1280.0, 800.0, 2.0) } else { ViewportMetrics::new(400.0, 260.0, 2.0) };
    let recovery_root =
        if enable_recovery && can_create_recovery_root(&app_paths.recovery_dir)? { Some(app_paths.recovery_dir.clone()) } else { None };

    let host_cfg = DesktopHostConfig {
        in_window_menus: cfg.in_window_menus,
        new_instance: cfg.new_instance,
        locale_override: None,
        theme_override: None,
        recovery_root: recovery_root.clone(),
        initial_viewport,
        ..DesktopHostConfig::default()
    };
    let mut runtime_guard = RuntimeShutdownGuard::new(DesktopHostRuntime::new(host_cfg));

    // Hydrate persisted preferences into EVERY newly opened window (initial, recovered, and
    // secondary `Cmd+N` windows) before explicit CLI/config overrides so closing a secondary
    // window can never overwrite `preferences.json` with factory defaults (`AUD-06-04`).
    {
        let init_paths = app_paths.clone();
        let init_cfg = cfg.clone();
        runtime_guard.get_mut()?.set_preferences_init_hook(move |app| {
            configure_window_preferences(app, &init_paths, &init_cfg, no_prefs);
        });
    }
    if !no_prefs {
        let persist_paths = app_paths.clone();
        runtime_guard.get_mut()?.set_preferences_persist_hook(move |app| {
            persist_window_preferences_best_effort(app, &persist_paths, false);
        });
    }

    let (startup_files, deferred_os_files) = merge_startup_files(&cfg.files, curvebook::mac_menu::drain_pending_os_open_files());
    if !deferred_os_files.is_empty() {
        let _ = curvebook::mac_menu::enqueue_os_open_files(deferred_os_files);
    }

    let (initial_win_id, startup_warnings) = if cfg.new_instance {
        let (session, warnings) = open_document_from_files_with_warnings(&startup_files)?;
        let attach_recovery = recovery_root.is_some();
        let win_id = runtime_guard.get_mut()?.open_window_with_session(session, initial_viewport, attach_recovery)?;
        (win_id, warnings)
    } else {
        let startup = open_startup_session_with_recovery(&startup_files, &app_paths, enable_recovery, now_epoch_ms())?;
        let recovery_dir = startup.recovery_dir.unwrap_or_else(|| app_paths.recovery_dir.clone());
        let win_id = if let Some(journal) = startup.journal {
            runtime_guard.get_mut()?.open_window_with_recovery(startup.session, initial_viewport, recovery_dir, journal, startup.report)?
        } else {
            runtime_guard.get_mut()?.open_window_with_session(startup.session, initial_viewport, false)?
        };
        (win_id, startup.startup_warnings)
    };
    if let Some(ref warnings) = startup_warnings {
        runtime_guard.get_mut()?.record_startup_import_warnings(initial_win_id, warnings);
    }
    if enable_recovery && !cfg.headless_once {
        let (_, recovery_failures) = runtime_guard.get_mut()?.recover_stale_journals_with_failures(initial_viewport, now_epoch_ms());
        let remaining_failures: Vec<String> = recovery_failures
            .into_iter()
            .filter(|failure| {
                !startup_warnings.as_ref().is_some_and(|sw| {
                    sw.warnings.iter().any(|w| failure == &w.message || failure.contains(&w.message) || w.message.contains(failure))
                })
            })
            .collect();
        if !remaining_failures.is_empty() {
            for failure in &remaining_failures {
                eprintln!("curvebook recovery warning: {failure}");
            }
            let warnings: Vec<curvebook_format::ImportWarning> = remaining_failures
                .into_iter()
                .map(|msg| {
                    curvebook_format::ImportWarning::new(
                        curvebook_format::ImportWarningKind::MissingMetadata,
                        "recovery",
                        format_recovery_failure_warning(&msg),
                    )
                })
                .collect();
            let warn_payload = StartupImportWarnings { path: app_paths.recovery_dir.clone(), command_id: Some("recovery.scan"), warnings };
            runtime_guard.get_mut()?.record_startup_import_warnings(initial_win_id, &warn_payload);
        }
        if !startup_files.is_empty() {
            let _ = runtime_guard.get_mut()?.focus_window(initial_win_id);
        }
    }

    if let Some(script_path) = cfg.event_script.as_deref() {
        let script = curvebook_platform::fs::read_regular_file_utf8(script_path, MAX_EVENT_SCRIPT_BYTES)
            .map_err(|err| format!("failed to read --event-script `{}`: {err}", script_path.display()))?;
        let _ = runtime_guard.get_mut()?.run_event_script_jsonl(&script)?;
    }

    if launch_window {
        let extra_ttf_bytes = cfg
            .ttf_font
            .as_deref()
            .map(|path| {
                curvebook_platform::fs::read_regular_file_bytes(path, MAX_FONT_FILE_BYTES)
                    .map_err(|err| format!("failed to read `--ttf-font` `{}`: {err}", path.display()))
            })
            .transpose()?;
        let cleanup_paths = app_paths.clone();
        let cleanup = Box::new(move |rt: &mut DesktopHostRuntime| -> Result<(), String> {
            let focused_id = rt.focused_window_id();
            for win_id in rt.window_ids() {
                if Some(win_id) != focused_id
                    && let Ok(win) = rt.window(win_id)
                {
                    persist_window_preferences_best_effort(win.app(), &cleanup_paths, no_prefs);
                }
            }
            if let Some(focused_id) = focused_id
                && let Ok(win) = rt.window(focused_id)
            {
                persist_window_preferences_best_effort(win.app(), &cleanup_paths, no_prefs);
            }
            Ok(())
        });
        let (live_guards, live_control) = match cfg.control_port {
            Some(port) => {
                let (guards, channel) = start_live_window_control_server(port, cfg, &app_paths, no_prefs)?;
                (Some(guards), Some(channel))
            }
            None => (None, None),
        };
        let runtime = runtime_guard.take()?;
        let res = run_native_desktop_with_control(runtime, extra_ttf_bytes, cleanup, live_control).map_err(StartupError::from);
        drop(live_guards);
        return res;
    }

    if cfg.headless_once {
        let headless_ids = runtime_guard.get_mut()?.window_ids();
        for win_id in headless_ids {
            let redraw = runtime_guard.get_mut()?.dispatch(DesktopHostEvent::RedrawRequested { window_id: win_id })?;
            let frame = redraw.frame.ok_or_else(|| format!("missing headless frame for window `{win_id}`"))?;
            if frame.rgba_bytes.is_empty() || frame.width_px == 0 || frame.height_px == 0 {
                return Err(StartupError::from(String::from("headless desktop host produced empty RGBA framebuffer")));
            }
            let rt = runtime_guard.get_mut()?;
            let win = rt.window_mut(win_id)?;
            let (png, _, _) = win
                .app_mut()
                .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 800, height_px: 520, dpi: 144 }, ScreenshotRegionTarget::FullWindow)
                .map_err(|err| format!("headless frame render failed: {err}"))?;
            if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err(StartupError::from(String::from("headless egui rasterizer produced invalid PNG signature")));
            }
        }
    }

    if let Some(port) = cfg.control_port {
        let rt = runtime_guard.get_mut()?;
        let focused_id = rt.focused_window_id().ok_or_else(|| String::from("no open window available for --control server"))?;
        let win = rt.window_mut(focused_id)?;
        run_authenticated_control_server(win, port, cfg, &app_paths, no_prefs)?;
    }

    {
        let rt = runtime_guard.get_mut()?;
        let focused_id = rt.focused_window_id();
        for win_id in rt.window_ids() {
            if Some(win_id) != focused_id
                && let Ok(win) = rt.window(win_id)
            {
                persist_window_preferences_best_effort(win.app(), &app_paths, no_prefs);
            }
        }
        if let Some(focused_id) = focused_id
            && let Ok(win) = rt.window(focused_id)
        {
            persist_window_preferences_best_effort(win.app(), &app_paths, no_prefs);
        }
    }

    runtime_guard.close_cleanly()?;
    Ok(())
}

struct ControlTokenFileGuard {
    path: PathBuf,
}

impl Drop for ControlTokenFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn control_token_file_path(config_dir: &Path, port: u16) -> PathBuf {
    config_dir.join(format!("control-{port}.token"))
}

fn resolve_control_auth(cfg: &LaunchConfig) -> Result<ControlAuth, String> {
    match cfg.control_token.as_deref() {
        Some(token) => ControlAuth::from_token(token).map_err(|err| format!("invalid control token: {err}")),
        None => ControlAuth::generate().map_err(|err| format!("failed to generate control authentication token: {err}")),
    }
}

#[cfg(unix)]
fn create_private_control_token_dir(parent: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    let uid = current_unix_uid()?;
    let mut missing_dirs: Vec<PathBuf> = Vec::new();
    let mut cur = parent;
    loop {
        match std::fs::symlink_metadata(cur) {
            Ok(_) => break,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                missing_dirs.push(cur.to_path_buf());
                match cur.parent() {
                    Some(p) if !p.as_os_str().is_empty() => cur = p,
                    _ => break,
                }
            }
            Err(err) => return Err(format!("failed to inspect control token directory `{}`: {err}", cur.display())),
        }
    }
    for dir in missing_dirs.into_iter().rev() {
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        match builder.create(&dir) {
            Ok(()) => {
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
                    .map_err(|err| format!("failed to set private permissions on control token directory `{}`: {err}", dir.display()))?;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(format!("failed to create control token directory `{}`: {err}", dir.display())),
        }
    }

    let meta = std::fs::symlink_metadata(parent).map_err(|err| format!("failed to inspect control token directory `{}`: {err}", parent.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!("refusing unsafe non-directory or symlink control token directory `{}`", parent.display()));
    }
    if meta.uid() != uid {
        return Err(format!("refusing control token directory `{}` owned by uid {} (expected uid {uid})", parent.display(), meta.uid()));
    }
    if (meta.mode() & 0o022) != 0 {
        return Err(format!("refusing group/world-writable control token directory `{}` with mode {:04o}", parent.display(), meta.mode() & 0o777));
    }
    Ok(())
}

struct TempTokenCleanupGuard {
    path: PathBuf,
    armed: bool,
}

impl Drop for TempTokenCleanupGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn write_control_token_file(path: &Path, auth: &ControlAuth) -> Result<(), String> {
    static NEXT_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    #[cfg(unix)]
    create_private_control_token_dir(parent)?;
    #[cfg(not(unix))]
    std::fs::create_dir_all(parent).map_err(|err| format!("failed to create control token directory `{}`: {err}", parent.display()))?;

    // Never follow a pre-existing symlink or overwrite a non-regular file at the target token path (`AUD-06-02`).
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
            return Err(format!("refusing to overwrite symlink or non-regular control token path `{}`", path.display()));
        }
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("failed to inspect control token file `{}`: {err}", path.display())),
    }

    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("control.token");
    let pid = std::process::id();
    let (mut file, tmp_path) = {
        let mut created = None;
        for _ in 0..64 {
            let seq = NEXT_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let candidate = parent.join(format!(".{file_name}.{pid}.{seq}.tmp"));
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                // Create the temp file with `0600` atomically BEFORE writing a single token byte (`AUD-06-02`).
                opts.mode(0o600);
            }
            match opts.open(&candidate) {
                Ok(f) => {
                    created = Some((f, candidate));
                    break;
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(format!("failed to create staging control token file `{}`: {err}", candidate.display())),
            }
        }
        created.ok_or_else(|| format!("failed to allocate unique staging control token file beside `{}`", path.display()))?
    };

    let mut cleanup = TempTokenCleanupGuard { path: tmp_path.clone(), armed: true };
    file.write_all(auth.as_str().as_bytes()).map_err(|err| format!("failed to write control token file `{}`: {err}", path.display()))?;
    file.sync_all().map_err(|err| format!("failed to sync control token file `{}`: {err}", path.display()))?;
    drop(file);

    // Re-check destination before atomic rename so a symlink raced in cannot be followed.
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
            return Err(format!("refusing to overwrite symlink or non-regular control token path `{}`", path.display()));
        }
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("failed to re-inspect control token file `{}`: {err}", path.display())),
    }

    std::fs::rename(&tmp_path, path).map_err(|err| format!("failed to atomically install control token file `{}`: {err}", path.display()))?;
    cleanup.armed = false;
    if let Ok(dir_handle) = std::fs::File::open(parent) {
        let _ = dir_handle.sync_all();
    }
    Ok(())
}

use curvebook::desktop_host::{DesktopPrefFingerprint, capture_desktop_pref_fingerprint};

fn theme_mode_pref_str(mode: UiThemeMode) -> &'static str {
    match mode {
        UiThemeMode::Light => "light",
        UiThemeMode::Dark => "dark",
        UiThemeMode::HighContrast => "high-contrast",
    }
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
fn serve_control_with_pref_persistence<F>(win: &mut DesktopWindowSession, app_paths: &AppPaths, no_prefs: bool, mut runner: F) -> Result<(), String>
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

fn run_authenticated_control_server(
    win: &mut DesktopWindowSession,
    port: u16,
    cfg: &LaunchConfig,
    app_paths: &AppPaths,
    no_prefs: bool,
) -> Result<(), String> {
    let auth = resolve_control_auth(cfg)?;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let checked = validate_loopback_addr(addr)?;
    let listener = bind_control_tcp_listener(checked).map_err(|err| format!("failed to bind control socket {checked}: {err}"))?;
    let token_path = control_token_file_path(&app_paths.config_dir, port);
    write_control_token_file(&token_path, &auth)?;
    let token_guard = ControlTokenFileGuard { path: token_path };
    let (mut guards, mut channel) = start_live_window_control_on_listener(listener, auth, app_paths, no_prefs, token_guard)?;
    let mut post_hook = channel.post_hook.take();
    while let Ok(req) = channel.request_rx.recv() {
        let res: Result<LiveControlFrameOutput, String> =
            win.dispatch_live_control_frame_with_hook(&req.raw_bytes, &req.auth, req.conn_authenticated, |app, hook_ctx| {
                if let Some(ref mut hook) = post_hook {
                    hook(app, hook_ctx)?;
                }
                Ok(())
            });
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

struct LiveControlServerGuards {
    _server_guard: LiveControlServerGuard,
    _token_guard: ControlTokenFileGuard,
}

fn start_live_window_control_server(
    port: u16,
    cfg: &LaunchConfig,
    app_paths: &AppPaths,
    no_prefs: bool,
) -> Result<(LiveControlServerGuards, LiveControlChannel), String> {
    let auth = resolve_control_auth(cfg)?;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let checked = validate_loopback_addr(addr)?;
    let listener = bind_control_tcp_listener(checked).map_err(|err| format!("failed to bind control socket {checked}: {err}"))?;
    let token_path = control_token_file_path(&app_paths.config_dir, port);
    write_control_token_file(&token_path, &auth)?;
    let token_guard = ControlTokenFileGuard { path: token_path };
    start_live_window_control_on_listener(listener, auth, app_paths, no_prefs, token_guard)
}

fn start_live_window_control_on_listener(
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

fn should_persist_preferences(app: &UiApp, paths: &AppPaths) -> Result<bool, String> {
    if paths.preferences_file.is_file() {
        return Ok(true);
    }
    if normalize_locale(&app.locale) != "en"
        || app.theme.mode != UiThemeMode::default()
        || (app.ui_scale() - DEFAULT_UI_SCALE).abs() > 0.001
        || app.saved_descriptive_default().is_some()
        || app.saved_export_figure_default().is_some()
        || app.workspace_layout_preferences() != WorkspaceLayoutPreferences::default()
        || !app.recent_items().is_empty()
        || app.compact_toolbar
    {
        return Ok(true);
    }
    let raw = app.shortcuts.export_overrides_json()?;
    let map: BTreeMap<String, String> = serde_json::from_str(&raw).map_err(|err| err.to_string())?;
    Ok(!map.is_empty())
}

struct StartupRecoveryState {
    session: Session,
    journal: Option<CrashRecoveryJournal<DirectoryJournalBackend>>,
    report: Option<RecoveryReport>,
    recovery_dir: Option<PathBuf>,
    startup_warnings: Option<StartupImportWarnings>,
}

fn now_epoch_ms() -> u64 {
    u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())).unwrap_or(u64::MAX)
}

fn recovery_owner_id() -> String {
    format!("curvebook-pid-{}", std::process::id())
}

fn ensure_primary_recovery_dir(app_paths: &AppPaths) -> Result<bool, String> {
    if app_paths.portable || app_paths.recovery_dir.exists() {
        return Ok(true);
    }
    match std::fs::create_dir_all(&app_paths.recovery_dir) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Ok(false),
        Err(err) => Err(format!("failed to create recovery directory `{}`: {err}", app_paths.recovery_dir.display())),
    }
}

fn open_startup_session_with_recovery(
    files: &[PathBuf],
    app_paths: &AppPaths,
    enable_recovery: bool,
    now_ms: u64,
) -> Result<StartupRecoveryState, String> {
    if !enable_recovery {
        let (session, startup_warnings) = open_document_from_files_with_warnings(files)?;
        return Ok(StartupRecoveryState { session, journal: None, report: None, recovery_dir: None, startup_warnings });
    }

    let (session, startup_warnings) = open_document_from_files_with_warnings(files)?;
    if !ensure_primary_recovery_dir(app_paths)? {
        return Ok(StartupRecoveryState { session, journal: None, report: None, recovery_dir: None, startup_warnings });
    }

    if files.is_empty() {
        let primary_dir = app_paths.recovery_dir.clone();
        let (target_dir, recovered_session, journal, report, recovery_warning) = if dir_has_active_lease(&primary_dir, now_ms) {
            let isolated_dir = allocate_fresh_isolated_journal_dir(&primary_dir, DesktopWindowId(1), now_ms)?;
            let (fresh_session, fresh_journal, fresh_report) =
                open_dir_with_policy_safe_recovery(&isolated_dir, recovery_owner_id(), RECOVERY_LOCK_TTL_MS, now_ms, &ExternalPathPolicy::default())?;
            (isolated_dir, fresh_session, fresh_journal, fresh_report, None)
        } else {
            match open_dir_with_policy_safe_recovery(&primary_dir, recovery_owner_id(), RECOVERY_LOCK_TTL_MS, now_ms, &ExternalPathPolicy::default())
            {
                Ok((recovered_session, journal, report)) => (primary_dir, recovered_session, journal, report, None),
                Err(err)
                    if err.contains("is actively held by")
                        || err.contains("claimed concurrently by another writer")
                        || err.contains("concurrent journal lock contention") =>
                {
                    let isolated_dir = allocate_fresh_isolated_journal_dir(&primary_dir, DesktopWindowId(1), now_ms)?;
                    let (fresh_session, fresh_journal, fresh_report) = open_dir_with_policy_safe_recovery(
                        &isolated_dir,
                        recovery_owner_id(),
                        RECOVERY_LOCK_TTL_MS,
                        now_ms,
                        &ExternalPathPolicy::default(),
                    )?;
                    (isolated_dir, fresh_session, fresh_journal, fresh_report, None)
                }
                Err(err) => {
                    // Preserve an unreadable or newer-schema primary recovery directory untouched
                    // and isolate this launch into a fresh journal so CurveBook still opens.
                    eprintln!("curvebook recovery warning: {err}");
                    let isolated_dir = allocate_fresh_isolated_journal_dir(&primary_dir, DesktopWindowId(1), now_ms)?;
                    let (fresh_session, fresh_journal, fresh_report) = open_dir_with_policy_safe_recovery(
                        &isolated_dir,
                        recovery_owner_id(),
                        RECOVERY_LOCK_TTL_MS,
                        now_ms,
                        &ExternalPathPolicy::default(),
                    )?;
                    let warning = StartupImportWarnings {
                        path: primary_dir,
                        command_id: Some("recovery.scan"),
                        warnings: vec![curvebook_format::ImportWarning::new(
                            curvebook_format::ImportWarningKind::MissingMetadata,
                            "recovery",
                            format_recovery_failure_warning(&err),
                        )],
                    };
                    (isolated_dir, fresh_session, fresh_journal, fresh_report, Some(warning))
                }
            }
        };
        log_recovery_warnings(&target_dir, &report);
        return Ok(StartupRecoveryState {
            session: recovered_session,
            journal: Some(journal),
            report: Some(report),
            recovery_dir: Some(target_dir),
            startup_warnings: recovery_warning,
        });
    }

    // When the primary lease is actively held by another running instance or holds an unrecovered
    // crash journal, isolate this launch into a fresh per-instance directory without touching or
    // replaying the primary WAL (`R30.7`, `AUD-06-12`, `AUD-13-01`).
    let candidate_dir = if dir_has_active_lease(&app_paths.recovery_dir, now_ms) || dir_has_unrecovered_crash(&app_paths.recovery_dir, now_ms) {
        allocate_fresh_isolated_journal_dir(&app_paths.recovery_dir, DesktopWindowId(1), now_ms)?
    } else {
        app_paths.recovery_dir.clone()
    };

    let (target_dir, journal) = open_fresh_journal_for_seeded_session(
        &app_paths.recovery_dir,
        &candidate_dir,
        DesktopWindowId(1),
        &recovery_owner_id(),
        RECOVERY_LOCK_TTL_MS,
        now_ms,
        &session,
    )?;
    Ok(StartupRecoveryState { session, journal: Some(journal), report: None, recovery_dir: Some(target_dir), startup_warnings })
}

fn log_recovery_warnings(dir: &Path, report: &RecoveryReport) {
    for warning in &report.warnings {
        eprintln!("curvebook recovery warning in `{}` (line {}): {}", dir.display(), warning.line, warning.message);
    }
}

#[cfg(test)]
fn close_startup_recovery_cleanly(app: &mut UiApp, recovery_journal: Option<CrashRecoveryJournal<DirectoryJournalBackend>>) -> Result<(), String> {
    if let Some(journal) = recovery_journal {
        let _backend =
            app.session_mut().close_journal_cleanly(journal).map_err(|err| format!("failed to close crash-recovery journal cleanly: {err}"))?;
    }
    Ok(())
}

fn parse_env_truthy(val: Option<&OsStr>) -> bool {
    val.and_then(|s| s.to_str()).map(str::trim).is_some_and(|s| {
        s.eq_ignore_ascii_case("1") || s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("yes") || s.eq_ignore_ascii_case("on")
    })
}

fn is_no_prefs_enabled(env_get: &impl Fn(&str) -> Option<OsString>) -> bool {
    parse_env_truthy(env_get("CURVEBOOK_NO_PREFS").as_deref())
}

#[cfg(test)]
fn resolve_app_paths(exe_dir: Option<&Path>, explicit_portable: Option<&Path>) -> Result<AppPaths, String> {
    resolve_app_paths_with_env(exe_dir, explicit_portable, |_| None)
}

fn resolve_app_paths_with_env(
    exe_dir: Option<&Path>,
    explicit_portable: Option<&Path>,
    env_get: impl Fn(&str) -> Option<OsString>,
) -> Result<AppPaths, String> {
    if let Some(dir) = explicit_portable {
        return Ok(portable_app_paths(dir));
    }
    if let Some(raw_cfg) = env_get("CURVEBOOK_CONFIG_DIR").filter(|v| !v.to_string_lossy().trim().is_empty()) {
        let base = PathBuf::from(raw_cfg);
        return Ok(AppPaths {
            portable: false,
            preferences_file: base.join("preferences.json"),
            shortcuts_file: base.join("shortcuts.json"),
            recovery_dir: base.join("recovery"),
            config_dir: base.clone(),
            data_dir: base,
        });
    }
    if let Some(dir) = exe_dir
        && dir.join("portable.txt").is_file()
    {
        return Ok(portable_app_paths(dir));
    }

    let (config_dir, data_dir) = resolve_platform_standard_dirs(&env_get)?;
    Ok(AppPaths {
        portable: false,
        preferences_file: config_dir.join("preferences.json"),
        shortcuts_file: config_dir.join("shortcuts.json"),
        recovery_dir: data_dir.join("recovery"),
        config_dir,
        data_dir,
    })
}

fn portable_app_paths(base_dir: &Path) -> AppPaths {
    let root =
        if base_dir.file_name().is_some_and(|name| name == "curvebook-data") { base_dir.to_path_buf() } else { base_dir.join("curvebook-data") };
    AppPaths {
        portable: true,
        preferences_file: root.join("preferences.json"),
        shortcuts_file: root.join("shortcuts.json"),
        recovery_dir: root.join("recovery"),
        config_dir: root.clone(),
        data_dir: root,
    }
}

#[cfg(unix)]
fn current_unix_uid() -> Result<u32, String> {
    use std::os::unix::fs::MetadataExt;
    static CACHED_UID: std::sync::OnceLock<Result<u32, String>> = std::sync::OnceLock::new();
    CACHED_UID
        .get_or_init(|| {
            if let Ok(meta) = std::fs::metadata("/proc/self") {
                return Ok(meta.uid());
            }
            for bin in ["/usr/bin/id", "/bin/id", "id"] {
                if let Ok(output) = curvebook_platform::ProcessCommand::new(bin).arg("-u").run()
                    && output.success
                {
                    let text = String::from_utf8_lossy(&output.stdout);
                    if let Ok(uid) = text.trim().parse::<u32>() {
                        return Ok(uid);
                    }
                }
            }
            Err(String::from("unable to resolve current OS UID for private user directory fallback"))
        })
        .clone()
}

#[cfg(unix)]
fn verify_private_existing_dir(path: &Path, expected_uid: u32, label: &str) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).map_err(|err| format!("failed to inspect {label} `{}`: {err}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!("refusing unsafe non-directory or symlink {label} `{}`", path.display()));
    }
    if meta.uid() != expected_uid {
        return Err(format!("refusing {label} `{}` owned by uid {} (expected uid {expected_uid})", path.display(), meta.uid()));
    }
    if (meta.mode() & 0o077) != 0 {
        return Err(format!("refusing {label} `{}` with group/world permissions {:04o} (must be private 0700)", path.display(), meta.mode() & 0o777));
    }
    Ok(())
}

#[cfg(unix)]
fn ensure_private_uid_dir(path: &Path, expected_uid: u32, label: &str) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let mut builder = std::fs::DirBuilder::new();
            builder.mode(0o700);
            match builder.create(path) {
                Ok(()) => {}
                Err(create_err) if create_err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(create_err) => {
                    return Err(format!("failed to create private {label} `{}`: {create_err}", path.display()));
                }
            }
        }
        Err(err) => return Err(format!("failed to inspect {label} `{}`: {err}", path.display())),
        Ok(_) => {}
    }
    verify_private_existing_dir(path, expected_uid, label)
}

#[cfg(unix)]
fn resolve_unix_private_fallback_root(env_get: &impl Fn(&str) -> Option<OsString>) -> Result<(u32, PathBuf), String> {
    let uid = current_unix_uid()?;
    if let Some(raw_xdg_rt) = env_get("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        let rt_dir = PathBuf::from(raw_xdg_rt);
        verify_private_existing_dir(&rt_dir, uid, "XDG_RUNTIME_DIR")?;
        let app_root = rt_dir.join("curvebook");
        ensure_private_uid_dir(&app_root, uid, "runtime directory")?;
        return Ok((uid, app_root));
    }
    let tmp_base = env_get("TMPDIR").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let uid_root = tmp_base.join(format!("curvebook-uid-{uid}"));
    ensure_private_uid_dir(&uid_root, uid, "per-user fallback directory")?;
    Ok((uid, uid_root))
}

fn resolve_platform_standard_dirs(env_get: &impl Fn(&str) -> Option<OsString>) -> Result<(PathBuf, PathBuf), String> {
    let nonempty_path = |key: &str| env_get(key).filter(|v| !v.is_empty()).map(PathBuf::from);

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = nonempty_path("HOME") {
            let base = home.join("Library").join("Application Support").join("CurveBook");
            return Ok((base.clone(), base));
        }
        let (_uid, fallback_base) = resolve_unix_private_fallback_root(env_get)?;
        Ok((fallback_base.clone(), fallback_base))
    }
    #[cfg(target_os = "windows")]
    {
        let fallback_base = nonempty_path("USERPROFILE").map(|h| h.join("AppData").join("Roaming").join("CurveBook"));
        let config_dir = nonempty_path("APPDATA").map(|p| p.join("CurveBook")).or(fallback_base).ok_or_else(|| {
            String::from("cannot determine CurveBook config directory: APPDATA and USERPROFILE are unset (set CURVEBOOK_CONFIG_DIR or --portable)")
        })?;
        let data_dir = nonempty_path("LOCALAPPDATA").map(|p| p.join("CurveBook")).unwrap_or_else(|| config_dir.clone());
        Ok((config_dir, data_dir))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let home = nonempty_path("HOME");
        let mut fallback: Option<(u32, PathBuf)> = None;
        let mut get_fallback = || -> Result<(u32, PathBuf), String> {
            if let Some(ref existing) = fallback {
                return Ok(existing.clone());
            }
            let resolved = resolve_unix_private_fallback_root(env_get)?;
            fallback = Some(resolved.clone());
            Ok(resolved)
        };
        let config_dir = match nonempty_path("XDG_CONFIG_HOME")
            .map(|p| p.join("curvebook"))
            .or_else(|| home.as_ref().map(|h| h.join(".config").join("curvebook")))
        {
            Some(dir) => dir,
            None => {
                let (uid, root) = get_fallback()?;
                let dir = root.join("config");
                ensure_private_uid_dir(&dir, uid, "per-user config fallback directory")?;
                dir
            }
        };
        let data_dir = match nonempty_path("XDG_DATA_HOME")
            .map(|p| p.join("curvebook"))
            .or_else(|| home.as_ref().map(|h| h.join(".local").join("share").join("curvebook")))
        {
            Some(dir) => dir,
            None => {
                let (uid, root) = get_fallback()?;
                let dir = root.join("data");
                ensure_private_uid_dir(&dir, uid, "per-user data fallback directory")?;
                dir
            }
        };
        Ok((config_dir, data_dir))
    }
}

fn load_validated_ttf_font(path: &Path) -> Result<(Vec<u8>, TrueTypeFontInfo), String> {
    let bytes = curvebook_platform::fs::read_regular_file_bytes(path, MAX_FONT_FILE_BYTES)
        .map_err(|err| format!("failed to read --ttf-font `{}`: {err}", path.display()))?;
    let info = parse_truetype_font_info(&bytes).map_err(|err| format!("invalid --ttf-font `{}`: {err}", path.display()))?;
    Ok((bytes, info))
}

#[derive(Debug, Clone, PartialEq)]
struct PreferenceBaseline {
    locale: String,
    theme: UiThemeMode,
    ui_scale: f32,
    shortcuts: BTreeMap<String, String>,
    descriptive_default_json: Option<serde_json::Value>,
    export_figure_default_json: Option<serde_json::Value>,
    workspace_layout: WorkspaceLayoutPreferences,
    recent_items: curvebook_ui_egui::RecentItemsPreferences,
    compact_toolbar: bool,
}

impl PreferenceBaseline {
    fn from_app(app: &UiApp) -> Self {
        let shortcuts = app
            .shortcuts
            .export_overrides_json()
            .ok()
            .and_then(|raw| serde_json::from_str::<BTreeMap<String, String>>(&raw).ok())
            .unwrap_or_default();
        Self {
            locale: normalize_locale(&app.locale).to_owned(),
            theme: app.theme.mode,
            ui_scale: app.ui_scale(),
            shortcuts,
            descriptive_default_json: app.saved_descriptive_default().and_then(|v| serde_json::to_value(v).ok()),
            export_figure_default_json: app.saved_export_figure_default().and_then(|v| serde_json::to_value(v).ok()),
            workspace_layout: app.workspace_layout_preferences(),
            recent_items: app.recent_items().clone(),
            compact_toolbar: app.compact_toolbar,
        }
    }

    fn default_app() -> Self {
        Self {
            locale: String::from("en"),
            theme: UiThemeMode::default(),
            ui_scale: DEFAULT_UI_SCALE,
            shortcuts: BTreeMap::new(),
            descriptive_default_json: None,
            export_figure_default_json: None,
            workspace_layout: WorkspaceLayoutPreferences::default(),
            recent_items: curvebook_ui_egui::RecentItemsPreferences::default(),
            compact_toolbar: false,
        }
    }
}

fn preference_baselines() -> &'static curvebook_platform::sync::Mutex<std::collections::HashMap<(usize, PathBuf), PreferenceBaseline>> {
    static BASELINES: std::sync::OnceLock<curvebook_platform::sync::Mutex<std::collections::HashMap<(usize, PathBuf), PreferenceBaseline>>> =
        std::sync::OnceLock::new();
    BASELINES.get_or_init(|| curvebook_platform::sync::Mutex::new(std::collections::HashMap::new()))
}

fn record_preference_baseline(app: &UiApp, paths: &AppPaths) {
    let key = (std::ptr::from_ref(app) as usize, paths.preferences_file.clone());
    if let Ok(mut map) = preference_baselines().lock() {
        map.insert(key, PreferenceBaseline::from_app(app));
    }
}

fn get_preference_baseline(app: &UiApp, paths: &AppPaths) -> PreferenceBaseline {
    let key = (std::ptr::from_ref(app) as usize, paths.preferences_file.clone());
    preference_baselines().lock().ok().and_then(|map| map.get(&key).cloned()).unwrap_or_else(PreferenceBaseline::default_app)
}

fn merge_recent_list(disk: &[String], baseline: &[String], current: &[String]) -> Vec<String> {
    let mut merged: Vec<String> = Vec::new();
    // 1. Items newly added or promoted by this instance come first (most recently used).
    for (cur_idx, item) in current.iter().enumerate() {
        let base_idx = baseline.iter().position(|b| b == item);
        let promoted = match base_idx {
            None => true,
            Some(bi) => cur_idx < bi,
        };
        if promoted && !merged.iter().any(|m| m == item) {
            merged.push(item.clone());
        }
    }
    // 2. Preserve items written by other instances on disk (skipping any explicitly removed here).
    for item in disk {
        let explicitly_removed = baseline.iter().any(|b| b == item) && !current.iter().any(|c| c == item);
        if !explicitly_removed && !merged.iter().any(|m| m == item) {
            merged.push(item.clone());
        }
    }
    // 3. Append any remaining items from `current` not yet included.
    for item in current {
        if !merged.iter().any(|m| m == item) {
            merged.push(item.clone());
        }
    }
    merged
}

fn load_shortcut_preferences(app: &mut UiApp, paths: &AppPaths) -> Result<usize, String> {
    let loaded = load_shortcut_preferences_inner(app, paths)?;
    record_preference_baseline(app, paths);
    Ok(loaded)
}

fn load_shortcut_preferences_inner(app: &mut UiApp, paths: &AppPaths) -> Result<usize, String> {
    if paths.preferences_file.is_file() {
        let prefs = load_preferences_file(&paths.preferences_file)
            .map_err(|err| format!("failed to load preferences `{}`: {err}", paths.preferences_file.display()))?;
        if let Some(ref raw_locale) = prefs.locale {
            let trimmed = raw_locale.trim();
            if !trimmed.is_empty() {
                app.set_locale(normalize_beta_gui_locale(trimmed));
            }
        }
        if let Some(ref raw_theme) = prefs.theme {
            match curvebook::desktop_host::parse_theme_mode(raw_theme) {
                Ok(mode) => app.set_theme_mode(mode),
                Err(err) => {
                    eprintln!("curvebook preferences warning: ignoring invalid theme in `{}`: {err}", paths.preferences_file.display());
                }
            }
        }
        match extract_ui_scale_from_preferences_extra(&prefs.extra) {
            Ok(Some(scale)) => {
                let _ = app.set_ui_scale(scale);
            }
            Ok(None) => {}
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid ui_scale in `{}`: {err}", paths.preferences_file.display());
            }
        }
        match extract_descriptive_default_from_preferences_extra(&prefs.extra) {
            Ok(spec) => app.set_saved_descriptive_default(spec),
            Err(err) => {
                eprintln!(
                    "curvebook preferences warning: ignoring invalid descriptive_stats_default in `{}`: {err}",
                    paths.preferences_file.display()
                );
            }
        }
        match extract_export_figure_default_from_preferences_extra(&prefs.extra) {
            Ok(state) => app.set_saved_export_figure_default(state),
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid export_figure_default in `{}`: {err}", paths.preferences_file.display());
            }
        }
        match extract_workspace_layout_from_preferences_extra(&prefs.extra) {
            Ok(Some(layout_prefs)) => app.apply_workspace_layout_preferences(layout_prefs),
            Ok(None) => {}
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid workspace_layout in `{}`: {err}", paths.preferences_file.display());
            }
        }
        match extract_recent_items_from_preferences_extra(&prefs.extra) {
            Ok(Some(recent_items)) => app.set_recent_items(recent_items),
            Ok(None) => {}
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid recent_items in `{}`: {err}", paths.preferences_file.display());
            }
        }
        match extract_compact_toolbar_from_preferences_extra(&prefs.extra) {
            Ok(compact) => app.compact_toolbar = compact,
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid compact_toolbar in `{}`: {err}", paths.preferences_file.display());
            }
        }
        if prefs.shortcuts.is_empty() {
            return Ok(0);
        }
        let text = serde_json::to_string(&prefs.shortcuts).map_err(|err| err.to_string())?;
        return app.shortcuts.import_overrides_json(&text);
    }
    if paths.shortcuts_file.is_file() {
        let raw = curvebook_platform::fs::read_regular_file_utf8(&paths.shortcuts_file, MAX_PREFERENCES_FILE_BYTES)
            .map_err(|err| format!("failed to read shortcuts file `{}`: {err}", paths.shortcuts_file.display()))?;
        return app.shortcuts.import_overrides_json(&raw);
    }
    Ok(0)
}

fn save_shortcut_preferences(app: &UiApp, paths: &AppPaths) -> Result<(), String> {
    let mut prefs = if paths.preferences_file.is_file() {
        load_preferences_file(&paths.preferences_file)
            .map_err(|err| format!("failed to read existing preferences `{}`: {err}", paths.preferences_file.display()))?
    } else {
        PreferencesFile::default()
    };
    let baseline = get_preference_baseline(app, paths);

    let current_locale = normalize_locale(&app.locale);
    if current_locale != baseline.locale || (prefs.locale.is_none() && current_locale != "en") {
        prefs.locale = Some(current_locale.to_owned());
    }

    let current_theme = app.theme.mode;
    if current_theme != baseline.theme || (prefs.theme.is_none() && current_theme != UiThemeMode::default()) {
        prefs.theme = Some(theme_mode_pref_str(current_theme).to_owned());
    }

    let raw_shortcuts = app.shortcuts.export_overrides_json()?;
    let shortcuts: BTreeMap<String, String> = serde_json::from_str(&raw_shortcuts).map_err(|err| err.to_string())?;
    prefs.version = CURRENT_PREFERENCES_VERSION;
    if shortcuts != baseline.shortcuts {
        prefs.shortcuts = shortcuts;
    }
    if (app.ui_scale() - baseline.ui_scale).abs() > 0.001 || !prefs.extra.contains_key("ui_scale") {
        write_ui_scale_to_preferences_extra(&mut prefs.extra, app.ui_scale());
    }
    let cur_desc = app.saved_descriptive_default().and_then(|v| serde_json::to_value(v).ok());
    if cur_desc != baseline.descriptive_default_json {
        write_descriptive_default_to_preferences_extra(&mut prefs.extra, app.saved_descriptive_default());
    }
    let cur_export = app.saved_export_figure_default().and_then(|v| serde_json::to_value(v).ok());
    if cur_export != baseline.export_figure_default_json {
        write_export_figure_default_to_preferences_extra(&mut prefs.extra, app.saved_export_figure_default());
    }
    if app.workspace_layout_preferences() != baseline.workspace_layout {
        write_workspace_layout_to_preferences_extra(&mut prefs.extra, app.workspace_layout_preferences());
    }
    let disk_recent = extract_recent_items_from_preferences_extra(&prefs.extra).ok().flatten().unwrap_or_default();
    let merged_recent = curvebook_ui_egui::RecentItemsPreferences {
        files: merge_recent_list(&disk_recent.files, &baseline.recent_items.files, &app.recent_items().files),
        folders: merge_recent_list(&disk_recent.folders, &baseline.recent_items.folders, &app.recent_items().folders),
    };
    write_recent_items_to_preferences_extra(&mut prefs.extra, &merged_recent);
    if app.compact_toolbar != baseline.compact_toolbar {
        write_compact_toolbar_to_preferences_extra(&mut prefs.extra, app.compact_toolbar);
    }
    save_preferences_file(&paths.preferences_file, &prefs)
        .map_err(|err| format!("failed to write preferences `{}`: {err}", paths.preferences_file.display()))?;
    record_preference_baseline(app, paths);
    Ok(())
}

#[cfg(test)]
fn load_startup_session(files: &[PathBuf]) -> Result<Session, String> {
    curvebook::desktop_host::open_document_from_files(files)
}

fn parse_port(raw: &str) -> Result<u16, String> {
    parse_control_port(raw)
}

#[cfg(test)]
mod tests;

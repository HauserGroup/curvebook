//! Native desktop entry point for CurveBook.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
mod control_server;
mod paths_and_prefs;

#[cfg(test)]
mod tests;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use curvebook::desktop_host::{
    DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime, DesktopWindowId, StartupImportWarnings, allocate_fresh_isolated_journal_dir,
    current_epoch_ms, dir_has_active_lease, dir_has_unrecovered_crash, ensure_private_recovery_root, format_recovery_failure_warning,
    open_document_from_files_with_warnings, open_fresh_journal_for_seeded_session, open_or_isolate_recovery_dir,
};
use curvebook::gui_window::{
    NativeDesktopGuards, NativeDesktopLaunchError, WindowGeometryPreferences, WindowGeometryTracker, run_native_desktop_with_guards_and_geometry,
};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::recovery::{CrashRecoveryJournal, DirectoryJournalBackend, RecoveryReport};
#[cfg(test)]
use curvebook_format::versioned::CURRENT_PREFERENCES_VERSION;
use curvebook_render::RenderTargetSpec;
use curvebook_ui_egui::ScreenshotRegionTarget;
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::theme::install_fonts;
#[cfg(test)]
use curvebook_ui_egui::{UiApp, UiThemeMode};

use cli::{
    CliAction, LaunchConfig, USAGE, is_no_prefs_enabled, parse_args_with_all_env, parse_args_with_env_and_backend, should_launch_window,
    validate_launch_config, warn_or_reject_non_utf8_control_env,
};
#[cfg(test)]
use cli::{parse_args, parse_args_with_env, parse_port};
#[cfg(test)]
use control_server::{
    ControlTokenFileGuard, MAX_CONTROL_TOKEN_FILE_BYTES, control_token_file_path, resolve_control_auth, serve_control_with_pref_persistence,
    start_live_window_control_on_listener, write_control_token_file,
};
use control_server::{
    resolve_control_token_dir_with_env, run_authenticated_control_server, start_live_window_control_server, sweep_stale_control_token_files,
};
#[cfg(all(test, unix))]
use paths_and_prefs::current_unix_uid;
use paths_and_prefs::{
    AppPaths, configure_window_preferences_for_window, load_validated_ttf_font, persist_all_window_preferences,
    persist_window_preferences_best_effort_for_window, remove_preference_baselines_for_window, resolve_app_paths_with_env,
};
#[cfg(test)]
use paths_and_prefs::{
    configure_window_preferences, load_shortcut_preferences, persist_window_preferences_best_effort, portable_app_paths, resolve_app_paths,
    save_shortcut_preferences, should_persist_preferences,
};

const RECOVERY_LOCK_TTL_MS: u64 = 300_000;
const MAX_EVENT_SCRIPT_BYTES: usize = 64 * 1024 * 1024;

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

impl From<curvebook::desktop_host::DesktopHostError> for StartupError {
    fn from(err: curvebook::desktop_host::DesktopHostError) -> Self {
        Self { message: err.to_string(), dialog_already_shown: false }
    }
}

impl From<NativeDesktopLaunchError> for StartupError {
    fn from(err: NativeDesktopLaunchError) -> Self {
        Self { message: err.message, dialog_already_shown: err.dialog_shown }
    }
}

fn collect_utf8_cli_args(args_os: impl IntoIterator<Item = std::ffi::OsString>) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    for (idx, raw) in args_os.into_iter().enumerate() {
        match raw.into_string() {
            Ok(s) => args.push(s),
            Err(bad) => {
                return Err(format!(
                    "command-line argument {} contains invalid UTF-8 (`{}`); CurveBook requires valid UTF-8 arguments",
                    idx + 1,
                    bad.to_string_lossy()
                ));
            }
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    curvebook::startup_log::install_panic_hook();
    curvebook::startup_log::install_log_bridge();
    let args = match collect_utf8_cli_args(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(msg) => {
            curvebook::startup_log::log_line("startup_error", &msg);
            eprintln!("error: {msg}");
            return ExitCode::from(1);
        }
    };
    let env_port = std::env::var("CURVEBOOK_CONTROL_PORT").ok();
    let env_token = std::env::var("CURVEBOOK_CONTROL_TOKEN").ok();
    let show_dialog = should_show_native_startup_error_dialog(&args, env_port.as_deref(), &|key| std::env::var_os(key));
    match curvebook::startup_log::run_main_guarded_with_dialog(
        show_dialog,
        || run_with_process_env(&args, env_port.as_deref(), env_token.as_deref(), |key| std::env::var_os(key)),
        curvebook::startup_log::show_native_panic_dialog,
    ) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(err)) => {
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
        Err(_) => ExitCode::FAILURE,
    }
}

fn should_show_native_startup_error_dialog(args: &[String], env_port: Option<&str>, env_get: &impl Fn(&str) -> Option<OsString>) -> bool {
    if !curvebook::should_show_native_dialog_for_env(env_get) {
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
    let env_backend_os = env_get("CURVEBOOK_UI_BACKEND");
    let env_backend = match env_backend_os {
        Some(raw) => Some(raw.into_string().map_err(|_| String::from("non-UTF-8 CURVEBOOK_UI_BACKEND environment variable"))?),
        None => None,
    };
    let env_present_mode = match env_get(curvebook::presentation::ENV_PRESENT_MODE) {
        Some(raw) => Some(raw.into_string().map_err(|_| String::from("non-UTF-8 CURVEBOOK_PRESENT_MODE environment variable"))?),
        None => None,
    };
    let env_frame_latency = match env_get(curvebook::presentation::ENV_FRAME_LATENCY) {
        Some(raw) => Some(raw.into_string().map_err(|_| String::from("non-UTF-8 CURVEBOOK_FRAME_LATENCY environment variable"))?),
        None => None,
    };
    let action =
        parse_args_with_all_env(args, env_port, env_token, env_backend.as_deref(), env_present_mode.as_deref(), env_frame_latency.as_deref())?;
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
            warn_or_reject_non_utf8_control_env(&cfg, env_port, env_token, &env_get)?;
            launch_application_with_env(&cfg, env_get)
        }
    }
}

fn can_create_recovery_root(path: &Path) -> Result<bool, String> {
    match ensure_private_recovery_root(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Ok(false),
        Err(err) => Err(format!("failed to create recovery directory `{}`: {err}", path.display())),
    }
}

#[cfg(test)]
fn launch_application(cfg: &LaunchConfig) -> Result<(), String> {
    launch_application_with_env(cfg, |_| None).map_err(|err| err.message)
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
    launch_application_with_env_and_reexec(cfg, &env_get, default_software_gl_reexec)
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn default_software_gl_reexec(data_dir: Option<&Path>, env_get: &dyn Fn(&str) -> Option<OsString>) -> Result<(), NativeDesktopLaunchError> {
    curvebook::gui_window::maybe_reexec_for_software_gl_before_guards(data_dir, &env_get)
}

#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
fn default_software_gl_reexec(_data_dir: Option<&Path>, _env_get: &dyn Fn(&str) -> Option<OsString>) -> Result<(), NativeDesktopLaunchError> {
    Ok(())
}

fn launch_application_with_env_and_reexec(
    cfg: &LaunchConfig,
    env_get: &impl Fn(&str) -> Option<OsString>,
    reexec_before_guards: impl FnOnce(Option<&Path>, &dyn Fn(&str) -> Option<OsString>) -> Result<(), NativeDesktopLaunchError>,
) -> Result<(), StartupError> {
    validate_launch_config(cfg)?;
    let _loaded_fonts = install_fonts();
    let _ = curvebook_ui_egui::bundled_fonts_enabled();
    let _ = curvebook_format::EXTENSION;

    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let no_prefs = is_no_prefs_enabled(env_get);
    let app_paths = resolve_app_paths_with_env(exe_dir.as_deref(), cfg.portable_dir.as_deref(), env_get)?;
    if !no_prefs && !cfg.headless_once {
        curvebook::startup_log::init_startup_log(app_paths.data_dir.join("startup.log"));
    } else {
        curvebook::startup_log::disable_early_buffering();
    }
    let control_token_dir = if cfg.control_port.is_some() { Some(resolve_control_token_dir_with_env(env_get)?) } else { None };
    if let Some(token_dir) = control_token_dir.as_deref() {
        let _ = sweep_stale_control_token_files(token_dir, cfg.control_port, cfg.control_token_file.as_deref());
    } else if !no_prefs
        && !cfg.headless_once
        && !cfg!(test)
        && let Ok(token_dir) = resolve_control_token_dir_with_env(env_get)
    {
        let _ = sweep_stale_control_token_files(&token_dir, None, cfg.control_token_file.as_deref());
    }
    let validated_font = cfg.ttf_font.as_deref().map(load_validated_ttf_font).transpose()?;

    let launch_window = should_launch_window(cfg);
    let single_instance_enabled = !cfg!(test)
        && curvebook::single_instance::should_enable_single_instance(
            cfg.new_instance,
            cfg.control_port.is_some(),
            no_prefs,
            launch_window,
            std::env::consts::OS,
        );
    if single_instance_enabled && !cfg.files.is_empty() && curvebook::single_instance::try_handoff_to_primary(&app_paths.data_dir, &cfg.files) {
        curvebook::startup_log::log_line("single_instance", "handed off startup files to existing primary instance");
        return Ok(());
    }
    if launch_window {
        let state_dir = (!no_prefs).then_some(app_paths.data_dir.as_path());
        reexec_before_guards(state_dir, env_get).map_err(StartupError::from)?;
        curvebook_ui_egui::egui_shell::fonts::start_host_font_warmup();
    }
    if !no_prefs && !cfg.headless_once && !cfg!(test) {
        // Run unbounded directory sweeps off the startup critical path so accumulated stale lock
        // or staging entries from prior sessions never delay window launch or `--control` startup.
        let _ = std::thread::Builder::new().name(String::from("cb-startup-sweep")).spawn(|| {
            let _ = curvebook_platform::fs::sweep_stale_write_locks(curvebook_platform::fs::DEFAULT_STALE_WRITE_LOCK_MAX_AGE);
            let _ = curvebook_ui_egui::os_integration::cleanup_all_stale_stage_dirs();
        });
    }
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
    let mut runtime_guard = std::mem::DropGuard::new(DesktopHostRuntime::new(host_cfg), |mut rt| {
        let _ = rt.close_all_force();
    });

    // Hydrate persisted preferences into EVERY newly opened window (initial, recovered, and
    // secondary `Cmd+N` windows) before explicit CLI/config overrides so closing a secondary
    // window can never overwrite `preferences.json` with factory defaults (`AUD-06-04`).
    {
        let init_paths = app_paths.clone();
        let init_cfg = cfg.clone();
        runtime_guard.set_window_preferences_init_hook(move |baseline_id, app| {
            configure_window_preferences_for_window(baseline_id, app, &init_paths, &init_cfg, no_prefs);
        });
        runtime_guard.set_window_preferences_drop_hook(remove_preference_baselines_for_window);
    }
    if !no_prefs {
        match paths_and_prefs::load_dialog_directories_preference(&app_paths) {
            Ok(dirs) => runtime_guard.set_dialog_directories(dirs),
            Err(err) => eprintln!("curvebook preferences warning: {err}; using default dialog directories"),
        }
        let persist_paths = app_paths.clone();
        runtime_guard.set_window_preferences_persist_hook(move |baseline_id, app| {
            persist_window_preferences_best_effort_for_window(baseline_id, app, &persist_paths, false);
        });
        let dialog_persist_paths = app_paths.clone();
        runtime_guard.set_dialog_directories_persist_hook(move |dirs| {
            paths_and_prefs::persist_dialog_directories_best_effort(dirs, &dialog_persist_paths, false);
        });
    }

    let (startup_files, deferred_os_files) = merge_startup_files(&cfg.files, curvebook::os_open_file::drain_pending_os_open_files());
    if !deferred_os_files.is_empty() {
        let _ = curvebook::os_open_file::enqueue_os_open_files(deferred_os_files);
    }

    let (initial_win_id, startup_warnings, failed_primary_dir) = if cfg.new_instance {
        let (session, warnings) = open_document_from_files_with_warnings(&startup_files)?;
        let attach_recovery = recovery_root.is_some();
        let win_id = runtime_guard.open_window_with_session(session, initial_viewport, attach_recovery)?;
        (win_id, warnings, None)
    } else {
        let startup = open_startup_session_with_recovery(&startup_files, &app_paths, enable_recovery, current_epoch_ms())?;
        let recovery_dir = startup.recovery_dir.unwrap_or_else(|| app_paths.recovery_dir.clone());
        let win_id = if let Some(journal) = startup.journal {
            runtime_guard.open_window_with_recovery(startup.session, initial_viewport, recovery_dir, journal, startup.report)?
        } else {
            runtime_guard.open_window_with_session(startup.session, initial_viewport, false)?
        };
        (win_id, startup.startup_warnings, startup.failed_primary_dir)
    };
    if let Some(ref warnings) = startup_warnings {
        runtime_guard.record_startup_import_warnings(initial_win_id, warnings);
    }
    if enable_recovery && !cfg.headless_once {
        let skip_dirs: Vec<PathBuf> = failed_primary_dir.into_iter().collect();
        let (_, recovery_failures) = runtime_guard.recover_stale_journals_with_failures_excluding(initial_viewport, current_epoch_ms(), &skip_dirs);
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
            runtime_guard.record_startup_import_warnings(initial_win_id, &warn_payload);
        }
        let _ = runtime_guard.scan_and_offer_kept_recovery_work(initial_win_id, current_epoch_ms());
        let _ = runtime_guard.prune_empty_recovery_dirs();
        if !startup_files.is_empty() {
            let _ = runtime_guard.focus_window(initial_win_id);
        }
    }

    if let Some(script_path) = cfg.event_script.as_deref() {
        let script = curvebook_platform::fs::read_regular_file_utf8(script_path, MAX_EVENT_SCRIPT_BYTES)
            .map_err(|err| format!("failed to read --event-script `{}`: {err}", script_path.display()))?;
        let _ = runtime_guard.run_event_script_jsonl(&script)?;
    }

    if launch_window {
        // Reuse the bytes validated at startup instead of re-reading (and re-trusting) the path.
        let extra_ttf_bytes = validated_font.map(|(bytes, _info)| bytes);
        let initial_window_geometry = if no_prefs {
            WindowGeometryPreferences::default()
        } else {
            match paths_and_prefs::load_window_geometry_preference(&app_paths) {
                Ok(geom) => geom,
                Err(err) => {
                    eprintln!("curvebook preferences warning: {err}; using default window geometry");
                    WindowGeometryPreferences::default()
                }
            }
        };
        let geometry_tracker = WindowGeometryTracker::new(initial_window_geometry);
        let exit_geometry_tracker = geometry_tracker.clone();
        let cleanup_paths = app_paths.clone();
        let cleanup = Box::new(move |rt: &mut DesktopHostRuntime| -> Result<(), String> {
            persist_all_window_preferences(rt, &cleanup_paths, no_prefs);
            paths_and_prefs::persist_window_geometry_best_effort(exit_geometry_tracker.current(), initial_window_geometry, &cleanup_paths, no_prefs);
            Ok(())
        });
        let (live_guards, live_control) = match (cfg.control_port, control_token_dir.as_deref()) {
            (Some(port), Some(token_dir)) => {
                let (guards, channel) = start_live_window_control_server(port, cfg, &app_paths, token_dir, no_prefs)?;
                (Some(guards), Some(channel))
            }
            _ => (None, None),
        };
        let single_instance_guard = if single_instance_enabled {
            match curvebook::single_instance::PrimaryInstanceGuard::start(&app_paths.data_dir) {
                Ok(guard) => {
                    curvebook::startup_log::log_line("single_instance", &format!("listening on 127.0.0.1:{}", guard.port()));
                    Some(guard)
                }
                Err(err) => {
                    curvebook::startup_log::log_line("single_instance", &format!("disabled due to startup error: {err}"));
                    None
                }
            }
        } else {
            None
        };
        let runtime = std::mem::DropGuard::dismiss(runtime_guard);
        let guards = NativeDesktopGuards {
            single_instance: single_instance_guard,
            live_control_server: live_guards.map(|g| Box::new(g) as Box<dyn std::any::Any + Send>),
        };
        return run_native_desktop_with_guards_and_geometry(
            runtime,
            extra_ttf_bytes,
            cleanup,
            live_control,
            cfg.presentation,
            guards,
            geometry_tracker,
        )
        .map_err(StartupError::from);
    }

    if cfg.headless_once {
        let headless_ids = runtime_guard.window_ids();
        for win_id in headless_ids {
            let redraw = runtime_guard.dispatch(DesktopHostEvent::RedrawRequested { window_id: win_id })?;
            let frame = redraw.frame.ok_or_else(|| format!("missing headless frame for window `{win_id}`"))?;
            if frame.rgba_bytes.is_empty() || frame.width_px == 0 || frame.height_px == 0 {
                return Err(StartupError::from(String::from("headless desktop host produced empty RGBA framebuffer")));
            }
            let win = runtime_guard.window_mut(win_id)?;
            let (png, _, _) = win
                .app_mut()
                .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 800, height_px: 520, dpi: 144 }, ScreenshotRegionTarget::FullWindow)
                .map_err(|err| format!("headless frame render failed: {err}"))?;
            if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err(StartupError::from(String::from("headless egui rasterizer produced invalid PNG signature")));
            }
        }
    }

    if let (Some(port), Some(token_dir)) = (cfg.control_port, control_token_dir.as_deref()) {
        let focused_id = runtime_guard.focused_window_id().ok_or_else(|| String::from("no open window available for --control server"))?;
        let win = runtime_guard.window_mut(focused_id)?;
        run_authenticated_control_server(win, port, cfg, &app_paths, token_dir, no_prefs)?;
    }

    persist_all_window_preferences(&runtime_guard, &app_paths, no_prefs);

    std::mem::DropGuard::dismiss(runtime_guard).close_all_force()?;
    Ok(())
}

struct StartupRecoveryState {
    session: Session,
    journal: Option<CrashRecoveryJournal<DirectoryJournalBackend>>,
    report: Option<RecoveryReport>,
    recovery_dir: Option<PathBuf>,
    failed_primary_dir: Option<PathBuf>,
    startup_warnings: Option<StartupImportWarnings>,
}

fn recovery_owner_id() -> String {
    format!("curvebook-pid-{}", std::process::id())
}

fn ensure_primary_recovery_dir(app_paths: &AppPaths) -> Result<bool, String> {
    if app_paths.portable {
        return Ok(true);
    }
    can_create_recovery_root(&app_paths.recovery_dir)
}

fn open_startup_session_with_recovery(
    files: &[PathBuf],
    app_paths: &AppPaths,
    enable_recovery: bool,
    now_ms: u64,
) -> Result<StartupRecoveryState, String> {
    if !enable_recovery {
        let (session, startup_warnings) = open_document_from_files_with_warnings(files)?;
        return Ok(StartupRecoveryState { session, journal: None, report: None, recovery_dir: None, failed_primary_dir: None, startup_warnings });
    }

    let (session, startup_warnings) = open_document_from_files_with_warnings(files)?;
    if !ensure_primary_recovery_dir(app_paths)? {
        return Ok(StartupRecoveryState { session, journal: None, report: None, recovery_dir: None, failed_primary_dir: None, startup_warnings });
    }

    if files.is_empty() {
        let primary_dir = app_paths.recovery_dir.clone();
        let owner_id = recovery_owner_id();
        let opened = open_or_isolate_recovery_dir(
            &primary_dir,
            &primary_dir,
            DesktopWindowId(1),
            &owner_id,
            RECOVERY_LOCK_TTL_MS,
            now_ms,
            &ExternalPathPolicy::default(),
        )?;
        let (failed_primary_dir, recovery_warning) = match opened.failed_primary_error {
            Some(err) => {
                let warning = StartupImportWarnings {
                    path: primary_dir.clone(),
                    command_id: Some("recovery.scan"),
                    warnings: vec![curvebook_format::ImportWarning::new(
                        curvebook_format::ImportWarningKind::MissingMetadata,
                        "recovery",
                        format_recovery_failure_warning(&err),
                    )],
                };
                (Some(primary_dir), Some(warning))
            }
            None => (None, None),
        };
        log_recovery_warnings(&opened.dir, &opened.report);
        return Ok(StartupRecoveryState {
            session: opened.session,
            journal: Some(opened.journal),
            report: Some(opened.report),
            recovery_dir: Some(opened.dir),
            failed_primary_dir,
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
    Ok(StartupRecoveryState {
        session,
        journal: Some(journal),
        report: None,
        recovery_dir: Some(target_dir),
        failed_primary_dir: None,
        startup_warnings,
    })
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

#[cfg(test)]
fn load_startup_session(files: &[PathBuf]) -> Result<Session, String> {
    Ok(curvebook::desktop_host::open_document_from_files(files)?)
}

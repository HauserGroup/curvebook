#![forbid(unsafe_code)]

//! Command-line argument parsing, environment overrides, and startup mode classification.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use curvebook_ui_egui::{ControlAuth, parse_control_port};

pub(crate) const USAGE: &str = "\
usage: curvebook [options] [--] [file...]

options:
  --control <port>             listen on 127.0.0.1:<port> for authenticated JSON-lines automation (or CURVEBOOK_CONTROL_PORT; headless unless --window)
  --control-token-file <path>  read bearer token for --control authentication from a private file (0600 on Unix; overrides CURVEBOOK_CONTROL_TOKEN)
  --window                     attach a visible desktop window to --control <port> or CURVEBOOK_CONTROL_PORT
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
pub(crate) enum CliAction {
    PrintVersion,
    PrintHelp,
    Launch(LaunchConfig),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LaunchConfig {
    pub(crate) control_port: Option<u16>,
    pub(crate) control_token: Option<String>,
    pub(crate) control_token_file: Option<PathBuf>,
    pub(crate) window: bool,
    pub(crate) in_window_menus: bool,
    pub(crate) new_instance: bool,
    pub(crate) headless_once: bool,
    pub(crate) portable_dir: Option<PathBuf>,
    pub(crate) ttf_font: Option<PathBuf>,
    pub(crate) rulers: bool,
    pub(crate) event_script: Option<PathBuf>,
    pub(crate) files: Vec<PathBuf>,
}

pub(crate) fn warn_or_reject_non_utf8_control_env(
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
        && cfg.control_token_file.is_none()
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
pub(crate) fn parse_args(args: &[String], env_port: Option<&str>) -> Result<CliAction, String> {
    parse_args_with_env(args, env_port, None)
}

#[cfg(test)]
pub(crate) fn parse_args_with_env(args: &[String], env_port: Option<&str>, env_token: Option<&str>) -> Result<CliAction, String> {
    parse_args_with_env_and_backend(args, env_port, env_token, None)
}

pub(crate) fn parse_args_with_env_and_backend(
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
                return Err(String::from(
                    "--control-token is not supported because CLI arguments expose bearer secrets in process listings; use the auto-generated control-<port>.token file, --control-token-file <path>, or CURVEBOOK_CONTROL_TOKEN",
                ));
            }
            flag if flag.starts_with("--control-token=") => {
                return Err(String::from(
                    "--control-token is not supported because CLI arguments expose bearer secrets in process listings; use the auto-generated control-<port>.token file, --control-token-file <path>, or CURVEBOOK_CONTROL_TOKEN",
                ));
            }
            "--control-token-file" => {
                let raw = args.get(i + 1).ok_or_else(|| String::from("--control-token-file requires a file path"))?;
                if raw.trim().is_empty() {
                    return Err(String::from("--control-token-file requires a non-empty file path"));
                }
                cfg.control_token_file = Some(PathBuf::from(raw));
                i += 2;
            }
            flag if flag.starts_with("--control-token-file=") => {
                let raw = flag.trim_start_matches("--control-token-file=");
                if raw.trim().is_empty() {
                    return Err(String::from("--control-token-file= requires a non-empty file path"));
                }
                cfg.control_token_file = Some(PathBuf::from(raw));
                i += 1;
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

pub(crate) fn validate_launch_config(cfg: &LaunchConfig) -> Result<(), String> {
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
        && cfg.control_token_file.is_none()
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

pub(crate) fn should_launch_window(cfg: &LaunchConfig) -> bool {
    !cfg.headless_once && (cfg.window || (cfg.event_script.is_none() && cfg.control_port.is_none()))
}

pub(crate) fn parse_env_truthy(val: Option<&OsStr>) -> bool {
    val.and_then(|s| s.to_str()).map(str::trim).is_some_and(|s| {
        s.eq_ignore_ascii_case("1") || s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("yes") || s.eq_ignore_ascii_case("on")
    })
}

pub(crate) fn is_no_prefs_enabled(env_get: &impl Fn(&str) -> Option<OsString>) -> bool {
    parse_env_truthy(env_get("CURVEBOOK_NO_PREFS").as_deref())
}

pub(crate) fn parse_port(raw: &str) -> Result<u16, String> {
    parse_control_port(raw)
}

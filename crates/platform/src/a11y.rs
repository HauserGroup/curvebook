//! Operating-system accessibility preference probes (`docs/design-language.md` V9.2).
//!
//! Pure Rust, zero `unsafe`, bounded file reads and subprocesses (`<= 500 ms`, `<= 4 KiB`),
//! with the OS probe result cached once per process so per-frame UI style configuration
//! never spawns child processes.

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
use std::sync::OnceLock;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
use std::time::Duration;

#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
use crate::process::ProcessCommand;

/// Environment variable override for testing or user configuration (`1`/`true`/`yes` or `0`/`false`/`no`).
pub const REDUCED_MOTION_ENV: &str = "CURVEBOOK_REDUCED_MOTION";

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
const PROBE_MAX_OUTPUT_BYTES: usize = 4096;
#[cfg(target_os = "linux")]
const CONFIG_MAX_BYTES: usize = 64 * 1024;

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
static OS_REDUCED_MOTION_CACHE: OnceLock<bool> = OnceLock::new();

/// Query whether the host operating system has requested reduced motion (`V9.2`).
///
/// If `CURVEBOOK_REDUCED_MOTION` is set to a recognized boolean value, that override takes
/// precedence without mutating the cached OS probe. Otherwise the OS setting is probed once
/// per process using bounded, non-panicking checks and cached.
#[must_use]
pub fn os_reduced_motion() -> bool {
    if let Ok(raw) = std::env::var(REDUCED_MOTION_ENV)
        && let Some(override_val) = parse_env_bool(&raw)
    {
        return override_val;
    }
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    {
        *OS_REDUCED_MOTION_CACHE.get_or_init(probe_os_reduced_motion)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        false
    }
}

/// Parse an environment variable boolean (`1`/`true`/`yes`/`on` -> `Some(true)`,
/// `0`/`false`/`no`/`off` -> `Some(false)`).
#[must_use]
pub fn parse_env_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Parse `defaults read com.apple.universalaccess reduceMotion` stdout (`"1"` / `"true"` -> reduced motion).
#[must_use]
pub fn parse_macos_defaults_reduced_motion(stdout: &str) -> bool {
    matches!(stdout.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
}

/// Host preference for double-clicking a macOS window title bar (`AppleActionOnDoubleClick`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacosTitlebarDoubleClickAction {
    /// Zoom (toggle maximized window bounds — the macOS default when unset or `"Maximize"`).
    Maximize,
    /// Minimize the window to the Dock (`"Minimize"`).
    Minimize,
    /// Do nothing (`"None"`).
    None,
}

/// Parse `defaults read -g AppleActionOnDoubleClick` stdout (`"Minimize"`, `"Maximize"`, `"None"`).
#[must_use]
pub fn parse_macos_titlebar_double_click_action(stdout: &str) -> MacosTitlebarDoubleClickAction {
    match stdout.trim().to_ascii_lowercase().as_str() {
        "minimize" => MacosTitlebarDoubleClickAction::Minimize,
        "none" => MacosTitlebarDoubleClickAction::None,
        _ => MacosTitlebarDoubleClickAction::Maximize,
    }
}

/// Query the macOS global `AppleActionOnDoubleClick` preference using a bounded `defaults`
/// subprocess (`<= 500 ms`, `<= 4 KiB`), falling back to [`MacosTitlebarDoubleClickAction::Maximize`]
/// when unset or on non-macOS hosts.
#[must_use]
pub fn macos_titlebar_double_click_action() -> MacosTitlebarDoubleClickAction {
    #[cfg(target_os = "macos")]
    {
        let out = ProcessCommand::new("defaults")
            .args(["read", "-g", "AppleActionOnDoubleClick"])
            .wall_timeout(PROBE_TIMEOUT)
            .idle_timeout(PROBE_TIMEOUT)
            .max_output_bytes(PROBE_MAX_OUTPUT_BYTES)
            .run();
        match out {
            Ok(output) if output.success => parse_macos_titlebar_double_click_action(&String::from_utf8_lossy(&output.stdout)),
            _ => MacosTitlebarDoubleClickAction::Maximize,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        MacosTitlebarDoubleClickAction::Maximize
    }
}

/// Parse GTK `settings.ini` for `gtk-enable-animations = false` / `0`.
#[must_use]
pub fn parse_gtk_settings_reduced_motion(contents: &str) -> Option<bool> {
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('[') {
            continue;
        }
        if let Some((key, val)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("gtk-enable-animations")
            && let Some(enabled) = parse_env_bool(val)
        {
            return Some(!enabled);
        }
    }
    None
}

/// Parse KDE `kdeglobals` for `AnimationDurationFactor=0`.
#[must_use]
pub fn parse_kdeglobals_reduced_motion(contents: &str) -> Option<bool> {
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('[') {
            continue;
        }
        if let Some((key, val)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("AnimationDurationFactor")
            && let Ok(factor) = val.trim().parse::<f64>()
        {
            return Some(factor.is_finite() && factor <= 0.0);
        }
    }
    None
}

/// Parse `gsettings get org.gnome.desktop.interface enable-animations` stdout (`"false"` -> reduced motion).
#[must_use]
pub fn parse_gsettings_enable_animations_reduced_motion(stdout: &str) -> Option<bool> {
    match stdout.trim().to_ascii_lowercase().as_str() {
        "false" => Some(true),
        "true" => Some(false),
        _ => None,
    }
}

/// Parse `reg query "HKCU\Control Panel\Desktop\WindowMetrics" /v MinAnimate` stdout (`"0"` -> reduced motion).
#[must_use]
pub fn parse_windows_min_animate_reduced_motion(stdout: &str) -> Option<bool> {
    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else {
            continue;
        };
        if !name.eq_ignore_ascii_case("MinAnimate") {
            continue;
        }
        let Some(_reg_type) = parts.next() else {
            continue;
        };
        let Some(val) = parts.next() else {
            continue;
        };
        if let Some(enabled) = parse_env_bool(val) {
            return Some(!enabled);
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn probe_os_reduced_motion() -> bool {
    let out = ProcessCommand::new("defaults")
        .args(["read", "com.apple.universalaccess", "reduceMotion"])
        .wall_timeout(PROBE_TIMEOUT)
        .idle_timeout(PROBE_TIMEOUT)
        .max_output_bytes(PROBE_MAX_OUTPUT_BYTES)
        .run();
    match out {
        Ok(output) if output.success => parse_macos_defaults_reduced_motion(&String::from_utf8_lossy(&output.stdout)),
        _ => false,
    }
}

#[cfg(target_os = "linux")]
fn linux_config_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return Some(PathBuf::from(xdg));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))
}

#[cfg(target_os = "linux")]
fn probe_os_reduced_motion() -> bool {
    if let Ok(raw) = std::env::var("GTK_ENABLE_ANIMATIONS")
        && let Some(enabled) = parse_env_bool(&raw)
    {
        return !enabled;
    }

    if let Some(cfg_dir) = linux_config_dir() {
        for rel in ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"] {
            let path = cfg_dir.join(rel);
            if let Ok(contents) = crate::fs::read_regular_file_utf8(&path, CONFIG_MAX_BYTES)
                && let Some(reduced) = parse_gtk_settings_reduced_motion(&contents)
            {
                return reduced;
            }
        }
        let kde_path = cfg_dir.join("kdeglobals");
        if let Ok(contents) = crate::fs::read_regular_file_utf8(&kde_path, CONFIG_MAX_BYTES)
            && let Some(reduced) = parse_kdeglobals_reduced_motion(&contents)
        {
            return reduced;
        }
    }

    let out = ProcessCommand::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .wall_timeout(PROBE_TIMEOUT)
        .idle_timeout(PROBE_TIMEOUT)
        .max_output_bytes(PROBE_MAX_OUTPUT_BYTES)
        .run();
    match out {
        Ok(output) if output.success => parse_gsettings_enable_animations_reduced_motion(&String::from_utf8_lossy(&output.stdout)).unwrap_or(false),
        _ => false,
    }
}

#[cfg(target_os = "windows")]
fn probe_os_reduced_motion() -> bool {
    let out = ProcessCommand::new("reg")
        .args(["query", r"HKCU\Control Panel\Desktop\WindowMetrics", "/v", "MinAnimate"])
        .wall_timeout(PROBE_TIMEOUT)
        .idle_timeout(PROBE_TIMEOUT)
        .max_output_bytes(PROBE_MAX_OUTPUT_BYTES)
        .run();
    match out {
        Ok(output) if output.success => parse_windows_min_animate_reduced_motion(&String::from_utf8_lossy(&output.stdout)).unwrap_or(false),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_env_bool_variants() {
        assert_eq!(parse_env_bool("1"), Some(true));
        assert_eq!(parse_env_bool("TRUE"), Some(true));
        assert_eq!(parse_env_bool(" yes "), Some(true));
        assert_eq!(parse_env_bool("0"), Some(false));
        assert_eq!(parse_env_bool("false"), Some(false));
        assert_eq!(parse_env_bool("off"), Some(false));
        assert_eq!(parse_env_bool("maybe"), None);
    }

    #[test]
    fn parses_macos_defaults_output() {
        assert!(parse_macos_defaults_reduced_motion("1\n"));
        assert!(parse_macos_defaults_reduced_motion("true\n"));
        assert!(!parse_macos_defaults_reduced_motion("0\n"));
        assert!(!parse_macos_defaults_reduced_motion(""));
    }

    #[test]
    fn parses_macos_titlebar_double_click_action_output() {
        assert_eq!(parse_macos_titlebar_double_click_action("Minimize\n"), MacosTitlebarDoubleClickAction::Minimize);
        assert_eq!(parse_macos_titlebar_double_click_action(" minimize "), MacosTitlebarDoubleClickAction::Minimize);
        assert_eq!(parse_macos_titlebar_double_click_action("None\n"), MacosTitlebarDoubleClickAction::None);
        assert_eq!(parse_macos_titlebar_double_click_action("Maximize\n"), MacosTitlebarDoubleClickAction::Maximize);
        assert_eq!(parse_macos_titlebar_double_click_action(""), MacosTitlebarDoubleClickAction::Maximize);
        assert_eq!(parse_macos_titlebar_double_click_action("unexpected"), MacosTitlebarDoubleClickAction::Maximize);
        #[cfg(not(target_os = "macos"))]
        assert_eq!(macos_titlebar_double_click_action(), MacosTitlebarDoubleClickAction::Maximize);
    }

    #[test]
    fn parses_gtk_settings_ini() {
        let off = "[Settings]\n# comment\ngtk-enable-animations = false\n";
        assert_eq!(parse_gtk_settings_reduced_motion(off), Some(true));
        let on = "[Settings]\ngtk-enable-animations=1\n";
        assert_eq!(parse_gtk_settings_reduced_motion(on), Some(false));
        let absent = "[Settings]\ngtk-theme-name=Adwaita\n";
        assert_eq!(parse_gtk_settings_reduced_motion(absent), None);
    }

    #[test]
    fn parses_kdeglobals_animation_duration_factor() {
        assert_eq!(parse_kdeglobals_reduced_motion("[KDE]\nAnimationDurationFactor=0\n"), Some(true));
        assert_eq!(parse_kdeglobals_reduced_motion("[KDE]\nAnimationDurationFactor=0.0\n"), Some(true));
        assert_eq!(parse_kdeglobals_reduced_motion("[KDE]\nAnimationDurationFactor=0.5\n"), Some(false));
        assert_eq!(parse_kdeglobals_reduced_motion("[General]\nColorScheme=Breeze\n"), None);
    }

    #[test]
    fn parses_gsettings_output() {
        assert_eq!(parse_gsettings_enable_animations_reduced_motion("false\n"), Some(true));
        assert_eq!(parse_gsettings_enable_animations_reduced_motion("true\n"), Some(false));
        assert_eq!(parse_gsettings_enable_animations_reduced_motion("unknown"), None);
    }

    #[test]
    fn parses_windows_min_animate_output() {
        let disabled = "\nHKEY_CURRENT_USER\\Control Panel\\Desktop\\WindowMetrics\n    MinAnimate    REG_SZ    0\n";
        assert_eq!(parse_windows_min_animate_reduced_motion(disabled), Some(true));
        let enabled = "\nHKEY_CURRENT_USER\\Control Panel\\Desktop\\WindowMetrics\n    MinAnimate    REG_SZ    1\n";
        assert_eq!(parse_windows_min_animate_reduced_motion(enabled), Some(false));
        assert_eq!(parse_windows_min_animate_reduced_motion(""), None);
    }
}

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

//! CurveBook desktop application library and native host event-loop integration.

pub mod crash_notice;
pub mod desktop_host;
pub mod gui_window;
pub mod hang_watch;
pub mod live_control;
pub mod mac_menu;
pub mod macos_apple_events;
pub mod os_open_file;
pub mod presentation;
pub mod single_instance;
pub mod startup_log;

/// Parse a boolean environment variable (`1`, `true`, `yes`, `on`, case-insensitive).
#[must_use]
pub fn parse_env_truthy(val: Option<&std::ffi::OsStr>) -> bool {
    val.and_then(|s| s.to_str()).map(str::trim).is_some_and(|s| {
        s.eq_ignore_ascii_case("1") || s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("yes") || s.eq_ignore_ascii_case("on")
    })
}

/// Return `true` when a native display server is available for showing desktop UI/dialogs.
#[must_use]
pub fn has_native_display_server(env_get: &impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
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

/// Return `true` when native error dialogs should be presented (display server available and `CI` not truthy).
#[must_use]
pub fn should_show_native_dialog_for_env(env_get: &impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    has_native_display_server(env_get) && !parse_env_truthy(env_get("CI").as_deref())
}

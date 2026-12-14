#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

//! CurveBook desktop application library and native host event-loop integration.

pub mod desktop_host;
pub mod gui_window;
pub mod live_control;
pub mod mac_menu;
pub mod os_open_file;
pub mod startup_log;

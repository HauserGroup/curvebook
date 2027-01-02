//! Consolidated CurveBook desktop host, CLI, recovery, and UI wiring integration test suite.
#![forbid(unsafe_code)]

#[path = "../common/mod.rs"]
mod common;

mod buffered_studio_edits;
mod cli_startup_flags;
mod command_routing;
mod drop_and_paste;
mod host_windows_and_recovery;
mod idle_repaint;
mod import_export;
mod live_control_bridge;
mod menus_and_chrome;
mod recovery_wiring;
mod split_view_cell_edits;
mod undo_rollback_desktop_guard;
mod visible_target_host;

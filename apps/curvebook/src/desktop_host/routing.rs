#![forbid(unsafe_code)]

//! Desktop command routing, interactive dialog openers, and keyboard shortcut matching.
//!
//! Canonical command routing and dialog-opener types live in
//! [`curvebook_ui_egui::control_io::host_routing`] so desktop and browser hosts share one
//! source of truth (`R16.24`).

pub(super) use curvebook_ui_egui::control_io::host_routing::open_host_dialog as open_desktop_dialog;
pub use curvebook_ui_egui::control_io::host_routing::{
    HostCommandRoute as DesktopCommandRoute, HostDialogOpener as DesktopDialogOpener, match_routed_host_shortcut as match_routed_desktop_shortcut,
    resolve_host_command_route as resolve_desktop_command_route,
};

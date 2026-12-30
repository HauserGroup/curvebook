//! UI-toolkit-free workspace navigation, family dependency tree, welcome wizard,
//! tutorial sample fixtures, scientific search matching, and canonical desktop UI
//! command catalogue (`UI_COMMANDS`) for CurveBook.
//!
//! Layer L5 pure navigation/search state crate: depends on `doc`, `palette`, and
//! `tools` with zero `egui` and zero `engine` or OS I/O dependencies.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod search_match;
pub mod ui_commands;
pub mod workspace_nav;

pub use ui_commands::{ActionRank, HeadlessReach, UI_COMMANDS, UiCommandSpec};
pub use workspace_nav::{NavigatorEntry, WorkspaceNavState, full_section_reorder_index};

//! UI-toolkit-free workspace navigation, family dependency tree, welcome wizard,
//! tutorial sample fixtures, and scientific search matching for CurveBook.
//!
//! Layer L5 pure navigation/search state crate: depends on `doc`, `palette`, and
//! `tools` with zero `egui` and zero `engine` or OS I/O dependencies.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod search_match;
pub mod workspace_nav;

pub use workspace_nav::{NavigatorEntry, WorkspaceNavState, full_section_reorder_index};

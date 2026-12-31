//! Thin facade re-exporting reusable widget primitives from `curvebook_ui_kit::widgets`.

pub use curvebook_ui_kit::widgets::*;

mod confidence_control;
pub(in crate::egui_shell) use confidence_control::{ConfidenceLevelControlSpec, render_confidence_level_control};

#[cfg(test)]
mod surfaces_tests;
#[cfg(test)]
mod tests;

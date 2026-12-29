//! Structural importance tier for a UI action (`docs/interface-design.md` I4.1–I4.2).
//!
//! Single-sourced in `curvebook-ui-nav` so L5/L6 crates share one definition without
//! introducing UI-toolkit dependencies into headless crates.

pub use curvebook_ui_nav::ActionRank;

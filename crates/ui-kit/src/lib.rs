#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

//! Pure, cycle-free CurveBook `egui` UI foundation primitives (Layer `L6a`).
//!
//! Contains theme color derivation, responsive layout metrics, `ZLayer` ordering, and
//! pixel-snapped `egui` geometry/galley helpers with zero dependency on `curvebook-engine`
//! or `curvebook-ui-egui`.

pub mod layout;
pub mod snap;
pub mod theme;
pub mod z_layer;

pub use layout::{
    LayoutMetrics, PaneEdge, ResponsiveShellLayout, SIDE_PANES, ShellLayoutInput, SidePaneId, SidePaneSpec, SplitOrientation, ViewportTier, pane_spec,
};
pub use snap::{
    centered_singleline_text_y, elided_galley, paint_hline_snapped, paint_rect_snapped, paint_rect_stroke_snapped, paint_vline_snapped,
    snap_line_center_px, snap_px, snap_rect_px, snap_stroke, snap_stroke_px,
};
pub use theme::{
    BundledFontEntry, DerivedUiPalette, FontDiagnostics, ThemeSeeds, UiThemeMode, UiThemeSpec, WCAG_AA_TEXT_MIN_RATIO, WCAG_AA_UI_MIN_RATIO,
    WCAG_AAA_TEXT_MIN_RATIO, bundled_font_entries, font_diagnostics, install_fonts, wcag_contrast_ratio,
};
pub use z_layer::ZLayer;

#[must_use]
pub(crate) const fn bundled_fonts_enabled() -> bool {
    cfg!(feature = "bundled-fonts")
}

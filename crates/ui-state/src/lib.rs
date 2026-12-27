//! Pure, `egui`-free Layer-6 UI state machines, modal conditional enablement predicates,
//! power/sample-size wizard, font book, and text measurement bridge for CurveBook.
//!
//! Ordered strictly before `curvebook-ui-egui` within Layer 6 so front-end state models and
//! validation predicates compile and test without pulling `egui`/`eframe` into direct dependencies.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod dialogs_canvas;
pub mod error;
pub mod font_book;
pub mod modal_predicates;
pub mod number_input;
pub mod power_wizard;
pub mod print_job;
pub mod shortcut_format;
pub mod text_bridge;
pub mod theme;

pub(crate) use curvebook_i18n as i18n;
pub(crate) use curvebook_i18n::LocalePreset;
pub(crate) use curvebook_ui_nav::search_match;
pub(crate) use curvebook_ui_os::font_discovery;

pub use error::UiError;
pub use number_input::{normalize_custom_minus, parse_localized_number_input};
pub use power_wizard::{PowerWizardStage, PowerWizardState};
pub use print_job::{PrintJobSpec, collect_all_renderable_ids};
pub use shortcut_format::{format_shortcut_for_os, format_shortcut_for_os_locale, format_shortcut_for_platform, format_shortcut_for_platform_locale};
#[cfg(any(test, feature = "test-support"))]
pub use text_bridge::DesktopTextMeasurer;
pub use text_bridge::{FontFamilyKind, MeasuredTextMetrics, ShapedGlyphRun, ShapedTextLine, TextMeasurer, UiTextStyle};
pub use theme::{DerivedUiPalette, FontBook, ThemeSeeds, UiThemeMode, UiThemeSpec};

/// Prefix used when surfacing non-fatal figure export warnings in the UI status banner (`GAP-06-02`).
pub const FIGURE_EXPORT_WARNING_PREFIX: &str = "Figure exported with ";

/// Returns `true` for engine figure-export commands whose `CommandOutcome::warnings` should be
/// surfaced to desktop and UI users (`GAP-06-02`).
#[must_use]
pub fn is_figure_export_command(command_id: &str) -> bool {
    matches!(
        command_id,
        "export.svg"
            | "export.pdf"
            | "export.png"
            | "export.tiff"
            | "export.jpg"
            | "export.pptx"
            | "export.docx"
            | "graph.exportSvg"
            | "graph.exportPdf"
            | "graph.exportPng"
            | "graph.exportEmf"
            | "layout.exportEmf"
    )
}

/// Format non-fatal figure export warnings for display in UI/desktop toast banners (`GAP-06-02`).
#[must_use]
pub fn format_figure_export_warnings_banner(warnings: &[String]) -> Option<String> {
    let cleaned: Vec<&str> = warnings.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if cleaned.is_empty() {
        return None;
    }
    Some(format!("{FIGURE_EXPORT_WARNING_PREFIX}{} warning(s): {}", cleaned.len(), cleaned.join("; ")))
}

/// Whether the UI state crate was compiled with bundled interface/document fonts enabled.
#[must_use]
pub const fn bundled_fonts_enabled() -> bool {
    cfg!(feature = "bundled-fonts")
}

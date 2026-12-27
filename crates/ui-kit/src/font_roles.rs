//! Pure `egui::Context`-data font role constants and helpers (`§10.2`, `V5.1`, `V5.5`, `R20.2`).
//!
//! Host OS font discovery, `CURVEBOOK_FONTS_DIR` overrides, and `fontdb` assembly stay in
//! `curvebook-ui-egui`; callers record loaded-family flags via [`set_loaded_font_flags`].

use std::sync::Arc;

use crate::Tokens;

/// Named [`egui::FontFamily::Name`] family holding the bold system UI face (`>= Semibold`)
/// followed by the proportional fallback chain (§10.2).
pub const BOLD_FONT_FAMILY: &str = "curvebook_bold";

/// Named [`egui::FontFamily::Name`] family for `13 pt` aligned grid and result-table numerals
/// selected via runtime ASCII `'0'..='9'` advance-width verification (`R20.2`).
pub const ALIGNED_NUMERAL_FONT_FAMILY: &str = "curvebook_numeral";

/// Minimum legible font size (in logical points) for keyboard shortcut keycap pills (`R20.13`).
pub const SHORTCUT_PILL_FONT_PT: f32 = 11.5;

const BOLD_AVAILABLE_DATA_KEY: &str = "curvebook_bold_face_loaded";
const NUMERAL_FAMILY_LOADED_DATA_KEY: &str = "curvebook_numeral_family_loaded";

/// Record whether [`BOLD_FONT_FAMILY`] and [`ALIGNED_NUMERAL_FONT_FAMILY`] are populated on `ctx`.
pub fn set_loaded_font_flags(ctx: &egui::Context, has_bold: bool, has_numeral: bool) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::unique(BOLD_AVAILABLE_DATA_KEY), has_bold);
        d.insert_temp(egui::Id::unique(NUMERAL_FAMILY_LOADED_DATA_KEY), has_numeral);
    });
}

/// Returns `true` when the active font setup registered a distinct bold UI face (`>= Semibold`).
#[must_use]
pub fn has_bold_font(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique(BOLD_AVAILABLE_DATA_KEY))).unwrap_or(false)
}

/// Returns `true` when [`ALIGNED_NUMERAL_FONT_FAMILY`] is installed on `ctx`.
#[must_use]
pub fn has_aligned_numeral_font(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique(NUMERAL_FAMILY_LOADED_DATA_KEY))).unwrap_or(false)
}

/// Dialog and panel title font (`type.title`, `15 pt` Semibold `wght 590`, or `15 pt` proportional
/// fallback when no bold face was loaded; `V5.1`, `V5.4`).
#[must_use]
pub fn title_font_id(ctx: &egui::Context, tokens: &Tokens) -> egui::FontId {
    if has_bold_font(ctx) {
        egui::FontId::new(tokens.metrics.font_ui_title_pt, egui::FontFamily::Name(Arc::from(BOLD_FONT_FAMILY)))
    } else {
        egui::FontId::proportional(tokens.metrics.font_ui_title_pt)
    }
}

/// Section heading font per §10.2: `type.section` (`13 pt` bold) or `14 pt` regular fallback when no bold face was loaded.
#[must_use]
pub fn section_heading_font_id(ctx: &egui::Context, tokens: &Tokens) -> egui::FontId {
    if has_bold_font(ctx) {
        egui::FontId::new(tokens.metrics.font_ui_section_pt, egui::FontFamily::Name(Arc::from(BOLD_FONT_FAMILY)))
    } else {
        egui::FontId::proportional(14.0) // design-token-exempt: V5.1 14 pt regular section-heading fallback when no bold face is loaded
    }
}

/// Aligned `13 pt` numeral font (`type.numeral`) backed by the runtime `'0'..='9'` advance-width
/// check (`docs/design-language.md` V5.5).
#[must_use]
pub fn aligned_numeral_font_id(ctx: &egui::Context, tokens: &Tokens) -> egui::FontId {
    if has_aligned_numeral_font(ctx) {
        egui::FontId::new(tokens.metrics.font_grid_numeral_pt, egui::FontFamily::Name(Arc::from(ALIGNED_NUMERAL_FONT_FAMILY)))
    } else {
        egui::FontId::monospace(tokens.metrics.font_grid_numeral_pt)
    }
}

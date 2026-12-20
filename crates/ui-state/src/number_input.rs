//! Localized numeric input parsing shared across spreadsheet cells and analysis/dialog forms.

use std::borrow::Borrow;

use curvebook_doc::parse_import_number;
use curvebook_i18n::LocalePreset;

#[must_use]
pub fn normalize_custom_minus(raw: &str, preset_minus: &str) -> String {
    if preset_minus.is_empty() || preset_minus == "-" || preset_minus == "\u{2212}" {
        return raw.to_owned();
    }
    raw.replace(preset_minus, "-")
}

/// Parse a user-entered localized numeric string into a finite `f64`, sharing the same rules
/// as `curvebook_doc::parse_import_number` (`CB-125`).
///
/// Formulas starting with `=` return `None` so callers preserve formula expressions verbatim
/// without corrupting commas or numbers inside formulas.
#[must_use]
pub fn parse_localized_number_input(raw: &str, preset: impl Borrow<LocalePreset>) -> Option<f64> {
    let preset = preset.borrow();
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('=') {
        return None;
    }
    let normalized = normalize_custom_minus(trimmed, &preset.minus_sign);
    parse_import_number(&normalized, preset.decimal_separator, preset.thousands_separator)
}

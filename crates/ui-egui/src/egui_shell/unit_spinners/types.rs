//! Unit definitions, buffered spinner state, and localized numeric/unit parsing & formatting
//! for [`super::render_scrub_unit_field`].

use crate::grid_view::parse_localized_number_input;
use crate::i18n::LocalePreset;

const POINTS_PER_INCH: f64 = 72.0;
const MM_PER_INCH: f64 = 25.4;

/// Physical or dimensionless unit attached to a scrubbable numeric spinner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ScrubUnitKind {
    #[default]
    Points,
    Millimeters,
    Inches,
    Percent,
    Generic,
}

impl ScrubUnitKind {
    /// Length units offered by physical size converters (`Points`, `Millimeters`, `Inches`).
    pub const LENGTH_UNITS: [Self; 3] = [Self::Points, Self::Millimeters, Self::Inches];

    /// Display suffix rendered next to the numeric readout.
    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Points => "pt",
            Self::Millimeters => "mm",
            Self::Inches => "in",
            Self::Percent => "%",
            Self::Generic => "",
        }
    }

    /// Return `true` when this unit converts freely among `pt`, `mm`, and `in`.
    #[must_use]
    pub const fn is_length(self) -> bool {
        matches!(self, Self::Points | Self::Millimeters | Self::Inches)
    }

    /// Parse a trailing unit suffix token (`pt`, `mm`, `in`, `%`) case-insensitively.
    #[must_use]
    pub fn parse_suffix(token: &str) -> Option<Self> {
        match token.trim().to_ascii_lowercase().as_str() {
            "pt" | "pts" | "point" | "points" => Some(Self::Points),
            "mm" | "millimeter" | "millimeters" => Some(Self::Millimeters),
            "in" | "inch" | "inches" | "\"" => Some(Self::Inches),
            "%" | "pct" | "percent" => Some(Self::Percent),
            _ => None,
        }
    }

    /// Convert a quantity expressed in `self` into typographic points (`pt`).
    #[must_use]
    pub fn to_points(self, value: f64) -> f64 {
        match self {
            Self::Points | Self::Percent | Self::Generic => value,
            Self::Millimeters => value * (POINTS_PER_INCH / MM_PER_INCH),
            Self::Inches => value * POINTS_PER_INCH,
        }
    }

    /// Convert a quantity expressed in typographic points (`pt`) into `self`.
    #[must_use]
    pub fn from_points(self, points: f64) -> f64 {
        match self {
            Self::Points | Self::Percent | Self::Generic => points,
            Self::Millimeters => points * (MM_PER_INCH / POINTS_PER_INCH),
            Self::Inches => points / POINTS_PER_INCH,
        }
    }

    /// Convert `value` from `self` to `target` (preserving dimensionless values when either is non-length).
    #[must_use]
    pub fn convert(self, value: f64, target: Self) -> f64 {
        if self == target || !self.is_length() || !target.is_length() {
            return value;
        }
        target.from_points(self.to_points(value))
    }

    /// Cycle to the next length unit (`Points` -> `Millimeters` -> `Inches` -> `Points`).
    #[must_use]
    pub const fn next_length_unit(self) -> Self {
        match self {
            Self::Points => Self::Millimeters,
            Self::Millimeters => Self::Inches,
            Self::Inches => Self::Points,
            other => other,
        }
    }
}

/// Per-widget buffered draft and pointer-scrub state for `render_scrub_unit_field`.
#[derive(Debug, Clone, PartialEq)]
pub struct ScrubUnitFieldState {
    pub unit: ScrubUnitKind,
    pub editing: bool,
    pub draft_text: String,
    pub opened_draft_text: String,
    pub dragging: bool,
    /// `true` while buffered keyboard arrow stepping is active (`R17.10`, `#125`).
    /// The widget owns no timer; callers own pause timing and boundary flushes.
    pub stepping: bool,
    pub drag_anchor_value: f64,
    pub drag_current_value: f64,
    pub drag_accum_dx_pt: f32,
    pub last_committed_value: Option<f64>,
    /// Opt-in: refuse typed values outside the range with a message instead of moving them to its
    /// edge, and show and step from the model value even when it lies outside the range.
    pub refuse_out_of_range: bool,
}

impl Default for ScrubUnitFieldState {
    fn default() -> Self {
        Self::new(ScrubUnitKind::Points)
    }
}

impl ScrubUnitFieldState {
    /// Create a fresh buffered spinner state initialized with `unit`.
    #[must_use]
    pub const fn new(unit: ScrubUnitKind) -> Self {
        Self {
            unit,
            editing: false,
            draft_text: String::new(),
            opened_draft_text: String::new(),
            dragging: false,
            stepping: false,
            drag_anchor_value: 0.0,
            drag_current_value: 0.0,
            drag_accum_dx_pt: 0.0,
            last_committed_value: None,
            refuse_out_of_range: false,
        }
    }

    /// Clear buffered keyboard stepping state after an external flush or cancel.
    pub const fn clear_stepping(&mut self) {
        self.stepping = false;
    }

    /// Reset transient draft when an external model value changes outside active drag/text/step editing.
    pub fn sync_external(&mut self, value: f64) {
        if !self.editing && !self.dragging && !self.stepping {
            self.drag_anchor_value = value;
            self.drag_current_value = value;
        }
    }
}

/// Parse localized numeric text plus an optional unit suffix (`pt`, `mm`, `in`, `%`).
#[must_use]
pub fn parse_scrub_text_input(raw: &str, default_unit: ScrubUnitKind, preset: &LocalePreset) -> Option<(f64, Option<ScrubUnitKind>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let suffix_candidates = ["points", "point", "pts", "pt", "millimeters", "millimeter", "mm", "inches", "inch", "in", "percent", "pct", "%", "\""];
    let lower = trimmed.to_ascii_lowercase();
    for sfx in suffix_candidates {
        if let Some(prefix_len) = lower.strip_suffix(sfx).map(str::len)
            && let Some(unit) = ScrubUnitKind::parse_suffix(sfx)
            && let Some(num_raw) = trimmed.get(..prefix_len)
        {
            let num_part = num_raw.trim();
            if let Some(val) = parse_localized_number_input(num_part, preset).filter(|v| v.is_finite()) {
                return Some((val, Some(unit)));
            }
        }
    }

    if let Some(val) = parse_localized_number_input(trimmed, preset).filter(|v| v.is_finite()) {
        return Some((val, None));
    }

    // Fall back to the locale-safe unit & arithmetic expression evaluator (e.g. `89 mm`, `3,5 in`, `180 / 2`).
    let dec_locale = if preset.decimal_separator == ',' {
        curvebook_tools::unit_expr::DecimalLocale::CommaSemicolon
    } else {
        curvebook_tools::unit_expr::DecimalLocale::DotComma
    };
    let expr_default_unit = match default_unit {
        ScrubUnitKind::Points | ScrubUnitKind::Percent | ScrubUnitKind::Generic => curvebook_tools::unit_expr::DimensionUnit::Points,
        ScrubUnitKind::Millimeters => curvebook_tools::unit_expr::DimensionUnit::Millimeters,
        ScrubUnitKind::Inches => curvebook_tools::unit_expr::DimensionUnit::Inches,
    };
    if let Ok(pt_val) = curvebook_tools::unit_expr::eval_dimension_pt(
        trimmed,
        curvebook_tools::unit_expr::UnitExprOptions { locale: dec_locale, default_unit: expr_default_unit, dpi: 96.0 },
    ) {
        let converted = ScrubUnitKind::Points.convert(pt_val, default_unit);
        if converted.is_finite() {
            return Some((converted, Some(default_unit)));
        }
    }
    None
}

pub(super) fn format_display_number(value: f64, decimals: usize, preset: &LocalePreset) -> String {
    let min_fixed = 0.5 * 10f64.powi(-(decimals.min(12) as i32));
    let raw = if value != 0.0 && value.is_finite() && value.abs() < min_fixed {
        curvebook_math::format::format_sig_figs_trimmed(value, decimals.max(3))
    } else {
        format!("{value:.prec$}", prec = decimals)
    };
    crate::grid_view::localize_decimal_str(raw, preset)
}

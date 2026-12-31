//! Structured, deduplicated display-accounting records exposed alongside [`super::ChartScene`].
//!
//! Captures why each unique measurement in a `(series, layer)` was drawn or omitted without
//! requiring downstream callers (captions, accessible descriptions, methods reports) to parse
//! English warning prose.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

fn default_visible_unit() -> Cow<'static, str> {
    Cow::Borrowed("observations")
}

/// Layer category within a series' display accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DisplayLayerKind {
    /// Active observations plotted as individual replicates or summary centers.
    ActivePoints,
    /// Explicitly excluded observations rendered as distinct open grey marks.
    ExcludedPoints,
}

/// Primary reason a measurement could not be displayed in a given layer.
///
/// Ordered by canonical precedence:
/// 1. [`Self::ExcludedHidden`] — excluded observation hidden by graph setting or legacy profile,
/// 2. [`Self::PointHidden`] — observation hidden by an individual point override,
/// 3. [`Self::NonFinite`] — `NaN` or `±Inf` coordinate,
/// 4. [`Self::NonPositiveOnLogAxis`] — value `<= 0` on a logarithmic axis (exact zero counted once
///    in [`SeriesDisplayAccounting::zero_on_log_count`], never added twice to totals),
/// 5. [`Self::OutOfScaleDomain`] — outside another nonlinear scale domain (logit/probit/reciprocal),
/// 6. [`Self::AxisBreakGap`] — falls inside a broken-axis gap between segments,
/// 7. [`Self::FrameClipped`] — finite and inside the scale domain, outside explicit manual axis bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DisplayOmissionReason {
    ExcludedHidden,
    PointHidden,
    NonFinite,
    NonPositiveOnLogAxis,
    OutOfScaleDomain,
    AxisBreakGap,
    FrameClipped,
}

/// Deduplicated structured display accounting for one `(series_index, layer)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeriesDisplayAccounting {
    /// Zero-based series index within the graph specification.
    pub series_index: usize,
    /// Display label of the series at compile time.
    pub series_label: String,
    /// Layer category (`ActivePoints` vs `ExcludedPoints`).
    pub layer: DisplayLayerKind,
    /// Number of unique measurements visibly drawn in this layer.
    pub visible_count: usize,
    /// What `visible_count` counts (`"observations"` by default, or `"means"`/`"medians"` when replicates are summarized).
    #[serde(default = "default_visible_unit")]
    pub visible_unit: Cow<'static, str>,
    /// Subset of [`DisplayOmissionReason::NonPositiveOnLogAxis`] that were exact zero (`0.0`).
    /// Never added on top of [`Self::total_omitted`].
    pub zero_on_log_count: usize,
    /// Unique omitted measurements grouped by their single primary reason.
    pub omitted_by_reason: Vec<(DisplayOmissionReason, usize)>,
}

impl SeriesDisplayAccounting {
    /// Create an empty display-accounting record for `(series_index, series_label, layer)`.
    #[must_use]
    pub fn new(series_index: usize, series_label: impl Into<String>, layer: DisplayLayerKind) -> Self {
        Self {
            series_index,
            series_label: series_label.into(),
            layer,
            visible_count: 0,
            visible_unit: default_visible_unit(),
            zero_on_log_count: 0,
            omitted_by_reason: Vec::new(),
        }
    }

    /// Record one omitted observation under its single primary reason.
    ///
    /// When `reason` is [`DisplayOmissionReason::NonPositiveOnLogAxis`] and `is_zero_on_log` is
    /// `true`, [`Self::zero_on_log_count`] is incremented as a subset marker (so `0.0` counts once
    /// in `omitted_by_reason` and once in `zero_on_log_count`).
    pub fn record_omission(&mut self, reason: DisplayOmissionReason, is_zero_on_log: bool) {
        if let Some((_, count)) = self.omitted_by_reason.iter_mut().find(|(r, _)| *r == reason) {
            *count = count.saturating_add(1);
        } else {
            self.omitted_by_reason.push((reason, 1));
        }
        if reason == DisplayOmissionReason::NonPositiveOnLogAxis && is_zero_on_log {
            self.zero_on_log_count = self.zero_on_log_count.saturating_add(1);
        }
    }

    /// Return the count of omitted observations for a specific primary reason.
    #[must_use]
    pub fn omitted_count(&self, reason: DisplayOmissionReason) -> usize {
        self.omitted_by_reason.iter().find(|(r, _)| *r == reason).map_or(0, |(_, count)| *count)
    }

    /// Total unique observations omitted across all reasons (zero is never double-counted).
    #[must_use]
    pub fn total_omitted(&self) -> usize {
        self.omitted_by_reason.iter().fold(0_usize, |acc, (_, count)| acc.saturating_add(*count))
    }

    /// Total unique observations accounted for in this layer (`visible_count + total_omitted()`).
    #[must_use]
    pub fn total_accounted(&self) -> usize {
        self.visible_count.saturating_add(self.total_omitted())
    }

    /// Format the visible count together with what it counts (e.g. `"4 means"` or `"12 observations"`).
    #[must_use]
    pub fn visible_summary(&self) -> String {
        format!("{} {}", self.visible_count, self.visible_unit)
    }
}

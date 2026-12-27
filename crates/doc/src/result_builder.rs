//! Fluent [`ResultTab`] builders, canonical [`ResultCell`] constructors, observation-accounting
//! checklist helpers, and summary-mode matrix enforcement shared across `curvebook-stats`,
//! `curvebook-fit`, and `curvebook-transform`.
//!
//! Eliminates parallel `row_labels: Vec<String>` + `rows: Vec<Vec<ResultCell>>` boilerplate and
//! duplicated checklist/summary-mode guards while preserving byte-identical [`ResultTab`]
//! layouts, headers, row labels, cells, and footnotes.

use std::fmt;

use crate::TableKind;
use crate::analysis::{AnalysisKind, PValueFormat, SummaryModeRefusalReason, SummaryModeSupport, summary_mode_row_for_spec};
use crate::cell::{Cell, SubcolumnMode};
use crate::links::DataSheet;
use crate::result::{
    ChecklistItem, ChecklistStatus, CiBound, ObservationAccounting, RemediationKind, ResultCell, ResultSheet, ResultTab, ResultTabKind,
};
use curvebook_math::SafeClamp;

/// Build an exact integer [`ResultCell`] (`N`, counts, discrete ranks, integer DF).
#[must_use]
pub const fn int_cell(value: i64) -> ResultCell {
    ResultCell::Integer(value)
}

/// Build an exact integer [`ResultCell`] from a `usize` count.
///
/// Counts exceeding `i64::MAX` fall back to [`num_cell`] rather than truncating.
#[must_use]
pub fn count_cell(value: usize) -> ResultCell {
    match i64::try_from(value) {
        Ok(n) => ResultCell::Integer(n),
        Err(_) => num_cell(value as f64),
    }
}

/// Build an exact integer [`ResultCell`] from an unsigned `u64` count, falling back to
/// [`num_cell`] above `i64::MAX`.
#[must_use]
pub fn u64_count_cell(value: u64) -> ResultCell {
    match i64::try_from(value) {
        Ok(n) => int_cell(n),
        Err(_) => num_cell(value as f64),
    }
}

/// Build a numeric [`ResultCell`], yielding [`ResultCell::Empty`] when `value` is non-finite.
#[must_use]
pub fn num_cell(value: f64) -> ResultCell {
    if value.is_finite() { ResultCell::Number { value, prefix: None, units: None } } else { ResultCell::Empty }
}

/// Build an optional numeric [`ResultCell`], yielding [`ResultCell::Empty`] for `None` or non-finite values.
#[must_use]
pub fn opt_num_cell(value: Option<f64>) -> ResultCell {
    match value {
        Some(v) if v.is_finite() => ResultCell::Number { value: v, prefix: None, units: None },
        _ => ResultCell::Empty,
    }
}

/// Build a [`ResultCell::ConfidenceInterval`], mapping infinite bounds to [`CiBound::Open`]
/// and `NaN` bounds to [`CiBound::Unavailable`].
#[must_use]
pub fn ci_cell(lower: f64, upper: f64) -> ResultCell {
    let map_bound = |v: f64| {
        if v.is_finite() {
            CiBound::Finite(v)
        } else if v.is_infinite() {
            CiBound::Open
        } else {
            CiBound::Unavailable
        }
    };
    ResultCell::ConfidenceInterval { lower: map_bound(lower), upper: map_bound(upper) }
}

/// Build a [`ResultCell::ConfidenceInterval`] when neither bound is `NaN`, or [`ResultCell::Empty`]
/// if either bound is `NaN`. Infinite bounds still render as [`CiBound::Open`].
#[must_use]
pub fn finite_ci_cell(lower: f64, upper: f64) -> ResultCell {
    if lower.is_nan() || upper.is_nan() { ResultCell::Empty } else { ci_cell(lower, upper) }
}

/// Build a [`ResultCell::ConfidenceInterval`] from `Option<(f64, f64)>`.
#[must_use]
pub fn opt_ci_cell(bounds: Option<(f64, f64)>) -> ResultCell {
    match bounds {
        Some((lo, hi)) => ci_cell(lo, hi),
        None => ResultCell::Empty,
    }
}

/// Build a [`ResultCell::PValue`] storing unrounded `raw` probability and formatted strings.
#[must_use]
pub fn p_cell(raw_p: f64, format: PValueFormat) -> ResultCell {
    if !raw_p.is_finite() {
        return ResultCell::Empty;
    }
    let clamped = raw_p.clamp_or_lo(0.0, 1.0);
    ResultCell::PValue { raw: clamped, formatted: format.format_p(clamped), stars: format.stars(clamped).to_owned() }
}

/// Build a [`ResultCell::PValue`] storing unrounded `raw` probability, formatted strings, and
/// significance stars evaluated against the analysis threshold `alpha` (`p <= alpha`).
#[must_use]
pub fn p_cell_at_alpha(raw_p: f64, format: PValueFormat, alpha: f64) -> ResultCell {
    if !raw_p.is_finite() {
        return ResultCell::Empty;
    }
    let clamped = raw_p.clamp_or_lo(0.0, 1.0);
    let stars = if matches!(format, PValueFormat::FourDecimal | PValueFormat::Custom { .. }) {
        curvebook_math::pvalue::p_value_stars_at_alpha(clamped, alpha)
    } else {
        format.stars_at_alpha(clamped, alpha)
    };
    ResultCell::PValue { raw: clamped, formatted: format.format_p(clamped), stars: stars.to_owned() }
}

/// Build a [`ResultCell::PValue`] storing unrounded `raw` probability, formatted strings, and
/// optional significance stars evaluated against `alpha` (`p <= alpha`) when `show_stars` is `true`,
/// or an empty `stars` string when `show_stars` is `false`.
#[must_use]
pub fn p_cell_opt_stars(raw_p: f64, format: PValueFormat, alpha: f64, show_stars: bool) -> ResultCell {
    if !raw_p.is_finite() {
        return ResultCell::Empty;
    }
    if show_stars {
        p_cell_at_alpha(raw_p, format, alpha)
    } else {
        let clamped = raw_p.clamp_or_lo(0.0, 1.0);
        ResultCell::PValue { raw: clamped, formatted: format.format_p(clamped), stars: String::new() }
    }
}

/// Build a [`ResultCell::Text`] from any string-like value.
#[must_use]
pub fn text_cell(text: impl Into<String>) -> ResultCell {
    ResultCell::Text(text.into())
}

/// Build a [`ResultCell::Boolean`].
#[must_use]
pub const fn bool_cell(value: bool) -> ResultCell {
    ResultCell::Boolean(value)
}

/// Fluent multi-column [`ResultTab`] builder that keeps `row_labels` and `rows` synchronized.
#[derive(Debug, Clone)]
pub struct TabBuilder {
    tab: ResultTab,
}

impl TabBuilder {
    /// Start a new [`ResultTab`] with the given `id`, `title`, and semantic [`ResultTabKind`].
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>, kind: ResultTabKind) -> Self {
        Self {
            tab: ResultTab {
                id: id.into(),
                title: title.into(),
                kind,
                column_headers: Vec::new(),
                row_labels: Vec::new(),
                rows: Vec::new(),
                footnotes: Vec::new(),
            },
        }
    }

    /// Set the column headers from an iterator of string-like titles.
    #[must_use]
    pub fn headers<I, S>(mut self, headers: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tab.column_headers = headers.into_iter().map(Into::into).collect();
        self
    }

    /// Append a labeled row of cells (consuming builder form).
    #[must_use]
    pub fn row<I>(mut self, label: impl Into<String>, cells: I) -> Self
    where
        I: IntoIterator<Item = ResultCell>,
    {
        self.push_row(label, cells);
        self
    }

    /// Append a labeled row of cells in place (for conditional or loop-driven construction).
    pub fn push_row<I>(&mut self, label: impl Into<String>, cells: I) -> &mut Self
    where
        I: IntoIterator<Item = ResultCell>,
    {
        self.tab.row_labels.push(label.into());
        self.tab.rows.push(cells.into_iter().collect());
        self
    }

    /// Append multiple `(label, cells)` rows at once.
    #[must_use]
    pub fn rows<I, L, R>(mut self, rows: I) -> Self
    where
        I: IntoIterator<Item = (L, R)>,
        L: Into<String>,
        R: IntoIterator<Item = ResultCell>,
    {
        for (label, cells) in rows {
            self.push_row(label, cells);
        }
        self
    }

    /// Append a single footnote (consuming builder form).
    #[must_use]
    pub fn footnote(mut self, note: impl Into<String>) -> Self {
        self.tab.footnotes.push(note.into());
        self
    }

    /// Append a single footnote in place.
    pub fn push_footnote(&mut self, note: impl Into<String>) -> &mut Self {
        self.tab.footnotes.push(note.into());
        self
    }

    /// Append multiple footnotes at once.
    #[must_use]
    pub fn footnotes<I, S>(mut self, notes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tab.footnotes.extend(notes.into_iter().map(Into::into));
        self
    }

    /// Finish construction and return the built [`ResultTab`].
    #[must_use]
    pub fn build(self) -> ResultTab {
        self.tab
    }
}

/// Fluent single-column key-value [`ResultTab`] builder pairing each row label with its value cell.
#[derive(Debug, Clone)]
pub struct KvTabBuilder {
    tab: ResultTab,
}

impl KvTabBuilder {
    /// Start a single-column key-value [`ResultTab`] with header `value_header`.
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>, kind: ResultTabKind, value_header: impl Into<String>) -> Self {
        Self {
            tab: ResultTab {
                id: id.into(),
                title: title.into(),
                kind,
                column_headers: vec![value_header.into()],
                row_labels: Vec::new(),
                rows: Vec::new(),
                footnotes: Vec::new(),
            },
        }
    }

    /// Append a labeled raw [`ResultCell`] (consuming builder form).
    #[must_use]
    pub fn cell(mut self, label: impl Into<String>, cell: ResultCell) -> Self {
        self.push_cell(label, cell);
        self
    }

    /// Append a labeled raw [`ResultCell`] in place.
    pub fn push_cell(&mut self, label: impl Into<String>, cell: ResultCell) -> &mut Self {
        self.tab.row_labels.push(label.into());
        self.tab.rows.push(vec![cell]);
        self
    }

    /// Append a labeled exact integer cell via [`int_cell`].
    #[must_use]
    pub fn int(mut self, label: impl Into<String>, value: i64) -> Self {
        self.push_int(label, value);
        self
    }

    /// Append a labeled exact integer cell in place via [`int_cell`].
    pub fn push_int(&mut self, label: impl Into<String>, value: i64) -> &mut Self {
        self.push_cell(label, int_cell(value))
    }

    /// Append a labeled exact count cell via [`count_cell`].
    #[must_use]
    pub fn count(mut self, label: impl Into<String>, value: usize) -> Self {
        self.push_count(label, value);
        self
    }

    /// Append a labeled exact count cell in place via [`count_cell`].
    pub fn push_count(&mut self, label: impl Into<String>, value: usize) -> &mut Self {
        self.push_cell(label, count_cell(value))
    }

    /// Append a labeled numeric cell via [`num_cell`].
    #[must_use]
    pub fn num(mut self, label: impl Into<String>, value: f64) -> Self {
        self.push_num(label, value);
        self
    }

    /// Append a labeled numeric cell in place via [`num_cell`].
    pub fn push_num(&mut self, label: impl Into<String>, value: f64) -> &mut Self {
        self.push_cell(label, num_cell(value))
    }

    /// Append a labeled optional numeric cell via [`opt_num_cell`].
    #[must_use]
    pub fn opt_num(mut self, label: impl Into<String>, value: Option<f64>) -> Self {
        self.push_opt_num(label, value);
        self
    }

    /// Append a labeled optional numeric cell in place via [`opt_num_cell`].
    pub fn push_opt_num(&mut self, label: impl Into<String>, value: Option<f64>) -> &mut Self {
        self.push_cell(label, opt_num_cell(value))
    }

    /// Append a labeled *p*-value cell via [`p_cell_at_alpha`].
    #[must_use]
    pub fn p(mut self, label: impl Into<String>, raw_p: f64, format: PValueFormat, alpha: f64) -> Self {
        self.push_p(label, raw_p, format, alpha);
        self
    }

    /// Append a labeled *p*-value cell in place via [`p_cell_at_alpha`].
    pub fn push_p(&mut self, label: impl Into<String>, raw_p: f64, format: PValueFormat, alpha: f64) -> &mut Self {
        self.push_cell(label, p_cell_at_alpha(raw_p, format, alpha))
    }

    /// Append a labeled confidence-interval cell via [`ci_cell`].
    #[must_use]
    pub fn ci(mut self, label: impl Into<String>, lower: f64, upper: f64) -> Self {
        self.push_ci(label, lower, upper);
        self
    }

    /// Append a labeled confidence-interval cell in place via [`ci_cell`].
    pub fn push_ci(&mut self, label: impl Into<String>, lower: f64, upper: f64) -> &mut Self {
        self.push_cell(label, ci_cell(lower, upper))
    }

    /// Append a labeled NaN-guarded confidence-interval cell via [`finite_ci_cell`].
    #[must_use]
    pub fn finite_ci(mut self, label: impl Into<String>, lower: f64, upper: f64) -> Self {
        self.push_finite_ci(label, lower, upper);
        self
    }

    /// Append a labeled NaN-guarded confidence-interval cell in place via [`finite_ci_cell`].
    pub fn push_finite_ci(&mut self, label: impl Into<String>, lower: f64, upper: f64) -> &mut Self {
        self.push_cell(label, finite_ci_cell(lower, upper))
    }

    /// Append a labeled optional confidence-interval cell via [`opt_ci_cell`].
    #[must_use]
    pub fn opt_ci(mut self, label: impl Into<String>, bounds: Option<(f64, f64)>) -> Self {
        self.push_opt_ci(label, bounds);
        self
    }

    /// Append a labeled optional confidence-interval cell in place via [`opt_ci_cell`].
    pub fn push_opt_ci(&mut self, label: impl Into<String>, bounds: Option<(f64, f64)>) -> &mut Self {
        self.push_cell(label, opt_ci_cell(bounds))
    }

    /// Append a labeled text cell via [`text_cell`].
    #[must_use]
    pub fn text(mut self, label: impl Into<String>, value: impl Into<String>) -> Self {
        self.push_text(label, value);
        self
    }

    /// Append a labeled text cell in place via [`text_cell`].
    pub fn push_text(&mut self, label: impl Into<String>, value: impl Into<String>) -> &mut Self {
        self.push_cell(label, text_cell(value))
    }

    /// Append a labeled boolean cell via [`bool_cell`].
    #[must_use]
    pub fn boolean(mut self, label: impl Into<String>, value: bool) -> Self {
        self.push_boolean(label, value);
        self
    }

    /// Append a labeled boolean cell in place via [`bool_cell`].
    pub fn push_boolean(&mut self, label: impl Into<String>, value: bool) -> &mut Self {
        self.push_cell(label, bool_cell(value))
    }

    /// Append a footnote (consuming builder form).
    #[must_use]
    pub fn footnote(mut self, note: impl Into<String>) -> Self {
        self.tab.footnotes.push(note.into());
        self
    }

    /// Append a footnote in place.
    pub fn push_footnote(&mut self, note: impl Into<String>) -> &mut Self {
        self.tab.footnotes.push(note.into());
        self
    }

    /// Finish construction and return the built [`ResultTab`].
    #[must_use]
    pub fn build(self) -> ResultTab {
        self.tab
    }
}

/// Structured refusal returned by [`enforce_summary_mode_matrix`] when an analysis or
/// transform rejects a pre-summarized [`SubcolumnMode`] under [`crate::SUMMARY_MODE_MATRIX`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SummaryModeViolation {
    /// Canonical matrix procedure label (`SummaryModeMatrixRow::label`).
    pub label: &'static str,
    /// Input table archetype (`Column`, `Xy`, or `Grouped`).
    pub table_kind: TableKind,
    /// Pre-summarized subcolumn layout encountered on the input sheet.
    pub mode: SubcolumnMode,
    /// Typed matrix refusal reason.
    pub reason: SummaryModeRefusalReason,
}

impl fmt::Display for SummaryModeViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} does not support {:?} subcolumns on {:?} tables: {}", self.label, self.mode, self.table_kind, self.reason.message())
    }
}

impl std::error::Error for SummaryModeViolation {}

/// Enforce the canonical `curvebook-doc` summary-mode support matrix ([`crate::SUMMARY_MODE_MATRIX`])
/// for an analysis or transform invoked against a `Column`, `Xy`, or `Grouped` [`DataSheet`].
///
/// Leaves incompatible table archetypes (`!kind.is_compatible_with(table_kind)`) to fail with the
/// caller's `IncompatibleTable` error downstream, and returns [`SummaryModeViolation`] for every
/// refused pre-summarized cell.
pub fn enforce_summary_mode_matrix(sheet: &DataSheet, kind: &AnalysisKind) -> Result<(), SummaryModeViolation> {
    let table_kind = sheet.archetype.kind();
    if !kind.is_compatible_with(table_kind) {
        return Ok(());
    }
    let Some(mode) = sheet.archetype.primary_subcolumn_mode() else {
        return Ok(());
    };
    if !mode.is_pre_summarized() {
        return Ok(());
    }
    let Some(row) = summary_mode_row_for_spec(kind, table_kind) else {
        return Ok(());
    };
    let Some(verdict) = row.support_for(mode) else {
        return Ok(());
    };
    match verdict {
        SummaryModeSupport::Supported(_) => Ok(()),
        SummaryModeSupport::Refused(reason) => Err(SummaryModeViolation { label: row.label, table_kind, mode, reason }),
    }
}

/// Return `true` when an unexcluded, non-empty cell in a numeric column contains non-numeric
/// (e.g. `CellValue::Text`) or non-finite content and is ignored by numeric extraction.
#[must_use]
pub fn is_ignored_non_numeric_cell(cell: &Cell) -> bool {
    !cell.excluded && !cell.is_empty() && cell.active_number().is_none()
}

/// Classify one omitted row or observation under its canonical mutually exclusive reason:
/// excluded cell first, then non-numeric cell, then domain-invalid value, then missing value.
pub fn record_omitted_row_reason(accounting: &mut ObservationAccounting, has_excluded: bool, has_non_numeric: bool, has_invalid: bool) {
    if has_excluded {
        accounting.omitted_excluded = accounting.omitted_excluded.saturating_add(1);
    } else if has_non_numeric {
        accounting.omitted_non_numeric = accounting.omitted_non_numeric.saturating_add(1);
    } else if has_invalid {
        accounting.omitted_invalid = accounting.omitted_invalid.saturating_add(1);
    } else {
        accounting.omitted_missing = accounting.omitted_missing.saturating_add(1);
    }
}

/// Construct a [`ChecklistItem`] with an optional structured [`RemediationKind`].
#[must_use]
pub fn checklist_item_with_remediation(
    assumption: impl Into<String>,
    status: ChecklistStatus,
    metric: Option<String>,
    explanation: impl Into<String>,
    remediation: Option<RemediationKind>,
) -> ChecklistItem {
    ChecklistItem { assumption: assumption.into(), status, diagnostic_metric: metric, explanation: explanation.into(), remediation }
}

/// Construct a diagnostic [`ChecklistItem`] with `remediation: None`.
#[must_use]
pub fn checklist_item(
    assumption: impl Into<String>,
    status: ChecklistStatus,
    metric: Option<String>,
    explanation: impl Into<String>,
) -> ChecklistItem {
    checklist_item_with_remediation(assumption, status, metric, explanation, None)
}

/// Append a warning checklist entry and tab footnote when unexcluded non-numeric or non-finite
/// cells were ignored while reading numeric data columns (`R1-X2-08`).
pub fn append_ignored_text_checklist_and_footnote(sheet: &mut ResultSheet, context: &str, details: &[(String, usize)]) {
    let total: usize = details.iter().map(|(_, count)| *count).sum();
    if total == 0 {
        return;
    }
    let summary: String =
        details.iter().filter(|(_, count)| *count > 0).take(6).map(|(label, count)| format!("{label}: {count}")).collect::<Vec<_>>().join(", ");
    let suffix = if details.iter().filter(|(_, c)| *c > 0).count() > 6 { ", ..." } else { "" };
    let msg = format!("Non-numeric values ignored: {total} in {context} ({summary}{suffix}).");
    sheet.checklist.push(checklist_item(
        "Numeric input validation",
        ChecklistStatus::Warn,
        Some(format!("{total} non-numeric cell(s) ignored")),
        msg.clone(),
    ));
    if let Some(tab) = sheet.tabs.first_mut() {
        tab.footnotes.push(msg);
    }
}

fn push_complete_case_omission_checklist(sheet: &mut ResultSheet, omitted: usize, kept: usize, explanation: String) {
    sheet.checklist.push(checklist_item(
        "Complete-case row alignment",
        ChecklistStatus::Info,
        Some(format!("{omitted} row(s) omitted; {kept} retained")),
        explanation.clone(),
    ));
    if let Some(tab) = sheet.tabs.first_mut() {
        tab.footnotes.push(explanation);
    }
}

/// Append an informational checklist entry and tab footnote when complete-case listwise row
/// alignment drops incomplete or excluded rows (`R1-S02-13`).
pub fn append_listwise_filtered_checklist_and_footnote(sheet: &mut ResultSheet, analysis: &str, skipped_rows: usize, kept_rows: usize) {
    if skipped_rows == 0 {
        return;
    }
    let msg = format!(
        "{analysis} uses complete-case listwise alignment and omitted {skipped_rows} incomplete or excluded row(s) ({kept_rows} complete row(s) retained)."
    );
    push_complete_case_omission_checklist(sheet, skipped_rows, kept_rows, msg);
}

/// Append informational complete-case filtering and warning ignored-text checklist entries (plus
/// matching first-tab footnotes) from an [`ObservationAccounting`] record and ignored-cell summary.
pub fn append_observation_accounting_checklist(
    sheet: &mut ResultSheet,
    analysis: &str,
    accounting: &ObservationAccounting,
    ignored_non_numeric: &[(String, usize)],
) {
    let omitted = accounting.rows_omitted();
    if omitted > 0 {
        let kept = accounting.analyzed;
        let msg = format!(
            "{analysis} uses complete-case observation filtering and omitted {omitted} incomplete, excluded, or out-of-range observation(s) ({kept} retained)."
        );
        push_complete_case_omission_checklist(sheet, omitted, kept, msg);
    }
    append_ignored_text_checklist_and_footnote(sheet, analysis, ignored_non_numeric);
}

#[cfg(test)]
mod tests {
    use super::{
        KvTabBuilder, SummaryModeViolation, TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote,
        append_observation_accounting_checklist, bool_cell, ci_cell, count_cell, enforce_summary_mode_matrix, finite_ci_cell, int_cell,
        is_ignored_non_numeric_cell, num_cell, opt_ci_cell, opt_num_cell, p_cell, p_cell_at_alpha, p_cell_opt_stars, record_omitted_row_reason,
        text_cell, u64_count_cell,
    };
    use crate::{
        AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, CiBound, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, ObservationAccounting,
        ObservationAccountingKind, PValueFormat, ResultCell, ResultSheet, ResultTabKind, SheetId, SubcolumnMode, SummaryModeRefusalReason,
        TableArchetype, TableKind,
    };

    #[test]
    fn cell_constructors_handle_finite_nan_inf_and_pvalues() {
        assert_eq!(int_cell(123), ResultCell::Integer(123));
        assert_eq!(int_cell(-5), ResultCell::Integer(-5));
        assert_eq!(count_cell(1234), ResultCell::Integer(1234));
        assert_eq!(u64_count_cell(42), ResultCell::Integer(42));
        assert_eq!(u64_count_cell(u64::MAX), num_cell(u64::MAX as f64));
        assert_eq!(num_cell(2.5), ResultCell::Number { value: 2.5, prefix: None, units: None });
        assert_eq!(num_cell(f64::NAN), ResultCell::Empty);
        assert_eq!(num_cell(f64::INFINITY), ResultCell::Empty);
        assert_eq!(opt_num_cell(Some(1.0)), num_cell(1.0));
        assert_eq!(opt_num_cell(Some(f64::NAN)), ResultCell::Empty);
        assert_eq!(opt_num_cell(None), ResultCell::Empty);

        assert_eq!(ci_cell(1.0, 2.0), ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.0), upper: CiBound::Finite(2.0) });
        assert_eq!(ci_cell(f64::NEG_INFINITY, 2.0), ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.0) });
        assert_eq!(ci_cell(1.0, f64::INFINITY), ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.0), upper: CiBound::Open });
        assert_eq!(ci_cell(f64::NAN, 2.0), ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Finite(2.0) });
        assert_eq!(ci_cell(f64::NAN, f64::INFINITY), ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Open });
        assert_eq!(
            opt_ci_cell(Some((f64::NEG_INFINITY, f64::NAN))),
            ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Unavailable }
        );
        assert_eq!(finite_ci_cell(f64::NAN, 2.0), ResultCell::Empty);
        assert_eq!(finite_ci_cell(f64::NEG_INFINITY, 2.0), ci_cell(f64::NEG_INFINITY, 2.0));
        assert_eq!(opt_ci_cell(None), ResultCell::Empty);

        assert_eq!(p_cell(f64::NAN, PValueFormat::FourDecimal), ResultCell::Empty);
        assert_eq!(
            p_cell_at_alpha(0.03, PValueFormat::FourDecimal, 0.01),
            ResultCell::PValue { raw: 0.03, formatted: String::from("0.0300"), stars: String::from("ns") }
        );
        assert_eq!(
            p_cell_opt_stars(0.002, PValueFormat::FourDecimal, 0.05, false),
            ResultCell::PValue { raw: 0.002, formatted: String::from("0.0020"), stars: String::new() }
        );
        assert_eq!(p_cell_opt_stars(0.002, PValueFormat::FourDecimal, 0.05, true), p_cell_at_alpha(0.002, PValueFormat::FourDecimal, 0.05));
        assert_eq!(p_cell_opt_stars(f64::NAN, PValueFormat::FourDecimal, 0.05, false), ResultCell::Empty);
        assert_eq!(text_cell("ok"), ResultCell::Text(String::from("ok")));
        assert_eq!(bool_cell(true), ResultCell::Boolean(true));
    }

    #[test]
    fn tab_and_kv_builders_produce_exact_result_tabs() {
        let multi = TabBuilder::new("t1", "Table 1", ResultTabKind::AnovaTable)
            .headers(["SS", "df", "P"])
            .row("Treatment", [num_cell(12.0), num_cell(2.0), p_cell(0.004, PValueFormat::FourDecimal)])
            .footnote("Note A")
            .build();
        assert_eq!(multi.id, "t1");
        assert_eq!(multi.column_headers, vec!["SS", "df", "P"]);
        assert_eq!(multi.row_labels, vec!["Treatment"]);
        assert_eq!(multi.rows.len(), 1);
        assert_eq!(multi.rows[0].len(), 3);
        assert_eq!(multi.footnotes, vec!["Note A"]);

        let mut kv = KvTabBuilder::new("kv1", "Summary", ResultTabKind::MainSummary, "Value")
            .num("Mean", 3.5)
            .ci("95% CI", 2.0, 5.0)
            .text("Method", "Student t");
        kv.push_p("P value", 0.02, PValueFormat::FourDecimal, 0.05);
        kv.push_boolean("Significant", true);
        let tab = kv.footnote("Two-tailed").build();
        assert_eq!(tab.column_headers, vec!["Value"]);
        assert_eq!(tab.row_labels, vec!["Mean", "95% CI", "Method", "P value", "Significant"]);
        assert_eq!(tab.rows.len(), 5);
        assert_eq!(tab.footnotes, vec!["Two-tailed"]);
    }

    #[test]
    fn observation_accounting_and_summary_mode_helpers_match_expected_rules() {
        assert!(!is_ignored_non_numeric_cell(&Cell::empty()));
        assert!(!is_ignored_non_numeric_cell(&Cell::number(1.5)));
        assert!(!is_ignored_non_numeric_cell(&Cell::excluded_text("bad")));
        assert!(!is_ignored_non_numeric_cell(&Cell::text("   ")));
        assert!(is_ignored_non_numeric_cell(&Cell::text("NA_text")));

        let mut acc = ObservationAccounting::new(ObservationAccountingKind::Regression, 10);
        record_omitted_row_reason(&mut acc, true, true, true);
        record_omitted_row_reason(&mut acc, false, true, true);
        record_omitted_row_reason(&mut acc, false, false, true);
        record_omitted_row_reason(&mut acc, false, false, false);
        assert_eq!((acc.omitted_excluded, acc.omitted_non_numeric, acc.omitted_invalid, acc.omitted_missing), (1, 1, 1, 1));

        let spec = AnalysisSpec::new(SheetId::new("r1"), SheetId::new("d1"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
        let mut sheet = ResultSheet::new(spec).unwrap();
        sheet.tabs.push(TabBuilder::new("t", "T", ResultTabKind::MainSummary).build());
        append_listwise_filtered_checklist_and_footnote(&mut sheet, "Paired t", 2, 5);
        append_observation_accounting_checklist(&mut sheet, "Linear regression", &acc, &[(String::from("Y"), 3)]);
        append_ignored_text_checklist_and_footnote(&mut sheet, "Extra", &[]);
        assert_eq!(sheet.checklist.len(), 3);
        assert_eq!(sheet.checklist[0].status, ChecklistStatus::Info);
        assert_eq!(sheet.checklist[2].status, ChecklistStatus::Warn);
        assert_eq!(sheet.tabs[0].footnotes.len(), 3);

        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap();
        let mut ds = DataSheet::new(SheetId::new("d1"), "D", TableArchetype::Column(col)).unwrap();
        if let TableArchetype::Column(t) = &mut ds.archetype {
            t.subcolumn_mode = SubcolumnMode::MeanSdN;
        }
        let norm_kind = AnalysisKind::DescriptiveStats(DescriptiveSpec { normality_only: true, ..DescriptiveSpec::default() });
        let err = enforce_summary_mode_matrix(&ds, &norm_kind).unwrap_err();
        assert_eq!(
            err,
            SummaryModeViolation {
                label: "Normality test",
                table_kind: TableKind::Column,
                mode: SubcolumnMode::MeanSdN,
                reason: SummaryModeRefusalReason::RequiresRawReplicates,
            }
        );
    }
}

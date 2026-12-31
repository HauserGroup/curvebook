//! Uncertainty-driven display rounding for [`ResultTab`] estimates, standard errors, and
//! confidence intervals (`SP1.6`, Cole 2015).
//!
//! All helpers in this module affect **display formatting only**; stored [`ResultCell`] values,
//! raw clipboard copy, and CSV/XLSX/JSON exports retain full `f64` precision.
//!
//! Reference:
//! - Cole, T. J. (2015). Too many digits: the presentation of numerical data.
//!   *Archives of Disease in Childhood*, 100(7), 608–609. `doi:10.1136/archdischild-2014-307149`.

use super::{CiBound, ResultCell, ResultTab};

pub use curvebook_math::{format_estimate_with_se, format_with_decimal_places, se_decimal_places};

/// Format a confidence interval's `(lower, upper)` bounds to match the decimal places of a paired
/// standard error `se` (2 significant digits on `se`, Cole 2015), falling back to 3 significant
/// digits when `se` is unavailable, zero, non-finite, or outside the fixed-decimal range.
///
/// Open/non-finite finite bounds format as `"unbounded"` and unavailable bounds as `"Unavailable"`.
#[must_use]
pub fn format_ci_bounds_with_se(lower: CiBound, upper: CiBound, se: Option<f64>) -> (String, String) {
    let decimals = se.and_then(se_decimal_places);
    (format_ci_bound_with_decimals(lower, decimals), format_ci_bound_with_decimals(upper, decimals))
}

fn format_ci_bound_with_decimals(bound: CiBound, decimals: Option<usize>) -> String {
    match bound {
        CiBound::Finite(v) if v.is_finite() => match decimals {
            Some(d) => format_with_decimal_places(v, d),
            None => curvebook_math::format_significant_digits(v, 3),
        },
        CiBound::Finite(_) | CiBound::Open => String::from("unbounded"),
        CiBound::Unavailable => String::from("Unavailable"),
    }
}

/// Magnitude threshold below which IEEE-754 floating-point noise in fixed-decimal diagnostic
/// columns (`Dependency`, `Hougaard |g1|`) snaps to exact `0.0000` for display.
const DIAGNOSTIC_FIXED_DECIMALS: usize = 4;

/// Magnitude threshold at or above which `Hougaard |g1|` switches from fixed 4-decimal display
/// to scientific notation.
const HOUGAARD_SCI_NOTATION_THRESHOLD: f64 = 1e6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiagnosticFixedKind {
    /// Parameter collinearity dependency in `[0, 1]`: always 4 fixed decimals (`0.0000`–`1.0000`).
    Dependency,
    /// Hougaard nonlinearity skewness `|g1|`: 4 fixed decimals for `|v| < 1e6`, scientific notation otherwise.
    HougaardG1,
}

fn classify_diagnostic_fixed_label(label: &str) -> Option<DiagnosticFixedKind> {
    let lower = label.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower == "dependency"
        || lower == "parameter dependency"
        || lower.starts_with("dependency ")
        || lower.starts_with("dependency(")
        || lower.starts_with("dependency[")
    {
        Some(DiagnosticFixedKind::Dependency)
    } else if lower.contains("hougaard") || lower.contains("|g1|") {
        Some(DiagnosticFixedKind::HougaardG1)
    } else {
        None
    }
}

fn diagnostic_cell_decimals(kind: DiagnosticFixedKind, value: f64) -> Option<usize> {
    if !value.is_finite() {
        return None;
    }
    match kind {
        DiagnosticFixedKind::Dependency => Some(DIAGNOSTIC_FIXED_DECIMALS),
        DiagnosticFixedKind::HougaardG1 => (value.abs() < HOUGAARD_SCI_NOTATION_THRESHOLD).then_some(DIAGNOSTIC_FIXED_DECIMALS),
    }
}

/// Precomputed per-cell SE-driven and diagnostic fixed-decimal map for a [`ResultTab`].
///
/// Pairs standard error cells (in either multi-column parameter/comparison tables or key-value
/// summary tables) with their corresponding estimate and confidence-interval cells so display
/// formatters round the SE to 2 significant digits and match both the estimate and CI bounds to
/// that exact decimal precision (`SP1.6`, Cole 2015). Also assigns uniform 4-decimal display
/// precision to `Dependency` and `Hougaard |g1|` (`|v| < 1e6`) diagnostic cells so columns do not
/// mix stripped trailing zeros or near-zero scientific-notation noise (`R10.65`).
#[derive(Debug, Clone, Default)]
pub struct ResultTabSeContext {
    /// Number of columns per row in the flat [`Self::decimals`] buffer.
    num_cols: usize,
    /// Row-major flat `decimals[row * num_cols + col]` when a cell is paired with a valid SE or
    /// belongs to a fixed-decimal diagnostic column/row; empty when none apply.
    decimals: Vec<Option<usize>>,
}

impl ResultTabSeContext {
    /// Inspect `tab`'s column headers and row labels to pair estimates, SEs, CIs, and fixed-decimal
    /// diagnostic columns (`Dependency`, `Hougaard |g1|`).
    #[must_use]
    pub fn from_tab(tab: &ResultTab) -> Self {
        let num_rows = tab.rows.len();
        let num_cols = tab.column_headers.len().max(tab.rows.iter().map(Vec::len).max().unwrap_or(0));
        if num_rows == 0 || num_cols == 0 {
            return Self::default();
        }

        let has_kv_se = tab.row_labels.iter().any(|lbl| classify_kv_se_row(lbl).is_some());
        // Multi-column SE pairing only applies to tables whose column headers are CurveBook-authored
        // statistical columns, never to tables whose column headers carry user data-column titles
        // (such as Descriptive Statistics where a user column named "Se" sits next to "Calcium").
        let allow_multi_col_se = !has_kv_se && !is_user_column_summary_tab(tab);
        let se_cols: Vec<usize> = if allow_multi_col_se {
            let candidates: Vec<usize> = tab.column_headers.iter().enumerate().filter_map(|(idx, h)| is_se_header(h).then_some(idx)).collect();
            let has_statistical_companion = tab.column_headers.iter().enumerate().any(|(idx, h)| {
                !candidates.contains(&idx) && (is_se_paired_column_header(h) || is_excluded_diagnostic_label(&h.trim().to_ascii_lowercase()))
            });
            if has_statistical_companion { candidates } else { Vec::new() }
        } else {
            Vec::new()
        };
        // Only the fitted-parameters table has these diagnostics. Other tabs can carry the user's
        // own column titles, which may contain the same words.
        let is_parameter_table = tab.column_headers.first().is_some_and(|h| h == "Best-fit value");
        let diagnostic_label = |label: &str| if is_parameter_table { classify_diagnostic_fixed_label(label) } else { None };
        let diag_cols: Vec<(usize, DiagnosticFixedKind)> =
            tab.column_headers.iter().enumerate().filter_map(|(idx, h)| diagnostic_label(h).map(|k| (idx, k))).collect();

        let diag_rows: Vec<(usize, DiagnosticFixedKind)> =
            tab.row_labels.iter().enumerate().filter_map(|(idx, lbl)| diagnostic_label(lbl).map(|k| (idx, k))).collect();

        if se_cols.is_empty() && !has_kv_se && diag_cols.is_empty() && diag_rows.is_empty() {
            return Self::default();
        }

        let Some(total_cells) = num_rows.checked_mul(num_cols).filter(|&n| n <= crate::error::MAX_RESULT_TAB_CELLS) else {
            return Self::default();
        };
        let mut decimals = vec![None; total_cells];

        // 1. Multi-column layout: pair SE columns with estimate and CI columns in the same row.
        if !se_cols.is_empty() {
            let col_se_source: Vec<Option<usize>> = (0..num_cols)
                .map(|c_idx| {
                    let header = tab.column_headers.get(c_idx).map_or("", String::as_str);
                    if is_se_header(header) {
                        Some(c_idx)
                    } else if is_se_paired_column_header(header) {
                        let target_is_log = is_log_scale_header(header);
                        let compatible: Vec<usize> = se_cols
                            .iter()
                            .copied()
                            .filter(|&sc| {
                                let se_hdr = tab.column_headers.get(sc).map_or("", String::as_str);
                                !is_log_scale_header(se_hdr) || target_is_log
                            })
                            .collect();
                        nearest_se_col(c_idx, &compatible)
                    } else {
                        None
                    }
                })
                .collect();

            for (r_idx, row) in tab.rows.iter().enumerate() {
                let row_offset = r_idx * num_cols;
                for (c_idx, se_col_opt) in col_se_source.iter().enumerate() {
                    let Some(se_col) = *se_col_opt else {
                        continue;
                    };
                    if let Some(ResultCell::Number { value, .. }) = row.get(se_col)
                        && let Some(d) = se_decimal_places(*value)
                        && let Some(slot) = decimals.get_mut(row_offset + c_idx)
                    {
                        *slot = Some(d);
                    }
                }
            }
        }

        // 2. Key-value layout: pair SE rows with their corresponding estimate and CI rows per column.
        if has_kv_se {
            apply_kv_se_pairing(tab, num_cols, &mut decimals);
        }

        // 3. Multi-column diagnostic fixed-decimal formatting (`Dependency`, `Hougaard |g1|`).
        for &(c_idx, kind) in &diag_cols {
            for (r_idx, row) in tab.rows.iter().enumerate() {
                if let Some(ResultCell::Number { value, .. }) = row.get(c_idx)
                    && let Some(d) = diagnostic_cell_decimals(kind, *value)
                    && let Some(slot) = decimals.get_mut(r_idx * num_cols + c_idx)
                    && slot.is_none()
                {
                    *slot = Some(d);
                }
            }
        }

        // 4. Key-value diagnostic fixed-decimal formatting (`Dependency`, `Hougaard |g1|`).
        for &(r_idx, kind) in &diag_rows {
            let Some(row) = tab.rows.get(r_idx) else {
                continue;
            };
            let row_offset = r_idx * num_cols;
            for (c_idx, cell) in row.iter().enumerate() {
                if let ResultCell::Number { value, .. } = cell
                    && let Some(d) = diagnostic_cell_decimals(kind, *value)
                    && let Some(slot) = decimals.get_mut(row_offset + c_idx)
                    && slot.is_none()
                {
                    *slot = Some(d);
                }
            }
        }

        Self { num_cols, decimals }
    }

    /// Return the SE-derived decimal places for `(row, col)` if that cell is paired with a valid SE.
    #[must_use]
    pub fn decimals_for_cell(&self, row: usize, col: usize) -> Option<usize> {
        if col >= self.num_cols {
            return None;
        }
        row.checked_mul(self.num_cols).and_then(|offset| self.decimals.get(offset + col)).copied().flatten()
    }
}

fn nearest_se_col(col: usize, se_cols: &[usize]) -> Option<usize> {
    if se_cols.len() == 1 {
        return se_cols.first().copied();
    }
    se_cols.iter().copied().min_by_key(|&se_c| se_c.abs_diff(col))
}

fn is_log_scale_header(header: &str) -> bool {
    let lower = header.trim().to_ascii_lowercase();
    has_ascii_word(&lower, "log") || has_ascii_word(&lower, "ln") || has_ascii_word(&lower, "log2") || has_ascii_word(&lower, "log10")
}

fn is_se_header(header: &str) -> bool {
    let lower = header.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    lower == "se"
        || lower == "sem"
        || lower == "std. error"
        || lower == "std error"
        || lower == "standard error"
        || lower.starts_with("se ")
        || lower.starts_with("se(")
        || lower.starts_with("se of ")
        || lower.starts_with("std. error")
        || lower.starts_with("std error")
        || lower.starts_with("standard error")
        || lower.starts_with("sem ")
        || lower.starts_with("sem(")
        || lower.ends_with(" se")
        || lower.ends_with(" sem")
}

fn has_ascii_word(haystack: &str, word: &str) -> bool {
    let bytes = haystack.as_bytes();
    let wlen = word.len();
    if wlen == 0 || bytes.len() < wlen {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = haystack.get(start..).and_then(|s| s.find(word)) {
        let pos = start + rel;
        let left_ok = pos == 0 || !bytes.get(pos - 1).is_some_and(u8::is_ascii_alphanumeric);
        let right_ok = pos + wlen == bytes.len() || !bytes.get(pos + wlen).is_some_and(u8::is_ascii_alphanumeric);
        if left_ok && right_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

fn is_user_column_summary_tab(tab: &ResultTab) -> bool {
    tab.row_labels.iter().any(|lbl| {
        let lower = lbl.trim().to_ascii_lowercase();
        matches!(
            lower.as_str(),
            "number of values" | "excluded values" | "minimum" | "maximum" | "25% percentile" | "75% percentile" | "std. deviation"
        )
    })
}

fn is_se_paired_column_header(header: &str) -> bool {
    let lower = header.trim().to_ascii_lowercase();
    if lower.is_empty() || is_excluded_diagnostic_label(&lower) {
        return false;
    }
    has_ascii_word(&lower, "ci")
        || lower.contains("confidence interval")
        || lower.contains("best-fit")
        || lower.contains("estimate")
        || lower.contains("diff")
        || lower.contains("mean")
        || lower.contains("median")
        || lower.contains("slope")
        || lower.contains("intercept")
        || lower.contains("coeff")
        || lower.contains("beta")
        || lower.contains("hazard ratio")
        || lower.contains("log(hr)")
        || lower.contains("odds ratio")
        || lower.contains("risk ratio")
        || lower.contains("rate ratio")
        || lower == "value"
        || lower == "effect"
}

fn is_excluded_diagnostic_label(lower: &str) -> bool {
    lower == "t"
        || lower == "f"
        || lower == "z"
        || lower == "q"
        || lower == "n"
        || lower == "df"
        || lower == "sd"
        || lower == "cv"
        || lower.starts_with("t ")
        || lower.starts_with("t-")
        || lower.starts_with("t ratio")
        || lower.starts_with("f ")
        || lower.starts_with("z ")
        || lower.starts_with("p ")
        || lower.starts_with("p-")
        || lower.starts_with("p value")
        || lower.starts_with("adjusted p")
        || lower.starts_with("q value")
        || lower.starts_with("df ")
        || lower.contains("r²")
        || lower.contains("r^2")
        || lower.contains("r squared")
        || lower.contains("aicc")
        || lower.contains("bic")
        || lower.contains("vif")
        || lower.contains("dependency")
        || lower.contains("hougaard")
        || lower.contains("|g1|")
        || lower.contains("sy.x")
        || lower.contains("std. dev")
        || lower.contains("standard dev")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KvSeGroup {
    Difference,
    Mean,
    Slope,
    Intercept,
    Generic,
}

fn classify_kv_se_row(label: &str) -> Option<KvSeGroup> {
    classify_kv_se_row_lower(&label.trim().to_ascii_lowercase())
}

fn classify_kv_se_row_lower(lower: &str) -> Option<KvSeGroup> {
    if lower.is_empty() {
        return None;
    }
    if lower.contains("se of diff")
        || lower.contains("std. error of diff")
        || lower.contains("standard error of diff")
        || lower.contains("se of mean diff")
    {
        return Some(KvSeGroup::Difference);
    }
    if lower == "sem"
        || lower.contains("std. error of mean")
        || lower.contains("standard error of mean")
        || lower.contains("se of mean")
        || lower.contains("sem of ")
    {
        return Some(KvSeGroup::Mean);
    }
    if lower.contains("se of slope") || lower.contains("std. error of slope") {
        return Some(KvSeGroup::Slope);
    }
    if lower.contains("se of intercept") || lower.contains("std. error of intercept") {
        return Some(KvSeGroup::Intercept);
    }
    if lower == "se" || lower == "std. error" || lower == "standard error" || lower == "se of estimate" {
        return Some(KvSeGroup::Generic);
    }
    None
}

fn is_effect_size_ci_label(lower: &str) -> bool {
    lower.contains("cohen")
        || lower.contains("hedges")
        || lower.contains("glass")
        || lower.contains("cliff")
        || lower.contains("rank-biserial")
        || lower.contains("eta")
        || lower.contains("omega")
        || lower.contains("r²")
        || lower.contains("r^2")
}

fn kv_row_matches_group_lower(lower: &str, group: KvSeGroup) -> bool {
    if lower.is_empty() || is_excluded_diagnostic_label(lower) {
        return false;
    }
    match group {
        KvSeGroup::Difference => {
            if is_effect_size_ci_label(lower) {
                return false;
            }
            lower.contains("difference") || lower.contains("discrepancy") || lower.contains("confidence interval") || lower.contains("% ci")
        }
        KvSeGroup::Mean => {
            if is_effect_size_ci_label(lower) || lower.contains("difference") {
                return false;
            }
            lower == "mean"
                || lower == "actual mean"
                || lower == "sample mean"
                || lower.contains("ci of mean")
                || lower.contains("confidence interval of mean")
                || lower.starts_with("lower ") && lower.contains("ci")
                || lower.starts_with("upper ") && lower.contains("ci")
        }
        KvSeGroup::Slope => lower == "slope" || lower.contains("slope") && (lower.contains("ci") || lower.contains("confidence")),
        KvSeGroup::Intercept => lower == "intercept" || lower.contains("intercept") && (lower.contains("ci") || lower.contains("confidence")),
        KvSeGroup::Generic => {
            if is_effect_size_ci_label(lower) {
                return false;
            }
            lower == "estimate" || lower == "best-fit value" || lower == "value" || lower.contains("confidence interval") || lower.contains("% ci")
        }
    }
}

fn apply_kv_se_pairing(tab: &ResultTab, num_cols: usize, decimals: &mut [Option<usize>]) {
    let lower_labels: Vec<String> = tab.row_labels.iter().map(|lbl| lbl.trim().to_ascii_lowercase()).collect();
    let se_rows: Vec<(usize, Vec<usize>)> = lower_labels
        .iter()
        .enumerate()
        .filter_map(|(se_row_idx, lower)| {
            let group = classify_kv_se_row_lower(lower)?;
            let matched: Vec<usize> = lower_labels
                .iter()
                .enumerate()
                .filter_map(|(r_idx, r_lower)| (r_idx != se_row_idx && kv_row_matches_group_lower(r_lower, group)).then_some(r_idx))
                .collect();
            Some((se_row_idx, matched))
        })
        .collect();

    for (se_row_idx, matched_rows) in &se_rows {
        let Some(se_row) = tab.rows.get(*se_row_idx) else {
            continue;
        };
        let se_row_offset = *se_row_idx * num_cols;
        for c_idx in 0..num_cols {
            let Some(ResultCell::Number { value, .. }) = se_row.get(c_idx) else {
                continue;
            };
            let Some(d) = se_decimal_places(*value) else {
                continue;
            };
            if let Some(slot) = decimals.get_mut(se_row_offset + c_idx) {
                *slot = Some(d);
            }
            for &r_idx in matched_rows {
                if let Some(offset) = r_idx.checked_mul(num_cols)
                    && let Some(slot) = decimals.get_mut(offset + c_idx)
                    && slot.is_none()
                {
                    *slot = Some(d);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ResultTabKind;

    #[test]
    fn multi_column_tab_pairs_estimate_se_and_ci_while_skipping_diagnostics() {
        let tab = ResultTab {
            id: String::from("params"),
            title: String::from("Best-Fit Values"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![
                String::from("Best-fit value"),
                String::from("Std. Error"),
                String::from("95% CI"),
                String::from("t ratio"),
                String::from("P value"),
            ],
            row_labels: vec![String::from("Slope"), String::from("Intercept")],
            rows: vec![
                vec![
                    ResultCell::Number { value: 1.23456, prefix: None, units: None },
                    ResultCell::Number { value: 0.0341, prefix: None, units: None },
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.1672), upper: CiBound::Finite(1.3019) },
                    ResultCell::Number { value: 36.2041, prefix: None, units: None },
                    ResultCell::PValue { raw: 0.000_01, formatted: String::from("< 0.0001"), stars: String::new() },
                ],
                vec![
                    ResultCell::Number { value: 42.6789, prefix: None, units: None },
                    ResultCell::Number { value: 2.34, prefix: None, units: None },
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(38.09), upper: CiBound::Finite(47.27) },
                    ResultCell::Number { value: 18.2388, prefix: None, units: None },
                    ResultCell::PValue { raw: 0.000_01, formatted: String::from("< 0.0001"), stars: String::new() },
                ],
            ],
            footnotes: Vec::new(),
        };

        let ctx = ResultTabSeContext::from_tab(&tab);
        // Row 0: SE = 0.0341 -> 3 decimal places for estimate, SE, and CI; None for t ratio and P value.
        assert_eq!(ctx.decimals_for_cell(0, 0), Some(3));
        assert_eq!(ctx.decimals_for_cell(0, 1), Some(3));
        assert_eq!(ctx.decimals_for_cell(0, 2), Some(3));
        assert_eq!(ctx.decimals_for_cell(0, 3), None);
        assert_eq!(ctx.decimals_for_cell(0, 4), None);

        // Row 1: SE = 2.34 -> 1 decimal place for estimate, SE, and CI.
        assert_eq!(ctx.decimals_for_cell(1, 0), Some(1));
        assert_eq!(ctx.decimals_for_cell(1, 1), Some(1));
        assert_eq!(ctx.decimals_for_cell(1, 2), Some(1));
        assert_eq!(ctx.decimals_for_cell(1, 3), None);
    }

    #[test]
    fn kv_tab_pairs_difference_se_and_ci_without_affecting_effect_size_ci() {
        let tab = ResultTab {
            id: String::from("summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Value")],
            row_labels: vec![
                String::from("Difference between means"),
                String::from("SE of difference"),
                String::from("95% confidence interval"),
                String::from("Cohen's d_s"),
                String::from("95% CI of Cohen's d_s"),
                String::from("t"),
            ],
            rows: vec![
                vec![ResultCell::Number { value: 4.5678, prefix: None, units: None }],
                vec![ResultCell::Number { value: 0.4321, prefix: None, units: None }],
                vec![ResultCell::ConfidenceInterval { lower: CiBound::Finite(3.691), upper: CiBound::Finite(5.444) }],
                vec![ResultCell::Number { value: 1.8234, prefix: None, units: None }],
                vec![ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.912), upper: CiBound::Finite(2.734) }],
                vec![ResultCell::Number { value: 10.571, prefix: None, units: None }],
            ],
            footnotes: Vec::new(),
        };

        let ctx = ResultTabSeContext::from_tab(&tab);
        // SE = 0.4321 -> 2 decimal places for difference, SE, and its 95% CI.
        assert_eq!(ctx.decimals_for_cell(0, 0), Some(2));
        assert_eq!(ctx.decimals_for_cell(1, 0), Some(2));
        assert_eq!(ctx.decimals_for_cell(2, 0), Some(2));
        // Effect size, effect size CI, and t-statistic are not paired with SE of difference.
        assert_eq!(ctx.decimals_for_cell(3, 0), None);
        assert_eq!(ctx.decimals_for_cell(4, 0), None);
        assert_eq!(ctx.decimals_for_cell(5, 0), None);
    }

    #[test]
    fn format_ci_bounds_with_se_matches_se_decimals_and_handles_open_unavailable() {
        let (lo, hi) = format_ci_bounds_with_se(CiBound::Finite(1.1672), CiBound::Finite(1.3019), Some(0.0341));
        assert_eq!(lo, "1.167");
        assert_eq!(hi, "1.302");

        let (lo_fb, hi_fb) = format_ci_bounds_with_se(CiBound::Finite(12.3456), CiBound::Finite(18.7654), None);
        assert_eq!(lo_fb, "12.3");
        assert_eq!(hi_fb, "18.8");

        let (lo_open, hi_unavail) = format_ci_bounds_with_se(CiBound::Open, CiBound::Unavailable, Some(0.1));
        assert_eq!(lo_open, "unbounded");
        assert_eq!(hi_unavail, "Unavailable");
    }

    #[test]
    fn wide_kv_tab_pairs_each_column_independently_in_flat_buffer() {
        let tab = ResultTab {
            id: String::from("wide-kv"),
            title: String::from("Wide KV"),
            kind: ResultTabKind::DescriptiveSummary,
            column_headers: vec![String::from("Col A"), String::from("Col B")],
            row_labels: vec![String::from("Mean"), String::from("SEM"), String::from("95% CI of mean")],
            rows: vec![
                vec![
                    ResultCell::Number { value: 1.2345, prefix: None, units: None },
                    ResultCell::Number { value: 12.345, prefix: None, units: None },
                ],
                vec![ResultCell::Number { value: 0.023, prefix: None, units: None }, ResultCell::Number { value: 1.45, prefix: None, units: None }],
                vec![
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.18), upper: CiBound::Finite(1.28) },
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(9.5), upper: CiBound::Finite(15.2) },
                ],
            ],
            footnotes: Vec::new(),
        };
        let ctx = ResultTabSeContext::from_tab(&tab);
        for r in 0..3 {
            assert_eq!(ctx.decimals_for_cell(r, 0), Some(3));
            assert_eq!(ctx.decimals_for_cell(r, 1), Some(1));
        }
        assert_eq!(ctx.decimals_for_cell(0, 2), None);
        assert_eq!(ctx.decimals_for_cell(3, 0), None);
    }

    #[test]
    fn diagnostic_columns_dependency_and_hougaard_get_fixed_four_decimals_and_sci_fallback() {
        let tab = ResultTab {
            id: String::from("params"),
            title: String::from("Best-fit values"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![
                String::from("Best-fit value"),
                String::from("Std. Error"),
                String::from("Dependency"),
                String::from("Hougaard |g1|"),
            ],
            row_labels: vec![String::from("Top"), String::from("Bottom"), String::from("LogIC50"), String::from("HillSlope")],
            rows: vec![
                vec![
                    ResultCell::Number { value: 100.2, prefix: None, units: None },
                    ResultCell::Number { value: 2.34, prefix: None, units: None },
                    ResultCell::Number { value: 0.0, prefix: None, units: None },
                    ResultCell::Number { value: 1.649, prefix: None, units: None },
                ],
                vec![
                    ResultCell::Number { value: 5.12, prefix: None, units: None },
                    ResultCell::Number { value: 0.45, prefix: None, units: None },
                    ResultCell::Number { value: 4.441e-16, prefix: None, units: None },
                    ResultCell::Number { value: 1.6019, prefix: None, units: None },
                ],
                vec![
                    ResultCell::Number { value: -6.5, prefix: None, units: None },
                    ResultCell::Number { value: 0.12, prefix: None, units: None },
                    ResultCell::Number { value: 0.9942, prefix: None, units: None },
                    ResultCell::Number { value: 1.5e6, prefix: None, units: None },
                ],
                vec![
                    ResultCell::Number { value: 1.0, prefix: None, units: None },
                    ResultCell::Empty,
                    ResultCell::Number { value: 1.0, prefix: None, units: None },
                    ResultCell::Number { value: 1e6, prefix: None, units: None },
                ],
            ],
            footnotes: Vec::new(),
        };

        let ctx = ResultTabSeContext::from_tab(&tab);
        // SE-paired estimates/SEs still follow SE precision (1, 2, 2, None).
        assert_eq!(ctx.decimals_for_cell(0, 0), Some(1));
        assert_eq!(ctx.decimals_for_cell(1, 0), Some(2));
        assert_eq!(ctx.decimals_for_cell(2, 0), Some(2));
        assert_eq!(ctx.decimals_for_cell(3, 0), None);
        // Dependency always gets 4 fixed decimals regardless of SE precision or near-zero noise.
        for r in 0..4 {
            assert_eq!(ctx.decimals_for_cell(r, 2), Some(4), "Dependency row {r}");
        }
        // Hougaard |g1| gets 4 fixed decimals for |v| < 1e6, and None (scientific notation fallback) for >= 1e6.
        assert_eq!(ctx.decimals_for_cell(0, 3), Some(4));
        assert_eq!(ctx.decimals_for_cell(1, 3), Some(4));
        assert_eq!(ctx.decimals_for_cell(2, 3), None);
        assert_eq!(ctx.decimals_for_cell(3, 3), None);
    }

    #[test]
    fn user_columns_named_like_fit_diagnostics_keep_their_own_precision() {
        let small = ResultCell::Number { value: 3.2e-5, prefix: None, units: None };
        let tab = ResultTab {
            id: String::from("descriptive"),
            title: String::from("Descriptive statistics"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Dependency score"), String::from("Control")],
            row_labels: vec![String::from("Mean"), String::from("Hougaard cohort")],
            rows: vec![vec![small.clone(), small.clone()], vec![small.clone(), small]],
            footnotes: Vec::new(),
        };
        let ctx = ResultTabSeContext::from_tab(&tab);
        for (row, col) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            assert_eq!(ctx.decimals_for_cell(row, col), None, "cell ({row}, {col})");
        }
    }

    #[test]
    fn diagnostic_columns_work_without_se_column_present() {
        let tab = ResultTab {
            id: String::from("params-no-se"),
            title: String::from("Best-fit values"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Best-fit value"), String::from("Dependency"), String::from("Hougaard |g1|")],
            row_labels: vec![String::from("LogIC50")],
            rows: vec![vec![
                ResultCell::Number { value: -6.5, prefix: None, units: None },
                ResultCell::Number { value: 4.441e-16, prefix: None, units: None },
                ResultCell::Number { value: 0.12, prefix: None, units: None },
            ]],
            footnotes: Vec::new(),
        };

        let ctx = ResultTabSeContext::from_tab(&tab);
        assert_eq!(ctx.decimals_for_cell(0, 0), None);
        assert_eq!(ctx.decimals_for_cell(0, 1), Some(4));
        assert_eq!(ctx.decimals_for_cell(0, 2), Some(4));
    }

    #[test]
    fn user_column_titled_se_does_not_drive_rounding_of_calcium_or_other_columns() {
        // CB-1707: Descriptive statistics of user columns "Se" (mean 118.36) and "Calcium" (mean 2.354).
        let tab = ResultTab {
            id: String::from("desc-summary"),
            title: String::from("Descriptive Statistics"),
            kind: ResultTabKind::DescriptiveSummary,
            column_headers: vec![String::from("Se"), String::from("Calcium")],
            row_labels: vec![
                String::from("Number of values"),
                String::from("Minimum"),
                String::from("Median"),
                String::from("Maximum"),
                String::from("Mean"),
                String::from("Std. Error of Mean"),
            ],
            rows: vec![
                vec![ResultCell::Number { value: 5.0, prefix: None, units: None }, ResultCell::Number { value: 5.0, prefix: None, units: None }],
                vec![ResultCell::Number { value: 110.0, prefix: None, units: None }, ResultCell::Number { value: 2.1, prefix: None, units: None }],
                vec![ResultCell::Number { value: 118.0, prefix: None, units: None }, ResultCell::Number { value: 2.35, prefix: None, units: None }],
                vec![ResultCell::Number { value: 125.0, prefix: None, units: None }, ResultCell::Number { value: 2.6, prefix: None, units: None }],
                vec![ResultCell::Number { value: 118.36, prefix: None, units: None }, ResultCell::Number { value: 2.354, prefix: None, units: None }],
                vec![ResultCell::Number { value: 2.45, prefix: None, units: None }, ResultCell::Number { value: 0.042, prefix: None, units: None }],
            ],
            footnotes: Vec::new(),
        };
        let ctx = ResultTabSeContext::from_tab(&tab);
        // Minimum, Median, Maximum of Calcium must NOT be rounded by column "Se".
        assert_eq!(ctx.decimals_for_cell(1, 1), None);
        assert_eq!(ctx.decimals_for_cell(2, 1), None);
        assert_eq!(ctx.decimals_for_cell(3, 1), None);
        // Mean and SEM of Calcium pair with Calcium's own SEM (0.042 -> 3 decimals), not Se's value (118.36 -> 0).
        assert_eq!(ctx.decimals_for_cell(4, 1), Some(3));
        assert_eq!(ctx.decimals_for_cell(5, 1), Some(3));

        // Even with SEM row omitted and a user column named "Mean", user-column summary tables do not trigger column-SE pairing.
        let tab_no_sem = ResultTab {
            id: String::from("desc-summary"),
            title: String::from("Descriptive Statistics"),
            kind: ResultTabKind::DescriptiveSummary,
            column_headers: vec![String::from("Se"), String::from("Mean")],
            row_labels: vec![String::from("Number of values"), String::from("Minimum"), String::from("Median")],
            rows: vec![
                vec![ResultCell::Number { value: 5.0, prefix: None, units: None }, ResultCell::Number { value: 5.0, prefix: None, units: None }],
                vec![ResultCell::Number { value: 110.0, prefix: None, units: None }, ResultCell::Number { value: 2.1, prefix: None, units: None }],
                vec![ResultCell::Number { value: 118.0, prefix: None, units: None }, ResultCell::Number { value: 2.35, prefix: None, units: None }],
            ],
            footnotes: Vec::new(),
        };
        let ctx_no_sem = ResultTabSeContext::from_tab(&tab_no_sem);
        for r in 0..3 {
            assert_eq!(ctx_no_sem.decimals_for_cell(r, 0), None);
            assert_eq!(ctx_no_sem.decimals_for_cell(r, 1), None);
        }
        assert!(!is_se_paired_column_header("Calcium"));
        assert!(is_se_paired_column_header("95% CI"));
    }

    #[test]
    fn log_scale_se_never_pairs_with_original_scale_geometric_columns() {
        let tab = ResultTab {
            id: String::from("multiple-row-comparisons"),
            title: String::from("Multiple Row-Wise Comparisons"),
            kind: ResultTabKind::MultipleComparisons,
            column_headers: vec![
                String::from("Geo. Mean (Control)"),
                String::from("Geo. Mean (Treated)"),
                String::from("Geo. Mean Ratio (Control / Treated)"),
                String::from("95% Marginal CI of Ratio"),
                String::from("Log Difference (ln Control - ln Treated)"),
                String::from("log2 Fold Change"),
                String::from("SE of log difference"),
            ],
            row_labels: vec![String::from("GeneA")],
            rows: vec![vec![
                ResultCell::Number { value: 0.0042, prefix: None, units: None },
                ResultCell::Number { value: 0.0019, prefix: None, units: None },
                ResultCell::Number { value: 0.0085, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: crate::CiBound::Finite(0.0031), upper: crate::CiBound::Finite(0.0234) },
                ResultCell::Number { value: -4.77, prefix: None, units: None },
                ResultCell::Number { value: -6.88, prefix: None, units: None },
                ResultCell::Number { value: 0.51, prefix: None, units: None },
            ]],
            footnotes: Vec::new(),
        };
        let ctx = ResultTabSeContext::from_tab(&tab);
        // Original-scale Geo. Mean, Ratio, and Ratio CI must NOT inherit SE of log difference decimals (2).
        for c in 0..4 {
            assert_eq!(ctx.decimals_for_cell(0, c), None, "col {c} must not pair with SE of log difference");
        }
        // Log Difference and the SE column itself pair with SE of log difference (0.51 -> 2 decimals);
        // log2 Fold Change is not in `is_se_paired_column_header` so remains None.
        assert_eq!(ctx.decimals_for_cell(0, 4), Some(2));
        assert_eq!(ctx.decimals_for_cell(0, 5), None);
        assert_eq!(ctx.decimals_for_cell(0, 6), Some(2));
    }
}

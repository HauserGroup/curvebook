//! Shared numerical, ranking, quantile, validation, and `ResultSheet` construction helpers.
//!
//! References:
//! - Hyndman, R. J., & Fan, Y. (1996). Sample quantiles in statistical packages. *The American
//!   Statistician*, 50(4), 361-365. `doi:10.1080/00031305.1996.10473566`.
//! - Johnson, D. B., & Mizoguchi, T. (1978). Selecting the *K*th element in *X* + *Y* and
//!   *X*1 + *X*2 + ... + *X*m. *SIAM Journal on Computing*, 7(2), 147-153. `doi:10.1137/0207013`.
//! - Kruskal, W. H., & Wallis, W. A. (1952). Use of ranks in one-criterion variance analysis.
//!   *Journal of the American Statistical Association*, 47(260), 583-621.
//!   `doi:10.1080/01621459.1952.10483441`.
//! - Streitberg, B., & Röhmel, J. (1986). Exact distributions for permutation and rank tests:
//!   An introduction to some recently published algorithms. *Statistical Software Newsletter*,
//!   12(1), 10-17.

use std::collections::HashSet;

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, CiBound, DataSheet, ObservationAccounting, PairedObservationAccounting, ResultCell,
    ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SubcolumnMode, TableArchetype, VariableRole,
};
pub use curvebook_doc::{
    KvTabBuilder, TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote, bool_cell, checklist_item,
    checklist_item_with_remediation, ci_cell, count_cell, enforce_summary_mode_matrix, finite_ci_cell, int_cell, is_ignored_non_numeric_cell,
    num_cell, opt_ci_cell, opt_num_cell, p_cell, p_cell_at_alpha, record_omitted_row_reason, text_cell, u64_count_cell,
};
use curvebook_math::sum::NeumaierSum;
use curvebook_math::{ConfidenceLevel, SafeClamp, normalize_zero};

pub use crate::assumptions::{
    SurvivalFollowupSummary, ZERO_VARIANCE_GROUP_TITLE, append_small_sample_note, append_uncheckable_assumptions,
    append_zero_variance_groups_warning, constant_sample_value, detect_zero_variance_slices, detect_zero_variance_summaries,
};
use crate::error::StatsError;
pub use crate::series_extract::{
    DescriptiveSeriesExtraction, IndexedIntervalSummarySeries, IndexedPooledSeries, IndexedRawSeries, IndexedSpreadOnlySeries,
    extract_indexed_series_for_descriptive, extract_indexed_series_for_descriptive_with_options, resolve_stable_group_ref,
};

/// Validate that `values` is non-empty and every entry is finite.
pub fn validate_finite_slice(values: &[f64]) -> Result<(), StatsError> {
    if values.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    for &v in values {
        if !v.is_finite() {
            return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "x", value: v }));
        }
    }
    Ok(())
}

/// Filter `values` into finite-only entries and return a sorted copy.
pub use curvebook_math::sorted_finite;

/// Linearly interpolated quantile (`R` type 7 / standard continuous quantile) on a sorted slice
/// for `p` in `[0.0, 1.0]`.
///
/// This is Definition 7 of Hyndman & Fan (1996): linear interpolation between the points
/// `(p_k, x_(k))` with `p_k = (k - 1) / (n - 1)`, that is, the 0-based position `p * (n - 1)`.
#[must_use]
pub fn quantile_sorted(sorted: &[f64], p: f64) -> Option<f64> {
    curvebook_math::quantile_type7_sorted(sorted, p)
}

/// Quartiles `(Q1, median, Q3)` by the type-6 sample-quantile definition of Hyndman & Fan (1996)
/// (`R` type 6: `m = p * (n + 1)` clamped to `[1, n]`). These are not Tukey's hinges: for example
/// `[1, 2, 3, 4, 5]` gives `Q1 = 1.5`, whereas the lower hinge is `2`.
///
/// Hyndman, R. J., & Fan, Y. (1996). Sample quantiles in statistical packages. *The American
/// Statistician*, 50(4), 361-365. `doi:10.1080/00031305.1996.10473566`.
#[must_use]
pub fn quartiles_hinge(sorted: &[f64]) -> Option<(f64, f64, f64)> {
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    let q1 = quantile_type6_sorted(sorted, 0.25)?;
    let med = quantile_type6_sorted(sorted, 0.50)?;
    let q3 = quantile_type6_sorted(sorted, 0.75)?;
    Some((q1, med, q3))
}

/// `R` type-6 quantile (`(n + 1) * p` 1-based index with linear interpolation; Hyndman & Fan 1996).
pub use curvebook_math::quantile_type6_sorted;

/// Output of `rank_with_ties`: 1-based average ranks and counts of tied groups of size >= 2.
#[derive(Debug, Clone, PartialEq)]
pub struct TieRankResult {
    /// One-based average mid-ranks in `[1.0, n]` aligned 1-to-1 with the input slice.
    pub ranks: Vec<f64>,
    /// Multiplicity count `t_k >= 2` for each distinct tied value group (empty when all values are unique).
    pub tie_counts: Vec<usize>,
    /// Tie correction numerator `sum_k (t_k^3 - t_k)` used in Spearman, Mann–Whitney, Kruskal–Wallis, and Friedman adjustments.
    pub tie_sum_t3_minus_t: f64,
}

/// Return `true` when finite `a` and `b` are equal up to floating-point rounding
/// (`16 * f64::EPSILON * max(|a|, |b|)`).
///
/// Mirrors [`curvebook_math::varies_only_by_rounding`] for pairwise comparisons and rank tie
/// grouping so 1-ULP arithmetic dust (such as `0.1 + 0.2` vs `0.3`) is treated as tied without
/// collapsing distinct subnormal or small-scale observations.
#[must_use]
pub fn values_equal_within_rounding(a: f64, b: f64) -> bool {
    if !a.is_finite() || !b.is_finite() {
        return false;
    }
    if a == b {
        return true;
    }
    let scale = a.abs().max(b.abs());
    (a - b).abs() <= 16.0 * f64::EPSILON * scale
}

/// Return `true` when paired differences `diffs[i] = a[i] - b[i]` are constant up to
/// floating-point rounding of the inputs (`8 * f64::EPSILON * max(|a_i|, |b_i|, |d_i|)`).
///
/// Uses per-pair interval intersection so constant differences across varying magnitudes
/// (e.g. `[1.1..5.1] - [1.0..5.0]`) are recognized as zero-variance without masking real
/// variation on large offsets or subnormal scales. Returns `true` for length `<= 1` and `false`
/// when lengths mismatch or any entry is non-finite.
#[must_use]
pub fn paired_diffs_vary_only_by_rounding(a: &[f64], b: &[f64], diffs: &[f64]) -> bool {
    if a.len() != b.len() || a.len() != diffs.len() {
        return false;
    }
    if a.iter().any(|v| !v.is_finite()) || b.iter().any(|v| !v.is_finite()) || diffs.iter().any(|v| !v.is_finite()) {
        return false;
    }
    if diffs.len() <= 1 {
        return true;
    }
    let mut max_lo = f64::NEG_INFINITY;
    let mut min_hi = f64::INFINITY;
    for ((&ai, &bi), &di) in a.iter().zip(b.iter()).zip(diffs.iter()) {
        let tol = 8.0 * f64::EPSILON * ai.abs().max(bi.abs()).max(di.abs());
        max_lo = max_lo.max(di - tol);
        min_hi = min_hi.min(di + tol);
    }
    max_lo <= min_hi
}

/// Return `true` when within-pair log ratios `ln(a_i / b_i)` are constant up to floating-point
/// rounding (`16 * f64::EPSILON * max(1, |d_i|)`).
///
/// Each finite positive ratio `a_i / b_i` carries relative rounding `O(eps)`, which maps to
/// additive rounding `O(eps)` on the natural-log scale even near `ln(1) = 0`. Returns `true` for
/// length `<= 1` and `false` when any entry is non-finite.
#[must_use]
pub fn log_ratios_vary_only_by_rounding(log_ratios: &[f64]) -> bool {
    if log_ratios.iter().any(|v| !v.is_finite()) {
        return false;
    }
    if log_ratios.len() <= 1 {
        return true;
    }
    let mut max_lo = f64::NEG_INFINITY;
    let mut min_hi = f64::INFINITY;
    for &di in log_ratios {
        let tol = 16.0 * f64::EPSILON * di.abs().max(1.0);
        max_lo = max_lo.max(di - tol);
        min_hi = min_hi.min(di + tol);
    }
    max_lo <= min_hi
}

/// Assign 1-based average ranks in `O(n log n)` with exact tie group accounting.
///
/// Tied values share the mean of the ranks they span (mid-ranks). When the entire input varies
/// only by floating-point rounding ([`curvebook_math::varies_only_by_rounding`], e.g. `0.3` vs
/// `0.1 + 0.2`), all `n` observations form a single tie group so rank tests do not fabricate
/// significance from 1-ULP rounding dust; otherwise exact IEEE equality matches `R`'s `rank()`.
/// The returned `sum_k (t_k^3 - t_k)` over tie groups of size `t_k` is the quantity in the tie
/// corrections of rank tests such as Kruskal & Wallis (1952), `1 - sum (t^3 - t) / (N^3 - N)`.
pub fn rank_with_ties(values: &[f64]) -> Result<TieRankResult, StatsError> {
    validate_finite_slice(values)?;
    let n = values.len();
    if curvebook_math::varies_only_by_rounding(values) {
        let nf = n as f64;
        let avg_rank = 0.5 * (nf + 1.0);
        let tie_counts = if n > 1 { vec![n] } else { Vec::new() };
        let tie_sum = if n > 1 { nf * nf * nf - nf } else { 0.0 };
        return Ok(TieRankResult { ranks: vec![avg_rank; n], tie_counts, tie_sum_t3_minus_t: tie_sum });
    }
    let mut indexed: Vec<(usize, f64)> = values.iter().copied().enumerate().collect();
    indexed.sort_by(|a, b| a.1.total_cmp(&b.1));

    let mut ranks = vec![0.0_f64; n];
    let mut tie_counts = Vec::new();
    let mut tie_sum = 0.0_f64;
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && indexed[j].1 == indexed[i].1 {
            j += 1;
        }
        let count = j - i;
        let avg_rank = 0.5 * ((i + 1 + j) as f64);
        for item in indexed.iter().take(j).skip(i) {
            ranks[item.0] = avg_rank;
        }
        if count > 1 {
            tie_counts.push(count);
            let cf = count as f64;
            tie_sum += cf * cf * cf - cf;
        }
        i = j;
    }
    Ok(TieRankResult { ranks, tie_counts, tie_sum_t3_minus_t: tie_sum })
}

/// Initialize an up-to-date [`ResultSheet`] from an [`AnalysisSpec`].
pub fn init_result_sheet(spec: &AnalysisSpec) -> Result<ResultSheet, StatsError> {
    let mut sheet = ResultSheet::new(spec.clone())?;
    sheet.status = ResultStatus::UpToDate;
    Ok(sheet)
}

/// Push a named scalar into `ResultSheet`.
pub fn push_scalar(sheet: &mut ResultSheet, key: impl Into<String>, data_set_index: Option<usize>, value: f64) {
    if value.is_finite() {
        sheet.scalars.push(ResultScalarEntry { key: key.into(), data_set_index, value, units: None });
    }
}

/// Push an optional named scalar into `ResultSheet` when `Some` and finite.
pub fn push_opt_scalar(sheet: &mut ResultSheet, key: impl Into<String>, data_set_index: Option<usize>, value: Option<f64>) {
    if let Some(v) = value {
        push_scalar(sheet, key, data_set_index, v);
    }
}

/// Resolve selected dataset column indices (`empty` in `selected` means all `0..total`),
/// rejecting out-of-range indices with [`StatsError::MissingColumn`] and duplicate indices with
/// [`StatsError::InvalidParameter`].
pub fn try_resolve_selected_indices(selected: &[usize], total: usize) -> Result<Vec<usize>, StatsError> {
    if selected.is_empty() {
        return Ok((0..total).collect());
    }
    let mut resolved = Vec::with_capacity(selected.len());
    let mut seen = HashSet::with_capacity(selected.len());
    for &idx in selected {
        if idx >= total {
            return Err(StatsError::MissingColumn { index: idx });
        }
        if !seen.insert(idx) {
            return Err(StatsError::InvalidParameter { name: "selected_data_sets", value: idx as f64 });
        }
        resolved.push(idx);
    }
    Ok(resolved)
}

/// Extracted labeled numeric sample column from a `DataSheet`.
#[derive(Debug, Clone)]
pub struct ExtractedColumn {
    /// Zero-based originating dataset or variable column index in the source table.
    pub index: usize,
    /// Column title string from the source table.
    pub label: String,
    /// Active included finite numeric observations extracted from the column.
    pub values: Vec<f64>,
    /// Number of excluded cells skipped during extraction.
    pub excluded_count: usize,
    /// Number of non-numeric text cells ignored during extraction.
    pub non_numeric_count: usize,
}

/// Extract active numeric columns from `Column` or `MultipleVariables` sheets.
///
/// When `selected` is empty on a `MultipleVariables` sheet, columns with [`VariableRole::Categorical`]
/// or [`VariableRole::Label`] are excluded from the default numeric selection.
pub fn extract_numeric_columns(sheet: &DataSheet, selected: &[usize]) -> Result<Vec<ExtractedColumn>, StatsError> {
    match &sheet.archetype {
        TableArchetype::Column(col_tab) => {
            if col_tab.subcolumn_mode.is_pre_summarized() {
                return Err(StatsError::RequiresRawReplicates);
            }
            let indices = try_resolve_selected_indices(selected, col_tab.data_sets.len())?;
            let mut out = Vec::with_capacity(indices.len());
            for idx in indices {
                let ds = &col_tab.data_sets[idx];
                let mut values = Vec::new();
                let mut excluded_count = 0_usize;
                let mut non_numeric_count = 0_usize;
                for subs in &ds.cells {
                    if let Some(cell) = subs.first() {
                        if cell.excluded {
                            excluded_count += 1;
                        } else if let Some(v) = cell.active_number() {
                            values.push(v);
                        } else if is_ignored_non_numeric_cell(cell) {
                            non_numeric_count += 1;
                        }
                    }
                }
                out.push(ExtractedColumn { index: idx, label: ds.title.clone(), values, excluded_count, non_numeric_count });
            }
            Ok(out)
        }
        TableArchetype::MultipleVariables(mv) => {
            let mut indices = try_resolve_selected_indices(selected, mv.variables.len())?;
            if selected.is_empty() {
                indices.retain(|&idx| !matches!(mv.variables[idx].role, VariableRole::Categorical | VariableRole::Label));
            }
            let mut out = Vec::with_capacity(indices.len());
            for idx in indices {
                let var = &mv.variables[idx];
                let mut values = Vec::new();
                let mut excluded_count = 0_usize;
                let mut non_numeric_count = 0_usize;
                for cell in &var.cells {
                    if cell.excluded {
                        excluded_count += 1;
                    } else if let Some(v) = cell.active_number() {
                        values.push(v);
                    } else if is_ignored_non_numeric_cell(cell) {
                        non_numeric_count += 1;
                    }
                }
                out.push(ExtractedColumn { index: idx, label: var.title.clone(), values, excluded_count, non_numeric_count });
            }
            Ok(out)
        }
        other => Err(StatsError::IncompatibleTable { analysis: "column extraction", actual: other.kind() }),
    }
}

/// Extracted paired numeric series together with counts of omitted rows and ignored non-numeric cells.
#[derive(Debug, Clone, PartialEq)]
pub struct PairedValuesReport {
    /// Active complete finite numeric values for column/series `X` (`a`).
    pub xs: Vec<f64>,
    /// Matching active complete finite numeric values for column/series `Y` (`b`), aligned 1-to-1 with `xs`.
    pub ys: Vec<f64>,
    /// Number of rows omitted because either member of the pair was empty, excluded, or non-finite.
    pub skipped_incomplete_rows: usize,
    /// Number of non-numeric text cells encountered inside examined pair slots.
    pub non_numeric_cells: usize,
    /// Number of excluded cells encountered inside examined pair slots.
    pub excluded_cells: usize,
    /// Pairs analyzed and omitted rows broken down by reason; the omitted counts sum to `skipped_incomplete_rows`.
    pub accounting: PairedObservationAccounting,
}

/// Extract paired numeric values `(x, y)` across two columns of `Column` or `MultipleVariables`,
/// reporting any incomplete/excluded rows and ignored non-numeric cells in the active range.
pub fn extract_paired_values_with_report(sheet: &DataSheet, col_a: usize, col_b: usize) -> Result<PairedValuesReport, StatsError> {
    let get_cell = |row: usize, col: usize| -> Option<&Cell> {
        match &sheet.archetype {
            TableArchetype::Column(t) => t.data_sets.get(col)?.cell(row, 0),
            TableArchetype::MultipleVariables(t) => t.variables.get(col)?.cells.get(row),
            _ => None,
        }
    };
    if !matches!(sheet.archetype, TableArchetype::Column(_) | TableArchetype::MultipleVariables(_)) {
        return Err(StatsError::IncompatibleTable { analysis: "paired values extraction", actual: sheet.archetype.kind() });
    }
    let rows = sheet.archetype.row_count();
    let cols = sheet.archetype.column_count();
    if col_a >= cols {
        return Err(StatsError::MissingColumn { index: col_a });
    }
    if col_b >= cols {
        return Err(StatsError::MissingColumn { index: col_b });
    }
    if let TableArchetype::Column(t) = &sheet.archetype
        && t.subcolumn_mode.is_pre_summarized()
    {
        return Err(StatsError::RequiresRawReplicates);
    }
    let active_end = (0..rows).rfind(|&r| {
        get_cell(r, col_a).is_some_and(|c| !c.is_empty() || c.excluded) || get_cell(r, col_b).is_some_and(|c| !c.is_empty() || c.excluded)
    });
    let Some(end_row) = active_end else {
        return Err(StatsError::EmptyInput);
    };

    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut skipped_incomplete_rows = 0_usize;
    let mut non_numeric_cells = 0_usize;
    let mut excluded_cells = 0_usize;
    let mut accounting = PairedObservationAccounting::default();
    for r in 0..=end_row {
        let ca = get_cell(r, col_a);
        let cb = get_cell(r, col_b);
        if ca.is_some_and(|c| c.excluded) {
            excluded_cells += 1;
        }
        if cb.is_some_and(|c| c.excluded) {
            excluded_cells += 1;
        }
        if ca.is_some_and(is_ignored_non_numeric_cell) {
            non_numeric_cells += 1;
        }
        if cb.is_some_and(is_ignored_non_numeric_cell) {
            non_numeric_cells += 1;
        }
        let has_entry = ca.is_some_and(|c| !c.is_empty() || c.excluded) || cb.is_some_and(|c| !c.is_empty() || c.excluded);
        if let (Some(a), Some(b)) = (ca.and_then(Cell::active_number), cb.and_then(Cell::active_number)) {
            xs.push(a);
            ys.push(b);
        } else if has_entry {
            skipped_incomplete_rows += 1;
            record_omitted_pair(&mut accounting, ca, cb);
        }
    }
    if xs.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    accounting.pairs_analyzed = xs.len();
    Ok(PairedValuesReport { xs, ys, skipped_incomplete_rows, non_numeric_cells, excluded_cells, accounting })
}

/// Build an unpaired observation accounting record tracking active observations, ignored
/// non-numeric cells, and excluded cells across the analyzed column scope.
#[must_use]
pub const fn unpaired_observation_accounting(analyzed: usize, ignored_non_numeric_cells: usize, excluded_cells: usize) -> ObservationAccounting {
    ObservationAccounting {
        ignored_non_numeric_cells,
        excluded_cells,
        ..ObservationAccounting::new(curvebook_doc::ObservationAccountingKind::Unpaired, analyzed)
    }
}

/// Count one omitted row of a pair under its reason, in the order documented on
/// [`PairedObservationAccounting`]: an excluded cell, then a non-numeric cell, then an empty partner.
pub fn record_omitted_pair(accounting: &mut PairedObservationAccounting, a: Option<&Cell>, b: Option<&Cell>) {
    let pair = [a, b];
    if pair.iter().any(|c| c.is_some_and(|c| c.excluded)) {
        accounting.omitted_excluded = accounting.omitted_excluded.saturating_add(1);
    } else if pair.iter().any(|c| c.is_some_and(is_ignored_non_numeric_cell)) {
        accounting.omitted_non_numeric = accounting.omitted_non_numeric.saturating_add(1);
    } else {
        accounting.omitted_missing_partner = accounting.omitted_missing_partner.saturating_add(1);
    }
}

/// Extract paired numeric values `(row_label, x, y)` across two columns of `Column` or `MultipleVariables`.
pub fn extract_paired_values(sheet: &DataSheet, col_a: usize, col_b: usize) -> Result<(Vec<f64>, Vec<f64>), StatsError> {
    let report = extract_paired_values_with_report(sheet, col_a, col_b)?;
    Ok((report.xs, report.ys))
}

/// Build a simple summary `ResultTab`.
#[must_use]
pub fn build_tab(
    id: impl Into<String>,
    title: impl Into<String>,
    kind: ResultTabKind,
    column_headers: Vec<String>,
    row_labels: Vec<String>,
    rows: Vec<Vec<ResultCell>>,
) -> ResultTab {
    ResultTab { id: id.into(), title: title.into(), kind, column_headers, row_labels, rows, footnotes: Vec::new() }
}

/// Two-sided Student's `t` critical value `t_{1 - alpha/2, df}`.
pub fn t_crit_two_sided(confidence: ConfidenceLevel, df: f64) -> Result<f64, StatsError> {
    Ok(curvebook_math::dist::student_t_two_sided_isf(confidence.alpha(), df)?)
}

/// Student's `t` confidence interval `(lower, upper)` matching `alternative`:
/// - `TwoSided`: `estimate ± t_{1 - alpha/2, df} * se`
/// - `Greater` (`H1: delta > 0`): `[estimate - t_{1 - alpha, df} * se, +∞)` (`lower > 0` iff `P < alpha`)
/// - `Less` (`H1: delta < 0`): `(-∞, estimate + t_{1 - alpha, df} * se]` (`upper < 0` iff `P < alpha`)
pub fn t_ci_for_alternative(
    estimate: f64,
    se: f64,
    df: f64,
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<(f64, f64), StatsError> {
    match alternative {
        AlternativeHypothesis::TwoSided => {
            let t_crit = t_crit_two_sided(confidence, df)?;
            Ok((estimate - t_crit * se, estimate + t_crit * se))
        }
        AlternativeHypothesis::Greater => {
            let t_crit = curvebook_math::dist::student_t_isf(confidence.alpha(), df)?;
            Ok((estimate - t_crit * se, f64::INFINITY))
        }
        AlternativeHypothesis::Less => {
            let t_crit = curvebook_math::dist::student_t_isf(confidence.alpha(), df)?;
            Ok((f64::NEG_INFINITY, estimate + t_crit * se))
        }
    }
}

/// Back-transform a natural-log confidence interval `(lo, hi)` into ratio space.
///
/// Maps `(-∞, hi)` to `(0.0, exp(hi))` and `(lo, +∞)` to `(exp(lo), +∞)`.
#[must_use]
pub fn exp_ratio_ci(ci_ln: (f64, f64)) -> (f64, f64) {
    (ci_ln.0.exp(), ci_ln.1.exp())
}

/// Check if a subcolumn mode is pre-summarized with parametric moments (`MeanSdN`, `MeanSemN`, `MeanCvN`).
#[must_use]
pub const fn is_parametric_summary_mode(mode: SubcolumnMode) -> bool {
    mode.supports_parametric_moments()
}

/// Clear `ResultCell::PValue.stars` across all tabs when `show_significance_stars` is `false`.
pub fn apply_significance_star_policy(sheet: &mut ResultSheet, show_significance_stars: bool) {
    if show_significance_stars {
        return;
    }
    for tab in &mut sheet.tabs {
        for row in &mut tab.rows {
            for cell in row {
                if let ResultCell::PValue { stars, .. } = cell {
                    stars.clear();
                }
            }
        }
    }
}

fn is_nan_bound(bound: &CiBound) -> bool {
    matches!(bound, CiBound::Finite(v) if v.is_nan())
}

/// Defense-in-depth sanitizer ensuring a produced `ResultSheet` never emits non-finite floats
/// into scalars, tabs, pairwise records, or curve overlays (`R1-X2-09`).
pub fn sanitize_result_sheet_floats(sheet: &mut ResultSheet) -> Result<(), StatsError> {
    apply_significance_star_policy(sheet, sheet.analysis.show_significance_stars);
    sheet.scalars.retain(|s| s.value.is_finite());
    for tab in &mut sheet.tabs {
        for row in &mut tab.rows {
            for cell in row {
                match cell {
                    ResultCell::Number { value, .. } if !value.is_finite() => *cell = ResultCell::Empty,
                    ResultCell::PValue { raw, .. } if !raw.is_finite() => *cell = ResultCell::Empty,
                    ResultCell::ConfidenceInterval { lower, upper } if is_nan_bound(&*lower) || is_nan_bound(&*upper) => {
                        *cell = ResultCell::Empty;
                    }
                    ResultCell::ConfidenceInterval { lower, upper } => {
                        if let CiBound::Finite(v) = lower
                            && !v.is_finite()
                        {
                            *lower = CiBound::Open;
                        }
                        if let CiBound::Finite(v) = upper
                            && !v.is_finite()
                        {
                            *upper = CiBound::Open;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    for rec in &mut sheet.pairwise_comparisons {
        if rec.estimate_diff.is_some_and(|v| !v.is_finite()) {
            rec.estimate_diff = None;
        }
        if !rec.raw_p_or_q.is_finite() {
            return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "non_finite_pairwise_p", value: rec.raw_p_or_q }));
        }
    }
    for curve in &mut sheet.fitted_curves {
        for pt in &mut curve.points {
            if !pt.x.is_finite() || !pt.y.is_finite() {
                let bad = if !pt.x.is_finite() { pt.x } else { pt.y };
                return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "non_finite_curve_point", value: bad }));
            }
            if pt.ci_lower.is_some_and(|v| !v.is_finite()) {
                pt.ci_lower = None;
            }
            if pt.ci_upper.is_some_and(|v| !v.is_finite()) {
                pt.ci_upper = None;
            }
            if pt.pred_lower.is_some_and(|v| !v.is_finite()) {
                pt.pred_lower = None;
            }
            if pt.pred_upper.is_some_and(|v| !v.is_finite()) {
                pt.pred_upper = None;
            }
        }
    }
    Ok(())
}

fn weighted_median_pivot(candidates: &mut [(f64, usize)], total_weight: u128) -> Option<f64> {
    if candidates.is_empty() || total_weight == 0 {
        return None;
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    let target = total_weight.div_ceil(2);
    let mut acc = 0_u128;
    for &(val, w) in candidates.iter() {
        acc += w as u128;
        if acc >= target {
            return Some(val);
        }
    }
    candidates.last().map(|&(val, _)| val)
}

struct MonotoneMatrixState {
    n_rows: usize,
    n_cols: usize,
    left: Vec<usize>,
    right: Vec<usize>,
    cut_lt: Vec<usize>,
    cut_le: Vec<usize>,
    rem: u64,
}

impl MonotoneMatrixState {
    fn new(init_left: &[usize], n_cols: usize) -> Self {
        let n_rows = init_left.len();
        let right = vec![n_cols; n_rows];
        let rem = (0..n_rows).map(|i| (n_cols.saturating_sub(init_left[i])) as u64).sum();
        Self { n_rows, n_cols, left: init_left.to_vec(), right, cut_lt: vec![0; n_rows], cut_le: vec![0; n_rows], rem }
    }

    fn collect_pivots<F: Fn(usize, usize) -> f64>(&self, eval: &F, buf: &mut Vec<(f64, usize)>) {
        buf.clear();
        for i in 0..self.n_rows {
            let l = self.left[i];
            let r = self.right[i];
            if l < r {
                let mid = l + (r - l) / 2;
                buf.push((eval(i, mid), r - l));
            }
        }
    }

    fn partition_counts<F: Fn(usize, usize) -> f64>(&mut self, pivot: f64, eval: &F) -> (u64, u64) {
        let mut j_lt = self.n_cols;
        let mut j_le = self.n_cols;
        let mut count_lt = 0_u64;
        let mut count_le = 0_u64;
        for i in 0..self.n_rows {
            let l = self.left[i];
            let r = self.right[i];
            while j_lt > 0 && eval(i, j_lt - 1) >= pivot {
                j_lt -= 1;
            }
            let clt = j_lt.clamp_or_lo(l, r);
            self.cut_lt[i] = clt;
            count_lt += (clt - l) as u64;

            while j_le > 0 && eval(i, j_le - 1) > pivot {
                j_le -= 1;
            }
            let cle = j_le.clamp_or_lo(l, r);
            self.cut_le[i] = cle;
            count_le += (cle - l) as u64;
        }
        (count_lt, count_le)
    }

    fn collect_tail<F: Fn(usize, usize) -> f64>(&self, eval: &F) -> Vec<f64> {
        let mut tail = Vec::with_capacity(self.rem as usize);
        for i in 0..self.n_rows {
            for j in self.left[i]..self.right[i] {
                tail.push(eval(i, j));
            }
        }
        tail
    }
}

/// Select the `k`-th smallest entry (0-based) of an implicit row/column-monotone matrix via
/// Johnson & Mizoguchi (1978) weighted binary search.
pub fn select_kth_monotone_matrix<F: Fn(usize, usize) -> f64>(init_left: &[usize], n_cols: usize, k_target: u64, eval: F) -> Result<f64, StatsError> {
    let mut state = MonotoneMatrixState::new(init_left, n_cols);
    if k_target >= state.rem {
        return Err(StatsError::InvalidParameter { name: "k_target", value: k_target as f64 });
    }
    let mut k_rem = k_target;
    let mut pivots = Vec::with_capacity(state.n_rows);
    while state.rem > 256 {
        let prev_rem = state.rem;
        state.collect_pivots(&eval, &mut pivots);
        let pivot = weighted_median_pivot(&mut pivots, state.rem as u128).ok_or(StatsError::EmptyInput)?;
        let (count_lt, count_le) = state.partition_counts(pivot, &eval);
        if k_rem < count_lt {
            state.right.copy_from_slice(&state.cut_lt);
            state.rem = count_lt;
        } else if k_rem < count_le {
            return Ok(pivot);
        } else {
            k_rem -= count_le;
            state.left.copy_from_slice(&state.cut_le);
            state.rem -= count_le;
        }
        if state.rem >= prev_rem {
            return Err(StatsError::NotConverged { algorithm: "select_kth_monotone_matrix" });
        }
    }
    let mut tail = state.collect_tail(&eval);
    let idx = usize::try_from(k_rem).map_err(|_| StatsError::InvalidParameter { name: "k_target", value: k_rem as f64 })?;
    let (_, nth, _) = tail.select_nth_unstable_by(idx, f64::total_cmp);
    Ok(*nth)
}

fn validate_sorted_ascending(name: &'static str, values: &[f64]) -> Result<(), StatsError> {
    if let Some(bad) = values.windows(2).find(|w| w[0].total_cmp(&w[1]).is_gt()) {
        return Err(StatsError::InvalidParameter { name, value: bad[1] });
    }
    Ok(())
}

/// Exact `k`-th smallest (`0`-based) pairwise sum `sorted_xs[i] + sorted_ys[j]` across all pairs
/// in `O((n + m) log(n + m))` without materializing `O(n * m)` pairs. Both inputs must be sorted ascending and finite.
///
/// Algorithm KTHPAIR of Johnson & Mizoguchi (1978): treat `x_i + y_j` as a matrix whose rows and
/// columns are sorted, take the middle element of each row's remaining range weighted by that
/// range's length, partition every row at the weighted median of those elements, and discard the
/// part that cannot contain the `k`-th element. This differs from the paper in two details:
/// equal values are split into `<`, `=` and `>` counts so the pivot is returned as soon as it is
/// the answer, and the remaining candidates are selected directly once at most 256 remain.
pub fn select_kth_pairwise_sum(sorted_xs: &[f64], sorted_ys: &[f64], k: u64) -> Result<f64, StatsError> {
    validate_finite_slice(sorted_xs)?;
    validate_finite_slice(sorted_ys)?;
    validate_sorted_ascending("sorted_xs", sorted_xs)?;
    validate_sorted_ascending("sorted_ys", sorted_ys)?;
    let max_x = sorted_xs.first().map_or(0.0, |v| v.abs()).max(sorted_xs.last().map_or(0.0, |v| v.abs()));
    let max_y = sorted_ys.first().map_or(0.0, |v| v.abs()).max(sorted_ys.last().map_or(0.0, |v| v.abs()));
    let scale_half = max_x >= 1e300 || max_y >= 1e300;
    let init_left = vec![0_usize; sorted_xs.len()];
    let raw = select_kth_monotone_matrix(&init_left, sorted_ys.len(), k, |i, j| {
        let sum = if scale_half { 0.5 * sorted_xs[i] + 0.5 * sorted_ys[j] } else { sorted_xs[i] + sorted_ys[j] };
        normalize_zero(sum)
    })?;
    let out = if scale_half { 2.0 * raw } else { raw };
    if !out.is_finite() {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "pairwise_sum_overflow", value: out }));
    }
    Ok(out)
}

/// Exact `k`-th smallest (`0`-based) upper-triangular Walsh average `0.5 * (sorted_x[i] + sorted_x[j])`
/// for `0 <= i <= j < n` in `O(n log n)` without materializing `O(n^2)` pairs. Input must be sorted ascending and finite.
///
/// This is the `X + X` case of Johnson & Mizoguchi (1978, Corollary to Theorem 1), with pairs
/// restricted to `i <= j` (each row starts at its diagonal). The selection itself is the same as
/// in [`select_kth_pairwise_sum`].
pub fn select_kth_upper_triangle_half_sum(sorted_x: &[f64], k: u64) -> Result<f64, StatsError> {
    validate_finite_slice(sorted_x)?;
    validate_sorted_ascending("sorted_x", sorted_x)?;
    let n = sorted_x.len();
    let init_left: Vec<usize> = (0..n).collect();
    select_kth_monotone_matrix(&init_left, n, k, |i, j| normalize_zero(0.5 * sorted_x[i] + 0.5 * sorted_x[j]))
}

/// Maximum combined sample size `n_a + n_b` for exact two-group rank-sum permutation DP.
///
/// At `N = 250`, `C(250, 125) ~= 1.15e74 << f64::MAX`, so non-negative `f64` permutation counts
/// never overflow and relative rounding error stays bounded by `O(N * eps) < 1e-13`.
pub const EXACT_TWO_GROUP_RANK_MAX_N: usize = 250;

/// Maximum `f64` DP table cells `(k + 1) * (cap + 1)` allocated per tail pass (~32 MiB cap).
pub const EXACT_TWO_GROUP_RANK_MAX_CELLS: usize = 4_000_000;

/// Greatest common divisor of two `usize` integers via Euclid's algorithm.
pub const fn gcd_usize(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

/// Binomial coefficient `C(n, k)` accumulated stably in `f64`.
pub fn binom_f64(n: usize, k: usize) -> f64 {
    let k_eff = k.min(n.saturating_sub(k));
    let mut acc = 1.0_f64;
    for j in 1..=k_eff {
        acc = acc * ((n - k_eff + j) as f64) / (j as f64);
    }
    acc
}

/// Count subsets of size `k` from non-negative integer `weights` whose sum is at most `cap`,
/// using the Streitberg & Röhmel (1986) shift algorithm with GCD scaling and sorted suffix-minimum
/// pruning. Returns `None` if the DP table exceeds `max_cells`.
pub fn count_subsets_sum_le(weights: &[usize], k: usize, cap: usize, max_cells: usize) -> Option<f64> {
    let n = weights.len();
    if k == 0 {
        return Some(1.0);
    }
    if k > n {
        return Some(0.0);
    }
    let mut g = 0_usize;
    for &w in weights {
        if w > 0 {
            g = gcd_usize(g, w);
            if g == 1 {
                break;
            }
        }
    }
    if g == 0 {
        return Some(binom_f64(n, k));
    }
    let mut ws: Vec<usize> = if g > 1 { weights.iter().map(|&w| w / g).collect() } else { weights.to_vec() };
    let scaled_cap = cap / g;
    ws.sort_unstable();

    let scaled_cap_u128 = scaled_cap as u128;
    let min_possible: u128 = ws.iter().take(k).try_fold(0_u128, |acc, &w| acc.checked_add(w as u128))?;
    if scaled_cap_u128 < min_possible {
        return Some(0.0);
    }
    let max_possible: u128 = ws.iter().rev().take(k).try_fold(0_u128, |acc, &w| acc.checked_add(w as u128))?;
    if scaled_cap_u128 >= max_possible {
        return Some(binom_f64(n, k));
    }

    let stride = scaled_cap.checked_add(1)?;
    let cells = k.checked_add(1)?.checked_mul(stride)?;
    if cells > max_cells {
        return None;
    }

    let mut prefix = Vec::with_capacity(n + 1);
    prefix.push(0_usize);
    let mut acc_p = 0_usize;
    for &w in &ws {
        acc_p = acc_p.checked_add(w)?;
        prefix.push(acc_p);
    }

    let mut dp = vec![0.0_f64; cells];
    if let Some(first) = dp.first_mut() {
        *first = 1.0;
    }
    let mut row_max: Vec<Option<usize>> = vec![None; k + 1];
    if let Some(slot) = row_max.first_mut() {
        *slot = Some(0);
    }

    for (idx, &w) in ws.iter().enumerate() {
        let rem = n - 1 - idx;
        let i_min = k.saturating_sub(rem).max(1);
        let i_max = k.min(idx + 1);
        for i in (i_min..=i_max).rev() {
            let Some(prev_max) = row_max.get(i - 1).copied().flatten() else {
                continue;
            };
            let need = k - i;
            let suffix_min = prefix.get(idx + 1 + need).copied().unwrap_or(0).saturating_sub(prefix.get(idx + 1).copied().unwrap_or(0));
            if suffix_min > scaled_cap {
                continue;
            }
            let eff_cap = scaled_cap - suffix_min;
            if w > eff_cap {
                continue;
            }
            let hi = eff_cap.min(prev_max.saturating_add(w));
            let split_at = i * stride;
            let (before, after) = dp.split_at_mut(split_at);
            let prev_start = (i - 1) * stride;
            let prev_row = before.get(prev_start..split_at)?;
            let cur_row = after.get_mut(..stride)?;
            if let (Some(dst), Some(src)) = (cur_row.get_mut(w..=hi), prev_row.get(..=hi - w)) {
                for (d, &s) in dst.iter_mut().zip(src.iter()) {
                    *d += s;
                }
            }
            if let Some(slot) = row_max.get_mut(i) {
                *slot = Some(slot.map_or(hi, |m| m.max(hi)));
            }
        }
    }

    let Some(final_max) = row_max.get(k).copied().flatten() else {
        return Some(0.0);
    };
    let mut tail_sum = NeumaierSum::new();
    if let Some(final_row) = dp.get(k * stride..=k * stride + final_max) {
        for &c in final_row {
            tail_sum.add(c);
        }
    }
    Some(tail_sum.total())
}

/// Exact conditional permutation *P* value for a two-group rank-sum test over doubled integer
/// mid-ranks `two_ranks = [2 * r_1, ..., 2 * r_N]` (Streitberg & Röhmel 1986).
///
/// The first `na` entries belong to group A and the remaining `nb` entries to group B.
/// - [`AlternativeHypothesis::TwoSided`] sums both disjoint tails `P(|S - E[S]| >= |S_obs - E[S]|)`.
/// - [`AlternativeHypothesis::Greater`] returns `P(S_A >= S_A_obs)` (group A tends to larger ranks).
/// - [`AlternativeHypothesis::Less`] returns `P(S_A <= S_A_obs)` (group A tends to smaller ranks).
pub fn exact_two_group_rank_sum_p(
    two_ranks: &[usize],
    na: usize,
    nb: usize,
    alternative: AlternativeHypothesis,
    max_n: usize,
    max_cells: usize,
) -> Option<f64> {
    let n = two_ranks.len();
    if n > max_n || na == 0 || nb == 0 || na.checked_add(nb)? != n {
        return None;
    }
    let a_is_smaller = na <= nb;
    let (k, obs_sum) = if a_is_smaller { (na, two_ranks.iter().take(na).sum::<usize>()) } else { (nb, two_ranks.iter().skip(na).sum::<usize>()) };
    let min_r = two_ranks.iter().copied().min()?;
    let max_r = two_ranks.iter().copied().max()?;
    if min_r == max_r {
        return Some(1.0);
    }
    let exp_sum = k.checked_mul(n.checked_add(1)?)?;
    let obs_dev = obs_sum.abs_diff(exp_sum);
    if matches!(alternative, AlternativeHypothesis::TwoSided) && obs_dev == 0 {
        return Some(1.0);
    }
    let total_ways = binom_f64(n, k);
    if !total_ways.is_finite() || total_ways <= 0.0 {
        return None;
    }

    let k_min_r = k.checked_mul(min_r)?;
    let k_max_r = k.checked_mul(max_r)?;
    let count_lo = |cap: usize| -> Option<f64> {
        let w_lo: Vec<usize> = two_ranks.iter().map(|&r| r - min_r).collect();
        count_subsets_sum_le(&w_lo, k, cap, max_cells)
    };
    let count_hi = |cap: usize| -> Option<f64> {
        let w_hi: Vec<usize> = two_ranks.iter().map(|&r| max_r - r).collect();
        count_subsets_sum_le(&w_hi, k, cap, max_cells)
    };

    match alternative {
        AlternativeHypothesis::TwoSided => {
            // Because `obs_dev >= 1`, `exp_sum - obs_dev < exp_sum + obs_dev`, so the lower and upper
            // extreme-deviation tails are strictly disjoint.
            let lo_cnt = if let Some(cap_lo) = exp_sum.checked_sub(obs_dev).and_then(|t| t.checked_sub(k_min_r)) { count_lo(cap_lo)? } else { 0.0 };
            let hi_cnt = if let Some(cap_hi) = exp_sum.checked_add(obs_dev).and_then(|t| k_max_r.checked_sub(t)) { count_hi(cap_hi)? } else { 0.0 };
            Some(((lo_cnt + hi_cnt) / total_ways).clamp_or_lo(0.0, 1.0))
        }
        AlternativeHypothesis::Greater | AlternativeHypothesis::Less => {
            // When `na > nb`, `obs_sum` tracks group B (`S_B = total - S_A`), so `Greater` (`S_A >= obs`)
            // corresponds to `S_B <= obs` (lower tail of the tracked `k`-subset) and vice versa.
            let want_upper = matches!(alternative, AlternativeHypothesis::Greater) == a_is_smaller;
            if want_upper {
                if obs_sum <= k_min_r {
                    return Some(1.0);
                }
                let cap_hi = k_max_r.saturating_sub(obs_sum);
                let cap_lo_comp = obs_sum.saturating_sub(1).saturating_sub(k_min_r);
                if cap_hi <= cap_lo_comp {
                    if let Some(hi_cnt) = count_hi(cap_hi) {
                        return Some((hi_cnt / total_ways).clamp_or_lo(0.0, 1.0));
                    }
                    let lo_comp = count_lo(cap_lo_comp)?;
                    Some((1.0 - lo_comp / total_ways).clamp_or_lo(0.0, 1.0))
                } else {
                    if let Some(lo_comp) = count_lo(cap_lo_comp) {
                        return Some((1.0 - lo_comp / total_ways).clamp_or_lo(0.0, 1.0));
                    }
                    let hi_cnt = count_hi(cap_hi)?;
                    Some((hi_cnt / total_ways).clamp_or_lo(0.0, 1.0))
                }
            } else {
                if obs_sum >= k_max_r {
                    return Some(1.0);
                }
                let cap_lo = obs_sum.saturating_sub(k_min_r);
                let cap_hi_comp = k_max_r.saturating_sub(obs_sum.saturating_add(1));
                if cap_lo <= cap_hi_comp {
                    if let Some(lo_cnt) = count_lo(cap_lo) {
                        return Some((lo_cnt / total_ways).clamp_or_lo(0.0, 1.0));
                    }
                    let hi_comp = count_hi(cap_hi_comp)?;
                    Some((1.0 - hi_comp / total_ways).clamp_or_lo(0.0, 1.0))
                } else {
                    if let Some(hi_comp) = count_hi(cap_hi_comp) {
                        return Some((1.0 - hi_comp / total_ways).clamp_or_lo(0.0, 1.0));
                    }
                    let lo_cnt = count_lo(cap_lo)?;
                    Some((lo_cnt / total_ways).clamp_or_lo(0.0, 1.0))
                }
            }
        }
    }
}

/// Validate that every selected dataset index is within `0..total` and contains no duplicates.
pub fn validate_selected_data_sets(selected: &[usize], total: usize) -> Result<(), StatsError> {
    try_resolve_selected_indices(selected, total).map(|_| ())
}

/// Scale-safe Welch–Satterthwaite combination (Satterthwaite 1946; Welch 1947) of independent variance
/// components `(v_i, df_i)` (each `v_i` the variance of one mean-like term). Terms are rescaled by their
/// maximum before squaring so the `df` ratio neither overflows nor underflows across the finite `f64` range.
///
/// Returns `(se, df)` with `se = sqrt(sum v_i)` and `df = (sum v_i)^2 / sum (v_i^2 / df_i)` (`df_i` and
/// the result clamped to `>= 1`). Negative terms count as zero; when every term is zero the result is
/// `(0.0, max df_i)`. Non-finite terms are never masked as zero (pitfall #22): a `+Inf` term (an overflowed
/// variance) gives `se = +Inf` with `df` the smallest `df_i` among the infinite terms, and a `NaN` or
/// `-Inf` term gives `(NaN, NaN)`.
pub fn welch_satterthwaite_terms(terms: &[(f64, f64)]) -> (f64, f64) {
    scaled_satterthwaite(terms).unwrap_or_else(|| (0.0, terms.iter().map(|&(_, df)| df).fold(0.0_f64, f64::max).max(1.0)))
}

/// Shared core of [`welch_satterthwaite_terms`] and [`welch_se_and_df_from_sds`]; `None` only when every
/// term is zero (or negative).
fn scaled_satterthwaite(terms: &[(f64, f64)]) -> Option<(f64, f64)> {
    if terms.iter().any(|&(v, df)| v.is_nan() || v == f64::NEG_INFINITY || df.is_nan()) {
        return Some((f64::NAN, f64::NAN));
    }
    // An infinite variance dominates the sum: the Satterthwaite df tends to that term's df as it grows.
    let inf_df = terms.iter().filter(|&&(v, _)| v == f64::INFINITY).map(|&(_, df)| df.max(1.0)).reduce(f64::min);
    if let Some(df) = inf_df {
        return Some((f64::INFINITY, df));
    }
    let clean = |v: f64| if v > 0.0 { v } else { 0.0 };
    let v_max = terms.iter().map(|&(v, _)| clean(v)).fold(0.0_f64, f64::max);
    if v_max <= 0.0 {
        return None;
    }
    let u_sum: f64 = terms.iter().map(|&(v, _)| clean(v) / v_max).sum();
    let denom: f64 = terms
        .iter()
        .filter_map(|&(v, df)| {
            let u = clean(v) / v_max;
            (u > 0.0).then(|| (u * u) / df.max(1.0))
        })
        .sum();
    let df = if denom > 0.0 { ((u_sum * u_sum) / denom).max(1.0) } else { 1.0 };
    Some((v_max.sqrt() * u_sum.sqrt(), df))
}

/// Overflow- and underflow-safe Welch standard error and Welch–Satterthwaite `df` for two groups from
/// sample SDs and sizes; scales by `max(sd_a, sd_b)` before squaring. `None` only when both SDs are zero.
/// An overflowed (`+Inf`) SD gives `se = +Inf` (df of the infinite group) and a `NaN` SD gives
/// `(NaN, NaN)`, so a non-finite spread never reads as zero variance (pitfall #22).
pub fn welch_se_and_df_from_sds(sd_a: f64, na: f64, sd_b: f64, nb: f64) -> Option<(f64, f64)> {
    if sd_a.is_nan() || sd_b.is_nan() {
        return Some((f64::NAN, f64::NAN));
    }
    let s_max = sd_a.max(sd_b);
    if s_max == f64::INFINITY {
        let inf_term = |sd: f64| if sd.is_infinite() { f64::INFINITY } else { 0.0 };
        return scaled_satterthwaite(&[(inf_term(sd_a), na - 1.0), (inf_term(sd_b), nb - 1.0)]);
    }
    if s_max <= 0.0 {
        return None;
    }
    let (sa, sb) = (sd_a / s_max, sd_b / s_max);
    let (se, df) = scaled_satterthwaite(&[((sa * sa) / na, na - 1.0), ((sb * sb) / nb, nb - 1.0)])?;
    Some((s_max * se, df))
}

/// Owned canonical categorical level token of a [`Cell`] (see `Cell::categorical_token`).
pub fn mv_cell_token(cell: &Cell) -> Option<String> {
    cell.categorical_token().map(std::borrow::Cow::into_owned)
}

/// Advance sorted combination `idx` (strictly increasing indices in `0..n`) to the next
/// lexicographic combination. Returns `false` when `idx` is already the final combination or
/// `idx.len() > n`.
pub fn next_combination(idx: &mut [usize], n: usize) -> bool {
    let k = idx.len();
    if k > n {
        return false;
    }
    for i in (0..k).rev() {
        let Some(&val) = idx.get(i) else {
            return false;
        };
        if val < n - k + i {
            let next_val = val + 1;
            if let Some(slot) = idx.get_mut(i) {
                *slot = next_val;
            }
            for j in (i + 1)..k {
                let prev = idx.get(j - 1).copied().unwrap_or(0);
                if let Some(slot) = idx.get_mut(j) {
                    *slot = prev + 1;
                }
            }
            return true;
        }
    }
    false
}

/// Attach shared post-analysis notes and assumption disclosures to a computed [`ResultSheet`].
pub fn finalize_result_sheet(out: &mut ResultSheet, kind: &AnalysisKind) {
    attach_positive_dependence_note(out, kind);
    if !matches!(kind, AnalysisKind::PowerAnalysis(_) | AnalysisKind::PValueStack(_)) {
        crate::assumptions::append_uncheckable_assumptions(&mut out.checklist, None);
    }
    attach_stated_null_and_assumptions(out, kind);
}

fn attach_stated_null_and_assumptions(out: &mut ResultSheet, _kind: &AnalysisKind) {
    let Some(spec) = curvebook_doc::test_assumptions_for_result(out) else {
        return;
    };
    const TITLE: &str = "Null hypothesis and supporting assumptions";
    if out.checklist.iter().any(|c| c.assumption == TITLE) {
        return;
    }
    out.checklist.push(checklist_item(TITLE, ChecklistStatus::Info, Some(String::from(spec.test_label)), spec.format_summary()));
}

fn attach_positive_dependence_note(out: &mut ResultSheet, kind: &AnalysisKind) {
    let procedure = match kind {
        AnalysisKind::OneWayAnova(a) => Some(crate::multiplicity::MultiplicityProcedure::from(a.multiplicity.method)),
        AnalysisKind::FactorialAnova(f) => Some(crate::multiplicity::MultiplicityProcedure::from(f.multiplicity.method)),
        AnalysisKind::NestedComparison(n) => Some(crate::multiplicity::MultiplicityProcedure::from(n.multiplicity.method)),
        AnalysisKind::Ancova(a) => Some(crate::multiplicity::MultiplicityProcedure::from(a.multiplicity.method)),
        AnalysisKind::MultipleRowTTests(m) => Some(crate::multiplicity::MultiplicityProcedure::from(m.multiplicity.method)),
        AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            Some(crate::multiplicity::MultiplicityProcedure::from(multiplicity.method))
        }
        _ => None,
    };
    if let Some(proc) = procedure
        && let Some(note) = crate::multiplicity::positive_dependence_note(proc)
    {
        for tab in &mut out.tabs {
            if tab.kind == ResultTabKind::MultipleComparisons && !tab.footnotes.iter().any(|f| f == note) {
                tab.footnotes.push(String::from(note));
            }
        }
    }
}

pub use curvebook_math::{format_checklist_p_clause, format_p_clause_from_str};

#[cfg(test)]
mod tests {
    use curvebook_doc::{CiBound, ResultCell};

    use super::{ci_cell, finite_ci_cell, welch_satterthwaite_terms, welch_se_and_df_from_sds};

    #[test]
    fn finite_ci_cell_distinguishes_missing_nan_from_open_infinity() {
        assert_eq!(finite_ci_cell(1.0, 2.0), ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.0), upper: CiBound::Finite(2.0) });
        assert_eq!(finite_ci_cell(f64::NEG_INFINITY, 2.0), ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.0) });
        assert_eq!(finite_ci_cell(1.0, f64::INFINITY), ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.0), upper: CiBound::Open });
        assert_eq!(finite_ci_cell(f64::NAN, 2.0), ResultCell::Empty);
        assert_eq!(finite_ci_cell(1.0, f64::NAN), ResultCell::Empty);
        // `ci_cell` maps NaN bounds to `CiBound::Unavailable` and ±Inf to `CiBound::Open`.
        assert_eq!(ci_cell(f64::NAN, 2.0), ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Finite(2.0) });
        assert_eq!(ci_cell(f64::NEG_INFINITY, 2.0), ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.0) });
    }

    /// `CB-1102`: an overflowed (`+Inf`) variance or SD must give `se = +Inf`, never `se = 0`, and a `NaN`
    /// one must propagate; negative terms still count as zero and finite inputs are unchanged.
    #[test]
    fn welch_helpers_propagate_non_finite_variances_instead_of_zeroing_them() {
        let (se, df) = welch_satterthwaite_terms(&[(f64::INFINITY, 4.0), (1.0, 9.0)]);
        assert!(se == f64::INFINITY && df == 4.0, "Inf term: se={se}, df={df}");
        let (se, df) = welch_satterthwaite_terms(&[(f64::INFINITY, 4.0), (f64::INFINITY, 2.0)]);
        assert!(se == f64::INFINITY && df == 2.0, "two Inf terms: se={se}, df={df}");
        for bad in [f64::NAN, f64::NEG_INFINITY] {
            let (se, df) = welch_satterthwaite_terms(&[(bad, 4.0), (1.0, 9.0)]);
            assert!(se.is_nan() && df.is_nan(), "{bad} term: se={se}, df={df}");
        }
        assert_eq!(welch_satterthwaite_terms(&[(-1.0, 4.0), (0.0, 9.0)]), (0.0, 9.0));
        // oracle: analytical Welch-Satterthwaite identity for equal terms (v, df): se = sqrt(2v), df = 2*df.
        let (se, df) = welch_satterthwaite_terms(&[(2.0, 5.0), (2.0, 5.0)]);
        assert!((se - 2.0).abs() < 1e-12 && (df - 10.0).abs() < 1e-12, "equal terms: se={se}, df={df}");

        let (se, df) = welch_se_and_df_from_sds(f64::INFINITY, 3.0, 1.0, 5.0).expect("Inf SD is not zero variance");
        assert!(se == f64::INFINITY && df == 2.0, "Inf SD: se={se}, df={df}");
        let (se, df) = welch_se_and_df_from_sds(f64::NAN, 3.0, 1.0, 5.0).expect("NaN SD is not zero variance");
        assert!(se.is_nan() && df.is_nan(), "NaN SD: se={se}, df={df}");
        assert_eq!(welch_se_and_df_from_sds(0.0, 3.0, 0.0, 5.0), None);
        // Near-overflow but finite SDs still scale without overflow: se = 1e308 * sqrt(1/2 + 1/2).
        let (se, df) = welch_se_and_df_from_sds(1e308, 2.0, 1e308, 2.0).expect("finite SDs");
        assert!((se - 1e308).abs() <= 1e293 && (df - 2.0).abs() < 1e-12, "1e308 SDs: se={se}, df={df}");
    }
}

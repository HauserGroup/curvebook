//! Repeated/tied abscissa (`X`) accounting and `SP8.1` disclosure helpers for Area Under the Curve.
//!
//! References:
//! - Yeh, K. C., & Kwan, K. C. (1978). A comparison of numerical integrating algorithms by
//!   trapezoidal, Lagrange, and spline approximation. *Journal of Pharmacokinetics and
//!   Biopharmaceutics*, 6(1), 79-98. `doi:10.1007/bf01066064`.
//! - Bailer, A. J. (1988). Testing for the equality of area under the curves when using destructive
//!   measurement techniques. *Journal of Pharmacokinetics and Biopharmaceutics*, 16(3), 303-309.
//!   `doi:10.1007/bf01062139`.

use curvebook_doc::{AreaUnderCurveSpec, AucReplicateMode, ChecklistItem, ChecklistStatus, ResultScalarEntry, XColumnMode, XyTable};
use curvebook_math::normalize_zero;

use super::auc::format_compact_f64;

/// Count rows with non-numeric text in the `X` column that cannot be parsed as finite numbers.
pub(super) fn count_non_numeric_x_rows(xy: &XyTable) -> usize {
    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        return 0;
    }
    let mut count = 0_usize;
    for row in 0..xy.row_count() {
        let Some(subcells) = xy.x_cells.get(row) else {
            continue;
        };
        let has_non_numeric_text = subcells.iter().any(|cell| !cell.excluded && cell.active_text().is_some());
        if has_non_numeric_text && xy.x_summary_at(row).ok().flatten().is_none() {
            count += 1;
        }
    }
    count
}

/// Summary of duplicate/tied *X* coordinates collapsed by arithmetic averaging of *Y* before
/// trapezoidal integration.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct TiedXSummary {
    /// Total number of excess duplicate observations averaged into existing distinct *X* knots.
    pub(super) excess_observations: usize,
    /// Distinct *X* values that appeared more than once (ordered ascending).
    pub(super) repeated_xs: Vec<f64>,
}

impl TiedXSummary {
    /// Count repeated *X* values in a slice already sorted ascending by *X*.
    pub(super) fn from_sorted_xs(xs: impl IntoIterator<Item = f64>) -> Self {
        let mut excess_observations = 0_usize;
        let mut repeated_xs = Vec::new();
        let mut prev_x: Option<f64> = None;
        let mut recorded_prev = false;
        for x in xs {
            if prev_x == Some(x) {
                excess_observations = excess_observations.saturating_add(1);
                if !recorded_prev {
                    repeated_xs.push(x);
                    recorded_prev = true;
                }
            } else {
                prev_x = Some(x);
                recorded_prev = false;
            }
        }
        Self { excess_observations, repeated_xs }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.excess_observations == 0
    }
}

/// Count repeated/tied *X* rows among active rows in an [`XyTable`] (ignoring replicate subcolumns
/// within the same row so normal triplicate curves are not misclassified as tied *X* rows).
pub(super) fn tied_x_from_active_rows(xy: &XyTable, active_rows: &[bool]) -> TiedXSummary {
    let mut xs = Vec::new();
    for (row, &is_active) in active_rows.iter().enumerate() {
        if !is_active {
            continue;
        }
        if let Ok(Some(x)) = xy.x_summary_at(row)
            && x.is_finite()
        {
            xs.push(normalize_zero(x));
        }
    }
    xs.sort_by(f64::total_cmp);
    TiedXSummary::from_sorted_xs(xs)
}

/// Build an `Info` checklist item when contributing knots lack a finite point SE (`n = 1`).
pub(super) fn build_missing_se_checklist_item(affected: &[(&str, &[f64])]) -> Option<ChecklistItem> {
    if affected.is_empty() {
        return None;
    }
    const MAX_LISTED_SERIES: usize = 12;
    const MAX_LISTED_KNOTS: usize = 8;
    let mut parts = Vec::with_capacity(affected.len().min(MAX_LISTED_SERIES));
    for &(title, xs) in affected.iter().take(MAX_LISTED_SERIES) {
        let mut x_strs: Vec<String> = xs.iter().take(MAX_LISTED_KNOTS).map(|&x| format_compact_f64(x)).collect();
        if xs.len() > MAX_LISTED_KNOTS {
            x_strs.push(format!("... ({} knots total)", xs.len()));
        }
        parts.push(format!("{title} (X = {})", x_strs.join(", ")));
    }
    let overflow =
        if affected.len() > MAX_LISTED_SERIES { format!("; ... and {} more series", affected.len() - MAX_LISTED_SERIES) } else { String::new() };
    let summary = format!("{}{overflow}", parts.join("; "));
    Some(ChecklistItem {
        assumption: String::from("Point SE availability (n = 1 knots)"),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(summary.clone()),
        explanation: format!(
            "Net Area SE was left blank for {} series because at least one contributing knot lacked a finite point SE (for example n = 1 replicate or non-parametric summary): {summary}.",
            affected.len()
        ),
        remediation: None,
    })
}

/// Format an explicit footnote describing repeated *X* averaging and the executed SE rule.
pub(super) fn format_tied_x_footnote(total_excess: usize, affected_series: usize, spec: &AreaUnderCurveSpec) -> String {
    let se_rule = match spec.effective_replicate_mode() {
        AucReplicateMode::IndependentCohortsBailer => "point SEs at tied knots were propagated under independent-cohort Bailer (1988) assumptions",
        AucReplicateMode::RowMeanOnly => "row-mean-only mode omitted Bailer (1988) net-area SEs",
        AucReplicateMode::PerSubject => "repeated timepoints were averaged within each subject before per-subject integration",
    };
    format!(
        "Repeated/tied X values averaged: {total_excess} duplicate observation(s) across {affected_series} series were collapsed by taking the arithmetic mean of Y at each distinct sorted X before trapezoidal integration (Yeh & Kwan 1978); {se_rule}."
    )
}

/// Build an `Info` checklist item disclosing every series with repeated/tied *X* coordinates.
pub(super) fn build_tied_x_checklist_item(affected: &[(&str, &TiedXSummary)], spec: &AreaUnderCurveSpec) -> Option<ChecklistItem> {
    if affected.is_empty() {
        return None;
    }
    let total_excess: usize = affected.iter().map(|(_, s)| s.excess_observations).sum();
    let mut parts = Vec::with_capacity(affected.len().min(12));
    for &(title, summary) in affected.iter().take(12) {
        let mut xs: Vec<String> = summary.repeated_xs.iter().take(8).map(|&x| format_compact_f64(x)).collect();
        if summary.repeated_xs.len() > 8 {
            xs.push(format!("... ({} distinct tied X)", summary.repeated_xs.len()));
        }
        parts.push(format!("{title} ({} duplicate(s) at X = {})", summary.excess_observations, xs.join(", ")));
    }
    let overflow = if affected.len() > 12 { format!("; ... and {} more series", affected.len() - 12) } else { String::new() };
    let explanation = format!("{} Detail: {}{overflow}.", format_tied_x_footnote(total_excess, affected.len(), spec), parts.join("; "));
    Some(ChecklistItem {
        assumption: String::from("Repeated/tied X values averaged"),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(format!("{total_excess} duplicate X observation(s) averaged across {} series", affected.len())),
        explanation,
        remediation: None,
    })
}

/// Push `RepeatedXValuesAveraged` scalar for each series with excess duplicate *X* observations.
pub(super) fn push_tied_x_scalar(scalars: &mut Vec<ResultScalarEntry>, ds_idx: usize, summary: &TiedXSummary) {
    if !summary.is_empty() {
        scalars.push(ResultScalarEntry {
            key: String::from("RepeatedXValuesAveraged"),
            data_set_index: Some(ds_idx),
            value: summary.excess_observations as f64,
            units: None,
        });
    }
}

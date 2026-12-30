//! Monte Carlo summary statistics, result-tab builders, and analyzable output table assembly.
//!
//! # References
//! - Hyndman, R. J., & Fan, Y. (1996). Sample quantiles in statistical packages. *The American
//!   Statistician*, 50(4), 361–365. <https://doi.org/10.1080/00031305.1996.10473566>
//! - Wilson, E. B. (1927). Probable inference, the law of succession, and statistical inference.
//!   *Journal of the American Statistical Association*, 22(158), 209–212.
//!   <https://doi.org/10.1080/01621459.1927.10502953>
//! - Robert, C. P., & Casella, G. (2004). *Monte Carlo Statistical Methods* (2nd ed.). Springer.
//!   <https://doi.org/10.1007/978-1-4757-4145-2>

use curvebook_doc::{
    Cell, ChecklistItem, ChecklistStatus, CiBound, DataSheet, ErrorCode, MonteCarloSpec, MultipleVariablesTable, ResultCell, ResultScalarEntry,
    ResultSheet, ResultStatus, ResultTab, ResultTabKind, TableArchetype, VariableColumn, VariableRole,
};
use curvebook_math::{quantile_type6_sorted, sorted_finite};
use curvebook_transform::wilson_score_ci;

use super::{MonteCarloCounts, MonteCarloExecError, PreviewRow, ResolvedTrackedScalar};

pub(super) struct DistSummary {
    n: usize,
    pub(super) mean: f64,
    pub(super) sd: Option<f64>,
    pub(super) sem: Option<f64>,
    pub(super) median: f64,
    q1: f64,
    q3: f64,
    pub(super) iqr: Option<f64>,
    min: f64,
    max: f64,
    p025: f64,
    p975: f64,
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn summarize_distribution(values: &[f64]) -> Option<DistSummary> {
    if values.is_empty() {
        return None;
    }
    let sorted = sorted_finite(values);
    if sorted.is_empty() {
        return None;
    }
    let n = sorted.len();
    let moments = curvebook_math::sum::SummaryMoments::from_slice(&sorted).ok()?;
    let mean = moments.mean;
    let sd = moments.sample_sd().ok().filter(|v| v.is_finite());
    let sem = moments.sem().ok().filter(|v| v.is_finite());
    let min = *sorted.first()?;
    let max = *sorted.last()?;
    let median = quantile_type6_sorted(&sorted, 0.5).unwrap_or(min);
    let q1 = quantile_type6_sorted(&sorted, 0.25).unwrap_or(min);
    let q3 = quantile_type6_sorted(&sorted, 0.75).unwrap_or(max);
    let iqr = Some(q3 - q1).filter(|v| v.is_finite());
    let p025 = quantile_type6_sorted(&sorted, 0.025).unwrap_or(min);
    let p975 = quantile_type6_sorted(&sorted, 0.975).unwrap_or(max);
    Some(DistSummary { n, mean, sd, sem, median, q1, q3, iqr, min, max, p025, p975 })
}

/// Aggregated inputs for [`build_monte_carlo_result_sheet`].
pub(super) struct MonteCarloSummaryInput<'a> {
    pub(super) existing: &'a ResultSheet,
    pub(super) mc: &'a MonteCarloSpec,
    pub(super) bootstrap_unit: Option<ChecklistItem>,
    pub(super) tracked: &'a [ResolvedTrackedScalar],
    pub(super) exclude_flagged: bool,
    pub(super) counts: &'a MonteCarloCounts,
    pub(super) first_failure_message: Option<&'a str>,
    pub(super) all_samples: &'a [Vec<f64>],
    pub(super) hit_samples: &'a [Vec<f64>],
    pub(super) not_hit_samples: &'a [Vec<f64>],
    pub(super) preview_all: &'a [PreviewRow],
    pub(super) preview_hits: &'a [PreviewRow],
    pub(super) preview_not_hits: &'a [PreviewRow],
    pub(super) analyzable_rows: &'a [(usize, bool, Vec<f64>)],
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn build_monte_carlo_result_sheet(input: MonteCarloSummaryInput<'_>) -> Result<ResultSheet, MonteCarloExecError> {
    let MonteCarloSummaryInput {
        existing,
        mc,
        bootstrap_unit,
        tracked,
        exclude_flagged,
        counts,
        first_failure_message,
        all_samples,
        hit_samples,
        not_hit_samples,
        preview_all,
        preview_hits,
        preview_not_hits,
        analyzable_rows,
    } = input;
    let mut result = ResultSheet::new(existing.analysis.clone()).map_err(|e| MonteCarloExecError::Domain(e.to_string()))?;

    let hit_rate = (counts.retained > 0).then_some((counts.hits as f64) / (counts.retained as f64));
    let hit_rate_pct = hit_rate.map(|r| r * 100.0);
    let alpha = existing.analysis.confidence_level.alpha();
    let hit_ci = if counts.retained > 0 { wilson_score_ci(counts.hits as f64, counts.retained as f64, alpha) } else { None };

    // 1. Overview tab.
    let mut overview_footnotes =
        vec![format!("Deterministic SplitMix64/Xoshiro256** per-iteration seed schedule anchored at master seed {}.", mc.seed)];
    if mc.hit_rules.is_empty() {
        overview_footnotes.push(String::from("No hit rules configured; all retained iterations satisfy the empty predicate conjunction."));
    }
    if exclude_flagged {
        overview_footnotes
            .push(String::from("Flagged, ambiguous, and non-converged nonlinear fits were excluded from All, Hits, and Not Hits summaries."));
    } else if counts.retained_flagged > 0 {
        overview_footnotes.push(format!(
            "{} retained iteration(s) had flagged, ambiguous, or non-converged nonlinear fits (flagged-fit exclusion was off).",
            counts.retained_flagged
        ));
    }
    let ci_cell = match hit_ci {
        Some((lo, hi)) if lo.is_finite() && hi.is_finite() => {
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo * 100.0), upper: CiBound::Finite(hi * 100.0) }
        }
        _ => ResultCell::Empty,
    };
    let conf_pct_label = format!("{}% CI (Wilson) for Hit rate (%)", existing.analysis.confidence_level.percent());
    result.tabs.push(ResultTab {
        id: String::from("mc-overview"),
        title: String::from("Monte Carlo simulation overview"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Value")],
        row_labels: vec![
            String::from("Master seed"),
            String::from("Iterations requested"),
            String::from("Iterations simulated"),
            String::from("Retained iterations (All)"),
            String::from("Retained flagged iterations (Flagged/Ambiguous/Unconverged)"),
            String::from("Excluded iterations (Flagged/Ambiguous/Unconverged)"),
            String::from("Failed iterations"),
            String::from("Missing-scalar iterations"),
            String::from("Hits"),
            String::from("Not Hits"),
            String::from("Hit rate (proportion)"),
            String::from("Hit rate (%)"),
            conf_pct_label,
        ],
        rows: vec![
            vec![curvebook_doc::ResultCell::Text(mc.seed.to_string())],
            vec![num_cell(counts.requested as f64)],
            vec![num_cell(counts.completed as f64)],
            vec![num_cell(counts.retained as f64)],
            vec![num_cell(counts.retained_flagged as f64)],
            vec![num_cell(counts.excluded_flagged as f64)],
            vec![num_cell(counts.failed as f64)],
            vec![num_cell(counts.missing_scalar as f64)],
            vec![num_cell(counts.hits as f64)],
            vec![num_cell(counts.not_hits as f64)],
            vec![opt_num_cell(hit_rate)],
            vec![opt_num_cell(hit_rate_pct)],
            vec![ci_cell],
        ],
        footnotes: overview_footnotes,
    });

    // 2. Summary tabs: All, Hits, Not Hits (precompute partition summaries once to avoid redundant sorts).
    let all_summaries: Vec<Option<DistSummary>> = all_samples.iter().map(|vals| summarize_distribution(vals)).collect();
    let hit_summaries: Vec<Option<DistSummary>> = hit_samples.iter().map(|vals| summarize_distribution(vals)).collect();
    let not_hit_summaries: Vec<Option<DistSummary>> = not_hit_samples.iter().map(|vals| summarize_distribution(vals)).collect();

    result.tabs.push(build_summary_tab("mc-summary-all", "All — Summary", tracked, &all_summaries));
    result.tabs.push(build_summary_tab("mc-summary-hits", "Hits — Summary", tracked, &hit_summaries));
    result.tabs.push(build_summary_tab("mc-summary-not-hits", "Not Hits — Summary", tracked, &not_hit_summaries));

    // 3. Per-iteration diagnostic tabs: All, Hits, Not Hits.
    result.tabs.push(build_iterations_tab("mc-iterations-all", "All — Iterations", tracked, preview_all, counts.requested));
    result.tabs.push(build_iterations_tab("mc-iterations-hits", "Hits — Iterations", tracked, preview_hits, counts.hits));
    result.tabs.push(build_iterations_tab("mc-iterations-not-hits", "Not Hits — Iterations", tracked, preview_not_hits, counts.not_hits));

    // 4. Hookable scalars.
    result.scalars.extend([
        scalar_entry("Iterations", counts.requested as f64, None),
        scalar_entry("RetainedIterations", counts.retained as f64, None),
        scalar_entry("RetainedFlaggedIterations", counts.retained_flagged as f64, None),
        scalar_entry("ExcludedIterations", counts.excluded_flagged as f64, None),
        scalar_entry("FailedIterations", counts.failed as f64, None),
        scalar_entry("Hits", counts.hits as f64, None),
        scalar_entry("NotHits", counts.not_hits as f64, None),
    ]);
    if let Some(rate) = hit_rate {
        result.scalars.push(scalar_entry("HitRate", rate, None));
    }
    if let Some(pct) = hit_rate_pct {
        result.scalars.push(scalar_entry("HitRatePercent", pct, Some("%")));
    }
    let mut push_finite_scalar = |key: String, value: f64| {
        if value.is_finite() {
            result.scalars.push(scalar_entry(&key, value, None));
        }
    };
    for (idx, ts) in tracked.iter().enumerate() {
        if let Some(Some(s)) = all_summaries.get(idx) {
            push_finite_scalar(format!("{} (All Mean)", ts.label), s.mean);
            if let Some(sd) = s.sd {
                push_finite_scalar(format!("{} (All SD)", ts.label), sd);
            }
            push_finite_scalar(format!("{} (All Median)", ts.label), s.median);
        }
        if let Some(Some(s)) = hit_summaries.get(idx) {
            push_finite_scalar(format!("{} (Hits Mean)", ts.label), s.mean);
        }
        if let Some(Some(s)) = not_hit_summaries.get(idx) {
            push_finite_scalar(format!("{} (Not Hits Mean)", ts.label), s.mean);
        }
    }

    // 5. Checklist items.
    result.checklist.push(ChecklistItem {
        assumption: String::from("Deterministic Monte Carlo seed"),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(format!("seed = {}, iterations = {}", mc.seed, mc.iterations)),
        explanation: String::from("Per-iteration seeds are deterministically derived from the master seed for reproducible simulations."),
        remediation: None,
    });
    if let Some(item) = bootstrap_unit {
        result.checklist.push(item);
    }
    if exclude_flagged {
        let exclusion_note = if counts.excluded_flagged > 0 {
            format!(
                "{} iteration(s) with flagged, ambiguous, or non-converged nonlinear fits were excluded from Monte Carlo summary statistics. Inspect `All — Iterations` and tighten parameter bounds or initial guesses if the exclusion rate is high.",
                counts.excluded_flagged
            )
        } else {
            String::from("0 iterations had flagged, ambiguous, or non-converged nonlinear fits.")
        };
        result.checklist.push(ChecklistItem {
            assumption: String::from("Flagged-fit exclusion policy"),
            status: if counts.excluded_flagged == 0 { ChecklistStatus::Info } else { ChecklistStatus::Warn },
            diagnostic_metric: Some(format!("excluded = {} / {}", counts.excluded_flagged, counts.requested)),
            explanation: exclusion_note,
            remediation: None,
        });
    }
    if counts.retained_flagged > 0 {
        result.checklist.push(ChecklistItem {
            assumption: String::from("Retained flagged fits"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("retained_flagged = {} / {}", counts.retained_flagged, counts.retained)),
            explanation: format!(
                "{} of {} retained iteration(s) had flagged, ambiguous, or non-converged nonlinear fits and were included in the summary statistics. Inspect `All — Iterations` or enable flagged-fit exclusion to assess sensitivity.",
                counts.retained_flagged, counts.retained
            ),
            remediation: None,
        });
    }
    if counts.failed > 0 || counts.missing_scalar > 0 {
        let mut explanation = format!(
            "{} iteration(s) failed downstream execution and {} lacked a finite tracked scalar. Verify tracked scalar keys and simulation parameter ranges.",
            counts.failed, counts.missing_scalar
        );
        if let Some(first_err) = first_failure_message {
            explanation.push_str(" First error: ");
            explanation.push_str(first_err);
        }
        result.checklist.push(ChecklistItem {
            assumption: String::from("Iteration completion rate"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("failed = {}, missing_scalar = {}", counts.failed, counts.missing_scalar)),
            explanation,
            remediation: None,
        });
    }

    // 6. Analyzable MultipleVariables table for downstream plotting/descriptive stats.
    if let Some(ad) = build_analyzable_mc_table(existing, tracked, analyzable_rows) {
        result.analyzable_data = Some(ad);
    }

    if counts.retained == 0 {
        let mut message = format!(
            "Monte Carlo simulation retained 0 of {} iteration(s) (failed = {}, missing_scalar = {}, excluded_flagged = {}).",
            counts.requested, counts.failed, counts.missing_scalar, counts.excluded_flagged
        );
        if let Some(first_err) = first_failure_message {
            message.push_str(" First error: ");
            message.push_str(first_err);
        }
        result.status = ResultStatus::Failed { code: ErrorCode::SolverFailed, message };
    } else {
        result.status = ResultStatus::UpToDate;
    }
    Ok(result)
}

fn build_summary_tab(id: &str, title: &str, tracked: &[ResolvedTrackedScalar], summaries: &[Option<DistSummary>]) -> ResultTab {
    let headers = vec![
        String::from("N"),
        String::from("Mean"),
        String::from("SD"),
        String::from("SEM"),
        String::from("Median"),
        String::from("Q1"),
        String::from("Q3"),
        String::from("IQR"),
        String::from("Min"),
        String::from("Max"),
        String::from("2.5%"),
        String::from("97.5%"),
    ];
    let mut row_labels = Vec::with_capacity(tracked.len());
    let mut rows = Vec::with_capacity(tracked.len());
    for (idx, ts) in tracked.iter().enumerate() {
        row_labels.push(ts.label.clone());
        let row = match summaries.get(idx).and_then(Option::as_ref) {
            #[allow(clippy::cast_precision_loss)]
            Some(s) => vec![
                num_cell(s.n as f64),
                num_cell(s.mean),
                opt_num_cell(s.sd),
                opt_num_cell(s.sem),
                num_cell(s.median),
                num_cell(s.q1),
                num_cell(s.q3),
                opt_num_cell(s.iqr),
                num_cell(s.min),
                num_cell(s.max),
                num_cell(s.p025),
                num_cell(s.p975),
            ],
            None => vec![
                num_cell(0.0),
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
            ],
        };
        rows.push(row);
    }
    ResultTab {
        id: id.to_owned(),
        title: title.to_owned(),
        kind: ResultTabKind::MainSummary,
        column_headers: headers,
        row_labels,
        rows,
        footnotes: Vec::new(),
    }
}

fn build_iterations_tab(id: &str, title: &str, tracked: &[ResolvedTrackedScalar], preview: &[PreviewRow], total_in_partition: usize) -> ResultTab {
    let mut headers = Vec::with_capacity(tracked.len() + 3);
    headers.push(String::from("Iteration"));
    headers.push(String::from("Status"));
    headers.push(String::from("Hit"));
    for ts in tracked {
        headers.push(ts.label.clone());
    }
    let mut row_labels = Vec::with_capacity(preview.len());
    let mut rows = Vec::with_capacity(preview.len());
    for item in preview {
        row_labels.push(format!("Iter {}", item.iteration_1based));
        let mut row = Vec::with_capacity(headers.len());
        #[allow(clippy::cast_precision_loss)]
        row.push(num_cell(item.iteration_1based as f64));
        row.push(ResultCell::Text(item.status.to_owned()));
        row.push(match item.hit {
            Some(b) => ResultCell::Boolean(b),
            None => ResultCell::Empty,
        });
        for v in &item.values {
            row.push(opt_num_cell(*v));
        }
        rows.push(row);
    }
    let mut footnotes = Vec::new();
    if total_in_partition > preview.len() {
        footnotes.push(format!(
            "Showing first {} of {} iteration(s) in this partition (full sample summary is computed over all retained iterations).",
            preview.len(),
            total_in_partition
        ));
    }
    ResultTab { id: id.to_owned(), title: title.to_owned(), kind: ResultTabKind::Diagnostics, column_headers: headers, row_labels, rows, footnotes }
}

#[allow(clippy::cast_precision_loss)]
fn build_analyzable_mc_table(existing: &ResultSheet, tracked: &[ResolvedTrackedScalar], rows: &[(usize, bool, Vec<f64>)]) -> Option<DataSheet> {
    if rows.is_empty() {
        return None;
    }
    let n = rows.len();
    let mut variables = Vec::with_capacity(tracked.len() + 2);

    let mut iter_col = VariableColumn::new("Iteration", n).ok()?;
    iter_col.lock_role(VariableRole::Continuous);
    let mut hit_col = VariableColumn::new("Hit", n).ok()?;
    hit_col.lock_role(VariableRole::Categorical);

    let mut scalar_cols = Vec::with_capacity(tracked.len());
    for ts in tracked {
        let mut col = VariableColumn::new(ts.label.clone(), n).ok()?;
        col.lock_role(VariableRole::Continuous);
        scalar_cols.push(col);
    }

    for (r_idx, (iter_1based, is_hit, vals)) in rows.iter().enumerate() {
        if let Some(cell) = iter_col.cells.get_mut(r_idx) {
            *cell = Cell::number(*iter_1based as f64);
        }
        if let Some(cell) = hit_col.cells.get_mut(r_idx) {
            *cell = Cell::text(if *is_hit { "Hit" } else { "Not Hit" });
        }
        for (s_idx, &v) in vals.iter().enumerate() {
            if let Some(cell) = scalar_cols.get_mut(s_idx).and_then(|c| c.cells.get_mut(r_idx)) {
                *cell = if v.is_finite() { Cell::number(v) } else { Cell::empty() };
            }
        }
    }

    variables.push(iter_col);
    variables.push(hit_col);
    variables.extend(scalar_cols);

    let mv = MultipleVariablesTable { row_titles: vec![String::new(); n], row_titles_expanded: false, variables };
    const SUFFIX: &str = "_mc_samples";
    let max_prefix_bytes = curvebook_doc::error::MAX_SHEET_ID_BYTES.saturating_sub(SUFFIX.len());
    let prefix_end =
        existing.id.as_str().char_indices().map(|(i, c)| i + c.len_utf8()).take_while(|&end| end <= max_prefix_bytes).last().unwrap_or(0);
    let prefix = existing.id.as_str().get(..prefix_end).unwrap_or("");
    let out_id = format!("{prefix}{SUFFIX}");
    let out_title = format!("{} — Samples", existing.title());
    DataSheet::new(out_id, out_title, TableArchetype::MultipleVariables(mv)).ok()
}

fn num_cell(value: f64) -> ResultCell {
    if value.is_finite() { ResultCell::Number { value, prefix: None, units: None } } else { ResultCell::Empty }
}

fn opt_num_cell(value: Option<f64>) -> ResultCell {
    match value.filter(|v| v.is_finite()) {
        Some(v) => num_cell(v),
        None => ResultCell::Empty,
    }
}

fn scalar_entry(key: &str, value: f64, units: Option<&str>) -> ResultScalarEntry {
    ResultScalarEntry { key: key.to_owned(), data_set_index: None, value, units: units.map(str::to_owned) }
}

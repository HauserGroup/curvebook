//! Shared diagnostic-plot result resolution, cell-source extraction, and subtype dispatch.

mod actual_vs_predicted;
mod contrast_forest;
mod dendrogram;
mod estimation_plot;
mod gap_statistic;
mod heatmap;
mod heatmap_grid;
mod homoscedasticity;
mod param_corr_heatmap;
mod pca_biplot;
mod residual_vs_row;
mod residuals_qq;
mod roc_forest;
pub(super) mod scatter_common;
mod volcano_ba;

use curvebook_doc::{
    AnalysisKind, DataSheet, GraphSheet, MultipleVariablesTable, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
    SheetId, TableArchetype,
};

pub(super) use actual_vs_predicted::compile_actual_vs_predicted_plot;
pub(super) use dendrogram::compile_dendrogram_plot;
pub(super) use estimation_plot::compile_estimation_plot;
pub(super) use gap_statistic::compile_gap_statistic_plot;
pub(super) use heatmap::compile_heatmap;
pub(super) use homoscedasticity::compile_homoscedasticity_plot;
pub(super) use param_corr_heatmap::compile_parameter_correlation_heatmap;
pub(super) use pca_biplot::compile_pca_biplot;
pub(super) use residual_vs_row::compile_residual_vs_row_plot;
pub(super) use residuals_qq::{compile_lognormal_qq_plot, compile_normal_qq_plot, compile_residual_plot};
pub(super) use roc_forest::{compile_forest_plot, compile_roc_curve};
pub(super) use scatter_common::without_inherited_x_title;
pub(super) use volcano_ba::{compile_bland_altman, compile_volcano};

pub(super) fn volcano_thresholds(spec: &curvebook_doc::GraphSpec, is_difference_units: bool) -> (Option<(f64, f64)>, f64) {
    let volc = &spec.volcano;
    let cuts = match (volc.fc_lower, volc.fc_upper) {
        (Some(lo), Some(hi)) if lo.abs() <= 1e-12 && hi.abs() <= 1e-12 => None,
        (Some(lo), Some(hi)) => Some((lo, hi)),
        (Some(lo), None) if lo.abs() <= 1e-12 => None,
        (Some(lo), None) => Some((-lo.abs(), lo.abs())),
        (None, Some(hi)) if hi.abs() <= 1e-12 => None,
        (None, Some(hi)) => Some((-hi.abs(), hi.abs())),
        (None, None) => {
            let mut fc_cuts: Vec<f64> = spec.x_axis.thresholds.iter().map(|t| t.value).filter(|v| v.is_finite()).collect();
            fc_cuts.sort_by(f64::total_cmp);
            match fc_cuts.as_slice() {
                [neg, pos, ..] => Some((*neg, *pos)),
                [one] => Some((-one.abs(), one.abs())),
                [] => (!is_difference_units).then_some((-1.0, 1.0)),
            }
        }
    };
    let p_cut = spec.y_axis.thresholds.first().map_or_else(|| -(0.05_f64.log10()), |t| t.value);
    (cuts, p_cut)
}

pub(super) fn volcano_result_neg_log10_threshold(res: &ResultSheet) -> Option<f64> {
    let raw = match &res.analysis.kind {
        AnalysisKind::MultipleRowTTests(mr) => mr.multiplicity.threshold,
        AnalysisKind::PValueStack(ps) => ps.threshold,
        AnalysisKind::OneWayAnova(s) => {
            if curvebook_stats::anova::executed_one_way_multiplicity_method(s).is_fdr() {
                s.multiplicity.threshold
            } else {
                res.analysis.confidence_level.alpha()
            }
        }
        AnalysisKind::TwoGroupComparison(s) if s.method.is_one_sample() => {
            s.multiplicity.effective_significance_alpha(res.analysis.confidence_level.alpha())
        }
        kind => kind
            .multiplicity_spec()
            .map_or_else(|| res.analysis.confidence_level.alpha(), |m| m.effective_significance_alpha(res.analysis.confidence_level.alpha())),
    };
    (raw.is_finite() && raw > 0.0 && raw < 1.0).then(|| -raw.log10())
}

/// Resolve the active volcano-plot fold-change cutoffs `(lower, upper)` matching the exact
/// rendering logic (including `(Some(0.0), Some(0.0))` meaning explicit no cutoff; `CB-1808`).
#[must_use]
pub fn resolve_volcano_fc_cutoffs(graph: &GraphSheet, doc: &ProjectDocument) -> Option<(f64, f64)> {
    let is_diff = volcano_ba::volcano_is_difference_units(graph, doc);
    volcano_thresholds(&graph.spec, is_diff).0
}

use crate::scene::{ChartWarning, SourceCellId};

// ============================================================================
// 2. All 13 DiagnosticPlotKinds
// ============================================================================

const GLM_DIAG_TAB_IDS: &[&str] = &["glm-linear-diagnostics", "glm-logistic-diagnostics", "glm-poisson-diagnostics", "glm-negbin-diagnostics"];

fn find_preferred_diag_tab(
    res: &ResultSheet,
    is_preferred: impl Fn(&ResultTab) -> bool,
    is_eligible: impl Fn(&ResultTab) -> bool,
) -> Option<&ResultTab> {
    if matches!(res.analysis.kind, AnalysisKind::BlandAltman(_)) {
        return None;
    }
    res.tabs
        .iter()
        .find(|t| is_preferred(t))
        .or_else(|| res.tabs.iter().find(|t| t.kind == ResultTabKind::Residuals && is_eligible(t)))
        .or_else(|| res.tabs.iter().find(|t| t.kind == ResultTabKind::Diagnostics && is_eligible(t)))
}

fn warn_pre_summarized_summary_only(warnings: &mut Vec<ChartWarning>) {
    warnings.push(ChartWarning::new(
        "pre_summarized_summary_only",
        "pre-summarized table uses only the primary summary value (subcolumn 0) without replicate dispersion",
    ));
}

/// Say how many rows of `ds` are not in the figure because a value in one of `cols` is blank or excluded.
///
/// A row without any value is an empty row of the table, so it is not counted.
pub(super) fn warn_incomplete_rows(ds: &DataSheet, cols: &[usize], warnings: &mut Vec<ChartWarning>) {
    let value = |r: usize, c: usize| -> Option<f64> {
        let first_of = |sets: &[curvebook_doc::DataSetColumn]| sets.get(c)?.cells.get(r)?.first()?.active_number();
        match &ds.archetype {
            TableArchetype::MultipleVariables(mv) => mv.variables.get(c)?.cells.get(r)?.active_number(),
            TableArchetype::Column(t) => first_of(&t.data_sets),
            TableArchetype::Grouped(t) => first_of(&t.data_sets),
            TableArchetype::Xy(t) => first_of(&t.data_sets),
            _ => None,
        }
        .filter(|v| v.is_finite())
    };
    let cols: Vec<usize> = cols.iter().copied().filter(|&c| c < ds.archetype.column_count()).collect();
    let incomplete = (0..ds.archetype.row_count())
        .filter(|&r| {
            let found = cols.iter().filter(|&&c| value(r, c).is_some()).count();
            found > 0 && found < cols.len()
        })
        .count();
    if incomplete > 0 {
        let message = format!("{incomplete} row(s) left out of the figure because a value is missing or excluded");
        push_unique_warning(warnings, "incomplete_rows_omitted", message);
    }
}

fn push_unique_warning(warnings: &mut Vec<ChartWarning>, code: &'static str, message: String) {
    if !warnings.iter().any(|w| w.code == code && w.message == message) {
        warnings.push(ChartWarning::new(code, message));
    }
}

fn raw_matching_results<'a>(graph: &GraphSheet, doc: &'a ProjectDocument) -> Vec<&'a ResultSheet> {
    if let Some(direct) = doc.result_sheet(&graph.spec.primary_source_sheet_id) {
        return vec![direct];
    }
    doc.result_sheets.iter().filter(|r| r.analysis.source_sheet_id.as_ref() == Some(&graph.spec.primary_source_sheet_id)).collect()
}

fn matching_results<'a>(graph: &GraphSheet, doc: &'a ProjectDocument) -> Vec<&'a ResultSheet> {
    raw_matching_results(graph, doc).into_iter().filter(|r| r.has_displayable_output()).collect()
}

fn find_matching_result_where<'a>(graph: &GraphSheet, doc: &'a ProjectDocument, pred: impl Fn(&ResultSheet) -> bool) -> Option<&'a ResultSheet> {
    matching_results(graph, doc).into_iter().find(|r| pred(r))
}

fn find_matching_result_where_checked<'a>(
    graph: &GraphSheet,
    doc: &'a ProjectDocument,
    warnings: &mut Vec<ChartWarning>,
    pred: impl Fn(&ResultSheet) -> bool,
) -> Option<&'a ResultSheet> {
    let found = find_matching_result_where(graph, doc, &pred);
    if found.is_none() {
        let raw = raw_matching_results(graph, doc);
        if let Some(failed) = raw.iter().copied().find(|r| matches!(r.status, ResultStatus::Failed { .. }) && pred(r)) {
            push_unique_warning(warnings, "failed_result_sheet", format!("result sheet '{}' failed; omitted stale analysis results", failed.id));
        } else if let Some(pending) = raw.iter().copied().find(|r| !r.has_displayable_output() && pred(r)) {
            push_unique_warning(
                warnings,
                "pending_analysis_result",
                format!("result sheet '{}' is pending recalculation; omitted stale analysis results", pending.id),
            );
        }
    }
    found
}

fn has_blocked_matching_result(graph: &GraphSheet, doc: &ProjectDocument, pred: impl Fn(&ResultSheet) -> bool) -> bool {
    raw_matching_results(graph, doc).into_iter().any(|r| !r.has_displayable_output() && pred(r))
}

/// Returns `true` when `graph` directly links to a `ResultSheet` that must not fall back to raw
/// `DataSheet` observations for residual/Q-Q diagnostics (excludes derived `analyzable_data`
/// transform tables, `UpToDate` raw-distribution `DescriptiveStats` sheets, and `BlandAltman`
/// sheets whose pair-coordinate tab is explicitly skipped by residual/Q-Q builders).
fn blocks_raw_fallback_for_linked_result(graph: &GraphSheet, doc: &ProjectDocument) -> bool {
    let Some(res) = doc.result_sheet(&graph.spec.primary_source_sheet_id) else {
        return false;
    };
    if res.analyzable_data.is_some() {
        return false;
    }
    if matches!(res.status, ResultStatus::Failed { .. }) || !res.has_displayable_output() {
        return true;
    }
    !matches!(res.analysis.kind, AnalysisKind::DescriptiveStats(_) | AnalysisKind::BlandAltman(_))
}

fn warn_linked_result_without_diagnostic(graph: &GraphSheet, doc: &ProjectDocument, label: &str, warnings: &mut Vec<ChartWarning>) {
    let Some(res) = doc.result_sheet(&graph.spec.primary_source_sheet_id) else {
        return;
    };
    if matches!(res.status, ResultStatus::Failed { .. }) {
        push_unique_warning(warnings, "failed_result_sheet", format!("result sheet '{}' failed; omitted stale analysis results", res.id));
    } else if !res.has_displayable_output() {
        push_unique_warning(
            warnings,
            "pending_analysis_result",
            format!("result sheet '{}' is pending recalculation; omitted stale analysis results", res.id),
        );
    } else {
        push_unique_warning(
            warnings,
            "missing_diagnostic_tab",
            format!("result sheet '{}' has no usable {label}; raw observations are not substituted", res.id),
        );
    }
}

fn find_matching_result_checked<'a>(graph: &GraphSheet, doc: &'a ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<&'a ResultSheet> {
    find_matching_result_where_checked(graph, doc, warnings, |_| true)
}

#[derive(Debug, Clone)]
struct DiagPoint {
    x: f64,
    y: f64,
    label: Option<String>,
    source: SourceCellId,
    series_label: String,
}

fn active_xy_pairs_with_sources(sheet_id: &SheetId, xy: &curvebook_doc::XyTable, data_set: usize) -> Vec<(f64, f64, SourceCellId, String)> {
    let Some(ds) = xy.data_sets.get(data_set) else {
        return Vec::new();
    };
    let label = ds.title.clone();
    let mut out = Vec::new();
    for (row, subcells) in ds.cells.iter().enumerate() {
        let Some(x) = xy.x_summary_at(row).ok().flatten().filter(|v| v.is_finite()) else {
            continue;
        };
        if xy.y_subcolumn_mode.is_pre_summarized() {
            if let Some(mean) = subcells.first().and_then(|c| c.active_number()).filter(|v| v.is_finite()) {
                out.push((x, mean, SourceCellId { sheet_id: sheet_id.clone(), row, col: data_set, subcol: 0 }, label.clone()));
            }
        } else {
            for (subcol, cell) in subcells.iter().enumerate() {
                if let Some(y) = cell.active_number().filter(|v| v.is_finite()) {
                    out.push((x, y, SourceCellId { sheet_id: sheet_id.clone(), row, col: data_set, subcol }, label.clone()));
                }
            }
        }
    }
    out
}

fn active_mv_xy_pairs_with_sources(
    sheet_id: &SheetId,
    mv: &MultipleVariablesTable,
    xi: usize,
    yi: usize,
    default_y_label: &str,
) -> (Vec<(f64, f64, SourceCellId, String)>, String) {
    let y_lbl = mv.variables.get(yi).map_or_else(|| String::from(default_y_label), |v| v.title.clone());
    let raw = (0..mv.row_count())
        .filter_map(|r| {
            let x = mv.variables.get(xi)?.cells.get(r)?.active_number().filter(|v| v.is_finite())?;
            let y = mv.variables.get(yi)?.cells.get(r)?.active_number().filter(|v| v.is_finite())?;
            Some((x, y, SourceCellId { sheet_id: sheet_id.clone(), row: r, col: yi, subcol: 0 }, y_lbl.clone()))
        })
        .collect();
    (raw, y_lbl)
}

fn ols_residuals(pairs: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let n = pairs.len();
    if n < 2 {
        return pairs.to_vec();
    }
    let nf = n as f64;
    let mx = pairs.iter().map(|p| p.0).sum::<f64>() / nf;
    let my = pairs.iter().map(|p| p.1).sum::<f64>() / nf;
    let sxx = pairs.iter().map(|p| (p.0 - mx) * (p.0 - mx)).sum::<f64>();
    let sxy = pairs.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>();
    let x_scale_sq = pairs.iter().map(|p| p.0 * p.0).fold(0.0_f64, f64::max);
    let sxx_tol = x_scale_sq * f64::EPSILON * f64::EPSILON;
    let slope = if sxx.is_finite() && sxx > sxx_tol {
        let s = sxy / sxx;
        if s.is_finite() { s } else { 0.0 }
    } else {
        0.0
    };
    let intercept = my - slope * mx;
    pairs
        .iter()
        .map(|&(x, y)| {
            let y_hat = intercept + slope * x;
            (y_hat, y - y_hat)
        })
        .collect()
}

fn ols_diag_points(pairs: Vec<(f64, f64, SourceCellId, String)>, map_xy: impl Fn(usize, f64, f64, f64) -> (f64, f64)) -> Vec<DiagPoint> {
    let raw: Vec<(f64, f64)> = pairs.iter().map(|(x, y, _, _)| (*x, *y)).collect();
    ols_residuals(&raw)
        .into_iter()
        .zip(pairs)
        .enumerate()
        .map(|(i, ((fitted, resid), (_, obs_y, source, series_label)))| {
            let (x, y) = map_xy(i, fitted, resid, obs_y);
            DiagPoint { x, y, label: None, source, series_label }
        })
        .collect()
}

fn collect_grid_values_with_sources(
    sheet_id: &SheetId,
    data_sets: &[curvebook_doc::DataSetColumn],
    row_count: usize,
    col_idx: usize,
    is_pre_summarized: bool,
    include_replicates: bool,
) -> (Vec<(f64, SourceCellId)>, String) {
    let mut out = Vec::new();
    let c = col_idx.min(data_sets.len().saturating_sub(1));
    let label = data_sets.get(c).map_or_else(|| format!("Group {}", c + 1), |d| d.title.clone());
    if let Some(d) = data_sets.get(c) {
        for r in 0..row_count {
            let Some(row_cells) = d.cells.get(r) else {
                continue;
            };
            if include_replicates && !is_pre_summarized {
                for (subcol, cell) in row_cells.iter().enumerate() {
                    if let Some(v) = cell.active_number().filter(|x| x.is_finite()) {
                        out.push((v, SourceCellId { sheet_id: sheet_id.clone(), row: r, col: c, subcol }));
                    }
                }
            } else if let Some(v) = row_cells.first().and_then(|cell| cell.active_number()).filter(|x| x.is_finite()) {
                out.push((v, SourceCellId { sheet_id: sheet_id.clone(), row: r, col: c, subcol: 0 }));
            }
        }
    }
    (out, label)
}

fn collect_ds_active_point_sources(ds: &DataSheet, col_idx: usize, include_replicates: bool) -> (Vec<SourceCellId>, String) {
    if include_replicates {
        let (vals, label) = collect_ds_active_values_with_sources(ds, col_idx);
        return (vals.into_iter().map(|(_, src)| src).collect(), label);
    }
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let mut out = Vec::new();
            let c = col_idx.min(xy.data_sets.len().saturating_sub(1));
            let label = xy.data_sets.get(c).map_or_else(|| String::from("Y"), |d| d.title.clone());
            if let Some(d) = xy.data_sets.get(c) {
                for r in 0..xy.row_count() {
                    if !xy.x_summary_at(r).ok().flatten().is_some_and(f64::is_finite) {
                        continue;
                    }
                    let Some(row_cells) = d.cells.get(r) else {
                        continue;
                    };
                    let has_active = if xy.y_subcolumn_mode.is_pre_summarized() {
                        row_cells.first().and_then(|cell| cell.active_number()).is_some_and(f64::is_finite)
                    } else {
                        row_cells.iter().any(|cell| cell.active_number().is_some_and(f64::is_finite))
                    };
                    if has_active {
                        out.push(SourceCellId { sheet_id: ds.id.clone(), row: r, col: c, subcol: 0 });
                    }
                }
            }
            (out, label)
        }
        TableArchetype::Column(col) => {
            let (vals, lbl) =
                collect_grid_values_with_sources(&ds.id, &col.data_sets, col.row_count(), col_idx, col.subcolumn_mode.is_pre_summarized(), false);
            (vals.into_iter().map(|(_, s)| s).collect(), lbl)
        }
        TableArchetype::Grouped(g) => {
            let (vals, lbl) =
                collect_grid_values_with_sources(&ds.id, &g.data_sets, g.row_count(), col_idx, g.subcolumn_mode.is_pre_summarized(), false);
            (vals.into_iter().map(|(_, s)| s).collect(), lbl)
        }
        TableArchetype::MultipleVariables(_) => {
            let (vals, lbl) = collect_ds_active_values_with_sources(ds, col_idx);
            (vals.into_iter().map(|(_, s)| s).collect(), lbl)
        }
        _ => (Vec::new(), String::new()),
    }
}

fn is_ds_pre_summarized(ds: &DataSheet) -> bool {
    curvebook_doc::table_is_summary_only(ds)
}

fn collect_ds_active_values_with_sources(ds: &DataSheet, col_idx: usize) -> (Vec<(f64, SourceCellId)>, String) {
    let mut out = Vec::new();
    match &ds.archetype {
        TableArchetype::Column(col) => {
            collect_grid_values_with_sources(&ds.id, &col.data_sets, col.row_count(), col_idx, col.subcolumn_mode.is_pre_summarized(), true)
        }
        TableArchetype::Grouped(g) => {
            collect_grid_values_with_sources(&ds.id, &g.data_sets, g.row_count(), col_idx, g.subcolumn_mode.is_pre_summarized(), true)
        }
        TableArchetype::MultipleVariables(mv) => {
            let c = col_idx.min(mv.variables.len().saturating_sub(1));
            let label = mv.variables.get(c).map_or_else(|| format!("Var {}", c + 1), |v| v.title.clone());
            if let Some(v) = mv.variables.get(c) {
                for r in 0..mv.row_count() {
                    if let Some(val) = v.cells.get(r).and_then(|cell| cell.active_number()).filter(|x| x.is_finite()) {
                        out.push((val, SourceCellId { sheet_id: ds.id.clone(), row: r, col: c, subcol: 0 }));
                    }
                }
            }
            (out, label)
        }
        TableArchetype::Xy(xy) => {
            let c = col_idx.min(xy.data_sets.len().saturating_sub(1));
            let pairs = active_xy_pairs_with_sources(&ds.id, xy, c);
            let label = xy.data_sets.get(c).map_or_else(|| String::from("Y"), |d| d.title.clone());
            out.extend(pairs.into_iter().map(|(_, y, src, _)| (y, src)));
            (out, label)
        }
        _ => (out, String::new()),
    }
}

pub(super) fn resolve_source_data_sheet_checked<'a>(
    graph: &GraphSheet,
    doc: &'a ProjectDocument,
    warnings: &mut Vec<ChartWarning>,
) -> Option<&'a DataSheet> {
    crate::resolve_data_sheet_or_upstream_with_warnings(doc, &graph.spec.primary_source_sheet_id, Some(warnings))
}

fn resolve_analysis_source_data_sheet<'a>(res: &ResultSheet, graph: &GraphSheet, doc: &'a ProjectDocument) -> Option<&'a DataSheet> {
    res.analysis
        .source_sheet_id
        .as_ref()
        .and_then(|src| doc.data_sheet(src).or_else(|| crate::resolve_data_sheet_or_upstream(doc, src)))
        .or_else(|| crate::resolve_data_sheet_or_upstream(doc, &graph.spec.primary_source_sheet_id))
}

fn is_subcolumn_series_label(label: &str, base_title: &str) -> bool {
    !base_title.is_empty()
        && label
            .strip_prefix(base_title)
            .and_then(|rest| rest.strip_prefix(':'))
            .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
}

pub(super) fn resolve_diagnostic_dataset_index(graph: &GraphSheet, doc: &ProjectDocument, res: Option<&ResultSheet>) -> usize {
    if let Some(first) = graph.spec.series.first() {
        return first.data_set_index;
    }
    let resolved_res = res.or_else(|| doc.result_sheet(&graph.spec.primary_source_sheet_id));
    if let Some(r) = resolved_res {
        if let Some(&first) = r.analysis.selected_data_sets.first() {
            return first;
        }
        if r.is_computed_readable()
            && let Some(first) = r.scalars.iter().find_map(|s| s.data_set_index)
        {
            return first;
        }
    }
    0
}

fn resolve_selected_dataset_from_seen(res: &ResultSheet, graph: &GraphSheet, doc: &ProjectDocument, seen: &[String]) -> Option<String> {
    let ds_idx = resolve_diagnostic_dataset_index(graph, doc, Some(res));
    let mut fallback_offset = 0usize;
    if let Some(ds) = resolve_analysis_source_data_sheet(res, graph, doc) {
        let desired_title = match &ds.archetype {
            TableArchetype::Column(col) => col.data_sets.get(ds_idx).map(|d| d.title.as_str()),
            TableArchetype::Grouped(g) => g.data_sets.get(ds_idx).map(|d| d.title.as_str()),
            TableArchetype::Xy(xy) => {
                if matches!(&res.analysis.kind, AnalysisKind::DescriptiveStats(desc) if desc.include_x_column) {
                    let x_title = if xy.x_title.trim().is_empty() { "X" } else { xy.x_title.trim() };
                    fallback_offset = seen.iter().take_while(|s| s.as_str() == x_title || is_subcolumn_series_label(s, x_title)).count();
                }
                xy.data_sets.get(ds_idx).map(|d| d.title.as_str())
            }
            TableArchetype::MultipleVariables(mv) => mv.variables.get(ds_idx).map(|v| v.title.as_str()),
            _ => None,
        };
        if let Some(title) = desired_title {
            if let Some(exact) = seen.iter().find(|s| s.as_str() == title) {
                return Some(exact.clone());
            }
            if let Some(subcol) = seen.iter().find(|s| is_subcolumn_series_label(s, title)) {
                return Some(subcol.clone());
            }
        }
    }
    let fallback_slice = seen.get(fallback_offset..).filter(|s| !s.is_empty()).unwrap_or(seen);
    fallback_slice.get(ds_idx).or_else(|| fallback_slice.first()).cloned()
}

fn selected_dataset_label_in_tab(
    res: &ResultSheet,
    tab: &ResultTab,
    ds_col: Option<usize>,
    graph: &GraphSheet,
    doc: &ProjectDocument,
) -> Option<String> {
    let dc = ds_col?;
    let mut seen: Vec<String> = Vec::new();
    for row in &tab.rows {
        if let Some(ResultCell::Text(s)) = row.get(dc)
            && !s.is_empty()
            && !seen.iter().any(|existing| existing == s)
        {
            seen.push(s.clone());
        }
    }
    if seen.len() <= 1 {
        return seen.into_iter().next();
    }
    resolve_selected_dataset_from_seen(res, graph, doc, &seen)
}

fn row_label_dataset_prefix(lbl: &str) -> Option<(&str, usize)> {
    let (prefix, num_str) = lbl.rsplit_once(" #")?;
    let trimmed = prefix.trim();
    if trimmed.is_empty() {
        return None;
    }
    let idx = num_str.trim().parse::<usize>().ok()?;
    (idx >= 1).then_some((trimmed, idx - 1))
}

fn selected_dataset_prefix_in_row_labels(res: &ResultSheet, tab: &ResultTab, graph: &GraphSheet, doc: &ProjectDocument) -> Option<String> {
    let mut seen: Vec<String> = Vec::new();
    for lbl in &tab.row_labels {
        if let Some((prefix, _)) = row_label_dataset_prefix(lbl)
            && !seen.iter().any(|existing| existing == prefix)
        {
            seen.push(prefix.to_owned());
        }
    }
    if seen.len() <= 1 {
        return None;
    }
    resolve_selected_dataset_from_seen(res, graph, doc, &seen)
}

fn tab_row_matches_dataset(row: &[ResultCell], ds_col: Option<usize>, target_label: Option<&str>) -> bool {
    !matches!((ds_col, target_label), (Some(dc), Some(lbl)) if matches!(row.get(dc), Some(ResultCell::Text(t)) if t != lbl))
}

fn result_cell_num(cell: &ResultCell) -> Option<f64> {
    cell.as_f64().filter(|v| v.is_finite())
}

fn result_cell_p_or_num(cell: &ResultCell) -> Option<f64> {
    match cell {
        ResultCell::PValue { raw, .. } if raw.is_finite() => Some(*raw),
        _ => cell.as_f64().filter(|v| v.is_finite()),
    }
}

fn find_header_col(headers: &[String], pred: impl Fn(&str) -> bool) -> Option<usize> {
    headers.iter().position(|h| pred(&h.to_ascii_lowercase()))
}

fn find_dataset_col(headers: &[String]) -> Option<usize> {
    find_header_col(headers, |h| h == "data set" || h == "dataset" || h == "group")
}

fn extract_residuals_cols(headers: &[String]) -> (Option<usize>, Option<usize>, Option<usize>, Option<usize>) {
    let ds_col = find_dataset_col(headers);
    let y_col = find_header_col(headers, |h| {
        (h.contains("residual") || h.contains("resid"))
            && !h.contains("weighted")
            && !h.contains("studentized")
            && !h.contains("normal")
            && !h.contains("qq")
            && !h.contains("q-q")
            && !h.contains("expected")
            && !h.contains("abs")
            && !h.contains("squared")
    })
    .or_else(|| {
        find_header_col(headers, |h| {
            (h.contains("residual") || h.contains("resid")) && !h.contains("normal") && !h.contains("qq") && !h.contains("q-q")
        })
    });
    let x_col = find_header_col(headers, |h| {
        (h.contains("predicted") && !h.contains("class"))
            || h.contains("fitted")
            || h.contains("y_hat")
            || h.contains("yhat")
            || h.contains("y-hat")
            || h.contains('\u{0177}')
            || h.contains("model y")
    })
    .or_else(|| find_header_col(headers, |h| h.contains("predicted")))
    .or_else(|| find_header_col(headers, |h| h == "x" || h.starts_with("x ") || h.ends_with(" (x)")));
    let obs_col = find_header_col(headers, |h| h.contains("observed"));
    (ds_col, x_col, y_col, obs_col)
}

fn extract_filtered_tab_diag_points(
    res: &ResultSheet,
    tab: &ResultTab,
    ds_col: Option<usize>,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    mut row_xy: impl FnMut(usize, usize, &[ResultCell]) -> Option<(f64, f64)>,
) -> Vec<DiagPoint> {
    let target_label = selected_dataset_label_in_tab(res, tab, ds_col, graph, doc);
    let legacy_row_prefix = if ds_col.is_none() { selected_dataset_prefix_in_row_labels(res, tab, graph, doc) } else { None };
    let ds_idx = resolve_diagnostic_dataset_index(graph, doc, Some(res));
    let ds_opt = resolve_analysis_source_data_sheet(res, graph, doc);
    let fallback_sheet_id = ds_opt.map(|d| d.id.clone()).unwrap_or_else(|| graph.spec.primary_source_sheet_id.clone());

    let mut pairs: Vec<(usize, f64, f64)> = Vec::new();
    for (i, row) in tab.rows.iter().enumerate() {
        if !tab_row_matches_dataset(row, ds_col, target_label.as_deref()) {
            continue;
        }
        if let Some(prefix) = legacy_row_prefix.as_deref() {
            let row_lbl = tab.row_labels.get(i).map(String::as_str).unwrap_or("");
            if !matches!(row_label_dataset_prefix(row_lbl), Some((p, _)) if p == prefix) {
                continue;
            }
        }
        if let Some((xv, yv)) = row_xy(i, pairs.len(), row) {
            pairs.push((i, xv, yv));
        }
    }

    if pairs.is_empty() {
        return Vec::new();
    }

    let source_col = match &res.analysis.kind {
        AnalysisKind::GeneralizedLinearModel(glm) => glm.response_column,
        AnalysisKind::FactorialAnova(fac) => fac
            .response_column
            .or_else(|| {
                resolve_analysis_source_data_sheet(res, graph, doc).and_then(|ds| match &ds.archetype {
                    TableArchetype::MultipleVariables(mv) => mv
                        .variables
                        .iter()
                        .position(|v| matches!(v.role, curvebook_doc::VariableRole::Continuous | curvebook_doc::VariableRole::Calculated)),
                    _ => None,
                })
            })
            .unwrap_or(ds_idx),
        _ => ds_idx,
    };
    let (resolved_sources, series_label) = if let Some(ds) = ds_opt {
        let (all_rep_sources, lbl) = collect_ds_active_point_sources(ds, source_col, true);
        if all_rep_sources.len() == pairs.len() {
            (Some(all_rep_sources), lbl)
        } else {
            let (row_sources, lbl_row) = collect_ds_active_point_sources(ds, source_col, false);
            if row_sources.len() == pairs.len() { (Some(row_sources), lbl_row) } else { (None, lbl) }
        }
    } else {
        (None, target_label.clone().or_else(|| legacy_row_prefix.clone()).unwrap_or_else(|| graph.spec.title.clone()))
    };
    let resolved_label = if series_label.is_empty() { graph.spec.title.clone() } else { series_label };
    let filtered_by_dataset = target_label.is_some() || legacy_row_prefix.is_some();

    pairs
        .into_iter()
        .enumerate()
        .map(|(k, (tab_row_idx, x, y))| {
            let fallback_row = if filtered_by_dataset {
                tab.row_labels.get(tab_row_idx).and_then(|l| row_label_dataset_prefix(l).map(|(_, idx)| idx)).unwrap_or(k)
            } else {
                tab_row_idx
            };
            let source = resolved_sources.as_ref().and_then(|v| v.get(k)).cloned().unwrap_or(SourceCellId {
                sheet_id: fallback_sheet_id.clone(),
                row: fallback_row,
                col: source_col,
                subcol: 0,
            });
            DiagPoint { x, y, label: tab.row_labels.get(tab_row_idx).cloned(), source, series_label: resolved_label.clone() }
        })
        .collect()
}

fn extract_residuals_tab_points(res: &ResultSheet, tab: &ResultTab, graph: &GraphSheet, doc: &ProjectDocument) -> Vec<DiagPoint> {
    let (ds_col, x_col, y_col, obs_col) = extract_residuals_cols(&tab.column_headers);
    extract_filtered_tab_diag_points(res, tab, ds_col, graph, doc, |i, _, row| match (x_col, y_col, obs_col) {
        (Some(xc), Some(yc), _) => Some((result_cell_num(row.get(xc)?)?, result_cell_num(row.get(yc)?)?)),
        (Some(xc), None, Some(oc)) if xc != oc => {
            let fitted = result_cell_num(row.get(xc)?)?;
            let observed = result_cell_num(row.get(oc)?)?;
            Some((fitted, observed - fitted))
        }
        (None, Some(yc), _) => {
            let yv = result_cell_num(row.get(yc)?)?;
            let xv = row.iter().enumerate().find_map(|(ci, c)| if ci != yc { result_cell_num(c) } else { None }).unwrap_or((i + 1) as f64);
            Some((xv, yv))
        }
        _ => match (row.first().and_then(result_cell_num), row.get(1).and_then(result_cell_num)) {
            (Some(a), Some(b)) => Some((a, b)),
            (Some(r), None) => Some(((i + 1) as f64, r)),
            _ => None,
        },
    })
}

/// Extract result-bound [`DiagPoint`]s directly from [`ResultSheet::diagnostic_coordinates`]
/// (`R39.22`, `R38.39`), preserving dataset filtering and `SourceCellId` provenance with zero
/// raw-table fallback.
fn extract_diagnostic_coordinate_points(
    res: &ResultSheet,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    pick: impl Fn(&curvebook_doc::DiagnosticCoordinateRow) -> Option<(f64, f64)>,
) -> Option<(curvebook_doc::DiagnosticCoordinateSet, Vec<DiagPoint>)> {
    let coords = res.diagnostic_coordinates()?;
    let tab = res.tabs.iter().find(|t| t.id == coords.tab_id)?;
    let ds_col = find_dataset_col(&tab.column_headers);
    let target_label = selected_dataset_label_in_tab(res, tab, ds_col, graph, doc);
    let legacy_row_prefix = if ds_col.is_none() { selected_dataset_prefix_in_row_labels(res, tab, graph, doc) } else { None };
    let ds_idx = resolve_diagnostic_dataset_index(graph, doc, Some(res));
    let source_col = match &res.analysis.kind {
        AnalysisKind::GeneralizedLinearModel(glm) => glm.response_column,
        AnalysisKind::FactorialAnova(fac) => fac
            .response_column
            .or_else(|| {
                resolve_analysis_source_data_sheet(res, graph, doc).and_then(|ds| match &ds.archetype {
                    TableArchetype::MultipleVariables(mv) => mv
                        .variables
                        .iter()
                        .position(|v| matches!(v.role, curvebook_doc::VariableRole::Continuous | curvebook_doc::VariableRole::Calculated)),
                    _ => None,
                })
            })
            .unwrap_or(ds_idx),
        _ => ds_idx,
    };
    let fallback_sheet_id = coords.source_sheet_id.clone().unwrap_or_else(|| res.id.clone());
    let ds_opt = resolve_analysis_source_data_sheet(res, graph, doc);
    let (resolved_sources, ds_label) = if let Some(ds) = ds_opt {
        let (all_rep_sources, lbl) = collect_ds_active_point_sources(ds, source_col, true);
        let (row_sources, lbl_row) = collect_ds_active_point_sources(ds, source_col, false);
        (Some((all_rep_sources, row_sources)), if lbl.is_empty() { lbl_row } else { lbl })
    } else {
        (None, String::new())
    };
    let one_way_group_labels: Option<Vec<String>> = match (&res.analysis.kind, ds_opt) {
        (AnalysisKind::OneWayAnova(_), Some(ds)) if ds_col.is_none() && legacy_row_prefix.is_none() => {
            let cols: Vec<usize> = match &ds.archetype {
                TableArchetype::MultipleVariables(mv) => {
                    if res.analysis.selected_data_sets.is_empty() {
                        mv.variables
                            .iter()
                            .enumerate()
                            .filter(|(_, v)| !matches!(v.role, curvebook_doc::VariableRole::Categorical | curvebook_doc::VariableRole::Label))
                            .map(|(i, _)| i)
                            .collect()
                    } else {
                        res.analysis.selected_data_sets.iter().copied().filter(|&c| c < mv.variables.len()).collect()
                    }
                }
                TableArchetype::Column(col) => {
                    if res.analysis.selected_data_sets.is_empty() {
                        (0..col.data_sets.len()).collect()
                    } else {
                        res.analysis.selected_data_sets.iter().copied().filter(|&c| c < col.data_sets.len()).collect()
                    }
                }
                _ => Vec::new(),
            };
            let mut labels = Vec::new();
            for c in cols {
                let (vals, lbl) = collect_ds_active_values_with_sources(ds, c);
                for _ in vals {
                    labels.push(lbl.clone());
                }
            }
            (labels.len() == coords.rows.len()).then_some(labels)
        }
        _ => None,
    };
    let filtered: Vec<(usize, &curvebook_doc::DiagnosticCoordinateRow, f64, f64)> = coords
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| match &target_label {
            Some(want) => row.data_set_label.as_deref().is_none_or(|got| got == want.as_str()),
            None => true,
        })
        .filter(|(_, row)| match legacy_row_prefix.as_deref() {
            Some(prefix) => matches!(row_label_dataset_prefix(&row.row_label), Some((p, _)) if p == prefix),
            None => true,
        })
        .filter_map(|(idx, row)| {
            let (x, y) = pick(row)?;
            (x.is_finite() && y.is_finite()).then_some((idx, row, x, y))
        })
        .collect();
    if filtered.is_empty() {
        return Some((coords, Vec::new()));
    }
    let matched_sources = resolved_sources.as_ref().and_then(|(all_rep, row_only)| {
        if all_rep.len() == filtered.len() {
            Some(all_rep.as_slice())
        } else if row_only.len() == filtered.len() {
            Some(row_only.as_slice())
        } else {
            None
        }
    });
    let default_label =
        if !ds_label.is_empty() { ds_label } else { target_label.clone().or(legacy_row_prefix.clone()).unwrap_or_else(|| graph.spec.title.clone()) };
    let filtered_by_dataset = target_label.is_some() || legacy_row_prefix.is_some();
    let pts = filtered
        .into_iter()
        .enumerate()
        .map(|(k, (tab_row_idx, row, x, y))| {
            let fallback_row = if filtered_by_dataset {
                row_label_dataset_prefix(&row.row_label).map_or(row.row_order.saturating_sub(1), |(_, idx)| idx)
            } else {
                tab_row_idx
            };
            let source = matched_sources.and_then(|v| v.get(k)).cloned().unwrap_or(SourceCellId {
                sheet_id: fallback_sheet_id.clone(),
                row: fallback_row,
                col: source_col,
                subcol: 0,
            });
            let series_label = row
                .data_set_label
                .clone()
                .or_else(|| one_way_group_labels.as_ref().and_then(|v| v.get(tab_row_idx).cloned()))
                .unwrap_or_else(|| default_label.clone());
            DiagPoint { x, y, label: Some(row.row_label.clone()), source, series_label }
        })
        .collect();
    Some((coords, pts))
}

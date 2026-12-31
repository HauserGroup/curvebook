//! Shared `Group Descriptives` tab builder (`SC-A1.2`) for one-way, repeated-measures, nested,
//! and ANCOVA result sheets.
//!
//! References:
//! - Krzywinski, M., & Altman, N. (2013). Points of significance: Error bars. *Nature Methods*,
//!   10(10), 921–922.
//! - Hyndman, R. J., & Fan, Y. (1996). Sample quantiles in statistical packages. *The American
//!   Statistician*, 50(4), 361–365.
//! - Percie du Sert, N., et al. (2020). The ARRIVE guidelines 2.0. *PLOS Biology*, 18(7), e3000410.

use curvebook_doc::{AnalysisSpec, AncovaSpec, Cell, DataSheet, ResultCell, ResultSheet, ResultTab, ResultTabKind, SubcolumnMode, TableArchetype};
use curvebook_math::sum::SummaryMoments;
use curvebook_stats_core::common::{
    TabBuilder, count_cell, is_ignored_non_numeric_cell, mv_cell_token, num_cell, quantile_type6_sorted, text_cell, try_resolve_selected_indices,
};
use curvebook_stats_core::multiplicity::GroupComparisonInput;

use crate::ancova::AncovaObservations;

/// Descriptive payload for one group row.
pub(crate) enum GroupDescriptiveValues<'a> {
    Raw(&'a [f64]),
    PreSummarized { mean: f64, sd: Option<f64> },
}

/// One row of a shared `Group Descriptives` table (`SC-A1.2`).
pub(crate) struct GroupDescriptiveEntry<'a> {
    pub(crate) label: String,
    pub(crate) n: usize,
    pub(crate) pooled_measurements: Option<usize>,
    pub(crate) missing: usize,
    pub(crate) excluded: usize,
    pub(crate) values: GroupDescriptiveValues<'a>,
}

/// Build the canonical `group-descriptives` tab (`Group Descriptives`, `ResultTabKind::DescriptiveSummary`)
/// reporting `n` (independent units when nested/run-blocked, with optional `Measurements`),
/// `Missing`, `Excluded`, `Mean`, `SD (data spread)`, and Hyndman–Fan Type-6 `Median`.
pub(crate) fn build_group_descriptives_tab(group_header: &str, entries: &[GroupDescriptiveEntry<'_>], extra_footnotes: &[String]) -> ResultTab {
    let show_pooled = entries.iter().any(|e| e.pooled_measurements.is_some());
    let mut headers = vec![group_header, "n"];
    if show_pooled {
        headers.push("Measurements");
    }
    headers.extend(["Missing", "Excluded", "Mean", "SD (data spread)", "Median"]);
    let mut tab = TabBuilder::new("group-descriptives", "Group Descriptives", ResultTabKind::DescriptiveSummary).headers(headers);
    let mut has_empty = false;
    let mut has_single = false;
    let mut has_summary = false;

    for (idx, entry) in entries.iter().enumerate() {
        let mut row = Vec::with_capacity(if show_pooled { 8 } else { 7 });
        row.push(text_cell(entry.label.clone()));
        row.push(count_cell(entry.n));
        if show_pooled {
            row.push(entry.pooled_measurements.map_or(ResultCell::Empty, count_cell));
        }
        row.push(count_cell(entry.missing));
        row.push(count_cell(entry.excluded));

        if entry.n == 0 && entry.pooled_measurements.unwrap_or(0) == 0 {
            has_empty = true;
            row.extend([ResultCell::Empty, ResultCell::Empty, ResultCell::Empty]);
        } else {
            match entry.values {
                GroupDescriptiveValues::Raw(vals) => {
                    let (mean_c, sd_c) = match SummaryMoments::from_slice(vals) {
                        Ok(m) if entry.n >= 2 => (num_cell(m.mean), m.sample_sd().ok().map_or(ResultCell::Empty, num_cell)),
                        Ok(m) => {
                            has_single = true;
                            (num_cell(m.mean), ResultCell::Empty)
                        }
                        Err(_) => (ResultCell::Empty, ResultCell::Empty),
                    };
                    let mut sorted = vals.to_vec();
                    sorted.sort_by(f64::total_cmp);
                    let med_c = quantile_type6_sorted(&sorted, 0.5).map_or(ResultCell::Empty, num_cell);
                    row.extend([mean_c, sd_c, med_c]);
                }
                GroupDescriptiveValues::PreSummarized { mean, sd } => {
                    has_summary = true;
                    let mean_c = if mean.is_finite() { num_cell(mean) } else { ResultCell::Empty };
                    let sd_c = if entry.n >= 2 {
                        sd.filter(|v| v.is_finite()).map_or(ResultCell::Empty, num_cell)
                    } else {
                        has_single = true;
                        ResultCell::Empty
                    };
                    row.extend([mean_c, sd_c, text_cell("Unavailable (summary-only input)")]);
                }
            }
        }
        tab.push_row(format!("Group {}", idx + 1), row);
    }

    tab.push_footnote(
        "Mean and sample SD (data spread, n - 1) use compensated Neumaier summation; median uses Hyndman-Fan Type 6 (Krzywinski & Altman 2013; Hyndman & Fan 1996).",
    );
    if has_empty {
        tab.push_footnote("Groups with n = 0 omit mean, SD, and median.");
    }
    if has_single {
        tab.push_footnote("SD is undefined (omitted) for groups with n < 2.");
    }
    if has_summary {
        tab.push_footnote("Median is unavailable for pre-summarized input.");
    }
    for note in extra_footnotes {
        tab.push_footnote(note.clone());
    }
    tab.build()
}

/// Extract per-column `(raw_finite_values, excluded_or_non_numeric_count)` on the original data scale
/// for a `ColumnTable` or `MultipleVariablesTable` (used by one-way ANOVA variants including lognormal).
fn extract_unpaired_raw_column_descriptives(sheet: &DataSheet, col_idx: usize) -> (Vec<f64>, usize, usize) {
    let mut vals = Vec::new();
    let mut missing = 0_usize;
    let mut excluded = 0_usize;
    match &sheet.archetype {
        TableArchetype::Column(col_tab) => {
            if let Some(ds) = col_tab.data_sets.get(col_idx) {
                for cell in ds.cells.iter().flatten() {
                    if let Some(v) = cell.active_number().filter(|v| v.is_finite()) {
                        vals.push(v);
                    } else if cell.excluded {
                        excluded += 1;
                    } else if is_ignored_non_numeric_cell(cell) {
                        missing += 1;
                    }
                }
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            if let Some(var) = mv.variables.get(col_idx) {
                for cell in &var.cells {
                    if let Some(v) = cell.active_number().filter(|v| v.is_finite()) {
                        vals.push(v);
                    } else if cell.excluded {
                        excluded += 1;
                    } else if is_ignored_non_numeric_cell(cell) {
                        missing += 1;
                    }
                }
            }
        }
        _ => {}
    }
    (vals, missing, excluded)
}

/// Append `group-descriptives` for unpaired one-way ANOVA variants (raw and summary-only,
/// including lognormal reported on the original data scale).
pub(crate) fn append_one_way_group_descriptives(
    out: &mut ResultSheet,
    sheet: &DataSheet,
    group_inputs: &[GroupComparisonInput],
    is_summary: bool,
    is_lognormal: bool,
) {
    let mut extra = Vec::new();
    if is_lognormal {
        extra.push(String::from("Descriptives are reported on the original (untransformed) data scale."));
    }
    if is_summary {
        let entries: Vec<GroupDescriptiveEntry<'_>> = group_inputs
            .iter()
            .map(|g| {
                let (_, missing, excluded) = extract_unpaired_raw_column_descriptives(sheet, g.index);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let n = g.n.max(0.0).round() as usize;
                let sd = (n >= 2 && g.sd.is_finite()).then_some(g.sd);
                GroupDescriptiveEntry {
                    label: g.label.clone(),
                    n,
                    pooled_measurements: None,
                    missing,
                    excluded,
                    values: GroupDescriptiveValues::PreSummarized { mean: g.mean, sd },
                }
            })
            .collect();
        out.tabs.push(build_group_descriptives_tab("Group", &entries, &extra));
    } else {
        let owned: Vec<(String, Vec<f64>, usize, usize)> = group_inputs
            .iter()
            .map(|g| {
                let (vals, missing, excluded) = extract_unpaired_raw_column_descriptives(sheet, g.index);
                (g.label.clone(), vals, missing, excluded)
            })
            .collect();
        let entries: Vec<GroupDescriptiveEntry<'_>> = owned
            .iter()
            .map(|(label, vals, missing, excluded)| GroupDescriptiveEntry {
                label: label.clone(),
                n: vals.len(),
                pooled_measurements: None,
                missing: *missing,
                excluded: *excluded,
                values: GroupDescriptiveValues::Raw(vals),
            })
            .collect();
        out.tabs.push(build_group_descriptives_tab("Group", &entries, &extra));
    }
}

/// Append `group-descriptives` for repeated-measures one-way ANOVA and Friedman tests on a
/// `ColumnTable`, reporting original-scale active values and missing/excluded slots per condition.
pub(crate) fn append_rm_group_descriptives(
    out: &mut ResultSheet,
    col_tab: &curvebook_doc::ColumnTable,
    indices: &[usize],
    complete_block_n: Option<usize>,
    is_lognormal: bool,
) {
    let row_count = col_tab.row_count();
    let active_end = (0..row_count)
        .rfind(|&r| {
            indices.iter().any(|&c| col_tab.data_sets.get(c).and_then(|ds| ds.cell(r, 0)).is_some_and(|cell| cell.excluded || !cell.value.is_empty()))
        })
        .map_or(0, |r| r + 1);

    let owned: Vec<(String, Vec<f64>, usize, usize)> = indices
        .iter()
        .map(|&c| {
            let ds = &col_tab.data_sets[c];
            let label = if ds.title.trim().is_empty() { format!("Column {}", c + 1) } else { ds.title.trim().to_owned() };
            let mut vals = Vec::new();
            let mut missing = 0_usize;
            let mut excluded = 0_usize;
            for r in 0..active_end {
                match ds.cell(r, 0) {
                    Some(cell) => {
                        if let Some(v) = cell.active_number().filter(|v| v.is_finite()) {
                            vals.push(v);
                        } else if cell.excluded {
                            excluded += 1;
                        } else {
                            missing += 1;
                        }
                    }
                    None => missing += 1,
                }
            }
            (label, vals, missing, excluded)
        })
        .collect();

    let mut extra = Vec::new();
    if is_lognormal {
        extra.push(String::from("Descriptives are reported on the original (untransformed) data scale."));
    }
    if let Some(bn) = complete_block_n
        && owned.iter().any(|(_, vals, _, _)| vals.len() != bn)
    {
        extra.push(format!(
            "Descriptive condition counts (n) include all active values per condition; listwise model/test inference used {bn} complete subject block(s)."
        ));
    }
    let entries: Vec<GroupDescriptiveEntry<'_>> = owned
        .iter()
        .map(|(label, vals, missing, excluded)| GroupDescriptiveEntry {
            label: label.clone(),
            n: vals.len(),
            pooled_measurements: None,
            missing: *missing,
            excluded: *excluded,
            values: GroupDescriptiveValues::Raw(vals),
        })
        .collect();
    out.tabs.push(build_group_descriptives_tab("Condition", &entries, &extra));
}

/// Append `group-descriptives` for run-blocked one-way ANOVA on a `GroupedTable`.
pub(crate) fn append_run_blocked_group_descriptives(out: &mut ResultSheet, grouped: &curvebook_doc::GroupedTable, indices: &[usize]) {
    let owned: Vec<(String, Vec<f64>, usize, usize, usize)> = indices
        .iter()
        .map(|&c| {
            let ds = &grouped.data_sets[c];
            let label = if ds.title.trim().is_empty() { format!("Column {}", c + 1) } else { ds.title.trim().to_owned() };
            let mut vals = Vec::new();
            let mut active_runs = 0_usize;
            let mut missing = 0_usize;
            let mut excluded = 0_usize;
            for row in &ds.cells {
                let mut run_has_active = false;
                for cell in row {
                    if let Some(v) = cell.active_number().filter(|v| v.is_finite()) {
                        vals.push(v);
                        run_has_active = true;
                    } else if cell.excluded {
                        excluded += 1;
                    } else if is_ignored_non_numeric_cell(cell) {
                        missing += 1;
                    }
                }
                if run_has_active {
                    active_runs += 1;
                }
            }
            (label, vals, active_runs, missing, excluded)
        })
        .collect();
    let extra = vec![String::from(
        "n reports independent run blocks with active observations; Measurements pools all active technical replicates per condition (Mean/SD/Median summarize pooled measurements).",
    )];
    let entries: Vec<GroupDescriptiveEntry<'_>> = owned
        .iter()
        .map(|(label, vals, active_runs, missing, excluded)| GroupDescriptiveEntry {
            label: label.clone(),
            n: *active_runs,
            pooled_measurements: Some(vals.len()),
            missing: *missing,
            excluded: *excluded,
            values: GroupDescriptiveValues::Raw(vals),
        })
        .collect();
    out.tabs.push(build_group_descriptives_tab("Condition", &entries, &extra));
}

/// Append `group-descriptives` for nested ANOVA / nested t-test across selected groups.
pub(crate) fn append_nested_group_descriptives(out: &mut ResultSheet, nested: &curvebook_doc::NestedTable, selected_groups: &[usize]) {
    let owned: Vec<(String, Vec<f64>, usize, usize, usize)> = selected_groups
        .iter()
        .map(|&g_idx| {
            let group = &nested.groups[g_idx];
            let label = if group.title.trim().is_empty() { format!("Group {}", g_idx + 1) } else { group.title.trim().to_owned() };
            let mut vals = Vec::new();
            let mut missing = 0_usize;
            let mut excluded = 0_usize;
            for cell in group.cells.iter().flatten() {
                if let Some(v) = cell.active_number().filter(|v| v.is_finite()) {
                    vals.push(v);
                } else if cell.excluded {
                    excluded += 1;
                } else if is_ignored_non_numeric_cell(cell) {
                    missing += 1;
                }
            }
            let unit_n = group.active_unit_count();
            (label, vals, unit_n, missing, excluded)
        })
        .collect();
    let extra = vec![String::from(
        "n reports independent biological units with active observations; Measurements pools all active technical replicates per group (Mean/SD/Median summarize pooled measurements).",
    )];
    let entries: Vec<GroupDescriptiveEntry<'_>> = owned
        .iter()
        .map(|(label, vals, unit_n, missing, excluded)| GroupDescriptiveEntry {
            label: label.clone(),
            n: *unit_n,
            pooled_measurements: Some(vals.len()),
            missing: *missing,
            excluded: *excluded,
            values: GroupDescriptiveValues::Raw(vals),
        })
        .collect();
    out.tabs.push(build_group_descriptives_tab("Group", &entries, &extra));
}

/// Build the `group-descriptives` tab for ANCOVA reporting unadjusted response `Y` summary
/// statistics and per-group omitted counts.
pub(crate) fn build_ancova_group_descriptives_tab(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    ancova_spec: &AncovaSpec,
    obs: &AncovaObservations,
) -> ResultTab {
    let k = obs.group_levels.len();
    let mut vals_by_group: Vec<Vec<f64>> = vec![Vec::new(); k];
    for &(g_idx, _, y) in &obs.rows {
        if let Some(bucket) = vals_by_group.get_mut(g_idx) {
            bucket.push(y);
        }
    }
    let mut missing_by_group = vec![0_usize; k];
    let mut excluded_by_group = vec![0_usize; k];
    let mut unassigned_omitted = 0_usize;
    match &sheet.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let cell_has_entry = |c: Option<&Cell>| c.is_some_and(|cell| cell.excluded || !cell.is_empty());
            if let (Some(y_var), Some(g_var)) = (mv.variables.get(ancova_spec.response_column), mv.variables.get(ancova_spec.group_column)) {
                for r in 0..mv.row_count() {
                    let yc = y_var.cells.get(r);
                    let gc = g_var.cells.get(r);
                    let any_cov = ancova_spec.covariate_columns.iter().any(|&c| mv.variables.get(c).is_some_and(|v| cell_has_entry(v.cells.get(r))));
                    if !cell_has_entry(yc) && !cell_has_entry(gc) && !any_cov {
                        continue;
                    }
                    let y_ok = yc.and_then(Cell::active_number).filter(|v| v.is_finite()).is_some();
                    let covs_ok = ancova_spec
                        .covariate_columns
                        .iter()
                        .all(|&c| mv.variables.get(c).and_then(|v| v.cells.get(r)).and_then(Cell::active_number).filter(|v| v.is_finite()).is_some());
                    let g_idx_opt = gc.and_then(mv_cell_token).and_then(|tok| obs.group_levels.iter().position(|l| l == &tok));
                    if y_ok && covs_ok && g_idx_opt.is_some() {
                        continue;
                    }
                    if let Some(g_idx) = g_idx_opt {
                        let any_excl = yc.is_some_and(|c| c.excluded)
                            || ancova_spec
                                .covariate_columns
                                .iter()
                                .any(|&c| mv.variables.get(c).and_then(|v| v.cells.get(r)).is_some_and(|cell| cell.excluded));
                        if any_excl {
                            excluded_by_group[g_idx] += 1;
                        } else {
                            missing_by_group[g_idx] += 1;
                        }
                    } else {
                        unassigned_omitted += 1;
                    }
                }
            }
        }
        TableArchetype::Xy(xy) => {
            if let Ok(selected) = try_resolve_selected_indices(&spec.selected_data_sets, xy.data_sets.len()) {
                let y_subs = match xy.y_subcolumn_mode {
                    SubcolumnMode::Single => 1,
                    SubcolumnMode::RawReplicates(n) => n.max(1),
                    _ => 1,
                };
                for r in 0..xy.row_count() {
                    let x_ok = xy.x_summary_at(r).ok().flatten().filter(|v| v.is_finite()).is_some();
                    for (g_pos, &ds_idx) in selected.iter().enumerate() {
                        if let Some(sub_cells) = xy.data_sets.get(ds_idx).and_then(|ds| ds.cells.get(r)) {
                            for cell in sub_cells.iter().take(y_subs) {
                                if cell.excluded {
                                    if let Some(slot) = excluded_by_group.get_mut(g_pos) {
                                        *slot += 1;
                                    }
                                } else if (is_ignored_non_numeric_cell(cell) || (!x_ok && cell.active_number().is_some()))
                                    && let Some(slot) = missing_by_group.get_mut(g_pos)
                                {
                                    *slot += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }

    let mut extra = vec![format!(
        "Descriptives summarize the unadjusted response ({}) across complete ANCOVA observations; covariate-adjusted means appear in the Adjusted Group Means tab.",
        obs.response_name
    )];
    if unassigned_omitted > 0 {
        extra.push(format!("{unassigned_omitted} omitted row(s) lacked a valid group label and could not be attributed to an individual group."));
    }
    let header = if obs.group_name.trim().is_empty() { "Group" } else { obs.group_name.trim() };
    let entries: Vec<GroupDescriptiveEntry<'_>> = obs
        .group_levels
        .iter()
        .enumerate()
        .map(|(g, lbl)| GroupDescriptiveEntry {
            label: lbl.clone(),
            n: vals_by_group[g].len(),
            pooled_measurements: None,
            missing: missing_by_group[g],
            excluded: excluded_by_group[g],
            values: GroupDescriptiveValues::Raw(&vals_by_group[g]),
        })
        .collect();
    build_group_descriptives_tab(header, &entries, &extra)
}

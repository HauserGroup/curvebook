use curvebook_doc::{
    Cell, CellValue, ChecklistStatus, LevelNumbering, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, ObservationAccounting,
    ObservationAccountingKind, PValueFormat, PairwiseComparisonRecord, ResultCell, ResultSheet, ResultTabKind, SurvivalObservation, SurvivalStatus,
    VariableRole,
};
use curvebook_math::ConfidenceLevel;

use super::super::km::{
    compare_from_weighted_stats, hazard_ratio_from_stats, prepare_sorted_cohort, sweep_sorted_cohorts, trend_from_log_rank_stats,
};
use super::super::{KaplanMeierCohortResult, SurvivalComparisonResult, compare_rmst_groups, kaplan_meier_rmst_group, resolve_rmst_horizon};
use super::SurvivalStatusCoding;
use super::cox_sheet::cell_has_entry;
use crate::cox_ext::{median_survival_ratio_ci, parse_survival_status_with_policy};
use curvebook_stats_core::common::{
    TabBuilder, checklist_item, ci_cell, is_ignored_non_numeric_cell, mv_cell_token, num_cell, opt_ci_cell, opt_num_cell, p_cell_at_alpha,
    push_scalar, record_omitted_row_reason, try_resolve_selected_indices,
};
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::formula_design::build_level_index_map;
use curvebook_stats_core::multiplicity::{MultiplicityProcedure, adjust_p_values, adjust_sidak};

pub(super) struct MvKmSpec<'a> {
    pub(super) selected: &'a [usize],
    pub(super) mv_time_column: Option<usize>,
    pub(super) mv_status_column: Option<usize>,
    pub(super) mv_group_column: Option<usize>,
    pub(super) mv_status_columns: &'a [usize],
    pub(super) mv_group_columns: &'a [usize],
    pub(super) status_coding: SurvivalStatusCoding,
}

pub(super) struct KmEndpointData<'a> {
    pub(super) endpoint_groups: &'a [(Option<String>, Vec<usize>)],
    pub(super) indices: &'a [usize],
    pub(super) km_results: &'a [KaplanMeierCohortResult],
    pub(super) cohort_obs: &'a [Vec<SurvivalObservation>],
    pub(super) multi_status: bool,
}

pub(super) struct KmComparisonOpts<'a> {
    pub(super) log_rank_mantel_cox: bool,
    pub(super) gehan_breslow_wilcoxon: bool,
    pub(super) trend_test: bool,
    pub(super) ratio_median_ci: bool,
    pub(super) multiplicity: &'a curvebook_doc::MultiplicitySpec,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct KmFormatOpts {
    pub(super) p_fmt: PValueFormat,
    pub(super) confidence: ConfidenceLevel,
}

struct MvKmStatusCollectCtx<'a> {
    time_col: usize,
    status_col: usize,
    group_cols: &'a [usize],
    levels: &'a [String],
    level_index: &'a std::collections::HashMap<&'a str, usize>,
    multi_status: bool,
    active_end: Option<usize>,
    status_coding: SurvivalStatusCoding,
}

struct KmPairwiseEndpoint<'a> {
    indices: &'a [usize],
    km_results: &'a [KaplanMeierCohortResult],
    sorted_cohorts: &'a [&'a [(f64, SurvivalStatus)]],
    mult: &'a curvebook_doc::MultiplicitySpec,
    fmt: KmFormatOpts,
}

fn is_binary_status_column(mv: &MultipleVariablesTable, col_idx: usize, event_code: Option<f64>, censored_code: Option<f64>) -> bool {
    let Some(var) = mv.variables.get(col_idx) else {
        return false;
    };
    let ev = event_code.unwrap_or(1.0);
    let cens = censored_code.unwrap_or(0.0);
    let tol = 1e-12 * (1.0 + ev.abs().max(cens.abs()));
    let mut count = 0_usize;
    for cell in &var.cells {
        if cell.excluded || cell.is_empty() {
            continue;
        }
        match cell.value {
            CellValue::Number(v) if v.is_finite() && ((v - ev).abs() <= tol || (v - cens).abs() <= tol) => {
                count += 1;
            }
            _ => return false,
        }
    }
    count > 0
}

fn title_has_any(title: &str, hints: &[&str]) -> bool {
    let lower = title.to_ascii_lowercase();
    hints.iter().any(|h| lower.contains(h))
}

pub(super) struct MvKmExtraction {
    pub(super) cohorts: Vec<(usize, String, Vec<SurvivalObservation>)>,
    pub(super) endpoint_tags: Vec<Option<(usize, String)>>,
    pub(super) accounting: ObservationAccounting,
    pub(super) ignored_non_numeric: Vec<(String, usize)>,
    pub(super) multi_status: bool,
    /// Cohorts in the order that the control group and selected pairs count them; `None` without a group column.
    pub(super) numbering: Option<LevelNumbering>,
    pub(super) negative_time_rows: usize,
    pub(super) negative_time_by_cohort: Vec<(String, usize)>,
}

/// Every combination of included levels of `group_cols`, one name per column.
fn build_composite_group_levels(mv: &MultipleVariablesTable, group_cols: &[usize]) -> Vec<Vec<String>> {
    let mut acc: Vec<Vec<String>> = vec![Vec::new()];
    for &gc in group_cols {
        let lvls: Vec<String> = mv.variables[gc].ordered_levels().into_iter().filter(|l| l.included_count > 0).map(|l| l.level).collect();
        acc = acc
            .iter()
            .flat_map(|names| {
                lvls.iter().map(move |level| {
                    let mut next = names.clone();
                    next.push(level.clone());
                    next
                })
            })
            .collect();
    }
    acc
}

struct SingleStatusKmResult {
    cohorts: Vec<(Option<usize>, String, Vec<SurvivalObservation>)>,
    omitted_rows: Vec<(usize, (bool, bool, bool))>,
    negative_time_rows: Vec<usize>,
    negative_time_by_cohort: Vec<(String, usize)>,
    status_non_num: usize,
    status_excluded: usize,
}

fn parse_mv_km_obs(
    r: usize,
    tc: Option<&Cell>,
    sc: Option<&Cell>,
    coding: SurvivalStatusCoding,
    flags: (bool, bool),
    omitted_rows: &mut Vec<(usize, (bool, bool, bool))>,
    negative_time_rows: &mut Vec<usize>,
) -> Result<Option<SurvivalObservation>, StatsError> {
    let (row_has_excl, row_has_non_num) = flags;
    let (Some(t), Some(st)) = (tc.and_then(Cell::active_number), sc.and_then(Cell::active_number)) else {
        omitted_rows.push((r, (row_has_excl, row_has_non_num, false)));
        return Ok(None);
    };
    if !t.is_finite() {
        omitted_rows.push((r, (row_has_excl, true, false)));
        return Ok(None);
    }
    if t < 0.0 {
        omitted_rows.push((r, (row_has_excl, row_has_non_num, true)));
        negative_time_rows.push(r);
        return Ok(None);
    }
    let Some(status) = parse_survival_status_with_policy(st, coding.event_code, coding.censored_code, coding.treat_other_as)? else {
        omitted_rows.push((r, (row_has_excl, row_has_non_num, true)));
        return Ok(None);
    };
    Ok(Some(SurvivalObservation { row: r, time: curvebook_math::normalize_zero(t), status }))
}

fn collect_mv_km_for_status(mv: &MultipleVariablesTable, ctx: &MvKmStatusCollectCtx<'_>) -> Result<SingleStatusKmResult, StatsError> {
    let MvKmStatusCollectCtx { time_col, status_col, group_cols, levels, level_index, multi_status, active_end, status_coding } = *ctx;
    let time_var = &mv.variables[time_col];
    let status_var = &mv.variables[status_col];
    let mut omitted_rows: Vec<(usize, (bool, bool, bool))> = Vec::new();
    let mut negative_time_rows: Vec<usize> = Vec::new();
    let mut neg_by_bucket: Vec<usize> = vec![0; levels.len()];
    let mut ungrouped_neg_count = 0_usize;
    let (mut status_non_num, mut status_excluded) = (0_usize, 0_usize);
    let mut cohorts = Vec::new();

    if !group_cols.is_empty() {
        let mut buckets: Vec<Vec<SurvivalObservation>> = vec![Vec::new(); levels.len()];
        if let Some(end_row) = active_end {
            for r in 0..=end_row {
                let (tc, sc) = (time_var.cells.get(r), status_var.cells.get(r));
                let any_g = group_cols.iter().any(|&gc| cell_has_entry(mv.variables[gc].cells.get(r)));
                if !(cell_has_entry(tc) || cell_has_entry(sc) || any_g) {
                    continue;
                }
                let (t_excl, s_excl) = (tc.is_some_and(|c| c.excluded), sc.is_some_and(|c| c.excluded));
                let g_excl_count = group_cols.iter().filter(|&&gc| mv.variables[gc].cells.get(r).is_some_and(|c| c.excluded)).count();
                status_excluded += usize::from(s_excl);
                let row_has_excl = t_excl || s_excl || g_excl_count > 0;
                let (t_non_num, s_non_num) = (tc.is_some_and(is_ignored_non_numeric_cell), sc.is_some_and(is_ignored_non_numeric_cell));
                status_non_num += usize::from(s_non_num);
                let row_has_non_num = t_non_num || s_non_num;
                let mut toks = Vec::with_capacity(group_cols.len());
                for &gc in group_cols {
                    if let Some(tok) = mv.variables[gc].cells.get(r).and_then(mv_cell_token) {
                        toks.push(tok);
                    }
                }
                if g_excl_count > 0 || toks.len() != group_cols.len() {
                    omitted_rows.push((r, (row_has_excl, row_has_non_num, false)));
                    continue;
                }
                let pos_opt =
                    if toks.len() == 1 { level_index.get(toks[0].as_str()).copied() } else { level_index.get(toks.join(" / ").as_str()).copied() };
                let prev_neg_len = negative_time_rows.len();
                let Some(obs) =
                    parse_mv_km_obs(r, tc, sc, status_coding, (row_has_excl, row_has_non_num), &mut omitted_rows, &mut negative_time_rows)?
                else {
                    if negative_time_rows.len() > prev_neg_len
                        && let Some(pos) = pos_opt
                    {
                        neg_by_bucket[pos] += 1;
                    }
                    continue;
                };
                if let Some(pos) = pos_opt {
                    buckets[pos].push(obs);
                } else {
                    omitted_rows.push((r, (row_has_excl, row_has_non_num, false)));
                }
            }
        }
        for (pos, (lvl, obs)) in levels.iter().zip(buckets).enumerate() {
            if !obs.is_empty() {
                cohorts.push((Some(pos), if multi_status { format!("{}: {lvl}", status_var.title) } else { lvl.clone() }, obs));
            }
        }
    } else {
        let mut obs = Vec::new();
        if let Some(end_row) = active_end {
            for r in 0..=end_row {
                let (tc, sc) = (time_var.cells.get(r), status_var.cells.get(r));
                if !(cell_has_entry(tc) || cell_has_entry(sc)) {
                    continue;
                }
                let (t_excl, s_excl) = (tc.is_some_and(|c| c.excluded), sc.is_some_and(|c| c.excluded));
                status_excluded += usize::from(s_excl);
                let (t_non_num, s_non_num) = (tc.is_some_and(is_ignored_non_numeric_cell), sc.is_some_and(is_ignored_non_numeric_cell));
                status_non_num += usize::from(s_non_num);
                let prev_neg_len = negative_time_rows.len();
                if let Some(o) =
                    parse_mv_km_obs(r, tc, sc, status_coding, (t_excl || s_excl, t_non_num || s_non_num), &mut omitted_rows, &mut negative_time_rows)?
                {
                    obs.push(o);
                } else if negative_time_rows.len() > prev_neg_len {
                    ungrouped_neg_count += 1;
                }
            }
        }
        if !obs.is_empty() {
            let lbl = if multi_status {
                status_var.title.clone()
            } else if time_var.title.trim().is_empty() {
                String::from("Overall")
            } else {
                time_var.title.clone()
            };
            cohorts.push((None, lbl, obs));
        }
    }
    let negative_time_by_cohort: Vec<(String, usize)> = if !group_cols.is_empty() {
        levels
            .iter()
            .zip(neg_by_bucket)
            .filter(|(_, count)| *count > 0)
            .map(|(lvl, count)| (if multi_status { format!("{}: {lvl}", status_var.title) } else { lvl.clone() }, count))
            .collect()
    } else if ungrouped_neg_count > 0 {
        let lbl = if multi_status {
            status_var.title.clone()
        } else if time_var.title.trim().is_empty() {
            String::from("Overall")
        } else {
            time_var.title.clone()
        };
        vec![(lbl, ungrouped_neg_count)]
    } else {
        Vec::new()
    };
    Ok(SingleStatusKmResult { cohorts, omitted_rows, negative_time_rows, negative_time_by_cohort, status_non_num, status_excluded })
}

pub(super) fn extract_mv_km_cohorts(mv: &MultipleVariablesTable, spec: &MvKmSpec<'_>) -> Result<MvKmExtraction, StatsError> {
    let MvKmSpec { selected, mv_time_column, mv_status_column, mv_group_column, mv_status_columns, mv_group_columns, status_coding } = *spec;
    let SurvivalStatusCoding { event_code, censored_code, .. } = status_coding;
    for &idx in mv_time_column.iter().chain(mv_status_column.iter()).chain(mv_group_column.iter()).chain(mv_status_columns).chain(mv_group_columns) {
        if idx >= mv.variables.len() {
            return Err(StatsError::MissingColumn { index: idx });
        }
    }

    let pool = try_resolve_selected_indices(selected, mv.variables.len())?;

    let explicit_group_set: Vec<usize> = if !mv_group_columns.is_empty() {
        mv_group_columns.to_vec()
    } else if let Some(g) = mv_group_column {
        vec![g]
    } else {
        Vec::new()
    };

    let status_cols: Vec<usize> = if !mv_status_columns.is_empty() {
        let mut uniq = Vec::with_capacity(mv_status_columns.len());
        for &s in mv_status_columns {
            if !uniq.contains(&s) {
                uniq.push(s);
            }
        }
        uniq
    } else {
        let s = match mv_status_column {
            Some(s) => s,
            None => {
                let candidates: Vec<usize> = pool
                    .iter()
                    .copied()
                    .filter(|&i| {
                        Some(i) != mv_time_column && !explicit_group_set.contains(&i) && is_binary_status_column(mv, i, event_code, censored_code)
                    })
                    .collect();
                let preferred = candidates.iter().copied().find(|&i| title_has_any(&mv.variables[i].title, &["status", "event", "censor", "death"]));
                preferred.or_else(|| candidates.first().copied()).ok_or(StatsError::InvalidParameter { name: "mv_status_column", value: -1.0 })?
            }
        };
        vec![s]
    };

    let time_col = match mv_time_column {
        Some(t) => t,
        None => {
            let candidates: Vec<usize> =
                pool.iter()
                    .copied()
                    .filter(|&i| {
                        !status_cols.contains(&i)
                            && !explicit_group_set.contains(&i)
                            && mv.variables.get(i).is_some_and(|v| {
                                v.role != VariableRole::Categorical && v.cells.iter().filter_map(Cell::active_number).any(|x| x >= 0.0)
                            })
                    })
                    .collect();
            let preferred = candidates
                .iter()
                .copied()
                .find(|&i| title_has_any(&mv.variables[i].title, &["time", "surv", "follow", "dur", "day", "month", "year"]));
            preferred.or_else(|| candidates.first().copied()).ok_or(StatsError::InvalidParameter { name: "mv_time_column", value: -1.0 })?
        }
    };

    if status_cols.contains(&time_col) {
        return Err(StatsError::InvalidParameter { name: "mv_status_column", value: time_col as f64 });
    }

    let group_cols: Vec<usize> = if !explicit_group_set.is_empty() {
        let mut uniq = Vec::with_capacity(explicit_group_set.len());
        for &g in &explicit_group_set {
            if g == time_col || status_cols.contains(&g) {
                return Err(StatsError::InvalidParameter { name: "mv_group_column", value: g as f64 });
            }
            if !uniq.contains(&g) {
                uniq.push(g);
            }
        }
        uniq
    } else if mv_time_column.is_none() || (mv_status_column.is_none() && mv_status_columns.is_empty()) || !selected.is_empty() {
        pool.iter()
            .copied()
            .find(|&i| i != time_col && !status_cols.contains(&i) && mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical))
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };

    let level_names = if group_cols.is_empty() { Vec::new() } else { build_composite_group_levels(mv, &group_cols) };
    let levels: Vec<String> = level_names.iter().map(|names| names.join(" / ")).collect();
    if !group_cols.is_empty() && levels.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let level_index = build_level_index_map(&levels);

    let multi_status = status_cols.len() > 1;
    let mut all_cohorts: Vec<(usize, String, Vec<SurvivalObservation>)> = Vec::new();
    let mut endpoint_tags: Vec<Option<(usize, String)>> = Vec::new();
    let mut cohort_names: Vec<Vec<String>> = Vec::new();
    let mut accounting = ObservationAccounting::new(ObservationAccountingKind::Survival, 0);
    let mut ignored_non_numeric: Vec<(String, usize)> = Vec::new();

    // Compute union active row span across time, group, and ALL status columns so shared
    // exclusions and non-numeric time cells are counted accurately and deduplicated once.
    let union_active_end = (0..mv.row_count()).rfind(|&r| {
        cell_has_entry(mv.variables[time_col].cells.get(r))
            || status_cols.iter().any(|&sc| cell_has_entry(mv.variables[sc].cells.get(r)))
            || group_cols.iter().any(|&gc| cell_has_entry(mv.variables[gc].cells.get(r)))
    });
    if let Some(end_row) = union_active_end {
        let mut time_non_num_total = 0_usize;
        for r in 0..=end_row {
            let tc = mv.variables[time_col].cells.get(r);
            if tc.is_some_and(|c| c.excluded) {
                accounting.excluded_cells += 1;
            }
            if tc.is_some_and(is_ignored_non_numeric_cell) {
                time_non_num_total += 1;
            }
            for &gc in &group_cols {
                if mv.variables[gc].cells.get(r).is_some_and(|c| c.excluded) {
                    accounting.excluded_cells += 1;
                }
            }
        }
        if time_non_num_total > 0 {
            ignored_non_numeric.push((mv.variables[time_col].title.clone(), time_non_num_total));
            accounting.ignored_non_numeric_cells += time_non_num_total;
        }
    }

    // Deduplicate per-row omission reasons across status columns so multi-status extraction
    // counts each skipped subject row at most once rather than multiplying by `status_cols.len()`.
    let mut omitted_by_row: std::collections::BTreeMap<usize, (bool, bool, bool)> = std::collections::BTreeMap::new();
    let mut neg_rows: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
    let mut negative_time_by_cohort: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for (endpoint, &status_col) in status_cols.iter().enumerate() {
        let res = collect_mv_km_for_status(
            mv,
            &MvKmStatusCollectCtx {
                time_col,
                status_col,
                group_cols: &group_cols,
                levels: &levels,
                level_index: &level_index,
                multi_status,
                active_end: union_active_end,
                status_coding,
            },
        )?;
        accounting.excluded_cells += res.status_excluded;
        neg_rows.extend(res.negative_time_rows);
        for (lbl, count) in res.negative_time_by_cohort {
            *negative_time_by_cohort.entry(lbl).or_insert(0) += count;
        }
        for (row, (ex, nn, inv)) in res.omitted_rows {
            let entry = omitted_by_row.entry(row).or_insert((false, false, false));
            entry.0 |= ex;
            entry.1 |= nn;
            entry.2 |= inv;
        }
        let ep_title = mv.variables[status_col].title.clone();
        for (level, lbl, obs) in res.cohorts {
            if let Some(names) = level.and_then(|pos| level_names.get(pos)) {
                let mut names = names.clone();
                if multi_status {
                    names.push(format!("endpoint {}", endpoint + 1));
                }
                cohort_names.push(names);
            }
            let idx = all_cohorts.len();
            all_cohorts.push((idx, lbl, obs));
            endpoint_tags.push(multi_status.then(|| (status_col, ep_title.clone())));
        }
        if res.status_non_num > 0 {
            ignored_non_numeric.push((ep_title, res.status_non_num));
            accounting.ignored_non_numeric_cells += res.status_non_num;
        }
    }
    for (ex, nn, inv) in omitted_by_row.into_values() {
        record_omitted_row_reason(&mut accounting, ex, nn, inv);
    }

    let negative_time_rows = neg_rows.len();
    if all_cohorts.is_empty() {
        return if negative_time_rows > 0 {
            Err(StatsError::InsufficientSampleSize {
                context: "Kaplan-Meier survival (no valid t >= 0 rows remain after omitting negative-time rows)",
                required: 1,
                actual: 0,
            })
        } else {
            Err(StatsError::EmptyInput)
        };
    }
    let numbering = (!group_cols.is_empty()).then_some(LevelNumbering { columns: group_cols, levels: cohort_names });
    let negative_time_by_cohort: Vec<(String, usize)> = negative_time_by_cohort.into_iter().collect();
    Ok(MvKmExtraction {
        cohorts: all_cohorts,
        endpoint_tags,
        accounting,
        ignored_non_numeric,
        multi_status,
        numbering,
        negative_time_rows,
        negative_time_by_cohort,
    })
}

pub(super) fn partition_km_comparison_endpoints(
    endpoint_tags: &[Option<(usize, String)>],
    multi_status: bool,
    n_cohorts: usize,
) -> Vec<(Option<String>, Vec<usize>)> {
    if !multi_status {
        return if n_cohorts >= 2 { vec![(None, (0..n_cohorts).collect())] } else { Vec::new() };
    }
    let mut groups: Vec<(usize, String, Vec<usize>)> = Vec::new();
    for (pos, tag) in endpoint_tags.iter().enumerate() {
        let Some((col_idx, title)) = tag else { continue };
        if let Some(entry) = groups.iter_mut().find(|(c, _, _)| c == col_idx) {
            entry.2.push(pos);
        } else {
            groups.push((*col_idx, title.clone(), vec![pos]));
        }
    }
    groups.into_iter().filter_map(|(_, title, positions)| (positions.len() >= 2).then_some((Some(title), positions))).collect()
}

pub(super) fn append_km_rmst_tab(
    out: &mut ResultSheet,
    data: &KmEndpointData<'_>,
    requested_tau: Option<f64>,
    fmt: KmFormatOpts,
) -> Result<(), StatsError> {
    let KmEndpointData { endpoint_groups, indices, km_results, multi_status, .. } = *data;
    let KmFormatOpts { p_fmt, confidence } = fmt;
    let (tau, tau_is_default) = resolve_rmst_horizon(km_results, requested_tau)?;
    let mut group_results = Vec::with_capacity(km_results.len());
    for km in km_results {
        group_results.push(kaplan_meier_rmst_group(km, tau, confidence)?);
    }

    let mut rmst_tab = TabBuilder::new("km-rmst", "Restricted Mean Survival Time (RMST)", ResultTabKind::ParametersAndConfidenceIntervals).headers([
        String::from("Estimate"),
        String::from("SE"),
        format!("{}% CI", confidence.percent()),
        String::from("P value"),
    ]);

    push_scalar(out, "RMST horizon (tau)", None, tau);
    rmst_tab.push_row("Horizon (tau)", [num_cell(tau), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty]);

    for (pos, g) in group_results.iter().enumerate() {
        let c_idx = indices.get(pos).copied();
        push_scalar(out, format!("RMST ({})", g.label), c_idx, g.rmst);
        push_scalar(out, format!("RMST SE ({})", g.label), c_idx, g.se);
        rmst_tab.push_row(
            format!("RMST ({})", g.label),
            [num_cell(g.rmst), num_cell(g.se), super::non_degenerate_ci_cell(g.se, g.ci.0, g.ci.1), ResultCell::Empty],
        );
    }

    if !endpoint_groups.is_empty() {
        let single_two_group_pair = !multi_status && endpoint_groups.len() == 1 && endpoint_groups[0].1.len() == 2;
        for (ep_title, positions) in endpoint_groups {
            let prefix_label = |base: &str| -> String {
                match ep_title.as_deref() {
                    Some(t) => format!("{t}: {base}"),
                    None => base.to_owned(),
                }
            };
            for a_pos in 0..positions.len() {
                for b_pos in (a_pos + 1)..positions.len() {
                    let i = positions[a_pos];
                    let j = positions[b_pos];
                    let cmp = compare_rmst_groups(&group_results[i], &group_results[j], confidence)?;
                    let diff_label = prefix_label(&format!("RMST difference ({} - {})", cmp.label_a, cmp.label_b));
                    let ratio_label = prefix_label(&format!("RMST ratio ({} / {})", cmp.label_a, cmp.label_b));
                    rmst_tab.push_row(
                        diff_label.clone(),
                        [
                            num_cell(cmp.diff),
                            num_cell(cmp.diff_se),
                            super::non_degenerate_ci_cell(cmp.diff_se, cmp.diff_ci.0, cmp.diff_ci.1),
                            p_cell_at_alpha(cmp.diff_p_value, p_fmt, confidence.alpha()),
                        ],
                    );
                    rmst_tab.push_row(
                        ratio_label.clone(),
                        [
                            opt_num_cell(cmp.ratio),
                            ResultCell::Empty,
                            opt_ci_cell(cmp.ratio_ci),
                            cmp.ratio_p_value.map_or(ResultCell::Empty, |p| p_cell_at_alpha(p, p_fmt, confidence.alpha())),
                        ],
                    );
                    if single_two_group_pair {
                        push_scalar(out, "RMST difference", None, cmp.diff);
                        push_scalar(out, "RMST difference SE", None, cmp.diff_se);
                        push_scalar(out, "RMST difference P value", None, cmp.diff_p_value);
                        if let Some(r) = cmp.ratio {
                            push_scalar(out, "RMST ratio", None, r);
                        }
                        if let Some(p) = cmp.ratio_p_value {
                            push_scalar(out, "RMST ratio P value", None, p);
                        }
                    } else {
                        push_scalar(out, diff_label, None, cmp.diff);
                        push_scalar(
                            out,
                            format!("{} P value", prefix_label(&format!("RMST difference ({} - {})", cmp.label_a, cmp.label_b))),
                            None,
                            cmp.diff_p_value,
                        );
                        if let Some(r) = cmp.ratio {
                            push_scalar(out, ratio_label, None, r);
                        }
                        if let Some(p) = cmp.ratio_p_value {
                            push_scalar(
                                out,
                                format!("{} P value", prefix_label(&format!("RMST ratio ({} / {})", cmp.label_a, cmp.label_b))),
                                None,
                                p,
                            );
                        }
                    }
                }
            }
        }
    }

    let tau_note = if tau_is_default {
        format!("Restriction horizon tau = {tau} (default: smallest of the analyzed cohorts' largest follow-up times).")
    } else {
        format!("Restriction horizon tau = {tau} (user-specified).")
    };
    rmst_tab.push_footnote(tau_note);
    rmst_tab.push_footnote(
        "Per-group RMST is the step-function integral of the Kaplan-Meier curve over [0, tau] with Greenwood-type variance (Klein & Moeschberger 2003). Between-group RMST differences (normal Wald CI and two-sided P) and RMST ratios (log-scale delta-method CI and two-sided P) follow Royston & Parmar (2013) and Uno et al. (2014). Intervals with zero standard error (e.g., all-censored or all-tied cohorts) are marked unavailable.",
    );
    out.tabs.push(rmst_tab.build());
    Ok(())
}

fn validate_multi_status_family_selection(
    mult_family: &curvebook_stats_core::multiplicity::MultiplicityFamilySelection,
    indices: &[usize],
    endpoint_groups: &[(Option<String>, Vec<usize>)],
) -> Result<(), StatsError> {
    match mult_family {
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            for &(a, b) in pairs.iter() {
                let Some(pos_a) = indices.iter().position(|&idx| idx == a) else {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: a as f64 });
                };
                let Some(pos_b) = indices.iter().position(|&idx| idx == b) else {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: b as f64 });
                };
                let ep_a = endpoint_groups.iter().position(|(_, ps)| ps.contains(&pos_a));
                let ep_b = endpoint_groups.iter().position(|(_, ps)| ps.contains(&pos_b));
                if ep_a.is_none() || ep_a != ep_b {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: a as f64 });
                }
            }
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(ctrl) => {
            if !indices.contains(ctrl) {
                return Err(StatsError::InvalidParameter { name: "control_column", value: *ctrl as f64 });
            }
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => {}
    }
    Ok(())
}

fn median_ci_cell(km: &KaplanMeierCohortResult) -> ResultCell {
    match km.median_ci {
        (Some(lo), Some(hi)) => ci_cell(lo, hi),
        (Some(lo), None) => ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Open },
        _ => ResultCell::Empty,
    }
}

/// Populate the two-cohort `Hazard ratio` tab with Mantel–Haenszel leading alongside median
/// survival + CI (`SP1.7`) and Pike O/E log-rank and Peto one-step labelled as secondary
/// approximations, while preserving all three canonical scalar keys.
///
/// References:
/// - Mantel, N., & Haenszel, W. (1959). *JNCI*, 22(4), 719–748.
/// - Pike, M. C. (1972). Contribution to discussion of Peto & Peto (1972). *JRSS-A*, 135(2), 201–203.
/// - Peto, R., & Peto, J. (1972). *JRSS-A*, 135(2), 185–207. `doi:10.2307/2344317`.
/// - Royston, P., & Parmar, M. K. B. (2013). *BMC Medical Research Methodology*, 13, 152.
fn push_two_cohort_hr_rows(
    out: &mut ResultSheet,
    hr_tab: &mut TabBuilder,
    prefix_label: &impl Fn(&str) -> String,
    hr: &super::super::HazardRatioResult,
    km_a: &KaplanMeierCohortResult,
    km_b: &KaplanMeierCohortResult,
) {
    if let Some(v) = hr.log_rank_hr_opt() {
        push_scalar(out, prefix_label("Hazard ratio (log-rank)"), None, v);
    }
    if let Some(v) = hr.mantel_haenszel_hr_opt() {
        push_scalar(out, prefix_label("Hazard ratio (Mantel-Haenszel)"), None, v);
    }
    if let Some(v) = hr.peto_one_step_hr_opt() {
        push_scalar(out, prefix_label("Hazard ratio (Peto one-step)"), None, v);
    }
    let dash = |cell: ResultCell| if matches!(cell, ResultCell::Empty) { ResultCell::Text(String::from("\u{2014}")) } else { cell };
    let med = [opt_num_cell(km_a.median_survival), median_ci_cell(km_a), opt_num_cell(km_b.median_survival), median_ci_cell(km_b)];
    for (lbl, val, ci) in [
        ("Mantel-Haenszel", hr.mantel_haenszel_hr_opt(), hr.mantel_haenszel_ci),
        ("Log-rank (O/E approx.)", hr.log_rank_hr_opt(), hr.log_rank_ci),
        ("Peto one-step (approx.)", hr.peto_one_step_hr_opt(), hr.peto_one_step_ci),
    ] {
        hr_tab.push_row(
            prefix_label(lbl),
            [dash(opt_num_cell(val)), dash(opt_ci_cell(ci)), med[0].clone(), med[1].clone(), med[2].clone(), med[3].clone()],
        );
    }
    if hr.mantel_haenszel_hr_opt().is_none() {
        hr_tab.push_footnote(prefix_label(
            "Mantel-Haenszel hazard ratio and confidence interval are omitted because no overlapping at-risk event strata contributed finite risk-set weights across both cohorts.",
        ));
    } else if hr.mantel_haenszel_ci.is_none() {
        hr_tab.push_footnote(prefix_label("Mantel-Haenszel confidence interval is omitted because the stratified variance was zero or non-finite."));
    }
    if let (Some(mh), Some(lr)) = (hr.mantel_haenszel_hr_opt(), hr.log_rank_hr_opt())
        && mh.is_finite()
        && mh > 0.0
        && lr.is_finite()
        && lr > 0.0
    {
        let ratio = if mh >= lr { mh / lr } else { lr / mh };
        if ratio > 1.5 {
            let ratio_txt = if ratio.is_finite() { format!("{ratio:.2}x") } else { String::from("> 1e308x") };
            let msg = "Mantel-Haenszel (Mantel & Haenszel 1959) and Pike observed/expected (O/E) log-rank (Pike 1972) hazard ratios differ by more than 1.5-fold because Pike O/E attenuates toward 1 under large hazard ratios or non-proportional hazards; the adjacent median survival columns provide an absolute time-scale summary (Royston & Parmar 2013).";
            out.checklist.push(checklist_item(
                prefix_label("Hazard ratio estimator divergence"),
                ChecklistStatus::Info,
                Some(format!("Mantel-Haenszel HR = {mh:.3}, Log-rank O/E HR = {lr:.3} (ratio = {ratio_txt})")),
                msg,
            ));
            hr_tab.push_footnote(prefix_label(msg));
        }
    }
}

pub(super) fn append_km_endpoint_comparisons(
    out: &mut ResultSheet,
    data: &KmEndpointData<'_>,
    opts: &KmComparisonOpts<'_>,
    fmt: KmFormatOpts,
) -> Result<(), StatsError> {
    let KmEndpointData { endpoint_groups, indices, km_results, cohort_obs, multi_status } = *data;
    let KmComparisonOpts { log_rank_mantel_cox, gehan_breslow_wilcoxon, trend_test, ratio_median_ci, multiplicity } = *opts;
    let KmFormatOpts { p_fmt, confidence } = fmt;
    let mut cmp_tab =
        TabBuilder::new("curve-comparison", "Comparison of Survival Curves", ResultTabKind::ModelComparison).headers(["Chi-square", "df", "P value"]);
    let mut cmp_count = 0_usize;
    let mut non_estimable_tests = Vec::new();

    let mut hr_tab = TabBuilder::new("hazard-ratio", "Hazard Ratio", ResultTabKind::ParametersAndConfidenceIntervals).headers([
        String::from("Hazard ratio"),
        format!("{}% CI", confidence.percent()),
        String::from("Median survival (A)"),
        format!("{}% CI (Median A)", confidence.percent()),
        String::from("Median survival (B)"),
        format!("{}% CI (Median B)", confidence.percent()),
    ]);
    let mut hr_rows = 0_usize;

    let mut mr_tab = TabBuilder::new("km-median-ratio", "Ratio of Median Survival Times", ResultTabKind::ParametersAndConfidenceIntervals)
        .headers([String::from("Ratio"), format!("{}% CI", confidence.percent())]);
    let mut mr_rows = 0_usize;

    // CB-1427: name executed log-rank adjustment and preserve Dunnett's control column.
    let mut executed_mult = MultiplicitySpec { method: executed_survival_multiplicity_method(multiplicity), ..multiplicity.clone() };
    executed_mult.control_column = multiplicity.effective_control_column();
    let pw_adj_hdr = curvebook_stats_core::multiplicity::adjusted_p_column_header(Some(executed_mult.method), executed_mult.method.is_fdr());
    let mut pw_headers = vec![
        String::from("Chi-square"),
        String::from("Raw P"),
        String::from(pw_adj_hdr),
        String::from("Hazard Ratio"),
        format!("{}% Marginal CI (HR)", confidence.percent()),
        String::from("Median survival (A)"),
        format!("{}% CI (Median A)", confidence.percent()),
        String::from("Median survival (B)"),
        format!("{}% CI (Median B)", confidence.percent()),
    ];
    if out.analysis.show_significance_stars {
        pw_headers.push(String::from("Significant"));
    }
    let mut pw_tab = TabBuilder::new("survival-pairwise", "Pairwise Survival Comparisons", ResultTabKind::MultipleComparisons).headers(pw_headers);
    let mut pw_rows = 0_usize;
    let mut pw_non_estimable = Vec::new();
    let mut pw_notes = Vec::new();
    let mut pw_families: Vec<(Option<&str>, usize)> = Vec::new();

    let mult_family = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(multiplicity)?;
    if multi_status {
        validate_multi_status_family_selection(&mult_family, indices, endpoint_groups)?;
    }

    let mut sorted_cohorts: Vec<Vec<(f64, SurvivalStatus)>> = Vec::with_capacity(cohort_obs.len());
    for obs in cohort_obs {
        sorted_cohorts.push(prepare_sorted_cohort(obs)?);
    }

    for (ep_title, positions) in endpoint_groups {
        let prefix_label = |base: &str| -> String {
            match ep_title.as_deref() {
                Some(t) => format!("{t}: {base}"),
                None => base.to_owned(),
            }
        };
        let sorted_refs: Vec<&[(f64, SurvivalStatus)]> = positions.iter().map(|&p| sorted_cohorts[p].as_slice()).collect();
        let k_ep = sorted_refs.len();
        let want_trend = trend_test && k_ep >= 3;
        let want_hr = positions.len() == 2;
        let want_lr = log_rank_mantel_cox || want_trend || want_hr;
        let sweep = if want_lr || gehan_breslow_wilcoxon {
            Some(sweep_sorted_cohorts(&sorted_refs, want_lr, gehan_breslow_wilcoxon, want_hr)?)
        } else {
            None
        };
        let mut record_cmp = |cmp: SurvivalComparisonResult| {
            let name = prefix_label(&cmp.test_name);
            if !cmp.chi_square.is_finite() {
                non_estimable_tests.push(name.clone());
            }
            cmp_tab.push_row(name, [num_cell(cmp.chi_square), num_cell(cmp.df), p_cell_at_alpha(cmp.p_value, p_fmt, confidence.alpha())]);
            cmp_count += 1;
        };
        if log_rank_mantel_cox && let Some((u, cov, obs_tot, exp_tot)) = sweep.as_ref().and_then(|s| s.log_rank.as_ref()) {
            let lr = compare_from_weighted_stats("Log-rank (Mantel-Cox) test", k_ep, u, cov, obs_tot, exp_tot)?;
            push_scalar(out, prefix_label("Log-rank chi-square"), None, lr.chi_square);
            push_scalar(out, prefix_label("Log-rank P value"), None, lr.p_value);
            record_cmp(lr);
        }
        if gehan_breslow_wilcoxon && let Some((u, cov, obs_tot, exp_tot)) = sweep.as_ref().and_then(|s| s.gehan.as_ref()) {
            let gbw = compare_from_weighted_stats("Gehan-Breslow-Wilcoxon test", k_ep, u, cov, obs_tot, exp_tot)?;
            push_scalar(out, prefix_label("Gehan-Breslow-Wilcoxon chi-square"), None, gbw.chi_square);
            push_scalar(out, prefix_label("Gehan-Breslow-Wilcoxon P"), None, gbw.p_value);
            record_cmp(gbw);
        }
        if want_trend && let Some((u, cov, obs_tot, _)) = sweep.as_ref().and_then(|s| s.log_rank.as_ref()) {
            record_cmp(trend_from_log_rank_stats(k_ep, u, cov, obs_tot)?);
        }

        if positions.len() == 2
            && let Some((_, cov, obs_tot, exp_tot)) = sweep.as_ref().and_then(|s| s.log_rank.as_ref())
            && let Some(mh) = sweep.as_ref().and_then(|s| s.mh)
        {
            let (i0, i1) = (positions[0], positions[1]);
            let hr = hazard_ratio_from_stats(obs_tot, exp_tot, cov, mh, confidence)?;
            push_two_cohort_hr_rows(out, &mut hr_tab, &prefix_label, &hr, &km_results[i0], &km_results[i1]);
            // CB-1629: Disclose Group A vs Group B identities and hazard-ratio direction.
            let ep_prefix = ep_title.as_deref().map_or_else(String::new, |t| format!("{t}: "));
            hr_tab.push_footnote(format!(
                "{ep_prefix}Group A = \"{}\", Group B = \"{}\". Hazard ratio is Group A relative to Group B (HR = hazard(A) / hazard(B); HR > 1 indicates higher hazard in Group A).",
                km_results[i0].label, km_results[i1].label
            ));
            hr_rows += 3;

            if ratio_median_ci {
                if let Some(mr) = median_survival_ratio_ci(&km_results[i0], &km_results[i1], confidence) {
                    push_scalar(out, prefix_label("Median survival ratio (A/B)"), None, mr.ratio_a_over_b);
                    push_scalar(out, prefix_label("Median survival ratio (B/A)"), None, mr.ratio_b_over_a);
                    mr_tab.push_row(
                        format!("{} / {}", km_results[i0].label, km_results[i1].label),
                        [num_cell(mr.ratio_a_over_b), opt_ci_cell(mr.ci_a_over_b)],
                    );
                    mr_tab.push_row(
                        format!("{} / {}", km_results[i1].label, km_results[i0].label),
                        [num_cell(mr.ratio_b_over_a), opt_ci_cell(mr.ci_b_over_a)],
                    );
                    mr_tab.push_footnote(
                        "Ratio CI propagates each cohort's independent Brookmeyer-Crowley median survival CI on the natural-log scale (omitted when either cohort's median CI is open-ended).",
                    );
                } else {
                    mr_tab.push_row(format!("{} / {}", km_results[i0].label, km_results[i1].label), [ResultCell::Empty, ResultCell::Empty]);
                    mr_tab.push_footnote("Median survival ratio is unavailable because at least one cohort did not reach 50% survival.");
                }
                mr_rows += 1;
            }
        } else if positions.len() >= 3 {
            let ep_indices: Vec<usize> = positions.iter().map(|&p| indices[p]).collect();
            let ep_km: Vec<KaplanMeierCohortResult> = positions.iter().map(|&p| km_results[p].clone()).collect();
            let ep_sorted: Vec<&[(f64, SurvivalStatus)]> = positions.iter().map(|&p| sorted_cohorts[p].as_slice()).collect();
            let ep_mult = match &mult_family {
                curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) if multi_status => {
                    let filtered: Vec<(usize, usize)> =
                        pairs.iter().copied().filter(|(a, b)| ep_indices.contains(a) && ep_indices.contains(b)).collect();
                    if filtered.is_empty() {
                        continue;
                    }
                    let mut m = multiplicity.clone();
                    m.selected_pairs = Some(filtered);
                    std::borrow::Cow::Owned(m)
                }
                curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(ctrl) if multi_status => {
                    if !ep_indices.contains(ctrl) {
                        continue;
                    }
                    std::borrow::Cow::Borrowed(multiplicity)
                }
                _ => std::borrow::Cow::Borrowed(multiplicity),
            };
            let non_estimable_before = pw_non_estimable.len();
            let (added, note) = append_survival_pairwise_rows(
                out,
                &mut pw_tab,
                &mut pw_non_estimable,
                &KmPairwiseEndpoint { indices: &ep_indices, km_results: &ep_km, sorted_cohorts: &ep_sorted, mult: &ep_mult, fmt },
            )?;
            pw_rows += added;
            let estimable = added.saturating_sub(pw_non_estimable.len() - non_estimable_before);
            if estimable > 0 {
                pw_families.push((ep_title.as_deref(), estimable));
            }
            if let Some(n) = note {
                pw_notes.push(n);
            }
        }
    }

    if cmp_count > 0 {
        if !non_estimable_tests.is_empty() {
            let msg = format!(
                "Survival comparison statistic unavailable for {} because no events were observed across overlapping risk sets (zero covariance rank).",
                non_estimable_tests.join(", ")
            );
            cmp_tab.push_footnote(msg.clone());
            out.checklist.push(checklist_item(
                "Survival curve comparison estimability",
                ChecklistStatus::Info,
                Some(format!("{} test(s) unavailable", non_estimable_tests.len())),
                msg,
            ));
        }
        if multi_status {
            cmp_tab.push_footnote("Comparisons were performed separately within each status endpoint; cross-endpoint pairs were excluded.");
        }
        out.tabs.push(cmp_tab.build());
    }
    if hr_rows > 0 {
        hr_tab.push_footnote(
            "Mantel-Haenszel (Mantel & Haenszel 1959) leads as the primary two-cohort hazard ratio alongside median survival and Brookmeyer-Crowley confidence intervals (Royston & Parmar 2013); Log-rank O/E (Pike 1972) and Peto one-step (Peto & Peto 1972) are secondary approximations.",
        );
        out.tabs.push(hr_tab.build());
    }
    if mr_rows > 0 {
        out.tabs.push(mr_tab.build());
    }
    if pw_rows > 0 {
        for (title, m) in pw_families {
            let footnote = curvebook_stats_core::multiplicity::format_sp8_6_family_footnote(
                &executed_mult,
                m,
                confidence,
                true,
                Some(curvebook_doc::IntervalCoverage::Marginal),
            );
            pw_tab.push_footnote(title.map_or_else(|| footnote.clone(), |t| format!("{t}: {footnote}")));
        }
        if !pw_non_estimable.is_empty() {
            pw_tab.push_footnote(format!(
                "Pairwise log-rank comparisons unavailable and excluded from multiplicity adjustment for {} due to zero observed events.",
                pw_non_estimable.join(", ")
            ));
        }
        if multi_status {
            pw_tab.push_footnote(
                "Pairwise comparisons and multiplicity adjustments were performed within each status column; cross-endpoint pairs were omitted.",
            );
        }
        for note in pw_notes {
            pw_tab.push_footnote(note.clone());
            out.checklist.push(checklist_item("Pairwise survival multiplicity adjustment", ChecklistStatus::Info, None, note));
        }
        out.tabs.push(pw_tab.build());
    }
    Ok(())
}

/// Multiplicity method executed on pairwise log-rank *P* values for a requested `mult`.
///
/// ANOVA and rank procedures are undefined on censored curves, so they fall back to Bonferroni
/// (or Šidák for Tamhane's T2 on a targeted family); Fisher's LSD reports unadjusted *P* values.
///
/// References: Dunn, O. J. (1961). Multiple comparisons among means. *Journal of the American
/// Statistical Association* 56(293), 52–64; Šidák, Z. (1967). Rectangular confidence regions for the
/// means of multivariate normal distributions. *Journal of the American Statistical Association*
/// 62(318), 626–633.
#[must_use]
pub fn executed_survival_multiplicity_method(mult: &MultiplicitySpec) -> MultiplicityMethod {
    let targeted = mult.selected_pairs.is_some() || mult.effective_control_column().is_some();
    match mult.method {
        MultiplicityMethod::None | MultiplicityMethod::FisherLsd => MultiplicityMethod::None,
        method @ (MultiplicityMethod::Bonferroni
        | MultiplicityMethod::Sidak
        | MultiplicityMethod::HolmBonferroni
        | MultiplicityMethod::Hochberg
        | MultiplicityMethod::Hommel
        | MultiplicityMethod::HolmSidak
        | MultiplicityMethod::BenjaminiHochbergFdr
        | MultiplicityMethod::BenjaminiYekutieliFdr
        | MultiplicityMethod::TwoStageBkyFdr) => method,
        MultiplicityMethod::TamhaneT2 if targeted => MultiplicityMethod::Sidak,
        MultiplicityMethod::TamhaneT2
        | MultiplicityMethod::TukeyHsd
        | MultiplicityMethod::Dunnett { .. }
        | MultiplicityMethod::DunnettT3
        | MultiplicityMethod::GamesHowell
        | MultiplicityMethod::DunnRankSum
        | MultiplicityMethod::LinearTrend
        | MultiplicityMethod::NewmanKeuls
        | MultiplicityMethod::Duncan
        | MultiplicityMethod::Scheffe => MultiplicityMethod::Bonferroni,
    }
}

struct SurvivalPairwisePlan {
    pair_indices: Vec<(usize, usize)>,
    procedure: MultiplicityProcedure,
    note: Option<String>,
}

fn resolve_survival_pairwise_plan(
    indices: &[usize],
    km_results: &[KaplanMeierCohortResult],
    mult: &curvebook_doc::MultiplicitySpec,
) -> Result<SurvivalPairwisePlan, StatsError> {
    let k = indices.len();
    let all_pairs = || -> Vec<(usize, usize)> { (0..k).flat_map(|i| ((i + 1)..k).map(move |j| (i, j))).collect() };
    let family = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult)?;

    let requested = MultiplicityProcedure::from(mult.method);
    if let curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) = family {
        let pair_indices =
            curvebook_stats_core::multiplicity::resolve_selected_pair_positions(pairs, |target| indices.iter().position(|&idx| idx == target))?;
        let (procedure, note) = resolve_survival_selected_pairs_procedure(requested, pair_indices.len());
        return Ok(SurvivalPairwisePlan { pair_indices, procedure, note });
    }
    if let curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(ctrl) = family {
        let ctrl_pos =
            indices.iter().position(|&idx| idx == ctrl).ok_or(StatsError::InvalidParameter { name: "control_column", value: ctrl as f64 })?;
        let pair_indices: Vec<(usize, usize)> = (0..k).filter(|&i| i != ctrl_pos).map(|i| (i, ctrl_pos)).collect();
        let ctrl_lbl = km_results.get(ctrl_pos).map_or("control", |r| r.label.as_str());
        let (procedure, note) = resolve_survival_control_vs_all_procedure(requested, ctrl_lbl, pair_indices.len());
        return Ok(SurvivalPairwisePlan { pair_indices, procedure, note });
    }
    match requested {
        MultiplicityProcedure::None => Ok(SurvivalPairwisePlan { pair_indices: all_pairs(), procedure: MultiplicityProcedure::None, note: None }),
        MultiplicityProcedure::FisherLsd => Ok(SurvivalPairwisePlan {
            pair_indices: all_pairs(),
            procedure: MultiplicityProcedure::None,
            note: Some(String::from("Fisher's LSD reports unadjusted pairwise log-rank P values without familywise error control.")),
        }),
        MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => Ok(SurvivalPairwisePlan {
            pair_indices: all_pairs(),
            procedure: requested,
            note: curvebook_stats_core::multiplicity::positive_dependence_note(requested).map(str::to_owned),
        }),
        other => {
            let name = match other {
                MultiplicityProcedure::TukeyKramer => "Tukey-Kramer",
                MultiplicityProcedure::NewmanKeuls => "Student-Newman-Keuls",
                MultiplicityProcedure::Duncan => "Duncan's multiple range",
                MultiplicityProcedure::Scheffe => "Scheffé",
                MultiplicityProcedure::GamesHowell => "Games-Howell",
                MultiplicityProcedure::TamhaneT2 => "Tamhane's T2",
                MultiplicityProcedure::DunnettT3 => "Dunnett's T3",
                MultiplicityProcedure::DunnRankSum => "Dunn's rank-sum",
                MultiplicityProcedure::LinearTrend => "Linear trend",
                _ => "Requested ANOVA post-hoc procedure",
            };
            let pairs = all_pairs();
            let note = format!(
                "{name} is defined for parametric ANOVA or rank contrasts rather than censored survival curves; pairwise log-rank P values across all {} cohort pairs were adjusted via Bonferroni.",
                pairs.len()
            );
            Ok(SurvivalPairwisePlan { pair_indices: pairs, procedure: MultiplicityProcedure::Bonferroni, note: Some(note) })
        }
    }
}

fn append_survival_pairwise_rows(
    out: &mut ResultSheet,
    pw_tab: &mut TabBuilder,
    non_estimable_pairs: &mut Vec<String>,
    endpoint: &KmPairwiseEndpoint<'_>,
) -> Result<(usize, Option<String>), StatsError> {
    let KmPairwiseEndpoint { indices, km_results, sorted_cohorts, mult, fmt: KmFormatOpts { p_fmt, confidence } } = *endpoint;
    let plan = resolve_survival_pairwise_plan(indices, km_results, mult)?;
    let mut pairs = Vec::with_capacity(plan.pair_indices.len());
    let mut raw_p = Vec::with_capacity(plan.pair_indices.len());
    for (i, j) in plan.pair_indices {
        let sweep = sweep_sorted_cohorts(&[sorted_cohorts[i], sorted_cohorts[j]], true, false, true)?;
        let (u, cov, obs_tot, exp_tot) = sweep.log_rank.ok_or(StatsError::EmptyInput)?;
        let mh = sweep.mh.ok_or(StatsError::EmptyInput)?;
        let cmp = compare_from_weighted_stats("Log-rank (Mantel-Cox) test", 2, &u, &cov, &obs_tot, &exp_tot)?;
        let hr = hazard_ratio_from_stats(&obs_tot, &exp_tot, &cov, mh, confidence)?;
        raw_p.push(cmp.p_value);
        pairs.push((i, j, cmp.chi_square, cmp.p_value, hr));
    }
    let sig_alpha = mult.effective_significance_alpha(confidence.alpha());
    let (adj, is_fdr) = if plan.procedure == MultiplicityProcedure::Sidak {
        (adjust_sidak(&raw_p), false)
    } else {
        adjust_p_values(&raw_p, plan.procedure, sig_alpha)
    };

    let row_count = pairs.len();
    for ((i, j, chi2, rp, hr), ap) in pairs.into_iter().zip(adj) {
        let lbl_a = km_results[i].label.clone();
        let lbl_b = km_results[j].label.clone();
        let pair_label = format!("{lbl_a} vs. {lbl_b}");
        let sig_cell = if ap.is_finite() {
            let sig = ap <= sig_alpha;
            out.pairwise_comparisons.push(PairwiseComparisonRecord {
                group_a: indices[i],
                group_b: indices[j],
                label_a: lbl_a,
                label_b: lbl_b,
                estimate_diff: hr.log_rank_hr_opt(),
                raw_p_or_q: ap,
                is_fdr_q: is_fdr,
                significant: sig,
            });
            ResultCell::Boolean(sig)
        } else {
            non_estimable_pairs.push(pair_label.clone());
            ResultCell::Empty
        };
        let mut row = vec![
            num_cell(chi2),
            p_cell_at_alpha(rp, p_fmt, sig_alpha),
            p_cell_at_alpha(ap, p_fmt, sig_alpha),
            opt_num_cell(hr.log_rank_hr_opt()),
            opt_ci_cell(hr.log_rank_ci),
            opt_num_cell(km_results[i].median_survival),
            median_ci_cell(&km_results[i]),
            opt_num_cell(km_results[j].median_survival),
            median_ci_cell(&km_results[j]),
        ];
        if out.analysis.show_significance_stars {
            row.push(sig_cell);
        }
        pw_tab.push_row(pair_label, row);
    }
    Ok((row_count, plan.note))
}

fn resolve_survival_selected_pairs_procedure(requested: MultiplicityProcedure, m: usize) -> (MultiplicityProcedure, Option<String>) {
    match requested {
        MultiplicityProcedure::None => (
            MultiplicityProcedure::None,
            Some(format!("Selected-pairs mode evaluated {m} planned pairwise log-rank comparison(s) without multiplicity adjustment.")),
        ),
        MultiplicityProcedure::FisherLsd => (
            MultiplicityProcedure::None,
            Some(format!(
                "Fisher's LSD reports unadjusted pairwise log-rank P values across {m} selected cohort pair(s) without familywise error control."
            )),
        ),
        MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => {
            (requested, Some(format!("Selected-pairs mode evaluated {m} planned pairwise log-rank comparison(s).")))
        }
        MultiplicityProcedure::TamhaneT2 => (
            MultiplicityProcedure::Sidak,
            Some(format!(
                "Tamhane's T2 is defined for parametric ANOVA contrasts rather than censored survival curves; {m} selected log-rank comparisons were adjusted via Sidak."
            )),
        ),
        _ => (
            MultiplicityProcedure::Bonferroni,
            Some(format!(
                "Requested ANOVA post-hoc procedure is defined for parametric or rank contrasts rather than censored survival curves; {m} selected log-rank comparisons were adjusted via Bonferroni."
            )),
        ),
    }
}

fn resolve_survival_control_vs_all_procedure(requested: MultiplicityProcedure, ctrl_lbl: &str, m: usize) -> (MultiplicityProcedure, Option<String>) {
    match requested {
        MultiplicityProcedure::None => (
            MultiplicityProcedure::None,
            Some(format!(
                "Control-comparison mode compared each non-control cohort against '{ctrl_lbl}' ({m} log-rank comparisons) without multiplicity adjustment."
            )),
        ),
        MultiplicityProcedure::Dunnett { .. } => (
            MultiplicityProcedure::Bonferroni,
            Some(format!(
                "Dunnett control-comparison mode compared each non-control cohort against '{ctrl_lbl}' ({m} log-rank comparisons) with Bonferroni FWER adjustment; exact Dunnett multivariate-t quantiles apply only to Gaussian ANOVA contrasts."
            )),
        ),
        MultiplicityProcedure::FisherLsd => (
            MultiplicityProcedure::None,
            Some(format!(
                "Fisher's LSD reports unadjusted pairwise log-rank P values against control cohort '{ctrl_lbl}' ({m} comparisons) without familywise error control."
            )),
        ),
        MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => {
            (requested, Some(format!("Control-comparison mode compared each non-control cohort against '{ctrl_lbl}' ({m} log-rank comparisons).")))
        }
        MultiplicityProcedure::TamhaneT2 => (
            MultiplicityProcedure::Sidak,
            Some(format!(
                "Tamhane's T2 is defined for parametric ANOVA contrasts rather than censored survival curves; {m} log-rank comparisons against '{ctrl_lbl}' were adjusted via Sidak."
            )),
        ),
        _ => (
            MultiplicityProcedure::Bonferroni,
            Some(format!(
                "Requested ANOVA post-hoc procedure is defined for parametric or rank contrasts rather than censored survival curves; {m} log-rank comparisons against '{ctrl_lbl}' were adjusted via Bonferroni."
            )),
        ),
    }
}

#[cfg(test)]
#[path = "km_sheet_tests.rs"]
mod tests;

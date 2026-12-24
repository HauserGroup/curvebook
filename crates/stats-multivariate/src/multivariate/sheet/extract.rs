//! `DataSheet` column and complete-case matrix extraction for multivariate analyses.

use curvebook_doc::{DataSheet, ObservationAccounting, ObservationAccountingKind, SubcolumnMode, TableArchetype, VariableRole, XColumnMode};

use curvebook_stats_core::common::{
    is_ignored_non_numeric_cell, record_omitted_row_reason, try_resolve_selected_indices, validate_selected_data_sets,
};
use curvebook_stats_core::error::StatsError;

pub(super) struct ExtractedMiData {
    pub(super) labels: Vec<String>,
    pub(super) cols: Vec<Vec<Option<f64>>>,
    pub(super) model_response_col: Option<usize>,
    pub(super) model_predictor_cols: Vec<usize>,
    pub(super) excluded_cells: usize,
    pub(super) dropped_fully_excluded_rows: usize,
    pub(super) partially_excluded_cells: usize,
    pub(super) ignored_non_numeric: Vec<(String, usize)>,
}

const fn xy_x_is_pre_summarized(xy: &curvebook_doc::XyTable) -> bool {
    matches!(&xy.x_mode, XColumnMode::Numbers { subcolumn_mode } if subcolumn_mode.is_pre_summarized())
}

const fn xy_x_raw_subcols(xy: &curvebook_doc::XyTable) -> usize {
    match &xy.x_mode {
        XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(k) } if *k > 1 => *k,
        _ => 1,
    }
}

fn xy_x_active_at(xy: &curvebook_doc::XyTable, row: usize, sub: usize, x_subs: usize) -> Option<f64> {
    if x_subs > 1 { xy.x_cells.get(row).and_then(|subs| subs.get(sub)).and_then(curvebook_doc::Cell::active_number) } else { xy.x_value_at(row) }
}

fn xy_x_cell_flags(xy: &curvebook_doc::XyTable, row: usize, sub: usize, x_subs: usize) -> (bool, bool, bool) {
    if x_subs > 1 {
        match xy.x_cells.get(row).and_then(|subs| subs.get(sub)) {
            Some(c) => (c.excluded, is_ignored_non_numeric_cell(c), !c.is_empty() || c.excluded),
            None => (false, false, false),
        }
    } else {
        xy.x_cell_audit_at(row)
    }
}

pub(super) struct RawOptionalColumns {
    pub(super) labels: Vec<String>,
    pub(super) cols: Vec<Vec<Option<f64>>>,
    pub(super) excluded_flags: Vec<Vec<bool>>,
    pub(super) is_label: Vec<bool>,
    pub(super) excluded_per_col: Vec<usize>,
    pub(super) non_numeric_per_col: Vec<usize>,
}

pub(super) fn extract_raw_optional_columns(sheet: &DataSheet) -> Result<RawOptionalColumns, StatsError> {
    match &sheet.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let mut labels = Vec::with_capacity(mv.variables.len());
            let mut cols = Vec::with_capacity(mv.variables.len());
            let mut excluded_flags = Vec::with_capacity(mv.variables.len());
            let mut is_label = Vec::with_capacity(mv.variables.len());
            let mut excluded_per_col = Vec::with_capacity(mv.variables.len());
            let mut non_numeric_per_col = Vec::with_capacity(mv.variables.len());
            for v in &mv.variables {
                labels.push(v.title.clone());
                let mut ex = 0_usize;
                let mut nn = 0_usize;
                let mut col_vals = Vec::with_capacity(v.cells.len());
                let mut col_ex = Vec::with_capacity(v.cells.len());
                for c in &v.cells {
                    if c.excluded {
                        ex += 1;
                    } else if is_ignored_non_numeric_cell(c) {
                        nn += 1;
                    }
                    col_vals.push(c.active_number());
                    col_ex.push(c.excluded);
                }
                cols.push(col_vals);
                excluded_flags.push(col_ex);
                is_label.push(matches!(v.role, VariableRole::Label));
                excluded_per_col.push(ex);
                non_numeric_per_col.push(nn);
            }
            Ok(RawOptionalColumns { labels, cols, excluded_flags, is_label, excluded_per_col, non_numeric_per_col })
        }
        TableArchetype::Column(col_tab) => {
            if col_tab.subcolumn_mode.is_pre_summarized() {
                return Err(StatsError::RequiresRawReplicates);
            }
            if matches!(col_tab.subcolumn_mode, SubcolumnMode::RawReplicates(k) if k > 1) {
                return Err(StatsError::IncompatibleTable { analysis: "multiple imputation", actual: curvebook_doc::TableKind::Column });
            }
            let mut labels = Vec::with_capacity(col_tab.data_sets.len());
            let mut cols = Vec::with_capacity(col_tab.data_sets.len());
            let mut excluded_flags = Vec::with_capacity(col_tab.data_sets.len());
            let mut excluded_per_col = Vec::with_capacity(col_tab.data_sets.len());
            let mut non_numeric_per_col = Vec::with_capacity(col_tab.data_sets.len());
            for ds in &col_tab.data_sets {
                labels.push(ds.title.clone());
                let mut ex = 0_usize;
                let mut nn = 0_usize;
                let mut col_vals = Vec::with_capacity(ds.cells.len());
                let mut col_ex = Vec::with_capacity(ds.cells.len());
                for subs in &ds.cells {
                    if let Some(c) = subs.first() {
                        if c.excluded {
                            ex += 1;
                        } else if is_ignored_non_numeric_cell(c) {
                            nn += 1;
                        }
                        col_vals.push(c.active_number());
                        col_ex.push(c.excluded);
                    } else {
                        col_vals.push(None);
                        col_ex.push(false);
                    }
                }
                cols.push(col_vals);
                excluded_flags.push(col_ex);
                excluded_per_col.push(ex);
                non_numeric_per_col.push(nn);
            }
            let is_label = vec![false; col_tab.data_sets.len()];
            Ok(RawOptionalColumns { labels, cols, excluded_flags, is_label, excluded_per_col, non_numeric_per_col })
        }
        TableArchetype::Xy(xy) => {
            if xy.y_subcolumn_mode.is_pre_summarized() {
                return Err(StatsError::RequiresRawReplicates);
            }
            let x_subs = xy_x_raw_subcols(xy);
            let y_subs = xy.y_subcolumn_mode.subcolumn_count().max(1);
            let n_subs = x_subs.max(y_subs);
            let mut labels = Vec::with_capacity(1 + xy.data_sets.len());
            labels.push(xy.x_title.clone());
            for ds in &xy.data_sets {
                labels.push(ds.title.clone());
            }
            let mut cols = vec![Vec::new(); 1 + xy.data_sets.len()];
            let mut excluded_flags = vec![Vec::new(); 1 + xy.data_sets.len()];
            let mut excluded_per_col = vec![0_usize; 1 + xy.data_sets.len()];
            let mut non_numeric_per_col = vec![0_usize; 1 + xy.data_sets.len()];
            for r in 0..xy.row_count() {
                for sub in 0..n_subs {
                    if n_subs > 1 && sub > 0 {
                        let any_y_entry = xy.data_sets.iter().any(|ds| ds.cell(r, sub).is_some_and(|c| !c.is_empty() || c.excluded));
                        let any_x_entry = x_subs > 1 && xy.x_cells.get(r).and_then(|s| s.get(sub)).is_some_and(|c| !c.is_empty() || c.excluded);
                        if !any_y_entry && !any_x_entry {
                            continue;
                        }
                    }
                    let (x_ex, x_nn, _) = xy_x_cell_flags(xy, r, sub, x_subs);
                    if x_ex {
                        excluded_per_col[0] += 1;
                    } else if x_nn {
                        non_numeric_per_col[0] += 1;
                    }
                    cols[0].push(xy_x_active_at(xy, r, sub, x_subs));
                    excluded_flags[0].push(x_ex);
                    for (d_idx, ds) in xy.data_sets.iter().enumerate() {
                        if let Some(c) = ds.cell(r, sub) {
                            if c.excluded {
                                excluded_per_col[1 + d_idx] += 1;
                            } else if is_ignored_non_numeric_cell(c) {
                                non_numeric_per_col[1 + d_idx] += 1;
                            }
                            cols[1 + d_idx].push(c.active_number());
                            excluded_flags[1 + d_idx].push(c.excluded);
                        } else {
                            cols[1 + d_idx].push(None);
                            excluded_flags[1 + d_idx].push(false);
                        }
                    }
                }
            }
            let is_label = vec![false; labels.len()];
            Ok(RawOptionalColumns { labels, cols, excluded_flags, is_label, excluded_per_col, non_numeric_per_col })
        }
        other => Err(StatsError::IncompatibleTable { analysis: "multiple imputation", actual: other.kind() }),
    }
}

fn push_unique(target: &mut Vec<usize>, val: usize) {
    if !target.contains(&val) {
        target.push(val);
    }
}

fn collect_mi_column_indices(
    raw_cols: &[Vec<Option<f64>>],
    is_label: &[bool],
    selected: &[usize],
    response_column: Option<usize>,
    predictor_columns: &[usize],
) -> Vec<usize> {
    let total_cols = raw_cols.len();
    let is_numeric_usable = |idx: usize| !is_label[idx] && raw_cols[idx].iter().any(|c| c.is_some_and(f64::is_finite));
    let mut chosen = Vec::new();

    if response_column.is_some() || !predictor_columns.is_empty() {
        if let Some(resp) = response_column {
            push_unique(&mut chosen, resp);
        }
        for &pred in predictor_columns {
            push_unique(&mut chosen, pred);
        }
        let extra = if !selected.is_empty() {
            // `selected` was validated in range and duplicate-free by the caller.
            selected.to_vec()
        } else if response_column.is_some() && predictor_columns.is_empty() {
            (0..total_cols).collect()
        } else {
            Vec::new()
        };
        for idx in extra {
            if is_numeric_usable(idx) {
                push_unique(&mut chosen, idx);
            }
        }
        return chosen;
    }

    if !selected.is_empty() {
        for idx in selected.iter().copied() {
            push_unique(&mut chosen, idx);
        }
        return chosen;
    }

    for idx in 0..total_cols {
        if is_numeric_usable(idx) {
            chosen.push(idx);
        }
    }
    chosen
}

pub(super) fn extract_mi_columns(
    sheet: &DataSheet,
    selected: &[usize],
    response_column: Option<usize>,
    predictor_columns: &[usize],
) -> Result<ExtractedMiData, StatsError> {
    let raw = extract_raw_optional_columns(sheet)?;
    let (raw_labels, raw_cols, raw_excluded, is_label) = (raw.labels, raw.cols, raw.excluded_flags, raw.is_label);
    let total_cols = raw_cols.len();
    if total_cols == 0 {
        return Err(StatsError::EmptyInput);
    }
    validate_selected_data_sets(selected, total_cols)?;

    if let Some(resp) = response_column
        && resp >= total_cols
    {
        return Err(StatsError::MissingColumn { index: resp });
    }
    for &pred in predictor_columns {
        if pred >= total_cols {
            return Err(StatsError::MissingColumn { index: pred });
        }
    }

    let chosen_orig = collect_mi_column_indices(&raw_cols, &is_label, selected, response_column, predictor_columns);
    if chosen_orig.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    if let TableArchetype::Xy(xy) = &sheet.archetype
        && chosen_orig.contains(&0)
        && xy_x_is_pre_summarized(xy)
    {
        return Err(StatsError::RequiresRawReplicates);
    }

    let max_len = chosen_orig.iter().map(|&idx| raw_cols[idx].len()).max().unwrap_or(0);
    let mut filtered_cols: Vec<Vec<Option<f64>>> = vec![Vec::new(); chosen_orig.len()];
    let mut dropped_fully_excluded_rows = 0_usize;
    let mut partially_excluded_cells = 0_usize;
    for r in 0..max_len {
        let mut any_active = false;
        let mut row_ex_count = 0_usize;
        for &orig_idx in &chosen_orig {
            if raw_cols[orig_idx].get(r).and_then(|c| c.filter(|x| x.is_finite())).is_some() {
                any_active = true;
            }
            if raw_excluded[orig_idx].get(r).copied().unwrap_or(false) {
                row_ex_count += 1;
            }
        }
        // Omit rows with zero active measurements anywhere in the table (including internal fully
        // excluded or blank rows) so row ordering of excluded records cannot alter MICE results.
        if !any_active {
            if row_ex_count > 0 {
                dropped_fully_excluded_rows += 1;
            }
            continue;
        }
        partially_excluded_cells += row_ex_count;
        for (pos, &orig_idx) in chosen_orig.iter().enumerate() {
            filtered_cols[pos].push(raw_cols[orig_idx].get(r).and_then(|c| c.filter(|x| x.is_finite())));
        }
    }

    let labels: Vec<String> = chosen_orig.iter().map(|&idx| raw_labels[idx].clone()).collect();
    let model_response_col = response_column.and_then(|r| chosen_orig.iter().position(|&orig| orig == r));
    let model_predictor_cols = if let Some(resp_pos) = model_response_col {
        if predictor_columns.is_empty() {
            (0..chosen_orig.len()).filter(|&pos| pos != resp_pos).collect()
        } else {
            predictor_columns
                .iter()
                .filter_map(|&p_orig| chosen_orig.iter().position(|&orig| orig == p_orig))
                .filter(|&pos| pos != resp_pos)
                .collect()
        }
    } else {
        Vec::new()
    };

    let excluded_cells: usize = chosen_orig.iter().map(|&idx| raw.excluded_per_col.get(idx).copied().unwrap_or(0)).sum();
    let ignored_non_numeric: Vec<(String, usize)> = chosen_orig
        .iter()
        .filter_map(|&idx| {
            let cnt = raw.non_numeric_per_col.get(idx).copied().unwrap_or(0);
            (cnt > 0).then(|| (raw_labels[idx].clone(), cnt))
        })
        .collect();

    Ok(ExtractedMiData {
        labels,
        cols: filtered_cols,
        model_response_col,
        model_predictor_cols,
        excluded_cells,
        dropped_fully_excluded_rows,
        partially_excluded_cells,
        ignored_non_numeric,
    })
}

pub(super) struct ExtractedOptionalColumns {
    pub(super) labels: Vec<String>,
    pub(super) cols: Vec<Vec<Option<f64>>>,
    pub(super) row_labels: Vec<String>,
    pub(super) row_source_indices: Vec<usize>,
    pub(super) row_has_excluded: Vec<bool>,
    pub(super) row_has_non_numeric: Vec<bool>,
    pub(super) row_has_any_entry: Vec<bool>,
    pub(super) excluded_cells: usize,
    pub(super) ignored_non_numeric: Vec<(String, usize)>,
}

pub(super) struct ExtractedCompleteMatrix {
    pub(super) labels: Vec<String>,
    pub(super) obs_labels: Vec<String>,
    pub(super) source_rows: Vec<usize>,
    pub(super) rows: Vec<Vec<f64>>,
    pub(super) accounting: ObservationAccounting,
    pub(super) ignored_non_numeric: Vec<(String, usize)>,
}

fn format_obs_row_labels(row_titles: &[String], n_rows: usize) -> Vec<String> {
    (0..n_rows)
        .map(|r| row_titles.get(r).map(|s| s.trim()).filter(|s| !s.is_empty()).map_or_else(|| format!("Obs {}", r + 1), ToOwned::to_owned))
        .collect()
}

fn extract_xy_optional_columns(xy: &curvebook_doc::XyTable, selected: &[usize]) -> Result<ExtractedOptionalColumns, StatsError> {
    if xy.y_subcolumn_mode.is_pre_summarized() {
        return Err(StatsError::RequiresRawReplicates);
    }
    let total_cols = 1 + xy.data_sets.len();
    let indices = try_resolve_selected_indices(selected, total_cols)?;
    if indices.contains(&0) && xy_x_is_pre_summarized(xy) {
        return Err(StatsError::RequiresRawReplicates);
    }
    let x_subs = xy_x_raw_subcols(xy);
    let y_subs = xy.y_subcolumn_mode.subcolumn_count().max(1);
    let uses_y = indices.iter().any(|&i| i > 0);
    let uses_x = indices.contains(&0);
    let n_subs = if uses_y && uses_x {
        y_subs.max(x_subs)
    } else if uses_y {
        y_subs
    } else {
        x_subs
    };

    let labels: Vec<String> = indices.iter().map(|&idx| if idx == 0 { xy.x_title.clone() } else { xy.data_sets[idx - 1].title.clone() }).collect();
    let mut cols = vec![Vec::new(); indices.len()];
    let mut col_nn = vec![0_usize; indices.len()];
    let mut row_labels = Vec::new();
    let mut row_source_indices = Vec::new();
    let mut row_has_excluded = Vec::new();
    let mut row_has_non_numeric = Vec::new();
    let mut row_has_any_entry = Vec::new();
    let mut excluded_cells = 0_usize;
    for r in 0..xy.row_count() {
        let base_lbl = xy.row_titles.get(r).map(|s| s.trim()).filter(|s| !s.is_empty()).map_or_else(|| format!("Obs {}", r + 1), ToOwned::to_owned);
        for sub in 0..n_subs {
            if n_subs > 1 && sub > 0 {
                let any_selected_entry = indices.iter().any(|&idx| {
                    if idx == 0 {
                        x_subs > 1 && xy.x_cells.get(r).and_then(|s| s.get(sub)).is_some_and(|c| !c.is_empty() || c.excluded)
                    } else {
                        xy.data_sets[idx - 1].cell(r, sub).is_some_and(|c| !c.is_empty() || c.excluded)
                    }
                });
                if !any_selected_entry {
                    continue;
                }
            }
            let mut r_ex = false;
            let mut r_nn = false;
            let mut r_any = false;
            for (pos, &idx) in indices.iter().enumerate() {
                let (val, c_ex, c_nn, c_any) = if idx == 0 {
                    let (ex, nn, any) = xy_x_cell_flags(xy, r, sub, x_subs);
                    (xy_x_active_at(xy, r, sub, x_subs), ex, nn, any)
                } else if let Some(c) = xy.data_sets[idx - 1].cell(r, sub) {
                    (c.active_number(), c.excluded, is_ignored_non_numeric_cell(c), !c.is_empty() || c.excluded)
                } else {
                    (None, false, false, false)
                };
                if c_ex {
                    excluded_cells += 1;
                    r_ex = true;
                } else if c_nn {
                    col_nn[pos] += 1;
                    r_nn = true;
                }
                if c_any {
                    r_any = true;
                }
                cols[pos].push(val);
            }
            row_has_excluded.push(r_ex);
            row_has_non_numeric.push(r_nn);
            row_has_any_entry.push(r_any);
            row_labels.push(if n_subs > 1 { format!("{base_lbl} (rep {})", sub + 1) } else { base_lbl.clone() });
            row_source_indices.push(r);
        }
    }
    let ignored_non_numeric: Vec<(String, usize)> =
        labels.iter().zip(col_nn.iter()).filter(|&(_, &cnt)| cnt > 0).map(|(lbl, &cnt)| (lbl.clone(), cnt)).collect();
    Ok(ExtractedOptionalColumns {
        labels,
        cols,
        row_labels,
        row_source_indices,
        row_has_excluded,
        row_has_non_numeric,
        row_has_any_entry,
        excluded_cells,
        ignored_non_numeric,
    })
}

pub(super) fn extract_optional_columns_with_accounting(sheet: &DataSheet, selected: &[usize]) -> Result<ExtractedOptionalColumns, StatsError> {
    match &sheet.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let indices = if selected.is_empty() {
                (0..mv.variables.len()).filter(|&idx| !matches!(mv.variables[idx].role, VariableRole::Categorical | VariableRole::Label)).collect()
            } else {
                try_resolve_selected_indices(selected, mv.variables.len())?
            };
            let n_rows = mv.row_count();
            let mut labels = Vec::with_capacity(indices.len());
            let mut cols = Vec::with_capacity(indices.len());
            let mut row_has_excluded = vec![false; n_rows];
            let mut row_has_non_numeric = vec![false; n_rows];
            let mut row_has_any_entry = vec![false; n_rows];
            let mut excluded_cells = 0_usize;
            let mut ignored_non_numeric = Vec::new();
            for idx in indices {
                let v = &mv.variables[idx];
                labels.push(v.title.clone());
                let mut col_vals = Vec::with_capacity(n_rows);
                let mut col_nn = 0_usize;
                for r in 0..n_rows {
                    if let Some(c) = v.cells.get(r) {
                        if !c.is_empty() || c.excluded {
                            row_has_any_entry[r] = true;
                        }
                        if c.excluded {
                            excluded_cells += 1;
                            row_has_excluded[r] = true;
                        } else if is_ignored_non_numeric_cell(c) {
                            col_nn += 1;
                            row_has_non_numeric[r] = true;
                        }
                        col_vals.push(c.active_number());
                    } else {
                        col_vals.push(None);
                    }
                }
                if col_nn > 0 {
                    ignored_non_numeric.push((v.title.clone(), col_nn));
                }
                cols.push(col_vals);
            }
            let row_labels = format_obs_row_labels(&mv.row_titles, n_rows);
            Ok(ExtractedOptionalColumns {
                labels,
                cols,
                row_labels,
                row_source_indices: (0..n_rows).collect(),
                row_has_excluded,
                row_has_non_numeric,
                row_has_any_entry,
                excluded_cells,
                ignored_non_numeric,
            })
        }
        TableArchetype::Column(col_tab) => {
            if col_tab.subcolumn_mode.is_pre_summarized() {
                return Err(StatsError::RequiresRawReplicates);
            }
            if matches!(col_tab.subcolumn_mode, SubcolumnMode::RawReplicates(k) if k > 1) {
                return Err(StatsError::IncompatibleTable { analysis: "multivariate correlation", actual: curvebook_doc::TableKind::Column });
            }
            let indices = try_resolve_selected_indices(selected, col_tab.data_sets.len())?;
            let n_rows = col_tab.row_count();
            let mut labels = Vec::with_capacity(indices.len());
            let mut cols = Vec::with_capacity(indices.len());
            let mut row_has_excluded = vec![false; n_rows];
            let mut row_has_non_numeric = vec![false; n_rows];
            let mut row_has_any_entry = vec![false; n_rows];
            let mut excluded_cells = 0_usize;
            let mut ignored_non_numeric = Vec::new();
            for idx in indices {
                let ds = &col_tab.data_sets[idx];
                labels.push(ds.title.clone());
                let mut col_vals = Vec::with_capacity(n_rows);
                let mut col_nn = 0_usize;
                for r in 0..n_rows {
                    if let Some(c) = ds.cells.get(r).and_then(|subs| subs.first()) {
                        if !c.is_empty() || c.excluded {
                            row_has_any_entry[r] = true;
                        }
                        if c.excluded {
                            excluded_cells += 1;
                            row_has_excluded[r] = true;
                        } else if is_ignored_non_numeric_cell(c) {
                            col_nn += 1;
                            row_has_non_numeric[r] = true;
                        }
                        col_vals.push(c.active_number());
                    } else {
                        col_vals.push(None);
                    }
                }
                if col_nn > 0 {
                    ignored_non_numeric.push((ds.title.clone(), col_nn));
                }
                cols.push(col_vals);
            }
            let row_labels = format_obs_row_labels(&col_tab.row_titles, n_rows);
            Ok(ExtractedOptionalColumns {
                labels,
                cols,
                row_labels,
                row_source_indices: (0..n_rows).collect(),
                row_has_excluded,
                row_has_non_numeric,
                row_has_any_entry,
                excluded_cells,
                ignored_non_numeric,
            })
        }
        TableArchetype::Xy(xy) => extract_xy_optional_columns(xy, selected),
        other => Err(StatsError::IncompatibleTable { analysis: "multivariate correlation", actual: other.kind() }),
    }
}

pub(super) fn extract_complete_matrix_rows_with_accounting(sheet: &DataSheet, selected: &[usize]) -> Result<ExtractedCompleteMatrix, StatsError> {
    let opt = extract_optional_columns_with_accounting(sheet, selected)?;
    if opt.labels.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "multivariate variables", required: 2, actual: opt.labels.len() });
    }
    let n_rows = opt.cols[0].len();
    let active_end = (0..n_rows).rfind(|&r| opt.row_has_any_entry.get(r).copied().unwrap_or(false)).map_or(0, |r| r + 1);
    let mut obs_labels = Vec::new();
    let mut source_rows = Vec::new();
    let mut rows = Vec::new();
    let mut accounting = ObservationAccounting::new(ObservationAccountingKind::Regression, 0);
    accounting.excluded_cells = opt.excluded_cells;
    accounting.ignored_non_numeric_cells = opt.ignored_non_numeric.iter().map(|(_, c)| *c).sum();

    for r in 0..active_end {
        let mut row = Vec::with_capacity(opt.labels.len());
        let mut ok = true;
        for col in &opt.cols {
            if let Some(v) = col.get(r).and_then(|x| *x)
                && v.is_finite()
            {
                row.push(v);
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            let r_label = opt.row_labels.get(r).cloned().unwrap_or_else(|| format!("Obs {}", r + 1));
            obs_labels.push(r_label);
            source_rows.push(opt.row_source_indices.get(r).copied().unwrap_or(r));
            rows.push(row);
        } else if opt.row_has_any_entry.get(r).copied().unwrap_or(false) {
            record_omitted_row_reason(
                &mut accounting,
                opt.row_has_excluded.get(r).copied().unwrap_or(false),
                opt.row_has_non_numeric.get(r).copied().unwrap_or(false),
                false,
            );
        }
    }
    if rows.len() < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "multivariate complete rows", required: 3, actual: rows.len() });
    }
    accounting.analyzed = rows.len();
    Ok(ExtractedCompleteMatrix { labels: opt.labels, obs_labels, source_rows, rows, accounting, ignored_non_numeric: opt.ignored_non_numeric })
}

#[cfg(test)]
type OptionalColumnPair = (Vec<String>, Vec<Vec<Option<f64>>>);

#[cfg(test)]
pub(super) fn extract_optional_columns(sheet: &DataSheet, selected: &[usize]) -> Result<OptionalColumnPair, StatsError> {
    let opt = extract_optional_columns_with_accounting(sheet, selected)?;
    Ok((opt.labels, opt.cols))
}

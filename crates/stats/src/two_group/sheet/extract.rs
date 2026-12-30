use curvebook_doc::{
    AnalysisSpec, DataSheet, MultipleVariablesTable, ObservationAccounting, ObservationAccountingKind, TableArchetype, TwoGroupSpec, VariableRole,
};

use crate::common::{extract_numeric_columns, is_ignored_non_numeric_cell, mv_cell_token, record_omitted_row_reason, try_resolve_selected_indices};
use crate::error::StatsError;
use crate::formula_design::pinned_binary_levels;

pub(super) struct LabeledGroupSample {
    pub(super) label: String,
    pub(super) values: Vec<f64>,
}

pub(super) struct MvTwoGroupExtraction {
    pub(super) group_a: LabeledGroupSample,
    pub(super) group_b: LabeledGroupSample,
    pub(super) skipped_missing: usize,
    pub(super) ignored_non_numeric: Vec<(String, usize)>,
    pub(super) accounting: ObservationAccounting,
}

pub(super) fn resolve_mv_one_sample_selection(sheet: &DataSheet, selected: &[usize], mv_response: Option<usize>) -> Result<Vec<usize>, StatsError> {
    match &sheet.archetype {
        TableArchetype::Column(col_tab) => {
            let indices = try_resolve_selected_indices(selected, col_tab.data_sets.len())?;
            if !selected.is_empty() {
                if indices.is_empty() {
                    return Err(StatsError::EmptyInput);
                }
                return Ok(indices);
            }
            let &first_idx = indices.first().ok_or(StatsError::EmptyInput)?;
            Ok(vec![first_idx])
        }
        TableArchetype::MultipleVariables(mv) => {
            let indices = try_resolve_selected_indices(selected, mv.variables.len())?;
            if let Some(r_col) = mv_response {
                if r_col >= mv.variables.len() {
                    return Err(StatsError::MissingColumn { index: r_col });
                }
                return Ok(vec![r_col]);
            }
            let numeric_indices: Vec<usize> = indices.into_iter().filter(|&i| is_mv_numeric_response_candidate(&mv.variables[i])).collect();
            if !selected.is_empty() {
                if numeric_indices.is_empty() {
                    return Err(StatsError::InvalidParameter { name: "selected_data_sets", value: 0.0 });
                }
                return Ok(numeric_indices);
            }
            let &first_idx = numeric_indices.first().ok_or(StatsError::EmptyInput)?;
            Ok(vec![first_idx])
        }
        _ => Ok(selected.to_vec()),
    }
}

pub(super) fn extract_two_group_wide_columns(sheet: &DataSheet, selected: &[usize]) -> Result<Vec<crate::common::ExtractedColumn>, StatsError> {
    match &sheet.archetype {
        TableArchetype::Column(col_tab) => {
            if col_tab.subcolumn_mode.is_pre_summarized() {
                return Err(StatsError::RequiresRawReplicates);
            }
            let indices = try_resolve_selected_indices(selected, col_tab.data_sets.len())?;
            if !selected.is_empty() && indices.len() != 2 {
                return Err(StatsError::InvalidParameter { name: "selected_data_sets", value: indices.len() as f64 });
            }
            if indices.len() < 2 {
                return Err(StatsError::InsufficientSampleSize { context: "two-group comparison columns", required: 2, actual: indices.len() });
            }
            extract_numeric_columns(sheet, &indices[..2])
        }
        TableArchetype::MultipleVariables(mv) => {
            let indices = try_resolve_selected_indices(selected, mv.variables.len())?;
            let numeric_indices: Vec<usize> = indices.into_iter().filter(|&i| is_mv_numeric_response_candidate(&mv.variables[i])).collect();
            if !selected.is_empty() && numeric_indices.len() != 2 {
                return Err(StatsError::InvalidParameter { name: "selected_data_sets", value: numeric_indices.len() as f64 });
            }
            if numeric_indices.len() < 2 {
                return Err(StatsError::InsufficientSampleSize {
                    context: "two-group comparison columns",
                    required: 2,
                    actual: numeric_indices.len(),
                });
            }
            extract_numeric_columns(sheet, &numeric_indices[..2])
        }
        _ => extract_numeric_columns(sheet, selected),
    }
}

fn infer_mv_group_column(mv: &MultipleVariablesTable, response_col: Option<usize>, selected: &[usize]) -> Result<usize, StatsError> {
    let pool = try_resolve_selected_indices(selected, mv.variables.len())?;
    let candidates: Vec<usize> = pool
        .into_iter()
        .filter(|&idx| Some(idx) != response_col && mv.variables.get(idx).is_some_and(|v| v.role == VariableRole::Categorical))
        .collect();
    match candidates.as_slice() {
        [only] => Ok(*only),
        _ => Err(StatsError::InvalidParameter { name: "mv_group_column", value: candidates.len() as f64 }),
    }
}

pub(super) fn is_mv_numeric_response_candidate(var: &curvebook_doc::VariableColumn) -> bool {
    !matches!(var.role, VariableRole::Categorical | VariableRole::Label)
}

fn select_default_mv_response_column(mv: &MultipleVariablesTable, candidates: &[usize]) -> Option<usize> {
    if candidates.len() <= 1 {
        return candidates.first().copied();
    }
    let active: Vec<usize> = candidates
        .iter()
        .copied()
        .filter(|&idx| mv.variables.get(idx).is_some_and(|v| v.cells.iter().any(|c| c.active_number().is_some())))
        .collect();
    // On multi-column MV tables (such as qPCR pipelines with derived columns), prefer the last
    // active calculated response column, then the last active numeric column, then the last candidate.
    active
        .iter()
        .copied()
        .rfind(|&idx| mv.variables.get(idx).is_some_and(|v| v.role == VariableRole::Calculated))
        .or_else(|| active.last().copied())
        .or_else(|| candidates.last().copied())
}

fn infer_mv_response_column(mv: &MultipleVariablesTable, group_col: usize, selected: &[usize]) -> Result<usize, StatsError> {
    let pool = try_resolve_selected_indices(selected, mv.variables.len())?;
    let candidates: Vec<usize> =
        pool.into_iter().filter(|&idx| idx != group_col && mv.variables.get(idx).is_some_and(is_mv_numeric_response_candidate)).collect();
    select_default_mv_response_column(mv, &candidates)
        .ok_or(StatsError::InvalidParameter { name: "mv_response_column", value: candidates.len() as f64 })
}

pub(super) fn resolve_mv_two_group_inputs(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    tg: &TwoGroupSpec,
) -> Result<Option<MvTwoGroupExtraction>, StatsError> {
    let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
        return Ok(None);
    };
    let selected = try_resolve_selected_indices(&spec.selected_data_sets, mv.variables.len())?;
    let explicit_mode = tg.mv_group_column.is_some() || tg.mv_response_column.is_some();
    let (g_col, r_col) = if explicit_mode {
        let g = match tg.mv_group_column {
            Some(g) => g,
            None => infer_mv_group_column(mv, tg.mv_response_column, &spec.selected_data_sets)?,
        };
        let r = match tg.mv_response_column {
            Some(r) => r,
            None => infer_mv_response_column(mv, g, &spec.selected_data_sets)?,
        };
        (g, r)
    } else {
        let cat_cols: Vec<usize> = selected.iter().copied().filter(|&i| mv.variables[i].role == VariableRole::Categorical).collect();
        let num_cols: Vec<usize> = selected.iter().copied().filter(|&i| mv.variables.get(i).is_some_and(is_mv_numeric_response_candidate)).collect();
        if cat_cols.len() >= 2 {
            return Err(StatsError::InvalidParameter { name: "mv_group_column", value: cat_cols.len() as f64 });
        }
        if cat_cols.len() == 1 {
            let r_col = select_default_mv_response_column(mv, &num_cols)
                .ok_or(StatsError::InvalidParameter { name: "mv_response_column", value: num_cols.len() as f64 })?;
            (cat_cols[0], r_col)
        } else {
            return Ok(None);
        }
    };

    let g_var = mv.variables.get(g_col).ok_or(StatsError::MissingColumn { index: g_col })?;
    let r_var = mv.variables.get(r_col).ok_or(StatsError::MissingColumn { index: r_col })?;
    if g_col == r_col {
        return Err(StatsError::InvalidParameter { name: "mv_group_column", value: g_col as f64 });
    }

    let active_levels: Vec<String> = g_var.ordered_levels().into_iter().filter(|l| l.included_count > 0).map(|l| l.level).collect();
    let pinned = pinned_binary_levels(&spec.level_numbering, g_col);
    let has_pinned = pinned.is_some();
    let levels: [String; 2] = if let Some([l0, l1]) = pinned {
        if !active_levels.iter().any(|a| a == &l0) || !active_levels.iter().any(|a| a == &l1) {
            return Err(StatsError::InvalidParameter { name: "mv_group_level", value: g_col as f64 });
        }
        if active_levels.len() != 2 {
            return Err(StatsError::DimensionMismatch { expected: 2, actual: active_levels.len() });
        }
        [l0, l1]
    } else {
        if active_levels.len() != 2 {
            return Err(StatsError::DimensionMismatch { expected: 2, actual: active_levels.len() });
        }
        let mut iter = active_levels.into_iter();
        let a = iter.next().ok_or(StatsError::DimensionMismatch { expected: 2, actual: 0 })?;
        let b = iter.next().ok_or(StatsError::DimensionMismatch { expected: 2, actual: 1 })?;
        [a, b]
    };

    let mut vals_a = Vec::new();
    let mut vals_b = Vec::new();
    let mut skipped_missing = 0_usize;
    let mut non_numeric_response = 0_usize;
    let mut accounting = ObservationAccounting::new(ObservationAccountingKind::Unpaired, 0);
    for r in 0..mv.row_count() {
        let Some(gc) = g_var.cells.get(r) else {
            continue;
        };
        let Some(rc) = r_var.cells.get(r) else {
            continue;
        };
        if gc.excluded {
            accounting.excluded_cells = accounting.excluded_cells.saturating_add(1);
        }
        if rc.excluded {
            accounting.excluded_cells = accounting.excluded_cells.saturating_add(1);
        }
        let resp_non_num = is_ignored_non_numeric_cell(rc);
        if resp_non_num {
            non_numeric_response += 1;
        }
        let tok = mv_cell_token(gc);
        let num = rc.active_number();
        match (tok.as_deref(), num) {
            (Some(t), Some(y)) if t == levels[0] => vals_a.push(y),
            (Some(t), Some(y)) if t == levels[1] => vals_b.push(y),
            _ => {
                if !gc.is_empty() || !rc.is_empty() || gc.excluded || rc.excluded {
                    skipped_missing += 1;
                    record_omitted_row_reason(&mut accounting, gc.excluded || rc.excluded, resp_non_num, false);
                }
            }
        }
    }

    if vals_a.is_empty() || vals_b.is_empty() {
        if has_pinned {
            return Err(StatsError::InvalidParameter { name: "mv_group_level", value: g_col as f64 });
        }
        return Err(StatsError::InsufficientSampleSize {
            context: "two-group MV level observations",
            required: 1,
            actual: vals_a.len().min(vals_b.len()),
        });
    }

    accounting.analyzed = vals_a.len().saturating_add(vals_b.len());
    accounting.ignored_non_numeric_cells = non_numeric_response;
    let ignored = if non_numeric_response > 0 { vec![(r_var.title.clone(), non_numeric_response)] } else { Vec::new() };
    Ok(Some(MvTwoGroupExtraction {
        group_a: LabeledGroupSample { label: levels[0].clone(), values: vals_a },
        group_b: LabeledGroupSample { label: levels[1].clone(), values: vals_b },
        skipped_missing,
        ignored_non_numeric: ignored,
        accounting,
    }))
}

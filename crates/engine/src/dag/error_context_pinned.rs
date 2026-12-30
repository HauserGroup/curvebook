//! Pinned binary-level error context enrichment (`F59d` / Decision #5) for MV Two-Group
//! comparisons (`mv_group_level`), CMH (`exposure_level`, `outcome_level`), and Logistic GLM
//! (`logistic_text_levels`).

use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, DataSheet, GlmWeightSpec, MultipleVariablesTable, TableArchetype, VariableRole};
use curvebook_stats::formula_design::{collect_formula_columns, pinned_binary_levels};

use super::{active_mv_levels, as_nonneg_usize, col_name, excluded_mv_levels};

fn raw_active_mv_levels(mv: &MultipleVariablesTable, col: usize) -> Vec<String> {
    mv.variables.get(col).map(|v| v.ordered_levels().into_iter().filter(|l| l.included_count > 0).map(|l| l.level).collect()).unwrap_or_default()
}

fn format_active_excluded_suffix(active: &[String], excluded: &[String]) -> String {
    let mut details = Vec::new();
    if !active.is_empty() {
        details.push(format!("active: {}", active.join(", ")));
    }
    if !excluded.is_empty() {
        details.push(format!("excluded: {}", excluded.join(", ")));
    }
    if details.is_empty() { String::new() } else { format!(" ({})", details.join("; ")) }
}

fn format_missing_pinned_message(
    role_prefix: &str,
    col_label: &str,
    missing: &[&str],
    active: &[String],
    excluded: &[String],
    complete_case_only: bool,
) -> String {
    let missing_fmt: Vec<String> = missing.iter().map(|l| format!("`{l}`")).collect();
    let mut details = vec![String::from(if complete_case_only { "no active complete cases" } else { "no active observations" })];
    if !active.is_empty() {
        details.push(format!("active: {}", active.join(", ")));
    }
    if !excluded.is_empty() {
        details.push(format!("excluded: {}", excluded.join(", ")));
    }
    format!("{role_prefix} {col_label} is missing pinned level(s) {} ({})", missing_fmt.join(", "), details.join("; "))
}

fn push_unseen_pinned<'a>(l0: &'a str, l1: &'a str, seen_0: bool, seen_1: bool, missing: &mut Vec<&'a str>) -> bool {
    let mut any = false;
    if !seen_0 {
        missing.push(l0);
        any = true;
    }
    if !seen_1 {
        missing.push(l1);
        any = true;
    }
    any
}

fn infer_mv_two_group_response_col(mv: &MultipleVariablesTable, selected: &[usize], g_col: usize) -> Option<usize> {
    let pool: Vec<usize> =
        if selected.is_empty() { (0..mv.variables.len()).collect() } else { selected.iter().copied().filter(|&i| i < mv.variables.len()).collect() };
    let candidates: Vec<usize> = pool
        .into_iter()
        .filter(|&i| i != g_col && mv.variables.get(i).is_some_and(|v| !matches!(v.role, VariableRole::Categorical | VariableRole::Label)))
        .collect();
    if candidates.len() <= 1 {
        return candidates.first().copied();
    }
    let active: Vec<usize> =
        candidates.iter().copied().filter(|&i| mv.variables.get(i).is_some_and(|v| v.cells.iter().any(|c| c.active_number().is_some()))).collect();
    active
        .iter()
        .copied()
        .rfind(|&i| mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Calculated))
        .or_else(|| active.last().copied())
        .or_else(|| candidates.last().copied())
}

pub(super) fn describe_missing_mv_group_level(source_ds: &DataSheet, analysis: &AnalysisSpec, value: f64) -> Option<String> {
    let TableArchetype::MultipleVariables(mv) = &source_ds.archetype else {
        return None;
    };
    let col = as_nonneg_usize(value).or(match &analysis.kind {
        AnalysisKind::TwoGroupComparison(tg) => tg.mv_group_column,
        _ => None,
    })?;
    let col_label = col_name(&source_ds.archetype, col);
    let active = active_mv_levels(mv, col);
    let excluded = excluded_mv_levels(mv, col);
    let Some([l0, l1]) = pinned_binary_levels(&analysis.level_numbering, col) else {
        let suffix = format_active_excluded_suffix(&active, &excluded);
        return Some(format!("two-group grouping column {col_label} is missing an expected group level{suffix}"));
    };
    let raw_active = raw_active_mv_levels(mv, col);
    let mut missing: Vec<&str> = [l0.as_str(), l1.as_str()].into_iter().filter(|lvl| !raw_active.iter().any(|a| a == lvl)).collect();
    let mut complete_case_only = false;
    if missing.is_empty()
        && let AnalysisKind::TwoGroupComparison(tg) = &analysis.kind
        && let Some(r_col) = tg.mv_response_column.or_else(|| infer_mv_two_group_response_col(mv, &analysis.selected_data_sets, col))
        && let (Some(g_var), Some(r_var)) = (mv.variables.get(col), mv.variables.get(r_col))
    {
        let (mut seen_0, mut seen_1) = (false, false);
        for r in 0..mv.row_count() {
            if let (Some(tok), Some(_)) = (g_var.cells.get(r).and_then(Cell::categorical_token), r_var.cells.get(r).and_then(Cell::active_number)) {
                if tok.as_ref() == l0 {
                    seen_0 = true;
                } else if tok.as_ref() == l1 {
                    seen_1 = true;
                }
            }
        }
        complete_case_only = push_unseen_pinned(l0.as_str(), l1.as_str(), seen_0, seen_1, &mut missing);
    }
    if !missing.is_empty() {
        return Some(format_missing_pinned_message("two-group grouping column", &col_label, &missing, &active, &excluded, complete_case_only));
    }
    let suffix = format_active_excluded_suffix(&active, &excluded);
    Some(format!("two-group grouping column {col_label} does not match pinned levels (`{l0}`, `{l1}`){suffix}"))
}

pub(super) fn describe_missing_cmh_level(source_ds: &DataSheet, analysis: &AnalysisSpec, name: &str, value: f64) -> Option<String> {
    let TableArchetype::MultipleVariables(mv) = &source_ds.archetype else {
        return None;
    };
    let is_exposure = name == "exposure_level";
    let role = if is_exposure { "exposure" } else { "outcome" };
    let col = as_nonneg_usize(value)?;
    let col_label = col_name(&source_ds.archetype, col);
    let active = active_mv_levels(mv, col);
    let excluded = excluded_mv_levels(mv, col);
    let Some([l0, l1]) = pinned_binary_levels(&analysis.level_numbering, col) else {
        let suffix = format_active_excluded_suffix(&active, &excluded);
        return Some(format!("CMH {role} column {col_label} is missing an expected level{suffix}"));
    };
    let raw_active = raw_active_mv_levels(mv, col);
    let mut missing: Vec<&str> = [l0.as_str(), l1.as_str()].into_iter().filter(|lvl| !raw_active.iter().any(|a| a == lvl)).collect();
    let mut complete_case_only = false;
    if missing.is_empty()
        && let AnalysisKind::CochranMantelHaenszel(cmh) = &analysis.kind
    {
        let cat_cols: Vec<usize> = mv.variables.iter().enumerate().filter(|(_, v)| v.role == VariableRole::Categorical).map(|(i, _)| i).collect();
        let exp_col = cmh.exposure_column.or_else(|| cat_cols.first().copied());
        let out_col = cmh.outcome_column.or_else(|| cat_cols.iter().copied().find(|&c| Some(c) != exp_col));
        let str_col = cmh.stratum_column.or_else(|| cat_cols.iter().copied().find(|&c| Some(c) != exp_col && Some(c) != out_col));
        if let (Some(ec), Some(oc), Some(sc)) = (exp_col, out_col, str_col)
            && let (Some(ev), Some(ov), Some(sv)) = (mv.variables.get(ec), mv.variables.get(oc), mv.variables.get(sc))
        {
            let cnt_var = cmh.count_column.and_then(|cc| mv.variables.get(cc));
            let (mut seen_0, mut seen_1) = (false, false);
            for r in 0..mv.row_count() {
                let Some(e_tok) = ev.cells.get(r).and_then(Cell::categorical_token) else {
                    continue;
                };
                let Some(o_tok) = ov.cells.get(r).and_then(Cell::categorical_token) else {
                    continue;
                };
                if sv.cells.get(r).and_then(Cell::categorical_token).is_none() {
                    continue;
                }
                if cnt_var.is_some_and(|cv| cv.cells.get(r).and_then(Cell::active_number).is_none()) {
                    continue;
                }
                let tok = if is_exposure { e_tok.as_ref() } else { o_tok.as_ref() };
                if tok == l0 {
                    seen_0 = true;
                } else if tok == l1 {
                    seen_1 = true;
                }
            }
            complete_case_only = push_unseen_pinned(l0.as_str(), l1.as_str(), seen_0, seen_1, &mut missing);
        }
    }
    if !missing.is_empty() {
        let prefix = format!("CMH {role} column");
        return Some(format_missing_pinned_message(&prefix, &col_label, &missing, &active, &excluded, complete_case_only));
    }
    let suffix = format_active_excluded_suffix(&active, &excluded);
    Some(format!("CMH {role} column {col_label} does not match pinned levels (`{l0}`, `{l1}`){suffix}"))
}

pub(super) fn describe_invalid_logistic_outcome_levels(source_ds: &DataSheet, analysis: &AnalysisSpec, value: f64) -> Option<String> {
    let TableArchetype::MultipleVariables(mv) = &source_ds.archetype else {
        return None;
    };
    let AnalysisKind::GeneralizedLinearModel(glm) = &analysis.kind else {
        return None;
    };
    let col = glm.response_column;
    let col_label = col_name(&source_ds.archetype, col);
    let active = active_mv_levels(mv, col);
    let excluded = excluded_mv_levels(mv, col);
    let suffix = format_active_excluded_suffix(&active, &excluded);

    if let Some([neg, pos]) = pinned_binary_levels(&analysis.level_numbering, col) {
        let raw_active = raw_active_mv_levels(mv, col);
        let mut missing: Vec<&str> = [neg.as_str(), pos.as_str()].into_iter().filter(|lvl| !raw_active.iter().any(|a| a == lvl)).collect();
        let mut complete_case_only = false;
        if missing.is_empty()
            && raw_active.len() == 2
            && let Some(resp_var) = mv.variables.get(col)
        {
            let req_preds: Vec<usize> = match &glm.formula {
                Some(f) => collect_formula_columns(f),
                None => glm.predictor_columns.clone(),
            };
            let weight_col = match glm.weights {
                GlmWeightSpec::Column(wc) => Some(wc),
                _ => None,
            };
            let (mut seen_0, mut seen_1) = (false, false);
            for r in 0..mv.row_count() {
                let Some(tok) = resp_var.cells.get(r).and_then(Cell::categorical_token) else {
                    continue;
                };
                let preds_ok = req_preds.iter().all(|&pc| {
                    mv.variables.get(pc).and_then(|v| v.cells.get(r)).is_some_and(|c| {
                        if mv.variables.get(pc).is_some_and(|v| v.role == VariableRole::Categorical) {
                            c.categorical_token().is_some()
                        } else {
                            c.active_number().is_some()
                        }
                    })
                });
                let weight_ok = weight_col.is_none_or(|wc| mv.variables.get(wc).and_then(|v| v.cells.get(r)).and_then(Cell::active_number).is_some());
                if !preds_ok || !weight_ok {
                    continue;
                }
                if tok.as_ref() == neg {
                    seen_0 = true;
                } else if tok.as_ref() == pos {
                    seen_1 = true;
                }
            }
            complete_case_only = push_unseen_pinned(neg.as_str(), pos.as_str(), seen_0, seen_1, &mut missing);
        }
        if !missing.is_empty() {
            return Some(format_missing_pinned_message("logistic response column", &col_label, &missing, &active, &excluded, complete_case_only));
        }
        return Some(format!(
            "logistic response column {col_label} has {} active level(s){suffix}, but requires exactly 2 (`{neg}`, `{pos}`)",
            raw_active.len()
        ));
    }

    let actual = as_nonneg_usize(value).unwrap_or(0);
    Some(format!("logistic response column {col_label} has {actual} active level(s){suffix}, but requires exactly 2"))
}

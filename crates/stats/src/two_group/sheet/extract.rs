use std::collections::BTreeMap;

use curvebook_doc::{
    AnalysisSpec, DataSheet, MultipleVariablesTable, ObservationAccounting, ObservationAccountingKind, PairedObservationAccounting, TableArchetype,
    TwoGroupSpec, VariableRole,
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

/// Canonical result of binding tidy/long `MultipleVariables` rows to declared Subject IDs (`R39.8`, `EW-A11`).
pub(super) struct MvPairedSubjectExtraction {
    pub(super) group_a: LabeledGroupSample,
    pub(super) group_b: LabeledGroupSample,
    pub(super) incomplete_subjects: usize,
    pub(super) omitted_missing_subject_id: usize,
    pub(super) omitted_non_numeric_rows: usize,
    pub(super) non_numeric_cells: usize,
    pub(super) excluded_cells: usize,
    pub(super) response_title: String,
    pub(super) subject_title: String,
    pub(super) paired_accounting: PairedObservationAccounting,
}

/// Resolve tidy/long `MultipleVariables` rows by exact trimmed Subject ID across two group levels.
///
/// Matches strictly on trimmed non-empty subject tokens independent of row order (sorted by ID via
/// `BTreeMap`). Duplicate active `(subject_id, group)` entries fail with
/// [`StatsError::DuplicateSubjectGroupEntry`] rather than silently averaging or dropping rows.
pub(super) fn resolve_mv_paired_by_subject(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    tg: &TwoGroupSpec,
    subject_col: usize,
) -> Result<MvPairedSubjectExtraction, StatsError> {
    let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
        return Err(StatsError::InvalidParameter { name: "subject_variable", value: subject_col as f64 });
    };
    let s_var = mv.variables.get(subject_col).ok_or(StatsError::MissingColumn { index: subject_col })?;
    let (g_col, r_col) = resolve_mv_group_and_response_cols(mv, spec, tg, Some(subject_col))?;
    if subject_col == g_col || subject_col == r_col || g_col == r_col {
        return Err(StatsError::InvalidParameter { name: "subject_variable", value: subject_col as f64 });
    }
    let g_var = mv.variables.get(g_col).ok_or(StatsError::MissingColumn { index: g_col })?;
    let r_var = mv.variables.get(r_col).ok_or(StatsError::MissingColumn { index: r_col })?;
    let (levels, has_pinned) = resolve_binary_levels(spec, g_col, g_var)?;

    // Map trimmed Subject ID -> (active values in level 0, active values in level 1).
    let mut by_subject: BTreeMap<String, (Vec<f64>, Vec<f64>)> = BTreeMap::new();
    let mut omitted_missing_subject_id = 0_usize;
    let mut omitted_non_numeric_rows = 0_usize;
    let mut non_numeric_cells = 0_usize;
    let mut excluded_cells = 0_usize;
    let mut omitted_missing_other = 0_usize;
    let mut omitted_excluded_rows = 0_usize;

    for r in 0..mv.row_count() {
        let Some(sc) = s_var.cells.get(r) else { continue };
        let Some(gc) = g_var.cells.get(r) else { continue };
        let Some(rc) = r_var.cells.get(r) else { continue };
        if sc.excluded {
            excluded_cells = excluded_cells.saturating_add(1);
        }
        if gc.excluded {
            excluded_cells = excluded_cells.saturating_add(1);
        }
        if rc.excluded {
            excluded_cells = excluded_cells.saturating_add(1);
        }
        let resp_non_num = is_ignored_non_numeric_cell(rc);
        if resp_non_num {
            non_numeric_cells = non_numeric_cells.saturating_add(1);
        }
        let row_excluded = sc.excluded || gc.excluded || rc.excluded;
        let row_all_empty = sc.is_empty() && gc.is_empty() && rc.is_empty() && !row_excluded;
        if row_all_empty {
            continue;
        }

        let subj_tok = mv_cell_token(sc).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        let grp_tok = mv_cell_token(gc).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        let resp_num = rc.active_number();

        let Some(subj_id) = subj_tok else {
            // Each omitted row counts under one reason; an excluded cell comes first.
            if row_excluded {
                omitted_excluded_rows = omitted_excluded_rows.saturating_add(1);
            } else {
                omitted_missing_subject_id = omitted_missing_subject_id.saturating_add(1);
            }
            continue;
        };

        let entry = by_subject.entry(subj_id).or_default();
        match (grp_tok.as_deref(), resp_num) {
            (Some(g), Some(y)) if g == levels[0] => entry.0.push(y),
            (Some(g), Some(y)) if g == levels[1] => entry.1.push(y),
            _ => {
                if row_excluded {
                    omitted_excluded_rows = omitted_excluded_rows.saturating_add(1);
                } else if resp_non_num {
                    omitted_non_numeric_rows = omitted_non_numeric_rows.saturating_add(1);
                } else {
                    omitted_missing_other = omitted_missing_other.saturating_add(1);
                }
            }
        }
    }

    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut incomplete_subjects = 0_usize;
    let mut omitted_unpaired_a = 0_usize;
    let mut omitted_unpaired_b = 0_usize;

    for (subj_id, (a_vals, b_vals)) in by_subject {
        if a_vals.len() > 1 {
            return Err(StatsError::DuplicateSubjectGroupEntry { subject_id: subj_id, group: levels[0].clone(), count: a_vals.len() });
        }
        if b_vals.len() > 1 {
            return Err(StatsError::DuplicateSubjectGroupEntry { subject_id: subj_id, group: levels[1].clone(), count: b_vals.len() });
        }
        match (a_vals.first().copied(), b_vals.first().copied()) {
            (Some(a), Some(b)) => {
                xs.push(a);
                ys.push(b);
            }
            (Some(_), None) => {
                incomplete_subjects = incomplete_subjects.saturating_add(1);
                omitted_unpaired_a = omitted_unpaired_a.saturating_add(1);
            }
            (None, Some(_)) => {
                incomplete_subjects = incomplete_subjects.saturating_add(1);
                omitted_unpaired_b = omitted_unpaired_b.saturating_add(1);
            }
            (None, None) => {
                incomplete_subjects = incomplete_subjects.saturating_add(1);
            }
        }
    }

    if xs.is_empty() {
        if has_pinned {
            return Err(StatsError::InvalidParameter { name: "mv_group_level", value: g_col as f64 });
        }
        return Err(StatsError::InsufficientSampleSize { context: "paired subject-bound observations", required: 2, actual: 0 });
    }

    let paired_accounting = PairedObservationAccounting {
        pairs_analyzed: xs.len(),
        omitted_excluded: omitted_excluded_rows,
        omitted_non_numeric: omitted_non_numeric_rows,
        omitted_missing_partner: omitted_unpaired_a
            .saturating_add(omitted_unpaired_b)
            .saturating_add(omitted_missing_subject_id)
            .saturating_add(omitted_missing_other),
    };

    Ok(MvPairedSubjectExtraction {
        group_a: LabeledGroupSample { label: levels[0].clone(), values: xs },
        group_b: LabeledGroupSample { label: levels[1].clone(), values: ys },
        incomplete_subjects,
        omitted_missing_subject_id,
        omitted_non_numeric_rows,
        non_numeric_cells,
        excluded_cells,
        response_title: r_var.title.clone(),
        subject_title: s_var.title.clone(),
        paired_accounting,
    })
}

pub(super) struct MvPairedRunCtx<'a> {
    pub(super) alternative: curvebook_doc::analysis::AlternativeHypothesis,
    pub(super) conf: curvebook_math::ConfidenceLevel,
    pub(super) bf_prior_r: Option<f64>,
    pub(super) is_two_sided: bool,
    pub(super) fmt: super::SheetFormatCtx,
    pub(super) cancelled: Option<&'a std::sync::atomic::AtomicBool>,
}

pub(super) fn run_mv_paired_by_subject_comparison(
    res: &mut curvebook_doc::ResultSheet,
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    tg: &TwoGroupSpec,
    subject_col: usize,
    run_ctx: MvPairedRunCtx<'_>,
) -> Result<(), crate::CancellableStatsError> {
    let MvPairedRunCtx { alternative, conf, bf_prior_r, is_two_sided, fmt, cancelled } = run_ctx;
    use super::populate::{append_paired_normality_checklist, populate_paired_t_sheet, populate_paired_yuen_sheet};
    use super::populate_nonparametric::{populate_paired_sign_sheet, populate_wilcoxon_paired_sheet};
    use super::{
        BootstrapRunCtx, GroupPairMeta, append_jzs_bayes_factor_or_warn, append_selected_two_group_bootstrap_tab, append_tost_or_warn,
        paired_sign_test_with_alternative, paired_t_test_with_alternative, ratio_paired_t_test_with_alternative, tost_from_paired_result,
        wilcoxon_matched_pairs_with_alternative, yuen_paired_test,
    };
    use curvebook_doc::TwoGroupMethod;

    if !tg.method.is_paired() {
        return Err(StatsError::InvalidParameter { name: "subject_variable", value: subject_col as f64 }.into());
    }
    let mut paired_in = resolve_mv_paired_by_subject(sheet, spec, tg, subject_col)?;
    if tg.effective_difference_direction().is_reversed() {
        std::mem::swap(&mut paired_in.group_a, &mut paired_in.group_b);
    }
    let pair = GroupPairMeta { idx_a: 0, idx_b: 1, lbl_a: &paired_in.group_a.label, lbl_b: &paired_in.group_b.label };
    let (xs, ys) = (&paired_in.group_a.values, &paired_in.group_b.values);
    let is_lognormal = matches!(tg.method, TwoGroupMethod::RatioPairedT);
    let analysis_lbl = match tg.method {
        TwoGroupMethod::PairedT => {
            let out = paired_t_test_with_alternative(xs, ys, alternative, conf)?;
            populate_paired_t_sheet(res, pair, &out, tg.compute_effect_sizes, fmt);
            if let Some(ref eq) = tg.equivalence {
                append_tost_or_warn(res, &format!("{} vs. {}", pair.lbl_a, pair.lbl_b), tost_from_paired_result(&out, eq.clone(), conf), fmt);
            }
            if let Some(r) = bf_prior_r {
                append_jzs_bayes_factor_or_warn(res, out.t_statistic, out.n_pairs as f64, out.df, r, is_two_sided);
            }
            append_paired_normality_checklist(&mut res.checklist, xs, ys, false, conf.alpha());
            "Paired t test"
        }
        TwoGroupMethod::RatioPairedT => {
            let out = ratio_paired_t_test_with_alternative(xs, ys, alternative, conf)?;
            populate_paired_t_sheet(res, pair, &out, tg.compute_effect_sizes, fmt);
            if let Some(r) = bf_prior_r {
                append_jzs_bayes_factor_or_warn(res, out.t_statistic, out.n_pairs as f64, out.df, r, is_two_sided);
            }
            append_paired_normality_checklist(&mut res.checklist, xs, ys, true, conf.alpha());
            "Ratio paired t test"
        }
        TwoGroupMethod::WilcoxonSignedRank => {
            let out = wilcoxon_matched_pairs_with_alternative(xs, ys, alternative, conf, true)?;
            populate_wilcoxon_paired_sheet(res, pair, &out, fmt);
            "Wilcoxon signed-rank test"
        }
        TwoGroupMethod::PairedSignTest => {
            let out = paired_sign_test_with_alternative(xs, ys, alternative, conf)?;
            populate_paired_sign_sheet(res, pair, &out, fmt);
            "Paired sign test"
        }
        TwoGroupMethod::PairedYuenT => {
            let out = yuen_paired_test(xs, ys, tg.trim_proportion, tg.paired_trimmed_estimand, alternative, conf)?;
            populate_paired_yuen_sheet(res, pair, &out, fmt);
            "Paired Yuen trimmed-mean t test"
        }
        _ => return Err(StatsError::InvalidParameter { name: "subject_variable", value: subject_col as f64 }.into()),
    };
    append_mv_paired_subject_report(res, analysis_lbl, &paired_in);
    let zero_var = crate::common::detect_zero_variance_slices([(pair.lbl_a, xs.as_slice()), (pair.lbl_b, ys.as_slice())]);
    crate::common::append_zero_variance_groups_warning(&mut res.checklist, &zero_var);
    if let Some(boot_spec) = tg.bootstrap_ci {
        append_selected_two_group_bootstrap_tab(res, pair, (xs, ys), true, is_lognormal, tg, BootstrapRunCtx { boot_spec, conf, cancelled })?;
    }
    Ok(())
}

pub(super) fn append_mv_paired_subject_report(res: &mut curvebook_doc::ResultSheet, analysis_lbl: &str, paired_in: &MvPairedSubjectExtraction) {
    paired_in.paired_accounting.push_scalars(res);
    res.observation_accounting =
        Some(ObservationAccounting::from_paired(paired_in.paired_accounting, paired_in.non_numeric_cells, paired_in.excluded_cells));
    let n_pairs = paired_in.group_a.values.len();
    let summary_note = format!(
        "{n_pairs} paired subjects analysed (matched by `{}`); {} incomplete subjects excluded from pairing{}.",
        paired_in.subject_title,
        paired_in.incomplete_subjects,
        if paired_in.omitted_missing_subject_id > 0 {
            format!("; {} rows omitted with blank/missing subject ID", paired_in.omitted_missing_subject_id)
        } else {
            String::new()
        }
    );
    if let Some(first_tab) = res.tabs.first_mut() {
        first_tab.footnotes.push(summary_note.clone());
    }
    res.checklist.push(curvebook_doc::ChecklistItem {
        assumption: format!("{analysis_lbl} subject pairing"),
        status: curvebook_doc::ChecklistStatus::Info,
        diagnostic_metric: Some(format!(
            "pairs = {n_pairs}, incomplete = {}, missing_id = {}",
            paired_in.incomplete_subjects, paired_in.omitted_missing_subject_id
        )),
        explanation: summary_note,
        remediation: None,
    });
    if paired_in.omitted_non_numeric_rows > 0 {
        crate::common::append_ignored_text_checklist_and_footnote(
            res,
            analysis_lbl,
            &[(paired_in.response_title.clone(), paired_in.omitted_non_numeric_rows)],
        );
    }
}

fn resolve_mv_group_and_response_cols(
    mv: &MultipleVariablesTable,
    spec: &AnalysisSpec,
    tg: &TwoGroupSpec,
    exclude_col: Option<usize>,
) -> Result<(usize, usize), StatsError> {
    let selected: Vec<usize> =
        try_resolve_selected_indices(&spec.selected_data_sets, mv.variables.len())?.into_iter().filter(|&i| Some(i) != exclude_col).collect();
    let explicit_mode = tg.mv_group_column.is_some() || tg.mv_response_column.is_some();
    if explicit_mode {
        let g = match tg.mv_group_column {
            Some(g) => g,
            None => infer_mv_group_column(mv, tg.mv_response_column, &selected)?,
        };
        let r = match tg.mv_response_column {
            Some(r) => r,
            None => infer_mv_response_column(mv, g, &selected)?,
        };
        Ok((g, r))
    } else {
        let cat_cols: Vec<usize> = selected.iter().copied().filter(|&i| mv.variables[i].role == VariableRole::Categorical).collect();
        let num_cols: Vec<usize> = selected.iter().copied().filter(|&i| mv.variables.get(i).is_some_and(is_mv_numeric_response_candidate)).collect();
        if cat_cols.len() >= 2 {
            return Err(StatsError::InvalidParameter { name: "mv_group_column", value: cat_cols.len() as f64 });
        }
        if let [only_cat] = cat_cols.as_slice() {
            let r_col = select_default_mv_response_column(mv, &num_cols)
                .ok_or(StatsError::InvalidParameter { name: "mv_response_column", value: num_cols.len() as f64 })?;
            Ok((*only_cat, r_col))
        } else {
            Err(StatsError::InvalidParameter { name: "mv_group_column", value: cat_cols.len() as f64 })
        }
    }
}

fn resolve_binary_levels(spec: &AnalysisSpec, g_col: usize, g_var: &curvebook_doc::VariableColumn) -> Result<([String; 2], bool), StatsError> {
    let active_levels: Vec<String> = g_var.ordered_levels().into_iter().filter(|l| l.included_count > 0).map(|l| l.level).collect();
    let pinned = pinned_binary_levels(&spec.level_numbering, g_col);
    let has_pinned = pinned.is_some();
    let levels = if let Some([l0, l1]) = pinned {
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
    Ok((levels, has_pinned))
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

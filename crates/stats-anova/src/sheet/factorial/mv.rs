//! Multiple-variables table extraction and N-way / three-way RM factorial ANOVA sheet builder.
//!
//! References:
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.
//! - Searle, S. R. (1987). *Linear Models for Unbalanced Data*. Wiley.

use std::collections::BTreeMap;

use curvebook_doc::{
    ChecklistStatus, FactorialAnovaSpec, ObservationAccounting, ObservationAccountingKind, PValueFormat, RepeatedMeasuresDesign, ResidualCovariance,
    ResultSheet, RmSphericityCorrection, VariableRole,
};

use crate::factorial::{FactorialObservations, fit_factorial_anova_with_model_and_subsets};
use crate::posthoc::FactorialPostHocContext;
use crate::rm_two_way::fit_rm_three_way_anova_with_posthoc;
use curvebook_stats_core::common::{checklist_item, is_ignored_non_numeric_cell, mv_cell_token, record_omitted_row_reason};
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::formula_design::resolve_factorial_formula_subsets;

use super::formula::require_full_three_way_formula;
use super::grouped::{GroupedFactorialOutcome, push_rm_three_way_sphericity_outputs};

fn is_subject_like_title(title: &str) -> bool {
    let t = title.trim().to_ascii_lowercase();
    t == "id"
        || t.ends_with("_id")
        || t.ends_with(" id")
        || t.contains("subject")
        || t.contains("subj")
        || t.contains("patient")
        || t.contains("participant")
        || t.contains("donor")
        || t.contains("animal")
        || t.contains("block")
}

type WithinCellMap = BTreeMap<Vec<usize>, f64>;
type BetweenSubjectCells = BTreeMap<Vec<usize>, BTreeMap<String, WithinCellMap>>;

fn resolve_mv_three_way_subject_column(
    mv: &curvebook_doc::MultipleVariablesTable,
    resp_idx: usize,
    seen_factor_cols: &std::collections::BTreeSet<usize>,
) -> Result<usize, StatsError> {
    let label_candidates: Vec<usize> =
        (0..mv.variables.len()).filter(|&i| i != resp_idx && !seen_factor_cols.contains(&i) && mv.variables[i].role == VariableRole::Label).collect();
    match label_candidates.as_slice() {
        [only] => Ok(*only),
        many if many.len() > 1 => {
            let subj_named: Vec<usize> = many.iter().copied().filter(|&i| is_subject_like_title(&mv.variables[i].title)).collect();
            if subj_named.len() == 1 {
                Ok(subj_named[0])
            } else {
                Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "a single explicit subject-ID column (VariableRole::Label) for three-way repeated-measures ANOVA on MultipleVariablesTable",
                })
            }
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec {
            expected: "an explicit subject-ID column (VariableRole::Label) for three-way repeated-measures ANOVA on MultipleVariablesTable",
        }),
    }
}

struct MvThreeWayRmCtx<'a> {
    data: FactorialObservations,
    obs_subjects: &'a [String],
    subj_col_title: &'a str,
    rm_flags: [bool; 3],
    fac_spec: &'a FactorialAnovaSpec,
    factor_source_indices: Vec<Option<Vec<usize>>>,
    source_factor_radices: Vec<usize>,
    accounting: ObservationAccounting,
    ignored_non_numeric: Vec<(String, usize)>,
    p_fmt: PValueFormat,
    alpha: f64,
}

fn fit_mv_three_way_rm_outcome(out: &mut ResultSheet, ctx: MvThreeWayRmCtx<'_>) -> Result<GroupedFactorialOutcome, StatsError> {
    let MvThreeWayRmCtx {
        data,
        obs_subjects,
        subj_col_title,
        rm_flags,
        fac_spec,
        factor_source_indices,
        source_factor_radices,
        accounting,
        ignored_non_numeric,
        p_fmt,
        alpha,
    } = ctx;
    if data.factor_levels.len() != 3 {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "exactly 3 categorical factors for three-way repeated-measures ANOVA on MultipleVariablesTable",
        });
    }
    let (la, lb, lc) = (data.factor_levels[0].len(), data.factor_levels[1].len(), data.factor_levels[2].len());
    let between_axes: Vec<usize> = (0..3).filter(|&f| !rm_flags[f]).collect();
    let within_axes: Vec<usize> = (0..3).filter(|&f| rm_flags[f]).collect();
    let expected_between_cells: usize = between_axes.iter().map(|&f| data.factor_levels[f].len()).product();
    let expected_within_cells: usize = within_axes.iter().map(|&f| data.factor_levels[f].len()).product();

    let mut groups_by_between: BetweenSubjectCells = BTreeMap::new();
    for ((lvls, y), sid) in data.rows.iter().zip(obs_subjects.iter()) {
        let b_key: Vec<usize> = between_axes.iter().map(|&f| lvls[f]).collect();
        let w_key: Vec<usize> = within_axes.iter().map(|&f| lvls[f]).collect();
        let subj_cells = groups_by_between.entry(b_key).or_default().entry(sid.clone()).or_default();
        if subj_cells.insert(w_key, *y).is_some() {
            return Err(StatsError::IncompatibleAnalysisSpec {
                expected: "at most one observation per (subject, within-subject condition) cell for classical three-way RM ANOVA on MultipleVariablesTable",
            });
        }
    }
    if groups_by_between.len() != expected_between_cells {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "complete balanced between-subject cells for classical three-way RM ANOVA on MultipleVariablesTable",
        });
    }
    let s_count = groups_by_between.values().next().map_or(0, BTreeMap::len);
    if s_count < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "three-way RM ANOVA replicates per cell", required: 2, actual: s_count });
    }
    for subj_map in groups_by_between.values() {
        if subj_map.len() != s_count {
            return Err(StatsError::IncompatibleAnalysisSpec {
                expected: "balanced subject counts across between-subject groups for classical three-way RM ANOVA on MultipleVariablesTable",
            });
        }
        for within_map in subj_map.values() {
            if within_map.len() != expected_within_cells {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "complete within-subject observations for every subject in classical three-way RM ANOVA on MultipleVariablesTable",
                });
            }
        }
    }
    let mut subject_data = vec![vec![vec![vec![0.0_f64; lc]; lb]; la]; s_count];
    for (b_key, subj_map) in &groups_by_between {
        for (s_pos, within_map) in subj_map.values().enumerate() {
            for (w_key, &y) in within_map {
                let mut cell = [0_usize; 3];
                for (&ax, &v) in between_axes.iter().zip(b_key.iter()) {
                    cell[ax] = v;
                }
                for (&ax, &v) in within_axes.iter().zip(w_key.iter()) {
                    cell[ax] = v;
                }
                subject_data[s_pos][cell[0]][cell[1]][cell[2]] = y;
            }
        }
    }
    require_full_three_way_formula(fac_spec, &fac_spec.multifactor_columns)?;
    let (rm3, rm3_post_hoc) = fit_rm_three_way_anova_with_posthoc(
        &subject_data,
        [data.factor_names[0].as_str(), data.factor_names[1].as_str(), data.factor_names[2].as_str()],
        rm_flags,
        fac_spec.sphericity_correction,
    )?;
    let sph_tab = push_rm_three_way_sphericity_outputs(out, &rm3, p_fmt, alpha)?;
    let corr_lbl = match fac_spec.sphericity_correction {
        RmSphericityCorrection::None => "uncorrected",
        RmSphericityCorrection::GreenhouseGeisser => "Greenhouse-Geisser corrected",
        RmSphericityCorrection::HuynhFeldt => "Huynh-Feldt corrected",
    };
    let estimator_desc = format!("Classical balanced three-way RM ANOVA ({corr_lbl}; subject ID: {subj_col_title})");
    let mut est_note = format!("Estimator: {estimator_desc}.");
    if fac_spec.formula.is_none() && fac_spec.max_interaction_order < 3 {
        let order_msg = format!(
            "Classical balanced three-way RM ANOVA fits the full three-way factorial model including the three-way interaction (requested max_interaction_order = {} was overridden).",
            fac_spec.max_interaction_order
        );
        est_note.push(' ');
        est_note.push_str(&order_msg);
        out.checklist.push(checklist_item(
            "Three-way RM interaction order",
            ChecklistStatus::Warn,
            Some(format!("requested order = {}, fitted = 3 (full model)", fac_spec.max_interaction_order)),
            order_msg,
        ));
    }
    out.checklist.push(checklist_item(
        "Repeated-measures estimator",
        ChecklistStatus::Info,
        Some(estimator_desc.clone()),
        format!(
            "Fitted classical balanced three-way RM ANOVA with within-subject flags {:?}, explicit subject ID column `{subj_col_title}`, and {corr_lbl} sphericity.",
            rm_flags
        ),
    ));
    let sphericity_term_adjustments = super::grouped::term_sphericity_adjustments_three_way(&rm3, fac_spec.sphericity_correction);
    Ok(GroupedFactorialOutcome {
        result: rm3.anova,
        observations: data,
        post_hoc: FactorialPostHocContext::RmThreeWay(rm3_post_hoc),
        aux_tabs: sph_tab.into_iter().collect(),
        estimator_note: Some(est_note),
        factor_source_indices,
        source_factor_radices,
        accounting,
        ignored_non_numeric,
        sphericity_term_adjustments,
    })
}

pub(crate) fn run_multifactor_mv(
    mv: &curvebook_doc::MultipleVariablesTable,
    out: &mut ResultSheet,
    fac_spec: &FactorialAnovaSpec,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<GroupedFactorialOutcome, StatsError> {
    if fac_spec.repeated_measures != RepeatedMeasuresDesign::None
        || fac_spec.mixed_effects_reml
        || fac_spec.residual_covariance != ResidualCovariance::CompoundSymmetry
    {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "independent-observations OLS multifactor ANOVA on MultipleVariablesTable (repeated_measures = None, mixed_effects_reml = false, residual_covariance = CompoundSymmetry)",
        });
    }
    let resp_idx = fac_spec.response_column.ok_or(StatsError::MissingColumn { index: 0 })?;
    let resp_var = mv.variables.get(resp_idx).ok_or(StatsError::MissingColumn { index: resp_idx })?;
    if fac_spec.multifactor_columns.is_empty() {
        return Err(StatsError::InsufficientSampleSize { context: "multifactor columns", required: 1, actual: 0 });
    }
    if fac_spec.three_way && fac_spec.multifactor_columns.len() != 3 {
        return Err(StatsError::InvalidParameter { name: "three_way_factor_count", value: fac_spec.multifactor_columns.len() as f64 });
    }
    let mut seen_factor_cols = std::collections::BTreeSet::new();
    let mut factor_names = Vec::with_capacity(fac_spec.multifactor_columns.len());
    let mut factor_levels = Vec::with_capacity(fac_spec.multifactor_columns.len());
    for &c_idx in &fac_spec.multifactor_columns {
        if c_idx == resp_idx || !seen_factor_cols.insert(c_idx) {
            return Err(StatsError::InvalidParameter { name: "multifactor_columns", value: c_idx as f64 });
        }
        let var = mv.variables.get(c_idx).ok_or(StatsError::MissingColumn { index: c_idx })?;
        factor_names.push(var.title.clone());
        let levels: Vec<String> = var.ordered_levels_with(&var.level_order).into_iter().map(|s| s.level).collect();
        factor_levels.push(levels);
    }

    // Three-way RM on MultipleVariablesTable requires an explicit subject-ID column (`VariableRole::Label`)
    // rather than pairing observations by raw input row order (N2-1).
    let three_way_rm_flags = if fac_spec.three_way { fac_spec.three_way_rm_factors.filter(|f| f.iter().any(|&v| v)) } else { None };
    let subject_col_idx: Option<usize> =
        if three_way_rm_flags.is_some() { Some(resolve_mv_three_way_subject_column(mv, resp_idx, &seen_factor_cols)?) } else { None };

    let source_factor_radices: Vec<usize> = factor_levels.iter().map(Vec::len).collect();

    let n_rows = mv.row_count();
    let cell_has_entry = |c: Option<&curvebook_doc::Cell>| c.is_some_and(|cell| cell.excluded || !cell.is_empty());
    let active_end = (0..n_rows).rfind(|&r| {
        cell_has_entry(resp_var.cells.get(r))
            || subject_col_idx.is_some_and(|s_idx| mv.variables.get(s_idx).is_some_and(|v| cell_has_entry(v.cells.get(r))))
            || fac_spec.multifactor_columns.iter().any(|&c_idx| mv.variables.get(c_idx).is_some_and(|v| cell_has_entry(v.cells.get(r))))
    });
    let mut obs = Vec::new();
    let mut obs_subjects: Vec<String> = Vec::new();
    let mut accounting = ObservationAccounting::new(ObservationAccountingKind::ListwiseAnova, 0);
    let mut resp_non_num = 0_usize;
    if let Some(end_row) = active_end {
        for r in 0..=end_row {
            let rc = resp_var.cells.get(r);
            let sc = subject_col_idx.and_then(|s_idx| mv.variables.get(s_idx).and_then(|v| v.cells.get(r)));
            let any_factor_entry =
                fac_spec.multifactor_columns.iter().any(|&c_idx| mv.variables.get(c_idx).is_some_and(|v| cell_has_entry(v.cells.get(r))));
            if !cell_has_entry(rc) && !cell_has_entry(sc) && !any_factor_entry {
                continue;
            }
            let mut row_has_excluded = false;
            if rc.is_some_and(|c| c.excluded) {
                row_has_excluded = true;
                accounting.excluded_cells = accounting.excluded_cells.saturating_add(1);
            }
            let row_resp_non_num = rc.is_some_and(is_ignored_non_numeric_cell);
            if row_resp_non_num {
                resp_non_num += 1;
            }
            let mut valid = true;
            let subj_tok = if subject_col_idx.is_some() {
                if sc.is_some_and(|c| c.excluded) {
                    row_has_excluded = true;
                    accounting.excluded_cells = accounting.excluded_cells.saturating_add(1);
                    valid = false;
                    None
                } else {
                    let tok = sc.and_then(mv_cell_token);
                    if tok.is_none() {
                        valid = false;
                    }
                    tok
                }
            } else {
                None
            };
            let mut lvls = Vec::with_capacity(fac_spec.multifactor_columns.len());
            for (f_pos, &c_idx) in fac_spec.multifactor_columns.iter().enumerate() {
                let factor_var = mv.variables.get(c_idx).ok_or(StatsError::MissingColumn { index: c_idx })?;
                let cell = factor_var.cells.get(r).ok_or(StatsError::DimensionMismatch { expected: n_rows, actual: factor_var.cells.len() })?;
                if cell.excluded {
                    row_has_excluded = true;
                    accounting.excluded_cells = accounting.excluded_cells.saturating_add(1);
                    valid = false;
                    continue;
                }
                if !valid {
                    continue;
                }
                let tok = match &cell.value {
                    curvebook_doc::CellValue::Text(s) => s.trim().to_owned(),
                    curvebook_doc::CellValue::Number(v) if v.is_finite() => {
                        let vn = if *v == 0.0 { 0.0 } else { *v };
                        format!("{vn}")
                    }
                    _ => {
                        valid = false;
                        continue;
                    }
                };
                let Some(pos) = factor_levels[f_pos].iter().position(|l| l == &tok) else {
                    valid = false;
                    continue;
                };
                lvls.push(pos);
            }
            if let Some(y) = rc.and_then(|c| c.active_number())
                && valid
            {
                if let Some(sid) = subj_tok {
                    obs_subjects.push(sid);
                }
                obs.push((lvls, y));
            } else {
                record_omitted_row_reason(&mut accounting, row_has_excluded, row_resp_non_num, false);
            }
        }
    }
    if obs.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    accounting.analyzed = obs.len();
    accounting.ignored_non_numeric_cells = resp_non_num;
    let ignored_non_numeric = if resp_non_num > 0 { vec![(resp_var.title.clone(), resp_non_num)] } else { Vec::new() };
    // Drop unobserved/excluded factor levels after complete-case row filtering before effect coding (#30).
    let n_factors = factor_levels.len();
    let mut remaps = Vec::with_capacity(n_factors);
    let mut factor_source_indices: Vec<Option<Vec<usize>>> = Vec::with_capacity(n_factors);
    for (f_pos, levels) in factor_levels.iter_mut().enumerate() {
        let mut seen = vec![false; levels.len()];
        for (row_lvls, _) in &obs {
            seen[row_lvls[f_pos]] = true;
        }
        let mut remap = vec![0_usize; levels.len()];
        let mut compacted = Vec::with_capacity(levels.len());
        let mut orig_active = Vec::with_capacity(levels.len());
        for (orig_idx, lvl) in levels.drain(..).enumerate() {
            if seen[orig_idx] {
                remap[orig_idx] = compacted.len();
                compacted.push(lvl);
                orig_active.push(orig_idx);
            }
        }
        if compacted.is_empty() {
            return Err(StatsError::EmptyInput);
        }
        *levels = compacted;
        remaps.push(remap);
        factor_source_indices.push(Some(orig_active));
    }
    for (row_lvls, _) in &mut obs {
        for (f_pos, lvl) in row_lvls.iter_mut().enumerate() {
            *lvl = remaps[f_pos][*lvl];
        }
    }
    let data = FactorialObservations { factor_names, factor_levels, rows: obs };
    if let Some(rm_flags) = three_way_rm_flags {
        let subj_col_title = subject_col_idx.and_then(|i| mv.variables.get(i)).map_or("Subject", |v| v.title.as_str());
        return fit_mv_three_way_rm_outcome(
            out,
            MvThreeWayRmCtx {
                data,
                obs_subjects: &obs_subjects,
                subj_col_title,
                rm_flags,
                fac_spec,
                factor_source_indices,
                source_factor_radices,
                accounting,
                ignored_non_numeric,
                p_fmt,
                alpha,
            },
        );
    }
    let explicit_subsets = fac_spec
        .formula
        .as_ref()
        .map(|f| resolve_factorial_formula_subsets(f, data.factor_names.len(), &fac_spec.multifactor_columns))
        .transpose()?;
    let (res, model) = fit_factorial_anova_with_model_and_subsets(&data, fac_spec.max_interaction_order, explicit_subsets, fac_spec.ss_type)?;
    Ok(GroupedFactorialOutcome {
        result: res,
        observations: data,
        post_hoc: FactorialPostHocContext::Ols(model),
        aux_tabs: Vec::new(),
        estimator_note: None,
        factor_source_indices,
        source_factor_radices,
        accounting,
        ignored_non_numeric,
        sphericity_term_adjustments: None,
    })
}

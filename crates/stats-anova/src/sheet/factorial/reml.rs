//! Mixed-model REML sheet builder for incomplete repeated-measures factorial designs.
//!
//! References:
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.
//! - Searle, S. R. (1987). *Linear Models for Unbalanced Data*. Wiley.

use curvebook_doc::{
    ChecklistStatus, FactorialAnovaSpec, MixedModelDfMethod, ObservationAccountingKind, PValueFormat, RepeatedMeasuresDesign, ResidualCovariance,
    ResultSheet, SumOfSquaresType,
};
use curvebook_math::SafeClamp;
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::sum::SummaryMoments;

use crate::effect_sizes::constant_response;
use crate::factorial::{FactorialObservations, build_xtx_pinv_and_proj};
use crate::posthoc::{FactorialPostHocContext, RemlContrastModel};
use crate::reml::{RemlContrastCore, reml_response};
use crate::results::{FactorialAnovaResult, FactorialAnovaTerm};
use crate::sheet::one_way::{
    RemlEffectDesign, RemlFitDesignRef, build_reml_effect_design, emit_ar1_rm_reml, emit_multi_vc_rm_reml_with_policy,
    emit_random_intercept_reml_with_policy, emit_unstructured_rm_reml,
};
use curvebook_stats_core::common::{checklist_item, push_scalar};
use curvebook_stats_core::error::StatsError;

use super::formula::rm_formula_terms;
use super::grouped::{GroupedFactorialOutcome, grouped_row_levels_for, scan_grouped_rm_cell_accounting};

pub(super) fn compact_binary_levels(levels: &[String], observed: &[bool; 2]) -> (Vec<String>, [usize; 2]) {
    let mut out = Vec::new();
    let mut remap = [0_usize; 2];
    for i in 0..2 {
        if observed[i] {
            remap[i] = out.len();
            if let Some(lbl) = levels.get(i) {
                out.push(lbl.clone());
            }
        }
    }
    (out, remap)
}

pub(crate) fn push_reml_df_scalars(out: &mut ResultSheet, terms: &[FactorialAnovaTerm], satt: &[f64], kr: &[f64]) {
    for (idx, term) in terms.iter().enumerate() {
        if term.df <= 0.0 {
            continue;
        }
        if let Some(&df_s) = satt.get(idx)
            && df_s.is_finite()
        {
            push_scalar(out, format!("{}: Satterthwaite df", term.name), None, df_s);
        }
        if let Some(&df_k) = kr.get(idx)
            && df_k.is_finite()
        {
            push_scalar(out, format!("{}: Kenward-Roger df", term.name), None, df_k);
        }
    }
}

struct ThreeWayCsRemlCtx<'a> {
    x_mat: &'a DenseMatrix,
    y_vec: &'a [f64],
    obs_cells: &'a [Vec<usize>],
    subj_ids: &'a [usize],
    factor_names: &'a [String],
    factor_levels: &'a [Vec<String>],
    term_slices: &'a [(&'a str, usize, usize)],
    fac_spec: &'a FactorialAnovaSpec,
    p_fmt: PValueFormat,
    alpha: f64,
}

fn fit_three_way_cs_reml(
    out: &mut ResultSheet,
    ctx: &ThreeWayCsRemlCtx<'_>,
) -> Result<(Vec<FactorialAnovaTerm>, f64, f64, f64, RemlContrastCore), StatsError> {
    let ThreeWayCsRemlCtx { x_mat, y_vec, obs_cells, subj_ids, factor_names, factor_levels, term_slices, fac_spec, p_fmt, alpha } = *ctx;
    let vc_policy = fac_spec.reml_zero_variance_policy;
    let rm_flags = fac_spec.effective_three_way_rm_factors();
    let dims3 = [factor_levels[0].len().max(1), factor_levels[1].len().max(1), factor_levels[2].len().max(1)];
    let bet_axes: Vec<usize> = (0..3).filter(|&f| !rm_flags[f]).collect();
    let wth_axes: Vec<usize> = (0..3).filter(|&f| rm_flags[f]).collect();
    if wth_axes.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let make_ids = |axes: &[usize]| -> Vec<usize> {
        obs_cells
            .iter()
            .zip(subj_ids.iter())
            .map(|(cell, &s)| {
                let mut id = s;
                for &ax in axes {
                    id = id * dims3[ax] + cell[ax];
                }
                id
            })
            .collect()
    };
    if wth_axes.len() == 1 {
        let subj_bet = make_ids(&bet_axes);
        return emit_random_intercept_reml_with_policy(
            out,
            &RemlFitDesignRef { x_mat, y_vec, cluster_ids: &subj_bet, term_slices, df_method: fac_spec.df_method },
            vc_policy,
            p_fmt,
            alpha,
        );
    }
    // Build Subject(Bet) + every proper non-empty subset W of Wth crossed with Subject(Bet).
    let mut owned_strata: Vec<(String, String, Vec<usize>)> = Vec::new();
    owned_strata.push((String::from("subject"), String::from("Subject (random)"), make_ids(&bet_axes)));
    let full_mask = (1_usize << wth_axes.len()) - 1;
    for sub_mask in 1..full_mask {
        let mut axes = bet_axes.clone();
        let mut s_parts = vec![String::from("subject")];
        let mut t_parts = vec![String::from("Subject")];
        for (bit, &ax) in wth_axes.iter().enumerate() {
            if (sub_mask & (1 << bit)) != 0 {
                axes.push(ax);
                s_parts.push(factor_names[ax].clone());
                t_parts.push(factor_names[ax].clone());
            }
        }
        owned_strata.push((s_parts.join(" × "), t_parts.join(" × "), make_ids(&axes)));
    }
    let strata_refs: Vec<(&str, &str, &[usize])> = owned_strata.iter().map(|(s, t, v)| (s.as_str(), t.as_str(), v.as_slice())).collect();
    emit_multi_vc_rm_reml_with_policy(out, x_mat, y_vec, &strata_refs, term_slices, fac_spec.df_method, vc_policy)
}

struct UnstructuredClusterSpec {
    cluster_ids: Vec<usize>,
    tp_ids: Vec<usize>,
    tp_labels: Vec<String>,
}

struct UnstructuredClusterCtx<'a> {
    is_three_way: bool,
    fac_spec: &'a FactorialAnovaSpec,
    n_rows: usize,
    n_cols: usize,
    obs_cells: &'a [Vec<usize>],
    subj_ids: &'a [usize],
    subj_row_ids: &'a [usize],
    subj_col_ids: &'a [usize],
    row_ids: &'a [usize],
    col_ids: &'a [usize],
    factor_levels: &'a [Vec<String>],
}

fn resolve_unstructured_rm_clusters(ctx: &UnstructuredClusterCtx<'_>) -> Result<UnstructuredClusterSpec, StatsError> {
    let UnstructuredClusterCtx {
        is_three_way,
        fac_spec,
        n_rows,
        n_cols,
        obs_cells,
        subj_ids,
        subj_row_ids,
        subj_col_ids,
        row_ids,
        col_ids,
        factor_levels,
    } = *ctx;
    if is_three_way {
        let rm_flags = fac_spec.effective_three_way_rm_factors();
        let bet_axes: Vec<usize> = (0..3).filter(|&f| !rm_flags[f]).collect();
        let wth_axes: Vec<usize> = (0..3).filter(|&f| rm_flags[f]).collect();
        if wth_axes.is_empty() {
            return Err(StatsError::IncompatibleAnalysisSpec {
                expected: "at least one within-subject repeated-measures factor for Unstructured covariance REML",
            });
        }
        let dims3 = [factor_levels[0].len().max(1), factor_levels[1].len().max(1), factor_levels[2].len().max(1)];
        let cluster_ids: Vec<usize> = obs_cells
            .iter()
            .zip(subj_ids.iter())
            .map(|(cell, &s)| {
                let mut id = s;
                for &ax in &bet_axes {
                    id = id * dims3[ax] + cell[ax];
                }
                id
            })
            .collect();
        let tp_ids: Vec<usize> = obs_cells
            .iter()
            .map(|cell| {
                let mut tp = 0_usize;
                for &ax in &wth_axes {
                    tp = tp * dims3[ax] + cell[ax];
                }
                tp
            })
            .collect();
        let mut labels: Vec<String> = vec![String::new()];
        for &ax in &wth_axes {
            let mut next = Vec::with_capacity(labels.len() * factor_levels[ax].len());
            for prefix in &labels {
                for lvl in &factor_levels[ax] {
                    if prefix.is_empty() {
                        next.push(lvl.clone());
                    } else {
                        next.push(format!("{prefix} × {lvl}"));
                    }
                }
            }
            labels = next;
        }
        return Ok(UnstructuredClusterSpec { cluster_ids, tp_ids, tp_labels: labels });
    }
    let (cluster_ids, tp_ids, tp_labels) = match fac_spec.repeated_measures {
        RepeatedMeasuresDesign::ColumnFactorMatched => (subj_row_ids.to_vec(), col_ids.to_vec(), factor_levels[1].clone()),
        RepeatedMeasuresDesign::RowFactorMatched => (subj_col_ids.to_vec(), row_ids.to_vec(), factor_levels[0].clone()),
        _ => {
            let tps: Vec<usize> = row_ids.iter().zip(col_ids.iter()).map(|(&r, &c)| r * n_cols + c).collect();
            let mut labels = Vec::with_capacity(n_rows * n_cols);
            for r_lbl in &factor_levels[0] {
                for c_lbl in &factor_levels[1] {
                    labels.push(format!("{r_lbl} × {c_lbl}"));
                }
            }
            (subj_ids.to_vec(), tps, labels)
        }
    };
    Ok(UnstructuredClusterSpec { cluster_ids, tp_ids, tp_labels })
}

pub(super) fn declared_grouped_rows(grouped: &curvebook_doc::GroupedTable, selected_cols: &[usize], active_rows: &[usize]) -> Vec<usize> {
    let first_active = active_rows.first().copied().unwrap_or(0);
    let last_active = active_rows.last().copied().unwrap_or(0);
    let row_count = grouped.row_count();
    let mut is_active = vec![false; row_count];
    for &r in active_rows {
        if let Some(slot) = is_active.get_mut(r) {
            *slot = true;
        }
    }
    (0..row_count)
        .filter(|&r| {
            if is_active[r] {
                return true;
            }
            let has_title = grouped.row_titles.get(r).is_some_and(|s| !s.trim().is_empty());
            let has_entry = selected_cols.iter().any(|&c| {
                grouped
                    .data_sets
                    .get(c)
                    .and_then(|ds| ds.cells.get(r))
                    .is_some_and(|subs| subs.iter().any(|cell| cell.excluded || !cell.value.is_empty()))
            });
            let is_interior = r > first_active && r < last_active;
            has_title || has_entry || is_interior
        })
        .collect()
}

pub(crate) struct RmGroupedRemlCtx<'a> {
    pub(crate) selected_cols: &'a [usize],
    pub(crate) active_cols: &'a [usize],
    pub(crate) active_rows: &'a [usize],
    pub(crate) active_subs: &'a [usize],
    pub(crate) fac_spec: &'a FactorialAnovaSpec,
    pub(crate) has_missing: bool,
    pub(crate) dropped_tp_labels: &'a [String],
    pub(crate) p_fmt: PValueFormat,
    pub(crate) alpha: f64,
}

pub(crate) fn run_rm_grouped_reml(
    grouped: &curvebook_doc::GroupedTable,
    out: &mut ResultSheet,
    ctx: &RmGroupedRemlCtx<'_>,
) -> Result<GroupedFactorialOutcome, StatsError> {
    let RmGroupedRemlCtx { selected_cols, active_cols, active_rows, active_subs, fac_spec, has_missing, dropped_tp_labels, p_fmt, alpha } = *ctx;
    let n_rows = active_rows.len();
    let n_cols = active_cols.len();
    if fac_spec.three_way && n_cols != 4 {
        return Err(StatsError::InvalidParameter { name: "three_way_column_count", value: n_cols as f64 });
    }
    let is_three_way = fac_spec.three_way && n_cols == 4;

    // Declared timepoint grid carries original positions (including all-missing interior/titled levels)
    // separately from the compact fixed-effect design so AR(1) lags stay faithful to the grid.
    let declared_rows = declared_grouped_rows(grouped, selected_cols, active_rows);
    let declared_row_labels = grouped_row_levels_for(grouped, &declared_rows);
    let declared_cols = selected_cols.to_vec();
    let declared_col_labels: Vec<String> = declared_cols.iter().map(|&c| grouped.data_sets[c].title.clone()).collect();

    let mut obs_a = [false; 2];
    let mut obs_b = [false; 2];
    if is_three_way {
        for &orig_r in active_rows {
            for (c_pos, &orig_c) in active_cols.iter().enumerate() {
                if active_subs.iter().any(|&s| grouped.observation(orig_r, orig_c, s).and_then(|cell| cell.active_number()).is_some()) {
                    obs_a[c_pos / 2] = true;
                    obs_b[c_pos % 2] = true;
                }
            }
        }
    }
    let l1_remap: [usize; 2];
    let l2_remap: [usize; 2];
    let (factor_names, factor_levels, max_order) = if is_three_way {
        let grouping = grouped.three_way_grouping.as_ref();
        let f1_name = grouping.map_or_else(|| String::from("Factor A"), |g| g.factor_1_name.clone());
        let f2_name = grouping.map_or_else(|| String::from("Factor B"), |g| g.factor_2_name.clone());
        let f3_name = grouped.row_factor_title.clone();
        let raw_f1 = grouping.map_or_else(|| [String::from("A1"), String::from("A2")], |g| g.factor_1_levels.clone()).to_vec();
        let raw_f2 = grouping.map_or_else(|| [String::from("B1"), String::from("B2")], |g| g.factor_2_levels.clone()).to_vec();
        let (f1_levels, r1) = compact_binary_levels(&raw_f1, &obs_a);
        let (f2_levels, r2) = compact_binary_levels(&raw_f2, &obs_b);
        l1_remap = r1;
        l2_remap = r2;
        let f3_levels = grouped_row_levels_for(grouped, active_rows);
        (vec![f1_name, f2_name, f3_name], vec![f1_levels, f2_levels, f3_levels], fac_spec.max_interaction_order.clamp_or_lo(1, 3))
    } else {
        l1_remap = [0, 1];
        l2_remap = [0, 1];
        let row_levels = grouped_row_levels_for(grouped, active_rows);
        let col_levels: Vec<String> = active_cols.iter().map(|&c| grouped.data_sets[c].title.clone()).collect();
        (
            vec![grouped.row_factor_title.clone(), grouped.column_factor_title.clone()],
            vec![row_levels, col_levels],
            fac_spec.max_interaction_order.clamp_or_lo(1, 2),
        )
    };

    let mut obs_cells = Vec::new();
    let mut obs = Vec::new();
    let mut y_vec = Vec::new();
    let mut subj_ids = Vec::new();
    let mut subj_row_ids = Vec::new();
    let mut subj_col_ids = Vec::new();
    let mut row_ids = Vec::new();
    let mut col_ids = Vec::new();
    let mut decl_obs_cells = Vec::new();
    let mut decl_row_ids = Vec::new();
    let mut decl_col_ids = Vec::new();

    for (s_pos, &orig_s) in active_subs.iter().enumerate() {
        for (r_pos, &orig_r) in active_rows.iter().enumerate() {
            let decl_r = declared_rows.iter().position(|&r| r == orig_r).unwrap_or(r_pos);
            for (c_pos, &orig_c) in active_cols.iter().enumerate() {
                let Some(v) = grouped.observation(orig_r, orig_c, orig_s).and_then(|cell| cell.active_number()) else {
                    continue;
                };
                let decl_c = declared_cols.iter().position(|&c| c == orig_c).unwrap_or(c_pos);
                let cell = if is_three_way { vec![l1_remap[c_pos / 2], l2_remap[c_pos % 2], r_pos] } else { vec![r_pos, c_pos] };
                let decl_cell = if is_three_way { vec![c_pos / 2, c_pos % 2, decl_r] } else { vec![decl_r, decl_c] };
                obs_cells.push(cell.clone());
                obs.push((cell, v));
                y_vec.push(v);
                subj_ids.push(s_pos);
                subj_row_ids.push(s_pos * n_rows + r_pos);
                subj_col_ids.push(s_pos * n_cols + c_pos);
                row_ids.push(r_pos);
                col_ids.push(c_pos);
                decl_obs_cells.push(decl_cell);
                decl_row_ids.push(decl_r);
                decl_col_ids.push(decl_c);
            }
        }
    }

    let n_obs = y_vec.len();
    if n_obs == 0 {
        return Err(StatsError::EmptyInput);
    }
    let RemlEffectDesign { x_mat, subsets, factor_basis, terms: term_ranges, observed_cells } =
        build_reml_effect_design(&obs_cells, &factor_names, &factor_levels, max_order, rm_formula_terms(fac_spec, factor_names.len(), &[])?)?;
    let p_total = x_mat.ncols();
    let term_slices: Vec<(&str, usize, usize)> = term_ranges.iter().map(|(n, s, l)| (n.as_str(), *s, *l)).collect();

    let constant = constant_response(&y_vec);
    let y_fit = reml_response(&y_vec, constant);
    let (fixed_terms, sigma2_e, df_residual, mut reml_core, estimator_desc) = match fac_spec.residual_covariance {
        ResidualCovariance::Unstructured => {
            let UnstructuredClusterSpec { cluster_ids, tp_ids, tp_labels } = resolve_unstructured_rm_clusters(&UnstructuredClusterCtx {
                is_three_way,
                fac_spec,
                n_rows,
                n_cols,
                obs_cells: &obs_cells,
                subj_ids: &subj_ids,
                subj_row_ids: &subj_row_ids,
                subj_col_ids: &subj_col_ids,
                row_ids: &row_ids,
                col_ids: &col_ids,
                factor_levels: &factor_levels,
            })?;
            let (terms, ms_e, df_r, core, is_non_reml_fallback) = emit_unstructured_rm_reml(
                out,
                &RemlFitDesignRef {
                    x_mat: &x_mat,
                    y_vec: &y_fit,
                    cluster_ids: &cluster_ids,
                    term_slices: &term_slices,
                    df_method: fac_spec.df_method,
                },
                &tp_ids,
                &tp_labels,
            )?;
            if !dropped_tp_labels.is_empty() {
                let note = format!("Excluded all-missing timepoint(s): {}.", dropped_tp_labels.join(", "));
                for tab in out.tabs.iter_mut().filter(|t| t.id == "unstructured-reml-covariance" || t.id == "unstructured-reml-correlation") {
                    tab.footnotes.push(note.clone());
                }
                if let Some(item) = out.checklist.iter_mut().find(|c| c.assumption == "Unstructured covariance REML") {
                    item.status = ChecklistStatus::Warn;
                    item.explanation.push(' ');
                    item.explanation.push_str(&note);
                }
            }
            let (desc, est_expl) = if is_non_reml_fallback {
                (
                    String::from("Regularized SPD shrinkage fallback (unstructured REML skipped; conservative between-subject df)"),
                    String::from(
                        "Unstructured REML was skipped due to insufficient subjects or residual df; fitted regularized SPD moment fallback with conservative between-subject denominator df.",
                    ),
                )
            } else {
                let df_lbl = match fac_spec.df_method {
                    MixedModelDfMethod::KenwardRoger => "Kenward-Roger",
                    MixedModelDfMethod::Satterthwaite => "Satterthwaite",
                };
                (
                    format!("Linear mixed-effects REML (Unstructured, {df_lbl} df)"),
                    format!("Fitted unstructured covariance REML with {df_lbl} degrees of freedom."),
                )
            };
            out.checklist.push(checklist_item(
                "Repeated-measures estimator",
                if is_non_reml_fallback { ChecklistStatus::Warn } else { ChecklistStatus::Info },
                Some(desc.clone()),
                est_expl,
            ));
            (terms, ms_e, df_r, core, desc)
        }
        ResidualCovariance::Ar1 => {
            // CB-1611: AR(1) autocorrelation requires a single ordered within-subject axis.
            // Flattening two or more within-subject factors into a 1D index makes lag-1 pairs
            // depend on arbitrary column order.
            let multi_within = if is_three_way {
                fac_spec.effective_three_way_rm_factors().iter().filter(|&&f| f).count() > 1
            } else {
                fac_spec.repeated_measures == RepeatedMeasuresDesign::BothFactorsMatched
            };
            if multi_within {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "a single within-subject (ordered time) factor for AR(1) residual covariance; use CompoundSymmetry or Unstructured when multiple factors are repeated within subjects",
                });
            }
            let declared_factor_levels = if is_three_way {
                let grouping = grouped.three_way_grouping.as_ref();
                let raw_f1 = grouping.map_or_else(|| [String::from("A1"), String::from("A2")], |g| g.factor_1_levels.clone()).to_vec();
                let raw_f2 = grouping.map_or_else(|| [String::from("B1"), String::from("B2")], |g| g.factor_2_levels.clone()).to_vec();
                vec![raw_f1, raw_f2, declared_row_labels]
            } else {
                vec![declared_row_labels, declared_col_labels]
            };
            let UnstructuredClusterSpec { cluster_ids, tp_ids, tp_labels } = resolve_unstructured_rm_clusters(&UnstructuredClusterCtx {
                is_three_way,
                fac_spec,
                n_rows: declared_rows.len(),
                n_cols: declared_cols.len(),
                obs_cells: &decl_obs_cells,
                subj_ids: &subj_ids,
                subj_row_ids: &subj_row_ids,
                subj_col_ids: &subj_col_ids,
                row_ids: &decl_row_ids,
                col_ids: &decl_col_ids,
                factor_levels: &declared_factor_levels,
            })?;
            let (terms, ms_e, df_r, core) = emit_ar1_rm_reml(
                out,
                &RemlFitDesignRef {
                    x_mat: &x_mat,
                    y_vec: &y_fit,
                    cluster_ids: &cluster_ids,
                    term_slices: &term_slices,
                    df_method: fac_spec.df_method,
                },
                &tp_ids,
                &tp_labels,
            )?;
            let df_lbl = match fac_spec.df_method {
                MixedModelDfMethod::KenwardRoger => "Kenward-Roger",
                MixedModelDfMethod::Satterthwaite => "Satterthwaite",
            };
            let desc = format!("Linear mixed-effects REML (AR(1), {df_lbl} df)");
            out.checklist.push(checklist_item(
                "Repeated-measures estimator",
                ChecklistStatus::Info,
                Some(desc.clone()),
                format!("Fitted AR(1) covariance REML with {df_lbl} degrees of freedom."),
            ));
            (terms, ms_e, df_r, core, desc)
        }
        ResidualCovariance::CompoundSymmetry => {
            let vc_policy = fac_spec.reml_zero_variance_policy;
            let (fixed_terms, sigma2_e, reml_ll, icc_subj, core) = if is_three_way {
                fit_three_way_cs_reml(
                    out,
                    &ThreeWayCsRemlCtx {
                        x_mat: &x_mat,
                        y_vec: &y_fit,
                        obs_cells: &obs_cells,
                        subj_ids: &subj_ids,
                        factor_names: &factor_names,
                        factor_levels: &factor_levels,
                        term_slices: &term_slices,
                        fac_spec,
                        p_fmt,
                        alpha,
                    },
                )?
            } else {
                match fac_spec.repeated_measures {
                    RepeatedMeasuresDesign::BothFactorsMatched => {
                        let sr_name = format!("subject × {}", factor_names[0]);
                        let sc_name = format!("subject × {}", factor_names[1]);
                        let sr_title = format!("Subject × {}", factor_names[0]);
                        let sc_title = format!("Subject × {}", factor_names[1]);
                        let strata = [
                            ("subject", "Subject (random)", subj_ids.as_slice()),
                            (sr_name.as_str(), sr_title.as_str(), subj_row_ids.as_slice()),
                            (sc_name.as_str(), sc_title.as_str(), subj_col_ids.as_slice()),
                        ];
                        emit_multi_vc_rm_reml_with_policy(out, &x_mat, &y_fit, &strata, &term_slices, fac_spec.df_method, vc_policy)?
                    }
                    RepeatedMeasuresDesign::ColumnFactorMatched => emit_random_intercept_reml_with_policy(
                        out,
                        &RemlFitDesignRef {
                            x_mat: &x_mat,
                            y_vec: &y_fit,
                            cluster_ids: &subj_row_ids,
                            term_slices: &term_slices,
                            df_method: fac_spec.df_method,
                        },
                        vc_policy,
                        p_fmt,
                        alpha,
                    )?,
                    RepeatedMeasuresDesign::RowFactorMatched => emit_random_intercept_reml_with_policy(
                        out,
                        &RemlFitDesignRef {
                            x_mat: &x_mat,
                            y_vec: &y_fit,
                            cluster_ids: &subj_col_ids,
                            term_slices: &term_slices,
                            df_method: fac_spec.df_method,
                        },
                        vc_policy,
                        p_fmt,
                        alpha,
                    )?,
                    RepeatedMeasuresDesign::None => return Err(StatsError::EmptyInput),
                }
            };

            let df_lbl = match fac_spec.df_method {
                MixedModelDfMethod::KenwardRoger => "Kenward-Roger",
                MixedModelDfMethod::Satterthwaite => "Satterthwaite",
            };
            let (check_title, check_desc) = if has_missing {
                (
                    "Missing-value mixed-effects REML",
                    format!(
                        "Missing replicates detected in repeated-measures cells; fitted linear mixed-effects REML with {df_lbl} degrees of freedom instead of listwise deletion."
                    ),
                )
            } else if is_three_way {
                ("Three-way repeated-measures mixed-effects REML", format!("Fitted three-way mixed-effects REML with {df_lbl} degrees of freedom."))
            } else {
                ("Repeated-measures mixed-effects REML", format!("Fitted linear mixed-effects REML with {df_lbl} degrees of freedom."))
            };
            let reml_metric = if reml_ll.is_finite() {
                format!("ICC = {icc_subj:.3}, REML logL = {reml_ll:.2}")
            } else {
                format!("ICC = {icc_subj:.3}, REML logL omitted (zero variance)")
            };
            out.checklist.push(checklist_item(check_title, ChecklistStatus::Info, Some(reml_metric), check_desc));
            let desc = format!("Linear mixed-effects REML (Compound Symmetry, {df_lbl} df)");
            out.checklist.push(checklist_item(
                "Repeated-measures estimator",
                ChecklistStatus::Info,
                Some(desc.clone()),
                format!("Fitted compound-symmetry linear mixed-effects REML with {df_lbl} degrees of freedom."),
            ));
            let df_res = core.n_minus_p;
            (fixed_terms, sigma2_e, df_res, core, desc)
        }
    };

    if let Some(level) = constant {
        reml_core.restore_intercept(level);
    }
    let ym = SummaryMoments::from_slice(&y_vec)?;
    // CB-1616: Determine balance from actual cell counts (not only missing-cell flags) so unequal
    // group sizes (e.g. 3 subjects in one group vs 5 in another) are accurately flagged unbalanced.
    let expected_cells: usize = factor_levels.iter().map(Vec::len).product();
    let mut cell_counts: std::collections::BTreeMap<&[usize], usize> = std::collections::BTreeMap::new();
    for cell in &obs_cells {
        *cell_counts.entry(cell.as_slice()).or_insert(0) += 1;
    }
    let min_cell_n = cell_counts.values().copied().min().unwrap_or(0);
    let max_cell_n = cell_counts.values().copied().max().unwrap_or(0);
    let unbalanced = has_missing || cell_counts.len() < expected_cells || min_cell_n != max_cell_n;
    let res = FactorialAnovaResult {
        terms: fixed_terms,
        ss_residual: sigma2_e * df_residual,
        df_residual,
        ms_residual: sigma2_e,
        error_strata: Vec::new(),
        ss_total: if constant.is_some() { 0.0 } else { ym.css },
        df_total: (n_obs - 1) as f64,
        total_n: n_obs,
        unbalanced,
        ss_type: SumOfSquaresType::TypeIII,
    };
    let data = FactorialObservations { factor_names, factor_levels: factor_levels.clone(), rows: obs };
    let (_, row_proj) = build_xtx_pinv_and_proj(&x_mat)?;
    let factor_level_counts: Vec<usize> = factor_levels.iter().map(Vec::len).collect();
    let reml_model = RemlContrastModel {
        factor_levels: factor_level_counts,
        factor_basis,
        subsets,
        total_cols: p_total,
        row_proj,
        col_map: reml_core.col_map,
        beta: reml_core.beta,
        phi: reml_core.phi,
        phi_a: reml_core.phi_a,
        w_info_inv: reml_core.w_info_inv,
        phi_m_phi: reml_core.phi_m_phi,
        n_minus_p: reml_core.n_minus_p,
        y_scale: reml_core.y_scale,
        df_method: reml_core.df_method,
        observed_cells,
    };
    let (factor_source_indices, source_factor_radices) = if is_three_way {
        let active_a: Vec<usize> = (0..2).filter(|&i| obs_a[i]).collect();
        let active_b: Vec<usize> = (0..2).filter(|&i| obs_b[i]).collect();
        (vec![Some(active_a), Some(active_b), Some(active_rows.to_vec())], super::cells::grouped_cell_radices(grouped, true))
    } else {
        (vec![Some(active_rows.to_vec()), Some(active_cols.to_vec())], super::cells::grouped_cell_radices(grouped, false))
    };
    let (accounting, ignored_non_numeric) = scan_grouped_rm_cell_accounting(
        grouped,
        active_rows,
        active_cols,
        active_subs,
        active_cols,
        ObservationAccountingKind::MixedEffectsAnova,
        n_obs,
    );
    Ok(GroupedFactorialOutcome {
        result: res,
        observations: data,
        post_hoc: FactorialPostHocContext::Reml(reml_model),
        aux_tabs: Vec::new(),
        estimator_note: Some(format!("Estimator: {estimator_desc}.")),
        factor_source_indices,
        source_factor_radices,
        accounting,
        ignored_non_numeric,
        sphericity_term_adjustments: None,
    })
}

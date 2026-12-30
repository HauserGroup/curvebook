//! Grouped-table two-way/three-way factorial and repeated-measures ANOVA sheet extraction.
//!
//! References:
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.
//! - Searle, S. R. (1987). *Linear Models for Unbalanced Data*. Wiley.

use curvebook_doc::{
    ChecklistStatus, FactorialAnovaSpec, ObservationAccounting, ObservationAccountingKind, PValueFormat, RepeatedMeasuresDesign, ResidualCovariance,
    ResultCell, ResultSheet, ResultTab, ResultTabKind, SubcolumnMode,
};
use curvebook_math::SafeClamp;

use crate::factorial::{FactorialObservations, fit_factorial_anova_with_model_and_subsets};
use crate::posthoc::FactorialPostHocContext;
use crate::results::{FactorialAnovaResult, RmSphericityCorrection, RmThreeWayAnovaResult, RmTwoWayAnovaResult, SphericityResult};
use crate::rm_two_way::{
    apply_rm_sphericity_p, fit_rm_three_way_anova_with_posthoc, fit_rm_two_way_anova_with_posthoc, fit_rm_two_way_split_plot_with_posthoc,
};
use curvebook_stats_core::common::{
    TabBuilder, checklist_item, count_cell, is_ignored_non_numeric_cell, num_cell, opt_num_cell, p_cell_at_alpha, push_scalar, text_cell,
    try_resolve_selected_indices, unpaired_observation_accounting,
};
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::formula_design::resolve_factorial_formula_subsets;
use curvebook_stats_core::primitives::correlation::spearman_correlation;

use super::formula::{classical_rm_interaction_order, require_full_three_way_formula};
use super::reml::{RmGroupedRemlCtx, compact_binary_levels, run_rm_grouped_reml};

pub(crate) struct GroupedFactorialOutcome {
    pub(crate) result: FactorialAnovaResult,
    pub(crate) observations: FactorialObservations,
    pub(crate) post_hoc: FactorialPostHocContext,
    pub(crate) aux_tabs: Vec<ResultTab>,
    pub(crate) estimator_note: Option<String>,
    pub(crate) factor_source_indices: Vec<Option<Vec<usize>>>,
    pub(crate) source_factor_radices: Vec<usize>,
    pub(crate) accounting: ObservationAccounting,
    pub(crate) ignored_non_numeric: Vec<(String, usize)>,
    /// Per-term `(applied_sphericity_eps, unadjusted_den_df)` aligned with `result.terms` when
    /// Greenhouse–Geisser or Huynh–Feldt correction is active on a classical RM/mixed fit (`SC-A2.1`).
    pub(crate) sphericity_term_adjustments: Option<Vec<(Option<f64>, f64)>>,
}

fn applied_eps(s: &SphericityResult, correction: RmSphericityCorrection) -> Option<f64> {
    match correction {
        RmSphericityCorrection::None => None,
        RmSphericityCorrection::GreenhouseGeisser => Some(s.greenhouse_geisser_eps),
        RmSphericityCorrection::HuynhFeldt => Some(s.huynh_feldt_eps),
    }
}

pub(super) fn term_sphericity_adjustments_two_way(
    rm_res: &RmTwoWayAnovaResult,
    correction: RmSphericityCorrection,
) -> Option<Vec<(Option<f64>, f64)>> {
    if correction == RmSphericityCorrection::None {
        return None;
    }
    let sph = &rm_res.sphericities;
    let slots: [Option<&SphericityResult>; 3] = match rm_res.design {
        RepeatedMeasuresDesign::BothFactorsMatched => [sph.row.as_ref(), sph.column.as_ref(), sph.interaction.as_ref()],
        RepeatedMeasuresDesign::ColumnFactorMatched => [None, sph.column.as_ref(), sph.column.as_ref()],
        RepeatedMeasuresDesign::RowFactorMatched => [sph.row.as_ref(), None, sph.row.as_ref()],
        RepeatedMeasuresDesign::None => return None,
    };
    Some(
        rm_res
            .anova
            .terms
            .iter()
            .enumerate()
            .map(|(idx, t)| {
                let eps = slots.get(idx).and_then(|s| s.as_ref()).and_then(|s| applied_eps(s, correction));
                let den_df = rm_res.term_error_dfs.get(idx).copied().or(t.den_df).unwrap_or(rm_res.anova.df_residual);
                (eps, den_df)
            })
            .collect(),
    )
}

pub(super) fn term_sphericity_adjustments_three_way(
    rm3: &RmThreeWayAnovaResult,
    correction: RmSphericityCorrection,
) -> Option<Vec<(Option<f64>, f64)>> {
    if correction == RmSphericityCorrection::None {
        return None;
    }
    Some(
        rm3.anova
            .terms
            .iter()
            .enumerate()
            .map(|(idx, t)| {
                let eps = rm3.term_sphericities.get(idx).and_then(Option::as_ref).and_then(|s| applied_eps(s, correction));
                let den_df = rm3.term_error_dfs.get(idx).copied().or(t.den_df).unwrap_or(rm3.anova.df_residual);
                (eps, den_df)
            })
            .collect(),
    )
}

pub(super) fn scan_grouped_cells_audit(grouped: &curvebook_doc::GroupedTable, selected_cols: &[usize]) -> (usize, usize, Vec<(String, usize)>) {
    let mut excluded_cells = 0_usize;
    let mut non_numeric_total = 0_usize;
    let mut ignored = Vec::new();
    for &c in selected_cols {
        let Some(ds) = grouped.data_sets.get(c) else {
            continue;
        };
        let mut col_non_num = 0_usize;
        for row in &ds.cells {
            for cell in row {
                if cell.excluded {
                    excluded_cells += 1;
                } else if is_ignored_non_numeric_cell(cell) {
                    col_non_num += 1;
                }
            }
        }
        if col_non_num > 0 {
            non_numeric_total += col_non_num;
            ignored.push((ds.title.clone(), col_non_num));
        }
    }
    (excluded_cells, non_numeric_total, ignored)
}

pub(super) fn scan_grouped_rm_cell_accounting(
    grouped: &curvebook_doc::GroupedTable,
    active_rows: &[usize],
    active_cols: &[usize],
    active_subs: &[usize],
    selected_cols: &[usize],
    kind: ObservationAccountingKind,
    analyzed: usize,
) -> (ObservationAccounting, Vec<(String, usize)>) {
    let (all_excluded, all_non_num, ignored) = scan_grouped_cells_audit(grouped, selected_cols);
    let mut omitted_excluded = 0_usize;
    let mut omitted_non_numeric = 0_usize;
    let mut omitted_missing = 0_usize;
    for &orig_s in active_subs {
        for &orig_r in active_rows {
            for &orig_c in active_cols {
                match grouped.observation(orig_r, orig_c, orig_s) {
                    Some(cell) if cell.active_number().is_some() => {}
                    Some(cell) if cell.excluded => omitted_excluded += 1,
                    Some(cell) if is_ignored_non_numeric_cell(cell) => omitted_non_numeric += 1,
                    _ => omitted_missing += 1,
                }
            }
        }
    }
    let acc = ObservationAccounting {
        omitted_excluded,
        omitted_non_numeric,
        omitted_missing,
        ignored_non_numeric_cells: all_non_num,
        excluded_cells: all_excluded,
        ..ObservationAccounting::new(kind, analyzed)
    };
    (acc, ignored)
}

pub(crate) fn build_rm_sphericity_tab(
    row_name: &str,
    col_name: &str,
    rm_res: &RmTwoWayAnovaResult,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<Option<ResultTab>, StatsError> {
    let design = rm_res.design;
    let res = &rm_res.anova;
    let sph = &rm_res.sphericities;
    let inter_name = format!("{row_name} × {col_name}");
    let entries: [(&str, Option<&SphericityResult>, usize); 3] = match design {
        RepeatedMeasuresDesign::BothFactorsMatched => {
            [(row_name, sph.row.as_ref(), 0), (col_name, sph.column.as_ref(), 1), (inter_name.as_str(), sph.interaction.as_ref(), 2)]
        }
        RepeatedMeasuresDesign::ColumnFactorMatched => {
            [(col_name, sph.column.as_ref(), 1), (inter_name.as_str(), sph.column.as_ref(), 2), ("", None, usize::MAX)]
        }
        RepeatedMeasuresDesign::RowFactorMatched => {
            [(row_name, sph.row.as_ref(), 0), (inter_name.as_str(), sph.row.as_ref(), 2), ("", None, usize::MAX)]
        }
        RepeatedMeasuresDesign::None => return Ok(None),
    };

    let mut tab = TabBuilder::new("rm-sphericity", "Repeated-Measures Sphericity", ResultTabKind::Diagnostics).headers([
        "Mauchly W",
        "Mauchly chi2",
        "df",
        "Mauchly P",
        "G-G epsilon",
        "H-F epsilon",
        "G-G P",
        "H-F P",
    ]);
    let mut row_count = 0_usize;
    for (label, s_opt, term_idx) in entries {
        let (Some(s), Some(term), Some(&df_err)) = (s_opt, res.terms.get(term_idx), rm_res.term_error_dfs.get(term_idx)) else {
            continue;
        };
        if s.mauchly_df <= 0.0 {
            continue;
        }
        let (p_gg_cell, p_hf_cell) = if let Some(f_val) = term.f_statistic {
            let p_gg = apply_rm_sphericity_p(f_val, term.df, df_err, Some(s), RmSphericityCorrection::GreenhouseGeisser)?;
            let p_hf = apply_rm_sphericity_p(f_val, term.df, df_err, Some(s), RmSphericityCorrection::HuynhFeldt)?;
            (p_cell_at_alpha(p_gg, p_fmt, alpha), p_cell_at_alpha(p_hf, p_fmt, alpha))
        } else {
            (ResultCell::Empty, ResultCell::Empty)
        };
        tab.push_row(
            label,
            [
                num_cell(s.mauchly_w),
                num_cell(s.mauchly_chi2),
                num_cell(s.mauchly_df),
                p_cell_at_alpha(s.mauchly_p, p_fmt, alpha),
                num_cell(s.greenhouse_geisser_eps),
                num_cell(s.huynh_feldt_eps),
                p_gg_cell,
                p_hf_cell,
            ],
        );
        row_count += 1;
    }
    Ok((row_count > 0).then(|| tab.build()))
}

pub(crate) fn push_rm_sphericity_outputs(
    out: &mut ResultSheet,
    row_name: &str,
    col_name: &str,
    rm_res: &RmTwoWayAnovaResult,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<Option<ResultTab>, StatsError> {
    let sph = &rm_res.sphericities;
    let inter_name = format!("{row_name} × {col_name}");
    let items: [(&str, Option<&SphericityResult>); 3] =
        [(row_name, sph.row.as_ref()), (col_name, sph.column.as_ref()), (&inter_name, sph.interaction.as_ref())];
    let mut worst_gg = 1.0_f64;
    let mut summary_parts = Vec::new();
    for (name, s_opt) in items {
        let Some(s) = s_opt else {
            continue;
        };
        worst_gg = worst_gg.min(s.greenhouse_geisser_eps);
        push_scalar(out, format!("{name}: G-G epsilon"), None, s.greenhouse_geisser_eps);
        push_scalar(out, format!("{name}: H-F epsilon"), None, s.huynh_feldt_eps);
        let mauchly_clause = crate::format_mauchly_p_clause("P", s.mauchly_p, true);
        summary_parts.push(format!("{name}: eps_GG={:.4}, eps_HF={:.4}, {mauchly_clause}", s.greenhouse_geisser_eps, s.huynh_feldt_eps));
    }
    if !summary_parts.is_empty() {
        out.checklist.push(checklist_item(
            "Sphericity (RM two-way)",
            if worst_gg < 0.75 { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            Some(summary_parts.join("; ")),
            "Greenhouse-Geisser and Huynh-Feldt epsilons summarize covariance sphericity across within-subject factors.",
        ));
    }
    build_rm_sphericity_tab(row_name, col_name, rm_res, p_fmt, alpha)
}

pub(super) fn build_consolidated_data_tab(obs: &FactorialObservations) -> ResultTab {
    let mut headers = obs.factor_names.clone();
    headers.push(String::from("Value"));
    let mut tab = TabBuilder::new("consolidated-data", "Consolidated Data", ResultTabKind::Diagnostics).headers(headers);
    for (idx, (lvls, y)) in obs.rows.iter().enumerate() {
        let mut row = Vec::with_capacity(lvls.len() + 1);
        for (f_idx, &lvl) in lvls.iter().enumerate() {
            let lbl = obs.factor_levels.get(f_idx).and_then(|v| v.get(lvl)).map_or("?", String::as_str);
            row.push(text_cell(lbl));
        }
        row.push(num_cell(*y));
        tab.push_row(format!("Obs {}", idx + 1), row);
    }
    tab.build()
}

fn snap_near_ties(values: &mut [f64], tol: f64) {
    if values.len() < 2 || !tol.is_finite() || tol <= 0.0 {
        return;
    }
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let mut i = 0;
    while i < order.len() {
        let anchor = values[order[i]];
        let mut j = i + 1;
        while j < order.len() && (values[order[j]] - anchor).abs() <= tol {
            values[order[j]] = anchor;
            j += 1;
        }
        i = j;
    }
}

pub(super) fn append_spearman_heteroscedasticity(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(), StatsError> {
    if obs.rows.len() < 3 {
        return Ok(());
    }
    let mut fitted = Vec::with_capacity(obs.rows.len());
    let mut abs_resid = Vec::with_capacity(obs.rows.len());
    let mut y_scale = 0.0_f64;
    for (lvls, y) in &obs.rows {
        y_scale = y_scale.max(y.abs());
        let yhat = post_hoc.predict_cell(lvls);
        fitted.push(yhat);
        abs_resid.push((y - yhat).abs());
    }
    // Snap sub-1e-11 solver rounding jitter so identical cell means and symmetric residuals
    // receive exact mathematical mid-ranks independent of contrast coding or row order.
    if y_scale > 0.0 && y_scale.is_finite() {
        let tie_tol = 1e-11 * y_scale;
        snap_near_ties(&mut fitted, tie_tol);
        snap_near_ties(&mut abs_resid, tie_tol);
    }
    if let Ok(sp) = spearman_correlation(&fitted, &abs_resid) {
        push_scalar(out, "Heteroscedasticity Spearman rho", None, sp.r);
        push_scalar(out, "Heteroscedasticity P", None, sp.p_value);
        let homoscedastic = sp.p_value >= alpha;
        let status_text = if homoscedastic { "Homoscedasticity not rejected" } else { "Heteroscedasticity detected" };
        out.tabs.push(
            TabBuilder::new("heteroscedasticity", "Homoscedasticity Test (Spearman)", ResultTabKind::Diagnostics)
                .headers(["Spearman rho", "t statistic", "df", "P value", "N", "Status"])
                .row(
                    "Predicted vs. |Residual|",
                    [
                        num_cell(sp.r),
                        num_cell(sp.statistic),
                        opt_num_cell(sp.df),
                        p_cell_at_alpha(sp.p_value, p_fmt, alpha),
                        count_cell(sp.n),
                        text_cell(status_text),
                    ],
                )
                .footnote("Spearman rank correlation between fitted cell means and absolute residuals |y - y_hat| tests monotonic variance-mean heteroscedasticity.")
                .build(),
        );
        out.checklist.push(checklist_item(
            "Homoscedasticity (Spearman rank test)",
            if homoscedastic { ChecklistStatus::Info } else { ChecklistStatus::Warn },
            Some(format!("rho = {:.4}, {}", sp.r, crate::format_checklist_p_clause("P", sp.p_value))),
            if homoscedastic {
                "No violation detected by the Spearman test of fitted values against residual magnitude."
            } else {
                "Absolute residuals correlate significantly with fitted cell means, indicating heteroscedasticity."
            },
        ));
    }
    Ok(())
}

pub(super) fn push_rm_three_way_sphericity_outputs(
    out: &mut ResultSheet,
    rm3: &RmThreeWayAnovaResult,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<Option<ResultTab>, StatsError> {
    let mut tab = TabBuilder::new("rm-sphericity", "Repeated-Measures Sphericity (Three-Way)", ResultTabKind::Diagnostics).headers([
        "Mauchly W",
        "Mauchly chi2",
        "df",
        "Mauchly P",
        "G-G epsilon",
        "H-F epsilon",
        "G-G P",
        "H-F P",
    ]);
    let mut row_count = 0_usize;
    let mut worst_gg = 1.0_f64;
    let mut summary_parts = Vec::new();
    for (idx, term) in rm3.anova.terms.iter().enumerate() {
        let Some(Some(s)) = rm3.term_sphericities.get(idx) else {
            continue;
        };
        worst_gg = worst_gg.min(s.greenhouse_geisser_eps);
        push_scalar(out, format!("{}: G-G epsilon", term.name), None, s.greenhouse_geisser_eps);
        push_scalar(out, format!("{}: H-F epsilon", term.name), None, s.huynh_feldt_eps);
        if s.mauchly_df <= 0.0 {
            continue;
        }
        let df_err = rm3.term_error_dfs.get(idx).copied().unwrap_or(rm3.anova.df_residual);
        let (p_gg_cell, p_hf_cell) = if let Some(f_val) = term.f_statistic {
            let p_gg = apply_rm_sphericity_p(f_val, term.df, df_err, Some(s), RmSphericityCorrection::GreenhouseGeisser)?;
            let p_hf = apply_rm_sphericity_p(f_val, term.df, df_err, Some(s), RmSphericityCorrection::HuynhFeldt)?;
            (p_cell_at_alpha(p_gg, p_fmt, alpha), p_cell_at_alpha(p_hf, p_fmt, alpha))
        } else {
            (ResultCell::Empty, ResultCell::Empty)
        };
        let mauchly_clause = crate::format_mauchly_p_clause("P", s.mauchly_p, true);
        summary_parts.push(format!("{}: eps_GG={:.4}, eps_HF={:.4}, {mauchly_clause}", term.name, s.greenhouse_geisser_eps, s.huynh_feldt_eps));
        tab.push_row(
            term.name.clone(),
            [
                num_cell(s.mauchly_w),
                num_cell(s.mauchly_chi2),
                num_cell(s.mauchly_df),
                p_cell_at_alpha(s.mauchly_p, p_fmt, alpha),
                num_cell(s.greenhouse_geisser_eps),
                num_cell(s.huynh_feldt_eps),
                p_gg_cell,
                p_hf_cell,
            ],
        );
        row_count += 1;
    }
    if !summary_parts.is_empty() {
        out.checklist.push(checklist_item(
            "Sphericity (RM three-way)",
            if worst_gg < 0.75 { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            Some(summary_parts.join("; ")),
            "Greenhouse-Geisser and Huynh-Feldt (Lecoutre 1991) epsilons summarize covariance sphericity across within-subject strata.",
        ));
    }
    Ok((row_count > 0).then(|| tab.build()))
}

pub(super) fn active_grouped_rows(grouped: &curvebook_doc::GroupedTable, selected_cols: &[usize]) -> Vec<usize> {
    (0..grouped.row_count()).filter(|&r| selected_cols.iter().any(|&c| !grouped.active_replicates(r, c).is_empty())).collect()
}

fn collect_dropped_row_tp_labels(grouped: &curvebook_doc::GroupedTable, selected_cols: &[usize], active_rows: &[usize]) -> Vec<String> {
    let mut is_active = vec![false; grouped.row_count()];
    for &r in active_rows {
        if let Some(slot) = is_active.get_mut(r) {
            *slot = true;
        }
    }
    super::reml::declared_grouped_rows(grouped, selected_cols, active_rows)
        .into_iter()
        .filter(|&r| !is_active.get(r).copied().unwrap_or(false))
        .map(|r| grouped.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1)))
        .collect()
}

pub(super) fn active_grouped_cols(grouped: &curvebook_doc::GroupedTable, selected_cols: &[usize], active_rows: &[usize]) -> Vec<usize> {
    selected_cols.iter().copied().filter(|&c| active_rows.iter().any(|&r| !grouped.active_replicates(r, c).is_empty())).collect()
}

pub(super) fn active_grouped_subs(grouped: &curvebook_doc::GroupedTable, active_rows: &[usize], active_cols: &[usize], n_subs: usize) -> Vec<usize> {
    (0..n_subs)
        .filter(|&s| {
            active_rows.iter().any(|&r| active_cols.iter().any(|&c| grouped.observation(r, c, s).and_then(|cell| cell.active_number()).is_some()))
        })
        .collect()
}

pub(super) fn grouped_row_levels_for(grouped: &curvebook_doc::GroupedTable, active_rows: &[usize]) -> Vec<String> {
    active_rows.iter().map(|&r| grouped.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1))).collect()
}

/// Extract split-plot subject vectors `groups[group][subject][within_level]` for `RowFactorMatched`
/// or `ColumnFactorMatched`, distinguishing genuinely partial subjects (missing repeated measures)
/// from empty subcolumn slots caused by unequal between-subject group sizes.
fn extract_split_plot_groups(
    grouped: &curvebook_doc::GroupedTable,
    active_rows: &[usize],
    active_cols: &[usize],
    n_subs: usize,
    design: RepeatedMeasuresDesign,
) -> (Vec<Vec<Vec<f64>>>, bool, usize, usize) {
    let mut groups = Vec::new();
    let mut has_partial_subject = false;
    let mut observed_in_nonempty = 0_usize;
    let mut required_in_nonempty = 0_usize;
    if design == RepeatedMeasuresDesign::RowFactorMatched {
        let w_len = active_rows.len();
        for &orig_c in active_cols {
            let mut grp_subjs = Vec::new();
            for orig_s in 0..n_subs {
                let mut vals = Vec::with_capacity(w_len);
                for &orig_r in active_rows {
                    if let Some(v) = grouped.observation(orig_r, orig_c, orig_s).and_then(|cell| cell.active_number()) {
                        vals.push(v);
                    }
                }
                if vals.is_empty() {
                    continue;
                }
                observed_in_nonempty += vals.len();
                required_in_nonempty += w_len;
                if vals.len() == w_len {
                    grp_subjs.push(vals);
                } else {
                    has_partial_subject = true;
                }
            }
            groups.push(grp_subjs);
        }
    } else {
        let w_len = active_cols.len();
        for &orig_r in active_rows {
            let mut grp_subjs = Vec::new();
            for orig_s in 0..n_subs {
                let mut vals = Vec::with_capacity(w_len);
                for &orig_c in active_cols {
                    if let Some(v) = grouped.observation(orig_r, orig_c, orig_s).and_then(|cell| cell.active_number()) {
                        vals.push(v);
                    }
                }
                if vals.is_empty() {
                    continue;
                }
                observed_in_nonempty += vals.len();
                required_in_nonempty += w_len;
                if vals.len() == w_len {
                    grp_subjs.push(vals);
                } else {
                    has_partial_subject = true;
                }
            }
            groups.push(grp_subjs);
        }
    }
    (groups, has_partial_subject, observed_in_nonempty, required_in_nonempty)
}

pub(super) fn count_rm_active_cells(
    grouped: &curvebook_doc::GroupedTable,
    active_rows: &[usize],
    active_cols: &[usize],
    active_subs: &[usize],
) -> (usize, usize) {
    let total = active_rows.len() * active_cols.len() * active_subs.len();
    let mut observed = 0_usize;
    for &r in active_rows {
        for &c in active_cols {
            for &s in active_subs {
                if grouped.observation(r, c, s).and_then(|cell| cell.active_number()).is_some() {
                    observed += 1;
                }
            }
        }
    }
    (observed, total)
}

/// Classify whether a [`curvebook_doc::GroupedTable`] has incomplete/partial repeated-measures
/// subjects under the exact active-row, active-column, and active-subcolumn rules used by
/// [`run_factorial_anova`] (`PR123-02`).
#[must_use]
pub(super) fn grouped_rm_has_incomplete_subjects_impl(
    grouped: &curvebook_doc::GroupedTable,
    selected_data_sets: &[usize],
    repeated_measures: RepeatedMeasuresDesign,
) -> bool {
    if repeated_measures == RepeatedMeasuresDesign::None {
        return false;
    }
    let SubcolumnMode::RawReplicates(n_subs) = grouped.subcolumn_mode else {
        return false;
    };
    let selected_cols: Vec<usize> = if selected_data_sets.is_empty() {
        (0..grouped.data_sets.len()).collect()
    } else {
        selected_data_sets.iter().copied().filter(|&i| i < grouped.data_sets.len()).collect()
    };
    if selected_cols.len() < 2 {
        return false;
    }
    let active_rows = active_grouped_rows(grouped, &selected_cols);
    if active_rows.is_empty() {
        return false;
    }
    let active_cols = active_grouped_cols(grouped, &selected_cols, &active_rows);
    if active_cols.len() < 2 {
        return false;
    }
    let active_subs = active_grouped_subs(grouped, &active_rows, &active_cols, n_subs);
    if active_subs.is_empty() {
        return false;
    }
    let is_split_plot = matches!(repeated_measures, RepeatedMeasuresDesign::RowFactorMatched | RepeatedMeasuresDesign::ColumnFactorMatched);
    if is_split_plot {
        let (_, has_partial, _, _) = extract_split_plot_groups(grouped, &active_rows, &active_cols, n_subs, repeated_measures);
        has_partial
    } else {
        let (obs_cnt, tot_cnt) = count_rm_active_cells(grouped, &active_rows, &active_cols, &active_subs);
        obs_cnt < tot_cnt
    }
}

pub(crate) fn run_grouped_factorial(
    grouped: &curvebook_doc::GroupedTable,
    out: &mut ResultSheet,
    selected: &[usize],
    fac_spec: &FactorialAnovaSpec,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<GroupedFactorialOutcome, StatsError> {
    if grouped.subcolumn_mode.is_pre_summarized() {
        return Err(StatsError::RequiresRawReplicates);
    }
    let selected_cols = try_resolve_selected_indices(selected, grouped.data_sets.len())?;
    if fac_spec.three_way && selected_cols.len() != 4 {
        return Err(StatsError::InvalidParameter { name: "three_way_column_count", value: selected_cols.len() as f64 });
    }
    if selected_cols.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "factorial column levels", required: 2, actual: selected_cols.len() });
    }
    let SubcolumnMode::RawReplicates(n_subs) = grouped.subcolumn_mode else {
        return Err(StatsError::RequiresRawReplicates);
    };

    // Compact unobserved, blank, or excluded row/column factor levels before effect coding (#30).
    let active_rows = active_grouped_rows(grouped, &selected_cols);
    if active_rows.is_empty() {
        return Err(StatsError::EmptyInput);
    }

    // Three-way 2 x 2 x K path (supports all 8 RM factor combinations; classical balanced RM with
    // per-stratum sphericity when complete and not forced to REML, or mixed-effects REML otherwise).
    if fac_spec.three_way && selected_cols.len() == 4 {
        let rm_flags = fac_spec.effective_three_way_rm_factors();
        let any_rm = rm_flags.iter().any(|&v| v);
        if any_rm {
            let active_subs = active_grouped_subs(grouped, &active_rows, &selected_cols, n_subs);
            if active_subs.is_empty() {
                return Err(StatsError::EmptyInput);
            }
            let (observed_cells, total_cells) = count_rm_active_cells(grouped, &active_rows, &selected_cols, &active_subs);
            let has_missing_selected = observed_cells < total_cells;
            if has_missing_selected
                && !fac_spec.fit_reml_on_missing
                && fac_spec.residual_covariance == ResidualCovariance::CompoundSymmetry
                && !fac_spec.mixed_effects_reml
            {
                return Err(StatsError::InsufficientSampleSize {
                    context: "complete repeated-measures cells (fit_reml_on_missing is false)",
                    required: total_cells,
                    actual: observed_cells,
                });
            }
            let use_classical_balanced_rm = !has_missing_selected
                && !fac_spec.mixed_effects_reml
                && fac_spec.residual_covariance == ResidualCovariance::CompoundSymmetry
                && (fac_spec.three_way_rm_factors.is_some() || fac_spec.sphericity_correction != RmSphericityCorrection::None)
                && active_rows.len() >= 2
                && active_subs.len() >= 2;
            if use_classical_balanced_rm {
                // CB-1615: Classical balanced three-way RM ANOVA always fits the full three-way model.
                // Refuse other formulas and clearly disclose when max_interaction_order < 3.
                require_full_three_way_formula(fac_spec, &[])?;
                let grouping = grouped.three_way_grouping.as_ref();
                let f1_name = grouping.map_or_else(|| String::from("Factor A"), |g| g.factor_1_name.clone());
                let f2_name = grouping.map_or_else(|| String::from("Factor B"), |g| g.factor_2_name.clone());
                let f3_name = grouped.row_factor_title.clone();
                let f1_levels = grouping.map_or_else(|| [String::from("A1"), String::from("A2")], |g| g.factor_1_levels.clone()).to_vec();
                let f2_levels = grouping.map_or_else(|| [String::from("B1"), String::from("B2")], |g| g.factor_2_levels.clone()).to_vec();
                let f3_levels = grouped_row_levels_for(grouped, &active_rows);
                let n_eff_rows = active_rows.len();
                let n_eff_subs = active_subs.len();
                let mut subject_data = vec![vec![vec![vec![0.0_f64; n_eff_rows]; 2]; 2]; n_eff_subs];
                let mut obs = Vec::with_capacity(n_eff_subs * 4 * n_eff_rows);
                for (s_pos, &orig_s) in active_subs.iter().enumerate() {
                    for (r_pos, &orig_r) in active_rows.iter().enumerate() {
                        for (c_pos, &orig_c) in selected_cols.iter().enumerate() {
                            let l1 = c_pos / 2;
                            let l2 = c_pos % 2;
                            let Some(v) = grouped.observation(orig_r, orig_c, orig_s).and_then(|cell| cell.active_number()) else {
                                return Err(StatsError::InsufficientSampleSize {
                                    context: "complete repeated-measures cells",
                                    required: total_cells,
                                    actual: observed_cells,
                                });
                            };
                            subject_data[s_pos][l1][l2][r_pos] = v;
                            obs.push((vec![l1, l2, r_pos], v));
                        }
                    }
                }
                let (rm3, rm3_post_hoc) =
                    fit_rm_three_way_anova_with_posthoc(&subject_data, [&f1_name, &f2_name, &f3_name], rm_flags, fac_spec.sphericity_correction)?;
                let sph_tab = push_rm_three_way_sphericity_outputs(out, &rm3, p_fmt, alpha)?;
                let data = FactorialObservations {
                    factor_names: vec![f1_name, f2_name, f3_name],
                    factor_levels: vec![f1_levels, f2_levels, f3_levels],
                    rows: obs,
                };
                let corr_lbl = match fac_spec.sphericity_correction {
                    RmSphericityCorrection::None => "uncorrected",
                    RmSphericityCorrection::GreenhouseGeisser => "Greenhouse-Geisser corrected",
                    RmSphericityCorrection::HuynhFeldt => "Huynh-Feldt corrected",
                };
                let estimator_desc = format!("Classical balanced three-way RM ANOVA ({corr_lbl})");
                let mut est_note = format!("Estimator: {estimator_desc}.");
                if fac_spec.formula.is_none() && fac_spec.max_interaction_order < 3 {
                    let order_msg = format!(
                        "Classical balanced three-way RM ANOVA fits the full three-way factorial model including the three-way interaction (requested max_interaction_order = {} was overridden; enable mixed-effects REML to fit a reduced interaction order).",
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
                    format!("Fitted classical balanced three-way RM ANOVA with within-subject flags {:?} and {corr_lbl} sphericity.", rm_flags),
                ));
                let between_groups_count =
                    (if !rm_flags[0] { 2 } else { 1 }) * (if !rm_flags[1] { 2 } else { 1 }) * (if !rm_flags[2] { active_rows.len() } else { 1 });
                let matched_blocks = between_groups_count * active_subs.len();
                let (accounting, ignored_non_numeric) = scan_grouped_rm_cell_accounting(
                    grouped,
                    &active_rows,
                    &selected_cols,
                    &active_subs,
                    &selected_cols,
                    ObservationAccountingKind::ListwiseAnova,
                    matched_blocks,
                );
                let sphericity_term_adjustments = term_sphericity_adjustments_three_way(&rm3, fac_spec.sphericity_correction);
                return Ok(GroupedFactorialOutcome {
                    result: rm3.anova,
                    observations: data,
                    post_hoc: FactorialPostHocContext::RmThreeWay(rm3_post_hoc),
                    aux_tabs: sph_tab.into_iter().collect(),
                    estimator_note: Some(est_note),
                    factor_source_indices: vec![Some(vec![0, 1]), Some(vec![0, 1]), Some(active_rows)],
                    source_factor_radices: super::cells::grouped_cell_radices(grouped, true),
                    accounting,
                    ignored_non_numeric,
                    sphericity_term_adjustments,
                });
            }
            let dropped_tp_labels = if rm_flags[2] && fac_spec.residual_covariance != ResidualCovariance::CompoundSymmetry {
                collect_dropped_row_tp_labels(grouped, &selected_cols, &active_rows)
            } else {
                Vec::new()
            };
            return run_rm_grouped_reml(
                grouped,
                out,
                &RmGroupedRemlCtx {
                    selected_cols: &selected_cols,
                    active_cols: &selected_cols,
                    active_rows: &active_rows,
                    active_subs: &active_subs,
                    fac_spec,
                    has_missing: has_missing_selected,
                    dropped_tp_labels: &dropped_tp_labels,
                    p_fmt,
                    alpha,
                },
            );
        }
        let grouping = grouped.three_way_grouping.as_ref();
        let f1_name = grouping.map_or_else(|| String::from("Factor A"), |g| g.factor_1_name.clone());
        let f2_name = grouping.map_or_else(|| String::from("Factor B"), |g| g.factor_2_name.clone());
        let f3_name = grouped.row_factor_title.clone();
        let raw_f1 = grouping.map_or_else(|| [String::from("A1"), String::from("A2")], |g| g.factor_1_levels.clone()).to_vec();
        let raw_f2 = grouping.map_or_else(|| [String::from("B1"), String::from("B2")], |g| g.factor_2_levels.clone()).to_vec();
        let f3_levels = grouped_row_levels_for(grouped, &active_rows);

        let mut raw_obs = Vec::new();
        let mut obs_a = [false; 2];
        let mut obs_b = [false; 2];
        for (r_pos, &orig_r) in active_rows.iter().enumerate() {
            for (c_pos, &orig_c) in selected_cols.iter().enumerate() {
                let l1 = c_pos / 2;
                let l2 = c_pos % 2;
                for y in grouped.active_replicates(orig_r, orig_c) {
                    obs_a[l1] = true;
                    obs_b[l2] = true;
                    raw_obs.push((l1, l2, r_pos, y));
                }
            }
        }
        let (f1_levels, l1_remap) = compact_binary_levels(&raw_f1, &obs_a);
        let (f2_levels, l2_remap) = compact_binary_levels(&raw_f2, &obs_b);
        let active_a: Vec<usize> = (0..2).filter(|&i| obs_a[i]).collect();
        let active_b: Vec<usize> = (0..2).filter(|&i| obs_b[i]).collect();
        let obs = raw_obs.into_iter().map(|(l1, l2, r_pos, y)| (vec![l1_remap[l1], l2_remap[l2], r_pos], y)).collect();
        let data =
            FactorialObservations { factor_names: vec![f1_name, f2_name, f3_name], factor_levels: vec![f1_levels, f2_levels, f3_levels], rows: obs };
        let explicit_subsets = fac_spec.formula.as_ref().map(|f| resolve_factorial_formula_subsets(f, data.factor_names.len(), &[])).transpose()?;
        let (res, model) =
            fit_factorial_anova_with_model_and_subsets(&data, fac_spec.max_interaction_order.clamp_or_lo(1, 3), explicit_subsets, fac_spec.ss_type)?;
        let (excluded_cells, non_numeric_total, ignored_non_numeric) = scan_grouped_cells_audit(grouped, &selected_cols);
        let accounting = unpaired_observation_accounting(data.rows.len(), non_numeric_total, excluded_cells);
        return Ok(GroupedFactorialOutcome {
            result: res,
            observations: data,
            post_hoc: FactorialPostHocContext::Ols(model),
            aux_tabs: Vec::new(),
            estimator_note: Some(String::from("Estimator: Ordinary least-squares three-way factorial ANOVA.")),
            factor_source_indices: vec![Some(active_a), Some(active_b), Some(active_rows)],
            source_factor_radices: super::cells::grouped_cell_radices(grouped, true),
            accounting,
            ignored_non_numeric,
            sphericity_term_adjustments: None,
        });
    }

    let active_cols = active_grouped_cols(grouped, &selected_cols, &active_rows);
    if active_cols.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    if active_cols.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "factorial column levels", required: 2, actual: active_cols.len() });
    }

    // Repeated-measures 2-way path: classical split-plot / balanced RM ANOVA when every subject has
    // complete within-subject observations (including unequal between-subject group sizes in
    // split-plot designs), or REML mixed-effects on partial subjects, unstructured covariance, or
    // explicit REML mode.
    if fac_spec.repeated_measures != RepeatedMeasuresDesign::None {
        let active_subs = active_grouped_subs(grouped, &active_rows, &active_cols, n_subs);
        if active_subs.is_empty() {
            return Err(StatsError::EmptyInput);
        }
        let is_split_plot =
            matches!(fac_spec.repeated_measures, RepeatedMeasuresDesign::RowFactorMatched | RepeatedMeasuresDesign::ColumnFactorMatched);
        let (split_groups, has_missing_selected, observed_cells, total_cells) = if is_split_plot {
            let (groups, has_partial, obs_cnt, req_cnt) =
                extract_split_plot_groups(grouped, &active_rows, &active_cols, n_subs, fac_spec.repeated_measures);
            (Some(groups), has_partial, obs_cnt, req_cnt)
        } else {
            let (obs_cnt, tot_cnt) = count_rm_active_cells(grouped, &active_rows, &active_cols, &active_subs);
            (None, obs_cnt < tot_cnt, obs_cnt, tot_cnt)
        };
        if has_missing_selected
            && !fac_spec.fit_reml_on_missing
            && fac_spec.residual_covariance == ResidualCovariance::CompoundSymmetry
            && !fac_spec.mixed_effects_reml
        {
            return Err(StatsError::InsufficientSampleSize {
                context: "complete repeated-measures cells (fit_reml_on_missing is false)",
                required: total_cells,
                actual: observed_cells,
            });
        }
        if (has_missing_selected && fac_spec.fit_reml_on_missing)
            || fac_spec.residual_covariance != ResidualCovariance::CompoundSymmetry
            || fac_spec.mixed_effects_reml
        {
            let dropped_tp_labels = if fac_spec.residual_covariance != ResidualCovariance::CompoundSymmetry {
                match fac_spec.repeated_measures {
                    RepeatedMeasuresDesign::ColumnFactorMatched => {
                        selected_cols.iter().filter(|c| !active_cols.contains(c)).map(|&c| grouped.data_sets[c].title.clone()).collect()
                    }
                    RepeatedMeasuresDesign::RowFactorMatched => collect_dropped_row_tp_labels(grouped, &selected_cols, &active_rows),
                    _ => Vec::new(),
                }
            } else {
                Vec::new()
            };
            return run_rm_grouped_reml(
                grouped,
                out,
                &RmGroupedRemlCtx {
                    selected_cols: &selected_cols,
                    active_cols: &active_cols,
                    active_rows: &active_rows,
                    active_subs: &active_subs,
                    fac_spec,
                    has_missing: has_missing_selected,
                    dropped_tp_labels: &dropped_tp_labels,
                    p_fmt,
                    alpha,
                },
            );
        }

        let include_interaction = classical_rm_interaction_order(fac_spec, 2, &[])? >= 2;
        let matched_blocks = split_groups.as_ref().map_or(active_subs.len(), |grps| grps.iter().map(Vec::len).sum());
        let (rm_res, rm_post_hoc, obs) = if let Some(groups) = split_groups {
            let mut obs = Vec::new();
            for (g_pos, grp) in groups.iter().enumerate() {
                for subj in grp {
                    for (w_pos, &v) in subj.iter().enumerate() {
                        let cell = if fac_spec.repeated_measures == RepeatedMeasuresDesign::RowFactorMatched {
                            vec![w_pos, g_pos]
                        } else {
                            vec![g_pos, w_pos]
                        };
                        obs.push((cell, v));
                    }
                }
            }
            let (rm_res, rm_post_hoc) = fit_rm_two_way_split_plot_with_posthoc(
                &groups,
                [grouped.row_factor_title.as_str(), grouped.column_factor_title.as_str()],
                fac_spec.repeated_measures,
                fac_spec.ss_type,
                include_interaction,
                fac_spec.sphericity_correction,
            )?;
            (rm_res, rm_post_hoc, obs)
        } else {
            let n_eff_rows = active_rows.len();
            let n_eff_cols = active_cols.len();
            let n_eff_subs = active_subs.len();
            let mut subject_data = vec![vec![vec![0.0_f64; n_eff_cols]; n_eff_rows]; n_eff_subs];
            let mut obs = Vec::with_capacity(n_eff_subs * n_eff_rows * n_eff_cols);
            for (&orig_s, subj) in active_subs.iter().zip(subject_data.iter_mut()) {
                for (&orig_r, (r_pos, row_vec)) in active_rows.iter().zip(subj.iter_mut().enumerate()) {
                    for (&orig_c, (c_pos, slot)) in active_cols.iter().zip(row_vec.iter_mut().enumerate()) {
                        let Some(v) = grouped.observation(orig_r, orig_c, orig_s).and_then(|cell| cell.active_number()) else {
                            return Err(StatsError::InsufficientSampleSize {
                                context: "complete repeated-measures cells (fit_reml_on_missing is false)",
                                required: total_cells,
                                actual: observed_cells,
                            });
                        };
                        *slot = v;
                        obs.push((vec![r_pos, c_pos], v));
                    }
                }
            }
            let (rm_res, rm_post_hoc) = fit_rm_two_way_anova_with_posthoc(
                &subject_data,
                &grouped.row_factor_title,
                &grouped.column_factor_title,
                fac_spec.repeated_measures,
                fac_spec.sphericity_correction,
                include_interaction,
            )?;
            (rm_res, rm_post_hoc, obs)
        };
        let sph_tab = push_rm_sphericity_outputs(out, &grouped.row_factor_title, &grouped.column_factor_title, &rm_res, p_fmt, alpha)?;
        let corr_lbl = match fac_spec.sphericity_correction {
            RmSphericityCorrection::None => "uncorrected",
            RmSphericityCorrection::GreenhouseGeisser => "Greenhouse-Geisser corrected",
            RmSphericityCorrection::HuynhFeldt => "Huynh-Feldt corrected",
        };
        let (estimator_desc, estimator_expl) = if rm_res.anova.unbalanced {
            (
                format!("Classical split-plot repeated-measures ANOVA (OLS, {corr_lbl})"),
                format!(
                    "All subjects have complete within-subject observations with unequal between-subject group sizes; fitted classical split-plot repeated-measures ANOVA ({corr_lbl})."
                ),
            )
        } else {
            (
                format!("Classical balanced repeated-measures ANOVA (OLS, {corr_lbl})"),
                format!("All active repeated-measures cells are complete; fitted classical balanced repeated-measures ANOVA ({corr_lbl})."),
            )
        };
        out.checklist.push(checklist_item("Repeated-measures estimator", ChecklistStatus::Info, Some(estimator_desc.clone()), estimator_expl));
        let data = FactorialObservations {
            factor_names: vec![grouped.row_factor_title.clone(), grouped.column_factor_title.clone()],
            factor_levels: vec![
                grouped_row_levels_for(grouped, &active_rows),
                active_cols.iter().map(|&c| grouped.data_sets[c].title.clone()).collect(),
            ],
            rows: obs,
        };
        let (excluded_cells, non_numeric_total, ignored_non_numeric) = scan_grouped_cells_audit(grouped, &selected_cols);
        let accounting = ObservationAccounting {
            ignored_non_numeric_cells: non_numeric_total,
            excluded_cells,
            ..ObservationAccounting::new(ObservationAccountingKind::ListwiseAnova, matched_blocks)
        };
        let sphericity_term_adjustments = term_sphericity_adjustments_two_way(&rm_res, fac_spec.sphericity_correction);
        return Ok(GroupedFactorialOutcome {
            result: rm_res.anova,
            observations: data,
            post_hoc: FactorialPostHocContext::RmBalanced(rm_post_hoc),
            aux_tabs: sph_tab.into_iter().collect(),
            estimator_note: Some(format!("Estimator: {estimator_desc}.")),
            factor_source_indices: vec![Some(active_rows), Some(active_cols)],
            source_factor_radices: super::cells::grouped_cell_radices(grouped, false),
            accounting,
            ignored_non_numeric,
            sphericity_term_adjustments,
        });
    }

    // Standard Two-Way ANOVA (Row Factor x Column Factor).
    let row_levels = grouped_row_levels_for(grouped, &active_rows);
    let col_levels: Vec<String> = active_cols.iter().map(|&c| grouped.data_sets[c].title.clone()).collect();
    let mut obs = Vec::new();
    for (r_pos, &orig_r) in active_rows.iter().enumerate() {
        for (c_pos, &orig_c) in active_cols.iter().enumerate() {
            for y in grouped.active_replicates(orig_r, orig_c) {
                obs.push((vec![r_pos, c_pos], y));
            }
        }
    }
    let data = FactorialObservations {
        factor_names: vec![grouped.row_factor_title.clone(), grouped.column_factor_title.clone()],
        factor_levels: vec![row_levels, col_levels],
        rows: obs,
    };
    let explicit_subsets = fac_spec.formula.as_ref().map(|f| resolve_factorial_formula_subsets(f, data.factor_names.len(), &[])).transpose()?;
    let (res, model) =
        fit_factorial_anova_with_model_and_subsets(&data, fac_spec.max_interaction_order.clamp_or_lo(1, 2), explicit_subsets, fac_spec.ss_type)?;
    let (excluded_cells, non_numeric_total, ignored_non_numeric) = scan_grouped_cells_audit(grouped, &selected_cols);
    let accounting = unpaired_observation_accounting(data.rows.len(), non_numeric_total, excluded_cells);
    Ok(GroupedFactorialOutcome {
        result: res,
        observations: data,
        post_hoc: FactorialPostHocContext::Ols(model),
        aux_tabs: Vec::new(),
        estimator_note: Some(String::from("Estimator: Ordinary least-squares two-way factorial ANOVA.")),
        factor_source_indices: vec![Some(active_rows), Some(active_cols)],
        source_factor_radices: super::cells::grouped_cell_radices(grouped, false),
        accounting,
        ignored_non_numeric,
        sphericity_term_adjustments: None,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::{build_rm_sphericity_tab, push_rm_three_way_sphericity_outputs};
    use crate::results::{
        FactorialAnovaResult, FactorialAnovaTerm, RmSphericityCorrection, RmThreeWayAnovaResult, RmTwoWayAnovaResult, RmTwoWaySphericities,
        SphericityResult,
    };
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, FactorialAnovaSpec, PValueFormat, RepeatedMeasuresDesign, ResultCell, ResultSheet, SheetId, SumOfSquaresType,
    };

    fn sample_sphericity() -> SphericityResult {
        SphericityResult { mauchly_w: 0.72, mauchly_chi2: 3.1, mauchly_df: 2.0, mauchly_p: 0.21, greenhouse_geisser_eps: 0.78, huynh_feldt_eps: 0.89 }
    }

    fn undefined_term(name: &str) -> FactorialAnovaTerm {
        FactorialAnovaTerm {
            name: name.to_owned(),
            ss: 0.0,
            df: 2.0,
            ms: 0.0,
            f_statistic: None,
            p_value: None,
            den_df: Some(0.0),
            partial_eta_squared: None,
            partial_eta_squared_ci: None,
            eta_squared: None,
        }
    }

    #[test]
    fn rm_sphericity_tabs_emit_empty_gg_hf_p_when_f_statistic_is_none() {
        let sph = sample_sphericity();
        let rm2 = RmTwoWayAnovaResult {
            anova: FactorialAnovaResult {
                terms: vec![undefined_term("Row"), undefined_term("Col"), undefined_term("Row × Col")],
                ss_residual: 0.0,
                df_residual: 0.0,
                ms_residual: 0.0,
                error_strata: Vec::new(),
                ss_total: 0.0,
                df_total: 10.0,
                total_n: 11,
                unbalanced: false,
                ss_type: SumOfSquaresType::TypeIII,
            },
            design: RepeatedMeasuresDesign::ColumnFactorMatched,
            sphericities: RmTwoWaySphericities { row: None, column: Some(sph.clone()), interaction: None },
            correction: RmSphericityCorrection::GreenhouseGeisser,
            term_error_dfs: [4.0, 0.0, 0.0],
        };
        let tab2 = build_rm_sphericity_tab("Row", "Col", &rm2, PValueFormat::default(), 0.05).unwrap().expect("rm2 sphericity tab");
        assert_eq!(tab2.rows.len(), 2);
        for row in &tab2.rows {
            assert_eq!(row[6], ResultCell::Empty, "G-G P must be Empty when F is None, got {:?}", row[6]);
            assert_eq!(row[7], ResultCell::Empty, "H-F P must be Empty when F is None, got {:?}", row[7]);
        }

        let rm3 = RmThreeWayAnovaResult {
            anova: FactorialAnovaResult {
                terms: vec![undefined_term("A"), undefined_term("B")],
                ss_residual: 0.0,
                df_residual: 0.0,
                ms_residual: 0.0,
                error_strata: Vec::new(),
                ss_total: 0.0,
                df_total: 10.0,
                total_n: 11,
                unbalanced: false,
                ss_type: SumOfSquaresType::TypeIII,
            },
            rm_factors: [true, false, false],
            correction: RmSphericityCorrection::GreenhouseGeisser,
            term_error_dfs: vec![0.0, 4.0],
            term_error_ss: vec![0.0, 1.0],
            term_sphericities: vec![Some(sph), None],
        };
        let spec = AnalysisSpec::new(SheetId::new("r"), SheetId::new("d"), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).unwrap();
        let mut out = ResultSheet::new(spec).unwrap();
        let tab3 = push_rm_three_way_sphericity_outputs(&mut out, &rm3, PValueFormat::default(), 0.05).unwrap().expect("rm3 sphericity tab");
        assert_eq!(tab3.rows.len(), 1);
        assert_eq!(tab3.rows[0][6], ResultCell::Empty, "3-way G-G P must be Empty when F is None");
        assert_eq!(tab3.rows[0][7], ResultCell::Empty, "3-way H-F P must be Empty when F is None");
    }
}

use std::collections::BTreeSet;

use curvebook_doc::{
    ChecklistStatus, DataSheet, MixedModelDfMethod, MultiplicityMethod, ObservationAccounting, ObservationAccountingKind, OneWayAnovaSpec,
    OneWayMethod, PValueFormat, ResidualCovariance, ResultCell, ResultSheet, ResultTabKind, TableArchetype,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::f_sf;
use curvebook_math::sum::SummaryMoments;

use super::multiplicity::{
    append_friedman_multiplicity, append_group_normality_checklist, append_rm_non_sphericity_family_multiplicity,
    append_rm_paired_contrast_multiplicity, append_rm_subject_linear_trend, validate_rm_parametric_multiplicity,
};
use super::reml_emit::{
    RemlEffectDesign, RemlFitDesignRef, build_reml_effect_design, emit_ar1_rm_reml, emit_random_intercept_reml, emit_unstructured_rm_reml,
};
use super::tabs::{
    OneWayErrorTerms, append_one_way_multiplicity, augment_pairwise_tabs_with_lognormal_ratios, build_lognormal_group_summary_tab,
    spec_selected_from_sheet,
};
use super::{RmOneWayScan, scan_rm_one_way_column_table};
use crate::anova::factorial::build_xtx_pinv_and_proj;
use crate::anova::nonparametric::friedman_test;
use crate::anova::one_way::rm_one_way_anova;
use crate::anova::posthoc::{
    ContrastFamilyEval, RemlContrastModel, collect_factor_pairs, compare_contrast_family, factorial_design_vector,
    push_pairwise_outputs_with_footnote,
};
use crate::common::{
    TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote, append_small_sample_note,
    append_uncheckable_assumptions, checklist_item, count_cell, num_cell, opt_num_cell, p_cell_at_alpha, push_scalar, sanitize_result_sheet_floats,
    try_resolve_selected_indices,
};
use crate::error::StatsError;
use crate::multiplicity::GroupComparisonInput;

pub(in crate::anova) fn run_rm_one_way_reml(
    col_tab: &curvebook_doc::ColumnTable,
    out: &mut ResultSheet,
    indices: &[usize],
    scan: &RmOneWayScan,
    anova_spec: &OneWayAnovaSpec,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> Result<ResultSheet, StatsError> {
    let k = indices.len();
    if k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "repeated-measures groups", required: 2, actual: k });
    }
    if scan.y_vec.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    if let Some((empty_pos, _)) = scan.cond_counts.iter().enumerate().find(|(_, count)| **count == 0) {
        let _ = empty_pos;
        return Err(StatsError::EmptyInput);
    }
    let n_obs = scan.y_vec.len();
    if anova_spec.residual_covariance == ResidualCovariance::CompoundSymmetry && n_obs <= k {
        return Err(StatsError::InsufficientSampleSize { context: "RM REML observations", required: k + 1, actual: n_obs });
    }

    let cond_labels: Vec<String> = indices.iter().map(|&c| col_tab.data_sets[c].title.clone()).collect();
    let factor_names = vec![String::from("Treatment (between columns)")];
    let factor_levels = vec![cond_labels.clone()];
    let obs_cells: Vec<Vec<usize>> = scan.cond_ids.iter().map(|&c| vec![c]).collect();
    let RemlEffectDesign { x_mat, subsets, factor_basis, terms: term_ranges, observed_cells } =
        build_reml_effect_design(&obs_cells, &factor_names, &factor_levels, 1)?;
    let term_slices: Vec<(&str, usize, usize)> = term_ranges.iter().map(|(n, s, l)| (n.as_str(), *s, *l)).collect();

    let reml_design = RemlFitDesignRef {
        x_mat: &x_mat,
        y_vec: &scan.y_vec,
        cluster_ids: &scan.subj_ids,
        term_slices: &term_slices,
        df_method: anova_spec.df_method,
    };
    let (fixed_terms, sigma2_e, df_resid, reml_core, model_desc) = match anova_spec.residual_covariance {
        ResidualCovariance::Unstructured => {
            let (terms, ms_e, df_r, core) = emit_unstructured_rm_reml(out, &reml_design, &scan.cond_ids, &cond_labels)?;
            (terms, ms_e, df_r, core, "unstructured repeated-measures residual covariance")
        }
        ResidualCovariance::Ar1 => {
            let (terms, ms_e, df_r, core) = emit_ar1_rm_reml(out, &reml_design, &scan.cond_ids, &cond_labels)?;
            (terms, ms_e, df_r, core, "first-order autoregressive AR(1) repeated-measures residual covariance")
        }
        ResidualCovariance::CompoundSymmetry => {
            let (terms, ms_e, _, _, core) = emit_random_intercept_reml(out, &reml_design, p_fmt, confidence.alpha())?;
            (terms, ms_e, (n_obs - k) as f64, core, "random-intercept compound-symmetry REML")
        }
    };

    let trt_term = fixed_terms.first().ok_or(StatsError::EmptyInput)?;
    let denom_df = match anova_spec.df_method {
        MixedModelDfMethod::KenwardRoger => scalar_value_or_fallback(&out.scalars, "Treatment (between columns): Kenward-Roger df", df_resid),
        MixedModelDfMethod::Satterthwaite => scalar_value_or_fallback(&out.scalars, "Treatment (between columns): Satterthwaite df", df_resid),
    };
    let f_trt = trt_term.f_statistic.unwrap_or(0.0);
    let p_trt = trt_term.p_value.unwrap_or(1.0);
    push_scalar(out, "F (treatment)", None, f_trt);
    push_scalar(out, "P value", None, p_trt);
    push_scalar(out, "Denominator df", None, denom_df);
    if let Some(pe) = trt_term.partial_eta_squared {
        push_scalar(out, "Partial eta squared", None, pe);
    }

    let mut headers = vec!["SS", "df", "MS", "F", "P value", "Denom df"];
    if anova_spec.compute_effect_sizes {
        headers.push("Partial eta squared");
    }
    let ss_res = sigma2_e * denom_df;
    let mut row_trt = vec![
        num_cell(trt_term.ss),
        num_cell(trt_term.df),
        num_cell(trt_term.ms),
        num_cell(f_trt),
        p_cell_at_alpha(p_trt, p_fmt, confidence.alpha()),
        num_cell(denom_df),
    ];
    let mut row_res = vec![num_cell(ss_res), num_cell(denom_df), num_cell(sigma2_e), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty];
    if anova_spec.compute_effect_sizes {
        row_trt.push(opt_num_cell(trt_term.partial_eta_squared));
        row_res.push(ResultCell::Empty);
    }
    let is_lognormal = matches!(anova_spec.method, OneWayMethod::LognormalRepeatedMeasures { .. });
    let gg_not_applied_under_cs = matches!(
        anova_spec.method,
        OneWayMethod::RepeatedMeasures { geisser_greenhouse: true } | OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: true }
    ) && anova_spec.residual_covariance == ResidualCovariance::CompoundSymmetry;
    let rm_title = if is_lognormal { "Lognormal RM one-way ANOVA (Mixed-effects REML)" } else { "RM one-way ANOVA (Mixed-effects REML)" };
    let mut rm_tab = TabBuilder::new("rm-one-way-anova", rm_title, ResultTabKind::AnovaTable)
        .headers(headers)
        .row("Treatment (between columns)", row_trt)
        .row("Residual (REML)", row_res);
    if is_lognormal {
        rm_tab.push_footnote(
            "Lognormal RM mixed-effects REML evaluated on ln(Y); pairwise contrasts are back-transformed to geometric mean ratios (A / B).",
        );
    }
    if gg_not_applied_under_cs {
        rm_tab.push_footnote(
            "Warning: Geisser-Greenhouse non-sphericity adjustment was not applied under CompoundSymmetry REML (which assumes equal within-subject variance and correlation); Unstructured residual covariance models arbitrary within-subject covariances without assuming sphericity.",
        );
    }
    out.tabs.push(rm_tab.build());
    if is_lognormal {
        let mut cond_inputs = Vec::with_capacity(k);
        for (pos, &col_idx) in indices.iter().enumerate() {
            let vals: Vec<f64> = scan.y_vec.iter().zip(scan.cond_ids.iter()).filter(|&(_, &c)| c == pos).map(|(&y, _)| y).collect();
            if let Ok(m) = SummaryMoments::from_slice(&vals) {
                cond_inputs.push(GroupComparisonInput {
                    index: col_idx,
                    label: col_tab.data_sets[col_idx].title.clone(),
                    n: vals.len() as f64,
                    mean: m.mean,
                    sd: m.sample_sd().unwrap_or(0.0),
                });
            }
        }
        if !cond_inputs.is_empty() {
            out.tabs.push(build_lognormal_group_summary_tab("condition-geometric-means", "Condition geometric means", &cond_inputs));
        }
    }

    let (_, row_proj) = build_xtx_pinv_and_proj(&x_mat)?;
    let reml_model = RemlContrastModel {
        factor_levels: vec![k],
        factor_basis,
        subsets,
        total_cols: x_mat.ncols(),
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

    validate_rm_parametric_multiplicity(anova_spec.multiplicity.method)?;
    let family = crate::multiplicity::validate_multiplicity_family_spec(&anova_spec.multiplicity)?;
    if anova_spec.multiplicity.method != MultiplicityMethod::None {
        if anova_spec.multiplicity.method == MultiplicityMethod::LinearTrend {
            let kf = k as f64;
            let weights: Vec<f64> = (0..k).map(|j| (j as f64) - 0.5 * (kf - 1.0)).collect();
            let pos_sum: f64 = weights.iter().filter(|&&w| w > 0.0).sum();
            let mut wa = vec![0.0_f64; x_mat.ncols()];
            let mut wb = vec![0.0_f64; x_mat.ncols()];
            for (j, &w) in weights.iter().enumerate() {
                let dv = factorial_design_vector(reml_model.total_cols, &reml_model.subsets, &reml_model.factor_basis, &[j]);
                let scale = w.abs() / pos_sum.max(1.0);
                let dst = if w >= 0.0 { &mut wa } else { &mut wb };
                for (d, &v) in dst.iter_mut().zip(dv.iter()) {
                    *d += scale * v;
                }
            }
            if let Some(est) = reml_model.eval_weight_vecs(&wa, &wb)? {
                let (f_tr, p_tr) = if est.se > 0.0 {
                    let f = (est.diff / est.se).powi(2);
                    (f, f_sf(f, 1.0, est.df)?)
                } else if est.diff != 0.0 {
                    (f64::INFINITY, 0.0)
                } else {
                    (0.0, 1.0)
                };
                push_scalar(out, "Linear trend F", None, f_tr);
                push_scalar(out, "Linear trend P", None, p_tr);
                out.tabs.push(
                    TabBuilder::new("linear-trend", "Test for linear trend", ResultTabKind::MultipleComparisons)
                        .headers(["Contrast", "SE", "F", "P value"])
                        .row("Linear trend", [num_cell(est.diff), num_cell(est.se), num_cell(f_tr), p_cell_at_alpha(p_tr, p_fmt, confidence.alpha())])
                        .build(),
                );
            }
        } else {
            let mut mapped_mult = anova_spec.multiplicity.clone();
            match family {
                crate::multiplicity::MultiplicityFamilySelection::AllPairs => {}
                crate::multiplicity::MultiplicityFamilySelection::ControlVsAll(control_column) => {
                    let ctrl_pos = indices
                        .iter()
                        .position(|&c| c == control_column)
                        .ok_or(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })?;
                    mapped_mult = mapped_mult.with_control_column(ctrl_pos);
                }
                crate::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
                    let remapped = crate::multiplicity::resolve_selected_pair_positions(pairs, |c| indices.iter().position(|&idx| idx == c))?;
                    mapped_mult = mapped_mult.with_selected_pairs(remapped);
                }
            }
            let pairs = collect_factor_pairs(k, &mapped_mult, |i, j| reml_model.eval_marginal_pair(0, i, j))?;
            if !pairs.is_empty() {
                let numbered_levels: Vec<(usize, String)> = indices.iter().zip(cond_labels.iter()).map(|(&c, l)| (c, l.clone())).collect();
                let mut level_means = Vec::with_capacity(k);
                for lvl in 0..k {
                    level_means.push(reml_model.level_mean_estimate(0, lvl)?);
                }
                let (details, fam_note) = compare_contrast_family(ContrastFamilyEval {
                    levels: &numbered_levels,
                    level_means: &level_means,
                    mult_spec: &mapped_mult,
                    confidence,
                    n_slices: 1,
                    pairs,
                })?;
                push_pairwise_outputs_with_footnote(out, &details, "multiple-comparisons", "Multiple comparisons", p_fmt, confidence, fam_note);
                if is_lognormal {
                    augment_pairwise_tabs_with_lognormal_ratios(out, confidence);
                }
            }
        }
    }

    let n_subjects = scan.subj_ids.iter().copied().collect::<BTreeSet<_>>().len();
    let df_lbl = match anova_spec.df_method {
        MixedModelDfMethod::KenwardRoger => "Kenward-Roger",
        MixedModelDfMethod::Satterthwaite => "Satterthwaite",
    };
    out.checklist.push(checklist_item(
        "Mixed-effects REML (repeated measures)",
        ChecklistStatus::Info,
        Some(format!(
            "{} subjects, {} observations, {} incomplete block(s), {} df = {:.2}",
            n_subjects, n_obs, scan.incomplete_rows, df_lbl, denom_df
        )),
        format!("Fitted mixed-effects REML ({model_desc}) with {df_lbl} degrees of freedom across all available repeated measurements without listwise deletion."),
    ));
    if gg_not_applied_under_cs {
        out.checklist.push(checklist_item(
            "Geisser-Greenhouse sphericity adjustment",
            ChecklistStatus::Warn,
            Some(String::from("CompoundSymmetry REML (sphericity assumed)")),
            "Geisser-Greenhouse non-sphericity adjustment was not applied under CompoundSymmetry REML because missing data or mixed-effects mode engaged a compound-symmetry covariance structure; Unstructured residual covariance models arbitrary within-subject covariances without assuming sphericity.",
        ));
    }
    out.observation_accounting = Some(ObservationAccounting {
        omitted_excluded: scan.excluded_cells,
        omitted_non_numeric: scan.non_numeric_cells,
        omitted_missing: scan.empty_cells_in_active_rows,
        ignored_non_numeric_cells: scan.non_numeric_cells,
        excluded_cells: scan.excluded_cells,
        ..ObservationAccounting::new(ObservationAccountingKind::MixedEffectsAnova, n_obs)
    });
    if scan.non_numeric_cells > 0 {
        append_ignored_text_checklist_and_footnote(
            out,
            "Repeated-measures one-way ANOVA",
            &[(String::from("Selected columns"), scan.non_numeric_cells)],
        );
    }
    append_small_sample_note(&mut out.checklist, &[scan.blocks.len()], "subjects");
    append_uncheckable_assumptions(&mut out.checklist, None);
    sanitize_result_sheet_floats(out)?;
    Ok(out.clone())
}

pub(in crate::anova) fn scalar_value_or_fallback(scalars: &[curvebook_doc::ResultScalarEntry], key: &str, fallback: f64) -> f64 {
    scalars.iter().find(|s| s.key == key).map_or(fallback, |s| s.value)
}

pub(in crate::anova) fn run_rm_one_way_anova_sheet(
    sheet: &DataSheet,
    out: &mut ResultSheet,
    anova_spec: &OneWayAnovaSpec,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> Result<ResultSheet, StatsError> {
    let TableArchetype::Column(col_tab) = &sheet.archetype else {
        return Err(StatsError::IncompatibleTable { analysis: "RM one-way ANOVA", actual: sheet.archetype.kind() });
    };
    if col_tab.subcolumn_mode.is_pre_summarized() {
        return Err(StatsError::RequiresRawReplicates);
    }
    let indices = try_resolve_selected_indices(&spec_selected_from_sheet(out), col_tab.data_sets.len())?;
    let mut scan = scan_rm_one_way_column_table(col_tab, &indices);
    let is_lognormal = matches!(anova_spec.method, OneWayMethod::LognormalRepeatedMeasures { .. });
    if is_lognormal {
        if let Some(&bad) = scan.y_vec.iter().find(|&&v| !v.is_finite() || v <= 0.0) {
            return Err(StatsError::InvalidParameter { name: "lognormal_x", value: bad });
        }
        for v in &mut scan.y_vec {
            *v = v.ln();
        }
        for row in &mut scan.blocks {
            for v in row {
                *v = v.ln();
            }
        }
    }

    if matches!(anova_spec.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. }) {
        validate_rm_parametric_multiplicity(anova_spec.multiplicity.method)?;
        let _ = crate::multiplicity::validate_multiplicity_family_spec(&anova_spec.multiplicity)?;
        if scan.y_vec.is_empty() {
            return Err(StatsError::EmptyInput);
        }
        if scan.incomplete_rows > 0 || anova_spec.mixed_effects_reml || anova_spec.residual_covariance != ResidualCovariance::CompoundSymmetry {
            return run_rm_one_way_reml(col_tab, out, &indices, &scan, anova_spec, confidence, p_fmt);
        }
    }

    if scan.blocks.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let blocks = &scan.blocks;

    let rm_analysis_name = match anova_spec.method {
        OneWayMethod::RepeatedMeasures { .. } => "Repeated-measures one-way ANOVA",
        OneWayMethod::LognormalRepeatedMeasures { .. } => "Lognormal repeated-measures one-way ANOVA",
        OneWayMethod::Friedman => "Friedman test",
        _ => "Repeated-measures analysis",
    };

    match anova_spec.method {
        OneWayMethod::RepeatedMeasures { geisser_greenhouse } | OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse } => {
            let rm = rm_one_way_anova(blocks)?;
            let p_eff = if geisser_greenhouse { rm.p_greenhouse_geisser } else { rm.p_uncorrected };
            push_scalar(out, "F (treatment)", None, rm.f_treatment);
            push_scalar(out, "P value", None, p_eff);
            push_scalar(out, "Greenhouse-Geisser epsilon", None, rm.sphericity.greenhouse_geisser_eps);
            push_scalar(out, "Huynh-Feldt epsilon", None, rm.sphericity.huynh_feldt_eps);
            push_scalar(out, "Partial eta squared", None, rm.partial_eta_squared);

            let rm_title = if is_lognormal { "Lognormal RM one-way ANOVA" } else { "RM one-way ANOVA" };
            let mut rm_tab = TabBuilder::new("rm-one-way-anova", rm_title, ResultTabKind::AnovaTable)
                .headers(["SS", "df", "MS", "F", "P value", "G-G P", "H-F P"])
                .row(
                    "Treatment (between columns)",
                    [
                        num_cell(rm.ss_treatment),
                        num_cell(rm.df_treatment),
                        num_cell(rm.ms_treatment),
                        num_cell(rm.f_treatment),
                        p_cell_at_alpha(rm.p_uncorrected, p_fmt, confidence.alpha()),
                        p_cell_at_alpha(rm.p_greenhouse_geisser, p_fmt, confidence.alpha()),
                        p_cell_at_alpha(rm.p_huynh_feldt, p_fmt, confidence.alpha()),
                    ],
                )
                .row(
                    "Individual (subjects)",
                    [
                        num_cell(rm.ss_subjects),
                        num_cell(rm.df_subjects),
                        num_cell(rm.ms_subjects),
                        num_cell(rm.f_subjects),
                        p_cell_at_alpha(rm.p_subjects, p_fmt, confidence.alpha()),
                        ResultCell::Empty,
                        ResultCell::Empty,
                    ],
                )
                .row(
                    "Residual (random)",
                    [
                        num_cell(rm.ss_residual),
                        num_cell(rm.df_residual),
                        num_cell(rm.ms_residual),
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Empty,
                    ],
                )
                .row(
                    "Total",
                    [
                        num_cell(rm.ss_total),
                        num_cell(rm.df_treatment + rm.df_subjects + rm.df_residual),
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Empty,
                    ],
                );
            if is_lognormal {
                rm_tab.push_footnote(
                    "Lognormal RM one-way ANOVA evaluated on natural-log-transformed strictly positive observations ln(Y); pairwise contrasts are back-transformed to geometric mean ratios (A / B).",
                );
            }
            out.tabs.push(rm_tab.build());

            // Group summaries from complete blocks for multiplicity.
            let mut inputs = Vec::with_capacity(indices.len());
            for (pos, &col_idx) in indices.iter().enumerate() {
                let col_vals: Vec<f64> = blocks.iter().map(|b| b[pos]).collect();
                let m = SummaryMoments::from_slice(&col_vals)?;
                inputs.push(GroupComparisonInput {
                    index: col_idx,
                    label: col_tab.data_sets[col_idx].title.clone(),
                    n: rm.n_subjects as f64,
                    mean: m.mean,
                    sd: m.sample_sd().unwrap_or(0.0),
                });
            }
            if is_lognormal {
                out.tabs.push(build_lognormal_group_summary_tab("condition-geometric-means", "Condition geometric means", &inputs));
            }
            if geisser_greenhouse && anova_spec.multiplicity.method != MultiplicityMethod::None {
                match anova_spec.multiplicity.method {
                    MultiplicityMethod::LinearTrend => {
                        append_rm_subject_linear_trend(out, blocks, rm.ss_total, p_fmt, confidence.alpha())?;
                    }
                    MultiplicityMethod::TukeyHsd
                    | MultiplicityMethod::Dunnett { .. }
                    | MultiplicityMethod::NewmanKeuls
                    | MultiplicityMethod::Duncan
                    | MultiplicityMethod::Scheffe => {
                        append_rm_non_sphericity_family_multiplicity(out, blocks, &inputs, &anova_spec.multiplicity, p_fmt, confidence)?;
                    }
                    _ => {
                        append_rm_paired_contrast_multiplicity(out, blocks, &inputs, &anova_spec.multiplicity, p_fmt, confidence)?;
                    }
                }
            } else {
                append_one_way_multiplicity(
                    out,
                    &inputs,
                    OneWayErrorTerms { ms_within: rm.ms_residual, df_within: rm.df_residual, ss_total: rm.ss_total },
                    &anova_spec.multiplicity,
                    p_fmt,
                    confidence,
                )?;
            }
            if is_lognormal {
                augment_pairwise_tabs_with_lognormal_ratios(out, confidence);
            }

            let sph_status = if rm.sphericity.greenhouse_geisser_eps < 0.75 { ChecklistStatus::Warn } else { ChecklistStatus::Info };
            let mauchly_p_lbl = if rm.sphericity.mauchly_p.is_finite() { format!("{:.4}", rm.sphericity.mauchly_p) } else { String::from("n/a") };
            out.checklist.push(checklist_item(
                "Sphericity (Mauchly / Greenhouse-Geisser)",
                sph_status,
                Some(format!(
                    "eps_GG = {:.4}, eps_HF = {:.4}, Mauchly P = {mauchly_p_lbl}",
                    rm.sphericity.greenhouse_geisser_eps, rm.sphericity.huynh_feldt_eps
                )),
                if geisser_greenhouse {
                    "Geisser-Greenhouse correction is applied to treatment degrees of freedom."
                } else {
                    "Greenhouse-Geisser epsilon < 0.75 indicates departure from covariance sphericity for unadjusted repeated-measures F degrees of freedom."
                },
            ));
            let condition_slices: Vec<Vec<f64>> = (0..indices.len()).map(|pos| blocks.iter().map(|b| b[pos]).collect()).collect();
            append_group_normality_checklist(
                &mut out.checklist,
                &condition_slices,
                confidence.alpha(),
                "Repeated-measures condition normality (Shapiro-Wilk)",
            );
        }
        OneWayMethod::Friedman => {
            let fr = friedman_test(blocks)?;
            push_scalar(out, "Friedman Q", None, fr.q_statistic);
            push_scalar(out, "P value", None, fr.p_value);
            push_scalar(out, "Kendall's W", None, fr.kendalls_w);
            out.tabs.push(
                TabBuilder::new("friedman", "Friedman test", ResultTabKind::AnovaTable)
                    .headers(["Friedman statistic Q", "df", "P value", "Kendall's W", "Blocks"])
                    .row(
                        "Friedman",
                        [
                            num_cell(fr.q_statistic),
                            num_cell(fr.df),
                            p_cell_at_alpha(fr.p_value, p_fmt, confidence.alpha()),
                            num_cell(fr.kendalls_w),
                            count_cell(fr.n_blocks),
                        ],
                    )
                    .build(),
            );
            append_friedman_multiplicity(out, col_tab, &indices, blocks, &anova_spec.multiplicity, p_fmt, confidence)?;
            out.checklist.push(checklist_item(
                "Matched nonparametric blocks",
                ChecklistStatus::Info,
                Some(format!("{} complete subject blocks, W = {:.3}", fr.n_blocks, fr.kendalls_w)),
                "Friedman ranks conditions within each matched subject block.",
            ));
        }
        _ => {}
    }
    out.observation_accounting = Some(ObservationAccounting {
        omitted_excluded: scan.omitted_excluded,
        omitted_non_numeric: scan.omitted_non_numeric,
        omitted_missing: scan.omitted_missing,
        ignored_non_numeric_cells: scan.non_numeric_cells,
        excluded_cells: scan.excluded_cells,
        ..ObservationAccounting::new(ObservationAccountingKind::ListwiseAnova, blocks.len())
    });
    append_listwise_filtered_checklist_and_footnote(out, rm_analysis_name, scan.incomplete_rows, blocks.len());
    if scan.non_numeric_cells > 0 {
        append_ignored_text_checklist_and_footnote(out, rm_analysis_name, &[(String::from("Selected columns"), scan.non_numeric_cells)]);
    }
    append_small_sample_note(&mut out.checklist, &[blocks.len()], "subjects");
    append_uncheckable_assumptions(&mut out.checklist, None);
    sanitize_result_sheet_floats(out)?;
    Ok(out.clone())
}

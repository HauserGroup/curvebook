use std::collections::BTreeSet;

use curvebook_doc::{
    ChecklistStatus, DataSheet, MixedModelDfMethod, MultiplicityMethod, ObservationAccounting, ObservationAccountingKind, OneWayAnovaSpec,
    OneWayMethod, PValueFormat, ResidualCovariance, ResultCell, ResultSheet, ResultTabKind, RmSphericityCorrection, TableArchetype,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{f_sf, student_t_two_sided_p};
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
use crate::effect_sizes::{CONSTANT_RESPONSE_NOTE, constant_response, settle_constant_rows};
use crate::factorial::build_xtx_pinv_and_proj;
use crate::nonparametric::friedman_test;
use crate::one_way::rm_one_way_anova_with_scale;
use crate::posthoc::{
    ContrastFamilyEval, RemlContrastModel, collect_factor_pairs, compare_contrast_family, factorial_design_vector,
    push_pairwise_outputs_with_footnote,
};
use crate::reml::reml_response;
use crate::run_blocked::{RunBlockInput, RunBlockedComparisonResult, RunBlockedContrast, run_blocked_comparison};
use curvebook_stats_core::common::{
    TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote, append_small_sample_note,
    append_uncheckable_assumptions, append_zero_variance_groups_warning, checklist_item, count_cell, detect_zero_variance_slices, finite_ci_cell,
    num_cell, opt_num_cell, p_cell_at_alpha, push_scalar, record_omitted_row_reason, sanitize_result_sheet_floats, t_crit_two_sided,
    try_resolve_selected_indices,
};
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::multiplicity::GroupComparisonInput;

fn maybe_push_condition_geometric_means(out: &mut ResultSheet, col_tab: &curvebook_doc::ColumnTable, indices: &[usize], scan: &RmOneWayScan) {
    let mut cond_inputs = Vec::with_capacity(indices.len());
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
        out.tabs.push(build_lognormal_group_summary_tab("condition-geometric-means", "Condition Geometric Means", &cond_inputs));
    }
}

pub(crate) fn run_rm_one_way_reml(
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
        let col_idx = indices.get(empty_pos).copied().unwrap_or(empty_pos);
        let level = col_tab
            .data_sets
            .get(col_idx)
            .map(|ds| ds.title.trim())
            .filter(|t| !t.is_empty())
            .map_or_else(|| format!("Column {}", col_idx + 1), str::to_owned);
        return Err(StatsError::ReferenceLevelWithoutData { level });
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
        build_reml_effect_design(&obs_cells, &factor_names, &factor_levels, 1, None)?;
    let term_slices: Vec<(&str, usize, usize)> = term_ranges.iter().map(|(n, s, l)| (n.as_str(), *s, *l)).collect();

    let constant = constant_response(&scan.y_vec);
    let y_fit = reml_response(&scan.y_vec, constant);
    let reml_design =
        RemlFitDesignRef { x_mat: &x_mat, y_vec: &y_fit, cluster_ids: &scan.subj_ids, term_slices: &term_slices, df_method: anova_spec.df_method };
    let (mut fixed_terms, sigma2_e, df_resid, mut reml_core, model_desc, is_non_reml_fallback) = match anova_spec.residual_covariance {
        ResidualCovariance::Unstructured => {
            let (terms, ms_e, df_r, core, non_reml) = emit_unstructured_rm_reml(out, &reml_design, &scan.cond_ids, &cond_labels)?;
            let desc = if non_reml {
                "regularized SPD shrinkage fallback (unstructured REML skipped)"
            } else {
                "unstructured repeated-measures residual covariance"
            };
            (terms, ms_e, df_r, core, desc, non_reml)
        }
        ResidualCovariance::Ar1 => {
            let (terms, ms_e, df_r, core) = emit_ar1_rm_reml(out, &reml_design, &scan.cond_ids, &cond_labels)?;
            (terms, ms_e, df_r, core, "first-order autoregressive AR(1) repeated-measures residual covariance", false)
        }
        ResidualCovariance::CompoundSymmetry => {
            let (terms, ms_e, _, _, core) = emit_random_intercept_reml(out, &reml_design, p_fmt, confidence.alpha())?;
            (terms, ms_e, (n_obs - k) as f64, core, "random-intercept compound-symmetry REML", false)
        }
    };

    if constant.is_some() {
        fixed_terms.iter_mut().for_each(|term| term.partial_eta_squared = None);
    }
    let trt_term = fixed_terms.first().ok_or(StatsError::EmptyInput)?;
    let denom_df = if is_non_reml_fallback {
        trt_term.den_df.unwrap_or(df_resid)
    } else {
        match anova_spec.df_method {
            MixedModelDfMethod::KenwardRoger => scalar_value_or_fallback(&out.scalars, "Treatment (between columns): Kenward-Roger df", df_resid),
            MixedModelDfMethod::Satterthwaite => scalar_value_or_fallback(&out.scalars, "Treatment (between columns): Satterthwaite df", df_resid),
        }
    };
    let is_lognormal = matches!(anova_spec.method, OneWayMethod::LognormalRepeatedMeasures { .. });
    let sph_corr = anova_spec.effective_sphericity_correction();
    let unapplied_sphericity_under_cs =
        (sph_corr != RmSphericityCorrection::None && anova_spec.residual_covariance == ResidualCovariance::CompoundSymmetry).then_some(sph_corr);
    emit_rm_one_way_reml_anova_summary(
        out,
        trt_term,
        RmOneWayRemlSummaryOpts {
            sigma2_e,
            denom_df,
            compute_effect_sizes: anova_spec.compute_effect_sizes,
            is_lognormal,
            is_non_reml_fallback,
            unapplied_sphericity_under_cs,
            confidence,
            p_fmt,
        },
    );
    if is_lognormal {
        maybe_push_condition_geometric_means(out, col_tab, indices, scan);
    }

    if let Some(level) = constant {
        reml_core.restore_intercept(level);
        if let Some(tab) = out.tabs.last_mut() {
            tab.footnotes.push(String::from(CONSTANT_RESPONSE_NOTE));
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
    let family = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(&anova_spec.multiplicity)?;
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
                    TabBuilder::new("linear-trend", "Test for Linear Trend", ResultTabKind::MultipleComparisons)
                        .headers(["Contrast", "SE", "F", "P value"])
                        .row("Linear trend", [num_cell(est.diff), num_cell(est.se), num_cell(f_tr), p_cell_at_alpha(p_tr, p_fmt, confidence.alpha())])
                        .build(),
                );
            }
        } else {
            let mut mapped_mult = anova_spec.multiplicity.clone();
            match family {
                curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => {}
                curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(control_column) => {
                    let ctrl_pos = indices
                        .iter()
                        .position(|&c| c == control_column)
                        .ok_or(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })?;
                    mapped_mult = mapped_mult.with_control_column(ctrl_pos);
                }
                curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
                    let remapped =
                        curvebook_stats_core::multiplicity::resolve_selected_pair_positions(pairs, |c| indices.iter().position(|&idx| idx == c))?;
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
                push_pairwise_outputs_with_footnote(out, &details, "multiple-comparisons", "Multiple Comparisons", p_fmt, confidence, fam_note);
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
    if is_non_reml_fallback {
        out.checklist.push(checklist_item(
            "Repeated-measures estimator",
            ChecklistStatus::Warn,
            Some(format!(
                "Regularized SPD shrinkage fallback ({} subjects, {} observations, {} incomplete block(s), fallback df = {:.2})",
                n_subjects, n_obs, scan.incomplete_rows, denom_df
            )),
            format!(
                "Unstructured REML was skipped ({model_desc}); used conservative between-subject denominator df = {denom_df:.2} across all available repeated measurements without listwise deletion."
            ),
        ));
    } else {
        out.checklist.push(checklist_item(
            "Mixed-effects REML (repeated measures)",
            ChecklistStatus::Info,
            Some(format!(
                "{} subjects, {} observations, {} incomplete block(s), {} df = {:.2}",
                n_subjects, n_obs, scan.incomplete_rows, df_lbl, denom_df
            )),
            format!("Fitted mixed-effects REML ({model_desc}) with {df_lbl} degrees of freedom across all available repeated measurements without listwise deletion."),
        ));
    }
    if let Some(corr) = unapplied_sphericity_under_cs {
        let corr_name = match corr {
            RmSphericityCorrection::HuynhFeldt => "Huynh-Feldt",
            RmSphericityCorrection::GreenhouseGeisser | RmSphericityCorrection::None => "Geisser-Greenhouse",
        };
        out.checklist.push(checklist_item(
            format!("{corr_name} sphericity adjustment"),
            ChecklistStatus::Warn,
            Some(String::from("CompoundSymmetry REML (sphericity assumed)")),
            format!(
                "{corr_name} non-sphericity adjustment was not applied under CompoundSymmetry REML because missing data or mixed-effects mode engaged a compound-symmetry covariance structure; Unstructured residual covariance models arbitrary within-subject covariances without assuming sphericity."
            ),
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
    let reml_cond_vals: Vec<Vec<f64>> = (0..k)
        .map(|c| scan.y_vec.iter().zip(&scan.cond_ids).filter(|&(_, &ci)| ci == c).map(|(&y, _)| if is_lognormal { y.exp() } else { y }).collect())
        .collect();
    crate::sheet::group_descriptives::append_rm_group_descriptives(out, col_tab, indices, None, is_lognormal);
    let zero_var_reml = detect_zero_variance_slices(cond_labels.iter().zip(reml_cond_vals.iter()).map(|(lbl, v)| (lbl.as_str(), v.as_slice())));
    append_zero_variance_groups_warning(&mut out.checklist, &zero_var_reml);
    append_small_sample_note(&mut out.checklist, &[n_subjects], "subjects");
    append_uncheckable_assumptions(&mut out.checklist, None);
    sanitize_result_sheet_floats(out)?;
    Ok(out.clone())
}

pub(crate) fn scalar_value_or_fallback(scalars: &[curvebook_doc::ResultScalarEntry], key: &str, fallback: f64) -> f64 {
    scalars.iter().find(|s| s.key == key).map_or(fallback, |s| s.value)
}

/// Whether a data set has at least one number that is not excluded.
pub(crate) fn data_set_has_value(data_set: &curvebook_doc::DataSetColumn) -> bool {
    data_set.cells.iter().flatten().any(|cell| cell.active_number().is_some())
}

pub(crate) fn run_rm_one_way_anova_sheet(
    sheet: &DataSheet,
    out: &mut ResultSheet,
    anova_spec: &OneWayAnovaSpec,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> Result<ResultSheet, StatsError> {
    let col_tab = match &sheet.archetype {
        TableArchetype::Column(col_tab) => col_tab,
        TableArchetype::Grouped(grouped) if matches!(anova_spec.method, OneWayMethod::RepeatedMeasures { .. }) => {
            return run_grouped_run_blocked_anova_sheet(grouped, out, anova_spec, confidence, p_fmt);
        }
        _ => return Err(StatsError::IncompatibleTable { analysis: "RM one-way ANOVA", actual: sheet.archetype.kind() }),
    };
    if col_tab.subcolumn_mode.is_pre_summarized() {
        return Err(StatsError::RequiresRawReplicates);
    }
    let selected = spec_selected_from_sheet(out);
    let mut indices = try_resolve_selected_indices(&selected, col_tab.data_sets.len())?;
    if selected.is_empty() {
        // As in ordinary one-way ANOVA, analysing every data set skips those without a value.
        indices.retain(|&c| data_set_has_value(&col_tab.data_sets[c]));
    }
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
        let _ = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(&anova_spec.multiplicity)?;
        if scan.y_vec.is_empty() {
            return Err(StatsError::EmptyInput);
        }
        settle_constant_rows(&mut scan.blocks);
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
        OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } => {
            let (rm, rm_scale) = rm_one_way_anova_with_scale(blocks)?;
            let sph_corr = anova_spec.effective_sphericity_correction();
            check_rm_ss_overflow(&rm, sph_corr, "rm_anova_ss_overflow")?;
            let p_eff = match sph_corr {
                RmSphericityCorrection::None => rm.p_uncorrected,
                RmSphericityCorrection::GreenhouseGeisser => rm.p_greenhouse_geisser,
                RmSphericityCorrection::HuynhFeldt => rm.p_huynh_feldt,
            };
            push_scalar(out, "F (treatment)", None, rm.f_treatment);
            push_scalar(out, "P value", None, p_eff);
            push_scalar(out, "Greenhouse-Geisser epsilon", None, rm.sphericity.greenhouse_geisser_eps);
            push_scalar(out, "Huynh-Feldt epsilon", None, rm.sphericity.huynh_feldt_eps);
            push_scalar(out, "Partial eta squared", None, rm.partial_eta_squared);

            let rm_title = if is_lognormal { "Lognormal RM One-Way ANOVA" } else { "RM One-Way ANOVA" };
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
            push_rm_table_footnotes(&mut rm_tab, sph_corr, &rm);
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
                out.tabs.push(build_lognormal_group_summary_tab("condition-geometric-means", "Condition Geometric Means", &inputs));
            }
            if anova_spec.multiplicity.method == MultiplicityMethod::None {
                // CB-1422: `None` computes no pairwise contrasts, matching the REML, Welch and
                // factorial paths and the methods text.
                let _ = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(&anova_spec.multiplicity)?;
            } else if sph_corr != RmSphericityCorrection::None {
                match anova_spec.multiplicity.method {
                    MultiplicityMethod::LinearTrend => {
                        append_rm_subject_linear_trend(out, blocks, rm_scale.ss_total_scaled, rm_scale.exp, p_fmt, confidence.alpha())?;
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
                    OneWayErrorTerms {
                        ms_within: rm.ms_residual,
                        df_within: rm.df_residual,
                        ss_total: rm.ss_total,
                        mse_scaled: rm_scale.mse_scaled,
                        ss_total_scaled: rm_scale.ss_total_scaled,
                        scale_exp: rm_scale.exp,
                    },
                    &anova_spec.multiplicity,
                    p_fmt,
                    confidence,
                )?;
            }
            if is_lognormal {
                augment_pairwise_tabs_with_lognormal_ratios(out, confidence);
            }

            let sph_status = if rm.sphericity.greenhouse_geisser_eps < 0.75 { ChecklistStatus::Warn } else { ChecklistStatus::Info };
            let mauchly_clause = crate::format_mauchly_p_clause("Mauchly P", rm.sphericity.mauchly_p, false);
            let sph_explanation = match sph_corr {
                RmSphericityCorrection::GreenhouseGeisser => {
                    "Geisser-Greenhouse correction (epsilon_GG) is applied to treatment and residual degrees of freedom."
                }
                RmSphericityCorrection::HuynhFeldt => {
                    "Huynh-Feldt (1976) correction (epsilon_HF) is applied to treatment and residual degrees of freedom."
                }
                RmSphericityCorrection::None => {
                    "Greenhouse-Geisser epsilon < 0.75 indicates departure from covariance sphericity for unadjusted repeated-measures F degrees of freedom."
                }
            };
            out.checklist.push(checklist_item(
                "Sphericity (Mauchly / Greenhouse-Geisser / Huynh-Feldt)",
                sph_status,
                Some(format!(
                    "eps_GG = {:.4}, eps_HF = {:.4}, {mauchly_clause}",
                    rm.sphericity.greenhouse_geisser_eps, rm.sphericity.huynh_feldt_eps
                )),
                sph_explanation,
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
            out.p_value_method = Some(curvebook_doc::RuntimePValueMethod::AsymptoticChiSquare);
            push_scalar(out, "Friedman Q", None, fr.q_statistic);
            push_scalar(out, "P value", None, fr.p_value);
            push_scalar(out, "Kendall's W", None, fr.kendalls_w);
            out.tabs.push(
                TabBuilder::new("friedman", "Friedman Test", ResultTabKind::AnovaTable)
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
                    .footnote("Omnibus P value uses the tie-corrected asymptotic chi-square(k - 1) approximation (which can be conservative for very small block counts).")
                    .build(),
            );
            append_friedman_multiplicity(out, col_tab, &indices, blocks, &anova_spec.multiplicity, p_fmt, confidence)?;
            out.checklist.push(checklist_item(
                "Matched nonparametric blocks",
                ChecklistStatus::Info,
                Some(format!("{} complete subject blocks, W = {:.3} (asymptotic chi-square P)", fr.n_blocks, fr.kendalls_w)),
                "Friedman ranks conditions within each matched subject block; the omnibus P value is computed from the asymptotic chi-square(k - 1) approximation.",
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
    let cond_slices_raw: Vec<(String, Vec<f64>)> = indices
        .iter()
        .enumerate()
        .map(|(pos, &col_idx)| {
            let vals: Vec<f64> = blocks.iter().map(|b| if is_lognormal { b[pos].exp() } else { b[pos] }).collect();
            (col_tab.data_sets[col_idx].title.clone(), vals)
        })
        .collect();
    crate::sheet::group_descriptives::append_rm_group_descriptives(out, col_tab, &indices, Some(blocks.len()), is_lognormal);
    let zero_var_rm = detect_zero_variance_slices(cond_slices_raw.iter().map(|(lbl, v)| (lbl.as_str(), v.as_slice())));
    append_zero_variance_groups_warning(&mut out.checklist, &zero_var_rm);
    append_small_sample_note(&mut out.checklist, &[blocks.len()], "subjects");
    append_uncheckable_assumptions(&mut out.checklist, None);
    sanitize_result_sheet_floats(out)?;
    Ok(out.clone())
}

struct RunBlockedFamilyPlan {
    ref_cond: usize,
    selected_pairs: Option<Vec<(usize, usize)>>,
}

struct RunBlockedScan {
    runs: Vec<RunBlockInput>,
    excluded_cells: usize,
    non_numeric_cells: usize,
    run_omissions: ObservationAccounting,
}

fn collect_run_blocked_runs(grouped: &curvebook_doc::GroupedTable, indices: &[usize]) -> RunBlockedScan {
    let mut runs = Vec::with_capacity(grouped.row_count());
    let mut excluded_cells = 0_usize;
    let mut non_numeric_cells = 0_usize;
    let mut run_omissions = ObservationAccounting::new(ObservationAccountingKind::ListwiseAnova, 0);
    for r in 0..grouped.row_count() {
        let run_label = grouped.row_titles.get(r).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("Run {}", r + 1));
        let mut cond_reps = Vec::with_capacity(indices.len());
        let mut run_has_empty_cond = false;
        let mut empty_cond_has_excluded = false;
        let mut empty_cond_has_non_numeric = false;
        for &c in indices {
            let mut reps = Vec::new();
            let mut cond_has_excluded = false;
            let mut cond_has_non_numeric = false;
            if let Some(subs) = grouped.data_sets[c].cells.get(r) {
                for cell in subs {
                    if let Some(v) = cell.active_number() {
                        reps.push(v);
                    } else if cell.excluded {
                        excluded_cells += 1;
                        cond_has_excluded = true;
                    } else if curvebook_stats_core::common::is_ignored_non_numeric_cell(cell) {
                        non_numeric_cells += 1;
                        cond_has_non_numeric = true;
                    }
                }
            }
            if reps.is_empty() {
                run_has_empty_cond = true;
                empty_cond_has_excluded |= cond_has_excluded;
                empty_cond_has_non_numeric |= cond_has_non_numeric;
            }
            cond_reps.push(reps);
        }
        if run_has_empty_cond {
            record_omitted_row_reason(&mut run_omissions, empty_cond_has_excluded, empty_cond_has_non_numeric, false);
        }
        runs.push(RunBlockInput { run_label, condition_replicates: cond_reps });
    }
    RunBlockedScan { runs, excluded_cells, non_numeric_cells, run_omissions }
}

fn missing_run_blocked_col_err(grouped: &curvebook_doc::GroupedTable, col: usize, param: &'static str) -> StatsError {
    if let Some(ds) = grouped.data_sets.get(col) {
        let level = if ds.title.trim().is_empty() { format!("Column {}", col + 1) } else { ds.title.trim().to_owned() };
        return StatsError::ReferenceLevelWithoutData { level };
    }
    StatsError::InvalidParameter { name: param, value: col as f64 }
}

fn resolve_run_blocked_family(
    grouped: &curvebook_doc::GroupedTable,
    indices: &[usize],
    cond_labels: &[String],
    runs: &[RunBlockInput],
    anova_spec: &OneWayAnovaSpec,
) -> Result<RunBlockedFamilyPlan, StatsError> {
    use curvebook_stats_core::multiplicity::{MultiplicityFamilySelection as Mfs, validate_multiplicity_family_spec};
    let find_pos =
        |col: usize, param: &'static str| indices.iter().position(|&idx| idx == col).ok_or_else(|| missing_run_blocked_col_err(grouped, col, param));
    let (ref_cond, selected_pairs) = match validate_multiplicity_family_spec(&anova_spec.multiplicity)? {
        Mfs::ControlVsAll(cc) => (find_pos(cc, "control_column")?, None),
        Mfs::SelectedPairs(raw_pairs) => {
            let mut remapped = Vec::with_capacity(raw_pairs.len());
            for &(raw_a, raw_b) in raw_pairs {
                remapped.push((find_pos(raw_a, "selected_pairs")?, find_pos(raw_b, "selected_pairs")?));
            }
            (0, Some(remapped))
        }
        Mfs::AllPairs => (0, None),
    };
    if runs.iter().any(|run| run.condition_replicates.iter().any(|reps| !reps.is_empty())) {
        let pair_positions = selected_pairs.iter().flat_map(|ps| ps.iter().flat_map(|&(a, b)| [a, b]));
        for pos in pair_positions.chain(std::iter::once(ref_cond)).chain(0..indices.len()) {
            if !runs.iter().any(|run| run.condition_replicates.get(pos).is_some_and(|reps| !reps.is_empty())) {
                let col_idx = indices.get(pos).copied().unwrap_or(pos);
                let level = cond_labels
                    .get(pos)
                    .map(String::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map_or_else(|| format!("Column {}", col_idx + 1), str::to_owned);
                return Err(StatsError::ReferenceLevelWithoutData { level });
            }
        }
    }
    Ok(RunBlockedFamilyPlan { ref_cond, selected_pairs })
}

fn build_run_blocked_selected_contrasts(
    rb: &RunBlockedComparisonResult,
    cond_labels: &[String],
    selected_pairs: &[(usize, usize)],
    confidence: ConfidenceLevel,
) -> Result<Vec<(usize, usize, RunBlockedContrast)>, StatsError> {
    let se_block = (2.0 * rb.anova.ms_residual / (rb.n_runs as f64)).sqrt();
    let df_block = rb.anova.df_residual;
    let t_block = t_crit_two_sided(confidence, df_block)?;
    let df_paired = (rb.n_runs - 1) as f64;
    let t_paired = t_crit_two_sided(confidence, df_paired)?;
    let mut out = Vec::with_capacity(selected_pairs.len());
    for &(pos_a, pos_b) in selected_pairs {
        let diffs: Vec<f64> = rb.run_cell_means.iter().map(|row| row[pos_a] - row[pos_b]).collect();
        let run_contrasts = rb.contributing_runs.iter().cloned().zip(diffs.iter().copied()).collect();
        let dm = SummaryMoments::from_slice(&diffs)?;
        let pooled_estimate = dm.mean;
        let se_paired = dm.sem().unwrap_or(0.0);
        let p_value_block = if se_block > 0.0 {
            student_t_two_sided_p(pooled_estimate / se_block, df_block)?
        } else if pooled_estimate == 0.0 {
            1.0
        } else {
            0.0
        };
        out.push((
            pos_a,
            pos_b,
            RunBlockedContrast {
                condition_index: pos_a,
                condition_label: cond_labels[pos_a].clone(),
                reference_label: cond_labels[pos_b].clone(),
                pooled_estimate,
                se_block,
                df_block,
                ci_block: (pooled_estimate - t_block * se_block, pooled_estimate + t_block * se_block),
                p_value_block,
                se_paired,
                df_paired,
                ci_paired: (pooled_estimate - t_paired * se_paired, pooled_estimate + t_paired * se_paired),
                run_contrasts,
            },
        ));
    }
    Ok(out)
}

/// Run-blocked comparison (`SP3.6`) on a `GroupedTable` where rows are independent runs/blocks,
/// columns are conditions, and subcolumns are technical replicates within each `(run, condition)` cell.
fn run_grouped_run_blocked_anova_sheet(
    grouped: &curvebook_doc::GroupedTable,
    out: &mut ResultSheet,
    anova_spec: &OneWayAnovaSpec,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> Result<ResultSheet, StatsError> {
    if grouped.subcolumn_mode.is_pre_summarized() {
        return Err(StatsError::RequiresRawReplicates);
    }
    let indices = try_resolve_selected_indices(&spec_selected_from_sheet(out), grouped.data_sets.len())?;
    let cond_labels: Vec<String> = indices.iter().map(|&c| grouped.data_sets[c].title.clone()).collect();
    let RunBlockedScan { runs, excluded_cells, non_numeric_cells, run_omissions } = collect_run_blocked_runs(grouped, &indices);
    let RunBlockedFamilyPlan { ref_cond, selected_pairs } = resolve_run_blocked_family(grouped, &indices, &cond_labels, &runs, anova_spec)?;
    let rb = run_blocked_comparison(&cond_labels, &runs, ref_cond, confidence)?;
    let active_contrasts: Vec<(usize, usize, RunBlockedContrast)> = match &selected_pairs {
        Some(pairs) => build_run_blocked_selected_contrasts(&rb, &cond_labels, pairs, confidence)?,
        None => rb.contrasts.iter().map(|c| (c.condition_index, ref_cond, c.clone())).collect(),
    };
    let sph_corr = anova_spec.effective_sphericity_correction();
    check_rm_ss_overflow(&rb.anova, sph_corr, "run_blocked_ss_overflow")?;
    let p_eff = match sph_corr {
        RmSphericityCorrection::None => rb.anova.p_uncorrected,
        RmSphericityCorrection::GreenhouseGeisser => rb.anova.p_greenhouse_geisser,
        RmSphericityCorrection::HuynhFeldt => rb.anova.p_huynh_feldt,
    };

    push_scalar(out, "F (treatment)", None, rb.anova.f_treatment);
    push_scalar(out, "P value", None, p_eff);
    push_scalar(out, "Greenhouse-Geisser epsilon", None, rb.anova.sphericity.greenhouse_geisser_eps);
    push_scalar(out, "Huynh-Feldt epsilon", None, rb.anova.sphericity.huynh_feldt_eps);
    push_scalar(out, "N runs", None, rb.n_runs as f64);
    push_scalar(out, "Technical replicates summarized", None, rb.technical_replicates_total as f64);
    push_scalar(out, "Partial eta squared", None, rb.anova.partial_eta_squared);

    let mut rm_tab = TabBuilder::new("rm-one-way-anova", "Run-Blocked One-Way ANOVA", ResultTabKind::AnovaTable)
        .headers(["SS", "df", "MS", "F", "P value", "G-G P", "H-F P"])
        .row(
            "Condition (within runs)",
            [
                num_cell(rb.anova.ss_treatment),
                num_cell(rb.anova.df_treatment),
                num_cell(rb.anova.ms_treatment),
                num_cell(rb.anova.f_treatment),
                p_cell_at_alpha(rb.anova.p_uncorrected, p_fmt, confidence.alpha()),
                p_cell_at_alpha(rb.anova.p_greenhouse_geisser, p_fmt, confidence.alpha()),
                p_cell_at_alpha(rb.anova.p_huynh_feldt, p_fmt, confidence.alpha()),
            ],
        )
        .row(
            "Run (block)",
            [
                num_cell(rb.anova.ss_subjects),
                num_cell(rb.anova.df_subjects),
                num_cell(rb.anova.ms_subjects),
                num_cell(rb.anova.f_subjects),
                p_cell_at_alpha(rb.anova.p_subjects, p_fmt, confidence.alpha()),
                ResultCell::Empty,
                ResultCell::Empty,
            ],
        )
        .row(
            "Residual (Condition × Run)",
            [
                num_cell(rb.anova.ss_residual),
                num_cell(rb.anova.df_residual),
                num_cell(rb.anova.ms_residual),
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
            ],
        )
        .row(
            "Total",
            [
                num_cell(rb.anova.ss_total),
                num_cell(rb.anova.df_treatment + rb.anova.df_subjects + rb.anova.df_residual),
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
            ],
        )
        .footnote(format!(
            "Run-blocked analysis (SP3.6; Lew 2007): {} technical replicates summarized to one mean per run and condition across n = {} independent runs ({}). The run block is retained regardless of block P value.",
            rb.technical_replicates_total,
            rb.n_runs,
            rb.contributing_runs.join(", ")
        ));
    // CB-1536: Disclose which sphericity correction drives the headline P value scalar, and a constant response.
    push_rm_table_footnotes(&mut rm_tab, sph_corr, &rb.anova);
    out.tabs.push(rm_tab.build());

    // CB-1610: Honor the user's requested multiplicity correction on within-run contrasts
    // (or label clearly as unadjusted when MultiplicityMethod::None / LinearTrend).
    emit_run_blocked_contrasts_tab(
        out,
        RunBlockedContrastTabCtx {
            rb: &rb,
            active_contrasts: &active_contrasts,
            selected_pairs: selected_pairs.as_deref(),
            indices: &indices,
            cond_labels: &cond_labels,
            ref_cond,
            anova_spec,
            confidence,
            p_fmt,
        },
    )?;

    crate::sheet::group_descriptives::append_run_blocked_group_descriptives(out, grouped, &indices);
    out.observation_accounting = Some(ObservationAccounting {
        omitted_excluded: run_omissions.omitted_excluded,
        omitted_non_numeric: run_omissions.omitted_non_numeric,
        omitted_missing: run_omissions.omitted_missing,
        ignored_non_numeric_cells: non_numeric_cells,
        excluded_cells,
        ..ObservationAccounting::new(ObservationAccountingKind::ListwiseAnova, rb.n_runs)
    });
    out.checklist.push(checklist_item(
        "Run-blocked unit of assignment",
        ChecklistStatus::Info,
        Some(format!("n = {} runs ({} technical replicates)", rb.n_runs, rb.technical_replicates_total)),
        format!(
            "Technical replicates within each run-condition cell were collapsed to one summary value per run and condition; contrasts were estimated within runs across contributing runs: {}.",
            rb.contributing_runs.join(", ")
        ),
    ));
    if non_numeric_cells > 0 {
        append_ignored_text_checklist_and_footnote(out, "Run-blocked one-way ANOVA", &[(String::from("Selected columns"), non_numeric_cells)]);
    }
    append_small_sample_note(&mut out.checklist, &[rb.n_runs], "runs");
    append_uncheckable_assumptions(&mut out.checklist, None);
    sanitize_result_sheet_floats(out)?;
    Ok(out.clone())
}

fn check_rm_ss_overflow(rm: &crate::results::RmOneWayAnovaResult, sph_corr: RmSphericityCorrection, name: &'static str) -> Result<(), StatsError> {
    // When sphericity is assumed (`RmSphericityCorrection::None`), the classical ANOVA table and
    // any pooled post-hoc contrasts depend directly on finite squared-scale SS/MS; fail with a
    // typed DomainError rather than silently dropping SS/MS cells to Empty under UpToDate.
    let ss_overflow = ![rm.ss_treatment, rm.ss_subjects, rm.ss_residual, rm.ss_total, rm.ms_treatment, rm.ms_subjects, rm.ms_residual]
        .into_iter()
        .all(f64::is_finite);
    if ss_overflow && sph_corr == RmSphericityCorrection::None {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name, value: rm.ss_total }));
    }
    Ok(())
}

struct RunBlockedContrastTabCtx<'a> {
    rb: &'a crate::run_blocked::RunBlockedComparisonResult,
    active_contrasts: &'a [(usize, usize, RunBlockedContrast)],
    selected_pairs: Option<&'a [(usize, usize)]>,
    indices: &'a [usize],
    cond_labels: &'a [String],
    ref_cond: usize,
    anova_spec: &'a OneWayAnovaSpec,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
}

fn emit_run_blocked_contrasts_tab(out: &mut ResultSheet, ctx: RunBlockedContrastTabCtx<'_>) -> Result<(), StatsError> {
    let RunBlockedContrastTabCtx { rb, active_contrasts, selected_pairs, indices, cond_labels, ref_cond, anova_spec, confidence, p_fmt } = ctx;
    let mult_method = anova_spec.multiplicity.method;
    let pct = confidence.percent();
    let mut adj_details: Option<Vec<curvebook_stats_core::multiplicity::PairwiseComparisonDetail>> = None;
    let mut mult_note: Option<String> = None;
    let has_zero_se_nonzero_contrast = active_contrasts.iter().any(|(_, _, c)| c.se_block <= 0.0 && c.pooled_estimate != 0.0);
    if mult_method == MultiplicityMethod::LinearTrend {
        let (_, rb_scale) = rm_one_way_anova_with_scale(&rb.run_cell_means)?;
        append_rm_subject_linear_trend(out, &rb.run_cell_means, rb_scale.ss_total_scaled, rb_scale.exp, p_fmt, confidence.alpha())?;
    } else if mult_method != MultiplicityMethod::None && !has_zero_se_nonzero_contrast {
        if matches!(mult_method, MultiplicityMethod::DunnRankSum | MultiplicityMethod::NewmanKeuls | MultiplicityMethod::Duncan) {
            return Err(StatsError::IncompatibleAnalysisSpec {
                expected: "parametric vs-control post-hoc procedure for run-blocked contrasts (Dunn's rank-sum applies to Kruskal-Wallis / Friedman; Newman-Keuls and Duncan require complete all-pairs comparisons)",
            });
        }
        let levels: Vec<(usize, String)> = indices.iter().enumerate().map(|(pos, &col)| (col, cond_labels[pos].clone())).collect();
        let level_means: Vec<Option<f64>> = (0..indices.len())
            .map(|pos| {
                let col_vals: Vec<f64> = rb.run_cell_means.iter().map(|row| row[pos]).collect();
                SummaryMoments::from_slice(&col_vals).ok().map(|m| m.mean)
            })
            .collect();
        let inv_n = 1.0 / (rb.n_runs as f64);
        let pairs: Vec<(usize, usize, crate::posthoc::ContrastEstimate)> = active_contrasts
            .iter()
            .map(|(pos_a, pos_b, c)| {
                (
                    *pos_a,
                    *pos_b,
                    crate::posthoc::ContrastEstimate {
                        diff: c.pooled_estimate,
                        se: c.se_block,
                        df: c.df_block,
                        ctrl_var_pair: Some((inv_n, inv_n)),
                        cov_vectors: None,
                    },
                )
            })
            .collect();
        let mut mapped_mult = anova_spec.multiplicity.clone();
        mapped_mult.report_confidence_intervals = true;
        if let Some(sel) = selected_pairs {
            mapped_mult.selected_pairs = Some(sel.to_vec());
        } else if mapped_mult.effective_control_column().is_some() {
            mapped_mult = mapped_mult.with_control_column(ref_cond);
        }
        let (details, note) = compare_contrast_family(ContrastFamilyEval {
            levels: &levels,
            level_means: &level_means,
            mult_spec: &mapped_mult,
            confidence,
            n_slices: 1,
            pairs,
        })?;
        out.pairwise_comparisons.extend(details.iter().map(curvebook_stats_core::multiplicity::PairwiseComparisonDetail::to_record));
        adj_details = Some(details);
        mult_note = note;
    }

    let sig_alpha = anova_spec.multiplicity.effective_significance_alpha(confidence.alpha());
    let has_simultaneous_ci = adj_details.as_ref().is_some_and(|ds| ds.iter().all(|d| d.ci.is_some()))
        && !matches!(mult_method, MultiplicityMethod::None | MultiplicityMethod::FisherLsd | MultiplicityMethod::LinearTrend);
    let is_fdr = adj_details.as_ref().is_some_and(|ds| ds.iter().any(|d| d.is_fdr_q));
    let p_header = if is_fdr {
        String::from("FDR q")
    } else if adj_details.is_some() && mult_method != MultiplicityMethod::FisherLsd {
        String::from("Adjusted P")
    } else {
        String::from("P value (unadjusted)")
    };
    let mut contrast_headers = vec![String::from("Pooled within-run diff"), String::from("SE (block)"), format!("{pct}% CI (marginal, block)")];
    if has_simultaneous_ci {
        contrast_headers.push(format!("{pct}% CI (simultaneous)"));
    }
    contrast_headers.push(p_header);
    contrast_headers.push(String::from("N runs"));
    for run_lbl in &rb.contributing_runs {
        contrast_headers.push(format!("{run_lbl} diff"));
    }
    let mut contrast_tab = TabBuilder::new("run-blocked-contrasts", "Within-Run Contrasts (Pooled and Per-Run)", ResultTabKind::MultipleComparisons)
        .headers(contrast_headers);
    for (i, (_, _, c)) in active_contrasts.iter().enumerate() {
        let adj = adj_details.as_ref().and_then(|ds| ds.get(i));
        let p_val = adj.map_or(c.p_value_block, |d| d.adjusted_p_or_q);
        let mut row = vec![num_cell(c.pooled_estimate), num_cell(c.se_block), finite_ci_cell(c.ci_block.0, c.ci_block.1)];
        if has_simultaneous_ci {
            let (sim_lo, sim_hi) = adj.and_then(|d| d.ci).unwrap_or(c.ci_block);
            row.push(finite_ci_cell(sim_lo, sim_hi));
        }
        row.push(if p_val.is_finite() { p_cell_at_alpha(p_val, p_fmt, sig_alpha) } else { ResultCell::Empty });
        row.push(count_cell(rb.n_runs));
        for (_, d_r) in &c.run_contrasts {
            row.push(num_cell(*d_r));
        }
        contrast_tab.push_row(format!("{} - {}", c.condition_label, c.reference_label), row);
    }
    if has_zero_se_nonzero_contrast {
        contrast_tab.push_footnote(
            "Within-run block P values and CIs are omitted where the randomized-block residual variance is zero (SE = 0) while condition means differ.",
        );
    }
    let omitted_note =
        if rb.omitted_runs.is_empty() { String::new() } else { format!(" Omitted incomplete run(s): {}.", rb.omitted_runs.join(", ")) };
    let adj_note = match &adj_details {
        Some(ds) if mult_method != MultiplicityMethod::FisherLsd => {
            let ci_kind = if has_simultaneous_ci { "simultaneous" } else { "marginal (unadjusted)" };
            if selected_pairs.is_some() {
                format!(
                    " Multiplicity correction: {} across m = {} selected within-run contrast(s); reported {pct}% CIs are {ci_kind}.",
                    mult_method.display_name(),
                    ds.len()
                )
            } else {
                format!(
                    " Multiplicity correction: {} across m = {} within-run contrast(s) against {}; reported {pct}% CIs are {ci_kind}.",
                    mult_method.display_name(),
                    ds.len(),
                    cond_labels[ref_cond]
                )
            }
        }
        Some(_) => format!(
            " Fisher's unprotected LSD applied across m = {} within-run contrast(s); P values and {pct}% CIs are unadjusted.",
            active_contrasts.len()
        ),
        None => format!(" Within-run contrast P values and {pct}% block CIs are unadjusted (multiplicity method: {}).", mult_method.display_name()),
    };
    contrast_tab.push_footnote(format!(
        "Unit of inference: n = {} independent runs ({}; {} technical replicates collapsed to one summary mean per run and condition). Individual run contrasts are shown beside the pooled within-run estimate and {pct}% block CI.{adj_note}{omitted_note}",
        rb.n_runs,
        rb.contributing_runs.join(", "),
        rb.technical_replicates_total
    ));
    if let Some(extra) = mult_note {
        contrast_tab.push_footnote(extra);
    }
    out.tabs.push(contrast_tab.build());
    Ok(())
}

fn push_rm_table_footnotes(rm_tab: &mut TabBuilder, sph_corr: RmSphericityCorrection, rm: &crate::results::RmOneWayAnovaResult) {
    match sph_corr {
        RmSphericityCorrection::GreenhouseGeisser => {
            let df1 = (rm.df_treatment * rm.sphericity.greenhouse_geisser_eps).max(1.0);
            let df2 = (rm.df_residual * rm.sphericity.greenhouse_geisser_eps).max(1.0);
            rm_tab.push_footnote(format!(
                "Primary omnibus P value uses Geisser-Greenhouse sphericity correction (epsilon_GG = {:.4}, adjusted df = {:.3}, {:.3}).",
                rm.sphericity.greenhouse_geisser_eps, df1, df2
            ));
        }
        RmSphericityCorrection::HuynhFeldt => {
            let df1 = (rm.df_treatment * rm.sphericity.huynh_feldt_eps).max(1.0);
            let df2 = (rm.df_residual * rm.sphericity.huynh_feldt_eps).max(1.0);
            rm_tab.push_footnote(format!(
                "Primary omnibus P value uses Huynh-Feldt (1976) sphericity correction (epsilon_HF = {:.4}, adjusted df = {:.3}, {:.3}).",
                rm.sphericity.huynh_feldt_eps, df1, df2
            ));
        }
        RmSphericityCorrection::None => {}
    }
    if !rm.ss_total.is_finite() {
        rm_tab.push_footnote(
            "Sums of squares and mean squares exceeded IEEE-754 f64 range (> 1.8e308) and are left blank; scale-invariant F, P, and sphericity statistics remain exact.",
        );
    }
    if rm.ss_total <= 0.0 {
        rm_tab.push_footnote(CONSTANT_RESPONSE_NOTE);
    }
}

struct RmOneWayRemlSummaryOpts {
    sigma2_e: f64,
    denom_df: f64,
    compute_effect_sizes: bool,
    is_lognormal: bool,
    is_non_reml_fallback: bool,
    unapplied_sphericity_under_cs: Option<RmSphericityCorrection>,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
}

fn emit_rm_one_way_reml_anova_summary(out: &mut ResultSheet, trt_term: &crate::results::FactorialAnovaTerm, opts: RmOneWayRemlSummaryOpts) {
    let RmOneWayRemlSummaryOpts {
        sigma2_e,
        denom_df,
        compute_effect_sizes,
        is_lognormal,
        is_non_reml_fallback,
        unapplied_sphericity_under_cs,
        confidence,
        p_fmt,
    } = opts;
    if let Some(f_trt) = trt_term.f_statistic {
        push_scalar(out, "F (treatment)", None, f_trt);
    }
    if let Some(p_trt) = trt_term.p_value {
        push_scalar(out, "P value", None, p_trt);
    }
    push_scalar(out, "Denominator df", None, denom_df);
    if let Some(pe) = trt_term.partial_eta_squared {
        push_scalar(out, "Partial eta squared", None, pe);
    }

    let mut headers = vec!["SS", "df", "MS", "F", "P value", "Denom df"];
    if compute_effect_sizes {
        headers.push("Partial eta squared");
    }
    let ss_res = sigma2_e * denom_df;
    let mut row_trt = vec![
        num_cell(trt_term.ss),
        num_cell(trt_term.df),
        num_cell(trt_term.ms),
        opt_num_cell(trt_term.f_statistic),
        trt_term.p_value.map_or(ResultCell::Empty, |p| p_cell_at_alpha(p, p_fmt, confidence.alpha())),
        num_cell(denom_df),
    ];
    let mut row_res = vec![num_cell(ss_res), num_cell(denom_df), num_cell(sigma2_e), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty];
    if compute_effect_sizes {
        row_trt.push(opt_num_cell(trt_term.partial_eta_squared));
        row_res.push(ResultCell::Empty);
    }
    let (rm_title, resid_lbl) = if is_non_reml_fallback {
        let t = if is_lognormal {
            "Lognormal RM One-Way ANOVA (Shrinkage Fallback; REML Not Fitted)"
        } else {
            "RM One-Way ANOVA (Shrinkage Fallback; REML Not Fitted)"
        };
        (t, "Residual (shrinkage fallback)")
    } else {
        let t = if is_lognormal { "Lognormal RM One-Way ANOVA (Mixed-Effects REML)" } else { "RM One-Way ANOVA (Mixed-Effects REML)" };
        (t, "Residual (REML)")
    };
    let mut rm_tab = TabBuilder::new("rm-one-way-anova", rm_title, ResultTabKind::AnovaTable)
        .headers(headers)
        .row("Treatment (between columns)", row_trt)
        .row(resid_lbl, row_res);
    if is_non_reml_fallback {
        rm_tab.push_footnote(format!(
            "Unstructured REML did not run because subject count or residual df was insufficient; F and P value use the regularized SPD moment fallback with conservative between-subject denominator df = {denom_df:.2}."
        ));
    }
    if is_lognormal {
        rm_tab.push_footnote(
            "Lognormal RM mixed-effects REML evaluated on ln(Y); pairwise contrasts are back-transformed to geometric mean ratios (A / B).",
        );
    }
    if let Some(corr) = unapplied_sphericity_under_cs {
        let corr_name = match corr {
            RmSphericityCorrection::HuynhFeldt => "Huynh-Feldt",
            RmSphericityCorrection::GreenhouseGeisser | RmSphericityCorrection::None => "Geisser-Greenhouse",
        };
        rm_tab.push_footnote(format!(
            "Warning: {corr_name} non-sphericity adjustment was not applied under CompoundSymmetry REML (which assumes equal within-subject variance and correlation); Unstructured residual covariance models arbitrary within-subject covariances without assuming sphericity."
        ));
    }
    out.tabs.push(rm_tab.build());
}

#[cfg(test)]
#[path = "rm_tests.rs"]
mod tests;

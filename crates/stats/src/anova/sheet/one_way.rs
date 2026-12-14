//! `ResultSheet` builder for one-way ANOVA specs (ordinary, unequal-variance, repeated-measures,
//! mixed-model REML, Kruskal–Wallis, and Friedman), including checklists and multiplicity tabs.
//!
//! References:
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall.
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.

use curvebook_math::SafeClamp;
use std::collections::BTreeSet;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CellValue, ChecklistItem, ChecklistStatus, CiBound, DataSheet, MixedModelDfMethod, MultiplicityMethod,
    MultiplicitySpec, ObservationAccounting, ObservationAccountingKind, OneWayAnovaSpec, OneWayMethod, PValueFormat, RemlZeroVariancePolicy,
    ResidualCovariance, ResultCell, ResultSheet, ResultTab, ResultTabKind, SummaryPointError, TableArchetype,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{
    dunnett_two_sided_crit_loadings, dunnett_two_sided_p_loadings, f_sf, norm_two_sided_p, student_t_two_sided_isf, student_t_two_sided_p,
};
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::sum::SummaryMoments;

use crate::anova::factorial::{
    build_xtx_pinv_and_proj, columns_to_matrix, kronecker_term_columns, plan_factorial_design_subsets, sum_contrast_vectors,
};
use crate::anova::nonparametric::{friedman_test, kruskal_wallis_test};
use crate::anova::one_way::{
    ordinary_one_way_anova, ordinary_one_way_from_summary, rm_one_way_anova, trimmed_means_one_way_anova, unequal_variance_one_way_anova,
};
use crate::anova::posthoc::{
    ContrastEstimate, ContrastFamilyEval, NamedSliceContrast, RemlContrastModel, collect_factor_pairs, compare_contrast_family,
    compare_independent_contrast_family, factorial_design_vector, mark_pair_significance, push_pairwise_outputs_with_footnote, zero_se_pair,
};
use crate::anova::reml::{
    RemlContrastCore, cluster_ids_to_g_matrix, fit_ar1_rm_reml_with_options_and_core, fit_multi_vc_reml_with_policy_and_core,
    fit_random_intercept_reml_with_policy_and_core, reml_full_log_lik,
};
use crate::anova::reml_unstructured::fit_unstructured_rm_reml_with_method_and_core;
use crate::anova::results::{FactorialAnovaTerm, OneWayAnovaResult, UnstructuredFallbackReason, VarianceHomogeneityResult};
use crate::anova::sheet::factorial::push_reml_df_scalars;
use crate::column::shapiro_wilk;
use crate::common::{
    TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote, checklist_item, ci_cell, count_cell,
    enforce_summary_mode_matrix, extract_numeric_columns, init_result_sheet, num_cell, opt_ci_cell, opt_num_cell, p_cell_at_alpha, push_scalar,
    rank_with_ties, record_omitted_row_reason, sanitize_result_sheet_floats, text_cell, try_resolve_selected_indices,
    unpaired_observation_accounting, validate_finite_slice, welch_satterthwaite_terms,
};
use crate::error::StatsError;
use crate::lognormal::validate_and_ln_transform;
use crate::multiplicity::{
    GroupComparisonInput, MultiplicityProcedure, PairwiseComparisonDetail, compare_dunn_ranks_with_confidence,
    compare_groups_pairwise_with_confidence, compare_groups_with_confidence, linear_trend_test, try_adjust_p_values, welch_pair_se_df,
};

/// Execute a [`OneWayAnovaSpec`] against a `Column` or `MultipleVariables` [`DataSheet`].
pub fn run_one_way_anova(sheet: &DataSheet, spec: &AnalysisSpec, anova_spec: &OneWayAnovaSpec) -> Result<ResultSheet, StatsError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::OneWayAnova(anova_spec.clone()))?;
    let mut out = init_result_sheet(spec)?;
    let confidence = spec.confidence_level;
    let p_fmt = spec.p_value_format;

    if matches!(anova_spec.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } | OneWayMethod::Friedman) {
        return run_rm_one_way_anova_sheet(sheet, &mut out, anova_spec, confidence, p_fmt);
    }

    // Handle pre-summarized ColumnTable (`MeanSdN`, `MeanSemN`, `MeanCvN`) vs raw replicates.
    let (group_inputs, raw_res_opt, raw_slices_owned, ignored_non_numeric, excluded_cells) =
        extract_one_way_inputs(sheet, &spec.selected_data_sets, anova_spec.method, confidence)?;
    let is_summary = raw_slices_owned.is_empty();

    match anova_spec.method {
        OneWayMethod::OrdinaryAnova => {
            let res = if let Some(r) = raw_res_opt { r } else { ordinary_one_way_from_summary(&group_inputs, confidence)? };
            push_scalar(&mut out, "F", None, res.f_statistic);
            push_scalar(&mut out, "P value", None, res.p_value);
            push_scalar(&mut out, "R squared", None, res.r_squared);
            push_scalar(&mut out, "MS residual", None, res.ms_within);
            push_scalar(&mut out, "Eta squared", None, res.effect_sizes.eta_squared);
            push_scalar(&mut out, "Omega squared", None, res.effect_sizes.omega_squared);

            let mut main_tab = build_one_way_tab(&res, anova_spec.compute_effect_sizes, confidence, p_fmt);
            if !res.variance_tests.available {
                main_tab.footnotes.push(String::from(if is_summary {
                    "Brown-Forsythe and Bartlett variance homogeneity tests are not computable from pre-summarized Mean/SD/N data."
                } else {
                    "Brown-Forsythe and Bartlett variance homogeneity tests are not computable when any group has fewer than 2 observations."
                }));
            }
            out.tabs.push(main_tab);
            out.tabs.push(build_variance_homogeneity_tab(&res.variance_tests, is_summary, p_fmt, confidence.alpha()));
            append_one_way_multiplicity(
                &mut out,
                &group_inputs,
                res.ms_within,
                res.df_within,
                res.ss_total,
                &anova_spec.multiplicity,
                p_fmt,
                confidence,
            )?;
            append_one_way_checklist(&mut out, &res, &group_inputs, &raw_slices_owned, false, confidence.alpha());
        }
        OneWayMethod::BrownForsytheAndWelch => {
            let base = if let Some(r) = raw_res_opt { r } else { ordinary_one_way_from_summary(&group_inputs, confidence)? };
            let uv = unequal_variance_one_way_anova(&group_inputs)?;
            push_scalar(&mut out, "Welch W", None, uv.welch_w);
            push_scalar(&mut out, "Welch P value", None, uv.welch_p);
            push_scalar(&mut out, "Brown-Forsythe F*", None, uv.brown_forsythe_f_star);
            push_scalar(&mut out, "Brown-Forsythe P value", None, uv.brown_forsythe_p);

            let mut uv_tab = TabBuilder::new("unequal-var-anova", "Brown-Forsythe and Welch ANOVA", ResultTabKind::AnovaTable)
                .headers(["Statistic", "DFn", "DFd", "P value"])
                .row(
                    "Brown-Forsythe ANOVA",
                    [
                        num_cell(uv.brown_forsythe_f_star),
                        num_cell(uv.brown_forsythe_df1),
                        num_cell(uv.brown_forsythe_df2),
                        p_cell_at_alpha(uv.brown_forsythe_p, p_fmt, confidence.alpha()),
                    ],
                )
                .row(
                    "Welch's ANOVA",
                    [num_cell(uv.welch_w), num_cell(uv.welch_df1), num_cell(uv.welch_df2), p_cell_at_alpha(uv.welch_p, p_fmt, confidence.alpha())],
                )
                .build();
            if !base.variance_tests.available {
                uv_tab.footnotes.push(String::from(if is_summary {
                    "Brown-Forsythe and Bartlett variance homogeneity tests are not computable from pre-summarized Mean/SD/N data."
                } else {
                    "Brown-Forsythe and Bartlett variance homogeneity tests are not computable when any group has fewer than 2 observations."
                }));
            }
            out.tabs.push(uv_tab);
            out.tabs.push(build_variance_homogeneity_tab(&base.variance_tests, is_summary, p_fmt, confidence.alpha()));

            append_welch_multiplicity(&mut out, &group_inputs, &base, &anova_spec.multiplicity, p_fmt, confidence)?;
            append_one_way_checklist(&mut out, &base, &group_inputs, &raw_slices_owned, true, confidence.alpha());
        }
        OneWayMethod::KruskalWallis => {
            if raw_slices_owned.is_empty() {
                return Err(StatsError::RequiresRawReplicates);
            }
            let slice_refs: Vec<&[f64]> = raw_slices_owned.iter().map(Vec::as_slice).collect();
            let kw = kruskal_wallis_test(&slice_refs)?;
            out.p_value_method = Some(if kw.exact_p_used {
                curvebook_doc::RuntimePValueMethod::ExactConditionalPermutation
            } else {
                curvebook_doc::RuntimePValueMethod::AsymptoticChiSquare
            });
            push_scalar(&mut out, "Kruskal-Wallis H", None, kw.h_statistic);
            push_scalar(&mut out, "P value", None, kw.p_value);
            push_scalar(&mut out, "Epsilon squared", None, kw.epsilon_squared);

            let p_method_footnote = if kw.exact_p_used {
                "Omnibus P value was computed from the exact conditional permutation distribution of Kruskal-Wallis H given the observed group sizes and tie structure."
            } else {
                "Omnibus P value was computed from the tie-corrected asymptotic chi-square(k - 1) approximation (sample size or permutation splits exceeded the exact enumeration budget)."
            };
            out.tabs.push(
                TabBuilder::new("kruskal-wallis", "Kruskal-Wallis test", ResultTabKind::AnovaTable)
                    .headers(["Statistic H", "df", "P value", "Tie correction", "Epsilon squared", "Exact P used"])
                    .row(
                        "Kruskal-Wallis",
                        [
                            num_cell(kw.h_statistic),
                            num_cell(kw.df),
                            p_cell_at_alpha(kw.p_value, p_fmt, confidence.alpha()),
                            num_cell(kw.tie_correction),
                            num_cell(kw.epsilon_squared),
                            ResultCell::Boolean(kw.exact_p_used),
                        ],
                    )
                    .footnote(p_method_footnote)
                    .build(),
            );

            // Compute global ties for Dunn's post-hoc test.
            let mut flat = Vec::new();
            for s in &raw_slices_owned {
                flat.extend_from_slice(s);
            }
            let ranked = rank_with_ties(&flat)?;
            let labels: Vec<(usize, String)> = group_inputs.iter().map(|g| (g.index, g.label.clone())).collect();
            let ns: Vec<usize> = raw_slices_owned.iter().map(Vec::len).collect();
            let details = compare_dunn_ranks_with_confidence(
                &labels,
                &ns,
                &kw.group_mean_ranks,
                kw.total_n,
                ranked.tie_sum_t3_minus_t,
                &anova_spec.multiplicity,
                confidence,
            )?;
            let has_ctrl = anova_spec.multiplicity.effective_control_column().is_some();
            let has_selected = anova_spec.multiplicity.selected_pairs.is_some();
            let (dunn_title, dunn_footnote) = match MultiplicityProcedure::from(anova_spec.multiplicity.method) {
                MultiplicityProcedure::TukeyKramer
                | MultiplicityProcedure::NewmanKeuls
                | MultiplicityProcedure::Duncan
                | MultiplicityProcedure::Scheffe
                | MultiplicityProcedure::GamesHowell
                | MultiplicityProcedure::DunnettT3 => (
                    "Dunn's multiple comparisons (Bonferroni fallback)",
                    Some("Parametric FWER post-hoc method mapped to Dunn's rank-sum comparisons with Bonferroni adjustment for Kruskal-Wallis."),
                ),
                MultiplicityProcedure::TamhaneT2 => (
                    "Dunn's multiple comparisons (Sidak fallback)",
                    Some("Tamhane's T2 mapped to Dunn's rank-sum comparisons with Sidak adjustment for Kruskal-Wallis."),
                ),
                MultiplicityProcedure::Dunnett { .. } => (
                    "Dunn's vs-control comparisons (Bonferroni fallback)",
                    Some(
                        "Dunnett vs-control selection mapped to Dunn's rank-sum comparisons vs control with Bonferroni adjustment over k - 1 pairs.",
                    ),
                ),
                MultiplicityProcedure::None | MultiplicityProcedure::FisherLsd if has_ctrl => (
                    "Dunn's vs-control comparisons (uncorrected)",
                    Some("Unadjusted Dunn's rank-sum comparisons vs control over k - 1 pairs (no multiplicity correction applied)."),
                ),
                MultiplicityProcedure::None | MultiplicityProcedure::FisherLsd if has_selected => (
                    "Dunn's selected-pairs comparisons (uncorrected)",
                    Some("Unadjusted Dunn's rank-sum comparisons across the chosen pairs (no multiplicity correction applied)."),
                ),
                MultiplicityProcedure::None | MultiplicityProcedure::FisherLsd => (
                    "Dunn's multiple comparisons (uncorrected)",
                    Some("Unadjusted Dunn's rank-sum pairwise z tests (no multiplicity correction applied)."),
                ),
                _ if has_ctrl => {
                    ("Dunn's vs-control comparisons", Some("Dunn's rank-sum comparisons against the designated control group over k - 1 pairs."))
                }
                _ if has_selected => ("Dunn's selected-pairs comparisons", Some("Dunn's rank-sum comparisons adjusted across the chosen pairs.")),
                _ => ("Dunn's multiple comparisons", None),
            };
            push_pairwise_outputs(&mut out, &details, dunn_title, p_fmt, confidence);
            if let Some(note) = dunn_footnote
                && let Some(tab) = out.tabs.last_mut()
            {
                tab.footnotes.push(String::from(note));
            }
            out.checklist.push(checklist_item(
                "Rank-based omnibus test",
                ChecklistStatus::Pass,
                Some(format!("H = {:.4}, N = {}, exact P = {}", kw.h_statistic, kw.total_n, kw.exact_p_used)),
                if kw.exact_p_used {
                    "Kruskal-Wallis compares group rank distributions without assuming Gaussian residuals; exact conditional permutation P value used."
                } else {
                    "Kruskal-Wallis compares group rank distributions without assuming Gaussian residuals; tie-corrected asymptotic chi-square(k - 1) P value used."
                },
            ));
        }
        OneWayMethod::LognormalOrdinary => {
            let res = raw_res_opt.ok_or(StatsError::RequiresRawReplicates)?;
            push_scalar(&mut out, "F", None, res.f_statistic);
            push_scalar(&mut out, "P value", None, res.p_value);
            push_scalar(&mut out, "R squared", None, res.r_squared);
            push_scalar(&mut out, "MS residual", None, res.ms_within);
            push_scalar(&mut out, "Eta squared", None, res.effect_sizes.eta_squared);
            push_scalar(&mut out, "Omega squared", None, res.effect_sizes.omega_squared);

            let mut main_tab = build_one_way_tab(&res, anova_spec.compute_effect_sizes, confidence, p_fmt);
            main_tab.title = String::from("Lognormal one-way ANOVA summary");
            main_tab.footnotes.push(String::from(
                "Ordinary one-way ANOVA evaluated on natural-log-transformed strictly positive observations ln(Y); pairwise contrasts are back-transformed to geometric mean ratios (A / B).",
            ));
            out.tabs.push(main_tab);
            out.tabs.push(build_lognormal_group_summary_tab("group-geometric-means", "Group geometric means", &group_inputs));
            out.tabs.push(build_variance_homogeneity_tab(&res.variance_tests, false, p_fmt, confidence.alpha()));
            append_one_way_multiplicity(
                &mut out,
                &group_inputs,
                res.ms_within,
                res.df_within,
                res.ss_total,
                &anova_spec.multiplicity,
                p_fmt,
                confidence,
            )?;
            augment_pairwise_tabs_with_lognormal_ratios(&mut out, confidence);
            append_one_way_checklist(&mut out, &res, &group_inputs, &raw_slices_owned, false, confidence.alpha());
        }
        OneWayMethod::LognormalWelchBf => {
            let base = raw_res_opt.ok_or(StatsError::RequiresRawReplicates)?;
            let uv = unequal_variance_one_way_anova(&group_inputs)?;
            push_scalar(&mut out, "Welch W", None, uv.welch_w);
            push_scalar(&mut out, "Welch P value", None, uv.welch_p);
            push_scalar(&mut out, "Brown-Forsythe F*", None, uv.brown_forsythe_f_star);
            push_scalar(&mut out, "Brown-Forsythe P value", None, uv.brown_forsythe_p);

            let uv_tab = TabBuilder::new("unequal-var-anova", "Lognormal Brown-Forsythe and Welch ANOVA", ResultTabKind::AnovaTable)
                .headers(["Statistic", "DFn", "DFd", "P value"])
                .row(
                    "Brown-Forsythe ANOVA",
                    [
                        num_cell(uv.brown_forsythe_f_star),
                        num_cell(uv.brown_forsythe_df1),
                        num_cell(uv.brown_forsythe_df2),
                        p_cell_at_alpha(uv.brown_forsythe_p, p_fmt, confidence.alpha()),
                    ],
                )
                .row(
                    "Welch's ANOVA",
                    [num_cell(uv.welch_w), num_cell(uv.welch_df1), num_cell(uv.welch_df2), p_cell_at_alpha(uv.welch_p, p_fmt, confidence.alpha())],
                )
                .footnote(
                    "Brown-Forsythe and Welch unequal-variance one-way ANOVA evaluated on ln(Y); pairwise contrasts are back-transformed to geometric mean ratios (A / B).",
                )
                .build();
            out.tabs.push(uv_tab);
            out.tabs.push(build_lognormal_group_summary_tab("group-geometric-means", "Group geometric means", &group_inputs));
            out.tabs.push(build_variance_homogeneity_tab(&base.variance_tests, false, p_fmt, confidence.alpha()));

            append_welch_multiplicity(&mut out, &group_inputs, &base, &anova_spec.multiplicity, p_fmt, confidence)?;
            augment_pairwise_tabs_with_lognormal_ratios(&mut out, confidence);
            append_one_way_checklist(&mut out, &base, &group_inputs, &raw_slices_owned, true, confidence.alpha());
        }
        OneWayMethod::TrimmedMeansAnova => {
            if raw_slices_owned.is_empty() {
                return Err(StatsError::RequiresRawReplicates);
            }
            let slice_refs: Vec<&[f64]> = raw_slices_owned.iter().map(Vec::as_slice).collect();
            let tr = trimmed_means_one_way_anova(&slice_refs, anova_spec.trim_proportion)?;
            let trim_pct = tr.trim_proportion * 100.0;
            push_scalar(&mut out, "TrimmedAnovaF", None, tr.f_statistic);
            push_scalar(&mut out, "DFn", None, tr.df1);
            push_scalar(&mut out, "DFd", None, tr.df2);
            push_scalar(&mut out, "P value", None, tr.p_value);
            push_scalar(&mut out, "TrimProportion", None, tr.trim_proportion);
            push_scalar(&mut out, "GrandWeightedTrimmedMean", None, tr.grand_weighted_trimmed_mean);

            let trimmed_counts_desc: String = group_inputs
                .iter()
                .zip(tr.groups.iter())
                .map(|(gi, gs)| format!("{}: {} per tail (h = {}/{})", gi.label, gs.trimmed_per_tail, gs.effective_n, gs.n))
                .collect::<Vec<_>>()
                .join("; ");

            let omnibus_tab = TabBuilder::new("trimmed-means-anova", "Trimmed-means one-way ANOVA", ResultTabKind::AnovaTable)
                .headers(["F_t statistic", "DFn", "DFd", "P value", "Trimming proportion"])
                .row(
                    "Heteroscedastic trimmed-means ANOVA",
                    [
                        num_cell(tr.f_statistic),
                        num_cell(tr.df1),
                        num_cell(tr.df2),
                        p_cell_at_alpha(tr.p_value, p_fmt, confidence.alpha()),
                        num_cell(tr.trim_proportion),
                    ],
                )
                .footnote(format!(
                    "Wilcox (2017, §7.1) heteroscedastic one-way ANOVA on trimmed means compares population trimmed means (not arithmetic means) with {trim_pct:.1}% trimmed from each tail ({trimmed_counts_desc})."
                ))
                .build();
            out.tabs.push(omnibus_tab);

            let mut grp_tab = TabBuilder::new("trimmed-group-summaries", "Group Trimmed-Mean Summaries", ResultTabKind::DescriptiveSummary)
                .headers(["N", "Trimmed per tail", "Effective N (h)", "Trimmed mean", "Winsorized SD", "SE of trimmed mean"]);
            for (gi, gs) in group_inputs.iter().zip(tr.groups.iter()) {
                grp_tab.push_row(
                    gi.label.clone(),
                    [
                        count_cell(gs.n),
                        count_cell(gs.trimmed_per_tail),
                        count_cell(gs.effective_n),
                        num_cell(gs.trimmed_mean),
                        num_cell(gs.winsorized_sd),
                        num_cell(gs.trimmed_se),
                    ],
                );
                let ds_idx = Some(gi.index);
                push_scalar(&mut out, "N", ds_idx, gs.n as f64);
                push_scalar(&mut out, "TrimmedPerTail", ds_idx, gs.trimmed_per_tail as f64);
                push_scalar(&mut out, "TrimmedEffectiveN", ds_idx, gs.effective_n as f64);
                push_scalar(&mut out, "TrimmedMean", ds_idx, gs.trimmed_mean);
                push_scalar(&mut out, "WinsorizedSD", ds_idx, gs.winsorized_sd);
                push_scalar(&mut out, "TrimmedMeanSE", ds_idx, gs.trimmed_se);
            }
            out.tabs.push(grp_tab.build());

            out.checklist.push(checklist_item(
                "Heteroscedastic trimmed-means omnibus test",
                ChecklistStatus::Info,
                Some(format!("F_t = {:.4}, df = ({:.0}, {:.2}), {trim_pct:.1}%/tail", tr.f_statistic, tr.df1, tr.df2)),
                format!(
                    "Compares population trimmed means (not arithmetic means) across {} groups without assuming equal variances (Wilcox 2017, §7.1; trimmed per tail: {trimmed_counts_desc}).",
                    tr.groups.len()
                ),
            ));
        }
        OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } | OneWayMethod::Friedman => {}
    }

    let analyzed_total: usize = if is_summary {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        group_inputs.iter().map(|g| g.n.max(0.0).round() as usize).sum()
    } else {
        raw_slices_owned.iter().map(Vec::len).sum()
    };
    let ignored_total: usize = ignored_non_numeric.iter().map(|(_, c)| *c).sum();
    out.observation_accounting = Some(unpaired_observation_accounting(analyzed_total, ignored_total, excluded_cells));
    append_ignored_text_checklist_and_footnote(&mut out, "one-way ANOVA", &ignored_non_numeric);
    sanitize_result_sheet_floats(&mut out)?;
    Ok(out)
}

pub(in crate::anova) struct RmOneWayScan {
    pub(in crate::anova) blocks: Vec<Vec<f64>>,
    pub(in crate::anova) incomplete_rows: usize,
    pub(in crate::anova) omitted_excluded: usize,
    pub(in crate::anova) omitted_non_numeric: usize,
    pub(in crate::anova) omitted_missing: usize,
    pub(in crate::anova) non_numeric_cells: usize,
    pub(in crate::anova) excluded_cells: usize,
    pub(in crate::anova) empty_cells_in_active_rows: usize,
    pub(in crate::anova) y_vec: Vec<f64>,
    pub(in crate::anova) subj_ids: Vec<usize>,
    pub(in crate::anova) cond_ids: Vec<usize>,
    pub(in crate::anova) cond_counts: Vec<usize>,
}

pub(in crate::anova) fn scan_rm_one_way_column_table(col_tab: &curvebook_doc::ColumnTable, indices: &[usize]) -> RmOneWayScan {
    let row_count = col_tab.row_count();
    let mut active_end = 0_usize;
    for r in (0..row_count).rev() {
        let has_any = indices
            .iter()
            .any(|&c| col_tab.data_sets.get(c).and_then(|ds| ds.cell(r, 0)).is_some_and(|cell| cell.excluded || !cell.value.is_empty()));
        if has_any {
            active_end = r + 1;
            break;
        }
    }

    let mut blocks = Vec::new();
    let mut incomplete_rows = 0_usize;
    let mut listwise_acc = ObservationAccounting::new(ObservationAccountingKind::ListwiseAnova, 0);
    let mut non_numeric_cells = 0_usize;
    let mut excluded_cells = 0_usize;
    let mut empty_cells_in_active_rows = 0_usize;
    let mut y_vec = Vec::new();
    let mut subj_ids = Vec::new();
    let mut cond_ids = Vec::new();
    let mut cond_counts = vec![0_usize; indices.len()];

    for r in 0..active_end {
        let mut row_vals = Vec::with_capacity(indices.len());
        let mut row_long: Vec<(usize, f64)> = Vec::with_capacity(indices.len());
        let mut complete = true;
        let mut row_has_entry = false;
        let mut row_has_excluded = false;
        let mut row_has_non_numeric = false;
        let mut row_empty_cells = 0_usize;

        for (pos, &c) in indices.iter().enumerate() {
            let cell = col_tab.data_sets.get(c).and_then(|ds| ds.cell(r, 0));
            if let Some(cell) = cell {
                if cell.excluded || !cell.value.is_empty() {
                    row_has_entry = true;
                }
                if cell.excluded {
                    row_has_excluded = true;
                    excluded_cells += 1;
                } else {
                    match &cell.value {
                        curvebook_doc::CellValue::Text(s) if !s.trim().is_empty() => {
                            non_numeric_cells += 1;
                            row_has_non_numeric = true;
                        }
                        curvebook_doc::CellValue::Number(v) if !v.is_finite() => {
                            non_numeric_cells += 1;
                            row_has_non_numeric = true;
                        }
                        curvebook_doc::CellValue::Empty => {
                            row_empty_cells += 1;
                        }
                        _ => {}
                    }
                }
            } else {
                row_empty_cells += 1;
            }
            if let Some(val) = cell.and_then(curvebook_doc::Cell::active_number) {
                row_vals.push(val);
                row_long.push((pos, val));
            } else {
                complete = false;
            }
        }

        if row_has_entry {
            empty_cells_in_active_rows += row_empty_cells;
        }
        if complete && !row_vals.is_empty() {
            blocks.push(row_vals);
        } else if row_has_entry {
            incomplete_rows += 1;
            record_omitted_row_reason(&mut listwise_acc, row_has_excluded, row_has_non_numeric, false);
        }
        if !row_long.is_empty() {
            for (pos, val) in row_long {
                subj_ids.push(r);
                cond_ids.push(pos);
                cond_counts[pos] += 1;
                y_vec.push(val);
            }
        }
    }

    RmOneWayScan {
        blocks,
        incomplete_rows,
        omitted_excluded: listwise_acc.omitted_excluded,
        omitted_non_numeric: listwise_acc.omitted_non_numeric,
        omitted_missing: listwise_acc.omitted_missing,
        non_numeric_cells,
        excluded_cells,
        empty_cells_in_active_rows,
        y_vec,
        subj_ids,
        cond_ids,
        cond_counts,
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::anova) fn emit_random_intercept_reml(
    out: &mut ResultSheet,
    x_mat: &DenseMatrix,
    y_vec: &[f64],
    cluster_ids: &[usize],
    term_slices: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(Vec<FactorialAnovaTerm>, f64, f64, f64, RemlContrastCore), StatsError> {
    emit_random_intercept_reml_with_policy(out, x_mat, y_vec, cluster_ids, term_slices, df_method, RemlZeroVariancePolicy::BoundAtZero, p_fmt, alpha)
}

fn push_reml_log_lik_scalars(out: &mut ResultSheet, reml_log_lik: f64, n_minus_p: f64) -> f64 {
    let ll_full = reml_full_log_lik(reml_log_lik, n_minus_p);
    push_scalar(out, "REML log-likelihood", None, reml_log_lik);
    push_scalar(out, "REML log-likelihood (constant omitted)", None, reml_log_lik);
    push_scalar(out, "REML log-likelihood (full)", None, ll_full);
    ll_full
}

const REML_LL_CONVENTION_NOTE: &str = "REML AIC and BIC use the full Gaussian REML log-likelihood ll_full = ll_omitted - 0.5*(N - p)*ln(2*pi) (AIC = -2*ll_full + 2*k_total; nlme::lme additionally includes +0.5*ln|X^T X|).";

#[allow(clippy::too_many_arguments)]
pub(in crate::anova) fn emit_random_intercept_reml_with_policy(
    out: &mut ResultSheet,
    x_mat: &DenseMatrix,
    y_vec: &[f64],
    cluster_ids: &[usize],
    term_slices: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    policy: RemlZeroVariancePolicy,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(Vec<FactorialAnovaTerm>, f64, f64, f64, RemlContrastCore), StatsError> {
    let (reml, core) = fit_random_intercept_reml_with_policy_and_core(x_mat, y_vec, cluster_ids, term_slices, df_method, policy)?;
    push_scalar(out, "REML sigma^2 (subject)", None, reml.sigma2_random);
    push_scalar(out, "REML sigma^2 (residual)", None, reml.sigma2_error);
    push_scalar(out, "REML ICC", None, reml.icc);
    let ll_full = push_reml_log_lik_scalars(out, reml.reml_log_lik, core.n_minus_p);
    push_scalar(out, "REML AIC", None, reml.aic);
    push_scalar(out, "REML BIC", None, reml.bic);
    push_reml_df_scalars(out, &reml.fixed_terms, &reml.satterthwaite_df, &reml.kenward_roger_df);

    let mut vc_tab = TabBuilder::new("mixed-reml", "Mixed-effects REML variance components", ResultTabKind::ParametersAndConfidenceIntervals)
        .headers(["Component", "Variance", "ICC", "LRT chi2", "LRT P"])
        .row(
            "Subject",
            [
                text_cell("Subject (random)"),
                num_cell(reml.sigma2_random),
                num_cell(reml.icc),
                num_cell(reml.lrt_random_chi2),
                p_cell_at_alpha(reml.lrt_random_p, p_fmt, alpha),
            ],
        )
        .row("Residual", [text_cell("Residual"), num_cell(reml.sigma2_error), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty])
        .footnote(format!(
            "REML log-likelihood (full) = {ll_full:.4} (constant-omitted = {:.4}); AIC = {:.4}, BIC = {:.4}. {REML_LL_CONVENTION_NOTE}",
            reml.reml_log_lik, reml.aic, reml.bic
        ));
    if !reml.converged {
        vc_tab.push_footnote(
            "Warning: random-intercept REML optimization hit the upper variance-ratio boundary or did not converge to an interior optimum.",
        );
    } else if reml.sigma2_random < 0.0 {
        vc_tab.push_footnote("Unbounded REML policy permitted a negative random-intercept variance component while preserving positive-definite V.");
    } else if reml.at_boundary {
        let msg = match policy {
            RemlZeroVariancePolicy::BoundAtZero => {
                "Random-intercept variance component converged at the lower constraint boundary (sigma^2_random = 0)."
            }
            RemlZeroVariancePolicy::DropZeroRandomTerm => {
                "Random-intercept variance component converged at zero and was dropped (DropZeroRandomTerm policy; reduced OLS fixed-effects df applied)."
            }
            RemlZeroVariancePolicy::LegacyFallback => {
                "Random-intercept variance component converged at zero; fell back to ordinary ANOVA residual df (LegacyFallback policy)."
            }
            RemlZeroVariancePolicy::Unbounded => "Random-intercept variance component converged at zero.",
        };
        vc_tab.push_footnote(msg);
    }
    out.tabs.push(vc_tab.build());
    out.checklist.push(append_reml_boundary_checklist(reml.converged, reml.at_boundary, reml.sigma2_random, reml.sigma2_error));
    Ok((reml.fixed_terms, reml.sigma2_error, reml.reml_log_lik, reml.icc, core))
}

pub(in crate::anova) fn append_reml_boundary_checklist(converged: bool, at_boundary: bool, sigma2_random: f64, sigma2_error: f64) -> ChecklistItem {
    let metric = Some(format!("sigma^2_random = {sigma2_random:.6}, sigma^2_error = {sigma2_error:.6}"));
    if !converged {
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Warn,
            metric,
            "Random-intercept REML profile likelihood reached the upper variance-ratio limit without an interior stationary point.",
        )
    } else if at_boundary {
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Info,
            metric,
            "Random-intercept variance estimate lies on the non-negativity boundary (sigma^2_random = 0); mixed model reduces to ordinary residual variance.",
        )
    } else {
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Pass,
            metric,
            "Random-intercept REML variance-component optimization converged to an interior stationary point.",
        )
    }
}

pub(in crate::anova) fn emit_multi_vc_rm_reml_with_policy(
    out: &mut ResultSheet,
    x_mat: &DenseMatrix,
    y_vec: &[f64],
    strata: &[(&str, &str, &[usize])],
    term_slices: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    policy: RemlZeroVariancePolicy,
) -> Result<(Vec<FactorialAnovaTerm>, f64, f64, f64, RemlContrastCore), StatsError> {
    let mut specs = Vec::with_capacity(strata.len());
    for &(scalar_name, _, ids) in strata {
        let (g_mat, rank_c) = cluster_ids_to_g_matrix(ids)?;
        specs.push((scalar_name, g_mat, rank_c));
    }
    let (mres, core) = fit_multi_vc_reml_with_policy_and_core(x_mat, y_vec, &specs, term_slices, df_method, policy)?;
    let sum_rand: f64 = mres.variance_components.iter().map(|(_, v)| *v).sum();
    let tot = sum_rand + mres.sigma2_error;
    let frac_of_tot = |v: f64| if tot > 0.0 { v / tot } else { 0.0 };
    let icc_subj = mres.variance_components.first().map_or(0.0, |(_, v)| frac_of_tot(*v));

    for (name, var) in &mres.variance_components {
        push_scalar(out, format!("REML sigma^2 ({name})"), None, *var);
    }
    push_scalar(out, "REML sigma^2 (residual)", None, mres.sigma2_error);
    push_scalar(out, "REML ICC", None, icc_subj);
    let ll_full = push_reml_log_lik_scalars(out, mres.reml_log_lik, core.n_minus_p);
    push_scalar(out, "REML AIC", None, mres.aic);
    push_scalar(out, "REML BIC", None, mres.bic);
    push_reml_df_scalars(out, &mres.fixed_terms, &mres.satterthwaite_df, &mres.kenward_roger_df);

    let mut vc_tab = TabBuilder::new("mixed-reml", "Mixed-effects REML variance components", ResultTabKind::ParametersAndConfidenceIntervals)
        .headers(["Component", "Variance", "SD", "% of total"]);
    for (idx, (_, row_title, _)) in strata.iter().enumerate() {
        let var = mres.variance_components.get(idx).map_or(0.0, |(_, v)| *v);
        let sd_cell = if var >= 0.0 { num_cell(var.sqrt()) } else { ResultCell::Empty };
        vc_tab.push_row(*row_title, [text_cell(*row_title), num_cell(var), sd_cell, num_cell(100.0 * frac_of_tot(var))]);
    }
    vc_tab.push_row(
        "Residual",
        [text_cell("Residual"), num_cell(mres.sigma2_error), num_cell(mres.sigma2_error.sqrt()), num_cell(100.0 * frac_of_tot(mres.sigma2_error))],
    );
    vc_tab.push_footnote(format!(
        "REML log-likelihood (full) = {ll_full:.4} (constant-omitted = {:.4}); AIC = {:.4}, BIC = {:.4}. {REML_LL_CONVENTION_NOTE}",
        mres.reml_log_lik, mres.aic, mres.bic
    ));
    if !mres.converged {
        vc_tab.push_footnote(
            "Warning: multi-variance-component REML optimization did not converge within the iteration budget; variance-component and df estimates may be approximate.",
        );
    } else if mres.variance_components.iter().any(|(_, v)| *v < 0.0) {
        vc_tab.push_footnote("Unbounded REML policy permitted negative variance component estimate(s) while preserving positive-definite V.");
    } else if mres.at_boundary {
        let msg = match policy {
            RemlZeroVariancePolicy::BoundAtZero => "One or more random variance components converged at the zero constraint boundary (sigma^2 = 0).",
            RemlZeroVariancePolicy::DropZeroRandomTerm => {
                "Zero-variance random term(s) were dropped and the reduced mixed model was refitted (DropZeroRandomTerm policy)."
            }
            RemlZeroVariancePolicy::LegacyFallback => {
                "Random variance component hit zero boundary; fell back to ordinary OLS fixed-effects ANOVA (LegacyFallback policy)."
            }
            RemlZeroVariancePolicy::Unbounded => "One or more random variance components converged near zero.",
        };
        vc_tab.push_footnote(msg);
    }
    out.tabs.push(vc_tab.build());
    let metric = Some(format!("sum sigma^2_random = {sum_rand:.6}, sigma^2_error = {:.6}", mres.sigma2_error));
    let vc_check = if !mres.converged {
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Warn,
            metric,
            "Multi-variance-component REML optimization did not reach stationary convergence within the iteration limit.",
        )
    } else if mres.at_boundary {
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Info,
            metric,
            "One or more random variance components converged on the zero non-negativity boundary (sigma^2 = 0).",
        )
    } else {
        checklist_item(
            "REML convergence and variance boundaries",
            ChecklistStatus::Pass,
            metric,
            "Multi-variance-component REML variance optimization converged to an interior stationary point.",
        )
    };
    out.checklist.push(vc_check);
    Ok((mres.fixed_terms, mres.sigma2_error, mres.reml_log_lik, icc_subj, core))
}

pub(in crate::anova) fn unstructured_fallback_label(reason: UnstructuredFallbackReason) -> &'static str {
    match reason {
        UnstructuredFallbackReason::SingleSubject => "single-subject isotropic covariance fallback",
        UnstructuredFallbackReason::SmallSampleRankDeficient => "small-sample rank-deficient shrinkage fallback",
        UnstructuredFallbackReason::SingularCovarianceEstimate => "singular covariance boundary shrinkage fallback",
        UnstructuredFallbackReason::IterationLimitReached => "iteration-budget regularized iterate fallback",
    }
}

pub(in crate::anova) fn build_matrix_tab(id: &str, title: &str, labels: &[String], matrix: &[Vec<f64>], footnotes: Vec<String>) -> ResultTab {
    let mut tab = TabBuilder::new(id, title, ResultTabKind::CovarianceMatrix).headers(labels.iter().cloned()).footnotes(footnotes);
    for (label, row) in labels.iter().zip(matrix.iter()) {
        tab.push_row(label.clone(), row.iter().map(|&v| num_cell(v)));
    }
    tab.build()
}

#[allow(clippy::too_many_arguments)]
pub(in crate::anova) fn emit_unstructured_rm_reml(
    out: &mut ResultSheet,
    x_mat: &DenseMatrix,
    y_vec: &[f64],
    cluster_ids: &[usize],
    tp_ids: &[usize],
    tp_labels: &[String],
    term_slices: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
) -> Result<(Vec<FactorialAnovaTerm>, f64, f64, RemlContrastCore), StatsError> {
    let (ures, core) = fit_unstructured_rm_reml_with_method_and_core(x_mat, y_vec, cluster_ids, tp_ids, tp_labels, term_slices, df_method)?;
    push_scalar(out, "REML mean diagonal variance", None, ures.mean_diagonal_variance);
    let ll_full = push_reml_log_lik_scalars(out, ures.reml_log_lik, core.n_minus_p);
    push_scalar(out, "REML AIC", None, ures.aic);
    push_scalar(out, "REML BIC", None, ures.bic);
    push_reml_df_scalars(out, &ures.fixed_terms, &ures.satterthwaite_df, &ures.kenward_roger_df);

    let mut dropped_labels = Vec::new();
    for (idx, lbl) in tp_labels.iter().enumerate() {
        if !ures.active_timepoint_indices.contains(&idx) {
            dropped_labels.push(lbl.clone());
        }
    }

    let mut footnotes = vec![format!(
        "REML log-likelihood (full) = {ll_full:.4} (constant-omitted = {:.4}); AIC = {:.4}, BIC = {:.4}. {REML_LL_CONVENTION_NOTE}",
        ures.reml_log_lik, ures.aic, ures.bic
    )];
    if !dropped_labels.is_empty() {
        footnotes.push(format!("Excluded all-missing timepoint(s): {}.", dropped_labels.join(", ")));
    }
    if let Some(reason) = ures.fallback_reason {
        footnotes.push(format!("Regularized SPD covariance used ({}).", unstructured_fallback_label(reason)));
    }

    out.tabs.push(build_matrix_tab(
        "unstructured-reml-covariance",
        "Estimated residual covariance matrix (REML)",
        &ures.timepoint_labels,
        &ures.covariance_matrix,
        footnotes.clone(),
    ));
    out.tabs.push(build_matrix_tab(
        "unstructured-reml-correlation",
        "Estimated residual correlation matrix (REML)",
        &ures.timepoint_labels,
        &ures.correlation_matrix,
        footnotes,
    ));

    let status = if ures.fallback_reason.is_some() || !dropped_labels.is_empty() { ChecklistStatus::Warn } else { ChecklistStatus::Info };
    let mut explanation = String::from(
        "Fitted unstructured t x t repeated-measures residual covariance by Cholesky REML with Fai-Cornelius Satterthwaite and Kenward-Roger degrees of freedom.",
    );
    if !dropped_labels.is_empty() {
        explanation.push_str(&format!(" Excluded all-missing timepoint(s): {}.", dropped_labels.join(", ")));
    }
    if let Some(reason) = ures.fallback_reason {
        explanation.push_str(&format!(" Engaged {}.", unstructured_fallback_label(reason)));
    }
    out.checklist.push(checklist_item(
        "Unstructured covariance REML",
        status,
        Some(format!(
            "t = {}, REML logL = {:.2}, mean diag var = {:.4}",
            ures.timepoint_labels.len(),
            ures.reml_log_lik,
            ures.mean_diagonal_variance
        )),
        explanation,
    ));

    let df_sum: f64 = ures.fixed_terms.iter().map(|t| t.df).sum();
    let df_resid = ((y_vec.len() as f64) - 1.0 - df_sum).max(1.0);
    Ok((ures.fixed_terms, ures.mean_diagonal_variance, df_resid, core))
}

#[allow(clippy::too_many_arguments)]
pub(in crate::anova) fn emit_ar1_rm_reml(
    out: &mut ResultSheet,
    x_mat: &DenseMatrix,
    y_vec: &[f64],
    cluster_ids: &[usize],
    tp_ids: &[usize],
    tp_labels: &[String],
    term_slices: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
) -> Result<(Vec<FactorialAnovaTerm>, f64, f64, RemlContrastCore), StatsError> {
    let (ares, core) = fit_ar1_rm_reml_with_options_and_core(x_mat, y_vec, cluster_ids, tp_ids, tp_labels, None, term_slices, df_method, 80)?;
    push_scalar(out, "REML sigma^2 (AR1)", None, ares.sigma2);
    push_scalar(out, "REML rho (AR1)", None, ares.rho);
    if ares.rho_sign_unidentifiable {
        push_scalar(out, "REML rho^2 (AR1 even-lag)", None, ares.rho * ares.rho);
    }
    let ll_full = push_reml_log_lik_scalars(out, ares.reml_log_lik, core.n_minus_p);
    push_scalar(out, "REML AIC", None, ares.aic);
    push_scalar(out, "REML BIC", None, ares.bic);
    push_reml_df_scalars(out, &ares.fixed_terms, &ares.satterthwaite_df, &ares.kenward_roger_df);

    let mut dropped_labels = Vec::new();
    for (idx, lbl) in tp_labels.iter().enumerate() {
        if !ares.active_timepoint_indices.contains(&idx) {
            dropped_labels.push(lbl.clone());
        }
    }

    let mut footnotes = vec![String::from(REML_LL_CONVENTION_NOTE)];
    if !dropped_labels.is_empty() {
        footnotes.push(format!("Excluded all-missing timepoint(s): {}.", dropped_labels.join(", ")));
    }
    let two_timepoints = ares.timepoint_labels.len() == 2;
    if ares.two_timepoint_cs_equivalent {
        footnotes.push(String::from(
            "With two equally spaced timepoints and non-negative correlation (rho >= 0), AR(1) covariance is mathematically equivalent to Compound Symmetry.",
        ));
    } else if two_timepoints {
        footnotes.push(String::from(
            "With two equally spaced timepoints and negative correlation (rho < 0), AR(1) permits negative within-subject correlation whereas random-intercept Compound Symmetry constrains subject variance >= 0.",
        ));
    }
    if ares.rho_sign_unidentifiable {
        footnotes.push(String::from(
            "Only even within-subject time lags were observed; the sign of rho and odd-lag correlations/covariances are unidentifiable (identical REML likelihood for +rho and -rho). Reported |rho| is the canonical non-negative representative alongside identifiable even-lag correlation rho^2; odd-lag matrix entries are blank (unidentifiable).",
        ));
    }
    if ares.at_boundary {
        footnotes.push(String::from("Lag-1 autocorrelation rho reached the bounded transformed search limit (|rho| near 1)."));
    }

    let rho_row_label = if ares.rho_sign_unidentifiable { "Autocorrelation (|rho|; sign unidentifiable)" } else { "Autocorrelation (rho)" };
    let mut param_tab = TabBuilder::new("ar1-reml", "Mixed-effects REML AR(1) covariance", ResultTabKind::ParametersAndConfidenceIntervals)
        .headers(["Parameter", "Estimate"])
        .row("Residual variance (sigma^2)", [text_cell("Residual variance (sigma^2)"), num_cell(ares.sigma2)])
        .row(rho_row_label, [text_cell(rho_row_label), num_cell(ares.rho)]);
    if ares.rho_sign_unidentifiable {
        param_tab.push_row("Even-lag correlation (rho^2)", [text_cell("Even-lag correlation (rho^2)"), num_cell(ares.rho * ares.rho)]);
    }
    param_tab
        .push_row("REML log-likelihood (constant omitted)", [text_cell("REML log-likelihood (constant omitted)"), num_cell(ares.reml_log_lik)])
        .push_row("REML log-likelihood (full)", [text_cell("REML log-likelihood (full)"), num_cell(ll_full)])
        .push_row("AIC (REML)", [text_cell("AIC (REML)"), num_cell(ares.aic)])
        .push_row("BIC (REML)", [text_cell("BIC (REML)"), num_cell(ares.bic)]);
    let param_tab = param_tab.footnotes(footnotes.clone()).build();
    out.tabs.push(param_tab);

    out.tabs.push(build_matrix_tab(
        "ar1-reml-covariance",
        "Estimated AR(1) residual covariance matrix (REML)",
        &ares.timepoint_labels,
        &ares.covariance_matrix,
        footnotes.clone(),
    ));
    out.tabs.push(build_matrix_tab(
        "ar1-reml-correlation",
        "Estimated AR(1) residual correlation matrix (REML)",
        &ares.timepoint_labels,
        &ares.correlation_matrix,
        footnotes,
    ));

    let status =
        if ares.at_boundary || !dropped_labels.is_empty() || ares.rho_sign_unidentifiable { ChecklistStatus::Warn } else { ChecklistStatus::Info };
    let mut explanation = String::from(
        "Fitted first-order autoregressive AR(1) repeated-measures residual covariance (corr = rho^|i-j|) by profile REML with Fai-Cornelius Satterthwaite and Kenward-Roger degrees of freedom.",
    );
    if ares.two_timepoint_cs_equivalent {
        explanation.push_str(" Two equally spaced timepoints (rho >= 0): mathematically equivalent to Compound Symmetry.");
    } else if two_timepoints {
        explanation.push_str(
            " Two equally spaced timepoints with negative correlation (rho < 0): AR(1) permits negative within-subject correlation whereas random-intercept Compound Symmetry constrains subject variance >= 0.",
        );
    }
    if ares.rho_sign_unidentifiable {
        explanation.push_str(
            " Only even within-subject lags were observed, so the sign of rho and odd-lag entries are unidentifiable; |rho| is reported as the canonical non-negative representative and even-lag correlation rho^2 is identifiable.",
        );
    }
    if !dropped_labels.is_empty() {
        explanation.push_str(&format!(" Excluded all-missing timepoint(s): {}.", dropped_labels.join(", ")));
    }
    if ares.at_boundary {
        explanation.push_str(" Autocorrelation rho converged at the bounded search limit.");
    }
    let metric = if ares.rho_sign_unidentifiable {
        format!(
            "|rho| = {:.4} (sign unidentifiable), rho^2 = {:.4}, sigma^2 = {:.4}, REML logL = {:.2}, AIC = {:.2}, BIC = {:.2}",
            ares.rho,
            ares.rho * ares.rho,
            ares.sigma2,
            ares.reml_log_lik,
            ares.aic,
            ares.bic
        )
    } else {
        format!(
            "rho = {:.4}, sigma^2 = {:.4}, REML logL = {:.2}, AIC = {:.2}, BIC = {:.2}",
            ares.rho, ares.sigma2, ares.reml_log_lik, ares.aic, ares.bic
        )
    };
    out.checklist.push(checklist_item("AR(1) covariance REML", status, Some(metric), explanation));

    let df_resid = core.n_minus_p;
    Ok((ares.fixed_terms, ares.sigma2, df_resid, core))
}

pub(in crate::anova) struct RemlEffectDesign {
    pub(in crate::anova) x_mat: DenseMatrix,
    pub(in crate::anova) subsets: Vec<Vec<usize>>,
    pub(in crate::anova) factor_basis: Vec<Vec<Vec<f64>>>,
    pub(in crate::anova) terms: Vec<(String, usize, usize)>,
    pub(in crate::anova) observed_cells: BTreeSet<Vec<usize>>,
}

pub(in crate::anova) fn build_reml_effect_design(
    obs_cells: &[Vec<usize>],
    factor_names: &[String],
    factor_levels: &[Vec<String>],
    max_interaction_order: usize,
) -> Result<RemlEffectDesign, StatsError> {
    let n_obs = obs_cells.len();
    let level_counts: Vec<usize> = factor_levels.iter().map(Vec::len).collect();
    let (subsets, expected_cols) = plan_factorial_design_subsets(n_obs, &level_counts, max_interaction_order)?;
    let factor_basis: Vec<Vec<Vec<f64>>> = factor_levels.iter().map(|levels| sum_contrast_vectors(levels.len())).collect();
    let obs_dummy: Vec<(Vec<usize>, f64)> = obs_cells.iter().map(|c| (c.clone(), 0.0)).collect();
    let mut cols: Vec<Vec<f64>> = Vec::with_capacity(expected_cols);
    cols.push(vec![1.0_f64; n_obs]);
    let mut terms = Vec::with_capacity(subsets.len());
    for sub in &subsets {
        let col_start = cols.len();
        let prod_cols = kronecker_term_columns(&obs_dummy, &factor_basis, sub);
        let col_count = prod_cols.len();
        cols.extend(prod_cols);
        let name = sub.iter().map(|&idx| factor_names[idx].as_str()).collect::<Vec<_>>().join(" × ");
        terms.push((name, col_start, col_count));
    }
    let x_mat = columns_to_matrix(&cols, n_obs)?;
    let observed_cells: BTreeSet<Vec<usize>> = obs_cells.iter().cloned().collect();
    Ok(RemlEffectDesign { x_mat, subsets, factor_basis, terms, observed_cells })
}

#[allow(clippy::too_many_arguments)]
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

    let (fixed_terms, sigma2_e, df_resid, reml_core, model_desc) = match anova_spec.residual_covariance {
        ResidualCovariance::Unstructured => {
            let (terms, ms_e, df_r, core) = emit_unstructured_rm_reml(
                out,
                &x_mat,
                &scan.y_vec,
                &scan.subj_ids,
                &scan.cond_ids,
                &cond_labels,
                &term_slices,
                anova_spec.df_method,
            )?;
            (terms, ms_e, df_r, core, "unstructured repeated-measures residual covariance")
        }
        ResidualCovariance::Ar1 => {
            let (terms, ms_e, df_r, core) =
                emit_ar1_rm_reml(out, &x_mat, &scan.y_vec, &scan.subj_ids, &scan.cond_ids, &cond_labels, &term_slices, anova_spec.df_method)?;
            (terms, ms_e, df_r, core, "first-order autoregressive AR(1) repeated-measures residual covariance")
        }
        ResidualCovariance::CompoundSymmetry => {
            let (terms, ms_e, _, _, core) =
                emit_random_intercept_reml(out, &x_mat, &scan.y_vec, &scan.subj_ids, &term_slices, anova_spec.df_method, p_fmt, confidence.alpha())?;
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
                append_one_way_multiplicity(out, &inputs, rm.ms_residual, rm.df_residual, rm.ss_total, &anova_spec.multiplicity, p_fmt, confidence)?;
            }
            if is_lognormal {
                augment_pairwise_tabs_with_lognormal_ratios(out, confidence);
            }

            let sph_status = if rm.sphericity.greenhouse_geisser_eps < 0.75 { ChecklistStatus::Warn } else { ChecklistStatus::Pass };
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
                ChecklistStatus::Pass,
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
    sanitize_result_sheet_floats(out)?;
    Ok(out.clone())
}

pub(in crate::anova) fn spec_selected_from_sheet(sheet: &ResultSheet) -> Vec<usize> {
    sheet.analysis.selected_data_sets.clone()
}

pub(in crate::anova) type ExtractedOneWayInputs = (Vec<GroupComparisonInput>, Option<OneWayAnovaResult>, Vec<Vec<f64>>, Vec<(String, usize)>, usize);

pub(in crate::anova) fn extract_one_way_inputs(
    sheet: &DataSheet,
    selected: &[usize],
    method: OneWayMethod,
    confidence: ConfidenceLevel,
) -> Result<ExtractedOneWayInputs, StatsError> {
    match &sheet.archetype {
        TableArchetype::Column(col_tab) => {
            let _ = try_resolve_selected_indices(selected, col_tab.data_sets.len())?;
        }
        TableArchetype::MultipleVariables(mv) => {
            let _ = try_resolve_selected_indices(selected, mv.variables.len())?;
        }
        other => return Err(StatsError::IncompatibleTable { analysis: "one-way ANOVA", actual: other.kind() }),
    }
    if let TableArchetype::Column(col_tab) = &sheet.archetype
        && col_tab.subcolumn_mode.supports_parametric_moments()
    {
        if matches!(method, OneWayMethod::LognormalOrdinary | OneWayMethod::LognormalWelchBf | OneWayMethod::TrimmedMeansAnova) {
            return Err(StatsError::RequiresRawReplicates);
        }
        let indices = try_resolve_selected_indices(selected, col_tab.data_sets.len())?;
        let mut inputs = Vec::with_capacity(indices.len());
        let mut excluded_total = 0_usize;
        for idx in indices {
            let ds = &col_tab.data_sets[idx];
            excluded_total += ds.cells.iter().flatten().filter(|c| c.excluded).count();
            let mut points = Vec::new();
            for (r, subs) in ds.cells.iter().enumerate() {
                if let (Some(c0), Some(c1), Some(c2)) = (subs.first(), subs.get(1), subs.get(2))
                    && !c0.excluded
                    && !c1.excluded
                    && !c2.excluded
                    && c0.active_number().is_some()
                    && let CellValue::Number(raw_n) = c2.value
                    && !raw_n.is_finite()
                {
                    return Err(StatsError::InvalidParameter { name: "group_n", value: raw_n });
                }
                match col_tab.summarized_point(r, idx) {
                    Ok(Some(pt)) => points.push(pt),
                    Ok(None) => {}
                    Err(SummaryPointError::SampleSizeBelowOne { n }) => {
                        return Err(StatsError::InvalidParameter { name: "group_n", value: n });
                    }
                    Err(err) => return Err(StatsError::SummaryPoint(err)),
                }
            }
            if points.is_empty() {
                return Err(StatsError::InsufficientSampleSize { context: "pre-summarized group", required: 2, actual: 0 });
            }
            let pooled = crate::column::summarize_pre_summarized_points(&ds.title, &points, ConfidenceLevel::DEFAULT_95)?;
            inputs.push(GroupComparisonInput {
                index: idx,
                label: ds.title.clone(),
                n: pooled.total_n,
                mean: pooled.mean,
                sd: pooled.sd.unwrap_or(0.0),
            });
        }
        return Ok((inputs, None, Vec::new(), Vec::new(), excluded_total));
    }

    let mut cols = extract_numeric_columns(sheet, selected)?;
    if selected.is_empty() {
        // Analysing every data set skips those without a single active numeric value (for example
        // a blank trailing column); an explicitly selected empty data set still fails below.
        cols.retain(|c| !c.values.is_empty());
    }
    let excluded_total: usize = cols.iter().map(|c| c.excluded_count).sum();
    let ignored_non_numeric: Vec<(String, usize)> =
        cols.iter().filter(|c| c.non_numeric_count > 0).map(|c| (c.label.clone(), c.non_numeric_count)).collect();
    let is_lognormal = matches!(method, OneWayMethod::LognormalOrdinary | OneWayMethod::LognormalWelchBf);
    let raw_slices: Vec<Vec<f64>> = if is_lognormal {
        let mut out_logs = Vec::with_capacity(cols.len());
        for c in &cols {
            out_logs.push(validate_and_ln_transform(&c.values, "lognormal_x")?);
        }
        out_logs
    } else {
        cols.iter().map(|c| c.values.clone()).collect()
    };
    let paired: Vec<(&str, &[f64])> = cols.iter().zip(raw_slices.iter()).map(|(c, v)| (c.label.as_str(), v.as_slice())).collect();
    if matches!(method, OneWayMethod::KruskalWallis | OneWayMethod::TrimmedMeansAnova) {
        if cols.len() < 2 {
            return Err(StatsError::InsufficientSampleSize { context: "ANOVA groups", required: 2, actual: cols.len() });
        }
        let mut inputs = Vec::with_capacity(cols.len());
        for col in &cols {
            validate_finite_slice(&col.values)?;
            let m = SummaryMoments::from_slice(&col.values)?;
            inputs.push(GroupComparisonInput {
                index: col.index,
                label: col.label.clone(),
                n: col.values.len() as f64,
                mean: m.mean,
                sd: m.sample_sd().unwrap_or(0.0),
            });
        }
        return Ok((inputs, None, raw_slices, ignored_non_numeric, excluded_total));
    }
    let res = ordinary_one_way_anova(&paired, confidence)?;
    let inputs = cols
        .iter()
        .enumerate()
        .map(|(i, c)| GroupComparisonInput {
            index: c.index,
            label: c.label.clone(),
            n: res.group_n[i] as f64,
            mean: res.group_means[i],
            sd: res.group_sds[i],
        })
        .collect();
    Ok((inputs, Some(res), raw_slices, ignored_non_numeric, excluded_total))
}

pub(in crate::anova) fn build_lognormal_group_summary_tab(id: &str, title: &str, log_inputs: &[GroupComparisonInput]) -> ResultTab {
    let mut tab =
        TabBuilder::new(id, title, ResultTabKind::DescriptiveSummary).headers(["N", "Geometric Mean", "Geometric SD Factor", "Mean (ln)", "SD (ln)"]);
    for g in log_inputs {
        tab.push_row(g.label.clone(), [num_cell(g.n), num_cell(g.mean.exp()), num_cell(g.sd.exp()), num_cell(g.mean), num_cell(g.sd)]);
    }
    tab.build()
}

pub(in crate::anova) fn augment_pairwise_tabs_with_lognormal_ratios(out: &mut ResultSheet, confidence: ConfidenceLevel) {
    let pct = confidence.percent();
    for tab in &mut out.tabs {
        if tab.kind != ResultTabKind::MultipleComparisons || tab.column_headers.first().map(String::as_str) != Some("Mean Diff.") {
            continue;
        }
        tab.column_headers[0] = String::from("Log Mean Diff.");
        let ci_col = tab.column_headers.iter().position(|h| h.contains("CI of Diff."));
        if let Some(ci_idx) = ci_col {
            tab.column_headers[ci_idx] = format!("{pct}% CI of Log Diff.");
        }
        tab.column_headers.push(String::from("Geometric Mean Ratio (A / B)"));
        tab.column_headers.push(format!("{pct}% CI of Ratio"));
        for row in &mut tab.rows {
            let ratio_cell = match row.first() {
                Some(ResultCell::Number { value: diff, .. }) if diff.is_finite() => {
                    let r = diff.exp();
                    if r.is_finite() { num_cell(r) } else { ResultCell::Empty }
                }
                _ => ResultCell::Empty,
            };
            let ratio_ci_cell = match ci_col.and_then(|idx| row.get(idx)) {
                Some(ResultCell::ConfidenceInterval { lower: CiBound::Finite(lower), upper: CiBound::Finite(upper) }) => {
                    let lo = lower.exp();
                    let hi = upper.exp();
                    if lo.is_finite() && hi.is_finite() { ci_cell(lo, hi) } else { ResultCell::Empty }
                }
                _ => ResultCell::Empty,
            };
            row.push(ratio_cell);
            row.push(ratio_ci_cell);
        }
        tab.footnotes.push(String::from(
            "Back-transformed geometric mean ratios (GM_A / GM_B = exp(log mean diff.)) and asymmetric confidence intervals exp(CI_log) are computed from natural-log-scale contrasts.",
        ));
    }
}

pub(in crate::anova) fn build_variance_homogeneity_tab(
    vt: &VarianceHomogeneityResult,
    is_summary: bool,
    p_fmt: PValueFormat,
    alpha: f64,
) -> ResultTab {
    let mut tab = TabBuilder::new("variance-homogeneity", "Test for homogeneity of variances", ResultTabKind::Diagnostics).headers([
        "Statistic",
        "DFn / df",
        "DFd",
        "P value",
        "Status",
    ]);
    if vt.available && vt.brown_forsythe_p.is_finite() {
        let status = |p: f64| text_cell(if p >= alpha { "Equal variances not rejected" } else { "Variances differ" });
        tab.push_row(
            "Brown-Forsythe",
            [
                num_cell(vt.brown_forsythe_f),
                num_cell(vt.brown_forsythe_df1),
                num_cell(vt.brown_forsythe_df2),
                p_cell_at_alpha(vt.brown_forsythe_p, p_fmt, alpha),
                status(vt.brown_forsythe_p),
            ],
        );
        tab.push_row(
            "Bartlett",
            [
                num_cell(vt.bartlett_chi2),
                num_cell(vt.bartlett_df),
                ResultCell::Empty,
                p_cell_at_alpha(vt.bartlett_p, p_fmt, alpha),
                status(vt.bartlett_p),
            ],
        );
    } else {
        let unavail_status = if is_summary { "Not computable from summary statistics" } else { "Not computable (group n < 2)" };
        tab.push_row(
            "Brown-Forsythe",
            [ResultCell::Empty, num_cell(vt.brown_forsythe_df1), num_cell(vt.brown_forsythe_df2), ResultCell::Empty, text_cell(unavail_status)],
        );
        tab.push_row("Bartlett", [ResultCell::Empty, num_cell(vt.bartlett_df), ResultCell::Empty, ResultCell::Empty, text_cell(unavail_status)]);
    }
    if !vt.available {
        tab.push_footnote(if is_summary {
            "Brown-Forsythe and Bartlett variance homogeneity tests cannot be computed from pre-summarized Mean/SD/N data; raw replicate observations are required."
        } else {
            "Brown-Forsythe and Bartlett variance homogeneity tests are not computable when any group has fewer than 2 observations."
        });
    }
    tab.build()
}

pub(in crate::anova) fn build_one_way_tab(
    res: &OneWayAnovaResult,
    include_effect: bool,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> ResultTab {
    let mut headers = vec![String::from("SS"), String::from("df"), String::from("MS"), String::from("F"), String::from("P value")];
    if include_effect {
        headers.push(String::from("Eta squared"));
        headers.push(format!("{}% CI (partial eta2)", confidence.percent()));
        headers.push(String::from("Omega squared"));
        headers.push(String::from("Cohen's f"));
    }
    let mut row_treat = vec![
        num_cell(res.ss_between),
        num_cell(res.df_between),
        num_cell(res.ms_between),
        num_cell(res.f_statistic),
        p_cell_at_alpha(res.p_value, p_fmt, confidence.alpha()),
    ];
    let mut row_resid = vec![num_cell(res.ss_within), num_cell(res.df_within), num_cell(res.ms_within), ResultCell::Empty, ResultCell::Empty];
    let mut row_total = vec![num_cell(res.ss_total), num_cell(res.df_total), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty];
    if include_effect {
        row_treat.extend([
            num_cell(res.effect_sizes.eta_squared),
            opt_ci_cell(res.effect_sizes.partial_eta_squared_ci),
            num_cell(res.effect_sizes.omega_squared),
            num_cell(res.effect_sizes.cohens_f),
        ]);
        row_resid.extend(vec![ResultCell::Empty; 4]);
        row_total.extend(vec![ResultCell::Empty; 4]);
    }
    TabBuilder::new("anova-table", "ANOVA summary", ResultTabKind::AnovaTable)
        .headers(headers)
        .row("Treatment (between columns)", row_treat)
        .row("Residual (within columns)", row_resid)
        .row("Total", row_total)
        .build()
}

#[allow(clippy::too_many_arguments)]
pub(in crate::anova) fn append_one_way_multiplicity(
    out: &mut ResultSheet,
    inputs: &[GroupComparisonInput],
    ms_within: f64,
    df_within: f64,
    ss_total: f64,
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let _ = crate::multiplicity::validate_multiplicity_family_spec(mult)?;
    if mult.method == MultiplicityMethod::LinearTrend {
        let trend = linear_trend_test(inputs, ms_within, df_within)?;
        let r_squared = if ss_total > 0.0 { (trend.ss_trend / ss_total).clamp_or_lo(0.0, 1.0) } else { trend.r_squared };
        push_scalar(out, "Linear trend F", None, trend.f_statistic);
        push_scalar(out, "Linear trend P", None, trend.p_value);
        out.tabs.push(
            TabBuilder::new("linear-trend", "Test for linear trend", ResultTabKind::MultipleComparisons)
                .headers(["Slope", "R squared", "F", "P value"])
                .row(
                    "Linear trend",
                    [
                        num_cell(trend.slope_estimate),
                        num_cell(r_squared),
                        num_cell(trend.f_statistic),
                        p_cell_at_alpha(trend.p_value, p_fmt, confidence.alpha()),
                    ],
                )
                .build(),
        );
        return Ok(());
    }
    let details = compare_groups_pairwise_with_confidence(inputs, ms_within, df_within, mult, confidence)?;
    push_pairwise_outputs(out, &details, "Multiple comparisons", p_fmt, confidence);
    Ok(())
}

fn validate_rm_parametric_multiplicity(method: MultiplicityMethod) -> Result<(), StatsError> {
    if matches!(
        method,
        MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3 | MultiplicityMethod::DunnRankSum
    ) {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "repeated-measures parametric post-hoc procedure (None, TukeyHsd, NewmanKeuls, Scheffe, Dunnett, Bonferroni, Sidak, HolmSidak, FisherLsd, LinearTrend, or FDR)",
        });
    }
    Ok(())
}

/// Pairwise unequal-variance Welch–Satterthwaite comparisons against a designated control arm
/// using Dunnett's (1955) multivariate-*t* with heteroscedastic variance-ratio correlation loadings.
fn append_welch_dunnett_vs_control(
    out: &mut ResultSheet,
    inputs: &[GroupComparisonInput],
    control_column: usize,
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    if !mult.threshold.is_finite() || mult.threshold <= 0.0 || mult.threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "threshold", value: mult.threshold });
    }
    let ctrl_pos = inputs
        .iter()
        .position(|g| g.index == control_column)
        .ok_or(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })?;
    let ctrl = &inputs[ctrl_pos];
    let treats: Vec<&GroupComparisonInput> = inputs.iter().enumerate().filter(|&(i, _)| i != ctrl_pos).map(|(_, g)| g).collect();
    if treats.is_empty() {
        return Ok(());
    }
    let loadings: Vec<f64> = treats
        .iter()
        .map(|tr| {
            // Scale both SDs by their maximum so the variance ratio is exact at any finite scale.
            let s_max = ctrl.sd.max(tr.sd);
            let (v0, sum_v) = if s_max > 0.0 && s_max.is_finite() {
                let (sc, st) = (ctrl.sd / s_max, tr.sd / s_max);
                let (v0, vi) = ((sc * sc) / ctrl.n, (st * st) / tr.n);
                (v0, v0 + vi)
            } else {
                (0.0, 0.0)
            };
            if sum_v > 0.0 && v0 > 0.0 { (v0 / sum_v).sqrt().clamp_or_lo(0.0, 0.999_999) } else { std::f64::consts::FRAC_1_SQRT_2 }
        })
        .collect();
    let ci_alpha = confidence.alpha();
    let mut details = Vec::with_capacity(treats.len());
    for tr in treats {
        let diff = tr.mean - ctrl.mean;
        let (se, df) = welch_pair_se_df(tr, ctrl);
        let (t_stat, raw_p, adj_p) = if se > 0.0 {
            let t = diff / se;
            let rp = student_t_two_sided_p(t, df)?;
            let ap = if loadings.len() == 1 { rp } else { dunnett_two_sided_p_loadings(t.abs(), df, &loadings)? };
            (t, rp, ap)
        } else {
            let (st, p) = zero_se_pair(diff, false);
            (st, p, p)
        };
        let ci = if mult.report_confidence_intervals {
            let crit = if loadings.len() == 1 {
                student_t_two_sided_isf(ci_alpha.clamp_or_lo(1e-12, 0.9999), df)?
            } else {
                dunnett_two_sided_crit_loadings(ci_alpha, df, &loadings)?
            };
            Some((diff - crit * se, diff + crit * se))
        } else {
            None
        };
        let sig_alpha = mult.effective_significance_alpha(ci_alpha);
        details.push(mark_pair_significance(
            PairwiseComparisonDetail {
                group_a: tr.index,
                group_b: ctrl.index,
                label_a: tr.label.clone(),
                label_b: ctrl.label.clone(),
                mean_diff: diff,
                se_diff: se,
                statistic: t_stat,
                df,
                raw_p,
                adjusted_p_or_q: adj_p,
                is_fdr_q: false,
                ci,
                significant: false,
                significance_alpha: Some(sig_alpha),
            },
            sig_alpha,
        ));
    }
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons",
        "Multiple comparisons (Welch Dunnett vs. control)",
        p_fmt,
        confidence,
        Some(String::from("Unequal-variance Welch t comparisons versus control column with heteroscedastic Dunnett loadings and Satterthwaite df.")),
    );
    Ok(())
}

/// Heteroscedastic polynomial linear-trend contrast with Welch–Satterthwaite denominator df.
fn append_welch_linear_trend(out: &mut ResultSheet, inputs: &[GroupComparisonInput], p_fmt: PValueFormat, alpha: f64) -> Result<(), StatsError> {
    let k = inputs.len();
    if k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "linear trend groups", required: 2, actual: k });
    }
    let kf = k as f64;
    let mut est = 0.0_f64;
    // Scale by the largest finite SD; an overflowed (`+Inf`) or `NaN` SD stays non-finite so the
    // Satterthwaite combination reports `se = +Inf` (F = 0, P = 1) or `NaN` instead of dropping it.
    let finite_max = inputs.iter().map(|g| g.sd).filter(|s| s.is_finite()).fold(0.0_f64, f64::max);
    let scale = if finite_max > 0.0 { finite_max } else { 1.0 };
    let mut terms = Vec::with_capacity(k);
    for (j, g) in inputs.iter().enumerate() {
        let c = (j as f64) - 0.5 * (kf - 1.0);
        let sd_s = g.sd / scale;
        let v = if c == 0.0 { 0.0 } else { c * c * (sd_s * sd_s) / g.n };
        terms.push((v, (g.n - 1.0).max(1.0)));
        est += c * g.mean;
    }
    let (se_scaled, df) = welch_satterthwaite_terms(&terms);
    let se = scale * se_scaled;
    let f_stat = if se.is_nan() || est.is_nan() {
        f64::NAN
    } else if se > 0.0 {
        (est / se).powi(2)
    } else if est.abs() > 0.0 {
        f64::INFINITY
    } else {
        0.0
    };
    let p_val = if f_stat.is_nan() {
        f64::NAN
    } else if f_stat.is_infinite() {
        0.0
    } else {
        f_sf(f_stat, 1.0, df)?
    };
    push_scalar(out, "Linear trend F", None, f_stat);
    push_scalar(out, "Linear trend P", None, p_val);
    out.tabs.push(
        TabBuilder::new("linear-trend", "Test for linear trend (Welch)", ResultTabKind::MultipleComparisons)
            .headers(["Contrast", "SE", "DFd", "F", "P value"])
            .row("Linear trend", [num_cell(est), num_cell(se), num_cell(df), num_cell(f_stat), p_cell_at_alpha(p_val, p_fmt, alpha)])
            .footnote("Heteroscedastic linear-trend contrast using per-group variances and Welch-Satterthwaite denominator df.")
            .build(),
    );
    Ok(())
}

fn append_welch_multiplicity(
    out: &mut ResultSheet,
    inputs: &[GroupComparisonInput],
    base: &OneWayAnovaResult,
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let family = crate::multiplicity::validate_multiplicity_family_spec(mult)?;
    let proc_req = MultiplicityProcedure::from(mult.method);
    match proc_req {
        MultiplicityProcedure::None => Ok(()),
        MultiplicityProcedure::DunnRankSum => Err(StatsError::IncompatibleAnalysisSpec {
            expected: "parametric unequal-variance or familywise/FDR post-hoc procedure (None, GamesHowell, TamhaneT2, DunnettT3, Dunnett, Bonferroni, Sidak, HolmSidak, FisherLsd, LinearTrend, or FDR)",
        }),
        MultiplicityProcedure::GamesHowell | MultiplicityProcedure::TamhaneT2 | MultiplicityProcedure::DunnettT3 => {
            let title = match proc_req {
                MultiplicityProcedure::GamesHowell => "Multiple comparisons (Games-Howell)",
                MultiplicityProcedure::TamhaneT2 => "Multiple comparisons (Tamhane's T2)",
                _ => "Multiple comparisons (Dunnett's T3)",
            };
            let details = compare_groups_pairwise_with_confidence(inputs, base.ms_within, base.df_within, mult, confidence)?;
            push_pairwise_outputs(out, &details, title, p_fmt, confidence);
            Ok(())
        }
        MultiplicityProcedure::TukeyKramer | MultiplicityProcedure::NewmanKeuls | MultiplicityProcedure::Duncan => {
            let sig_alpha = mult.effective_significance_alpha(confidence.alpha());
            let details = compare_groups_with_confidence(
                inputs,
                base.ms_within,
                base.df_within,
                MultiplicityProcedure::GamesHowell,
                sig_alpha,
                mult.report_confidence_intervals,
                confidence,
            )?;
            let note = String::from(
                "Pooled equal-variance studentized-range post-hoc procedure is invalid for Welch/Brown-Forsythe ANOVA; mapped to Games-Howell unequal-variance comparisons.",
            );
            push_pairwise_outputs_with_footnote(
                out,
                &details,
                "multiple-comparisons",
                "Multiple comparisons (Games-Howell fallback)",
                p_fmt,
                confidence,
                Some(note.clone()),
            );
            out.checklist.push(checklist_item(
                "Post-hoc multiplicity procedure",
                ChecklistStatus::Info,
                Some(String::from("Games-Howell unequal-variance fallback")),
                note,
            ));
            Ok(())
        }
        MultiplicityProcedure::Scheffe => {
            let pair_indices = resolve_family_pair_positions(inputs, &family)?;
            let mut pairs = Vec::with_capacity(pair_indices.len());
            for (i, j) in pair_indices {
                let (se, df) = welch_pair_se_df(&inputs[i], &inputs[j]);
                pairs.push((i, j, ContrastEstimate { diff: inputs[i].mean - inputs[j].mean, se, df, ctrl_var_pair: None, cov_vectors: None }));
            }
            let numbered_levels: Vec<(usize, String)> = inputs.iter().map(|g| (g.index, g.label.clone())).collect();
            let level_means: Vec<Option<f64>> = inputs.iter().map(|g| Some(g.mean)).collect();
            let (details, _) = compare_contrast_family(ContrastFamilyEval {
                levels: &numbered_levels,
                level_means: &level_means,
                mult_spec: mult,
                confidence,
                n_slices: 1,
                pairs,
            })?;
            push_pairwise_outputs_with_footnote(
                out,
                &details,
                "multiple-comparisons",
                "Multiple comparisons (Welch Scheffe)",
                p_fmt,
                confidence,
                Some(String::from(
                    "Per-pair Welch unequal-variance t tests with Welch-Satterthwaite degrees of freedom and Scheffe simultaneous adjustment (df1 = k - 1).",
                )),
            );
            Ok(())
        }
        MultiplicityProcedure::Dunnett { control_column } => append_welch_dunnett_vs_control(out, inputs, control_column, mult, p_fmt, confidence),
        MultiplicityProcedure::LinearTrend => append_welch_linear_trend(out, inputs, p_fmt, confidence.alpha()),
        MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::FisherLsd
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => {
            let k = inputs.len();
            let pair_indices: Vec<(usize, usize)> = match family {
                crate::multiplicity::MultiplicityFamilySelection::ControlVsAll(ctrl) => {
                    let ctrl_pos = inputs
                        .iter()
                        .position(|g| g.index == ctrl)
                        .ok_or(StatsError::InvalidParameter { name: "control_column", value: ctrl as f64 })?;
                    (0..k).filter(|&i| i != ctrl_pos).map(|i| (i, ctrl_pos)).collect()
                }
                crate::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
                    crate::multiplicity::resolve_selected_pair_positions(pairs, |idx| inputs.iter().position(|g| g.index == idx))?
                }
                crate::multiplicity::MultiplicityFamilySelection::AllPairs => {
                    let mut pairs = Vec::with_capacity(k * k.saturating_sub(1) / 2);
                    for i in 0..k {
                        for j in (i + 1)..k {
                            pairs.push((i, j));
                        }
                    }
                    pairs
                }
            };
            let mut entries = Vec::with_capacity(pair_indices.len());
            for (i, j) in pair_indices {
                let ga = &inputs[i];
                let gb = &inputs[j];
                let (se, df) = welch_pair_se_df(ga, gb);
                entries.push(NamedSliceContrast {
                    id_a: ga.index,
                    id_b: gb.index,
                    label_a: ga.label.as_str(),
                    label_b: gb.label.as_str(),
                    diff: ga.mean - gb.mean,
                    se,
                    df,
                });
            }
            let sig_alpha = mult.effective_significance_alpha(confidence.alpha());
            let details = compare_independent_contrast_family(&entries, proc_req, sig_alpha, confidence.alpha(), mult.report_confidence_intervals)?;
            push_pairwise_outputs_with_footnote(
                out,
                &details,
                "multiple-comparisons",
                "Multiple comparisons (Welch t tests)",
                p_fmt,
                confidence,
                Some(String::from(
                    "Per-pair Welch unequal-variance t tests with Welch-Satterthwaite degrees of freedom and requested multiplicity adjustment.",
                )),
            );
            Ok(())
        }
    }
}

/// Subject-level linear-trend contrast for complete repeated-measures designs without assuming
/// sphericity (`df = n - 1`; Maxwell & Delaney, 2004, ch. 11, pp. 546–549).
fn append_rm_subject_linear_trend(
    out: &mut ResultSheet,
    blocks: &[Vec<f64>],
    ss_total: f64,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(), StatsError> {
    let n = blocks.len();
    let k = blocks.first().map_or(0, Vec::len);
    if n < 2 || k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "repeated-measures linear trend", required: 2, actual: n.min(k) });
    }
    let nf = n as f64;
    let kf = k as f64;
    let center = 0.5 * (kf - 1.0);
    let weights: Vec<f64> = (0..k).map(|j| (j as f64) - center).collect();
    let sum_c2: f64 = weights.iter().map(|&c| c * c).sum();
    let slopes: Vec<f64> = blocks.iter().map(|row| row.iter().zip(weights.iter()).map(|(&y, &c)| y * c).sum::<f64>() / sum_c2).collect();
    let moments = SummaryMoments::from_slice(&slopes)?;
    let df = (n - 1) as f64;
    let se = moments.sample_sd().unwrap_or(0.0) / nf.sqrt();
    let (f_stat, p_val) = if se > 0.0 {
        let f = (moments.mean / se).powi(2);
        (f, f_sf(f, 1.0, df)?)
    } else if moments.mean != 0.0 {
        (f64::INFINITY, 0.0)
    } else {
        (0.0, 1.0)
    };
    let ss_trend = nf * moments.mean * moments.mean * sum_c2;
    let r_squared = if ss_total > 0.0 { (ss_trend / ss_total).clamp_or_lo(0.0, 1.0) } else { 0.0 };
    push_scalar(out, "Linear trend F", None, f_stat);
    push_scalar(out, "Linear trend P", None, p_val);
    out.tabs.push(
        TabBuilder::new("linear-trend", "Test for linear trend (paired contrast)", ResultTabKind::MultipleComparisons)
            .headers(["Slope", "SE", "DFd", "R squared", "F", "P value"])
            .row(
                "Linear trend",
                [num_cell(moments.mean), num_cell(se), num_cell(df), num_cell(r_squared), num_cell(f_stat), p_cell_at_alpha(p_val, p_fmt, alpha)],
            )
            .footnote("Subject-level linear-trend contrast without assuming sphericity (df = n - 1; Maxwell & Delaney, 2004, ch. 11).")
            .build(),
    );
    Ok(())
}

fn resolve_family_pair_positions(
    inputs: &[GroupComparisonInput],
    family: &crate::multiplicity::MultiplicityFamilySelection<'_>,
) -> Result<Vec<(usize, usize)>, StatsError> {
    let k = inputs.len();
    match family {
        crate::multiplicity::MultiplicityFamilySelection::ControlVsAll(ctrl) => {
            let ctrl_pos =
                inputs.iter().position(|g| g.index == *ctrl).ok_or(StatsError::InvalidParameter { name: "control_column", value: *ctrl as f64 })?;
            Ok((0..k).filter(|&i| i != ctrl_pos).map(|i| (i, ctrl_pos)).collect())
        }
        crate::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            crate::multiplicity::resolve_selected_pair_positions(pairs, |idx| inputs.iter().position(|g| g.index == idx))
        }
        crate::multiplicity::MultiplicityFamilySelection::AllPairs => {
            let mut pairs = Vec::with_capacity(k * k.saturating_sub(1) / 2);
            for i in 0..k {
                for j in (i + 1)..k {
                    pairs.push((i, j));
                }
            }
            Ok(pairs)
        }
    }
}

/// Non-sphericity subject-level paired-difference post-hoc family (`TukeyHsd`, `Dunnett`,
/// `NewmanKeuls`, `Scheffe`) on `df = n - 1` using individual contrast standard errors (Maxwell &
/// Delaney, 2004, ch. 11, pp. 542–554).
fn append_rm_non_sphericity_family_multiplicity(
    out: &mut ResultSheet,
    blocks: &[Vec<f64>],
    inputs: &[GroupComparisonInput],
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let family = crate::multiplicity::validate_multiplicity_family_spec(mult)?;
    let k = inputs.len();
    let n = blocks.len();
    let nf = n as f64;
    let df = (n - 1) as f64;
    let mut mapped_mult = mult.clone();
    let pairs = if let MultiplicityMethod::Dunnett { control_column } = mult.method {
        let ctrl_pos = inputs
            .iter()
            .position(|g| g.index == control_column)
            .ok_or(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })?;
        mapped_mult.method = MultiplicityMethod::Dunnett { control_column: ctrl_pos };
        let treats: Vec<usize> = (0..k).filter(|&i| i != ctrl_pos).collect();
        let m = treats.len();
        let mut diffs_by_treat: Vec<Vec<f64>> = Vec::with_capacity(m);
        let mut means_by_treat: Vec<f64> = Vec::with_capacity(m);
        for &tr in &treats {
            let diffs: Vec<f64> = blocks.iter().map(|row| row[tr] - row[ctrl_pos]).collect();
            let mom = SummaryMoments::from_slice(&diffs)?;
            means_by_treat.push(mom.mean);
            diffs_by_treat.push(diffs);
        }
        let denom = nf * df;
        let mut cov_mat = vec![vec![0.0_f64; m]; m];
        for a in 0..m {
            for b in a..m {
                let mut acc = 0.0_f64;
                for s in 0..n {
                    acc += (diffs_by_treat[a][s] - means_by_treat[a]) * (diffs_by_treat[b][s] - means_by_treat[b]);
                }
                let c = acc / denom;
                cov_mat[a][b] = c;
                cov_mat[b][a] = c;
            }
        }
        let mut out_pairs = Vec::with_capacity(m);
        for (a, &tr) in treats.iter().enumerate() {
            let mut unit = vec![0.0_f64; m];
            unit[a] = 1.0;
            let se = cov_mat[a][a].max(0.0).sqrt();
            out_pairs.push((
                tr,
                ctrl_pos,
                ContrastEstimate { diff: means_by_treat[a], se, df, ctrl_var_pair: None, cov_vectors: Some((unit, cov_mat[a].clone())) },
            ));
        }
        out_pairs
    } else {
        let pair_indices = resolve_family_pair_positions(inputs, &family)?;
        let mut out_pairs = Vec::with_capacity(pair_indices.len());
        for (i, j) in pair_indices {
            let diffs: Vec<f64> = blocks.iter().map(|row| row[i] - row[j]).collect();
            let moments = SummaryMoments::from_slice(&diffs)?;
            let se = moments.sample_sd().unwrap_or(0.0) / nf.sqrt();
            out_pairs.push((i, j, ContrastEstimate { diff: moments.mean, se, df, ctrl_var_pair: None, cov_vectors: None }));
        }
        out_pairs
    };
    let numbered_levels: Vec<(usize, String)> = inputs.iter().map(|g| (g.index, g.label.clone())).collect();
    let level_means: Vec<Option<f64>> = inputs.iter().map(|g| Some(g.mean)).collect();
    let (details, fam_note) = compare_contrast_family(ContrastFamilyEval {
        levels: &numbered_levels,
        level_means: &level_means,
        mult_spec: &mapped_mult,
        confidence,
        n_slices: 1,
        pairs,
    })?;
    let base_note = String::from(
        "Paired-difference contrasts across matched subjects using individual contrast standard errors without assuming sphericity (df = n - 1; Maxwell & Delaney, 2004, ch. 11).",
    );
    let note = match fam_note {
        Some(extra) => format!("{base_note} {extra}"),
        None => base_note,
    };
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons",
        "Multiple comparisons (paired contrasts)",
        p_fmt,
        confidence,
        Some(note),
    );
    Ok(())
}

/// Matched-pair difference *t* contrasts across complete RM subject blocks (`df = n - 1`), used when
/// sphericity is not assumed (`geisser_greenhouse = true`).
fn append_rm_paired_contrast_multiplicity(
    out: &mut ResultSheet,
    blocks: &[Vec<f64>],
    inputs: &[GroupComparisonInput],
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let family = crate::multiplicity::validate_multiplicity_family_spec(mult)?;
    let k = inputs.len();
    let n = blocks.len() as f64;
    let df = (blocks.len() - 1) as f64;
    let pair_indices: Vec<(usize, usize)> = match family {
        crate::multiplicity::MultiplicityFamilySelection::ControlVsAll(ctrl) => {
            let ctrl_pos =
                inputs.iter().position(|g| g.index == ctrl).ok_or(StatsError::InvalidParameter { name: "control_column", value: ctrl as f64 })?;
            (0..k).filter(|&i| i != ctrl_pos).map(|i| (i, ctrl_pos)).collect()
        }
        crate::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            crate::multiplicity::resolve_selected_pair_positions(pairs, |idx| inputs.iter().position(|g| g.index == idx))?
        }
        crate::multiplicity::MultiplicityFamilySelection::AllPairs => {
            let mut pairs = Vec::with_capacity(k * k.saturating_sub(1) / 2);
            for i in 0..k {
                for j in (i + 1)..k {
                    pairs.push((i, j));
                }
            }
            pairs
        }
    };
    let mut entries = Vec::with_capacity(pair_indices.len());
    for (i, j) in pair_indices {
        let diffs: Vec<f64> = blocks.iter().map(|row| row[i] - row[j]).collect();
        let moments = SummaryMoments::from_slice(&diffs)?;
        let se = moments.sample_sd().unwrap_or(0.0) / n.sqrt();
        entries.push(NamedSliceContrast {
            id_a: inputs[i].index,
            id_b: inputs[j].index,
            label_a: inputs[i].label.as_str(),
            label_b: inputs[j].label.as_str(),
            diff: moments.mean,
            se,
            df,
        });
    }
    let sig_alpha = mult.effective_significance_alpha(confidence.alpha());
    let details = compare_independent_contrast_family(
        &entries,
        MultiplicityProcedure::from(mult.method),
        sig_alpha,
        confidence.alpha(),
        mult.report_confidence_intervals,
    )?;
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons",
        "Multiple comparisons (paired contrasts)",
        p_fmt,
        confidence,
        Some(String::from("Paired-difference t tests across matched subjects without assuming sphericity (df = n - 1).")),
    );
    Ok(())
}

/// Dunn's post-hoc comparisons for Friedman's test across within-block mean ranks (Zar 2010, ch. 12).
fn append_friedman_multiplicity(
    out: &mut ResultSheet,
    col_tab: &curvebook_doc::ColumnTable,
    indices: &[usize],
    blocks: &[Vec<f64>],
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let family = crate::multiplicity::validate_multiplicity_family_spec(mult)?;
    let proc_req = MultiplicityProcedure::from(mult.method);
    match proc_req {
        MultiplicityProcedure::None => return Ok(()),
        MultiplicityProcedure::TukeyKramer
        | MultiplicityProcedure::NewmanKeuls
        | MultiplicityProcedure::Duncan
        | MultiplicityProcedure::Scheffe
        | MultiplicityProcedure::GamesHowell
        | MultiplicityProcedure::DunnettT3
        | MultiplicityProcedure::TamhaneT2
        | MultiplicityProcedure::LinearTrend => {
            let note = String::from("Parametric or linear-trend post-hoc comparisons were not computed for the nonparametric Friedman rank test.");
            if let Some(tab) = out.tabs.iter_mut().find(|t| t.id == "friedman") {
                tab.footnotes.push(note.clone());
            }
            out.checklist.push(checklist_item(
                "Post-hoc multiple comparisons",
                ChecklistStatus::Info,
                Some(String::from("Not computed for Friedman test")),
                note,
            ));
            return Ok(());
        }
        MultiplicityProcedure::DunnRankSum
        | MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::FisherLsd
        | MultiplicityProcedure::Dunnett { .. }
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => {}
    }

    if !mult.threshold.is_finite() || mult.threshold <= 0.0 || mult.threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "threshold", value: mult.threshold });
    }
    let n = blocks.len();
    let k = indices.len();
    if k < 2 || n == 0 {
        return Ok(());
    }
    let mut rank_sums = vec![0.0_f64; k];
    let mut tie_sum = 0.0_f64;
    for row in blocks {
        let ranked = rank_with_ties(row)?;
        for (c, &rk) in ranked.ranks.iter().enumerate() {
            rank_sums[c] += rk;
        }
        tie_sum += ranked.tie_sum_t3_minus_t;
    }
    let nf = n as f64;
    let kf = k as f64;
    let mean_ranks: Vec<f64> = rank_sums.iter().map(|&s| s / nf).collect();
    let var_diff = ((nf * kf * (kf + 1.0) - tie_sum / (kf - 1.0).max(1.0)) / (6.0 * nf * nf)).max(0.0);
    let se = var_diff.sqrt();

    let pair_indices: Vec<(usize, usize)> = match family {
        crate::multiplicity::MultiplicityFamilySelection::ControlVsAll(control_column) => {
            let ctrl_pos = indices
                .iter()
                .position(|&idx| idx == control_column)
                .ok_or(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })?;
            (0..k).filter(|&i| i != ctrl_pos).map(|i| (i, ctrl_pos)).collect()
        }
        crate::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            crate::multiplicity::resolve_selected_pair_positions(pairs, |c| indices.iter().position(|&idx| idx == c))?
        }
        crate::multiplicity::MultiplicityFamilySelection::AllPairs => {
            let mut pairs = Vec::with_capacity(k * (k - 1) / 2);
            for i in 0..k {
                for j in (i + 1)..k {
                    pairs.push((i, j));
                }
            }
            pairs
        }
    };

    let mut raw_p = Vec::with_capacity(pair_indices.len());
    let mut raw_entries = Vec::with_capacity(pair_indices.len());
    for &(i, j) in &pair_indices {
        let diff = mean_ranks[i] - mean_ranks[j];
        let (z_stat, p_val) = if se > 0.0 {
            let z = diff / se;
            (z, norm_two_sided_p(z.abs()))
        } else {
            zero_se_pair(diff, false)
        };
        raw_p.push(p_val);
        raw_entries.push((i, j, diff, z_stat, p_val));
    }
    let adj_proc = match proc_req {
        MultiplicityProcedure::DunnRankSum | MultiplicityProcedure::Dunnett { .. } => MultiplicityProcedure::Bonferroni,
        MultiplicityProcedure::FisherLsd => MultiplicityProcedure::None,
        other => other,
    };
    let sig_alpha = mult.effective_significance_alpha(confidence.alpha());
    let (adj, is_fdr) = try_adjust_p_values(&raw_p, adj_proc, sig_alpha)?;
    let details: Vec<PairwiseComparisonDetail> = raw_entries
        .into_iter()
        .zip(adj)
        .map(|((i, j, diff, z_stat, p_val), adj_p)| {
            mark_pair_significance(
                PairwiseComparisonDetail {
                    group_a: indices[i],
                    group_b: indices[j],
                    label_a: col_tab.data_sets[indices[i]].title.clone(),
                    label_b: col_tab.data_sets[indices[j]].title.clone(),
                    mean_diff: diff,
                    se_diff: se,
                    statistic: z_stat,
                    df: f64::INFINITY,
                    raw_p: p_val,
                    adjusted_p_or_q: adj_p,
                    is_fdr_q: is_fdr,
                    ci: None,
                    significant: false,
                    significance_alpha: Some(sig_alpha),
                },
                sig_alpha,
            )
        })
        .collect();
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons",
        "Multiple comparisons (Dunn's test for Friedman)",
        p_fmt,
        confidence,
        Some(String::from("Dunn's nonparametric pairwise rank comparisons on within-block Friedman mean ranks with tie-corrected SE.")),
    );
    Ok(())
}

pub(in crate::anova) fn push_pairwise_outputs(
    out: &mut ResultSheet,
    details: &[PairwiseComparisonDetail],
    title: &str,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) {
    push_pairwise_outputs_with_id(out, details, "multiple-comparisons", title, p_fmt, confidence);
}

pub(in crate::anova) fn push_pairwise_outputs_with_id(
    out: &mut ResultSheet,
    details: &[PairwiseComparisonDetail],
    tab_id: &str,
    title: &str,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) {
    push_pairwise_outputs_with_footnote(out, details, tab_id, title, p_fmt, confidence, None);
}

pub(in crate::anova) fn append_group_normality_checklist(checklist: &mut Vec<ChecklistItem>, raw_slices: &[Vec<f64>], alpha: f64, assumption: &str) {
    let worst = raw_slices.iter().filter_map(|s| shapiro_wilk(s, alpha).ok()).min_by(|a, b| a.p_value.total_cmp(&b.p_value));
    if let Some(sw) = worst {
        let violated = !sw.passed;
        checklist.push(checklist_item(
            assumption,
            if violated { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            Some(format!("min Shapiro-Wilk W = {:.4}, p = {:.4}", sw.statistic, sw.p_value)),
            if violated {
                "Shapiro-Wilk test suggests at least one group departs from Gaussian normality; inspect group distributions and Normal Q-Q plots."
            } else {
                "No violation detected by Shapiro-Wilk among the groups tested. Small samples can give this check low power."
            },
        ));
    }
}

pub(in crate::anova) fn append_one_way_checklist(
    out: &mut ResultSheet,
    res: &OneWayAnovaResult,
    inputs: &[GroupComparisonInput],
    raw_slices: &[Vec<f64>],
    is_welch: bool,
    alpha: f64,
) {
    if res.variance_tests.available && res.variance_tests.brown_forsythe_p.is_finite() {
        let equal_var_ok = res.variance_tests.brown_forsythe_p >= alpha;
        let (var_status, var_explanation) = if equal_var_ok {
            (
                ChecklistStatus::Info,
                String::from("No violation detected by the Brown-Forsythe variance test. Small samples can give this check low power."),
            )
        } else if is_welch {
            (
                ChecklistStatus::Info,
                format!(
                    "Brown-Forsythe test suggests unequal group variances (P < {alpha:.2}); Brown-Forsythe & Welch ANOVA does not assume equal variances."
                ),
            )
        } else {
            (
                ChecklistStatus::Warn,
                format!(
                    "Brown-Forsythe test suggests unequal group variances (P < {alpha:.2}); inspect group spread plots because ordinary pooled-variance ANOVA assumes equal variances."
                ),
            )
        };
        out.checklist.push(checklist_item(
            "Homogeneity of variances (Brown-Forsythe)",
            var_status,
            Some(format!("F = {:.3}, P = {:.4}", res.variance_tests.brown_forsythe_f, res.variance_tests.brown_forsythe_p)),
            var_explanation,
        ));
    } else if raw_slices.is_empty() {
        out.checklist.push(checklist_item(
            "Homogeneity of variances (Brown-Forsythe / Bartlett)",
            ChecklistStatus::Info,
            Some(String::from("Not computable from summary statistics")),
            "Brown-Forsythe and Bartlett variance homogeneity tests are not computable from pre-summarized Mean/SD/N data; raw replicate observations are required.",
        ));
    } else {
        out.checklist.push(checklist_item(
            "Homogeneity of variances (Brown-Forsythe / Bartlett)",
            ChecklistStatus::Info,
            Some(String::from("Not computable (group n < 2)")),
            "Brown-Forsythe and Bartlett variance homogeneity tests are not computable when any group has fewer than 2 observations.",
        ));
    }
    append_group_normality_checklist(&mut out.checklist, raw_slices, alpha, "Group normality (Shapiro-Wilk)");
    let min_n = inputs.iter().map(|g| g.n as usize).min().unwrap_or(0);
    out.checklist.push(checklist_item(
        "Group sample size",
        if min_n >= 5 { ChecklistStatus::Pass } else { ChecklistStatus::Info },
        Some(format!("min n = {min_n}, total N = {}", res.total_n)),
        "ANOVA is moderately robust to mild non-normality when group sizes are balanced and n >= 5.",
    ));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use curvebook_doc::{AnalysisKind, AnalysisSpec, OneWayAnovaSpec, PValueFormat, ResultSheet, SheetId};

    use super::append_welch_linear_trend;
    use crate::multiplicity::GroupComparisonInput;

    fn trend(sds: &[f64]) -> (Option<f64>, Option<f64>) {
        let spec = AnalysisSpec::new(SheetId::new("res"), SheetId::new("data"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
        let mut out = ResultSheet::new(spec).unwrap();
        let inputs: Vec<GroupComparisonInput> = sds
            .iter()
            .enumerate()
            .map(|(i, &sd)| GroupComparisonInput { index: i, label: format!("G{i}"), n: 5.0, mean: 10.0 * i as f64, sd })
            .collect();
        append_welch_linear_trend(&mut out, &inputs, PValueFormat::default(), 0.05).unwrap();
        let get = |key: &str| out.scalars.iter().find(|s| s.key == key).map(|s| s.value);
        (get("Linear trend F"), get("Linear trend P"))
    }

    /// `CB-1102`: an overflowed group SD makes the Welch trend contrast's SE infinite (F = 0, P = 1)
    /// instead of being dropped (inflated F) or, when every SD overflows, read as zero (F = Inf, P = 0).
    #[test]
    fn welch_linear_trend_treats_overflowed_sd_as_infinite_variance() {
        let (f, p) = trend(&[1.0, 2.0, f64::INFINITY]);
        assert_eq!((f, p), (Some(0.0), Some(1.0)));
        let (f, p) = trend(&[f64::INFINITY, f64::INFINITY, f64::INFINITY]);
        assert_eq!((f, p), (Some(0.0), Some(1.0)));
        // A NaN SD propagates: neither statistic is reported as a finite number.
        assert_eq!(trend(&[f64::NAN, 1.0, 2.0]), (None, None));
        // Finite SDs still give a finite, significant trend for means 0, 10, 20.
        let (f, p) = trend(&[1.0, 2.0, 3.0]);
        assert!(f.unwrap() > 100.0 && p.unwrap() < 1e-3, "f={f:?}, p={p:?}");
    }
}

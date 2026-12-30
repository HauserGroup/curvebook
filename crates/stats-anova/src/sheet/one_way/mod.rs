//! `ResultSheet` builder for one-way ANOVA specs (ordinary, unequal-variance, repeated-measures,
//! mixed-model REML, Kruskal–Wallis, and Friedman), including checklists and multiplicity tabs.
//!
//! References:
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall.
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.
//! - Yuen, K. K. (1974). The two-sample trimmed t for unequal population variances.
//!   *Biometrika*, 61(1), 165–170. doi:10.1093/biomet/61.1.165
//! - Wilcox, R. R. (2017). *Introduction to Robust Estimation and Hypothesis Testing* (4th ed.).
//!   Academic Press. §7.1, §7.6.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistStatus, DataSheet, ObservationAccounting, ObservationAccountingKind, OneWayAnovaSpec, OneWayMethod,
    ResultCell, ResultSheet, ResultTabKind,
};

use crate::nonparametric::kruskal_wallis_test;
use crate::one_way::{
    ordinary_one_way_from_summary, ordinary_one_way_from_summary_with_scale, trimmed_means_one_way_anova, unequal_variance_one_way_anova,
};
use curvebook_stats_core::common::{
    TabBuilder, append_ignored_text_checklist_and_footnote, append_small_sample_note, append_uncheckable_assumptions,
    append_zero_variance_groups_warning, checklist_item, count_cell, detect_zero_variance_slices, detect_zero_variance_summaries,
    enforce_summary_mode_matrix, init_result_sheet, num_cell, p_cell_at_alpha, push_scalar, rank_with_ties, record_omitted_row_reason,
    resolve_stable_group_ref, sanitize_result_sheet_floats, unpaired_observation_accounting,
};
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::exact_min_p::{build_unreachable_alpha_note, exact_min_p_kruskal_wallis};
use curvebook_stats_core::multiplicity::{MultiplicityProcedure, compare_dunn_ranks_with_confidence};

mod multiplicity;
mod reml_emit;
mod rm;
mod tabs;

pub(crate) use multiplicity::push_pairwise_outputs;
use multiplicity::{append_one_way_checklist, append_trimmed_means_multiplicity, append_welch_multiplicity};
pub(crate) use reml_emit::{
    RemlEffectDesign, RemlFitDesignRef, append_reml_boundary_checklist, build_reml_effect_design, emit_ar1_rm_reml,
    emit_multi_vc_rm_reml_with_policy, emit_random_intercept_reml_with_policy, emit_unstructured_rm_reml,
};
use rm::run_rm_one_way_anova_sheet;
use tabs::{
    OneWayErrorTerms, append_one_way_multiplicity, augment_pairwise_tabs_with_lognormal_ratios, build_lognormal_group_summary_tab, build_one_way_tab,
    build_variance_homogeneity_tab, extract_one_way_inputs,
};

fn apply_one_way_reference_group<'a>(
    anova_spec: &'a OneWayAnovaSpec,
    group_pairs: &[(usize, &str)],
) -> Result<std::borrow::Cow<'a, OneWayAnovaSpec>, StatsError> {
    let Some(ref_target) = anova_spec.reference_group.as_ref() else {
        return Ok(std::borrow::Cow::Borrowed(anova_spec));
    };
    let Some(ref_pos) = resolve_stable_group_ref(Some(ref_target), group_pairs)? else {
        return Ok(std::borrow::Cow::Borrowed(anova_spec));
    };
    let ref_col = group_pairs[ref_pos].0;
    let mut next = anova_spec.clone();
    if next.multiplicity.effective_control_column().is_some() || matches!(next.multiplicity.method, curvebook_doc::MultiplicityMethod::Dunnett { .. })
    {
        next.multiplicity = next.multiplicity.with_control_column(ref_col);
    }
    Ok(std::borrow::Cow::Owned(next))
}

/// Execute a [`OneWayAnovaSpec`] against a `Column` or `MultipleVariables` [`DataSheet`].
pub fn run_one_way_anova(sheet: &DataSheet, spec: &AnalysisSpec, anova_spec: &OneWayAnovaSpec) -> Result<ResultSheet, StatsError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::OneWayAnova(anova_spec.clone()))?;
    let mut out = init_result_sheet(spec)?;
    let confidence = spec.confidence_level;
    let p_fmt = spec.p_value_format;

    if matches!(anova_spec.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } | OneWayMethod::Friedman) {
        let rm_spec = match (&sheet.archetype, anova_spec.reference_group.is_some()) {
            (curvebook_doc::TableArchetype::Column(col_tab), true) => {
                let idxs = curvebook_stats_core::common::try_resolve_selected_indices(&spec.selected_data_sets, col_tab.data_sets.len())?;
                let pairs: Vec<(usize, &str)> = idxs.into_iter().map(|i| (i, col_tab.data_sets[i].title.as_str())).collect();
                apply_one_way_reference_group(anova_spec, &pairs)?
            }
            (curvebook_doc::TableArchetype::Grouped(grouped), true) => {
                let idxs = curvebook_stats_core::common::try_resolve_selected_indices(&spec.selected_data_sets, grouped.data_sets.len())?;
                let pairs: Vec<(usize, &str)> = idxs.into_iter().map(|i| (i, grouped.data_sets[i].title.as_str())).collect();
                apply_one_way_reference_group(anova_spec, &pairs)?
            }
            _ => std::borrow::Cow::Borrowed(anova_spec),
        };
        return run_rm_one_way_anova_sheet(sheet, &mut out, &rm_spec, confidence, p_fmt);
    }

    // Handle pre-summarized ColumnTable (`MeanSdN`, `MeanSemN`, `MeanCvN`) vs raw replicates.
    let (group_inputs, raw_res_opt, raw_scale_opt, raw_slices_owned, ignored_non_numeric, excluded_cells) =
        extract_one_way_inputs(sheet, &spec.selected_data_sets, anova_spec.method, confidence)?;
    let is_summary = raw_slices_owned.is_empty();

    // Validate and apply explicit `reference_group` without clamping missing targets to 0 (`R39.7`).
    let group_pairs: Vec<(usize, &str)> = group_inputs.iter().map(|g| (g.index, g.label.as_str())).collect();
    let anova_spec_cow = apply_one_way_reference_group(anova_spec, &group_pairs)?;
    let anova_spec = anova_spec_cow.as_ref();

    match anova_spec.method {
        OneWayMethod::OrdinaryAnova => {
            let (res, scaled_var) = if let (Some(r), Some(sv)) = (raw_res_opt, raw_scale_opt) {
                (r, sv)
            } else {
                ordinary_one_way_from_summary_with_scale(&group_inputs, confidence)?
            };
            if ![res.ss_between, res.ss_within, res.ss_total, res.ms_between, res.ms_within].into_iter().all(f64::is_finite) {
                return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "anova_ss_overflow", value: res.ss_total }));
            }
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
            append_one_way_multiplicity(
                &mut out,
                &group_inputs,
                OneWayErrorTerms {
                    ms_within: res.ms_within,
                    df_within: res.df_within,
                    ss_total: res.ss_total,
                    mse_scaled: scaled_var.mse_scaled,
                    ss_total_scaled: scaled_var.ss_total_scaled,
                    scale_exp: scaled_var.exp,
                },
                &anova_spec.multiplicity,
                p_fmt,
                confidence,
            )?;
            out.tabs.push(build_variance_homogeneity_tab(&res.variance_tests, is_summary, p_fmt, confidence.alpha()));
            append_one_way_checklist(&mut out, &res, &raw_slices_owned, false, confidence.alpha());
            let ord_label = "Ordinary one-way ANOVA";
            if is_summary {
                out.residual_definition = Some(curvebook_doc::ResidualDefinition::new(curvebook_doc::ResidualKind::PooledRaw, ord_label));
                out.checklist.push(curvebook_stats_core::residuals::build_residual_normality_checklist(
                    &curvebook_stats_core::residuals::ModelResiduals::omitted(
                        curvebook_doc::ResidualKind::PooledRaw,
                        ord_label,
                        curvebook_stats_core::residuals::SUMMARY_ONLY_RESIDUALS_REASON,
                    ),
                    confidence.alpha(),
                ));
            } else {
                let refs: Vec<&[f64]> = raw_slices_owned.iter().map(Vec::as_slice).collect();
                let t = curvebook_stats_core::residuals::group_residual_triples(&refs, false)?;
                let def = curvebook_doc::ResidualDefinition::new(curvebook_doc::ResidualKind::PooledRaw, ord_label)
                    .with_qq_reference_line_for_n(t.observed.len());
                let rows = curvebook_stats_core::residuals::build_residual_diagnostic_rows(&t.observed, &t.predicted, &t.residuals, &t.row_order)?;
                out.tabs.push(curvebook_stats_core::residuals::build_residuals_result_tab("anova-residuals", "One-Way ANOVA Residuals", &def, &rows));
                let mres = curvebook_stats_core::residuals::pooled_group_residuals(&refs, false, ord_label);
                out.residual_definition = Some(def);
                out.checklist.push(curvebook_stats_core::residuals::build_residual_normality_checklist(&mres, confidence.alpha()));
            }
        }
        OneWayMethod::WelchAnova | OneWayMethod::BrownForsytheAndWelch => {
            let is_bf = matches!(anova_spec.method, OneWayMethod::BrownForsytheAndWelch);
            let label = if is_bf { "Brown-Forsythe & Welch one-way ANOVA" } else { "Welch unequal-variance one-way ANOVA" };
            emit_unequal_var_one_way(
                UnequalVarOneWayCtx {
                    out: &mut out,
                    group_inputs: &group_inputs,
                    raw_slices_owned: &raw_slices_owned,
                    raw_res_opt,
                    anova_spec,
                    p_fmt,
                    confidence,
                },
                false,
                is_bf,
            )?;
            let refs: Vec<&[f64]> = raw_slices_owned.iter().map(Vec::as_slice).collect();
            let mut def = curvebook_doc::ResidualDefinition::new(curvebook_doc::ResidualKind::GroupStandardized, label);
            let mres = if is_summary {
                curvebook_stats_core::residuals::ModelResiduals::omitted(
                    curvebook_doc::ResidualKind::GroupStandardized,
                    label,
                    curvebook_stats_core::residuals::SUMMARY_ONLY_RESIDUALS_REASON,
                )
            } else {
                if let Ok(t) = curvebook_stats_core::residuals::group_residual_triples(&refs, true) {
                    def = def.with_qq_reference_line_for_n(t.observed.len());
                    let rows =
                        curvebook_stats_core::residuals::build_residual_diagnostic_rows(&t.observed, &t.predicted, &t.residuals, &t.row_order)?;
                    out.tabs.push(curvebook_stats_core::residuals::build_residuals_result_tab(
                        "anova-residuals",
                        "Welch ANOVA Standardized Residuals",
                        &def,
                        &rows,
                    ));
                }
                curvebook_stats_core::residuals::welch_group_standardized_residuals(&refs, false, label)
            };
            out.residual_definition = Some(def);
            out.checklist.push(curvebook_stats_core::residuals::build_residual_normality_checklist(&mres, confidence.alpha()));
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
            let ns: Vec<usize> = raw_slices_owned.iter().map(Vec::len).collect();
            let mut kw_tab = TabBuilder::new("kruskal-wallis", "Kruskal\u{2013}Wallis Test", ResultTabKind::AnovaTable)
                .headers(["Statistic H", "df", "P value", "Tie correction", "Epsilon squared (descriptive)", "Exact P used"])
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
                .footnote("Rank-based epsilon squared = H / (N - 1) is reported as a descriptive omnibus supplement without a closed-form distribution-free confidence interval.");
            if kw.exact_p_used
                && let Some(p_min) = exact_min_p_kruskal_wallis(&ns)
                && let Some((footnote, item)) = build_unreachable_alpha_note(p_min, confidence.alpha())
            {
                kw_tab.push_footnote(footnote);
                out.checklist.push(item);
            }
            out.tabs.push(kw_tab.build());

            // Compute global ties for Dunn's post-hoc test when a follow-up procedure is selected.
            let _family = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(&anova_spec.multiplicity)?;
            let proc_req = MultiplicityProcedure::from(anova_spec.multiplicity.method);
            if proc_req != MultiplicityProcedure::None {
                let mut flat = Vec::new();
                for s in &raw_slices_owned {
                    flat.extend_from_slice(s);
                }
                let ranked = rank_with_ties(&flat)?;
                let labels: Vec<(usize, String)> = group_inputs.iter().map(|g| (g.index, g.label.clone())).collect();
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
                let (dunn_title, dunn_footnote) = match proc_req {
                    MultiplicityProcedure::TukeyKramer
                    | MultiplicityProcedure::NewmanKeuls
                    | MultiplicityProcedure::Duncan
                    | MultiplicityProcedure::Scheffe
                    | MultiplicityProcedure::GamesHowell
                    | MultiplicityProcedure::DunnettT3 => (
                        "Dunn's Multiple Comparisons (Bonferroni Fallback)",
                        Some("Parametric FWER post-hoc method mapped to Dunn's rank-sum comparisons with Bonferroni adjustment for Kruskal-Wallis."),
                    ),
                    MultiplicityProcedure::TamhaneT2 => (
                        "Dunn's Multiple Comparisons (\u{0160}\u{00ed}d\u{00e1}k Fallback)",
                        Some("Tamhane's T2 mapped to Dunn's rank-sum comparisons with Sidak adjustment for Kruskal-Wallis."),
                    ),
                    MultiplicityProcedure::Dunnett { .. } => (
                        "Dunn's Comparisons vs. Control (Bonferroni Fallback)",
                        Some(
                            "Dunnett vs-control selection mapped to Dunn's rank-sum comparisons vs control with Bonferroni adjustment over k - 1 pairs.",
                        ),
                    ),
                    MultiplicityProcedure::FisherLsd if has_ctrl => (
                        "Dunn's Comparisons vs. Control (Uncorrected)",
                        Some("Unadjusted Dunn's rank-sum comparisons vs control over k - 1 pairs (no multiplicity correction applied)."),
                    ),
                    MultiplicityProcedure::FisherLsd if has_selected => (
                        "Dunn's Selected-Pairs Comparisons (Uncorrected)",
                        Some("Unadjusted Dunn's rank-sum comparisons across the chosen pairs (no multiplicity correction applied)."),
                    ),
                    MultiplicityProcedure::FisherLsd => (
                        "Dunn's Multiple Comparisons (Uncorrected)",
                        Some("Unadjusted Dunn's rank-sum pairwise z tests (no multiplicity correction applied)."),
                    ),
                    _ if has_ctrl => {
                        ("Dunn's Comparisons vs. Control", Some("Dunn's rank-sum comparisons against the designated control group over k - 1 pairs."))
                    }
                    _ if has_selected => ("Dunn's Selected-Pairs Comparisons", Some("Dunn's rank-sum comparisons adjusted across the chosen pairs.")),
                    _ => ("Dunn's Multiple Comparisons", None),
                };
                push_pairwise_outputs(&mut out, &details, dunn_title, p_fmt, confidence);
                if let Some(note) = dunn_footnote
                    && let Some(tab) = out.tabs.last_mut()
                {
                    tab.footnotes.push(String::from(note));
                }
            }
            out.checklist.push(checklist_item(
                "Rank-based omnibus test",
                ChecklistStatus::Info,
                Some(format!("H = {:.4}, N = {}, exact P = {}", kw.h_statistic, kw.total_n, kw.exact_p_used)),
                if kw.exact_p_used {
                    "Kruskal-Wallis compares group rank distributions without assuming Gaussian residuals; exact conditional permutation P value used."
                } else {
                    "Kruskal-Wallis compares group rank distributions without assuming Gaussian residuals; tie-corrected asymptotic chi-square(k - 1) P value used."
                },
            ));
        }
        OneWayMethod::LognormalOrdinary => {
            let (res, scaled_var) = raw_res_opt.zip(raw_scale_opt).ok_or(StatsError::RequiresRawReplicates)?;
            push_scalar(&mut out, "F", None, res.f_statistic);
            push_scalar(&mut out, "P value", None, res.p_value);
            push_scalar(&mut out, "R squared", None, res.r_squared);
            push_scalar(&mut out, "MS residual", None, res.ms_within);
            push_scalar(&mut out, "Eta squared", None, res.effect_sizes.eta_squared);
            push_scalar(&mut out, "Omega squared", None, res.effect_sizes.omega_squared);

            let mut main_tab = build_one_way_tab(&res, anova_spec.compute_effect_sizes, confidence, p_fmt);
            main_tab.title = String::from("Lognormal One-Way ANOVA Summary");
            main_tab.footnotes.push(String::from(
                "Ordinary one-way ANOVA evaluated on natural-log-transformed strictly positive observations ln(Y); pairwise contrasts are back-transformed to geometric mean ratios (A / B).",
            ));
            out.tabs.push(main_tab);
            out.tabs.push(build_lognormal_group_summary_tab("group-geometric-means", "Group Geometric Means", &group_inputs));
            append_one_way_multiplicity(
                &mut out,
                &group_inputs,
                OneWayErrorTerms {
                    ms_within: res.ms_within,
                    df_within: res.df_within,
                    ss_total: res.ss_total,
                    mse_scaled: scaled_var.mse_scaled,
                    ss_total_scaled: scaled_var.ss_total_scaled,
                    scale_exp: scaled_var.exp,
                },
                &anova_spec.multiplicity,
                p_fmt,
                confidence,
            )?;
            augment_pairwise_tabs_with_lognormal_ratios(&mut out, confidence);
            out.tabs.push(build_variance_homogeneity_tab(&res.variance_tests, false, p_fmt, confidence.alpha()));
            append_one_way_checklist(&mut out, &res, &raw_slices_owned, false, confidence.alpha());
        }
        OneWayMethod::LognormalWelch => emit_unequal_var_one_way(
            UnequalVarOneWayCtx {
                out: &mut out,
                group_inputs: &group_inputs,
                raw_slices_owned: &raw_slices_owned,
                raw_res_opt,
                anova_spec,
                p_fmt,
                confidence,
            },
            true,
            false,
        )?,
        OneWayMethod::LognormalWelchBf => emit_unequal_var_one_way(
            UnequalVarOneWayCtx {
                out: &mut out,
                group_inputs: &group_inputs,
                raw_slices_owned: &raw_slices_owned,
                raw_res_opt,
                anova_spec,
                p_fmt,
                confidence,
            },
            true,
            true,
        )?,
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

            let omnibus_tab = TabBuilder::new("trimmed-means-anova", "Trimmed-Means One-Way ANOVA", ResultTabKind::AnovaTable)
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

            append_trimmed_means_multiplicity(&mut out, &group_inputs, &tr, &anova_spec.multiplicity, p_fmt, confidence)?;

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

    let group_ns: Vec<usize> = if is_summary {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        group_inputs.iter().map(|g| g.n.max(0.0).round() as usize).collect()
    } else {
        raw_slices_owned.iter().map(Vec::len).collect()
    };
    let is_lognormal = matches!(anova_spec.method, OneWayMethod::LognormalOrdinary | OneWayMethod::LognormalWelch | OneWayMethod::LognormalWelchBf);
    crate::sheet::group_descriptives::append_one_way_group_descriptives(&mut out, sheet, &group_inputs, is_summary, is_lognormal);
    let zero_var_groups = if is_summary {
        detect_zero_variance_summaries(group_inputs.iter().map(|g| (g.label.as_str(), g.n, g.mean, g.sd)))
    } else {
        let mut detected =
            detect_zero_variance_slices(group_inputs.iter().zip(raw_slices_owned.iter()).map(|(g, s)| (g.label.as_str(), s.as_slice())));
        if is_lognormal {
            for (_, _, val) in &mut detected {
                let raw_val = val.exp();
                if raw_val.is_finite() {
                    *val = raw_val;
                }
            }
        }
        detected
    };
    append_zero_variance_groups_warning(&mut out.checklist, &zero_var_groups);
    let analyzed_total: usize = group_ns.iter().sum();
    let ignored_total: usize = ignored_non_numeric.iter().map(|(_, c)| *c).sum();
    out.observation_accounting = Some(unpaired_observation_accounting(analyzed_total, ignored_total, excluded_cells));
    append_ignored_text_checklist_and_footnote(&mut out, "one-way ANOVA", &ignored_non_numeric);
    append_small_sample_note(&mut out.checklist, &group_ns, "per group");
    append_uncheckable_assumptions(&mut out.checklist, None);
    sanitize_result_sheet_floats(&mut out)?;
    Ok(out)
}

struct UnequalVarOneWayCtx<'a> {
    out: &'a mut ResultSheet,
    group_inputs: &'a [curvebook_stats_core::multiplicity::GroupComparisonInput],
    raw_slices_owned: &'a [Vec<f64>],
    raw_res_opt: Option<crate::results::OneWayAnovaResult>,
    anova_spec: &'a OneWayAnovaSpec,
    p_fmt: curvebook_doc::PValueFormat,
    confidence: curvebook_math::ConfidenceLevel,
}

fn emit_unequal_var_one_way(ctx: UnequalVarOneWayCtx<'_>, is_lognormal: bool, include_brown_forsythe: bool) -> Result<(), StatsError> {
    let UnequalVarOneWayCtx { out, group_inputs, raw_slices_owned, raw_res_opt, anova_spec, p_fmt, confidence } = ctx;
    let is_summary = !is_lognormal && raw_slices_owned.is_empty();
    let base = if is_lognormal {
        raw_res_opt.ok_or(StatsError::RequiresRawReplicates)?
    } else if let Some(r) = raw_res_opt {
        r
    } else {
        ordinary_one_way_from_summary(group_inputs, confidence)?
    };
    if !raw_slices_owned.is_empty() {
        let zero_var = detect_zero_variance_slices(group_inputs.iter().zip(raw_slices_owned.iter()).map(|(g, s)| (g.label.as_str(), s.as_slice())));
        if !zero_var.is_empty() {
            return Err(StatsError::ZeroVarianceGroups {
                context: if is_lognormal { "Lognormal Welch/Brown-Forsythe one-way ANOVA" } else { "Welch/Brown-Forsythe one-way ANOVA" },
                groups: zero_var.into_iter().map(|(label, _, _)| label).collect(),
            });
        }
    }
    let uv = unequal_variance_one_way_anova(group_inputs)?;
    push_scalar(out, "Welch W", None, uv.welch_w);
    if !include_brown_forsythe {
        push_scalar(out, "DFn", None, uv.welch_df1);
        push_scalar(out, "DFd", None, uv.welch_df2);
    }
    push_scalar(out, "Welch P value", None, uv.welch_p);
    if include_brown_forsythe {
        push_scalar(out, "Brown-Forsythe F*", None, uv.brown_forsythe_f_star);
        push_scalar(out, "Brown-Forsythe P value", None, uv.brown_forsythe_p);
    } else {
        push_scalar(out, "P value", None, uv.welch_p);
    }

    let (tab_id, tab_title, tab_footnote) = match (is_lognormal, include_brown_forsythe) {
        (false, false) => {
            ("welch-anova", "Welch's ANOVA", Some("Welch's heteroscedastic one-way ANOVA (Welch 1951) does not assume equal group variances."))
        }
        (false, true) => ("unequal-var-anova", "Brown\u{2013}Forsythe and Welch ANOVA", None),
        (true, false) => (
            "welch-anova",
            "Lognormal Welch's ANOVA",
            Some(
                "Welch's heteroscedastic one-way ANOVA evaluated on ln(Y) without assuming equal log-scale variances; pairwise contrasts are back-transformed to geometric mean ratios (A / B).",
            ),
        ),
        (true, true) => (
            "unequal-var-anova",
            "Lognormal Brown\u{2013}Forsythe and Welch ANOVA",
            Some(
                "Brown-Forsythe and Welch unequal-variance one-way ANOVA evaluated on ln(Y); pairwise contrasts are back-transformed to geometric mean ratios (A / B).",
            ),
        ),
    };
    let mut uv_tab = TabBuilder::new(tab_id, tab_title, ResultTabKind::AnovaTable).headers(["Statistic", "DFn", "DFd", "P value"]);
    if include_brown_forsythe {
        uv_tab.push_row(
            "Brown-Forsythe ANOVA",
            [
                num_cell(uv.brown_forsythe_f_star),
                num_cell(uv.brown_forsythe_df1),
                num_cell(uv.brown_forsythe_df2),
                p_cell_at_alpha(uv.brown_forsythe_p, p_fmt, confidence.alpha()),
            ],
        );
    }
    uv_tab.push_row(
        "Welch's ANOVA",
        [num_cell(uv.welch_w), num_cell(uv.welch_df1), num_cell(uv.welch_df2), p_cell_at_alpha(uv.welch_p, p_fmt, confidence.alpha())],
    );
    if let Some(note) = tab_footnote {
        uv_tab.push_footnote(note);
    }
    if !base.variance_tests.available {
        uv_tab.push_footnote(if is_summary {
            "Brown-Forsythe and Bartlett variance homogeneity tests are not computable from pre-summarized Mean/SD/N data."
        } else {
            "Brown-Forsythe and Bartlett variance homogeneity tests are not computable when any group has fewer than 2 observations."
        });
    }
    if anova_spec.compute_effect_sizes {
        // SP1.1 / SPD7 / pitfalls.md #10: Omit un-intervaled omnibus eta^2 / omega^2 from Welch
        // one-way output; classical noncentral-F intervals assume equal variances and do not apply
        // under Welch. Name only the pairwise follow-up procedure that actually ran.
        let executed_posthoc = crate::posthoc::executed_one_way_multiplicity_method(anova_spec);
        let has_pairwise_cis = executed_posthoc != curvebook_doc::MultiplicityMethod::None
            && executed_posthoc.interval_coverage() != curvebook_doc::IntervalCoverage::Omitted
            && anova_spec.multiplicity.report_confidence_intervals;
        let contrast_unit = if is_lognormal { "geometric mean ratios" } else { "mean differences" };
        let ci_suffix = if has_pairwise_cis { " with confidence intervals" } else { "" };
        let pairwise_clause = match executed_posthoc {
            curvebook_doc::MultiplicityMethod::GamesHowell => {
                format!("pairwise Games-Howell {contrast_unit}{ci_suffix} carry effect-size inference.")
            }
            curvebook_doc::MultiplicityMethod::HolmBonferroni | curvebook_doc::MultiplicityMethod::HolmSidak => {
                format!("pairwise Holm-Welch {contrast_unit}{ci_suffix} carry effect-size inference.")
            }
            curvebook_doc::MultiplicityMethod::LinearTrend => String::from("the Welch linear-trend contrast carries effect-size inference."),
            curvebook_doc::MultiplicityMethod::None => {
                format!("pairwise unequal-variance {contrast_unit} carry effect-size inference when follow-up comparisons are enabled.")
            }
            _ => format!("pairwise unequal-variance {contrast_unit}{ci_suffix} carry effect-size inference."),
        };
        let es_omission_note = if is_lognormal {
            format!(
                "Omnibus log-scale eta squared and omega squared are omitted under Lognormal Welch's ANOVA because equal-variance noncentral-F confidence intervals do not apply under heteroscedasticity; {pairwise_clause}"
            )
        } else {
            format!(
                "Omnibus eta squared and omega squared are omitted under Welch's ANOVA because equal-variance noncentral-F confidence intervals do not apply under heteroscedasticity; {pairwise_clause}"
            )
        };
        uv_tab.push_footnote(es_omission_note);
    }
    out.tabs.push(uv_tab.build());

    if is_lognormal {
        out.tabs.push(build_lognormal_group_summary_tab("group-geometric-means", "Group Geometric Means", group_inputs));
    }
    append_welch_multiplicity(out, group_inputs, &base, &anova_spec.multiplicity, p_fmt, confidence)?;
    if is_lognormal {
        augment_pairwise_tabs_with_lognormal_ratios(out, confidence);
    }
    out.tabs.push(build_variance_homogeneity_tab(&base.variance_tests, is_summary, p_fmt, confidence.alpha()));
    append_one_way_checklist(out, &base, raw_slices_owned, true, confidence.alpha());
    Ok(())
}

pub(crate) struct RmOneWayScan {
    pub(crate) blocks: Vec<Vec<f64>>,
    pub(crate) incomplete_rows: usize,
    pub(crate) omitted_excluded: usize,
    pub(crate) omitted_non_numeric: usize,
    pub(crate) omitted_missing: usize,
    pub(crate) non_numeric_cells: usize,
    pub(crate) excluded_cells: usize,
    pub(crate) empty_cells_in_active_rows: usize,
    pub(crate) y_vec: Vec<f64>,
    pub(crate) subj_ids: Vec<usize>,
    pub(crate) cond_ids: Vec<usize>,
    pub(crate) cond_counts: Vec<usize>,
}

pub(crate) fn scan_rm_one_way_column_table(col_tab: &curvebook_doc::ColumnTable, indices: &[usize]) -> RmOneWayScan {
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

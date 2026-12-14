//! Factorial ANOVA and Multivariate (PCA / PCR / Clustering / Multiple Imputation) design controls.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ClusterDistance, ClusterLinkage, CorrelationMethod, MultivariateSpec, ProjectDocument, SumOfSquaresType,
    TableArchetype, VariableRole,
};
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::dialogs_canvas::{EditAnalysisParametersState, toggle_sorted_col};
use crate::i18n::tr;
use crate::modal_predicates::{ControlEnablement, r7_correlation_heatmap_toggle, r10_pcr_outcome_column};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, SegmentItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, StatParamsIntent, Tokens, UiIntent};

use super::helpers::{render_dataset_checklist, render_mv_role_badge, resolve_source_data_sheet};

pub(super) fn render_factorial_anova_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    ep: &EditAnalysisParametersState,
    spec: &AnalysisSpec,
    state: &mut super::StatsModalsEguiState,
) {
    let AnalysisKind::FactorialAnova(f) = &spec.kind else {
        return;
    };
    let doc = rcx.app.document();
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let paired_en = state.predicate_cache.paired_or_matched_allowed(rcx.app.mutation_seq(), doc, spec.source_sheet_id.as_ref());
    let mut form = FormCtx::modal(ui, tokens, meta);

    if form.modal_checkbox("edit.paired_or_matched", tr(tokens.locale, "stat_params.label.paired_matched"), ep.paired_or_matched, &paired_en) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.paired_or_matched") });
    }
    form.ui.add_space(4.0);
    form.section_title_with_tooltip(
        "Factorial & Sum of Squares Structure",
        "Choose main-effects vs. interaction terms and Type I/II/III sum-of-squares decomposition for unbalanced designs.",
    );
    if let Some(ss_type) = form.segmented_row([
        SegmentItem::new("edit.fac.ss_type_iii", "Type III SS (Marginal)", SumOfSquaresType::TypeIII, f.ss_type == SumOfSquaresType::TypeIII),
        SegmentItem::new("edit.fac.ss_type_i", "Type I SS (Sequential)", SumOfSquaresType::TypeI, f.ss_type == SumOfSquaresType::TypeI),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FactorialAnova(fa) = kind {
                fa.ss_type = ss_type;
            }
        });
    }
    form.ui.add_space(4.0);
    if let Some(ord) = form.segmented_row([
        SegmentItem::new("edit.fac.order.1", "Main effects only", 1usize, f.max_interaction_order == 1),
        SegmentItem::new("edit.fac.order.2", "Up to 2-way interactions", 2, f.max_interaction_order == 2),
        SegmentItem::new("edit.fac.order.3", "Up to 3-way interactions", 3, f.max_interaction_order == 3),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FactorialAnova(fa) = kind {
                fa.max_interaction_order = ord;
            }
        });
    }
    if form.modal_checkbox(
        "edit.compute_effect_sizes",
        "Report partial eta-squared & omega-squared",
        f.compute_effect_sizes,
        &ControlEnablement::enabled(),
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FactorialAnova(fa) = kind {
                fa.compute_effect_sizes = !f.compute_effect_sizes;
            }
        });
    }
    if let Some(ds) = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src))
        && let TableArchetype::MultipleVariables(mv) = &ds.archetype
    {
        form.ui.add_space(4.0);
        form.section_title_with_tooltip(
            "Outcome (Y) & Categorical Factors",
            "Assign the continuous outcome column and the categorical grouping factors for the factorial model.",
        );
        let tokens = form.tokens;
        let meta = &mut *form.meta;
        egui::Grid::new("edit_fac_mv_grid").num_columns(3).spacing([8.0, 4.0]).show(form.ui, |grid_ui| {
            let mut grid_form = FormCtx::modal(grid_ui, tokens, meta);
            for (idx, var) in mv.variables.iter().enumerate() {
                grid_form.horizontal(|row| {
                    render_mv_role_badge(row.ui, row.tokens, var.role, var.role_inferred);
                    row.ui.label(&var.title);
                    if row.modal_seg_btn(&format!("edit.fac.resp.{idx}"), "Y", f.response_column == Some(idx), &ControlEnablement::enabled()) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::FactorialAnova(fa) = kind {
                                fa.response_column = Some(idx);
                                fa.multifactor_columns.retain(|&c| c != idx);
                            }
                        });
                    }
                    let fac_en = if f.response_column == Some(idx) {
                        ControlEnablement::disabled("Outcome column cannot also be a factor.")
                    } else {
                        ControlEnablement::enabled()
                    };
                    if row.modal_seg_btn(&format!("edit.fac.col.{idx}"), "Fac", f.multifactor_columns.contains(&idx), &fac_en) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::FactorialAnova(fa) = kind {
                                toggle_sorted_col(&mut fa.multifactor_columns, idx);
                            }
                        });
                    }
                });
                if idx % 3 == 2 {
                    grid_form.ui.end_row();
                }
            }
        });
    }
    form.ui.add_space(6.0);
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

pub(super) struct MultivariateDesignCtx<'a> {
    pub doc: &'a ProjectDocument,
    pub ep: &'a EditAnalysisParametersState,
    pub spec: &'a AnalysisSpec,
    pub mv: &'a MultivariateSpec,
}

fn render_pca_design_controls(form: &mut FormCtx<'_>, mvx: MultivariateDesignCtx<'_>, intents: &mut PendingUiIntents) {
    let MultivariateDesignCtx { doc, ep, spec, mv } = mvx;
    let MultivariateSpec::Pca { standardize, parallel_analysis_seed, pcr_outcome_column, .. } = *mv else {
        return;
    };
    form.section_title_with_tooltip(
        "PCA Matrix & Component Retention",
        "Choose correlation (standardized) vs. covariance matrix and how many principal components to retain.",
    );
    if let Some(std_flag) = form.radio_grid(
        [
            RadioItem::new("edit.pca.corr", "Standardize variables (Correlation matrix)", true),
            RadioItem::new("edit.pca.cov", "Center only (Covariance matrix)", false),
        ],
        |&val| standardize == val,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Multivariate(MultivariateSpec::Pca { standardize: s, .. }) = kind {
                *s = std_flag;
            }
        });
    }
    form.check_list(
        [
            CheckItem::new("edit.pca.parallel", "Horn's Monte Carlo parallel analysis", parallel_analysis_seed.is_some(), true),
            CheckItem::new("edit.pca.biplot", tr(form.tokens.locale, "pca.generate_biplot"), ep.mv_corr.pca_biplot, false),
        ],
        |is_parallel| {
            if is_parallel {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Pca { parallel_analysis_seed: seed, .. }) = kind {
                        *seed = if seed.is_some() { None } else { Some(42) };
                    }
                });
            } else {
                intents.push(UiIntent::StatParams(StatParamsIntent::TogglePcaBiplot));
            }
        },
    );
    if let Some(ds) = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src))
        && let TableArchetype::MultipleVariables(mv_tbl) = &ds.archetype
    {
        let selected_outcome = pcr_outcome_column.or(ep.mv_corr.pcr_outcome_column);
        form.ui.add_space(4.0);
        form.section_title_with_tooltip(
            "Optional PCR Outcome Variable (Supervised Mode)",
            "Assign a numeric response (Y) to regress on the retained principal components (Principal Component Regression).",
        );
        let items = mv_tbl.variables.iter().enumerate().filter_map(|(idx, var)| {
            if matches!(var.role, VariableRole::Label | VariableRole::Categorical) {
                return None;
            }
            let en = r10_pcr_outcome_column(idx, &spec.selected_data_sets);
            Some(SegmentItem::new(format!("edit.pcr.outcome.{idx}"), var.title.as_str(), idx, selected_outcome == Some(idx)).with_enablement(en))
        });
        if let Some(idx) = form.segmented_row(items) {
            let mut next = spec.clone();
            let next_outcome = if selected_outcome == Some(idx) { None } else { Some(idx) };
            if let AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column: out_col, .. }) = &mut next.kind {
                *out_col = next_outcome;
            }
            if let Some(y_col) = next_outcome {
                next.selected_data_sets.retain(|&c| c != y_col);
            }
            intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(next) });
        }
    }
}

pub(super) fn render_multivariate_design_controls(
    ui: &mut Ui,
    mvx: MultivariateDesignCtx<'_>,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let MultivariateDesignCtx { doc, ep, spec, mv } = mvx;
    let mut form = FormCtx::modal(ui, tokens, meta);
    match mv {
        MultivariateSpec::Pca { .. } => {
            render_pca_design_controls(&mut form, MultivariateDesignCtx { doc, ep, spec, mv }, intents);
        }
        MultivariateSpec::CorrelationMatrix { spearman_rank, method } => {
            let resolved = CorrelationMethod::resolve(*spearman_rank, *method);
            form.section_title_with_tooltip(
                "Correlation Coefficient",
                "Choose Pearson (linear), Spearman (monotonic rank), or Kendall tau-b (concordance with ties).",
            );
            if let Some(chosen) = form.radio_grid(
                [
                    RadioItem::new("edit.corr.pearson", "Pearson r (linear correlation)", CorrelationMethod::Pearson),
                    RadioItem::new("edit.corr.spearman", "Spearman r_s (monotonic rank)", CorrelationMethod::Spearman),
                    RadioItem::new("edit.corr.kendall", tr(form.tokens.locale, "corr.method.kendall"), CorrelationMethod::KendallTauB),
                ],
                |&m| resolved == m,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: sr, method: m }) = kind {
                        *sr = chosen == CorrelationMethod::Spearman;
                        *m = Some(chosen);
                    }
                });
            }
            if form.modal_checkbox(
                "edit.corr.all_pairs",
                "All pairwise matrix (enables correlation heatmap)",
                ep.mv_corr.correlation_all_pairs,
                &ControlEnablement::enabled(),
            ) {
                intents.push(UiIntent::StatParams(StatParamsIntent::ToggleCorrAllPairs));
            }
            if !ep.mv_corr.correlation_all_pairs {
                form.ui.label(
                    egui::RichText::new("Engine computes all selected column pairs; unchecking disables heatmap graph creation.")
                        .small()
                        .color(form.tokens.text_muted),
                );
            }
            let heat_en = r7_correlation_heatmap_toggle(ep.mv_corr.correlation_all_pairs);
            if form.modal_checkbox("edit.corr.heatmap", "Generate correlation heatmap graph", ep.mv_corr.correlation_heatmap, &heat_en) {
                intents.push(UiIntent::StatParams(StatParamsIntent::ToggleCorrHeatmap));
            }
        }
        MultivariateSpec::Clustering { k_means_k, distance, linkage, k_sweep_max, .. } => {
            form.section_title_with_tooltip(
                "Distance Metric & Linkage",
                "Select how pairwise sample dissimilarity and inter-cluster merging distances are computed.",
            );
            if let Some(d) = form.segmented_row([
                SegmentItem::new("edit.cluster.dist.euclidean", "Euclidean", ClusterDistance::Euclidean, *distance == ClusterDistance::Euclidean),
                SegmentItem::new("edit.cluster.dist.manhattan", "Manhattan", ClusterDistance::Manhattan, *distance == ClusterDistance::Manhattan),
                SegmentItem::new("edit.cluster.dist.pearson", "Pearson (1-r)", ClusterDistance::Pearson, *distance == ClusterDistance::Pearson),
                SegmentItem::new("edit.cluster.dist.cosine", "Cosine", ClusterDistance::Cosine, *distance == ClusterDistance::Cosine),
            ]) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { distance: dm, .. }) = kind {
                        *dm = d;
                    }
                });
            }
            if let Some(l) = form.segmented_row([
                SegmentItem::new("edit.cluster.link.ward", "Ward", ClusterLinkage::Ward, *linkage == ClusterLinkage::Ward),
                SegmentItem::new("edit.cluster.link.complete", "Complete", ClusterLinkage::Complete, *linkage == ClusterLinkage::Complete),
                SegmentItem::new("edit.cluster.link.single", "Single", ClusterLinkage::Single, *linkage == ClusterLinkage::Single),
                SegmentItem::new("edit.cluster.link.upgma", "UPGMA", ClusterLinkage::Upgma, *linkage == ClusterLinkage::Upgma),
                SegmentItem::new("edit.cluster.link.wpgma", "WPGMA", ClusterLinkage::Wpgma, *linkage == ClusterLinkage::Wpgma),
                SegmentItem::new("edit.cluster.link.centroid", "Centroid", ClusterLinkage::Centroid, *linkage == ClusterLinkage::Centroid),
                SegmentItem::new("edit.cluster.link.median", "Median", ClusterLinkage::Median, *linkage == ClusterLinkage::Median),
            ]) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { linkage: lm, .. }) = kind {
                        *lm = l;
                    }
                });
            }
            if form.modal_checkbox(
                "edit.cluster.k_means_auto",
                "Hierarchical only (no fixed K-means)",
                k_means_k.is_none(),
                &ControlEnablement::enabled(),
            ) {
                intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.cluster.k_means_auto") });
            }
            let k_val = k_means_k.unwrap_or(0);
            let k_text = k_val.to_string();
            let step = form.stepper_row(StepperRowSpec::new("edit.cluster.k_means_k", "K-Means Clusters (0 = hierarchical only)", &k_text));
            if step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { k_means_k: km, .. }) = kind {
                        let next_k = if step > 0 {
                            k_val.saturating_add(1).clamp_or_lo(2, 12)
                        } else if k_val <= 2 {
                            0
                        } else {
                            k_val - 1
                        };
                        *km = if next_k == 0 { None } else { Some(next_k) };
                    }
                });
            }
            let sweep_val = k_sweep_max.unwrap_or(6);
            let sweep_text = sweep_val.to_string();
            let sweep_step = form.stepper_row(StepperRowSpec::new("edit.cluster.k_sweep_max", "Silhouette/Elbow Sweep Max K", &sweep_text));
            if sweep_step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { k_sweep_max: ks, .. }) = kind {
                        let next_sweep =
                            if sweep_step > 0 { sweep_val.saturating_add(1).clamp_or_lo(2, 12) } else { sweep_val.saturating_sub(1).max(2) };
                        *ks = Some(next_sweep);
                    }
                });
            }
            if form.modal_checkbox(
                "edit.cluster.dendrogram",
                tr(form.tokens.locale, "cluster.generate_dendrogram"),
                ep.mv_corr.clustering_dendrogram,
                &ControlEnablement::enabled(),
            ) {
                intents.push(UiIntent::StatParams(StatParamsIntent::ToggleClusteringDendrogram));
            }
        }
        MultivariateSpec::MultipleImputation { imputations_m, max_iters, seed, .. } => {
            form.section_title_with_tooltip(
                "Chained Equations (MICE) Settings",
                "Configure number of imputations, iterations, and seed for Multivariate Imputation by Chained Equations.",
            );
            let m_text = imputations_m.to_string();
            let step_m = form.stepper_row(StepperRowSpec::new("edit.mi.m", "Imputed Datasets (m)", &m_text));
            if step_m != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { imputations_m: m, .. }) = kind {
                        *m = (*m as isize + step_m as isize).clamp_or_lo(2, 50) as usize;
                    }
                });
            }
            let it_text = max_iters.to_string();
            let step_it = form.stepper_row(StepperRowSpec::new("edit.mi.iters", "Gibbs Sweep Iterations", &it_text));
            if step_it != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { max_iters: it, .. }) = kind {
                        *it = (*it as isize + step_it as isize * 5).clamp_or_lo(5, 100) as usize;
                    }
                });
            }
            form.ui.label(egui::RichText::new(format!("Deterministic PRNG seed: {seed}")).small().color(form.tokens.text_muted));
        }
    }
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

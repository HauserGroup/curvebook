//! Multivariate (PCA / PCR / Correlation Matrix / Clustering / Multiple Imputation) design controls.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ClusterDirection, ClusterDistance, ClusterLinkage, CorrelationMethod, DiagnosticPlotKind, GraphKind, KMeansAlgorithm,
    MultivariateSpec, PcaRetentionRule, ProjectDocument, TableArchetype, VariableRole,
};
use curvebook_math::SafeClamp;
use egui::{Id, Ui};
use serde_json::json;

use crate::dialogs_canvas::EditAnalysisParametersState;
use crate::i18n::{LocalePreset, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::{ControlEnablement, r7_correlation_heatmap_toggle, r10_pcr_outcome_column};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, NumericBounds, OptionalU64Spec, RadioItem, SegmentItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::ui_kit::{WidgetMetaSpec, record_widget};
use crate::egui_shell::widgets::dropdown;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, StatParamsIntent, Tokens, UiIntent};

use super::StatsModalsEguiState;
use super::factorial_mv::record_mv_dropdown_popup;
use super::helpers::{render_dataset_checklist, resolve_source_data_sheet};
use super::linear_regression::{
    NumericInputSpec, OptionalNumericInputSpec, render_linear_numeric_input, render_numeric_field_errors, render_optional_numeric_input,
};
use super::term_glossary::{
    cluster_distance_definition, cluster_linkage_definition, correlation_method_definition, kmeans_algorithm_definition, pca_matrix_definition,
    pca_parallel_analysis_definition,
};

/// Enablement for auto-graph checkboxes that `commit_intents` honors on existing results only
/// when no linked graph of `kind` already points to `ep.result_sheet_id`.
#[must_use]
pub(super) fn linked_graph_create_enablement(doc: &ProjectDocument, ep: &EditAnalysisParametersState, kind: GraphKind) -> ControlEnablement {
    let already_exists = !ep.pending_create
        && ep
            .result_sheet_id
            .as_ref()
            .is_some_and(|id| doc.graph_sheets.iter().any(|g| g.spec.primary_source_sheet_id == *id && g.spec.kind == kind));
    if already_exists { ControlEnablement::disabled("A linked graph of this kind already exists.") } else { ControlEnablement::enabled() }
}

pub(super) struct MultivariateDesignCtx<'a> {
    pub doc: &'a ProjectDocument,
    pub ep: &'a EditAnalysisParametersState,
    pub spec: &'a AnalysisSpec,
    pub mv: &'a MultivariateSpec,
    pub locale_preset: &'a LocalePreset,
}

/// Count how many specialist controls inside Clustering's `Advanced` disclosure differ from their defaults (`I5.6`, `R36.15`).
#[must_use]
pub(super) const fn count_clustering_advanced_modifications(mv: &MultivariateSpec) -> usize {
    match mv {
        MultivariateSpec::Clustering { cut_height, k_sweep_max, kmeans_algorithm, consensus_optimal_k, .. } => {
            (cut_height.is_some() as usize)
                + (k_sweep_max.is_some() as usize)
                + (!matches!(kmeans_algorithm, KMeansAlgorithm::Lloyd) as usize)
                + (*consensus_optimal_k as usize)
        }
        _ => 0,
    }
}

/// Count how many specialist controls inside PCA's `Advanced` disclosure differ from their defaults (`I5.6`, `R36.15`).
#[must_use]
pub(super) const fn count_pca_advanced_modifications(mv: &MultivariateSpec, selected_outcome: Option<usize>) -> usize {
    match mv {
        MultivariateSpec::Pca { pcr_outcome_column, .. } => (pcr_outcome_column.is_some() || selected_outcome.is_some()) as usize,
        _ => 0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PcaRetentionChoice {
    KaiserOrParallel,
    EigenvalueCutoff,
    FixedCount,
    CumulativeVariancePercent,
    SelectAll,
}

const ALL_PCA_RETENTION_CHOICES: [PcaRetentionChoice; 5] = [
    PcaRetentionChoice::KaiserOrParallel,
    PcaRetentionChoice::EigenvalueCutoff,
    PcaRetentionChoice::FixedCount,
    PcaRetentionChoice::CumulativeVariancePercent,
    PcaRetentionChoice::SelectAll,
];

const fn pca_retention_choice(rule: PcaRetentionRule) -> PcaRetentionChoice {
    match rule {
        PcaRetentionRule::KaiserOrParallel => PcaRetentionChoice::KaiserOrParallel,
        PcaRetentionRule::EigenvalueCutoff(_) => PcaRetentionChoice::EigenvalueCutoff,
        PcaRetentionRule::FixedCount(_) => PcaRetentionChoice::FixedCount,
        PcaRetentionRule::CumulativeVariancePercent(_) => PcaRetentionChoice::CumulativeVariancePercent,
        PcaRetentionRule::SelectAll => PcaRetentionChoice::SelectAll,
    }
}

fn pca_retention_label(locale: &str, choice: PcaRetentionChoice) -> &'static str {
    match choice {
        PcaRetentionChoice::KaiserOrParallel => tr(locale, "stat_params.pca.retention.kaiser_parallel"),
        PcaRetentionChoice::EigenvalueCutoff => tr(locale, "stat_params.pca.retention.eigenvalue"),
        PcaRetentionChoice::FixedCount => tr(locale, "stat_params.pca.retention.fixed"),
        PcaRetentionChoice::CumulativeVariancePercent => tr(locale, "stat_params.pca.retention.cum_var"),
        PcaRetentionChoice::SelectAll => tr(locale, "stat_params.pca.retention.all"),
    }
}

const fn pca_retention_slug(choice: PcaRetentionChoice) -> &'static str {
    match choice {
        PcaRetentionChoice::KaiserOrParallel => "kaiser_parallel",
        PcaRetentionChoice::EigenvalueCutoff => "eigenvalue",
        PcaRetentionChoice::FixedCount => "fixed",
        PcaRetentionChoice::CumulativeVariancePercent => "cum_var",
        PcaRetentionChoice::SelectAll => "all",
    }
}

fn render_pca_design_controls(
    form: &mut FormCtx<'_>,
    mvx: MultivariateDesignCtx<'_>,
    state: &mut StatsModalsEguiState,
    intents: &mut PendingUiIntents,
) {
    let MultivariateDesignCtx { doc, ep, spec, mv, locale_preset } = mvx;
    let MultivariateSpec::Pca { standardize, parallel_analysis_seed, pcr_outcome_column, retention_rule, .. } = *mv else {
        return;
    };
    let locale = form.tokens.locale;
    form.section_title_with_tooltip(
        "PCA Matrix & Component Retention",
        "Choose correlation (standardized) vs. covariance matrix and how many principal components to retain.",
    );
    if let Some(std_flag) = form.radio_grid(
        [
            RadioItem::new("edit.pca.corr", "Standardize variables (Correlation matrix)", true).with_definition(pca_matrix_definition(locale, true)),
            RadioItem::new("edit.pca.cov", "Center only (Covariance matrix)", false).with_definition(pca_matrix_definition(locale, false)),
        ],
        |&val| standardize == val,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Multivariate(MultivariateSpec::Pca { standardize: s, .. }) = kind {
                *s = std_flag;
            }
        });
    }
    let auto_graph_en = linked_graph_create_enablement(doc, ep, GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot));
    form.check_list(
        [
            CheckItem::new("edit.pca.parallel", "Horn's Monte Carlo parallel analysis", parallel_analysis_seed.is_some(), true)
                .with_definition(pca_parallel_analysis_definition(locale)),
            CheckItem::new("edit.pca.biplot", tr(locale, "pca.generate_biplot"), ep.mv_corr.pca_biplot, false).with_enablement(auto_graph_en),
        ],
        |is_parallel| {
            if is_parallel {
                if let Some(s) = parallel_analysis_seed {
                    state.toggle_memory.pca_parallel_seed = Some(s);
                }
                let restored_seed = state.toggle_memory.pca_parallel_seed.unwrap_or(42);
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Pca { parallel_analysis_seed: seed, .. }) = kind {
                        *seed = if seed.is_some() { None } else { Some(restored_seed) };
                    }
                });
            } else {
                intents.push(UiIntent::StatParams(StatParamsIntent::TogglePcaBiplot));
            }
        },
    );
    if parallel_analysis_seed.is_some() {
        let session_tag = state.open_session_sheet_id.as_deref().unwrap_or("");
        let seed_draft_id = Id::unique(("pca_parallel_seed", session_tag, state.open_generation, spec.id.as_str()));
        let mut updated_seed: Option<Option<u64>> = None;
        form.horizontal(|row| {
            updated_seed = row.optional_u64_input(
                OptionalU64Spec {
                    widget_id: "edit.pca.parallel_seed",
                    error_key: "edit.pca.parallel_seed",
                    draft_id: seed_draft_id,
                    label: tr(locale, "stat_params.pca.parallel_seed"),
                    width_pt: 96.0,
                    current_value: parallel_analysis_seed,
                    invalid_message: tr(locale, "stat_params.pca.parallel_seed_invalid"),
                },
                &mut state.numeric_field_errors,
            );
        });
        if updated_seed == Some(None) {
            // An emptied field is one being retyped. The checkbox is what turns the analysis off.
            state
                .numeric_field_errors
                .insert(String::from("edit.pca.parallel_seed"), String::from(tr(locale, "stat_params.pca.parallel_seed_invalid")));
        }
        render_numeric_field_errors(form, state, &["edit.pca.parallel_seed"]);
        if let Some(next_seed @ Some(_)) = updated_seed {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::Multivariate(MultivariateSpec::Pca { parallel_analysis_seed: seed, .. }) = kind {
                    *seed = next_seed;
                }
            });
        }
    } else {
        state.numeric_field_errors.remove("edit.pca.parallel_seed");
    }

    form.ui.add_space(4.0);
    form.section_title_with_tooltip(tr(locale, "stat_params.pca.retention_title"), tr(locale, "stat_params.pca.retention_tooltip"));
    let active_choice = pca_retention_choice(retention_rule);
    let cur_rule_lbl = pca_retention_label(locale, active_choice);
    let mut picked_choice: Option<PcaRetentionChoice> = None;
    form.horizontal(|row| {
        let drop_w = (row.ui.available_width() - 8.0).clamp_or_lo(200.0, 320.0);
        let cb = dropdown("edit_pca_retention_rule", cur_rule_lbl)
            .width(drop_w)
            .emphasized_border(true)
            .accessible_name(format!("{}: {cur_rule_lbl}", tr(locale, "stat_params.pca.retention_title")))
            .show_ui(row.ui, |ui| {
                for &choice in &ALL_PCA_RETENTION_CHOICES {
                    let lbl = pca_retention_label(locale, choice);
                    let is_sel = active_choice == choice;
                    let resp = ui.add(egui::Button::selectable(is_sel, lbl));
                    let wid = format!("edit.pca.retention.{}", pca_retention_slug(choice));
                    record_widget(
                        ui,
                        row.meta,
                        &resp,
                        WidgetMetaSpec { value: Some(json!(is_sel)), ..WidgetMetaSpec::new(&wid, "option", lbl, ZLayer::DropdownMenu) },
                    );
                    if resp.clicked() {
                        picked_choice = Some(choice);
                    }
                }
            });
        record_mv_dropdown_popup(row, cb.popup_response.as_ref(), "popup.edit_pca_retention_rule", tr(locale, "stat_params.pca.retention_title"));
        record_widget(
            row.ui,
            row.meta,
            &cb.response,
            WidgetMetaSpec {
                value: Some(json!(cur_rule_lbl)),
                ellipsized: cb.ellipsized,
                full_label: cb.ellipsized.then_some(cur_rule_lbl),
                ..WidgetMetaSpec::new("edit.pca.retention_rule", "combobox", cur_rule_lbl, row.z_layer)
            },
        );
    });
    if let Some(choice) = picked_choice {
        match retention_rule {
            PcaRetentionRule::EigenvalueCutoff(v) => state.toggle_memory.pca_eigenvalue_cutoff = Some(v),
            PcaRetentionRule::FixedCount(n) => state.toggle_memory.pca_fixed_count = Some(n.max(1)),
            PcaRetentionRule::CumulativeVariancePercent(p) => state.toggle_memory.pca_cum_var_pct = Some(p),
            PcaRetentionRule::KaiserOrParallel | PcaRetentionRule::SelectAll => {}
        }
        let next_rule = match choice {
            PcaRetentionChoice::KaiserOrParallel => PcaRetentionRule::KaiserOrParallel,
            PcaRetentionChoice::EigenvalueCutoff => match retention_rule {
                PcaRetentionRule::EigenvalueCutoff(v) => PcaRetentionRule::EigenvalueCutoff(v),
                _ => PcaRetentionRule::EigenvalueCutoff(state.toggle_memory.pca_eigenvalue_cutoff.unwrap_or(1.0)),
            },
            PcaRetentionChoice::FixedCount => match retention_rule {
                PcaRetentionRule::FixedCount(n) => PcaRetentionRule::FixedCount(n.max(1)),
                _ => PcaRetentionRule::FixedCount(state.toggle_memory.pca_fixed_count.unwrap_or(2)),
            },
            PcaRetentionChoice::CumulativeVariancePercent => match retention_rule {
                PcaRetentionRule::CumulativeVariancePercent(p) => PcaRetentionRule::CumulativeVariancePercent(p),
                _ => PcaRetentionRule::CumulativeVariancePercent(state.toggle_memory.pca_cum_var_pct.unwrap_or(80.0)),
            },
            PcaRetentionChoice::SelectAll => PcaRetentionRule::SelectAll,
        };
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Multivariate(MultivariateSpec::Pca { retention_rule: r, .. }) = kind {
                *r = next_rule;
            }
        });
    }
    match retention_rule {
        PcaRetentionRule::EigenvalueCutoff(val) => {
            state.numeric_field_errors.remove("edit.pca.retention.cum_var_val");
            let mut updated: Option<f64> = None;
            form.horizontal(|row| {
                updated = render_linear_numeric_input(
                    row,
                    state,
                    locale_preset,
                    NumericInputSpec {
                        salt: ("pca_eigenvalue_cutoff", spec.id.as_str()),
                        widget_id: "edit.pca.retention.eigenvalue_val",
                        label: tr(locale, "stat_params.pca.retention.eigenvalue_label"),
                        current: val,
                        bounds: NumericBounds::NonNegative,
                    },
                );
            });
            render_numeric_field_errors(form, state, &["edit.pca.retention.eigenvalue_val"]);
            if let Some(v) = updated {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Pca { retention_rule: r, .. }) = kind {
                        *r = PcaRetentionRule::EigenvalueCutoff(v);
                    }
                });
            }
        }
        PcaRetentionRule::FixedCount(n) => {
            state.numeric_field_errors.remove("edit.pca.retention.eigenvalue_val");
            state.numeric_field_errors.remove("edit.pca.retention.cum_var_val");
            let count_text = n.max(1).to_string();
            let step = form.stepper_row(StepperRowSpec::new(
                "edit.pca.retention.fixed_count",
                tr(locale, "stat_params.pca.retention.fixed_label"),
                &count_text,
            ));
            if step != 0 {
                let next_n = (n as isize + step as isize).clamp_or_lo(1, 64) as usize;
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Pca { retention_rule: r, .. }) = kind {
                        *r = PcaRetentionRule::FixedCount(next_n);
                    }
                });
            }
        }
        PcaRetentionRule::CumulativeVariancePercent(pct) => {
            state.numeric_field_errors.remove("edit.pca.retention.eigenvalue_val");
            let mut updated: Option<f64> = None;
            form.horizontal(|row| {
                updated = render_linear_numeric_input(
                    row,
                    state,
                    locale_preset,
                    NumericInputSpec {
                        salt: ("pca_cum_var_pct", spec.id.as_str()),
                        widget_id: "edit.pca.retention.cum_var_val",
                        label: tr(locale, "stat_params.pca.retention.cum_var_label"),
                        current: pct,
                        bounds: NumericBounds::LeftOpenRange(0.0, 100.0),
                    },
                );
            });
            render_numeric_field_errors(form, state, &["edit.pca.retention.cum_var_val"]);
            if let Some(p) = updated {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Pca { retention_rule: r, .. }) = kind {
                        *r = PcaRetentionRule::CumulativeVariancePercent(p);
                    }
                });
            }
        }
        PcaRetentionRule::KaiserOrParallel | PcaRetentionRule::SelectAll => {
            state.numeric_field_errors.remove("edit.pca.retention.eigenvalue_val");
            state.numeric_field_errors.remove("edit.pca.retention.cum_var_val");
        }
    }
    if let Some(ds) = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src)) {
        let pcr_candidates: Vec<(usize, String)> = match &ds.archetype {
            TableArchetype::MultipleVariables(mv_tbl) => mv_tbl
                .variables
                .iter()
                .enumerate()
                .filter(|&(_, var)| !matches!(var.role, VariableRole::Label | VariableRole::Categorical))
                .map(|(idx, var)| (idx, var.title.clone()))
                .collect(),
            TableArchetype::Xy(_) => {
                crate::egui_shell::stat_anova_modal::xy_with_x_column_titles(doc, spec.source_sheet_id.as_ref()).into_iter().enumerate().collect()
            }
            _ => Vec::new(),
        };
        if !pcr_candidates.is_empty() {
            let selected_outcome = pcr_outcome_column.or(ep.mv_corr.pcr_outcome_column);
            let adv_modified = count_pca_advanced_modifications(mv, selected_outcome);
            if form.modal_disclosure_with_tooltip(
                "edit.pca.advanced_toggle",
                tr(locale, "inspector.advanced"),
                state.pca_advanced_open,
                adv_modified,
                "Configure optional supervised Principal Component Regression (PCR) outcome variable.",
            ) {
                state.pca_advanced_open = !state.pca_advanced_open;
            }
            if state.pca_advanced_open {
                let card_tokens = form.tokens;
                let card_meta = &mut *form.meta;
                form.ui.add_space(card_tokens.metrics.space_xs);
                crate::egui_shell::ui_kit::settings_card(form.ui, card_tokens, None, |ui| {
                    let mut sub = FormCtx::modal(ui, card_tokens, card_meta);
                    sub.disclosure_subgroup_title(
                        "Optional PCR Outcome Variable (Supervised Mode)",
                        Some("Assign a numeric response (Y) to regress on the retained principal components (Principal Component Regression)."),
                        true,
                    );
                    let items = pcr_candidates.iter().map(|(idx, title)| {
                        let en = r10_pcr_outcome_column(*idx, &spec.selected_data_sets);
                        SegmentItem::new(format!("edit.pcr.outcome.{idx}"), title.as_str(), *idx, selected_outcome == Some(*idx)).with_enablement(en)
                    });
                    if let Some(idx) = sub.toggle_row(items) {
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
                });
            }
        }
    }
}

fn render_clustering_design_controls(
    form: &mut FormCtx<'_>,
    mvx: MultivariateDesignCtx<'_>,
    state: &mut StatsModalsEguiState,
    intents: &mut PendingUiIntents,
) {
    let MultivariateDesignCtx { doc, ep, spec, mv, locale_preset } = mvx;
    let MultivariateSpec::Clustering {
        k_means_k,
        distance,
        linkage,
        k_sweep_max,
        consensus_optimal_k,
        kmeans_algorithm,
        cluster_direction,
        cut_height,
        ..
    } = mv
    else {
        return;
    };
    let locale = form.tokens.locale;
    form.section_title_with_tooltip(
        "Distance Metric & Linkage",
        "Select how pairwise sample dissimilarity and inter-cluster merging distances are computed.",
    );
    if let Some(d) = form.segmented_row([
        SegmentItem::new("edit.cluster.dist.euclidean", "Euclidean", ClusterDistance::Euclidean, *distance == ClusterDistance::Euclidean)
            .with_definition(cluster_distance_definition(locale, ClusterDistance::Euclidean)),
        SegmentItem::new("edit.cluster.dist.manhattan", "Manhattan", ClusterDistance::Manhattan, *distance == ClusterDistance::Manhattan)
            .with_definition(cluster_distance_definition(locale, ClusterDistance::Manhattan)),
        SegmentItem::new("edit.cluster.dist.pearson", "Pearson (1-r)", ClusterDistance::Pearson, *distance == ClusterDistance::Pearson)
            .with_definition(cluster_distance_definition(locale, ClusterDistance::Pearson)),
        SegmentItem::new("edit.cluster.dist.cosine", "Cosine", ClusterDistance::Cosine, *distance == ClusterDistance::Cosine)
            .with_definition(cluster_distance_definition(locale, ClusterDistance::Cosine)),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { distance: dm, .. }) = kind {
                *dm = d;
            }
        });
    }
    if let Some(l) = form.radio_grid(
        [
            RadioItem::new("edit.cluster.link.ward", "Ward", ClusterLinkage::Ward)
                .with_definition(cluster_linkage_definition(locale, ClusterLinkage::Ward)),
            RadioItem::new("edit.cluster.link.complete", "Complete", ClusterLinkage::Complete)
                .with_definition(cluster_linkage_definition(locale, ClusterLinkage::Complete)),
            RadioItem::new("edit.cluster.link.single", "Single", ClusterLinkage::Single)
                .with_definition(cluster_linkage_definition(locale, ClusterLinkage::Single)),
            RadioItem::new("edit.cluster.link.upgma", "UPGMA", ClusterLinkage::Upgma)
                .with_definition(cluster_linkage_definition(locale, ClusterLinkage::Upgma)),
            RadioItem::new("edit.cluster.link.wpgma", "WPGMA", ClusterLinkage::Wpgma)
                .with_definition(cluster_linkage_definition(locale, ClusterLinkage::Wpgma)),
            RadioItem::new("edit.cluster.link.centroid", "Centroid", ClusterLinkage::Centroid)
                .with_definition(cluster_linkage_definition(locale, ClusterLinkage::Centroid)),
            RadioItem::new("edit.cluster.link.median", "Median", ClusterLinkage::Median)
                .with_definition(cluster_linkage_definition(locale, ClusterLinkage::Median)),
        ],
        |&val| *linkage == val,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { linkage: lm, .. }) = kind {
                *lm = l;
            }
        });
    }
    form.ui.add_space(4.0);
    form.section_title_with_tooltip(tr(locale, "stat_params.cluster.direction_title"), tr(locale, "stat_params.cluster.direction_tooltip"));
    if let Some(dir) = form.segmented_row([
        SegmentItem::new(
            "edit.cluster.dir.rows",
            tr(locale, "stat_params.cluster.dir.rows"),
            ClusterDirection::Rows,
            *cluster_direction == ClusterDirection::Rows,
        ),
        SegmentItem::new(
            "edit.cluster.dir.cols",
            tr(locale, "stat_params.cluster.dir.columns"),
            ClusterDirection::Columns,
            *cluster_direction == ClusterDirection::Columns,
        ),
        SegmentItem::new(
            "edit.cluster.dir.both",
            tr(locale, "stat_params.cluster.dir.both"),
            ClusterDirection::Both,
            *cluster_direction == ClusterDirection::Both,
        ),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { cluster_direction: cd, .. }) = kind {
                *cd = dir;
            }
        });
    }

    form.ui.add_space(4.0);
    let k_val = k_means_k.unwrap_or(0);
    let k_text = k_val.to_string();
    let step = form.stepper_row(StepperRowSpec::new("edit.cluster.k_means_k", "K-Means Clusters (0 = automatic)", &k_text));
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
    let dendro_en = linked_graph_create_enablement(doc, ep, GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram));
    if form.modal_checkbox("edit.cluster.dendrogram", tr(locale, "cluster.generate_dendrogram"), ep.mv_corr.clustering_dendrogram, &dendro_en) {
        intents.push(UiIntent::StatParams(StatParamsIntent::ToggleClusteringDendrogram));
    }

    let adv_modified = count_clustering_advanced_modifications(mv);
    let has_hidden_error = cut_height.is_some_and(|h| !h.is_finite() || h < 0.0)
        || state.numeric_field_errors.contains_key("edit.cluster.cut_height")
        || state.numeric_field_errors.contains_key("edit.cluster.cut_height_neg");
    if has_hidden_error {
        state.cluster_advanced_open = true;
    }
    if form.modal_disclosure_with_tooltip(
        "edit.cluster.advanced_toggle",
        tr(locale, "inspector.advanced"),
        state.cluster_advanced_open,
        adv_modified,
        "Configure dendrogram cut height, k-means sweep range, partitioning algorithm, and consensus optimal-K suite.",
    ) {
        if has_hidden_error {
            state.cluster_advanced_open = true;
        } else {
            state.cluster_advanced_open = !state.cluster_advanced_open;
        }
    }
    if state.cluster_advanced_open {
        let card_tokens = form.tokens;
        let card_meta = &mut *form.meta;
        form.ui.add_space(card_tokens.metrics.space_xs);
        crate::egui_shell::ui_kit::settings_card(form.ui, card_tokens, None, |ui| {
            let mut sub = FormCtx::modal(ui, card_tokens, card_meta);
            sub.disclosure_subgroup_title(
                "Hierarchical Dendrogram Cut",
                Some("Extract flat cluster assignments by cutting the dendrogram at an optional height threshold."),
                true,
            );
            let mut next_cut: Option<Option<f64>> = None;
            sub.horizontal(|row| {
                next_cut = render_optional_numeric_input(
                    row,
                    state,
                    locale_preset,
                    OptionalNumericInputSpec {
                        salt: ("cluster_cut_height", spec.id.as_str()),
                        widget_id: "edit.cluster.cut_height",
                        label: tr(locale, "stat_params.cluster.cut_height"),
                        hint: tr(locale, "stat_params.cluster.cut_height_hint"),
                        current: *cut_height,
                    },
                );
            });
            let eff_cut = next_cut.unwrap_or(*cut_height);
            if eff_cut.is_some_and(|h| !h.is_finite() || h < 0.0) {
                state
                    .numeric_field_errors
                    .insert(String::from("edit.cluster.cut_height_neg"), String::from(tr(locale, "stat_params.cluster.cut_height_non_neg")));
            } else {
                state.numeric_field_errors.remove("edit.cluster.cut_height_neg");
            }
            render_numeric_field_errors(&mut sub, state, &["edit.cluster.cut_height", "edit.cluster.cut_height_neg"]);
            if let Some(h_opt) = next_cut {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { cut_height: ch, .. }) = kind {
                        *ch = h_opt;
                    }
                });
            }

            sub.disclosure_subgroup_title(
                "K-Means Sweep & Partitioning",
                Some("Configure the silhouette/elbow sweep range, k-means update algorithm, and multi-index consensus optimal-K suite."),
                false,
            );
            let sweep_val = k_sweep_max.unwrap_or(6);
            let sweep_text = sweep_val.to_string();
            let sweep_step = sub.stepper_row(StepperRowSpec::new("edit.cluster.k_sweep_max", "Silhouette/Elbow Sweep Max K", &sweep_text));
            if sweep_step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { k_sweep_max: ks, .. }) = kind {
                        let next_sweep =
                            if sweep_step > 0 { sweep_val.saturating_add(1).clamp_or_lo(2, 12) } else { sweep_val.saturating_sub(1).max(2) };
                        *ks = Some(next_sweep);
                    }
                });
            }
            sub.section_title_with_tooltip(tr(locale, "stat_params.cluster.kmeans_alg_title"), tr(locale, "stat_params.cluster.kmeans_alg_tooltip"));
            if let Some(alg) = sub.segmented_row([
                SegmentItem::new(
                    "edit.cluster.kmeans_alg.lloyd",
                    tr(locale, "stat_params.cluster.alg.lloyd"),
                    KMeansAlgorithm::Lloyd,
                    *kmeans_algorithm == KMeansAlgorithm::Lloyd,
                )
                .with_definition(kmeans_algorithm_definition(locale, KMeansAlgorithm::Lloyd)),
                SegmentItem::new(
                    "edit.cluster.kmeans_alg.hartigan_wong",
                    tr(locale, "stat_params.cluster.alg.hartigan_wong"),
                    KMeansAlgorithm::HartiganWong,
                    *kmeans_algorithm == KMeansAlgorithm::HartiganWong,
                )
                .with_definition(kmeans_algorithm_definition(locale, KMeansAlgorithm::HartiganWong)),
                SegmentItem::new(
                    "edit.cluster.kmeans_alg.macqueen",
                    tr(locale, "stat_params.cluster.alg.macqueen"),
                    KMeansAlgorithm::MacQueen,
                    *kmeans_algorithm == KMeansAlgorithm::MacQueen,
                )
                .with_definition(kmeans_algorithm_definition(locale, KMeansAlgorithm::MacQueen)),
            ]) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { kmeans_algorithm: ka, .. }) = kind {
                        *ka = alg;
                    }
                });
            }
            if sub.modal_checkbox(
                "edit.cluster.consensus_optimal_k",
                tr(locale, "stat_params.cluster.consensus_optimal_k"),
                *consensus_optimal_k,
                &ControlEnablement::enabled(),
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { consensus_optimal_k: co, .. }) = kind {
                        *co = !*consensus_optimal_k;
                    }
                });
            }
        });
    }
}

pub(super) fn render_multivariate_design_controls(
    ui: &mut Ui,
    mvx: MultivariateDesignCtx<'_>,
    state: &mut StatsModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let MultivariateDesignCtx { doc, ep, spec, mv, locale_preset } = mvx;
    let mut form = FormCtx::modal(ui, tokens, meta);
    match mv {
        MultivariateSpec::Pca { .. } => {
            render_pca_design_controls(&mut form, MultivariateDesignCtx { doc, ep, spec, mv, locale_preset }, state, intents);
        }
        MultivariateSpec::CorrelationMatrix { spearman_rank, method } => {
            let locale = form.tokens.locale;
            let resolved = CorrelationMethod::resolve(*spearman_rank, *method);
            form.section_title_with_tooltip(
                "Correlation Coefficient",
                "Choose Pearson (linear), Spearman (monotonic rank), or Kendall tau-b (concordance with ties).",
            );
            if let Some(chosen) = form.radio_grid(
                [
                    RadioItem::new("edit.corr.pearson", "Pearson r (linear correlation)", CorrelationMethod::Pearson)
                        .with_definition(correlation_method_definition(locale, CorrelationMethod::Pearson)),
                    RadioItem::new("edit.corr.spearman", "Spearman r_s (monotonic rank)", CorrelationMethod::Spearman)
                        .with_definition(correlation_method_definition(locale, CorrelationMethod::Spearman)),
                    RadioItem::new("edit.corr.kendall", tr(locale, "corr.method.kendall"), CorrelationMethod::KendallTauB)
                        .with_definition(correlation_method_definition(locale, CorrelationMethod::KendallTauB)),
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
                    egui::RichText::new("All selected column pairs are computed; unchecking disables heatmap graph creation.")
                        .small()
                        .color(form.tokens.text_muted),
                );
            }
            let heat_en = r7_correlation_heatmap_toggle(ep.mv_corr.correlation_all_pairs);
            if form.modal_checkbox("edit.corr.heatmap", "Generate correlation heatmap graph", ep.mv_corr.correlation_heatmap, &heat_en) {
                intents.push(UiIntent::StatParams(StatParamsIntent::ToggleCorrHeatmap));
            }
        }
        MultivariateSpec::Clustering { .. } => {
            render_clustering_design_controls(&mut form, MultivariateDesignCtx { doc, ep, spec, mv, locale_preset }, state, intents);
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
    form.ui.add_space(form.tokens.metrics.space_xs);
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::egui_shell::FrameInspectMeta;
    use curvebook_doc::{DataSheet, SubcolumnMode, XyTable};

    #[test]
    fn xy_multivariate_checklist_indexes_x_at_zero_and_y_from_one() {
        let mut doc = ProjectDocument::new("XyMvModal").expect("doc");
        let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).expect("xy");
        xy.x_title = String::from("Dose");
        xy.data_sets[0].title = String::from("WT");
        xy.data_sets[1].title = String::from("KO");
        doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).expect("ds")).expect("add");

        let mv_spec = MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None };
        let spec = AnalysisSpec::new("res-corr", "xy-1", AnalysisKind::Multivariate(mv_spec.clone())).expect("spec");
        let ep = EditAnalysisParametersState::default();
        let mut state = StatsModalsEguiState::default();
        let tokens = Tokens::default();
        let preset = LocalePreset::for_locale("en");
        let ctx = egui::Context::default();
        let mut meta = FrameInspectMeta::default();
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() },
            |ui| {
                render_multivariate_design_controls(
                    ui,
                    MultivariateDesignCtx { doc: &doc, ep: &ep, spec: &spec, mv: &mv_spec, locale_preset: &preset },
                    &mut state,
                    &tokens,
                    &mut meta,
                    &mut PendingUiIntents::default(),
                );
            },
        );
        out.textures_delta.clear();
        assert_eq!(meta.find_by_widget_id("edit.dataset.0").expect("ds 0").label, "Dose");
        assert_eq!(meta.find_by_widget_id("edit.dataset.1").expect("ds 1").label, "WT");
        assert_eq!(meta.find_by_widget_id("edit.dataset.2").expect("ds 2").label, "KO");
    }
}

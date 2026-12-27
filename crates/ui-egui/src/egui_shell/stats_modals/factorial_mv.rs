//! Factorial ANOVA and Multivariate (PCA / PCR / Clustering / Multiple Imputation) design controls.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ClusterDirection, ClusterDistance, ClusterLinkage, CorrelationMethod, FactorialAnovaSpec,
    FactorialComparisonFamilyMode, KMeansAlgorithm, MultiplicityMethod, MultivariateSpec, PcaRetentionRule, ProjectDocument, SumOfSquaresType,
    TableArchetype, VariableRole,
};
use curvebook_math::SafeClamp;
use egui::{Id, Ui};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{EditAnalysisParametersState, toggle_sorted_col};
use crate::i18n::{LocalePreset, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::{ControlEnablement, r7_correlation_heatmap_toggle, r10_pcr_outcome_column};

use crate::egui_shell::form_ctx::{
    CheckItem, FormCtx, ModalButtonSpec, NumericBounds, OptionalU64Spec, RadioItem, SegmentItem, StepperRowSpec, edit_analysis_draft,
};
use crate::egui_shell::ui_kit::{WidgetMetaSpec, record_widget};
use crate::egui_shell::widgets::dropdown;
use crate::egui_shell::{FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, StatParamsIntent, Tokens, UiIntent};

use super::StatsModalsEguiState;
pub(super) use super::factorial_three_way::{factorial_rm_enablements, render_factorial_three_way_rm_controls};
use super::helpers::{render_dataset_checklist, render_mv_role_badge, resolve_source_data_sheet};
use super::linear_regression::{
    NumericInputSpec, OptionalNumericInputSpec, render_linear_numeric_input, render_numeric_field_errors, render_optional_numeric_input,
};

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
    let paired_en =
        state.predicate_cache.paired_or_matched_allowed(rcx.app.mutation_seq(), doc, spec.source_sheet_id.as_ref(), &spec.selected_data_sets);
    let mut form = FormCtx::modal(ui, tokens, meta);

    if form.modal_checkbox("edit.paired_or_matched", tr(tokens.locale, "stat_params.label.paired_matched"), ep.paired_or_matched, &paired_en) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.paired_or_matched") });
    }
    super::factorial_three_way::render_factorial_three_way_design_controls(&mut form, doc, spec, f, intents);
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
            // A factor column stays while the control group or pairs are levels of it.
            let locked = f
                .control_factor
                .or_else(|| curvebook_stats::anova::resolve_reference_factor(&ds.archetype, &spec.selected_data_sets, f))
                .filter(|_| f.names_levels());
            let pinned =
                curvebook_doc::FactorialAnovaSpec { control_factor: locked.or(f.control_factor), preselected_pairs: Vec::new(), ..f.clone() };
            for (idx, var) in mv.variables.iter().enumerate() {
                let is_locked = locked.and_then(|factor| f.multifactor_columns.get(factor)) == Some(&idx);
                let change_en = if is_locked {
                    ControlEnablement::disabled(tr(tokens.locale, "stat_params.fac.reference_blocks_change"))
                } else {
                    ControlEnablement::enabled()
                };
                grid_form.horizontal(|row| {
                    render_mv_role_badge(row.ui, row.tokens, var.role, var.role_inferred);
                    row.ui.label(&var.title);
                    if row.modal_seg_btn(&format!("edit.fac.resp.{idx}"), "Y", f.response_column == Some(idx), &change_en) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::FactorialAnova(fa) = kind {
                                fa.response_column = Some(idx);
                                set_factor_columns(fa, &pinned, f.multifactor_columns.iter().copied().filter(|&c| c != idx).collect());
                                if fa.three_way && fa.multifactor_columns.len() != 3 {
                                    fa.three_way = false;
                                    fa.three_way_rm_factors = None;
                                }
                            }
                        });
                    }
                    let fac_en = if f.response_column == Some(idx) {
                        ControlEnablement::disabled("Outcome column cannot also be a factor.")
                    } else {
                        change_en
                    };
                    if row.modal_seg_btn(&format!("edit.fac.col.{idx}"), "Fac", f.multifactor_columns.contains(&idx), &fac_en) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::FactorialAnova(fa) = kind {
                                let mut factors = f.multifactor_columns.clone();
                                toggle_sorted_col(&mut factors, idx);
                                set_factor_columns(fa, &pinned, factors);
                                if fa.three_way && fa.multifactor_columns.len() != 3 {
                                    fa.three_way = false;
                                    fa.three_way_rm_factors = None;
                                }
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

/// Give `fa` other factor columns, keeping the control or pairs of `pinned` on their factor.
///
/// Preselected cells belong to the previous design and are cleared.
fn set_factor_columns(fa: &mut FactorialAnovaSpec, pinned: &FactorialAnovaSpec, factors: Vec<usize>) {
    if factors == fa.multifactor_columns {
        return;
    }
    if let Some(moved) = pinned.with_factor_columns(factors) {
        fa.multifactor_columns = moved.multifactor_columns;
        fa.control_factor = moved.control_factor;
        fa.preselected_pairs.clear();
    }
}

/// Render the `fit_reml_on_missing` toggle inside the Factorial ANOVA Repeated-Measures tab (`R34.13`).
pub(super) fn render_factorial_reml_on_missing(
    form: &mut FormCtx<'_>,
    spec: &AnalysisSpec,
    f: &FactorialAnovaSpec,
    rm_ctrl_en: &ControlEnablement,
    intents: &mut PendingUiIntents,
) {
    let locale = form.tokens.locale;
    if form.modal_checkbox("edit.fac.fit_reml_on_missing", tr(locale, "stat_params.fac.fit_reml_on_missing"), f.fit_reml_on_missing, rm_ctrl_en) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FactorialAnova(fa) = kind {
                fa.fit_reml_on_missing = !f.fit_reml_on_missing;
            }
        });
    }
}

const ALL_FAMILY_MODES: [FactorialComparisonFamilyMode; 6] = [
    FactorialComparisonFamilyMode::Standard,
    FactorialComparisonFamilyMode::CellsDifferingByOneFactor,
    FactorialComparisonFamilyMode::PerSliceFamilies,
    FactorialComparisonFamilyMode::TwoFactorFamilies,
    FactorialComparisonFamilyMode::SingleGrandFamily,
    FactorialComparisonFamilyMode::PreselectedPairs,
];

fn family_mode_label(locale: &str, mode: FactorialComparisonFamilyMode) -> &'static str {
    match mode {
        FactorialComparisonFamilyMode::Standard => tr(locale, "stat_params.fac.family.standard"),
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor => tr(locale, "stat_params.fac.family.one_factor_diff"),
        FactorialComparisonFamilyMode::PerSliceFamilies => tr(locale, "stat_params.fac.family.per_slice"),
        FactorialComparisonFamilyMode::TwoFactorFamilies => tr(locale, "stat_params.fac.family.two_factor"),
        FactorialComparisonFamilyMode::SingleGrandFamily => tr(locale, "stat_params.fac.family.grand"),
        FactorialComparisonFamilyMode::PreselectedPairs => tr(locale, "stat_params.fac.family.preselected"),
    }
}

const fn family_mode_slug(mode: FactorialComparisonFamilyMode) -> &'static str {
    match mode {
        FactorialComparisonFamilyMode::Standard => "standard",
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor => "one_factor_diff",
        FactorialComparisonFamilyMode::PerSliceFamilies => "per_slice",
        FactorialComparisonFamilyMode::TwoFactorFamilies => "two_factor",
        FactorialComparisonFamilyMode::SingleGrandFamily => "grand",
        FactorialComparisonFamilyMode::PreselectedPairs => "preselected",
    }
}

fn record_mv_dropdown_popup(row: &mut FormCtx<'_>, popup_resp: Option<&egui::Response>, popup_wid: &str, label: &str) {
    if let Some(resp) = popup_resp {
        let popup_rect = resp.rect;
        let clipped = if row.meta.viewport_rect.is_positive() { row.meta.viewport_rect.intersect(popup_rect) } else { popup_rect };
        if clipped.is_positive() {
            let owned = label.to_owned();
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Menu, true, owned.clone()));
            row.meta.record(FrameInspectNodeMeta {
                egui_id: resp.id,
                accesskit_id: resp.id.accesskit_id(),
                widget_id: popup_wid.to_owned(),
                role: String::from("listbox"),
                label: label.to_owned(),
                command_id: None,
                value: Some(json!(true)),
                enabled: true,
                disabled_reason: None,
                unclipped_rect: popup_rect,
                clipped_rect: clipped,
                z_layer: ZLayer::DropdownMenu,
                ellipsized: false,
                full_label: None,
                action_rank: None,
            });
        }
    }
}

/// Render Factorial ANOVA `comparison_family_mode` and `preselected_pairs` controls inside the Comparisons tab (`R34.13`).
pub(super) fn render_factorial_comparison_family_controls(
    ui: &mut Ui,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let AnalysisKind::FactorialAnova(f) = &spec.kind else {
        state.numeric_field_errors.remove("edit.fac.preselected_pairs");
        state.numeric_field_errors.remove("edit.fac.comparison_family_mode");
        return;
    };
    let locale = tokens.locale;
    let m = tokens.metrics;
    ui.add_space(m.space_lg);
    crate::egui_shell::ui_kit::settings_card(ui, tokens, Some(tr(locale, "stat_params.fac.family_mode_title")), |ui| {
        let mut form = FormCtx::modal(ui, tokens, meta);
        form.ui.label(egui::RichText::new(tr(locale, "stat_params.fac.family_mode_tooltip")).small().color(tokens.text_muted));
        form.ui.add_space(m.space_xs);

        let cur_label = family_mode_label(locale, f.comparison_family_mode);
        let mut picked_mode: Option<FactorialComparisonFamilyMode> = None;
        form.horizontal(|row| {
            let drop_w = (row.ui.available_width() - 8.0).clamp_or_lo(200.0, 340.0);
            let cb = dropdown("edit_fac_comparison_family_mode", cur_label)
                .width(drop_w)
                .emphasized_border(true)
                .accessible_name(format!("{}: {cur_label}", tr(locale, "stat_params.fac.family_mode_title")))
                .show_ui(row.ui, |ui| {
                    for &mode in &ALL_FAMILY_MODES {
                        let lbl = family_mode_label(locale, mode);
                        let is_sel = f.comparison_family_mode == mode;
                        let supported = curvebook_stats::anova::factorial_family_mode_is_supported(mode, &f.multiplicity);
                        let reason = (!supported).then(|| tr(locale, "stat_params.fac.family_conflict"));
                        let mut resp = ui.add_enabled(supported, egui::Button::selectable(is_sel, lbl));
                        if let Some(reason) = reason {
                            resp = crate::egui_shell::ui_kit::show_tooltip(
                                &resp,
                                tokens,
                                crate::egui_shell::ui_kit::TooltipSpec::new(lbl).with_disabled_reason(reason),
                            );
                        }
                        let wid = format!("edit.fac.family.{}", family_mode_slug(mode));
                        record_widget(
                            ui,
                            row.meta,
                            &resp,
                            WidgetMetaSpec {
                                value: Some(json!(is_sel)),
                                enabled: supported,
                                disabled_reason: reason,
                                ..WidgetMetaSpec::new(&wid, "option", lbl, ZLayer::DropdownMenu)
                            },
                        );
                        if supported && resp.clicked() {
                            picked_mode = Some(mode);
                        }
                    }
                });
            record_mv_dropdown_popup(
                row,
                cb.popup_response.as_ref(),
                "popup.edit_fac_comparison_family_mode",
                tr(locale, "stat_params.fac.family_mode_title"),
            );
            record_widget(
                row.ui,
                row.meta,
                &cb.response,
                WidgetMetaSpec {
                    value: Some(json!(cur_label)),
                    ellipsized: cb.ellipsized,
                    full_label: cb.ellipsized.then_some(cur_label),
                    ..WidgetMetaSpec::new("edit.fac.comparison_family_mode", "combobox", cur_label, row.z_layer)
                },
            );
        });
        let is_preselected = f.comparison_family_mode == FactorialComparisonFamilyMode::PreselectedPairs;
        let cell_labels = if is_preselected || picked_mode == Some(FactorialComparisonFamilyMode::PreselectedPairs) {
            state.predicate_cache.factorial_cells(app.mutation_seq(), app.document(), spec, f)
        } else {
            std::sync::Arc::from([])
        };
        let first_pair = match &cell_labels[..] {
            [(a, _), (b, _), ..] => Some((*a, *b)),
            _ => None,
        };
        if let Some(mode) = picked_mode {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FactorialAnova(fa) = kind {
                    fa.comparison_family_mode = mode;
                    if mode == FactorialComparisonFamilyMode::PreselectedPairs && fa.preselected_pairs.is_empty() {
                        fa.preselected_pairs.extend(first_pair);
                    }
                }
            });
        }

        let is_dunnett = matches!(f.multiplicity.method, MultiplicityMethod::Dunnett { .. });
        let family_supported = curvebook_stats::anova::factorial_family_mode_is_supported(f.comparison_family_mode, &f.multiplicity);
        if family_supported || (is_preselected && is_dunnett) {
            state.numeric_field_errors.remove("edit.fac.comparison_family_mode");
        } else {
            state
                .numeric_field_errors
                .insert(String::from("edit.fac.comparison_family_mode"), String::from(tr(locale, "stat_params.fac.family_conflict")));
        }
        render_numeric_field_errors(&mut form, state, &["edit.fac.comparison_family_mode"]);
        if is_preselected {
            let label_for_cell = |flat_idx: usize| -> String {
                cell_labels.iter().find(|(ci, _)| *ci == flat_idx).map(|(_, lbl)| lbl.clone()).unwrap_or_else(|| format!("Cell {}", flat_idx + 1))
            };
            form.ui.add_space(m.space_sm);
            form.section_title_with_tooltip(tr(locale, "stat_params.fac.preselected_title"), tr(locale, "stat_params.fac.family_mode_tooltip"));

            let mut remove_idx: Option<usize> = None;
            for (idx, &(cell_a, cell_b)) in f.preselected_pairs.iter().enumerate() {
                let mut next_a: Option<usize> = None;
                let mut next_b: Option<usize> = None;
                let lbl_a = label_for_cell(cell_a);
                let lbl_b = label_for_cell(cell_b);
                form.horizontal_wrapped(|row| {
                    let cb_a = dropdown(format!("edit_fac_presel_a_{idx}"), &lbl_a)
                        .width(150.0)
                        .emphasized_border(true)
                        .accessible_name(format!("Pair {} Cell A: {lbl_a}", idx + 1))
                        .show_ui(row.ui, |ui| {
                            for (ci, clbl) in cell_labels.iter() {
                                let is_sel = cell_a == *ci;
                                let resp = ui.add(egui::Button::selectable(is_sel, clbl));
                                let opt_wid = format!("edit.fac.preselected.{idx}.a.{ci}");
                                record_widget(
                                    ui,
                                    row.meta,
                                    &resp,
                                    WidgetMetaSpec {
                                        value: Some(json!(is_sel)),
                                        ..WidgetMetaSpec::new(&opt_wid, "option", clbl, ZLayer::DropdownMenu)
                                    },
                                );
                                if resp.clicked() {
                                    next_a = Some(*ci);
                                }
                            }
                        });
                    record_mv_dropdown_popup(row, cb_a.popup_response.as_ref(), &format!("popup.edit_fac_presel_a_{idx}"), "Cell A");
                    record_widget(
                        row.ui,
                        row.meta,
                        &cb_a.response,
                        WidgetMetaSpec {
                            value: Some(json!(lbl_a)),
                            ellipsized: cb_a.ellipsized,
                            full_label: cb_a.ellipsized.then_some(lbl_a.as_str()),
                            ..WidgetMetaSpec::new(&format!("edit.fac.preselected.{idx}.a"), "combobox", &lbl_a, row.z_layer)
                        },
                    );

                    row.ui.label("vs");

                    let cb_b = dropdown(format!("edit_fac_presel_b_{idx}"), &lbl_b)
                        .width(150.0)
                        .emphasized_border(true)
                        .accessible_name(format!("Pair {} Cell B: {lbl_b}", idx + 1))
                        .show_ui(row.ui, |ui| {
                            for (ci, clbl) in cell_labels.iter() {
                                let is_sel = cell_b == *ci;
                                let resp = ui.add(egui::Button::selectable(is_sel, clbl));
                                let opt_wid = format!("edit.fac.preselected.{idx}.b.{ci}");
                                record_widget(
                                    ui,
                                    row.meta,
                                    &resp,
                                    WidgetMetaSpec {
                                        value: Some(json!(is_sel)),
                                        ..WidgetMetaSpec::new(&opt_wid, "option", clbl, ZLayer::DropdownMenu)
                                    },
                                );
                                if resp.clicked() {
                                    next_b = Some(*ci);
                                }
                            }
                        });
                    record_mv_dropdown_popup(row, cb_b.popup_response.as_ref(), &format!("popup.edit_fac_presel_b_{idx}"), "Cell B");
                    record_widget(
                        row.ui,
                        row.meta,
                        &cb_b.response,
                        WidgetMetaSpec {
                            value: Some(json!(lbl_b)),
                            ellipsized: cb_b.ellipsized,
                            full_label: cb_b.ellipsized.then_some(lbl_b.as_str()),
                            ..WidgetMetaSpec::new(&format!("edit.fac.preselected.{idx}.b"), "combobox", &lbl_b, row.z_layer)
                        },
                    );

                    let rm_wid = format!("edit.fac.preselected.{idx}.remove");
                    if row
                        .modal_button(ModalButtonSpec {
                            widget_id: &rm_wid,
                            label: tr(locale, "stat_params.fac.preselected_remove"),
                            command_id: None,
                            selected: false,
                            primary: false,
                            enabled: true,
                            disabled_reason: None,
                            ranked: false,
                        })
                        .clicked()
                    {
                        remove_idx = Some(idx);
                    }
                });
                if next_a.is_some() || next_b.is_some() {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::FactorialAnova(fa) = kind
                            && let Some(pair) = fa.preselected_pairs.get_mut(idx)
                        {
                            if let Some(a) = next_a {
                                pair.0 = a;
                            }
                            if let Some(b) = next_b {
                                pair.1 = b;
                            }
                        }
                    });
                }
            }

            if let Some(rm) = remove_idx {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::FactorialAnova(fa) = kind
                        && rm < fa.preselected_pairs.len()
                    {
                        fa.preselected_pairs.remove(rm);
                    }
                });
            }

            if form
                .modal_button(ModalButtonSpec {
                    widget_id: "edit.fac.preselected.add",
                    label: tr(locale, "stat_params.fac.preselected_add"),
                    command_id: None,
                    selected: false,
                    primary: false,
                    enabled: first_pair.is_some(),
                    disabled_reason: first_pair.is_none().then(|| tr(locale, "stat_params.fac.preselected_no_cells")),
                    ranked: false,
                })
                .clicked()
                && let Some(mut next_pair) = first_pair
            {
                'find_pair: for (i, &(a, _)) in cell_labels.iter().enumerate() {
                    for &(b, _) in cell_labels.iter().skip(i + 1) {
                        if !f.preselected_pairs.contains(&(a, b)) && !f.preselected_pairs.contains(&(b, a)) {
                            next_pair = (a, b);
                            break 'find_pair;
                        }
                    }
                }
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::FactorialAnova(fa) = kind {
                        fa.preselected_pairs.push(next_pair);
                    }
                });
            }

            let has_valid_pairs = !f.preselected_pairs.is_empty() && f.preselected_pairs.iter().all(|&(a, b)| a != b);
            if is_dunnett && f.multiplicity.method != MultiplicityMethod::None {
                state
                    .numeric_field_errors
                    .insert(String::from("edit.fac.preselected_pairs"), String::from(tr(locale, "stat_params.fac.preselected_dunnett_conflict")));
            } else if f.multiplicity.method != MultiplicityMethod::None && !has_valid_pairs {
                state
                    .numeric_field_errors
                    .insert(String::from("edit.fac.preselected_pairs"), String::from(tr(locale, "stat_params.fac.preselected_empty")));
            } else {
                state.numeric_field_errors.remove("edit.fac.preselected_pairs");
            }
            render_numeric_field_errors(&mut form, state, &["edit.fac.preselected_pairs"]);
        } else {
            state.numeric_field_errors.remove("edit.fac.preselected_pairs");
        }
    });
}

pub(super) struct MultivariateDesignCtx<'a> {
    pub doc: &'a ProjectDocument,
    pub ep: &'a EditAnalysisParametersState,
    pub spec: &'a AnalysisSpec,
    pub mv: &'a MultivariateSpec,
    pub locale_preset: &'a LocalePreset,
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
            CheckItem::new("edit.pca.biplot", tr(locale, "pca.generate_biplot"), ep.mv_corr.pca_biplot, false),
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
        let next_rule = match choice {
            PcaRetentionChoice::KaiserOrParallel => PcaRetentionRule::KaiserOrParallel,
            PcaRetentionChoice::EigenvalueCutoff => match retention_rule {
                PcaRetentionRule::EigenvalueCutoff(v) => PcaRetentionRule::EigenvalueCutoff(v),
                _ => PcaRetentionRule::EigenvalueCutoff(1.0),
            },
            PcaRetentionChoice::FixedCount => match retention_rule {
                PcaRetentionRule::FixedCount(n) => PcaRetentionRule::FixedCount(n.max(1)),
                _ => PcaRetentionRule::FixedCount(2),
            },
            PcaRetentionChoice::CumulativeVariancePercent => match retention_rule {
                PcaRetentionRule::CumulativeVariancePercent(p) => PcaRetentionRule::CumulativeVariancePercent(p),
                _ => PcaRetentionRule::CumulativeVariancePercent(80.0),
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
                        bounds: NumericBounds::ClosedRange(1.0, 100.0),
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
        if let Some(idx) = form.toggle_row(items) {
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
    state: &mut StatsModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let MultivariateDesignCtx { doc, ep, spec, mv, locale_preset } = mvx;
    let mut form = FormCtx::modal(ui, tokens, meta);
    let locale = form.tokens.locale;
    match mv {
        MultivariateSpec::Pca { .. } => {
            render_pca_design_controls(&mut form, MultivariateDesignCtx { doc, ep, spec, mv, locale_preset }, state, intents);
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
        MultivariateSpec::Clustering {
            k_means_k,
            distance,
            linkage,
            k_sweep_max,
            consensus_optimal_k,
            kmeans_algorithm,
            cluster_direction,
            cut_height,
            ..
        } => {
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
            let mut next_cut: Option<Option<f64>> = None;
            form.horizontal(|row| {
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
            if eff_cut.is_some_and(|h| h < 0.0) {
                state
                    .numeric_field_errors
                    .insert(String::from("edit.cluster.cut_height_neg"), String::from(tr(locale, "stat_params.cluster.cut_height_non_neg")));
            } else {
                state.numeric_field_errors.remove("edit.cluster.cut_height_neg");
            }
            render_numeric_field_errors(&mut form, state, &["edit.cluster.cut_height", "edit.cluster.cut_height_neg"]);
            if let Some(h_opt) = next_cut {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { cut_height: ch, .. }) = kind {
                        *ch = h_opt;
                    }
                });
            }

            form.ui.add_space(4.0);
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
            form.section_title_with_tooltip(tr(locale, "stat_params.cluster.kmeans_alg_title"), tr(locale, "stat_params.cluster.kmeans_alg_tooltip"));
            if let Some(alg) = form.segmented_row([
                SegmentItem::new(
                    "edit.cluster.kmeans_alg.lloyd",
                    tr(locale, "stat_params.cluster.alg.lloyd"),
                    KMeansAlgorithm::Lloyd,
                    *kmeans_algorithm == KMeansAlgorithm::Lloyd,
                ),
                SegmentItem::new(
                    "edit.cluster.kmeans_alg.hartigan_wong",
                    tr(locale, "stat_params.cluster.alg.hartigan_wong"),
                    KMeansAlgorithm::HartiganWong,
                    *kmeans_algorithm == KMeansAlgorithm::HartiganWong,
                ),
                SegmentItem::new(
                    "edit.cluster.kmeans_alg.macqueen",
                    tr(locale, "stat_params.cluster.alg.macqueen"),
                    KMeansAlgorithm::MacQueen,
                    *kmeans_algorithm == KMeansAlgorithm::MacQueen,
                ),
            ]) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Multivariate(MultivariateSpec::Clustering { kmeans_algorithm: ka, .. }) = kind {
                        *ka = alg;
                    }
                });
            }
            if form.modal_checkbox(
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
            if form.modal_checkbox(
                "edit.cluster.dendrogram",
                tr(locale, "cluster.generate_dendrogram"),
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

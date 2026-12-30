//! `[Compare]` tab for the `Nonlinear Curve Fitting` modal.

use curvebook_doc::{
    CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, ModelComparisonMethod, ModelComparisonQuestion, ModelComparisonSpec,
    NonlinearFitSpec, ProjectDocument, TableArchetype,
};
use curvebook_fit::{builtin_nesting_relation, nested_builtin_partners};
use egui::{Id, Ui, Vec2};

use crate::i18n::{LocalePreset, tr};
use crate::modal_predicates::{ControlEnablement, r_fit_contrast_control_picker, r_fit_parameter_contrasts};

use super::super::form_ctx::{FormCtx, RadioItem, SegmentItem};
use super::super::stats_modals::fit_compare_definition;
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::helpers::{edit_fit_draft, format_fit_number, parse_fit_number, resolve_fit_source_sheet, uses_predicted_y_irls};
use super::{FitModalEguiState, RememberedFitComparison, builtin_catalog};

fn remember_active_comparison(nl: &NonlinearFitSpec, alt_id: &str, mem: &mut RememberedFitComparison) {
    if let Some((_, q)) = nl.effective_comparison() {
        mem.comparison_question = Some(q.clone());
        match &q {
            ModelComparisonQuestion::AlternativeEquation { alternative_equation_id } => {
                mem.alt_equation_id = Some(alternative_equation_id.clone());
            }
            ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params } => {
                mem.shared_params = Some(shared_params.clone());
            }
            ModelComparisonQuestion::ParameterEqualsTheoretical { param, theoretical_value } => {
                mem.theoretical = Some((param.clone(), *theoretical_value));
            }
            ModelComparisonQuestion::SingleGlobalCurveVsSeparate => {}
        }
        if mem.alt_equation_id.is_none() && !alt_id.is_empty() {
            mem.alt_equation_id = Some(alt_id.to_owned());
        }
    }
}

fn is_nested_alternative(nl: &NonlinearFitSpec, alt_id: &str) -> bool {
    nl.custom_dsl.is_none() && builtin_nesting_relation(&nl.equation_id, alt_id).is_some()
}

fn is_same_primary_builtin(nl: &NonlinearFitSpec, candidate_id: &str) -> bool {
    nl.custom_dsl.is_none() && candidate_id == nl.equation_id
}

fn default_alt_equation_id(nl: &NonlinearFitSpec, method: ModelComparisonMethod, current_alt: &str) -> String {
    let requires_nesting = matches!(method, ModelComparisonMethod::ExtraSumOfSquaresF | ModelComparisonMethod::LikelihoodRatioTest);
    if requires_nesting {
        if !is_same_primary_builtin(nl, current_alt) && is_nested_alternative(nl, current_alt) {
            return current_alt.to_owned();
        }
        if nl.custom_dsl.is_none()
            && let Some(&partner) = nested_builtin_partners(&nl.equation_id).first()
        {
            return partner.to_owned();
        }
    }
    if !is_same_primary_builtin(nl, current_alt) {
        return current_alt.to_owned();
    }
    // `CB-616` / `CB-1922`: Avoid self-comparison on built-in models, while allowing custom DSL
    // equations to compare against any built-in model including the one they were cloned from.
    builtin_catalog().iter().find(|entry| !is_same_primary_builtin(nl, &entry.id)).map_or_else(|| current_alt.to_owned(), |entry| entry.id.clone())
}

pub(super) struct FitCompareTabCtx<'a> {
    pub(super) doc: Option<&'a ProjectDocument>,
    pub(super) spec: &'a curvebook_doc::AnalysisSpec,
    pub(super) nl: &'a NonlinearFitSpec,
    pub(super) param_names: &'a [String],
    pub(super) locale: &'a str,
    pub(super) locale_preset: &'a LocalePreset,
}

fn format_mv_curve_numbering_label(mv: &curvebook_doc::MultipleVariablesTable, y_cols: &[usize], tokens: &[String]) -> String {
    if let Some(last) = tokens.last()
        && let Some(y_slot_str) = last.strip_prefix("__cb_y_")
        && let Ok(y_slot) = y_slot_str.parse::<usize>()
    {
        let group_label = tokens.get(..tokens.len().saturating_sub(1)).map_or_else(String::new, |head| head.join(" / "));
        let y_title = y_cols.get(y_slot).and_then(|&col| mv.variables.get(col)).map(|v| v.title.trim()).filter(|t| !t.is_empty());
        return match (y_title, group_label.is_empty()) {
            (Some(yt), false) => format!("{yt}: {group_label}"),
            (Some(yt), true) => yt.to_owned(),
            (None, false) => group_label,
            (None, true) => format!("Curve {}", y_slot + 1),
        };
    }
    tokens.join(" / ")
}

fn level_numbering_matches_y_cols(numbering: &curvebook_doc::LevelNumbering, y_cols: &[usize]) -> bool {
    if numbering.levels.is_empty() {
        return false;
    }
    if y_cols.len() <= 1 {
        return numbering.levels.iter().all(|tokens| !tokens.last().is_some_and(|t| t.starts_with("__cb_y_")));
    }
    let mut seen_slots = vec![false; y_cols.len()];
    for tokens in &numbering.levels {
        let Some(slot) = tokens.last().and_then(|t| t.strip_prefix("__cb_y_")).and_then(|s| s.parse::<usize>().ok()) else {
            return false;
        };
        let Some(flag) = seen_slots.get_mut(slot) else {
            return false;
        };
        *flag = true;
    }
    seen_slots.into_iter().all(std::convert::identity)
}

fn fit_dataset_entries_for_contrasts(
    doc: Option<&ProjectDocument>,
    spec: &curvebook_doc::AnalysisSpec,
    nl: &NonlinearFitSpec,
) -> Vec<(usize, String)> {
    let Some(doc) = doc else {
        return Vec::new();
    };
    let Some(sheet) = resolve_fit_source_sheet(doc, spec) else {
        return Vec::new();
    };
    if let TableArchetype::MultipleVariables(mv) = &sheet.archetype {
        let y_cols = nl.effective_mv_y_columns();
        if !nl.mv_group_columns.is_empty()
            && let Some(numbering) =
                spec.level_numbering.first().filter(|n| n.columns == nl.mv_group_columns && level_numbering_matches_y_cols(n, &y_cols))
        {
            let filter_by_sel = curvebook_doc::nl_selected_data_sets_are_curves(nl) && !spec.selected_data_sets.is_empty();
            let entries: Vec<(usize, String)> = numbering
                .levels
                .iter()
                .enumerate()
                .filter(|(idx, _)| !filter_by_sel || spec.selected_data_sets.contains(idx))
                .map(|(idx, tokens)| (idx, format_mv_curve_numbering_label(mv, &y_cols, tokens)))
                .collect();
            if !entries.is_empty() {
                return entries;
            }
        }
        return curvebook_fit::extract_datasets_from_sheet_multi(sheet, &spec.selected_data_sets, &nl.mv_group_columns, &nl.mv_x_columns, &y_cols)
            .map(|datasets| datasets.into_iter().map(|ds| (ds.data_set_index, ds.label)).collect())
            .unwrap_or_default();
    }
    let all_titles: Vec<String> = match &sheet.archetype {
        TableArchetype::Xy(xy) => xy.data_sets.iter().map(|ds| ds.title.clone()).collect(),
        TableArchetype::Grouped(gr) => gr.data_sets.iter().map(|ds| ds.title.clone()).collect(),
        TableArchetype::Column(col) => col.data_sets.iter().map(|ds| ds.title.clone()).collect(),
        _ => Vec::new(),
    };
    if spec.selected_data_sets.is_empty() {
        all_titles.into_iter().enumerate().collect()
    } else {
        spec.selected_data_sets.iter().filter_map(|&idx| all_titles.get(idx).map(|title| (idx, title.clone()))).collect()
    }
}

fn resolve_contrast_control_column(family: CurveContrastFamily, entries: &[(usize, String)]) -> usize {
    let default_col = entries.first().map_or(0, |(col_idx, _)| *col_idx);
    match family {
        CurveContrastFamily::VsControl { control_dataset_index } => {
            if entries.is_empty() || entries.iter().any(|(col_idx, _)| *col_idx == control_dataset_index) {
                control_dataset_index
            } else {
                default_col
            }
        }
        CurveContrastFamily::AllPairs => default_col,
    }
}

pub(super) fn render_fit_compare_tab(
    ui: &mut Ui,
    tab_ctx: &FitCompareTabCtx<'_>,
    state: &mut FitModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FitCompareTabCtx { doc: _, spec, nl, param_names, locale, locale_preset } = *tab_ctx;
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Compare Two Models",
        "Test whether a simpler (null) model fits as well as a more complex model using the extra sum-of-squares F-test or AICc.",
    );
    let predicted_y_irls = uses_predicted_y_irls(nl);
    if predicted_y_irls {
        form.ui.label(
            egui::RichText::new(
                "Fixed-weight Predicted-Y IRLS weighting is active: point estimates and GLS standard errors remain available, while Gaussian AICc, BIC, Extra-SS F, and Likelihood Ratio Test model comparisons are withheld. Choose \"Fit one model only\" or switch to Observed-Y / unweighted least squares on the Weight tab.",
            )
            .small()
            .color(tokens.text_muted),
        );
    }
    let cmp_en = if predicted_y_irls {
        ControlEnablement::disabled(
            "Withheld under fixed-weight Predicted-Y IRLS weighting; switch to Observed-Y or unweighted least squares on the Weight tab.",
        )
    } else {
        ControlEnablement::enabled()
    };
    let eff_cmp = nl.effective_comparison();
    let eff_method = eff_cmp.as_ref().map(|(m, _)| *m);
    let alt_id = match eff_cmp.as_ref().map(|(_, q)| q) {
        Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id }) => alternative_equation_id.clone(),
        _ => match &nl.comparison {
            Some(ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id })
            | Some(ModelComparisonSpec::Aicc { alternative_equation_id })
            | Some(ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id }) => alternative_equation_id.clone(),
            None => String::from("straight_line"),
        },
    };
    if let Some(comp) = form.radio_grid(
        [
            RadioItem::new("fit.cmp.none", "Fit one model only (no comparison)", None),
            RadioItem::new("fit.cmp.extra_f", "Extra sum-of-squares F test (nested models)", Some(ModelComparisonMethod::ExtraSumOfSquaresF))
                .with_enablement(cmp_en.clone())
                .with_definition(fit_compare_definition(locale, ModelComparisonMethod::ExtraSumOfSquaresF)),
            RadioItem::new("fit.cmp.aicc", "Compare AICc evidence ratio (nested or non-nested)", Some(ModelComparisonMethod::Aicc))
                .with_enablement(cmp_en.clone())
                .with_definition(fit_compare_definition(locale, ModelComparisonMethod::Aicc)),
            RadioItem::new(
                "fit.cmp.lrt",
                "Likelihood Ratio Test (nested models / Poisson Deviance)",
                Some(ModelComparisonMethod::LikelihoodRatioTest),
            )
            .with_enablement(cmp_en.clone())
            .with_definition(fit_compare_definition(locale, ModelComparisonMethod::LikelihoodRatioTest)),
        ],
        |&m| eff_method == m,
    ) && comp != eff_method
    {
        if let Some(next_method) = comp {
            let toggling_back = eff_method.is_none();
            let seed_alt = if toggling_back { state.remembered_comparison.alt_equation_id.as_deref().unwrap_or(&alt_id) } else { alt_id.as_str() };
            let next_alt = default_alt_equation_id(nl, next_method, seed_alt);
            let restored_q = if toggling_back {
                match state.remembered_comparison.comparison_question.as_ref() {
                    Some(ModelComparisonQuestion::AlternativeEquation { .. }) => {
                        Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: next_alt.clone() })
                    }
                    Some(ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params }) => {
                        let valid: Vec<String> = shared_params.iter().filter(|p| param_names.iter().any(|cand| cand == *p)).cloned().collect();
                        (!valid.is_empty()).then_some(ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params: valid })
                    }
                    Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param, theoretical_value })
                        if param_names.iter().any(|cand| cand == param) =>
                    {
                        state.compare_theoretical_draft = format_fit_number(*theoretical_value, locale_preset);
                        Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: param.clone(), theoretical_value: *theoretical_value })
                    }
                    Some(ModelComparisonQuestion::SingleGlobalCurveVsSeparate) => Some(ModelComparisonQuestion::SingleGlobalCurveVsSeparate),
                    _ => None,
                }
            } else {
                None
            };
            edit_fit_draft(spec, intents, |fit| {
                let next_cmp = match next_method {
                    ModelComparisonMethod::ExtraSumOfSquaresF => {
                        ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: next_alt.clone() }
                    }
                    ModelComparisonMethod::Aicc => ModelComparisonSpec::Aicc { alternative_equation_id: next_alt.clone() },
                    ModelComparisonMethod::LikelihoodRatioTest => {
                        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: next_alt.clone() }
                    }
                };
                fit.comparison_method = Some(next_method);
                if toggling_back {
                    if let Some(q) = restored_q {
                        fit.comparison = None;
                        fit.comparison_question = Some(q);
                    } else {
                        fit.comparison = Some(next_cmp);
                        fit.comparison_question = None;
                    }
                } else if fit.comparison_question.is_some() {
                    fit.comparison = None;
                    if matches!(fit.comparison_question, Some(ModelComparisonQuestion::AlternativeEquation { .. })) {
                        fit.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: next_alt });
                    }
                } else {
                    fit.comparison = Some(next_cmp);
                }
            });
        } else {
            remember_active_comparison(nl, &alt_id, &mut state.remembered_comparison);
            edit_fit_draft(spec, intents, |fit| {
                fit.comparison = None;
                fit.comparison_question = None;
                fit.comparison_method = None;
            });
        }
    }

    let en = ControlEnablement::enabled();
    if form.modal_checkbox("fit.cmp.prefer_well_defined", tr(locale, "fit.cmp.prefer_well_defined"), nl.prefer_well_defined_fit, &en) {
        edit_fit_draft(spec, intents, |fit| fit.prefer_well_defined_fit = !nl.prefer_well_defined_fit);
    }

    if eff_cmp.is_some() {
        form.ui.add_space(6.0);
        form.section_title_with_tooltip(
            tr(locale, "fit.cmp.question.heading"),
            "Choose whether to compare two different equations, test if one curve fits all datasets, or test a constrained parameter value.",
        );
        let first_param = param_names.first().cloned().unwrap_or_else(|| String::from("HillSlope"));
        let active_q = nl.comparison_question.as_ref();
        let active_tag: u8 = match active_q {
            None | Some(ModelComparisonQuestion::AlternativeEquation { .. }) => 0,
            Some(ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { .. }) => 1,
            Some(ModelComparisonQuestion::SingleGlobalCurveVsSeparate) => 2,
            Some(ModelComparisonQuestion::ParameterEqualsTheoretical { .. }) => 3,
        };
        if let Some(picked) = form.radio_grid(
            [
                RadioItem::new("fit.cmp.q.alt_eq", tr(locale, "fit.cmp.q.alt_eq"), 0u8).with_enablement(cmp_en.clone()),
                RadioItem::new("fit.cmp.q.param_inv", tr(locale, "fit.cmp.q.param_inv"), 1u8).with_enablement(cmp_en.clone()),
                RadioItem::new("fit.cmp.q.global_vs_sep", tr(locale, "fit.cmp.q.global_vs_sep"), 2u8).with_enablement(cmp_en.clone()),
                RadioItem::new("fit.cmp.q.theoretical", tr(locale, "fit.cmp.q.theoretical"), 3u8).with_enablement(cmp_en.clone()),
            ],
            |&tag| tag == active_tag,
        ) && picked != active_tag
        {
            remember_active_comparison(nl, &alt_id, &mut state.remembered_comparison);
            let next_method = eff_method.unwrap_or(ModelComparisonMethod::ExtraSumOfSquaresF);
            let next_q = match picked {
                0 => {
                    let seed_alt = state.remembered_comparison.alt_equation_id.as_deref().unwrap_or(&alt_id);
                    let next_alt = default_alt_equation_id(nl, next_method, seed_alt);
                    ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: next_alt }
                }
                1 => {
                    let shared_params = state
                        .remembered_comparison
                        .shared_params
                        .as_ref()
                        .map(|saved| saved.iter().filter(|p| param_names.iter().any(|cand| cand == *p)).cloned().collect::<Vec<_>>())
                        .filter(|v| !v.is_empty())
                        .unwrap_or_else(|| vec![first_param.clone()]);
                    ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params }
                }
                2 => ModelComparisonQuestion::SingleGlobalCurveVsSeparate,
                _ => {
                    let (param, val) = state
                        .remembered_comparison
                        .theoretical
                        .as_ref()
                        .filter(|(p, _)| param_names.iter().any(|cand| cand == p))
                        .map_or_else(|| (first_param.clone(), 1.0), |(p, v)| (p.clone(), *v));
                    state.compare_theoretical_draft = format_fit_number(val, locale_preset);
                    ModelComparisonQuestion::ParameterEqualsTheoretical { param, theoretical_value: val }
                }
            };
            edit_fit_draft(spec, intents, |fit| {
                let eff_m = fit
                    .comparison_method
                    .or_else(|| fit.comparison.as_ref().map(ModelComparisonSpec::method))
                    .unwrap_or(ModelComparisonMethod::ExtraSumOfSquaresF);
                fit.comparison = None;
                fit.comparison_method = Some(eff_m);
                fit.comparison_question = Some(next_q);
            });
        }
    }

    if let Some((active_method, active_question)) = eff_cmp {
        match active_question {
            ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params } => {
                render_param_invariance_section(&mut form, spec, param_names, &shared_params, &cmp_en, intents);
            }
            ModelComparisonQuestion::ParameterEqualsTheoretical { param, theoretical_value } => {
                render_param_theoretical_section(&mut form, tab_ctx, &param, theoretical_value, &cmp_en, state, intents);
            }
            ModelComparisonQuestion::SingleGlobalCurveVsSeparate => {}
            ModelComparisonQuestion::AlternativeEquation { .. } => {
                render_alternative_equation_picker(
                    &mut form,
                    AltEqPickerCtx { tab_ctx, active_method, alt_id: &alt_id, predicted_y_irls, cmp_en: &cmp_en },
                    state,
                    intents,
                );
            }
        }
    }

    render_parameter_contrasts_section(&mut form, tab_ctx, state, intents);
}

fn render_parameter_contrasts_section(
    form: &mut FormCtx<'_>,
    tab_ctx: &FitCompareTabCtx<'_>,
    state: &mut FitModalEguiState,
    intents: &mut PendingUiIntents,
) {
    let FitCompareTabCtx { doc, spec, nl, locale, .. } = *tab_ctx;
    form.ui.add_space(form.tokens.metrics.space_md);
    crate::egui_shell::ui_kit::settings_row_divider(form.ui, form.tokens);
    form.ui.add_space(form.tokens.metrics.space_xs);
    form.section_title_with_tooltip(tr(locale, "fit.cmp.contrast.heading"), tr(locale, "fit.cmp.contrast.heading_tooltip"));

    let dataset_entries = fit_dataset_entries_for_contrasts(doc, spec, nl);
    let dataset_count = dataset_entries.len();
    let base_gate = if doc.is_some() { r_fit_parameter_contrasts(dataset_count) } else { ControlEnablement::enabled() };
    let enabled_gate = if !base_gate.enabled { ControlEnablement::disabled(tr(locale, "fit.cmp.contrast.need_two_datasets")) } else { base_gate };
    let is_active = nl.parameter_contrasts.is_some();

    if form.modal_checkbox("fit.cmp.contrast.enable", tr(locale, "fit.cmp.contrast.enable"), is_active && enabled_gate.enabled, &enabled_gate) {
        if let Some(prev) = nl.parameter_contrasts.clone() {
            state.remembered_parameter_contrasts = Some(prev);
            edit_fit_draft(spec, intents, |fit| fit.parameter_contrasts = None);
        } else {
            let remembered = state.remembered_parameter_contrasts.clone();
            edit_fit_draft(spec, intents, |fit| {
                fit.parameter_contrasts = Some(remembered.unwrap_or_else(|| CurveParameterContrastSpec {
                    prefer_profile_ci: fit.profile_likelihood_ci,
                    ..CurveParameterContrastSpec::default()
                }));
            });
        }
    }

    let Some(ref pc) = nl.parameter_contrasts else {
        return;
    };
    if !enabled_gate.enabled {
        return;
    }

    let is_vs_control = matches!(pc.family, CurveContrastFamily::VsControl { .. });
    let cur_control_col = resolve_contrast_control_column(pc.family, &dataset_entries);

    form.ui.add_space(form.tokens.metrics.space_xs);
    form.ui.label(egui::RichText::new(tr(locale, "fit.cmp.contrast.family_label")).small().color(form.tokens.text_muted));
    if let Some(pick_vs_control) = form.segmented_row([
        SegmentItem::new("fit.cmp.contrast.family.all_pairs", tr(locale, "fit.cmp.contrast.all_pairs"), false, !is_vs_control),
        SegmentItem::new("fit.cmp.contrast.family.vs_control", tr(locale, "fit.cmp.contrast.vs_control"), true, is_vs_control),
    ]) {
        edit_fit_draft(spec, intents, |fit| {
            let entry = fit.parameter_contrasts.get_or_insert_with(CurveParameterContrastSpec::default);
            entry.family = if pick_vs_control {
                CurveContrastFamily::VsControl { control_dataset_index: cur_control_col }
            } else {
                CurveContrastFamily::AllPairs
            };
        });
    }

    let ctrl_en = {
        let gate = r_fit_contrast_control_picker(true, is_vs_control);
        if gate.enabled { gate } else { ControlEnablement::disabled(tr(locale, "fit.cmp.contrast.control_disabled")) }
    };
    form.ui.add_space(form.tokens.metrics.space_xs);
    form.horizontal_wrapped(|row| {
        row.ui.label(tr(locale, "fit.cmp.contrast.control_label"));
        let cur_label = dataset_entries
            .iter()
            .find(|(col_idx, _)| *col_idx == cur_control_col)
            .map_or_else(|| format!("Dataset {}", cur_control_col + 1), |(_, lbl)| lbl.clone());
        let mut picked_idx: Option<usize> = None;
        let drop_resp = row
            .ui
            .add_enabled_ui(ctrl_en.enabled, |ui| {
                crate::egui_shell::widgets::dropdown("fit.cmp.contrast.control_dataset", cur_label.clone())
                    .width(200.0)
                    .emphasized_border(true)
                    .show_ui(ui, |ui| {
                        if dataset_entries.is_empty() {
                            for col_idx in 0..2 {
                                let lbl = format!("Dataset {}", col_idx + 1);
                                let selected = is_vs_control && cur_control_col == col_idx;
                                if ui
                                    .add(crate::egui_shell::ui_kit::egui_button(ui, &lbl, crate::egui_shell::ui_kit::ButtonRole::Toggle, selected))
                                    .clicked()
                                {
                                    picked_idx = Some(col_idx);
                                }
                            }
                        } else {
                            for &(col_idx, ref lbl) in &dataset_entries {
                                let selected = is_vs_control && cur_control_col == col_idx;
                                if ui
                                    .add(crate::egui_shell::ui_kit::egui_button(ui, lbl, crate::egui_shell::ui_kit::ButtonRole::Toggle, selected))
                                    .clicked()
                                {
                                    picked_idx = Some(col_idx);
                                }
                            }
                        }
                    })
            })
            .inner;
        let resp = if let Some(reason) = ctrl_en.disabled_reason.as_deref() {
            crate::egui_shell::ui_kit::show_tooltip(
                &drop_resp.response,
                row.tokens,
                crate::egui_shell::ui_kit::TooltipSpec::new(tr(locale, "fit.cmp.contrast.control_label")).with_disabled_reason(reason),
            )
        } else {
            drop_resp.response
        };
        row.record_response(
            &resp,
            crate::egui_shell::FrameInspectEntryInput::new("fit.cmp.contrast.control_dataset", "combobox", &cur_label)
                .enabled(ctrl_en.enabled)
                .disabled_reason(ctrl_en.disabled_reason.as_deref())
                .value(Some(serde_json::json!(cur_control_col))),
        );
        if let Some(next_idx) = picked_idx {
            edit_fit_draft(spec, intents, |fit| {
                let entry = fit.parameter_contrasts.get_or_insert_with(CurveParameterContrastSpec::default);
                entry.family = CurveContrastFamily::VsControl { control_dataset_index: next_idx };
            });
        }
    });

    form.ui.add_space(form.tokens.metrics.space_xs);
    form.ui.label(egui::RichText::new(tr(locale, "fit.cmp.contrast.adj_label")).small().color(form.tokens.text_muted));
    if let Some(adj) = form.segmented_row([
        SegmentItem::new(
            "fit.cmp.contrast.adj.holm",
            tr(locale, "fit.cmp.contrast.adj_holm"),
            CurveContrastAdjustment::Holm,
            pc.adjustment == CurveContrastAdjustment::Holm,
        ),
        SegmentItem::new(
            "fit.cmp.contrast.adj.unadjusted",
            tr(locale, "fit.cmp.contrast.adj_unadjusted"),
            CurveContrastAdjustment::Unadjusted,
            pc.adjustment == CurveContrastAdjustment::Unadjusted,
        ),
        SegmentItem::new(
            "fit.cmp.contrast.adj.bh_fdr",
            tr(locale, "fit.cmp.contrast.adj_bh_fdr"),
            CurveContrastAdjustment::BenjaminiHochbergFdr,
            pc.adjustment == CurveContrastAdjustment::BenjaminiHochbergFdr,
        ),
    ]) {
        edit_fit_draft(spec, intents, |fit| {
            let entry = fit.parameter_contrasts.get_or_insert_with(CurveParameterContrastSpec::default);
            entry.adjustment = adj;
        });
    }

    form.ui.add_space(form.tokens.metrics.space_xs);
    let prof_en = ControlEnablement::enabled();
    if form.modal_checkbox("fit.cmp.contrast.prefer_profile", tr(locale, "fit.cmp.contrast.prefer_profile"), pc.prefer_profile_ci, &prof_en) {
        edit_fit_draft(spec, intents, |fit| {
            let entry = fit.parameter_contrasts.get_or_insert_with(CurveParameterContrastSpec::default);
            entry.prefer_profile_ci = !pc.prefer_profile_ci;
        });
    }
}

fn render_param_invariance_section(
    form: &mut FormCtx<'_>,
    spec: &curvebook_doc::AnalysisSpec,
    param_names: &[String],
    shared_params: &[String],
    cmp_en: &ControlEnablement,
    intents: &mut PendingUiIntents,
) {
    form.ui.add_space(form.tokens.metrics.space_md);
    form.section_title_with_tooltip(
        "Shared Parameters Tested Across Datasets",
        "Choose which model parameters are constrained to be equal across all datasets in the null model.",
    );
    if param_names.is_empty() {
        form.ui.label(egui::RichText::new("No model parameters available.").small().color(form.tokens.text_muted));
        return;
    }
    for p in param_names {
        let is_shared = shared_params.iter().any(|s| s == p);
        let only_one = is_shared && shared_params.len() <= 1;
        let p_en = if !cmp_en.enabled {
            cmp_en.clone()
        } else if only_one {
            ControlEnablement::disabled("At least one parameter must remain selected to test invariance across datasets.")
        } else {
            ControlEnablement::enabled()
        };
        if form.modal_checkbox(&format!("fit.cmp.shared.{p}"), p, is_shared, &p_en) {
            let mut next_shared = shared_params.to_vec();
            if is_shared {
                next_shared.retain(|s| s != p);
            } else {
                next_shared.push(p.clone());
            }
            if !next_shared.is_empty() {
                edit_fit_draft(spec, intents, |fit| {
                    let eff_m = fit
                        .comparison_method
                        .or_else(|| fit.comparison.as_ref().map(ModelComparisonSpec::method))
                        .unwrap_or(ModelComparisonMethod::ExtraSumOfSquaresF);
                    fit.comparison = None;
                    fit.comparison_method = Some(eff_m);
                    fit.comparison_question = Some(ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params: next_shared });
                });
            }
        }
    }
}

fn render_param_theoretical_section(
    form: &mut FormCtx<'_>,
    tab_ctx: &FitCompareTabCtx<'_>,
    param: &str,
    theoretical_value: f64,
    cmp_en: &ControlEnablement,
    state: &mut FitModalEguiState,
    intents: &mut PendingUiIntents,
) {
    let FitCompareTabCtx { spec, param_names, locale_preset, .. } = *tab_ctx;
    form.ui.add_space(form.tokens.metrics.space_md);
    form.section_title_with_tooltip(
        "Parameter & Theoretical Value",
        "Select which parameter is constrained in the null model and enter the theoretical value to test against.",
    );
    if !param_names.is_empty()
        && let Some(picked_param) = form.radio_grid(
            param_names.iter().map(|p| RadioItem::new(format!("fit.cmp.theo.param.{p}"), p.as_str(), p.clone()).with_enablement(cmp_en.clone())),
            |p| p == param,
        )
    {
        edit_fit_draft(spec, intents, |fit| {
            let eff_m = fit
                .comparison_method
                .or_else(|| fit.comparison.as_ref().map(ModelComparisonSpec::method))
                .unwrap_or(ModelComparisonMethod::ExtraSumOfSquaresF);
            fit.comparison = None;
            fit.comparison_method = Some(eff_m);
            fit.comparison_question = Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: picked_param, theoretical_value });
        });
    }
    let theo_id = Id::unique("fit.cmp.theo.value");
    if state.open_session_sheet_id.is_none() && !form.ui.ctx().memory(|m| m.has_focus(theo_id)) && state.compare_theoretical_draft.is_empty() {
        state.compare_theoretical_draft = format_fit_number(theoretical_value, locale_preset);
    }
    let mut theo_invalid = false;
    form.horizontal(|row| {
        row.ui.label("Theoretical Value:");
        let resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_enabled_ui(cmp_en.enabled, |ui| {
                ui.add_sized(
                    Vec2::new(110.0, row.tokens.metrics.min_hit_target_pt),
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut state.compare_theoretical_draft).id(theo_id),
                )
            })
            .inner
        });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, cmp_en.enabled, String::from("Theoretical Value")));
        row.record_response(
            &resp,
            crate::egui_shell::FrameInspectEntryInput::new("fit.cmp.theo.value", "textbox", "Theoretical Value")
                .enabled(cmp_en.enabled)
                .disabled_reason(cmp_en.disabled_reason.as_deref())
                .value(Some(serde_json::json!(state.compare_theoretical_draft))),
        );
        let trimmed = state.compare_theoretical_draft.trim();
        if resp.changed() {
            if let Some(parsed) = parse_fit_number(trimmed, locale_preset) {
                let param_clone = param.to_owned();
                edit_fit_draft(spec, intents, |fit| {
                    let eff_m = fit
                        .comparison_method
                        .or_else(|| fit.comparison.as_ref().map(ModelComparisonSpec::method))
                        .unwrap_or(ModelComparisonMethod::ExtraSumOfSquaresF);
                    fit.comparison = None;
                    fit.comparison_method = Some(eff_m);
                    fit.comparison_question =
                        Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: param_clone, theoretical_value: parsed });
                });
            } else {
                theo_invalid = true;
            }
        } else if trimmed.is_empty() || parse_fit_number(trimmed, locale_preset).is_none() {
            theo_invalid = true;
        }
    });
    if theo_invalid {
        let msg = "Enter a finite numeric theoretical value.";
        let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(msg).small().color(form.tokens.error)).wrap().selectable(true));
        form.record_visible(&err_resp, crate::egui_shell::FrameInspectEntryInput::new("fit.cmp.theo.value.error", "alert", msg));
    }
}

struct AltEqPickerCtx<'a> {
    tab_ctx: &'a FitCompareTabCtx<'a>,
    active_method: ModelComparisonMethod,
    alt_id: &'a str,
    predicted_y_irls: bool,
    cmp_en: &'a ControlEnablement,
}

fn render_alternative_equation_picker(
    form: &mut FormCtx<'_>,
    ctx: AltEqPickerCtx<'_>,
    state: &mut FitModalEguiState,
    intents: &mut PendingUiIntents,
) {
    let AltEqPickerCtx { tab_ctx, active_method, alt_id, predicted_y_irls, cmp_en } = ctx;
    let FitCompareTabCtx { spec, nl, .. } = *tab_ctx;
    let tokens = form.tokens;
    let en = ControlEnablement::enabled();
    let requires_nesting = matches!(active_method, ModelComparisonMethod::ExtraSumOfSquaresF | ModelComparisonMethod::LikelihoodRatioTest);
    form.ui.add_space(tokens.metrics.space_md);
    form.section_title_with_tooltip(
        "Select Null / Alternative Comparison Equation",
        "Choose the competing equation to compare against the primary model selected on the Model tab.",
    );
    if requires_nesting && !predicted_y_irls {
        let note = if nl.custom_dsl.is_some() {
            "F-test and LRT require nested equations. Use AICc to compare a custom equation against another equation, or choose a parameter-constraint question above."
        } else if !is_nested_alternative(nl, alt_id) {
            "F-test and LRT require mathematically nested equations. Compatible nested partners are listed first below; switch to AICc to compare non-nested equations."
        } else {
            "Compatible nested partners are listed first below for F-test / LRT; switch to AICc to compare non-nested equations."
        };
        form.ui.add(egui::Label::new(egui::RichText::new(note).small().color(tokens.text_muted)).wrap());
    }
    form.horizontal(|row| {
        let search_w = (row.ui.available_width() - 68.0).max(120.0);
        let s_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(
                Vec2::new(search_w, row.tokens.metrics.min_hit_target_pt),
                crate::egui_shell::ui_kit::singleline_text_edit(&mut state.compare_search)
                    .id(Id::unique("fit.cmp.search"))
                    .hint_text("Filter comparison equations..."),
            )
        });
        s_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, String::from("Filter comparison equations")));
        row.record_response(
            &s_resp,
            crate::egui_shell::FrameInspectEntryInput::new("fit.cmp.search", "textbox", "Filter comparison equations")
                .value(Some(serde_json::json!(state.compare_search))),
        );
        let clear_en = if state.compare_search.trim().is_empty() {
            ControlEnablement::disabled("Enter text to filter comparison equations.")
        } else {
            ControlEnablement::enabled()
        };
        if row.modal_seg_btn("fit.cmp.search.clear", "Clear", false, &clear_en) {
            state.compare_search.clear();
        }
    });
    let needle = state.compare_search.trim().to_ascii_lowercase();
    let non_nested_dis = ControlEnablement::disabled("Not nested with the primary equation; switch to AICc to compare non-nested models.");
    let mut candidates: Vec<&curvebook_fit::EquationCatalogEntry> = builtin_catalog()
        .iter()
        .filter(|entry| {
            !is_same_primary_builtin(nl, &entry.id)
                && (needle.is_empty() || entry.name.to_ascii_lowercase().contains(&needle) || entry.id.to_ascii_lowercase().contains(&needle))
        })
        .collect();
    if requires_nesting {
        candidates.sort_by_key(|entry| !is_nested_alternative(nl, &entry.id));
    }
    if candidates.is_empty() {
        form.ui.label(egui::RichText::new("No comparison equations match the current filter.").small().color(tokens.text_muted));
        return;
    }
    let mut emitted_non_nested_hdr = false;
    let mut emitted_nested_hdr = false;
    for entry in candidates {
        let nested = is_nested_alternative(nl, &entry.id);
        if requires_nesting && nested && !emitted_nested_hdr {
            emitted_nested_hdr = true;
            form.ui.add_space(tokens.metrics.space_xs);
            form.ui.label(egui::RichText::new("Compatible Nested Equations").small().strong().color(tokens.text_strong));
        } else if requires_nesting && !nested && !emitted_non_nested_hdr {
            emitted_non_nested_hdr = true;
            form.ui.add_space(tokens.metrics.space_xs);
            form.ui.label(egui::RichText::new("Other Equations (Requires AICc)").small().color(tokens.text_muted));
        }
        let entry_en = if predicted_y_irls {
            cmp_en
        } else if requires_nesting && !nested {
            &non_nested_dis
        } else {
            &en
        };
        if form.modal_radio(&format!("fit.cmp.alt.{}", entry.id), &entry.name, alt_id == entry.id, entry_en) {
            let updated = match active_method {
                ModelComparisonMethod::ExtraSumOfSquaresF => ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: entry.id.clone() },
                ModelComparisonMethod::Aicc => ModelComparisonSpec::Aicc { alternative_equation_id: entry.id.clone() },
                ModelComparisonMethod::LikelihoodRatioTest => ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: entry.id.clone() },
            };
            edit_fit_draft(spec, intents, |fit| {
                fit.comparison_method = Some(active_method);
                if fit.comparison_question.is_some() {
                    fit.comparison = None;
                    fit.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: entry.id.clone() });
                } else {
                    fit.comparison = Some(updated);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{ModelComparisonMethod, ModelComparisonSpec, NonlinearFitSpec};

    use super::default_alt_equation_id;
    use crate::egui_shell::fit_modal::helpers::compute_fit_alerts;

    #[test]
    fn cb_616_straight_line_aicc_does_not_default_to_self_comparison() {
        let mut nl = NonlinearFitSpec::new("straight_line");
        let alt = default_alt_equation_id(&nl, ModelComparisonMethod::Aicc, "straight_line");
        assert_ne!(alt, "straight_line", "default_alt_equation_id must not self-compare straight_line");

        nl.comparison = Some(ModelComparisonSpec::Aicc { alternative_equation_id: String::from("straight_line") });
        nl.comparison_method = Some(ModelComparisonMethod::Aicc);
        let state = crate::egui_shell::fit_modal::FitModalEguiState::default();
        let preset = crate::i18n::LocalePreset::for_locale("en");
        let (_alerts, blocking) = compute_fit_alerts(&nl, &[], &state, &preset);
        assert!(blocking.is_some(), "self-comparison must produce a blocking alert");
    }

    #[test]
    fn compare_tab_exposes_parameter_invariance_and_theoretical_value_controls() {
        use super::{FitCompareTabCtx, render_fit_compare_tab};
        use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
        use curvebook_doc::{AnalysisKind, AnalysisSpec, ModelComparisonQuestion, SheetId};

        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.comparison = Some(ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: String::from("straight_line") });
        nl.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
        nl.comparison_question = Some(ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params: vec![String::from("Vmax")] });
        let spec = AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("xy-1"), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
        let params = vec![String::from("Vmax"), String::from("Km")];
        let preset = crate::i18n::LocalePreset::for_locale("en");
        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let mut state = crate::egui_shell::fit_modal::FitModalEguiState::default();
        let raw =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };

        let mut meta_inv = FrameInspectMeta::default();
        let mut out1 = ctx.run_ui(raw(), |ui| {
            render_fit_compare_tab(
                ui,
                &FitCompareTabCtx { doc: None, spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
                &mut state,
                &tokens,
                &mut meta_inv,
                &mut PendingUiIntents::default(),
            );
        });
        out1.textures_delta.clear();
        assert!(meta_inv.find_by_widget_id("fit.cmp.shared.Vmax").is_some(), "must render shared-parameter checkbox for Vmax");
        assert!(meta_inv.find_by_widget_id("fit.cmp.shared.Km").is_some(), "must render shared-parameter checkbox for Km");

        nl.comparison_question = Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("Km"), theoretical_value: 2.5 });
        let mut meta_theo = FrameInspectMeta::default();
        let mut out2 = ctx.run_ui(raw(), |ui| {
            render_fit_compare_tab(
                ui,
                &FitCompareTabCtx { doc: None, spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
                &mut state,
                &tokens,
                &mut meta_theo,
                &mut PendingUiIntents::default(),
            );
        });
        out2.textures_delta.clear();
        assert!(meta_theo.find_by_widget_id("fit.cmp.theo.param.Km").is_some(), "must render theoretical parameter radio");
        assert!(meta_theo.find_by_widget_id("fit.cmp.theo.value").is_some(), "must render theoretical value textbox");

        // Invalid or cleared theoretical value must produce a blocking alert in compute_fit_alerts.
        state.open_session_sheet_id = Some(String::from("res-fit"));
        state.compare_theoretical_draft = String::from("abc");
        let (_alerts_bad, blocking_bad) = compute_fit_alerts(&nl, &params, &state, &preset);
        assert!(blocking_bad.is_some(), "non-numeric compare_theoretical_draft must block OK/Apply");
        state.compare_theoretical_draft.clear();
        let (_alerts_empty, blocking_empty) = compute_fit_alerts(&nl, &params, &state, &preset);
        assert!(blocking_empty.is_some(), "blank compare_theoretical_draft during active session must block OK/Apply");
        state.compare_theoretical_draft = String::from("2.5");
        let (_alerts_ok, blocking_ok) = compute_fit_alerts(&nl, &params, &state, &preset);
        assert!(blocking_ok.is_none(), "valid compare_theoretical_draft must clear blocking alert");
    }

    #[test]
    fn cb_1515_contrast_control_picker_uses_source_column_indices_for_subset() {
        use super::{FitCompareTabCtx, fit_dataset_entries_for_contrasts, render_fit_compare_tab, resolve_contrast_control_column};
        use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, CurveContrastFamily, CurveParameterContrastSpec, DataSheet, ProjectDocument, SheetId, SubcolumnMode,
            TableArchetype, XyTable,
        };

        let mut doc = ProjectDocument::new("Subset Contrasts").unwrap();
        let mut xy = XyTable::new(SubcolumnMode::Single, 4, 3).unwrap();
        xy.data_sets[0].title = String::from("Excluded0");
        xy.data_sets[1].title = String::from("Ctrl1");
        xy.data_sets[2].title = String::from("Drug2");
        xy.data_sets[3].title = String::from("Drug3");
        doc.data_sheets.push(DataSheet::new("xy-1", "Assay", TableArchetype::Xy(xy)).unwrap());

        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.parameter_contrasts = Some(CurveParameterContrastSpec { family: CurveContrastFamily::AllPairs, ..CurveParameterContrastSpec::default() });
        let mut spec =
            AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("xy-1"), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
        spec.selected_data_sets = vec![1, 2, 3];

        let entries = fit_dataset_entries_for_contrasts(Some(&doc), &spec, &nl);
        assert_eq!(entries, vec![(1, String::from("Ctrl1")), (2, String::from("Drug2")), (3, String::from("Drug3"))]);
        assert_eq!(resolve_contrast_control_column(CurveContrastFamily::AllPairs, &entries), 1);
        assert_eq!(resolve_contrast_control_column(CurveContrastFamily::VsControl { control_dataset_index: 0 }, &entries), 1);
        assert_eq!(resolve_contrast_control_column(CurveContrastFamily::VsControl { control_dataset_index: 2 }, &entries), 2);

        // Verify the rendered control combobox reports source column index 2 and label "Drug2".
        nl.parameter_contrasts = Some(CurveParameterContrastSpec {
            family: CurveContrastFamily::VsControl { control_dataset_index: 2 },
            ..CurveParameterContrastSpec::default()
        });
        spec.kind = AnalysisKind::NonlinearRegression(Box::new(nl.clone()));
        let params = vec![String::from("Vmax"), String::from("Km")];
        let preset = crate::i18n::LocalePreset::for_locale("en");
        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let mut state = crate::egui_shell::fit_modal::FitModalEguiState::default();
        let raw =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let mut out = ctx.run_ui(raw(), |ui| {
            render_fit_compare_tab(
                ui,
                &FitCompareTabCtx { doc: Some(&doc), spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
                &mut state,
                &tokens,
                &mut meta,
                &mut intents,
            );
        });
        out.textures_delta.clear();
        let combo = meta.find_by_widget_id("fit.cmp.contrast.control_dataset").expect("control combobox");
        assert_eq!(combo.label, "Drug2");
        assert_eq!(combo.value, Some(serde_json::json!(2)));

        // Switching from AllPairs to VsControl must default to column 1 (first selected column), not 0.
        nl.parameter_contrasts = Some(CurveParameterContrastSpec { family: CurveContrastFamily::AllPairs, ..CurveParameterContrastSpec::default() });
        spec.kind = AnalysisKind::NonlinearRegression(Box::new(nl.clone()));
        let mut meta_all = FrameInspectMeta::default();
        let mut out2 = ctx.run_ui(raw(), |ui| {
            render_fit_compare_tab(
                ui,
                &FitCompareTabCtx { doc: Some(&doc), spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
                &mut state,
                &tokens,
                &mut meta_all,
                &mut PendingUiIntents::default(),
            );
        });
        out2.textures_delta.clear();
        let vs_btn = meta_all.find_by_widget_id("fit.cmp.contrast.family.vs_control").expect("vs_control segment");
        let click_pos = vs_btn.clipped_rect.center();
        let mut click_intents = PendingUiIntents::default();
        for pressed in [true, false] {
            let mut raw_click = raw();
            raw_click.events.push(egui::Event::PointerMoved(click_pos));
            raw_click.events.push(egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let mut out_c = ctx.run_ui(raw_click, |ui| {
                render_fit_compare_tab(
                    ui,
                    &FitCompareTabCtx { doc: Some(&doc), spec: &spec, nl: &nl, param_names: &params, locale: "en", locale_preset: &preset },
                    &mut state,
                    &tokens,
                    &mut FrameInspectMeta::default(),
                    &mut click_intents,
                );
            });
            out_c.textures_delta.clear();
        }
        let updated_family = click_intents.intents().iter().find_map(|intent| match intent {
            UiIntent::SetEditParamsDraft { spec } => match &spec.kind {
                AnalysisKind::NonlinearRegression(fit) => fit.parameter_contrasts.as_ref().map(|c| c.family),
                _ => None,
            },
            _ => None,
        });
        assert_eq!(updated_family, Some(CurveContrastFamily::VsControl { control_dataset_index: 1 }));
    }

    #[test]
    fn mv_contrast_entries_follow_spec_level_numbering_after_reorder_and_exclusion() {
        use super::{fit_dataset_entries_for_contrasts, resolve_contrast_control_column};
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, Cell, CurveContrastFamily, DataSheet, LevelNumbering, LevelOrderKind, LevelOrderSpec, MultipleVariablesTable,
            ProjectDocument, SheetId, TableArchetype, VariableRole,
        };

        let mut doc = ProjectDocument::new("MvContrasts").unwrap();
        let mut mv = MultipleVariablesTable::new(3, 6).unwrap();
        mv.variables[0].title = String::from("Dose");
        mv.variables[1].title = String::from("Response");
        mv.variables[2].title = String::from("Group");
        mv.variables[2].role = VariableRole::Categorical;
        // Reorder table level_order AND exclude all rows of control group "WT" (simulating Dirty/FrozenStale).
        mv.variables[2].level_order = LevelOrderSpec {
            order: LevelOrderKind::Explicit(vec![String::from("DrugB"), String::from("DrugA"), String::from("WT")]),
            reversed: false,
        };
        for (r, (x, y, grp, excluded)) in [
            (1.0, 10.0, "WT", true),
            (2.0, 20.0, "WT", true),
            (1.0, 30.0, "DrugA", false),
            (2.0, 40.0, "DrugA", false),
            (1.0, 50.0, "DrugB", false),
            (2.0, 60.0, "DrugB", false),
        ]
        .into_iter()
        .enumerate()
        {
            mv.variables[0].cells[r] = Cell::number(x);
            let mut yc = Cell::number(y);
            yc.excluded = excluded;
            mv.variables[1].cells[r] = yc;
            mv.variables[2].cells[r] = Cell::text(grp);
        }
        doc.data_sheets.push(DataSheet::new("mv-1", "Assay", TableArchetype::MultipleVariables(mv)).unwrap());

        let mut nl = NonlinearFitSpec::new("straight_line");
        nl.mv_x_columns = vec![0];
        nl.mv_y_column = Some(1);
        nl.mv_group_columns = vec![2];
        let mut spec =
            AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("mv-1"), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
        spec.level_numbering = vec![LevelNumbering::single(2, vec![String::from("WT"), String::from("DrugA"), String::from("DrugB")])];

        let entries = fit_dataset_entries_for_contrasts(Some(&doc), &spec, &nl);
        assert_eq!(entries, vec![(0, String::from("WT")), (1, String::from("DrugA")), (2, String::from("DrugB"))]);
        assert_eq!(resolve_contrast_control_column(CurveContrastFamily::VsControl { control_dataset_index: 0 }, &entries), 0);
    }

    #[test]
    fn mv_contrast_entries_reject_stale_level_numbering_when_y_cardinality_changes() {
        use super::fit_dataset_entries_for_contrasts;
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, Cell, DataSheet, LevelNumbering, MultipleVariablesTable, ProjectDocument, SheetId, TableArchetype,
            VariableRole,
        };

        let mut doc = ProjectDocument::new("MvMultiY").unwrap();
        let mut mv = MultipleVariablesTable::new(4, 4).unwrap();
        mv.variables[0].title = String::from("Dose");
        mv.variables[1].title = String::from("RespA");
        mv.variables[2].title = String::from("RespB");
        mv.variables[3].title = String::from("Group");
        mv.variables[3].role = VariableRole::Categorical;
        for (r, (x, y1, y2, g)) in
            [(1.0, 10.0, 5.0, "WT"), (2.0, 20.0, 15.0, "WT"), (1.0, 30.0, 25.0, "KO"), (2.0, 40.0, 35.0, "KO")].into_iter().enumerate()
        {
            mv.variables[0].cells[r] = Cell::number(x);
            mv.variables[1].cells[r] = Cell::number(y1);
            mv.variables[2].cells[r] = Cell::number(y2);
            mv.variables[3].cells[r] = Cell::text(g);
        }
        doc.data_sheets.push(DataSheet::new("mv-1", "Assay", TableArchetype::MultipleVariables(mv)).unwrap());

        // 1. Stale 4-curve multi-Y level_numbering when draft was switched to single Y=1.
        let mut nl_single = NonlinearFitSpec::new("straight_line");
        nl_single.mv_x_columns = vec![0];
        nl_single.mv_y_column = Some(1);
        nl_single.mv_group_columns = vec![3];
        let mut spec_single =
            AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("mv-1"), AnalysisKind::NonlinearRegression(Box::new(nl_single.clone()))).unwrap();
        spec_single.level_numbering = vec![LevelNumbering {
            columns: vec![3],
            levels: vec![
                vec![String::from("WT"), String::from("__cb_y_0")],
                vec![String::from("KO"), String::from("__cb_y_0")],
                vec![String::from("WT"), String::from("__cb_y_1")],
                vec![String::from("KO"), String::from("__cb_y_1")],
            ],
        }];
        let entries_single = fit_dataset_entries_for_contrasts(Some(&doc), &spec_single, &nl_single);
        assert_eq!(entries_single.len(), 2, "single-Y draft must not expose phantom multi-Y contrast entries");

        // 2. Stale 2-curve single-Y level_numbering when draft was switched to multi-Y [1, 2].
        let mut nl_multi = NonlinearFitSpec::new("straight_line");
        nl_multi.mv_x_columns = vec![0];
        nl_multi.mv_y_columns = vec![1, 2];
        nl_multi.mv_group_columns = vec![3];
        let mut spec_multi =
            AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("mv-1"), AnalysisKind::NonlinearRegression(Box::new(nl_multi.clone()))).unwrap();
        spec_multi.level_numbering = vec![LevelNumbering::single(3, vec![String::from("WT"), String::from("KO")])];
        let entries_multi = fit_dataset_entries_for_contrasts(Some(&doc), &spec_multi, &nl_multi);
        assert_eq!(entries_multi.len(), 4, "multi-Y draft must not hide new Y curves behind stale single-Y numbering");
    }
}

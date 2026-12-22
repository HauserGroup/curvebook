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
use super::{FitModalEguiState, builtin_catalog};

fn is_nested_alternative(nl: &NonlinearFitSpec, alt_id: &str) -> bool {
    nl.custom_dsl.is_none() && builtin_nesting_relation(&nl.equation_id, alt_id).is_some()
}

fn default_alt_equation_id(nl: &NonlinearFitSpec, method: ModelComparisonMethod, current_alt: &str) -> String {
    let requires_nesting = matches!(method, ModelComparisonMethod::ExtraSumOfSquaresF | ModelComparisonMethod::LikelihoodRatioTest);
    if requires_nesting {
        if current_alt != nl.equation_id && is_nested_alternative(nl, current_alt) {
            return current_alt.to_owned();
        }
        if nl.custom_dsl.is_none()
            && let Some(&partner) = nested_builtin_partners(&nl.equation_id).first()
        {
            return partner.to_owned();
        }
    }
    if current_alt != nl.equation_id {
        return current_alt.to_owned();
    }
    // `CB-616`: Avoid self-comparison (e.g. `straight_line` vs. `straight_line`) by picking the
    // first distinct builtin catalog equation.
    builtin_catalog().iter().find(|entry| entry.id != nl.equation_id).map_or_else(|| current_alt.to_owned(), |entry| entry.id.clone())
}

pub(super) struct FitCompareTabCtx<'a> {
    pub(super) doc: Option<&'a ProjectDocument>,
    pub(super) spec: &'a curvebook_doc::AnalysisSpec,
    pub(super) nl: &'a NonlinearFitSpec,
    pub(super) param_names: &'a [String],
    pub(super) locale: &'a str,
    pub(super) locale_preset: &'a LocalePreset,
}

fn fit_dataset_titles_for_contrasts(doc: Option<&ProjectDocument>, spec: &curvebook_doc::AnalysisSpec) -> Vec<String> {
    let Some(doc) = doc else {
        return Vec::new();
    };
    let Some(sheet) = resolve_fit_source_sheet(doc, spec) else {
        return Vec::new();
    };
    let all_titles: Vec<String> = match &sheet.archetype {
        TableArchetype::Xy(xy) => xy.data_sets.iter().map(|ds| ds.title.clone()).collect(),
        TableArchetype::Grouped(gr) => gr.data_sets.iter().map(|ds| ds.title.clone()).collect(),
        TableArchetype::Column(col) => col.data_sets.iter().map(|ds| ds.title.clone()).collect(),
        _ => Vec::new(),
    };
    if spec.selected_data_sets.is_empty() {
        all_titles
    } else {
        spec.selected_data_sets.iter().filter_map(|&idx| all_titles.get(idx).cloned()).collect()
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
    ) {
        edit_fit_draft(spec, intents, |fit| {
            if let Some(next_method) = comp {
                let next_alt = default_alt_equation_id(fit, next_method, &alt_id);
                let next_cmp = match next_method {
                    ModelComparisonMethod::ExtraSumOfSquaresF => {
                        ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: next_alt.clone() }
                    }
                    ModelComparisonMethod::Aicc => ModelComparisonSpec::Aicc { alternative_equation_id: next_alt.clone() },
                    ModelComparisonMethod::LikelihoodRatioTest => {
                        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: next_alt.clone() }
                    }
                };
                fit.comparison = Some(next_cmp);
                fit.comparison_method = Some(next_method);
                if matches!(fit.comparison_question, Some(ModelComparisonQuestion::AlternativeEquation { .. })) {
                    fit.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: next_alt });
                }
            } else {
                fit.comparison = None;
                fit.comparison_question = None;
                fit.comparison_method = None;
            }
        });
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
        ) {
            let next_method = eff_method.unwrap_or(ModelComparisonMethod::ExtraSumOfSquaresF);
            let next_alt = default_alt_equation_id(nl, next_method, &alt_id);
            let next_q = match picked {
                0 => ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: next_alt },
                1 => ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params: vec![first_param.clone()] },
                2 => ModelComparisonQuestion::SingleGlobalCurveVsSeparate,
                _ => {
                    state.compare_theoretical_draft = format_fit_number(1.0, locale_preset);
                    ModelComparisonQuestion::ParameterEqualsTheoretical { param: first_param.clone(), theoretical_value: 1.0 }
                }
            };
            edit_fit_draft(spec, intents, |fit| {
                fit.comparison_question = Some(next_q);
                if fit.comparison_method.is_none() {
                    fit.comparison_method =
                        Some(fit.comparison.as_ref().map_or(ModelComparisonMethod::ExtraSumOfSquaresF, ModelComparisonSpec::method));
                }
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

    render_parameter_contrasts_section(&mut form, tab_ctx, intents);
}

fn render_parameter_contrasts_section(form: &mut FormCtx<'_>, tab_ctx: &FitCompareTabCtx<'_>, intents: &mut PendingUiIntents) {
    let FitCompareTabCtx { doc, spec, nl, locale, .. } = *tab_ctx;
    form.ui.add_space(form.tokens.metrics.space_md);
    crate::egui_shell::ui_kit::settings_row_divider(form.ui, form.tokens);
    form.ui.add_space(form.tokens.metrics.space_xs);
    form.section_title_with_tooltip(tr(locale, "fit.cmp.contrast.heading"), tr(locale, "fit.cmp.contrast.heading_tooltip"));

    let dataset_titles = fit_dataset_titles_for_contrasts(doc, spec);
    let dataset_count = dataset_titles.len();
    let base_gate = if doc.is_some() { r_fit_parameter_contrasts(dataset_count) } else { ControlEnablement::enabled() };
    let enabled_gate = if !base_gate.enabled { ControlEnablement::disabled(tr(locale, "fit.cmp.contrast.need_two_datasets")) } else { base_gate };
    let is_active = nl.parameter_contrasts.is_some();

    if form.modal_checkbox("fit.cmp.contrast.enable", tr(locale, "fit.cmp.contrast.enable"), is_active && enabled_gate.enabled, &enabled_gate) {
        edit_fit_draft(spec, intents, |fit| {
            if fit.parameter_contrasts.is_some() {
                fit.parameter_contrasts = None;
            } else {
                fit.parameter_contrasts =
                    Some(CurveParameterContrastSpec { prefer_profile_ci: fit.profile_likelihood_ci, ..CurveParameterContrastSpec::default() });
            }
        });
    }

    let Some(ref pc) = nl.parameter_contrasts else {
        return;
    };
    if !enabled_gate.enabled {
        return;
    }

    let is_vs_control = matches!(pc.family, CurveContrastFamily::VsControl { .. });
    let cur_control_idx = match pc.family {
        CurveContrastFamily::VsControl { control_dataset_index } => {
            if dataset_count > 0 {
                control_dataset_index.min(dataset_count - 1)
            } else {
                control_dataset_index
            }
        }
        CurveContrastFamily::AllPairs => 0,
    };

    form.ui.add_space(form.tokens.metrics.space_xs);
    form.ui.label(egui::RichText::new(tr(locale, "fit.cmp.contrast.family_label")).small().color(form.tokens.text_muted));
    if let Some(pick_vs_control) = form.segmented_row([
        SegmentItem::new("fit.cmp.contrast.family.all_pairs", tr(locale, "fit.cmp.contrast.all_pairs"), false, !is_vs_control),
        SegmentItem::new("fit.cmp.contrast.family.vs_control", tr(locale, "fit.cmp.contrast.vs_control"), true, is_vs_control),
    ]) {
        edit_fit_draft(spec, intents, |fit| {
            let entry = fit.parameter_contrasts.get_or_insert_with(CurveParameterContrastSpec::default);
            entry.family = if pick_vs_control {
                CurveContrastFamily::VsControl { control_dataset_index: cur_control_idx }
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
        let cur_label = dataset_titles.get(cur_control_idx).cloned().unwrap_or_else(|| format!("Dataset {}", cur_control_idx + 1));
        let mut picked_idx: Option<usize> = None;
        let drop_resp = row
            .ui
            .add_enabled_ui(ctrl_en.enabled, |ui| {
                crate::egui_shell::widgets::dropdown("fit.cmp.contrast.control_dataset", cur_label.clone())
                    .width(200.0)
                    .emphasized_border(true)
                    .show_ui(ui, |ui| {
                        let count = dataset_titles.len().max(2);
                        for idx in 0..count {
                            let lbl = dataset_titles.get(idx).cloned().unwrap_or_else(|| format!("Dataset {}", idx + 1));
                            let selected = is_vs_control && cur_control_idx == idx;
                            if ui
                                .add(crate::egui_shell::ui_kit::egui_button(ui, &lbl, crate::egui_shell::ui_kit::ButtonRole::Toggle, selected))
                                .clicked()
                            {
                                picked_idx = Some(idx);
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
                .value(Some(serde_json::json!(cur_control_idx))),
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
            entry.id != nl.equation_id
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
                fit.comparison = Some(updated);
                fit.comparison_method = Some(active_method);
                if matches!(fit.comparison_question, Some(ModelComparisonQuestion::AlternativeEquation { .. })) {
                    fit.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: entry.id.clone() });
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
}

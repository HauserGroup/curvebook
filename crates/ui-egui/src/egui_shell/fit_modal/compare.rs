//! `[Compare]` tab for the `Nonlinear Curve Fitting` modal.

use curvebook_doc::{ModelComparisonMethod, ModelComparisonQuestion, ModelComparisonSpec, NonlinearFitSpec};
use curvebook_fit::{builtin_nesting_relation, nested_builtin_partners};
use egui::Ui;

use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::stats_modals::fit_compare_definition;
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::builtin_catalog;
use super::helpers::{edit_fit_draft, uses_predicted_y_irls};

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
    builtin_catalog().iter().find(|entry| entry.id != nl.equation_id).map_or_else(|| current_alt.to_owned(), |entry| entry.id.to_owned())
}

pub(super) struct FitCompareTabCtx<'a> {
    pub(super) spec: &'a curvebook_doc::AnalysisSpec,
    pub(super) nl: &'a NonlinearFitSpec,
    pub(super) param_names: &'a [String],
    pub(super) locale: &'a str,
}

pub(super) fn render_fit_compare_tab(
    ui: &mut Ui,
    tab_ctx: &FitCompareTabCtx<'_>,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FitCompareTabCtx { spec, nl, param_names, locale } = *tab_ctx;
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
                _ => ModelComparisonQuestion::ParameterEqualsTheoretical { param: first_param.clone(), theoretical_value: 1.0 },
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

    if let Some((active_method, _)) = eff_cmp
        && matches!(nl.comparison_question, None | Some(ModelComparisonQuestion::AlternativeEquation { .. }))
    {
        let requires_nesting = matches!(active_method, ModelComparisonMethod::ExtraSumOfSquaresF | ModelComparisonMethod::LikelihoodRatioTest);
        form.ui.add_space(6.0);
        form.section_title_with_tooltip(
            "Select Null / Alternative Comparison Equation",
            "Choose the competing equation to compare against the primary model selected on the Model tab.",
        );
        if requires_nesting && !predicted_y_irls {
            let note = if nl.custom_dsl.is_some() {
                "F-test and LRT require nested equations. Use AICc to compare a custom equation against another equation, or choose a parameter-constraint question above."
            } else if !is_nested_alternative(nl, &alt_id) {
                "F-test and LRT require mathematically nested equations. Only verified nested partners are selectable below; switch to AICc to compare non-nested equations."
            } else {
                "Only equations with a verified nesting relationship to the primary model are enabled for F-test / LRT; use AICc for non-nested models."
            };
            form.ui.label(egui::RichText::new(note).small().color(tokens.text_muted));
        }
        let non_nested_dis = ControlEnablement::disabled("Not nested with the primary equation; switch to AICc to compare non-nested models.");
        for entry in builtin_catalog() {
            if entry.id == nl.equation_id {
                continue;
            }
            let entry_en = if predicted_y_irls {
                &cmp_en
            } else if requires_nesting && !is_nested_alternative(nl, &entry.id) {
                &non_nested_dis
            } else {
                &en
            };
            if form.modal_radio(&format!("fit.cmp.alt.{}", entry.id), &entry.name, alt_id == entry.id, entry_en) {
                let updated = match active_method {
                    ModelComparisonMethod::ExtraSumOfSquaresF => {
                        ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: entry.id.clone() }
                    }
                    ModelComparisonMethod::Aicc => ModelComparisonSpec::Aicc { alternative_equation_id: entry.id.clone() },
                    ModelComparisonMethod::LikelihoodRatioTest => {
                        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: entry.id.clone() }
                    }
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
}

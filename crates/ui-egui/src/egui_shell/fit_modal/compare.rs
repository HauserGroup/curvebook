//! `[Compare]` tab for the `Nonlinear Curve Fitting` modal.

use curvebook_doc::{ModelComparisonMethod, ModelComparisonQuestion, ModelComparisonSpec, NonlinearFitSpec};
use curvebook_fit::resolve_model_from_spec;
use egui::Ui;

use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::builtin_catalog;
use super::helpers::edit_fit_draft;

pub(super) fn render_fit_compare_tab(
    ui: &mut Ui,
    spec: &curvebook_doc::AnalysisSpec,
    nl: &NonlinearFitSpec,
    locale: &str,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title("Compare Two Models");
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
            RadioItem::new("fit.cmp.extra_f", "Extra sum-of-squares F test (nested models)", Some(ModelComparisonMethod::ExtraSumOfSquaresF)),
            RadioItem::new("fit.cmp.aicc", "Compare AICc evidence ratio (nested or non-nested)", Some(ModelComparisonMethod::Aicc)),
            RadioItem::new("fit.cmp.lrt", "Likelihood Ratio Test (Poisson Deviance)", Some(ModelComparisonMethod::LikelihoodRatioTest)),
        ],
        |&m| eff_method == m,
    ) {
        edit_fit_draft(spec, intents, |fit| {
            if let Some(next_method) = comp {
                let next_cmp = match next_method {
                    ModelComparisonMethod::ExtraSumOfSquaresF => ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: alt_id.clone() },
                    ModelComparisonMethod::Aicc => ModelComparisonSpec::Aicc { alternative_equation_id: alt_id.clone() },
                    ModelComparisonMethod::LikelihoodRatioTest => {
                        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: alt_id.clone() }
                    }
                };
                fit.comparison = Some(next_cmp);
                fit.comparison_method = Some(next_method);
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
        form.section_title(tr(locale, "fit.cmp.question.heading"));
        let first_param =
            resolve_model_from_spec(nl).ok().and_then(|m| m.param_names().first().cloned()).unwrap_or_else(|| String::from("HillSlope"));
        let active_q = nl.comparison_question.as_ref();
        let active_tag: u8 = match active_q {
            None | Some(ModelComparisonQuestion::AlternativeEquation { .. }) => 0,
            Some(ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { .. }) => 1,
            Some(ModelComparisonQuestion::SingleGlobalCurveVsSeparate) => 2,
            Some(ModelComparisonQuestion::ParameterEqualsTheoretical { .. }) => 3,
        };
        if let Some(picked) = form.radio_grid(
            [
                RadioItem::new("fit.cmp.q.alt_eq", tr(locale, "fit.cmp.q.alt_eq"), 0u8),
                RadioItem::new("fit.cmp.q.param_inv", tr(locale, "fit.cmp.q.param_inv"), 1u8),
                RadioItem::new("fit.cmp.q.global_vs_sep", tr(locale, "fit.cmp.q.global_vs_sep"), 2u8),
                RadioItem::new("fit.cmp.q.theoretical", tr(locale, "fit.cmp.q.theoretical"), 3u8),
            ],
            |&tag| tag == active_tag,
        ) {
            let next_q = match picked {
                0 => ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: alt_id.clone() },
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
        form.ui.add_space(6.0);
        form.section_title("Select Null / Alternative Comparison Equation");
        for entry in builtin_catalog() {
            if entry.id == nl.equation_id {
                continue;
            }
            if form.modal_radio(&format!("fit.cmp.alt.{}", entry.id), &entry.name, alt_id == entry.id, &en) {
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

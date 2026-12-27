//! Model-comparison narrative helpers shared by regression methods reporting.

use curvebook_doc::{ChecklistStatus, ModelComparisonMethod, ModelComparisonQuestion, ModelComparisonSpec, ResultSheet};
use curvebook_fit::get_builtin_model;
use curvebook_math::format_exact_float;

use super::{TextRun, code, math_pm, plain};

pub(crate) fn model_comparison_method_label(method: ModelComparisonMethod) -> &'static str {
    match method {
        ModelComparisonMethod::ExtraSumOfSquaresF => "the extra-sum-of-squares F-test",
        ModelComparisonMethod::Aicc => "AICc",
        ModelComparisonMethod::LikelihoodRatioTest => "the likelihood-ratio test",
    }
}

pub(crate) fn alt_equation_name(alternative_equation_id: &str) -> String {
    get_builtin_model(alternative_equation_id).map_or_else(|| alternative_equation_id.to_owned(), |m| m.name().to_owned())
}

pub(crate) fn runtime_model_comparison_override(res: &ResultSheet, manuscript: bool) -> Option<Vec<TextRun>> {
    if !res.is_computed_readable() {
        return None;
    }
    if res.tabs.iter().any(|t| t.id == "model_comparison_well_defined") {
        let msg = if manuscript {
            "Model comparison selected the well-defined fit directly via the well-defined fit pre-check without computing an Extra-SS F test, likelihood-ratio test, or AICc comparison because the competing fit was ambiguous, unstable, or flagged."
        } else {
            "Model comparison used the well-defined fit pre-check and selected the well-defined fit directly without computing Extra-SS F, LRT, or AICc because the competing candidate was Ambiguous, Unstable, or Flagged."
        };
        return Some(vec![plain(msg)]);
    }
    if res.checklist.iter().any(|c| c.assumption == "Model comparison nesting" && c.status == ChecklistStatus::Violated) {
        let msg = if manuscript {
            "Requested nested model comparison was marked not applicable because the candidate models are not nested (use AICc for non-nested models)."
        } else {
            "Requested nested model comparison was marked Not applicable (NotNested) because the candidate models are not nested; AICc is required for non-nested comparisons."
        };
        return Some(vec![plain(msg)]);
    }
    if let Some(skipped) = res.checklist.iter().find(|c| c.assumption == "Model comparison" && c.status == ChecklistStatus::Violated) {
        let detail = skipped.explanation.trim();
        let msg = if detail.is_empty() {
            String::from("Model comparison was skipped because a required candidate fit or comparison prerequisite was not satisfied.")
        } else if detail.ends_with('.') {
            detail.to_owned()
        } else {
            format!("{detail}.")
        };
        return Some(vec![plain(msg)]);
    }
    None
}

pub(crate) fn describe_model_comparison_question_runs(
    method: ModelComparisonMethod,
    question: &ModelComparisonQuestion,
    prefer_well_defined_fit: bool,
) -> Vec<TextRun> {
    let m_txt = model_comparison_method_label(method);
    let mut runs = match question {
        ModelComparisonQuestion::AlternativeEquation { alternative_equation_id } => {
            let legacy = match method {
                ModelComparisonMethod::ExtraSumOfSquaresF => {
                    ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: alternative_equation_id.clone() }
                }
                ModelComparisonMethod::Aicc => ModelComparisonSpec::Aicc { alternative_equation_id: alternative_equation_id.clone() },
                ModelComparisonMethod::LikelihoodRatioTest => {
                    ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: alternative_equation_id.clone() }
                }
            };
            describe_model_comparison_runs(&legacy)
        }
        ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params } => {
            if method == ModelComparisonMethod::Aicc {
                vec![
                    plain(format!(
                        "Model comparison evaluated sharing {} globally across datasets versus fitting them separately per dataset via ",
                        shared_params.join(", ")
                    )),
                    math_pm("AICc", "\\mathrm{AIC}_c"),
                    plain(", Akaike weights, and evidence ratio."),
                ]
            } else {
                vec![plain(format!(
                    "Model comparison tested whether {} are invariant (shared globally) across datasets versus separate per dataset using {m_txt}.",
                    shared_params.join(", ")
                ))]
            }
        }
        ModelComparisonQuestion::SingleGlobalCurveVsSeparate => {
            if method == ModelComparisonMethod::Aicc {
                vec![
                    plain("Model comparison evaluated one global curve for all datasets versus separate per-dataset curves via "),
                    math_pm("AICc", "\\mathrm{AIC}_c"),
                    plain(", Akaike weights, and evidence ratio."),
                ]
            } else {
                vec![plain(format!(
                    "Model comparison tested whether one global curve fits all datasets versus separate per-dataset curves using {m_txt}."
                ))]
            }
        }
        ModelComparisonQuestion::ParameterEqualsTheoretical { param, theoretical_value } => {
            if method == ModelComparisonMethod::Aicc {
                vec![
                    plain("Model comparison evaluated fixing "),
                    code(param),
                    plain(format!(" at theoretical value {} versus an unconstrained estimate via ", format_exact_float(*theoretical_value))),
                    math_pm("AICc", "\\mathrm{AIC}_c"),
                    plain(", Akaike weights, and evidence ratio."),
                ]
            } else {
                vec![
                    plain("Model comparison tested whether "),
                    code(param),
                    plain(format!(
                        " equals theoretical value {} versus an unconstrained estimate using {m_txt}.",
                        format_exact_float(*theoretical_value)
                    )),
                ]
            }
        }
    };
    if prefer_well_defined_fit {
        runs.push(plain(
            " Well-defined fit pre-check enabled (automatically prefers a clean fit over an Ambiguous, Unstable, or Flagged candidate).",
        ));
    }
    runs
}

pub(crate) fn describe_model_comparison_runs(cmp: &ModelComparisonSpec) -> Vec<TextRun> {
    let (prefix, alt_id, suffix): (&str, &str, Vec<TextRun>) = match cmp {
        ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id } => (
            "Nested model selection compared the primary model against ",
            alternative_equation_id,
            vec![plain(") using the extra-sum-of-squares F-test.")],
        ),
        ModelComparisonSpec::Aicc { alternative_equation_id } => (
            "Model selection compared the primary model against ",
            alternative_equation_id,
            vec![plain(") via "), math_pm("AICc", "\\mathrm{AIC}_c"), plain(", Akaike weights, and evidence ratio.")],
        ),
        ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id } => (
            "Nested model selection compared the primary model against ",
            alternative_equation_id,
            vec![plain(") using the likelihood-ratio test (D = 2 * delta ln L).")],
        ),
    };
    let mut runs = vec![plain(prefix), code(alt_equation_name(alt_id)), plain(" ("), code(alt_id)];
    runs.extend(suffix);
    runs
}

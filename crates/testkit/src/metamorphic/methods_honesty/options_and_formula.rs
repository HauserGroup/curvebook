//! Ignored-formula, ignored-option, and dropped/collinear/withheld-term honesty checks
//! (`CB-2030` class and `docs/pitfalls.md #10`).

use curvebook_doc::{
    AnalysisKind, ChecklistStatus, FactorialAnovaSpec, FitMethod, FormulaTerm, ModelFormulaSpec, OneWayMethod, ResultSheet, ResultTabKind,
};

use super::text::{affirms_any, mentions_any, normalize_text, parse_unsigned_after, split_sentences};
use crate::metamorphic::runner::CoherenceViolation;

/// Verify that formulas, interaction orders, and optional analysis components were not
/// silently ignored/dropped while the methods report claims they were applied (`CB-2030` class).
pub(super) fn check_options_and_formula_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    check_factorial_formula_honesty(sheet, prose, violations);
    check_ancova_and_two_group_options(sheet, prose, violations);
    check_one_way_and_nonlinear_options(sheet, prose, violations);
    check_glm_and_cox_formula_and_collinearity(sheet, prose, violations);
}

fn formula_term_order(term: FormulaTerm) -> usize {
    match term {
        FormulaTerm::Main(_) | FormulaTerm::Power { .. } | FormulaTerm::Sqrt(_) | FormulaTerm::Ln(_) | FormulaTerm::Log10(_) => 1,
        FormulaTerm::Interaction2(_, _) => 2,
        FormulaTerm::Interaction3(_, _, _) => 3,
    }
}

fn fitted_term_order(label: &str) -> usize {
    let x_sep = label.matches(" \u{00d7} ").count();
    let star_sep = label.matches(" * ").count();
    let ascii_x_sep = label.matches(" x ").count();
    1 + x_sep + star_sep + ascii_x_sep
}

/// Extract actually fitted effect terms from a factorial ANOVA `ResultSheet`
/// (preferring `: F` scalars, falling back to non-error rows in the `AnovaTable` tab).
fn extract_fitted_factorial_terms(sheet: &ResultSheet) -> Vec<String> {
    let from_scalars: Vec<String> = sheet.scalars.iter().filter_map(|sc| sc.key.strip_suffix(": F")).map(str::to_owned).collect();
    if !from_scalars.is_empty() {
        return from_scalars;
    }
    let Some(tab) = sheet.tabs.iter().find(|t| t.id == "factorial-anova" || t.kind == ResultTabKind::AnovaTable) else {
        return Vec::new();
    };
    tab.row_labels
        .iter()
        .filter(|lbl| {
            let lower = normalize_text(lbl);
            !(lower.is_empty()
                || lower.starts_with("residual")
                || lower.starts_with("error")
                || lower.starts_with("within")
                || lower.starts_with("total")
                || lower.starts_with("subject")
                || lower.starts_with("intercept"))
        })
        .cloned()
        .collect()
}

fn factorial_has_intercept_row(sheet: &ResultSheet) -> bool {
    sheet.tabs.iter().filter(|t| t.id == "factorial-anova" || t.kind == ResultTabKind::AnovaTable).any(|tab| {
        tab.row_labels.iter().any(|lbl| {
            let lower = normalize_text(lbl);
            lower == "intercept" || lower == "(intercept)"
        })
    })
}

fn check_factorial_formula_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let AnalysisKind::FactorialAnova(spec) = &sheet.analysis.kind else {
        return;
    };
    let id = sheet.id.as_str();
    let fitted_terms = extract_fitted_factorial_terms(sheet);
    if fitted_terms.is_empty() {
        return;
    }
    let max_fitted_order = fitted_terms.iter().map(|t| fitted_term_order(t)).max().unwrap_or(1);

    if let Some(formula) = &spec.formula {
        check_explicit_factorial_formula(id, spec, formula, &fitted_terms, max_fitted_order, sheet, prose, violations);
    } else if max_fitted_order > spec.max_interaction_order {
        // Spec asked for reduced `max_interaction_order`, yet the sheet fitted higher-order interactions!
        let discloses_override = mentions_any(prose, &["ignored", "overridden", "full model", "all main effects and interactions"]);
        let claims_reduced_order = parse_unsigned_after(prose, "order-").into_iter().any(|(_, ord)| ord < max_fitted_order);
        let claims_reduced_terms = prose.contains("only these terms");
        if claims_reduced_order || (!discloses_override && !claims_reduced_terms) {
            violations.push(CoherenceViolation::new(
                "ignored_option_reported_as_used",
                format!(
                    "sheet `{id}` requested max_interaction_order={} but fitted order-{max_fitted_order} term(s) ({fitted_terms:?}) without disclosing it",
                    spec.max_interaction_order
                ),
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_explicit_factorial_formula(
    id: &str,
    _spec: &FactorialAnovaSpec,
    formula: &ModelFormulaSpec,
    fitted_terms: &[String],
    max_fitted_order: usize,
    sheet: &ResultSheet,
    prose: &str,
    violations: &mut Vec<CoherenceViolation>,
) {
    let requested_count = formula.terms.len();
    let max_requested_order = formula.terms.iter().map(|&t| formula_term_order(t)).max().unwrap_or(0);
    let formula_was_ignored = (requested_count > 0 && fitted_terms.len() > requested_count)
        || (max_requested_order > 0 && max_fitted_order > max_requested_order)
        || (!formula.include_intercept && factorial_has_intercept_row(sheet));

    let discloses_ignored = mentions_any(prose, &["formula was ignored", "ignored the formula", "overridden", "formula ignored"]);
    let claims_formula_used = affirms_any(
        prose,
        &["selective-term model formula", "explicit model formula", "model formula controlled", "model formula specified", "model formula selects"],
    );

    if formula_was_ignored {
        if claims_formula_used && !discloses_ignored {
            violations.push(CoherenceViolation::new(
                "ignored_formula_reported_as_used",
                format!(
                    "sheet `{id}` ignored explicit formula ({requested_count} term(s), max order {max_requested_order}) and fitted {} term(s) (max order {max_fitted_order}: {fitted_terms:?}), yet methods report claims the formula controlled the model (CB-2030 class)",
                    fitted_terms.len()
                ),
            ));
        } else if !discloses_ignored {
            violations.push(CoherenceViolation::new(
                "ignored_formula_undisclosed",
                format!(
                    "sheet `{id}` requested formula with {requested_count} term(s) (max order {max_requested_order}) but fitted {} term(s) (max order {max_fitted_order}: {fitted_terms:?}) without disclosing the formula was ignored",
                    fitted_terms.len()
                ),
            ));
        }
        return;
    }

    // When the formula WAS respected and prose lists "only these terms: ...", verify every fitted term is named.
    if let Some((_, listed_tail)) = prose.split_once("only these terms:") {
        let listed_clause = listed_tail.split('.').next().unwrap_or(listed_tail);
        for term in fitted_terms {
            let norm_term = normalize_text(term);
            if !norm_term.is_empty() && !listed_clause.contains(&norm_term) {
                violations.push(CoherenceViolation::new(
                    "formula_terms_mismatch",
                    format!("sheet `{id}` fitted term `{term}` is missing from methods report `only these terms:` clause"),
                ));
            }
        }
    }
}

fn check_ancova_and_two_group_options(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();
    match &sheet.analysis.kind {
        AnalysisKind::Ancova(spec) => {
            if spec.test_homogeneity_of_slopes
                && !sheet.tabs.iter().any(|t| t.id == "ancova-homogeneity")
                && affirms_any(prose, &["homogeneity of regression slopes was tested"])
            {
                violations.push(CoherenceViolation::new(
                    "ignored_option_reported_as_used",
                    format!("sheet `{id}` skipped ANCOVA homogeneity-of-slopes test but methods report claims it was tested"),
                ));
            }
        }
        AnalysisKind::TwoGroupComparison(spec) => {
            if spec.equivalence.is_some()
                && !sheet.tabs.iter().any(|t| t.id == "tost-equivalence")
                && affirms_any(prose, &["equivalence was evaluated using the two one-sided tests"])
            {
                violations.push(CoherenceViolation::new(
                    "ignored_option_reported_as_used",
                    format!("sheet `{id}` did not emit tost-equivalence tab but methods report claims TOST was evaluated"),
                ));
            }
            if spec.bayes_factor.is_some()
                && !sheet.scalars.iter().any(|sc| sc.key == "Log10BF10")
                && !sheet.tabs.iter().any(|t| t.id == "bayes-factor-robustness")
                && sentence_has_both_affirmed(prose, "bayes factor", "was computed")
            {
                violations.push(CoherenceViolation::new(
                    "ignored_option_reported_as_used",
                    format!("sheet `{id}` did not compute JZS Bayes factor but methods report claims it was computed"),
                ));
            }
            if spec.bootstrap_ci.is_some()
                && !sheet.tabs.iter().any(|t| t.id == "bootstrap-ci")
                && !matches!(spec.method, curvebook_doc::TwoGroupMethod::ShiftFunction)
                && sentence_has_both_affirmed(prose, "bootstrap", "were computed")
            {
                violations.push(CoherenceViolation::new(
                    "ignored_option_reported_as_used",
                    format!("sheet `{id}` did not emit bootstrap-ci tab but methods report claims bootstrap CIs were computed"),
                ));
            }
        }
        _ => {}
    }
}

fn check_one_way_and_nonlinear_options(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();
    match &sheet.analysis.kind {
        AnalysisKind::OneWayAnova(spec) => {
            if spec.method == OneWayMethod::OrdinaryAnova {
                let bf_ran = sheet.scalars.iter().any(|sc| sc.key == "Brown-Forsythe P value" && sc.value.is_finite())
                    || sheet.checklist.iter().any(|c| c.assumption == "Homogeneity of variances (Brown-Forsythe)");
                if !bf_ran && affirms_any(prose, &["checked via brown-forsythe test"]) {
                    violations.push(CoherenceViolation::new(
                        "ignored_option_reported_as_used",
                        format!("sheet `{id}` did not run Brown-Forsythe variance test (e.g. pre-summarized input) but prose claims it ran"),
                    ));
                }
            }
        }
        AnalysisKind::NonlinearRegression(nl)
            if nl.method == FitMethod::RobustCauchy && nl.replicates_lack_of_fit_test && affirms_any(prose, &["replicates lack-of-fit f-test"]) =>
        {
            violations.push(CoherenceViolation::new(
                "ignored_option_reported_as_used",
                format!("sheet `{id}` ran RobustCauchy (no lack-of-fit F-test) but methods report claims lack-of-fit F-test ran"),
            ));
        }
        _ => {}
    }
}

fn check_glm_and_cox_formula_and_collinearity(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();
    let formula_present = match &sheet.analysis.kind {
        AnalysisKind::GeneralizedLinearModel(glm) => glm.formula.is_some(),
        AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::CoxProportionalHazards { formula, .. }) => formula.is_some(),
        _ => false,
    };
    if !formula_present {
        return;
    }
    let sheet_discloses_ignored_formula = sheet.checklist.iter().any(|c| {
        let lower = normalize_text(&format!("{} {}", c.assumption, c.explanation));
        matches!(c.status, ChecklistStatus::Warn | ChecklistStatus::Violated)
            && lower.contains("formula")
            && (lower.contains("ignored") || lower.contains("overridden") || lower.contains("not used"))
    }) || sheet.tabs.iter().flat_map(|t| t.footnotes.iter()).any(|f| {
        let lower = normalize_text(f);
        lower.contains("formula") && (lower.contains("ignored") || lower.contains("overridden") || lower.contains("not used"))
    });

    if sheet_discloses_ignored_formula
        && affirms_any(prose, &["explicit model formula specified", "model formula controlled"])
        && !mentions_any(prose, &["ignored", "overridden"])
    {
        violations.push(CoherenceViolation::new(
            "ignored_formula_reported_as_used",
            format!("sheet `{id}` recorded that the formula was ignored/overridden, yet methods report claims it was applied"),
        ));
    }
}

pub(super) fn sentence_has_both_affirmed(prose: &str, needle_a: &str, needle_b: &str) -> bool {
    for sentence in split_sentences(prose) {
        if let Some(pos_a) = sentence.find(needle_a)
            && let Some(pos_b) = sentence.find(needle_b)
            && !super::text::clause_is_negated(sentence, pos_a)
            && !super::text::clause_is_negated(sentence, pos_b)
        {
            return true;
        }
    }
    false
}

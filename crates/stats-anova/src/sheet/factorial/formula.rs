//! Explicit model formulas in repeated-measures factorial designs.
//!
//! Every term is coded with sum-to-zero contrasts, so a term tests its own effect only when the
//! lower-order terms it contains are in the model too (Searle, 1987, *Linear Models for Unbalanced
//! Data*, Wiley; Maxwell & Delaney, 2004, *Designing Experiments and Analyzing Data*, 2nd ed.).
//! Formulas that break this are refused, as are formulas a classical decomposition cannot fit.

use curvebook_doc::{FactorialAnovaSpec, SumOfSquaresType};
use curvebook_math::SafeClamp;
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::formula_design::resolve_factorial_formula_subsets;

/// Factor subsets named by the formula of a repeated-measures design, or `None` without a formula.
pub(super) fn rm_formula_terms(
    fac_spec: &FactorialAnovaSpec,
    factor_count: usize,
    source_columns: &[usize],
) -> Result<Option<Vec<Vec<usize>>>, StatsError> {
    let Some(formula) = &fac_spec.formula else {
        return Ok(None);
    };
    if !formula.include_intercept {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "a formula with an intercept for repeated-measures factorial ANOVA" });
    }
    let terms = resolve_factorial_formula_subsets(formula, factor_count, source_columns)?;
    let contains_margins = |term: &Vec<usize>| {
        term.len() < 2 || term.iter().all(|&dropped| terms.contains(&term.iter().copied().filter(|&f| f != dropped).collect::<Vec<usize>>()))
    };
    if !terms.iter().all(contains_margins) {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "a formula that lists the main effects and lower-order interactions of every interaction for repeated-measures factorial ANOVA",
        });
    }
    Ok(Some(terms))
}

/// Interaction order of the classical repeated-measures model that holds exactly the requested terms.
///
/// Classical ANOVA fits every term up to one order. With Type I sums of squares the terms must also
/// be listed in the order in which they are entered.
pub(super) fn classical_rm_interaction_order(
    fac_spec: &FactorialAnovaSpec,
    factor_count: usize,
    source_columns: &[usize],
) -> Result<usize, StatsError> {
    let Some(mut terms) = rm_formula_terms(fac_spec, factor_count, source_columns)? else {
        return Ok(fac_spec.max_interaction_order.clamp_or_lo(1, factor_count));
    };
    let by_order = |a: &Vec<usize>, b: &Vec<usize>| (a.len(), a).cmp(&(b.len(), b));
    if fac_spec.ss_type == SumOfSquaresType::TypeIII {
        terms.sort_by(by_order);
    }
    let mut all_terms: Vec<Vec<usize>> =
        (1_usize..1 << factor_count).map(|mask| (0..factor_count).filter(|f| mask & (1 << f) != 0).collect()).collect();
    all_terms.sort_by(by_order);
    (1..=factor_count).find(|&order| terms.iter().eq(all_terms.iter().filter(|t| t.len() <= order))).ok_or(StatsError::IncompatibleAnalysisSpec {
        expected: "every term up to one interaction order for classical repeated-measures ANOVA; set mixed_effects_reml = true to fit other formulas",
    })
}

/// Refuse a formula that leaves out a term of the full model that classical three-way
/// repeated-measures ANOVA always fits.
pub(super) fn require_full_three_way_formula(fac_spec: &FactorialAnovaSpec, source_columns: &[usize]) -> Result<(), StatsError> {
    let Some(terms) = rm_formula_terms(fac_spec, 3, source_columns)? else {
        return Ok(());
    };
    // Seven effects make the full model, and in this balanced design their order does not matter.
    if terms.len() == 7 {
        return Ok(());
    }
    Err(StatsError::IncompatibleAnalysisSpec {
        expected: "the full three-way model (all main effects and interactions, or no formula) for classical three-way repeated-measures ANOVA; on a grouped table, set mixed_effects_reml = true to fit other formulas",
    })
}

/// Whether classical repeated-measures ANOVA of a Grouped table fits exactly the terms the settings
/// ask for. Other models, and formulas that no repeated-measures design accepts, need the
/// mixed-effects REML fit.
#[must_use]
pub fn classical_rm_fits_requested_terms(fac_spec: &FactorialAnovaSpec) -> bool {
    if fac_spec.three_way {
        require_full_three_way_formula(fac_spec, &[]).is_ok() && (fac_spec.formula.is_some() || fac_spec.max_interaction_order >= 3)
    } else {
        classical_rm_interaction_order(fac_spec, 2, &[]).is_ok()
    }
}

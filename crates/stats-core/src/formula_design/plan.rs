//! Contrast planning for categorical factors in model terms.
//!
//! One marginality rule covers every term (Wilkinson & Rogers 1973; Nelder 1977, *J. R. Stat.
//! Soc. A*, 140(1), 48–77, `doi:10.2307/2344517`). The space of a term is a direct sum over the
//! subsets of its categorical factors, each crossed with the term's continuous part. Terms are
//! visited from fewest to most factors, and each term contributes only the subsets that no earlier
//! term with the same continuous part already spans. The compiled design therefore spans exactly
//! the requested model and has no redundant columns when every factor combination is observed.

use std::collections::HashSet;

use curvebook_doc::{FormulaTerm, ModelFormulaSpec};

use super::{
    CategoricalCoding, FormulaPredictorColumn, formula_has_int2, formula_has_main, has_fewer_than_two_levels, has_no_levels, is_categorical_pred,
};
use crate::error::StatsError;

/// Columns one term adds to the design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TermCoding {
    /// Sum of product blocks. Each block lists the term's factors in order with a flag for full
    /// level indicators (`true`) or contrasts (`false`); a factor absent from the block is averaged over.
    Blocks(Vec<Vec<(usize, bool)>>),
    /// `cells - 1` contrasts between the factor cells, crossed with the continuous columns if any.
    /// Used when only the constant (or the continuous part alone) is already in the model.
    CellContrasts { factors: Vec<usize>, continuous: Vec<usize> },
}

/// Factor and continuous column indices of a main effect or interaction (`None` for transforms).
fn term_columns(term: FormulaTerm) -> Option<Vec<usize>> {
    match term {
        FormulaTerm::Main(a) => Some(vec![a]),
        FormulaTerm::Interaction2(a, b) => Some(vec![a, b]),
        FormulaTerm::Interaction3(a, b, c) => Some(vec![a, b, c]),
        FormulaTerm::Power { .. } | FormulaTerm::Sqrt(_) | FormulaTerm::Ln(_) | FormulaTerm::Log10(_) => None,
    }
}

/// Reject three-factor interactions entered with only some of their lower-order terms.
fn check_three_factor_margins(formula: &ModelFormulaSpec, factors: &[usize]) -> Result<(), StatsError> {
    let &[a, b, c] = factors else { return Ok(()) };
    let pairs = [(a, b), (a, c), (b, c)].iter().filter(|&&(u, v)| formula_has_int2(formula, u, v)).count();
    let has_main = factors.iter().any(|&f| formula_has_main(formula, f));
    if pairs >= 2 || (pairs == 0 && !has_main) {
        Ok(())
    } else {
        Err(StatsError::IncompatibleAnalysisSpec {
            expected: "lower-order two-way interaction terms when combining three categorical factors in a three-way interaction",
        })
    }
}

/// Merge factor subsets into product blocks: contrasts for `S` plus contrasts for `S + f` equal
/// contrasts for `S` crossed with full indicators for `f`.
fn merge_subsets(mut blocks: Vec<(u8, u8)>, factor_count: usize) -> Vec<(u8, u8)> {
    // Each block is (contrast factors, full-indicator factors) as bit masks.
    'merge: loop {
        for short in 0..blocks.len() {
            for bit in (0..factor_count).map(|i| 1_u8 << i) {
                let (reduced, full) = blocks[short];
                if (reduced | full) & bit != 0 {
                    continue;
                }
                if let Some(long) = blocks.iter().position(|&b| b == (reduced | bit, full)) {
                    blocks[long] = (reduced, full | bit);
                    let _ = blocks.try_remove(short);
                    continue 'merge;
                }
            }
        }
        return blocks;
    }
}

/// Plan the coding of every term in `formula`, in formula order (`None` for transformed terms).
pub(super) fn plan_formula_terms(
    predictors: &[FormulaPredictorColumn<'_>],
    formula: &ModelFormulaSpec,
    coding: CategoricalCoding,
) -> Result<Vec<Option<TermCoding>>, StatsError> {
    // (continuous part, factor subset) pairs already spanned; both sorted.
    let mut spanned: HashSet<(Vec<usize>, Vec<usize>)> = HashSet::new();
    // Only `ReferenceFirstNoInterceptFull` designs have to supply the constant themselves. A Cox
    // model absorbs it in the baseline hazard, so its factor cells still need `cells - 1` contrasts.
    if formula.include_intercept || coding != CategoricalCoding::ReferenceFirstNoInterceptFull {
        spanned.insert((Vec::new(), Vec::new()));
    }

    let mut split = Vec::with_capacity(formula.terms.len());
    for (idx, &term) in formula.terms.iter().enumerate() {
        let Some(columns) = term_columns(term) else { continue };
        let (mut factors, mut continuous) = (Vec::new(), Vec::new());
        let mut empty_factor = false;
        let mut constant_factor = false;
        for (pos, &c) in columns.iter().enumerate() {
            if columns.iter().take(pos).any(|&prev| prev == c) {
                return Err(StatsError::InvalidParameter { name: "interaction_duplicate_column", value: columns[0] as f64 });
            }
            let pred = predictors.get(c).ok_or(StatsError::MissingColumn { index: c })?;
            if is_categorical_pred(pred) {
                empty_factor |= has_no_levels(pred);
                constant_factor |= has_fewer_than_two_levels(pred);
                factors.push(c);
            } else {
                continuous.push(c);
            }
        }
        split.push((idx, factors, continuous, empty_factor, constant_factor));
    }
    split.sort_by_key(|(_, factors, ..)| factors.len());

    let mut plans = vec![None; formula.terms.len()];
    for (idx, factors, continuous, empty_factor, constant_factor) in split {
        // A factor with zero observed levels emits no columns even under full indicators. A factor
        // with one observed level has no contrasts, so once the constant is already spanned a
        // purely categorical term containing it adds no columns; before the constant is spanned
        // (e.g. `0 + g + x`), its full indicator supplies the constant column.
        if empty_factor || (constant_factor && continuous.is_empty() && spanned.contains(&(Vec::new(), Vec::new()))) {
            plans[idx] = Some(TermCoding::Blocks(Vec::new()));
            continue;
        }
        check_three_factor_margins(formula, &factors)?;

        let mut continuous_key = continuous.clone();
        continuous_key.sort_unstable();
        let mut missing = Vec::new();
        for mask in 0..(1_u8 << factors.len()) {
            let mut subset: Vec<usize> = factors.iter().enumerate().filter(|&(i, _)| mask & (1 << i) != 0).map(|(_, &f)| f).collect();
            subset.sort_unstable();
            if spanned.insert((continuous_key.clone(), subset)) {
                missing.push((mask, 0_u8));
            }
        }
        let only_constant_spanned = factors.len() >= 2 && missing.len() + 1 == 1 << factors.len() && missing.iter().all(|&(mask, _)| mask != 0);
        plans[idx] = Some(if only_constant_spanned {
            TermCoding::CellContrasts { factors, continuous }
        } else {
            let columns = term_columns(formula.terms[idx]).unwrap_or_default();
            let blocks = merge_subsets(missing, factors.len());
            TermCoding::Blocks(
                blocks
                    .into_iter()
                    .map(|(reduced, full)| {
                        columns
                            .iter()
                            .filter_map(|&c| match factors.iter().position(|&f| f == c) {
                                Some(i) if full & (1 << i) != 0 => Some((c, true)),
                                Some(i) if reduced & (1 << i) != 0 => Some((c, false)),
                                Some(_) => None,
                                None => Some((c, false)),
                            })
                            .collect()
                    })
                    .collect(),
            )
        });
    }
    Ok(plans)
}

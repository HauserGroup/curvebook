//! Smallest attainable exact *P* values for nonparametric rank and permutation tests.
//!
//! When an exact discrete test is evaluated at small sample sizes (or after multiplicity
//! correction), its smallest attainable *P* value `p_min` under the null distribution can exceed
//! the chosen significance threshold `alpha`, making rejection mathematically impossible regardless
//! of the observed data (`SP7.5`).
//!
//! # References
//! - Krzywinski, M., & Altman, N. (2014c). Points of Significance: Nonparametric tests.
//!   *Nature Methods*, 11(5), 467–468.
//! - Mann, H. B., & Whitney, D. R. (1947). On a test of whether one of two random variables is
//!   stochastically larger than the other. *Annals of Mathematical Statistics*, 18(1), 50–60.
//! - Wilcoxon, F. (1945). Individual comparisons by ranking methods. *Biometrics Bulletin*,
//!   1(6), 80–83.
//! - Kruskal, W. H., & Wallis, W. A. (1952). Use of ranks in one-criterion variance analysis.
//!   *Journal of the American Statistical Association*, 47(260), 583–621.
//! - Neubert, K., & Brunner, E. (2007). A studentized permutation test for the non-parametric
//!   Behrens–Fisher problem. *Computational Statistics & Data Analysis*, 51(10), 5192–5204.
//! - Phipson, B., & Smyth, G. K. (2010). Permutation P-values should never be zero: Calculating
//!   exact P-values when permutations are randomly drawn. *Statistical Applications in Genetics
//!   and Molecular Biology*, 9(1), Article 39.

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{ChecklistItem, ChecklistStatus};
use curvebook_math::SafeClamp;
use curvebook_math::special::ln_gamma;

use crate::common::{KvTabBuilder, checklist_item};
use crate::multiplicity::{MultiplicityProcedure, adjust_p_values};

/// Checklist assumption label used for unreachable-alpha notes on exact rank and permutation tests.
pub const EXACT_MIN_P_CHECKLIST_LABEL: &str = "Exact test minimum attainable P value";

/// Tolerance guarding exact boundary equality `p_min == alpha` (e.g., `1/20 == 0.05`) against
/// floating-point representation noise.
const ALPHA_BOUNDARY_EPS: f64 = 1e-12;

/// Exact integer binomial coefficient `C(n, k)` when it fits in `u128`.
fn exact_binom_u128(n: usize, k: usize) -> Option<u128> {
    if k > n {
        return None;
    }
    let k = k.min(n - k);
    let mut acc: u128 = 1;
    for i in 1..=k {
        let num = (n - k + i) as u128;
        let den = i as u128;
        let g = gcd_u128(acc, den);
        let acc_div = acc / g;
        let den_div = den / g;
        acc = acc_div.checked_mul(num / den_div)?;
    }
    Some(acc)
}

/// Exact integer factorial `n!` when it fits in `u128` (`n <= 34`).
fn exact_factorial_u128(n: usize) -> Option<u128> {
    if n > 34 {
        return None;
    }
    let mut acc: u128 = 1;
    for i in 2..=n {
        acc = acc.checked_mul(i as u128)?;
    }
    Some(acc)
}

const fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

/// Smallest attainable exact *P* value for the Mann–Whitney *U* / Wilcoxon rank-sum test at
/// sample sizes `n_a` and `n_b` under the tie-free null distribution (Mann & Whitney, 1947;
/// Krzywinski & Altman, 2014c).
///
/// - One-sided (`Greater` or `Less`): `1 / C(n_a + n_b, n_a)`
/// - Two-sided (`TwoSided`): `min(1, 2 / C(n_a + n_b, n_a))`
///
/// Returns `None` if either group is empty.
#[must_use]
pub fn exact_min_p_mann_whitney(n_a: usize, n_b: usize, alternative: AlternativeHypothesis) -> Option<f64> {
    if n_a == 0 || n_b == 0 {
        return None;
    }
    let total = n_a.checked_add(n_b)?;
    let mult = match alternative {
        AlternativeHypothesis::TwoSided => 2.0,
        AlternativeHypothesis::Greater | AlternativeHypothesis::Less => 1.0,
    };
    if let Some(binom) = exact_binom_u128(total, n_a) {
        return Some((mult / (binom as f64)).clamp_or_lo(0.0, 1.0));
    }
    let ln_binom = ln_gamma((total + 1) as f64).ok()? - ln_gamma((n_a + 1) as f64).ok()? - ln_gamma((n_b + 1) as f64).ok()?;
    let p = (mult.ln() - ln_binom).exp();
    Some(if p.is_finite() { p.clamp_or_lo(0.0, 1.0) } else { 0.0 })
}

/// Smallest attainable exact *P* value for the Wilcoxon signed-rank test (one-sample or
/// matched-pairs) with `n_nonzero` non-zero differences under the `2^n` sign-flip null
/// distribution (Wilcoxon, 1945; Krzywinski & Altman, 2014c).
///
/// - One-sided (`Greater` or `Less`): `1 / 2^n_nonzero`
/// - Two-sided (`TwoSided`): `min(1, 2 / 2^n_nonzero)`
///
/// Returns `None` if `n_nonzero == 0`.
#[must_use]
pub fn exact_min_p_signed_rank(n_nonzero: usize, alternative: AlternativeHypothesis) -> Option<f64> {
    if n_nonzero == 0 {
        return None;
    }
    if n_nonzero >= 1075 {
        return Some(0.0);
    }
    let n_i32 = i32::try_from(n_nonzero).ok()?;
    let p = match alternative {
        AlternativeHypothesis::TwoSided => {
            if n_nonzero <= 1 {
                1.0
            } else {
                2.0_f64.powi(1 - n_i32)
            }
        }
        AlternativeHypothesis::Greater | AlternativeHypothesis::Less => 2.0_f64.powi(-n_i32),
    };
    Some(p.clamp_or_lo(0.0, 1.0))
}

/// Smallest attainable exact *P* value for the exact binomial paired sign test with `n_nonzero`
/// non-tie pairs (`Binomial(n_nonzero, 0.5)`).
///
/// Identical to [`exact_min_p_signed_rank`]: `1 / 2^n_nonzero` one-sided and
/// `min(1, 2 / 2^n_nonzero)` two-sided. Returns `None` if `n_nonzero == 0`.
#[must_use]
pub fn exact_min_p_sign_test(n_nonzero: usize, alternative: AlternativeHypothesis) -> Option<f64> {
    exact_min_p_signed_rank(n_nonzero, alternative)
}

/// Smallest attainable *P* value for the Brunner–Munzel studentized permutation test
/// (Neubert & Brunner, 2007; Phipson & Smyth, 2010).
///
/// - Exact enumeration over all `C(n_a + n_b, n_a)` group splits: `1 / C(n_a + n_b, n_a)`
///   one-sided and `min(1, 2 / C(n_a + n_b, n_a))` two-sided (complete separation in both
///   directions yields identical `|W|` under the zero-variance adjustment).
/// - Monte Carlo permutations (`(count + 1) / (B + 1)`): `1 / (B + 1)`.
#[must_use]
pub fn exact_min_p_brunner_munzel_permutation(
    n_a: usize,
    n_b: usize,
    alternative: AlternativeHypothesis,
    exact_permutation_used: bool,
    permutations_evaluated: u64,
) -> Option<f64> {
    if exact_permutation_used {
        exact_min_p_mann_whitney(n_a, n_b, alternative)
    } else if permutations_evaluated == 0 {
        None
    } else {
        Some((1.0 / (permutations_evaluated as f64 + 1.0)).clamp_or_lo(0.0, 1.0))
    }
}

/// Smallest attainable exact two-sided *P* value for the two-sample Kolmogorov–Smirnov (Smirnov)
/// test at sample sizes `n_a` and `n_b` (`min(1, 2 / C(n_a + n_b, n_a))`, achieved at `D = 1`).
#[must_use]
pub fn exact_min_p_two_sample_ks(n_a: usize, n_b: usize) -> Option<f64> {
    exact_min_p_mann_whitney(n_a, n_b, AlternativeHypothesis::TwoSided)
}

/// Smallest attainable exact *P* value for the Kruskal–Wallis one-way rank test at group sizes
/// `group_sizes = [n_1, ..., n_k]` under the tie-free permutation null (Kruskal & Wallis, 1952).
///
/// Every contiguous ordering of the `k` groups yields the exact same maximum `H` statistic
/// because swapping any two adjacent contiguous rank blocks leaves `sum_i R_i^2 / n_i` invariant;
/// therefore `p_min = min(1, k! * prod(n_i!) / N!)`.
///
/// Returns `None` if fewer than 2 groups are given or any group is empty.
#[must_use]
pub fn exact_min_p_kruskal_wallis(group_sizes: &[usize]) -> Option<f64> {
    let k = group_sizes.len();
    if k < 2 || group_sizes.contains(&0) {
        return None;
    }
    let total_n = group_sizes.iter().try_fold(0_usize, |acc, &n| acc.checked_add(n))?;
    if let (Some(k_fact), Some(n_fact)) = (exact_factorial_u128(k), exact_factorial_u128(total_n)) {
        let mut num = Some(k_fact);
        for &n_i in group_sizes {
            let f = exact_factorial_u128(n_i)?;
            num = num.and_then(|acc| acc.checked_mul(f));
        }
        if let Some(num) = num {
            return Some(((num as f64) / (n_fact as f64)).clamp_or_lo(0.0, 1.0));
        }
    }
    let mut ln_num = ln_gamma((k + 1) as f64).ok()?;
    for &n_i in group_sizes {
        ln_num += ln_gamma((n_i + 1) as f64).ok()?;
    }
    let ln_den = ln_gamma((total_n + 1) as f64).ok()?;
    let p = (ln_num - ln_den).exp();
    Some(if p.is_finite() { p.clamp_or_lo(0.0, 1.0) } else { 0.0 })
}

/// Smallest attainable exact two-sided *P* value for Spearman rank correlation at sample size `n`
/// under the tie-free permutation null (`min(1, 2 / n!)`, achieved at `|rho| = 1`).
///
/// Returns `None` if `n < 2`.
#[must_use]
pub fn exact_min_p_spearman(n: usize) -> Option<f64> {
    if n < 2 {
        return None;
    }
    if let Some(fact) = exact_factorial_u128(n) {
        return Some((2.0 / (fact as f64)).clamp_or_lo(0.0, 1.0));
    }
    let ln_fact = ln_gamma((n + 1) as f64).ok()?;
    let p = (2.0_f64.ln() - ln_fact).exp();
    Some(if p.is_finite() { p.clamp_or_lo(0.0, 1.0) } else { 0.0 })
}

/// Harmonic number `H_m = sum_{j=1}^m 1 / j` for Benjamini–Yekutieli multiplicity scaling.
fn harmonic_number(m: usize) -> f64 {
    let mut sum = 0.0_f64;
    for j in 1..=m {
        sum += 1.0 / (j as f64);
    }
    sum
}

/// Smallest attainable adjusted *P* value when a family of `family_size` tests each has raw
/// minimum attainable *P* value `raw_p_min` under `procedure`.
///
/// - Bonferroni / Holm–Bonferroni: `min(1, m * raw_p_min)`
/// - Šidák / Holm–Šidák: `1 - (1 - raw_p_min)^m`
/// - Benjamini–Yekutieli: `min(1, H_m * raw_p_min)`
/// - Step-up / unadjusted procedures (BH, Hochberg, Hommel, Two-stage BKY, None): `raw_p_min`
#[must_use]
pub fn exact_min_p_after_multiplicity(raw_p_min: f64, family_size: usize, procedure: MultiplicityProcedure) -> f64 {
    if !raw_p_min.is_finite() {
        return raw_p_min;
    }
    let p = raw_p_min.clamp_or_lo(0.0, 1.0);
    if family_size <= 1 {
        return p;
    }
    let m = family_size as f64;
    match procedure {
        MultiplicityProcedure::Bonferroni | MultiplicityProcedure::HolmBonferroni => (p * m).clamp_or_lo(0.0, 1.0),
        MultiplicityProcedure::Sidak | MultiplicityProcedure::HolmSidak => {
            if p >= 1.0 {
                1.0
            } else if p <= 0.0 {
                0.0
            } else {
                (-(m * (-p).ln_1p()).exp_m1()).clamp_or_lo(0.0, 1.0)
            }
        }
        MultiplicityProcedure::BenjaminiYekutieliFdr => (p * harmonic_number(family_size)).clamp_or_lo(0.0, 1.0),
        _ => p,
    }
}

/// Smallest attainable adjusted *P* values for a heterogeneous family of tests with per-test raw
/// minimum attainable *P* values `raw_p_mins` under `procedure`.
///
/// Because every supported multiplicity adjustment is coordinate-wise non-decreasing, evaluating
/// [`adjust_p_values`] at the vector of per-test lower bounds yields the tight lower bound on each
/// adjusted *P* value in the family.
#[must_use]
pub fn exact_min_p_family_after_multiplicity(raw_p_mins: &[f64], procedure: MultiplicityProcedure, alpha: f64) -> Vec<f64> {
    if raw_p_mins.is_empty() {
        return Vec::new();
    }
    adjust_p_values(raw_p_mins, procedure, alpha).0
}

/// Returns `true` when the smallest attainable exact *P* value `p_min` strictly exceeds `alpha`
/// (beyond floating-point boundary noise), meaning significance at `alpha` cannot be reached.
#[must_use]
pub fn is_exact_alpha_unreachable(p_min: f64, alpha: f64) -> bool {
    p_min.is_finite() && alpha.is_finite() && alpha > 0.0 && p_min > alpha + ALPHA_BOUNDARY_EPS
}

/// Format a probability threshold (`p_min` or `alpha`) concisely for factual notes.
#[must_use]
pub fn format_p_threshold(value: f64) -> String {
    if !value.is_finite() {
        return String::from("NaN");
    }
    if value > 0.0 && value < 1e-4 {
        return format!("{value:.2e}");
    }
    let formatted = format!("{value:.4}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_owned()
}

/// Build the factual unreachable-alpha note and details-drawer checklist item for a single exact
/// rank or permutation test when `p_min > alpha`.
///
/// Returns `Some((footnote, checklist_item))` when significance at `alpha` cannot be reached, or
/// `None` when `p_min <= alpha`.
#[must_use]
pub fn build_unreachable_alpha_note(p_min: f64, alpha: f64) -> Option<(String, ChecklistItem)> {
    if !is_exact_alpha_unreachable(p_min, alpha) {
        return None;
    }
    let p_str = format_p_threshold(p_min);
    let alpha_str = format_p_threshold(alpha);
    let msg = format!(
        "At this sample size, the smallest attainable exact P value is {p_str}, which exceeds alpha = {alpha_str}; significance could not be reached."
    );
    let item = checklist_item(EXACT_MIN_P_CHECKLIST_LABEL, ChecklistStatus::Info, Some(format!("p_min = {p_str}, alpha = {alpha_str}")), msg.clone());
    Some((msg, item))
}

/// Build the factual unreachable-alpha note for a Monte Carlo permutation test (`p_min = 1 / (B + 1)`)
/// when `p_min > alpha`.
#[must_use]
pub fn build_mc_permutation_unreachable_alpha_note(permutations_evaluated: u64, alpha: f64) -> Option<(String, ChecklistItem)> {
    if permutations_evaluated == 0 {
        return None;
    }
    let p_min = 1.0 / (permutations_evaluated as f64 + 1.0);
    if !is_exact_alpha_unreachable(p_min, alpha) {
        return None;
    }
    let p_str = format_p_threshold(p_min);
    let alpha_str = format_p_threshold(alpha);
    let msg = format!(
        "With {permutations_evaluated} Monte Carlo permutations, the smallest attainable P value is {p_str} (1 / (B + 1)), which exceeds alpha = {alpha_str}; significance could not be reached."
    );
    let item = checklist_item(EXACT_MIN_P_CHECKLIST_LABEL, ChecklistStatus::Info, Some(format!("p_min = {p_str}, alpha = {alpha_str}")), msg.clone());
    Some((msg, item))
}

/// Build the factual unreachable-alpha note for a multiplicity-adjusted family of exact tests
/// (e.g., a Spearman correlation matrix with Benjamini–Hochberg FDR adjustment).
#[must_use]
pub fn build_family_unreachable_alpha_note(exact_adj_p_mins: &[f64], alpha: f64, correction_label: &str) -> Option<(String, ChecklistItem)> {
    if exact_adj_p_mins.is_empty() || !alpha.is_finite() || alpha <= 0.0 {
        return None;
    }
    let mut unreachable_count = 0_usize;
    let mut min_unreachable = f64::INFINITY;
    let mut max_unreachable = 0.0_f64;
    for &p_min in exact_adj_p_mins {
        if is_exact_alpha_unreachable(p_min, alpha) {
            unreachable_count += 1;
            if p_min < min_unreachable {
                min_unreachable = p_min;
            }
            if p_min > max_unreachable {
                max_unreachable = p_min;
            }
        }
    }
    if unreachable_count == 0 {
        return None;
    }
    let alpha_str = format_p_threshold(alpha);
    let min_str = format_p_threshold(min_unreachable);
    let max_str = format_p_threshold(max_unreachable);
    let total = exact_adj_p_mins.len();
    let msg = if unreachable_count == total {
        format!(
            "At these sample sizes after {correction_label}, the smallest attainable exact P value ({min_str}) exceeds alpha = {alpha_str}; significance could not be reached."
        )
    } else {
        format!(
            "{unreachable_count} of {total} exact test(s) have a smallest attainable P value exceeding alpha = {alpha_str} after {correction_label} (up to {max_str}); significance could not be reached for those pairs."
        )
    };
    let metric = if unreachable_count == total {
        format!("p_min = {min_str}, alpha = {alpha_str}")
    } else {
        format!("{unreachable_count}/{total} unreachable (up to p_min = {max_str}, alpha = {alpha_str})")
    };
    let item = checklist_item(EXACT_MIN_P_CHECKLIST_LABEL, ChecklistStatus::Info, Some(metric), msg.clone());
    Some((msg, item))
}

/// Attach a factual unreachable-alpha footnote and details-drawer checklist item to `tab` and
/// `checklist` when `p_min` is `Some(v)` and exceeds `alpha`.
pub(crate) fn attach_kv_unreachable_alpha_note(tab: &mut KvTabBuilder, checklist: &mut Vec<ChecklistItem>, p_min: Option<f64>, alpha: f64) {
    if let Some(p) = p_min
        && let Some((footnote, item)) = build_unreachable_alpha_note(p, alpha)
    {
        tab.push_footnote(footnote);
        checklist.push(item);
    }
}

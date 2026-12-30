//! Pure correlation primitive (`Spearman rank-order correlation`).
//!
//! # References
//!
//! - Spearman, C. (1904). The proof and measurement of association between two things. *American
//!   Journal of Psychology*, 15(1), 72–101. `doi:10.2307/1412159`.
//! - Pearson, K. (1896). Mathematical contributions to the theory of evolution. III. Regression,
//!   heredity, and panmixia. *Philosophical Transactions of the Royal Society A*, 187, 253–318.
//!   `doi:10.1098/rsta.1896.0007`.
//! - Bonett, D. G., & Wright, T. A. (2000). Sample size requirements for estimating Pearson,
//!   Kendall and Spearman correlations. *Psychometrika*, 65(1), 23–28. `doi:10.1007/BF02294183`.

use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{norm_two_sided_isf, student_t_two_sided_p};
use curvebook_math::special::ln_gamma;
use curvebook_math::sum::pearson_r;
use serde::{Deserialize, Serialize};

use crate::common::{rank_with_ties, validate_finite_slice};
use crate::error::StatsError;

/// Single pairwise correlation summary (Pearson, Spearman, or Kendall tau-b).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorrelationPairResult {
    /// Sample correlation coefficient (`r`, Spearman `rho`, or Kendall `tau_b`) in `[-1, 1]`.
    pub r: f64,
    /// Squared coefficient `r^2` in `[0, 1]` representing shared linear variance (Pearson) or squared rank association.
    pub r_squared: f64,
    /// Two-sided Fisher *z*-transformed asymptotic confidence interval `(lower, upper)` clamped to `[-1, 1]` (`None` when `n < 4`, degenerate, or for Kendall tau-b).
    pub ci: Option<(f64, f64)>,
    /// Test statistic (`t = r sqrt((n - 2) / (1 - r^2))` for Pearson/Spearman or normal `z` for Kendall tau-b).
    pub statistic: f64,
    /// Student *t* degrees of freedom `n - 2` for Pearson/Spearman (`None` for asymptotic normal Kendall tau-b).
    pub df: Option<f64>,
    /// Two-sided *P* value testing zero correlation ($H_0: \rho = 0$ or $\tau = 0$).
    pub p_value: f64,
    /// Number of complete finite `(x, y)` pairs included in this pairwise estimate.
    pub n: usize,
    /// For Spearman correlation, `Some(true)` when exact permutation *P* was evaluated and
    /// `Some(false)` when the Student-*t* approximation was used; `None` for fixed-method correlations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact_p_used: Option<bool>,
}

/// Maximum sample size for exact multiset permutation *p*-values on Spearman rank correlation.
const EXACT_SPEARMAN_MAX_N: usize = 9;

fn build_rank_multiset(cy: &[f64]) -> Vec<(f64, usize)> {
    let mut sorted = cy.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mut groups: Vec<(f64, usize)> = Vec::new();
    for v in sorted {
        if let Some((last_v, cnt)) = groups.last_mut()
            && (v - *last_v).abs() <= 1e-12
        {
            *cnt += 1;
        } else {
            groups.push((v, 1));
        }
    }
    groups
}

fn count_spearman_extreme_perms(cx: &[f64], groups: &mut [(f64, usize)], pos: usize, acc: f64, obs_abs: f64, hits: &mut u64, total: &mut u64) {
    if pos == cx.len() {
        *total += 1;
        if acc.abs() >= obs_abs - 1e-11 {
            *hits += 1;
        }
        return;
    }
    let xi = cx[pos];
    for idx in 0..groups.len() {
        if groups[idx].1 > 0 {
            let val = groups[idx].0;
            groups[idx].1 -= 1;
            count_spearman_extreme_perms(cx, groups, pos + 1, acc + xi * val, obs_abs, hits, total);
            groups[idx].1 += 1;
        }
    }
}

fn spearman_two_sided_p(rx: &[f64], ry: &[f64], rho: f64) -> Result<(f64, bool), StatsError> {
    let n = rx.len();
    let mean_r = 0.5 * ((n + 1) as f64);
    let cx: Vec<f64> = rx.iter().map(|&v| v - mean_r).collect();
    let cy: Vec<f64> = ry.iter().map(|&v| v - mean_r).collect();

    if n <= EXACT_SPEARMAN_MAX_N {
        let obs_abs = cx.iter().zip(cy.iter()).map(|(&a, &b)| a * b).sum::<f64>().abs();
        let mut groups = build_rank_multiset(&cy);
        let mut hits = 0_u64;
        let mut total = 0_u64;
        count_spearman_extreme_perms(&cx, &mut groups, 0, 0.0, obs_abs, &mut hits, &mut total);
        let p = if total > 0 { ((hits as f64) / (total as f64)).clamp_or_lo(0.0, 1.0) } else { 1.0 };
        return Ok((p, true));
    }

    if (1.0 - rho * rho).abs() <= 1e-12 {
        // Exact permutation probability of achieving |rho| = 1 over distinct multiset orderings
        // equals (# extreme unit orderings) / (n! / prod t_k!), where +1 occurs once and -1 occurs
        // at most once iff centered sorted ranks match negated reversed sorted ranks.
        let groups = build_rank_multiset(&cy);
        let mut cx_sorted = cx;
        cx_sorted.sort_by(f64::total_cmp);
        let mut cy_sorted = cy;
        cy_sorted.sort_by(f64::total_cmp);
        let can_pos = cx_sorted.iter().zip(cy_sorted.iter()).all(|(&a, &b)| (a - b).abs() <= 1e-11);
        let can_neg = cx_sorted.iter().zip(cy_sorted.iter().rev()).all(|(&a, &b)| (a + b).abs() <= 1e-11);
        let log_n_fact = ln_gamma((n + 1) as f64)?;
        let mut log_tie_denom = 0.0_f64;
        for &(_, cnt) in &groups {
            log_tie_denom += ln_gamma((cnt + 1) as f64)?;
        }
        let log_total = log_n_fact - log_tie_denom;
        let hits = (usize::from(can_pos) + usize::from(can_neg)).max(1) as f64;
        return Ok(((hits * (-log_total).exp()).clamp_or_lo(0.0, 1.0), true));
    }

    let df = (n - 2) as f64;
    let t = rho * (df / (1.0 - rho * rho)).sqrt();
    Ok((student_t_two_sided_p(t, df)?, false))
}

/// Bonett & Wright (2000) variance-stabilized Fisher-*z* confidence interval for Spearman *rho*.
///
/// Computes `tanh(atanh(rho) ± z_{alpha/2} * sqrt((1 + rho^2 / 2) / (n - 3)))` for `n >= 4` and
/// `|rho| < 1`. Returns `Ok(None)` when `n < 4`, `rho` is non-finite, or `|rho| == 1`.
pub fn spearman_bonett_wright_ci(rho: f64, n: usize, confidence: ConfidenceLevel) -> Result<Option<(f64, f64)>, StatsError> {
    if n < 4 || !rho.is_finite() || rho.abs() >= 1.0 - 1e-12 {
        return Ok(None);
    }
    let z_rho = rho.atanh();
    let se_z = ((1.0 + 0.5 * rho * rho) / ((n - 3) as f64)).sqrt();
    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    Ok(Some(((z_rho - z_crit * se_z).tanh(), (z_rho + z_crit * se_z).tanh())))
}

/// Compute Spearman rank-order correlation from precomputed mid-rank vectors `rx` and `ry` with
/// default 95% Bonett & Wright (2000) confidence interval.
pub fn spearman_from_ranks(rx: &[f64], ry: &[f64]) -> Result<CorrelationPairResult, StatsError> {
    spearman_from_ranks_with_confidence(rx, ry, ConfidenceLevel::DEFAULT_95)
}

/// Compute Spearman rank-order correlation from precomputed mid-rank vectors `rx` and `ry` with a
/// configured Bonett & Wright (2000) `(1 - alpha)` confidence interval (`SC-A1.5`).
pub fn spearman_from_ranks_with_confidence(rx: &[f64], ry: &[f64], confidence: ConfidenceLevel) -> Result<CorrelationPairResult, StatsError> {
    if rx.len() != ry.len() {
        return Err(StatsError::DimensionMismatch { expected: rx.len(), actual: ry.len() });
    }
    let n = rx.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "Spearman correlation", required: 3, actual: n });
    }
    validate_finite_slice(rx)?;
    validate_finite_slice(ry)?;
    if curvebook_math::varies_only_by_rounding(rx) || curvebook_math::varies_only_by_rounding(ry) {
        return Err(StatsError::ZeroVariance { context: "Spearman correlation" });
    }
    let rho = pearson_r(rx, ry)?;
    let df = (n - 2) as f64;
    let t_stat = if (1.0 - rho * rho).abs() <= 1e-15 {
        if rho >= 0.0 { f64::INFINITY } else { f64::NEG_INFINITY }
    } else {
        rho * (df / (1.0 - rho * rho)).sqrt()
    };
    let (p_val, exact_p_used) = spearman_two_sided_p(rx, ry, rho)?;
    let ci = spearman_bonett_wright_ci(rho, n, confidence)?;
    Ok(CorrelationPairResult {
        r: rho,
        r_squared: rho * rho,
        ci,
        statistic: t_stat,
        df: Some(df),
        p_value: p_val,
        n,
        exact_p_used: Some(exact_p_used),
    })
}

/// Spearman rank-order correlation (`O(n log n)` with exact average tie handling) with default 95%
/// Bonett & Wright (2000) confidence interval.
///
/// Spearman (1904) *rho* computed as the Pearson correlation of mid-ranks. Exact two-sided
/// permutation *P*-values are evaluated for `n <= 9` (and for `|rho| = 1` at any `n`); larger
/// samples with `|rho| < 1` use the Student *t* approximation on `n - 2` df.
pub fn spearman_correlation(x: &[f64], y: &[f64]) -> Result<CorrelationPairResult, StatsError> {
    spearman_correlation_with_confidence(x, y, ConfidenceLevel::DEFAULT_95)
}

/// Spearman rank-order correlation with a configured Bonett & Wright (2000) `(1 - alpha)`
/// confidence interval (`SC-A1.5`).
pub fn spearman_correlation_with_confidence(x: &[f64], y: &[f64], confidence: ConfidenceLevel) -> Result<CorrelationPairResult, StatsError> {
    if x.len() != y.len() {
        return Err(StatsError::DimensionMismatch { expected: x.len(), actual: y.len() });
    }
    let n = x.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "Spearman correlation", required: 3, actual: n });
    }
    validate_finite_slice(x)?;
    validate_finite_slice(y)?;
    if curvebook_math::varies_only_by_rounding(x) || curvebook_math::varies_only_by_rounding(y) {
        return Err(StatsError::ZeroVariance { context: "Spearman correlation" });
    }
    let rx = rank_with_ties(x)?.ranks;
    let ry = rank_with_ties(y)?.ranks;
    spearman_from_ranks_with_confidence(&rx, &ry, confidence)
}

#[cfg(test)]
mod tests {
    use super::{spearman_correlation, spearman_from_ranks};
    use crate::error::StatsError;

    #[test]
    fn spearman_exact_monotone_permutation_p_matches_combinatorial_bound() {
        // oracle: exact permutation p = 2 / 4! = 1 / 12 for strictly monotone n = 4
        let res = spearman_correlation(&[1.0, 2.0, 3.0, 4.0], &[10.0, 20.0, 30.0, 40.0]).expect("n = 4");
        assert!((res.r - 1.0).abs() < 1e-12);
        assert_eq!(res.exact_p_used, Some(true));
        assert!((res.p_value - 1.0 / 12.0).abs() < 1e-12);
    }

    #[test]
    fn spearman_from_ranks_rejects_n_lt_3_and_mismatched_lengths() {
        assert!(matches!(spearman_from_ranks(&[1.0, 2.0], &[1.0, 2.0]), Err(StatsError::InsufficientSampleSize { required: 3, actual: 2, .. })));
        assert!(matches!(
            spearman_from_ranks(&[1.0, 2.0, 3.0, 4.0], &[1.0, 2.0, 3.0]),
            Err(StatsError::DimensionMismatch { expected: 4, actual: 3 })
        ));
    }

    #[test]
    fn spearman_rejects_one_ulp_constant_series() {
        let mut x = vec![0.3; 5];
        x.extend(std::iter::repeat_n(0.1_f64 + 0.2_f64, 5));
        let y: Vec<f64> = (1..=10).map(f64::from).collect();
        assert!(matches!(spearman_correlation(&x, &y), Err(StatsError::ZeroVariance { .. })));
        assert!(matches!(spearman_correlation(&y, &x), Err(StatsError::ZeroVariance { .. })));
    }
}

//! Nonparametric two-group hypothesis tests: Mann–Whitney *U* with Hodges–Lehmann shift and Moses
//! CI, Brunner–Munzel rank test for unequal variances (asymptotic *t* and studentized permutation),
//! Wilcoxon matched-pairs signed-rank (classic and Pratt zero handling), exact paired sign test,
//! and two-sample Kolmogorov–Smirnov test.
//!
//! # References
//!
//! - Brunner, E., & Munzel, U. (2000). The nonparametric Behrens-Fisher problem: Asymptotic theory
//!   and a small-sample approximation. *Biometrical Journal* 42(1):17–25.
//!   doi:10.1002/(SICI)1521-4036(200001)42:1<17::AID-BIMJ17>3.0.CO;2-U
//! - Neubert, K., & Brunner, E. (2007). A studentized permutation test for the non-parametric
//!   Behrens-Fisher problem. *Computational Statistics & Data Analysis* 51(10):5192–5204.
//!   doi:10.1016/j.csda.2006.08.024
//! - Phipson, B., & Smyth, G. K. (2010). Permutation P-values should never be zero: Calculating
//!   exact P-values when permutations are randomly drawn. *Statistical Applications in Genetics
//!   and Molecular Biology* 9(1):Article 39. doi:10.2202/1544-6115.1585
//!
//! - Wilcoxon, F. (1945). Individual comparisons by ranking methods. *Biometrics Bulletin* 1(6):80–83.
//!   doi:10.2307/3001968
//! - Mann, H. B., & Whitney, D. R. (1947). On a test of whether one of two random variables is
//!   stochastically larger than the other. *Annals of Mathematical Statistics* 18(1):50–60.
//!   doi:10.1214/aoms/1177730491
//! - Streitberg, B., & Röhmel, J. (1986). Exact distributions for permutation and rank tests:
//!   An introduction to some recently published algorithms. *Statistical Software Newsletter*
//!   12(1):10–17.
//! - Pratt, J. W. (1959). Remarks on zeros and ties in the Wilcoxon signed rank procedures.
//!   *Journal of the American Statistical Association* 54(287):655–667. doi:10.1080/01621459.1959.10501526
//! - Hodges, J. L., & Lehmann, E. L. (1963). Estimates of location based on rank tests.
//!   *Annals of Mathematical Statistics* 34(2):598–611. doi:10.1214/aoms/1177704172
//! - Monahan, J. F. (1984). Algorithm 616: Fast computation of the Hodges–Lehmann location estimator.
//!   *ACM Transactions on Mathematical Software* 10(3):265–270. doi:10.1145/1271.319414
//! - Hollander, M., Wolfe, D. A., & Chicken, E. (2014). *Nonparametric Statistical Methods* (3rd ed.).
//!   Wiley. Ch. 3 (paired/one-sample location: signed-rank test, Walsh-average estimator), ch. 4
//!   (two-sample location: rank-sum test, Hodges–Lehmann shift estimator, Moses interval).
//! - Conover, W. J. (1999). *Practical Nonparametric Statistics* (3rd ed.). Wiley.
//! - Dixon, W. J., & Mood, A. M. (1946). The statistical sign test. *Journal of the American
//!   Statistical Association* 41:557–566.
//! - Cliff, N. (1993). Dominance statistics: Ordinal analyses to answer ordinal questions.
//!   *Psychological Bulletin* 114(3):494–509. doi:10.1037/0033-2909.114.3.494
//! - Wendt, H. W. (1972). Dealing with a common problem in social science: A simplified rank-biserial
//!   coefficient of correlation based on the U statistic. *European Journal of Social Psychology* 2.
//!   doi:10.1002/ejsp.2420020412
//! - Kerby, D. S. (2014). The simple difference formula: An approach to teaching nonparametric
//!   correlation. *Comprehensive Psychology* 3. doi:10.2466/11.IT.3.1
//! - Smirnov, N. (1948). Table for estimating the goodness of fit of empirical distributions.
//!   *Annals of Mathematical Statistics* 19(2):279–281. doi:10.1214/aoms/1177730256
//! - Hodges, J. L. (1958). The significance probability of the Smirnov two-sample test.
//!   *Arkiv för Matematik* 3(5):469–486. doi:10.1007/BF02589501

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{norm_sf, norm_two_sided_isf, student_t_cdf, student_t_sf, student_t_two_sided_isf, student_t_two_sided_p};
use curvebook_math::rng::DeterministicRng;
use curvebook_math::special::inc_beta::reg_beta;
use curvebook_math::sum::NeumaierSum;
use serde::{Deserialize, Serialize};

use crate::CancellableStatsError;

use crate::column::{exact_binomial_median_ci, hodges_lehmann_one_sample_with_coverage, ks_asymptotic_p, wilcoxon_asymptotic_p, wilcoxon_exact_p};
use crate::common::{
    EXACT_TWO_GROUP_RANK_MAX_CELLS, EXACT_TWO_GROUP_RANK_MAX_N, binom_f64, exact_two_group_rank_sum_p, quantile_type6_sorted, quartiles_hinge,
    rank_with_ties, select_kth_pairwise_sum, sorted_finite, validate_finite_slice,
};
use crate::error::StatsError;

/// Method used to evaluate the Mann–Whitney *U* null *p*-value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MannWhitneyPMethod {
    /// Exact permutation distribution (Mann & Whitney 1947 recurrence when tie-free; Streitberg &
    /// Röhmel 1986 shift algorithm on doubled mid-ranks when ties are present) whenever
    /// `n_a + n_b <= 250` and the DP table fits within `4_000_000` cells; falls back to the tie-
    /// and 0.5-continuity-corrected normal approximation above that budget.
    #[default]
    Auto,
    /// Tie- and 0.5-continuity-corrected normal approximation (Hollander, Wolfe & Chicken 2014,
    /// ch. 4), matching `R` `stats::wilcox.test(..., exact = FALSE, correct = TRUE)`.
    Asymptotic,
}

/// Result of a Mann–Whitney *U* test (Mann & Whitney 1947; Wilcoxon 1945; Streitberg & Röhmel 1986).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MannWhitneyResult {
    /// Number of observations in group A.
    pub n_a: usize,
    /// Number of observations in group B.
    pub n_b: usize,
    /// Sample median of group A (Hyndman & Fan Type 6).
    pub median_a: f64,
    /// Sample median of group B (Hyndman & Fan Type 6).
    pub median_b: f64,
    /// Mann–Whitney *U* count of `(a > b)` pairs (with 0.5 for exact ties) for group A.
    pub u_a: f64,
    /// Complementary Mann–Whitney *U* count `n_a * n_b - u_a` for group B.
    pub u_b: f64,
    /// Smaller Mann–Whitney statistic `min(u_a, u_b)`.
    pub u_min: f64,
    /// *P* value testing identical distributions under [`Self::alternative`] (via exact DP when within budget, else tie-/continuity-corrected normal).
    pub p_value: f64,
    /// True if exact Mann–Whitney combinatorial DP distribution was used; false for normal approximation.
    pub exact_p_used: bool,
    /// True for two-sided *P* value; false for directional one-sided test.
    pub two_tailed: bool,
    /// Pre-specified hypothesis alternative (`TwoSided`, `Greater: A > B`, or `Less: A < B`).
    #[serde(default)]
    pub alternative: AlternativeHypothesis,
    /// Hodges–Lehmann (1963) shift location estimator `median(a_i - b_j)` across all pairwise differences.
    pub hodges_lehmann_diff: f64,
    /// Two-sided distribution-free order-statistic CI `(lower, upper)` on pairwise differences `a_i - b_j` at configured `ConfidenceLevel` (`None` if normal/exact rank boundary unavailable).
    pub hodges_lehmann_ci: Option<(f64, f64)>,
    /// Exact achieved confidence percentage when small-sample (`na <= 30 && nb <= 30`, untied) exact Mann–Whitney critical values were used (`None` for asymptotic normal or unavailable CIs).
    #[serde(default)]
    pub ci_actual_confidence_percent: Option<f64>,
    /// Cliff's dominance effect size `delta = (u_a - u_b) / (n_a * n_b)` in `[-1, 1]` (Cliff 1993).
    pub cliffs_delta: f64,
    /// Kerby (2014) signed rank-biserial correlation `r = (u_a - u_b) / (n_a * n_b)` in `[-1, 1]` (numerically equal to `cliffs_delta`).
    pub rank_biserial_r: f64,
}

/// Exact DP distribution of untied Mann–Whitney `U` under [`AlternativeHypothesis`].
///
/// Counts arrangements by the Mann & Whitney (1947) recurrence `c(i, j; u) = c(i-1, j; u-j) + c(i, j-1; u)`
/// for `n1 + n2 <= EXACT_TWO_GROUP_RANK_MAX_N` within `EXACT_TWO_GROUP_RANK_MAX_CELLS`. Because the
/// untied null distribution is symmetric around `n1 * n2 / 2`, any tail `P(U <= u_tail)` with
/// `u_tail > max_u / 2` reduces via `1 - P(U <= max_u - u_tail - 1)`, keeping the DP width `<= max_u / 2`.
fn mann_whitney_exact_untied_p(na: usize, nb: usize, u_a: usize, alternative: AlternativeHypothesis) -> Option<f64> {
    let n = na.checked_add(nb)?;
    if n > EXACT_TWO_GROUP_RANK_MAX_N || na == 0 || nb == 0 {
        return None;
    }
    let (n1, n2) = if na <= nb { (na, nb) } else { (nb, na) };
    let max_u = n1.checked_mul(n2)?;
    let (u_cap, complement, is_two_sided) = match alternative {
        AlternativeHypothesis::TwoSided => {
            let u_min = u_a.min(max_u.saturating_sub(u_a));
            if u_min.saturating_mul(2) >= max_u {
                return Some(1.0);
            }
            (u_min, false, true)
        }
        AlternativeHypothesis::Greater => {
            let u_tail = max_u.saturating_sub(u_a);
            if u_tail >= max_u {
                return Some(1.0);
            }
            if u_tail.saturating_mul(2) > max_u {
                (max_u - u_tail - 1, true, false)
            } else {
                (u_tail, false, false)
            }
        }
        AlternativeHypothesis::Less => {
            let u_tail = u_a.min(max_u);
            if u_tail >= max_u {
                return Some(1.0);
            }
            if u_tail.saturating_mul(2) > max_u {
                (max_u - u_tail - 1, true, false)
            } else {
                (u_tail, false, false)
            }
        }
    };
    let total_ways = binom_f64(n, n1);
    if !total_ways.is_finite() || total_ways <= 0.0 {
        return None;
    }
    let stride = u_cap.checked_add(1)?;
    let cells = n1.checked_add(1)?.checked_mul(stride)?;
    if cells > EXACT_TWO_GROUP_RANK_MAX_CELLS {
        return None;
    }

    let mut dp = vec![0.0_f64; cells];
    if let Some(first) = dp.first_mut() {
        *first = 1.0;
    }
    for total in 1..=n {
        let i_min = total.saturating_sub(n2).max(1);
        let i_max = total.min(n1);
        for i in (i_min..=i_max).rev() {
            let j = total - i;
            if j > u_cap {
                continue;
            }
            let split_at = i * stride;
            let (before, after) = dp.split_at_mut(split_at);
            let prev_start = (i - 1) * stride;
            let prev_row = before.get(prev_start..split_at)?;
            let cur_row = after.get_mut(..stride)?;
            if let (Some(dst), Some(src)) = (cur_row.get_mut(j..=u_cap), prev_row.get(..=u_cap - j)) {
                for (d, &s) in dst.iter_mut().zip(src.iter()) {
                    *d += s;
                }
            }
        }
    }
    let mut tail_sum = NeumaierSum::new();
    if let Some(final_row) = dp.get(n1 * stride..(n1 + 1) * stride) {
        for &c in final_row {
            tail_sum.add(c);
        }
    }
    let lower_tail = tail_sum.total() / total_ways;
    let p = if is_two_sided {
        2.0 * lower_tail
    } else if complement {
        1.0 - lower_tail
    } else {
        lower_tail
    };
    Some(p.clamp_or_lo(0.0, 1.0))
}

/// Exact conditional permutation DP for Mann–Whitney with tied ranks via the Streitberg & Röhmel
/// (1986) shift algorithm over doubled integer mid-ranks `2 * r_i`.
fn mann_whitney_exact_ties_p(ranks: &[f64], na: usize, alternative: AlternativeHypothesis) -> Option<f64> {
    let nb = ranks.len().checked_sub(na)?;
    if ranks.len() > EXACT_TWO_GROUP_RANK_MAX_N || na == 0 || nb == 0 {
        return None;
    }
    let two_ranks: Vec<usize> = ranks.iter().map(|&r| (2.0 * r).round() as usize).collect();
    exact_two_group_rank_sum_p(&two_ranks, na, nb, alternative, EXACT_TWO_GROUP_RANK_MAX_N, EXACT_TWO_GROUP_RANK_MAX_CELLS)
}

/// Tie- and 0.5-continuity-corrected normal approximation to the Mann–Whitney *U* *p*-value
/// (Hollander, Wolfe & Chicken 2014, ch. 4) under [`AlternativeHypothesis`].
fn mann_whitney_asymptotic_p(
    na: usize,
    nb: usize,
    u_a: f64,
    tie_counts: &[usize],
    tie_sum_t3_minus_t: f64,
    alternative: AlternativeHypothesis,
) -> f64 {
    let naf = na as f64;
    let nbf = nb as f64;
    let nf = (na + nb) as f64;
    let mean_u = 0.5 * naf * nbf;
    let var_u = (naf * nbf / 12.0) * (nf + 1.0 - tie_sum_t3_minus_t / (nf * (nf - 1.0)));
    if tie_counts == [na + nb] || var_u <= 0.0 {
        return if (u_a - mean_u).abs() <= 1e-12 { 1.0 } else { 0.0 };
    }
    let sd_u = var_u.sqrt();
    let p = match alternative {
        AlternativeHypothesis::TwoSided => {
            let cc = (u_a - mean_u).abs() - 0.5;
            if cc <= 0.0 { 1.0 } else { (2.0 * norm_sf(cc / sd_u)).min(1.0) }
        }
        AlternativeHypothesis::Greater => norm_sf((u_a - mean_u - 0.5) / sd_u),
        AlternativeHypothesis::Less => norm_sf((mean_u - u_a - 0.5) / sd_u),
    };
    p.clamp_or_lo(0.0, 1.0)
}

/// Mann–Whitney *U* test comparing `a` and `b`, with exact permutation DP *p*-values (Mann &
/// Whitney 1947 recurrence when untied; Streitberg & Röhmel 1986 shift algorithm when ties are
/// present) for `n_a + n_b <= 250` within bounded DP memory, exact Hodges–Lehmann median
/// difference `a - b` + Moses CI, Cliff's `delta`, and rank-biserial `r`.
///
/// Wilcoxon (1945) rank-sum / Mann & Whitney (1947) `U_a = R_a - n_a (n_a + 1) / 2`. Above the
/// exact DP budget (`n_a + n_b > 250` or DP table exceeding `4_000_000` cells), the *p*-value uses
/// the normal approximation with the tie-corrected variance
/// `(n_a n_b / 12) [N + 1 - sum(t^3 - t) / (N (N - 1))]` and a 0.5 continuity correction
/// (Hollander, Wolfe & Chicken 2014, ch. 4). Cliff's `delta = (U_a - U_b) / (n_a n_b)` (Cliff 1993),
/// equal to the rank-biserial correlation of Wendt (1972) / Kerby (2014).
///
/// When `two_tailed` is `false`, evaluates the fixed pre-specified upper-tail alternative
/// [`AlternativeHypothesis::Greater`] (`A > B`); use [`mann_whitney_u_with_alternative`] to
/// choose [`AlternativeHypothesis::Less`] explicitly.
pub fn mann_whitney_u(a: &[f64], b: &[f64], two_tailed: bool, confidence: ConfidenceLevel) -> Result<MannWhitneyResult, StatsError> {
    mann_whitney_u_with_alternative(a, b, legacy_two_tailed_to_alternative(two_tailed), confidence, MannWhitneyPMethod::Auto)
}

/// Mann–Whitney *U* test with an explicit [`MannWhitneyPMethod`] selecting either automatic exact
/// permutation DP with asymptotic fallback ([`MannWhitneyPMethod::Auto`]) or the tie- and
/// continuity-corrected normal approximation ([`MannWhitneyPMethod::Asymptotic`]).
///
/// When `two_tailed` is `false`, evaluates [`AlternativeHypothesis::Greater`].
pub fn mann_whitney_u_with_method(
    a: &[f64],
    b: &[f64],
    two_tailed: bool,
    confidence: ConfidenceLevel,
    p_method: MannWhitneyPMethod,
) -> Result<MannWhitneyResult, StatsError> {
    mann_whitney_u_with_alternative(a, b, legacy_two_tailed_to_alternative(two_tailed), confidence, p_method)
}

/// Mann–Whitney *U* test with an explicit pre-specified [`AlternativeHypothesis`] and
/// [`MannWhitneyPMethod`].
pub fn mann_whitney_u_with_alternative(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
    p_method: MannWhitneyPMethod,
) -> Result<MannWhitneyResult, StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    let na = a.len();
    let nb = b.len();
    let sa = sorted_finite(a);
    let sb = sorted_finite(b);
    let median_a = quantile_type6_sorted(&sa, 0.5).or_else(|| sa.first().copied()).ok_or(StatsError::EmptyInput)?;
    let median_b = quantile_type6_sorted(&sb, 0.5).or_else(|| sb.first().copied()).ok_or(StatsError::EmptyInput)?;

    let mut combined = Vec::with_capacity(na + nb);
    combined.extend_from_slice(a);
    combined.extend_from_slice(b);
    let ranked = rank_with_ties(&combined)?;
    let r1: f64 = ranked.ranks.iter().take(na).sum();
    let naf = na as f64;
    let nbf = nb as f64;

    let u_a = r1 - 0.5 * naf * (naf + 1.0);
    let u_b = naf * nbf - u_a;
    let u_min = u_a.min(u_b);

    let exact_opt = match p_method {
        MannWhitneyPMethod::Auto => {
            if ranked.tie_counts.is_empty() {
                mann_whitney_exact_untied_p(na, nb, u_a.round() as usize, alternative)
            } else {
                mann_whitney_exact_ties_p(&ranked.ranks, na, alternative)
            }
        }
        MannWhitneyPMethod::Asymptotic => None,
    };
    let (p_value, exact_p_used) = match exact_opt {
        Some(p) => (p, true),
        None => (mann_whitney_asymptotic_p(na, nb, u_a, &ranked.tie_counts, ranked.tie_sum_t3_minus_t, alternative), false),
    };

    let (hodges_lehmann_diff, hodges_lehmann_ci, ci_actual_confidence_percent) = hodges_lehmann_two_sample(a, b, confidence)?;
    let cliffs_delta = (u_a - u_b) / (naf * nbf);
    let rank_biserial_r = cliffs_delta;

    Ok(MannWhitneyResult {
        n_a: na,
        n_b: nb,
        median_a,
        median_b,
        u_a,
        u_b,
        u_min,
        p_value,
        exact_p_used,
        two_tailed: matches!(alternative, AlternativeHypothesis::TwoSided),
        alternative,
        hodges_lehmann_diff,
        hodges_lehmann_ci,
        ci_actual_confidence_percent,
        cliffs_delta,
        rank_biserial_r,
    })
}

/// Exact distribution-free two-sided Mann–Whitney order-statistic index `k` (1-based) and achieved
/// coverage fraction for untied samples of sizes `na, nb <= 30` (Hollander, Wolfe & Chicken 2014, Ch. 4.3).
fn mann_whitney_exact_hl_ci_rank(na: usize, nb: usize, confidence: ConfidenceLevel) -> (usize, f64) {
    let (n1, n2) = if na <= nb { (na, nb) } else { (nb, na) };
    let m = n1 * n2;
    let half_m = m / 2;
    let mut dp = vec![vec![0_u128; half_m + 1]; n1 + 1];
    dp[0][0] = 1;
    for total in 1..=(n1 + n2) {
        let i_max = total.min(n1);
        for i in (1..=i_max).rev() {
            let j = total - i;
            if j > n2 {
                continue;
            }
            for u in j..=half_m {
                dp[i][u] += dp[i - 1][u - j];
            }
        }
    }
    let mut total_ways = 1_u128;
    for k in 1..=n1 {
        total_ways = total_ways * ((n2 + k) as u128) / (k as u128);
    }
    let total_f = total_ways as f64;
    let target = confidence.percent() / 100.0;
    let mut cum = dp[n1][0];
    let mut best_k = 1_usize;
    let mut best_cov = (1.0 - 2.0 * (cum as f64) / total_f).clamp_or_lo(0.0, 1.0);
    if best_cov + 1e-14 < target {
        return (1, best_cov);
    }
    for k in 2..=half_m {
        cum += dp[n1][k - 1];
        let cov = (1.0 - 2.0 * (cum as f64) / total_f).clamp_or_lo(0.0, 1.0);
        if cov + 1e-14 >= target {
            best_k = k;
            best_cov = cov;
        } else {
            break;
        }
    }
    (best_k, best_cov)
}

/// Upper bound on achievable two-sided Mann–Whitney CI coverage (%) for sample sizes `na, nb <= 30`.
pub(super) fn mann_whitney_max_achievable_coverage_percent(na: usize, nb: usize) -> Option<f64> {
    if na >= 1 && nb >= 1 && na <= 30 && nb <= 30 {
        let (n1, n2) = if na <= nb { (na, nb) } else { (nb, na) };
        let mut total_ways = 1_u128;
        for k in 1..=n1 {
            total_ways = total_ways * ((n2 + k) as u128) / (k as u128);
        }
        Some(100.0 * (1.0 - 2.0 / (total_ways as f64)).clamp_or_lo(0.0, 1.0))
    } else {
        None
    }
}

/// Point estimate, two-sided Hodges–Lehmann CI, and achieved small-sample confidence percentage.
type HodgesLehmannShiftWithCoverage = (f64, Option<(f64, f64)>, Option<f64>);

/// Hodges & Lehmann (1963) two-sample shift estimator (median of all `a_i - b_j`) with the Moses
/// distribution-free interval `[D_(k), D_(mn + 1 - k)]` (Hollander, Wolfe & Chicken 2014, ch. 4).
///
/// Uses exact Mann–Whitney DP critical values for small untied samples (`na <= 30 && nb <= 30`),
/// exact sorted differences when `m * n <= 40_000`, and exact `O((m + n) log(m + n))`
/// monotone-matrix selection (`select_kth_pairwise_sum`, cf. Monahan 1984) for both the shift
/// median and the large-sample normal-approximated Moses CI (`floor(mn/2 - z sqrt(mn(m+n+1)/12))`)
/// when `m * n > 40_000`.
fn hodges_lehmann_two_sample(a: &[f64], b: &[f64], confidence: ConfidenceLevel) -> Result<HodgesLehmannShiftWithCoverage, StatsError> {
    let na = a.len();
    let nb = b.len();
    let m = na.saturating_mul(nb);
    if na == 0 || nb == 0 {
        return Err(StatsError::EmptyInput);
    }
    let (hl, lo_ci_val, hi_ci_val, actual_conf_pct) = if m > 40_000 {
        let sa = sorted_finite(a);
        let mut neg_b: Vec<f64> = b.iter().map(|&v| -v).collect();
        neg_b.sort_by(f64::total_cmp);
        let m_u64 = (na as u64) * (nb as u64);
        let hl = if m_u64 % 2 == 1 {
            select_kth_pairwise_sum(&sa, &neg_b, m_u64 / 2)?
        } else {
            let mid_lo = select_kth_pairwise_sum(&sa, &neg_b, m_u64 / 2 - 1)?;
            let mid_hi = select_kth_pairwise_sum(&sa, &neg_b, m_u64 / 2)?;
            0.5 * mid_lo + 0.5 * mid_hi
        };
        if !hl.is_finite() {
            return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "hodges_lehmann", value: hl }));
        }
        if na + nb < 4 {
            return Ok((hl, None, None));
        }
        let z = norm_two_sided_isf(confidence.alpha())?;
        let naf = na as f64;
        let nbf = nb as f64;
        let mu = 0.5 * naf * nbf;
        let sd = (naf * nbf * (naf + nbf + 1.0) / 12.0).sqrt();
        let k = (mu - z * sd).floor().max(1.0) as u64;
        let lo_idx = k.saturating_sub(1).min(m_u64 - 1);
        let hi_idx = (m_u64 - k).min(m_u64 - 1);
        let ci_lo = select_kth_pairwise_sum(&sa, &neg_b, lo_idx)?;
        let ci_hi = select_kth_pairwise_sum(&sa, &neg_b, hi_idx)?;
        (hl, ci_lo, ci_hi, None)
    } else {
        let mut diffs = Vec::with_capacity(m);
        for &va in a {
            for &vb in b {
                diffs.push(va - vb);
            }
        }
        diffs.sort_by(f64::total_cmp);
        let hl = quantile_type6_sorted(&diffs, 0.5).or_else(|| diffs.first().copied()).ok_or(StatsError::EmptyInput)?;
        if !hl.is_finite() {
            return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "hodges_lehmann", value: hl }));
        }
        if na + nb < 4 {
            return Ok((hl, None, None));
        }
        let sa = sorted_finite(a);
        let sb = sorted_finite(b);
        let untied = sa.windows(2).all(|w| w[0] < w[1]) && sb.windows(2).all(|w| w[0] < w[1]) && !has_cross_ties(&sa, &sb);
        let (k, actual_conf_pct) = if na <= 30 && nb <= 30 && untied {
            let (exact_k, cov) = mann_whitney_exact_hl_ci_rank(na, nb, confidence);
            (exact_k, Some(100.0 * cov))
        } else {
            let z = norm_two_sided_isf(confidence.alpha())?;
            let naf = na as f64;
            let nbf = nb as f64;
            let mu = 0.5 * naf * nbf;
            let sd = (naf * nbf * (naf + nbf + 1.0) / 12.0).sqrt();
            ((mu - z * sd).floor().max(1.0) as usize, None)
        };
        let lo_idx = k.saturating_sub(1).min(m - 1);
        let hi_idx = (m - k).min(m - 1);
        (hl, diffs[lo_idx], diffs[hi_idx], actual_conf_pct)
    };
    let ci = if lo_ci_val.is_finite() && hi_ci_val.is_finite() { Some((lo_ci_val, hi_ci_val)) } else { None };
    Ok((hl, ci, actual_conf_pct))
}

/// Output of Wilcoxon matched-pairs signed-rank test (Wilcoxon 1945; Pratt 1959).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WilcoxonMatchedResult {
    /// Total number of paired observations supplied before any zero-difference handling.
    pub n_pairs: usize,
    /// Effective non-zero pair count contributing to signed ranks (equal to `n_pairs` minus exact zero differences in classic mode, or total `n_pairs` in Pratt mode).
    pub n_effective: usize,
    /// Sum of signed ranks for positive differences `a_i > b_i` (`W+`).
    pub w_plus: f64,
    /// Sum of signed ranks for negative differences `a_i < b_i` (`W-`).
    pub w_minus: f64,
    /// Signed-rank sum difference `W = W+ - W-`.
    pub w_stat: f64,
    /// *P* value testing symmetric median difference around zero under [`Self::alternative`] (exact DP when `(!use_pratt_zeros || n_zeros == 0)` with `n_effective <= 25` and no ties, else tie-/continuity-corrected normal).
    pub p_value: f64,
    /// True if exact DP distribution was used; false for asymptotic normal approximation.
    pub exact_p_used: bool,
    /// True for two-sided *P* value; false for directional one-sided test.
    pub two_tailed: bool,
    /// Pre-specified hypothesis alternative (`TwoSided`, `Greater: A > B`, or `Less: A < B`).
    #[serde(default)]
    pub alternative: AlternativeHypothesis,
    /// Hodges–Lehmann (1963) Walsh-average pseudomedian computed over all paired differences (including exact zeros).
    pub hodges_lehmann_pseudomedian: f64,
    /// Two-sided order-statistic CI `(lower, upper)` over pairwise Walsh averages `(d_i + d_j)/2` at configured `ConfidenceLevel` (`None` if insufficient pairs).
    pub hodges_lehmann_ci: Option<(f64, f64)>,
    /// Exact achieved confidence percentage when small-sample (`n_pairs <= 30`, untied) exact signed-rank critical values were used (`None` for asymptotic normal or unavailable CIs).
    #[serde(default)]
    pub ci_actual_confidence_percent: Option<f64>,
    /// Kerby (2014) matched-pairs rank-biserial correlation `(W+ - W-) / (W+ + W-)` in `[-1, 1]`.
    pub rank_biserial_r: f64,
}

/// Wilcoxon matched-pairs signed-rank test (`use_pratt_zeros = false` uses classic zero exclusion;
/// `true` uses Pratt's zero-inclusion tie adjustment).
///
/// When `two_tailed` is `false`, evaluates the fixed pre-specified upper-tail alternative
/// [`AlternativeHypothesis::Greater`] (`A > B`); use [`wilcoxon_matched_pairs_with_alternative`]
/// to choose [`AlternativeHypothesis::Less`] explicitly.
pub fn wilcoxon_matched_pairs(
    a: &[f64],
    b: &[f64],
    two_tailed: bool,
    confidence: ConfidenceLevel,
    use_pratt_zeros: bool,
) -> Result<WilcoxonMatchedResult, StatsError> {
    wilcoxon_matched_pairs_with_alternative(a, b, legacy_two_tailed_to_alternative(two_tailed), confidence, use_pratt_zeros)
}

/// Wilcoxon matched-pairs signed-rank test with an explicit pre-specified
/// [`AlternativeHypothesis`] (`use_pratt_zeros = false` uses classic zero exclusion; `true` uses
/// Pratt's zero-inclusion tie adjustment).
///
/// Signed-rank statistic `W+` (Wilcoxon 1945). Classic mode drops zero differences and uses the exact
/// null distribution for `n <= 25` without ties, otherwise the normal approximation with tie
/// correction and 0.5 continuity correction (Hollander, Wolfe & Chicken 2014, ch. 3). Pratt mode
/// (Pratt 1959) ranks zeros with the nonzero `|d|` and discards their ranks: when `n_zeros == 0`,
/// it is identical to classic mode (and uses the exact DP for `n <= 25` without ties); when
/// `n_zeros > 0`, it uses the Pratt normal approximation with mean `[n(n+1) - z(z+1)] / 4` and variance
/// `[n(n+1)(2n+1) - z(z+1)(2z+1) - sum_{nonzero}(t^3 - t)/2] / 24`, where the tie correction
/// sum includes only **nonzero** tied groups so zeros are not double-counted. The pseudomedian is
/// the Hodges & Lehmann (1963) Walsh-average estimator computed on **all** differences (zeros
/// included, in both modes); the matched-pairs rank-biserial `r = (W+ - W-) / (W+ + W-)` follows
/// Kerby (2014).
pub fn wilcoxon_matched_pairs_with_alternative(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
    use_pratt_zeros: bool,
) -> Result<WilcoxonMatchedResult, StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    if a.len() != b.len() {
        return Err(StatsError::DimensionMismatch { expected: a.len(), actual: b.len() });
    }
    let two_tailed = matches!(alternative, AlternativeHypothesis::TwoSided);
    let diffs_all: Vec<f64> = a.iter().zip(b.iter()).map(|(&x, &y)| x - y).collect();
    let diffs_work: Vec<f64> = if use_pratt_zeros { diffs_all.clone() } else { diffs_all.iter().copied().filter(|&d| d != 0.0).collect() };
    let n_eff = diffs_work.len();
    if n_eff == 0 {
        return Ok(WilcoxonMatchedResult {
            n_pairs: a.len(),
            n_effective: 0,
            w_plus: 0.0,
            w_minus: 0.0,
            w_stat: 0.0,
            p_value: 1.0,
            exact_p_used: true,
            two_tailed,
            alternative,
            hodges_lehmann_pseudomedian: 0.0,
            hodges_lehmann_ci: None,
            ci_actual_confidence_percent: None,
            rank_biserial_r: 0.0,
        });
    }

    let abs_diffs: Vec<f64> = diffs_work.iter().map(|d| d.abs()).collect();
    let ranked = rank_with_ties(&abs_diffs)?;
    let mut w_plus = 0.0_f64;
    let mut w_minus = 0.0_f64;
    let mut n_zeros = 0_usize;
    for (&d, &r) in diffs_work.iter().zip(ranked.ranks.iter()) {
        if d > 0.0 {
            w_plus += r;
        } else if d < 0.0 {
            w_minus += r;
        } else {
            n_zeros += 1;
        }
    }

    let (p_value, exact_p_used) = if (!use_pratt_zeros || n_zeros == 0) && n_eff <= 25 && ranked.tie_counts.is_empty() {
        let max_sum = n_eff * (n_eff + 1) / 2;
        (wilcoxon_exact_p(n_eff, w_plus.round() as usize, max_sum, alternative), true)
    } else {
        let nf = n_eff as f64;
        let zf = n_zeros as f64;
        let mean_w = 0.25 * (nf * (nf + 1.0) - zf * (zf + 1.0));
        // Subtract any zero-difference tie group (t_0^3 - t_0) so zeros are not double-counted
        // alongside the Pratt -d_0(d_0+1)(2d_0+1) term.
        let zero_tie_corr = if n_zeros > 1 { zf * (zf * zf - 1.0) } else { 0.0 };
        let nonzero_tie_sum = (ranked.tie_sum_t3_minus_t - zero_tie_corr).max(0.0);
        let var_w = ((nf * (nf + 1.0) * (2.0 * nf + 1.0) - zf * (zf + 1.0) * (2.0 * zf + 1.0) - 0.5 * nonzero_tie_sum) / 24.0).max(0.0);
        if n_zeros == n_eff || var_w <= 0.0 {
            let p = if (w_plus - mean_w).abs() <= 1e-12 { 1.0 } else { 0.0 };
            (p, false)
        } else {
            let sd_w = var_w.sqrt();
            (wilcoxon_asymptotic_p(w_plus, mean_w, sd_w, alternative), false)
        }
    };

    let (hl, hl_ci, ci_actual_confidence_percent) = hodges_lehmann_one_sample_with_coverage(&diffs_all, confidence)?;
    let total_rank_sum = w_plus + w_minus;
    let rank_biserial_r = if total_rank_sum > 0.0 { (w_plus - w_minus) / total_rank_sum } else { 0.0 };

    Ok(WilcoxonMatchedResult {
        n_pairs: a.len(),
        n_effective: n_eff,
        w_plus,
        w_minus,
        w_stat: w_plus - w_minus,
        p_value,
        exact_p_used,
        two_tailed,
        alternative,
        hodges_lehmann_pseudomedian: hl,
        hodges_lehmann_ci: hl_ci,
        ci_actual_confidence_percent,
        rank_biserial_r,
    })
}

/// Output of an exact binomial paired sign test on matched differences `a_i - b_i`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedSignTestResult {
    /// Total number of paired observations supplied.
    pub n_total: usize,
    /// Number of strictly positive differences (`a_i - b_i > 0`).
    pub n_positive: usize,
    /// Number of strictly negative differences (`a_i - b_i < 0`).
    pub n_negative: usize,
    /// Number of exact zero ties (`a_i == b_i`) excluded from the binomial sign count.
    pub n_ties: usize,
    /// Total non-zero differences `n_positive + n_negative`.
    pub n_nonzero: usize,
    /// Sample median across all `n_total` differences `a_i - b_i` (zeros included).
    pub median_difference: f64,
    /// Exact binomial order-statistic confidence interval `(lower, upper)` for the median difference (`None` when `n_total < 3`).
    pub ci: Option<(f64, f64)>,
    /// Actual discrete achieved coverage percentage for `ci` (`>= nominal` when `1 - 2^{1-n} >= target`, otherwise `100 * (1 - 2^{1-n}) < nominal` at `[x_{(1)}, x_{(n)}]`; `None` when `ci` is `None`).
    pub ci_actual_confidence_percent: Option<f64>,
    /// Exact `Binomial(n_nonzero, 0.5)` sign-test *P* value under [`Self::alternative`].
    pub p_value: f64,
    /// True for two-sided *P* value; false for directional one-sided test.
    pub two_tailed: bool,
    /// Pre-specified hypothesis alternative (`TwoSided`, `Greater: A > B`, or `Less: A < B`).
    #[serde(default)]
    pub alternative: AlternativeHypothesis,
}

/// Exact paired sign test on matched pairs `(a_i, b_i)` evaluating `d_i = a_i - b_i` after
/// dropping exact zero ties (`d_i == 0`), with exact order-statistic binomial CI for median `d`.
///
/// When `two_tailed` is `false`, evaluates the fixed pre-specified upper-tail alternative
/// [`AlternativeHypothesis::Greater`] (`A > B`); use [`paired_sign_test_with_alternative`] to
/// choose [`AlternativeHypothesis::Less`] explicitly.
pub fn paired_sign_test(a: &[f64], b: &[f64], two_tailed: bool, confidence: ConfidenceLevel) -> Result<PairedSignTestResult, StatsError> {
    paired_sign_test_with_alternative(a, b, legacy_two_tailed_to_alternative(two_tailed), confidence)
}

/// Exact paired sign test on matched pairs `(a_i, b_i)` with an explicit pre-specified
/// [`AlternativeHypothesis`].
///
/// Exact `Binomial(n_nonzero, 1/2)` sign test (Dixon & Mood 1946; Conover 1999) and the
/// distribution-free order-statistic interval for the median (Conover 1999). The median CI is
/// computed over all differences, zeros included.
pub fn paired_sign_test_with_alternative(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<PairedSignTestResult, StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    if a.len() != b.len() {
        return Err(StatsError::DimensionMismatch { expected: a.len(), actual: b.len() });
    }
    let two_tailed = matches!(alternative, AlternativeHypothesis::TwoSided);
    let diffs: Vec<f64> = a.iter().zip(b.iter()).map(|(&x, &y)| x - y).collect();
    validate_finite_slice(&diffs)?;
    let n_total = diffs.len();
    let n_positive = diffs.iter().filter(|&&d| d > 0.0).count();
    let n_negative = diffs.iter().filter(|&&d| d < 0.0).count();
    let n_ties = n_total - n_positive - n_negative;
    let n_nonzero = n_positive + n_negative;

    let p_value = if n_nonzero == 0 {
        1.0
    } else {
        match alternative {
            AlternativeHypothesis::TwoSided => {
                let k_min = n_positive.min(n_negative);
                if k_min * 2 == n_nonzero {
                    1.0
                } else {
                    let tail = reg_beta(0.5, (n_nonzero - k_min) as f64, (k_min + 1) as f64)?.clamp_or_lo(0.0, 1.0);
                    (2.0 * tail).clamp_or_lo(0.0, 1.0)
                }
            }
            AlternativeHypothesis::Greater => {
                // P(K >= n_positive) = P(K <= n_negative) under Binomial(n_nonzero, 0.5).
                if n_negative >= n_nonzero {
                    1.0
                } else {
                    reg_beta(0.5, (n_nonzero - n_negative) as f64, (n_negative + 1) as f64)?.clamp_or_lo(0.0, 1.0)
                }
            }
            AlternativeHypothesis::Less => {
                // P(K <= n_positive) under Binomial(n_nonzero, 0.5).
                if n_positive >= n_nonzero {
                    1.0
                } else {
                    reg_beta(0.5, (n_nonzero - n_positive) as f64, (n_positive + 1) as f64)?.clamp_or_lo(0.0, 1.0)
                }
            }
        }
    };

    let sorted = sorted_finite(&diffs);
    let (_, median_difference, _) = quartiles_hinge(&sorted).ok_or(StatsError::EmptyInput)?;
    let (ci, ci_actual_confidence_percent) = match exact_binomial_median_ci(&diffs, confidence) {
        Ok(mci) => (Some((mci.lower, mci.upper)), Some(mci.actual_confidence_percent)),
        Err(_) => (None, None),
    };

    Ok(PairedSignTestResult {
        n_total,
        n_positive,
        n_negative,
        n_ties,
        n_nonzero,
        median_difference,
        ci,
        ci_actual_confidence_percent,
        p_value,
        two_tailed,
        alternative,
    })
}

/// Output of a two-sample Kolmogorov–Smirnov test.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TwoSampleKsResult {
    /// Sample size in group A.
    pub n_a: usize,
    /// Sample size in group B.
    pub n_b: usize,
    /// Kolmogorov–Smirnov supremum empirical CDF discrepancy `D = sup_x |F_a(x) - F_b(x)|` in `[0, 1]`.
    pub d_statistic: f64,
    /// Two-sided *P* value testing equality of distributions (exact Smirnov lattice path DP when `n_a <= 25`, `n_b <= 25`, and cross-tie-free; else Smirnov asymptotic series).
    pub p_value: f64,
    /// True when exact Smirnov combinatorial DP was used; false when asymptotic Smirnov series was used.
    pub exact_p_used: bool,
}

/// Two-sample Kolmogorov–Smirnov test (exact Smirnov lattice path DP when `n_a <= 25` and `n_b <= 25`
/// with no ties between the samples, Smirnov asymptotic series otherwise).
///
/// `D = sup |F_a(x) - F_b(x)|`. The exact two-sided *p*-value `P(D >= d)` counts lattice paths
/// (Hodges 1958); the asymptotic *p*-value evaluates the limiting Kolmogorov–Smirnov series at
/// `lambda = D sqrt(n_a n_b / (n_a + n_b))` (Smirnov 1948) without a finite-sample correction.
pub fn ks_two_sample(a: &[f64], b: &[f64]) -> Result<TwoSampleKsResult, StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    let sa = sorted_finite(a);
    let sb = sorted_finite(b);
    let na = sa.len();
    let nb = sb.len();
    let d_stat = compute_ks_d(&sa, &sb);

    let (p_value, exact_p_used) = if na <= 25 && nb <= 25 && !has_cross_ties(&sa, &sb) {
        (ks_exact_smirnov_p(na, nb, d_stat), true)
    } else {
        let naf = na as f64;
        let nbf = nb as f64;
        let eff = (naf * nbf / (naf + nbf)).sqrt();
        (ks_asymptotic_p(d_stat * eff), false)
    };

    Ok(TwoSampleKsResult { n_a: na, n_b: nb, d_statistic: d_stat, p_value, exact_p_used })
}

fn compute_ks_d(sa: &[f64], sb: &[f64]) -> f64 {
    let na = sa.len() as f64;
    let nb = sb.len() as f64;
    let mut i = 0_usize;
    let mut j = 0_usize;
    let mut d_max = 0.0_f64;
    while i < sa.len() && j < sb.len() {
        let v = sa[i].min(sb[j]);
        while i < sa.len() && sa[i] == v {
            i += 1;
        }
        while j < sb.len() && sb[j] == v {
            j += 1;
        }
        let diff = ((i as f64) / na - (j as f64) / nb).abs();
        d_max = d_max.max(diff);
    }
    d_max
}

fn has_cross_ties(sa: &[f64], sb: &[f64]) -> bool {
    let mut i = 0;
    let mut j = 0;
    while i < sa.len() && j < sb.len() {
        if sa[i] == sb[j] {
            return true;
        }
        if sa[i] < sb[j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    false
}

/// Exact two-sided Smirnov `P(D >= d_obs)` by counting monotone lattice paths from `(0, 0)` to
/// `(n_a, n_b)` that stay strictly inside `|i/n_a - j/n_b| < d_obs` (Hodges 1958).
fn ks_exact_smirnov_p(na: usize, nb: usize, d_obs: f64) -> f64 {
    let naf = na as f64;
    let nbf = nb as f64;
    let eps = 1e-12;
    let mut dp = vec![vec![0.0_f64; nb + 1]; na + 1];
    dp[0][0] = 1.0;
    for i in 0..=na {
        for j in 0..=nb {
            if i == 0 && j == 0 {
                continue;
            }
            let diff = ((i as f64) / naf - (j as f64) / nbf).abs();
            if diff + eps >= d_obs {
                dp[i][j] = 0.0;
            } else {
                let from_i = if i > 0 { dp[i - 1][j] } else { 0.0 };
                let from_j = if j > 0 { dp[i][j - 1] } else { 0.0 };
                dp[i][j] = from_i + from_j;
            }
        }
    }
    let total = (1..=na).fold(1.0_f64, |acc, k| acc * ((nb + k) as f64) / (k as f64));
    let paths_strictly_below = dp[na][nb];
    (1.0 - paths_strictly_below / total).clamp_or_lo(0.0, 1.0)
}

/// Default Monte Carlo permutation draw count for the studentized Brunner–Munzel permutation test.
pub const BRUNNER_MUNZEL_DEFAULT_PERMUTATIONS: u32 = 10_000;
/// Minimum allowed Monte Carlo permutation draw count for the Brunner–Munzel permutation test.
pub const BRUNNER_MUNZEL_MIN_PERMUTATIONS: u32 = 100;
/// Maximum allowed Monte Carlo permutation draw count for the Brunner–Munzel permutation test.
pub const BRUNNER_MUNZEL_MAX_PERMUTATIONS: u32 = 100_000;
/// Maximum combined permutation work budget `n_total * permutations` (`100_000_000`) accepted by
/// studentized Brunner–Munzel permutation tests (matching bootstrap's work-budget discipline).
pub const BRUNNER_MUNZEL_MAX_PERMUTATION_WORK: u64 = 100_000_000;
/// Default deterministic 64-bit RNG seed for Monte Carlo Brunner–Munzel permutation draws.
pub const BRUNNER_MUNZEL_DEFAULT_SEED: u64 = 0x4252_554E_4E45_5231;
const BRUNNER_MUNZEL_CANCEL_CHECK_INTERVAL: u64 = 64;

/// *P*-value evaluation method for the Brunner–Munzel rank test (Brunner & Munzel 2000; Neubert & Brunner 2007).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BrunnerMunzelPMethod {
    /// Asymptotic Student-*t* approximation with Satterthwaite degrees of freedom (Brunner & Munzel 2000).
    #[default]
    AsymptoticT,
    /// Studentized permutation test (Neubert & Brunner 2007): enumerates all `C(N, n_a)`
    /// combinations exactly when `C(N, n_a) <= n_permutations`, and otherwise runs seeded Monte
    /// Carlo permutations (`100..=100_000`) via `curvebook_math::rng::DeterministicRng`.
    StudentizedPermutation {
        /// Monte Carlo permutation count (bounded to `100..=100_000`; default `10_000`).
        n_permutations: u32,
        /// Deterministic 64-bit RNG seed for Monte Carlo draws.
        seed: u64,
    },
}

/// Result of the Brunner–Munzel two-sample rank test for unequal variances
/// (Brunner & Munzel 2000; Neubert & Brunner 2007).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrunnerMunzelResult {
    /// Number of observations in group A.
    pub n_a: usize,
    /// Number of observations in group B.
    pub n_b: usize,
    /// Sample median of group A (Hyndman & Fan Type 6).
    pub median_a: f64,
    /// Sample median of group B (Hyndman & Fan Type 6).
    pub median_b: f64,
    /// Estimated relative effect `p_hat = P(A < B) + 0.5 * P(A = B)` in `[0, 1]`.
    pub relative_effect: f64,
    /// Within-group placement variance `S_1^2` for group A.
    pub s1_sq: f64,
    /// Within-group placement variance `S_2^2` for group B.
    pub s2_sq: f64,
    /// Estimated standard error `SE(p_hat) = sqrt(S_1^2 / (n_a * n_b^2) + S_2^2 / (n_b * n_a^2))`.
    pub se_p_hat: f64,
    /// Brunner–Munzel studentized rank statistic `W = (p_hat - 0.5) / SE(p_hat)`.
    pub statistic: f64,
    /// Satterthwaite approximate degrees of freedom `df`.
    pub df: f64,
    /// Primary *P* value testing `H_0: p = 0.5` (asymptotic Student-*t* or studentized permutation).
    pub p_value: f64,
    /// Asymptotic Student-*t* *P* value (always computed).
    pub asymptotic_p_value: f64,
    /// Studentized permutation *P* value when [`BrunnerMunzelPMethod::StudentizedPermutation`] was requested.
    pub permutation_p_value: Option<f64>,
    /// True if exact enumeration over all `C(N, n_a)` splits was used for the permutation *P* value.
    pub exact_permutation_used: bool,
    /// Number of permutation splits evaluated (exact `C(N, n_a)` or Monte Carlo draw count).
    pub permutations_evaluated: Option<u64>,
    /// Seed used for Monte Carlo permutation draws (`None` for asymptotic-only or exact enumeration).
    pub permutation_seed: Option<u64>,
    /// True when `alternative` is [`AlternativeHypothesis::TwoSided`]; false for one-sided [`AlternativeHypothesis::Greater`] or [`AlternativeHypothesis::Less`].
    pub two_tailed: bool,
    /// Pre-specified hypothesis alternative (`TwoSided`, `Greater`, or `Less`) tested by `p_value`.
    pub alternative: AlternativeHypothesis,
    /// Two-sided `(1 - alpha)` Student-*t* confidence interval for `p_hat`, clamped to `[0, 1]`.
    pub relative_effect_ci: (f64, f64),
    /// True when all observations across both groups are identical (`p_hat = 0.5, W = 0, p = 1`).
    pub all_tied: bool,
    /// True when complete separation occurred (`p_hat == 0` or `p_hat == 1`) and the Neubert & Brunner
    /// (2007) zero-variance adjustment (`S_1^2 = 1 / (2 * n_a)`, `S_2^2 = 1 / (2 * n_b)`) was applied.
    pub complete_separation_adjusted: bool,
}

#[derive(Clone, Copy)]
struct BmCoreStats {
    relative_effect: f64,
    s1_sq: f64,
    s2_sq: f64,
    se_p_hat: f64,
    statistic: f64,
    df: f64,
    all_tied: bool,
    complete_separation_adjusted: bool,
}

/// Compute placements `R_combined - R_internal` for a sorted subset of indices into `z_sorted`
/// and return `(mean_placement, sample_variance)` in `O(m)` time with zero heap allocations.
fn sorted_subset_placement_moments(z_sorted: &[f64], r_combined: &[f64], indices: &[usize], buf: &mut [f64]) -> (f64, f64) {
    let m = indices.len();
    if m == 0 {
        return (0.0, 0.0);
    }
    let mut sum = NeumaierSum::new();
    let mut i = 0;
    while i < m {
        let idx_i = indices[i];
        let val = z_sorted[idx_i];
        let mut j = i + 1;
        while j < m && z_sorted[indices[j]] == val {
            j += 1;
        }
        let mid_rank = 0.5 * ((i + 1 + j) as f64);
        for k in i..j {
            let p = r_combined[indices[k]] - mid_rank;
            if let Some(slot) = buf.get_mut(k) {
                *slot = p;
            }
            sum.add(p);
        }
        i = j;
    }
    let mf = m as f64;
    let mean = sum.total() / mf;
    if m < 2 {
        return (mean, 0.0);
    }
    let mut ss = NeumaierSum::new();
    for &p in buf.iter().take(m) {
        let d = p - mean;
        ss.add(d * d);
    }
    let var = (ss.total() / ((m - 1) as f64)).max(0.0);
    (mean, var)
}

/// Evaluate Brunner–Munzel core statistics from pre-sorted combined values `z_sorted`, precomputed
/// combined mid-ranks `r_combined`, and sorted group index slices `idx_a`, `idx_b`.
fn bm_core_from_sorted_split(
    z_sorted: &[f64],
    r_combined: &[f64],
    idx_a: &[usize],
    idx_b: &[usize],
    buf_a: &mut [f64],
    buf_b: &mut [f64],
) -> BmCoreStats {
    let na = idx_a.len();
    let nb = idx_b.len();
    let naf = na as f64;
    let nbf = nb as f64;

    let (_mean_p1, s1_sq_raw) = sorted_subset_placement_moments(z_sorted, r_combined, idx_a, buf_a);
    let (mean_p2, s2_sq_raw) = sorted_subset_placement_moments(z_sorted, r_combined, idx_b, buf_b);
    let p_hat = (mean_p2 / naf).clamp_or_lo(0.0, 1.0);

    let v1_raw = s1_sq_raw / (naf * nbf * nbf);
    let v2_raw = s2_sq_raw / (nbf * naf * naf);
    let v_sum_raw = v1_raw + v2_raw;

    if v_sum_raw <= 1e-30 {
        if (p_hat - 0.5).abs() <= 1e-12 {
            return BmCoreStats {
                relative_effect: 0.5,
                s1_sq: 0.0,
                s2_sq: 0.0,
                se_p_hat: 0.0,
                statistic: 0.0,
                df: (na + nb - 2) as f64,
                all_tied: true,
                complete_separation_adjusted: false,
            };
        }
        // Complete separation (p_hat == 0 or p_hat == 1): apply the Neubert & Brunner (2007)
        // zero-variance adjustment S_1^2 = 1 / (2 * n_a), S_2^2 = 1 / (2 * n_b), yielding
        // v_1 = v_2 = 1 / (2 * n_a^2 * n_b^2) < single-inversion variance 2 / (n_a^2 * n_b^2),
        // preserving strict permutation monotonicity and finite Satterthwaite df.
        let s1_adj = 0.5 / naf;
        let s2_adj = 0.5 / nbf;
        let v1 = s1_adj / (naf * nbf * nbf);
        let v2 = s2_adj / (nbf * naf * naf);
        let v_sum = v1 + v2;
        let se = v_sum.sqrt();
        let w = (p_hat - 0.5) / se;
        let df_denom = (v1 * v1) / (naf - 1.0) + (v2 * v2) / (nbf - 1.0);
        let df = if df_denom > 0.0 { (v_sum * v_sum) / df_denom } else { (na + nb - 2) as f64 };
        return BmCoreStats {
            relative_effect: p_hat,
            s1_sq: s1_adj,
            s2_sq: s2_adj,
            se_p_hat: se,
            statistic: w,
            df,
            all_tied: false,
            complete_separation_adjusted: true,
        };
    }

    let se = v_sum_raw.sqrt();
    let w = (p_hat - 0.5) / se;
    let df_denom = (v1_raw * v1_raw) / (naf - 1.0) + (v2_raw * v2_raw) / (nbf - 1.0);
    let df = if df_denom > 0.0 { (v_sum_raw * v_sum_raw) / df_denom } else { (na + nb - 2) as f64 };
    BmCoreStats {
        relative_effect: p_hat,
        s1_sq: s1_sq_raw,
        s2_sq: s2_sq_raw,
        se_p_hat: se,
        statistic: w,
        df,
        all_tied: false,
        complete_separation_adjusted: false,
    }
}

/// Exact binomial coefficient `C(n, k)` if it fits within `cap`, otherwise `None`.
fn binom_u64_le(n: usize, k: usize, cap: u64) -> Option<u64> {
    let k = k.min(n.saturating_sub(k));
    let mut acc: u128 = 1;
    for i in 1..=k {
        acc = acc.checked_mul((n - k + i) as u128)?;
        acc /= i as u128;
        if acc > u128::from(cap) {
            return None;
        }
    }
    u64::try_from(acc).ok()
}

/// Fill `idx_b` with the sorted complement of sorted `idx_a` inside `0..n`.
fn fill_complement(n: usize, idx_a: &[usize], idx_b: &mut Vec<usize>) {
    idx_b.clear();
    let mut a_pos = 0;
    for i in 0..n {
        if a_pos < idx_a.len() && idx_a[a_pos] == i {
            a_pos += 1;
        } else {
            idx_b.push(i);
        }
    }
}

/// Advance sorted combination `comb` of length `k` over `0..n` in lexicographic order.
fn next_combination(comb: &mut [usize], n: usize) -> bool {
    let k = comb.len();
    for i in (0..k).rev() {
        if comb[i] < n - k + i {
            comb[i] += 1;
            for j in (i + 1)..k {
                comb[j] = comb[j - 1] + 1;
            }
            return true;
        }
    }
    false
}

/// Evaluate whether a permuted statistic `w_perm` is at least as extreme as `w_obs` under the
/// pre-specified [`AlternativeHypothesis`].
#[inline]
fn is_bm_perm_extreme(w_perm: f64, w_obs: f64, alternative: AlternativeHypothesis) -> bool {
    const EPS: f64 = 1e-12;
    match alternative {
        AlternativeHypothesis::TwoSided => w_perm.abs() + EPS >= w_obs.abs(),
        AlternativeHypothesis::Greater => w_perm + EPS >= w_obs,
        AlternativeHypothesis::Less => w_perm - EPS <= w_obs,
    }
}

#[inline]
fn is_cancelled(flag: Option<&AtomicBool>) -> bool {
    flag.is_some_and(|f| f.load(Ordering::Relaxed))
}

const fn legacy_two_tailed_to_alternative(two_tailed: bool) -> AlternativeHypothesis {
    if two_tailed { AlternativeHypothesis::TwoSided } else { AlternativeHypothesis::Greater }
}

/// Brunner–Munzel rank test for stochastic equality allowing unequal variances and distribution
/// shapes (Brunner & Munzel 2000), using the asymptotic Student-*t* approximation with
/// Satterthwaite degrees of freedom.
///
/// Tests `H_0: p = P(A < B) + 0.5 * P(A = B) = 0.5` without assuming equal group variances or
/// identical distribution shapes. Requires `n_a >= 2` and `n_b >= 2`. When `two_tailed` is `false`,
/// uses the fixed pre-specified upper-tail alternative [`AlternativeHypothesis::Greater`] (`H_1: p > 0.5`).
pub fn brunner_munzel(a: &[f64], b: &[f64], two_tailed: bool, confidence: ConfidenceLevel) -> Result<BrunnerMunzelResult, StatsError> {
    brunner_munzel_with_alternative(a, b, legacy_two_tailed_to_alternative(two_tailed), confidence, BrunnerMunzelPMethod::AsymptoticT)
}

/// Brunner–Munzel rank test with explicit [`BrunnerMunzelPMethod`] selecting either the
/// asymptotic Student-*t* approximation (Brunner & Munzel 2000) or the studentized permutation
/// test of Neubert & Brunner (2007).
///
/// When `two_tailed` is `false`, evaluates the invariant upper-tail one-sided alternative
/// [`AlternativeHypothesis::Greater`]; use [`brunner_munzel_with_alternative`] or
/// [`brunner_munzel_with_options`] to choose [`AlternativeHypothesis::Less`] explicitly.
pub fn brunner_munzel_with_method(
    a: &[f64],
    b: &[f64],
    two_tailed: bool,
    confidence: ConfidenceLevel,
    p_method: BrunnerMunzelPMethod,
) -> Result<BrunnerMunzelResult, StatsError> {
    brunner_munzel_with_alternative(a, b, legacy_two_tailed_to_alternative(two_tailed), confidence, p_method)
}

/// Brunner–Munzel rank test with an explicit pre-specified [`AlternativeHypothesis`] and
/// [`BrunnerMunzelPMethod`].
pub fn brunner_munzel_with_alternative(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
    p_method: BrunnerMunzelPMethod,
) -> Result<BrunnerMunzelResult, StatsError> {
    match brunner_munzel_with_options(a, b, alternative, confidence, p_method, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(err)) => Err(err),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "brunner_munzel_cancelled" }),
    }
}

/// Brunner–Munzel rank test with an explicit pre-specified [`AlternativeHypothesis`],
/// [`BrunnerMunzelPMethod`], combined permutation work-budget enforcement, and cooperative
/// cancellation checked at bounded intervals inside both exact and Monte Carlo permutation loops.
///
/// When [`BrunnerMunzelPMethod::StudentizedPermutation`] is selected, exact combination
/// enumeration over all `C(n_a + n_b, n_a)` splits is used whenever `C(n_a + n_b, n_a) <=
/// n_permutations`; otherwise `n_permutations` (bounded to `100..=100_000`, with combined work
/// `n_total * evaluations <= BRUNNER_MUNZEL_MAX_PERMUTATION_WORK`) seeded Monte Carlo splits are
/// drawn via [`DeterministicRng`] and evaluated with the Phipson & Smyth (2010)
/// `(count + 1) / (B + 1)` estimator.
pub fn brunner_munzel_with_options(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
    p_method: BrunnerMunzelPMethod,
    cancelled: Option<&AtomicBool>,
) -> Result<BrunnerMunzelResult, CancellableStatsError> {
    if is_cancelled(cancelled) {
        return Err(CancellableStatsError::Cancelled);
    }
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    let na = a.len();
    let nb = b.len();
    if na < 2 || nb < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Brunner-Munzel group", required: 2, actual: na.min(nb) }.into());
    }
    let n = na + nb;
    let exact_total = match p_method {
        BrunnerMunzelPMethod::AsymptoticT => None,
        BrunnerMunzelPMethod::StudentizedPermutation { n_permutations, .. } => {
            if !(BRUNNER_MUNZEL_MIN_PERMUTATIONS..=BRUNNER_MUNZEL_MAX_PERMUTATIONS).contains(&n_permutations) {
                return Err(StatsError::InvalidParameter { name: "permutation_count", value: f64::from(n_permutations) }.into());
            }
            let exact = binom_u64_le(n, na, u64::from(n_permutations));
            let planned_evals = exact.unwrap_or_else(|| u64::from(n_permutations));
            let work = (n as u64).saturating_mul(planned_evals);
            if work > BRUNNER_MUNZEL_MAX_PERMUTATION_WORK {
                return Err(StatsError::InvalidParameter { name: "permutation_work_budget", value: work as f64 }.into());
            }
            exact
        }
    };

    let sa = sorted_finite(a);
    let sb = sorted_finite(b);
    let median_a = quantile_type6_sorted(&sa, 0.5).or_else(|| sa.first().copied()).ok_or(StatsError::EmptyInput)?;
    let median_b = quantile_type6_sorted(&sb, 0.5).or_else(|| sb.first().copied()).ok_or(StatsError::EmptyInput)?;

    // Build sorted combined array tagging each entry with its original group (true = A, false = B).
    let mut tagged: Vec<(f64, bool)> = Vec::with_capacity(n);
    for &v in a {
        tagged.push((v, true));
    }
    for &v in b {
        tagged.push((v, false));
    }
    tagged.sort_by(|x, y| x.0.total_cmp(&y.0));

    let z_sorted: Vec<f64> = tagged.iter().map(|&(v, _)| v).collect();
    let mut r_combined = vec![0.0_f64; n];
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && z_sorted[j] == z_sorted[i] {
            j += 1;
        }
        let mid_rank = 0.5 * ((i + 1 + j) as f64);
        for r in r_combined.iter_mut().take(j).skip(i) {
            *r = mid_rank;
        }
        i = j;
    }

    let mut obs_idx_a = Vec::with_capacity(na);
    let mut obs_idx_b = Vec::with_capacity(nb);
    for (idx, &(_, is_a)) in tagged.iter().enumerate() {
        if is_a {
            obs_idx_a.push(idx);
        } else {
            obs_idx_b.push(idx);
        }
    }

    let mut buf_a = vec![0.0_f64; na];
    let mut buf_b = vec![0.0_f64; nb];
    let core = bm_core_from_sorted_split(&z_sorted, &r_combined, &obs_idx_a, &obs_idx_b, &mut buf_a, &mut buf_b);

    let (asymptotic_p_value, relative_effect_ci) = if core.all_tied {
        (1.0, (0.5, 0.5))
    } else {
        let p_asym = match alternative {
            AlternativeHypothesis::TwoSided => student_t_two_sided_p(core.statistic, core.df)?,
            AlternativeHypothesis::Greater => student_t_sf(core.statistic, core.df)?,
            AlternativeHypothesis::Less => student_t_cdf(core.statistic, core.df)?,
        };
        let t_crit = student_t_two_sided_isf(confidence.alpha(), core.df)?;
        let half_w = t_crit * core.se_p_hat;
        let lo = (core.relative_effect - half_w).clamp_or_lo(0.0, 1.0);
        let hi = (core.relative_effect + half_w).clamp_or_lo(0.0, 1.0);
        (p_asym.clamp_or_lo(0.0, 1.0), (lo, hi))
    };

    let (p_value, permutation_p_value, exact_permutation_used, permutations_evaluated, permutation_seed) = match p_method {
        BrunnerMunzelPMethod::AsymptoticT => (asymptotic_p_value, None, false, None, None),
        BrunnerMunzelPMethod::StudentizedPermutation { n_permutations, seed } => {
            if core.all_tied {
                let (exact_flag, eval_n, used_seed) = match exact_total {
                    Some(total) => (true, total, None),
                    None => (false, u64::from(n_permutations), Some(seed)),
                };
                (1.0, Some(1.0), exact_flag, Some(eval_n), used_seed)
            } else if let Some(total_combos) = exact_total {
                let mut comb: Vec<usize> = (0..na).collect();
                let mut comp: Vec<usize> = Vec::with_capacity(nb);
                let mut extreme: u64 = 0;
                let mut iter: u64 = 0;
                loop {
                    if iter.is_multiple_of(BRUNNER_MUNZEL_CANCEL_CHECK_INTERVAL) && is_cancelled(cancelled) {
                        return Err(CancellableStatsError::Cancelled);
                    }
                    iter += 1;
                    fill_complement(n, &comb, &mut comp);
                    let perm_core = bm_core_from_sorted_split(&z_sorted, &r_combined, &comb, &comp, &mut buf_a, &mut buf_b);
                    if is_bm_perm_extreme(perm_core.statistic, core.statistic, alternative) {
                        extreme += 1;
                    }
                    if !next_combination(&mut comb, n) {
                        break;
                    }
                }
                let p_perm = ((extreme as f64) / (total_combos as f64)).clamp_or_lo(0.0, 1.0);
                (p_perm, Some(p_perm), true, Some(total_combos), None)
            } else {
                let mut rng = DeterministicRng::from_seed(seed);
                let mut order: Vec<usize> = (0..n).collect();
                let mut in_a = vec![false; n];
                let mut idx_a = Vec::with_capacity(na);
                let mut idx_b = Vec::with_capacity(nb);
                let mut extreme: u64 = 0;
                for iter in 0..u64::from(n_permutations) {
                    if iter.is_multiple_of(BRUNNER_MUNZEL_CANCEL_CHECK_INTERVAL) && is_cancelled(cancelled) {
                        return Err(CancellableStatsError::Cancelled);
                    }
                    rng.shuffle(&mut order);
                    in_a.fill(false);
                    for &pos in order.iter().take(na) {
                        in_a[pos] = true;
                    }
                    idx_a.clear();
                    idx_b.clear();
                    for (pos, &flag) in in_a.iter().enumerate() {
                        if flag {
                            idx_a.push(pos);
                        } else {
                            idx_b.push(pos);
                        }
                    }
                    let perm_core = bm_core_from_sorted_split(&z_sorted, &r_combined, &idx_a, &idx_b, &mut buf_a, &mut buf_b);
                    if is_bm_perm_extreme(perm_core.statistic, core.statistic, alternative) {
                        extreme += 1;
                    }
                }
                let p_perm = (((extreme + 1) as f64) / ((u64::from(n_permutations) + 1) as f64)).clamp_or_lo(0.0, 1.0);
                (p_perm, Some(p_perm), false, Some(u64::from(n_permutations)), Some(seed))
            }
        }
    };

    Ok(BrunnerMunzelResult {
        n_a: na,
        n_b: nb,
        median_a,
        median_b,
        relative_effect: core.relative_effect,
        s1_sq: core.s1_sq,
        s2_sq: core.s2_sq,
        se_p_hat: core.se_p_hat,
        statistic: core.statistic,
        df: core.df,
        p_value,
        asymptotic_p_value,
        permutation_p_value,
        exact_permutation_used,
        permutations_evaluated,
        permutation_seed,
        two_tailed: matches!(alternative, AlternativeHypothesis::TwoSided),
        alternative,
        relative_effect_ci,
        all_tied: core.all_tied,
        complete_separation_adjusted: core.complete_separation_adjusted,
    })
}

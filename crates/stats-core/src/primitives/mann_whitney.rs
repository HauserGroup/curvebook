//! Pure Mann–Whitney *U* rank-sum *p*-value primitives (exact DP for untied and tied samples,
//! plus tie- and continuity-corrected normal approximation).
//!
//! # References
//!
//! - Wilcoxon, F. (1945). Individual comparisons by ranking methods. *Biometrics Bulletin*, 1(6),
//!   80–83. `doi:10.2307/3001968`.
//! - Mann, H. B., & Whitney, D. R. (1947). On a test of whether one of two random variables is
//!   stochastically larger than the other. *Annals of Mathematical Statistics*, 18(1), 50–60.
//!   `doi:10.1214/aoms/1177730491`.
//! - Streitberg, B., & Röhmel, J. (1986). Exact distributions for permutation and rank tests:
//!   An introduction to some recently published algorithms. *Statistical Software Newsletter*,
//!   12(1), 10–17.
//! - Hollander, M., Wolfe, D. A., & Chicken, E. (2014). *Nonparametric Statistical Methods*
//!   (3rd ed.). Wiley. Ch. 4.

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_math::SafeClamp;
use curvebook_math::dist::norm_sf;
use curvebook_math::sum::NeumaierSum;

use crate::common::{
    EXACT_TWO_GROUP_RANK_MAX_CELLS, EXACT_TWO_GROUP_RANK_MAX_N, binom_f64, exact_two_group_rank_sum_p, rank_with_ties, validate_finite_slice,
};
use crate::error::StatsError;

/// Core Mann–Whitney *U* rank-sum statistics and *p*-value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MannWhitneyRankP {
    /// Mann–Whitney *U* count of `(a > b)` pairs (with 0.5 for ties) for group A.
    pub u_a: f64,
    /// Complementary Mann–Whitney *U* count `n_a * n_b - u_a` for group B.
    pub u_b: f64,
    /// *P* value under the requested [`AlternativeHypothesis`].
    pub p_value: f64,
    /// `true` when the exact combinatorial DP distribution was used; `false` for normal approximation.
    pub exact_p_used: bool,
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
            if u_tail.saturating_mul(2) > max_u { (max_u - u_tail - 1, true, false) } else { (u_tail, false, false) }
        }
        AlternativeHypothesis::Less => {
            let u_tail = u_a.min(max_u);
            if u_tail >= max_u {
                return Some(1.0);
            }
            if u_tail.saturating_mul(2) > max_u { (max_u - u_tail - 1, true, false) } else { (u_tail, false, false) }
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

/// Compute Mann–Whitney *U* statistics (`u_a`, `u_b`) and *p*-value under `alternative`.
///
/// When `use_exact_auto` is `true`, uses exact combinatorial DP (Mann & Whitney 1947; Streitberg &
/// Röhmel 1986) within the bounded DP budget (`n_a + n_b <= 250` and `<= 4_000_000` cells) and
/// falls back to the tie- and continuity-corrected normal approximation (Hollander, Wolfe & Chicken
/// 2014, ch. 4) above that budget.
pub fn mann_whitney_rank_p(a: &[f64], b: &[f64], alternative: AlternativeHypothesis, use_exact_auto: bool) -> Result<MannWhitneyRankP, StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    let na = a.len();
    let nb = b.len();
    let mut combined = Vec::with_capacity(na + nb);
    combined.extend_from_slice(a);
    combined.extend_from_slice(b);
    let ranked = rank_with_ties(&combined)?;
    let r1: f64 = ranked.ranks.iter().take(na).sum();
    let naf = na as f64;
    let nbf = nb as f64;
    let u_a = r1 - 0.5 * naf * (naf + 1.0);
    let u_b = naf * nbf - u_a;

    let exact_opt = if use_exact_auto {
        if ranked.tie_counts.is_empty() {
            mann_whitney_exact_untied_p(na, nb, u_a.round() as usize, alternative)
        } else {
            mann_whitney_exact_ties_p(&ranked.ranks, na, alternative)
        }
    } else {
        None
    };
    let (p_value, exact_p_used) = match exact_opt {
        Some(p) => (p, true),
        None => (mann_whitney_asymptotic_p(na, nb, u_a, &ranked.tie_counts, ranked.tie_sum_t3_minus_t, alternative), false),
    };
    Ok(MannWhitneyRankP { u_a, u_b, p_value, exact_p_used })
}

/// Evaluate the two-sided Mann–Whitney *U* *p*-value (`(p_value, exact_p_used)`) comparing `a` and `b`.
pub fn mann_whitney_two_sided_p(a: &[f64], b: &[f64]) -> Result<(f64, bool), StatsError> {
    let res = mann_whitney_rank_p(a, b, AlternativeHypothesis::TwoSided, true)?;
    Ok((res.p_value, res.exact_p_used))
}

#[cfg(test)]
mod tests {
    use super::mann_whitney_two_sided_p;

    #[test]
    fn mann_whitney_two_sided_p_matches_exact_combinatorial_separation_and_ties() {
        // oracle: analytical combinatorial identity P(U=0 or U=25) = 2 / C(10, 5) = 2 / 252
        let (p_sep, exact_sep) = mann_whitney_two_sided_p(&[1.0, 2.0, 3.0, 4.0, 5.0], &[6.0, 7.0, 8.0, 9.0, 10.0]).expect("valid separated");
        assert!(exact_sep);
        assert!((p_sep - 2.0 / 252.0).abs() < 1e-12);

        // oracle: analytical symmetry when all observations are tied
        let (p_tied, exact_tied) = mann_whitney_two_sided_p(&[4.0, 4.0, 4.0], &[4.0, 4.0, 4.0]).expect("valid all-tied");
        assert!(exact_tied);
        assert!((p_tied - 1.0).abs() < 1e-12);
    }
}

//! Raw P-value familywise error-rate (FWER) and false discovery rate (FDR) adjustment routines.
//!
//! # References
//!
//! - Benjamini, Y., & Hochberg, Y. (1995). Controlling the false discovery rate: a practical and
//!   powerful approach to multiple testing. *Journal of the Royal Statistical Society, Series B*,
//!   57(1), 289-300.
//! - Benjamini, Y., Krieger, A. M., & Yekutieli, D. (2006). Adaptive linear step-up procedures that
//!   control the false discovery rate. *Biometrika*, 93(3), 491-507.
//! - Benjamini, Y., & Yekutieli, D. (2001). The control of the false discovery rate in multiple
//!   testing under dependency. *Annals of Statistics*, 29(4), 1165-1188.
//! - Dunn, O. J. (1961). Multiple comparisons among means. *Journal of the American Statistical
//!   Association*, 56(293), 52-64.
//! - Hochberg, Y. (1988). A sharper Bonferroni procedure for multiple tests of significance.
//!   *Biometrika*, 75(4), 800-803. doi:10.2307/2336325.
//! - Holm, S. (1979). A simple sequentially rejective multiple test procedure. *Scandinavian Journal
//!   of Statistics*, 6(2), 65-70.
//! - Hommel, G. (1988). A stagewise rejective multiple test procedure based on a modified Bonferroni
//!   test. *Biometrika*, 75(2), 383-386. doi:10.2307/2336190.
//! - Meijer, R. J., Krebs, T. J. P., & Goeman, J. J. (2019). Hommel's procedure in linear time.
//!   *Biometrical Journal*, 61(3), 735-747. doi:10.1002/bimj.201700316.
//! - Sarkar, S. K., & Chang, C. K. (1997). The Simes method for multiple hypothesis testing with
//!   positively dependent test statistics. *Journal of the American Statistical Association*,
//!   92(440), 1601-1608. doi:10.2307/2965431.
//! - Šidák, Z. (1967). Rectangular confidence regions for the means of multivariate normal
//!   distributions. *Journal of the American Statistical Association*, 62(318), 626-633.
//! - Wright, S. P. (1992). Adjusted P-values for simultaneous inference. *Biometrics*, 48(4),
//!   1005-1013. doi:10.2307/2532694.

use curvebook_math::SafeClamp;

use super::types::MultiplicityProcedure;
use crate::error::StatsError;

// ============================================================================
// Standalone P-Value & FDR Adjustment Functions
// ============================================================================

/// Partition `raw_p` so non-finite entries (`NaN`, `±Inf`) remain `NaN` in the output without
/// corrupting the family size `m`, rank order, or step-down/step-up running extrema of valid
/// finite *p*-values.
fn with_finite_pvalues(raw_p: &[f64], f: impl FnOnce(&[f64]) -> Vec<f64>) -> Vec<f64> {
    if raw_p.iter().all(|p| p.is_finite()) {
        return f(raw_p);
    }
    let mut valid_indices = Vec::with_capacity(raw_p.len());
    let mut valid_p = Vec::with_capacity(raw_p.len());
    for (idx, &p) in raw_p.iter().enumerate() {
        if p.is_finite() {
            valid_indices.push(idx);
            valid_p.push(p);
        }
    }
    let mut out = vec![f64::NAN; raw_p.len()];
    if !valid_p.is_empty() {
        let adj = f(&valid_p);
        for (&orig_idx, val) in valid_indices.iter().zip(adj) {
            if let Some(slot) = out.get_mut(orig_idx) {
                *slot = val;
            }
        }
    }
    out
}

/// Adjust a slice of raw *p*-values using Bonferroni (`min(1, m * p)`), the Bonferroni-inequality
/// procedure of Dunn (1961). Non-finite entries (`NaN`, `±Inf`) remain `NaN` and are excluded from `m`.
#[must_use]
pub fn adjust_bonferroni(raw_p: &[f64]) -> Vec<f64> {
    with_finite_pvalues(raw_p, |vals| {
        let m = vals.len() as f64;
        vals.iter().map(|&p| (p.clamp_or_lo(0.0, 1.0) * m).min(1.0)).collect()
    })
}

/// Adjust a slice of raw *p*-values using Šídák (`1 - (1 - p)^m`, cancellation-free); Šidák (1967).
/// Non-finite entries (`NaN`, `±Inf`) remain `NaN` and are excluded from `m`.
#[must_use]
pub fn adjust_sidak(raw_p: &[f64]) -> Vec<f64> {
    with_finite_pvalues(raw_p, |vals| {
        let m = vals.len() as f64;
        vals.iter().map(|&p| sidak_single(p, m)).collect()
    })
}

#[inline]
pub(super) fn sidak_single(p: f64, m: f64) -> f64 {
    if !p.is_finite() || !m.is_finite() || m <= 0.0 {
        return f64::NAN;
    }
    let pc = p.clamp_or_lo(0.0, 1.0);
    if pc >= 1.0 {
        return 1.0;
    }
    if pc <= 0.0 {
        return 0.0;
    }
    (-(m * (-pc).ln_1p()).exp_m1()).clamp_or_lo(pc, 1.0)
}

/// Step-down Holm–Bonferroni adjusted *p*-values (monotone and `>= raw_p`); Holm (1979).
///
/// Sorted ascending, `p_(i)` is multiplied by `m - i + 1` and a running maximum enforces
/// step-down monotonicity. Non-finite entries (`NaN`, `±Inf`) remain `NaN` and are excluded from `m`.
#[must_use]
pub fn adjust_holm_bonferroni(raw_p: &[f64]) -> Vec<f64> {
    with_finite_pvalues(raw_p, |vals| step_down_adjust_finite(vals, false))
}

/// Step-down Holm–Šídák adjusted *p*-values (monotone and `>= raw_p`).
///
/// Holm's (1979) step-down scheme with the Šidák (1967) multiplier `1 - (1 - p_(i))^(m - i + 1)`
/// in place of the Bonferroni one (Holland & Copenhaver 1987), with a running maximum.
/// Non-finite entries (`NaN`, `±Inf`) remain `NaN` and are excluded from `m`.
#[must_use]
pub fn adjust_holm_sidak(raw_p: &[f64]) -> Vec<f64> {
    with_finite_pvalues(raw_p, |vals| step_down_adjust_finite(vals, true))
}

fn step_down_adjust_finite(raw_p: &[f64], sidak: bool) -> Vec<f64> {
    let m = raw_p.len();
    if m == 0 {
        return Vec::new();
    }
    let mut order: Vec<(usize, f64)> = raw_p.iter().copied().enumerate().map(|(i, p)| (i, p.clamp_or_lo(0.0, 1.0))).collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1));

    let mut out = vec![0.0_f64; m];
    let mut running_max = 0.0_f64;
    for (rank, &(orig_idx, p)) in order.iter().enumerate() {
        let mult = (m - rank) as f64;
        let cand = if sidak { sidak_single(p, mult) } else { (p * mult).min(1.0) };
        running_max = running_max.max(cand).max(p).min(1.0);
        out[orig_idx] = running_max;
    }
    out
}

/// Step-up Hochberg adjusted *p*-values (monotone, `>= raw_p`, and `<= Holm`); Hochberg (1988);
/// Wright (1992).
///
/// Sorted ascending, `p_adj_(i) = min(1, min_{j >= i} (m - j + 1) * p_(j))` (running minimum
/// from the largest *p*-value down). Controls FWER under independent or positively dependent
/// tests (Sarkar & Chang 1997; Sarkar 1998); use [`adjust_holm_bonferroni`] under arbitrary
/// dependence. Non-finite entries (`NaN`, `±Inf`) remain `NaN` and are excluded from `m`.
#[must_use]
pub fn adjust_hochberg(raw_p: &[f64]) -> Vec<f64> {
    with_finite_pvalues(raw_p, hochberg_adjust_finite)
}

fn hochberg_adjust_finite(raw_p: &[f64]) -> Vec<f64> {
    let m = raw_p.len();
    if m == 0 {
        return Vec::new();
    }
    let mut order: Vec<(usize, f64)> = raw_p.iter().copied().enumerate().map(|(i, p)| (i, p.clamp_or_lo(0.0, 1.0))).collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1));

    let mut out = vec![1.0_f64; m];
    let mut running_min = 1.0_f64;
    for (rank, &(orig_idx, p)) in order.iter().enumerate().rev() {
        let mult = (m - rank) as f64;
        let cand = (p * mult).min(1.0);
        running_min = running_min.min(cand);
        if let Some(slot) = out.get_mut(orig_idx) {
            *slot = running_min.max(p).min(1.0);
        }
    }
    out
}

/// Closed-testing Hommel adjusted *p*-values based on Simes' intersection test (monotone,
/// `>= raw_p`, and `<= Hochberg <= Holm`); Hommel (1988); Wright (1992).
///
/// For sorted ascending `p_(1) <= ... <= p_(m)`, the adjusted *p*-value for hypothesis `r` is
/// the maximum Simes *p*-value over all index subsets `I` containing `r`. For subset size
/// `j in 1..=m`, the maximizing subset containing `r` is `{m - j + 1, ..., m}` when
/// `r >= m - j + 1` (yielding `c_j = min_{1 <= k <= j} j * p_(m - j + k) / k`) and
/// `{r} U {m - j + 2, ..., m}` when `r < m - j + 1` (yielding `min(j * p_(r), d_j)` where
/// `d_j = min_{2 <= k <= j} j * p_(m - j + k) / k`). Evaluated in `O(m)` time after sorting via
/// the lower-convex-hull algorithm of Meijer, Krebs & Goeman (2019). Controls FWER under
/// independent or positively dependent tests (Sarkar & Chang 1997; Sarkar 1998); use
/// [`adjust_holm_bonferroni`] under arbitrary dependence. Non-finite entries (`NaN`, `±Inf`)
/// remain `NaN` and are excluded from `m`.
#[must_use]
pub fn adjust_hommel(raw_p: &[f64]) -> Vec<f64> {
    with_finite_pvalues(raw_p, hommel_adjust_finite)
}

/// Linear-time (post-sort) Hommel adjustment (Meijer, Krebs & Goeman 2019).
///
/// Phase 1 computes `d_j = min_{2 <= k <= j} j * p_(m - j + k) / k` and `c_j = min(j * p_(m - j), d_j)`
/// for `j = 2..=m` in `O(m)` time by maintaining the lower convex hull of `(idx, p_idx)` from right
/// to left and advancing the minimum-slope tangent pointer monotonically leftward.
/// Phase 2 computes `max_{1 <= j <= m - r} min(j * p_r, d_j)` for all `r` in `O(m)` time using a
/// monotone decreasing stack of `(j, d_j)` pairs and a monotone crossover pointer as `p_r` decreases.
pub(super) fn hommel_adjust_finite(raw_p: &[f64]) -> Vec<f64> {
    let m = raw_p.len();
    if m == 0 {
        return Vec::new();
    }
    let mut order: Vec<(usize, f64)> = raw_p.iter().copied().enumerate().map(|(i, p)| (i, p.clamp_or_lo(0.0, 1.0))).collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1));

    // Phase 1: lower convex hull for `d_j` and `c_by_start[m - j]`.
    let mut d_by_j = vec![f64::INFINITY; m + 1];
    let mut c_by_start = vec![0.0_f64; m];
    if let Some(&(_, p_last)) = order.last()
        && let Some(slot) = c_by_start.last_mut()
    {
        *slot = p_last;
    }

    let mut hull: Vec<usize> = Vec::with_capacity(m);
    let mut head = 0_usize;
    for (j, d_slot) in d_by_j.iter_mut().enumerate().skip(2) {
        let start = m - j;
        let new_idx = start + 1;
        let p_new = order[new_idx].1;
        // Pop points lying on or above the segment from `(new_idx, p_new)` to `(prev, p_prev)`.
        while hull.len() >= head + 2 {
            let mid = hull[hull.len() - 1];
            let prev = hull[hull.len() - 2];
            let p_mid = order[mid].1;
            let p_prev = order[prev].1;
            let lhs = (p_mid - p_new) * ((prev - new_idx) as f64);
            let rhs = (p_prev - p_new) * ((mid - new_idx) as f64);
            if lhs >= rhs {
                hull.pop();
            } else {
                break;
            }
        }
        hull.push(new_idx);

        // Advance tangent pointer `head` leftward while the next hull point has <= slope from `(start - 1, 0)`.
        while head + 1 < hull.len() {
            let h0 = hull[head];
            let h1 = hull[head + 1];
            let s0 = order[h0].1 / ((h0 - start + 1) as f64);
            let s1 = order[h1].1 / ((h1 - start + 1) as f64);
            if s1 <= s0 {
                head += 1;
            } else {
                break;
            }
        }

        let best = hull[head];
        let jf = j as f64;
        let d_j = jf * order[best].1 / ((best - start + 1) as f64);
        *d_slot = d_j;
        c_by_start[start] = (jf * order[start].1).min(d_j);
    }

    // Phase 2: for `r` from `m - 1` down to `0` (`J = m - r` from `1` up to `m`),
    // maintain stack of `(j, d_j)` with strictly increasing `j` and strictly decreasing `d_j`.
    let mut sorted_adj = vec![0.0_f64; m];
    let mut stack: Vec<(usize, f64)> = Vec::with_capacity(m);
    stack.push((1_usize, f64::INFINITY));
    let mut u_ptr = 0_usize;

    for r in (0..m).rev() {
        let j_cur = m - r;
        if j_cur >= 2 {
            let d_cur = d_by_j[j_cur];
            while let Some(&(_, d_top)) = stack.last() {
                if d_top <= d_cur {
                    stack.pop();
                } else {
                    break;
                }
            }
            stack.push((j_cur, d_cur));
            if u_ptr >= stack.len() {
                u_ptr = stack.len().saturating_sub(1);
            }
        }
        let pr = order[r].1;
        while u_ptr + 1 < stack.len() {
            let (j_next, d_next) = stack[u_ptr + 1];
            if (j_next as f64) * pr <= d_next {
                u_ptr += 1;
            } else {
                break;
            }
        }
        let mut best = (stack[u_ptr].0 as f64) * pr;
        if let Some(&(_, d_next)) = stack.get(u_ptr + 1) {
            best = best.max(d_next);
        }
        sorted_adj[r] = best;
    }

    let mut prefix_max_c = 0.0_f64;
    for (r, adj_r) in sorted_adj.iter_mut().enumerate() {
        prefix_max_c = prefix_max_c.max(c_by_start[r]);
        *adj_r = (*adj_r).max(prefix_max_c).clamp_or_lo(0.0, 1.0);
    }

    let mut out = vec![0.0_f64; m];
    for (&(orig_idx, _), adj) in order.iter().zip(sorted_adj) {
        if let Some(slot) = out.get_mut(orig_idx) {
            *slot = adj;
        }
    }
    out
}

/// Dependence-assumption note for Hochberg (1988) and Hommel (1988) step-up FWER procedures
/// (Sarkar & Chang 1997; Sarkar 1998), directing users to Holm or Benjamini–Yekutieli otherwise.
#[must_use]
pub const fn positive_dependence_note(procedure: MultiplicityProcedure) -> Option<&'static str> {
    match procedure {
        MultiplicityProcedure::Hochberg => Some(
            "Hochberg's step-up FWER procedure assumes independent or positively dependent tests (Sarkar & Chang 1997; Sarkar 1998); use Holm–Bonferroni (FWER) or Benjamini–Yekutieli (FDR) under arbitrary or negative dependence.",
        ),
        MultiplicityProcedure::Hommel => Some(
            "Hommel's closed-testing FWER procedure assumes independent or positively dependent tests (Sarkar & Chang 1997; Sarkar 1998); use Holm–Bonferroni (FWER) or Benjamini–Yekutieli (FDR) under arbitrary or negative dependence.",
        ),
        _ => None,
    }
}

/// Benjamini–Hochberg (BH) step-up FDR *q*-values (monotone and `>= raw_p`); Benjamini & Hochberg (1995).
///
/// `q_(i) = min_{j >= i} min(1, m * p_(j) / j)` (running minimum from the largest *p*-value down).
/// Non-finite entries (`NaN`, `±Inf`) remain `NaN` and are excluded from `m`.
#[must_use]
pub fn adjust_benjamini_hochberg(raw_p: &[f64]) -> Vec<f64> {
    with_finite_pvalues(raw_p, |vals| step_up_fdr_finite(vals, 1.0))
}

/// Benjamini–Yekutieli (BY) step-up FDR *q*-values under arbitrary dependency (`c(m) = H_m`);
/// Benjamini & Yekutieli (2001): the BH step-up run with `m` replaced by `m * sum_{i<=m} 1/i`.
/// Non-finite entries (`NaN`, `±Inf`) remain `NaN` and are excluded from `m`.
#[must_use]
pub fn adjust_benjamini_yekutieli(raw_p: &[f64]) -> Vec<f64> {
    with_finite_pvalues(raw_p, |vals| {
        let m = vals.len();
        let harmonic: f64 = (1..=m).map(|i| 1.0 / (i as f64)).sum();
        step_up_fdr_finite(vals, harmonic.max(1.0))
    })
}

fn step_up_fdr_finite(raw_p: &[f64], multiplier: f64) -> Vec<f64> {
    let m = raw_p.len();
    if m == 0 {
        return Vec::new();
    }
    let mf = m as f64;
    let mut order: Vec<(usize, f64)> = raw_p.iter().copied().enumerate().map(|(i, p)| (i, p.clamp_or_lo(0.0, 1.0))).collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1));

    let mut out = vec![1.0_f64; m];
    let mut running_min = 1.0_f64;
    for (rank, &(orig_idx, p)) in order.iter().enumerate().rev() {
        let cand = (p * mf * multiplier / ((rank + 1) as f64)).min(1.0);
        running_min = running_min.min(cand);
        out[orig_idx] = running_min.max(p).min(1.0);
    }
    out
}

/// Two-stage linear step-up Benjamini–Krieger–Yekutieli (2006) FDR *q*-values evaluated at target `fdr_q`.
/// Discoveries satisfy `q_i <= fdr_q` iff rejected by the two-stage BKY procedure at `fdr_q`.
///
/// Follows the two-stage linear step-up procedure of Benjamini, Krieger & Yekutieli (2006): stage 1
/// runs BH at `q' = q / (1 + q)` giving `r1` rejections; if `r1 = 0` nothing is rejected and if
/// `r1 = m` everything is; otherwise `m0_hat = m - r1` and stage 2 runs the linear step-up with
/// thresholds `i * q' / m0_hat`. The returned values depend on `fdr_q` (via `q'` and `m0_hat`), so
/// they are threshold-specific decision values rather than `q`-independent *q*-values.
/// Any finite `fdr_q` strictly in `(0, 1)` is used directly without floor clamping; non-finite or
/// out-of-range `fdr_q` yields `NaN` for every entry. Non-finite *p*-value entries (`NaN`, `±Inf`)
/// remain `NaN` and are excluded from `m`.
#[must_use]
pub fn adjust_two_stage_bky(raw_p: &[f64], fdr_q: f64) -> Vec<f64> {
    if raw_p.is_empty() {
        return Vec::new();
    }
    if !fdr_q.is_finite() || fdr_q <= 0.0 || fdr_q >= 1.0 {
        return vec![f64::NAN; raw_p.len()];
    }
    let q = fdr_q;
    with_finite_pvalues(raw_p, |vals| {
        let m = vals.len();
        let q_stage1 = q / (1.0 + q);
        let bh1 = step_up_fdr_finite(vals, 1.0);
        let r1 = bh1.iter().filter(|&&qv| qv <= q_stage1).count();
        if r1 == 0 || r1 == m {
            return bh1.into_iter().map(|qv| (qv * (1.0 + q)).clamp_or_lo(0.0, 1.0)).collect();
        }
        let m0_hat = (m - r1) as f64;
        let mut order: Vec<(usize, f64)> = vals.iter().copied().enumerate().map(|(i, p)| (i, p.clamp_or_lo(0.0, 1.0))).collect();
        order.sort_by(|a, b| a.1.total_cmp(&b.1));

        let mut out = vec![1.0_f64; m];
        let mut running_min = 1.0_f64;
        // BKY (2006) Definition 6 step-up threshold scaling m0_hat * (1 + q) / i may be < 1,
        // so adjusted Stage-2 decision values can be strictly below raw_p without losing FDR control.
        for (rank, &(orig_idx, p)) in order.iter().enumerate().rev() {
            let cand = (p * m0_hat * (1.0 + q) / ((rank + 1) as f64)).min(1.0);
            running_min = running_min.min(cand);
            out[orig_idx] = running_min.clamp_or_lo(0.0, 1.0);
        }
        out
    })
}

/// Apply a multiplicity procedure to a family of raw *p*-values (`None` / `FisherLsd` leave values
/// clamped unadjusted; `Bonferroni`, `Sidak`, `HolmBonferroni`, `Hochberg`, `Hommel`, `HolmSidak`,
/// `BenjaminiHochbergFdr`, `BenjaminiYekutieliFdr`, and `TwoStageBkyFdr` apply their respective
/// adjustments; ANOVA-only variants map conservatively to standalone FWER adjustments — `TamhaneT2`
/// to Šídák, and `TukeyKramer`, `NewmanKeuls`, `Dunnett`, `DunnettT3`, `GamesHowell`,
/// `DunnRankSum`, and `LinearTrend` to Bonferroni). Prefer [`try_adjust_p_values`] when ANOVA-only
/// variants should be rejected with [`StatsError::IncompatibleAnalysisSpec`].
#[must_use]
pub fn adjust_p_values(raw_p: &[f64], procedure: MultiplicityProcedure, threshold: f64) -> (Vec<f64>, bool) {
    match procedure {
        MultiplicityProcedure::None | MultiplicityProcedure::FisherLsd => {
            (with_finite_pvalues(raw_p, |vals| vals.iter().map(|p| p.clamp_or_lo(0.0, 1.0)).collect()), false)
        }
        MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::TukeyKramer
        | MultiplicityProcedure::NewmanKeuls
        | MultiplicityProcedure::Duncan
        | MultiplicityProcedure::Scheffe
        | MultiplicityProcedure::Dunnett { .. }
        | MultiplicityProcedure::DunnettT3
        | MultiplicityProcedure::GamesHowell
        | MultiplicityProcedure::DunnRankSum
        | MultiplicityProcedure::LinearTrend => (adjust_bonferroni(raw_p), false),
        MultiplicityProcedure::Sidak | MultiplicityProcedure::TamhaneT2 => (adjust_sidak(raw_p), false),
        MultiplicityProcedure::HolmBonferroni => (adjust_holm_bonferroni(raw_p), false),
        MultiplicityProcedure::Hochberg => (adjust_hochberg(raw_p), false),
        MultiplicityProcedure::Hommel => (adjust_hommel(raw_p), false),
        MultiplicityProcedure::HolmSidak => (adjust_holm_sidak(raw_p), false),
        MultiplicityProcedure::BenjaminiHochbergFdr => (adjust_benjamini_hochberg(raw_p), true),
        MultiplicityProcedure::BenjaminiYekutieliFdr => (adjust_benjamini_yekutieli(raw_p), true),
        MultiplicityProcedure::TwoStageBkyFdr => (adjust_two_stage_bky(raw_p, threshold), true),
    }
}

/// Validate that `procedure` is a raw *p*-value adjustment procedure (rejecting ANOVA-only
/// pairwise/post-hoc procedures that require group means, variance estimates, or rank sums).
///
/// # Errors
/// Returns [`StatsError::IncompatibleAnalysisSpec`] for `TukeyKramer`, `NewmanKeuls`, `Duncan`,
/// `Scheffe`, `Dunnett`, `DunnettT3`, `GamesHowell`, `DunnRankSum`, `LinearTrend`, and `TamhaneT2`.
pub fn validate_raw_p_procedure(procedure: MultiplicityProcedure) -> Result<(), StatsError> {
    match procedure {
        MultiplicityProcedure::TukeyKramer
        | MultiplicityProcedure::NewmanKeuls
        | MultiplicityProcedure::Duncan
        | MultiplicityProcedure::Scheffe
        | MultiplicityProcedure::Dunnett { .. }
        | MultiplicityProcedure::DunnettT3
        | MultiplicityProcedure::GamesHowell
        | MultiplicityProcedure::DunnRankSum
        | MultiplicityProcedure::LinearTrend
        | MultiplicityProcedure::TamhaneT2 => Err(StatsError::IncompatibleAnalysisSpec {
            expected: "raw p-value multiplicity procedure (None, Bonferroni, Sidak, HolmBonferroni, Hochberg, Hommel, HolmSidak, BenjaminiHochbergFdr, BenjaminiYekutieliFdr, or TwoStageBkyFdr)",
        }),
        MultiplicityProcedure::None
        | MultiplicityProcedure::FisherLsd
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => Ok(()),
    }
}

/// Fallibly adjust a family of raw *p*-values, rejecting ANOVA-only comparison procedures.
///
/// Rejects `TukeyKramer`, `NewmanKeuls`, `Duncan`, `Scheffe`, `Dunnett`, `DunnettT3`, `GamesHowell`,
/// `DunnRankSum`, `LinearTrend`, and `TamhaneT2` with [`StatsError::IncompatibleAnalysisSpec`]
/// because those procedures depend on group means, sample sizes, variance estimates, or rank sums
/// rather than a standalone family of *p*-values (Hsu 1996; Benjamini, Krieger & Yekutieli 2006).
pub fn try_adjust_p_values(raw_p: &[f64], procedure: MultiplicityProcedure, threshold: f64) -> Result<(Vec<f64>, bool), StatsError> {
    validate_raw_p_procedure(procedure)?;
    Ok(adjust_p_values(raw_p, procedure, threshold))
}

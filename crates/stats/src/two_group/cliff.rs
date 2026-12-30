//! Asymmetric variance-stabilized confidence interval for Cliff's dominance effect size.
//!
//! # References
//!
//! - Cliff, N. (1993). Dominance statistics: Ordinal analyses to answer ordinal questions.
//!   *Psychological Bulletin* 114(3):494–509. doi:10.1037/0033-2909.114.3.494
//! - Cliff, N. (1996). *Ordinal Methods for Behavioral Data Analysis*. Lawrence Erlbaum.
//! - Feng, D., & Cliff, N. (2004). Monte Carlo evaluation of ordinal *d* with improved confidence
//!   interval. *Journal of Modern Applied Statistical Methods* 3(2):322–332.
//!   doi:10.22237/jmasm/1099267560

use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::norm_two_sided_isf;
use curvebook_math::sum::NeumaierSum;

/// Asymmetric variance-stabilized confidence interval for Cliff's dominance statistic `delta`
/// (Cliff 1993, eq. 5; Cliff 1996, eq. 5.5–5.7; Feng & Cliff 2004, eq. 5–6).
///
/// Computes row/column dominance means in `O((n_a + n_b) log(n_a + n_b))` from sorted finite
/// slices `sa` and `sb`. Returns `None` when `n_a < 2`, `n_b < 2`, complete separation
/// (`|delta| >= 1`), or all observations are tied (`s_delta^2 == 0` or `sa ∪ sb` varies only by
/// floating-point rounding).
pub(super) fn cliffs_delta_ci_from_sorted(sa: &[f64], sb: &[f64], delta: f64, confidence: ConfidenceLevel) -> Option<(f64, f64)> {
    let na = sa.len();
    let nb = sb.len();
    if na < 2 || nb < 2 || !delta.is_finite() || delta.abs() >= 1.0 {
        return None;
    }
    let lo_all = sa[0].min(sb[0]);
    let hi_all = sa[na - 1].max(sb[nb - 1]);
    if lo_all.is_finite() && hi_all.is_finite() && (hi_all - lo_all) <= 16.0 * f64::EPSILON * lo_all.abs().max(hi_all.abs()) {
        return None;
    }
    let naf = na as f64;
    let nbf = nb as f64;
    let mut sum_di_sq = NeumaierSum::new();
    let mut sum_dij_sq = NeumaierSum::new();
    for &a in sa {
        let lt = sb.partition_point(|&b| b < a);
        let le = sb.partition_point(|&b| b <= a);
        let gt = nb - le;
        let d_i = ((lt as f64) - (gt as f64)) / nbf;
        let diff = d_i - delta;
        sum_di_sq.add(diff * diff);
        sum_dij_sq.add((lt + gt) as f64);
    }
    let mut sum_dj_sq = NeumaierSum::new();
    for &b in sb {
        let lt = sa.partition_point(|&a| a < b);
        let le = sa.partition_point(|&a| a <= b);
        let gt = na - le;
        let d_j = ((gt as f64) - (lt as f64)) / naf;
        let diff = d_j - delta;
        sum_dj_sq.add(diff * diff);
    }
    let s_di = sum_di_sq.total();
    let s_dj = sum_dj_sq.total();
    let s_dij_total = sum_dij_sq.total();
    if s_di <= 0.0 && s_dj <= 0.0 && s_dij_total <= 0.0 {
        return None;
    }
    let mn = naf * nbf;
    let s_dij = (s_dij_total - mn * delta * delta).max(0.0);
    let denom_var = mn * (naf - 1.0) * (nbf - 1.0);
    let one_m_d2 = (1.0 - delta) * (1.0 + delta);
    let raw_var = (nbf * nbf * s_di + naf * naf * s_dj - s_dij) / denom_var;
    let floor_var = one_m_d2 / (mn - 1.0);
    let var_d = if raw_var.is_finite() && raw_var > floor_var { raw_var } else { floor_var };
    if !var_d.is_finite() || var_d <= 0.0 {
        return None;
    }
    let z = norm_two_sided_isf(confidence.alpha()).ok()?;
    let zs = z * var_d.sqrt();
    let z2_s2 = zs * zs;
    let denom = one_m_d2 + z2_s2;
    if !denom.is_finite() || denom <= 0.0 {
        return None;
    }
    let center = delta * one_m_d2;
    let half = zs * (one_m_d2 * one_m_d2 + z2_s2).sqrt();
    let lo = ((center - half) / denom).clamp_or_lo(-1.0, 1.0);
    let hi = ((center + half) / denom).clamp_or_lo(-1.0, 1.0);
    (lo.is_finite() && hi.is_finite() && lo <= hi).then_some((lo, hi))
}

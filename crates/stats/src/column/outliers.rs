//! Outlier identification routines (Grubbs' ESD and ROUT).
//!
//! References:
//! - Grubbs, F. E. (1969). Procedures for detecting outlying observations in samples.
//!   *Technometrics*, 11(1), 1-21. `doi:10.1080/00401706.1969.10490657`.
//! - Rosner, B. (1983). Percentage points for a generalized ESD many-outlier procedure.
//!   *Technometrics*, 25(2), 165-172. `doi:10.1080/00401706.1983.10487848`.
//! - Motulsky, H. J., & Brown, R. E. (2006). Detecting outliers when fitting data with nonlinear
//!   regression – a new method based on robust nonlinear regression and the false discovery rate.
//!   *BMC Bioinformatics*, 7, 123. `doi:10.1186/1471-2105-7-123`.
//! - Benjamini, Y., & Hochberg, Y. (1995). Controlling the false discovery rate: A practical and
//!   powerful approach to multiple testing. *Journal of the Royal Statistical Society, Series B*,
//!   57(1), 289-300. `doi:10.1111/j.2517-6161.1995.tb02031.x`.

use curvebook_math::sum::{NeumaierSum, SummaryMoments};
use serde::{Deserialize, Serialize};

use crate::common::{quantile_type6_sorted, sorted_finite, validate_finite_slice};
use crate::error::StatsError;

// ============================================================================
// Outlier Detection (Grubbs & ROUT)
// ============================================================================

/// Flagged outlier record with original 0-based observation index.
/// Single outlier record flagged by Grubbs' ESD or column ROUT detection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutlierFlag {
    /// Zero-based index of the flagged observation in the input `values` slice.
    pub index: usize,
    /// Numeric value of the flagged observation.
    pub value: f64,
    /// Outlier test score (`G` for Grubbs' test; Student *t* ratio `|r_i| / RSDR` for ROUT).
    pub score: f64,
    /// Critical score threshold (`G_crit` for Grubbs) or raw two-sided *P* value (for ROUT).
    pub threshold_or_p: f64,
}

/// Output of Grubbs' ESD outlier test (Grubbs 1969).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GrubbsResult {
    /// Total number of finite input observations originally examined (`n >= 3`).
    pub n: usize,
    /// Two-sided significance threshold `alpha` in `(0, 1)` used to compute Grubbs critical values.
    pub alpha: f64,
    /// True for sequential iterative outlier removal; false for single-outlier detection.
    pub iterative: bool,
    /// Observations flagged as statistical outliers in detection order.
    pub outliers: Vec<OutlierFlag>,
    /// Remaining non-outlier observations preserving original relative order.
    pub cleaned_values: Vec<f64>,
}

/// Grubbs' extreme studentized deviate test (`n >= 3`, single or iterative two-sided).
///
/// Grubbs (1969) statistic `G = max |x_i - mean| / s` against the two-sided critical value
/// `((n - 1) / sqrt(n)) sqrt(t^2 / (n - 2 + t^2))`, `t = t_{alpha/(2n), n-2}`. Iterative mode removes
/// the flagged value and repeats on the reduced sample until a test is not significant; it is the
/// sequential Grubbs procedure, not Rosner's (1983) generalized ESD.
pub fn grubbs_outliers(values: &[f64], alpha: f64, iterative: bool) -> Result<GrubbsResult, StatsError> {
    validate_finite_slice(values)?;
    if !alpha.is_finite() || alpha <= 0.0 || alpha >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "alpha", value: alpha });
    }
    if values.len() < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "Grubbs outlier test", required: 3, actual: values.len() });
    }
    let mut active: Vec<(usize, f64)> = values.iter().copied().enumerate().collect();
    let mut outliers = Vec::new();

    loop {
        let n = active.len();
        if n < 3 {
            break;
        }
        let slice: Vec<f64> = active.iter().map(|&(_, v)| v).collect();
        let moments = SummaryMoments::from_slice(&slice)?;
        let sd = moments.sample_sd()?;
        if sd == 0.0 {
            break;
        }
        let mut max_pos = 0_usize;
        let mut max_g = -1.0_f64;
        for (pos, &(_, v)) in active.iter().enumerate() {
            let g = (v - moments.mean).abs() / sd;
            if g > max_g {
                max_g = g;
                max_pos = pos;
            }
        }
        let g_crit = grubbs_critical_value(n, alpha)?;
        if max_g > g_crit {
            let (orig_idx, val) = active.remove(max_pos);
            outliers.push(OutlierFlag { index: orig_idx, value: val, score: max_g, threshold_or_p: g_crit });
            if !iterative {
                break;
            }
        } else {
            break;
        }
    }

    let cleaned_values = active.into_iter().map(|(_, v)| v).collect();
    Ok(GrubbsResult { n: values.len(), alpha, iterative, outliers, cleaned_values })
}

fn grubbs_critical_value(n: usize, alpha: f64) -> Result<f64, StatsError> {
    let nf = n as f64;
    let t_crit = curvebook_math::dist::student_t_isf(alpha / (2.0 * nf), nf - 2.0)?;
    Ok(((nf - 1.0) / nf.sqrt()) * (t_crit.abs() / t_crit.hypot((nf - 2.0).sqrt())))
}

#[cfg(test)]
mod tests {
    use super::grubbs_critical_value;

    #[test]
    fn grubbs_critical_value_stays_finite_for_stringent_alpha_with_huge_t_crit() {
        // oracle: Grubbs (1950) asymptotic upper bound (n - 1) / sqrt(n) when t_crit > 1e154
        let g_crit = grubbs_critical_value(3, 1e-160).expect("stringent alpha g_crit");
        assert!(g_crit.is_finite(), "g_crit must not overflow to NaN when t_crit > 1e154");
        let bound = 2.0 / 3.0_f64.sqrt();
        assert!((g_crit - bound).abs() <= 1e-12, "got {g_crit}, want {bound}");
    }
}

/// Output of the standalone column ROUT outlier test (`K = 1`; Motulsky & Brown 2006).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutResult {
    /// Number of input observations analyzed (`n >= 3`).
    pub n: usize,
    /// Target Benjamini–Hochberg false discovery rate `Q` in percent (`(0, 100]`, e.g. `1.0` for 1%).
    pub fdr_q_percent: f64,
    /// Robust Cauchy/Lorentzian IRLS location estimate (`mu_robust`).
    pub robust_center: f64,
    /// Robust Standard Deviation of Residuals (`RSDR`, 68.27th percentile scaled by `n / (n - 1)`).
    pub rsdr: f64,
    /// Observations rejected by the BH step-up procedure at FDR `Q`.
    pub outliers: Vec<OutlierFlag>,
    /// Non-outlier observations preserving original input order.
    pub cleaned_values: Vec<f64>,
}

/// Standalone column ROUT outlier detection (`K = 1` robust Cauchy/Lorentzian IRLS location +
/// `P_68.27` RSDR + Benjamini–Hochberg FDR step-up at `fdr_q_percent`).
///
/// Motulsky & Brown (2006) ROUT with the Benjamini & Hochberg (1995) step-up rule.
pub fn rout_outliers(values: &[f64], fdr_q_percent: f64) -> Result<RoutResult, StatsError> {
    validate_finite_slice(values)?;
    if !fdr_q_percent.is_finite() || fdr_q_percent <= 0.0 || fdr_q_percent > 100.0 {
        return Err(StatsError::InvalidParameter { name: "fdr_q_percent", value: fdr_q_percent });
    }
    let n = values.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "ROUT outlier detection", required: 3, actual: n });
    }
    let sorted = sorted_finite(values);
    let mut center = quantile_type6_sorted(&sorted, 0.5).or_else(|| sorted.first().copied()).ok_or(StatsError::EmptyInput)?;
    let abs_from_center = |c: f64| -> Vec<f64> { values.iter().map(|&v| (v - c).abs()).collect() };
    let init_scale = curvebook_math::rout::compute_rsdr(&abs_from_center(center), 1);

    if init_scale > 0.0 {
        // Cauchy/Lorentzian IRLS refinement of location M (`K = 1`).
        let mut scale = init_scale;
        for _ in 0..25 {
            let mut num = NeumaierSum::new();
            let mut den = NeumaierSum::new();
            for &x in values {
                let r = (x - center) / scale;
                let w = 1.0 / (1.0 + r * r);
                num.add(w * x);
                den.add(w);
            }
            let d = den.total();
            if d <= 0.0 {
                break;
            }
            let next_center = num.total() / d;
            let shift = (next_center - center).abs();
            center = next_center;
            let next_rsdr = curvebook_math::rout::compute_rsdr(&abs_from_center(center), 1);
            if next_rsdr > 0.0 {
                scale = next_rsdr;
            }
            if shift <= 1e-12 * scale.max(1.0) {
                break;
            }
        }
    }

    let residuals: Vec<f64> = values.iter().map(|&v| v - center).collect();
    let core = curvebook_math::rout::rout_detect_outliers_core(&residuals, 1, fdr_q_percent, 0.0)?;
    let mut flagged = core.outlier_indices;
    flagged.sort_by(|&a, &b| residuals[a].abs().total_cmp(&residuals[b].abs()));
    let outliers = flagged
        .into_iter()
        .map(|orig_idx| OutlierFlag {
            index: orig_idx,
            value: values[orig_idx],
            score: core.t_stats[orig_idx],
            threshold_or_p: core.p_values[orig_idx],
        })
        .collect();
    let cleaned_values = values.iter().enumerate().filter_map(|(i, &v)| (!core.is_outlier[i]).then_some(v)).collect();
    Ok(RoutResult { n, fdr_q_percent, robust_center: center, rsdr: core.rsdr, outliers, cleaned_values })
}

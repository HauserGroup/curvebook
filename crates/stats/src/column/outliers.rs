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

use crate::common::{quantile_type6_sorted, sorted_finite, validate_finite_slice, values_equal_within_rounding};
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
    let mut removed = vec![false; values.len()];
    let mut n_active = values.len();
    let mut scratch = Vec::with_capacity(values.len());
    let mut outliers = Vec::new();

    loop {
        if n_active < 3 {
            break;
        }
        scratch.clear();
        for (idx, &v) in values.iter().enumerate() {
            if !removed[idx] {
                scratch.push(v);
            }
        }
        if curvebook_math::varies_only_by_rounding(&scratch) {
            break;
        }
        let moments = SummaryMoments::from_slice(&scratch)?;
        let sd = moments.sample_sd()?;
        if sd == 0.0 {
            break;
        }
        let mut max_idx = 0_usize;
        let mut max_g = -1.0_f64;
        for (idx, &v) in values.iter().enumerate() {
            if removed[idx] {
                continue;
            }
            let g = (v - moments.mean).abs() / sd;
            if g > max_g {
                max_g = g;
                max_idx = idx;
            }
        }
        let g_crit = grubbs_critical_value(n_active, alpha)?;
        if max_g > g_crit {
            removed[max_idx] = true;
            n_active -= 1;
            outliers.push(OutlierFlag { index: max_idx, value: values[max_idx], score: max_g, threshold_or_p: g_crit });
            if !iterative {
                break;
            }
        } else {
            break;
        }
    }

    let cleaned_values = values.iter().enumerate().filter_map(|(idx, &v)| (!removed[idx]).then_some(v)).collect();
    Ok(GrubbsResult { n: values.len(), alpha, iterative, outliers, cleaned_values })
}

fn grubbs_critical_value(n: usize, alpha: f64) -> Result<f64, StatsError> {
    let nf = n as f64;
    let t_crit = curvebook_math::dist::student_t_isf(alpha / (2.0 * nf), nf - 2.0)?;
    Ok(((nf - 1.0) / nf.sqrt()) * (t_crit.abs() / t_crit.hypot((nf - 2.0).sqrt())))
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
    if curvebook_math::varies_only_by_rounding(values) {
        return Ok(RoutResult { n, fdr_q_percent, robust_center: center, rsdr: 0.0, outliers: Vec::new(), cleaned_values: values.to_vec() });
    }
    let mut abs_buf: Vec<f64> = Vec::with_capacity(n);
    abs_buf.extend(values.iter().map(|&v| if values_equal_within_rounding(v, center) { 0.0 } else { (v - center).abs() }));
    let init_scale = curvebook_math::rout::compute_rsdr(&abs_buf, 1);

    if init_scale > 0.0 {
        // Cauchy/Lorentzian IRLS refinement of location M (`K = 1`), using shift-invariant
        // centered updates `sum(w * (x - center)) / sum(w)` to avoid overflow on large magnitudes
        // and a scale-invariant convergence tolerance `1e-12 * scale` for sub-picomolar data.
        let mut scale = init_scale;
        for _ in 0..25 {
            let mut num = NeumaierSum::new();
            let mut den = NeumaierSum::new();
            for &x in values {
                let dx = x - center;
                let r = dx / scale;
                if r.is_finite() {
                    let r2 = r * r;
                    if r2.is_finite() {
                        let w = 1.0 / (1.0 + r2);
                        num.add(w * dx);
                        den.add(w);
                    }
                }
            }
            let d = den.total();
            if !d.is_finite() || d <= 0.0 {
                break;
            }
            let delta = num.total() / d;
            let next_center = center + delta;
            if !next_center.is_finite() {
                break;
            }
            let shift = delta.abs();
            center = next_center;
            abs_buf.clear();
            abs_buf.extend(values.iter().map(|&v| if values_equal_within_rounding(v, center) { 0.0 } else { (v - center).abs() }));
            let next_rsdr = curvebook_math::rout::compute_rsdr(&abs_buf, 1);
            if next_rsdr > 0.0 {
                scale = next_rsdr;
            }
            if shift <= 1e-12 * scale {
                break;
            }
        }
    }

    let residuals: Vec<f64> = values.iter().map(|&v| if values_equal_within_rounding(v, center) { 0.0 } else { v - center }).collect();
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

#[cfg(test)]
mod tests {
    use super::{grubbs_critical_value, grubbs_outliers, rout_outliers};

    #[test]
    fn grubbs_critical_value_stays_finite_for_stringent_alpha_with_huge_t_crit() {
        // oracle: Grubbs (1950) asymptotic upper bound (n - 1) / sqrt(n) when t_crit > 1e154
        let g_crit = grubbs_critical_value(3, 1e-160).expect("stringent alpha g_crit");
        assert!(g_crit.is_finite(), "g_crit must not overflow to NaN when t_crit > 1e154");
        let bound = 2.0 / 3.0_f64.sqrt();
        assert!((g_crit - bound).abs() <= 1e-12, "got {g_crit}, want {bound}");
    }

    #[test]
    fn rout_outliers_handles_large_magnitude_without_overflow_and_is_scale_invariant_at_femtomolar() {
        // valid finite data near 1e308 must not overflow sum(w * x) to +Inf.
        let huge = [
            1.0e308 - 2.0e305,
            1.0e308 - 1.0e305,
            1.0e308 - 5.0e304,
            1.0e308,
            1.0e308 + 5.0e304,
            1.0e308 + 1.0e305,
            1.0e308 + 2.0e305,
            1.0e308 + 5.0e307,
        ];
        let huge_res = rout_outliers(&huge, 1.0).expect("ROUT near 1e308");
        assert!(huge_res.robust_center.is_finite(), "robust_center overflowed: {}", huge_res.robust_center);
        assert!((huge_res.robust_center - 1.0e308).abs() < 1.0e306);
        assert_eq!(huge_res.outliers.len(), 1);
        assert_eq!(huge_res.outliers[0].index, 7);

        // asymmetric sample where Cauchy IRLS moves meaningfully from initial median across multiple iterations.
        let base = [0.0, 0.1, 0.2, 0.25, 0.3, 0.35, 0.8, 1.2, 1.6, 5.0, 12.0];
        let base_res = rout_outliers(&base, 1.0).expect("base ROUT");
        let scale = 1.0e-15_f64;
        let femtomolar: Vec<f64> = base.iter().map(|&x| x * scale).collect();
        let femto_res = rout_outliers(&femtomolar, 1.0).expect("femtomolar ROUT");
        let rescaled_center = femto_res.robust_center / scale;
        assert!(
            (rescaled_center - base_res.robust_center).abs() <= 1e-11 * base_res.robust_center.abs(),
            "ROUT IRLS aborted prematurely on femtomolar data: rescaled={rescaled_center}, base={}",
            base_res.robust_center
        );
        assert_eq!(femto_res.outliers.len(), base_res.outliers.len());
    }

    #[test]
    fn iterative_grubbs_preserves_original_order_and_indices() {
        let data = [10.0, 100.0, 10.2, 9.8, 10.1, 500.0, 9.9, 10.3, 10.0, 9.7];
        let res = grubbs_outliers(&data, 0.05, true).expect("iterative Grubbs");
        let flagged: Vec<usize> = res.outliers.iter().map(|o| o.index).collect();
        assert_eq!(flagged, vec![5, 1]);
        assert_eq!(res.cleaned_values, vec![10.0, 10.2, 9.8, 10.1, 9.9, 10.3, 10.0, 9.7]);
    }

    #[test]
    fn rout_and_grubbs_ignore_one_ulp_rounding_jitter() {
        let ulp_data = [0.3, 0.3, 0.3, 0.3, 0.3, 0.1_f64 + 0.2_f64];
        let rout = rout_outliers(&ulp_data, 1.0).expect("ROUT 1-ULP");
        assert!(rout.outliers.is_empty(), "1-ULP jitter must not be flagged as ROUT outlier: {:?}", rout.outliers);
        assert_eq!(rout.rsdr, 0.0);

        let grubbs = grubbs_outliers(&ulp_data, 0.05, true).expect("Grubbs 1-ULP");
        assert!(grubbs.outliers.is_empty(), "1-ULP jitter must not be flagged as Grubbs outlier: {:?}", grubbs.outliers);

        let mut with_real = vec![0.3; 8];
        with_real.push(0.1_f64 + 0.2_f64);
        with_real.push(100.0);
        let rout_real = rout_outliers(&with_real, 1.0).expect("ROUT with real outlier");
        let flagged: Vec<usize> = rout_real.outliers.iter().map(|o| o.index).collect();
        assert_eq!(flagged, vec![9], "only the true outlier (100.0) should be flagged, not 1-ULP dust");
    }
}

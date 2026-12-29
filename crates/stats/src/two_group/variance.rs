//! Variance homogeneity tests (*F*-test, Levene, and Brown–Forsythe).
//!
//! # References
//!
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall. Ch. 8 (two-sample
//!   variance-ratio *F* test).
//! - Levene, H. (1960). Robust tests for equality of variances. In I. Olkin et al. (Eds.),
//!   *Contributions to Probability and Statistics: Essays in Honor of Harold Hotelling*, pp. 278–292.
//!   Stanford University Press.
//! - Brown, M. B., & Forsythe, A. B. (1974). Robust tests for the equality of variances.
//!   *Journal of the American Statistical Association* 69(346):364–367. doi:10.1080/01621459.1974.10482955

use curvebook_math::dist::{f_cdf, f_sf};
use curvebook_math::sum::SummaryMoments;
pub use curvebook_stats_core::primitives::variance::LeveneTestResult;
pub(crate) use curvebook_stats_core::primitives::variance::levene_variance_core;
use serde::{Deserialize, Serialize};

use crate::common::validate_finite_slice;
use crate::error::StatsError;

/// Result of an *F*-test comparing two sample variances.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VarianceFTestResult {
    /// Variance ratio $s_{\max}^2 / s_{\min}^2 \ge 1.0$ (`f64::INFINITY` when smaller variance is zero; `1.0` when both are zero).
    pub f_statistic: f64,
    /// Numerator degrees of freedom `n_max - 1` associated with the larger sample variance.
    pub df_num: f64,
    /// Denominator degrees of freedom `n_min - 1` associated with the smaller sample variance.
    pub df_den: f64,
    /// Two-sided *F* test *P* value `min(1, 2 * min(P(F <= f), P(F >= f)))` (`0.0` when ratio infinite, `1.0` when variances equal).
    pub p_value: f64,
}

/// Evaluate the order-invariant two-sided *F* test *P* value `min(1, 2 * min(CDF(f), SF(f)))`.
fn f_test_two_sided_p(f_stat: f64, df_n: f64, df_d: f64) -> Result<f64, StatsError> {
    if f_stat.is_infinite() && f_stat.is_sign_positive() {
        return Ok(0.0);
    }
    if !f_stat.is_finite() || f_stat < 0.0 {
        return Err(StatsError::InvalidParameter { name: "f_statistic", value: f_stat });
    }
    let p_upper = f_sf(f_stat, df_n, df_d)?;
    let p_lower = f_cdf(f_stat, df_n, df_d)?;
    Ok((2.0 * p_upper.min(p_lower)).min(1.0))
}

/// Two-sided *F*-test for equality of variances (`s_max^2 / s_min^2`).
///
/// Variance-ratio test with the larger sample variance in the numerator and the order-invariant
/// two-sided *p*-value `min(1, 2 * min(P(F <= f), P(F >= f)))` (Zar 2010, ch. 8; matches R
/// `var.test`). Computes the ratio from scaled variance components so common positive rescaling
/// cancels without intermediate overflow or underflow. Sensitive to non-normality; see
/// [`levene_variance_test`] for robust alternatives.
pub fn f_test_variances(a: &[f64], b: &[f64]) -> Result<VarianceFTestResult, StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    if a.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "F-test group A", required: 2, actual: a.len() });
    }
    if b.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "F-test group B", required: 2, actual: b.len() });
    }
    let df_a = (a.len() - 1) as f64;
    let df_b = (b.len() - 1) as f64;
    let (sa, css_a) = if curvebook_math::varies_only_by_rounding(a) { (1.0, 0.0) } else { SummaryMoments::from_slice(a)?.scaled_m2() };
    let (sb, css_b) = if curvebook_math::varies_only_by_rounding(b) { (1.0, 0.0) } else { SummaryMoments::from_slice(b)?.scaled_m2() };
    let va_s = css_a / df_a;
    let vb_s = css_b / df_b;
    if va_s == 0.0 && vb_s == 0.0 {
        return Ok(VarianceFTestResult { f_statistic: 1.0, df_num: df_a, df_den: df_b, p_value: 1.0 });
    }
    if vb_s == 0.0 {
        return Ok(VarianceFTestResult { f_statistic: f64::INFINITY, df_num: df_a, df_den: df_b, p_value: 0.0 });
    }
    if va_s == 0.0 {
        return Ok(VarianceFTestResult { f_statistic: f64::INFINITY, df_num: df_b, df_den: df_a, p_value: 0.0 });
    }
    // Both variances are strictly positive: form s_a^2 / s_b^2 using exact power-of-two scales
    // `sa` and `sb` so common rescaling cancels without squaring huge or tiny values.
    let sr = sa / sb;
    let sr_sq = sr * sr;
    let (f_stat, df_n, df_d) = if sr.is_finite() && sr > 0.0 && sr_sq.is_finite() && sr_sq > 0.0 {
        let f_ab = (va_s / vb_s) * sr_sq;
        if f_ab >= 1.0 {
            (f_ab, df_a, df_b)
        } else if f_ab > 0.0 {
            (1.0 / f_ab, df_b, df_a)
        } else {
            let ln_ratio = (va_s / vb_s).ln() + 2.0 * (sa.ln() - sb.ln());
            if ln_ratio >= 0.0 { (ln_ratio.exp(), df_a, df_b) } else { ((-ln_ratio).exp(), df_b, df_a) }
        }
    } else {
        let ln_ratio = (va_s / vb_s).ln() + 2.0 * (sa.ln() - sb.ln());
        if ln_ratio >= 0.0 { (ln_ratio.exp(), df_a, df_b) } else { ((-ln_ratio).exp(), df_b, df_a) }
    };
    let p_value = f_test_two_sided_p(f_stat, df_n, df_d)?;
    Ok(VarianceFTestResult { f_statistic: f_stat, df_num: df_n, df_den: df_d, p_value })
}

/// Variance-ratio *F* test (Zar 2010, ch. 8) from summary SDs; same convention as [`f_test_variances`].
pub(super) fn f_test_from_summary(sd_a: f64, n_a: f64, sd_b: f64, n_b: f64) -> Result<VarianceFTestResult, StatsError> {
    if !sd_a.is_finite() || sd_a < 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd_a", value: sd_a });
    }
    if !sd_b.is_finite() || sd_b < 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd_b", value: sd_b });
    }
    if !n_a.is_finite() || n_a < 2.0 {
        return Err(StatsError::InvalidParameter { name: "n_a", value: n_a });
    }
    if !n_b.is_finite() || n_b < 2.0 {
        return Err(StatsError::InvalidParameter { name: "n_b", value: n_b });
    }
    let df_a = n_a - 1.0;
    let df_b = n_b - 1.0;
    if sd_a == 0.0 && sd_b == 0.0 {
        return Ok(VarianceFTestResult { f_statistic: 1.0, df_num: df_a, df_den: df_b, p_value: 1.0 });
    }
    let (f_stat, df_n, df_d) = if sd_a >= sd_b {
        let f = if sd_b > 0.0 {
            let ratio = sd_a / sd_b;
            ratio * ratio
        } else {
            f64::INFINITY
        };
        (f, df_a, df_b)
    } else {
        let f = if sd_a > 0.0 {
            let ratio = sd_b / sd_a;
            ratio * ratio
        } else {
            f64::INFINITY
        };
        (f, df_b, df_a)
    };
    let p_value = f_test_two_sided_p(f_stat, df_n, df_d)?;
    Ok(VarianceFTestResult { f_statistic: f_stat, df_num: df_n, df_den: df_d, p_value })
}

/// Levene (`use_median = false`) or Brown–Forsythe (`use_median = true`) homogeneity-of-variance test.
///
/// One-way ANOVA *F* on absolute deviations `|x_ij - c_i|`, where `c_i` is the group mean
/// (Levene 1960) or the group median (Brown & Forsythe 1974).
///
/// When every group's absolute deviations are identical (zero within-group spread of `|x_ij - c_i|`
/// below the rounding-noise floor) and between-group spread is non-zero (for example `n = 2` groups
/// with distinct spreads), the *F* ratio is undefined and returns [`StatsError::ZeroVariance`]
/// rather than `F = +Inf, P = 0.0`. When all deviations are identically equal across all groups
/// (`F = 0, p = 1`), preserves the historical null outcome for legacy callers; the standalone
/// analysis in [`crate::variance_homogeneity`] rejects all zero-within-spread inputs uniformly.
pub fn levene_variance_test(groups: &[&[f64]], use_median: bool) -> Result<LeveneTestResult, StatsError> {
    let core = levene_variance_core(groups, use_median)?;
    if core.ss_within <= core.ss_within_noise_floor && !(core.test.f_statistic == 0.0 && core.test.p_value == 1.0) {
        return Err(StatsError::ZeroVariance { context: "Levene test absolute deviations (every group has identical |x - center|)" });
    }
    Ok(core.test)
}

#[cfg(test)]
mod tests {
    use super::{f_test_from_summary, levene_variance_test};
    use crate::error::StatsError;

    #[test]
    fn f_test_from_summary_rejects_non_finite_negative_sd_and_small_n() {
        assert!(matches!(f_test_from_summary(f64::NAN, 5.0, 1.0, 5.0), Err(StatsError::InvalidParameter { name: "sd_a", .. })));
        assert!(matches!(f_test_from_summary(1.0, 5.0, f64::NAN, 5.0), Err(StatsError::InvalidParameter { name: "sd_b", .. })));
        assert!(matches!(f_test_from_summary(-1.0, 5.0, 1.0, 5.0), Err(StatsError::InvalidParameter { name: "sd_a", .. })));
        assert!(matches!(f_test_from_summary(1.0, 5.0, -0.5, 5.0), Err(StatsError::InvalidParameter { name: "sd_b", .. })));
        assert!(matches!(f_test_from_summary(f64::INFINITY, 5.0, 1.0, 5.0), Err(StatsError::InvalidParameter { name: "sd_a", .. })));
        assert!(matches!(f_test_from_summary(1.0, 1.0, 1.0, 5.0), Err(StatsError::InvalidParameter { name: "n_a", .. })));
        assert!(matches!(f_test_from_summary(1.0, 5.0, 1.0, 1.5), Err(StatsError::InvalidParameter { name: "n_b", .. })));
        assert!(matches!(f_test_from_summary(1.0, f64::NAN, 1.0, 5.0), Err(StatsError::InvalidParameter { name: "n_a", .. })));
    }

    #[test]
    fn f_test_and_levene_handle_within_group_ulp_dust_and_n2_degenerate_deviations() {
        // Mix 0.3 and 0.1 + 0.2 within each group so raw sample_sd > 0 without rounding guard.
        let a = [0.3, 0.3, 0.3, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64];
        let b = [0.3, 0.1_f64 + 0.2_f64, 0.3, 0.3, 0.1_f64 + 0.2_f64, 0.3];
        let res = super::f_test_variances(&a, &b).expect("mixed ulp f-test");
        assert_eq!(res.f_statistic, 1.0);
        assert_eq!(res.p_value, 1.0);

        let lev_ulp = levene_variance_test(&[&a, &b], true).expect("mixed ulp Levene");
        assert_eq!((lev_ulp.f_statistic, lev_ulp.p_value), (0.0, 1.0));

        // n = 2 per group has identical |x - c_i| within every group (ss_within == 0) -> ZeroVariance, never F = +Inf, P = 0.
        assert!(matches!(levene_variance_test(&[&[0.0, 1.0], &[0.0, 1.0001]], true), Err(StatsError::ZeroVariance { .. })));
    }
}

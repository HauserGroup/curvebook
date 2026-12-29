//! Pure normality test primitives (`Shapiro–Wilk W`, `D'Agostino–Pearson K^2`).
//!
//! # References
//!
//! - Shapiro, S. S., & Wilk, M. B. (1965). An analysis of variance test for normality (complete
//!   samples). *Biometrika*, 52(3–4), 591–611. `doi:10.1093/biomet/52.3-4.591`.
//! - Royston, P. (1992). Approximating the Shapiro–Wilk W-test for non-normality. *Statistics and
//!   Computing*, 2(3), 117–119. `doi:10.1007/BF01891203`.
//! - Royston, P. (1995). Remark AS R94: A remark on Algorithm AS 181: The W-test for normality.
//!   *Journal of the Royal Statistical Society, Series C (Applied Statistics)*, 44(4), 547–551.
//!   `doi:10.2307/2986146`.
//! - D'Agostino, R. B. (1970). Transformation to normality of the null distribution of `g1`.
//!   *Biometrika*, 57(3), 679–681. `doi:10.1093/biomet/57.3.679`.
//! - Anscombe, F. J., & Glynn, W. J. (1983). Distribution of the kurtosis statistic `b2` for
//!   normal samples. *Biometrika*, 70(1), 227–234. `doi:10.1093/biomet/70.1.227`.
//! - D'Agostino, R. B., Belanger, A., & D'Agostino, R. B., Jr. (1990). A suggestion for using
//!   powerful and informative tests of normality. *The American Statistician*, 44(4), 316–321.
//!   `doi:10.1080/00031305.1990.10475751`.

use curvebook_math::MathError;
use serde::{Deserialize, Serialize};

use crate::common::validate_finite_slice;
use crate::error::StatsError;

/// Result of a single normality test.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NormalityTestOutcome {
    /// Human-readable test name (e.g. `"D'Agostino-Pearson"`, `"Shapiro-Wilk"`, `"Anderson-Darling"`, `"Kolmogorov-Smirnov (Lilliefors)"`).
    pub test_name: String,
    /// Computed test statistic (`K^2`, `W`, adjusted `A^2*`, or `D`).
    pub statistic: f64,
    /// Test *P* value testing the null hypothesis of Gaussian (or lognormal when on log data) distribution.
    pub p_value: f64,
    /// True when `p_value > alpha` at the caller-supplied significance level `alpha` (does not reject normality).
    pub passed: bool,
}

/// D'Agostino–Pearson omnibus `K^2` normality test (`n >= 8`).
///
/// `K^2 = Z(sqrt b1)^2 + Z(b2)^2` referred to chi-square on 2 df (D'Agostino, Belanger &
/// D'Agostino 1990), using the skewness transform of D'Agostino (1970) and the kurtosis transform of
/// Anscombe & Glynn (1983).
pub fn dagostino_pearson_k2(values: &[f64], alpha: f64) -> Result<NormalityTestOutcome, StatsError> {
    validate_finite_slice(values)?;
    let n = values.len();
    if n < 8 {
        return Err(StatsError::InsufficientSampleSize { context: "D'Agostino-Pearson K^2", required: 8, actual: n });
    }
    if curvebook_math::varies_only_by_rounding(values) {
        return Err(StatsError::ZeroVariance { context: "D'Agostino-Pearson K^2" });
    }
    let res = curvebook_math::normality::dagostino_pearson(values).map_err(|err| match err {
        MathError::DomainError { name: "variance", .. } => StatsError::ZeroVariance { context: "D'Agostino-Pearson K^2" },
        other => StatsError::Math(other),
    })?;
    Ok(NormalityTestOutcome {
        test_name: String::from("D'Agostino-Pearson K2"),
        statistic: res.statistic,
        p_value: res.p_value,
        passed: res.p_value > alpha,
    })
}

/// Shapiro–Wilk `W` normality test (`3 <= n <= 5000`) using Shapiro & Wilk (1965) and
/// Royston (1992; 1995 AS R94).
pub fn shapiro_wilk(values: &[f64], alpha: f64) -> Result<NormalityTestOutcome, StatsError> {
    validate_finite_slice(values)?;
    let n = values.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "Shapiro-Wilk", required: 3, actual: n });
    }
    if n > 5000 {
        return Err(StatsError::InvalidParameter { name: "n", value: n as f64 });
    }
    if curvebook_math::varies_only_by_rounding(values) {
        return Err(StatsError::ZeroVariance { context: "Shapiro-Wilk" });
    }
    let res = curvebook_math::normality::shapiro_wilk(values).map_err(|err| match err {
        MathError::DomainError { name: "variance", .. } => StatsError::ZeroVariance { context: "Shapiro-Wilk" },
        other => StatsError::Math(other),
    })?;
    Ok(NormalityTestOutcome {
        test_name: String::from("Shapiro-Wilk W"),
        statistic: res.statistic,
        p_value: res.p_value,
        passed: res.p_value > alpha,
    })
}

#[cfg(test)]
mod tests {
    use super::{dagostino_pearson_k2, shapiro_wilk};
    use crate::error::StatsError;

    #[test]
    fn shapiro_wilk_preserves_affine_invariance_and_rejects_boundaries() {
        // oracle: analytical affine invariance of W = (sum a_i x_(i))^2 / sum (x_i - x_bar)^2
        let base = [1.2, 2.4, 3.1, 4.0, 5.3];
        let res_base = shapiro_wilk(&base, 0.05).expect("n = 5 valid");
        let scaled: Vec<f64> = base.iter().map(|&x| 3.5 * x - 12.0).collect();
        let res_scaled = shapiro_wilk(&scaled, 0.05).expect("affine transform valid");
        assert!((res_base.statistic - res_scaled.statistic).abs() < 1e-12);
        assert!((res_base.p_value - res_scaled.p_value).abs() < 1e-12);
        assert!(matches!(shapiro_wilk(&[1.0, 2.0], 0.05), Err(StatsError::InsufficientSampleSize { required: 3, actual: 2, .. })));
        assert!(matches!(shapiro_wilk(&[4.0, 4.0, 4.0], 0.05), Err(StatsError::ZeroVariance { .. })));
    }

    #[test]
    fn dagostino_pearson_k2_preserves_affine_invariance_and_rejects_boundaries() {
        // oracle: analytical location-scale invariance of K^2 = Z(g1)^2 + Z(b2)^2
        let base = [1.0, 2.1, 2.9, 3.5, 4.2, 5.0, 6.1, 7.2];
        let res_base = dagostino_pearson_k2(&base, 0.05).expect("n = 8 valid");
        let scaled: Vec<f64> = base.iter().map(|&x| -2.5 * x + 17.0).collect();
        let res_scaled = dagostino_pearson_k2(&scaled, 0.05).expect("affine transform valid");
        assert!((res_base.statistic - res_scaled.statistic).abs() < 1e-12);
        assert!((res_base.p_value - res_scaled.p_value).abs() < 1e-12);
        assert!(matches!(
            dagostino_pearson_k2(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0], 0.05),
            Err(StatsError::InsufficientSampleSize { required: 8, actual: 7, .. })
        ));
        assert!(matches!(dagostino_pearson_k2(&[3.0; 8], 0.05), Err(StatsError::ZeroVariance { .. })));

        // 1-ULP rounding dust on constant values must return ZeroVariance, never p < 0.0001.
        let mut ulp = vec![0.3; 9];
        ulp.push(0.1_f64 + 0.2_f64);
        assert!(matches!(shapiro_wilk(&ulp, 0.05), Err(StatsError::ZeroVariance { .. })));
        assert!(matches!(dagostino_pearson_k2(&ulp, 0.05), Err(StatsError::ZeroVariance { .. })));
    }
}

//! Pure variance-homogeneity core primitive (Levene and Brown–Forsythe).
//!
//! # References
//!
//! - Levene, H. (1960). Robust tests for equality of variances. In I. Olkin et al. (Eds.),
//!   *Contributions to Probability and Statistics: Essays in Honor of Harold Hotelling*, pp. 278–292.
//!   Stanford University Press.
//! - Brown, M. B., & Forsythe, A. B. (1974). Robust tests for the equality of variances.
//!   *Journal of the American Statistical Association* 69(346):364–367. `doi:10.1080/01621459.1974.10482955`.

use curvebook_math::dist::f_sf;
use curvebook_math::sum::{NeumaierSum, SummaryMoments};
use serde::{Deserialize, Serialize};

use crate::common::{quantile_type6_sorted, sorted_finite, validate_finite_slice};
use crate::error::StatsError;

/// Output of Levene's (mean-centered) or Brown–Forsythe's (median-centered) test of equal variances.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LeveneTestResult {
    /// True for Brown–Forsythe deviations from group medians; false for Levene deviations from group means.
    pub use_median: bool,
    /// One-way ANOVA *F*-statistic computed on absolute within-group deviations `|x_ij - c_i|`.
    pub f_statistic: f64,
    /// Numerator degrees of freedom `k - 1` (`1.0` for two groups).
    pub df_between: f64,
    /// Denominator degrees of freedom `sum(n_i) - k`.
    pub df_within: f64,
    /// Upper-tail $F(\text{df\_between}, \text{df\_within})$ *P* value testing equal population variances.
    pub p_value: f64,
}

/// Per-group intermediate quantities of the Levene / Brown–Forsythe computation.
#[derive(Debug, Clone, PartialEq)]
pub struct LeveneCore {
    /// Omnibus test result (`F`, `df`, `p`).
    pub test: LeveneTestResult,
    /// Per-group centre `c_i` (mean or median).
    pub centers: Vec<f64>,
    /// Per-group mean absolute deviation `mean_j |x_ij - c_i|`.
    pub mean_abs_deviations: Vec<f64>,
    /// Within-group sum of squares of the absolute deviations (`SS_within` of the ANOVA on `z_ij`).
    pub ss_within: f64,
    /// Rounding-noise floor for [`Self::ss_within`]: `N * (8 * eps * max_ij |x_ij|)^2`.
    pub ss_within_noise_floor: f64,
}

/// Shared Levene / Brown–Forsythe computation (Levene 1960; Brown & Forsythe 1974) returning the
/// omnibus result together with per-group centres and the within-group dispersion of `|x_ij - c_i|`.
pub fn levene_variance_core(groups: &[&[f64]], use_median: bool) -> Result<LeveneCore, StatsError> {
    if groups.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Levene test", required: 2, actual: groups.len() });
    }
    let mut z_groups = Vec::with_capacity(groups.len());
    let mut all_z = Vec::new();
    let mut centers = Vec::with_capacity(groups.len());
    let mut max_abs = 0.0_f64;
    for grp in groups {
        validate_finite_slice(grp)?;
        if grp.len() < 2 {
            return Err(StatsError::InsufficientSampleSize { context: "Levene group", required: 2, actual: grp.len() });
        }
        let center = if use_median {
            let s = sorted_finite(grp);
            quantile_type6_sorted(&s, 0.5).or_else(|| s.first().copied()).ok_or(StatsError::EmptyInput)?
        } else {
            SummaryMoments::from_slice(grp)?.mean
        };
        max_abs = grp.iter().fold(max_abs, |m, &v| m.max(v.abs()));
        let z: Vec<f64> = grp.iter().map(|&v| (v - center).abs()).collect();
        all_z.extend_from_slice(&z);
        z_groups.push(z);
        centers.push(center);
    }
    let total_n = all_z.len();
    let k = groups.len();
    let grand = SummaryMoments::from_slice(&all_z)?;
    let mut ss_b = NeumaierSum::new();
    let mut ss_w = NeumaierSum::new();
    let mut mean_abs_deviations = Vec::with_capacity(k);
    for zg in &z_groups {
        let gm = SummaryMoments::from_slice(zg)?;
        let d = gm.mean - grand.mean;
        ss_b.add((gm.count as f64) * d * d);
        ss_w.add(gm.css);
        mean_abs_deviations.push(gm.mean);
    }
    let df_b = (k - 1) as f64;
    let df_w = (total_n - k) as f64;
    let ssb = ss_b.total();
    let ssw = ss_w.total();
    let (f_stat, p_val) = if ssw > 0.0 {
        let f = (ssb / df_b) / (ssw / df_w);
        (f, f_sf(f, df_b, df_w)?)
    } else if ssb == 0.0 {
        (0.0, 1.0)
    } else {
        (f64::INFINITY, 0.0)
    };
    let noise = 8.0 * f64::EPSILON * max_abs;
    Ok(LeveneCore {
        test: LeveneTestResult { use_median, f_statistic: f_stat, df_between: df_b, df_within: df_w, p_value: p_val },
        centers,
        mean_abs_deviations,
        ss_within: ssw,
        ss_within_noise_floor: (total_n as f64) * noise * noise,
    })
}

#[cfg(test)]
mod tests {
    use super::levene_variance_core;

    #[test]
    fn levene_variance_core_handles_equal_deviations_and_median_centering() {
        // oracle: analytical one-way ANOVA F on absolute deviations |x - c_i|
        let g1 = [1.0, 3.0, 1.0, 3.0];
        let g2 = [10.0, 12.0, 10.0, 12.0];
        let core = levene_variance_core(&[&g1, &g2], true).expect("valid two-group Levene");
        assert_eq!(core.centers, vec![2.0, 11.0]);
        assert_eq!(core.test.f_statistic, 0.0);
        assert_eq!(core.test.p_value, 1.0);
    }
}

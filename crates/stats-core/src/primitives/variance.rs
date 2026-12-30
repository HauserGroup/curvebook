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
    /// Within-group sum of squares of the scale-normalized absolute deviations (`SS_within` of
    /// the ANOVA on `z_ij / z_scale`; `0.0` when all `z_ij == 0.0`).
    pub ss_within: f64,
    /// Scale-normalized rounding-noise floor for [`Self::ss_within`]:
    /// `N * (8 * eps * (max_ij |x_ij| / z_scale))^2` (`0.0` when `z_scale == 0.0`).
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
    let mut half_scaled = false;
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
        let mut z = Vec::with_capacity(grp.len());
        if curvebook_math::varies_only_by_rounding(grp) {
            z.resize(grp.len(), 0.0);
        } else {
            let mut overflowed = false;
            for &v in *grp {
                let d = (v - center).abs();
                if !d.is_finite() {
                    overflowed = true;
                    break;
                }
                z.push(d);
            }
            if overflowed {
                half_scaled = true;
                z.clear();
                let c_half = center * 0.5;
                for &v in *grp {
                    z.push((v * 0.5 - c_half).abs());
                }
            }
        }
        all_z.extend_from_slice(&z);
        z_groups.push(z);
        centers.push(center);
    }
    if half_scaled {
        // Re-align all groups on the same exact 2^-1 deviation scale when any group spanned > f64::MAX.
        all_z.clear();
        for (grp, (&center, zg)) in groups.iter().zip(centers.iter().zip(z_groups.iter_mut())) {
            zg.clear();
            if curvebook_math::varies_only_by_rounding(grp) {
                zg.resize(grp.len(), 0.0);
            } else {
                let c_half = center * 0.5;
                for &v in *grp {
                    zg.push((v * 0.5 - c_half).abs());
                }
            }
            all_z.extend_from_slice(zg);
        }
    }
    let total_n = all_z.len();
    let k = groups.len();
    let df_b = (k - 1) as f64;
    let df_w = (total_n - k) as f64;
    let z_scale = all_z.iter().copied().fold(0.0_f64, f64::max);
    if z_scale == 0.0 {
        return Ok(LeveneCore {
            test: LeveneTestResult { use_median, f_statistic: 0.0, df_between: df_b, df_within: df_w, p_value: 1.0 },
            centers,
            mean_abs_deviations: vec![0.0; k],
            ss_within: 0.0,
            ss_within_noise_floor: 0.0,
        });
    }
    let mut all_z_scaled = Vec::with_capacity(total_n);
    let mut z_groups_scaled = Vec::with_capacity(k);
    for zg in &z_groups {
        let scaled: Vec<f64> = zg.iter().map(|&v| v / z_scale).collect();
        all_z_scaled.extend_from_slice(&scaled);
        z_groups_scaled.push(scaled);
    }
    let grand = SummaryMoments::from_slice(&all_z_scaled)?;
    let mut ss_b = NeumaierSum::new();
    let mut ss_w = NeumaierSum::new();
    let mut mean_abs_deviations = Vec::with_capacity(k);
    for zg in &z_groups_scaled {
        let gm = SummaryMoments::from_slice(zg)?;
        let d = gm.mean - grand.mean;
        ss_b.add((gm.count as f64) * d * d);
        ss_w.add(gm.css);
        let mad = if half_scaled { (gm.mean * z_scale) * 2.0 } else { gm.mean * z_scale };
        mean_abs_deviations.push(mad);
    }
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
    let max_abs_aligned = if half_scaled { max_abs * 0.5 } else { max_abs };
    let noise_scaled = 8.0 * f64::EPSILON * (max_abs_aligned / z_scale);
    let noise_floor = if noise_scaled.is_finite() { (total_n as f64) * noise_scaled * noise_scaled } else { f64::INFINITY };
    Ok(LeveneCore {
        test: LeveneTestResult { use_median, f_statistic: f_stat, df_between: df_b, df_within: df_w, p_value: p_val },
        centers,
        mean_abs_deviations,
        ss_within: ssw,
        ss_within_noise_floor: noise_floor,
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

    #[test]
    fn levene_variance_core_is_scale_invariant_at_extreme_scales() {
        // oracle: exact analytical scale invariance of one-way ANOVA F on |x_ij - c_i| (Levene 1960; Brown & Forsythe 1974)
        let g1_base = [1.0, 2.0, 3.0, 4.0, 5.0];
        let g2_base = [10.0, 20.0, 30.0, 40.0, 50.0];
        for use_median in [false, true] {
            let base = levene_variance_core(&[&g1_base, &g2_base], use_median).expect("base Levene");
            assert!(base.ss_within > base.ss_within_noise_floor);
            for scale in [1e-160_f64, 1e160_f64] {
                let g1: Vec<f64> = g1_base.iter().map(|&x| x * scale).collect();
                let g2: Vec<f64> = g2_base.iter().map(|&x| x * scale).collect();
                let scaled = levene_variance_core(&[&g1, &g2], use_median).expect("scaled Levene");
                assert!(scaled.test.f_statistic.is_finite());
                assert!(scaled.test.p_value.is_finite());
                assert!(
                    (scaled.test.f_statistic - base.test.f_statistic).abs() <= 1e-12 * base.test.f_statistic.abs().max(1.0),
                    "scale {scale:e}, median={use_median}: got {}, want {}",
                    scaled.test.f_statistic,
                    base.test.f_statistic
                );
                assert!((scaled.test.p_value - base.test.p_value).abs() <= 1e-12);
                assert!(scaled.ss_within > scaled.ss_within_noise_floor, "scale {scale:e} must not trip noise floor");
            }
        }
        // Stiff constant groups at 1e200 with zero spread still satisfy ss_within <= noise floor.
        let c1 = [1e200, 1e200, 1e200, 1e200];
        let c2 = [2e200, 2e200, 2e200, 2e200];
        let zero = levene_variance_core(&[&c1, &c2], true).expect("constant groups");
        assert!(zero.ss_within <= zero.ss_within_noise_floor);

        // 1-ULP rounding dust within a constant group must not fabricate F = 9, P = 0.0077.
        let ulp_a = [0.3, 0.3, 0.3, 0.1_f64 + 0.2_f64];
        let ulp_b = [0.3, 0.3, 0.3, 0.3];
        for use_median in [false, true] {
            let res = levene_variance_core(&[&ulp_a, &ulp_b], use_median).expect("1-ULP Levene");
            assert_eq!(res.test.f_statistic, 0.0);
            assert_eq!(res.test.p_value, 1.0);
            assert!(res.ss_within <= res.ss_within_noise_floor);
        }
    }
}

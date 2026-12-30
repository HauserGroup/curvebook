//! Doksum (1974) two-group decile shift function using Harrell–Davis (1982) quantiles
//! with simultaneous bootstrap confidence bands.
//!
//! Compares two independent groups across their entire distributions at the nine deciles
//! `q in {0.1, 0.2, ..., 0.9}` by reporting `Delta(q) = Q_HD(A, q) - Q_HD(B, q)` together
//! with a correlation-aware studentized bootstrap simultaneous confidence band (sup-*t*
//! calibration across all nine deciles).
//!
//! # References
//!
//! - Doksum, K. (1974). Empirical probability plots and statistical inference for nonlinear
//!   models in the two-sample case. *The Annals of Statistics*, 2(2), 267-277.
//!   `doi:10.1214/aos/1176342662`.
//! - Doksum, K. A., & Sievers, G. L. (1976). Plotting with confidence: Graphical comparisons
//!   of two populations. *Biometrika*, 63(3), 421-434. `doi:10.1093/biomet/63.3.421`.
//! - Harrell, F. E., & Davis, C. E. (1982). A new distribution-free quantile estimator.
//!   *Biometrika*, 69(3), 635-640. `doi:10.1093/biomet/69.3.635`.
//! - Wilcox, R. R. (1995). Comparing two independent groups via multiple quantiles.
//!   *Journal of the Royal Statistical Society: Series D (The Statistician)*, 44(1), 91-99.
//!   `doi:10.2307/2348620`.
//! - Rousselet, G. A., Pernet, C. R., & Wilcox, R. R. (2017). Beyond differences in means:
//!   robust graphical methods to compare two groups in neuroscience. *European Journal of
//!   Neuroscience*, 46(2), 1738-1748. `doi:10.1111/ejn.13610`.
//! - Montiel Olea, J. L., & Plagborg-Møller, M. (2019). Simultaneous confidence bands: Theory,
//!   implementation, and an application to SVARs. *Journal of Applied Econometrics*, 34(1),
//!   1-17. `doi:10.1002/jae.2656`.

use curvebook_doc::BootstrapCiSpec;
use curvebook_math::ConfidenceLevel;
use curvebook_math::quantile::{harrell_davis_dot_sorted, harrell_davis_weights};
use curvebook_math::rng::DeterministicRng;
use curvebook_math::sum::SummaryMoments;
use serde::{Deserialize, Serialize};

use crate::bootstrap::{MAX_BOOTSTRAP_RESAMPLE_WORK, MAX_BOOTSTRAP_SAMPLE_SIZE, validate_bootstrap_spec};
use crate::common::{quantile_sorted, sorted_finite, validate_finite_slice, values_equal_within_rounding};
use crate::error::StatsError;

/// Standard nine decile probabilities evaluated by Doksum's shift function (`0.1..=0.9`).
pub const SHIFT_FUNCTION_DECILES: [f64; 9] = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9];

/// Single decile row of Doksum's (1974) shift function.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShiftFunctionDecile {
    /// Decile probability `q` in `{0.1, 0.2, ..., 0.9}`.
    pub quantile: f64,
    /// Harrell–Davis (1982) quantile estimate for group A at `q`.
    pub group_a_quantile: f64,
    /// Harrell–Davis (1982) quantile estimate for group B at `q`.
    pub group_b_quantile: f64,
    /// Shift difference `group_a_quantile - group_b_quantile`.
    pub difference: f64,
    /// Bootstrap standard error of `difference` across the `B` resamples.
    pub bootstrap_se: f64,
    /// Lower endpoint of the simultaneous `(1 - alpha)` confidence band.
    pub ci_lower: f64,
    /// Upper endpoint of the simultaneous `(1 - alpha)` confidence band.
    pub ci_upper: f64,
    /// `true` when the simultaneous confidence band strictly excludes zero (`ci_lower > 0` or `ci_upper < 0`).
    pub excludes_zero: bool,
}

/// Complete Doksum (1974) decile shift function result with simultaneous bootstrap confidence bands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShiftFunctionResult {
    /// Active sample size in group A (`n_a >= 2`).
    pub n_a: usize,
    /// Active sample size in group B (`n_b >= 2`).
    pub n_b: usize,
    /// Nominal simultaneous family-wise confidence level percentage (for example `95.0`).
    pub confidence_percent: f64,
    /// Number of bootstrap resamples `B` executed.
    pub resamples: u32,
    /// Deterministic 64-bit RNG seed used for bootstrap resampling.
    pub seed: u64,
    /// Simultaneous sup-*t* critical multiplier `c_sim` calibrated at family-wise `1 - alpha`
    /// across all nine deciles (`0.0` when all decile bootstrap SEs are zero).
    pub simultaneous_critical_value: f64,
    /// Ordered decile comparisons for `q = 0.1, 0.2, ..., 0.9`.
    pub deciles: Vec<ShiftFunctionDecile>,
}

/// Compute Doksum's (1974) shift function across the nine deciles `0.1..=0.9` between two
/// independent finite samples using Harrell–Davis (1982) quantiles and a deterministic
/// studentized sup-*t* bootstrap simultaneous confidence band (Doksum & Sievers 1976;
/// Wilcox 1995; Montiel Olea & Plagborg-Møller 2019).
///
/// Requires `n_a >= 2` and `n_b >= 2` finite observations within the shared bootstrap memory/work
/// budgets ([`MAX_BOOTSTRAP_SAMPLE_SIZE`], [`MAX_BOOTSTRAP_RESAMPLE_WORK`]).
///
/// # Errors
///
/// Returns [`StatsError::EmptyInput`], [`StatsError::Math`],
/// [`StatsError::InsufficientSampleSize`] (`n < 2`), or [`StatsError::InvalidParameter`] when
/// `boot_spec` or sample size exceeds the bounded bootstrap budget.
pub fn doksum_shift_function(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    boot_spec: BootstrapCiSpec,
) -> Result<ShiftFunctionResult, StatsError> {
    match doksum_shift_function_cancellable(group_a, group_b, confidence, boot_spec, None) {
        Ok(res) => Ok(res),
        Err(crate::CancellableStatsError::Stats(e)) => Err(e),
        Err(crate::CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "shift_function_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`doksum_shift_function`].
pub fn doksum_shift_function_cancellable(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    boot_spec: BootstrapCiSpec,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<ShiftFunctionResult, crate::CancellableStatsError> {
    if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
        return Err(crate::CancellableStatsError::Cancelled);
    }
    validate_finite_slice(group_a)?;
    validate_finite_slice(group_b)?;
    validate_bootstrap_spec(boot_spec)?;

    let n_a = group_a.len();
    let n_b = group_b.len();
    if n_a < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Doksum shift function (group A)", required: 2, actual: n_a }.into());
    }
    if n_b < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Doksum shift function (group B)", required: 2, actual: n_b }.into());
    }
    let max_n = n_a.max(n_b);
    if max_n > MAX_BOOTSTRAP_SAMPLE_SIZE {
        return Err(StatsError::InvalidParameter { name: "bootstrap_sample_size", value: max_n as f64 }.into());
    }
    let b_count = boot_spec.resamples as usize;
    let work = u64::from(boot_spec.resamples).saturating_mul((n_a + n_b) as u64);
    if work > MAX_BOOTSTRAP_RESAMPLE_WORK {
        return Err(StatsError::InvalidParameter { name: "bootstrap_work_budget", value: work as f64 }.into());
    }

    let sorted_a = sorted_finite(group_a);
    let sorted_b = sorted_finite(group_b);

    let mut weights_a: Vec<Vec<f64>> = Vec::with_capacity(SHIFT_FUNCTION_DECILES.len());
    let mut weights_b: Vec<Vec<f64>> = Vec::with_capacity(SHIFT_FUNCTION_DECILES.len());
    let mut obs_qa = [0.0_f64; 9];
    let mut obs_qb = [0.0_f64; 9];
    let mut obs_diff = [0.0_f64; 9];

    for (m, &q) in SHIFT_FUNCTION_DECILES.iter().enumerate() {
        let wa = harrell_davis_weights(n_a, q)?;
        let wb = harrell_davis_weights(n_b, q)?;
        let qa = harrell_davis_dot_sorted(&sorted_a, &wa)?;
        let qb = harrell_davis_dot_sorted(&sorted_b, &wb)?;
        let diff = if values_equal_within_rounding(qa, qb) { 0.0 } else { qa - qb };
        if !diff.is_finite() {
            return Err(StatsError::InvalidParameter { name: "shift_function_difference", value: diff }.into());
        }
        obs_qa[m] = qa;
        obs_qb[m] = qb;
        obs_diff[m] = diff;
        weights_a.push(wa);
        weights_b.push(wb);
    }

    let mut rng = DeterministicRng::from_seed(boot_spec.seed);
    let mut buf_a = vec![0.0_f64; n_a];
    let mut buf_b = vec![0.0_f64; n_b];
    let mut boot_diffs: [Vec<f64>; 9] = std::array::from_fn(|_| Vec::with_capacity(b_count));

    for rep in 0..b_count {
        if (rep & 63) == 0 && curvebook_stats_core::is_cancelled(cancelled) {
            return Err(crate::CancellableStatsError::Cancelled);
        }
        for slot in &mut buf_a {
            let idx = rng.gen_index(n_a).ok_or(StatsError::EmptyInput)?;
            *slot = group_a[idx];
        }
        for slot in &mut buf_b {
            let idx = rng.gen_index(n_b).ok_or(StatsError::EmptyInput)?;
            *slot = group_b[idx];
        }
        buf_a.sort_unstable_by(f64::total_cmp);
        buf_b.sort_unstable_by(f64::total_cmp);
        for m in 0..SHIFT_FUNCTION_DECILES.len() {
            let qa_b = harrell_davis_dot_sorted(&buf_a, &weights_a[m])?;
            let qb_b = harrell_davis_dot_sorted(&buf_b, &weights_b[m])?;
            let diff_b = qa_b - qb_b;
            if !diff_b.is_finite() {
                return Err(StatsError::InvalidParameter { name: "shift_function_resample_difference", value: diff_b }.into());
            }
            boot_diffs[m].push(diff_b);
        }
    }

    let mut boot_se = [0.0_f64; 9];
    let mut any_positive_se = false;
    for m in 0..SHIFT_FUNCTION_DECILES.len() {
        if !curvebook_math::varies_only_by_rounding(&boot_diffs[m]) {
            let sd = SummaryMoments::from_slice(&boot_diffs[m])?.sample_sd().unwrap_or(0.0);
            if sd.is_finite() && sd > 0.0 {
                boot_se[m] = sd;
                any_positive_se = true;
            }
        }
    }

    let simultaneous_critical_value = if any_positive_se {
        let mut max_t: Vec<f64> = Vec::with_capacity(b_count);
        for b in 0..b_count {
            let mut sup = 0.0_f64;
            for m in 0..SHIFT_FUNCTION_DECILES.len() {
                let se = boot_se[m];
                if se > 0.0 {
                    let t = (boot_diffs[m][b] - obs_diff[m]).abs() / se;
                    if t.is_finite() && t > sup {
                        sup = t;
                    }
                }
            }
            max_t.push(sup);
        }
        max_t.sort_unstable_by(f64::total_cmp);
        let target_p = 1.0 - confidence.alpha();
        quantile_sorted(&max_t, target_p).ok_or(StatsError::EmptyInput)?
    } else {
        0.0
    };

    let mut deciles = Vec::with_capacity(SHIFT_FUNCTION_DECILES.len());
    for (m, &q) in SHIFT_FUNCTION_DECILES.iter().enumerate() {
        let half = simultaneous_critical_value * boot_se[m];
        let ci_lower = obs_diff[m] - half;
        let ci_upper = obs_diff[m] + half;
        if !ci_lower.is_finite() || !ci_upper.is_finite() {
            let bad = if !ci_lower.is_finite() { ci_lower } else { ci_upper };
            return Err(StatsError::InvalidParameter { name: "shift_function_ci", value: bad }.into());
        }
        let excludes_zero = ci_lower > 0.0 || ci_upper < 0.0;
        deciles.push(ShiftFunctionDecile {
            quantile: q,
            group_a_quantile: obs_qa[m],
            group_b_quantile: obs_qb[m],
            difference: obs_diff[m],
            bootstrap_se: boot_se[m],
            ci_lower,
            ci_upper,
            excludes_zero,
        });
    }

    Ok(ShiftFunctionResult {
        n_a,
        n_b,
        confidence_percent: confidence.percent(),
        resamples: boot_spec.resamples,
        seed: boot_spec.seed,
        simultaneous_critical_value,
        deciles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_cases_and_tied_groups() {
        let spec = BootstrapCiSpec { resamples: 200, seed: 42, ..BootstrapCiSpec::default() };
        assert!(doksum_shift_function(&[], &[1.0, 2.0], ConfidenceLevel::DEFAULT_95, spec).is_err());
        assert!(doksum_shift_function(&[1.0], &[1.0, 2.0], ConfidenceLevel::DEFAULT_95, spec).is_err());
        assert!(doksum_shift_function(&[1.0, 2.0], &[1.0], ConfidenceLevel::DEFAULT_95, spec).is_err());
        assert!(doksum_shift_function(&[1.0, f64::NAN], &[1.0, 2.0], ConfidenceLevel::DEFAULT_95, spec).is_err());

        // All-tied groups: constant shift of +3.0 with zero SE and exact [3.0, 3.0] band.
        let tied = doksum_shift_function(&[5.0, 5.0, 5.0, 5.0], &[2.0, 2.0, 2.0, 2.0], ConfidenceLevel::DEFAULT_95, spec).unwrap();
        assert_eq!(tied.deciles.len(), 9);
        assert_eq!(tied.simultaneous_critical_value, 0.0);
        for d in &tied.deciles {
            assert_eq!(d.difference, 3.0);
            assert_eq!(d.bootstrap_se, 0.0);
            assert_eq!(d.ci_lower, 3.0);
            assert_eq!(d.ci_upper, 3.0);
            assert!(d.excludes_zero);
        }
    }

    #[test]
    fn pure_location_shift_and_scale_difference_semantics() {
        let b = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
        let a_shifted: Vec<f64> = b.iter().map(|&x| x + 5.0).collect();
        let spec = BootstrapCiSpec { resamples: 400, seed: 7, ..BootstrapCiSpec::default() };
        let res = doksum_shift_function(&a_shifted, &b, ConfidenceLevel::DEFAULT_95, spec).unwrap();
        assert!(res.simultaneous_critical_value > 1.96, "simultaneous critical value should exceed pointwise normal 1.96");
        for d in &res.deciles {
            assert!((d.difference - 5.0).abs() < 1e-12, "expected constant shift 5.0, got {}", d.difference);
            assert!(d.ci_lower < d.difference && d.difference < d.ci_upper);
        }

        // Pure scale difference around 0: A has wider spread than B.
        let b_narrow = [-2.0, -1.5, -1.0, -0.5, 0.0, 0.0, 0.5, 1.0, 1.5, 2.0];
        let a_wide: Vec<f64> = b_narrow.iter().map(|&x| x * 4.0).collect();
        let spread = doksum_shift_function(&a_wide, &b_narrow, ConfidenceLevel::DEFAULT_95, spec).unwrap();
        assert!(spread.deciles[0].difference < -3.0, "lower decile should be negative");
        assert!(spread.deciles[4].difference.abs() < 1e-12, "median difference should be 0");
        assert!(spread.deciles[8].difference > 3.0, "upper decile should be positive");
    }

    #[test]
    fn overflow_in_shift_differences_or_ci_bounds_returns_typed_error() {
        let spec = BootstrapCiSpec { resamples: 200, seed: 11, ..BootstrapCiSpec::default() };
        // Opposite-sign extreme values overflow qa - qb to +Inf.
        let a_hi = [1.0e308, 1.0e308, 1.1e308, 1.2e308];
        let b_lo = [-1.0e308, -1.0e308, -1.1e308, -1.2e308];
        assert!(matches!(
            doksum_shift_function(&a_hi, &b_lo, ConfidenceLevel::DEFAULT_95, spec),
            Err(StatsError::InvalidParameter { name: "shift_function_difference", .. })
        ));
        // Finite observed difference near f64::MAX whose resample difference or CI bound overflows to +Inf.
        let a_edge = [0.2e308, 0.8e308, 0.9e308, 1.1e308, 1.2e308];
        let b_edge = [-1.2e308, -1.1e308, -0.5e308, -0.4e308, -0.2e308];
        assert!(matches!(
            doksum_shift_function(&a_edge, &b_edge, ConfidenceLevel::DEFAULT_95, spec),
            Err(StatsError::InvalidParameter { name: "shift_function_resample_difference" | "shift_function_ci", .. })
        ));
    }

    #[test]
    fn shift_function_treats_one_ulp_pair_as_zero_shift() {
        let a = vec![0.3; 10];
        let b = vec![0.1_f64 + 0.2_f64; 10];
        let spec = BootstrapCiSpec { resamples: 200, seed: 42, ..BootstrapCiSpec::default() };
        let res = doksum_shift_function(&a, &b, ConfidenceLevel::DEFAULT_95, spec).expect("ulp shift");
        assert_eq!(res.simultaneous_critical_value, 0.0);
        for d in &res.deciles {
            assert_eq!(d.difference, 0.0);
            assert_eq!(d.bootstrap_se, 0.0);
            assert!(!d.excludes_zero);
        }
    }
}

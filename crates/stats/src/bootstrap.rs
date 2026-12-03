//! Deterministic seeded nonparametric bootstrap confidence intervals (Percentile and BCa).
//!
//! Provides a shared, bounded, platform-deterministic resampling engine built on
//! [`curvebook_math::rng::DeterministicRng`] for one-sample, unpaired two-sample, and paired
//! statistics, together with convenience kernels for the sample mean, sample median, two-group
//! mean difference, two-group median difference, Hedges' *g*, and Cliff's *delta*.
//!
//! # References
//!
//! - Efron, B. (1987). Better bootstrap confidence intervals. *Journal of the American
//!   Statistical Association*, 82(397), 171-185. `doi:10.1080/01621459.1987.10478410`.
//! - Efron, B., & Tibshirani, R. J. (1993). *An Introduction to the Bootstrap*. Chapman & Hall/CRC.
//!   Ch. 13-14. `doi:10.1201/9780429246593`.
//! - DiCiccio, T. J., & Efron, B. (1996). Bootstrap confidence intervals. *Statistical Science*,
//!   11(3), 189-228. `doi:10.1214/ss/1032280214`.
//! - Hedges, L. V. (1981). Distribution theory for Glass's estimator of effect size and related
//!   estimators. *Journal of Educational Statistics*, 6(2), 107-128.
//!   `doi:10.3102/10769986006002107`.
//! - Cliff, N. (1993). Dominance statistics: Ordinal analyses to answer ordinal questions.
//!   *Psychological Bulletin*, 114(3), 494-509. `doi:10.1037/0033-2909.114.3.494`.

use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec};
use curvebook_math::dist::{norm_cdf, norm_ppf};
use curvebook_math::rng::DeterministicRng;
use curvebook_math::sum::{NeumaierSum, SummaryMoments};
use curvebook_math::{ConfidenceLevel, SafeClamp};
use serde::{Deserialize, Serialize};

use crate::column::hedges_j_factor;
use crate::common::{quantile_sorted, sorted_finite, validate_finite_slice};
use crate::error::StatsError;

/// Exact BCa bias-correction, acceleration, and adjusted quantile probabilities.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BcaParameters {
    /// Median bias-correction constant `z_0 = Phi^{-1}(#{theta*_b < theta_hat} / B)`.
    pub z0: f64,
    /// Jackknife acceleration constant `a`.
    pub acceleration: f64,
    /// Lower adjusted quantile probability `alpha_1` in `(0, 1)`.
    pub alpha1: f64,
    /// Upper adjusted quantile probability `alpha_2` in `(0, 1)`.
    pub alpha2: f64,
}

/// Result of a deterministic nonparametric bootstrap confidence interval calculation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BootstrapCiResult {
    /// Point estimate evaluated on the original observed sample.
    pub estimate: f64,
    /// Lower endpoint of the bootstrap confidence interval.
    pub lower: f64,
    /// Upper endpoint of the bootstrap confidence interval.
    pub upper: f64,
    /// Bootstrap standard error (sample SD of the `B` bootstrap replicates).
    pub bootstrap_se: f64,
    /// Bootstrap interval method (`Percentile` or `Bca`).
    pub method: BootstrapCiMethod,
    /// Number of bootstrap resamples `B` executed.
    pub resamples: u32,
    /// Deterministic 64-bit RNG seed used for exact reproducibility.
    pub seed: u64,
    /// Nominal confidence level percentage (for example `95.0`).
    pub confidence_percent: f64,
    /// BCa median bias-correction constant `z_0` (`Some` for `Bca`, `None` for `Percentile`).
    pub bias_correction_z0: Option<f64>,
    /// BCa jackknife acceleration constant `a` (`Some` for `Bca`, `None` for `Percentile`).
    pub acceleration_a: Option<f64>,
}

/// Bundle of two-group bootstrap confidence intervals for location and effect-size contrasts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwoGroupBootstrapSummary {
    /// Bootstrap CI for the mean difference `mean(A) - mean(B)` (or `mean(A - B)` when paired).
    pub mean_difference: Result<BootstrapCiResult, String>,
    /// Bootstrap CI for the median difference `median(A) - median(B)` (or `median(A - B)` when paired).
    pub median_difference: Result<BootstrapCiResult, String>,
    /// Bootstrap CI for Hedges' small-sample bias-corrected *g* (unpaired `g` or paired `g_z`).
    pub hedges_g: Result<BootstrapCiResult, String>,
    /// Bootstrap CI for Cliff's dominance *delta* (unpaired two-group comparisons; `None` for paired designs).
    pub cliffs_delta: Option<Result<BootstrapCiResult, String>>,
    /// Specification used (`method`, `resamples`, `seed`).
    pub spec: BootstrapCiSpec,
}

/// Validate that [`BootstrapCiSpec::resamples`] lies within the bounded budget
/// `BootstrapCiSpec::MIN_RESAMPLES..=BootstrapCiSpec::MAX_RESAMPLES`.
pub fn validate_bootstrap_spec(spec: BootstrapCiSpec) -> Result<(), StatsError> {
    if !(BootstrapCiSpec::MIN_RESAMPLES..=BootstrapCiSpec::MAX_RESAMPLES).contains(&spec.resamples) {
        return Err(StatsError::InvalidParameter { name: "bootstrap_resamples", value: f64::from(spec.resamples) });
    }
    Ok(())
}

/// Compute the one-sample jackknife acceleration constant
/// `a = sum((theta_bar - theta_i)^3) / (6 * (sum((theta_bar - theta_i)^2))^(3/2))`
/// (Efron 1987; Efron & Tibshirani 1993, eq. 14.15).
///
/// Returns `Ok(0.0)` when all jackknife estimates are identical (zero jackknife variance, e.g.
/// discrete median ties where leave-one-out leaves the median unchanged) so BCa smoothly
/// reduces to the bias-corrected (BC) interval whenever the bootstrap distribution itself has
/// non-degenerate spread.
pub fn bca_jackknife_acceleration(jackknife_estimates: &[f64]) -> Result<f64, StatsError> {
    validate_finite_slice(jackknife_estimates)?;
    let n = jackknife_estimates.len();
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "BCa jackknife acceleration", required: 2, actual: n });
    }
    let mean = SummaryMoments::from_slice(jackknife_estimates)?.mean;
    let mut sum_sq = NeumaierSum::new();
    let mut sum_cu = NeumaierSum::new();
    for &theta_i in jackknife_estimates {
        let u = mean - theta_i;
        let u2 = u * u;
        sum_sq.add(u2);
        sum_cu.add(u2 * u);
    }
    let s2 = sum_sq.total();
    let s3 = sum_cu.total();
    if !s2.is_finite() || !s3.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bca_jackknife_moments", value: s2 });
    }
    if s2 <= 0.0 {
        return Ok(0.0);
    }
    let denom = 6.0 * s2.powf(1.5);
    if !denom.is_finite() || denom <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "bca_jackknife_denominator", value: denom });
    }
    let a = s3 / denom;
    if !a.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bca_acceleration", value: a });
    }
    Ok(a)
}

/// Compute the two-sample independent jackknife acceleration constant (Efron & Tibshirani 1993;
/// DiCiccio & Efron 1996) from the leave-one-out replicate vectors for groups `A` and `B`.
pub fn bca_two_sample_jackknife_acceleration(jack_a: &[f64], jack_b: &[f64]) -> Result<f64, StatsError> {
    validate_finite_slice(jack_a)?;
    validate_finite_slice(jack_b)?;
    let na = jack_a.len();
    let nb = jack_b.len();
    if na < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "BCa two-sample jackknife (group A)", required: 2, actual: na });
    }
    if nb < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "BCa two-sample jackknife (group B)", required: 2, actual: nb });
    }
    let mean_a = SummaryMoments::from_slice(jack_a)?.mean;
    let mean_b = SummaryMoments::from_slice(jack_b)?.mean;
    let na_f = na as f64;
    let nb_f = nb as f64;
    let scale_a = na_f - 1.0;
    let scale_b = nb_f - 1.0;

    let mut sq_a = NeumaierSum::new();
    let mut cu_a = NeumaierSum::new();
    for &t in jack_a {
        let infl = scale_a * (mean_a - t);
        let i2 = infl * infl;
        sq_a.add(i2);
        cu_a.add(i2 * infl);
    }

    let mut sq_b = NeumaierSum::new();
    let mut cu_b = NeumaierSum::new();
    for &t in jack_b {
        let infl = scale_b * (mean_b - t);
        let i2 = infl * infl;
        sq_b.add(i2);
        cu_b.add(i2 * infl);
    }

    let s2 = sq_a.total() / (na_f * na_f) + sq_b.total() / (nb_f * nb_f);
    let s3 = cu_a.total() / (na_f * na_f * na_f) + cu_b.total() / (nb_f * nb_f * nb_f);
    if !s2.is_finite() || !s3.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bca_two_sample_jackknife", value: s2 });
    }
    if s2 <= 0.0 {
        return Ok(0.0);
    }
    let denom = 6.0 * s2.powf(1.5);
    if !denom.is_finite() || denom <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "bca_two_sample_denominator", value: denom });
    }
    let a = s3 / denom;
    if !a.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bca_acceleration", value: a });
    }
    Ok(a)
}

/// Compute exact BCa bias correction `z_0` and adjusted quantile levels `(alpha_1, alpha_2)`
/// given `prop_less = count(theta*_b < theta_hat) / B`, jackknife `acceleration`, and nominal
/// `confidence` (Efron 1987, eq. 1.7-1.9; DiCiccio & Efron 1996).
///
/// Returns [`StatsError::ZeroVariance`] when `prop_less <= 0.0` or `prop_less >= 1.0` (e.g.
/// constant data where `z_0 = Phi^{-1}(prop_less)` would be infinite).
pub fn bca_adjusted_quantiles(prop_less: f64, acceleration: f64, confidence: ConfidenceLevel) -> Result<BcaParameters, StatsError> {
    if !prop_less.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bca_prop_less", value: prop_less });
    }
    if !acceleration.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bca_acceleration", value: acceleration });
    }
    if prop_less <= 0.0 || prop_less >= 1.0 {
        return Err(StatsError::ZeroVariance { context: "bootstrap BCa bias correction (degenerate bootstrap distribution)" });
    }
    let z0 = norm_ppf(prop_less)?;
    if !z0.is_finite() {
        return Err(StatsError::ZeroVariance { context: "bootstrap BCa bias correction (non-finite z0)" });
    }
    let alpha = confidence.alpha();
    let z_lo = norm_ppf(0.5 * alpha)?;
    let z_hi = norm_ppf(1.0 - 0.5 * alpha)?;

    let denom_lo = 1.0 - acceleration * (z0 + z_lo);
    let denom_hi = 1.0 - acceleration * (z0 + z_hi);
    if !denom_lo.is_finite() || denom_lo <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "bca_acceleration_denominator_lo", value: denom_lo });
    }
    if !denom_hi.is_finite() || denom_hi <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "bca_acceleration_denominator_hi", value: denom_hi });
    }

    let arg_lo = z0 + (z0 + z_lo) / denom_lo;
    let arg_hi = z0 + (z0 + z_hi) / denom_hi;
    if !arg_lo.is_finite() || !arg_hi.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bca_adjusted_z", value: arg_lo });
    }
    let alpha1 = norm_cdf(arg_lo).clamp_or_lo(0.0, 1.0);
    let alpha2 = norm_cdf(arg_hi).clamp_or_lo(0.0, 1.0);
    Ok(BcaParameters { z0, acceleration, alpha1, alpha2 })
}

fn finalize_bootstrap_interval(
    estimate: f64,
    mut replicates: Vec<f64>,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    acceleration: Option<f64>,
) -> Result<BootstrapCiResult, StatsError> {
    if !estimate.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bootstrap_estimate", value: estimate });
    }
    let b = replicates.len();
    if b < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "bootstrap replicates", required: 2, actual: b });
    }
    let moments = SummaryMoments::from_slice(&replicates)?;
    let bootstrap_se = moments.sample_sd().unwrap_or(0.0);
    replicates.sort_by(f64::total_cmp);

    let (alpha1, alpha2, bias_correction_z0, acceleration_a) = match spec.method {
        BootstrapCiMethod::Percentile => {
            let half_alpha = 0.5 * confidence.alpha();
            (half_alpha, 1.0 - half_alpha, None, None)
        }
        BootstrapCiMethod::Bca => {
            let count_less = replicates.iter().filter(|&&v| v < estimate).count();
            let prop_less = (count_less as f64) / (b as f64);
            let accel = acceleration.ok_or(StatsError::InvalidParameter { name: "bca_acceleration", value: f64::NAN })?;
            let params = bca_adjusted_quantiles(prop_less, accel, confidence)?;
            (params.alpha1, params.alpha2, Some(params.z0), Some(params.acceleration))
        }
    };

    let lo = quantile_sorted(&replicates, alpha1).ok_or(StatsError::EmptyInput)?;
    let hi = quantile_sorted(&replicates, alpha2).ok_or(StatsError::EmptyInput)?;
    if !lo.is_finite() || !hi.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bootstrap_ci_bound", value: lo });
    }
    let (lower, upper) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    Ok(BootstrapCiResult {
        estimate,
        lower,
        upper,
        bootstrap_se,
        method: spec.method,
        resamples: spec.resamples,
        seed: spec.seed,
        confidence_percent: confidence.percent(),
        bias_correction_z0,
        acceleration_a,
    })
}

/// Compute a deterministic one-sample bootstrap confidence interval (`Percentile` or `Bca`)
/// for an arbitrary scalar statistic `stat: Fn(&[f64]) -> Result<f64, StatsError>`.
pub fn bootstrap_ci_one_sample<F>(
    values: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    stat: F,
) -> Result<BootstrapCiResult, StatsError>
where
    F: Fn(&[f64]) -> Result<f64, StatsError>,
{
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(values)?;
    let n = values.len();
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "bootstrap CI", required: 2, actual: n });
    }

    let estimate = stat(values)?;
    if !estimate.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bootstrap_estimate", value: estimate });
    }

    let b = spec.resamples as usize;
    let mut rng = DeterministicRng::from_seed(spec.seed);
    let mut sample_buf = vec![0.0_f64; n];
    let mut replicates = Vec::with_capacity(b);
    for _ in 0..b {
        for slot in &mut sample_buf {
            let idx = rng.gen_index(n).ok_or(StatsError::EmptyInput)?;
            *slot = values[idx];
        }
        let val = stat(&sample_buf)?;
        if !val.is_finite() {
            return Err(StatsError::InvalidParameter { name: "bootstrap_resample_stat", value: val });
        }
        replicates.push(val);
    }

    let acceleration = match spec.method {
        BootstrapCiMethod::Percentile => None,
        BootstrapCiMethod::Bca => {
            let mut jack_buf = Vec::with_capacity(n - 1);
            let mut jack_estimates = Vec::with_capacity(n);
            for skip in 0..n {
                jack_buf.clear();
                for (idx, &v) in values.iter().enumerate() {
                    if idx != skip {
                        jack_buf.push(v);
                    }
                }
                let val = stat(&jack_buf)?;
                if !val.is_finite() {
                    return Err(StatsError::InvalidParameter { name: "bootstrap_jackknife_stat", value: val });
                }
                jack_estimates.push(val);
            }
            Some(bca_jackknife_acceleration(&jack_estimates)?)
        }
    };

    finalize_bootstrap_interval(estimate, replicates, confidence, spec, acceleration)
}

/// Compute a deterministic unpaired two-sample bootstrap confidence interval (`Percentile` or `Bca`),
/// resampling `group_a` and `group_b` independently with replacement.
pub fn bootstrap_ci_two_sample<F>(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    stat: F,
) -> Result<BootstrapCiResult, StatsError>
where
    F: Fn(&[f64], &[f64]) -> Result<f64, StatsError>,
{
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(group_a)?;
    validate_finite_slice(group_b)?;
    let na = group_a.len();
    let nb = group_b.len();
    if na < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "two-sample bootstrap CI (group A)", required: 2, actual: na });
    }
    if nb < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "two-sample bootstrap CI (group B)", required: 2, actual: nb });
    }

    let estimate = stat(group_a, group_b)?;
    if !estimate.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bootstrap_estimate", value: estimate });
    }

    let b = spec.resamples as usize;
    let mut rng = DeterministicRng::from_seed(spec.seed);
    let mut buf_a = vec![0.0_f64; na];
    let mut buf_b = vec![0.0_f64; nb];
    let mut replicates = Vec::with_capacity(b);
    for _ in 0..b {
        for slot in &mut buf_a {
            let idx = rng.gen_index(na).ok_or(StatsError::EmptyInput)?;
            *slot = group_a[idx];
        }
        for slot in &mut buf_b {
            let idx = rng.gen_index(nb).ok_or(StatsError::EmptyInput)?;
            *slot = group_b[idx];
        }
        let val = stat(&buf_a, &buf_b)?;
        if !val.is_finite() {
            return Err(StatsError::InvalidParameter { name: "bootstrap_resample_stat", value: val });
        }
        replicates.push(val);
    }

    let acceleration = match spec.method {
        BootstrapCiMethod::Percentile => None,
        BootstrapCiMethod::Bca => {
            let mut jack_a_buf = Vec::with_capacity(na - 1);
            let mut jack_a = Vec::with_capacity(na);
            for skip in 0..na {
                jack_a_buf.clear();
                for (idx, &v) in group_a.iter().enumerate() {
                    if idx != skip {
                        jack_a_buf.push(v);
                    }
                }
                let val = stat(&jack_a_buf, group_b)?;
                if !val.is_finite() {
                    return Err(StatsError::InvalidParameter { name: "bootstrap_jackknife_stat", value: val });
                }
                jack_a.push(val);
            }
            let mut jack_b_buf = Vec::with_capacity(nb - 1);
            let mut jack_b = Vec::with_capacity(nb);
            for skip in 0..nb {
                jack_b_buf.clear();
                for (idx, &v) in group_b.iter().enumerate() {
                    if idx != skip {
                        jack_b_buf.push(v);
                    }
                }
                let val = stat(group_a, &jack_b_buf)?;
                if !val.is_finite() {
                    return Err(StatsError::InvalidParameter { name: "bootstrap_jackknife_stat", value: val });
                }
                jack_b.push(val);
            }
            Some(bca_two_sample_jackknife_acceleration(&jack_a, &jack_b)?)
        }
    };

    finalize_bootstrap_interval(estimate, replicates, confidence, spec, acceleration)
}

/// Compute a deterministic paired two-sample bootstrap confidence interval (`Percentile` or `Bca`),
/// resampling matched pairs `(a_i, b_i)` jointly with replacement.
pub fn bootstrap_ci_paired<F>(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    stat: F,
) -> Result<BootstrapCiResult, StatsError>
where
    F: Fn(&[f64], &[f64]) -> Result<f64, StatsError>,
{
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(group_a)?;
    validate_finite_slice(group_b)?;
    if group_a.len() != group_b.len() {
        return Err(StatsError::DimensionMismatch { expected: group_a.len(), actual: group_b.len() });
    }
    let n = group_a.len();
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "paired bootstrap CI", required: 2, actual: n });
    }

    let estimate = stat(group_a, group_b)?;
    if !estimate.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bootstrap_estimate", value: estimate });
    }

    let b = spec.resamples as usize;
    let mut rng = DeterministicRng::from_seed(spec.seed);
    let mut buf_a = vec![0.0_f64; n];
    let mut buf_b = vec![0.0_f64; n];
    let mut replicates = Vec::with_capacity(b);
    for _ in 0..b {
        for i in 0..n {
            let idx = rng.gen_index(n).ok_or(StatsError::EmptyInput)?;
            buf_a[i] = group_a[idx];
            buf_b[i] = group_b[idx];
        }
        let val = stat(&buf_a, &buf_b)?;
        if !val.is_finite() {
            return Err(StatsError::InvalidParameter { name: "bootstrap_resample_stat", value: val });
        }
        replicates.push(val);
    }

    let acceleration = match spec.method {
        BootstrapCiMethod::Percentile => None,
        BootstrapCiMethod::Bca => {
            let mut jack_a = Vec::with_capacity(n - 1);
            let mut jack_b = Vec::with_capacity(n - 1);
            let mut jack_estimates = Vec::with_capacity(n);
            for skip in 0..n {
                jack_a.clear();
                jack_b.clear();
                for idx in 0..n {
                    if idx != skip {
                        jack_a.push(group_a[idx]);
                        jack_b.push(group_b[idx]);
                    }
                }
                let val = stat(&jack_a, &jack_b)?;
                if !val.is_finite() {
                    return Err(StatsError::InvalidParameter { name: "bootstrap_jackknife_stat", value: val });
                }
                jack_estimates.push(val);
            }
            Some(bca_jackknife_acceleration(&jack_estimates)?)
        }
    };

    finalize_bootstrap_interval(estimate, replicates, confidence, spec, acceleration)
}

// ============================================================================
// Standard Scalar Statistic Kernels
// ============================================================================

/// Sample arithmetic mean statistic kernel for bootstrap resampling.
pub fn sample_mean_stat(values: &[f64]) -> Result<f64, StatsError> {
    Ok(SummaryMoments::from_slice(values)?.mean)
}

/// Sample median statistic kernel for bootstrap resampling.
pub fn sample_median_stat(values: &[f64]) -> Result<f64, StatsError> {
    if values.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let sorted = sorted_finite(values);
    quantile_sorted(&sorted, 0.5).ok_or(StatsError::EmptyInput)
}

/// Unpaired two-group mean difference `mean(A) - mean(B)`.
pub fn two_group_mean_diff_stat(a: &[f64], b: &[f64]) -> Result<f64, StatsError> {
    let ma = SummaryMoments::from_slice(a)?.mean;
    let mb = SummaryMoments::from_slice(b)?.mean;
    Ok(ma - mb)
}

/// Unpaired two-group median difference `median(A) - median(B)`.
pub fn two_group_median_diff_stat(a: &[f64], b: &[f64]) -> Result<f64, StatsError> {
    Ok(sample_median_stat(a)? - sample_median_stat(b)?)
}

/// Unpaired two-group Hedges' small-sample bias-corrected *g* (`J(n_a + n_b - 2) * (mean_a - mean_b) / s_pooled`; Hedges 1981).
pub fn two_group_hedges_g_stat(a: &[f64], b: &[f64]) -> Result<f64, StatsError> {
    let ma = SummaryMoments::from_slice(a)?;
    let mb = SummaryMoments::from_slice(b)?;
    let na = a.len();
    let nb = b.len();
    if na < 2 || nb < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Hedges' g bootstrap", required: 2, actual: na.min(nb) });
    }
    let df = (na + nb - 2) as f64;
    let s_pooled_sq = (ma.css + mb.css) / df;
    if !s_pooled_sq.is_finite() || s_pooled_sq <= 0.0 {
        return Err(StatsError::ZeroVariance { context: "Hedges' g pooled SD" });
    }
    let d = (ma.mean - mb.mean) / s_pooled_sq.sqrt();
    let j = hedges_j_factor(df)?;
    Ok(j * d)
}

/// Paired Hedges' small-sample bias-corrected `g_z` (`J(n - 1) * mean(A - B) / sd(A - B)`; Hedges 1981).
pub fn paired_hedges_gz_stat(a: &[f64], b: &[f64]) -> Result<f64, StatsError> {
    if a.len() != b.len() {
        return Err(StatsError::DimensionMismatch { expected: a.len(), actual: b.len() });
    }
    let n = a.len();
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "paired Hedges' gz bootstrap", required: 2, actual: n });
    }
    let diffs: Vec<f64> = a.iter().zip(b.iter()).map(|(&x, &y)| x - y).collect();
    let m = SummaryMoments::from_slice(&diffs)?;
    let sd = m.sample_sd()?;
    if !sd.is_finite() || sd <= 0.0 {
        return Err(StatsError::ZeroVariance { context: "paired Hedges' gz SD" });
    }
    let j = hedges_j_factor((n - 1) as f64)?;
    Ok(j * (m.mean / sd))
}

/// Unpaired Cliff's dominance *delta* `(count(a_i > b_j) - count(a_i < b_j)) / (n_a * n_b)` in `[-1, 1]` (Cliff 1993).
pub fn two_group_cliffs_delta_stat(a: &[f64], b: &[f64]) -> Result<f64, StatsError> {
    if a.is_empty() || b.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let mut b_sorted = sorted_finite(b);
    if b_sorted.len() != b.len() {
        return Err(StatsError::InvalidParameter { name: "cliffs_delta_b", value: f64::NAN });
    }
    let mut gt: u64 = 0;
    let mut lt: u64 = 0;
    for &x in a {
        if !x.is_finite() {
            return Err(StatsError::InvalidParameter { name: "cliffs_delta_a", value: x });
        }
        let lo = b_sorted.partition_point(|&y| y < x);
        let hi = b_sorted.partition_point(|&y| y <= x);
        gt += lo as u64;
        lt += (b_sorted.len() - hi) as u64;
    }
    // Keep clippy happy when `b_sorted` is not mutated after sorting.
    let _ = &mut b_sorted;
    let denom = (a.len() as f64) * (b.len() as f64);
    Ok(((gt as f64) - (lt as f64)) / denom)
}

/// Compute bootstrap CIs for unpaired two-group mean difference, median difference, Hedges' *g*,
/// and Cliff's *delta* using distinct deterministic sub-seeds derived from `spec.seed`.
pub fn bootstrap_two_group_unpaired(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<TwoGroupBootstrapSummary, StatsError> {
    validate_bootstrap_spec(spec)?;
    let mean_spec = spec;
    let median_spec = BootstrapCiSpec { seed: spec.seed.wrapping_add(1), ..spec };
    let hedges_spec = BootstrapCiSpec { seed: spec.seed.wrapping_add(2), ..spec };
    let cliffs_spec = BootstrapCiSpec { seed: spec.seed.wrapping_add(3), ..spec };

    let mean_difference = bootstrap_ci_two_sample(group_a, group_b, confidence, mean_spec, two_group_mean_diff_stat).map_err(|e| e.to_string());
    let median_difference = bootstrap_ci_two_sample(group_a, group_b, confidence, median_spec, two_group_median_diff_stat).map_err(|e| e.to_string());
    let hedges_g = bootstrap_ci_two_sample(group_a, group_b, confidence, hedges_spec, two_group_hedges_g_stat).map_err(|e| e.to_string());
    let cliffs_delta =
        Some(bootstrap_ci_two_sample(group_a, group_b, confidence, cliffs_spec, two_group_cliffs_delta_stat).map_err(|e| e.to_string()));

    Ok(TwoGroupBootstrapSummary { mean_difference, median_difference, hedges_g, cliffs_delta, spec })
}

/// Compute bootstrap CIs for paired two-group mean difference, median difference, and Hedges' `g_z`
/// using distinct deterministic sub-seeds derived from `spec.seed`.
pub fn bootstrap_two_group_paired(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<TwoGroupBootstrapSummary, StatsError> {
    validate_bootstrap_spec(spec)?;
    let mean_spec = spec;
    let median_spec = BootstrapCiSpec { seed: spec.seed.wrapping_add(1), ..spec };
    let hedges_spec = BootstrapCiSpec { seed: spec.seed.wrapping_add(2), ..spec };

    let mean_difference = bootstrap_ci_paired(group_a, group_b, confidence, mean_spec, |a, b| {
        let diffs: Vec<f64> = a.iter().zip(b.iter()).map(|(&x, &y)| x - y).collect();
        sample_mean_stat(&diffs)
    })
    .map_err(|e| e.to_string());
    let median_difference = bootstrap_ci_paired(group_a, group_b, confidence, median_spec, |a, b| {
        let diffs: Vec<f64> = a.iter().zip(b.iter()).map(|(&x, &y)| x - y).collect();
        sample_median_stat(&diffs)
    })
    .map_err(|e| e.to_string());
    let hedges_g = bootstrap_ci_paired(group_a, group_b, confidence, hedges_spec, paired_hedges_gz_stat).map_err(|e| e.to_string());

    Ok(TwoGroupBootstrapSummary { mean_difference, median_difference, hedges_g, cliffs_delta: None, spec })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degenerate_inputs_return_typed_errors() {
        let spec = BootstrapCiSpec::default();
        // n < 2
        assert!(matches!(
            bootstrap_ci_one_sample(&[5.0], ConfidenceLevel::DEFAULT_95, spec, sample_mean_stat),
            Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
        ));
        // Out-of-budget resamples (too low and too high)
        assert!(matches!(
            bootstrap_ci_one_sample(&[1.0, 2.0, 3.0], ConfidenceLevel::DEFAULT_95, BootstrapCiSpec { resamples: 10, ..spec }, sample_mean_stat,),
            Err(StatsError::InvalidParameter { name: "bootstrap_resamples", .. })
        ));
        assert!(matches!(
            bootstrap_ci_one_sample(&[1.0, 2.0, 3.0], ConfidenceLevel::DEFAULT_95, BootstrapCiSpec { resamples: 100_000, ..spec }, sample_mean_stat,),
            Err(StatsError::InvalidParameter { name: "bootstrap_resamples", .. })
        ));
        // Constant data -> BCa z0 undefined -> typed ZeroVariance error, never infinite limits
        assert!(matches!(
            bootstrap_ci_one_sample(&[4.0, 4.0, 4.0, 4.0, 4.0], ConfidenceLevel::DEFAULT_95, spec, sample_mean_stat),
            Err(StatsError::ZeroVariance { .. })
        ));
        // Non-finite resample statistic
        assert!(matches!(
            bootstrap_ci_one_sample(&[1.0, 2.0, 3.0, 4.0], ConfidenceLevel::DEFAULT_95, spec, |_| Ok(f64::NAN)),
            Err(StatsError::InvalidParameter { name: "bootstrap_estimate", .. })
        ));
        // Non-finite input
        assert!(matches!(
            bootstrap_ci_one_sample(&[1.0, f64::INFINITY, 3.0], ConfidenceLevel::DEFAULT_95, spec, sample_mean_stat),
            Err(StatsError::Math(curvebook_math::MathError::DomainError { .. }))
        ));
    }

    #[test]
    fn exact_reproducibility_for_same_seed() {
        let data = [1.2, 1.5, 2.1, 2.8, 3.4, 5.0, 7.2, 12.5, 18.0, 31.4];
        let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 1_000, seed: 2026 };
        let r1 = bootstrap_ci_one_sample(&data, ConfidenceLevel::DEFAULT_95, spec, sample_mean_stat).unwrap();
        let r2 = bootstrap_ci_one_sample(&data, ConfidenceLevel::DEFAULT_95, spec, sample_mean_stat).unwrap();
        assert_eq!(r1.lower.to_bits(), r2.lower.to_bits());
        assert_eq!(r1.upper.to_bits(), r2.upper.to_bits());
        assert_eq!(r1.seed, 2026);
        assert_eq!(r1.resamples, 1_000);
    }
}

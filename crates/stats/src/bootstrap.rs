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
//! - Silverman, B. W. (1986). *Density Estimation for Statistics and Data Analysis*. Chapman & Hall,
//!   eq. 3.31 (Gaussian kernel density rule-of-thumb bandwidth `0.9 * min(s, IQR / 1.34) * n^(-1/5)`).
//! - Cumming, G. (2012). *Understanding the New Statistics: Effect Sizes, Confidence Intervals, and
//!   Meta-Analysis*. Routledge. `doi:10.4324/9780203807002`.
//! - Ho, J., Tumkaya, T., Aryal, S., Choi, H., & Claridge-Chang, A. (2019). Moving beyond
//!   *P* values: data analysis with estimation graphics. *Nature Methods*, 16(7), 565-566.
//!   `doi:10.1038/s41592-019-0470-3`.
//! - Hesterberg, T. C. (2015). What teachers should know about the bootstrap: Resampling in the
//!   undergraduate statistics curriculum. *The American Statistician*, 69(4), 371-386.
//!   `doi:10.1080/00031305.2015.1089789`.
//! - Wilcox, R. R. (2017). *Introduction to Robust Estimation and Hypothesis Testing* (4th ed.).
//!   Academic Press. §5.3.2 (`yuenbt` studentized bootstrap-*t*) and §5.9.2 (paired bootstrap-*t*).

use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec, EstimationEffectSize, PairedTrimmedEstimand};
use curvebook_math::dist::{norm_cdf, norm_ppf};
use curvebook_math::quantile::{harrell_davis_dot_sorted, harrell_davis_weights};
use curvebook_math::rng::DeterministicRng;
use curvebook_math::sum::{NeumaierSum, SummaryMoments};
use curvebook_math::{ConfidenceLevel, SafeClamp};
use serde::{Deserialize, Serialize};

use crate::column::{hedges_j_factor, validate_trim_proportion};
use crate::common::{quantile_sorted, quantile_type6_sorted, quartiles_hinge, sorted_finite, validate_finite_slice};
use crate::error::StatsError;
use crate::two_group::{yuen_paired_estimate_and_se, yuen_unpaired_diff_and_se};

/// Maximum observations per sample/group accepted by nonparametric bootstrap resampling (`20,000`),
/// preventing unbounded runtime on very large tables.
pub const MAX_BOOTSTRAP_SAMPLE_SIZE: usize = 20_000;

/// Maximum resample draw work budget `B * n_total` (`100,000,000`) accepted by bootstrap resampling.
pub const MAX_BOOTSTRAP_RESAMPLE_WORK: u64 = 100_000_000;

/// Maximum per-group sample size accepted by the generic closure-based O(n)-evaluation BCa
/// jackknife (`2,000`). Built-in kernels (`sample_mean`, `sample_median`, two-group contrasts)
/// use closed-form `O(n)` / `O(n log n)` jackknife accelerators and support up to
/// [`MAX_BOOTSTRAP_SAMPLE_SIZE`].
pub const MAX_BCA_GENERIC_JACKKNIFE_SIZE: usize = 2_000;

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
    /// Bootstrap standard error (sample SD of the valid bootstrap replicates).
    pub bootstrap_se: f64,
    /// Bootstrap interval method (`Percentile` or `Bca`).
    pub method: BootstrapCiMethod,
    /// Number of bootstrap resamples `B` requested.
    pub resamples: u32,
    /// Number of degenerate (non-finite or erroring) bootstrap resamples omitted (R `boot` `NA` handling).
    #[serde(default)]
    pub dropped_resamples: u32,
    /// Deterministic RNG seed used for exact reproducibility (bounded to `0..=BootstrapCiSpec::MAX_SEED`).
    pub seed: u64,
    /// Nominal confidence level percentage (for example `95.0`).
    pub confidence_percent: f64,
    /// BCa median bias-correction constant `z_0` (`Some` for `Bca`, `None` for `Percentile`).
    pub bias_correction_z0: Option<f64>,
    /// BCa jackknife acceleration constant `a` (`Some` for `Bca`, `None` for `Percentile`).
    pub acceleration_a: Option<f64>,
}

/// Pre-evaluated normalized Gaussian kernel density curve (Silverman 1986, eq. 3.31).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BootstrapDensityCurve {
    /// Monotonic `(value, normalized_density)` pairs with peak density normalized to `1.0`.
    pub points: Vec<(f64, f64)>,
    /// Silverman rule-of-thumb Gaussian kernel bandwidth `h`.
    pub bandwidth: f64,
    /// Minimum finite observation / replicate in the sample.
    pub support_min: f64,
    /// Maximum finite observation / replicate in the sample.
    pub support_max: f64,
}

/// Combined bootstrap confidence interval summary and pre-evaluated sampling density curve (`R26.7`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BootstrapDistributionResult {
    /// Deterministic Percentile or BCa confidence interval result.
    pub ci: BootstrapCiResult,
    /// Pre-evaluated Gaussian KDE over valid bootstrap replicates (`None` when variance is zero).
    pub density: Option<BootstrapDensityCurve>,
}

/// Bundle of two-group bootstrap confidence intervals and density curves for location and effect-size contrasts.
#[derive(Debug, Clone, PartialEq)]
pub struct TwoGroupBootstrapDistributions {
    /// Bootstrap CI + density for the mean difference.
    pub mean_difference: Result<BootstrapDistributionResult, StatsError>,
    /// Bootstrap CI + density for the median difference.
    pub median_difference: Result<BootstrapDistributionResult, StatsError>,
    /// Bootstrap CI + density for Hedges' *g* / `g_z`.
    pub hedges_g: Result<BootstrapDistributionResult, StatsError>,
    /// Bootstrap CI + density for Cliff's *delta* (`None` for paired designs).
    pub cliffs_delta: Option<Result<BootstrapDistributionResult, StatsError>>,
    /// Specification used (`method`, `resamples`, `seed`).
    pub spec: BootstrapCiSpec,
}

/// Bundle of two-group bootstrap confidence intervals for location and effect-size contrasts.
#[derive(Debug, Clone, PartialEq)]
pub struct TwoGroupBootstrapSummary {
    /// Bootstrap CI for the mean difference `mean(A) - mean(B)` (or `mean(A - B)` when paired).
    pub mean_difference: Result<BootstrapCiResult, StatsError>,
    /// Bootstrap CI for the median difference `median(A) - median(B)` (or `median(A - B)` when paired).
    pub median_difference: Result<BootstrapCiResult, StatsError>,
    /// Bootstrap CI for Hedges' small-sample bias-corrected *g* (unpaired `g` or paired `g_z`).
    pub hedges_g: Result<BootstrapCiResult, StatsError>,
    /// Bootstrap CI for Cliff's dominance *delta* (unpaired two-group comparisons; `None` for paired designs).
    pub cliffs_delta: Option<Result<BootstrapCiResult, StatsError>>,
    /// Specification used (`method`, `resamples`, `seed`).
    pub spec: BootstrapCiSpec,
}

/// Validate that [`BootstrapCiSpec::resamples`] lies within the bounded budget
/// `BootstrapCiSpec::MIN_RESAMPLES..=BootstrapCiSpec::MAX_RESAMPLES` and [`BootstrapCiSpec::seed`]
/// does not exceed [`BootstrapCiSpec::MAX_SEED`].
pub fn validate_bootstrap_spec(spec: BootstrapCiSpec) -> Result<(), StatsError> {
    if !(BootstrapCiSpec::MIN_RESAMPLES..=BootstrapCiSpec::MAX_RESAMPLES).contains(&spec.resamples) {
        return Err(StatsError::InvalidParameter { name: "bootstrap_resamples", value: f64::from(spec.resamples) });
    }
    if spec.seed > BootstrapCiSpec::MAX_SEED {
        return Err(StatsError::InvalidParameter { name: "bootstrap_seed", value: spec.seed as f64 });
    }
    Ok(())
}

fn validate_bootstrap_budget(spec: BootstrapCiSpec, max_group_n: usize, total_n: usize) -> Result<(), StatsError> {
    if max_group_n > MAX_BOOTSTRAP_SAMPLE_SIZE {
        return Err(StatsError::InvalidParameter { name: "bootstrap_sample_size", value: max_group_n as f64 });
    }
    let work = u64::from(spec.resamples).saturating_mul(total_n as u64);
    if work > MAX_BOOTSTRAP_RESAMPLE_WORK {
        return Err(StatsError::InvalidParameter { name: "bootstrap_work_budget", value: work as f64 });
    }
    Ok(())
}

fn min_valid_bootstrap_replicates(requested: usize) -> usize {
    (requested / 4).max(20).min(requested)
}

fn slice_min_max(xs: &[f64]) -> Option<(f64, f64)> {
    let &first = xs.first()?;
    let mut lo = first;
    let mut hi = first;
    for &v in &xs[1..] {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    Some((lo, hi))
}

fn accumulate_centered_jackknife_moments(xs: &[f64], anchor: f64, span: f64, scale_factor: f64) -> Result<(f64, f64), StatsError> {
    let inv_span = 1.0 / span;
    let centered: Vec<f64> =
        if inv_span.is_finite() { xs.iter().map(|&v| (v - anchor) * inv_span).collect() } else { xs.iter().map(|&v| (v - anchor) / span).collect() };
    let mean = SummaryMoments::from_slice(&centered)?.mean;
    let mut sum_sq = NeumaierSum::new();
    let mut sum_cu = NeumaierSum::new();
    for &v in &centered {
        let u = scale_factor * (mean - v);
        let u2 = u * u;
        sum_sq.add(u2);
        sum_cu.add(u2 * u);
    }
    Ok((sum_sq.total(), sum_cu.total()))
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
    let Some((lo, hi)) = slice_min_max(jackknife_estimates) else {
        return Err(StatsError::EmptyInput);
    };
    if hi <= lo {
        return Ok(0.0);
    }
    let span = hi - lo;
    if !span.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bca_jackknife_moments", value: span });
    }
    if span <= 0.0 {
        return Ok(0.0);
    }
    // Center at `lo` and normalize by `span = hi - lo` before computing moments so additive
    // offsets (`x + 1e15`) cannot distort flatness checks or lose precision in `mean - theta_i`.
    let (s2, s3) = accumulate_centered_jackknife_moments(jackknife_estimates, lo, span, 1.0)?;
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
    let na_f = na as f64;
    let nb_f = nb as f64;
    let scale_a = na_f - 1.0;
    let scale_b = nb_f - 1.0;

    let Some((lo_a, hi_a)) = slice_min_max(jack_a) else {
        return Err(StatsError::EmptyInput);
    };
    let Some((lo_b, hi_b)) = slice_min_max(jack_b) else {
        return Err(StatsError::EmptyInput);
    };
    let span_a = if hi_a > lo_a { hi_a - lo_a } else { 0.0 };
    let span_b = if hi_b > lo_b { hi_b - lo_b } else { 0.0 };
    if !span_a.is_finite() || !span_b.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bca_two_sample_jackknife", value: span_a.max(span_b) });
    }
    let max_span = span_a.max(span_b);
    if max_span <= 0.0 {
        return Ok(0.0);
    }
    let (sq_a, cu_a) = if span_a > 0.0 { accumulate_centered_jackknife_moments(jack_a, lo_a, max_span, scale_a)? } else { (0.0, 0.0) };
    let (sq_b, cu_b) = if span_b > 0.0 { accumulate_centered_jackknife_moments(jack_b, lo_b, max_span, scale_b)? } else { (0.0, 0.0) };

    let s2 = sq_a / (na_f * na_f) + sq_b / (nb_f * nb_f);
    let s3 = cu_a / (na_f * na_f * na_f) + cu_b / (nb_f * nb_f * nb_f);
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

/// Default sample grid count for pre-evaluated bootstrap KDE curves (`64`).
pub const DEFAULT_BOOTSTRAP_KDE_SAMPLES: usize = 64;

/// Evaluate a normalized Gaussian kernel density profile on a sorted finite slice using
/// Silverman's (1986, eq. 3.31) rule-of-thumb bandwidth `h = 0.9 * min(s, IQR / 1.34) * n^(-1/5)`.
///
/// Returns `None` when fewer than 2 finite observations exist, `samples < 2`, the sample has zero
/// spread (`min == max`), or `domain_clamp` leaves an empty interval.
#[must_use]
pub fn gaussian_kde_profile_sorted(
    sorted: &[f64],
    samples: usize,
    clip_to_observed: bool,
    domain_clamp: Option<(f64, f64)>,
) -> Option<BootstrapDensityCurve> {
    let n = sorted.len();
    if n < 2 || samples < 2 || sorted.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let min_v = *sorted.first()?;
    let max_v = *sorted.last()?;
    if !min_v.is_finite() || !max_v.is_finite() || max_v <= min_v {
        return None;
    }
    let (q1, _, q3) = quartiles_hinge(sorted)?;
    // Center at min_v before computing variance so large constant offsets (e.g. 1e12 + eps)
    // do not suffer catastrophic cancellation.
    let centered: Vec<f64> = sorted.iter().map(|&v| v - min_v).collect();
    let sd = SummaryMoments::from_slice(&centered).ok().and_then(|m| m.sample_sd().ok()).unwrap_or(0.0);
    let iqr = (q3 - q1).max(0.0);
    let spread = if sd > 0.0 && iqr > 0.0 {
        sd.min(iqr / 1.34)
    } else if sd > 0.0 {
        sd
    } else {
        (max_v - min_v) * 0.25
    };
    let h = if spread > 0.0 { 0.9 * spread * (n as f64).powf(-0.2) } else { (max_v - min_v) * 0.1 };
    if !h.is_finite() || h <= 0.0 {
        return None;
    }

    let mut lo = if clip_to_observed { min_v } else { min_v - 2.0 * h };
    let mut hi = if clip_to_observed { max_v } else { max_v + 2.0 * h };
    if let Some((clamp_lo, clamp_hi)) = domain_clamp {
        if clamp_lo.is_finite() {
            lo = lo.max(clamp_lo);
        }
        if clamp_hi.is_finite() {
            hi = hi.min(clamp_hi);
        }
    }
    if !lo.is_finite() || !hi.is_finite() || hi <= lo {
        return None;
    }

    let inv_norm = 1.0 / ((n as f64) * h * (2.0 * std::f64::consts::PI).sqrt());
    let inv_h = 1.0 / h;
    let mut raw = Vec::with_capacity(samples);
    let mut max_d = 0.0_f64;

    if n <= 5_000 {
        for i in 0..samples {
            let y = lo + (hi - lo) * ((i as f64) / ((samples - 1) as f64));
            let mut sum_k = 0.0_f64;
            for &obs in sorted {
                let z = (y - obs) * inv_h;
                sum_k += (-0.5 * z * z).exp();
            }
            let d = sum_k * inv_norm;
            max_d = max_d.max(d);
            raw.push((y, d));
        }
    } else {
        // Linear-binned KDE approximation (512 bins over [min_v, max_v]) keeps O(N + G * B) fast for huge replicate counts.
        const BINS: usize = 512;
        let span = max_v - min_v;
        let mut weights = [0.0_f64; BINS];
        let mut centers = [0.0_f64; BINS];
        let bin_w = span / ((BINS - 1) as f64);
        for (b, c) in centers.iter_mut().enumerate() {
            *c = min_v + (b as f64) * bin_w;
        }
        for &obs in sorted {
            let pos = ((obs - min_v) / bin_w).clamp_or_lo(0.0, (BINS - 1) as f64);
            let idx = (pos.floor() as usize).min(BINS - 2);
            let frac = (pos - (idx as f64)).clamp_or_lo(0.0, 1.0);
            if let Some(slot) = weights.get_mut(idx) {
                *slot += 1.0 - frac;
            }
            if let Some(slot) = weights.get_mut(idx + 1) {
                *slot += frac;
            }
        }
        for i in 0..samples {
            let y = lo + (hi - lo) * ((i as f64) / ((samples - 1) as f64));
            let mut sum_k = 0.0_f64;
            for (&c, &w) in centers.iter().zip(weights.iter()) {
                if w > 0.0 {
                    let z = (y - c) * inv_h;
                    sum_k += w * (-0.5 * z * z).exp();
                }
            }
            let d = sum_k * inv_norm;
            max_d = max_d.max(d);
            raw.push((y, d));
        }
    }

    if !max_d.is_finite() || max_d <= 0.0 {
        return None;
    }
    let points = raw.into_iter().map(|(y, d)| (y, (d / max_d).clamp_or_lo(0.0, 1.0))).collect();
    Some(BootstrapDensityCurve { points, bandwidth: h, support_min: min_v, support_max: max_v })
}

fn finalize_bootstrap_interval_core(
    estimate: f64,
    mut replicates: Vec<f64>,
    dropped_resamples: u32,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    acceleration: Option<f64>,
    want_density: bool,
) -> Result<(BootstrapCiResult, Option<BootstrapDensityCurve>), StatsError> {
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
    let density = if want_density { gaussian_kde_profile_sorted(&replicates, DEFAULT_BOOTSTRAP_KDE_SAMPLES, true, None) } else { None };
    let ci = BootstrapCiResult {
        estimate,
        lower,
        upper,
        bootstrap_se,
        method: spec.method,
        resamples: spec.resamples,
        dropped_resamples,
        seed: spec.seed,
        confidence_percent: confidence.percent(),
        bias_correction_z0,
        acceleration_a,
    };
    Ok((ci, density))
}

fn bca_one_sample_acceleration_partial(jack: &[f64]) -> Result<f64, StatsError> {
    if jack.len() < 2 { Ok(0.0) } else { bca_jackknife_acceleration(jack) }
}

fn bca_two_sample_acceleration_partial(jack_a: &[f64], jack_b: &[f64]) -> Result<f64, StatsError> {
    match (jack_a.len() >= 2, jack_b.len() >= 2) {
        (true, true) => bca_two_sample_jackknife_acceleration(jack_a, jack_b),
        (true, false) => bca_jackknife_acceleration(jack_a),
        (false, true) => bca_jackknife_acceleration(jack_b),
        (false, false) => Ok(0.0),
    }
}

fn bootstrap_ci_one_sample_core<F, J>(
    values: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    mut stat: F,
    jackknife_accel: J,
    want_density: bool,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(BootstrapCiResult, Option<BootstrapDensityCurve>), crate::CancellableStatsError>
where
    F: FnMut(&mut [f64]) -> Result<f64, StatsError>,
    J: FnOnce(&[f64]) -> Result<f64, StatsError>,
{
    if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
        return Err(crate::CancellableStatsError::Cancelled);
    }
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(values)?;
    let n = values.len();
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "bootstrap CI", required: 2, actual: n }.into());
    }
    validate_bootstrap_budget(spec, n, n)?;

    let mut obs_buf = values.to_vec();
    let estimate = stat(&mut obs_buf)?;
    if !estimate.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bootstrap_estimate", value: estimate }.into());
    }

    let b = spec.resamples as usize;
    let mut rng = DeterministicRng::from_seed(spec.seed);
    let mut sample_buf = vec![0.0_f64; n];
    let mut replicates = Vec::with_capacity(b);
    let mut dropped: u32 = 0;
    let mut last_err: Option<StatsError> = None;
    for rep in 0..b {
        if (rep & 63) == 0 && cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(crate::CancellableStatsError::Cancelled);
        }
        for slot in &mut sample_buf {
            let idx = rng.gen_index(n).ok_or(StatsError::EmptyInput)?;
            *slot = values[idx];
        }
        match stat(&mut sample_buf) {
            Ok(val) if val.is_finite() => replicates.push(val),
            Ok(val) => {
                dropped = dropped.saturating_add(1);
                last_err = Some(StatsError::InvalidParameter { name: "bootstrap_resample_stat", value: val });
            }
            Err(err) => {
                dropped = dropped.saturating_add(1);
                last_err = Some(err);
            }
        }
    }
    let min_valid = min_valid_bootstrap_replicates(b);
    if replicates.len() < min_valid {
        return Err(last_err
            .unwrap_or(StatsError::InsufficientSampleSize { context: "valid bootstrap replicates", required: min_valid, actual: replicates.len() })
            .into());
    }

    let acceleration = match spec.method {
        BootstrapCiMethod::Percentile => None,
        BootstrapCiMethod::Bca => Some(jackknife_accel(values)?),
    };

    Ok(finalize_bootstrap_interval_core(estimate, replicates, dropped, confidence, spec, acceleration, want_density)?)
}

fn bootstrap_ci_one_sample_impl<F, J>(
    values: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    stat: F,
    jackknife_accel: J,
) -> Result<BootstrapCiResult, StatsError>
where
    F: FnMut(&mut [f64]) -> Result<f64, StatsError>,
    J: FnOnce(&[f64]) -> Result<f64, StatsError>,
{
    match bootstrap_ci_one_sample_core(values, confidence, spec, stat, jackknife_accel, false, None) {
        Ok((ci, _)) => Ok(ci),
        Err(crate::CancellableStatsError::Stats(e)) => Err(e),
        Err(crate::CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "bootstrap_cancelled" }),
    }
}

#[derive(Clone, Copy)]
struct TwoSampleBootstrapOpts<'a> {
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    want_density: bool,
    cancelled: Option<&'a std::sync::atomic::AtomicBool>,
}

fn bootstrap_ci_two_sample_core<F, J>(
    group_a: &[f64],
    group_b: &[f64],
    opts: TwoSampleBootstrapOpts<'_>,
    mut stat: F,
    jackknife_accel: J,
) -> Result<(BootstrapCiResult, Option<BootstrapDensityCurve>), crate::CancellableStatsError>
where
    F: FnMut(&mut [f64], &mut [f64]) -> Result<f64, StatsError>,
    J: FnOnce(&[f64], &[f64]) -> Result<f64, StatsError>,
{
    let TwoSampleBootstrapOpts { confidence, spec, want_density, cancelled } = opts;
    if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
        return Err(crate::CancellableStatsError::Cancelled);
    }
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(group_a)?;
    validate_finite_slice(group_b)?;
    let na = group_a.len();
    let nb = group_b.len();
    if na < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "two-sample bootstrap CI (group A)", required: 2, actual: na }.into());
    }
    if nb < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "two-sample bootstrap CI (group B)", required: 2, actual: nb }.into());
    }
    validate_bootstrap_budget(spec, na.max(nb), na.saturating_add(nb))?;

    let mut obs_a = group_a.to_vec();
    let mut obs_b = group_b.to_vec();
    let estimate = stat(&mut obs_a, &mut obs_b)?;
    if !estimate.is_finite() {
        return Err(StatsError::InvalidParameter { name: "bootstrap_estimate", value: estimate }.into());
    }

    let b = spec.resamples as usize;
    let mut rng = DeterministicRng::from_seed(spec.seed);
    let mut buf_a = vec![0.0_f64; na];
    let mut buf_b = vec![0.0_f64; nb];
    let mut replicates = Vec::with_capacity(b);
    let mut dropped: u32 = 0;
    let mut last_err: Option<StatsError> = None;
    for rep in 0..b {
        if (rep & 63) == 0 && cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(crate::CancellableStatsError::Cancelled);
        }
        for slot in &mut buf_a {
            let idx = rng.gen_index(na).ok_or(StatsError::EmptyInput)?;
            *slot = group_a[idx];
        }
        for slot in &mut buf_b {
            let idx = rng.gen_index(nb).ok_or(StatsError::EmptyInput)?;
            *slot = group_b[idx];
        }
        match stat(&mut buf_a, &mut buf_b) {
            Ok(val) if val.is_finite() => replicates.push(val),
            Ok(val) => {
                dropped = dropped.saturating_add(1);
                last_err = Some(StatsError::InvalidParameter { name: "bootstrap_resample_stat", value: val });
            }
            Err(err) => {
                dropped = dropped.saturating_add(1);
                last_err = Some(err);
            }
        }
    }
    let min_valid = min_valid_bootstrap_replicates(b);
    if replicates.len() < min_valid {
        return Err(last_err
            .unwrap_or(StatsError::InsufficientSampleSize { context: "valid bootstrap replicates", required: min_valid, actual: replicates.len() })
            .into());
    }

    let acceleration = match spec.method {
        BootstrapCiMethod::Percentile => None,
        BootstrapCiMethod::Bca => Some(jackknife_accel(group_a, group_b)?),
    };

    Ok(finalize_bootstrap_interval_core(estimate, replicates, dropped, confidence, spec, acceleration, want_density)?)
}

fn bootstrap_ci_two_sample_impl<F, J>(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    stat: F,
    jackknife_accel: J,
) -> Result<BootstrapCiResult, StatsError>
where
    F: FnMut(&mut [f64], &mut [f64]) -> Result<f64, StatsError>,
    J: FnOnce(&[f64], &[f64]) -> Result<f64, StatsError>,
{
    match bootstrap_ci_two_sample_core(
        group_a,
        group_b,
        TwoSampleBootstrapOpts { confidence, spec, want_density: false, cancelled: None },
        stat,
        jackknife_accel,
    ) {
        Ok((ci, _)) => Ok(ci),
        Err(crate::CancellableStatsError::Stats(e)) => Err(e),
        Err(crate::CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "bootstrap_cancelled" }),
    }
}

/// Compute a deterministic one-sample bootstrap confidence interval (`Percentile` or `Bca`)
/// for an arbitrary scalar statistic `stat: Fn(&[f64]) -> Result<f64, StatsError>`.
///
/// Degenerate (non-finite or erroring) bootstrap replicates are omitted (matching R `boot` `NA`
/// handling) and counted in [`BootstrapCiResult::dropped_resamples`]; the call fails only if
/// fewer than `max(20, B / 4)` valid replicates remain. For BCa with an arbitrary closure,
/// `values.len()` is bounded to [`MAX_BCA_GENERIC_JACKKNIFE_SIZE`] to prevent quadratic blow-up;
/// use [`bootstrap_one_sample_median`] or [`bootstrap_two_group_unpaired`]/[`bootstrap_two_group_paired`]
/// for built-in `O(n)` / `O(n log n)` jackknife acceleration up to [`MAX_BOOTSTRAP_SAMPLE_SIZE`].
pub fn bootstrap_ci_one_sample<F>(
    values: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    stat: F,
) -> Result<BootstrapCiResult, StatsError>
where
    F: Fn(&[f64]) -> Result<f64, StatsError>,
{
    if spec.method == BootstrapCiMethod::Bca && values.len() > MAX_BCA_GENERIC_JACKKNIFE_SIZE {
        return Err(StatsError::InvalidParameter { name: "bca_jackknife_sample_size", value: values.len() as f64 });
    }
    bootstrap_ci_one_sample_impl(
        values,
        confidence,
        spec,
        |buf| stat(buf),
        |vals| {
            let n = vals.len();
            let mut jack_buf = Vec::with_capacity(n - 1);
            let mut jack_estimates = Vec::with_capacity(n);
            for skip in 0..n {
                jack_buf.clear();
                for (idx, &v) in vals.iter().enumerate() {
                    if idx != skip {
                        jack_buf.push(v);
                    }
                }
                if let Ok(val) = stat(&jack_buf)
                    && val.is_finite()
                {
                    jack_estimates.push(val);
                }
            }
            bca_one_sample_acceleration_partial(&jack_estimates)
        },
    )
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
    if spec.method == BootstrapCiMethod::Bca && group_a.len().max(group_b.len()) > MAX_BCA_GENERIC_JACKKNIFE_SIZE {
        return Err(StatsError::InvalidParameter { name: "bca_jackknife_sample_size", value: group_a.len().max(group_b.len()) as f64 });
    }
    bootstrap_ci_two_sample_impl(
        group_a,
        group_b,
        confidence,
        spec,
        |a, b| stat(a, b),
        |ga, gb| {
            let na = ga.len();
            let nb = gb.len();
            let mut jack_a_buf = Vec::with_capacity(na - 1);
            let mut jack_a = Vec::with_capacity(na);
            for skip in 0..na {
                jack_a_buf.clear();
                for (idx, &v) in ga.iter().enumerate() {
                    if idx != skip {
                        jack_a_buf.push(v);
                    }
                }
                if let Ok(val) = stat(&jack_a_buf, gb)
                    && val.is_finite()
                {
                    jack_a.push(val);
                }
            }
            let mut jack_b_buf = Vec::with_capacity(nb - 1);
            let mut jack_b = Vec::with_capacity(nb);
            for skip in 0..nb {
                jack_b_buf.clear();
                for (idx, &v) in gb.iter().enumerate() {
                    if idx != skip {
                        jack_b_buf.push(v);
                    }
                }
                if let Ok(val) = stat(ga, &jack_b_buf)
                    && val.is_finite()
                {
                    jack_b.push(val);
                }
            }
            bca_two_sample_acceleration_partial(&jack_a, &jack_b)
        },
    )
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
    validate_bootstrap_budget(spec, n, n)?;
    if spec.method == BootstrapCiMethod::Bca && n > MAX_BCA_GENERIC_JACKKNIFE_SIZE {
        return Err(StatsError::InvalidParameter { name: "bca_jackknife_sample_size", value: n as f64 });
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
    let mut dropped: u32 = 0;
    let mut last_err: Option<StatsError> = None;
    for _ in 0..b {
        for i in 0..n {
            let idx = rng.gen_index(n).ok_or(StatsError::EmptyInput)?;
            buf_a[i] = group_a[idx];
            buf_b[i] = group_b[idx];
        }
        match stat(&buf_a, &buf_b) {
            Ok(val) if val.is_finite() => replicates.push(val),
            Ok(val) => {
                dropped = dropped.saturating_add(1);
                last_err = Some(StatsError::InvalidParameter { name: "bootstrap_resample_stat", value: val });
            }
            Err(err) => {
                dropped = dropped.saturating_add(1);
                last_err = Some(err);
            }
        }
    }
    let min_valid = min_valid_bootstrap_replicates(b);
    if replicates.len() < min_valid {
        return Err(last_err.unwrap_or(StatsError::InsufficientSampleSize {
            context: "valid bootstrap replicates",
            required: min_valid,
            actual: replicates.len(),
        }));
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
                if let Ok(val) = stat(&jack_a, &jack_b)
                    && val.is_finite()
                {
                    jack_estimates.push(val);
                }
            }
            Some(bca_one_sample_acceleration_partial(&jack_estimates)?)
        }
    };

    finalize_bootstrap_interval_core(estimate, replicates, dropped, confidence, spec, acceleration, false).map(|(ci, _)| ci)
}

// ============================================================================
// Fast O(n) / O(n log n) Built-In Kernels & Closed-Form Jackknife Accelerators
// ============================================================================

fn median_in_place(buf: &mut [f64]) -> Result<f64, StatsError> {
    let n = buf.len();
    if n == 0 {
        return Err(StatsError::EmptyInput);
    }
    let mid = n / 2;
    let (left, pivot, _) = buf.select_nth_unstable_by(mid, f64::total_cmp);
    if n % 2 == 1 {
        Ok(*pivot)
    } else {
        let lo = left.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        Ok(lo + 0.5 * (*pivot - lo))
    }
}

fn jackknife_one_sample_means(values: &[f64]) -> Result<Vec<f64>, StatsError> {
    let n = values.len();
    let mean = SummaryMoments::from_slice(values)?.mean;
    let denom = (n - 1) as f64;
    Ok(values.iter().map(|&x| mean - (x - mean) / denom).collect())
}

fn jackknife_one_sample_medians(values: &[f64]) -> Vec<f64> {
    let sorted = sorted_finite(values);
    let n = sorted.len();
    let k = n / 2;
    let mut jack = Vec::with_capacity(n);
    if n % 2 == 1 {
        let med_lo = sorted[k] + 0.5 * (sorted[k + 1] - sorted[k]);
        let med_mid = sorted[k - 1] + 0.5 * (sorted[k + 1] - sorted[k - 1]);
        let med_hi = sorted[k - 1] + 0.5 * (sorted[k] - sorted[k - 1]);
        jack.resize(k, med_lo);
        jack.push(med_mid);
        jack.resize(n, med_hi);
    } else {
        jack.resize(k, sorted[k]);
        jack.resize(n, sorted[k - 1]);
    }
    jack
}

fn jackknife_paired_hedges_gz_accel(diffs: &[f64]) -> Result<f64, StatsError> {
    let n = diffs.len();
    // Leave-one-out paired Hedges' gz has df = n - 2; exact Hedges' J(df) requires df >= 2 (n >= 4).
    if n < 4 {
        return Ok(0.0);
    }
    let m = SummaryMoments::from_slice(diffs)?;
    let nf = n as f64;
    let nm1 = (n - 1) as f64;
    let nm2 = (n - 2) as f64;
    let j_loo = hedges_j_factor(nm2)?;
    let css_tol = 64.0 * f64::EPSILON * m.css;
    let mut jack = Vec::with_capacity(n);
    for &d in diffs {
        let delta = d - m.mean;
        let mean_i = m.mean - delta / nm1;
        let css_i = m.css - (nf / nm1) * delta * delta;
        if css_i > css_tol && css_i.is_finite() {
            let gz_i = j_loo * (mean_i / (css_i / nm2).sqrt());
            if gz_i.is_finite() {
                jack.push(gz_i);
            }
        }
    }
    bca_one_sample_acceleration_partial(&jack)
}

fn jackknife_two_group_hedges_g_accel(a: &[f64], b: &[f64]) -> Result<f64, StatsError> {
    let ma = SummaryMoments::from_slice(a)?;
    let mb = SummaryMoments::from_slice(b)?;
    let na = a.len();
    let nb = b.len();
    let df_loo = (na + nb - 3) as f64;
    // Exact Hedges' J(df) requires df >= 2 (gamma((df - 1)/2) has a pole at df = 1).
    if df_loo < 2.0 {
        return Ok(0.0);
    }
    let j_loo = hedges_j_factor(df_loo)?;
    let css_a_tol = 64.0 * f64::EPSILON * ma.css;
    let css_b_tol = 64.0 * f64::EPSILON * mb.css;
    let css_total_tol = 64.0 * f64::EPSILON * (ma.css + mb.css);
    let naf = na as f64;
    let nam1 = (na - 1) as f64;
    let mut jack_a = Vec::with_capacity(na);
    for &x in a {
        let delta = x - ma.mean;
        let mean_ai = ma.mean - delta / nam1;
        let raw_css_ai = ma.css - (naf / nam1) * delta * delta;
        let css_ai = if raw_css_ai > css_a_tol { raw_css_ai } else { 0.0 };
        let pooled_css = css_ai + mb.css;
        let sp_sq = pooled_css / df_loo;
        if pooled_css > css_total_tol && sp_sq > 0.0 && sp_sq.is_finite() {
            let g_i = j_loo * (mean_ai - mb.mean) / sp_sq.sqrt();
            if g_i.is_finite() {
                jack_a.push(g_i);
            }
        }
    }
    let nbf = nb as f64;
    let nbm1 = (nb - 1) as f64;
    let mut jack_b = Vec::with_capacity(nb);
    for &y in b {
        let delta = y - mb.mean;
        let mean_bi = mb.mean - delta / nbm1;
        let raw_css_bi = mb.css - (nbf / nbm1) * delta * delta;
        let css_bi = if raw_css_bi > css_b_tol { raw_css_bi } else { 0.0 };
        let pooled_css = ma.css + css_bi;
        let sp_sq = pooled_css / df_loo;
        if pooled_css > css_total_tol && sp_sq > 0.0 && sp_sq.is_finite() {
            let g_i = j_loo * (ma.mean - mean_bi) / sp_sq.sqrt();
            if g_i.is_finite() {
                jack_b.push(g_i);
            }
        }
    }
    bca_two_sample_acceleration_partial(&jack_a, &jack_b)
}

fn jackknife_two_group_cliffs_delta_accel(a: &[f64], b: &[f64]) -> Result<f64, StatsError> {
    let na = a.len();
    let nb = b.len();
    let a_sorted = sorted_finite(a);
    let b_sorted = sorted_finite(b);
    let mut diff_a = Vec::with_capacity(na);
    let mut total_diff: i64 = 0;
    for &x in a {
        let lo = b_sorted.partition_point(|&y| y < x);
        let hi = b_sorted.partition_point(|&y| y <= x);
        let d = (lo as i64) - ((nb - hi) as i64);
        diff_a.push(d);
        total_diff += d;
    }
    let denom_a = ((na - 1) as f64) * (nb as f64);
    let jack_a: Vec<f64> = diff_a.into_iter().map(|d| ((total_diff - d) as f64) / denom_a).collect();

    let denom_b = (na as f64) * ((nb - 1) as f64);
    let mut jack_b = Vec::with_capacity(nb);
    for &y in b {
        let lo = a_sorted.partition_point(|&x| x < y);
        let hi = a_sorted.partition_point(|&x| x <= y);
        let d = ((na - hi) as i64) - (lo as i64);
        jack_b.push(((total_diff - d) as f64) / denom_b);
    }
    bca_two_sample_acceleration_partial(&jack_a, &jack_b)
}

/// Fast one-sample bootstrap CI for the sample median using `O(n)` in-place selection per resample
/// and an exact `O(n log n)` closed-form BCa jackknife (safe up to [`MAX_BOOTSTRAP_SAMPLE_SIZE`]).
pub fn bootstrap_one_sample_median(values: &[f64], confidence: ConfidenceLevel, spec: BootstrapCiSpec) -> Result<BootstrapCiResult, StatsError> {
    bootstrap_ci_one_sample_impl(values, confidence, spec, median_in_place, |vals| {
        let jack = jackknife_one_sample_medians(vals);
        bca_one_sample_acceleration_partial(&jack)
    })
}

/// Exact `O(n log n)` leave-one-out jackknife vector for the Harrell–Davis (1982) quantile
/// estimator at probability `p`, computed via prefix/suffix weighted sums over sorted values.
fn jackknife_one_sample_harrell_davis(values: &[f64], p: f64) -> Result<Vec<f64>, StatsError> {
    let sorted = sorted_finite(values);
    jackknife_one_sample_harrell_davis_sorted(&sorted, p)
}

fn jackknife_one_sample_harrell_davis_sorted(sorted: &[f64], p: f64) -> Result<Vec<f64>, StatsError> {
    let n = sorted.len();
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Harrell-Davis jackknife", required: 2, actual: n });
    }
    let first = sorted[0];
    let last = sorted[n - 1];
    if first == last {
        return Ok(vec![first; n]);
    }
    let w_nm1 = harrell_davis_weights(n - 1, p)?;
    let span = last - first;
    let use_anchor = span.is_finite();
    let anchor = if use_anchor { sorted[n / 2] } else { 0.0 };

    // prefix[k] = sum_{j < k} w_nm1[j] * (sorted[j] - anchor)
    let mut prefix = vec![0.0_f64; n];
    let mut acc_pre = NeumaierSum::new();
    for k in 0..(n - 1) {
        let term = if use_anchor { sorted[k] - anchor } else { sorted[k] };
        acc_pre.add(w_nm1[k] * term);
        prefix[k + 1] = acc_pre.total();
    }

    // suffix[k] = sum_{j >= k} w_nm1[j - 1] * (sorted[j] - anchor) for k in 1..=n
    let mut suffix = vec![0.0_f64; n + 1];
    let mut acc_suf = NeumaierSum::new();
    for k in (1..n).rev() {
        let term = if use_anchor { sorted[k] - anchor } else { sorted[k] };
        acc_suf.add(w_nm1[k - 1] * term);
        suffix[k] = acc_suf.total();
    }

    let mut jack = Vec::with_capacity(n);
    for i in 0..n {
        let sum = prefix[i] + suffix[i + 1];
        let est = if use_anchor { anchor + sum } else { sum };
        jack.push(est.clamp_or_lo(first, last));
    }
    Ok(jack)
}

/// Fast one-sample bootstrap CI for the Harrell–Davis (1982) quantile estimator at probability
/// `p in [0.0, 1.0]`, precomputing the beta weight vector once and using an exact `O(n log n)`
/// prefix/suffix BCa jackknife (safe up to [`MAX_BOOTSTRAP_SAMPLE_SIZE`]).
///
/// Reference: Harrell, F. E., & Davis, C. E. (1982). A new distribution-free quantile estimator.
/// *Biometrika*, 69(3), 635-640. `doi:10.1093/biomet/69.3.635`.
pub fn bootstrap_one_sample_harrell_davis_quantile(
    values: &[f64],
    p: f64,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<BootstrapCiResult, StatsError> {
    validate_finite_slice(values)?;
    if !p.is_finite() || !(0.0..=1.0).contains(&p) {
        return Err(StatsError::InvalidParameter { name: "p", value: p });
    }
    let weights = harrell_davis_weights(values.len(), p)?;
    bootstrap_ci_one_sample_impl(
        values,
        confidence,
        spec,
        |buf| {
            buf.sort_by(f64::total_cmp);
            Ok(harrell_davis_dot_sorted(buf, &weights)?)
        },
        |vals| {
            let jack = jackknife_one_sample_harrell_davis(vals, p)?;
            bca_one_sample_acceleration_partial(&jack)
        },
    )
}

/// Multi-quantile Harrell–Davis bootstrap sharing one resample draw and one sort per replicate
/// across all requested probabilities `ps`.
///
/// Produces bit-identical results to calling [`bootstrap_one_sample_harrell_davis_quantile`]
/// separately for each `p` with the same `spec`, while sorting each resample once instead of
/// `ps.len()` times.
pub(crate) fn bootstrap_one_sample_harrell_davis_quantiles_sorted(
    values: &[f64],
    sorted: &[f64],
    ps: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<Vec<Result<BootstrapCiResult, StatsError>>, StatsError> {
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(values)?;
    let n = values.len();
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "bootstrap CI", required: 2, actual: n });
    }
    validate_bootstrap_budget(spec, n, n)?;

    struct QuantileState {
        p: f64,
        weights: Vec<f64>,
        estimate: f64,
        replicates: Vec<f64>,
        dropped: u32,
        last_err: Option<StatsError>,
    }

    let b = spec.resamples as usize;
    let mut states: Vec<Result<QuantileState, StatsError>> = Vec::with_capacity(ps.len());
    for &p in ps {
        if !p.is_finite() || !(0.0..=1.0).contains(&p) {
            states.push(Err(StatsError::InvalidParameter { name: "p", value: p }));
            continue;
        }
        let weights = match harrell_davis_weights(n, p) {
            Ok(w) => w,
            Err(err) => {
                states.push(Err(err.into()));
                continue;
            }
        };
        let estimate = match harrell_davis_dot_sorted(sorted, &weights) {
            Ok(est) if est.is_finite() => est,
            Ok(est) => {
                states.push(Err(StatsError::InvalidParameter { name: "bootstrap_estimate", value: est }));
                continue;
            }
            Err(err) => {
                states.push(Err(err.into()));
                continue;
            }
        };
        states.push(Ok(QuantileState { p, weights, estimate, replicates: Vec::with_capacity(b), dropped: 0, last_err: None }));
    }

    if states.iter().any(Result::is_ok) {
        let mut rng = DeterministicRng::from_seed(spec.seed);
        let mut sample_buf = vec![0.0_f64; n];
        for _rep in 0..b {
            for slot in &mut sample_buf {
                let idx = rng.gen_index(n).ok_or(StatsError::EmptyInput)?;
                *slot = values[idx];
            }
            sample_buf.sort_by(f64::total_cmp);
            for state_res in &mut states {
                let Ok(st) = state_res else {
                    continue;
                };
                match harrell_davis_dot_sorted(&sample_buf, &st.weights) {
                    Ok(val) if val.is_finite() => st.replicates.push(val),
                    Ok(val) => {
                        st.dropped = st.dropped.saturating_add(1);
                        st.last_err = Some(StatsError::InvalidParameter { name: "bootstrap_resample_stat", value: val });
                    }
                    Err(err) => {
                        st.dropped = st.dropped.saturating_add(1);
                        st.last_err = Some(err.into());
                    }
                }
            }
        }
    }

    let min_valid = min_valid_bootstrap_replicates(b);
    let mut out = Vec::with_capacity(states.len());
    for state_res in states {
        match state_res {
            Err(err) => out.push(Err(err)),
            Ok(st) => {
                if st.replicates.len() < min_valid {
                    out.push(Err(st.last_err.unwrap_or(StatsError::InsufficientSampleSize {
                        context: "valid bootstrap replicates",
                        required: min_valid,
                        actual: st.replicates.len(),
                    })));
                    continue;
                }
                let acceleration = match spec.method {
                    BootstrapCiMethod::Percentile => None,
                    BootstrapCiMethod::Bca => {
                        match jackknife_one_sample_harrell_davis_sorted(sorted, st.p).and_then(|jack| bca_one_sample_acceleration_partial(&jack)) {
                            Ok(a) => Some(a),
                            Err(err) => {
                                out.push(Err(err));
                                continue;
                            }
                        }
                    }
                };
                out.push(
                    finalize_bootstrap_interval_core(st.estimate, st.replicates, st.dropped, confidence, spec, acceleration, false).map(|(ci, _)| ci),
                );
            }
        }
    }
    Ok(out)
}

fn paired_hedges_gz_from_diffs(diffs: &[f64]) -> Result<f64, StatsError> {
    let n = diffs.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "paired Hedges' gz bootstrap", required: 3, actual: n });
    }
    let m = SummaryMoments::from_slice(diffs)?;
    let sd = m.sample_sd()?;
    if !sd.is_finite() || sd <= 0.0 {
        return Err(StatsError::ZeroVariance { context: "paired Hedges' gz SD" });
    }
    let j = hedges_j_factor((n - 1) as f64)?;
    Ok(j * (m.mean / sd))
}

fn cliffs_delta_in_place(a: &[f64], b: &mut [f64]) -> Result<f64, StatsError> {
    if a.is_empty() || b.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    b.sort_by(f64::total_cmp);
    let mut gt: u64 = 0;
    let mut lt: u64 = 0;
    for &x in a {
        let lo = b.partition_point(|&y| y < x);
        let hi = b.partition_point(|&y| y <= x);
        gt += lo as u64;
        lt += (b.len() - hi) as u64;
    }
    let denom = (a.len() as f64) * (b.len() as f64);
    Ok(((gt as f64) - (lt as f64)) / denom)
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
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "paired Hedges' gz bootstrap", required: 3, actual: n });
    }
    let diffs: Vec<f64> = a.iter().zip(b.iter()).map(|(&x, &y)| x - y).collect();
    paired_hedges_gz_from_diffs(&diffs)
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

fn derive_bootstrap_sub_seed(base_seed: u64, offset: u64) -> u64 {
    base_seed.wrapping_add(offset) & BootstrapCiSpec::MAX_SEED
}

fn dist_result_cancellable(
    res: Result<(BootstrapCiResult, Option<BootstrapDensityCurve>), crate::CancellableStatsError>,
) -> Result<Result<BootstrapDistributionResult, StatsError>, crate::CancellableStatsError> {
    match res {
        Ok((ci, density)) => Ok(Ok(BootstrapDistributionResult { ci, density })),
        Err(crate::CancellableStatsError::Stats(e)) => Ok(Err(e)),
        Err(crate::CancellableStatsError::Cancelled) => Err(crate::CancellableStatsError::Cancelled),
    }
}

fn unwrap_non_cancelled_ci(
    res: Result<(BootstrapCiResult, Option<BootstrapDensityCurve>), crate::CancellableStatsError>,
) -> Result<BootstrapCiResult, StatsError> {
    match res {
        Ok((ci, _)) => Ok(ci),
        Err(crate::CancellableStatsError::Stats(e)) => Err(e),
        Err(crate::CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "bootstrap_cancelled" }),
    }
}

fn unpaired_effect_dist_raw(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    effect: EstimationEffectSize,
    want_density: bool,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(BootstrapCiResult, Option<BootstrapDensityCurve>), crate::CancellableStatsError> {
    match effect {
        EstimationEffectSize::MeanDifference => bootstrap_ci_two_sample_core(
            group_a,
            group_b,
            TwoSampleBootstrapOpts { confidence, spec, want_density, cancelled },
            |a, b| two_group_mean_diff_stat(a, b),
            |ga, gb| {
                let mb = SummaryMoments::from_slice(gb)?.mean;
                let ma = SummaryMoments::from_slice(ga)?.mean;
                let jack_a: Vec<f64> = jackknife_one_sample_means(ga)?.into_iter().map(|m| m - mb).collect();
                let jack_b: Vec<f64> = jackknife_one_sample_means(gb)?.into_iter().map(|m| ma - m).collect();
                bca_two_sample_acceleration_partial(&jack_a, &jack_b)
            },
        ),
        EstimationEffectSize::MedianDifference => bootstrap_ci_two_sample_core(
            group_a,
            group_b,
            TwoSampleBootstrapOpts {
                confidence,
                spec: BootstrapCiSpec { seed: derive_bootstrap_sub_seed(spec.seed, 1), ..spec },
                want_density,
                cancelled,
            },
            |a, b| Ok(median_in_place(a)? - median_in_place(b)?),
            |ga, gb| {
                let med_a = sample_median_stat(ga)?;
                let med_b = sample_median_stat(gb)?;
                let jack_a: Vec<f64> = jackknife_one_sample_medians(ga).into_iter().map(|m| m - med_b).collect();
                let jack_b: Vec<f64> = jackknife_one_sample_medians(gb).into_iter().map(|m| med_a - m).collect();
                bca_two_sample_acceleration_partial(&jack_a, &jack_b)
            },
        ),
        EstimationEffectSize::HedgesG => bootstrap_ci_two_sample_core(
            group_a,
            group_b,
            TwoSampleBootstrapOpts {
                confidence,
                spec: BootstrapCiSpec { seed: derive_bootstrap_sub_seed(spec.seed, 2), ..spec },
                want_density,
                cancelled,
            },
            |a, b| two_group_hedges_g_stat(a, b),
            jackknife_two_group_hedges_g_accel,
        ),
        EstimationEffectSize::CliffsDelta => bootstrap_ci_two_sample_core(
            group_a,
            group_b,
            TwoSampleBootstrapOpts {
                confidence,
                spec: BootstrapCiSpec { seed: derive_bootstrap_sub_seed(spec.seed, 3), ..spec },
                want_density,
                cancelled,
            },
            |a, b| cliffs_delta_in_place(a, b),
            jackknife_two_group_cliffs_delta_accel,
        ),
    }
}

fn paired_effect_dist_raw(
    diffs: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    effect: EstimationEffectSize,
    want_density: bool,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(BootstrapCiResult, Option<BootstrapDensityCurve>), crate::CancellableStatsError> {
    match effect {
        EstimationEffectSize::MeanDifference => bootstrap_ci_one_sample_core(
            diffs,
            confidence,
            spec,
            |d| sample_mean_stat(d),
            |vals| {
                let jack = jackknife_one_sample_means(vals)?;
                bca_one_sample_acceleration_partial(&jack)
            },
            want_density,
            cancelled,
        ),
        EstimationEffectSize::MedianDifference => bootstrap_ci_one_sample_core(
            diffs,
            confidence,
            BootstrapCiSpec { seed: derive_bootstrap_sub_seed(spec.seed, 1), ..spec },
            median_in_place,
            |vals| {
                let jack = jackknife_one_sample_medians(vals);
                bca_one_sample_acceleration_partial(&jack)
            },
            want_density,
            cancelled,
        ),
        EstimationEffectSize::HedgesG => bootstrap_ci_one_sample_core(
            diffs,
            confidence,
            BootstrapCiSpec { seed: derive_bootstrap_sub_seed(spec.seed, 2), ..spec },
            |d| paired_hedges_gz_from_diffs(d),
            jackknife_paired_hedges_gz_accel,
            want_density,
            cancelled,
        ),
        EstimationEffectSize::CliffsDelta => {
            Err(StatsError::IncompatibleAnalysisSpec { expected: "Cliff's delta requires an unpaired two-group comparison" }.into())
        }
    }
}

/// Compute a single two-group bootstrap confidence interval and pre-evaluated sampling density curve
/// for `effect` using the exact `R26.5` resampling kernels and sub-seeds (`R26.7`).
pub fn bootstrap_two_group_effect_distribution(
    group_a: &[f64],
    group_b: &[f64],
    paired: bool,
    effect: EstimationEffectSize,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<BootstrapDistributionResult, StatsError> {
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(group_a)?;
    validate_finite_slice(group_b)?;
    let raw = if paired {
        if group_a.len() != group_b.len() {
            return Err(StatsError::DimensionMismatch { expected: group_a.len(), actual: group_b.len() });
        }
        let diffs: Vec<f64> = group_a.iter().zip(group_b.iter()).map(|(&x, &y)| x - y).collect();
        paired_effect_dist_raw(&diffs, confidence, spec, effect, true, None)
    } else {
        unpaired_effect_dist_raw(group_a, group_b, confidence, spec, effect, true, None)
    };
    let (ci, density) = match raw {
        Ok(v) => v,
        Err(crate::CancellableStatsError::Stats(e)) => return Err(e),
        Err(crate::CancellableStatsError::Cancelled) => return Err(StatsError::NotConverged { algorithm: "bootstrap_cancelled" }),
    };
    Ok(BootstrapDistributionResult { ci, density })
}

/// Compute unpaired two-group bootstrap confidence intervals and density curves in one pass (`R26.7`).
pub fn bootstrap_two_group_unpaired_with_distributions(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<TwoGroupBootstrapDistributions, StatsError> {
    match bootstrap_two_group_unpaired_with_distributions_cancellable(group_a, group_b, confidence, spec, None) {
        Ok(v) => Ok(v),
        Err(crate::CancellableStatsError::Stats(e)) => Err(e),
        Err(crate::CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "bootstrap_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`bootstrap_two_group_unpaired_with_distributions`].
pub fn bootstrap_two_group_unpaired_with_distributions_cancellable(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<TwoGroupBootstrapDistributions, crate::CancellableStatsError> {
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(group_a)?;
    validate_finite_slice(group_b)?;
    let mean_difference =
        dist_result_cancellable(unpaired_effect_dist_raw(group_a, group_b, confidence, spec, EstimationEffectSize::MeanDifference, true, cancelled))?;
    let median_difference = dist_result_cancellable(unpaired_effect_dist_raw(
        group_a,
        group_b,
        confidence,
        spec,
        EstimationEffectSize::MedianDifference,
        true,
        cancelled,
    ))?;
    let hedges_g =
        dist_result_cancellable(unpaired_effect_dist_raw(group_a, group_b, confidence, spec, EstimationEffectSize::HedgesG, true, cancelled))?;
    let cliffs_delta = Some(dist_result_cancellable(unpaired_effect_dist_raw(
        group_a,
        group_b,
        confidence,
        spec,
        EstimationEffectSize::CliffsDelta,
        true,
        cancelled,
    ))?);
    Ok(TwoGroupBootstrapDistributions { mean_difference, median_difference, hedges_g, cliffs_delta, spec })
}

/// Compute paired two-group bootstrap confidence intervals and density curves in one pass (`R26.7`).
pub fn bootstrap_two_group_paired_with_distributions(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<TwoGroupBootstrapDistributions, StatsError> {
    match bootstrap_two_group_paired_with_distributions_cancellable(group_a, group_b, confidence, spec, None) {
        Ok(v) => Ok(v),
        Err(crate::CancellableStatsError::Stats(e)) => Err(e),
        Err(crate::CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "bootstrap_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`bootstrap_two_group_paired_with_distributions`].
pub fn bootstrap_two_group_paired_with_distributions_cancellable(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<TwoGroupBootstrapDistributions, crate::CancellableStatsError> {
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(group_a)?;
    validate_finite_slice(group_b)?;
    if group_a.len() != group_b.len() {
        return Err(StatsError::DimensionMismatch { expected: group_a.len(), actual: group_b.len() }.into());
    }
    let diffs: Vec<f64> = group_a.iter().zip(group_b.iter()).map(|(&x, &y)| x - y).collect();
    let mean_difference =
        dist_result_cancellable(paired_effect_dist_raw(&diffs, confidence, spec, EstimationEffectSize::MeanDifference, true, cancelled))?;
    let median_difference =
        dist_result_cancellable(paired_effect_dist_raw(&diffs, confidence, spec, EstimationEffectSize::MedianDifference, true, cancelled))?;
    let hedges_g = dist_result_cancellable(paired_effect_dist_raw(&diffs, confidence, spec, EstimationEffectSize::HedgesG, true, cancelled))?;
    Ok(TwoGroupBootstrapDistributions { mean_difference, median_difference, hedges_g, cliffs_delta: None, spec })
}

/// Compute bootstrap CIs for unpaired two-group mean difference, median difference, Hedges' *g*,
/// and Cliff's *delta* using distinct deterministic sub-seeds derived from `spec.seed`, with
/// closed-form `O(n)` / `O(n log n)` BCa jackknife acceleration.
pub fn bootstrap_two_group_unpaired(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<TwoGroupBootstrapSummary, StatsError> {
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(group_a)?;
    validate_finite_slice(group_b)?;
    let mean_difference =
        unwrap_non_cancelled_ci(unpaired_effect_dist_raw(group_a, group_b, confidence, spec, EstimationEffectSize::MeanDifference, false, None));
    let median_difference =
        unwrap_non_cancelled_ci(unpaired_effect_dist_raw(group_a, group_b, confidence, spec, EstimationEffectSize::MedianDifference, false, None));
    let hedges_g = unwrap_non_cancelled_ci(unpaired_effect_dist_raw(group_a, group_b, confidence, spec, EstimationEffectSize::HedgesG, false, None));
    let cliffs_delta =
        Some(unwrap_non_cancelled_ci(unpaired_effect_dist_raw(group_a, group_b, confidence, spec, EstimationEffectSize::CliffsDelta, false, None)));
    Ok(TwoGroupBootstrapSummary { mean_difference, median_difference, hedges_g, cliffs_delta, spec })
}

/// Compute bootstrap CIs for paired two-group mean difference, median difference, and Hedges' `g_z`
/// using distinct deterministic sub-seeds derived from `spec.seed`, with closed-form `O(n)` /
/// `O(n log n)` BCa jackknife acceleration.
pub fn bootstrap_two_group_paired(
    group_a: &[f64],
    group_b: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<TwoGroupBootstrapSummary, StatsError> {
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(group_a)?;
    validate_finite_slice(group_b)?;
    if group_a.len() != group_b.len() {
        return Err(StatsError::DimensionMismatch { expected: group_a.len(), actual: group_b.len() });
    }
    let diffs: Vec<f64> = group_a.iter().zip(group_b.iter()).map(|(&x, &y)| x - y).collect();
    let mean_difference =
        unwrap_non_cancelled_ci(paired_effect_dist_raw(&diffs, confidence, spec, EstimationEffectSize::MeanDifference, false, None));
    let median_difference =
        unwrap_non_cancelled_ci(paired_effect_dist_raw(&diffs, confidence, spec, EstimationEffectSize::MedianDifference, false, None));
    let hedges_g = unwrap_non_cancelled_ci(paired_effect_dist_raw(&diffs, confidence, spec, EstimationEffectSize::HedgesG, false, None));
    Ok(TwoGroupBootstrapSummary { mean_difference, median_difference, hedges_g, cliffs_delta: None, spec })
}

/// Result of a deterministic studentized bootstrap-*t* confidence interval for trimmed-mean
/// comparisons (Hesterberg 2015; Wilcox 2017, §5.3.2 & §5.9.2).
///
/// Uses Hyndman–Fan Type-6 quantiles of the pivotal studentized replicates
/// `T*_b = (theta*_b - theta_hat) / SE*_b` so the interval `[theta_hat - q_{1-alpha/2} * SE,
/// theta_hat - q_{alpha/2} * SE]` accounts for both skewness and small-sample variance-estimation
/// uncertainty.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StudentizedBootstrapCiResult {
    /// Observed point estimate `theta_hat`.
    pub estimate: f64,
    /// Analytic Winsorized standard error `SE` on the observed sample.
    pub observed_se: f64,
    /// Lower confidence bound `theta_hat - q_{1 - alpha/2}(T*) * SE`.
    pub lower: f64,
    /// Upper confidence bound `theta_hat - q_{alpha/2}(T*) * SE`.
    pub upper: f64,
    /// Empirical SD of the valid bootstrap point estimates `theta*_b`.
    pub bootstrap_se: f64,
    /// Lower Type-6 quantile `q_{alpha/2}` of the studentized replicates `T*`.
    pub t_quantile_lower: f64,
    /// Upper Type-6 quantile `q_{1 - alpha/2}` of the studentized replicates `T*`.
    pub t_quantile_upper: f64,
    /// Number of bootstrap resamples `B` requested.
    pub resamples: u32,
    /// Number of degenerate resamples (e.g. zero Winsorized variance) omitted.
    pub dropped_resamples: u32,
    /// Deterministic RNG seed used.
    pub seed: u64,
    /// Nominal confidence level percentage (e.g. `95.0`).
    pub confidence_percent: f64,
}

fn finalize_studentized_bootstrap(
    estimate: f64,
    observed_se: f64,
    mut t_stars: Vec<f64>,
    theta_stars: &[f64],
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<StudentizedBootstrapCiResult, StatsError> {
    let requested = spec.resamples as usize;
    let valid = t_stars.len();
    let dropped = requested.saturating_sub(valid) as u32;
    if valid < min_valid_bootstrap_replicates(requested) {
        return Err(StatsError::ZeroVariance { context: "studentized bootstrap-t (too many degenerate resamples with zero Winsorized variance)" });
    }
    t_stars.sort_by(f64::total_cmp);
    let alpha = confidence.alpha();
    let p_lo = (alpha * 0.5).clamp_or_lo(1e-12, 0.5);
    let p_hi = (1.0 - alpha * 0.5).clamp_or_lo(0.5, 1.0 - 1e-12);
    let q_lo = quantile_type6_sorted(&t_stars, p_lo).ok_or(StatsError::EmptyInput)?;
    let q_hi = quantile_type6_sorted(&t_stars, p_hi).ok_or(StatsError::EmptyInput)?;
    let lower = estimate - q_hi * observed_se;
    let upper = estimate - q_lo * observed_se;
    if !lower.is_finite() || !upper.is_finite() {
        return Err(StatsError::InvalidParameter { name: "studentized_bootstrap_ci", value: lower });
    }
    let bootstrap_se = SummaryMoments::from_slice(theta_stars)?.sample_sd().unwrap_or(0.0);
    Ok(StudentizedBootstrapCiResult {
        estimate,
        observed_se,
        lower,
        upper,
        bootstrap_se,
        t_quantile_lower: q_lo,
        t_quantile_upper: q_hi,
        resamples: spec.resamples,
        dropped_resamples: dropped,
        seed: spec.seed,
        confidence_percent: confidence.percent(),
    })
}

/// Deterministic studentized bootstrap-*t* confidence interval for the unpaired Yuen trimmed-mean
/// difference `trimmed_mean(A) - trimmed_mean(B)` (Wilcox 2017, §5.3.2; Hesterberg 2015).
pub fn bootstrap_yuen_unpaired_studentized_t(
    group_a: &[f64],
    group_b: &[f64],
    trim_proportion: f64,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<StudentizedBootstrapCiResult, StatsError> {
    match bootstrap_yuen_unpaired_studentized_t_cancellable(group_a, group_b, trim_proportion, confidence, spec, None) {
        Ok(v) => Ok(v),
        Err(crate::CancellableStatsError::Stats(e)) => Err(e),
        Err(crate::CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "bootstrap_yuen_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`bootstrap_yuen_unpaired_studentized_t`].
pub fn bootstrap_yuen_unpaired_studentized_t_cancellable(
    group_a: &[f64],
    group_b: &[f64],
    trim_proportion: f64,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<StudentizedBootstrapCiResult, crate::CancellableStatsError> {
    if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
        return Err(crate::CancellableStatsError::Cancelled);
    }
    validate_trim_proportion(trim_proportion)?;
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(group_a)?;
    validate_finite_slice(group_b)?;
    let na = group_a.len();
    let nb = group_b.len();
    validate_bootstrap_budget(spec, na.max(nb), na.saturating_add(nb))?;
    let (estimate, observed_se) = yuen_unpaired_diff_and_se(group_a, group_b, trim_proportion).ok_or(StatsError::ZeroVariance {
        context: "unpaired Yuen studentized bootstrap-t (insufficient remaining observations or zero Winsorized variance)",
    })?;

    let b = spec.resamples as usize;
    let mut rng = DeterministicRng::from_seed(spec.seed ^ 0x5955_454E_554E_5052);
    let mut buf_a = vec![0.0_f64; na];
    let mut buf_b = vec![0.0_f64; nb];
    let mut t_stars = Vec::with_capacity(b);
    let mut theta_stars = Vec::with_capacity(b);

    for rep in 0..b {
        if (rep & 63) == 0 && cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(crate::CancellableStatsError::Cancelled);
        }
        for slot in &mut buf_a {
            let Some(idx) = rng.gen_index(na) else {
                return Err(StatsError::EmptyInput.into());
            };
            *slot = group_a[idx];
        }
        for slot in &mut buf_b {
            let Some(idx) = rng.gen_index(nb) else {
                return Err(StatsError::EmptyInput.into());
            };
            *slot = group_b[idx];
        }
        if let Some((theta_b, se_b)) = yuen_unpaired_diff_and_se(&buf_a, &buf_b, trim_proportion) {
            let t_b = (theta_b - estimate) / se_b;
            if t_b.is_finite() {
                t_stars.push(t_b);
                theta_stars.push(theta_b);
            }
        }
    }

    Ok(finalize_studentized_bootstrap(estimate, observed_se, t_stars, &theta_stars, confidence, spec)?)
}

/// Deterministic studentized bootstrap-*t* confidence interval for paired trimmed-mean comparisons,
/// resampling whole matched pairs `(x_i, y_i)` with replacement for both
/// [`PairedTrimmedEstimand::WithinPairDifferences`] and [`PairedTrimmedEstimand::MarginalTrimmedMeans`]
/// (Wilcox 2017, §5.9.2; Hesterberg 2015).
pub fn bootstrap_yuen_paired_studentized_t(
    xs: &[f64],
    ys: &[f64],
    trim_proportion: f64,
    estimand: PairedTrimmedEstimand,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
) -> Result<StudentizedBootstrapCiResult, StatsError> {
    match bootstrap_yuen_paired_studentized_t_cancellable(xs, ys, trim_proportion, estimand, confidence, spec, None) {
        Ok(v) => Ok(v),
        Err(crate::CancellableStatsError::Stats(e)) => Err(e),
        Err(crate::CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "bootstrap_yuen_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`bootstrap_yuen_paired_studentized_t`].
pub fn bootstrap_yuen_paired_studentized_t_cancellable(
    xs: &[f64],
    ys: &[f64],
    trim_proportion: f64,
    estimand: PairedTrimmedEstimand,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<StudentizedBootstrapCiResult, crate::CancellableStatsError> {
    if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
        return Err(crate::CancellableStatsError::Cancelled);
    }
    validate_trim_proportion(trim_proportion)?;
    validate_bootstrap_spec(spec)?;
    validate_finite_slice(xs)?;
    validate_finite_slice(ys)?;
    if xs.len() != ys.len() {
        return Err(StatsError::DimensionMismatch { expected: xs.len(), actual: ys.len() }.into());
    }
    let n = xs.len();
    validate_bootstrap_budget(spec, n, n.saturating_mul(2))?;
    let (estimate, observed_se) = yuen_paired_estimate_and_se(xs, ys, trim_proportion, estimand).ok_or(StatsError::ZeroVariance {
        context: "paired Yuen studentized bootstrap-t (insufficient remaining pairs or zero Winsorized variance)",
    })?;

    let b = spec.resamples as usize;
    let estimand_salt = match estimand {
        PairedTrimmedEstimand::WithinPairDifferences => 0x5955_454E_5052_4449,
        PairedTrimmedEstimand::MarginalTrimmedMeans => 0x5955_454E_5052_4D47,
    };
    let mut rng = DeterministicRng::from_seed(spec.seed ^ estimand_salt);
    let mut buf_x = vec![0.0_f64; n];
    let mut buf_y = vec![0.0_f64; n];
    let mut t_stars = Vec::with_capacity(b);
    let mut theta_stars = Vec::with_capacity(b);

    for rep in 0..b {
        if (rep & 63) == 0 && cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(crate::CancellableStatsError::Cancelled);
        }
        for slot in 0..n {
            let Some(idx) = rng.gen_index(n) else {
                return Err(StatsError::EmptyInput.into());
            };
            buf_x[slot] = xs[idx];
            buf_y[slot] = ys[idx];
        }
        if let Some((theta_b, se_b)) = yuen_paired_estimate_and_se(&buf_x, &buf_y, trim_proportion, estimand) {
            let t_b = (theta_b - estimate) / se_b;
            if t_b.is_finite() {
                t_stars.push(t_b);
                theta_stars.push(theta_b);
            }
        }
    }

    Ok(finalize_studentized_bootstrap(estimate, observed_se, t_stars, &theta_stars, confidence, spec)?)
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

    #[test]
    fn small_sample_hedges_g_and_gz_drop_degenerate_resamples_and_handle_n2() {
        let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 2_000, seed: 42 };
        // Paired n = 5 distinct differences: ~96% chance of >= 1 constant resample across B=2000.
        let pa = [10.0, 12.0, 15.0, 11.0, 14.0];
        let pb = [8.5, 9.2, 11.0, 10.1, 10.5];
        let paired = bootstrap_two_group_paired(&pa, &pb, ConfidenceLevel::DEFAULT_95, spec).unwrap();
        let gz = paired.hedges_g.expect("paired Hedges' gz should drop occasional zero-variance resamples");
        assert!(gz.lower < gz.upper && gz.estimate.is_finite());

        // Unpaired n = 3 per group: both-constant resamples occur regularly across B=2000.
        let ua = [10.0, 11.5, 13.0];
        let ub = [7.0, 8.2, 9.5];
        let unpaired = bootstrap_two_group_unpaired(&ua, &ub, ConfidenceLevel::DEFAULT_95, spec).unwrap();
        let g = unpaired.hedges_g.expect("unpaired n=3 Hedges' g should succeed by dropping constant resamples");
        assert!(g.lower < g.upper && g.dropped_resamples > 0);

        // Unpaired n = 2 per group with BCa: leave-one-out has group size 1, handled cleanly.
        let ua2 = [10.0, 12.0];
        let ub2 = [6.0, 8.5];
        let unpaired_n2 = bootstrap_two_group_unpaired(&ua2, &ub2, ConfidenceLevel::DEFAULT_95, spec).unwrap();
        assert!(unpaired_n2.mean_difference.is_ok());
        assert!(unpaired_n2.hedges_g.is_ok(), "unpaired n=2 Hedges' g BCa should succeed: {:?}", unpaired_n2.hedges_g);

        // Paired n = 2: Hedges' J(df = 1) is mathematically undefined (requires n >= 3),
        // while mean_difference still succeeds cleanly; paired n = 3 (df_loo = 1) falls back to a = 0.0 (BC) and succeeds.
        let pa2 = [10.0, 14.0];
        let pb2 = [7.0, 9.0];
        let paired_n2 = bootstrap_two_group_paired(&pa2, &pb2, ConfidenceLevel::DEFAULT_95, spec).unwrap();
        assert!(paired_n2.mean_difference.is_ok());
        assert!(paired_n2.hedges_g.is_err());

        let pa3 = [10.0, 12.5, 15.0];
        let pb3 = [7.0, 8.8, 10.2];
        let paired_n3 = bootstrap_two_group_paired(&pa3, &pb3, ConfidenceLevel::DEFAULT_95, spec).unwrap();
        assert!(paired_n3.hedges_g.is_ok(), "paired n=3 Hedges' gz BCa should succeed: {:?}", paired_n3.hedges_g);
    }

    #[test]
    fn fast_closed_form_jackknifes_match_generic_leave_one_out() {
        let a = [1.2, 1.5, 2.1, 2.8, 3.4, 5.0, 7.2, 12.5, 18.0, 31.4];
        let b = [0.8, 1.9, 2.5, 3.1, 4.4, 6.2, 8.0, 10.5, 15.0];
        let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 600, seed: 123 };

        // One-sample median fast path vs generic path.
        let fast_med = bootstrap_one_sample_median(&a, ConfidenceLevel::DEFAULT_95, spec).unwrap();
        let gen_med = bootstrap_ci_one_sample(&a, ConfidenceLevel::DEFAULT_95, spec, sample_median_stat).unwrap();
        assert!((fast_med.lower - gen_med.lower).abs() < 1e-12);
        assert!((fast_med.upper - gen_med.upper).abs() < 1e-12);
        assert!((fast_med.acceleration_a.unwrap() - gen_med.acceleration_a.unwrap()).abs() < 1e-12);

        // Unpaired two-group fast paths vs generic paths.
        let summary = bootstrap_two_group_unpaired(&a, &b, ConfidenceLevel::DEFAULT_95, spec).unwrap();
        let gen_mean = bootstrap_ci_two_sample(&a, &b, ConfidenceLevel::DEFAULT_95, spec, two_group_mean_diff_stat).unwrap();
        let fast_mean = summary.mean_difference.unwrap();
        assert!((fast_mean.lower - gen_mean.lower).abs() < 1e-12);
        assert!((fast_mean.upper - gen_mean.upper).abs() < 1e-12);
        assert!((fast_mean.acceleration_a.unwrap() - gen_mean.acceleration_a.unwrap()).abs() < 1e-12);

        let gen_g =
            bootstrap_ci_two_sample(&a, &b, ConfidenceLevel::DEFAULT_95, BootstrapCiSpec { seed: spec.seed + 2, ..spec }, two_group_hedges_g_stat)
                .unwrap();
        let fast_g = summary.hedges_g.unwrap();
        assert!((fast_g.lower - gen_g.lower).abs() < 1e-12);
        assert!((fast_g.upper - gen_g.upper).abs() < 1e-12);
        assert!((fast_g.acceleration_a.unwrap() - gen_g.acceleration_a.unwrap()).abs() < 1e-11);

        let gen_cd = bootstrap_ci_two_sample(
            &a,
            &b,
            ConfidenceLevel::DEFAULT_95,
            BootstrapCiSpec { seed: spec.seed + 3, ..spec },
            two_group_cliffs_delta_stat,
        )
        .unwrap();
        let fast_cd = summary.cliffs_delta.unwrap().unwrap();
        assert!((fast_cd.lower - gen_cd.lower).abs() < 1e-12);
        assert!((fast_cd.upper - gen_cd.upper).abs() < 1e-12);
        assert!((fast_cd.acceleration_a.unwrap() - gen_cd.acceleration_a.unwrap()).abs() < 1e-12);
    }

    #[test]
    fn bootstrap_enforces_sample_size_budget_and_exact_seed_limit() {
        let spec = BootstrapCiSpec::default();
        // Exceeds MAX_BOOTSTRAP_SAMPLE_SIZE -> immediate typed error.
        let huge = vec![1.0_f64; MAX_BOOTSTRAP_SAMPLE_SIZE + 1];
        assert!(matches!(
            bootstrap_one_sample_median(&huge, ConfidenceLevel::DEFAULT_95, spec),
            Err(StatsError::InvalidParameter { name: "bootstrap_sample_size", .. })
        ));
        // Generic BCa jackknife rejects > MAX_BCA_GENERIC_JACKKNIFE_SIZE.
        let med_large: Vec<f64> = (0..(MAX_BCA_GENERIC_JACKKNIFE_SIZE + 10)).map(|i| i as f64).collect();
        assert!(matches!(
            bootstrap_ci_one_sample(&med_large, ConfidenceLevel::DEFAULT_95, spec, sample_median_stat),
            Err(StatsError::InvalidParameter { name: "bca_jackknife_sample_size", .. })
        ));
        // Fast O(n log n) median bootstrap handles n > MAX_BCA_GENERIC_JACKKNIFE_SIZE quickly.
        let fast_large = bootstrap_one_sample_median(
            &med_large,
            ConfidenceLevel::DEFAULT_95,
            BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 250, seed: 42 },
        )
        .unwrap();
        assert!(fast_large.lower < fast_large.upper);

        // Seed > 2^53 - 1 rejected; seed == 2^53 - 1 accepted and exact in f64.
        assert!(matches!(
            validate_bootstrap_spec(BootstrapCiSpec { seed: BootstrapCiSpec::MAX_SEED + 1, ..spec }),
            Err(StatsError::InvalidParameter { name: "bootstrap_seed", .. })
        ));
        let max_seed_spec = BootstrapCiSpec { seed: BootstrapCiSpec::MAX_SEED, resamples: 200, ..spec };
        let res = bootstrap_one_sample_median(&[1.0, 2.0, 3.0, 4.0, 5.0, 7.0], ConfidenceLevel::DEFAULT_95, max_seed_spec).unwrap();
        assert_eq!((res.seed as f64) as u64, BootstrapCiSpec::MAX_SEED);
    }

    #[test]
    fn jackknife_hedges_g_guards_cancellation_noise_on_constant_leave_one_out() {
        // Removing the single differing observation `1.3` leaves three identical `1.0` values;
        // naive `css - (n/(n-1)) * (x - mean)^2` yields ~1e-17 cancellation noise instead of 0,
        // producing a ~1e9 phantom Hedges' g replicate that saturates acceleration_a to ~0.577.
        let diffs = [1.0, 1.0, 1.0, 1.3];
        let a_paired_direct = jackknife_paired_hedges_gz_accel(&diffs).unwrap();
        assert!(a_paired_direct.abs() < 1e-12, "degenerate LOO replicate must be skipped in paired jackknife, got a={a_paired_direct}");

        let unpaired_a = [1.0, 1.0, 1.0, 1.3];
        let unpaired_b = [5.0, 5.0, 5.0, 5.0];
        let a_unpaired_direct = jackknife_two_group_hedges_g_accel(&unpaired_a, &unpaired_b).unwrap();
        assert!(a_unpaired_direct.abs() < 1e-12, "degenerate LOO replicate must be skipped in unpaired jackknife, got a={a_unpaired_direct}");

        let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 400, seed: 77 };
        let paired = bootstrap_two_group_paired(&[0.0, 0.0, 0.0, 0.0], &diffs, ConfidenceLevel::DEFAULT_95, spec).unwrap();
        let paired_g = paired.hedges_g.expect("paired Hedges' gz BCa should succeed");
        let a_paired = paired_g.acceleration_a.unwrap();
        assert!(a_paired.abs() < 1e-12, "cancellation phantom saturated paired acceleration_a: {a_paired}");
    }

    #[test]
    fn multi_quantile_harrell_davis_bootstrap_is_bit_identical_to_single_calls() {
        let values = [1.4, 2.1, 2.1, 3.8, 5.2, 7.9, 8.4, 11.3, 14.0, 19.6, 22.5, 31.2];
        let sorted = sorted_finite(&values);
        let ps = [0.5, 0.25, 0.75];
        for method in [BootstrapCiMethod::Percentile, BootstrapCiMethod::Bca] {
            let spec = BootstrapCiSpec { method, resamples: 250, seed: 1245 };
            let multi = bootstrap_one_sample_harrell_davis_quantiles_sorted(&values, &sorted, &ps, ConfidenceLevel::DEFAULT_95, spec).unwrap();
            assert_eq!(multi.len(), ps.len());
            for (&p, res) in ps.iter().zip(multi) {
                let single = bootstrap_one_sample_harrell_davis_quantile(&values, p, ConfidenceLevel::DEFAULT_95, spec).unwrap();
                let batch = res.unwrap();
                assert_eq!(batch.estimate.to_bits(), single.estimate.to_bits());
                assert_eq!(batch.lower.to_bits(), single.lower.to_bits());
                assert_eq!(batch.upper.to_bits(), single.upper.to_bits());
                assert_eq!(batch.bootstrap_se.to_bits(), single.bootstrap_se.to_bits());
            }
        }
    }
}

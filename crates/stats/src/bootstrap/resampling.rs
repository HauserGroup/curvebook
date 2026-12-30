//! Core deterministic nonparametric bootstrap resampling loops (one-sample, two-sample, paired).
//!
//! # References
//!
//! - Efron, B. (1987). Better bootstrap confidence intervals. *Journal of the American
//!   Statistical Association*, 82(397), 171-185. `doi:10.1080/01621459.1987.10478410`.
//! - Efron, B., & Tibshirani, R. J. (1993). *An Introduction to the Bootstrap*. Chapman & Hall/CRC.
//!   Ch. 13-14. `doi:10.1201/9780429246593`.
//! - DiCiccio, T. J., & Efron, B. (1996). Bootstrap confidence intervals. *Statistical Science*,
//!   11(3), 189-228. `doi:10.1214/ss/1032280214`.

use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec};
use curvebook_math::ConfidenceLevel;
use curvebook_math::rng::DeterministicRng;
use curvebook_math::sum::SummaryMoments;

use super::bca::{bca_adjusted_quantiles, bca_one_sample_acceleration_partial, bca_two_sample_acceleration_partial};
use super::kde::{DEFAULT_BOOTSTRAP_KDE_SAMPLES, gaussian_kde_profile_sorted};
use super::types::{
    BootstrapCiResult, BootstrapDensityCurve, MAX_BCA_GENERIC_JACKKNIFE_SIZE, MAX_BOOTSTRAP_RESAMPLE_WORK, MAX_BOOTSTRAP_SAMPLE_SIZE,
};
use crate::common::{quantile_sorted, validate_finite_slice};
use crate::error::StatsError;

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

pub(super) fn validate_bootstrap_budget(spec: BootstrapCiSpec, max_group_n: usize, total_n: usize) -> Result<(), StatsError> {
    if max_group_n > MAX_BOOTSTRAP_SAMPLE_SIZE {
        return Err(StatsError::InvalidParameter { name: "bootstrap_sample_size", value: max_group_n as f64 });
    }
    let work = u64::from(spec.resamples).saturating_mul(total_n as u64);
    if work > MAX_BOOTSTRAP_RESAMPLE_WORK {
        return Err(StatsError::InvalidParameter { name: "bootstrap_work_budget", value: work as f64 });
    }
    Ok(())
}

pub(super) fn min_valid_bootstrap_replicates(requested: usize) -> usize {
    (requested / 4).max(20).min(requested)
}

pub(super) fn finalize_bootstrap_interval_core(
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
    replicates.sort_unstable_by(f64::total_cmp);

    if curvebook_math::varies_only_by_rounding(&replicates) {
        let context = match spec.method {
            BootstrapCiMethod::Percentile => "bootstrap percentile CI (degenerate bootstrap distribution)",
            BootstrapCiMethod::Bca => "bootstrap BCa bias correction (degenerate bootstrap distribution)",
        };
        return Err(StatsError::ZeroVariance { context });
    }

    let (alpha1, alpha2, bias_correction_z0, acceleration_a) = match spec.method {
        BootstrapCiMethod::Percentile => {
            let half_alpha = 0.5 * confidence.alpha();
            (half_alpha, 1.0 - half_alpha, None, None)
        }
        BootstrapCiMethod::Bca => {
            // CB-1604: Apply the tie-symmetric mid-p proportion
            // `(count(< est) + 0.5 * count(== est)) / B` so discrete statistics (medians, median
            // differences, Cliff's delta) preserve sign-flip symmetry and remain defined when the
            // sample statistic sits on a boundary tie.
            let count_less = replicates.iter().filter(|&&v| v < estimate).count();
            let count_equal = replicates.iter().filter(|&&v| v == estimate).count();
            let prop_less = ((count_less as f64) + 0.5 * (count_equal as f64)) / (b as f64);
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

pub(super) fn bootstrap_ci_one_sample_core<F, J>(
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
    if curvebook_math::varies_only_by_rounding(values) {
        return Err(StatsError::ZeroVariance { context: "bootstrap CI (constant or rounding-identical sample)" }.into());
    }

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

pub(super) fn bootstrap_ci_one_sample_impl<F, J>(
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
pub(super) struct TwoSampleBootstrapOpts<'a> {
    pub(super) confidence: ConfidenceLevel,
    pub(super) spec: BootstrapCiSpec,
    pub(super) want_density: bool,
    pub(super) cancelled: Option<&'a std::sync::atomic::AtomicBool>,
}

pub(super) fn bootstrap_ci_two_sample_core<F, J>(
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
    if curvebook_math::varies_only_by_rounding(group_a) && curvebook_math::varies_only_by_rounding(group_b) {
        return Err(StatsError::ZeroVariance { context: "two-sample bootstrap CI (constant or rounding-identical groups)" }.into());
    }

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

pub(super) fn bootstrap_ci_two_sample_impl<F, J>(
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
/// use [`bootstrap_one_sample_median`](super::bootstrap_one_sample_median) or [`bootstrap_two_group_unpaired`](super::bootstrap_two_group_unpaired)/[`bootstrap_two_group_paired`](super::bootstrap_two_group_paired)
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

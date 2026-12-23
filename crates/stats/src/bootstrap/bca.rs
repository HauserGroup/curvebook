//! Bias-corrected and accelerated (BCa) jackknife acceleration and quantile adjustments.
//!
//! # References
//!
//! - Efron, B. (1987). Better bootstrap confidence intervals. *Journal of the American
//!   Statistical Association*, 82(397), 171-185. `doi:10.1080/01621459.1987.10478410`.
//! - Efron, B., & Tibshirani, R. J. (1993). *An Introduction to the Bootstrap*. Chapman & Hall/CRC.
//!   Ch. 14. `doi:10.1201/9780429246593`.
//! - DiCiccio, T. J., & Efron, B. (1996). Bootstrap confidence intervals. *Statistical Science*,
//!   11(3), 189-228. `doi:10.1214/ss/1032280214`.

use curvebook_math::dist::{norm_cdf, norm_ppf};
use curvebook_math::sum::{NeumaierSum, SummaryMoments};
use curvebook_math::{ConfidenceLevel, SafeClamp};

use super::types::BcaParameters;
use crate::common::validate_finite_slice;
use crate::error::StatsError;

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
/// given `prop_less` (the mid-p tie-symmetric proportion `(count(theta*_b < theta_hat) + 0.5 *
/// count(theta*_b == theta_hat)) / B`, reducing to `count(theta*_b < theta_hat) / B` when ties
/// are absent), jackknife `acceleration`, and nominal `confidence` (Efron 1987, eq. 1.7-1.9;
/// DiCiccio & Efron 1996).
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

pub(super) fn bca_one_sample_acceleration_partial(jack: &[f64]) -> Result<f64, StatsError> {
    if jack.len() < 2 { Ok(0.0) } else { bca_jackknife_acceleration(jack) }
}

pub(super) fn bca_two_sample_acceleration_partial(jack_a: &[f64], jack_b: &[f64]) -> Result<f64, StatsError> {
    match (jack_a.len() >= 2, jack_b.len() >= 2) {
        (true, true) => bca_two_sample_jackknife_acceleration(jack_a, jack_b),
        (true, false) => bca_jackknife_acceleration(jack_a),
        (false, true) => bca_jackknife_acceleration(jack_b),
        (false, false) => Ok(0.0),
    }
}

//! Gaussian kernel density estimation over sorted bootstrap replicates.
//!
//! # References
//!
//! - Silverman, B. W. (1986). *Density Estimation for Statistics and Data Analysis*. Chapman & Hall,
//!   eq. 3.31 (Gaussian kernel density rule-of-thumb bandwidth `0.9 * min(s, IQR / 1.34) * n^(-1/5)`).
//! - Ho, J., Tumkaya, T., Aryal, S., Choi, H., & Claridge-Chang, A. (2019). Moving beyond
//!   *P* values: data analysis with estimation graphics. *Nature Methods*, 16(7), 565-566.
//!   `doi:10.1038/s41592-019-0470-3`.

use curvebook_math::SafeClamp;
use curvebook_math::sum::SummaryMoments;

use super::types::BootstrapDensityCurve;
use crate::common::quartiles_hinge;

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

    let inv_h = 1.0 / h;
    let use_inv_h = inv_h.is_finite();
    let grid_span = hi - lo;
    let grid_span_finite = grid_span.is_finite();
    let mut raw = Vec::with_capacity(samples);
    let mut max_d = 0.0_f64;

    if n <= 5_000 {
        for i in 0..samples {
            let frac = (i as f64) / ((samples - 1) as f64);
            let y = if grid_span_finite { lo + grid_span * frac } else { lo * (1.0 - frac) + hi * frac };
            let mut sum_k = 0.0_f64;
            for &obs in sorted {
                let z = if use_inv_h { (y - obs) * inv_h } else { (y - obs) / h };
                sum_k += (-0.5 * z * z).exp();
            }
            max_d = max_d.max(sum_k);
            raw.push((y, sum_k));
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
            let frac = (i as f64) / ((samples - 1) as f64);
            let y = if grid_span_finite { lo + grid_span * frac } else { lo * (1.0 - frac) + hi * frac };
            let mut sum_k = 0.0_f64;
            for (&c, &w) in centers.iter().zip(weights.iter()) {
                if w > 0.0 {
                    let z = if use_inv_h { (y - c) * inv_h } else { (y - c) / h };
                    sum_k += w * (-0.5 * z * z).exp();
                }
            }
            max_d = max_d.max(sum_k);
            raw.push((y, sum_k));
        }
    }

    if !max_d.is_finite() || max_d <= 0.0 {
        return None;
    }
    let points = raw.into_iter().map(|(y, d)| (y, (d / max_d).clamp_or_lo(0.0, 1.0))).collect();
    Some(BootstrapDensityCurve { points, bandwidth: h, support_min: min_v, support_max: max_v })
}

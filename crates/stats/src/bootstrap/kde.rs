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

const BINS: usize = 512;

struct KdeGrid {
    origin: f64,
    lo: f64,
    hi: f64,
    h: f64,
    inv_h: f64,
    use_inv_h: bool,
    samples: usize,
}

impl KdeGrid {
    #[inline]
    fn grid_y(&self, i: usize, grid_span: f64, grid_span_finite: bool) -> f64 {
        let frac = (i as f64) / ((self.samples - 1) as f64);
        if grid_span_finite { self.lo + grid_span * frac } else { self.lo * (1.0 - frac) + self.hi * frac }
    }

    #[inline]
    fn scaled_diff(&self, y: f64, obs: f64) -> f64 {
        let diff = y - obs;
        if diff.is_finite() { if self.use_inv_h { diff * self.inv_h } else { diff / self.h } } else { (0.5 * y - 0.5 * obs) / (0.5 * self.h) }
    }
}

fn silverman_bandwidth(work: &[f64], span: f64) -> Option<f64> {
    let (q1, _, q3) = quartiles_hinge(work)?;
    let sd = SummaryMoments::from_slice(work).ok().and_then(|m| m.sample_sd().ok()).unwrap_or(0.0);
    let iqr_raw = q3 - q1;
    let iqr = if iqr_raw.is_finite() { iqr_raw.max(0.0) } else { 0.0 };
    let spread = if sd.is_finite() && sd > 0.0 && iqr > 0.0 {
        sd.min(iqr / 1.34)
    } else if sd.is_finite() && sd > 0.0 {
        sd
    } else {
        span * 0.25
    };
    let h = if spread.is_finite() && spread > 0.0 { 0.9 * spread * (work.len() as f64).powf(-0.2) } else { span * 0.1 };
    if h.is_finite() && h > 0.0 { Some(h) } else { None }
}

fn eval_kde_direct(work: &[f64], grid: &KdeGrid) -> (Vec<(f64, f64)>, f64) {
    let grid_span = grid.hi - grid.lo;
    let grid_span_finite = grid_span.is_finite();
    let mut raw = Vec::with_capacity(grid.samples);
    let mut max_d = 0.0_f64;
    for i in 0..grid.samples {
        let y = grid.grid_y(i, grid_span, grid_span_finite);
        let mut sum_k = 0.0_f64;
        for &obs in work {
            let z = grid.scaled_diff(y, obs);
            sum_k += (-0.5 * z * z).exp();
        }
        max_d = max_d.max(sum_k);
        raw.push((grid.origin + y, sum_k));
    }
    (raw, max_d)
}

fn accumulate_linear_bins(work: &[f64], min_v: f64, max_v: f64, span: f64, centered_mode: bool) -> ([f64; BINS], [f64; BINS]) {
    let mut weights = [0.0_f64; BINS];
    let mut centers = [0.0_f64; BINS];
    let max_bin = (BINS - 1) as f64;
    let mut add_weight = |pos: f64| {
        let idx = (pos.floor() as usize).min(BINS - 2);
        let frac = (pos - (idx as f64)).clamp_or_lo(0.0, 1.0);
        if let Some(slot) = weights.get_mut(idx) {
            *slot += 1.0 - frac;
        }
        if let Some(slot) = weights.get_mut(idx + 1) {
            *slot += frac;
        }
    };
    if centered_mode {
        let bin_w = span / max_bin;
        for (b, c) in centers.iter_mut().enumerate() {
            *c = (b as f64) * bin_w;
        }
        if bin_w > 0.0 {
            for &obs in work {
                add_weight((obs / bin_w).clamp_or_lo(0.0, max_bin));
            }
        } else {
            weights[0] = work.len() as f64;
        }
    } else {
        let half_bin_w = (0.5 * max_v - 0.5 * min_v) / max_bin;
        for (b, c) in centers.iter_mut().enumerate() {
            let frac = (b as f64) / max_bin;
            *c = min_v * (1.0 - frac) + max_v * frac;
        }
        for &obs in work {
            add_weight(((0.5 * obs - 0.5 * min_v) / half_bin_w).clamp_or_lo(0.0, max_bin));
        }
    }
    (centers, weights)
}

fn eval_kde_binned(work: &[f64], min_v: f64, max_v: f64, span: f64, centered_mode: bool, grid: &KdeGrid) -> (Vec<(f64, f64)>, f64) {
    // Linear-binned KDE approximation (512 bins over [work_min, work_max]) keeps O(N + G * B) fast for huge replicate counts.
    let (centers, weights) = accumulate_linear_bins(work, min_v, max_v, span, centered_mode);
    let grid_span = grid.hi - grid.lo;
    let grid_span_finite = grid_span.is_finite();
    let mut raw = Vec::with_capacity(grid.samples);
    let mut max_d = 0.0_f64;
    for i in 0..grid.samples {
        let y = grid.grid_y(i, grid_span, grid_span_finite);
        let mut sum_k = 0.0_f64;
        for (&c, &w) in centers.iter().zip(weights.iter()) {
            if w > 0.0 {
                let z = grid.scaled_diff(y, c);
                sum_k += w * (-0.5 * z * z).exp();
            }
        }
        max_d = max_d.max(sum_k);
        raw.push((grid.origin + y, sum_k));
    }
    (raw, max_d)
}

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
    let span = max_v - min_v;
    let centered_mode = span.is_finite();
    // Center at min_v whenever `max_v - min_v` is finite so large constant offsets (e.g. 1e12 + eps)
    // do not suffer catastrophic cancellation in quartiles, SD, grid spacing, or kernel evaluation.
    let centered_buf: Vec<f64>;
    let work: &[f64] = if centered_mode {
        centered_buf = sorted.iter().map(|&v| v - min_v).collect();
        &centered_buf
    } else {
        sorted
    };
    let origin = if centered_mode { min_v } else { 0.0 };
    let work_min = if centered_mode { 0.0 } else { min_v };
    let work_max = if centered_mode { span } else { max_v };

    let h = silverman_bandwidth(work, span)?;
    let mut lo = if clip_to_observed { work_min } else { work_min - 2.0 * h };
    let mut hi = if clip_to_observed { work_max } else { work_max + 2.0 * h };
    if let Some((clamp_lo, clamp_hi)) = domain_clamp {
        if clamp_lo.is_finite() {
            lo = lo.max(clamp_lo - origin);
        }
        if clamp_hi.is_finite() {
            hi = hi.min(clamp_hi - origin);
        }
    }
    if !lo.is_finite() || !hi.is_finite() || hi <= lo || !(origin + lo).is_finite() || !(origin + hi).is_finite() {
        return None;
    }

    let inv_h = if h.is_normal() { 1.0 / h } else { 0.0 };
    let grid = KdeGrid { origin, lo, hi, h, inv_h, use_inv_h: h.is_normal() && inv_h.is_normal(), samples };
    let (raw, max_d) = if n <= 5_000 { eval_kde_direct(work, &grid) } else { eval_kde_binned(work, min_v, max_v, span, centered_mode, &grid) };

    if !max_d.is_finite() || max_d <= 0.0 {
        return None;
    }
    let points = raw.into_iter().map(|(y, d)| (y, (d / max_d).clamp_or_lo(0.0, 1.0))).collect();
    Some(BootstrapDensityCurve { points, bandwidth: h, support_min: min_v, support_max: max_v })
}

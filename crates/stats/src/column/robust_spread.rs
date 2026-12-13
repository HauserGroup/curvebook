//! Robust measures of univariate data dispersion: unscaled and consistency-scaled MAD,
//! and the Rousseeuw & Croux (1993) *S*<sub>n</sub> and *Q*<sub>n</sub> scale estimators.
//!
//! All estimators in this module describe the **spread of the data** in original units,
//! not the sampling precision (standard error) of a location estimate.
//!
//! # References
//!
//! - Hampel, F. R. (1974). The influence curve and its role in robust estimation. *Journal of
//!   the American Statistical Association*, 69(346), 383-393.
//!   `doi:10.1080/01621459.1974.10482962`.
//! - Rousseeuw, P. J., & Croux, C. (1993). Alternatives to the median absolute deviation.
//!   *Journal of the American Statistical Association*, 88(424), 1273-1283.
//!   `doi:10.1080/01621459.1993.10476408`.
//! - Croux, C., & Rousseeuw, P. J. (1992). Time-efficient algorithms for two highly robust
//!   estimators of scale. In Y. Dodge & J. Whittaker (Eds.), *Computational Statistics*
//!   (Vol. 1, pp. 411-428). Physica-Verlag.
//! - Johnson, D. B., & Mizoguchi, T. (1978). Selecting the *K*th element in `X + Y` and
//!   `X_1 + X_2 + ... + X_m`. *SIAM Journal on Computing*, 7(2), 147-153.
//!   `doi:10.1137/0207013`.

use serde::{Deserialize, Serialize};

use crate::common::{sorted_finite, validate_finite_slice};
use crate::error::StatsError;

/// Maximum number of observations accepted by the pairwise-difference robust spread estimators
/// (*S*<sub>n</sub> and *Q*<sub>n</sub>) to guarantee bounded CPU and memory usage (`100,000`).
pub const MAX_ROBUST_SPREAD_SAMPLE_SIZE: usize = 100_000;

/// Normal-distribution consistency factor `1 / Phi^{-1}(3/4) ≈ 1.482602218505602` scaling the
/// median absolute deviation (MAD) to estimate Gaussian standard deviation `sigma` (Hampel 1974).
pub const MAD_NORMAL_CONSISTENCY_FACTOR: f64 = 1.482_602_218_505_602;

/// Asymptotic Gaussian consistency factor `1.1926` for the Rousseeuw & Croux (1993) *S*<sub>n</sub>
/// scale estimator.
pub const SN_NORMAL_CONSISTENCY_FACTOR: f64 = 1.1926;

/// Asymptotic Gaussian consistency factor `1 / (sqrt(2) * Phi^{-1}(5/8)) ≈ 2.219144465985076`
/// for the Rousseeuw & Croux (1993) *Q*<sub>n</sub> scale estimator.
pub const QN_NORMAL_CONSISTENCY_FACTOR: f64 = 2.219_144_465_985_076;

/// Maximum narrowing iterations for the exact `O(n log n)` Johnson–Mizoguchi / Croux–Rousseeuw
/// pairwise-difference selection loop in *Q*<sub>n</sub>.
const QN_MAX_SELECT_ITERATIONS: usize = 256;

/// Candidate count threshold below which *Q*<sub>n</sub> collects remaining active pairwise
/// differences directly and selects the exact order statistic (`<= 65,536` floats = 512 KiB).
const QN_DIRECT_COLLECT_THRESHOLD: usize = 65_536;

/// Robust measures of univariate data dispersion describing the spread of observations
/// (not the precision/standard error of a location estimate).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RobustSpreadSummary {
    /// Unscaled median absolute deviation `median_i |x_i - median(x)|` in data units.
    pub mad_unscaled: f64,
    /// Consistency-scaled MAD `1.482602218505602 * MAD` estimating Gaussian `sigma` (Hampel 1974).
    pub mad_scaled: f64,
    /// Rousseeuw & Croux (1993) *S*<sub>n</sub> scale estimator with finite-sample correction `c_n` (`None` when `n < 2`).
    pub sn: Option<f64>,
    /// Rousseeuw & Croux (1993) *Q*<sub>n</sub> scale estimator with finite-sample correction `d_n` (`None` when `n < 2`).
    pub qn: Option<f64>,
}

/// Standard sample median of a non-empty ascending-sorted slice (`x_{(m)}` for odd `n`,
/// midpoint of the two middle order statistics for even `n`).
fn median_of_sorted(sorted: &[f64]) -> Option<f64> {
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    let mid = n / 2;
    if n % 2 == 1 {
        sorted.get(mid).copied()
    } else {
        let lo = *sorted.get(mid - 1)?;
        let hi = *sorted.get(mid)?;
        let diff = hi - lo;
        if diff.is_finite() { Some(lo + 0.5 * diff) } else { Some(0.5 * lo + 0.5 * hi) }
    }
}

/// Compute the unscaled median absolute deviation `median_i |x_i - median(x)|` (Hampel 1974)
/// describing the dispersion of observations in `values`.
///
/// Requires `n >= 1` finite observations. Returns `0.0` for `n == 1` or constant/all-tied data.
///
/// # Errors
///
/// Returns [`StatsError::EmptyInput`] when `values` is empty or [`StatsError::Math`]
/// when any observation is `NaN` or `±Inf`.
pub fn mad_unscaled(values: &[f64]) -> Result<f64, StatsError> {
    validate_finite_slice(values)?;
    let sorted = sorted_finite(values);
    mad_unscaled_from_sorted(&sorted)
}

fn mad_unscaled_from_sorted(sorted: &[f64]) -> Result<f64, StatsError> {
    let n = sorted.len();
    if n == 0 {
        return Err(StatsError::EmptyInput);
    }
    if n == 1 || sorted[0] == sorted[n - 1] {
        return Ok(0.0);
    }
    let med = median_of_sorted(sorted).ok_or(StatsError::EmptyInput)?;
    let mut abs_devs: Vec<f64> = Vec::with_capacity(n);
    for &x in sorted {
        let d = (x - med).abs();
        if !d.is_finite() {
            return Err(StatsError::InvalidParameter { name: "mad_deviation_overflow", value: d });
        }
        abs_devs.push(d);
    }
    abs_devs.sort_by(f64::total_cmp);
    median_of_sorted(&abs_devs).ok_or(StatsError::EmptyInput)
}

/// Compute the consistency-scaled median absolute deviation `1.482602218505602 * MAD`
/// (Hampel 1974), calibrated to estimate the standard deviation `sigma` under a Gaussian model.
///
/// Describes the dispersion of the data, not the precision of an estimate.
///
/// # Errors
///
/// Returns [`StatsError::EmptyInput`] when `values` is empty, [`StatsError::Math`]
/// when any observation is non-finite, or [`StatsError::InvalidParameter`] on overflow.
pub fn mad_scaled(values: &[f64]) -> Result<f64, StatsError> {
    let raw = mad_unscaled(values)?;
    let scaled = raw * MAD_NORMAL_CONSISTENCY_FACTOR;
    if !scaled.is_finite() {
        return Err(StatsError::InvalidParameter { name: "mad_scaled_overflow", value: scaled });
    }
    Ok(scaled)
}

/// Finite-sample correction factor `c_n` for Rousseeuw & Croux (1993) *S*<sub>n</sub>
/// (Croux & Rousseeuw 1992, Table 1).
#[must_use]
pub fn sn_finite_sample_factor(n: usize) -> f64 {
    match n {
        0 | 1 => 1.0,
        2 => 0.743,
        3 => 1.851,
        4 => 0.954,
        5 => 1.351,
        6 => 0.993,
        7 => 1.198,
        8 => 1.005,
        9 => 1.131,
        _ if n % 2 == 1 => (n as f64) / ((n as f64) - 0.9),
        _ => 1.0,
    }
}

/// Finite-sample correction factor `d_n` for Rousseeuw & Croux (1993) *Q*<sub>n</sub>
/// (Croux & Rousseeuw 1992, Table 2).
#[must_use]
pub fn qn_finite_sample_factor(n: usize) -> f64 {
    match n {
        0 | 1 => 1.0,
        2 => 0.399,
        3 => 0.994,
        4 => 0.512,
        5 => 0.844,
        6 => 0.611,
        7 => 0.857,
        8 => 0.669,
        9 => 0.872,
        _ if n % 2 == 1 => (n as f64) / ((n as f64) + 1.4),
        _ => (n as f64) / ((n as f64) + 3.8),
    }
}

/// Find the 1-based `k`-th smallest element in the union of two ascending virtual arrays
/// `L[t] = sorted[i] - sorted[i - 1 - t]` (`0 <= t < left_len`) and
/// `R[t] = sorted[i + 1 + t] - sorted[i]` (`0 <= t < right_len`) in `O(log n)` time.
fn kth_smallest_from_sorted_anchor(sorted: &[f64], i: usize, k_1based: usize) -> Result<f64, StatsError> {
    let n = sorted.len();
    let left_len = i;
    let right_len = n - 1 - i;
    let x_i = sorted[i];

    // Binary search on `a_take` (number of elements taken from `L`), with `b_take = k - a_take`
    // taken from `R`.
    let mut lo = k_1based.saturating_sub(right_len);
    let mut hi = left_len.min(k_1based);

    while lo <= hi {
        let a_take = lo + (hi - lo) / 2;
        let b_take = k_1based - a_take;

        let l_prev = if a_take == 0 { f64::NEG_INFINITY } else { x_i - sorted[i - a_take] };
        let l_next = if a_take == left_len { f64::INFINITY } else { x_i - sorted[i - 1 - a_take] };
        let r_prev = if b_take == 0 { f64::NEG_INFINITY } else { sorted[i + b_take] - x_i };
        let r_next = if b_take == right_len { f64::INFINITY } else { sorted[i + 1 + b_take] - x_i };

        if l_prev <= r_next && r_prev <= l_next {
            let val = l_prev.max(r_prev);
            if !val.is_finite() {
                return Err(StatsError::InvalidParameter { name: "sn_difference_overflow", value: val });
            }
            return Ok(val);
        }
        if l_prev > r_next {
            hi = a_take.saturating_sub(1);
        } else {
            lo = a_take + 1;
        }
    }

    Err(StatsError::InvalidParameter { name: "sn_selection", value: k_1based as f64 })
}

/// Compute the Rousseeuw & Croux (1993) *S*<sub>n</sub> robust scale estimator:
/// `S_n = c_n * 1.1926 * lomed_i (himed_j |x_i - x_j|)` in `O(n log n)` time and `O(n)` memory
/// (Croux & Rousseeuw 1992).
///
/// Requires `2 <= n <= MAX_ROBUST_SPREAD_SAMPLE_SIZE` finite observations. Returns `0.0` for
/// constant/all-tied data. Describes the spread of the data, not the precision of an estimate.
///
/// # Errors
///
/// Returns [`StatsError::EmptyInput`], [`StatsError::InsufficientSampleSize`] (`n < 2`),
/// [`StatsError::Math`], or [`StatsError::InvalidParameter`] when `n` exceeds
/// [`MAX_ROBUST_SPREAD_SAMPLE_SIZE`] or pairwise differences overflow `f64`.
pub fn sn_scale(values: &[f64]) -> Result<f64, StatsError> {
    validate_finite_slice(values)?;
    let sorted = sorted_finite(values);
    sn_scale_from_sorted(&sorted)
}

fn sn_scale_from_sorted(sorted: &[f64]) -> Result<f64, StatsError> {
    let n = sorted.len();
    if n == 0 {
        return Err(StatsError::EmptyInput);
    }
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Rousseeuw-Croux Sn estimator", required: 2, actual: n });
    }
    if n > MAX_ROBUST_SPREAD_SAMPLE_SIZE {
        return Err(StatsError::InvalidParameter { name: "sn_sample_size", value: n as f64 });
    }
    if sorted[0] == sorted[n - 1] {
        return Ok(0.0);
    }
    let span = sorted[n - 1] - sorted[0];
    if !span.is_finite() {
        return Err(StatsError::InvalidParameter { name: "sn_span_overflow", value: span });
    }

    // Including j = i (distance 0), himed_{j=1..n} |x_i - x_j| is the (floor(n/2) + 1)-th
    // order statistic of {0} U {|x_i - x_j| : j != i}, which equals the floor(n/2)-th
    // (1-based) smallest element among the (n - 1) non-self distances.
    let inner_k = n / 2;
    let mut row_medians: Vec<f64> = Vec::with_capacity(n);
    for i in 0..n {
        row_medians.push(kth_smallest_from_sorted_anchor(sorted, i, inner_k)?);
    }
    row_medians.sort_by(f64::total_cmp);
    // Outer low median: 1-based rank floor((n + 1) / 2), i.e. 0-based index (n - 1) / 2.
    let lomed = row_medians[(n - 1) / 2];
    let val = sn_finite_sample_factor(n) * SN_NORMAL_CONSISTENCY_FACTOR * lomed;
    if !val.is_finite() {
        return Err(StatsError::InvalidParameter { name: "sn_overflow", value: val });
    }
    Ok(val)
}

/// Select the weighted median of `(value, weight)` pairs (all `weight > 0`).
fn weighted_median(pairs: &mut [(f64, usize)]) -> Option<f64> {
    if pairs.is_empty() {
        return None;
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total_weight: u128 = pairs.iter().map(|&(_, w)| w as u128).sum();
    let half = total_weight.div_ceil(2);
    let mut acc: u128 = 0;
    for &(val, w) in pairs.iter() {
        acc += w as u128;
        if acc >= half {
            return Some(val);
        }
    }
    pairs.last().map(|&(v, _)| v)
}

/// Compute the Rousseeuw & Croux (1993) *Q*<sub>n</sub> robust scale estimator:
/// `Q_n = d_n * 2.219144465985076 * {|x_i - x_j| : i < j}_{(k)}` where `h = floor(n/2) + 1`
/// and `k = h * (h - 1) / 2`, using the exact `O(n log n)` time, `O(n)` memory selection
/// algorithm of Johnson & Mizoguchi (1978) and Croux & Rousseeuw (1992).
///
/// Requires `2 <= n <= MAX_ROBUST_SPREAD_SAMPLE_SIZE` finite observations. Returns `0.0` for
/// constant/all-tied data. Describes the spread of the data, not the precision of an estimate.
///
/// # Errors
///
/// Returns [`StatsError::EmptyInput`], [`StatsError::InsufficientSampleSize`] (`n < 2`),
/// [`StatsError::Math`], or [`StatsError::InvalidParameter`] when `n` exceeds
/// [`MAX_ROBUST_SPREAD_SAMPLE_SIZE`] or pairwise differences overflow `f64`.
pub fn qn_scale(values: &[f64]) -> Result<f64, StatsError> {
    validate_finite_slice(values)?;
    let sorted = sorted_finite(values);
    qn_scale_from_sorted(&sorted)
}

fn qn_scale_from_sorted(sorted: &[f64]) -> Result<f64, StatsError> {
    let n = sorted.len();
    if n == 0 {
        return Err(StatsError::EmptyInput);
    }
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Rousseeuw-Croux Qn estimator", required: 2, actual: n });
    }
    if n > MAX_ROBUST_SPREAD_SAMPLE_SIZE {
        return Err(StatsError::InvalidParameter { name: "qn_sample_size", value: n as f64 });
    }
    if sorted[0] == sorted[n - 1] {
        return Ok(0.0);
    }
    let span = sorted[n - 1] - sorted[0];
    if !span.is_finite() {
        return Err(StatsError::InvalidParameter { name: "qn_span_overflow", value: span });
    }

    let h = (n / 2) + 1;
    // 1-based target order statistic among all n*(n-1)/2 pairwise differences (i < j).
    let target_k: u128 = ((h as u128) * ((h - 1) as u128)) / 2;

    // For each row i in 0..n-1, active column indices j lie in [left[i], right[i]] (inclusive),
    // with i + 1 <= left[i] and right[i] <= n - 1. Row is empty when left[i] > right[i].
    let mut left: Vec<usize> = (0..n).map(|i| i + 1).collect();
    let mut right: Vec<usize> = vec![n - 1; n];
    // For i = n - 1, left[n - 1] = n > n - 1 = right[n - 1] (empty).

    let mut row_pivots: Vec<(f64, usize)> = Vec::with_capacity(n);

    for _iter in 0..QN_MAX_SELECT_ITERATIONS {
        let mut active_count: u128 = 0;
        let mut count_below: u128 = 0;
        row_pivots.clear();

        for i in 0..(n - 1) {
            count_below += (left[i] - (i + 1)) as u128;
            if left[i] <= right[i] {
                let len = right[i] - left[i] + 1;
                active_count += len as u128;
                let mid = left[i] + (right[i] - left[i]) / 2;
                row_pivots.push((sorted[mid] - sorted[i], len));
            }
        }

        if active_count == 0 {
            return Err(StatsError::InvalidParameter { name: "qn_selection_empty", value: target_k as f64 });
        }

        if active_count <= QN_DIRECT_COLLECT_THRESHOLD as u128 {
            let mut candidates: Vec<f64> = Vec::with_capacity(active_count as usize);
            for i in 0..(n - 1) {
                if left[i] <= right[i] {
                    let xi = sorted[i];
                    for &xj in &sorted[left[i]..=right[i]] {
                        candidates.push(xj - xi);
                    }
                }
            }
            candidates.sort_by(f64::total_cmp);
            let local_idx = target_k.saturating_sub(count_below).saturating_sub(1) as usize;
            let raw_q = *candidates.get(local_idx).ok_or(StatsError::InvalidParameter { name: "qn_direct_index", value: local_idx as f64 })?;
            let val = qn_finite_sample_factor(n) * QN_NORMAL_CONSISTENCY_FACTOR * raw_q;
            if !val.is_finite() {
                return Err(StatsError::InvalidParameter { name: "qn_overflow", value: val });
            }
            return Ok(val);
        }

        let Some(pivot) = weighted_median(&mut row_pivots) else {
            return Err(StatsError::InvalidParameter { name: "qn_pivot", value: 0.0 });
        };

        // Two-pointer O(n) counts of all pairs (i < j) strictly below `pivot` and <= `pivot`.
        let mut lt_count: u128 = 0;
        let mut le_count: u128 = 0;
        let mut j_lt = 1_usize;
        let mut j_le = 1_usize;
        for i in 0..(n - 1) {
            if j_lt <= i {
                j_lt = i + 1;
            }
            while j_lt < n && (sorted[j_lt] - sorted[i]) < pivot {
                j_lt += 1;
            }
            lt_count += (j_lt - (i + 1)) as u128;

            if j_le < j_lt {
                j_le = j_lt;
            }
            while j_le < n && (sorted[j_le] - sorted[i]) <= pivot {
                j_le += 1;
            }
            le_count += (j_le - (i + 1)) as u128;
        }

        if target_k <= lt_count {
            // Target is strictly below `pivot`: narrow right[i] to last j with sorted[j] - sorted[i] < pivot.
            let mut j = 1_usize;
            for i in 0..(n - 1) {
                if j <= i {
                    j = i + 1;
                }
                while j < n && (sorted[j] - sorted[i]) < pivot {
                    j += 1;
                }
                if j <= i + 1 {
                    // No pair in row i is < pivot; keep `left[i]` intact so `left[i] - (i + 1)`
                    // preserves the exact count of pairs strictly below the active window.
                    right[i] = 0;
                } else {
                    right[i] = right[i].min(j - 1);
                }
            }
        } else if target_k <= le_count {
            // Exact target order statistic equals `pivot`!
            let val = qn_finite_sample_factor(n) * QN_NORMAL_CONSISTENCY_FACTOR * pivot;
            if !val.is_finite() {
                return Err(StatsError::InvalidParameter { name: "qn_overflow", value: val });
            }
            return Ok(val);
        } else {
            // Target is strictly above `pivot`: advance left[i] to first j with sorted[j] - sorted[i] > pivot.
            let mut j = 1_usize;
            for i in 0..(n - 1) {
                if j <= i {
                    j = i + 1;
                }
                while j < n && (sorted[j] - sorted[i]) <= pivot {
                    j += 1;
                }
                left[i] = left[i].max(j);
            }
        }
    }

    Err(StatsError::InvalidParameter { name: "qn_iteration_budget", value: QN_MAX_SELECT_ITERATIONS as f64 })
}

/// Compute all four robust dispersion measures (`mad_unscaled`, `mad_scaled`, `sn`, `qn`)
/// from a finite sample in a single sort pass.
///
/// For `n == 1`, `mad_unscaled` and `mad_scaled` are `0.0` while `sn` and `qn` are `None`
/// (both require `n >= 2`).
///
/// # Errors
///
/// Returns [`StatsError::EmptyInput`] when `values` is empty or [`StatsError::Math`]
/// when any observation is `NaN` or `±Inf`.
pub fn robust_spread_summary(values: &[f64]) -> Result<RobustSpreadSummary, StatsError> {
    validate_finite_slice(values)?;
    let sorted = sorted_finite(values);
    robust_spread_summary_from_sorted(&sorted)
}

/// Compute [`RobustSpreadSummary`] from an already-validated ascending-sorted finite slice.
pub(crate) fn robust_spread_summary_from_sorted(sorted: &[f64]) -> Result<RobustSpreadSummary, StatsError> {
    let mad_u = mad_unscaled_from_sorted(sorted)?;
    let mad_s = mad_u * MAD_NORMAL_CONSISTENCY_FACTOR;
    if !mad_s.is_finite() {
        return Err(StatsError::InvalidParameter { name: "mad_scaled_overflow", value: mad_s });
    }
    let sn = if sorted.len() >= 2 && sorted.len() <= MAX_ROBUST_SPREAD_SAMPLE_SIZE { sn_scale_from_sorted(sorted).ok() } else { None };
    let qn = if sorted.len() >= 2 && sorted.len() <= MAX_ROBUST_SPREAD_SAMPLE_SIZE { qn_scale_from_sorted(sorted).ok() } else { None };
    Ok(RobustSpreadSummary { mad_unscaled: mad_u, mad_scaled: mad_s, sn, qn })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brute_sn(xs: &[f64]) -> f64 {
        let n = xs.len();
        let mut row_meds = Vec::with_capacity(n);
        for &xi in xs {
            let mut dists: Vec<f64> = xs.iter().map(|&xj| (xi - xj).abs()).collect();
            dists.sort_by(f64::total_cmp);
            // himed: 1-based floor(n/2) + 1 -> 0-based n / 2
            row_meds.push(dists[n / 2]);
        }
        row_meds.sort_by(f64::total_cmp);
        // lomed: 1-based floor((n+1)/2) -> 0-based (n - 1) / 2
        sn_finite_sample_factor(n) * SN_NORMAL_CONSISTENCY_FACTOR * row_meds[(n - 1) / 2]
    }

    fn brute_qn(xs: &[f64]) -> f64 {
        let n = xs.len();
        let mut diffs = Vec::with_capacity(n * (n - 1) / 2);
        for i in 0..n {
            for j in (i + 1)..n {
                diffs.push((xs[i] - xs[j]).abs());
            }
        }
        diffs.sort_by(f64::total_cmp);
        let h = n / 2 + 1;
        let k = h * (h - 1) / 2;
        qn_finite_sample_factor(n) * QN_NORMAL_CONSISTENCY_FACTOR * diffs[k - 1]
    }

    #[test]
    fn edge_cases_empty_nonfinite_single_and_tied() {
        assert!(mad_unscaled(&[]).is_err());
        assert!(mad_scaled(&[]).is_err());
        assert!(sn_scale(&[]).is_err());
        assert!(qn_scale(&[]).is_err());

        assert!(mad_unscaled(&[1.0, f64::NAN]).is_err());
        assert!(sn_scale(&[1.0, f64::INFINITY]).is_err());
        assert!(qn_scale(&[1.0, f64::NEG_INFINITY]).is_err());

        assert_eq!(mad_unscaled(&[5.0]).unwrap(), 0.0);
        assert_eq!(mad_scaled(&[5.0]).unwrap(), 0.0);
        assert!(sn_scale(&[5.0]).is_err());
        assert!(qn_scale(&[5.0]).is_err());
        let s1 = robust_spread_summary(&[5.0]).unwrap();
        assert_eq!(s1.mad_unscaled, 0.0);
        assert_eq!(s1.mad_scaled, 0.0);
        assert_eq!(s1.sn, None);
        assert_eq!(s1.qn, None);

        let tied = [7.25, 7.25, 7.25, 7.25, 7.25];
        let st = robust_spread_summary(&tied).unwrap();
        assert_eq!(st.mad_unscaled, 0.0);
        assert_eq!(st.mad_scaled, 0.0);
        assert_eq!(st.sn, Some(0.0));
        assert_eq!(st.qn, Some(0.0));
    }

    #[test]
    fn fast_sn_and_qn_match_brute_force_across_sizes_and_ties() {
        let samples: &[&[f64]] = &[
            &[1.0, 5.0],
            &[1.0, 2.0, 10.0],
            &[1.0, 2.0, 4.0, 7.0],
            &[1.0, 2.0, 4.0, 7.0, 12.0, 20.0, 35.0],
            &[3.0, 3.0, 3.0, 5.0, 5.0, 9.0, 100.0, 100.0],
            &[-12.5, -4.2, -1.0, 0.0, 0.5, 2.1, 2.1, 8.9, 14.3, 21.0, 50.0],
        ];
        for &xs in samples {
            let sn = sn_scale(xs).unwrap();
            let qn = qn_scale(xs).unwrap();
            assert!((sn - brute_sn(xs)).abs() < 1e-13, "Sn mismatch on n={}: {sn} vs {}", xs.len(), brute_sn(xs));
            assert!((qn - brute_qn(xs)).abs() < 1e-13, "Qn mismatch on n={}: {qn} vs {}", xs.len(), brute_qn(xs));
        }
    }

    #[test]
    fn qn_selection_narrowing_matches_brute_force_above_direct_threshold() {
        // n = 450 has 101,025 pairs > QN_DIRECT_COLLECT_THRESHOLD (65,536), exercising the
        // weighted-median narrowing loop!
        let mut xs = Vec::with_capacity(450);
        let mut state: u64 = 0x1234_5678_9abc_def0;
        for _ in 0..450 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let u = ((state >> 33) as f64) / ((1_u64 << 31) as f64);
            xs.push(u * 100.0);
        }
        let fast = qn_scale(&xs).unwrap();
        let exact = brute_qn(&xs);
        assert!((fast - exact).abs() < 1e-12, "Qn narrowing mismatch: fast={fast}, exact={exact}");
    }
}

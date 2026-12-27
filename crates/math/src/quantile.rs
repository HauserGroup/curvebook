//! Sample quantile interpolation and smooth beta-weighted quantile kernels over pre-sorted slices.
//!
//! References:
//! - Hyndman, R. J., & Fan, Y. (1996). Sample quantiles in statistical packages. *The American
//!   Statistician*, 50(4), 361-365. `doi:10.1080/00031305.1996.10473566`.
//! - Harrell, F. E., & Davis, C. E. (1982). A new distribution-free quantile estimator.
//!   *Biometrika*, 69(3), 635-640. `doi:10.1093/biomet/69.3.635`.

use crate::special::inc_beta::reg_beta;
use crate::sum::NeumaierSum;
use crate::{MathError, SafeClamp};

/// Filter `values` to finite entries and return an ascending-sorted copy using [`f64::total_cmp`].
#[must_use]
pub fn sorted_finite(values: &[f64]) -> Vec<f64> {
    let mut out: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    out.sort_unstable_by(f64::total_cmp);
    out
}

/// Linearly interpolated sample quantile (`R` type 6 / Hyndman & Fan 1996, Definition 6) on a
/// non-empty, ascending-sorted slice `sorted` for probability `p` in `[0.0, 1.0]`.
///
/// Evaluates the 1-based position `h = clamp(p, 0.0, 1.0) * (n + 1)` clamped to `[1, n]`
/// corresponding to `p_k = k / (n + 1)` for 1-based order statistics `x_(k)` and linearly
/// interpolates between `sorted[floor(h) - 1]` and `sorted[ceil(h) - 1]`.
///
/// Exact integer positions (including `h <= 1` and `h >= n`) and tied adjacent values return
/// the order statistic directly without evaluating `0.0 * (hi - lo)`. When `hi - lo` overflows
/// `f64` for extreme finite values of opposite sign, interpolation falls back to
/// `(1.0 - frac) * lo + frac * hi`.
///
/// Returns `None` if `sorted` is empty or `p` is non-finite (`NaN` or `±Inf`).
///
/// Reference: Hyndman, R. J., & Fan, Y. (1996). Sample quantiles in statistical packages.
/// *The American Statistician*, 50(4), 361-365. `doi:10.1080/00031305.1996.10473566`.
#[must_use]
pub fn quantile_type6_sorted(sorted: &[f64], p: f64) -> Option<f64> {
    let n = sorted.len();
    if n == 0 || !p.is_finite() {
        return None;
    }
    if n == 1 {
        return sorted.first().copied();
    }
    let pos = p.clamp_or_lo(0.0, 1.0) * ((n + 1) as f64);
    if pos <= 1.0 {
        return sorted.first().copied();
    }
    if pos >= (n as f64) {
        return sorted.last().copied();
    }
    let k = pos.floor() as usize;
    let frac = pos - (k as f64);
    let lo = k.saturating_sub(1).min(n - 1);
    let hi = (lo + 1).min(n - 1);
    let lo_v = *sorted.get(lo)?;
    let hi_v = *sorted.get(hi)?;
    if frac <= 0.0 || lo_v == hi_v {
        Some(lo_v)
    } else if frac >= 1.0 {
        Some(hi_v)
    } else {
        let diff = hi_v - lo_v;
        if diff.is_finite() { Some(lo_v + frac * diff) } else { Some((1.0 - frac) * lo_v + frac * hi_v) }
    }
}

/// Linearly interpolated sample quantile (`R` type 7 / Hyndman & Fan 1996, Definition 7) on a
/// non-empty, ascending-sorted slice `sorted` for probability `p` in `[0.0, 1.0]`.
///
/// Evaluates the 0-based position `h = clamp(p, 0.0, 1.0) * (n - 1)` corresponding to
/// `p_k = (k - 1) / (n - 1)` for 1-based order statistics `x_(k)` and linearly interpolates
/// between `sorted[floor(h)]` and `sorted[ceil(h)]`.
///
/// Exact integer positions (`floor(h) == ceil(h)`, including `p <= 0.0` and `p >= 1.0`) return
/// `sorted[lo]` directly without evaluating `0.0 * (hi - lo)`. When `sorted[hi] - sorted[lo]`
/// overflows `f64` for extreme finite values of opposite sign, interpolation falls back to
/// `(1.0 - frac) * lo + frac * hi`.
///
/// Returns `None` if `sorted` is empty or `p` is non-finite (`NaN` or `±Inf`).
///
/// Reference: Hyndman, R. J., & Fan, Y. (1996). Sample quantiles in statistical packages.
/// *The American Statistician*, 50(4), 361-365. `doi:10.1080/00031305.1996.10473566`.
#[must_use]
pub fn quantile_type7_sorted(sorted: &[f64], p: f64) -> Option<f64> {
    let n = sorted.len();
    if n == 0 || !p.is_finite() {
        return None;
    }
    if n == 1 {
        return sorted.first().copied();
    }
    let pc = p.clamp_or_lo(0.0, 1.0);
    let idx = pc * ((n - 1) as f64);
    let lo = (idx.floor() as usize).min(n - 1);
    let hi = (idx.ceil() as usize).min(n - 1);
    let lo_v = *sorted.get(lo)?;
    if lo == hi {
        return Some(lo_v);
    }
    let hi_v = *sorted.get(hi)?;
    let frac = idx - (lo as f64);
    let diff = hi_v - lo_v;
    if diff.is_finite() { Some(lo_v + frac * diff) } else { Some((1.0 - frac) * lo_v + frac * hi_v) }
}

/// Locate the first 0-based order-statistic index whose regularized incomplete-beta CDF
/// `I_{(idx + 1) / n}(a, b)` is strictly positive, returning `(start_idx, cdf_at_start_idx)`.
///
/// Because `I_x(a, b)` is monotone non-decreasing in `x`, all weights before `start_idx` are
/// identically `0.0`. Bisecting avoids evaluating `reg_beta` across the zero-weight left tail.
fn find_hd_first_nonzero_cdf(n: usize, a: f64, b: f64) -> Result<(usize, f64), MathError> {
    let nf = n as f64;
    let c1 = reg_beta(1.0 / nf, a, b)?.clamp_or_lo(0.0, 1.0);
    if c1 > 0.0 {
        return Ok((0, c1));
    }
    // Invariant: cdf(lo) == 0.0, cdf(hi) == hi_cdf > 0.0.
    let mut lo = 1usize;
    let mut hi = n;
    let mut hi_cdf = 1.0_f64;
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / 2;
        let c = reg_beta((mid as f64) / nf, a, b)?.clamp_or_lo(0.0, 1.0);
        if c > 0.0 {
            hi = mid;
            hi_cdf = c;
        } else {
            lo = mid;
        }
    }
    Ok((hi - 1, hi_cdf))
}

/// Compute the Harrell–Davis (1982) order-statistic weight vector of length `n` for quantile
/// probability `p` in `[0.0, 1.0]`.
///
/// For `p in (0, 1)`, the `i`-th weight (`1 <= i <= n`) is
/// `w_i = I_{i / n}((n + 1) p, (n + 1)(1 - p)) - I_{(i - 1) / n}((n + 1) p, (n + 1)(1 - p))`
/// where `I_x(a, b)` is the regularized incomplete beta function. At the boundary limits
/// `p == 0.0` and `p == 1.0`, all weight concentrates on `w_1 = 1.0` and `w_n = 1.0`
/// respectively.
///
/// Precomputing this vector allows repeated evaluations (such as bootstrap resampling at fixed
/// sample size `n` and quantile `p`) to run in `O(n)` arithmetic without re-evaluating `I_x`.
///
/// # Errors
///
/// Returns [`MathError::EmptyInput`] when `n == 0`, [`MathError::DomainError`] when `p` is
/// non-finite or outside `[0.0, 1.0]`, or propagates [`MathError`] from [`reg_beta`].
///
/// Reference: Harrell, F. E., & Davis, C. E. (1982). A new distribution-free quantile estimator.
/// *Biometrika*, 69(3), 635-640. `doi:10.1093/biomet/69.3.635`.
pub fn harrell_davis_weights(n: usize, p: f64) -> Result<Vec<f64>, MathError> {
    if n == 0 {
        return Err(MathError::EmptyInput);
    }
    if !p.is_finite() || !(0.0..=1.0).contains(&p) {
        return Err(MathError::DomainError { name: "p", value: p });
    }
    let mut weights = vec![0.0_f64; n];
    if n == 1 || p <= 0.0 {
        if let Some(first) = weights.first_mut() {
            *first = 1.0;
        }
        return Ok(weights);
    }
    if p >= 1.0 {
        if let Some(last) = weights.last_mut() {
            *last = 1.0;
        }
        return Ok(weights);
    }
    let nf = n as f64;
    let np1 = (n + 1) as f64;
    let a = np1 * p;
    let b = np1 * (1.0 - p);
    let (start_idx, first_cdf) = find_hd_first_nonzero_cdf(n, a, b)?;
    let mut prev_cdf = 0.0_f64;
    for (offset, slot) in weights.get_mut(start_idx..).into_iter().flatten().enumerate() {
        let idx = start_idx + offset;
        let i1 = idx + 1;
        let next_cdf = if offset == 0 {
            first_cdf
        } else if i1 == n {
            1.0
        } else {
            reg_beta((i1 as f64) / nf, a, b)?.clamp_or_lo(0.0, 1.0)
        };
        *slot = (next_cdf - prev_cdf).max(0.0);
        prev_cdf = next_cdf;
        if prev_cdf >= 1.0 {
            break;
        }
    }
    Ok(weights)
}

/// Evaluate a weighted order-statistic quantile `sum_{i=1}^n w_i x_{(i)}` on an ascending-sorted
/// finite slice `sorted` using precomputed non-negative unit-sum [`harrell_davis_weights`].
///
/// Uses anchor centering when `sorted[n - 1] - sorted[0]` is finite for shift-invariance at high
/// precision, falling back to direct compensated summation when extreme opposite-sign values
/// overflow subtraction.
///
/// # Errors
///
/// Returns [`MathError::EmptyInput`] when `sorted` is empty, [`MathError::DimensionMismatch`]
/// when `weights.len() != sorted.len()`, or [`MathError::DomainError`] if any element is
/// non-finite.
pub fn harrell_davis_dot_sorted(sorted: &[f64], weights: &[f64]) -> Result<f64, MathError> {
    let n = sorted.len();
    if n == 0 {
        return Err(MathError::EmptyInput);
    }
    if weights.len() != n {
        return Err(MathError::DimensionMismatch { expected: n, actual: weights.len() });
    }
    let first = *sorted.first().ok_or(MathError::EmptyInput)?;
    let last = *sorted.last().ok_or(MathError::EmptyInput)?;
    for &x in sorted {
        if !x.is_finite() {
            return Err(MathError::DomainError { name: "sorted", value: x });
        }
    }
    for &w in weights {
        if !w.is_finite() {
            return Err(MathError::DomainError { name: "weights", value: w });
        }
    }
    if n == 1 || first == last {
        return Ok(first);
    }
    let span = last - first;
    if span.is_finite() {
        let anchor = *sorted.get(n / 2).ok_or(MathError::EmptyInput)?;
        let mut acc = NeumaierSum::new();
        for (&x, &w) in sorted.iter().zip(weights.iter()) {
            acc.add(w * (x - anchor));
        }
        let est = anchor + acc.total();
        Ok(est.clamp_or_lo(first, last))
    } else {
        let mut acc = NeumaierSum::new();
        for (&x, &w) in sorted.iter().zip(weights.iter()) {
            acc.add(w * x);
        }
        Ok(acc.total().clamp_or_lo(first, last))
    }
}

/// Smooth Harrell–Davis (1982) quantile estimator on a non-empty, ascending-sorted finite slice
/// `sorted` for probability `p` in `[0.0, 1.0]`.
///
/// Evaluates `Q_HD(p) = sum_{i=1}^n w_i x_{(i)}` where
/// `w_i = I_{i / n}((n + 1) p, (n + 1)(1 - p)) - I_{(i - 1) / n}((n + 1) p, (n + 1)(1 - p))`
/// using the regularized incomplete beta function `I_x(a, b)` without allocating a weight vector.
///
/// # Errors
///
/// Returns [`MathError::EmptyInput`] when `sorted` is empty, [`MathError::DomainError`] when `p`
/// is non-finite or outside `[0.0, 1.0]` or when `sorted` contains non-finite values, or
/// propagates [`MathError`] from [`reg_beta`].
///
/// Reference: Harrell, F. E., & Davis, C. E. (1982). A new distribution-free quantile estimator.
/// *Biometrika*, 69(3), 635-640. `doi:10.1093/biomet/69.3.635`.
pub fn quantile_harrell_davis_sorted(sorted: &[f64], p: f64) -> Result<f64, MathError> {
    let n = sorted.len();
    if n == 0 {
        return Err(MathError::EmptyInput);
    }
    if !p.is_finite() || !(0.0..=1.0).contains(&p) {
        return Err(MathError::DomainError { name: "p", value: p });
    }
    let first = *sorted.first().ok_or(MathError::EmptyInput)?;
    let last = *sorted.last().ok_or(MathError::EmptyInput)?;
    for &x in sorted {
        if !x.is_finite() {
            return Err(MathError::DomainError { name: "sorted", value: x });
        }
    }
    if n == 1 || p <= 0.0 || first == last {
        return Ok(first);
    }
    if p >= 1.0 {
        return Ok(last);
    }
    let nf = n as f64;
    let np1 = (n + 1) as f64;
    let a = np1 * p;
    let b = np1 * (1.0 - p);
    let span = last - first;
    let use_anchor = span.is_finite();
    let anchor = if use_anchor { *sorted.get(n / 2).ok_or(MathError::EmptyInput)? } else { 0.0 };
    let (start_idx, first_cdf) = find_hd_first_nonzero_cdf(n, a, b)?;
    let mut prev_cdf = 0.0_f64;
    let mut acc = NeumaierSum::new();
    for (offset, &x) in sorted.get(start_idx..).into_iter().flatten().enumerate() {
        let idx = start_idx + offset;
        let i1 = idx + 1;
        let next_cdf = if offset == 0 {
            first_cdf
        } else if i1 == n {
            1.0
        } else {
            reg_beta((i1 as f64) / nf, a, b)?.clamp_or_lo(0.0, 1.0)
        };
        let w = (next_cdf - prev_cdf).max(0.0);
        prev_cdf = next_cdf;
        if use_anchor {
            acc.add(w * (x - anchor));
        } else {
            acc.add(w * x);
        }
        if prev_cdf >= 1.0 {
            break;
        }
    }
    let est = if use_anchor { anchor + acc.total() } else { acc.total() };
    Ok(est.clamp_or_lo(first, last))
}

#[cfg(test)]
mod tests {
    use super::{
        harrell_davis_dot_sorted, harrell_davis_weights, quantile_harrell_davis_sorted, quantile_type6_sorted, quantile_type7_sorted, sorted_finite,
    };

    #[test]
    fn sorted_finite_filters_non_finite_and_sorts() {
        assert_eq!(sorted_finite(&[3.0, f64::NAN, -1.0, f64::INFINITY, 2.0, f64::NEG_INFINITY]), vec![-1.0, 2.0, 3.0]);
        assert!(sorted_finite(&[f64::NAN, f64::INFINITY]).is_empty());
    }

    #[test]
    fn type6_edge_cases_and_hyndman_fan_def6() {
        assert_eq!(quantile_type6_sorted(&[], 0.5), None);
        assert_eq!(quantile_type6_sorted(&[1.0, 2.0, 3.0], f64::NAN), None);
        assert_eq!(quantile_type6_sorted(&[1.0, 2.0, 3.0], f64::INFINITY), None);
        assert_eq!(quantile_type6_sorted(&[42.5], 0.25), Some(42.5));

        let data = [10.0, 20.0, 35.0, 80.0];
        assert_eq!(quantile_type6_sorted(&data, -0.5), Some(10.0));
        assert_eq!(quantile_type6_sorted(&data, 0.0), Some(10.0));
        assert_eq!(quantile_type6_sorted(&data, 0.25), Some(12.5));
        assert_eq!(quantile_type6_sorted(&data, 0.5), Some(27.5));
        assert_eq!(quantile_type6_sorted(&data, 0.75), Some(68.75));
        assert_eq!(quantile_type6_sorted(&data, 1.0), Some(80.0));
        assert_eq!(quantile_type6_sorted(&data, 1.5), Some(80.0));

        assert_eq!(quantile_type6_sorted(&[-1e308, -1e308, 1e308], 0.5), Some(-1e308));
        assert_eq!(quantile_type6_sorted(&[-1e308, 1e308], 0.5), Some(0.0));
        assert_eq!(quantile_type6_sorted(&[f64::MIN, f64::MAX], 0.5), Some(0.0));
    }

    #[test]
    fn empty_and_non_finite_probability_return_none() {
        assert_eq!(quantile_type7_sorted(&[], 0.5), None);
        assert_eq!(quantile_type7_sorted(&[1.0, 2.0, 3.0], f64::NAN), None);
        assert_eq!(quantile_type7_sorted(&[1.0, 2.0, 3.0], f64::INFINITY), None);
        assert_eq!(quantile_type7_sorted(&[1.0, 2.0, 3.0], f64::NEG_INFINITY), None);
    }

    #[test]
    fn single_element_returns_that_element() {
        for p in [-1.0, 0.0, 0.25, 0.5, 1.0, 2.0] {
            assert_eq!(quantile_type7_sorted(&[42.5], p), Some(42.5));
        }
    }

    #[test]
    fn type7_exact_and_interpolated_values_match_hyndman_fan_def7() {
        let data = [10.0, 20.0, 30.0, 40.0];
        assert_eq!(quantile_type7_sorted(&data, -0.5), Some(10.0));
        assert_eq!(quantile_type7_sorted(&data, 0.0), Some(10.0));
        assert_eq!(quantile_type7_sorted(&data, 0.25), Some(17.5));
        assert_eq!(quantile_type7_sorted(&data, 0.5), Some(25.0));
        assert_eq!(quantile_type7_sorted(&data, 0.75), Some(32.5));
        assert_eq!(quantile_type7_sorted(&data, 1.0), Some(40.0));
        assert_eq!(quantile_type7_sorted(&data, 1.5), Some(40.0));

        let odd = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(quantile_type7_sorted(&odd, 0.25), Some(2.0));
        assert_eq!(quantile_type7_sorted(&odd, 0.5), Some(3.0));
        assert_eq!(quantile_type7_sorted(&odd, 0.75), Some(4.0));
    }

    #[test]
    fn exact_rank_and_extreme_value_spans_avoid_overflow_and_nan() {
        let extreme_pair = [f64::MIN, f64::MAX];
        assert_eq!(quantile_type7_sorted(&extreme_pair, 0.0), Some(f64::MIN));
        assert_eq!(quantile_type7_sorted(&extreme_pair, 1.0), Some(f64::MAX));
        let mid = quantile_type7_sorted(&extreme_pair, 0.5).unwrap();
        assert!(mid.is_finite(), "midpoint of [f64::MIN, f64::MAX] must stay finite, got {mid}");
        assert_eq!(mid, 0.0);

        let symmetric = [-1e308, 1e308];
        assert_eq!(quantile_type7_sorted(&symmetric, 0.0), Some(-1e308));
        assert_eq!(quantile_type7_sorted(&symmetric, 0.25), Some(-0.5e308));
        assert_eq!(quantile_type7_sorted(&symmetric, 0.5), Some(0.0));
        assert_eq!(quantile_type7_sorted(&symmetric, 0.75), Some(0.5e308));
        assert_eq!(quantile_type7_sorted(&symmetric, 1.0), Some(1e308));

        let triple = [-1e308, 0.0, 1e308];
        assert_eq!(quantile_type7_sorted(&triple, 0.0), Some(-1e308));
        assert_eq!(quantile_type7_sorted(&triple, 0.5), Some(0.0));
        assert_eq!(quantile_type7_sorted(&triple, 1.0), Some(1e308));
    }

    #[test]
    fn tied_adjacent_values_are_exact() {
        let tied = [0.3, 0.3, 0.3];
        assert_eq!(quantile_type7_sorted(&tied, 0.1), Some(0.3));
        assert_eq!(quantile_type7_sorted(&tied, 0.37), Some(0.3));
        assert_eq!(quantile_type7_sorted(&tied, 0.9), Some(0.3));
    }

    #[test]
    fn harrell_davis_edge_cases_and_weights() {
        assert!(quantile_harrell_davis_sorted(&[], 0.5).is_err());
        assert!(quantile_harrell_davis_sorted(&[1.0, 2.0], f64::NAN).is_err());
        assert!(quantile_harrell_davis_sorted(&[1.0, 2.0], -0.1).is_err());
        assert!(quantile_harrell_davis_sorted(&[1.0, 2.0], 1.1).is_err());
        assert!(quantile_harrell_davis_sorted(&[1.0, f64::NAN], 0.5).is_err());
        assert_eq!(quantile_harrell_davis_sorted(&[42.5], 0.5).unwrap(), 42.5);
        assert_eq!(quantile_harrell_davis_sorted(&[0.3, 0.3, 0.3, 0.3], 0.25).unwrap(), 0.3);

        let data = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(quantile_harrell_davis_sorted(&data, 0.0).unwrap(), 1.0);
        assert_eq!(quantile_harrell_davis_sorted(&data, 1.0).unwrap(), 5.0);
        // Symmetric data -> HD median is exactly 3.0
        let med = quantile_harrell_davis_sorted(&data, 0.5).unwrap();
        assert!((med - 3.0).abs() < 1e-14, "expected 3.0, got {med}");

        // Weights sum to 1 and dot product matches direct evaluation.
        let w = harrell_davis_weights(data.len(), 0.25).unwrap();
        let w_sum: f64 = w.iter().sum();
        assert!((w_sum - 1.0).abs() < 1e-14);
        let q25_direct = quantile_harrell_davis_sorted(&data, 0.25).unwrap();
        let q25_dot = harrell_davis_dot_sorted(&data, &w).unwrap();
        assert!((q25_direct - q25_dot).abs() < 1e-15);

        // Extreme opposite-sign values stay finite.
        let extreme = [-1e308, 1e308];
        let mid = quantile_harrell_davis_sorted(&extreme, 0.5).unwrap();
        assert!(mid.is_finite() && mid.abs() < 1e295, "mid = {mid}");
    }

    #[test]
    fn harrell_davis_dot_rejects_non_finite_weights() {
        use crate::error::MathError;
        let data = [1.0, 2.0, 3.0];
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for pos in 0..3 {
                let mut w = [0.25, 0.5, 0.25];
                w[pos] = bad;
                assert!(matches!(harrell_davis_dot_sorted(&data, &w), Err(MathError::DomainError { name: "weights", .. })));
            }
        }
        // Constant and single-element inputs must not bypass weight validation either.
        assert!(matches!(harrell_davis_dot_sorted(&[2.0], &[f64::NAN]), Err(MathError::DomainError { name: "weights", .. })));
        assert!(matches!(harrell_davis_dot_sorted(&[2.0, 2.0], &[f64::NAN, 0.5]), Err(MathError::DomainError { name: "weights", .. })));
    }

    #[test]
    fn harrell_davis_weights_bisected_is_bit_identical_to_full_scan() {
        use crate::SafeClamp;
        use crate::special::inc_beta::reg_beta;

        fn full_scan_weights(n: usize, p: f64) -> Vec<f64> {
            let nf = n as f64;
            let np1 = (n + 1) as f64;
            let a = np1 * p;
            let b = np1 * (1.0 - p);
            let mut out = vec![0.0_f64; n];
            let mut prev = 0.0_f64;
            for (idx, slot) in out.iter_mut().enumerate() {
                let i1 = idx + 1;
                let next = if i1 == n { 1.0 } else { reg_beta((i1 as f64) / nf, a, b).unwrap().clamp_or_lo(0.0, 1.0) };
                *slot = (next - prev).max(0.0);
                prev = next;
            }
            out
        }

        for n in [2usize, 3, 5, 17, 100, 1_000, 10_000] {
            for p in [1e-6, 0.01, 0.1, 0.25, 0.5, 0.75, 0.9, 0.99, 1.0 - 1e-6] {
                let got = harrell_davis_weights(n, p).unwrap();
                let want = full_scan_weights(n, p);
                assert_eq!(got.len(), want.len(), "n={n}, p={p}");
                for (idx, (&g, &w)) in got.iter().zip(want.iter()).enumerate() {
                    assert_eq!(g.to_bits(), w.to_bits(), "bit mismatch at n={n}, p={p}, idx={idx}: got={g:e} want={w:e}");
                }
            }
        }

        // Verify direct `quantile_harrell_davis_sorted` agrees with dot product on a large sample
        // where both tails are skipped.
        let n = 10_000usize;
        let data: Vec<f64> = (0..n).map(|i| (i as f64) * 0.25 - 500.0).collect();
        for p in [0.05, 0.25, 0.5, 0.75, 0.95] {
            let w = harrell_davis_weights(n, p).unwrap();
            let q_direct = quantile_harrell_davis_sorted(&data, p).unwrap();
            let q_dot = harrell_davis_dot_sorted(&data, &w).unwrap();
            assert!((q_direct - q_dot).abs() <= 1e-12, "p={p}: direct={q_direct} dot={q_dot}");
        }
    }
}

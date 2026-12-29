//! Built-in bootstrap estimators, fast jackknife accelerators, two-group estimation summaries,
//! and studentized bootstrap-*t* intervals for Yuen trimmed means.
//!
//! # References
//!
//! - Efron, B. (1987). Better bootstrap confidence intervals. *Journal of the American
//!   Statistical Association*, 82(397), 171-185. `doi:10.1080/01621459.1987.10478410`.
//! - Efron, B., & Tibshirani, R. J. (1993). *An Introduction to the Bootstrap*. Chapman & Hall/CRC.
//!   Ch. 13-14. `doi:10.1201/9780429246593`.
//! - Hedges, L. V. (1981). Distribution theory for Glass's estimator of effect size and related
//!   estimators. *Journal of Educational Statistics*, 6(2), 107-128.
//!   `doi:10.3102/10769986006002107`.
//! - Cliff, N. (1993). Dominance statistics: Ordinal analyses to answer ordinal questions.
//!   *Psychological Bulletin*, 114(3), 494-509. `doi:10.1037/0033-2909.114.3.494`.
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
use curvebook_math::quantile::{harrell_davis_dot_sorted, harrell_davis_weights};
use curvebook_math::rng::DeterministicRng;
use curvebook_math::sum::{NeumaierSum, SummaryMoments};
use curvebook_math::{ConfidenceLevel, SafeClamp};

use super::bca::{bca_one_sample_acceleration_partial, bca_two_sample_acceleration_partial};
use super::resampling::{
    TwoSampleBootstrapOpts, bootstrap_ci_one_sample_core, bootstrap_ci_one_sample_impl, bootstrap_ci_two_sample_core,
    finalize_bootstrap_interval_core, min_valid_bootstrap_replicates, validate_bootstrap_budget, validate_bootstrap_spec,
};
use super::types::{
    BootstrapCiResult, BootstrapDensityCurve, BootstrapDistributionResult, StudentizedBootstrapCiResult, TwoGroupBootstrapDistributions,
    TwoGroupBootstrapSummary,
};
use crate::column::{hedges_j_factor, validate_trim_proportion};
use crate::common::{quantile_sorted, quantile_type6_sorted, sorted_finite, validate_finite_slice};
use crate::error::StatsError;
use crate::two_group::{yuen_paired_estimate_and_se, yuen_unpaired_diff_and_se};

#[inline]
fn safe_midpoint(lo: f64, hi: f64) -> f64 {
    let diff = hi - lo;
    if diff.is_finite() { lo + 0.5 * diff } else { 0.5 * lo + 0.5 * hi }
}

pub(super) fn median_in_place(buf: &mut [f64]) -> Result<f64, StatsError> {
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
        Ok(safe_midpoint(lo, *pivot))
    }
}

fn jackknife_one_sample_means(values: &[f64]) -> Result<Vec<f64>, StatsError> {
    let n = values.len();
    let mean = SummaryMoments::from_slice(values)?.mean;
    let denom = (n - 1) as f64;
    Ok(values.iter().map(|&x| mean - (x - mean) / denom).collect())
}

pub(super) fn jackknife_one_sample_medians(values: &[f64]) -> Vec<f64> {
    let sorted = sorted_finite(values);
    let n = sorted.len();
    let k = n / 2;
    let mut jack = Vec::with_capacity(n);
    if n % 2 == 1 {
        let med_lo = safe_midpoint(sorted[k], sorted[k + 1]);
        let med_mid = safe_midpoint(sorted[k - 1], sorted[k + 1]);
        let med_hi = safe_midpoint(sorted[k - 1], sorted[k]);
        jack.resize(k, med_lo);
        jack.push(med_mid);
        jack.resize(n, med_hi);
    } else {
        jack.resize(k, sorted[k]);
        jack.resize(n, sorted[k - 1]);
    }
    jack
}

pub(super) fn jackknife_paired_hedges_gz_accel(diffs: &[f64]) -> Result<f64, StatsError> {
    let n = diffs.len();
    // Leave-one-out paired Hedges' gz has df = n - 2; exact Hedges' J(df) requires df >= 2 (n >= 4).
    if n < 4 {
        return Ok(0.0);
    }
    let m = SummaryMoments::from_slice(diffs)?;
    let (scale, css_s) = m.scaled_m2();
    if !scale.is_finite() || scale <= 0.0 || !css_s.is_finite() || css_s <= 0.0 {
        return Ok(0.0);
    }
    let nf = n as f64;
    let nm1 = (n - 1) as f64;
    let nm2 = (n - 2) as f64;
    let j_loo = hedges_j_factor(nm2)?;
    let css_tol = 64.0 * f64::EPSILON * css_s;
    let mean_s = m.mean / scale;
    let mut jack = Vec::with_capacity(n);
    for &d in diffs {
        let raw_delta = d - m.mean;
        let delta_s = if raw_delta.is_finite() { raw_delta / scale } else { d / scale - mean_s };
        let mean_i_s = mean_s - delta_s / nm1;
        let css_i_s = css_s - (nf / nm1) * delta_s * delta_s;
        if css_i_s > css_tol && css_i_s.is_finite() {
            let gz_i = j_loo * (mean_i_s / (css_i_s / nm2).sqrt());
            if gz_i.is_finite() {
                jack.push(gz_i);
            }
        }
    }
    bca_one_sample_acceleration_partial(&jack)
}

pub(super) fn jackknife_two_group_hedges_g_accel(a: &[f64], b: &[f64]) -> Result<f64, StatsError> {
    let ma = SummaryMoments::from_slice(a)?;
    let mb = SummaryMoments::from_slice(b)?;
    let na = a.len();
    let nb = b.len();
    let df_loo = (na + nb - 3) as f64;
    // Exact Hedges' J(df) requires df >= 2 (gamma((df - 1)/2) has a pole at df = 1).
    if df_loo < 2.0 {
        return Ok(0.0);
    }
    let (sa, css_a_raw) = ma.scaled_m2();
    let (sb, css_b_raw) = mb.scaled_m2();
    let scale = match (css_a_raw > 0.0, css_b_raw > 0.0) {
        (true, true) => sa.max(sb),
        (true, false) => sa,
        (false, true) => sb,
        (false, false) => return Ok(0.0),
    };
    if !scale.is_finite() || scale <= 0.0 {
        return Ok(0.0);
    }
    let ra = if css_a_raw > 0.0 { sa / scale } else { 0.0 };
    let rb = if css_b_raw > 0.0 { sb / scale } else { 0.0 };
    let css_a_s = css_a_raw * (ra * ra);
    let css_b_s = css_b_raw * (rb * rb);
    let j_loo = hedges_j_factor(df_loo)?;
    let css_a_tol = 64.0 * f64::EPSILON * css_a_s;
    let css_b_tol = 64.0 * f64::EPSILON * css_b_s;
    let css_total_tol = 64.0 * f64::EPSILON * (css_a_s + css_b_s);
    let raw_mean_diff = ma.mean - mb.mean;
    let mean_diff_s = if raw_mean_diff.is_finite() { raw_mean_diff / scale } else { ma.mean / scale - mb.mean / scale };
    let naf = na as f64;
    let nam1 = (na - 1) as f64;
    let mut jack_a = Vec::with_capacity(na);
    for &x in a {
        let raw_delta = x - ma.mean;
        let delta_s = if raw_delta.is_finite() { raw_delta / scale } else { x / scale - ma.mean / scale };
        let diff_i_s = mean_diff_s - delta_s / nam1;
        let raw_css_ai = css_a_s - (naf / nam1) * delta_s * delta_s;
        let css_ai = if raw_css_ai > css_a_tol { raw_css_ai } else { 0.0 };
        let pooled_css = css_ai + css_b_s;
        let sp_sq = pooled_css / df_loo;
        if pooled_css > css_total_tol && sp_sq > 0.0 && sp_sq.is_finite() {
            let g_i = j_loo * diff_i_s / sp_sq.sqrt();
            if g_i.is_finite() {
                jack_a.push(g_i);
            }
        }
    }
    let nbf = nb as f64;
    let nbm1 = (nb - 1) as f64;
    let mut jack_b = Vec::with_capacity(nb);
    for &y in b {
        let raw_delta = y - mb.mean;
        let delta_s = if raw_delta.is_finite() { raw_delta / scale } else { y / scale - mb.mean / scale };
        let diff_i_s = mean_diff_s + delta_s / nbm1;
        let raw_css_bi = css_b_s - (nbf / nbm1) * delta_s * delta_s;
        let css_bi = if raw_css_bi > css_b_tol { raw_css_bi } else { 0.0 };
        let pooled_css = css_a_s + css_bi;
        let sp_sq = pooled_css / df_loo;
        if pooled_css > css_total_tol && sp_sq > 0.0 && sp_sq.is_finite() {
            let g_i = j_loo * diff_i_s / sp_sq.sqrt();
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
/// and an exact `O(n log n)` closed-form BCa jackknife (safe up to [`MAX_BOOTSTRAP_SAMPLE_SIZE`](super::MAX_BOOTSTRAP_SAMPLE_SIZE)).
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

pub(super) fn jackknife_one_sample_harrell_davis_sorted(sorted: &[f64], p: f64) -> Result<Vec<f64>, StatsError> {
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
/// prefix/suffix BCa jackknife (safe up to [`MAX_BOOTSTRAP_SAMPLE_SIZE`](super::MAX_BOOTSTRAP_SAMPLE_SIZE)).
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
            buf.sort_unstable_by(f64::total_cmp);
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
            sample_buf.sort_unstable_by(f64::total_cmp);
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

pub(super) fn paired_hedges_gz_from_diffs(diffs: &[f64]) -> Result<f64, StatsError> {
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
    b.sort_unstable_by(f64::total_cmp);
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
    let df_a = (na - 1) as f64;
    let df_b = (nb - 1) as f64;
    let df = df_a + df_b;
    let sd_a = ma.sample_sd()?;
    let sd_b = mb.sample_sd()?;
    let sp = curvebook_math::scaled_pooled_sd(&[(df_a, sd_a), (df_b, sd_b)])?;
    if !sp.is_finite() || sp <= 0.0 {
        return Err(StatsError::ZeroVariance { context: "Hedges' g pooled SD" });
    }
    let d = (ma.mean - mb.mean) / sp;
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
    let mut diffs: Vec<f64> = group_a.iter().zip(group_b.iter()).map(|(&x, &y)| x - y).collect();
    if diffs.len() >= 2 && crate::common::paired_diffs_vary_only_by_rounding(group_a, group_b, &diffs) {
        let rep = diffs[0];
        diffs.fill(rep);
    }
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
    let mut diffs: Vec<f64> = group_a.iter().zip(group_b.iter()).map(|(&x, &y)| x - y).collect();
    if diffs.len() >= 2 && crate::common::paired_diffs_vary_only_by_rounding(group_a, group_b, &diffs) {
        let rep = diffs[0];
        diffs.fill(rep);
    }
    let mean_difference =
        unwrap_non_cancelled_ci(paired_effect_dist_raw(&diffs, confidence, spec, EstimationEffectSize::MeanDifference, false, None));
    let median_difference =
        unwrap_non_cancelled_ci(paired_effect_dist_raw(&diffs, confidence, spec, EstimationEffectSize::MedianDifference, false, None));
    let hedges_g = unwrap_non_cancelled_ci(paired_effect_dist_raw(&diffs, confidence, spec, EstimationEffectSize::HedgesG, false, None));
    Ok(TwoGroupBootstrapSummary { mean_difference, median_difference, hedges_g, cliffs_delta: None, spec })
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
    t_stars.sort_unstable_by(f64::total_cmp);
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
    let (estimate, observed_se) = yuen_paired_estimate_and_se(xs, ys, trim_proportion, estimand)?;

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
        if let Ok((theta_b, se_b)) = yuen_paired_estimate_and_se(&buf_x, &buf_y, trim_proportion, estimand) {
            let t_b = (theta_b - estimate) / se_b;
            if t_b.is_finite() {
                t_stars.push(t_b);
                theta_stars.push(theta_b);
            }
        }
    }

    Ok(finalize_studentized_bootstrap(estimate, observed_se, t_stars, &theta_stars, confidence, spec)?)
}

//! One-sample hypothesis tests: Student's *t*-test, Wilcoxon signed-rank test,
//! Hodges–Lehmann pseudomedian & Walsh-average CIs, and one-sample KS normal test.
//!
//! References:
//! - Student (1908). The probable error of a mean. *Biometrika*, 6(1), 1-25.
//!   `doi:10.1093/biomet/6.1.1`.
//! - Hollander, M., Wolfe, D. A., & Chicken, E. (2014). *Nonparametric Statistical Methods* (3rd ed.).
//!   Wiley. Ch. 3 (signed-rank Hodges–Lehmann pseudomedian & Walsh-average confidence intervals).
//! - Stephens, M. A. (1986). Tests based on EDF statistics. In R. B. D'Agostino & M. A. Stephens
//!   (Eds.), *Goodness-of-Fit Techniques*, Ch. 4, pp. 97-193. Marcel Dekker.

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_math::dist::{norm_cdf, norm_sf, student_t_cdf, student_t_sf, student_t_two_sided_p};
use curvebook_math::noncentral_t_ci;
use curvebook_math::special::gamma::gamma;
use curvebook_math::sum::SummaryMoments;
use curvebook_math::{ConfidenceLevel, MathError, SafeClamp};
use serde::{Deserialize, Serialize};

use crate::common::{
    quantile_type6_sorted, rank_with_ties, select_kth_upper_triangle_half_sum, sorted_finite, t_ci_for_alternative, validate_finite_slice,
    values_equal_within_rounding,
};
use crate::error::StatsError;

use super::moments::NormalityTestOutcome;

// ============================================================================
// One-Sample Hypothesis Tests
// ============================================================================

/// Resolve legacy `two_tailed: bool` into an invariant [`AlternativeHypothesis`].
///
/// `true` maps to [`AlternativeHypothesis::TwoSided`] and legacy `false` maps to the fixed
/// upper-tail alternative [`AlternativeHypothesis::Greater`] (`t > 0`), never chosen post-hoc
/// from the observed sign of `t`.
#[inline]
pub(crate) const fn alternative_from_two_tailed(two_tailed: bool) -> AlternativeHypothesis {
    if two_tailed { AlternativeHypothesis::TwoSided } else { AlternativeHypothesis::Greater }
}

/// Evaluate a Student *t*(df) *P* value under a pre-specified [`AlternativeHypothesis`].
#[inline]
pub(crate) fn student_t_p_for_alternative(t_stat: f64, df: f64, alternative: AlternativeHypothesis) -> Result<f64, StatsError> {
    match alternative {
        AlternativeHypothesis::TwoSided => Ok(student_t_two_sided_p(t_stat, df)?),
        AlternativeHypothesis::Greater => Ok(student_t_sf(t_stat, df)?),
        AlternativeHypothesis::Less => Ok(student_t_cdf(t_stat, df)?),
    }
}

/// Output of a one-sample Student *t*-test against `hypothetical_mean` (Student 1908).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OneSampleTResult {
    /// Sample size `n` (may be rounded from effective `n_total` for summary inputs; `n >= 2`).
    pub n: usize,
    /// Null-hypothesis reference value $\mu_0$.
    pub hypothetical_mean: f64,
    /// Observed sample arithmetic mean $\bar{x}$.
    pub sample_mean: f64,
    /// Mean discrepancy $\bar{x} - \mu_0$ in sample units.
    pub discrepancy: f64,
    /// Sample standard deviation (`n - 1` denominator) in sample units.
    pub sd: f64,
    /// Standard error of the mean `sd / sqrt(n)` in sample units.
    pub sem: f64,
    /// Student *t* statistic `discrepancy / sem`.
    pub t_statistic: f64,
    /// Degrees of freedom `n - 1` (`>= 1.0`).
    pub df: f64,
    /// Student *t*(df) *P* value under the pre-specified [`Self::alternative`].
    pub p_value: f64,
    /// True when `alternative` is [`AlternativeHypothesis::TwoSided`]; false when directional one-tailed.
    pub two_tailed: bool,
    /// Pre-specified hypothesis alternative (`TwoSided`, `Greater: mean > mu0`, or `Less: mean < mu0`).
    pub alternative: AlternativeHypothesis,
    /// Two-sided `t(df)` confidence interval `(lower, upper)` for `discrepancy = mean - mu0` at configured `ConfidenceLevel`.
    pub ci: (f64, f64),
    /// Standardized Cohen's $d = (\bar{x} - \mu_0) / \mathrm{sd}$ (Cohen 1988).
    pub cohens_d: f64,
    /// Bias-corrected Hedges' $g = J(\mathrm{df}) \cdot d$ (Hedges 1981); `None` when `df <= 1.0` (`n = 2`, where `Gamma((df-1)/2)` has a pole).
    pub hedges_g: Option<f64>,
    /// Exact noncentral-*t* two-sided CI for `hedges_g` scaled by $J(\mathrm{df})$ (Steiger & Fouladi 1997); `None` when `hedges_g` is `None` or noncentral-*t* inversion fails.
    pub hedges_g_ci: Option<(f64, f64)>,
}

/// One-sample Student *t*-test against `hypothetical_mean` (Student 1908).
///
/// Legacy `two_tailed: false` maps to the fixed upper-tail alternative
/// [`AlternativeHypothesis::Greater`] (`mean > hypothetical_mean`); prefer
/// [`one_sample_t_test_with_alternative`] to specify `Greater` or `Less` explicitly.
pub fn one_sample_t_test(
    values: &[f64],
    hypothetical_mean: f64,
    two_tailed: bool,
    confidence: ConfidenceLevel,
) -> Result<OneSampleTResult, StatsError> {
    one_sample_t_test_with_alternative(values, hypothetical_mean, alternative_from_two_tailed(two_tailed), confidence)
}

/// Multiply finite `v` by an exact power of two `2^exp` without rounding error
/// (preserving zeros and non-finite bounds such as open one-sided CI endpoints).
pub(crate) fn scale_pow2(mut v: f64, mut exp: i32) -> f64 {
    if v == 0.0 || !v.is_finite() || exp == 0 {
        return v;
    }
    while exp > 1000 {
        v *= f64::from_bits(((1023 + 1000) as u64) << 52);
        exp -= 1000;
        if !v.is_finite() {
            return v;
        }
    }
    while exp < -1000 {
        v *= f64::from_bits(((1023 - 1000) as u64) << 52);
        exp += 1000;
        if v == 0.0 {
            return v;
        }
    }
    v * f64::from_bits(((1023 + exp) as u64) << 52)
}

/// Choose an exact power-of-two exponent shift keeping extreme subnormal (`< 1e-290`) or
/// near-overflow (`> 1e290`) magnitudes safely inside normal `f64` range.
#[inline]
pub(crate) fn extreme_scale_shift(max_abs: f64) -> i32 {
    if max_abs > 0.0 && max_abs < 1e-290 {
        1000
    } else if max_abs > 1e290 {
        -512
    } else {
        0
    }
}

/// One-sample Student *t*-test against `hypothetical_mean` under a pre-specified
/// [`AlternativeHypothesis`] (`TwoSided`, `Greater: mean > mu0`, or `Less: mean < mu0`; Student 1908).
pub fn one_sample_t_test_with_alternative(
    values: &[f64],
    hypothetical_mean: f64,
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<OneSampleTResult, StatsError> {
    validate_finite_slice(values)?;
    if !hypothetical_mean.is_finite() {
        return Err(StatsError::InvalidParameter { name: "hypothetical_mean", value: hypothetical_mean });
    }
    let n = values.len();
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "one-sample t test", required: 2, actual: n });
    }
    if curvebook_math::varies_only_by_rounding(values) {
        return Err(StatsError::ZeroVariance { context: "one-sample t test" });
    }
    let max_abs = values.iter().fold(hypothetical_mean.abs(), |acc, &v| acc.max(v.abs()));
    let shift = extreme_scale_shift(max_abs);
    let (sample_mean, discrepancy, sd, sem, t_stat, df, p_value, ci, d) = if shift == 0 {
        let moments = SummaryMoments::from_slice(values)?;
        let sd = moments.sample_sd()?;
        if sd == 0.0 {
            return Err(StatsError::ZeroVariance { context: "one-sample t test" });
        }
        let sem = moments.sem()?;
        let discrepancy = moments.mean - hypothetical_mean;
        let t_stat = discrepancy / sem;
        let df = (n - 1) as f64;
        let p_value = student_t_p_for_alternative(t_stat, df, alternative)?;
        let ci = t_ci_for_alternative(discrepancy, sem, df, alternative, confidence)?;
        (moments.mean, discrepancy, sd, sem, t_stat, df, p_value, ci, discrepancy / sd)
    } else {
        let scaled: Vec<f64> = values.iter().map(|&v| scale_pow2(v, shift)).collect();
        let mu0_s = scale_pow2(hypothetical_mean, shift);
        let moments = SummaryMoments::from_slice(&scaled)?;
        let sd_s = moments.sample_sd()?;
        if sd_s == 0.0 {
            return Err(StatsError::ZeroVariance { context: "one-sample t test" });
        }
        let sem_s = moments.sem()?;
        let disc_s = moments.mean - mu0_s;
        let t_stat = disc_s / sem_s;
        let df = (n - 1) as f64;
        let p_value = student_t_p_for_alternative(t_stat, df, alternative)?;
        let ci_s = t_ci_for_alternative(disc_s, sem_s, df, alternative, confidence)?;
        let ci = (scale_pow2(ci_s.0, -shift), scale_pow2(ci_s.1, -shift));
        (
            scale_pow2(moments.mean, -shift),
            scale_pow2(disc_s, -shift),
            scale_pow2(sd_s, -shift),
            scale_pow2(sem_s, -shift),
            t_stat,
            df,
            p_value,
            ci,
            disc_s / sd_s,
        )
    };
    let two_tailed = matches!(alternative, AlternativeHypothesis::TwoSided);
    let inv_sqrt_n = 1.0 / (n as f64).sqrt();
    let (g, g_ci) = hedges_g_with_ci(d, t_stat, df, inv_sqrt_n, confidence.percent())?;

    Ok(OneSampleTResult {
        n,
        hypothetical_mean,
        sample_mean,
        discrepancy,
        sd,
        sem,
        t_statistic: t_stat,
        df,
        p_value,
        two_tailed,
        alternative,
        ci,
        cohens_d: d,
        hedges_g: g,
        hedges_g_ci: g_ci,
    })
}

/// Exact Hedges' small-sample correction factor `J(df) = Gamma(df/2) / (sqrt(df/2) * Gamma((df - 1)/2))`.
pub(crate) fn hedges_j_factor(df: f64) -> Result<f64, MathError> {
    if df > 100.0 {
        return Ok(1.0 - 3.0 / (4.0 * df - 1.0));
    }
    let num = gamma(0.5 * df)?;
    let den = (0.5 * df).sqrt() * gamma(0.5 * (df - 1.0))?;
    Ok(num / den)
}

/// Compute Hedges' small-sample corrected `g = J(df) * d` and its noncentral-*t* CI when `df > 1.0`.
pub(crate) type HedgesEstimate = (Option<f64>, Option<(f64, f64)>);

/// Returns `(None, None)` when `df <= 1.0` because `Gamma((df - 1)/2)` is undefined at its `<= 0` poles.
pub(crate) fn hedges_g_with_ci(d: f64, t_stat: f64, df: f64, inv_sqrt_n: f64, conf_percent: f64) -> Result<HedgesEstimate, MathError> {
    if df <= 1.0 {
        return Ok((None, None));
    }
    let j = hedges_j_factor(df)?;
    let g = j * d;
    let g_ci = noncentral_t_ci(t_stat, df, conf_percent).ok().map(|(lo, hi)| (lo * inv_sqrt_n * j, hi * inv_sqrt_n * j));
    Ok((Some(g), g_ci))
}

/// Result of a one-sample Wilcoxon signed-rank test against hypothetical median `mu0`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OneSampleWilcoxonResult {
    /// Total number of active observations supplied before dropping exact zero differences `x_i == mu0`.
    pub n_total: usize,
    /// Number of non-zero differences `|x_i - mu0| > 0` retained in signed-rank ranking.
    pub n_nonzero: usize,
    /// Hypothesized null median $\mu_0$.
    pub hypothetical_median: f64,
    /// Sample median of all `n_total` observations.
    pub sample_median: f64,
    /// Sum of positive signed ranks `W+`.
    pub w_plus: f64,
    /// Sum of negative signed ranks `W-`.
    pub w_minus: f64,
    /// Signed-rank sum difference `W = W+ - W-`.
    pub w_stat: f64,
    /// *P* value testing $H_0: \text{median} = \mu_0$ under [`Self::alternative`] (via exact DP for `n_nonzero <= 25` without ties or tie-/continuity-corrected normal).
    pub p_value: f64,
    /// True if exact dynamic-programming signed-rank tail distribution was used (`n_nonzero <= 25` without ties); false for asymptotic normal.
    pub exact_p_used: bool,
    /// True for two-sided *P* value; false for directional one-sided test.
    pub two_tailed: bool,
    /// Pre-specified hypothesis alternative (`TwoSided`, `Greater: median > mu0`, or `Less: median < mu0`).
    #[serde(default)]
    pub alternative: AlternativeHypothesis,
    /// One-sample Hodges–Lehmann pseudomedian estimator `median_{(i <= j)}((x_i + x_j) / 2)`.
    pub pseudomedian_hl: f64,
    /// Two-sided Walsh-average confidence interval `(lower, upper)` for the pseudomedian at configured `ConfidenceLevel` (`None` if insufficient non-zero pairs).
    pub pseudomedian_ci: Option<(f64, f64)>,
    /// Exact achieved confidence percentage when small-sample (`n <= 30`, untied) exact signed-rank critical values were used (`None` for asymptotic normal or unavailable CIs).
    #[serde(default)]
    pub ci_actual_confidence_percent: Option<f64>,
}

/// One-sample Wilcoxon signed-rank test against `hypothetical_median`.
/// Uses exact dynamic-programming distribution for `n_nonzero <= 25` without ties, and
/// tie-corrected + continuity-corrected normal approximation otherwise.
///
/// When `two_tailed` is `false`, evaluates the fixed pre-specified upper-tail alternative
/// [`AlternativeHypothesis::Greater`] (`median > hypothetical_median`); use
/// [`one_sample_wilcoxon_with_alternative`] to choose [`AlternativeHypothesis::Less`] explicitly.
pub fn one_sample_wilcoxon(
    values: &[f64],
    hypothetical_median: f64,
    two_tailed: bool,
    confidence: ConfidenceLevel,
) -> Result<OneSampleWilcoxonResult, StatsError> {
    one_sample_wilcoxon_with_alternative(values, hypothetical_median, alternative_from_two_tailed(two_tailed), confidence)
}

/// One-sample Wilcoxon signed-rank test against `hypothetical_median` with an explicit
/// pre-specified [`AlternativeHypothesis`].
///
/// Uses the exact signed-rank dynamic-programming null distribution for `n_nonzero <= 25` without
/// ties and the tie-/continuity-corrected normal approximation otherwise.
pub fn one_sample_wilcoxon_with_alternative(
    values: &[f64],
    hypothetical_median: f64,
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<OneSampleWilcoxonResult, StatsError> {
    validate_finite_slice(values)?;
    if !hypothetical_median.is_finite() {
        return Err(StatsError::InvalidParameter { name: "hypothetical_median", value: hypothetical_median });
    }
    let two_tailed = matches!(alternative, AlternativeHypothesis::TwoSided);
    let sorted = sorted_finite(values);
    let sample_median = quantile_type6_sorted(&sorted, 0.5).or_else(|| sorted.first().copied()).ok_or(StatsError::EmptyInput)?;
    let diffs: Vec<f64> = values
        .iter()
        .filter_map(|&v| if values_equal_within_rounding(v, hypothetical_median) { None } else { Some(v - hypothetical_median) })
        .collect();
    let n_nz = diffs.len();
    if n_nz == 0 {
        return Ok(OneSampleWilcoxonResult {
            n_total: values.len(),
            n_nonzero: 0,
            hypothetical_median,
            sample_median,
            w_plus: 0.0,
            w_minus: 0.0,
            w_stat: 0.0,
            p_value: 1.0,
            exact_p_used: true,
            two_tailed,
            alternative,
            pseudomedian_hl: sample_median,
            pseudomedian_ci: None,
            ci_actual_confidence_percent: None,
        });
    }

    let abs_diffs: Vec<f64> = diffs.iter().map(|d| d.abs()).collect();
    let ranked = rank_with_ties(&abs_diffs)?;
    let mut w_plus = 0.0_f64;
    let mut w_minus = 0.0_f64;
    for (&d, &r) in diffs.iter().zip(ranked.ranks.iter()) {
        if d > 0.0 {
            w_plus += r;
        } else {
            w_minus += r;
        }
    }
    let w_signed = w_plus - w_minus;
    let (p_value, exact_p_used) = if n_nz <= 25 && ranked.tie_counts.is_empty() {
        let w_pos_int = w_plus.round() as usize;
        let max_sum = n_nz * (n_nz + 1) / 2;
        let p = wilcoxon_exact_p(n_nz, w_pos_int, max_sum, alternative);
        (p, true)
    } else {
        let nf = n_nz as f64;
        let mean_w = nf * (nf + 1.0) / 4.0;
        let var_w = ((nf * (nf + 1.0) * (2.0 * nf + 1.0) - 0.5 * ranked.tie_sum_t3_minus_t) / 24.0).max(1e-30);
        let sd_w = var_w.sqrt();
        let p = wilcoxon_asymptotic_p(w_plus, mean_w, sd_w, alternative);
        (p, false)
    };

    let (pseudomedian_hl, pseudomedian_ci, ci_actual_confidence_percent) = hodges_lehmann_one_sample_with_coverage(values, confidence)?;
    Ok(OneSampleWilcoxonResult {
        n_total: values.len(),
        n_nonzero: n_nz,
        hypothetical_median,
        sample_median,
        w_plus,
        w_minus,
        w_stat: w_signed,
        p_value,
        exact_p_used,
        two_tailed,
        alternative,
        pseudomedian_hl,
        pseudomedian_ci,
        ci_actual_confidence_percent,
    })
}

/// Continuity-corrected normal approximation for signed-rank `W+` under [`AlternativeHypothesis`].
pub(crate) fn wilcoxon_asymptotic_p(w_plus: f64, mean_w: f64, sd_w: f64, alternative: AlternativeHypothesis) -> f64 {
    let p = match alternative {
        AlternativeHypothesis::TwoSided => {
            let cc = (w_plus - mean_w).abs() - 0.5;
            if cc <= 0.0 { 1.0 } else { (2.0 * norm_sf(cc / sd_w)).min(1.0) }
        }
        AlternativeHypothesis::Greater => norm_sf((w_plus - mean_w - 0.5) / sd_w),
        AlternativeHypothesis::Less => norm_sf((mean_w - w_plus - 0.5) / sd_w),
    };
    p.clamp_or_lo(0.0, 1.0)
}

/// Exact DP distribution of `W+` under `H_0` for `n <= 25` without ties.
pub(crate) fn wilcoxon_exact_p(n: usize, w_plus: usize, max_sum: usize, alternative: AlternativeHypothesis) -> f64 {
    let mut ways = vec![0_u64; max_sum + 1];
    ways[0] = 1;
    for rank in 1..=n {
        for s in (rank..=max_sum).rev() {
            ways[s] += ways[s - rank];
        }
    }
    let total = 2.0_f64.powi(n as i32);
    let upper_tail: u64 = ways.iter().skip(w_plus).sum();
    let lower_tail: u64 = ways.iter().take(w_plus + 1).sum();
    match alternative {
        AlternativeHypothesis::TwoSided => {
            let min_tail = (upper_tail as f64).min(lower_tail as f64);
            (2.0 * min_tail / total).clamp_or_lo(0.0, 1.0)
        }
        AlternativeHypothesis::Greater => ((upper_tail as f64) / total).clamp_or_lo(0.0, 1.0),
        AlternativeHypothesis::Less => ((lower_tail as f64) / total).clamp_or_lo(0.0, 1.0),
    }
}

/// Exact distribution-free two-sided Wilcoxon signed-rank order-statistic index `k` (1-based)
/// and achieved coverage fraction for an untied sample of size `n <= 30` (Hollander, Wolfe & Chicken 2014, Ch. 3.3).
fn wilcoxon_exact_hl_ci_rank(n: usize, confidence: ConfidenceLevel) -> (usize, f64) {
    let m = n * (n + 1) / 2;
    let half_m = m / 2;
    let mut ways = vec![0_u64; half_m + 1];
    ways[0] = 1;
    for rank in 1..=n {
        for s in (rank..=half_m).rev() {
            ways[s] += ways[s - rank];
        }
    }
    let total = (1_u64 << n) as f64;
    let target = confidence.percent() / 100.0;
    let mut cum = ways[0];
    let mut best_k = 1_usize;
    let mut best_cov = (1.0 - 2.0 * (cum as f64) / total).clamp_or_lo(0.0, 1.0);
    if best_cov + 1e-14 < target {
        return (1, best_cov);
    }
    for k in 2..=half_m {
        cum += ways[k - 1];
        let cov = (1.0 - 2.0 * (cum as f64) / total).clamp_or_lo(0.0, 1.0);
        if cov + 1e-14 >= target {
            best_k = k;
            best_cov = cov;
        } else {
            break;
        }
    }
    (best_k, best_cov)
}

/// Upper bound on achievable two-sided signed-rank CI coverage (%) for sample size `n <= 30`.
pub(crate) fn wilcoxon_max_achievable_coverage_percent(n: usize) -> Option<f64> {
    if (1..=30).contains(&n) {
        let total = (1_u64 << n) as f64;
        Some(100.0 * (1.0 - 2.0 / total).clamp_or_lo(0.0, 1.0))
    } else {
        None
    }
}

/// Point estimate, two-sided Hodges–Lehmann CI, and achieved small-sample confidence percentage.
pub(crate) type HodgesLehmannWithCoverage = (f64, Option<(f64, f64)>, Option<f64>);

/// Hodges–Lehmann one-sample pseudomedian (median of Walsh averages `(x_i + x_j) / 2, i <= j`),
/// confidence interval, and exact achieved confidence percentage when `n <= 30` without ties.
pub(crate) fn hodges_lehmann_one_sample_with_coverage(values: &[f64], confidence: ConfidenceLevel) -> Result<HodgesLehmannWithCoverage, StatsError> {
    validate_finite_slice(values)?;
    let n = values.len();
    if n > 2_000 {
        let sorted = sorted_finite(values);
        let m_u64 = (n as u64) * ((n as u64) + 1) / 2;
        let hl = if m_u64 % 2 == 1 {
            select_kth_upper_triangle_half_sum(&sorted, m_u64 / 2)?
        } else {
            let mid_lo = select_kth_upper_triangle_half_sum(&sorted, m_u64 / 2 - 1)?;
            let mid_hi = select_kth_upper_triangle_half_sum(&sorted, m_u64 / 2)?;
            0.5 * mid_lo + 0.5 * mid_hi
        };
        let z = curvebook_math::dist::norm_two_sided_isf(confidence.alpha())?;
        let nf = n as f64;
        let mu = nf * (nf + 1.0) / 4.0;
        let sd = (nf * (nf + 1.0) * (2.0 * nf + 1.0) / 24.0).sqrt();
        let k = (mu - z * sd).floor().max(1.0) as u64;
        let lo_idx = k.saturating_sub(1).min(m_u64 - 1);
        let hi_idx = (m_u64 - k).min(m_u64 - 1);
        let ci_lo = select_kth_upper_triangle_half_sum(&sorted, lo_idx)?;
        let ci_hi = select_kth_upper_triangle_half_sum(&sorted, hi_idx)?;
        if curvebook_math::varies_only_by_rounding(values) || values_equal_within_rounding(ci_lo, ci_hi) {
            return Ok((hl, None, None));
        }
        return Ok((hl, Some((ci_lo, ci_hi)), None));
    }

    let m = n * (n + 1) / 2;
    let mut walsh = Vec::with_capacity(m);
    for i in 0..n {
        for j in i..n {
            walsh.push(0.5 * values[i] + 0.5 * values[j]);
        }
    }
    walsh.sort_by(f64::total_cmp);
    let hl = quantile_type6_sorted(&walsh, 0.5).or_else(|| walsh.first().copied()).ok_or(StatsError::EmptyInput)?;
    if n < 4 || curvebook_math::varies_only_by_rounding(values) {
        return Ok((hl, None, None));
    }
    let sorted_vals = sorted_finite(values);
    let untied = sorted_vals.windows(2).all(|w| !values_equal_within_rounding(w[0], w[1]));
    let (k, actual_conf_pct) = if n <= 30 && untied {
        let (exact_k, cov) = wilcoxon_exact_hl_ci_rank(n, confidence);
        (exact_k, Some(100.0 * cov))
    } else {
        let z = curvebook_math::dist::norm_two_sided_isf(confidence.alpha())?;
        let nf = n as f64;
        let mu = nf * (nf + 1.0) / 4.0;
        let sd = (nf * (nf + 1.0) * (2.0 * nf + 1.0) / 24.0).sqrt();
        ((mu - z * sd).floor().max(1.0) as usize, None)
    };
    let lo_idx = k.saturating_sub(1).min(m - 1);
    let hi_idx = (m - k).min(m - 1);
    let ci_lo = walsh[lo_idx];
    let ci_hi = walsh[hi_idx];
    if values_equal_within_rounding(ci_lo, ci_hi) {
        return Ok((hl, None, None));
    }
    Ok((hl, Some((ci_lo, ci_hi)), actual_conf_pct))
}

/// Kolmogorov–Smirnov one-sample test against a known theoretical `Normal(mean, sd^2)` at `alpha = 0.05`.
///
/// See [`one_sample_ks_normal_at_alpha`] to specify a custom significance threshold `alpha`.
pub fn one_sample_ks_normal(values: &[f64], mean: f64, sd: f64) -> Result<NormalityTestOutcome, StatsError> {
    one_sample_ks_normal_at_alpha(values, mean, sd, 0.05)
}

/// Kolmogorov–Smirnov one-sample test against a known theoretical `Normal(mean, sd^2)` at threshold `alpha`.
pub fn one_sample_ks_normal_at_alpha(values: &[f64], mean: f64, sd: f64, alpha: f64) -> Result<NormalityTestOutcome, StatsError> {
    validate_finite_slice(values)?;
    if !mean.is_finite() {
        return Err(StatsError::InvalidParameter { name: "mean", value: mean });
    }
    if !sd.is_finite() || sd <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd", value: sd });
    }
    if !alpha.is_finite() || alpha <= 0.0 || alpha >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "alpha", value: alpha });
    }
    let sorted = sorted_finite(values);
    let n = sorted.len();
    let nf = n as f64;
    let mut d = 0.0_f64;
    for (i, &x) in sorted.iter().enumerate() {
        let f_z = norm_cdf((x - mean) / sd);
        d = d.max(((i + 1) as f64) / nf - f_z).max(f_z - (i as f64) / nf);
    }
    let p_value = ks_asymptotic_p(d * nf.sqrt());
    Ok(NormalityTestOutcome { test_name: String::from("One-sample KS (Normal)"), statistic: d, p_value, passed: p_value > alpha })
}

/// Asymptotic Kolmogorov–Smirnov survival probability `P(K >= lambda)`.
pub(crate) fn ks_asymptotic_p(lambda: f64) -> f64 {
    if !lambda.is_finite() || lambda <= 0.0 {
        return 1.0;
    }
    if lambda < 0.27 {
        return 1.0;
    }
    let l2 = lambda * lambda;
    let mut sum = 0.0_f64;
    for k in 1..=100 {
        let kf = k as f64;
        let term = (-2.0 * kf * kf * l2).exp();
        if k % 2 == 1 {
            sum += term;
        } else {
            sum -= term;
        }
        if term <= 1e-16 * sum.abs().max(1e-300) {
            break;
        }
    }
    (2.0 * sum).clamp_or_lo(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::wilcoxon_max_achievable_coverage_percent;

    #[test]
    fn wilcoxon_max_achievable_coverage_percent_matches_exact_discrete_bound() {
        // Exact signed-rank upper bound: 100 * (1 - 2 / 2^n) for 1 <= n <= 30.
        let expected = [(1_usize, 0.0), (2, 50.0), (3, 75.0), (4, 87.5), (5, 93.75), (6, 96.875), (10, 100.0 * (1.0 - 2.0 / 1024.0))];
        for (n, exp_pct) in expected {
            let got = wilcoxon_max_achievable_coverage_percent(n);
            assert!(got.is_some_and(|v| (v - exp_pct).abs() < 1e-12), "n={n}: got {got:?}, expected {exp_pct}");
        }

        // Upper boundary n = 30 stays strictly in (99.9999, 100.0).
        let cov30 = wilcoxon_max_achievable_coverage_percent(30).unwrap();
        let exp30 = 100.0 * (1.0 - 2.0 / ((1_u64 << 30) as f64));
        assert!((cov30 - exp30).abs() < 1e-12);

        // Out-of-domain sample sizes return None.
        assert_eq!(wilcoxon_max_achievable_coverage_percent(0), None);
        assert_eq!(wilcoxon_max_achievable_coverage_percent(31), None);
        assert_eq!(wilcoxon_max_achievable_coverage_percent(100), None);
    }

    #[test]
    fn one_sample_t_and_wilcoxon_handle_one_ulp_jitter_and_subnormal_scale() {
        use curvebook_math::ConfidenceLevel;

        use super::{one_sample_t_test, one_sample_wilcoxon};
        use crate::error::StatsError;

        let mut ulp = vec![0.3; 4];
        ulp.extend(std::iter::repeat_n(0.1_f64 + 0.2_f64, 4));
        assert!(matches!(one_sample_t_test(&ulp, 0.3, true, ConfidenceLevel::DEFAULT_95), Err(StatsError::ZeroVariance { .. })));

        let w = one_sample_wilcoxon(&ulp, 0.3, true, ConfidenceLevel::DEFAULT_95).expect("ulp wilcoxon");
        assert_eq!(w.n_nonzero, 0);
        assert_eq!(w.p_value, 1.0);
        assert_eq!(w.pseudomedian_ci, None);

        let sub: Vec<f64> = [-3.0, -4.0, -3.0, -4.0, -4.0, -3.0].into_iter().map(|k| k * 5e-324).collect();
        let t_sub = one_sample_t_test(&sub, 0.0, true, ConfidenceLevel::DEFAULT_95).expect("subnormal one-sample t");
        assert!(t_sub.t_statistic.is_finite());
        assert!(t_sub.ci.0 < t_sub.ci.1, "subnormal CI must not collapse: {:?}", t_sub.ci);
        assert!(t_sub.hedges_g_ci.is_some());
    }
}

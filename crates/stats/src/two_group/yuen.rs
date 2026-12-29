//! Unpaired and paired Yuen trimmed-mean *t*-tests (Yuen 1974; Wilcox 2017).
//!
//! # References
//!
//! - Tukey, J. W., & McLaughlin, D. H. (1963). Less vulnerable confidence and significance
//!   procedures for location based on a single sample: Trimming/Winsorization 1. *Sankhyā:
//!   The Indian Journal of Statistics, Series A*, 25(3), 331–352.
//! - Yuen, K. K. (1974). The two-sample trimmed *t* for unequal population variances.
//!   *Biometrika*, 61(1), 165–170. `doi:10.1093/biomet/61.1.165`.
//! - Wilcox, R. R. (2017). *Introduction to Robust Estimation and Hypothesis Testing* (4th ed.).
//!   Academic Press. §5.3 (unpaired Yuen test and bootstrap-*t*) and §5.9 (paired trimmed-mean
//!   comparisons).

use curvebook_doc::PairedTrimmedEstimand;
use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_math::sum::SummaryMoments;
use curvebook_math::{ConfidenceLevel, SafeClamp};
use serde::{Deserialize, Serialize};

use crate::column::{student_t_p_for_alternative, summarize_trimmed_mean, trimmed_count_per_tail, validate_trim_proportion};
use crate::common::{paired_diffs_vary_only_by_rounding, sorted_finite, t_ci_for_alternative, validate_finite_slice, values_equal_within_rounding};
use crate::error::StatsError;

/// Complete output of an unpaired Yuen trimmed-mean *t*-test (Yuen 1974; Wilcox 2017, §5.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnpairedYuenResult {
    /// Trimming proportion per tail in `[0.0, 0.5)`.
    pub trim_proportion: f64,
    /// Original sample size in group A.
    pub n_a: usize,
    /// Original sample size in group B.
    pub n_b: usize,
    /// Number of observations trimmed from each tail in group A (`g_a = floor(trim * n_a)`).
    pub trimmed_per_tail_a: usize,
    /// Number of observations trimmed from each tail in group B (`g_b = floor(trim * n_b)`).
    pub trimmed_per_tail_b: usize,
    /// Effective sample size remaining in group A after trimming (`h_a = n_a - 2 * g_a`).
    pub effective_n_a: usize,
    /// Effective sample size remaining in group B after trimming (`h_b = n_b - 2 * g_b`).
    pub effective_n_b: usize,
    /// Trimmed mean of group A.
    pub trimmed_mean_a: f64,
    /// Trimmed mean of group B.
    pub trimmed_mean_b: f64,
    /// Winsorized sample variance `s_{wa}^2 = SSD_{wa} / (n_a - 1)` of group A.
    pub winsorized_var_a: f64,
    /// Winsorized sample variance `s_{wb}^2 = SSD_{wb} / (n_b - 1)` of group B.
    pub winsorized_var_b: f64,
    /// Winsorized sample SD of group A.
    pub winsorized_sd_a: f64,
    /// Winsorized sample SD of group B.
    pub winsorized_sd_b: f64,
    /// Tukey–McLaughlin SE of group A trimmed mean `sqrt(SSD_{wa} / (h_a * (h_a - 1)))`.
    pub trimmed_se_a: f64,
    /// Tukey–McLaughlin SE of group B trimmed mean `sqrt(SSD_{wb} / (h_b * (h_b - 1)))`.
    pub trimmed_se_b: f64,
    /// Difference between trimmed means `trimmed_mean_a - trimmed_mean_b`.
    pub difference: f64,
    /// Standard error of `difference`: `sqrt(d_a + d_b)`.
    pub se_difference: f64,
    /// Confidence interval `(lower, upper)` for the difference of population trimmed means at `ConfidenceLevel`.
    pub ci: (f64, f64),
    /// Yuen's trimmed *t* statistic `difference / se_difference`.
    pub t_statistic: f64,
    /// Welch-type approximate degrees of freedom `nu_y` (Yuen 1974, eq. 5).
    pub df: f64,
    /// Student *t*(`df`) *P* value under [`Self::alternative`].
    pub p_value: f64,
    /// True when `alternative == AlternativeHypothesis::TwoSided`.
    pub two_tailed: bool,
    /// Pre-specified hypothesis alternative (`TwoSided`, `Greater`, or `Less`).
    pub alternative: AlternativeHypothesis,
}

/// Complete output of a paired Yuen trimmed-mean comparison (Wilcox 2017, §5.9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedYuenResult {
    /// Target population estimand (`WithinPairDifferences` or `MarginalTrimmedMeans`).
    pub estimand: PairedTrimmedEstimand,
    /// Trimming proportion per tail in `[0.0, 0.5)`.
    pub trim_proportion: f64,
    /// Number of complete matched pairs `n`.
    pub n_pairs: usize,
    /// Number of observations trimmed from each tail (`g = floor(trim * n)`).
    pub trimmed_per_tail: usize,
    /// Effective number of observations after trimming (`h = n - 2 * g`).
    pub effective_n: usize,
    /// Marginal trimmed mean of group A.
    pub trimmed_mean_a: f64,
    /// Marginal trimmed mean of group B.
    pub trimmed_mean_b: f64,
    /// Point estimate of the targeted estimand: `trimmed_mean(A - B)` for `WithinPairDifferences`
    /// or `trimmed_mean(A) - trimmed_mean(B)` for `MarginalTrimmedMeans`.
    pub estimate: f64,
    /// Winsorized SD of paired differences (or Winsorized paired contrast SD for marginal trimmed means).
    pub winsorized_sd_diff: f64,
    /// Standard error of `estimate`.
    pub se_estimate: f64,
    /// Confidence interval `(lower, upper)` for the targeted population trimmed-mean estimand.
    pub ci: (f64, f64),
    /// Paired Yuen *t* statistic `estimate / se_estimate`.
    pub t_statistic: f64,
    /// Degrees of freedom `df = h - 1`.
    pub df: f64,
    /// Student *t*(`df`) *P* value under [`Self::alternative`].
    pub p_value: f64,
    /// True when `alternative == AlternativeHypothesis::TwoSided`.
    pub two_tailed: bool,
    /// Pre-specified hypothesis alternative (`TwoSided`, `Greater`, or `Less`).
    pub alternative: AlternativeHypothesis,
}

/// Unpaired Yuen trimmed-mean *t*-test with Welch-type degrees of freedom (Yuen 1974; Wilcox 2017, §5.3).
///
/// Compares the population trimmed means $\mu_{t,A}$ and $\mu_{t,B}$ at two-sided trimming
/// proportion `trim_proportion` in `[0.0, 0.5)`. At `trim_proportion == 0.0`, reproduces
/// Welch's unequal-variance *t*-test identically.
pub fn yuen_unpaired_test(
    group_a: &[f64],
    group_b: &[f64],
    trim_proportion: f64,
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<UnpairedYuenResult, StatsError> {
    validate_trim_proportion(trim_proportion)?;
    validate_finite_slice(group_a)?;
    validate_finite_slice(group_b)?;

    let tm_a = summarize_trimmed_mean(group_a, trim_proportion, confidence)?;
    let tm_b = summarize_trimmed_mean(group_b, trim_proportion, confidence)?;

    if tm_a.effective_n < 2 {
        return Err(StatsError::InsufficientSampleSize {
            context: "unpaired Yuen's test (group A remaining observations after trimming)",
            required: 2,
            actual: tm_a.effective_n,
        });
    }
    if tm_b.effective_n < 2 {
        return Err(StatsError::InsufficientSampleSize {
            context: "unpaired Yuen's test (group B remaining observations after trimming)",
            required: 2,
            actual: tm_b.effective_n,
        });
    }

    let ha = tm_a.effective_n as f64;
    let hb = tm_b.effective_n as f64;
    let se_a = tm_a.trimmed_se.unwrap_or(0.0);
    let se_b = tm_b.trimmed_se.unwrap_or(0.0);
    let se_difference = se_a.hypot(se_b);
    if !se_difference.is_finite() || se_difference <= 0.0 {
        return Err(StatsError::ZeroVariance { context: "unpaired Yuen's trimmed-mean t-test (zero Winsorized variance in both groups)" });
    }

    // Scale-invariant Welch-Yuen df using normalized ratios r_a = se_a / se_diff, r_b = se_b / se_diff
    // (immune to underflow at ~1e-200 and overflow at ~8e270).
    let r_a = se_a / se_difference;
    let r_b = se_b / se_difference;
    let r_a2 = r_a * r_a;
    let r_b2 = r_b * r_b;
    let df_denom = (r_a2 * r_a2) / (ha - 1.0) + (r_b2 * r_b2) / (hb - 1.0);
    if !df_denom.is_finite() || df_denom <= 0.0 {
        return Err(StatsError::ZeroVariance { context: "unpaired Yuen's trimmed-mean t-test (degenerate Welch-Yuen df)" });
    }
    let df = 1.0 / df_denom;
    let difference = tm_a.trimmed_mean - tm_b.trimmed_mean;
    if !difference.is_finite() {
        return Err(StatsError::InvalidParameter { name: "trimmed_mean_difference", value: difference });
    }
    let t_statistic = difference / se_difference;
    let p_value = student_t_p_for_alternative(t_statistic, df, alternative)?;
    let ci = t_ci_for_alternative(difference, se_difference, df, alternative, confidence)?;

    let winsorized_sd_a = tm_a.winsorized_sd.unwrap_or(0.0);
    let winsorized_sd_b = tm_b.winsorized_sd.unwrap_or(0.0);
    let winsorized_var_a = tm_a.winsorized_variance.unwrap_or(0.0);
    let winsorized_var_b = tm_b.winsorized_variance.unwrap_or(0.0);

    Ok(UnpairedYuenResult {
        trim_proportion,
        n_a: tm_a.n,
        n_b: tm_b.n,
        trimmed_per_tail_a: tm_a.trimmed_per_tail,
        trimmed_per_tail_b: tm_b.trimmed_per_tail,
        effective_n_a: tm_a.effective_n,
        effective_n_b: tm_b.effective_n,
        trimmed_mean_a: tm_a.trimmed_mean,
        trimmed_mean_b: tm_b.trimmed_mean,
        winsorized_var_a,
        winsorized_var_b,
        winsorized_sd_a,
        winsorized_sd_b,
        trimmed_se_a: se_a,
        trimmed_se_b: se_b,
        difference,
        se_difference,
        ci,
        t_statistic,
        df,
        p_value,
        two_tailed: matches!(alternative, AlternativeHypothesis::TwoSided),
        alternative,
    })
}

/// Fast internal point-estimate and SE evaluator for unpaired Yuen's test (used by studentized bootstrap-*t*).
pub(crate) fn yuen_unpaired_diff_and_se(group_a: &[f64], group_b: &[f64], trim_proportion: f64) -> Option<(f64, f64)> {
    let na = group_a.len();
    let nb = group_b.len();
    let ga = trimmed_count_per_tail(na, trim_proportion);
    let gb = trimmed_count_per_tail(nb, trim_proportion);
    let ha = na.checked_sub(2 * ga)?;
    let hb = nb.checked_sub(2 * gb)?;
    if ha < 2 || hb < 2 {
        return None;
    }
    let sa = sorted_finite(group_a);
    let sb = sorted_finite(group_b);
    if sa.len() != na || sb.len() != nb {
        return None;
    }
    let ma = SummaryMoments::from_slice(sa.get(ga..na - ga)?).ok()?.mean;
    let mb = SummaryMoments::from_slice(sb.get(gb..nb - gb)?).ok()?.mean;
    let diff = ma - mb;
    if !diff.is_finite() {
        return None;
    }

    let se_a = winsorized_trimmed_se_from_sorted(&sa, ga)?;
    let se_b = winsorized_trimmed_se_from_sorted(&sb, gb)?;
    let se_diff = se_a.hypot(se_b);
    if !se_diff.is_finite() || se_diff <= 0.0 {
        return None;
    }
    Some((diff, se_diff))
}

fn winsorized_trimmed_se_from_sorted(sorted: &[f64], g: usize) -> Option<f64> {
    let n = sorted.len();
    let h = n.checked_sub(2 * g)?;
    if n < 2 || h < 2 {
        return None;
    }
    let &lo = sorted.get(g)?;
    let &hi = sorted.get(n.checked_sub(1)?.checked_sub(g)?)?;
    if !lo.is_finite() || !hi.is_finite() {
        return None;
    }
    let span = hi - lo;
    if span <= 0.0 || values_equal_within_rounding(lo, hi) {
        return Some(0.0);
    }
    let mut u = Vec::with_capacity(n);
    if span.is_finite() {
        let inv_span = 1.0 / span;
        let use_inv = inv_span.is_finite();
        for (idx, &v) in sorted.iter().enumerate() {
            if idx < g {
                u.push(0.0);
            } else if idx >= n - g {
                u.push(1.0);
            } else {
                u.push(if use_inv { (v - lo) * inv_span } else { (v - lo) / span });
            }
        }
        let css_u = SummaryMoments::from_slice(&u).ok()?.css;
        if !css_u.is_finite() {
            return None;
        }
        let se = span * (css_u.max(0.0) / ((h as f64) * ((h - 1) as f64))).sqrt();
        se.is_finite().then_some(se)
    } else {
        let half_lo = 0.5 * lo;
        let half_span = 0.5 * hi - half_lo;
        if !half_span.is_finite() || half_span <= 0.0 {
            return None;
        }
        for (idx, &v) in sorted.iter().enumerate() {
            if idx < g {
                u.push(0.0);
            } else if idx >= n - g {
                u.push(1.0);
            } else {
                u.push((0.5 * v - half_lo) / half_span);
            }
        }
        let css_u = SummaryMoments::from_slice(&u).ok()?.css;
        if !css_u.is_finite() {
            return None;
        }
        let se = 2.0 * (half_span * (css_u.max(0.0) / ((h as f64) * ((h - 1) as f64))).sqrt());
        se.is_finite().then_some(se)
    }
}

fn scaled_root_css(values: &[f64]) -> Option<f64> {
    let &first = values.first()?;
    if !first.is_finite() {
        return None;
    }
    let mut lo = first;
    let mut hi = first;
    for &v in values.get(1..)? {
        if !v.is_finite() {
            return None;
        }
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let span = hi - lo;
    if span <= 0.0 || values_equal_within_rounding(lo, hi) {
        return Some(0.0);
    }
    if span.is_finite() {
        let inv_span = 1.0 / span;
        let u: Vec<f64> = if inv_span.is_finite() {
            values.iter().map(|&v| (v - lo) * inv_span).collect()
        } else {
            values.iter().map(|&v| (v - lo) / span).collect()
        };
        let css_u = SummaryMoments::from_slice(&u).ok()?.css;
        if !css_u.is_finite() {
            return None;
        }
        let root = span * css_u.max(0.0).sqrt();
        root.is_finite().then_some(root)
    } else {
        let half_lo = 0.5 * lo;
        let half_span = 0.5 * hi - half_lo;
        if !half_span.is_finite() || half_span <= 0.0 {
            return None;
        }
        let u: Vec<f64> = values.iter().map(|&v| (0.5 * v - half_lo) / half_span).collect();
        let css_u = SummaryMoments::from_slice(&u).ok()?.css;
        if !css_u.is_finite() {
            return None;
        }
        let root = 2.0 * (half_span * css_u.max(0.0).sqrt());
        root.is_finite().then_some(root)
    }
}

/// Paired Yuen trimmed-mean comparison supporting both within-pair difference trimmed means
/// (`PairedTrimmedEstimand::WithinPairDifferences`) and differences of marginal trimmed means
/// (`PairedTrimmedEstimand::MarginalTrimmedMeans`; Wilcox 2017, §5.9).
pub fn yuen_paired_test(
    xs: &[f64],
    ys: &[f64],
    trim_proportion: f64,
    estimand: PairedTrimmedEstimand,
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<PairedYuenResult, StatsError> {
    validate_trim_proportion(trim_proportion)?;
    validate_finite_slice(xs)?;
    validate_finite_slice(ys)?;
    if xs.len() != ys.len() {
        return Err(StatsError::DimensionMismatch { expected: xs.len(), actual: ys.len() });
    }
    let n = xs.len();
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "paired Yuen's trimmed-mean t-test", required: 2, actual: n });
    }
    let g = trimmed_count_per_tail(n, trim_proportion);
    let h = n - 2 * g;
    if h < 2 {
        return Err(StatsError::InsufficientSampleSize {
            context: "paired Yuen's trimmed-mean t-test (remaining pairs after trimming)",
            required: 2,
            actual: h,
        });
    }

    let tm_a = summarize_trimmed_mean(xs, trim_proportion, confidence)?;
    let tm_b = summarize_trimmed_mean(ys, trim_proportion, confidence)?;

    let h_f = h as f64;
    let df = h_f - 1.0;

    let (estimate, se_estimate, winsorized_sd_diff) = match estimand {
        PairedTrimmedEstimand::WithinPairDifferences => {
            let mut diffs = Vec::with_capacity(n);
            for (&x, &y) in xs.iter().zip(ys.iter()) {
                let d = x - y;
                if !d.is_finite() {
                    return Err(StatsError::InvalidParameter { name: "paired_difference", value: d });
                }
                diffs.push(d);
            }
            if paired_diffs_vary_only_by_rounding(xs, ys, &diffs) {
                return Err(StatsError::ZeroVariance { context: "paired Yuen's test (zero Winsorized variance of within-pair differences)" });
            }
            let tm_d = summarize_trimmed_mean(&diffs, trim_proportion, confidence)?;
            (tm_d.trimmed_mean, tm_d.trimmed_se.unwrap_or(0.0), tm_d.winsorized_sd.unwrap_or(0.0))
        }
        PairedTrimmedEstimand::MarginalTrimmedMeans => {
            let sorted_x = sorted_finite(xs);
            let sorted_y = sorted_finite(ys);
            let hi_idx = n - 1 - g;
            let (&lo_x, &hi_x, &lo_y, &hi_y) = match (sorted_x.get(g), sorted_x.get(hi_idx), sorted_y.get(g), sorted_y.get(hi_idx)) {
                (Some(lx), Some(hx), Some(ly), Some(hy)) => (lx, hx, ly, hy),
                _ => {
                    return Err(StatsError::InsufficientSampleSize {
                        context: "paired Yuen's trimmed-mean t-test (remaining pairs after trimming)",
                        required: 2,
                        actual: h,
                    });
                }
            };
            let mut wx_vec = Vec::with_capacity(n);
            let mut wy_vec = Vec::with_capacity(n);
            let mut wdiff = Vec::with_capacity(n);
            for (&x, &y) in xs.iter().zip(ys.iter()) {
                let wx = x.clamp_or_lo(lo_x, hi_x);
                let wy = y.clamp_or_lo(lo_y, hi_y);
                let wd = wx - wy;
                if !wd.is_finite() {
                    return Err(StatsError::InvalidParameter { name: "paired_winsorized_difference", value: wd });
                }
                wx_vec.push(wx);
                wy_vec.push(wy);
                wdiff.push(wd);
            }
            if paired_diffs_vary_only_by_rounding(&wx_vec, &wy_vec, &wdiff) {
                return Err(StatsError::ZeroVariance { context: "paired Yuen's test (zero Winsorized variance of marginal trimmed-mean contrast)" });
            }
            let root_ssd = scaled_root_css(&wdiff).ok_or(StatsError::InvalidParameter { name: "paired_winsorized_difference", value: f64::NAN })?;
            let se = root_ssd / (h_f * df).sqrt();
            let wsd = root_ssd / ((n - 1) as f64).sqrt();
            let est = tm_a.trimmed_mean - tm_b.trimmed_mean;
            if !est.is_finite() {
                return Err(StatsError::InvalidParameter { name: "paired_winsorized_difference", value: est });
            }
            (est, se, wsd)
        }
    };

    if !se_estimate.is_finite() || se_estimate <= 0.0 {
        let context = match estimand {
            PairedTrimmedEstimand::WithinPairDifferences => "paired Yuen's test (zero Winsorized variance of within-pair differences)",
            PairedTrimmedEstimand::MarginalTrimmedMeans => "paired Yuen's test (zero Winsorized variance of marginal trimmed-mean contrast)",
        };
        return Err(StatsError::ZeroVariance { context });
    }

    let t_statistic = estimate / se_estimate;
    let p_value = student_t_p_for_alternative(t_statistic, df, alternative)?;
    let ci = t_ci_for_alternative(estimate, se_estimate, df, alternative, confidence)?;

    Ok(PairedYuenResult {
        estimand,
        trim_proportion,
        n_pairs: n,
        trimmed_per_tail: g,
        effective_n: h,
        trimmed_mean_a: tm_a.trimmed_mean,
        trimmed_mean_b: tm_b.trimmed_mean,
        estimate,
        winsorized_sd_diff,
        se_estimate,
        ci,
        t_statistic,
        df,
        p_value,
        two_tailed: matches!(alternative, AlternativeHypothesis::TwoSided),
        alternative,
    })
}

/// Fast internal point-estimate and SE evaluator for paired Yuen's test (used by studentized bootstrap-*t*).
pub(crate) fn yuen_paired_estimate_and_se(
    xs: &[f64],
    ys: &[f64],
    trim_proportion: f64,
    estimand: PairedTrimmedEstimand,
) -> Result<(f64, f64), StatsError> {
    let n = xs.len();
    if n != ys.len() {
        return Err(StatsError::DimensionMismatch { expected: n, actual: ys.len() });
    }
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "paired Yuen studentized bootstrap-t", required: 2, actual: n });
    }
    let g = trimmed_count_per_tail(n, trim_proportion);
    let h = n.saturating_sub(2 * g);
    if h < 2 {
        return Err(StatsError::InsufficientSampleSize {
            context: "paired Yuen studentized bootstrap-t (remaining pairs after trimming)",
            required: 2,
            actual: h,
        });
    }
    let (estimate, se) = match estimand {
        PairedTrimmedEstimand::WithinPairDifferences => {
            let mut diffs = Vec::with_capacity(n);
            for (&x, &y) in xs.iter().zip(ys.iter()) {
                let d = x - y;
                if !d.is_finite() {
                    return Err(StatsError::InvalidParameter { name: "paired_difference", value: d });
                }
                diffs.push(d);
            }
            if paired_diffs_vary_only_by_rounding(xs, ys, &diffs) {
                return Err(StatsError::ZeroVariance { context: "paired Yuen studentized bootstrap-t (zero Winsorized variance)" });
            }
            let sd = sorted_finite(&diffs);
            if sd.len() != n {
                return Err(StatsError::InvalidParameter { name: "paired_difference", value: f64::NAN });
            }
            let Some(inner) = sd.get(g..n - g) else {
                return Err(StatsError::InsufficientSampleSize {
                    context: "paired Yuen studentized bootstrap-t (remaining pairs after trimming)",
                    required: 2,
                    actual: sd.len(),
                });
            };
            let mean = SummaryMoments::from_slice(inner)?.mean;
            let se = winsorized_trimmed_se_from_sorted(&sd, g)
                .ok_or(StatsError::ZeroVariance { context: "paired Yuen studentized bootstrap-t (zero Winsorized variance)" })?;
            (mean, se)
        }
        PairedTrimmedEstimand::MarginalTrimmedMeans => {
            let sx = sorted_finite(xs);
            let sy = sorted_finite(ys);
            if sx.len() != n || sy.len() != n {
                return Err(StatsError::InvalidParameter { name: "paired_winsorized_difference", value: f64::NAN });
            }
            let hi_idx = n - 1 - g;
            let (Some(inner_x), Some(inner_y), Some(&lo_x), Some(&hi_x), Some(&lo_y), Some(&hi_y)) =
                (sx.get(g..n - g), sy.get(g..n - g), sx.get(g), sx.get(hi_idx), sy.get(g), sy.get(hi_idx))
            else {
                return Err(StatsError::InsufficientSampleSize {
                    context: "paired Yuen studentized bootstrap-t (remaining pairs after trimming)",
                    required: 2,
                    actual: sx.len().min(sy.len()),
                });
            };
            let mx = SummaryMoments::from_slice(inner_x)?.mean;
            let my = SummaryMoments::from_slice(inner_y)?.mean;
            let diff = mx - my;
            if !diff.is_finite() {
                return Err(StatsError::InvalidParameter { name: "paired_winsorized_difference", value: diff });
            }
            let mut wx_vec = Vec::with_capacity(n);
            let mut wy_vec = Vec::with_capacity(n);
            let mut wdiff = Vec::with_capacity(n);
            for (&x, &y) in xs.iter().zip(ys.iter()) {
                let wx = x.clamp_or_lo(lo_x, hi_x);
                let wy = y.clamp_or_lo(lo_y, hi_y);
                let wd = wx - wy;
                if !wd.is_finite() {
                    return Err(StatsError::InvalidParameter { name: "paired_winsorized_difference", value: wd });
                }
                wx_vec.push(wx);
                wy_vec.push(wy);
                wdiff.push(wd);
            }
            if paired_diffs_vary_only_by_rounding(&wx_vec, &wy_vec, &wdiff) {
                return Err(StatsError::ZeroVariance {
                    context: "paired Yuen studentized bootstrap-t (insufficient remaining pairs or zero Winsorized variance)",
                });
            }
            let root_ssd = scaled_root_css(&wdiff).ok_or(StatsError::InvalidParameter { name: "paired_winsorized_difference", value: f64::NAN })?;
            let h_f = h as f64;
            let se = root_ssd / (h_f * (h_f - 1.0)).sqrt();
            (diff, se)
        }
    };
    if !estimate.is_finite() {
        return Err(StatsError::InvalidParameter { name: "paired_difference", value: estimate });
    }
    if !se.is_finite() || se <= 0.0 {
        return Err(StatsError::ZeroVariance {
            context: "paired Yuen studentized bootstrap-t (insufficient remaining pairs or zero Winsorized variance)",
        });
    }
    Ok((estimate, se))
}

#[cfg(test)]
mod tests {
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec, PairedTrimmedEstimand};
    use curvebook_math::ConfidenceLevel;

    use super::{yuen_paired_estimate_and_se, yuen_paired_test};
    use crate::bootstrap::bootstrap_yuen_paired_studentized_t;
    use crate::error::StatsError;

    #[test]
    fn yuen_paired_overflowing_difference_returns_typed_err_without_panic() {
        let xs = [f64::MAX, 1.0, 2.0, 3.0];
        let ys = [-f64::MAX, 0.0, 0.0, 0.0];
        let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 200, seed: 7 };

        let direct_diff = yuen_paired_estimate_and_se(&xs, &ys, 0.0, PairedTrimmedEstimand::WithinPairDifferences)
            .expect_err("direct yuen_paired_estimate_and_se must reject overflowing difference");
        assert!(
            matches!(direct_diff, StatsError::InvalidParameter { name: "paired_difference", value } if !value.is_finite()),
            "expected InvalidParameter(paired_difference), got {direct_diff:?}"
        );

        let direct_marg = yuen_paired_estimate_and_se(&xs, &ys, 0.0, PairedTrimmedEstimand::MarginalTrimmedMeans)
            .expect_err("direct yuen_paired_estimate_and_se must reject overflowing winsorized difference");
        assert!(
            matches!(direct_marg, StatsError::InvalidParameter { name: "paired_winsorized_difference", value } if !value.is_finite()),
            "expected InvalidParameter(paired_winsorized_difference), got {direct_marg:?}"
        );

        let test_diff = yuen_paired_test(
            &xs,
            &ys,
            0.0,
            PairedTrimmedEstimand::WithinPairDifferences,
            AlternativeHypothesis::TwoSided,
            ConfidenceLevel::DEFAULT_95,
        )
        .expect_err("yuen_paired_test must reject overflowing difference");
        assert!(
            matches!(test_diff, StatsError::InvalidParameter { name: "paired_difference", value } if !value.is_finite()),
            "expected InvalidParameter(paired_difference), got {test_diff:?}"
        );

        let err_diff =
            bootstrap_yuen_paired_studentized_t(&xs, &ys, 0.0, PairedTrimmedEstimand::WithinPairDifferences, ConfidenceLevel::DEFAULT_95, spec)
                .expect_err("overflowing within-pair difference must return typed Err");
        assert!(
            matches!(err_diff, StatsError::InvalidParameter { name: "paired_difference", value } if !value.is_finite()),
            "expected InvalidParameter(paired_difference), got {err_diff:?}"
        );

        let err_marg =
            bootstrap_yuen_paired_studentized_t(&xs, &ys, 0.0, PairedTrimmedEstimand::MarginalTrimmedMeans, ConfidenceLevel::DEFAULT_95, spec)
                .expect_err("overflowing marginal winsorized difference must return typed Err");
        assert!(
            matches!(err_marg, StatsError::InvalidParameter { name: "paired_winsorized_difference", value } if !value.is_finite()),
            "expected InvalidParameter(paired_winsorized_difference), got {err_marg:?}"
        );
    }

    #[test]
    fn yuen_paired_rejects_constant_difference_up_to_rounding() {
        let xs = [1.1, 2.1, 3.1, 4.1, 5.1];
        let ys = [1.0, 2.0, 3.0, 4.0, 5.0];
        for estimand in [PairedTrimmedEstimand::WithinPairDifferences, PairedTrimmedEstimand::MarginalTrimmedMeans] {
            assert!(matches!(
                yuen_paired_test(&xs, &ys, 0.2, estimand, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95),
                Err(StatsError::ZeroVariance { .. })
            ));
            assert!(matches!(yuen_paired_estimate_and_se(&xs, &ys, 0.2, estimand), Err(StatsError::ZeroVariance { .. })));
        }
    }
}

//! Pure summary-moment, trimmed-mean, pre-summarized pooling, and positive log-transform
//! primitives.
//!
//! # References
//!
//! - Tukey, J. W., & McLaughlin, D. H. (1963). Less vulnerable confidence and significance
//!   procedures for location based on a single sample: Trimming/Winsorization 1. *Sankhyā:
//!   The Indian Journal of Statistics, Series A*, 25(3), 331–352.
//! - Yuen, K. K. (1974). The two-sample trimmed *t* for unequal population variances.
//!   *Biometrika*, 61(1), 165–170. `doi:10.1093/biomet/61.1.165`.
//! - Wilcox, R. R. (2017). *Introduction to Robust Estimation and Hypothesis Testing* (4th ed.).
//!   Academic Press. Ch. 3, Ch. 5, Ch. 7.
//! - Chan, T. F., Golub, G. H., & LeVeque, R. J. (1983). Algorithms for computing the sample
//!   variance: Analysis and recommendations. *The American Statistician*, 37(3), 242–247.
//!   `doi:10.1080/00031305.1983.10483115`.
//! - Student (1908). The probable error of a mean. *Biometrika*, 6(1), 1–25.
//!   `doi:10.1093/biomet/6.1.1`.
//! - Bland, J. M., & Altman, D. G. (1996). Transformations, means, and confidence intervals.
//!   *BMJ*, 312(7038), 1079. `doi:10.1136/bmj.312.7038.1079`.

use curvebook_doc::SummarizedPoint;
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{chi2_isf, chi2_ppf};
use curvebook_math::sum::{NeumaierSum, SummaryMoments};
use serde::{Deserialize, Serialize};

use crate::common::{sorted_finite, t_crit_two_sided, validate_finite_slice};
use crate::error::StatsError;

/// Trimmed mean, Winsorized variance, and Tukey–McLaughlin standard error for a single sample
/// (Tukey & McLaughlin 1963; Yuen 1974; Wilcox 2017, §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrimmedMeanSummary {
    /// Trimming proportion per tail in `[0.0, 0.5)`.
    pub trim_proportion: f64,
    /// Original sample size `n`.
    pub n: usize,
    /// Number of observations trimmed from each tail: `g = floor(trim_proportion * n)`.
    pub trimmed_per_tail: usize,
    /// Remaining effective sample size after trimming both tails: `h = n - 2 * g`.
    pub effective_n: usize,
    /// Symmetric trimmed mean `(1 / h) * sum_{i = g + 1}^{n - g} x_{(i)}`.
    pub trimmed_mean: f64,
    /// Winsorized sample mean `(1 / n) * sum_{i = 1}^{n} w_i`.
    pub winsorized_mean: f64,
    /// Winsorized sum of squared deviations `SSD_w = sum_{i = 1}^{n} (w_i - x_bar_w)^2`.
    pub winsorized_ssd: f64,
    /// Winsorized sample variance `s_w^2 = SSD_w / (n - 1)` (`None` when `n < 2`).
    pub winsorized_variance: Option<f64>,
    /// Winsorized sample standard deviation `sqrt(s_w^2)` (`None` when `n < 2`).
    pub winsorized_sd: Option<f64>,
    /// Tukey & McLaughlin (1963) standard error of the trimmed mean `sqrt(SSD_w / (h * (h - 1)))` (`None` when `h < 2`).
    pub trimmed_se: Option<f64>,
    /// Two-sided Student *t* confidence interval `trimmed_mean +/- t_{1 - alpha/2, h - 1} * trimmed_se` on `df = h - 1` (`None` when `h < 2`).
    pub trimmed_mean_ci: Option<(f64, f64)>,
}

/// Validate that a two-sided trimming proportion lies in `[0.0, 0.5)` and is finite.
pub fn validate_trim_proportion(trim_proportion: f64) -> Result<(), StatsError> {
    if !trim_proportion.is_finite() || !(0.0..0.5).contains(&trim_proportion) {
        return Err(StatsError::InvalidParameter { name: "trim_proportion", value: trim_proportion });
    }
    Ok(())
}

/// Compute the count `g = floor(trim_proportion * n)` trimmed from each tail, bounded so `2 * g < n`.
#[must_use]
pub fn trimmed_count_per_tail(n: usize, trim_proportion: f64) -> usize {
    if n == 0 || trim_proportion <= 0.0 {
        return 0;
    }
    let raw = (trim_proportion * (n as f64)).floor();
    let max_g = (n - 1) / 2;
    if !raw.is_finite() || raw <= 0.0 { 0 } else { (raw as usize).min(max_g) }
}

/// Compute the symmetric trimmed mean, Winsorized variance, and Tukey & McLaughlin (1963)
/// standard error and confidence interval from a finite slice.
///
/// # References
/// - Tukey, J. W., & McLaughlin, D. H. (1963). *Sankhyā Series A*, 25(3), 331–352.
/// - Yuen, K. K. (1974). *Biometrika*, 61(1), 165–170.
/// - Wilcox, R. R. (2017). *Introduction to Robust Estimation and Hypothesis Testing* (4th ed.), §3.3.
pub fn summarize_trimmed_mean(values: &[f64], trim_proportion: f64, confidence: ConfidenceLevel) -> Result<TrimmedMeanSummary, StatsError> {
    validate_trim_proportion(trim_proportion)?;
    validate_finite_slice(values)?;
    let sorted = sorted_finite(values);
    summarize_trimmed_mean_sorted(&sorted, trim_proportion, confidence)
}

/// Compute [`TrimmedMeanSummary`] from an already-sorted finite slice.
pub fn summarize_trimmed_mean_sorted(sorted: &[f64], trim_proportion: f64, confidence: ConfidenceLevel) -> Result<TrimmedMeanSummary, StatsError> {
    let n = sorted.len();
    if n == 0 {
        return Err(StatsError::EmptyInput);
    }
    let g = trimmed_count_per_tail(n, trim_proportion);
    let h = n - 2 * g;
    let trimmed_slice = &sorted[g..n - g];
    let trimmed_mean = SummaryMoments::from_slice(trimmed_slice)?.mean;

    let lo = sorted[g];
    let hi = sorted[n - 1 - g];
    let span = hi - lo;
    let (winsorized_mean, winsorized_ssd, winsorized_variance, winsorized_sd, trimmed_se, trimmed_mean_ci) =
        if span <= 0.0 || curvebook_math::varies_only_by_rounding(trimmed_slice) {
            let w_var = if n >= 2 { Some(0.0) } else { None };
            let w_sd = if n >= 2 { Some(0.0) } else { None };
            let se = if h >= 2 { Some(0.0) } else { None };
            (trimmed_mean, 0.0, w_var, w_sd, se, None)
        } else {
            // Scale by `span = hi - lo` (or `half_span = 0.5 * hi - 0.5 * lo` when `hi - lo` overflows)
            // so Winsorized dispersion never underflows at ~1e-200 or overflows at ~1e308 (CB-699).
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
            } else {
                let half_lo = 0.5 * lo;
                let half_span = 0.5 * hi - half_lo;
                for (idx, &v) in sorted.iter().enumerate() {
                    if idx < g {
                        u.push(0.0);
                    } else if idx >= n - g {
                        u.push(1.0);
                    } else {
                        u.push((0.5 * v - half_lo) / half_span);
                    }
                }
            }
            let um = SummaryMoments::from_slice(&u)?;
            let css_u = um.css.max(0.0);
            let (w_mean, w_ssd, w_var, w_sd, se_opt) = if span.is_finite() {
                let w_mean = lo + span * um.mean;
                let w_ssd = css_u * span * span;
                let (w_var, w_sd) = if n >= 2 {
                    let sd_u = (css_u / ((n - 1) as f64)).sqrt();
                    let sd = span * sd_u;
                    (Some(sd * sd), Some(sd))
                } else {
                    (None, None)
                };
                let se_opt = if h >= 2 { Some(span * (css_u / ((h as f64) * ((h - 1) as f64))).sqrt()) } else { None };
                (w_mean, w_ssd, w_var, w_sd, se_opt)
            } else {
                let half_lo = 0.5 * lo;
                let half_span = 0.5 * hi - half_lo;
                let w_mean = 2.0 * (half_lo + half_span * um.mean);
                let w_ssd = (2.0 * half_span) * (2.0 * half_span) * css_u;
                let (w_var, w_sd) = if n >= 2 {
                    let sd_u = (css_u / ((n - 1) as f64)).sqrt();
                    let sd = 2.0 * (half_span * sd_u);
                    (Some(sd * sd), Some(sd))
                } else {
                    (None, None)
                };
                let se_opt = if h >= 2 { Some(2.0 * (half_span * (css_u / ((h as f64) * ((h - 1) as f64))).sqrt())) } else { None };
                (w_mean, w_ssd, w_var, w_sd, se_opt)
            };
            let (se, ci) = if let Some(se_val) = se_opt {
                if se_val > 0.0 && se_val.is_finite() {
                    let t_crit = t_crit_two_sided(confidence, (h - 1) as f64)?;
                    let half = t_crit * se_val;
                    (Some(se_val), Some((trimmed_mean - half, trimmed_mean + half)))
                } else {
                    (Some(se_val), None)
                }
            } else {
                (None, None)
            };
            (w_mean, w_ssd, w_var, w_sd, se, ci)
        };

    Ok(TrimmedMeanSummary {
        trim_proportion,
        n,
        trimmed_per_tail: g,
        effective_n: h,
        trimmed_mean,
        winsorized_mean,
        winsorized_ssd,
        winsorized_variance,
        winsorized_sd,
        trimmed_se,
        trimmed_mean_ci,
    })
}

/// Exact two-sided chi-square confidence interval for population SD on `n - 1` df.
pub fn compute_sd_ci(sd: Option<f64>, n: usize, confidence: ConfidenceLevel) -> Result<Option<(f64, f64)>, StatsError> {
    if n < 2 {
        return Ok(None);
    }
    compute_sd_ci_df(sd, (n - 1) as f64, confidence)
}

/// Exact two-sided chi-square confidence interval for population SD on arbitrary `df >= 1`.
pub fn compute_sd_ci_df(sd: Option<f64>, df: f64, confidence: ConfidenceLevel) -> Result<Option<(f64, f64)>, StatsError> {
    if !df.is_finite() || df < 1.0 {
        return Ok(None);
    }
    let Some(s) = sd else {
        return Ok(None);
    };
    if !s.is_finite() || s <= 0.0 {
        return Ok(None);
    }
    let half_alpha = 0.5 * confidence.alpha();
    let upper_chi2 = chi2_isf(half_alpha, df)?;
    let lower_chi2 = chi2_ppf(half_alpha, df)?;
    if upper_chi2 > 0.0 && lower_chi2 > 0.0 { Ok(Some((s * (df / upper_chi2).sqrt(), s * (df / lower_chi2).sqrt()))) } else { Ok(None) }
}

/// Pool pre-summarized `(Mean, SD, N)` points into exact combined `(total_n, mean, sd, sem, ci)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PooledSummaryResult {
    /// Column or dataset title label.
    pub label: String,
    /// Number of input summarized rows (`points`) pooled together.
    pub point_count: usize,
    /// Exact grand replicate count $\sum_i n_i$ reconstructed across all summarized rows.
    pub total_n: f64,
    /// Pooled weighted grand mean $\sum_i n_i \bar{x}_i / \sum_i n_i$.
    pub mean: f64,
    /// Exact pooled sample SD combining within-point (`(n_i - 1) SD_i^2`) and between-point (`n_i (mean_i - grand)^2`) sums of squares (`None` when `total_n <= 1.0`).
    pub sd: Option<f64>,
    /// Two-sided chi-square confidence interval for population SD on `total_n - 1` df at configured `ConfidenceLevel` (`None` when `total_n <= 1.0` or zero variance).
    #[serde(default)]
    pub sd_ci: Option<(f64, f64)>,
    /// Standard error of the pooled mean `sd / sqrt(total_n)` (`None` when `total_n <= 1.0`).
    pub sem: Option<f64>,
    /// Two-sided Student *t* confidence interval on `total_n - 1` df (`None` when `total_n <= 1.0`).
    pub mean_ci: Option<(f64, f64)>,
}

/// Reconstruct pooled descriptive moments from pre-summarized points (`MeanSdN`, `MeanSemN`, `MeanCvN`).
pub fn summarize_pre_summarized_points(
    label: impl Into<String>,
    points: &[SummarizedPoint],
    confidence: ConfidenceLevel,
) -> Result<PooledSummaryResult, StatsError> {
    if points.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let mut total_n_acc = NeumaierSum::new();
    let mut weighted_sum_acc = NeumaierSum::new();
    let mut max_abs_mean = 0.0_f64;
    for pt in points {
        total_n_acc.add(pt.n);
        weighted_sum_acc.add(pt.n * pt.mean);
        max_abs_mean = max_abs_mean.max(pt.mean.abs());
    }
    let total_n = total_n_acc.total();
    if total_n <= 0.0 {
        return Err(StatsError::EmptyInput);
    }
    let weighted_total = weighted_sum_acc.total();
    let grand_mean = if weighted_total.is_finite() {
        weighted_total / total_n
    } else if max_abs_mean > 0.0 && max_abs_mean.is_finite() {
        let mut scaled_sum_acc = NeumaierSum::new();
        for pt in points {
            scaled_sum_acc.add(pt.n * (pt.mean / max_abs_mean));
        }
        max_abs_mean * (scaled_sum_acc.total() / total_n)
    } else {
        weighted_total / total_n
    };
    if !grand_mean.is_finite() {
        return Err(StatsError::InvalidParameter { name: "mean", value: grand_mean });
    }
    let (sd, sd_ci, sem, mean_ci) = if total_n > 1.0 {
        let all_within_zero = points.iter().all(|pt| pt.df_within <= 0.0 || pt.sd == 0.0);
        let means: Vec<f64> = points.iter().map(|pt| pt.mean).collect();
        let (s, se) = if all_within_zero && curvebook_math::varies_only_by_rounding(&means) {
            (0.0, 0.0)
        } else {
            let mut scale = 0.0_f64;
            let mut dev_overflow = false;
            for pt in points {
                if pt.df_within > 0.0 {
                    scale = scale.max(pt.sd.abs());
                }
                let dev = (pt.mean - grand_mean).abs();
                if dev.is_finite() {
                    scale = scale.max(dev);
                } else {
                    dev_overflow = true;
                }
            }
            if dev_overflow {
                scale = scale.max(max_abs_mean);
            }
            if scale == 0.0 {
                (0.0, 0.0)
            } else {
                let mut ss_within_scaled = NeumaierSum::new();
                let mut ss_between_scaled = NeumaierSum::new();
                for pt in points {
                    if pt.df_within > 0.0 && pt.sd > 0.0 {
                        let rs = pt.sd / scale;
                        ss_within_scaled.add(pt.df_within * rs * rs);
                    }
                    let d = if dev_overflow { pt.mean / scale - grand_mean / scale } else { (pt.mean - grand_mean) / scale };
                    ss_between_scaled.add(pt.n * d * d);
                }
                let ss_total_scaled = (ss_within_scaled.total() + ss_between_scaled.total()).max(0.0);
                let var_scaled = ss_total_scaled / (total_n - 1.0);
                (scale * var_scaled.sqrt(), scale * (var_scaled / total_n).sqrt())
            }
        };
        let s_ci = compute_sd_ci_df(Some(s), total_n - 1.0, confidence)?;
        let m_ci = if se > 0.0 && se.is_finite() {
            let t_crit = t_crit_two_sided(confidence, total_n - 1.0)?;
            Some((grand_mean - t_crit * se, grand_mean + t_crit * se))
        } else {
            None
        };
        (Some(s), s_ci, Some(se), m_ci)
    } else {
        (None, None, None, None)
    };
    Ok(PooledSummaryResult { label: label.into(), point_count: points.len(), total_n, mean: grand_mean, sd, sd_ci, sem, mean_ci })
}

/// Validate that every entry in `values` is finite and strictly positive (`> 0.0`), returning
/// the natural-logarithm transformed vector `ln(y_i)` (Bland & Altman 1996).
pub fn validate_and_ln_transform(values: &[f64], param_name: &'static str) -> Result<Vec<f64>, StatsError> {
    validate_finite_slice(values)?;
    if let Some(&bad) = values.iter().find(|&&v| v <= 0.0) {
        return Err(StatsError::InvalidParameter { name: param_name, value: bad });
    }
    Ok(values.iter().map(|v| v.ln()).collect())
}

#[cfg(test)]
mod tests {
    use curvebook_doc::SummarizedPoint;
    use curvebook_math::ConfidenceLevel;

    use super::{summarize_pre_summarized_points, summarize_trimmed_mean, validate_and_ln_transform, validate_trim_proportion};
    use crate::error::StatsError;

    #[test]
    fn summary_primitives_match_closed_form_identities() {
        // oracle: analytical trimmed mean & pooled ANOVA sum-of-squares decomposition
        assert!(validate_trim_proportion(0.2).is_ok());
        assert!(matches!(validate_trim_proportion(0.5), Err(StatsError::InvalidParameter { name: "trim_proportion", .. })));

        let sample = [1.0, 2.0, 3.0, 4.0, 100.0];
        let tm = summarize_trimmed_mean(&sample, 0.2, ConfidenceLevel::DEFAULT_95).expect("valid 20% trim");
        assert_eq!(tm.trimmed_per_tail, 1);
        assert_eq!(tm.effective_n, 3);
        assert!((tm.trimmed_mean - 3.0).abs() < 1e-12);

        let pts = [
            SummarizedPoint { mean: 2.0, sd: 1.0, n: 3.0, ss_within: 2.0, df_within: 2.0 },
            SummarizedPoint { mean: 4.0, sd: 1.0, n: 3.0, ss_within: 2.0, df_within: 2.0 },
        ];
        let pooled = summarize_pre_summarized_points("Pooled", &pts, ConfidenceLevel::DEFAULT_95).expect("valid pooled");
        assert!((pooled.mean - 3.0).abs() < 1e-12);
        assert!((pooled.sd.expect("sd") - (10.0_f64 / 5.0).sqrt()).abs() < 1e-12);

        let logs = validate_and_ln_transform(&[1.0, std::f64::consts::E], "x").expect("positive");
        assert!(logs[0].abs() < 1e-12 && (logs[1] - 1.0).abs() < 1e-12);
        assert!(matches!(validate_and_ln_transform(&[1.0, 0.0], "x"), Err(StatsError::InvalidParameter { name: "x", .. })));
    }

    #[test]
    fn summarize_pre_summarized_points_is_scale_invariant_at_extreme_scales() {
        // oracle: exact scale covariance of pooled mean, SD, SEM, and CI under x -> k * x
        let base_pts = [
            SummarizedPoint { mean: 2.0, sd: 1.0, n: 3.0, ss_within: 2.0, df_within: 2.0 },
            SummarizedPoint { mean: 4.0, sd: 1.5, n: 5.0, ss_within: 9.0, df_within: 4.0 },
        ];
        let base = summarize_pre_summarized_points("Base", &base_pts, ConfidenceLevel::DEFAULT_95).expect("base");
        let base_sd = base.sd.expect("base sd");
        let base_sem = base.sem.expect("base sem");
        let base_ci = base.mean_ci.expect("base mean_ci");

        for scale in [1e-200_f64, 1e200_f64] {
            let pts = [
                SummarizedPoint { mean: 2.0 * scale, sd: 1.0 * scale, n: 3.0, ss_within: 0.0, df_within: 2.0 },
                SummarizedPoint { mean: 4.0 * scale, sd: 1.5 * scale, n: 5.0, ss_within: 0.0, df_within: 4.0 },
            ];
            let got = summarize_pre_summarized_points("Scaled", &pts, ConfidenceLevel::DEFAULT_95).expect("scaled");
            let got_sd = got.sd.expect("scaled sd");
            let got_sem = got.sem.expect("scaled sem");
            let got_ci = got.mean_ci.expect("scaled mean_ci");
            assert!(got.mean.is_finite() && got_sd.is_finite() && got_sem.is_finite());
            assert!((got.mean / scale - base.mean).abs() <= 1e-12);
            assert!((got_sd / scale - base_sd).abs() <= 1e-12 * base_sd);
            assert!((got_sem / scale - base_sem).abs() <= 1e-12 * base_sem);
            assert!((got_ci.0 / scale - base_ci.0).abs() <= 1e-12 * base_ci.0.abs().max(1.0));
            assert!((got_ci.1 / scale - base_ci.1).abs() <= 1e-12 * base_ci.1.abs().max(1.0));
            assert!(got.sd_ci.is_some());
        }
    }

    #[test]
    fn constant_samples_omit_zero_width_trimmed_and_pooled_mean_cis() {
        let mut ulp_const = vec![0.3; 5];
        ulp_const.extend(std::iter::repeat_n(0.1_f64 + 0.2_f64, 5));
        let tm = summarize_trimmed_mean(&ulp_const, 0.2, ConfidenceLevel::DEFAULT_95).expect("ulp constant trimmed");
        assert_eq!(tm.trimmed_mean_ci, None);

        let pts = [
            SummarizedPoint { mean: 5.0, sd: 0.0, n: 4.0, ss_within: 0.0, df_within: 3.0 },
            SummarizedPoint { mean: 5.0, sd: 0.0, n: 4.0, ss_within: 0.0, df_within: 3.0 },
        ];
        let pooled = summarize_pre_summarized_points("Const", &pts, ConfidenceLevel::DEFAULT_95).expect("constant pooled");
        assert_eq!(pooled.sd, Some(0.0));
        assert_eq!(pooled.sem, Some(0.0));
        assert_eq!(pooled.mean_ci, None);
        assert_eq!(pooled.sd_ci, None);

        // Non-dyadic identical means with unequal n (0.7 * 3 + 0.7 * 5 + 0.7 * 7 rounds grand_mean by 1 ULP)
        // and 1-ULP separated means (0.3 vs 0.1+0.2) must both yield zero SD/SEM and no CI.
        let pts_07 = [
            SummarizedPoint { mean: 0.7, sd: 0.0, n: 3.0, ss_within: 0.0, df_within: 2.0 },
            SummarizedPoint { mean: 0.7, sd: 0.0, n: 5.0, ss_within: 0.0, df_within: 4.0 },
            SummarizedPoint { mean: 0.7, sd: 0.0, n: 7.0, ss_within: 0.0, df_within: 6.0 },
        ];
        let pooled_07 = summarize_pre_summarized_points("Const07", &pts_07, ConfidenceLevel::DEFAULT_95).expect("const 0.7 pooled");
        assert_eq!(pooled_07.sd, Some(0.0));
        assert_eq!(pooled_07.sem, Some(0.0));
        assert_eq!(pooled_07.mean_ci, None);
        assert_eq!(pooled_07.sd_ci, None);

        let pts_ulp = [
            SummarizedPoint { mean: 0.3, sd: 0.0, n: 3.0, ss_within: 0.0, df_within: 2.0 },
            SummarizedPoint { mean: 0.1_f64 + 0.2_f64, sd: 0.0, n: 5.0, ss_within: 0.0, df_within: 4.0 },
        ];
        let pooled_ulp = summarize_pre_summarized_points("Ulp", &pts_ulp, ConfidenceLevel::DEFAULT_95).expect("ulp pooled");
        assert_eq!(pooled_ulp.sd, Some(0.0));
        assert_eq!(pooled_ulp.sem, Some(0.0));
        assert_eq!(pooled_ulp.mean_ci, None);
        assert_eq!(pooled_ulp.sd_ci, None);
    }
}

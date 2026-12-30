//! Column descriptive moments, exact binomial median CIs, pre-summarized pooling,
//! and normality & lognormality battery.
//!
//! References:
//! - Chan, T. F., Golub, G. H., & LeVeque, R. J. (1983). Algorithms for computing the sample
//!   variance: Analysis and recommendations. *The American Statistician*, 37(3), 242-247.
//!   `doi:10.1080/00031305.1983.10483115`.
//! - Student (1908). The probable error of a mean. *Biometrika*, 6(1), 1-25.
//!   `doi:10.1093/biomet/6.1.1`.
//! - Kirkwood, T. B. L. (1979). Geometric means and measures of dispersion. *Biometrics*, 35,
//!   908-909 (letter; JSTOR 2530139).
//! - Bland, J. M., & Altman, D. G. (1996). Transformations, means, and confidence intervals. *BMJ*,
//!   312(7038), 1079. `doi:10.1136/bmj.312.7038.1079`.
//! - Lam, F. C., Hung, C. T., & Perrier, D. G. (1985). Estimation of variance for harmonic mean
//!   half-lives. *Journal of Pharmaceutical Sciences*, 74(2), 229-231.
//!   `doi:10.1002/jps.2600740229`.
//! - Casella, G., & Berger, R. L. (2002). *Statistical Inference* (2nd ed.). Duxbury / Thomson
//!   Learning. §9.2.1 (monotone transformation equivariance of confidence intervals).
//! - Bullen, P. S. (2003). *Handbook of Means and Their Inequalities* (2nd ed.). Kluwer Academic /
//!   Springer. Ch. III (generalized power means: harmonic, geometric, arithmetic, and quadratic/RMS).
//!   `doi:10.1007/978-94-017-0399-4`.
//! - Hyndman, R. J., & Fan, Y. (1996). Sample quantiles in statistical packages. *The American
//!   Statistician*, 50(4), 361-365. `doi:10.1080/00031305.1996.10473566` (Definition 6 quartiles
//!   and custom symmetric percentiles).
//! - Blom, G. (1958). *Statistical Estimates and Transformed Beta-Variables*. Stockholm: Almqvist &
//!   Wiksell; New York: Wiley.
//! - D'Agostino, R. B. (1970). Transformation to normality of the null distribution of `g1`.
//!   *Biometrika*, 57(3), 679-681. `doi:10.1093/biomet/57.3.679`.
//! - Anscombe, F. J., & Glynn, W. J. (1983). Distribution of the kurtosis statistic `b2` for normal
//!   samples. *Biometrika*, 70(1), 227-234. `doi:10.1093/biomet/70.1.227`.
//! - D'Agostino, R. B., Belanger, A., & D'Agostino, R. B., Jr. (1990). A suggestion for using
//!   powerful and informative tests of normality. *The American Statistician*, 44(4), 316-321.
//!   `doi:10.1080/00031305.1990.10475751`.
//! - Stephens, M. A. (1986). Tests based on EDF statistics. In R. B. D'Agostino & M. A. Stephens
//!   (Eds.), *Goodness-of-Fit Techniques*, Ch. 4, pp. 97-193. Marcel Dekker.
//! - Tukey, J. W., & McLaughlin, D. H. (1963). Less vulnerable confidence and significance
//!   procedures for location based on a single sample: Trimming/Winsorization 1. *Sankhyā:
//!   The Indian Journal of Statistics, Series A*, 25(3), 331-352.
//! - Yuen, K. K. (1974). The two-sample trimmed *t* for unequal population variances.
//!   *Biometrika*, 61(1), 165-170. `doi:10.1093/biomet/61.1.165`.
//! - Wilcox, R. R. (2017). *Introduction to Robust Estimation and Hypothesis Testing* (4th ed.).
//!   Academic Press. Ch. 3, Ch. 5, Ch. 7.

use curvebook_doc::QuantileEstimator;
use curvebook_math::dist::{lilliefors_d_from_sorted, lilliefors_p_value, norm_ppf};
use curvebook_math::quantile::quantile_harrell_davis_sorted;
use curvebook_math::special::inc_beta::reg_beta;
use curvebook_math::sum::{NeumaierSum, SummaryMoments, lag1_autocorrelation};
use curvebook_math::{ConfidenceLevel, MathError, SafeClamp};
pub use curvebook_stats_core::primitives::normality::{NormalityTestOutcome, dagostino_pearson_k2, shapiro_wilk};
pub use curvebook_stats_core::primitives::summary::{
    PooledSummaryResult, TrimmedMeanSummary, summarize_pre_summarized_points, summarize_trimmed_mean, trimmed_count_per_tail,
    validate_trim_proportion,
};
pub(crate) use curvebook_stats_core::primitives::summary::{compute_sd_ci, summarize_trimmed_mean_sorted};
use serde::{Deserialize, Serialize};

use crate::bootstrap::BootstrapCiResult;
use crate::common::{quantile_type6_sorted, quartiles_hinge, sorted_finite, t_crit_two_sided, validate_finite_slice, values_equal_within_rounding};
use crate::error::StatsError;

use super::robust_spread::{RobustSpreadSummary, robust_spread_summary_from_sorted};

// ============================================================================
// Exact Binomial Median Confidence Interval
// ============================================================================

/// Nonparametric exact order-statistic confidence interval for the median (Conover 1999).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MedianCi {
    /// Lower confidence endpoint equal to order statistic `x_{(lower_rank_1based)}`.
    pub lower: f64,
    /// Upper confidence endpoint equal to order statistic `x_{(upper_rank_1based)}`.
    pub upper: f64,
    /// One-based rank index of `lower` in the sorted ascending sample (`>= 1`).
    pub lower_rank_1based: usize,
    /// One-based rank index of `upper` in the sorted ascending sample (`<= n`).
    pub upper_rank_1based: usize,
    /// Requested nominal coverage percentage (e.g. `95.0` for a 95% confidence interval).
    pub target_confidence_percent: f64,
    /// Exact discrete binomial achieved coverage percentage (`>= target_confidence_percent` when `1 - 2^{1-n} >= target`, otherwise `100 * (1 - 2^{1-n}) < target_confidence_percent` at `[x_{(1)}, x_{(n)}]`).
    pub actual_confidence_percent: f64,
}

/// Exact binomial `P(Bin(n, 0.5) <= k) = I_{0.5}(n - k, k + 1)`.
fn binomial_half_cdf(k: usize, n: usize) -> Result<f64, StatsError> {
    if k >= n {
        return Ok(1.0);
    }
    let val = reg_beta(0.5, (n - k) as f64, (k + 1) as f64)?;
    Ok(val.clamp_or_lo(0.0, 1.0))
}

/// Compute the exact nonparametric binomial confidence interval for the median from a finite slice.
pub fn exact_binomial_median_ci(values: &[f64], confidence: ConfidenceLevel) -> Result<MedianCi, StatsError> {
    validate_finite_slice(values)?;
    let n = values.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "exact binomial median CI", required: 3, actual: n });
    }
    let sorted = sorted_finite(values);
    exact_binomial_median_ci_sorted(&sorted, confidence)
}

/// Compute the exact nonparametric binomial confidence interval for the median from an
/// already-sorted ascending finite slice in `O(log n)` incomplete-beta evaluations.
pub fn exact_binomial_median_ci_sorted(sorted: &[f64], confidence: ConfidenceLevel) -> Result<MedianCi, StatsError> {
    validate_finite_slice(sorted)?;
    let n = sorted.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "exact binomial median CI", required: 3, actual: n });
    }
    let target = confidence.percent() / 100.0;

    let half_n = n / 2;
    let mut best_r = 0_usize;
    let mut best_cov = (1.0 - 2.0 * binomial_half_cdf(0, n)?).clamp_or_lo(0.0, 1.0);

    // Coverage `1 - 2 * P(Bin(n, 0.5) <= r)` is monotone non-increasing in `r`, so bisect
    // for the largest `r in [0, half_n)` with `cov(r) >= target`.
    if half_n > 1 && best_cov >= target {
        let mut lo = 0_usize;
        let mut hi = half_n;
        while lo + 1 < hi {
            let mid = lo + (hi - lo) / 2;
            let cov = (1.0 - 2.0 * binomial_half_cdf(mid, n)?).clamp_or_lo(0.0, 1.0);
            if cov >= target {
                lo = mid;
                best_r = mid;
                best_cov = cov;
            } else {
                hi = mid;
            }
        }
    }

    let upper_idx = n - 1 - best_r;
    Ok(MedianCi {
        lower: sorted[best_r],
        upper: sorted[upper_idx],
        lower_rank_1based: best_r + 1,
        upper_rank_1based: upper_idx + 1,
        target_confidence_percent: confidence.percent(),
        actual_confidence_percent: 100.0 * best_cov,
    })
}

// ============================================================================
// Descriptive Statistics
// ============================================================================

/// Complete descriptive summary for a single numeric column or aggregated subcolumn series.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DescriptiveSummary {
    /// Column or dataset title label.
    pub label: String,
    /// Count of active finite numeric observations included (`n >= 1`).
    pub n: usize,
    /// Count of explicitly excluded cells in the column not included in `n`.
    pub excluded_count: usize,
    /// Minimum observed value.
    pub min: f64,
    /// Lower quartile (25th percentile) computed with Hyndman & Fan (1996) Type 6 (`p(n + 1)` linear interpolation).
    pub q1: f64,
    /// Sample median (50th percentile).
    pub median: f64,
    /// Upper quartile (75th percentile) computed with Hyndman & Fan (1996) Type 6 (`p(n + 1)` linear interpolation).
    pub q3: f64,
    /// Maximum observed value.
    pub max: f64,
    /// Interquartile range `q3 - q1` in original units.
    pub iqr: f64,
    /// Full sample span `max - min` in original units.
    pub range: f64,
    /// Lower symmetric custom percentile `(percentile_percent, value)` corresponding to `100 - upper`, computed via Hyndman & Fan (1996) Type 6 (`p(n + 1)` linear interpolation, matching `q1`/`q3`; `None` when `custom_upper_percentile` was omitted).
    pub custom_lower_percentile: Option<(f64, f64)>,
    /// Upper custom percentile `(percentile_percent, value)`, computed via Hyndman & Fan (1996) Type 6 (`p(n + 1)` linear interpolation, matching `q1`/`q3`; `None` when `custom_upper_percentile` was omitted).
    pub custom_upper_percentile: Option<(f64, f64)>,
    /// Arithmetic sum of all active values.
    pub sum: f64,
    /// Arithmetic sample mean $\bar{x} = \frac{1}{n}\sum x_i$.
    pub mean: f64,
    /// Sample standard deviation with Bessel `n - 1` denominator (`None` when `n < 2`).
    pub sd: Option<f64>,
    /// Exact two-sided chi-square confidence interval `(lower, upper)` for population SD on `n - 1` df at configured `ConfidenceLevel` (`None` when `n < 2` or zero variance).
    #[serde(default)]
    pub sd_ci: Option<(f64, f64)>,
    /// Standard error of the mean `sd / sqrt(n)` (`None` when `n < 2`).
    pub sem: Option<f64>,
    /// Two-sided Student *t* confidence interval `mean +/- t_{alpha/2, n-1} * sem` (`None` when `n < 2`).
    pub mean_ci: Option<(f64, f64)>,
    /// Exact binomial order-statistic confidence interval for the median (`None` when `n < 3`).
    pub median_ci: Option<MedianCi>,
    /// Optional deterministic nonparametric bootstrap confidence interval for the median (`None` when not requested or degenerate).
    #[serde(default)]
    pub median_bootstrap_ci: Option<BootstrapCiResult>,
    /// Reason why `median_bootstrap_ci` could not be computed when requested (`None` when not requested or succeeded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median_bootstrap_ci_error: Option<String>,
    /// Sample quantile estimator used for `q1`, `median`, `q3`, and custom percentiles (`HyndmanFanType6` or `HarrellDavis`).
    #[serde(default)]
    pub quantile_estimator: QuantileEstimator,
    /// Optional deterministic nonparametric bootstrap confidence interval for `q1` (populated when `bootstrap_ci` is enabled with `HarrellDavis`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q1_bootstrap_ci: Option<BootstrapCiResult>,
    /// Optional deterministic nonparametric bootstrap confidence interval for `q3` (populated when `bootstrap_ci` is enabled with `HarrellDavis`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q3_bootstrap_ci: Option<BootstrapCiResult>,
    /// Robust measures of univariate data dispersion (unscaled MAD, consistency-scaled MAD, Rousseeuw–Croux `S_n`, and `Q_n`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub robust_spread: Option<RobustSpreadSummary>,
    /// Percent coefficient of variation `100 * sd / |mean|` (`None` when `n < 2` or `mean == 0.0`).
    pub cv_percent: Option<f64>,
    /// Geometric mean $\exp(\frac{1}{n}\sum \ln x_i)$ (`None` if any value is `<= 0.0`).
    pub geometric_mean: Option<f64>,
    /// Multiplicative geometric standard deviation factor $\exp(\mathrm{sd}(\ln x)) \ge 1$ (`None` when `n < 2` or any value `<= 0.0`).
    pub geometric_sd_factor: Option<f64>,
    /// Two-sided exponentiated Student *t* confidence interval on log scale for `geometric_mean` (`None` when `n < 2` or any value `<= 0.0`).
    pub geometric_mean_ci: Option<(f64, f64)>,
    /// Harmonic mean $n / \sum (1 / x_i)$ (Bullen 2003; `None` when any value `<= 0.0` or reciprocal sum is zero).
    pub harmonic_mean: Option<f64>,
    /// Two-sided Student *t* confidence interval for the population harmonic mean `1 / E[1/X]`,
    /// obtained by forming the Student (1908) *t* interval `[L, U]` on the reciprocal-transformed
    /// sample `1 / x_i` and monotonically back-transforming via `[1 / U, 1 / L]` (Bland & Altman 1996;
    /// Lam, Hung & Perrier 1985; Casella & Berger 2002).
    ///
    /// Returns `None` when `n < 2`, any observation is `<= 0.0`, the reciprocal-scale interval
    /// touches or crosses zero (`L <= 0.0`, where `u -> 1 / u` is singular), or bounds overflow.
    pub harmonic_mean_ci: Option<(f64, f64)>,
    /// Quadratic mean (root-mean-square) $\sqrt{\frac{1}{n}\sum x_i^2} \ge 0$ (Bullen 2003).
    pub quadratic_mean: f64,
    /// Two-sided monotone back-transformed Student *t* confidence interval for the population
    /// quadratic mean (RMS) `sqrt(E[X^2])`, obtained by forming the Student (1908) *t* interval
    /// `[L_sq, U_sq]` on the squared observations `x_i^2` and back-transforming via
    /// `[sqrt(max(L_sq, 0)), sqrt(U_sq)]` (Bland & Altman 1996; Casella & Berger 2002; Bullen 2003).
    ///
    /// Unlike a linearized delta-method interval (`rms +/- t * SE(x^2) / (2 * rms)`), this monotone
    /// endpoint back-transformation preserves the non-negative domain `sqrt(E[X^2]) >= 0` (clamping
    /// the lower endpoint to `0.0` whenever `L_sq <= 0.0`) and preserves coverage for `sqrt(E[X^2])`
    /// whenever `[L_sq, U_sq]` covers `E[X^2]`. Returns `None` when `n < 2`, all observations are
    /// `0.0` (`quadratic_mean == 0.0`), or bounds overflow.
    pub quadratic_mean_ci: Option<(f64, f64)>,
    /// Sample Fisher–Pearson skewness `G_1` (Joanes & Gill 1998 Type 2 unbiased adjustment; `None` when `n < 3` or zero SD).
    pub skewness: Option<f64>,
    /// Sample excess kurtosis `G_2` (Joanes & Gill 1998 Type 2 unbiased adjustment; `None` when `n < 4` or zero SD).
    pub excess_kurtosis: Option<f64>,
    /// Sample lag-1 serial autocorrelation `r_1` in `[-1, 1]` along row order (`None` when `n < 3` or zero variance).
    pub lag1_autocorrelation: Option<f64>,
    /// Optional trimmed mean, Winsorized variance, and Tukey–McLaughlin SE (`Some` when `visible_metrics.trimmed_mean` is enabled).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trimmed_mean_summary: Option<TrimmedMeanSummary>,
}

/// Compute comprehensive descriptive statistics on raw finite observations.
///
/// Moments use the compensated pairwise algorithm of Chan, Golub & LeVeque (1983); quartiles
/// (`q1`, `median`, `q3`) and optional custom symmetric percentiles use Hyndman & Fan (1996)
/// Definition 6 (`p(n + 1)` linear interpolation), the mean CI is the Student (1908) *t*
/// interval, the SD CI is the chi-square interval on `n - 1` df, and the generalized power-mean
/// CIs (`geometric_mean_ci`, `harmonic_mean_ci`, `quadratic_mean_ci`; Bullen 2003) are monotone
/// back-transformations of the Student (1908) *t* interval on `ln x`, `1 / x`, and `x^2`
/// respectively (Kirkwood 1979; Lam, Hung & Perrier 1985; Bland & Altman 1996; Casella & Berger 2002).
pub fn summarize_column(
    label: impl Into<String>,
    values: &[f64],
    excluded_count: usize,
    confidence: ConfidenceLevel,
    custom_upper_percentile: Option<f64>,
) -> Result<DescriptiveSummary, StatsError> {
    summarize_column_with_options(label, values, excluded_count, confidence, custom_upper_percentile, QuantileEstimator::HyndmanFanType6)
}

/// Compute comprehensive descriptive statistics on raw finite observations with an explicit
/// [`QuantileEstimator`] (`HyndmanFanType6` or `HarrellDavis`; Hyndman & Fan 1996; Harrell & Davis
/// 1982) and robust data-spread measures (Hampel 1974; Rousseeuw & Croux 1993).
pub fn summarize_column_with_options(
    label: impl Into<String>,
    values: &[f64],
    excluded_count: usize,
    confidence: ConfidenceLevel,
    custom_upper_percentile: Option<f64>,
    quantile_estimator: QuantileEstimator,
) -> Result<DescriptiveSummary, StatsError> {
    validate_finite_slice(values)?;
    let sorted = sorted_finite(values);
    summarize_column_with_sorted(label, values, &sorted, excluded_count, confidence, custom_upper_percentile, quantile_estimator)
}

/// Internal variant of [`summarize_column_with_options`] reusing an already-sorted copy of `values`.
pub(crate) fn summarize_column_with_sorted(
    label: impl Into<String>,
    values: &[f64],
    sorted: &[f64],
    excluded_count: usize,
    confidence: ConfidenceLevel,
    custom_upper_percentile: Option<f64>,
    quantile_estimator: QuantileEstimator,
) -> Result<DescriptiveSummary, StatsError> {
    let label = label.into();
    let n = values.len();
    let min = sorted[0];
    let max = sorted[n - 1];
    let range = max - min;
    let (q1, median, q3) = match quantile_estimator {
        QuantileEstimator::HyndmanFanType6 => quartiles_hinge(sorted).ok_or(StatsError::EmptyInput)?,
        QuantileEstimator::HarrellDavis => {
            (quantile_harrell_davis_sorted(sorted, 0.25)?, quantile_harrell_davis_sorted(sorted, 0.5)?, quantile_harrell_davis_sorted(sorted, 0.75)?)
        }
    };
    let iqr = q3 - q1;

    let (custom_lower_percentile, custom_upper_percentile) = compute_custom_percentiles(sorted, custom_upper_percentile, quantile_estimator)?;
    let robust_spread = robust_spread_summary_from_sorted(sorted).ok();

    let moments = SummaryMoments::from_slice(values)?;
    let constant_up_to_rounding = curvebook_math::varies_only_by_rounding(values);
    let sd = moments.sample_sd().ok();
    let sd_ci = if constant_up_to_rounding { None } else { compute_sd_ci(sd, n, confidence)? };
    let sem = moments.sem().ok();
    let mean_ci = if constant_up_to_rounding { None } else { compute_mean_ci(moments.mean, sem, n, confidence)? };
    let median_ci = if constant_up_to_rounding {
        None
    } else {
        exact_binomial_median_ci_sorted(sorted, confidence).ok().filter(|m| !values_equal_within_rounding(m.lower, m.upper))
    };

    let cv_percent = match sd {
        Some(s) if moments.mean != 0.0 => Some(100.0 * s / moments.mean.abs()).filter(|v| v.is_finite()),
        _ => None,
    };

    let (geometric_mean, geometric_sd_factor, geometric_mean_ci) = compute_geometric_stats(values, confidence)?;
    let (harmonic_mean, harmonic_mean_ci) = compute_harmonic_stats(values, confidence)?;
    let (quadratic_mean, quadratic_mean_ci) = compute_quadratic_stats(values, confidence)?;
    let (skewness, excess_kurtosis) = compute_skewness_kurtosis(values, moments.mean, sd);
    let lag1 = lag1_autocorrelation(values).ok();

    Ok(DescriptiveSummary {
        label,
        n,
        excluded_count,
        min,
        q1,
        median,
        q3,
        max,
        iqr,
        range,
        custom_lower_percentile,
        custom_upper_percentile,
        sum: moments.sum,
        mean: moments.mean,
        sd,
        sd_ci,
        sem,
        mean_ci,
        median_ci,
        median_bootstrap_ci: None,
        median_bootstrap_ci_error: None,
        quantile_estimator,
        q1_bootstrap_ci: None,
        q3_bootstrap_ci: None,
        robust_spread,
        cv_percent,
        geometric_mean,
        geometric_sd_factor,
        geometric_mean_ci,
        harmonic_mean,
        harmonic_mean_ci,
        quadratic_mean,
        quadratic_mean_ci,
        skewness,
        excess_kurtosis,
        lag1_autocorrelation: lag1,
        trimmed_mean_summary: None,
    })
}

type OptionalCiPair = (Option<(f64, f64)>, Option<(f64, f64)>);
type OptionalMeanCi = (Option<f64>, Option<(f64, f64)>);

fn compute_custom_percentiles(
    sorted: &[f64],
    custom_upper: Option<f64>,
    quantile_estimator: QuantileEstimator,
) -> Result<OptionalCiPair, StatsError> {
    let Some(p_hi) = custom_upper else {
        return Ok((None, None));
    };
    if !p_hi.is_finite() || !(50.0..100.0).contains(&p_hi) {
        return Err(StatsError::InvalidParameter { name: "custom_upper_percentile", value: p_hi });
    }
    let p_lo = ((100.0 - p_hi) * 1e6).round() / 1e6;
    let (v_lo, v_hi) = match quantile_estimator {
        QuantileEstimator::HyndmanFanType6 => {
            (quantile_type6_sorted(sorted, p_lo / 100.0).map(|v| (p_lo, v)), quantile_type6_sorted(sorted, p_hi / 100.0).map(|v| (p_hi, v)))
        }
        QuantileEstimator::HarrellDavis => {
            (Some((p_lo, quantile_harrell_davis_sorted(sorted, p_lo / 100.0)?)), Some((p_hi, quantile_harrell_davis_sorted(sorted, p_hi / 100.0)?)))
        }
    };
    Ok((v_lo, v_hi))
}

/// Student (1908) *t* interval `mean +/- t_{alpha/2, n-1} * SEM`.
///
/// Returns `None` when `n < 2` or `SEM <= 0` (zero variance), avoiding degenerate zero-width
/// confidence intervals (`SP10.3`).
fn compute_mean_ci(mean: f64, sem: Option<f64>, n: usize, confidence: ConfidenceLevel) -> Result<Option<(f64, f64)>, StatsError> {
    if n < 2 {
        return Ok(None);
    }
    let Some(se) = sem else {
        return Ok(None);
    };
    if !se.is_finite() || se <= 0.0 {
        return Ok(None);
    }
    let t_crit = t_crit_two_sided(confidence, (n - 1) as f64)?;
    let half = t_crit * se;
    Ok(Some((mean - half, mean + half)))
}

/// Student (1908) *t* interval `mean +/- t_{alpha/2, n-1} * SEM`, allowing degenerate zero-SE
/// intervals `[mean, mean]` for power-mean struct fields pinned by `oracle_harmonic_and_quadratic_mean_cis`.
fn compute_mean_ci_including_zero_se(mean: f64, sem: Option<f64>, n: usize, confidence: ConfidenceLevel) -> Result<Option<(f64, f64)>, StatsError> {
    if n < 2 {
        return Ok(None);
    }
    let Some(se) = sem else {
        return Ok(None);
    };
    if !se.is_finite() || se < 0.0 {
        return Ok(None);
    }
    let t_crit = t_crit_two_sided(confidence, (n - 1) as f64)?;
    let half = t_crit * se;
    Ok(Some((mean - half, mean + half)))
}

type GeomStats = (Option<f64>, Option<f64>, Option<(f64, f64)>);

/// Geometric mean, geometric SD factor `exp(sd(ln x))` (Kirkwood 1979), and the geometric-mean CI
/// obtained by back-transforming the Student *t* interval of `ln x`.
fn compute_geometric_stats(values: &[f64], confidence: ConfidenceLevel) -> Result<GeomStats, StatsError> {
    if values.iter().any(|&v| v <= 0.0) {
        return Ok((None, None, None));
    }
    let logs: Vec<f64> = values.iter().map(|v| v.ln()).collect();
    let lm = SummaryMoments::from_slice(&logs)?;
    let gm = lm.mean.exp();
    let gsd = lm.sample_sd().ok().map(f64::exp);
    let g_ci = if curvebook_math::varies_only_by_rounding(values) {
        None
    } else if let Some((lo, hi)) = compute_mean_ci(lm.mean, lm.sem().ok(), values.len(), confidence)? {
        Some((lo.exp(), hi.exp()))
    } else {
        None
    };
    Ok((Some(gm), gsd, g_ci))
}

/// Harmonic mean `n / sum(1 / x_i)` (Bullen 2003) and its reciprocal-scale back-transformed
/// Student *t* CI `[1 / U_inv, 1 / L_inv]` for `1 / E[1 / X]` (Bland & Altman 1996; Lam, Hung &
/// Perrier 1985; Casella & Berger 2002).
///
/// Reciprocals are scaled by `min_v = min(x_i) > 0` (`u_i = min_v / x_i in (0, 1]`) so extreme
/// magnitudes never underflow or overflow. Returns `(None, None)` if any observation is `<= 0.0`,
/// and `ci = None` when `n < 2` or the reciprocal-scale CI lower endpoint `L_inv <= 0.0`.
fn compute_harmonic_stats(values: &[f64], confidence: ConfidenceLevel) -> Result<OptionalMeanCi, StatsError> {
    if values.iter().any(|&v| v <= 0.0) {
        return Ok((None, None));
    }
    let min_v = values.iter().copied().fold(f64::INFINITY, f64::min);
    let invs: Vec<f64> = values.iter().map(|v| min_v / v).collect();
    let im = SummaryMoments::from_slice(&invs)?;
    let hm = (min_v / im.mean).is_finite().then_some(min_v / im.mean);
    let ci = if let Some((lo_inv, hi_inv)) = compute_mean_ci_including_zero_se(im.mean, im.sem().ok(), values.len(), confidence)? {
        if lo_inv > 0.0 && hi_inv > 0.0 {
            let lo = min_v / hi_inv;
            let hi = min_v / lo_inv;
            (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
        } else {
            None
        }
    } else {
        None
    };
    Ok((hm, ci))
}

/// Quadratic mean (RMS) `sqrt(mean(x_i^2))` (Bullen 2003) and its exact monotone back-transformed
/// Student *t* CI `[sqrt(max(L_sq, 0)), sqrt(U_sq)]` for `sqrt(E[X^2])` (Bland & Altman 1996;
/// Casella & Berger 2002).
///
/// Observations are scaled by `max_abs = max(|x_i|)` (`w_i = (x_i / max_abs)^2 in [0, 1]`) before
/// squaring to avoid overflow/underflow. Because `E[X^2] >= 0`, any negative lower endpoint
/// `L_sq < 0` on the squared scale is clamped at `0.0` before taking the square root, preserving
/// non-negativity and nominal coverage. Returns `(0.0, None)` when all values are `0.0`, and
/// `ci = None` when `n < 2`.
fn compute_quadratic_stats(values: &[f64], confidence: ConfidenceLevel) -> Result<(f64, Option<(f64, f64)>), StatsError> {
    let n = values.len();
    let max_abs = values.iter().fold(0.0_f64, |acc, &v| acc.max(v.abs()));
    if max_abs == 0.0 {
        return Ok((0.0, None));
    }
    let sqs: Vec<f64> = values.iter().map(|v| (v / max_abs).powi(2)).collect();
    let sm = SummaryMoments::from_slice(&sqs)?;
    let rms = max_abs * sm.mean.max(0.0).sqrt();
    if !rms.is_finite() {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "quadratic_mean", value: rms }));
    }
    let ci = if n >= 2 {
        if let Some((lo_sq, hi_sq)) = compute_mean_ci_including_zero_se(sm.mean, sm.sem().ok(), n, confidence)? {
            let lo = max_abs * lo_sq.max(0.0).sqrt();
            let hi = max_abs * hi_sq.max(0.0).sqrt();
            (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
        } else {
            None
        }
    } else {
        None
    };
    Ok((rms, ci))
}

fn compute_skewness_kurtosis(values: &[f64], mean: f64, sd: Option<f64>) -> (Option<f64>, Option<f64>) {
    let n = values.len();
    let Some(s) = sd else {
        return (None, None);
    };
    if s == 0.0 || n < 3 {
        return (None, None);
    }
    let mut sum3 = NeumaierSum::new();
    let mut sum4 = NeumaierSum::new();
    for &x in values {
        let z = (x - mean) / s;
        let z2 = z * z;
        sum3.add(z2 * z);
        sum4.add(z2 * z2);
    }
    let nf = n as f64;
    let skew = Some((nf / ((nf - 1.0) * (nf - 2.0))) * sum3.total()).filter(|v| v.is_finite());
    let kurt = if n >= 4 {
        let term1 = (nf * (nf + 1.0)) / ((nf - 1.0) * (nf - 2.0) * (nf - 3.0)) * sum4.total();
        let term2 = 3.0 * (nf - 1.0) * (nf - 1.0) / ((nf - 2.0) * (nf - 3.0));
        Some(term1 - term2).filter(|v| v.is_finite())
    } else {
        None
    };
    (skew, kurt)
}

// ============================================================================
// Normality & Lognormality Battery
// ============================================================================

/// Preferred parametric distribution indicated by the Normal vs. Lognormal relative likelihood.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PreferredDistribution {
    /// Gaussian normal distribution has higher maximized log-likelihood (`ll_normal >= ll_lognormal`).
    Normal,
    /// Lognormal distribution has higher maximized log-likelihood (`ll_lognormal > ll_normal`).
    Lognormal,
}

impl PreferredDistribution {
    /// Human-readable display label (`"Normal"` or `"Lognormal"`).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Lognormal => "Lognormal",
        }
    }
}

/// Complete four-test normality battery plus optional lognormal comparison and relative likelihood.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NormalityBatteryResult {
    /// Number of finite active values evaluated (`n`).
    pub n: usize,
    /// Number of finite values that are non-positive (`<= 0.0`) and therefore impossible under a lognormal distribution.
    pub n_impossible_nonpositive: usize,
    /// D'Agostino–Pearson omnibus $K^2$ test on raw values (`None` when `n < 8`).
    pub dagostino_pearson: Option<NormalityTestOutcome>,
    /// Royston (1992/1995) Shapiro–Wilk *W* test on raw values (`None` when `n < 3` or `n > 5000`).
    pub shapiro_wilk: Option<NormalityTestOutcome>,
    /// Stephens (1986) Case 3 sample-size-adjusted Anderson–Darling $A^{2*}$ test on raw values (`None` when `n < 8`).
    pub anderson_darling: Option<NormalityTestOutcome>,
    /// Dallal–Wilkinson (1986) / Lilliefors (1967) Kolmogorov–Smirnov *D* test with composite parameters on raw values (`None` when `n < 5`).
    pub kolmogorov_smirnov: Option<NormalityTestOutcome>,
    /// D'Agostino–Pearson $K^2$ test evaluated on $\ln(x_i)$ (`None` when `n < 8` or any value `<= 0.0`).
    pub lognormal_dagostino_pearson: Option<NormalityTestOutcome>,
    /// Shapiro–Wilk *W* test evaluated on $\ln(x_i)$ (`None` when `n < 3`, `n > 5000`, or any value `<= 0.0`).
    pub lognormal_shapiro_wilk: Option<NormalityTestOutcome>,
    /// Anderson–Darling $A^{2*}$ test evaluated on $\ln(x_i)$ (`None` when `n < 8` or any value `<= 0.0`).
    pub lognormal_anderson_darling: Option<NormalityTestOutcome>,
    /// Lilliefors KS *D* test evaluated on $\ln(x_i)$ (`None` when `n < 5` or any value `<= 0.0`).
    pub lognormal_kolmogorov_smirnov: Option<NormalityTestOutcome>,
    /// Maximized Gaussian log-likelihood on raw values (`None` when `n < 3`, non-positive data, or zero variance).
    pub ll_normal: Option<f64>,
    /// Maximized Lognormal log-likelihood on strictly positive values including the Jacobian `-\sum \ln(x_i)`.
    pub ll_lognormal: Option<f64>,
    /// `ln(L_normal / L_lognormal)`: positive favors normal, negative favors lognormal (`None` when `n < 3`, non-positive data, or degenerate variance).
    pub normal_vs_lognormal_log_lr: Option<f64>,
    /// Likelihood ratio `L_normal / L_lognormal = exp(log_lr)`.
    pub normal_vs_lognormal_lr: Option<f64>,
    /// Reciprocal likelihood ratio `L_lognormal / L_normal = exp(-log_lr)`.
    pub lognormal_vs_normal_lr: Option<f64>,
    /// Akaike/relative-likelihood probability `P(Normal) = 1 / (1 + exp(-log_lr))` in `[0, 1]`.
    pub prob_normal: Option<f64>,
    /// Akaike/relative-likelihood probability `P(Lognormal) = 1 / (1 + exp(log_lr))` in `[0, 1]`.
    pub prob_lognormal: Option<f64>,
    /// Preferred parametric distribution (`Normal` if `log_lr >= 0.0`, `Lognormal` otherwise).
    pub preferred_distribution: Option<PreferredDistribution>,
}

/// Anderson–Darling normality test (`n >= 8`) with Stephens small-sample modification `A^{*2}`.
pub fn anderson_darling(values: &[f64], alpha: f64) -> Result<NormalityTestOutcome, StatsError> {
    validate_finite_slice(values)?;
    let n = values.len();
    if n < 8 {
        return Err(StatsError::InsufficientSampleSize { context: "Anderson-Darling", required: 8, actual: n });
    }
    let sorted = sorted_finite(values);
    anderson_darling_sorted(&sorted, alpha)
}

pub(crate) fn anderson_darling_sorted(sorted: &[f64], alpha: f64) -> Result<NormalityTestOutcome, StatsError> {
    let n = sorted.len();
    if n < 8 {
        return Err(StatsError::InsufficientSampleSize { context: "Anderson-Darling", required: 8, actual: n });
    }
    if curvebook_math::varies_only_by_rounding(sorted) {
        return Err(StatsError::ZeroVariance { context: "Anderson-Darling" });
    }
    let res = curvebook_math::normality::anderson_darling_sorted(sorted).map_err(|err| match err {
        MathError::DomainError { name: "sd", .. } => StatsError::ZeroVariance { context: "Anderson-Darling" },
        other => StatsError::Math(other),
    })?;
    Ok(NormalityTestOutcome {
        test_name: String::from("Anderson-Darling A2*"),
        statistic: res.statistic,
        p_value: res.p_value,
        passed: res.p_value > alpha,
    })
}

/// Kolmogorov–Smirnov normality test (`n >= 5`) using the clean-room Lilliefors (1967) /
/// Stephens (1974) distribution in [`curvebook_math::dist::lilliefors_p_value`].
pub fn lilliefors_ks(values: &[f64], alpha: f64) -> Result<NormalityTestOutcome, StatsError> {
    validate_finite_slice(values)?;
    let n = values.len();
    if n < 5 {
        return Err(StatsError::InsufficientSampleSize { context: "Kolmogorov-Smirnov (Lilliefors)", required: 5, actual: n });
    }
    let sorted = sorted_finite(values);
    lilliefors_ks_sorted(&sorted, alpha)
}

pub(crate) fn lilliefors_ks_sorted(sorted: &[f64], alpha: f64) -> Result<NormalityTestOutcome, StatsError> {
    let n = sorted.len();
    if n < 5 {
        return Err(StatsError::InsufficientSampleSize { context: "Kolmogorov-Smirnov (Lilliefors)", required: 5, actual: n });
    }
    if curvebook_math::varies_only_by_rounding(sorted) {
        return Err(StatsError::ZeroVariance { context: "Kolmogorov-Smirnov (Lilliefors)" });
    }
    let moments = SummaryMoments::from_slice(sorted)?;
    if moments.sample_sd()? == 0.0 {
        return Err(StatsError::ZeroVariance { context: "Kolmogorov-Smirnov (Lilliefors)" });
    }
    let d_max = lilliefors_d_from_sorted(sorted)?;
    let p_value = lilliefors_p_value(d_max, n)?;

    Ok(NormalityTestOutcome { test_name: String::from("Kolmogorov-Smirnov (Lilliefors)"), statistic: d_max, p_value, passed: p_value > alpha })
}

fn safe_log_mle_variance(values: &[f64]) -> Option<f64> {
    let n = values.len();
    if n == 0 || curvebook_math::varies_only_by_rounding(values) {
        return None;
    }
    let max_abs = values.iter().fold(0.0_f64, |acc, &v| acc.max(v.abs()));
    if !max_abs.is_finite() || max_abs <= 0.0 {
        return None;
    }
    let scaled: Vec<f64> = values.iter().map(|&v| v / max_abs).collect();
    let m = SummaryMoments::from_slice(&scaled).ok()?;
    if !m.css.is_finite() || m.css <= 0.0 {
        return None;
    }
    let scaled_var = m.css / (n as f64);
    let log_var = scaled_var.ln() + 2.0 * max_abs.ln();
    log_var.is_finite().then_some(log_var)
}

/// Evaluate all four normality tests on `values` and (if strictly positive) on `ln(values)`,
/// together with the Normal vs. Lognormal maximized log-likelihood ratio and relative probabilities.
pub fn normality_battery(values: &[f64], alpha: f64) -> Result<NormalityBatteryResult, StatsError> {
    validate_finite_slice(values)?;
    let sorted = sorted_finite(values);
    normality_battery_with_sorted(values, &sorted, alpha)
}

/// Internal variant of [`normality_battery`] reusing an already-sorted copy of `values`.
pub(crate) fn normality_battery_with_sorted(values: &[f64], sorted: &[f64], alpha: f64) -> Result<NormalityBatteryResult, StatsError> {
    let n = values.len();
    let n_impossible_nonpositive = sorted.partition_point(|&v| v <= 0.0);
    let dagostino_pearson = dagostino_pearson_k2(values, alpha).ok();
    let shapiro_wilk_res = shapiro_wilk(values, alpha).ok();
    let anderson_darling_res = anderson_darling_sorted(sorted, alpha).ok();
    let ks_res = lilliefors_ks_sorted(sorted, alpha).ok();

    let (ln_dp, ln_sw, ln_ad, ln_ks, ll_pair) = if n_impossible_nonpositive == 0 && n >= 3 && !curvebook_math::varies_only_by_rounding(values) {
        let logs: Vec<f64> = values.iter().map(|v| v.ln()).collect();
        // `ln` is strictly monotone increasing on `(0, +inf)`, so `ln(x_(i))` is already sorted.
        let sorted_logs: Vec<f64> = sorted.iter().map(|v| v.ln()).collect();
        let m_l = SummaryMoments::from_slice(&logs)?;
        let ll = if let (Some(log_var_x), Some(log_var_l)) = (safe_log_mle_variance(values), safe_log_mle_variance(&logs)) {
            let nf = n as f64;
            let ll_norm = -0.5 * nf * (std::f64::consts::TAU.ln() + log_var_x + 1.0);
            let ll_lognorm = -0.5 * nf * (std::f64::consts::TAU.ln() + log_var_l + 1.0) - m_l.sum;
            (ll_norm.is_finite() && ll_lognorm.is_finite()).then_some((ll_norm, ll_lognorm))
        } else {
            None
        };
        (
            dagostino_pearson_k2(&logs, alpha).ok(),
            shapiro_wilk(&logs, alpha).ok(),
            anderson_darling_sorted(&sorted_logs, alpha).ok(),
            lilliefors_ks_sorted(&sorted_logs, alpha).ok(),
            ll,
        )
    } else {
        (None, None, None, None, None)
    };

    let (ll_normal, ll_lognormal, log_lr, lr_norm, lr_lognorm, prob_normal, prob_lognormal, preferred) = match ll_pair {
        Some((ll_n, ll_l)) => {
            let diff = ll_n - ll_l;
            let (p_n, p_l) = if diff >= 0.0 {
                let e = (-diff).exp();
                (1.0 / (1.0 + e), e / (1.0 + e))
            } else {
                let e = diff.exp();
                (e / (1.0 + e), 1.0 / (1.0 + e))
            };
            let pref = if diff >= 0.0 { PreferredDistribution::Normal } else { PreferredDistribution::Lognormal };
            (Some(ll_n), Some(ll_l), Some(diff), Some(diff.exp()), Some((-diff).exp()), Some(p_n), Some(p_l), Some(pref))
        }
        None => (None, None, None, None, None, None, None, None),
    };

    Ok(NormalityBatteryResult {
        n,
        n_impossible_nonpositive,
        dagostino_pearson,
        shapiro_wilk: shapiro_wilk_res,
        anderson_darling: anderson_darling_res,
        kolmogorov_smirnov: ks_res,
        lognormal_dagostino_pearson: ln_dp,
        lognormal_shapiro_wilk: ln_sw,
        lognormal_anderson_darling: ln_ad,
        lognormal_kolmogorov_smirnov: ln_ks,
        ll_normal,
        ll_lognormal,
        normal_vs_lognormal_log_lr: log_lr,
        normal_vs_lognormal_lr: lr_norm,
        lognormal_vs_normal_lr: lr_lognorm,
        prob_normal,
        prob_lognormal,
        preferred_distribution: preferred,
    })
}

/// Blom (1958) standard normal plotting quantiles `Phi^{-1}((i + 0.625) / (n + 0.25))` for `i in 0..n`.
pub(crate) fn blom_normal_quantiles(n: usize) -> Result<Vec<f64>, StatsError> {
    let nf = n as f64;
    let mut z = Vec::with_capacity(n);
    for i in 0..n {
        let p = ((i as f64) + 0.625) / (nf + 0.25);
        z.push(norm_ppf(p)?);
    }
    Ok(z)
}

/// Pair expected normal quantiles `(mean + sd * z_i, x_(i))` from an already-sorted slice and
/// precomputed Blom `z_i`.
pub(crate) fn qq_pairs_from_sorted_and_z(sorted: &[f64], blom_z: &[f64]) -> Result<Vec<(f64, f64)>, StatsError> {
    let moments = SummaryMoments::from_slice(sorted)?;
    let sd = moments.sample_sd().unwrap_or(0.0);
    let mut out = Vec::with_capacity(sorted.len());
    for (&z, &obs) in blom_z.iter().zip(sorted.iter()) {
        out.push((moments.mean + sd * z, obs));
    }
    Ok(out)
}

/// Generate Q–Q expected normal (or lognormal) quantiles paired with sorted sample values.
///
/// Plotting positions are Blom's (1958) `(i - 3/8) / (n + 1/4)` for 1-based rank `i`.
pub fn qq_expected_quantiles(values: &[f64], lognormal: bool) -> Result<Vec<(f64, f64)>, StatsError> {
    validate_finite_slice(values)?;
    if lognormal && values.iter().any(|&v| v <= 0.0) {
        return Err(StatsError::InvalidParameter { name: "lognormal_x", value: 0.0 });
    }
    let transformed: Vec<f64> = if lognormal { values.iter().map(|v| v.ln()).collect() } else { values.to_vec() };
    let sorted = sorted_finite(&transformed);
    let blom_z = blom_normal_quantiles(sorted.len())?;
    qq_pairs_from_sorted_and_z(&sorted, &blom_z)
}

#[cfg(test)]
mod tests {
    use super::compute_skewness_kurtosis;

    #[test]
    fn compute_skewness_kurtosis_matches_exact_joanes_gill_type2_moments() {
        // Symmetric 4-point sample [-2, -1, 1, 2]: mean = 0, sd = sqrt(10/3).
        // G1 = 0 by exact symmetry; G2 = (20/6) * (306/100) - 27/2 = 10.2 - 13.5 = -3.3.
        let sym = [-2.0, -1.0, 1.0, 2.0];
        let (skew_sym, kurt_sym) = compute_skewness_kurtosis(&sym, 0.0, Some((10.0_f64 / 3.0).sqrt()));
        assert!(skew_sym.is_some_and(|g1| g1.abs() < 1e-12), "got {skew_sym:?}");
        assert!(kurt_sym.is_some_and(|g2| (g2 - (-3.3)).abs() < 1e-12), "got {kurt_sym:?}");

        // Right-skewed 4-point sample [0, 0, 0, 4]: mean = 1, sd = 2.
        // z = [-0.5, -0.5, -0.5, 1.5] -> sum(z^3) = 3, G1 = (4/6)*3 = 2.0;
        // sum(z^4) = 5.25, G2 = (20/6)*5.25 - 27/2 = 17.5 - 13.5 = 4.0.
        let skewed = [0.0, 0.0, 0.0, 4.0];
        let (skew_r, kurt_r) = compute_skewness_kurtosis(&skewed, 1.0, Some(2.0));
        assert!(skew_r.is_some_and(|g1| (g1 - 2.0).abs() < 1e-12), "got {skew_r:?}");
        assert!(kurt_r.is_some_and(|g2| (g2 - 4.0).abs() < 1e-12), "got {kurt_r:?}");

        // Negating reverses skewness sign and preserves excess kurtosis.
        let neg_skewed = [0.0, 0.0, 0.0, -4.0];
        let (skew_l, kurt_l) = compute_skewness_kurtosis(&neg_skewed, -1.0, Some(2.0));
        assert!(skew_l.is_some_and(|g1| (g1 + 2.0).abs() < 1e-12), "got {skew_l:?}");
        assert!(kurt_l.is_some_and(|g2| (g2 - 4.0).abs() < 1e-12), "got {kurt_l:?}");
    }

    #[test]
    fn compute_skewness_kurtosis_enforces_sample_size_and_zero_sd_boundaries() {
        // n = 3: skewness G1 is defined (= sqrt(3) for [0, 0, 3]), excess kurtosis is None (requires n >= 4).
        let n3 = [0.0, 0.0, 3.0];
        let (skew3, kurt3) = compute_skewness_kurtosis(&n3, 1.0, Some(3.0_f64.sqrt()));
        assert!(skew3.is_some_and(|g1| (g1 - 3.0_f64.sqrt()).abs() < 1e-12), "got {skew3:?}");
        assert_eq!(kurt3, None);

        // n < 3, missing SD, or zero SD -> (None, None).
        assert_eq!(compute_skewness_kurtosis(&[1.0, 2.0], 1.5, Some(std::f64::consts::FRAC_1_SQRT_2)), (None, None));
        assert_eq!(compute_skewness_kurtosis(&[1.0, 2.0, 3.0, 4.0], 2.5, None), (None, None));
        assert_eq!(compute_skewness_kurtosis(&[2.0, 2.0, 2.0, 2.0], 2.0, Some(0.0)), (None, None));
    }

    #[test]
    fn normality_battery_rejects_one_ulp_rounding_dust() {
        for base in [0.3_f64, 1.0_f64] {
            let mut ulp = vec![base; 9];
            ulp.push(if base == 0.3 { 0.1_f64 + 0.2_f64 } else { 1.0_f64 + 2.0 * f64::EPSILON });
            let bat = super::normality_battery(&ulp, 0.05).expect("normality battery");
            assert!(bat.shapiro_wilk.is_none(), "base={base}: {:?}", bat.shapiro_wilk);
            assert!(bat.dagostino_pearson.is_none(), "base={base}: {:?}", bat.dagostino_pearson);
            assert!(bat.anderson_darling.is_none(), "base={base}: {:?}", bat.anderson_darling);
            assert!(bat.kolmogorov_smirnov.is_none(), "base={base}: {:?}", bat.kolmogorov_smirnov);
            assert!(bat.lognormal_shapiro_wilk.is_none());
            assert!(bat.lognormal_dagostino_pearson.is_none());
            assert!(bat.lognormal_anderson_darling.is_none());
            assert!(bat.lognormal_kolmogorov_smirnov.is_none());
            assert!(bat.ll_normal.is_none() && bat.ll_lognormal.is_none());
        }
    }
}

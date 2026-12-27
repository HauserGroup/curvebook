//! Data types and budget constants for nonparametric bootstrap confidence intervals.
//!
//! # References
//!
//! - Efron, B. (1987). Better bootstrap confidence intervals. *Journal of the American
//!   Statistical Association*, 82(397), 171-185. `doi:10.1080/01621459.1987.10478410`.
//! - Efron, B., & Tibshirani, R. J. (1993). *An Introduction to the Bootstrap*. Chapman & Hall/CRC.
//!   Ch. 13-14. `doi:10.1201/9780429246593`.
//! - Silverman, B. W. (1986). *Density Estimation for Statistics and Data Analysis*. Chapman & Hall,
//!   eq. 3.31.
//! - Wilcox, R. R. (2017). *Introduction to Robust Estimation and Hypothesis Testing* (4th ed.).
//!   Academic Press. §5.3.2 and §5.9.2.

use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec};
use serde::{Deserialize, Serialize};

use crate::error::StatsError;

/// Maximum observations per sample/group accepted by nonparametric bootstrap resampling (`20,000`),
/// preventing unbounded runtime on very large tables.
pub const MAX_BOOTSTRAP_SAMPLE_SIZE: usize = 20_000;

/// Maximum resample draw work budget `B * n_total` (`100,000,000`) accepted by bootstrap resampling.
pub const MAX_BOOTSTRAP_RESAMPLE_WORK: u64 = 100_000_000;

/// Maximum per-group sample size accepted by the generic closure-based O(n)-evaluation BCa
/// jackknife (`2,000`). Built-in kernels (`sample_mean`, `sample_median`, two-group contrasts)
/// use closed-form `O(n)` / `O(n log n)` jackknife accelerators and support up to
/// [`MAX_BOOTSTRAP_SAMPLE_SIZE`].
pub const MAX_BCA_GENERIC_JACKKNIFE_SIZE: usize = 2_000;

/// Exact BCa bias-correction, acceleration, and adjusted quantile probabilities.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BcaParameters {
    /// Median bias-correction constant `z_0 = Phi^{-1}(#{theta*_b < theta_hat} / B)`.
    pub z0: f64,
    /// Jackknife acceleration constant `a`.
    pub acceleration: f64,
    /// Lower adjusted quantile probability `alpha_1` in `(0, 1)`.
    pub alpha1: f64,
    /// Upper adjusted quantile probability `alpha_2` in `(0, 1)`.
    pub alpha2: f64,
}

/// Result of a deterministic nonparametric bootstrap confidence interval calculation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BootstrapCiResult {
    /// Point estimate evaluated on the original observed sample.
    pub estimate: f64,
    /// Lower endpoint of the bootstrap confidence interval.
    pub lower: f64,
    /// Upper endpoint of the bootstrap confidence interval.
    pub upper: f64,
    /// Bootstrap standard error (sample SD of the valid bootstrap replicates).
    pub bootstrap_se: f64,
    /// Bootstrap interval method (`Percentile` or `Bca`).
    pub method: BootstrapCiMethod,
    /// Number of bootstrap resamples `B` requested.
    pub resamples: u32,
    /// Number of degenerate (non-finite or erroring) bootstrap resamples omitted (R `boot` `NA` handling).
    #[serde(default)]
    pub dropped_resamples: u32,
    /// Deterministic RNG seed used for exact reproducibility (bounded to `0..=BootstrapCiSpec::MAX_SEED`).
    pub seed: u64,
    /// Nominal confidence level percentage (for example `95.0`).
    pub confidence_percent: f64,
    /// BCa median bias-correction constant `z_0` (`Some` for `Bca`, `None` for `Percentile`).
    pub bias_correction_z0: Option<f64>,
    /// BCa jackknife acceleration constant `a` (`Some` for `Bca`, `None` for `Percentile`).
    pub acceleration_a: Option<f64>,
}

/// Pre-evaluated normalized Gaussian kernel density curve (Silverman 1986, eq. 3.31).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BootstrapDensityCurve {
    /// Monotonic `(value, normalized_density)` pairs with peak density normalized to `1.0`.
    pub points: Vec<(f64, f64)>,
    /// Silverman rule-of-thumb Gaussian kernel bandwidth `h`.
    pub bandwidth: f64,
    /// Minimum finite observation / replicate in the sample.
    pub support_min: f64,
    /// Maximum finite observation / replicate in the sample.
    pub support_max: f64,
}

/// Combined bootstrap confidence interval summary and pre-evaluated sampling density curve (`R26.7`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BootstrapDistributionResult {
    /// Deterministic Percentile or BCa confidence interval result.
    pub ci: BootstrapCiResult,
    /// Pre-evaluated Gaussian KDE over valid bootstrap replicates (`None` when variance is zero).
    pub density: Option<BootstrapDensityCurve>,
}

/// Bundle of two-group bootstrap confidence intervals and density curves for location and effect-size contrasts.
#[derive(Debug, Clone, PartialEq)]
pub struct TwoGroupBootstrapDistributions {
    /// Bootstrap CI + density for the mean difference.
    pub mean_difference: Result<BootstrapDistributionResult, StatsError>,
    /// Bootstrap CI + density for the median difference.
    pub median_difference: Result<BootstrapDistributionResult, StatsError>,
    /// Bootstrap CI + density for Hedges' *g* / `g_z`.
    pub hedges_g: Result<BootstrapDistributionResult, StatsError>,
    /// Bootstrap CI + density for Cliff's *delta* (`None` for paired designs).
    pub cliffs_delta: Option<Result<BootstrapDistributionResult, StatsError>>,
    /// Specification used (`method`, `resamples`, `seed`).
    pub spec: BootstrapCiSpec,
}

/// Bundle of two-group bootstrap confidence intervals for location and effect-size contrasts.
#[derive(Debug, Clone, PartialEq)]
pub struct TwoGroupBootstrapSummary {
    /// Bootstrap CI for the mean difference `mean(A) - mean(B)` (or `mean(A - B)` when paired).
    pub mean_difference: Result<BootstrapCiResult, StatsError>,
    /// Bootstrap CI for the median difference `median(A) - median(B)` (or `median(A - B)` when paired).
    pub median_difference: Result<BootstrapCiResult, StatsError>,
    /// Bootstrap CI for Hedges' small-sample bias-corrected *g* (unpaired `g` or paired `g_z`).
    pub hedges_g: Result<BootstrapCiResult, StatsError>,
    /// Bootstrap CI for Cliff's dominance *delta* (unpaired two-group comparisons; `None` for paired designs).
    pub cliffs_delta: Option<Result<BootstrapCiResult, StatsError>>,
    /// Specification used (`method`, `resamples`, `seed`).
    pub spec: BootstrapCiSpec,
}

/// Result of a deterministic studentized bootstrap-*t* confidence interval for trimmed-mean
/// comparisons (Hesterberg 2015; Wilcox 2017, §5.3.2 & §5.9.2).
///
/// Uses Hyndman–Fan Type-6 quantiles of the pivotal studentized replicates
/// `T*_b = (theta*_b - theta_hat) / SE*_b` so the interval `[theta_hat - q_{1-alpha/2} * SE,
/// theta_hat - q_{alpha/2} * SE]` accounts for both skewness and small-sample variance-estimation
/// uncertainty.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StudentizedBootstrapCiResult {
    /// Observed point estimate `theta_hat`.
    pub estimate: f64,
    /// Analytic Winsorized standard error `SE` on the observed sample.
    pub observed_se: f64,
    /// Lower confidence bound `theta_hat - q_{1 - alpha/2}(T*) * SE`.
    pub lower: f64,
    /// Upper confidence bound `theta_hat - q_{alpha/2}(T*) * SE`.
    pub upper: f64,
    /// Empirical SD of the valid bootstrap point estimates `theta*_b`.
    pub bootstrap_se: f64,
    /// Lower Type-6 quantile `q_{alpha/2}` of the studentized replicates `T*`.
    pub t_quantile_lower: f64,
    /// Upper Type-6 quantile `q_{1 - alpha/2}` of the studentized replicates `T*`.
    pub t_quantile_upper: f64,
    /// Number of bootstrap resamples `B` requested.
    pub resamples: u32,
    /// Number of degenerate resamples (e.g. zero Winsorized variance) omitted.
    pub dropped_resamples: u32,
    /// Deterministic RNG seed used.
    pub seed: u64,
    /// Nominal confidence level percentage (e.g. `95.0`).
    pub confidence_percent: f64,
}

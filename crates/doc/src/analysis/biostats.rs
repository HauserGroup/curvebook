//! Biostatistics specifications: descriptive, two-group, diagnostic, frequency, and stratified analyses (`docs/implementation/statistics-implementation.md` §2–§5).

#[cfg(doc)]
use crate::TableKind;

#[cfg(doc)]
use super::AnalysisSpec;
use super::{MultiplicitySpec, default_col_b, default_true, is_default};

/// Replicate-subcolumn aggregation rule for Descriptive Statistics (`docs/implementation/statistics-implementation.md` §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum SubcolumnAggregation {
    /// Average active replicates within each row first, then compute univariate descriptive moments across row means.
    #[default]
    RowMeans,
    /// Report separate descriptive summaries for each individual subcolumn (`Y1`, `Y2`, ...).
    PerSubcolumn,
    /// Pool all non-excluded cells across every row and subcolumn of a data set into one grand sample.
    PooledGrandSample,
}

/// Per-metric visibility toggles for [`DescriptiveSpec`] controlling which statistic groups are
/// emitted in the `"Descriptive Statistics"` result tab.
///
/// Every group defaults to `true` so existing documents and default analyses preserve the full
/// descriptive summary table. Core sample-size rows (`Number of values`, `Excluded values`) are
/// always emitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DescriptiveMetricVisibility {
    /// Show Minimum, Maximum, and Range rows.
    #[serde(default = "default_true")]
    pub min_max_range: bool,
    /// Show 25% Percentile, Median, 75% Percentile, and IQR rows.
    #[serde(default = "default_true")]
    pub quartiles: bool,
    /// Show Mean, Std. Deviation, and Std. Error of Mean rows.
    #[serde(default = "default_true")]
    pub mean_sd_sem: bool,
    /// Show the confidence interval of the arithmetic mean.
    #[serde(default = "default_true")]
    pub ci_of_mean: bool,
    /// Show the chi-square confidence interval of the standard deviation.
    #[serde(default = "default_true")]
    pub ci_of_sd: bool,
    /// Show the exact binomial confidence interval of the median and its achieved coverage (%).
    #[serde(default = "default_true")]
    pub ci_of_median: bool,
    /// Show the percent coefficient of variation (`100 * SD / |Mean|`).
    #[serde(default = "default_true")]
    pub cv_percent: bool,
    /// Show Geometric mean, Geometric SD factor, and confidence interval of Geometric mean.
    #[serde(default = "default_true")]
    pub geometric_mean: bool,
    /// Show Harmonic mean and confidence interval of Harmonic mean.
    #[serde(default = "default_true")]
    pub harmonic_mean: bool,
    /// Show Quadratic mean (RMS) and confidence interval of Quadratic mean (RMS).
    #[serde(default = "default_true")]
    pub quadratic_mean: bool,
    /// Show Skewness and Excess kurtosis rows.
    #[serde(default = "default_true")]
    pub skewness_kurtosis: bool,
    /// Show the arithmetic Sum row.
    #[serde(default = "default_true")]
    pub sum: bool,
    /// Show opt-in robust spread rows describing data dispersion (unscaled MAD, consistency-scaled MAD, Rousseeuw–Croux S_n and Q_n; off by default).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub robust_spread: bool,
    /// Show Trimmed Mean, Winsorized SD, SE of Trimmed Mean, and count trimmed per tail (opt-in; default `false`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trimmed_mean: bool,
}

impl DescriptiveMetricVisibility {
    /// Visibility preset with all 12 standard descriptive statistic groups enabled and opt-in
    /// groups (`robust_spread`, `trimmed_mean`) disabled to match [`Default::default`].
    #[must_use]
    pub const fn all() -> Self {
        Self {
            min_max_range: true,
            quartiles: true,
            mean_sd_sem: true,
            ci_of_mean: true,
            ci_of_sd: true,
            ci_of_median: true,
            cv_percent: true,
            geometric_mean: true,
            harmonic_mean: true,
            quadratic_mean: true,
            skewness_kurtosis: true,
            sum: true,
            robust_spread: false,
            trimmed_mean: false,
        }
    }

    /// Shorter visibility preset used for brand-new Descriptive Statistics analyses (`R36.14`).
    ///
    /// Keeps the five everyday summary groups enabled (`min_max_range`, `quartiles`,
    /// `mean_sd_sem`, `ci_of_mean`, `cv_percent`) and leaves the seven specialist groups plus
    /// opt-in `robust_spread` and `trimmed_mean` off. Saved `.curvebook` files omitting
    /// `visible_metrics` continue to deserialize via [`Default::default`] (`Self::all()`) so
    /// existing projects keep their full tables (`SP4.3`).
    #[must_use]
    pub const fn default_for_new_analysis() -> Self {
        Self {
            min_max_range: true,
            quartiles: true,
            mean_sd_sem: true,
            ci_of_mean: true,
            ci_of_sd: false,
            ci_of_median: false,
            cv_percent: true,
            geometric_mean: false,
            harmonic_mean: false,
            quadratic_mean: false,
            skewness_kurtosis: false,
            sum: false,
            robust_spread: false,
            trimmed_mean: false,
        }
    }

    /// Count how many of the 12 descriptive metric groups are currently hidden (`false`).
    #[must_use]
    pub const fn hidden_count(&self) -> usize {
        let mut hidden = 0_usize;
        if !self.min_max_range {
            hidden += 1;
        }
        if !self.quartiles {
            hidden += 1;
        }
        if !self.mean_sd_sem {
            hidden += 1;
        }
        if !self.ci_of_mean {
            hidden += 1;
        }
        if !self.ci_of_sd {
            hidden += 1;
        }
        if !self.ci_of_median {
            hidden += 1;
        }
        if !self.cv_percent {
            hidden += 1;
        }
        if !self.geometric_mean {
            hidden += 1;
        }
        if !self.harmonic_mean {
            hidden += 1;
        }
        if !self.quadratic_mean {
            hidden += 1;
        }
        if !self.skewness_kurtosis {
            hidden += 1;
        }
        if !self.sum {
            hidden += 1;
        }
        hidden
    }
}

impl Default for DescriptiveMetricVisibility {
    fn default() -> Self {
        Self::all()
    }
}

/// Nonparametric bootstrap confidence interval construction method (Efron 1987; Efron & Tibshirani 1993; DiCiccio & Efron 1996).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum BootstrapCiMethod {
    /// Percentile bootstrap interval using the empirical `alpha/2` and `1 - alpha/2` quantiles of the bootstrap distribution.
    #[serde(alias = "percentile", alias = "perc")]
    Percentile,
    /// Bias-corrected and accelerated (BCa) bootstrap interval adjusting for median bias `z_0` and jackknife acceleration `a` (Efron 1987; default).
    #[default]
    #[serde(alias = "bca", alias = "BCa")]
    Bca,
}

/// Deterministic seeded nonparametric bootstrap confidence interval specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct BootstrapCiSpec {
    /// Bootstrap interval method (`Bca` default or `Percentile`).
    pub method: BootstrapCiMethod,
    /// Number of bootstrap resamples `B` (bounded to `200..=50_000`; default `2_000`).
    pub resamples: u32,
    /// Deterministic 64-bit RNG seed for exact cross-platform reproducibility (bounded to `0..=MAX_SEED` so scalar/JSON `f64` publication is lossless; default `42`).
    pub seed: u64,
}

impl BootstrapCiSpec {
    /// Minimum allowed bootstrap resample count (`200`).
    pub const MIN_RESAMPLES: u32 = 200;
    /// Default bootstrap resample count (`2_000`).
    pub const DEFAULT_RESAMPLES: u32 = 2_000;
    /// Maximum allowed bootstrap resample count (`50_000`).
    pub const MAX_RESAMPLES: u32 = 50_000;
    /// Default deterministic RNG seed (`42`).
    pub const DEFAULT_SEED: u64 = 42;
    /// Maximum allowed RNG seed (`2^53 - 1 = 9_007_199_254_740_991`), guaranteeing exact lossless
    /// representation in IEEE-754 `f64` scalars and JSON numbers.
    pub const MAX_SEED: u64 = (1_u64 << 53) - 1;
}

impl Default for BootstrapCiSpec {
    fn default() -> Self {
        Self { method: BootstrapCiMethod::Bca, resamples: Self::DEFAULT_RESAMPLES, seed: Self::DEFAULT_SEED }
    }
}

/// Sample quantile estimator used for quartiles, median, and custom percentiles in [`DescriptiveSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum QuantileEstimator {
    /// Linearly interpolated order-statistic quantile (`p(n + 1)` position; Hyndman & Fan 1996, Definition 6; default).
    #[default]
    #[serde(alias = "hyndman_fan_type6", alias = "type6", alias = "type_6")]
    HyndmanFanType6,
    /// Smooth regularized-incomplete-beta weighted order-statistic quantile estimator (Harrell & Davis 1982).
    #[serde(alias = "harrell_davis", alias = "hd")]
    HarrellDavis,
}

/// Default two-sided trimming proportion (`0.20`, i.e. 20% trimmed from each tail; Wilcox 2017).
pub const DEFAULT_TRIM_PROPORTION: f64 = 0.20;

pub(crate) const fn default_trim_proportion() -> f64 {
    DEFAULT_TRIM_PROPORTION
}

pub(crate) fn is_default_trim_proportion(v: &f64) -> bool {
    v.to_bits() == DEFAULT_TRIM_PROPORTION.to_bits()
}

/// Column descriptive statistics, normality/lognormality battery, and optional one-sample location test specification.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DescriptiveSpec {
    /// How multi-subcolumn replicates are collapsed prior to computing moments and quantiles.
    pub aggregation: SubcolumnAggregation,
    /// Optional upper percentile `p_hi` in `[50.0, 100.0)` (percentage scale, e.g. `Some(90.0)` for the 10th and 90th Hyndman–Fan Type-6 percentiles matching standard quartiles); `None` reports standard quartiles/extrema only.
    pub custom_upper_percentile: Option<f64>,
    /// When `true`, runs Shapiro–Wilk (`3 <= n <= 5000`; Royston 1995), D'Agostino–Pearson omnibus `K^2` (`n >= 8`), Anderson–Darling `A^2*`, and Lilliefors KS normality & lognormality tests.
    ///
    /// Defaults to `false` for new Descriptive Statistics analyses (`SP3.4`, `SP10`); legacy
    /// `.curvebook` files omitting this field still deserialize as `true` (`SP4.3`).
    #[serde(default = "default_true")]
    pub run_normality_battery: bool,
    /// Optional null location `mu_0` in data units triggering one-sample Student *t* and Wilcoxon signed-rank tests alongside descriptive moments; `None` omits one-sample hypothesis tests.
    pub hypothetical_value: Option<f64>,
    /// When `true`, runs as a standalone Normality & Lognormality analysis omitting univariate descriptive moment tables.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub normality_only: bool,
    /// When `true`, emits Normal and Lognormal Q–Q coordinate tabs alongside normality/lognormality test tables.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub emit_qq_tabs: bool,
    /// Per-metric visibility toggles controlling which statistic groups appear in the descriptive summary table (all enabled by default).
    #[serde(default, skip_serializing_if = "is_default")]
    pub visible_metrics: DescriptiveMetricVisibility,
    /// Optional significant-digit precision (`1..=15`) controlling displayed numeric formatting on descriptive statistics tables and Embedded Result tables; `None` uses automatic formatting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub significant_digits: Option<u8>,
    /// When `true`, persists this descriptive statistics configuration as the user's preferred default for subsequent Descriptive Statistics analyses.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub save_as_default: bool,
    /// Optional deterministic bootstrap confidence interval specification for the sample median (Percentile or BCa; `None` omits bootstrap median CIs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bootstrap_ci: Option<BootstrapCiSpec>,
    /// Sample quantile estimator for median, quartiles, and custom percentiles (`HyndmanFanType6` default or `HarrellDavis`).
    #[serde(default, skip_serializing_if = "is_default")]
    pub quantile_estimator: QuantileEstimator,
    /// Proportion trimmed from each tail in `[0.0, 0.5)` when `visible_metrics.trimmed_mean` is `true` (default `0.20`, i.e. 20% per tail; Tukey & McLaughlin 1963; Wilcox 2017).
    #[serde(default = "default_trim_proportion", skip_serializing_if = "is_default_trim_proportion")]
    pub trim_proportion: f64,
    /// When `true` on an [`crate::XyTable`], includes the independent *X* column alongside the
    /// selected *Y* columns in Descriptive Statistics output (default `false`; ignored on non-XY tables).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_x_column: bool,
}

impl Default for DescriptiveSpec {
    fn default() -> Self {
        Self {
            aggregation: SubcolumnAggregation::RowMeans,
            custom_upper_percentile: None,
            run_normality_battery: false,
            hypothetical_value: None,
            normality_only: false,
            emit_qq_tabs: false,
            visible_metrics: DescriptiveMetricVisibility::default(),
            significant_digits: None,
            save_as_default: false,
            bootstrap_ci: None,
            quantile_estimator: QuantileEstimator::HyndmanFanType6,
            trim_proportion: DEFAULT_TRIM_PROPORTION,
            include_x_column: false,
        }
    }
}

impl DescriptiveSpec {
    /// Default specification for a brand-new Descriptive Statistics analysis (`R36.14`),
    /// using [`DescriptiveMetricVisibility::default_for_new_analysis`] while keeping
    /// [`Default::default`] (`all()` metrics) intact for legacy saved `.curvebook` files (`SP4.3`).
    #[must_use]
    pub fn for_new_analysis() -> Self {
        Self { visible_metrics: DescriptiveMetricVisibility::default_for_new_analysis(), ..Self::default() }
    }
}

/// Univariate column outlier detection specification (`Grubbs` ESD vs `ROUT` FDR).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum OutlierSpec {
    /// Two-sided Grubbs extreme studentized deviate (ESD) test under normality (Grubbs 1969).
    Grubbs {
        /// Two-sided significance level `alpha` in `(0, 1)` (unit probability, for example `0.05` or `0.01`).
        alpha: f64,
        /// When `true`, applies sequential ESD removal one extreme observation at a time until no candidate crosses `alpha`; when `false`, tests at most one outlier per column.
        iterative: bool,
    },
    /// Robust regression and Outlier removal adapted to univariate location (`68.27th` percentile RSDR + Benjamini–Hochberg step-up over the furthest 30% of observations; Motulsky & Brown 2006).
    Rout {
        /// Maximum desired false discovery rate `Q` expressed in **percentage points** in `(0.0, 100.0]` (for example `1.0` for `Q = 1%`).
        fdr_q_percent: f64,
    },
}

/// Parametric or nonparametric two-group / one-sample comparison method (`crates/stats::two_group`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TwoGroupMethod {
    /// Unpaired two-sample Student *t*-test assuming equal population variances (`df = n_a + n_b - 2`; Student 1908; Zar 2010).
    UnpairedT,
    /// Unpaired two-sample Welch *t*-test allowing unequal variances with Welch–Satterthwaite fractional *df* (Welch 1947; Satterthwaite 1946).
    WelchT,
    /// Paired-differences Student *t*-test across complete matched rows (`d_r = y_{r,b} - y_{r,a}` or `a - b`, `df = n_pairs - 1`).
    PairedT,
    /// Ratio paired *t*-test on `ln(A / B)` across strictly positive matched pairs, reporting the geometric mean of ratios and back-transformed CI.
    RatioPairedT,
    /// Unpaired *t*-test on natural-log-transformed strictly positive observations (`ln(Y)`), reporting the geometric mean ratio `exp(mean_ln_a - mean_ln_b)` and back-transformed CI.
    LognormalUnpairedT,
    /// Unpaired nonparametric Mann–Whitney *U* / Wilcoxon rank-sum test with exact permutation *p*-values for small samples, tie-corrected normal approximation otherwise, and Hodges–Lehmann shift CI (Mann & Whitney 1947; Hodges & Lehmann 1963).
    MannWhitneyU,
    /// Unpaired nonparametric Brunner–Munzel rank test for stochastic equality allowing unequal variances/shapes with Satterthwaite *t* or studentized permutation *p*-values (Brunner & Munzel 2000; Neubert & Brunner 2007).
    BrunnerMunzel,
    /// Paired nonparametric Wilcoxon signed-rank test with Pratt zero handling, exact small-sample *p*-values, and Walsh-average pseudo-median CI (Wilcoxon 1945; Pratt 1959).
    WilcoxonSignedRank,
    /// Two-sample Kolmogorov–Smirnov supremum EDF distance test `D = sup_x |F_a(x) - F_b(x)|` with exact two-sample lattice *p*-values (Smirnov 1948; Hodges 1958).
    KolmogorovSmirnov,
    /// One-sample Student *t*-test comparing each selected column mean against `hypothetical` (`df = n - 1`).
    OneSampleT {
        /// Null population mean `mu_0` in data units.
        hypothetical: f64,
    },
    /// One-sample Wilcoxon signed-rank test comparing each selected column median against `hypothetical`.
    OneSampleWilcoxon {
        /// Null population median `theta_0` in data units.
        hypothetical: f64,
    },
    /// Exact binomial sign test on the signs of non-zero paired differences `(A_r - B_r)` (Dixon & Mood 1946).
    PairedSignTest,
    /// One-sample ratio *t*-test on `ln(Y / hypothetical)` across strictly positive observations, reporting the geometric mean ratio and back-transformed CI.
    OneSampleRatioT {
        /// Strictly positive null geometric mean / hypothetical value (`> 0.0`).
        hypothetical: f64,
    },
    /// Unpaired Welch unequal-variance *t*-test on natural-log-transformed strictly positive observations (`ln(Y)`), reporting the geometric mean ratio and back-transformed CI.
    LognormalWelchT,
    /// Doksum (1974) decile shift function comparing two independent groups across deciles `0.1..=0.9`
    /// using Harrell–Davis (1982) quantiles with simultaneous bootstrap confidence intervals.
    ShiftFunction,
    /// Unpaired Yuen trimmed-mean *t*-test with Welch-type degrees of freedom and Winsorized variances (Yuen 1974; Wilcox 2017).
    #[serde(alias = "yuen_t", alias = "yuen", alias = "yuen_test")]
    YuenT,
    /// Paired Yuen trimmed-mean comparison targeting either the trimmed mean of within-pair differences or the difference of marginal trimmed means (Wilcox 2017).
    #[serde(alias = "paired_yuen_t", alias = "paired_yuen", alias = "yuen_paired")]
    PairedYuenT,
}

impl TwoGroupMethod {
    /// Return `true` when this method compares matched/paired observations across rows rather than
    /// independent groups or a single sample against a hypothetical constant.
    #[must_use]
    pub const fn is_paired(self) -> bool {
        match self {
            Self::PairedT | Self::RatioPairedT | Self::WilcoxonSignedRank | Self::PairedSignTest | Self::PairedYuenT => true,
            Self::UnpairedT
            | Self::WelchT
            | Self::LognormalUnpairedT
            | Self::LognormalWelchT
            | Self::MannWhitneyU
            | Self::BrunnerMunzel
            | Self::KolmogorovSmirnov
            | Self::OneSampleT { .. }
            | Self::OneSampleWilcoxon { .. }
            | Self::OneSampleRatioT { .. }
            | Self::ShiftFunction
            | Self::YuenT => false,
        }
    }

    /// Return `true` for parametric/Gaussian (including lognormal and trimmed-*t*) methods and
    /// `false` for distribution-free rank, sign, EDF, or quantile shift methods.
    #[must_use]
    pub const fn is_gaussian(self) -> bool {
        match self {
            Self::UnpairedT
            | Self::WelchT
            | Self::PairedT
            | Self::RatioPairedT
            | Self::LognormalUnpairedT
            | Self::LognormalWelchT
            | Self::OneSampleT { .. }
            | Self::OneSampleRatioT { .. }
            | Self::YuenT
            | Self::PairedYuenT => true,
            Self::MannWhitneyU
            | Self::BrunnerMunzel
            | Self::WilcoxonSignedRank
            | Self::KolmogorovSmirnov
            | Self::OneSampleWilcoxon { .. }
            | Self::PairedSignTest
            | Self::ShiftFunction => false,
        }
    }

    /// Return `true` for one-sample location/ratio tests (`OneSampleT`, `OneSampleWilcoxon`,
    /// `OneSampleRatioT`) comparing one or more columns against a hypothetical reference constant.
    #[must_use]
    pub const fn is_one_sample(self) -> bool {
        match self {
            Self::OneSampleT { .. } | Self::OneSampleWilcoxon { .. } | Self::OneSampleRatioT { .. } => true,
            Self::UnpairedT
            | Self::WelchT
            | Self::PairedT
            | Self::RatioPairedT
            | Self::LognormalUnpairedT
            | Self::LognormalWelchT
            | Self::MannWhitneyU
            | Self::BrunnerMunzel
            | Self::WilcoxonSignedRank
            | Self::KolmogorovSmirnov
            | Self::PairedSignTest
            | Self::ShiftFunction
            | Self::YuenT
            | Self::PairedYuenT => false,
        }
    }
}

/// Target population estimand for paired trimmed-mean comparisons ([`TwoGroupMethod::PairedYuenT`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum PairedTrimmedEstimand {
    /// Trimmed mean of within-pair differences `d_i = x_i - y_i` (Tukey & McLaughlin 1963; Wilcox 2017; default).
    #[default]
    #[serde(alias = "within_pair_differences", alias = "within_pair", alias = "differences")]
    WithinPairDifferences,
    /// Difference between marginal trimmed means `mu_t(X) - mu_t(Y)` using Winsorized covariance / whole-pair resampling (Wilcox 2017, §5.9).
    #[serde(alias = "marginal_trimmed_means", alias = "marginal")]
    MarginalTrimmedMeans,
}

/// Scale unit for TOST equivalence bounds (`EquivalenceSpec`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum EquivalenceBoundsUnit {
    /// Bounds expressed in raw data units of the contrast (`mean_a - mean_b`, paired difference, or `mean - hypothetical`).
    #[default]
    #[serde(alias = "raw")]
    Raw,
    /// Standardized bounds expressed in Cohen's *d* units, converted to raw units via pooled SD (unpaired), SD of differences (paired), or sample SD (one-sample).
    #[serde(alias = "standardized", alias = "cohens_d", alias = "d")]
    Standardized,
}

/// Two One-Sided Tests (TOST) equivalence interval specification (Schuirmann 1987; Lakens 2017).
///
/// Tests $H_{01}: \Delta \le \text{lower}$ and $H_{02}: \Delta \ge \text{upper}$ at one-sided level
/// $\alpha = 1 - \text{confidence\_level}$, equivalent to checking whether the $(1 - 2\alpha)$
/// confidence interval lies strictly within $(\text{lower}, \text{upper})$.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EquivalenceSpec {
    /// Lower equivalence bound ($\Delta_L < \Delta_U$).
    pub lower: f64,
    /// Upper equivalence bound ($\Delta_U > \Delta_L$).
    pub upper: f64,
    /// Whether `lower` and `upper` are in raw data units or standardized SD units.
    #[serde(default)]
    pub unit: EquivalenceBoundsUnit,
    /// Optional user-supplied rationale explaining why these equivalence bounds were chosen (`SP3.5`, `SPD9`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl EquivalenceSpec {
    /// Construct an equivalence specification with explicit user-chosen bounds and unit (`SP3.5`).
    #[must_use]
    pub const fn new(lower: f64, upper: f64, unit: EquivalenceBoundsUnit) -> Self {
        Self { lower, upper, unit, reason: None }
    }

    /// Construct an unset UI draft placeholder (`NaN` bounds) so enabling TOST never prefills
    /// stock bounds (`SP3.5`, `SPD9`). Rejected by validation until the user enters finite `lower < upper`.
    #[must_use]
    pub const fn unset() -> Self {
        Self { lower: f64::NAN, upper: f64::NAN, unit: EquivalenceBoundsUnit::Raw, reason: None }
    }
}

const fn default_jzs_prior_scale_r() -> f64 {
    std::f64::consts::FRAC_1_SQRT_2
}

/// Configuration for the default two-sided Jeffreys–Zellner–Siow (JZS) Bayes factor on
/// one-sample, paired, and pooled unpaired *t*-tests (Rouder et al. 2009; Jeffreys 1961;
/// Ly, Verhagen & Wagenmakers 2016).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BayesFactorSpec {
    /// Cauchy prior scale `r > 0` on standardized effect size `delta` (default `sqrt(2) / 2 ≈ 0.7071`).
    #[serde(default = "default_jzs_prior_scale_r")]
    pub prior_scale_r: f64,
}

impl Default for BayesFactorSpec {
    fn default() -> Self {
        Self { prior_scale_r: default_jzs_prior_scale_r() }
    }
}

/// Explicit pre-specified hypothesis alternative for directional one-sample and two-group tests
/// (parametric *t*-tests and nonparametric rank/sign tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum AlternativeHypothesis {
    /// Two-sided alternative (`H_1: mean != mu0`, `mean_A != mean_B`, `GM != mu0`, `GM_A != GM_B`, `median != mu0`, `A != B`, or `p != 0.5`).
    #[default]
    #[serde(alias = "two_sided", alias = "two-sided")]
    TwoSided,
    /// Upper-tail one-sided alternative (`H_1: mean > mu0`, `mean_A - mean_B > 0`, `GM_A / GM_B > 1`, `median > mu0`, `A > B`, or for Brunner–Munzel `p = P(A < B) + 0.5 * P(A = B) > 0.5`).
    #[serde(alias = "greater")]
    Greater,
    /// Lower-tail one-sided alternative (`H_1: mean < mu0`, `mean_A - mean_B < 0`, `GM_A / GM_B < 1`, `median < mu0`, `A < B`, or for Brunner–Munzel `p = P(A < B) + 0.5 * P(A = B) < 0.5`).
    #[serde(alias = "less")]
    Less,
}

/// Two-group (or one-sample) hypothesis test specification (`Column` or `MultipleVariables` sheets).
///
/// Confidence intervals for mean differences, Hodges–Lehmann shifts, geometric mean ratios, and
/// noncentral-*t* standardized effect sizes (`d`, `g`, Glass's `Delta`) are evaluated at the parent
/// [`AnalysisSpec::confidence_level`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TwoGroupSpec {
    /// Parametric or nonparametric test kernel.
    pub method: TwoGroupMethod,
    /// `true` for a two-sided *p*-value; `false` for a one-sided *p*-value (prefer [`Self::alternative`] to specify direction in advance).
    pub two_tailed: bool,
    /// Explicit pre-specified directional alternative (`TwoSided`, `Greater`, or `Less`) for
    /// parametric *t*-tests and nonparametric rank/sign tests.
    ///
    /// When `None`, `two_tailed: true` selects [`AlternativeHypothesis::TwoSided`] and legacy
    /// `two_tailed: false` maps to the invariant upper-tail alternative
    /// [`AlternativeHypothesis::Greater`] (`t > 0`, i.e., `mean > mu0` / `median > mu0` or
    /// `A > B`, and `p > 0.5` for Brunner–Munzel), preventing post-hoc tail selection after
    /// observing the data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternative: Option<AlternativeHypothesis>,
    /// When `true`, computes standardized effect sizes (Cohen's `d`, Hedges' bias-corrected `g`, Glass's `Delta` with Steiger 2004 noncentral-*t* CIs on pooled `df = n_a + n_b - 2`, or rank-biserial / Cliff's `delta` for rank tests, plus `r^2`).
    pub compute_effect_sizes: bool,
    /// Zero-based two-level categorical grouping column index when running on a [`TableKind::MultipleVariables`] sheet; `None` on `Column` tables (or auto-selects the first binary categorical variable on `MultipleVariables`).
    #[serde(default)]
    pub mv_group_column: Option<usize>,
    /// Zero-based continuous outcome column index when running on a [`TableKind::MultipleVariables`] sheet; `None` on `Column` tables (or auto-selects the first continuous variable on `MultipleVariables`).
    #[serde(default)]
    pub mv_response_column: Option<usize>,
    /// When `true` (used by [`TwoGroupMethod::BrunnerMunzel`]), computes the studentized permutation *p*-value (Neubert & Brunner 2007) instead of the asymptotic Student-*t* approximation.
    #[serde(default, skip_serializing_if = "is_default")]
    pub permutation_p: bool,
    /// Optional Monte Carlo permutation budget (`100..=100_000`; default `10_000`) for [`TwoGroupMethod::BrunnerMunzel`] when `permutation_p` is `true` and exact combination enumeration `C(N, n_a)` exceeds this limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permutation_count: Option<u32>,
    /// Optional deterministic 64-bit RNG seed for Monte Carlo studentized permutation draws in [`TwoGroupMethod::BrunnerMunzel`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permutation_seed: Option<u64>,
    /// Optional Two One-Sided Tests (TOST) equivalence testing bounds for parametric *t*-tests (`UnpairedT`, `WelchT`, `PairedT`, `OneSampleT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equivalence: Option<EquivalenceSpec>,
    /// Optional deterministic bootstrap confidence interval specification for two-group location and effect-size contrasts (mean difference, median difference, Hedges' `g`, and Cliff's `delta`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bootstrap_ci: Option<BootstrapCiSpec>,
    /// Optional default two-sided JZS Bayes factor configuration (Rouder et al. 2009) for
    /// one-sample, paired, and pooled unpaired *t*-tests; unsupported for Welch unequal-variance
    /// *t*-tests and nonparametric tests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bayes_factor: Option<BayesFactorSpec>,
    /// Proportion trimmed from each tail in `[0.0, 0.5)` for [`TwoGroupMethod::YuenT`] and [`TwoGroupMethod::PairedYuenT`] (default `0.20`; Yuen 1974; Wilcox 2017).
    #[serde(default = "default_trim_proportion", skip_serializing_if = "is_default_trim_proportion")]
    pub trim_proportion: f64,
    /// Target population estimand for [`TwoGroupMethod::PairedYuenT`] (default [`PairedTrimmedEstimand::WithinPairDifferences`]).
    #[serde(default, skip_serializing_if = "is_default")]
    pub paired_trimmed_estimand: PairedTrimmedEstimand,
    /// Multiplicity adjustment applied across columns when a one-sample test
    /// ([`TwoGroupMethod::is_one_sample`]) evaluates `>= 2` columns simultaneously (`SP8.4`, `SP8.6`).
    ///
    /// Legacy saved files omitting this field deserialize as [`MultiplicitySpec::default`]
    /// (`MultiplicityMethod::None`, `SP4.3`). New multi-column one-sample analyses created via the
    /// desktop modal or engine commands default to [`super::MultiplicityMethod::HolmBonferroni`].
    #[serde(default, skip_serializing_if = "is_default")]
    pub multiplicity: MultiplicitySpec,
}

impl Default for TwoGroupSpec {
    fn default() -> Self {
        Self {
            method: TwoGroupMethod::WelchT,
            two_tailed: true,
            alternative: None,
            compute_effect_sizes: true,
            mv_group_column: None,
            mv_response_column: None,
            permutation_p: false,
            permutation_count: None,
            permutation_seed: None,
            equivalence: None,
            bootstrap_ci: None,
            bayes_factor: None,
            trim_proportion: DEFAULT_TRIM_PROPORTION,
            paired_trimmed_estimand: PairedTrimmedEstimand::default(),
            multiplicity: MultiplicitySpec::default(),
        }
    }
}

impl TwoGroupSpec {
    /// Resolve the pre-specified [`AlternativeHypothesis`] for parametric *t*-tests and
    /// nonparametric rank/sign tests.
    ///
    /// Returns `self.alternative` when present; otherwise migrates legacy `two_tailed: true` to
    /// [`AlternativeHypothesis::TwoSided`] and legacy `two_tailed: false` to the invariant
    /// upper-tail alternative [`AlternativeHypothesis::Greater`].
    #[must_use]
    pub const fn effective_alternative(&self) -> AlternativeHypothesis {
        match self.alternative {
            Some(alt) => alt,
            None => {
                if self.two_tailed {
                    AlternativeHypothesis::TwoSided
                } else {
                    AlternativeHypothesis::Greater
                }
            }
        }
    }

    /// Resolve the pre-specified [`AlternativeHypothesis`] for [`TwoGroupMethod::BrunnerMunzel`].
    ///
    /// Delegates to [`Self::effective_alternative`] (kept for backwards compatibility).
    #[must_use]
    pub const fn effective_brunner_munzel_alternative(&self) -> AlternativeHypothesis {
        self.effective_alternative()
    }

    /// Set [`Self::alternative`] while keeping the legacy [`Self::two_tailed`] flag consistent.
    ///
    /// Passing `None` resets to a two-sided test (`two_tailed = true`) rather than leaving a
    /// stale `two_tailed = false` flag that would silently flip to an upper-tail one-sided test.
    pub fn set_alternative(&mut self, alternative: Option<AlternativeHypothesis>) {
        self.alternative = alternative;
        self.two_tailed = !matches!(alternative, Some(AlternativeHypothesis::Greater | AlternativeHypothesis::Less));
    }

    /// Return `true` when [`Self::two_tailed`] and [`Self::alternative`] contradict each other
    /// (for example `two_tailed = true` with `alternative = Some(Less)` or `two_tailed = false`
    /// with `alternative = Some(TwoSided)`).
    #[must_use]
    pub const fn has_contradictory_tail_options(&self) -> bool {
        matches!(
            (self.two_tailed, self.alternative),
            (true, Some(AlternativeHypothesis::Greater | AlternativeHypothesis::Less)) | (false, Some(AlternativeHypothesis::TwoSided))
        )
    }
}

/// Bland-Altman method-comparison specification (`column_a` vs `column_b`; Bland & Altman 1986, 1999).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BlandAltmanSpec {
    /// Zero-based index of measurement method *A*.
    #[serde(default)]
    pub column_a: usize,
    /// Zero-based index of reference/comparison measurement method *B*.
    #[serde(default = "default_col_b")]
    pub column_b: usize,
    /// When `false`, evaluates absolute differences `A - B` vs pair averages `(A + B) / 2`; when `true`, evaluates percentage differences `100 * (A - B) / ((A + B) / 2)`. Limits of agreement are `bias ± z_{1 - alpha/2} * SD_diff` at [`AnalysisSpec::confidence_level`].
    #[serde(default)]
    pub percent_difference: bool,
    /// Explicit comparison mode on [`TableKind::Xy`] tables: `Some(true)` locks comparison to `X` versus `Y[xy_y_column.unwrap_or(0)]` regardless of whether additional `Y` data sets are added later, `Some(false)` compares `Y[column_a]` versus `Y[column_b]`, and `None` preserves legacy auto-selection (`X` vs `Y[xy_y_column.unwrap_or(0)]` when one `Y` data set exists, `Y[column_a]` vs `Y[column_b]` otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xy_compare_x_vs_y: Option<bool>,
    /// Zero-based `Y` data-set index (`XyTable::data_sets`) compared against `X` in XY X-vs-Y mode; defaults to `0` when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xy_y_column: Option<usize>,
}

impl BlandAltmanSpec {
    /// Zero-based `Y` data-set index compared against `X` in XY X-vs-Y mode (`0` when `xy_y_column` is `None`).
    #[must_use]
    pub const fn effective_xy_y_column(&self) -> usize {
        match self.xy_y_column {
            Some(idx) => idx,
            None => 0,
        }
    }
}

impl Default for BlandAltmanSpec {
    fn default() -> Self {
        Self { column_a: 0, column_b: 1, percent_difference: false, xy_compare_x_vs_y: None, xy_y_column: None }
    }
}

/// Lognormal or ratio transformation mode for row-wise [`MultipleRowTestsSpec`] comparisons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum LognormalRowTestMode {
    /// Analyze raw untransformed observations (default).
    #[default]
    #[serde(alias = "none")]
    None,
    /// Analyze natural-log-transformed strictly positive observations (`ln(Y)`) and back-transform geometric mean ratios.
    #[serde(alias = "lognormal")]
    Lognormal,
    /// Perform paired ratio *t*-tests on `ln(A / B)` across strictly positive matched subcolumns.
    #[serde(alias = "ratio_paired", alias = "ratio")]
    RatioPaired,
}

impl LognormalRowTestMode {
    /// Return `true` when `self` is [`Self::None`].
    #[must_use]
    pub const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }
}

/// Row-wise multiple two-group t-test or nonparametric comparison specification.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MultipleRowTestsSpec {
    /// When `true`, pairs replicates by subcolumn index (`PairedT` or `WilcoxonSignedRank`); when `false`, treats columns as independent samples (`UnpairedT`, `WelchT`, or `MannWhitneyU`).
    #[serde(default)]
    pub paired: bool,
    /// When `true`, runs nonparametric rank tests (`MannWhitneyU` or `WilcoxonSignedRank`) per row instead of parametric *t*-tests.
    #[serde(default)]
    pub nonparametric: bool,
    /// When `true` (and `!paired && !nonparametric`), pools within-row variance across the two groups (`Student` *t*); when `false` (default for new analyses), uses row-wise Welch–Satterthwaite *df*.
    ///
    /// Legacy saved projects and partial raw JSON specs omitting this field continue to deserialize as `true` via `default_true` (`SP4.3`).
    #[serde(default = "default_true")]
    pub assume_equal_sd: bool,
    /// Multiplicity or FDR procedure applied across the family of tested rows (commonly `BenjaminiHochbergFdr`, `TwoStageBkyFdr`, or `HolmSidak` for Volcano plots).
    #[serde(default = "MultiplicitySpec::fdr_default")]
    pub multiplicity: MultiplicitySpec,
    /// Optional lognormal or ratio-paired log-space transformation mode (defaults to `LognormalRowTestMode::None`).
    #[serde(default, skip_serializing_if = "LognormalRowTestMode::is_none")]
    pub lognormal_mode: LognormalRowTestMode,
}

impl MultipleRowTestsSpec {
    /// Whether each row compares matched pairs. The ratio-paired mode is paired whatever
    /// [`Self::paired`] says.
    #[must_use]
    pub const fn is_paired(&self) -> bool {
        self.paired || matches!(self.lognormal_mode, LognormalRowTestMode::RatioPaired)
    }
}

impl Default for MultipleRowTestsSpec {
    fn default() -> Self {
        Self {
            paired: false,
            nonparametric: false,
            assume_equal_sd: false,
            multiplicity: MultiplicitySpec::fdr_default(),
            lognormal_mode: LognormalRowTestMode::None,
        }
    }
}

/// Passing-Bablok nonparametric method-comparison regression specification (`x_column` vs `y_column`; Passing & Bablok 1983).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PassingBablokSpec {
    /// Zero-based column index of reference method *X*.
    #[serde(default)]
    pub x_column: usize,
    /// Zero-based column index of candidate method *Y*.
    #[serde(default = "default_col_b")]
    pub y_column: usize,
}

impl Default for PassingBablokSpec {
    fn default() -> Self {
        Self { x_column: 0, y_column: 1 }
    }
}

/// Multiplicity correction procedure for a standalone stack of *P* values (`R10.10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum PValueStackMethod {
    /// Single-step Bonferroni FWER bound `min(1, m * p)` (Dunn 1961).
    #[serde(alias = "bonferroni")]
    Bonferroni,
    /// Step-down Holm–Bonferroni FWER procedure `(m - i + 1) * p_(i)` (Holm 1979).
    #[serde(alias = "holm", alias = "holm_bonferroni", alias = "holm_1979")]
    HolmBonferroni,
    /// Step-up Hochberg FWER procedure `min_{j >= i} (m - j + 1) * p_(j)` (Hochberg 1988; Wright 1992), valid under independent or positively dependent tests (Sarkar & Chang 1997).
    #[serde(alias = "hochberg", alias = "hochberg_1988")]
    Hochberg,
    /// Closed-testing Hommel FWER procedure based on Simes' intersection test (Hommel 1988; Wright 1992), valid under independent or positively dependent tests (Sarkar 1998).
    #[serde(alias = "hommel", alias = "hommel_1988")]
    Hommel,
    /// Single-step Šídák FWER bound `1 - (1 - p)^m` (Šídák 1967).
    #[serde(alias = "sidak", alias = "šidák", alias = "šídák", alias = "sidak_1967")]
    Sidak,
    /// Step-down Holm–Šídák FWER procedure `1 - (1 - p_(i))^(m - i + 1)` (Holm 1979; Šídák 1967).
    #[serde(alias = "holm_sidak", alias = "holm_šidák", alias = "holm_šídák")]
    HolmSidak,
    /// Benjamini–Hochberg linear step-up FDR *q*-values (Benjamini & Hochberg 1995).
    #[default]
    #[serde(alias = "bh", alias = "BH", alias = "fdr", alias = "benjamini_hochberg", alias = "benjamini_hochberg_fdr", alias = "fdr_bh")]
    BenjaminiHochberg,
    /// Benjamini–Krieger–Yekutieli two-stage adaptive FDR *q*-values (Benjamini, Krieger, & Yekutieli 2006).
    #[serde(alias = "bky", alias = "two_stage_bky", alias = "two_stage_bky_fdr", alias = "benjamini_krieger_yekutieli", alias = "bky_2006")]
    TwoStageBky,
    /// Benjamini–Yekutieli harmonic-factor FDR *q*-values valid under arbitrary dependence (Benjamini & Yekutieli 2001).
    #[serde(alias = "by", alias = "BY", alias = "benjamini_yekutieli", alias = "benjamini_yekutieli_fdr", alias = "fdr_by")]
    BenjaminiYekutieli,
}

impl PValueStackMethod {
    /// All nine multiplicity procedures in canonical order.
    pub const ALL: [Self; 9] = [
        Self::Bonferroni,
        Self::HolmBonferroni,
        Self::Hochberg,
        Self::Hommel,
        Self::Sidak,
        Self::HolmSidak,
        Self::BenjaminiHochberg,
        Self::TwoStageBky,
        Self::BenjaminiYekutieli,
    ];

    /// Whether this procedure controls the false discovery rate (FDR, emitting *q*-values)
    /// rather than the family-wise error rate (FWER, emitting adjusted *P* values).
    #[must_use]
    pub const fn is_fdr(self) -> bool {
        matches!(self, Self::BenjaminiHochberg | Self::TwoStageBky | Self::BenjaminiYekutieli)
    }

    /// Canonical short display label for result tables and methods reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Bonferroni => "Bonferroni",
            Self::HolmBonferroni => "Holm (1979)",
            Self::Hochberg => "Hochberg (1988)",
            Self::Hommel => "Hommel (1988)",
            Self::Sidak => "Šídák (1967)",
            Self::HolmSidak => "Holm–Šídák",
            Self::BenjaminiHochberg => "Benjamini–Hochberg (1995)",
            Self::TwoStageBky => "Benjamini–Krieger–Yekutieli two-stage (2006)",
            Self::BenjaminiYekutieli => "Benjamini–Yekutieli (2001)",
        }
    }
}

fn default_pvalue_stack_threshold() -> f64 {
    0.05
}

/// Specification for standalone multiplicity adjustment of a stack of raw *P* values (`R10.10`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PValueStackSpec {
    /// Multiplicity correction / FDR procedure.
    #[serde(default)]
    pub method: PValueStackMethod,
    /// Family-wise significance level (`alpha` for FWER) or desired FDR (`Q` for FDR), in `(0.0, 1.0)`.
    #[serde(default = "default_pvalue_stack_threshold")]
    pub threshold: f64,
    /// Optional 0-based column index used only when `AnalysisSpec::selected_data_sets` is empty
    /// (conflicting explicit `column` and `selected_data_sets` fails cleanly).
    #[serde(default)]
    pub column: Option<usize>,
}

impl Default for PValueStackSpec {
    fn default() -> Self {
        Self { method: PValueStackMethod::default(), threshold: default_pvalue_stack_threshold(), column: None }
    }
}

/// Centre used for the absolute deviations `|x_ij - c_i|` in a standalone Levene-type
/// homogeneity-of-variance test (`R19.2`; `crates/stats::variance_homogeneity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum LeveneCenter {
    /// Group mean `c_i = mean(x_i)` (Levene 1960; Olkin et al., *Contributions to Probability and Statistics*, pp. 278–292).
    #[serde(alias = "mean", alias = "levene", alias = "levene_mean")]
    Mean,
    /// Group median `c_i = median(x_i)` (Brown & Forsythe 1974, *JASA* 69(346):364–367), robust to skewed
    /// and heavy-tailed data and therefore the default.
    #[default]
    #[serde(alias = "median", alias = "brown_forsythe", alias = "levene_median")]
    Median,
}

impl LeveneCenter {
    /// Both centring choices in display order (default first).
    pub const ALL: [Self; 2] = [Self::Median, Self::Mean];

    /// Canonical method label for result tables, methods reports, and parameter dialogs.
    #[must_use]
    pub const fn method_label(self) -> &'static str {
        match self {
            Self::Mean => "Levene (mean-centered)",
            Self::Median => "Brown-Forsythe (median-centered Levene)",
        }
    }

    /// Short lowercase centre name (`"mean"` or `"median"`).
    #[must_use]
    pub const fn center_name(self) -> &'static str {
        match self {
            Self::Mean => "mean",
            Self::Median => "median",
        }
    }
}

/// Bin-width selection rule for standalone [`FrequencyDistributionSpec`] and [`crate::HistogramSpec`].
///
/// Automatic rules follow Sturges (1926), Scott (1979), and Freedman & Diaconis (1981).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum FrequencyBinningRule {
    /// Sturges' rule (`k = ceil(log2(n)) + 1`; Sturges 1926).
    #[serde(alias = "sturges", alias = "auto_sturges")]
    AutoSturges,
    /// Scott's normal-reference rule (`h = 3.5 * s * n^(-1/3)`; Scott 1979).
    #[serde(alias = "scott", alias = "auto_scott")]
    AutoScott,
    /// Freedman–Diaconis interquartile-range rule (`h = 2 * IQR * n^(-1/3)`; Freedman & Diaconis 1981; default).
    #[default]
    #[serde(alias = "fd", alias = "freedman_diaconis", alias = "auto_fd", alias = "auto_freedman_diaconis")]
    AutoFreedmanDiaconis,
    /// Explicit positive uniform bin width (`width > 0`).
    #[serde(alias = "explicit", alias = "explicit_width", alias = "fixed_width")]
    ExplicitWidth {
        /// Strict positive width of every uniform bin in data units.
        width: f64,
    },
}

/// Output scale reported by [`FrequencyDistributionSpec`] and plotted by [`crate::HistogramSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum FrequencyOutputMode {
    /// Raw observation counts per bin (`c_j`; default).
    #[default]
    #[serde(alias = "counts", alias = "count", alias = "frequency")]
    Counts,
    /// Relative frequency per bin (`c_j / N`, summing to `1.0`).
    #[serde(alias = "relative_frequency", alias = "relative", alias = "fraction", alias = "proportions")]
    RelativeFrequency,
    /// Percentage per bin (`100 * c_j / N`, summing to `100.0`).
    #[serde(alias = "percentages", alias = "percentage", alias = "percent")]
    Percentages,
    /// Probability density per bin (`c_j / (N * w_j)`, integrating to `1.0`).
    #[serde(alias = "density", alias = "probability_density")]
    Density,
    /// Cumulative observation counts up to each bin upper edge (`<= e_{j+1}`).
    #[serde(alias = "cumulative_counts", alias = "cumulative_count")]
    CumulativeCounts,
    /// Cumulative relative frequency up to each bin upper edge (`ecdf(e_{j+1})` in `[0, 1]`).
    #[serde(alias = "cumulative_frequency", alias = "cumulative_relative", alias = "cumulative_fraction", alias = "ecdf")]
    CumulativeFrequency,
    /// Cumulative percentage up to each bin upper edge (`100 * ecdf(e_{j+1})` in `[0, 100]`).
    #[serde(alias = "cumulative_percentages", alias = "cumulative_percentage", alias = "cumulative_percent")]
    CumulativePercentages,
}

impl FrequencyOutputMode {
    /// Return `true` when this output mode reports cumulative values.
    #[must_use]
    pub const fn is_cumulative(self) -> bool {
        matches!(self, Self::CumulativeCounts | Self::CumulativeFrequency | Self::CumulativePercentages)
    }

    /// Map a non-cumulative mode to its cumulative counterpart (leaving cumulative modes unchanged).
    #[must_use]
    pub const fn to_cumulative(self) -> Self {
        match self {
            Self::Counts | Self::CumulativeCounts => Self::CumulativeCounts,
            Self::RelativeFrequency | Self::Density | Self::CumulativeFrequency => Self::CumulativeFrequency,
            Self::Percentages | Self::CumulativePercentages => Self::CumulativePercentages,
        }
    }

    /// Map a cumulative mode to its non-cumulative counterpart (leaving non-cumulative modes unchanged).
    #[must_use]
    pub const fn to_non_cumulative(self) -> Self {
        match self {
            Self::Counts | Self::CumulativeCounts => Self::Counts,
            Self::RelativeFrequency | Self::CumulativeFrequency => Self::RelativeFrequency,
            Self::Density => Self::Density,
            Self::Percentages | Self::CumulativePercentages => Self::Percentages,
        }
    }

    /// Map this mode to cumulative when `cumulative` is `true`, or non-cumulative when `false`.
    #[must_use]
    pub const fn with_cumulative(self, cumulative: bool) -> Self {
        if cumulative { self.to_cumulative() } else { self.to_non_cumulative() }
    }

    /// Human-readable axis and column label for this output mode.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Counts => "Number of values",
            Self::RelativeFrequency => "Relative frequency",
            Self::Percentages => "Percentage (%)",
            Self::Density => "Density",
            Self::CumulativeCounts => "Cumulative count",
            Self::CumulativeFrequency => "Cumulative frequency",
            Self::CumulativePercentages => "Cumulative percentage (%)",
        }
    }
}

fn default_frequency_aggregation() -> SubcolumnAggregation {
    SubcolumnAggregation::PooledGrandSample
}

/// Standalone frequency distribution & histogram binning specification.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FrequencyDistributionSpec {
    /// Bin-width selection rule (Sturges, Scott, Freedman–Diaconis, or explicit bin width).
    #[serde(default)]
    pub binning_rule: FrequencyBinningRule,
    /// Optional explicit center of the first bin (`None` derives bin range automatically from data).
    #[serde(default)]
    pub first_bin_center: Option<f64>,
    /// Optional explicit center of the last bin (`None` derives bin range automatically from data).
    #[serde(default)]
    pub last_bin_center: Option<f64>,
    /// Output scale reported in the primary frequency table and analyzable XY dataset.
    #[serde(default)]
    pub output_mode: FrequencyOutputMode,
    /// When `true`, evaluates a fitted Gaussian density or CDF overlay curve from each series' sample mean and SD.
    #[serde(default)]
    pub overlay_gaussian: bool,
    /// How multi-subcolumn replicates on `XY` / `Grouped` tables are collapsed prior to binning.
    #[serde(default = "default_frequency_aggregation")]
    pub aggregation: SubcolumnAggregation,
    /// When `true`, automatically creates a linked [`crate::GraphKind::Histogram`] sheet when run via engine commands.
    #[serde(default = "default_true")]
    pub create_histogram_graph: bool,
}

impl Default for FrequencyDistributionSpec {
    fn default() -> Self {
        Self {
            binning_rule: FrequencyBinningRule::AutoFreedmanDiaconis,
            first_bin_center: None,
            last_bin_center: None,
            output_mode: FrequencyOutputMode::Counts,
            overlay_gaussian: false,
            aggregation: SubcolumnAggregation::PooledGrandSample,
            create_histogram_graph: true,
        }
    }
}

/// Standalone Levene / Brown–Forsythe homogeneity-of-variance test over the selected columns of a
/// raw-replicate `Column` or `MultipleVariables` table (`R19.2`).
///
/// Each selected column is one group; the test is a one-way ANOVA *F* on `|x_ij - c_i|`
/// (Levene 1960; Brown & Forsythe 1974).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct LeveneTestSpec {
    /// Deviation centre (default [`LeveneCenter::Median`], the Brown–Forsythe variant).
    #[serde(default)]
    pub center: LeveneCenter,
}

const fn default_cr_primary_event_code() -> f64 {
    1.0
}

/// One-way multivariate analysis of variance (MANOVA) specification (`crates/stats::manova`).
///
/// Computes hypothesis (`H`) and error (`E`) SSCP matrices, Pillai's trace, Wilks' Lambda,
/// Hotelling–Lawley trace, and Roy's largest root with exact/Rao *F* approximations alongside
/// univariate one-way ANOVA summaries (Pillai 1955; Wilks 1932; Rao 1951; Rencher 2002).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ManovaSpec {
    /// Optional zero-based categorical grouping column index on `MultipleVariables` tables;
    /// `None` auto-selects the first categorical column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_column: Option<usize>,
    /// Ordered zero-based numeric response variable column indices (`>= 2`); when empty, uses
    /// `AnalysisSpec::selected_data_sets` or auto-selects all numeric columns other than `group_column`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub response_columns: Vec<usize>,
}

/// Competing-risks Aalen–Johansen cumulative incidence function (CIF) and Gray's *K*-sample
/// weighted log-rank test specification (`crates/stats::competing_risks`; Aalen & Johansen 1978;
/// Gray 1988; Fine & Gray 1999).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CompetingRisksSpec {
    /// Optional zero-based elapsed-time column index on `MultipleVariables` tables (`None` auto-selects first continuous column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_column: Option<usize>,
    /// Optional zero-based event status code column index on `MultipleVariables` tables (`None` auto-selects second numeric column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_column: Option<usize>,
    /// Optional zero-based categorical grouping column index on `MultipleVariables` tables (`None` auto-selects first categorical column if present, or analyzes a single pooled cohort).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_column: Option<usize>,
    /// Numeric status code denoting right-censoring (default `0.0`).
    #[serde(default)]
    pub censored_code: f64,
    /// Numeric status code denoting the primary event of interest (default `1.0`).
    #[serde(default = "default_cr_primary_event_code")]
    pub primary_event_code: f64,
    /// Optional explicit numeric code denoting competing events; `None` treats any finite status code
    /// other than `censored_code` and `primary_event_code` as a competing event (standard convention: `2`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub competing_event_code: Option<f64>,
    /// Finite Gray (1988) weight exponent `rho` (default `0.0` for unweighted Gray test; `rho > 0` weights early
    /// differences, `rho < 0` late ones).
    #[serde(default)]
    pub gray_rho: f64,
    /// When `true` (default), computes asymmetrical complementary log-log confidence intervals
    /// bounded in `[0, 1]`; when `false`, uses symmetric linear CIs clamped to `[0, 1]`.
    #[serde(default = "default_true")]
    pub log_log_ci: bool,
}

impl Default for CompetingRisksSpec {
    fn default() -> Self {
        Self {
            time_column: None,
            status_column: None,
            group_column: None,
            censored_code: 0.0,
            primary_event_code: default_cr_primary_event_code(),
            competing_event_code: None,
            gray_rho: 0.0,
            log_log_ci: true,
        }
    }
}

/// Stratified `2 × 2 × K` Cochran–Mantel–Haenszel contingency specification (`crates/stats::categorical`;
/// Mantel & Haenszel 1959; Robins, Breslow & Greenland 1986; Tarone 1985).
///
/// Accepts either `MultipleVariables` tables (exposure/row, outcome/column, stratum, plus optional
/// frequency count column) or `Contingency` tables with `4` columns `[a, b, c, d]` where each row
/// represents one `2 × 2` stratum.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CmhSpec {
    /// When `true` (default), applies Mantel–Haenszel's `0.5` continuity correction as the primary CMH test
    /// (both continuity-corrected and uncorrected statistics are always reported).
    #[serde(default = "default_true")]
    pub continuity_correction: bool,
    /// Optional zero-based binary exposure (row) column index on `MultipleVariables` tables (`None` auto-selects first categorical column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure_column: Option<usize>,
    /// Optional zero-based binary outcome (column) column index on `MultipleVariables` tables (`None` auto-selects second categorical column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome_column: Option<usize>,
    /// Optional zero-based stratum grouping column index on `MultipleVariables` tables (`None` auto-selects third categorical column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stratum_column: Option<usize>,
    /// Optional zero-based non-negative integer frequency/count column index on `MultipleVariables` tables;
    /// `None` treats each row as a single subject (`count = 1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_column: Option<usize>,
}

impl Default for CmhSpec {
    fn default() -> Self {
        Self { continuity_correction: true, exposure_column: None, outcome_column: None, stratum_column: None, count_column: None }
    }
}

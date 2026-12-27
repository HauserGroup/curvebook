//! Exact statistical power, sample-size, and minimum-detectable-effect calculation engine (`R8.7`).
//!
//! Backed by tail-safe noncentral *t*, noncentral *F*, noncentral chi-square, and normal
//! distributions from [`curvebook_math::dist`], plus Brent-Dekker root finding from
//! [`curvebook_math::roots`].
//!
//! Supported test families ([`PowerTestFamily`]):
//! 1. `TwoSampleUnpairedT`: equal or unequal allocation ratio `k = n2 / n1`, Cohen's `d` or raw group means & pooled SD.
//! 2. `TwoSamplePairedT`: direct paired `d_z` / `(mean_diff, sd_d)` or group SD + within-pair correlation `r` via `sigma_d = sigma * sqrt(2 * (1 - r))`.
//! 3. `OneSampleT`: single-sample Student *t*-test against `mu_0`.
//! 4. `OneWayAnova`: balanced `k >= 2` groups, Cohen's `f` or group means & within-group SD (`lambda = k * n * f^2`).
//! 5. `TwoProportions`: normal approximation (`PooledNullUnpooledAlt` Fleiss/G*Power, `Unpooled` Wald, or `CohensH` arcsine) with optional continuity correction.
//! 6. `Correlation`: Pearson `r` vs `H0: r_0 = 0` (Fisher *z*, R `pwr.r.test` hybrid, or conditional *t*-transform).
//! 7. `ChiSquare`: goodness-of-fit / contingency test parameterized by Cohen's `w` and `df`.
//! 8. `SimpleLinearRegression`: slope *t*-test / `u = 1` *F*-test parameterized by Cohen's `f^2 = R^2 / (1 - R^2)`, `R^2`, or `(beta1, sigma_x, sigma_eps)` (`lambda = n * f^2`, `df = n - 2`).
//! 9. `LogRankSurvival`: two-arm log-rank survival comparison parameterized by hazard ratio `HR`, allocation ratio `k = n2 / n1`, and optional arm event probabilities via Schoenfeld (1983) or Freedman (1982).
//!
//! Effect-size conventions (`d`, `d_z`, `f`, `h`, `r`, `w`, `f^2`) and the noncentrality parameters
//! follow Cohen (1988); *t*-test power via the noncentral *t* follows Owen (1965); log-rank
//! survival power follows Schoenfeld (1983), Freedman (1982), and Collett (2015). Per-family
//! sources are cited on the evaluators below in short `Author (Year)` form.
//!
//! References:
//! - Chow, S.-C., Shao, J., & Wang, H. (2008). *Sample Size Calculations in Clinical Research*
//!   (2nd ed.). Chapman & Hall/CRC.
//! - Cohen, J. (1988). *Statistical Power Analysis for the Behavioral Sciences* (2nd ed.).
//!   Lawrence Erlbaum Associates.
//! - Collett, D. (2015). *Modelling Survival Data in Medical Research* (3rd ed., Ch. 10).
//!   Chapman & Hall/CRC.
//! - Fisher, R. A. (1921). On the "probable error" of a coefficient of correlation deduced from a
//!   small sample. *Metron*, 1, 3-32.
//! - Fleiss, J. L., Levin, B., & Paik, M. C. (2003). *Statistical Methods for Rates and Proportions*
//!   (3rd ed.). Wiley.
//! - Fleiss, J. L., Tytun, A., & Ury, H. K. (1980). A simple approximation for calculating sample
//!   sizes for comparing independent proportions. *Biometrics*, 36(2), 343-346. doi:10.2307/2529990.
//! - Freedman, L. S. (1982). Tables of the number of patients required in clinical trials using
//!   the logrank test. *Statistics in Medicine*, 1(2), 121-129. doi:10.1002/sim.4780010204.
//! - Jan, S.-L., & Shieh, G. (2011). Optimal sample sizes for Welch's test under various
//!   allocation and cost considerations. *Behavior Research Methods*, 43(4), 1098-1106.
//!   doi:10.3758/s13428-011-0095-7.
//! - Moser, B. K., Stevens, G. R., & Watts, C. L. (1989). The two-sample *t* test versus
//!   Satterthwaite's approximate *F* test. *Communications in Statistics - Theory and Methods*,
//!   18(11), 3963-3975. doi:10.1080/03610928908830135.
//! - Owen, D. B. (1965). The power of Student's t-test. *Journal of the American Statistical
//!   Association*, 60(309), 320-333. doi:10.2307/2283156.
//! - Schoenfeld, D. A. (1983). Sample-size formula for the proportional-hazards regression model.
//!   *Biometrics*, 39(2), 499-503. doi:10.2307/2531021.

mod context;
mod evaluators;
mod sheet;
mod solvers;
#[cfg(test)]
mod tests;

pub use crate::retrodesign::{
    DEFAULT_RANGE_SWEEP_POINTS, DesignAnalysisOutcome, DesignAnalysisSummary, DesignCurvePoint, MAX_RANGE_SWEEP_POINTS, RetrodesignPoint,
    design_analysis_supports_family, retrodesign, retrodesign_range,
};
pub use curvebook_doc::{
    CorrelationPowerMethod, PowerEffectSpec, PowerOneSidedDirection as OneSidedDirection, PowerSolveTarget, PowerTailMode as TailMode,
    PowerTestFamily, SurvivalPowerMethod, TwoProportionsMethod,
};
pub use sheet::{compute_power_curve, compute_sensitivity_table, power_request_from_doc_spec, run_power_analysis, solve_power};

use curvebook_math::roots::RootOptions;
use curvebook_math::sum::SummaryMoments;
use serde::{Deserialize, Serialize};

use curvebook_stats_core::error::StatsError;

pub(super) const MAX_CONTINUOUS_N: f64 = 1e12;
pub(super) const MIN_WELCH_CONTINUOUS_N: f64 = 2.0;
pub(super) const MIN_ALLOCATION_RATIO: f64 = 1e-6;
pub(super) const MAX_ALLOCATION_RATIO: f64 = 1e6;
pub(super) const MAX_ANOVA_GROUPS: usize = 10_000;
pub(super) const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0; // 2^53 - 1
pub(super) const MAX_DISCRETE_VERIFY_STEPS: usize = 100_000;
/// Maximum number of integer sample-size points evaluated by [`compute_power_curve`].
pub const MAX_POWER_CURVE_POINTS: usize = 10_000;
pub(super) const ROOT_TOL: RootOptions = RootOptions { rel_tol: 1e-12, abs_tol: 1e-12, max_iters: 128 };
pub(super) const DEFAULT_SENSITIVITY_ALPHAS: &[f64] = &[0.10, 0.05, 0.01, 0.001];
pub(super) const DEFAULT_SENSITIVITY_POWERS: &[f64] = &[0.70, 0.80, 0.90, 0.95];

// ============================================================================
// Domain Model & Configuration Types
// ============================================================================

/// Typed input specification for [`solve_power`], [`compute_power_curve`], and [`compute_sensitivity_table`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerAnalysisRequest {
    /// Hypothesis test family (`TwoSampleUnpairedT`, `TwoProportions`, `OneWayAnova`, etc.).
    pub family: PowerTestFamily,
    /// Target unknown solved by `solve_power` (`SampleSize`, `Power`, or `DetectableEffect`).
    pub solve_target: PowerSolveTarget,
    /// Two-sided vs one-sided directional alternative test tail.
    pub tail_mode: TailMode,
    /// Significance level `alpha` in `(0, 1)` (default `0.05`).
    pub alpha: f64,
    /// Target statistical power `1 - beta` in `(0, 1)` (default `Some(0.80)`).
    pub target_power: Option<f64>,
    /// Primary sample size (`n1` per group for 2-group/ANOVA; total `N` for single-sample/correlation/chi2/regression).
    pub sample_size: Option<f64>,
    /// Optional explicit second-group sample size `n2` for two-sample designs.
    pub sample_size_group2: Option<f64>,
    /// Allocation ratio `k = n2 / n1 > 0` for two-sample designs when `sample_size_group2` is `None`.
    pub allocation_ratio: f64,
    /// Effect-size parameterization.
    pub effect: PowerEffectSpec,
    /// Group count `k >= 2` for `OneWayAnova` (inferred from `GroupMeansAndSd` when `None`).
    pub num_groups: Option<usize>,
    /// Degrees of freedom `df > 0` for `ChiSquare` (default `1.0`).
    pub chi_square_df: f64,
    /// Variance / SE convention for `TwoProportions` (default `PooledNullUnpooledAlt`).
    pub two_proportions_mode: TwoProportionsMethod,
    /// Yates / Fleiss continuity correction for `TwoProportions` normal approximations: shrinks
    /// `|p1 - p2|` by `(1/n1 + 1/n2) / 2` as in Fleiss, Tytun & Ury (1980).
    pub continuity_correction: bool,
    /// Power-curve convention for `Correlation` (default `FisherZ`).
    pub correlation_method: CorrelationPowerMethod,
    /// Survival required-events approximation formula (`Schoenfeld` or `Freedman`) for [`PowerTestFamily::LogRankSurvival`].
    #[serde(default)]
    pub survival_method: SurvivalPowerMethod,
    /// Optional target or available total event count `D > 0` for [`PowerTestFamily::LogRankSurvival`].
    #[serde(default)]
    pub target_events: Option<f64>,
    /// Optional cumulative event probability `p_E1 in (0, 1]` in arm 1 for [`PowerTestFamily::LogRankSurvival`].
    #[serde(default)]
    pub event_prob_group1: Option<f64>,
    /// Optional cumulative event probability `p_E2 in (0, 1]` in arm 2 for [`PowerTestFamily::LogRankSurvival`].
    #[serde(default)]
    pub event_prob_group2: Option<f64>,
    /// Optional single assumed true effect *D* (from outside this study) for Gelman & Carlin (2014)
    /// design analysis (Type S error rate and exaggeration ratio).
    #[serde(default)]
    pub assumed_true_effect: Option<f64>,
    /// Optional plausible range `[D_min, D_max]` of assumed true effects (from outside this study)
    /// for Gelman & Carlin (2014) design analysis.
    #[serde(default)]
    pub assumed_true_effect_range: Option<[f64; 2]>,
    /// Optional user-entered source/provenance label for the assumed true effect.
    #[serde(default)]
    pub assumed_effect_source: Option<String>,
}

impl Default for PowerAnalysisRequest {
    fn default() -> Self {
        Self {
            family: PowerTestFamily::TwoSampleUnpairedT,
            solve_target: PowerSolveTarget::SampleSize,
            tail_mode: TailMode::TwoSided,
            alpha: 0.05,
            target_power: Some(0.80),
            sample_size: None,
            sample_size_group2: None,
            allocation_ratio: 1.0,
            effect: PowerEffectSpec::Unspecified,
            num_groups: None,
            chi_square_df: 1.0,
            two_proportions_mode: TwoProportionsMethod::PooledNullUnpooledAlt,
            continuity_correction: false,
            correlation_method: CorrelationPowerMethod::FisherZ,
            survival_method: SurvivalPowerMethod::Schoenfeld,
            target_events: None,
            event_prob_group1: None,
            event_prob_group2: None,
            assumed_true_effect: None,
            assumed_true_effect_range: None,
            assumed_effect_source: None,
        }
    }
}

impl PowerAnalysisRequest {
    /// Construct a default `SampleSize` request for `family` at `alpha = 0.05`, `power = 0.80`, two-sided.
    #[must_use]
    pub fn new(family: PowerTestFamily) -> Self {
        Self { family, ..Self::default() }
    }

    /// Construct an unpaired *t*-test sample-size request from Cohen's `d`.
    #[must_use]
    pub fn unpaired_t(d: f64, alpha: f64, target_power: f64) -> Self {
        Self {
            family: PowerTestFamily::TwoSampleUnpairedT,
            alpha,
            target_power: Some(target_power),
            effect: PowerEffectSpec::Standardized(d),
            ..Self::default()
        }
    }

    /// Construct a paired *t*-test sample-size request from standardized paired effect `d_z`.
    #[must_use]
    pub fn paired_t(dz: f64, alpha: f64, target_power: f64) -> Self {
        Self {
            family: PowerTestFamily::TwoSamplePairedT,
            alpha,
            target_power: Some(target_power),
            effect: PowerEffectSpec::Standardized(dz),
            ..Self::default()
        }
    }

    /// Construct a paired *t*-test sample-size request from mean difference, common SD `sigma`,
    /// and within-pair correlation `r` (`sigma_d = sigma * sqrt(2 * (1 - r))`).
    #[must_use]
    pub fn paired_t_correlated(mean_diff: f64, sd: f64, correlation_r: f64, alpha: f64, target_power: f64) -> Self {
        Self {
            family: PowerTestFamily::TwoSamplePairedT,
            alpha,
            target_power: Some(target_power),
            effect: PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2: None, within_pair_correlation: Some(correlation_r) },
            ..Self::default()
        }
    }

    /// Construct a one-sample *t*-test sample-size request from Cohen's `d`.
    #[must_use]
    pub fn one_sample_t(d: f64, alpha: f64, target_power: f64) -> Self {
        Self {
            family: PowerTestFamily::OneSampleT,
            alpha,
            target_power: Some(target_power),
            effect: PowerEffectSpec::Standardized(d),
            ..Self::default()
        }
    }

    /// Construct a balanced one-way ANOVA sample-size request for `num_groups >= 2` and Cohen's `f`.
    #[must_use]
    pub fn one_way_anova(num_groups: usize, f: f64, alpha: f64, target_power: f64) -> Self {
        Self {
            family: PowerTestFamily::OneWayAnova,
            alpha,
            target_power: Some(target_power),
            num_groups: Some(num_groups),
            effect: PowerEffectSpec::Standardized(f),
            ..Self::default()
        }
    }

    /// Construct a two-proportions sample-size request for `(p1, p2)`.
    #[must_use]
    pub fn two_proportions(p1: f64, p2: f64, alpha: f64, target_power: f64) -> Self {
        Self {
            family: PowerTestFamily::TwoProportions,
            alpha,
            target_power: Some(target_power),
            effect: PowerEffectSpec::TwoProportions { p1, p2 },
            ..Self::default()
        }
    }

    /// Construct a Pearson correlation sample-size request against `H0: r = 0`.
    #[must_use]
    pub fn correlation(r: f64, alpha: f64, target_power: f64) -> Self {
        Self {
            family: PowerTestFamily::Correlation,
            alpha,
            target_power: Some(target_power),
            effect: PowerEffectSpec::Standardized(r),
            ..Self::default()
        }
    }

    /// Construct a chi-square goodness-of-fit / contingency sample-size request from Cohen's `w` and `df`.
    #[must_use]
    pub fn chi_square(w: f64, df: f64, alpha: f64, target_power: f64) -> Self {
        Self {
            family: PowerTestFamily::ChiSquare,
            alpha,
            target_power: Some(target_power),
            chi_square_df: df,
            effect: PowerEffectSpec::Standardized(w),
            ..Self::default()
        }
    }

    /// Construct a simple linear regression (`u = 1`) sample-size request from Cohen's `f^2`.
    #[must_use]
    pub fn simple_linear_regression(f2: f64, alpha: f64, target_power: f64) -> Self {
        Self {
            family: PowerTestFamily::SimpleLinearRegression,
            alpha,
            target_power: Some(target_power),
            effect: PowerEffectSpec::Standardized(f2),
            ..Self::default()
        }
    }

    /// Construct a two-arm log-rank survival sample-size request from hazard ratio `HR = lambda_2 / lambda_1`.
    #[must_use]
    pub fn log_rank_survival(hazard_ratio: f64, alpha: f64, target_power: f64) -> Self {
        Self {
            family: PowerTestFamily::LogRankSurvival,
            alpha,
            target_power: Some(target_power),
            effect: PowerEffectSpec::HazardRatio { hazard_ratio, event_prob_group1: None, event_prob_group2: None },
            ..Self::default()
        }
    }

    /// Set the unknown quantity solved by [`solve_power`] (`SampleSize`, `Power`, or `DetectableEffect`).
    #[must_use]
    pub const fn with_target(mut self, target: PowerSolveTarget) -> Self {
        self.solve_target = target;
        self
    }

    /// Set the alternative hypothesis tail mode (`TwoSided` or directional `OneSided`).
    #[must_use]
    pub const fn with_tail(mut self, tail_mode: TailMode) -> Self {
        self.tail_mode = tail_mode;
        self
    }

    /// Set the Type I error significance threshold `alpha` in `(0, 1)`.
    #[must_use]
    pub const fn with_alpha(mut self, alpha: f64) -> Self {
        self.alpha = alpha;
        self
    }

    /// Set the target statistical power `1 - beta` in `(0, 1)`.
    #[must_use]
    pub const fn with_target_power(mut self, target_power: f64) -> Self {
        self.target_power = Some(target_power);
        self
    }

    /// Set the primary sample size (`n1` per group or total `N`, continuous or integer).
    #[must_use]
    pub const fn with_sample_size(mut self, n: f64) -> Self {
        self.sample_size = Some(n);
        self
    }

    /// Set an explicit second-group sample size `n2` for two-sample designs.
    #[must_use]
    pub const fn with_sample_size_group2(mut self, n2: f64) -> Self {
        self.sample_size_group2 = Some(n2);
        self
    }

    /// Set the allocation ratio `k = n2 / n1 > 0` used when `sample_size_group2` is `None`.
    #[must_use]
    pub const fn with_allocation_ratio(mut self, ratio: f64) -> Self {
        self.allocation_ratio = ratio;
        self
    }

    /// Set the effect-size parameterization (`Standardized`, `MeanDiffAndSd`, `TwoProportions`, etc.).
    #[must_use]
    pub fn with_effect(mut self, effect: PowerEffectSpec) -> Self {
        self.effect = effect;
        self
    }

    /// Set the group count `k >= 2` for `OneWayAnova` designs.
    #[must_use]
    pub const fn with_num_groups(mut self, k: usize) -> Self {
        self.num_groups = Some(k);
        self
    }

    /// Set the chi-square test degrees of freedom `df > 0` for `ChiSquare` designs.
    #[must_use]
    pub const fn with_chi_square_df(mut self, df: f64) -> Self {
        self.chi_square_df = df;
        self
    }

    /// Set the variance / SE approximation method used for `TwoProportions`.
    #[must_use]
    pub const fn with_two_proportions_mode(mut self, mode: TwoProportionsMethod) -> Self {
        self.two_proportions_mode = mode;
        self
    }

    /// Enable or disable Yates/Fleiss continuity correction for normal-approx `TwoProportions`.
    #[must_use]
    pub const fn with_continuity_correction(mut self, enabled: bool) -> Self {
        self.continuity_correction = enabled;
        self
    }

    /// Set the power calculation method for `Correlation` (`FisherZ`, `ExactTTransform`, etc.).
    #[must_use]
    pub const fn with_correlation_method(mut self, method: CorrelationPowerMethod) -> Self {
        self.correlation_method = method;
        self
    }

    /// Set the survival required-events formula (`Schoenfeld` or `Freedman`) for `LogRankSurvival`.
    #[must_use]
    pub const fn with_survival_method(mut self, method: SurvivalPowerMethod) -> Self {
        self.survival_method = method;
        self
    }

    /// Set a target or available total event count `D > 0` for `LogRankSurvival`.
    #[must_use]
    pub const fn with_target_events(mut self, events: f64) -> Self {
        self.target_events = Some(events);
        self
    }

    /// Set optional per-arm cumulative event probabilities `(p_E1, p_E2)` in `(0, 1]` for `LogRankSurvival`.
    #[must_use]
    pub const fn with_survival_event_probs(mut self, event_prob_group1: Option<f64>, event_prob_group2: Option<f64>) -> Self {
        self.event_prob_group1 = event_prob_group1;
        self.event_prob_group2 = event_prob_group2;
        self
    }

    /// Set an assumed true effect *D* (from outside this study) for Gelman & Carlin (2014) design analysis.
    #[must_use]
    pub const fn with_assumed_true_effect(mut self, assumed_true_effect: f64) -> Self {
        self.assumed_true_effect = Some(assumed_true_effect);
        self
    }

    /// Set a plausible range `[D_min, D_max]` of assumed true effects for Gelman & Carlin (2014) design analysis.
    #[must_use]
    pub const fn with_assumed_true_effect_range(mut self, d_min: f64, d_max: f64) -> Self {
        self.assumed_true_effect_range = Some([d_min, d_max]);
        self
    }

    /// Set the user-entered source/provenance label for the assumed true effect.
    #[must_use]
    pub fn with_assumed_effect_source(mut self, source: impl Into<String>) -> Self {
        self.assumed_effect_source = Some(source.into());
        self
    }
}

/// Single point on a power-vs-sample-size curve (`Stage 4` interactive chart).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PowerCurvePoint {
    /// Primary sample size coordinate (`n1` per group or total `N`).
    pub n: f64,
    /// Exact achieved statistical power `1 - beta` in `[0, 1]` at `(n, effect_size)`.
    pub power: f64,
    /// Standardized effect size on the test family's canonical scale (`d`, `d_z`, `f`, `h`, `r`, `w`, `f^2`, or `HR`).
    pub effect_size: f64,
    /// Total sample size across all groups (`total_n >= n`).
    pub total_n: f64,
}

/// Single cell in the multi-alpha by multi-power sensitivity table (`Stage 4`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SensitivityCell {
    /// Nominal significance level `alpha` in `(0, 1)` evaluated for this grid cell.
    pub alpha: f64,
    /// Requested target power `1 - beta` in `(0, 1)` evaluated for this grid cell.
    pub target_power: f64,
    /// Ceiling integer primary sample size `n1` required to attain at least `target_power` (or input `n1` when solving `DetectableEffect`).
    pub sample_size: usize,
    /// Standardized effect size used or solved in this cell (`d`, `d_z`, `f`, `h`, `r`, `w`, `f^2`, or `HR`).
    pub effect_size: f64,
    /// Total integer sample size across all groups.
    pub total_n: usize,
    /// Exact continuous primary sample size solving the power equation before integer ceiling rounding.
    pub continuous_n: f64,
}

/// Complete numerical output returned by [`solve_power`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerAnalysisResult {
    /// Hypothesis test family evaluated.
    pub family: PowerTestFamily,
    /// Quantity solved for (`SampleSize`, `Power`, or `DetectableEffect`).
    pub solve_target: PowerSolveTarget,
    /// Two-sided vs one-sided directional alternative test tail.
    pub tail_mode: TailMode,
    /// Significance level `alpha` in `(0, 1)` applied to critical thresholds.
    pub alpha: f64,
    /// Target statistical power `1 - beta` (`Some(...)` when solving `SampleSize` or `DetectableEffect`, optional when solving `Power`).
    pub target_power: Option<f64>,
    /// Exact continuous primary sample size (`n1` or `n_per_group` or total `N`).
    pub continuous_n: f64,
    /// Ceiling integer primary sample size (`n1` or `n_per_group` or total `N`).
    pub n_per_group: usize,
    /// Ceiling integer second-group sample size for two-sample tests (`None` otherwise).
    pub n_group2: Option<usize>,
    /// Total integer sample size across all groups.
    pub total_n: usize,
    /// Exact power evaluated at `continuous_n` (matches `target_power` when solving `SampleSize`).
    pub power_at_continuous_n: f64,
    /// Exact achieved power evaluated at the ceiling integer sample size(s) (`n_per_group`, `n_group2`).
    pub achieved_power: f64,
    /// Standardized effect size on the family's canonical scale (`d`, `d_z`, `f`, `h`, `r`, `w`, `f^2`, or `HR`).
    pub effect_size: f64,
    /// Raw-unit effect size when scale information was supplied (`mean_diff`, `p1 - p2`, `beta1`, or `f * within_sd`).
    pub raw_effect_size: Option<f64>,
    /// Implied or given second proportion `p2` for `TwoProportions`.
    pub implied_p2: Option<f64>,
    /// Implied Cohen's `h` for `TwoProportions`.
    pub cohens_h: Option<f64>,
    /// Implied `R^2 = f^2 / (1 + f^2)` for `SimpleLinearRegression`.
    pub implied_r_squared: Option<f64>,
    /// Required or evaluated continuous total event count `D` for [`PowerTestFamily::LogRankSurvival`].
    #[serde(default)]
    pub required_events: Option<f64>,
    /// Pooled cumulative event probability `p_bar = (p_E1 + k * p_E2) / (1 + k)` for [`PowerTestFamily::LogRankSurvival`].
    #[serde(default)]
    pub pooled_event_prob: Option<f64>,
    /// Denominator / test degrees of freedom evaluated at ceiling `n` (`None` for normal-approximation `TwoProportions`, `LogRankSurvival`, and Fisher-*z* correlation).
    pub actual_df: Option<f64>,
    /// Numerator degrees of freedom (`Some(k - 1)` for ANOVA, `Some(1.0)` for SimpleLinearRegression).
    pub numerator_df: Option<f64>,
    /// Noncentrality parameter (`delta` for *t*/*z*, `lambda` for *F*/chi-square) at ceiling `n`.
    pub noncentrality_param: f64,
    /// Critical test-statistic threshold at ceiling `n` and `alpha`.
    pub critical_value: f64,
    /// Sampled power-vs-`N` curve around the computed design.
    pub power_curve: Vec<PowerCurvePoint>,
    /// Multi-`alpha` by multi-power sensitivity matrix for Stage 4 exploration.
    pub sensitivity_table: Vec<SensitivityCell>,
    /// Human-readable convention notes for UI / `ResultSheet` summaries.
    pub notes: Vec<String>,
    /// Optional Gelman & Carlin (2014) design-analysis outcome (Type S error rate and exaggeration ratio)
    /// when `assumed_true_effect` or `assumed_true_effect_range` was provided by the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_analysis: Option<DesignAnalysisOutcome>,
}

/// Planning-only note explaining that power calculations describe a study design, not a finished
/// result (`SP11.1`; Hoenig & Heisey 2001; Greenland et al. 2016).
pub const POWER_PLANNING_ONLY_NOTE: &str = "For study planning only: power describes a design before data collection. For finished studies, report confidence intervals or equivalence tests rather than post-hoc power.";

impl PowerAnalysisResult {
    /// Human-readable label for the planned power evaluated at the integer sample size(s) (`SPD8`).
    ///
    /// Uses `"Power at n₁ = …, n₂ = …"` for unequal two-group designs, `"Power at N = …"` for
    /// single-sample / total-*N* designs, and `"Power at n = …"` for equal per-group designs.
    #[must_use]
    pub fn planned_power_label(&self) -> String {
        if let Some(n2) = self.n_group2
            && n2 != self.n_per_group
        {
            return format!("Power at n\u{2081} = {}, n\u{2082} = {}", self.n_per_group, n2);
        }
        match self.family {
            PowerTestFamily::OneSampleT
            | PowerTestFamily::TwoSamplePairedT
            | PowerTestFamily::Correlation
            | PowerTestFamily::ChiSquare
            | PowerTestFamily::SimpleLinearRegression => format!("Power at N = {}", self.total_n),
            PowerTestFamily::TwoSampleUnpairedT
            | PowerTestFamily::TwoProportions
            | PowerTestFamily::OneWayAnova
            | PowerTestFamily::LogRankSurvival => format!("Power at n = {}", self.n_per_group),
        }
    }
}

// ============================================================================
// Standalone Effect-Size Conversion Helpers
// ============================================================================

/// Compute Cohen's `d = (mean_1 - mean_2) / pooled_sd` (Cohen 1988, ch. 2).
pub fn cohens_d_from_means(mean_1: f64, mean_2: f64, pooled_sd: f64) -> Result<f64, StatsError> {
    if !mean_1.is_finite() || !mean_2.is_finite() {
        return Err(StatsError::InvalidParameter { name: "mean", value: mean_1 + mean_2 });
    }
    if !pooled_sd.is_finite() || pooled_sd <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "pooled_sd", value: pooled_sd });
    }
    Ok((mean_1 - mean_2) / pooled_sd)
}

/// Compute paired-difference standard deviation `sigma_d = sigma * sqrt(2 * (1 - r))`.
pub fn paired_sd_from_correlation(sd: f64, correlation_r: f64) -> Result<f64, StatsError> {
    if !sd.is_finite() || sd <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd", value: sd });
    }
    if !correlation_r.is_finite() || !(-1.0..1.0).contains(&correlation_r) {
        return Err(StatsError::InvalidParameter { name: "within_pair_correlation", value: correlation_r });
    }
    Ok(sd * (2.0 * (1.0 - correlation_r)).sqrt())
}

/// Compute paired Cohen's `d_z = mean_diff / (sd * sqrt(2 * (1 - r)))` (Cohen 1988, ch. 2).
pub fn cohens_dz_from_correlation(mean_diff: f64, sd: f64, correlation_r: f64) -> Result<f64, StatsError> {
    if !mean_diff.is_finite() {
        return Err(StatsError::InvalidParameter { name: "mean_diff", value: mean_diff });
    }
    let sd_d = paired_sd_from_correlation(sd, correlation_r)?;
    Ok(mean_diff / sd_d)
}

/// Compute balanced one-way ANOVA Cohen's `f = sqrt(sum((mu_i - mu_bar)^2) / k) / within_sd`
/// (Cohen 1988, ch. 8: `sigma_m` uses divisor `k`).
pub fn cohens_f_from_means(group_means: &[f64], within_sd: f64) -> Result<f64, StatsError> {
    if group_means.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "one-way ANOVA means", required: 2, actual: group_means.len() });
    }
    if !within_sd.is_finite() || within_sd <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "within_sd", value: within_sd });
    }
    let moments = SummaryMoments::from_slice(group_means)?;
    let (scale, css_s) = moments.scaled_m2();
    if css_s == 0.0 {
        return Ok(0.0);
    }
    let sigma_m_scaled = (css_s / (group_means.len() as f64)).sqrt();
    let f = (scale / within_sd) * sigma_m_scaled;
    Ok(if f.is_finite() { f } else { (scale * sigma_m_scaled) / within_sd })
}

/// Compute Cohen's `h = 2 * asin(sqrt(p1)) - 2 * asin(sqrt(p2))` (Cohen 1988, ch. 6).
pub fn cohens_h(p1: f64, p2: f64) -> Result<f64, StatsError> {
    if !p1.is_finite() || !(0.0..=1.0).contains(&p1) {
        return Err(StatsError::InvalidParameter { name: "p1", value: p1 });
    }
    if !p2.is_finite() || !(0.0..=1.0).contains(&p2) {
        return Err(StatsError::InvalidParameter { name: "p2", value: p2 });
    }
    Ok(2.0 * p1.sqrt().asin() - 2.0 * p2.sqrt().asin())
}

/// Compute Cohen's `f^2 = R^2 / (1 - R^2)` from coefficient of determination `R^2` in `[0, 1)`
/// (Cohen 1988, ch. 9).
pub fn cohens_f2_from_r_squared(r_squared: f64) -> Result<f64, StatsError> {
    if !r_squared.is_finite() || !(0.0..1.0).contains(&r_squared) {
        return Err(StatsError::InvalidParameter { name: "r_squared", value: r_squared });
    }
    Ok(r_squared / (1.0 - r_squared))
}

/// Compute Cohen's `f^2 = (beta1 * sigma_x / sigma_eps)^2` for simple linear regression
/// (Cohen 1988, ch. 9, with `R^2 / (1 - R^2) = beta1^2 sigma_x^2 / sigma_eps^2`).
pub fn cohens_f2_from_slope(beta1: f64, sigma_x: f64, sigma_eps: f64) -> Result<f64, StatsError> {
    if !beta1.is_finite() {
        return Err(StatsError::InvalidParameter { name: "beta1", value: beta1 });
    }
    if !sigma_x.is_finite() || sigma_x <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sigma_x", value: sigma_x });
    }
    if !sigma_eps.is_finite() || sigma_eps <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sigma_eps", value: sigma_eps });
    }
    let ratio = beta1 * sigma_x / sigma_eps;
    Ok(ratio * ratio)
}

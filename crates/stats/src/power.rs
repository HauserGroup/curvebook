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

use curvebook_doc::{
    AnalysisSpec, Cell, ChecklistStatus, DataSheet, ResultCell, ResultSheet, ResultTabKind, SheetId, SubcolumnMode, TableArchetype, XColumnMode,
    XyTable,
};
pub use curvebook_doc::{
    CorrelationPowerMethod, PowerEffectSpec, PowerOneSidedDirection as OneSidedDirection, PowerSolveTarget, PowerTailMode as TailMode,
    PowerTestFamily, SurvivalPowerMethod, TwoProportionsMethod,
};
use curvebook_math::SafeClamp;
use curvebook_math::dist::{
    chi2_isf, f_isf, freedman_logrank_detectable_hr, freedman_logrank_events, freedman_logrank_power, ncchi2_sf, ncf_sf, nct_cdf, nct_sf, norm_cdf,
    norm_isf, norm_ppf, norm_sf, norm_two_sided_isf, schoenfeld_logrank_detectable_hr, schoenfeld_logrank_events, schoenfeld_logrank_power,
    student_t_isf, student_t_two_sided_isf, survival_sample_size_from_events,
};
use curvebook_math::quad::{QuadOptions, gauss_legendre_32, integrate_adaptive};
use curvebook_math::roots::{RootOptions, brent_root};
use curvebook_math::special::ln_gamma;
use curvebook_math::sum::SummaryMoments;
use serde::{Deserialize, Serialize};

use crate::common::{build_tab, checklist_item, count_cell, init_result_sheet, num_cell, opt_num_cell, push_scalar, sanitize_result_sheet_floats};
use crate::error::StatsError;
pub use crate::retrodesign::{
    DEFAULT_RANGE_SWEEP_POINTS, DesignAnalysisOutcome, DesignAnalysisSummary, DesignCurvePoint, MAX_RANGE_SWEEP_POINTS, RetrodesignPoint,
    design_analysis_supports_family, retrodesign, retrodesign_range,
};

const MAX_CONTINUOUS_N: f64 = 1e12;
const MIN_WELCH_CONTINUOUS_N: f64 = 2.0;
const MIN_ALLOCATION_RATIO: f64 = 1e-6;
const MAX_ALLOCATION_RATIO: f64 = 1e6;
const MAX_ANOVA_GROUPS: usize = 10_000;
const MAX_SAFE_INT_F64: f64 = 9_007_199_254_740_991.0; // 2^53 - 1
const MAX_DISCRETE_VERIFY_STEPS: usize = 100_000;
/// Maximum number of integer sample-size points evaluated by [`compute_power_curve`].
pub const MAX_POWER_CURVE_POINTS: usize = 10_000;
const ROOT_TOL: RootOptions = RootOptions { rel_tol: 1e-12, abs_tol: 1e-12, max_iters: 128 };
const DEFAULT_SENSITIVITY_ALPHAS: &[f64] = &[0.10, 0.05, 0.01, 0.001];
const DEFAULT_SENSITIVITY_POWERS: &[f64] = &[0.70, 0.80, 0.90, 0.95];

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
    let sigma_m = (moments.css / (group_means.len() as f64)).sqrt();
    Ok(sigma_m / within_sd)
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

// ============================================================================
// Internal Resolved Representation & Validation
// ============================================================================

#[derive(Debug, Clone)]
enum ResolvedEffect {
    UnpairedT {
        d: f64,
        raw_scale_sd: Option<f64>,
        /// `(mean_diff, sd1, sd2)` when heteroscedastic `sd_group2` is supplied (Welch–Satterthwaite *t*-test).
        welch_sds: Option<(f64, f64, f64)>,
    },
    SingleT {
        d: f64,
        raw_scale_sd: Option<f64>,
    },
    Anova {
        k: usize,
        f: f64,
        within_sd: Option<f64>,
    },
    TwoProportions {
        p1: Option<f64>,
        p2: Option<f64>,
        h: f64,
    },
    Correlation {
        r: f64,
    },
    ChiSquare {
        df: f64,
        w: f64,
    },
    LinearRegression {
        f2: f64,
        sign: f64,
        slope_scale: Option<f64>,
    },
    LogRankSurvival {
        hr: f64,
        p_e1: Option<f64>,
        p_e2: Option<f64>,
        hint_hr_gt1: bool,
    },
}

#[derive(Debug, Clone)]
struct ResolvedContext {
    family: PowerTestFamily,
    solve_target: PowerSolveTarget,
    tail_mode: TailMode,
    alpha: f64,
    target_power: Option<f64>,
    allocation_ratio: f64,
    fixed_n2: Option<f64>,
    two_proportions_mode: TwoProportionsMethod,
    continuity_correction: bool,
    correlation_method: CorrelationPowerMethod,
    survival_method: SurvivalPowerMethod,
    target_events: Option<f64>,
    effect: ResolvedEffect,
}

#[derive(Debug, Clone, Copy)]
struct PowerEval {
    power: f64,
    actual_df: Option<f64>,
    numerator_df: Option<f64>,
    noncentrality_param: f64,
    critical_value: f64,
}

fn validate_prob_open(name: &'static str, v: f64) -> Result<f64, StatsError> {
    if !v.is_finite() || v <= 0.0 || v >= 1.0 {
        return Err(StatsError::InvalidParameter { name, value: v });
    }
    Ok(v)
}

fn validate_positive_finite(name: &'static str, v: f64) -> Result<f64, StatsError> {
    if !v.is_finite() || v <= 0.0 {
        return Err(StatsError::InvalidParameter { name, value: v });
    }
    Ok(v)
}

fn validate_tail_mode(family: PowerTestFamily, tail_mode: TailMode) -> Result<(), StatsError> {
    if !family.supports_one_sided() && matches!(tail_mode, TailMode::OneSided(_)) {
        return Err(StatsError::InvalidParameter { name: "tail_mode", value: 1.0 });
    }
    Ok(())
}

fn f64_to_checked_usize(name: &'static str, v: f64) -> Result<usize, StatsError> {
    let max_safe = (usize::MAX as f64).min(MAX_SAFE_INT_F64);
    if !v.is_finite() || v < 0.0 || v > max_safe {
        return Err(StatsError::InvalidParameter { name, value: v });
    }
    Ok(v as usize)
}

fn validate_allocation_ratio(v: f64) -> Result<f64, StatsError> {
    if !v.is_finite() || !(MIN_ALLOCATION_RATIO..=MAX_ALLOCATION_RATIO).contains(&v) {
        return Err(StatsError::InvalidParameter { name: "allocation_ratio", value: v });
    }
    Ok(v)
}

fn welch_satterthwaite_df(n1: f64, n2: f64, sd1: f64, sd2: f64) -> Result<f64, StatsError> {
    if !n1.is_finite() || !n2.is_finite() || n1 <= 1.0 || n2 <= 1.0 {
        return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
    }
    if !sd1.is_finite() || sd1 <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd", value: sd1 });
    }
    if !sd2.is_finite() || sd2 <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd_group2", value: sd2 });
    }
    let s1 = sd1 / n1.sqrt();
    let s2 = sd2 / n2.sqrt();
    let scale = s1.max(s2);
    if !scale.is_finite() || scale <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "df", value: f64::NAN });
    }
    let u1 = s1 / scale;
    let u2 = s2 / scale;
    let u_sum = u1 * u1 + u2 * u2;
    let w1 = (u1 * u1) / u_sum;
    let w2 = (u2 * u2) / u_sum;
    let denom = (w1 * w1) / (n1 - 1.0) + (w2 * w2) / (n2 - 1.0);
    if !denom.is_finite() || denom <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "df", value: f64::NAN });
    }
    Ok(1.0 / denom)
}

/// Resolve the unpaired-*t* effect to Cohen's `d` (or carry `(mean_diff, sd1, sd2)` for Welch's *t*-test
/// when `sd_group2` is supplied).
fn resolve_unpaired_t_effect(req: &PowerAnalysisRequest, k: f64) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => Ok(ResolvedEffect::UnpairedT { d: 0.0, raw_scale_sd: None, welch_sds: None }),
        PowerEffectSpec::Standardized(d) => {
            if !d.is_finite() {
                return Err(StatsError::InvalidParameter { name: "cohens_d", value: *d });
            }
            Ok(ResolvedEffect::UnpairedT { d: *d, raw_scale_sd: None, welch_sds: None })
        }
        PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2, within_pair_correlation: None } => {
            if !mean_diff.is_finite() {
                return Err(StatsError::InvalidParameter { name: "mean_diff", value: *mean_diff });
            }
            let sd1 = validate_positive_finite("sd", *sd)?;
            if let Some(sd2_raw) = sd_group2 {
                let sd2 = validate_positive_finite("sd_group2", *sd2_raw)?;
                let eff_sd = ((k * sd1 * sd1 + sd2 * sd2) / (k + 1.0)).sqrt();
                Ok(ResolvedEffect::UnpairedT { d: mean_diff / eff_sd, raw_scale_sd: Some(eff_sd), welch_sds: Some((*mean_diff, sd1, sd2)) })
            } else {
                Ok(ResolvedEffect::UnpairedT { d: mean_diff / sd1, raw_scale_sd: Some(sd1), welch_sds: None })
            }
        }
        PowerEffectSpec::GroupMeansAndSd { means, within_sd } => {
            if means.len() != 2 {
                return Err(StatsError::DimensionMismatch { expected: 2, actual: means.len() });
            }
            let sd = validate_positive_finite("within_sd", *within_sd)?;
            let d = cohens_d_from_means(means[0], means[1], sd)?;
            Ok(ResolvedEffect::UnpairedT { d, raw_scale_sd: Some(sd), welch_sds: None })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "TwoSampleUnpairedT effect specification" }),
    }
}

fn resolve_paired_t_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => Ok(ResolvedEffect::SingleT { d: 0.0, raw_scale_sd: None }),
        PowerEffectSpec::Standardized(dz) => {
            if !dz.is_finite() {
                return Err(StatsError::InvalidParameter { name: "cohens_dz", value: *dz });
            }
            Ok(ResolvedEffect::SingleT { d: *dz, raw_scale_sd: None })
        }
        PowerEffectSpec::PairedDiff { mean_diff, sd_diff } => {
            if !mean_diff.is_finite() {
                return Err(StatsError::InvalidParameter { name: "mean_diff", value: *mean_diff });
            }
            let sdd = validate_positive_finite("sd_diff", *sd_diff)?;
            Ok(ResolvedEffect::SingleT { d: mean_diff / sdd, raw_scale_sd: Some(sdd) })
        }
        PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2, within_pair_correlation } => {
            if !mean_diff.is_finite() {
                return Err(StatsError::InvalidParameter { name: "mean_diff", value: *mean_diff });
            }
            let sd1 = validate_positive_finite("sd", *sd)?;
            let r = within_pair_correlation.unwrap_or(0.0);
            if !r.is_finite() || !(-1.0..=1.0).contains(&r) {
                return Err(StatsError::InvalidParameter { name: "within_pair_correlation", value: r });
            }
            let sdd = if let Some(sd2_raw) = sd_group2 {
                let sd2 = validate_positive_finite("sd_group2", *sd2_raw)?;
                (sd1 * sd1 + sd2 * sd2 - 2.0 * r * sd1 * sd2).max(0.0).sqrt()
            } else {
                sd1 * (2.0 * (1.0 - r)).max(0.0).sqrt()
            };
            if !sdd.is_finite() || sdd <= 0.0 {
                return Err(StatsError::ZeroVariance { context: "paired difference SD" });
            }
            Ok(ResolvedEffect::SingleT { d: mean_diff / sdd, raw_scale_sd: Some(sdd) })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "TwoSamplePairedT effect specification" }),
    }
}

fn resolve_one_sample_t_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => Ok(ResolvedEffect::SingleT { d: 0.0, raw_scale_sd: None }),
        PowerEffectSpec::Standardized(d) => {
            if !d.is_finite() {
                return Err(StatsError::InvalidParameter { name: "cohens_d", value: *d });
            }
            Ok(ResolvedEffect::SingleT { d: *d, raw_scale_sd: None })
        }
        PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2: None, within_pair_correlation: None } => {
            if !mean_diff.is_finite() {
                return Err(StatsError::InvalidParameter { name: "mean_diff", value: *mean_diff });
            }
            let s = validate_positive_finite("sd", *sd)?;
            Ok(ResolvedEffect::SingleT { d: mean_diff / s, raw_scale_sd: Some(s) })
        }
        PowerEffectSpec::GroupMeansAndSd { means, within_sd } => {
            let s = validate_positive_finite("within_sd", *within_sd)?;
            let diff = match means.as_slice() {
                [mu] => *mu,
                [mu, mu0] => *mu - *mu0,
                other => return Err(StatsError::DimensionMismatch { expected: 2, actual: other.len() }),
            };
            if !diff.is_finite() {
                return Err(StatsError::InvalidParameter { name: "mean", value: diff });
            }
            Ok(ResolvedEffect::SingleT { d: diff / s, raw_scale_sd: Some(s) })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "OneSampleT effect specification" }),
    }
}

fn resolve_anova_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => {
            let k = req.num_groups.unwrap_or(0);
            if !(2..=MAX_ANOVA_GROUPS).contains(&k) {
                return Err(StatsError::InvalidParameter { name: "num_groups", value: k as f64 });
            }
            Ok(ResolvedEffect::Anova { k, f: 0.0, within_sd: None })
        }
        PowerEffectSpec::Standardized(f) => {
            let k = req.num_groups.unwrap_or(0);
            if !(2..=MAX_ANOVA_GROUPS).contains(&k) {
                return Err(StatsError::InvalidParameter { name: "num_groups", value: k as f64 });
            }
            if !f.is_finite() || *f < 0.0 {
                return Err(StatsError::InvalidParameter { name: "cohens_f", value: *f });
            }
            Ok(ResolvedEffect::Anova { k, f: *f, within_sd: None })
        }
        PowerEffectSpec::GroupMeansAndSd { means, within_sd } => {
            if means.len() < 2 {
                return Err(StatsError::InsufficientSampleSize { context: "one-way ANOVA groups", required: 2, actual: means.len() });
            }
            if means.len() > MAX_ANOVA_GROUPS {
                return Err(StatsError::InvalidParameter { name: "num_groups", value: means.len() as f64 });
            }
            if let Some(k) = req.num_groups
                && k != means.len()
            {
                return Err(StatsError::DimensionMismatch { expected: k, actual: means.len() });
            }
            let sd = validate_positive_finite("within_sd", *within_sd)?;
            let f = cohens_f_from_means(means, sd)?;
            Ok(ResolvedEffect::Anova { k: means.len(), f, within_sd: Some(sd) })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "OneWayAnova effect specification" }),
    }
}

fn resolve_two_proportions_effect(req: &PowerAnalysisRequest, k: f64) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => {
            if req.two_proportions_mode != TwoProportionsMethod::CohensH {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "TwoProportions DetectableEffect requires BaselineProportion { p1 } or CohensH mode",
                });
            }
            Ok(ResolvedEffect::TwoProportions { p1: None, p2: None, h: 0.0 })
        }
        PowerEffectSpec::Standardized(h) => {
            // Cohen's h = 2 asin(sqrt(p1)) - 2 asin(sqrt(p2)) is strictly bounded by |h| <= pi (Cohen 1988, ch. 6).
            if !h.is_finite() || h.abs() > std::f64::consts::PI {
                return Err(StatsError::InvalidParameter { name: "cohens_h", value: *h });
            }
            Ok(ResolvedEffect::TwoProportions { p1: None, p2: None, h: *h })
        }
        PowerEffectSpec::BaselineProportion { p1 } => {
            if !allow_unspecified {
                return Err(StatsError::IncompatibleAnalysisSpec { expected: "BaselineProportion is valid only for DetectableEffect" });
            }
            if !p1.is_finite() || *p1 <= 0.0 || *p1 >= 1.0 {
                return Err(StatsError::InvalidParameter { name: "p1", value: *p1 });
            }
            Ok(ResolvedEffect::TwoProportions { p1: Some(*p1), p2: None, h: 0.0 })
        }
        PowerEffectSpec::TwoProportions { p1, p2 } => {
            let h = cohens_h(*p1, *p2)?;
            if req.two_proportions_mode != TwoProportionsMethod::CohensH && !allow_unspecified {
                let p_bar = (*p1 + k * *p2) / (1.0 + k);
                let s0 = p_bar * (1.0 - p_bar);
                let s1 = *p1 * (1.0 - *p1) + (*p2 * (1.0 - *p2)) / k;
                if (req.two_proportions_mode == TwoProportionsMethod::PooledNullUnpooledAlt && s0 <= 0.0) || s1 <= 0.0 {
                    return Err(StatsError::ZeroVariance { context: "two-proportions normal approximation" });
                }
            }
            Ok(ResolvedEffect::TwoProportions { p1: Some(*p1), p2: Some(*p2), h })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "TwoProportions effect specification" }),
    }
}

fn resolve_correlation_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => Ok(ResolvedEffect::Correlation { r: 0.0 }),
        PowerEffectSpec::Standardized(r) => {
            if !r.is_finite() || r.abs() >= 1.0 {
                return Err(StatsError::InvalidParameter { name: "correlation_r", value: *r });
            }
            Ok(ResolvedEffect::Correlation { r: *r })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "Correlation effect specification (Standardized(r))" }),
    }
}

fn resolve_chi_square_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let df = validate_positive_finite("chi_square_df", req.chi_square_df)?;
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => Ok(ResolvedEffect::ChiSquare { df, w: 0.0 }),
        PowerEffectSpec::Standardized(w) => {
            if !w.is_finite() || *w < 0.0 {
                return Err(StatsError::InvalidParameter { name: "cohens_w", value: *w });
            }
            Ok(ResolvedEffect::ChiSquare { df, w: *w })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "ChiSquare effect specification (Standardized(w))" }),
    }
}

fn resolve_regression_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => {
            let sign = if matches!(req.tail_mode, TailMode::OneSided(OneSidedDirection::Less)) { -1.0 } else { 1.0 };
            Ok(ResolvedEffect::LinearRegression { f2: 0.0, sign, slope_scale: None })
        }
        PowerEffectSpec::Standardized(f2) => {
            if !f2.is_finite() || *f2 < 0.0 {
                return Err(StatsError::InvalidParameter { name: "cohens_f2", value: *f2 });
            }
            if matches!(req.tail_mode, TailMode::OneSided(OneSidedDirection::Less)) && !allow_unspecified {
                return Err(StatsError::InvalidParameter { name: "tail_mode", value: -1.0 });
            }
            let sign = if matches!(req.tail_mode, TailMode::OneSided(OneSidedDirection::Less)) { -1.0 } else { 1.0 };
            Ok(ResolvedEffect::LinearRegression { f2: *f2, sign, slope_scale: None })
        }
        PowerEffectSpec::RSquared(r2) => {
            let f2 = cohens_f2_from_r_squared(*r2)?;
            if matches!(req.tail_mode, TailMode::OneSided(OneSidedDirection::Less)) && !allow_unspecified {
                return Err(StatsError::InvalidParameter { name: "tail_mode", value: -1.0 });
            }
            let sign = if matches!(req.tail_mode, TailMode::OneSided(OneSidedDirection::Less)) { -1.0 } else { 1.0 };
            Ok(ResolvedEffect::LinearRegression { f2, sign, slope_scale: None })
        }
        PowerEffectSpec::RegressionSlope { beta1, sigma_x, sigma_eps } => {
            let f2 = cohens_f2_from_slope(*beta1, *sigma_x, *sigma_eps)?;
            let sign = if *beta1 < 0.0 { -1.0 } else { 1.0 };
            let slope_scale = Some(*sigma_eps / *sigma_x);
            Ok(ResolvedEffect::LinearRegression { f2, sign, slope_scale })
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "SimpleLinearRegression effect specification" }),
    }
}

fn validate_event_prob(name: &'static str, v: f64) -> Result<f64, StatsError> {
    if !v.is_finite() || v <= 0.0 || v > 1.0 {
        return Err(StatsError::InvalidParameter { name, value: v });
    }
    Ok(v)
}

/// Resolve arm cumulative event probabilities `(p_E1, p_E2)` under proportional hazards
/// (`S_2 = S_1^HR` when only arm 1 is supplied, `S_1 = S_2^(1/HR)` when only arm 2 is supplied,
/// and `(1.0, 1.0)` in direct-event mode when neither is supplied).
fn survival_arm_event_probs(hr: f64, p_e1: Option<f64>, p_e2: Option<f64>) -> (f64, f64) {
    match (p_e1, p_e2) {
        (Some(e1), Some(e2)) => (e1, e2),
        (Some(e1), None) => {
            let e2 = if e1 >= 1.0 { 1.0 } else { -((hr * (-e1).ln_1p()).exp_m1()) };
            (e1, e2.clamp_or_lo(f64::MIN_POSITIVE, 1.0))
        }
        (None, Some(e2)) => {
            let e1 = if e2 >= 1.0 { 1.0 } else { -(((-e2).ln_1p() / hr).exp_m1()) };
            (e1.clamp_or_lo(f64::MIN_POSITIVE, 1.0), e2)
        }
        (None, None) => (1.0, 1.0),
    }
}

fn survival_pooled_event_prob(hr: f64, p_e1: Option<f64>, p_e2: Option<f64>, k: f64) -> f64 {
    let (e1, e2) = survival_arm_event_probs(hr, p_e1, p_e2);
    (e1 + k * e2) / (1.0 + k)
}

fn resolve_survival_effect(req: &PowerAnalysisRequest) -> Result<ResolvedEffect, StatsError> {
    let allow_unspecified = req.solve_target == PowerSolveTarget::DetectableEffect;
    let (hr_opt, eff_e1, eff_e2) = match &req.effect {
        PowerEffectSpec::Unspecified if allow_unspecified => (None, None, None),
        PowerEffectSpec::Standardized(hr) => (Some(*hr), None, None),
        PowerEffectSpec::HazardRatio { hazard_ratio, event_prob_group1, event_prob_group2 } => {
            (Some(*hazard_ratio), *event_prob_group1, *event_prob_group2)
        }
        _ => {
            return Err(StatsError::IncompatibleAnalysisSpec { expected: "LogRankSurvival effect specification (HazardRatio or Standardized(HR))" });
        }
    };
    let hr = match hr_opt {
        Some(h) => validate_positive_finite("hazard_ratio", h)?,
        None => 1.0,
    };
    let p_e1 = eff_e1.or(req.event_prob_group1).map(|v| validate_event_prob("event_prob_group1", v)).transpose()?;
    let p_e2 = eff_e2.or(req.event_prob_group2).map(|v| validate_event_prob("event_prob_group2", v)).transpose()?;
    let hint_hr_gt1 = match req.tail_mode {
        TailMode::OneSided(OneSidedDirection::Greater) => true,
        TailMode::OneSided(OneSidedDirection::Less) => false,
        TailMode::TwoSided => hr_opt.is_some_and(|h| h > 1.0),
    };
    Ok(ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, hint_hr_gt1 })
}

fn is_welch_request(req: &PowerAnalysisRequest) -> bool {
    req.family == PowerTestFamily::TwoSampleUnpairedT && matches!(&req.effect, PowerEffectSpec::MeanDiffAndSd { sd_group2: Some(_), .. })
}

fn build_context(req: &PowerAnalysisRequest) -> Result<ResolvedContext, StatsError> {
    let alpha = validate_prob_open("alpha", req.alpha)?;
    validate_tail_mode(req.family, req.tail_mode)?;
    let mut allocation_ratio = validate_allocation_ratio(req.allocation_ratio)?;
    let mut fixed_n2 = None;
    let is_two_arm = matches!(req.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival);
    if req.sample_size_group2.is_some() && !is_two_arm {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "sample_size_group2 is only valid for two-sample designs" });
    }
    if is_two_arm {
        let is_welch = is_welch_request(req);
        let min_n1 = if is_welch { MIN_WELCH_CONTINUOUS_N } else { 1.0 };
        let min_n2 = if is_welch { MIN_WELCH_CONTINUOUS_N } else { 1.0 };
        match (req.sample_size, req.sample_size_group2) {
            (Some(n1_raw), Some(n2_raw)) => {
                if !n1_raw.is_finite() || n1_raw < min_n1 || n1_raw > MAX_CONTINUOUS_N {
                    return Err(StatsError::InvalidParameter { name: "sample_size", value: n1_raw });
                }
                if !n2_raw.is_finite() || n2_raw < min_n2 || n2_raw > MAX_CONTINUOUS_N {
                    return Err(StatsError::InvalidParameter { name: "sample_size_group2", value: n2_raw });
                }
                allocation_ratio = validate_allocation_ratio(n2_raw / n1_raw)?;
            }
            (None, Some(n2_raw)) => {
                if !n2_raw.is_finite() || n2_raw < min_n2 || n2_raw > MAX_CONTINUOUS_N {
                    return Err(StatsError::InvalidParameter { name: "sample_size_group2", value: n2_raw });
                }
                fixed_n2 = Some(n2_raw);
            }
            _ => {}
        }
    }

    let target_events = match req.target_events {
        Some(ev) => {
            if req.family != PowerTestFamily::LogRankSurvival {
                return Err(StatsError::IncompatibleAnalysisSpec { expected: "target_events is only valid for LogRankSurvival" });
            }
            if req.solve_target == PowerSolveTarget::SampleSize {
                return Err(StatsError::IncompatibleAnalysisSpec { expected: "target_events cannot be specified when solving for SampleSize" });
            }
            if req.sample_size.is_some() || req.sample_size_group2.is_some() {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "specify either target_events or sample_size/sample_size_group2 for LogRankSurvival, not both",
                });
            }
            if !ev.is_finite() || ev <= 0.0 || ev > MAX_CONTINUOUS_N {
                return Err(StatsError::InvalidParameter { name: "target_events", value: ev });
            }
            Some(ev)
        }
        None => None,
    };

    let target_power = match req.solve_target {
        PowerSolveTarget::SampleSize | PowerSolveTarget::DetectableEffect => {
            let tp = req.target_power.ok_or(StatsError::InvalidParameter { name: "target_power", value: f64::NAN })?;
            Some(validate_prob_open("target_power", tp)?)
        }
        PowerSolveTarget::Power => req.target_power.map(|tp| validate_prob_open("target_power", tp)).transpose()?,
    };

    let effect = match req.family {
        PowerTestFamily::TwoSampleUnpairedT => resolve_unpaired_t_effect(req, allocation_ratio)?,
        PowerTestFamily::TwoSamplePairedT => resolve_paired_t_effect(req)?,
        PowerTestFamily::OneSampleT => resolve_one_sample_t_effect(req)?,
        PowerTestFamily::OneWayAnova => resolve_anova_effect(req)?,
        PowerTestFamily::TwoProportions => resolve_two_proportions_effect(req, allocation_ratio)?,
        PowerTestFamily::Correlation => resolve_correlation_effect(req)?,
        PowerTestFamily::ChiSquare => resolve_chi_square_effect(req)?,
        PowerTestFamily::SimpleLinearRegression => resolve_regression_effect(req)?,
        PowerTestFamily::LogRankSurvival => resolve_survival_effect(req)?,
    };

    Ok(ResolvedContext {
        family: req.family,
        solve_target: req.solve_target,
        tail_mode: req.tail_mode,
        alpha,
        target_power,
        allocation_ratio,
        fixed_n2,
        two_proportions_mode: req.two_proportions_mode,
        continuity_correction: req.continuity_correction,
        correlation_method: req.correlation_method,
        survival_method: req.survival_method,
        target_events,
        effect,
    })
}

// ============================================================================
// Core Distribution & Power Evaluators
// ============================================================================

/// Power of a Student *t* test from the noncentral *t* distribution (Owen 1965): two-sided
/// `P(T' > t_c) + P(T' < -t_c)`, one-sided the corresponding single tail, with `T' ~ t'(df, delta)`.
/// Callers supply `delta = d * sqrt(n1 n2 / (n1 + n2))` (unpaired), `d * sqrt(n)` (paired /
/// one-sample) or `sqrt(n f^2)` (regression slope); see Cohen (1988, chs. 2 and 9).
fn t_power(df: f64, delta: f64, alpha: f64, tail_mode: TailMode, numerator_df: Option<f64>) -> Result<PowerEval, StatsError> {
    if !df.is_finite() || df <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "df", value: df });
    }
    let (t_crit, power) = match tail_mode {
        TailMode::TwoSided => {
            let tc = student_t_two_sided_isf(alpha, df)?;
            let p = (nct_sf(tc, df, delta)? + nct_cdf(-tc, df, delta)?).clamp_or_lo(0.0, 1.0);
            (tc, p)
        }
        TailMode::OneSided(OneSidedDirection::Greater) => {
            let tc = student_t_isf(alpha, df)?;
            let p = nct_sf(tc, df, delta)?.clamp_or_lo(0.0, 1.0);
            (tc, p)
        }
        TailMode::OneSided(OneSidedDirection::Less) => {
            let tc = student_t_isf(alpha, df)?;
            let p = nct_cdf(-tc, df, delta)?.clamp_or_lo(0.0, 1.0);
            (-tc, p)
        }
    };
    Ok(PowerEval { power, actual_df: Some(df), numerator_df, noncentrality_param: delta, critical_value: t_crit })
}

/// Exact unconditional power of Welch's unequal-variance two-sample *t*-test via
/// Jan & Shieh (2011, Eq. 3) and Moser, Stevens & Watts (1989).
///
/// Conditions on the variance-ratio Beta variable
/// `B = U_1 / (U_1 + U_2) ~ Beta((n1 - 1)/2, (n2 - 1)/2)` and integrates the conditional
/// noncentral-*t* rejection probability over `theta in [0, pi/2]` via `B = sin^2(theta)`,
/// which removes the integrable endpoint singularities at `n1 = 2` or `n2 = 2` (requiring
/// `n1 >= 2` and `n2 >= 2`, i.e., `nu1 >= 1` and `nu2 >= 1`).
fn welch_exact_power(n1: f64, n2: f64, mean_diff: f64, sd1: f64, sd2: f64, alpha: f64, tail_mode: TailMode) -> Result<PowerEval, StatsError> {
    if !n1.is_finite() || n1 < MIN_WELCH_CONTINUOUS_N {
        return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
    }
    if !n2.is_finite() || n2 < MIN_WELCH_CONTINUOUS_N {
        return Err(StatsError::InvalidParameter { name: "sample_size_group2", value: n2 });
    }
    if !mean_diff.is_finite() {
        return Err(StatsError::InvalidParameter { name: "mean_diff", value: mean_diff });
    }
    if !sd1.is_finite() || sd1 <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd", value: sd1 });
    }
    if !sd2.is_finite() || sd2 <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd_group2", value: sd2 });
    }

    let nu1 = n1 - 1.0;
    let nu2 = n2 - 1.0;
    let s1 = sd1 / n1.sqrt();
    let s2 = sd2 / n2.sqrt();
    let scale = s1.max(s2);
    let u1 = s1 / scale;
    let u2 = s2 / scale;
    let u_sum = u1 * u1 + u2 * u2;
    let w1 = (u1 * u1) / u_sum;
    let w2 = (u2 * u2) / u_sum;
    let se = scale * u_sum.sqrt();
    let delta = mean_diff / se;
    let df0 = welch_satterthwaite_df(n1, n2, sd1, sd2)?;

    if !delta.is_finite() {
        let t_crit = match tail_mode {
            TailMode::TwoSided => student_t_two_sided_isf(alpha, df0)?,
            TailMode::OneSided(OneSidedDirection::Greater) => student_t_isf(alpha, df0)?,
            TailMode::OneSided(OneSidedDirection::Less) => -student_t_isf(alpha, df0)?,
        };
        let power = match tail_mode {
            TailMode::TwoSided => 1.0,
            TailMode::OneSided(OneSidedDirection::Greater) => {
                if delta.is_sign_positive() {
                    1.0
                } else {
                    0.0
                }
            }
            TailMode::OneSided(OneSidedDirection::Less) => {
                if delta.is_sign_negative() {
                    1.0
                } else {
                    0.0
                }
            }
        };
        return Ok(PowerEval { power, actual_df: Some(df0), numerator_df: None, noncentrality_param: delta, critical_value: t_crit });
    }

    // Extreme variance-ratio or very large sample-size limits: exact to < 1e-10.
    if w1 <= 1e-15 {
        return t_power(nu2, delta, alpha, tail_mode, None);
    }
    if w2 <= 1e-15 {
        return t_power(nu1, delta, alpha, tail_mode, None);
    }
    if nu1.min(nu2) >= 1e5 {
        return t_power(df0, delta, alpha, tail_mode, None);
    }

    let t_crit_nom = match tail_mode {
        TailMode::TwoSided => student_t_two_sided_isf(alpha, df0)?,
        TailMode::OneSided(OneSidedDirection::Greater) => student_t_isf(alpha, df0)?,
        TailMode::OneSided(OneSidedDirection::Less) => -student_t_isf(alpha, df0)?,
    };

    let nu_tot = nu1 + nu2;
    let log_norm = 2.0_f64.ln() + ln_gamma(0.5 * nu_tot)? - ln_gamma(0.5 * nu1)? - ln_gamma(0.5 * nu2)?;
    let integrand = |theta: f64| -> f64 {
        let s = theta.sin();
        let c = theta.cos();
        let lp = if (nu1 - 1.0).abs() < f64::EPSILON && (nu2 - 1.0).abs() < f64::EPSILON {
            log_norm
        } else {
            let t1 = if (nu1 - 1.0).abs() < f64::EPSILON {
                0.0
            } else if s <= 0.0 {
                return 0.0;
            } else {
                (nu1 - 1.0) * s.ln()
            };
            let t2 = if (nu2 - 1.0).abs() < f64::EPSILON {
                0.0
            } else if c <= 0.0 {
                return 0.0;
            } else {
                (nu2 - 1.0) * c.ln()
            };
            log_norm + t1 + t2
        };
        if !lp.is_finite() || lp < -745.0 {
            return 0.0;
        }
        let dens = lp.exp();
        let b = s * s;
        let om_b = c * c;
        let a1 = (w1 * b) / nu1;
        let a2 = (w2 * om_b) / nu2;
        let s_a = a1 + a2;
        let denom_df = (a1 * a1) / nu1 + (a2 * a2) / nu2;
        if !s_a.is_finite() || !denom_df.is_finite() || denom_df <= 0.0 {
            return 0.0;
        }
        let nu_hat = (s_a * s_a) / denom_df;
        let scale_t = (nu_tot * s_a).sqrt();
        let p_cond = match tail_mode {
            TailMode::TwoSided => {
                let Ok(tc) = student_t_two_sided_isf(alpha, nu_hat) else {
                    return f64::NAN;
                };
                let crit = tc * scale_t;
                let (Ok(hi), Ok(lo)) = (nct_sf(crit, nu_tot, delta), nct_cdf(-crit, nu_tot, delta)) else {
                    return f64::NAN;
                };
                (hi + lo).clamp_or_lo(0.0, 1.0)
            }
            TailMode::OneSided(OneSidedDirection::Greater) => {
                let Ok(tc) = student_t_isf(alpha, nu_hat) else {
                    return f64::NAN;
                };
                let crit = tc * scale_t;
                nct_sf(crit, nu_tot, delta).map_or(f64::NAN, |p| p.clamp_or_lo(0.0, 1.0))
            }
            TailMode::OneSided(OneSidedDirection::Less) => {
                let Ok(tc) = student_t_isf(alpha, nu_hat) else {
                    return f64::NAN;
                };
                let crit = tc * scale_t;
                nct_cdf(-crit, nu_tot, delta).map_or(f64::NAN, |p| p.clamp_or_lo(0.0, 1.0))
            }
        };
        p_cond * dens
    };

    let opts = QuadOptions { abs_tol: 1e-10, rel_tol: 1e-9, max_subdivisions: 256 };
    let half_pi = std::f64::consts::FRAC_PI_2;
    let integral = if nu1 > 1.0 && nu2 > 1.0 {
        let theta_mode = ((nu1 - 1.0) / (nu_tot - 2.0)).clamp_or_lo(0.0, 1.0).sqrt().asin();
        let (lo, hi) = if nu_tot > 200.0 {
            let sigma_theta = (2.0 * nu_tot).sqrt().recip();
            ((theta_mode - 12.0 * sigma_theta).max(0.0), (theta_mode + 12.0 * sigma_theta).min(half_pi))
        } else {
            (0.0, half_pi)
        };
        let left = integrate_adaptive(integrand, lo, theta_mode, opts)?;
        let right = integrate_adaptive(integrand, theta_mode, hi, opts)?;
        left + right
    } else {
        integrate_adaptive(integrand, 0.0, half_pi, opts)?
    };

    Ok(PowerEval {
        power: integral.clamp_or_lo(0.0, 1.0),
        actual_df: Some(df0),
        numerator_df: None,
        noncentrality_param: delta,
        critical_value: t_crit_nom,
    })
}

fn z_critical_value(alpha: f64, tail_mode: TailMode) -> Result<f64, StatsError> {
    Ok(match tail_mode {
        TailMode::TwoSided => norm_two_sided_isf(alpha)?,
        TailMode::OneSided(_) => norm_isf(alpha)?,
    })
}

/// Normal-approximation power for Cohen's `h` (Cohen 1988, ch. 6): `delta = h * sqrt(n1 n2 / (n1 + n2))`.
fn two_proportions_h_power(n1: f64, n2: f64, h: f64, alpha: f64, tail_mode: TailMode) -> Result<PowerEval, StatsError> {
    let n_eff = ((n1 * n2) / (n1 + n2)).sqrt();
    let delta = h * n_eff;
    let z_crit = z_critical_value(alpha, tail_mode)?;
    let (crit_out, power) = match tail_mode {
        TailMode::TwoSided => (z_crit, (norm_sf(z_crit - delta) + norm_cdf(-z_crit - delta)).clamp_or_lo(0.0, 1.0)),
        TailMode::OneSided(OneSidedDirection::Greater) => (z_crit, norm_sf(z_crit - delta).clamp_or_lo(0.0, 1.0)),
        TailMode::OneSided(OneSidedDirection::Less) => (-z_crit, norm_cdf(-z_crit - delta).clamp_or_lo(0.0, 1.0)),
    };
    Ok(PowerEval { power, actual_df: None, numerator_df: None, noncentrality_param: delta, critical_value: crit_out })
}

/// Normal-approximation power for `D = p1 - p2`: upper tail `P(Z > (z_a * SE0 + c - D) / SE1)`, lower
/// tail the same with `+D` (two-sided sums both). `SE0` is pooled (Fleiss, Levin & Paik 2003) or
/// unpooled `SE0 = SE1` (Chow, Shao & Wang 2008); the optional continuity correction is
/// `c = (1/n1 + 1/n2) / 2` (Fleiss, Tytun & Ury 1980).
fn two_proportions_p_power(ctx: &ResolvedContext, n1: f64, n2: f64, p1: f64, p2: f64) -> Result<PowerEval, StatsError> {
    if ctx.two_proportions_mode == TwoProportionsMethod::CohensH {
        let h = cohens_h(p1, p2)?;
        return two_proportions_h_power(n1, n2, h, ctx.alpha, ctx.tail_mode);
    }

    let delta = p1 - p2;
    let p_bar = (n1 * p1 + n2 * p2) / (n1 + n2);
    let inv_n = 1.0 / n1 + 1.0 / n2;
    let se1 = (p1 * (1.0 - p1) / n1 + p2 * (1.0 - p2) / n2).sqrt();
    let se0 = match ctx.two_proportions_mode {
        TwoProportionsMethod::PooledNullUnpooledAlt => (p_bar * (1.0 - p_bar) * inv_n).sqrt(),
        TwoProportionsMethod::Unpooled => se1,
        TwoProportionsMethod::CohensH => se1,
    };
    if !se0.is_finite() || se0 <= 0.0 || !se1.is_finite() || se1 <= 0.0 {
        return Err(StatsError::ZeroVariance { context: "two-proportions standard error" });
    }

    let c = if ctx.continuity_correction { 0.5 * inv_n } else { 0.0 };
    let z_crit = z_critical_value(ctx.alpha, ctx.tail_mode)?;
    let (crit_out, power) = match ctx.tail_mode {
        TailMode::TwoSided => {
            let upper = norm_sf((z_crit * se0 + c - delta) / se1);
            let lower = norm_sf((z_crit * se0 + c + delta) / se1);
            (z_crit, (upper + lower).clamp_or_lo(0.0, 1.0))
        }
        TailMode::OneSided(OneSidedDirection::Greater) => (z_crit, norm_sf((z_crit * se0 + c - delta) / se1).clamp_or_lo(0.0, 1.0)),
        TailMode::OneSided(OneSidedDirection::Less) => (-z_crit, norm_sf((z_crit * se0 + c + delta) / se1).clamp_or_lo(0.0, 1.0)),
    };
    Ok(PowerEval { power, actual_df: None, numerator_df: None, noncentrality_param: delta / se0, critical_value: crit_out })
}

fn hyp2f1_half_half(c: f64, w: f64) -> Result<f64, StatsError> {
    if w <= 0.85 || c >= 16.0 {
        let mut sum = 1.0;
        let mut term = 1.0;
        for k in 0..2500 {
            let kf = k as f64;
            term *= ((0.5 + kf) * (0.5 + kf)) / ((c + kf) * (kf + 1.0)) * w;
            sum += term;
            if term.abs() <= 1e-16 * sum.abs() {
                return Ok(sum);
            }
        }
        return Ok(sum);
    }
    // Euler integral representation with t = u^2 and u = 1 - s^2 handles c < 16 as w -> 1 cleanly.
    let log_norm = 4.0_f64.ln() - (ln_gamma(0.5)? + ln_gamma(c - 0.5)? - ln_gamma(c)?);
    let norm = log_norm.exp();
    let one_minus_w = (1.0 - w).max(1e-15);
    let s_split = one_minus_w.powf(0.25).clamp_or_lo(1e-5, 0.5);
    let integrand = |s: f64| -> f64 {
        if s <= 0.0 {
            return 0.0;
        }
        let s2 = s * s;
        let one_minus_u2 = s2 * (2.0 - s2);
        let denom = ((1.0 - w) + w * one_minus_u2).max(1e-300).sqrt();
        s * ((c - 1.5) * one_minus_u2.ln()).exp() / denom
    };
    let i1 = gauss_legendre_32(integrand, 0.0, s_split);
    let i2 = gauss_legendre_32(integrand, s_split, 1.0);
    Ok(norm * (i1 + i2))
}

fn hotelling_ln_prefactor(n: f64) -> Result<f64, StatsError> {
    let x = n - 1.0;
    let half_ln_2pi = 0.5 * (2.0 * std::f64::consts::PI).ln();
    if x < 100.0 {
        return Ok((n - 2.0).ln() + ln_gamma(x)? - ln_gamma(x + 0.5)? - half_ln_2pi);
    }
    // Tricomi & Erdelyi (1951) asymptotic difference for ln(Gamma(x) / Gamma(x + 1/2)).
    let inv = 1.0 / x;
    let inv2 = inv * inv;
    Ok(0.5 * x.ln() + (-inv).ln_1p() + 0.125 * inv - (1.0 / 192.0) * (inv * inv2) + (1.0 / 640.0) * (inv * inv2 * inv2) - half_ln_2pi)
}

fn hotelling_ln_sech(delta: f64) -> f64 {
    let ad = delta.abs();
    if ad <= 1.0 {
        let s = (0.5 * ad).sinh();
        -(2.0 * s * s).ln_1p()
    } else {
        -ad - (-2.0 * ad).exp().ln_1p() + std::f64::consts::LN_2
    }
}

fn hotelling_pdf_z(z: f64, n: f64, rho: f64, ln_c: f64, zeta: f64) -> Result<f64, StatsError> {
    let delta = z - zeta;
    let ln_s = hotelling_ln_sech(delta);
    let prod = rho * delta.tanh();
    let one_plus_rt = if prod < -0.5 {
        let e2 = (-2.0 * delta.abs()).exp();
        ((1.0 - rho.abs()) + (1.0 + rho.abs()) * e2) / (1.0 + e2)
    } else {
        1.0 + prod
    };
    let exponent = ln_c + (n - 2.0) * ln_s + 0.5 * one_plus_rt.max(1e-300).ln();
    if exponent < -745.0 {
        return Ok(0.0);
    }
    let r = z.tanh();
    let w = if rho * r > 0.5 {
        let e2z = (-2.0 * z.abs()).exp();
        let one_m_rr = ((1.0 - rho.abs()) + (1.0 + rho.abs()) * e2z) / (1.0 + e2z);
        1.0 - 0.5 * one_m_rr
    } else {
        0.5 * (1.0 + rho * r)
    };
    Ok(exponent.exp() * hyp2f1_half_half(n - 0.5, w.min(1.0 - 1e-16))?)
}

fn integrate_hotelling_z(n: f64, rho: f64, a: f64, b: f64, mu: f64, sig: f64) -> Result<f64, StatsError> {
    if !(a.is_finite() && b.is_finite()) || b <= a {
        return Ok(0.0);
    }
    let ln_c = hotelling_ln_prefactor(n)?;
    let zeta = rho.atanh();
    let mut pts = Vec::with_capacity(28);
    pts.push(a);
    for &k in &[-160.0, -96.0, -48.0, -24.0, -14.0, -7.0, -3.5, -1.5, -0.5, 0.5, 1.5, 3.5, 7.0, 14.0, 24.0, 48.0, 96.0, 160.0] {
        let p = mu + k * sig;
        if p > a && p < b {
            pts.push(p);
        }
    }
    pts.push(b);
    let mut err: Option<StatsError> = None;
    let mut total = 0.0;
    for win in pts.windows(2) {
        let (u, v) = (win[0], win[1]);
        if v - u <= 1e-15 {
            continue;
        }
        total += gauss_legendre_32(
            |z| {
                if err.is_some() {
                    return 0.0;
                }
                match hotelling_pdf_z(z, n, rho, ln_c, zeta) {
                    Ok(val) => val,
                    Err(e) => {
                        err = Some(e);
                        0.0
                    }
                }
            },
            u,
            v,
        );
        if let Some(e) = err {
            return Err(e);
        }
    }
    Ok(total)
}

/// Exact overflow- and saturation-free conversion `atanh(t / sqrt(t^2 + df)) = asinh(t / sqrt(df))`.
#[inline]
fn t_to_fisher_z(t_crit: f64, df: f64) -> f64 {
    let ratio = t_crit / df.sqrt();
    if ratio.is_finite() { ratio.asinh() } else { t_crit.signum() * (std::f64::consts::LN_2 + t_crit.abs().ln() - 0.5 * df.ln()) }
}

fn hotelling_correlation_power(n: f64, r: f64, alpha: f64, tail_mode: TailMode) -> Result<PowerEval, StatsError> {
    if !n.is_finite() || n <= 2.0 {
        return Err(StatsError::InvalidParameter { name: "sample_size", value: n });
    }
    let df = n - 2.0;
    if r == 0.0 {
        return t_power(df, 0.0, alpha, tail_mode, None);
    }
    let t_crit = match tail_mode {
        TailMode::TwoSided => student_t_two_sided_isf(alpha, df)?,
        TailMode::OneSided(_) => student_t_isf(alpha, df)?,
    };
    let z_crit = t_to_fisher_z(t_crit, df);
    let sig = 1.0 / df.sqrt();
    let span = (14.0 * sig).max(52.0 / df);

    let (crit_out, power) = match tail_mode {
        TailMode::TwoSided => {
            let rho = r.abs();
            let mu = rho.atanh() + rho / (2.0 * (n - 1.0));
            let (z_lo, z_hi) = (mu - span, mu + span);
            let p_mid = integrate_hotelling_z(n, rho, (-z_crit).max(z_lo), z_crit.min(z_hi), mu, sig)?;
            let p = if p_mid <= 0.5 {
                1.0 - p_mid
            } else {
                let p_left = integrate_hotelling_z(n, rho, z_lo, (-z_crit).min(z_hi), mu, sig)?;
                let p_right = integrate_hotelling_z(n, rho, z_crit.max(z_lo), z_hi, mu, sig)?;
                p_left + p_right
            };
            (t_crit, p.clamp_or_lo(0.0, 1.0))
        }
        TailMode::OneSided(dir) => {
            let (rho, crit) = match dir {
                OneSidedDirection::Greater => (r, t_crit),
                OneSidedDirection::Less => (-r, -t_crit),
            };
            let mu = rho.atanh() + rho / (2.0 * (n - 1.0));
            let (z_lo, z_hi) = (mu - span, mu + span);
            let p = if z_crit >= mu {
                integrate_hotelling_z(n, rho, z_crit.max(z_lo), z_hi, mu, sig)?
            } else {
                1.0 - integrate_hotelling_z(n, rho, z_lo, z_crit.min(z_hi), mu, sig)?
            };
            (crit, p.clamp_or_lo(0.0, 1.0))
        }
    };
    let ncp_eff = (r / (1.0 - r * r).sqrt()) * (n - 1.0).sqrt();
    Ok(PowerEval { power, actual_df: Some(df), numerator_df: None, noncentrality_param: ncp_eff, critical_value: crit_out })
}

/// Power for `H0: rho = 0` via Fisher's (1921) *z* (plain or with the `pwr.r.test` *t*-critical
/// hybrid), the exact bivariate-normal distribution of *r* (`ExactTTransform`; Fisher 1915;
/// Hotelling 1953), or the fixed-*x* conditional slope *t*-test (`ConditionalSlopeT`); see
/// [`CorrelationPowerMethod`].
fn correlation_power(method: CorrelationPowerMethod, n: f64, r: f64, alpha: f64, tail_mode: TailMode) -> Result<PowerEval, StatsError> {
    let df = n - 2.0;
    match method {
        CorrelationPowerMethod::FisherZ => {
            if !n.is_finite() || n <= 3.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n });
            }
            let sqrt_n3 = (n - 3.0).sqrt();
            let delta_z = r.atanh() * sqrt_n3;
            let z_crit = z_critical_value(alpha, tail_mode)?;
            let (crit_out, power) = match tail_mode {
                TailMode::TwoSided => (z_crit, (norm_sf(z_crit - delta_z) + norm_cdf(-z_crit - delta_z)).clamp_or_lo(0.0, 1.0)),
                TailMode::OneSided(OneSidedDirection::Greater) => (z_crit, norm_sf(z_crit - delta_z).clamp_or_lo(0.0, 1.0)),
                TailMode::OneSided(OneSidedDirection::Less) => (-z_crit, norm_cdf(-z_crit - delta_z).clamp_or_lo(0.0, 1.0)),
            };
            Ok(PowerEval { power, actual_df: Some(df), numerator_df: None, noncentrality_param: delta_z, critical_value: crit_out })
        }
        CorrelationPowerMethod::FisherZWithTCrit => {
            if !n.is_finite() || n <= 3.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n });
            }
            let t_crit = match tail_mode {
                TailMode::TwoSided => student_t_two_sided_isf(alpha, df)?,
                TailMode::OneSided(_) => student_t_isf(alpha, df)?,
            };
            let zrc = t_to_fisher_z(t_crit, df);
            let zr = r.atanh() + r / (2.0 * (n - 1.0));
            let sqrt_n3 = (n - 3.0).sqrt();
            let (crit_out, power) = match tail_mode {
                TailMode::TwoSided => {
                    let p = norm_sf((zrc - zr) * sqrt_n3) + norm_cdf((-zrc - zr) * sqrt_n3);
                    (t_crit, p.clamp_or_lo(0.0, 1.0))
                }
                TailMode::OneSided(OneSidedDirection::Greater) => (t_crit, norm_sf((zrc - zr) * sqrt_n3).clamp_or_lo(0.0, 1.0)),
                TailMode::OneSided(OneSidedDirection::Less) => (-t_crit, norm_cdf((-zrc - zr) * sqrt_n3).clamp_or_lo(0.0, 1.0)),
            };
            Ok(PowerEval { power, actual_df: Some(df), numerator_df: None, noncentrality_param: zr * sqrt_n3, critical_value: crit_out })
        }
        CorrelationPowerMethod::ExactTTransform => hotelling_correlation_power(n, r, alpha, tail_mode),
        CorrelationPowerMethod::ConditionalSlopeT => {
            if !n.is_finite() || n <= 2.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n });
            }
            let delta = (r / (1.0 - r * r).sqrt()) * n.sqrt();
            t_power(df, delta, alpha, tail_mode, None)
        }
    }
}

/// Evaluate power at a given design. Besides [`t_power`] and the proportion / correlation helpers,
/// one-way ANOVA uses noncentral *F* with `lambda = k n f^2` on `(k - 1, k (n - 1))` df and the
/// chi-square family uses noncentral chi-square with `lambda = N w^2` (Cohen 1988, chs. 7 and 8).
fn eval_power_at(ctx: &ResolvedContext, n1: f64, n2_explicit: Option<f64>) -> Result<PowerEval, StatsError> {
    let eff_n2 = n2_explicit.or(ctx.fixed_n2);
    match &ctx.effect {
        ResolvedEffect::UnpairedT { d, welch_sds, .. } => {
            let n2 = eff_n2.unwrap_or(ctx.allocation_ratio * n1);
            if let Some((mean_diff, sd1, sd2)) = welch_sds {
                welch_exact_power(n1, n2, *mean_diff, *sd1, *sd2, ctx.alpha, ctx.tail_mode)
            } else {
                let df = n1 + n2 - 2.0;
                if n1 < 1.0 || n2 < 1.0 || df <= 0.0 {
                    return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
                }
                let delta = *d * ((n1 * n2) / (n1 + n2)).sqrt();
                t_power(df, delta, ctx.alpha, ctx.tail_mode, None)
            }
        }
        ResolvedEffect::SingleT { d, .. } => {
            let df = n1 - 1.0;
            if df <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let delta = *d * n1.sqrt();
            t_power(df, delta, ctx.alpha, ctx.tail_mode, None)
        }
        ResolvedEffect::Anova { k, f, .. } => {
            let df1 = (*k - 1) as f64;
            let df2 = (*k as f64) * (n1 - 1.0);
            if df2 <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let f_crit = f_isf(ctx.alpha, df1, df2)?;
            let lambda = (*k as f64) * n1 * (*f) * (*f);
            let power = ncf_sf(f_crit, df1, df2, lambda)?.clamp_or_lo(0.0, 1.0);
            Ok(PowerEval { power, actual_df: Some(df2), numerator_df: Some(df1), noncentrality_param: lambda, critical_value: f_crit })
        }
        ResolvedEffect::TwoProportions { p1: Some(p1), p2: Some(p2), .. } => {
            let n2 = eff_n2.unwrap_or(ctx.allocation_ratio * n1);
            if n1 < 1.0 || n2 < 1.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            two_proportions_p_power(ctx, n1, n2, *p1, *p2)
        }
        ResolvedEffect::TwoProportions { h, .. } => {
            let n2 = eff_n2.unwrap_or(ctx.allocation_ratio * n1);
            if n1 < 1.0 || n2 < 1.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            two_proportions_h_power(n1, n2, *h, ctx.alpha, ctx.tail_mode)
        }
        ResolvedEffect::Correlation { r } => correlation_power(ctx.correlation_method, n1, *r, ctx.alpha, ctx.tail_mode),
        ResolvedEffect::ChiSquare { df, w } => {
            if !n1.is_finite() || n1 <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let chi2_crit = chi2_isf(ctx.alpha, *df)?;
            let lambda = n1 * (*w) * (*w);
            let power = ncchi2_sf(chi2_crit, *df, lambda)?.clamp_or_lo(0.0, 1.0);
            Ok(PowerEval { power, actual_df: Some(*df), numerator_df: None, noncentrality_param: lambda, critical_value: chi2_crit })
        }
        ResolvedEffect::LinearRegression { f2, sign, .. } => {
            let df = n1 - 2.0;
            if df <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let delta = *sign * (n1 * (*f2)).sqrt();
            t_power(df, delta, ctx.alpha, ctx.tail_mode, Some(1.0))
        }
        ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } => {
            let n2 = eff_n2.unwrap_or(ctx.allocation_ratio * n1);
            if !n1.is_finite() || !n2.is_finite() || n1 <= 0.0 || n2 <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let k_eff = n2 / n1;
            let (e1, e2) = survival_arm_event_probs(*hr, *p_e1, *p_e2);
            let total_events = n1 * e1 + n2 * e2;
            survival_power_from_events(ctx.survival_method, total_events, *hr, ctx.alpha, k_eff, ctx.tail_mode)
        }
    }
}

/// Evaluate two-arm log-rank survival power from total expected events `D`, hazard ratio `HR`,
/// allocation ratio `k = n2 / n1`, and significance level `alpha` via Schoenfeld (1983) or
/// Freedman (1982).
fn survival_power_from_events(
    method: SurvivalPowerMethod,
    total_events: f64,
    hr: f64,
    alpha: f64,
    k: f64,
    tail_mode: TailMode,
) -> Result<PowerEval, StatsError> {
    if !total_events.is_finite() || total_events <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "target_events", value: total_events });
    }
    let z_crit = z_critical_value(alpha, tail_mode)?;
    if (hr - 1.0).abs() == 0.0 {
        let crit_out = if matches!(tail_mode, TailMode::OneSided(OneSidedDirection::Less)) { -z_crit } else { z_crit };
        return Ok(PowerEval { power: alpha, actual_df: None, numerator_df: None, noncentrality_param: 0.0, critical_value: crit_out });
    }
    let signed_drift = match method {
        SurvivalPowerMethod::Schoenfeld => (total_events * k).sqrt() / (1.0 + k) * hr.ln(),
        SurvivalPowerMethod::Freedman => (total_events * k).sqrt() * (hr - 1.0) / (1.0 + k * hr),
    };
    let (crit_out, power) = match tail_mode {
        TailMode::TwoSided => {
            let p = match method {
                SurvivalPowerMethod::Schoenfeld => schoenfeld_logrank_power(total_events, hr, alpha, k, true)?,
                SurvivalPowerMethod::Freedman => freedman_logrank_power(total_events, hr, alpha, k, true)?,
            };
            (z_crit, p)
        }
        TailMode::OneSided(OneSidedDirection::Greater) => {
            let p = if hr > 1.0 {
                match method {
                    SurvivalPowerMethod::Schoenfeld => schoenfeld_logrank_power(total_events, hr, alpha, k, false)?,
                    SurvivalPowerMethod::Freedman => freedman_logrank_power(total_events, hr, alpha, k, false)?,
                }
            } else {
                norm_cdf(signed_drift - z_crit).clamp_or_lo(0.0, 1.0)
            };
            (z_crit, p)
        }
        TailMode::OneSided(OneSidedDirection::Less) => {
            let p = if hr < 1.0 {
                match method {
                    SurvivalPowerMethod::Schoenfeld => schoenfeld_logrank_power(total_events, hr, alpha, k, false)?,
                    SurvivalPowerMethod::Freedman => freedman_logrank_power(total_events, hr, alpha, k, false)?,
                }
            } else {
                norm_cdf(-signed_drift - z_crit).clamp_or_lo(0.0, 1.0)
            };
            (-z_crit, p)
        }
    };
    Ok(PowerEval { power, actual_df: None, numerator_df: None, noncentrality_param: signed_drift, critical_value: crit_out })
}

// ============================================================================
// Root-Finding Solvers (SampleSize & DetectableEffect)
// ============================================================================

fn min_continuous_n(ctx: &ResolvedContext) -> f64 {
    min_continuous_n_for(ctx, None)
}

fn min_continuous_n_for(ctx: &ResolvedContext, n2_explicit: Option<f64>) -> f64 {
    let eff_n2 = n2_explicit.or(ctx.fixed_n2);
    match ctx.family {
        PowerTestFamily::TwoSampleUnpairedT => {
            if let Some(n2_fix) = eff_n2 {
                return match &ctx.effect {
                    ResolvedEffect::UnpairedT { welch_sds: Some(_), .. } => MIN_WELCH_CONTINUOUS_N,
                    _ => (2.25 - n2_fix).max(1.0),
                };
            }
            let k = ctx.allocation_ratio;
            match &ctx.effect {
                ResolvedEffect::UnpairedT { welch_sds: Some(_), .. } => {
                    let mut n1 = MIN_WELCH_CONTINUOUS_N.max(MIN_WELCH_CONTINUOUS_N / k);
                    while n1.is_finite() && k * n1 < MIN_WELCH_CONTINUOUS_N {
                        n1 = n1.next_up();
                    }
                    n1
                }
                _ => (2.25 / (1.0 + k)).max(1.0).max((1.0 + 1e-12) / k),
            }
        }
        PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT => 1.25,
        PowerTestFamily::OneWayAnova => {
            let k = match &ctx.effect {
                ResolvedEffect::Anova { k, .. } => *k as f64,
                _ => 2.0,
            };
            1.0 + 0.5 / k
        }
        PowerTestFamily::TwoProportions => {
            if eff_n2.is_some() {
                1.0
            } else {
                1.0_f64.max((1.0 + 1e-12) / ctx.allocation_ratio)
            }
        }
        PowerTestFamily::ChiSquare => 1.0,
        PowerTestFamily::Correlation => match ctx.correlation_method {
            CorrelationPowerMethod::ExactTTransform | CorrelationPowerMethod::ConditionalSlopeT => 2.25,
            CorrelationPowerMethod::FisherZ | CorrelationPowerMethod::FisherZWithTCrit => 3.005,
        },
        PowerTestFamily::SimpleLinearRegression => 2.25,
        PowerTestFamily::LogRankSurvival => {
            if eff_n2.is_some() {
                1.0
            } else {
                1.0_f64.max((1.0 + 1e-12) / ctx.allocation_ratio)
            }
        }
    }
}

/// Contextual minimum valid integer primary sample size `n1`, accounting for
/// `CorrelationPowerMethod` (`3` for `ExactTTransform | ConditionalSlopeT`, `4` for
/// `FisherZ | FisherZWithTCrit`) and homoscedastic `TwoSampleUnpairedT` (`1` when effective
/// `n2 >= 2`, `2` for Welch or `n2 < 2`).
fn min_integer_n_for_context(ctx: &ResolvedContext, n2_explicit: Option<f64>) -> Result<usize, StatsError> {
    match ctx.family {
        PowerTestFamily::Correlation => Ok(match ctx.correlation_method {
            CorrelationPowerMethod::ExactTTransform | CorrelationPowerMethod::ConditionalSlopeT => 3,
            CorrelationPowerMethod::FisherZ | CorrelationPowerMethod::FisherZWithTCrit => 4,
        }),
        PowerTestFamily::TwoSampleUnpairedT => {
            if matches!(&ctx.effect, ResolvedEffect::UnpairedT { welch_sds: Some(_), .. }) {
                return Ok(2);
            }
            let n2_at_one = match n2_explicit.or(ctx.fixed_n2) {
                Some(n2_raw) => f64_to_checked_usize("sample_size_group2", n2_raw.ceil())?.max(1),
                None => f64_to_checked_usize("sample_size", ctx.allocation_ratio.ceil())?.max(1),
            };
            Ok(if n2_at_one >= 2 { 1 } else { 2 })
        }
        _ => Ok(ctx.family.min_integer_n()),
    }
}

fn min_curve_integer_n(ctx: &ResolvedContext) -> Result<usize, StatsError> {
    let base = min_integer_n_for_context(ctx, None)?;
    match ctx.family {
        PowerTestFamily::TwoSampleUnpairedT => {
            if let Some(n2_fix) = ctx.fixed_n2 {
                let need = match &ctx.effect {
                    ResolvedEffect::UnpairedT { welch_sds: Some(_), .. } => 2,
                    _ => {
                        let n2_int = f64_to_checked_usize("sample_size_group2", n2_fix.ceil())?.max(1);
                        3usize.saturating_sub(n2_int).max(1)
                    }
                };
                return Ok(base.max(need));
            }
            let need = match &ctx.effect {
                ResolvedEffect::UnpairedT { welch_sds: Some(_), .. } => {
                    let start = (MIN_WELCH_CONTINUOUS_N / ctx.allocation_ratio).ceil().max(MIN_WELCH_CONTINUOUS_N);
                    let mut n = f64_to_checked_usize("sample_size", start)?;
                    while (n as f64) * ctx.allocation_ratio < MIN_WELCH_CONTINUOUS_N {
                        n = n.checked_add(1).ok_or(StatsError::InvalidParameter { name: "sample_size", value: f64::INFINITY })?;
                    }
                    n
                }
                _ => {
                    let start = (1.0 / ctx.allocation_ratio).max(2.25 / (1.0 + ctx.allocation_ratio)).ceil().max(1.0);
                    let mut n = f64_to_checked_usize("sample_size", start)?;
                    while (n as f64) * ctx.allocation_ratio < 1.0 || (n as f64) + (n as f64) * ctx.allocation_ratio - 2.0 <= 0.0 {
                        n = n.checked_add(1).ok_or(StatsError::InvalidParameter { name: "sample_size", value: f64::INFINITY })?;
                    }
                    n
                }
            };
            Ok(base.max(need))
        }
        PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival => {
            if ctx.fixed_n2.is_some() {
                return Ok(base.max(1));
            }
            let mut n = f64_to_checked_usize("sample_size", (1.0 / ctx.allocation_ratio).ceil())?;
            while (n as f64) * ctx.allocation_ratio < 1.0 {
                n = n.checked_add(1).ok_or(StatsError::InvalidParameter { name: "sample_size", value: f64::INFINITY })?;
            }
            Ok(base.max(n))
        }
        _ => Ok(base),
    }
}

fn validate_directional_effect_for_sample_size(ctx: &ResolvedContext, target_power: f64) -> Result<(), StatsError> {
    let signed = match &ctx.effect {
        ResolvedEffect::UnpairedT { d, .. } | ResolvedEffect::SingleT { d, .. } => *d,
        ResolvedEffect::Anova { f, .. } => *f,
        ResolvedEffect::TwoProportions { p1: Some(p1), p2: Some(p2), .. } => *p1 - *p2,
        ResolvedEffect::TwoProportions { p1: Some(_), p2: None, .. } => {
            return Err(StatsError::InvalidParameter { name: "p2", value: f64::NAN });
        }
        ResolvedEffect::TwoProportions { h, .. } => *h,
        ResolvedEffect::Correlation { r } => *r,
        ResolvedEffect::ChiSquare { w, .. } => *w,
        ResolvedEffect::LinearRegression { f2, sign, .. } => *sign * f2.sqrt(),
        ResolvedEffect::LogRankSurvival { hr, .. } => hr.ln(),
    };

    if signed == 0.0 {
        return Err(StatsError::InvalidParameter { name: "effect_size", value: 0.0 });
    }
    if target_power <= ctx.alpha {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    match ctx.tail_mode {
        TailMode::OneSided(OneSidedDirection::Greater) if signed < 0.0 => {
            return Err(StatsError::InvalidParameter { name: "effect_size", value: signed });
        }
        TailMode::OneSided(OneSidedDirection::Less) if signed > 0.0 => {
            return Err(StatsError::InvalidParameter { name: "effect_size", value: signed });
        }
        _ => {}
    }
    Ok(())
}

fn asymptotic_n_guess(ctx: &ResolvedContext, target_power: f64) -> f64 {
    let z_alpha = z_critical_value(ctx.alpha, ctx.tail_mode).unwrap_or(1.96);
    let z_beta = norm_ppf(target_power).unwrap_or(0.84);
    let z_sum = (z_alpha + z_beta).abs().max(0.5);
    let k = ctx.allocation_ratio;

    match &ctx.effect {
        ResolvedEffect::UnpairedT { d, .. } => ((z_sum / d.abs().max(1e-6)).powi(2) * (1.0 + k) / k).max(4.0),
        ResolvedEffect::SingleT { d, .. } => ((z_sum / d.abs().max(1e-6)).powi(2) + 1.5).max(4.0),
        ResolvedEffect::Anova { f, k: groups, .. } => {
            let num = (z_sum + ((*groups - 1) as f64).sqrt()).powi(2);
            (num / ((*groups as f64) * f.abs().max(1e-6).powi(2))).max(4.0)
        }
        ResolvedEffect::TwoProportions { p1: Some(p1), p2: Some(p2), .. } if ctx.two_proportions_mode != TwoProportionsMethod::CohensH => {
            let delta = (p1 - p2).abs().max(1e-6);
            let p_bar = (*p1 + k * *p2) / (1.0 + k);
            let s0 = (p_bar * (1.0 - p_bar) * (1.0 + 1.0 / k)).sqrt();
            let s1 = (*p1 * (1.0 - *p1) + *p2 * (1.0 - *p2) / k).sqrt();
            ((z_alpha * s0 + z_beta * s1) / delta).powi(2).max(2.0)
        }
        ResolvedEffect::TwoProportions { p1: Some(_), p2: None, .. } => 10.0,
        ResolvedEffect::TwoProportions { h, .. } => ((z_sum / h.abs().max(1e-6)).powi(2) * (1.0 + k) / k).max(2.0),
        ResolvedEffect::Correlation { r } => ((z_sum / r.atanh().abs().max(1e-6)).powi(2) + 3.0).max(5.0),
        ResolvedEffect::ChiSquare { w, df } => ((z_sum + df.sqrt()).powi(2) / w.abs().max(1e-6).powi(2)).max(2.0),
        ResolvedEffect::LinearRegression { f2, .. } => ((z_sum * z_sum) / f2.abs().max(1e-8) + 2.0).max(4.0),
        ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } => {
            let p_bar = survival_pooled_event_prob(*hr, *p_e1, *p_e2, k).max(1e-6);
            let ln_hr = hr.ln().abs().max(1e-6);
            let events = ((1.0 + k) * (1.0 + k) / k) * (z_sum / ln_hr).powi(2);
            (events / ((1.0 + k) * p_bar)).max(2.0)
        }
    }
}

fn solve_continuous_n(ctx: &ResolvedContext) -> Result<f64, StatsError> {
    let target_power = ctx.target_power.ok_or(StatsError::InvalidParameter { name: "target_power", value: f64::NAN })?;
    validate_directional_effect_for_sample_size(ctx, target_power)?;

    let n_min = min_continuous_n(ctx);
    if ctx.family == PowerTestFamily::ChiSquare
        && let ResolvedEffect::ChiSquare { df, w } = &ctx.effect
    {
        let chi2_crit = chi2_isf(ctx.alpha, *df)?;
        let lambda = solve_chi2_lambda(chi2_crit, *df, target_power)?;
        let n_cont = (lambda / (*w * *w)).max(n_min);
        if !n_cont.is_finite() || n_cont > MAX_CONTINUOUS_N {
            return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
        }
        return Ok(n_cont);
    }
    if ctx.family == PowerTestFamily::LogRankSurvival
        && ctx.fixed_n2.is_none()
        && let ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } = &ctx.effect
    {
        let two_sided = matches!(ctx.tail_mode, TailMode::TwoSided);
        let events = match ctx.survival_method {
            SurvivalPowerMethod::Schoenfeld => schoenfeld_logrank_events(*hr, ctx.alpha, target_power, ctx.allocation_ratio, two_sided)?,
            SurvivalPowerMethod::Freedman => freedman_logrank_events(*hr, ctx.alpha, target_power, ctx.allocation_ratio, two_sided)?,
        };
        let (e1, e2) = survival_arm_event_probs(*hr, *p_e1, *p_e2);
        let (n1, _n2, _total) = survival_sample_size_from_events(events, e1, e2, ctx.allocation_ratio)?;
        if !n1.is_finite() || n1 > MAX_CONTINUOUS_N {
            return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
        }
        return Ok(n1);
    }

    let guess = asymptotic_n_guess(ctx, target_power).max(n_min + 1.0);
    let mut lo = (0.25 * guess).max(n_min);
    let mut hi = (2.0 * guess).max(n_min + 4.0);

    let eval = |n: f64| -> f64 { eval_power_at(ctx, n, None).map_or(f64::NAN, |e| e.power - target_power) };

    let mut f_lo = eval(lo);
    if !f_lo.is_finite() {
        return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
    }
    if f_lo > 0.0 {
        if lo > n_min {
            lo = n_min;
            f_lo = eval(lo);
            if !f_lo.is_finite() {
                return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
            }
        }
        if f_lo >= 0.0 {
            return Ok(n_min);
        }
    }

    let mut f_hi = eval(hi);
    for _ in 0..48 {
        if !f_hi.is_finite() {
            return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
        }
        if f_hi >= 0.0 {
            return Ok(brent_root(eval, lo, hi, ROOT_TOL)?);
        }
        lo = hi;
        hi *= 2.0;
        if hi > MAX_CONTINUOUS_N {
            return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
        }
        f_hi = eval(hi);
    }
    Err(StatsError::NotConverged { algorithm: "solve_continuous_n" })
}

fn solve_chi2_lambda(chi2_crit: f64, df: f64, target_power: f64) -> Result<f64, StatsError> {
    let eval = |lam: f64| -> f64 { ncchi2_sf(chi2_crit, df, lam).map_or(f64::NAN, |p| p - target_power) };
    let mut lo = 0.0_f64;
    let mut hi = (df + 8.0).max(4.0);
    for _ in 0..48 {
        if eval(hi) >= 0.0 {
            return Ok(brent_root(eval, lo, hi, ROOT_TOL)?);
        }
        lo = hi;
        hi *= 2.5;
    }
    Err(StatsError::NotConverged { algorithm: "solve_chi2_lambda" })
}

fn solve_t_delta(df: f64, alpha: f64, tail_mode: TailMode, target_power: f64) -> Result<f64, StatsError> {
    let p_zero = t_power(df, 0.0, alpha, tail_mode, None)?.power;
    if (p_zero - target_power).abs() <= 1e-13 && matches!(tail_mode, TailMode::OneSided(_)) {
        return Ok(0.0);
    }
    if matches!(tail_mode, TailMode::TwoSided) && target_power <= p_zero {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }

    let search_positive = match tail_mode {
        TailMode::TwoSided | TailMode::OneSided(OneSidedDirection::Greater) => target_power >= p_zero,
        TailMode::OneSided(OneSidedDirection::Less) => target_power < p_zero,
    };

    let eval = |delta: f64| -> f64 { t_power(df, delta, alpha, tail_mode, None).map_or(f64::NAN, |e| e.power - target_power) };
    let f_zero = p_zero - target_power;
    if search_positive {
        let mut lo = 0.0_f64;
        let mut f_lo = f_zero;
        let mut hi = 2.0_f64;
        for _ in 0..48 {
            let f_hi = eval(hi);
            if !f_hi.is_finite() {
                break;
            }
            if f_lo * f_hi <= 0.0 {
                return Ok(brent_root(eval, lo, hi, ROOT_TOL)?);
            }
            lo = hi;
            f_lo = f_hi;
            hi *= 2.0;
        }
    } else {
        let mut hi = 0.0_f64;
        let mut f_hi = f_zero;
        let mut lo = -2.0_f64;
        for _ in 0..48 {
            let f_lo = eval(lo);
            if !f_lo.is_finite() {
                break;
            }
            if f_lo * f_hi <= 0.0 {
                return Ok(brent_root(eval, lo, hi, ROOT_TOL)?);
            }
            hi = lo;
            f_hi = f_lo;
            lo *= 2.0;
        }
    }
    Err(StatsError::NotConverged { algorithm: "solve_t_delta" })
}

fn solve_welch_mean_diff(n1: f64, n2: f64, sd1: f64, sd2: f64, alpha: f64, tail_mode: TailMode, target_power: f64) -> Result<f64, StatsError> {
    let p_zero = welch_exact_power(n1, n2, 0.0, sd1, sd2, alpha, tail_mode)?.power;
    if (p_zero - target_power).abs() <= 1e-13 && matches!(tail_mode, TailMode::OneSided(_)) {
        return Ok(0.0);
    }
    if matches!(tail_mode, TailMode::TwoSided) && target_power <= p_zero {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }

    let search_positive = match tail_mode {
        TailMode::TwoSided | TailMode::OneSided(OneSidedDirection::Greater) => target_power >= p_zero,
        TailMode::OneSided(OneSidedDirection::Less) => target_power < p_zero,
    };

    let se = ((sd1 * sd1) / n1 + (sd2 * sd2) / n2).sqrt();
    let eval = |delta: f64| -> f64 { welch_exact_power(n1, n2, delta * se, sd1, sd2, alpha, tail_mode).map_or(f64::NAN, |e| e.power - target_power) };
    let f_zero = p_zero - target_power;
    if search_positive {
        let mut lo = 0.0_f64;
        let mut f_lo = f_zero;
        let mut hi = 2.0_f64;
        for _ in 0..48 {
            let f_hi = eval(hi);
            if !f_hi.is_finite() {
                break;
            }
            if f_lo * f_hi <= 0.0 {
                return Ok(brent_root(eval, lo, hi, ROOT_TOL)? * se);
            }
            lo = hi;
            f_lo = f_hi;
            hi *= 2.0;
        }
    } else {
        let mut hi = 0.0_f64;
        let mut f_hi = f_zero;
        let mut lo = -2.0_f64;
        for _ in 0..48 {
            let f_lo = eval(lo);
            if !f_lo.is_finite() {
                break;
            }
            if f_lo * f_hi <= 0.0 {
                return Ok(brent_root(eval, lo, hi, ROOT_TOL)? * se);
            }
            hi = lo;
            f_hi = f_lo;
            lo *= 2.0;
        }
    }
    Err(StatsError::NotConverged { algorithm: "solve_welch_mean_diff" })
}

fn solve_anova_f(k: usize, n_per_group: f64, alpha: f64, target_power: f64) -> Result<f64, StatsError> {
    let df1 = (k - 1) as f64;
    let df2 = (k as f64) * (n_per_group - 1.0);
    if df2 <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sample_size", value: n_per_group });
    }
    if target_power <= alpha {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    let f_crit = f_isf(alpha, df1, df2)?;
    let eval = |f: f64| -> f64 {
        let lam = (k as f64) * n_per_group * f * f;
        ncf_sf(f_crit, df1, df2, lam).map_or(f64::NAN, |p| p - target_power)
    };
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    for _ in 0..48 {
        if eval(hi) >= 0.0 {
            return Ok(brent_root(eval, lo, hi, ROOT_TOL)?);
        }
        lo = hi;
        hi *= 2.0;
    }
    Err(StatsError::NotConverged { algorithm: "solve_anova_f" })
}

fn solve_correlation_r(ctx: &ResolvedContext, n: f64, target_power: f64) -> Result<f64, StatsError> {
    let p_zero = correlation_power(ctx.correlation_method, n, 0.0, ctx.alpha, ctx.tail_mode)?.power;
    if (target_power - p_zero).abs() <= 1e-13 && matches!(ctx.tail_mode, TailMode::OneSided(_)) {
        return Ok(0.0);
    }
    if matches!(ctx.tail_mode, TailMode::TwoSided) && target_power <= p_zero {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    let search_positive = match ctx.tail_mode {
        TailMode::TwoSided | TailMode::OneSided(OneSidedDirection::Greater) => target_power >= p_zero,
        TailMode::OneSided(OneSidedDirection::Less) => target_power < p_zero,
    };
    let eval =
        |r: f64| -> f64 { correlation_power(ctx.correlation_method, n, r, ctx.alpha, ctx.tail_mode).map_or(f64::NAN, |e| e.power - target_power) };
    let max_r = 1.0 - 1e-12;
    let (lo, hi) = if search_positive { (0.0, max_r) } else { (-max_r, 0.0) };
    let f_lo = eval(lo);
    let f_hi = eval(hi);
    if !f_lo.is_finite() || !f_hi.is_finite() || f_lo * f_hi > 0.0 {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    Ok(brent_root(eval, lo, hi, ROOT_TOL)?)
}

fn solve_two_proportions_p2(
    ctx: &ResolvedContext,
    n1: f64,
    n2: f64,
    p1: f64,
    hint_p2: Option<f64>,
    target_power: f64,
) -> Result<(f64, f64), StatsError> {
    let eps = 1e-9;
    let p_zero = two_proportions_p_power(ctx, n1, n2, p1, p1)?.power;
    if (target_power - p_zero).abs() <= 1e-13 && matches!(ctx.tail_mode, TailMode::OneSided(_)) {
        return Ok((p1, 0.0));
    }
    if matches!(ctx.tail_mode, TailMode::TwoSided) && target_power <= p_zero {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    let eval_p2 = |p2: f64| -> f64 { two_proportions_p_power(ctx, n1, n2, p1, p2).map_or(f64::NAN, |e| e.power - target_power) };

    let solve_bracket = |lo: f64, hi: f64| -> Option<f64> {
        let f_lo = eval_p2(lo);
        let f_hi = eval_p2(hi);
        if f_lo.is_finite() && f_hi.is_finite() && f_lo * f_hi <= 0.0 { brent_root(eval_p2, lo, hi, ROOT_TOL).ok() } else { None }
    };
    let solve_lower = || solve_bracket(eps, p1);
    let solve_upper = || solve_bracket(p1, 1.0 - eps);

    let p2 = match ctx.tail_mode {
        TailMode::OneSided(OneSidedDirection::Greater) => {
            if target_power >= p_zero {
                solve_lower()
            } else {
                solve_upper()
            }
        }
        TailMode::OneSided(OneSidedDirection::Less) => {
            if target_power >= p_zero {
                solve_upper()
            } else {
                solve_lower()
            }
        }
        TailMode::TwoSided => match hint_p2 {
            Some(h2) if h2 < p1 => solve_lower().or_else(solve_upper),
            Some(h2) if h2 > p1 => solve_upper().or_else(solve_lower),
            _ if p1 <= 0.5 => solve_upper().or_else(solve_lower),
            _ => solve_lower().or_else(solve_upper),
        },
    };
    let p2_val = p2.ok_or(StatsError::InvalidParameter { name: "target_power", value: target_power })?;
    Ok((p2_val, cohens_h(p1, p2_val)?))
}

/// Solve minimum detectable Cohen's `h` in `[-pi, pi]` (Cohen 1988, ch. 6), returning
/// [`StatsError::InvalidParameter`] when `target_power` cannot be achieved within `|h| <= pi`.
fn solve_two_proportions_h(ctx: &ResolvedContext, n1: f64, n2: f64, target_power: f64) -> Result<f64, StatsError> {
    let p_zero = two_proportions_h_power(n1, n2, 0.0, ctx.alpha, ctx.tail_mode)?.power;
    if (target_power - p_zero).abs() <= 1e-13 && matches!(ctx.tail_mode, TailMode::OneSided(_)) {
        return Ok(0.0);
    }
    if matches!(ctx.tail_mode, TailMode::TwoSided) && target_power <= p_zero {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    let search_positive = match ctx.tail_mode {
        TailMode::TwoSided | TailMode::OneSided(OneSidedDirection::Greater) => target_power >= p_zero,
        TailMode::OneSided(OneSidedDirection::Less) => target_power < p_zero,
    };
    let eval = |h: f64| -> f64 { two_proportions_h_power(n1, n2, h, ctx.alpha, ctx.tail_mode).map_or(f64::NAN, |e| e.power - target_power) };
    let max_h = std::f64::consts::PI;
    let (lo, hi) = if search_positive { (0.0, max_h) } else { (-max_h, 0.0) };
    let f_lo = eval(lo);
    let f_hi = eval(hi);
    if !f_lo.is_finite() || !f_hi.is_finite() || f_lo * f_hi > 0.0 {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    Ok(brent_root(eval, lo, hi, ROOT_TOL)?)
}

fn solve_detectable_effect(ctx: &mut ResolvedContext, n1: f64, n2_explicit: Option<f64>) -> Result<(), StatsError> {
    let target_power = ctx.target_power.ok_or(StatsError::InvalidParameter { name: "target_power", value: f64::NAN })?;
    let n2 = n2_explicit.unwrap_or(ctx.allocation_ratio * n1);

    if let ResolvedEffect::TwoProportions { p1: Some(p1), p2: hint_p2, .. } = &ctx.effect {
        if n1 < 1.0 || n2 < 1.0 {
            return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
        }
        let (solved_p2, solved_h) = solve_two_proportions_p2(ctx, n1, n2, *p1, *hint_p2, target_power)?;
        if let ResolvedEffect::TwoProportions { p2, h, .. } = &mut ctx.effect {
            *p2 = Some(solved_p2);
            *h = solved_h;
        }
        return Ok(());
    }
    if matches!(&ctx.effect, ResolvedEffect::TwoProportions { p1: None, .. }) {
        if n1 < 1.0 || n2 < 1.0 {
            return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
        }
        let solved_h = solve_two_proportions_h(ctx, n1, n2, target_power)?;
        if let ResolvedEffect::TwoProportions { h, .. } = &mut ctx.effect {
            *h = solved_h;
        }
        return Ok(());
    }
    if matches!(&ctx.effect, ResolvedEffect::Correlation { .. }) {
        let solved_r = solve_correlation_r(ctx, n1, target_power)?;
        if let ResolvedEffect::Correlation { r } = &mut ctx.effect {
            *r = solved_r;
        }
        return Ok(());
    }

    match &mut ctx.effect {
        ResolvedEffect::UnpairedT { d, welch_sds, .. } => {
            if let Some((mean_diff, sd1, sd2)) = welch_sds {
                *mean_diff = solve_welch_mean_diff(n1, n2, *sd1, *sd2, ctx.alpha, ctx.tail_mode, target_power)?;
                let eff_sd = ((ctx.allocation_ratio * *sd1 * *sd1 + *sd2 * *sd2) / (ctx.allocation_ratio + 1.0)).sqrt();
                *d = *mean_diff / eff_sd;
            } else {
                let df = n1 + n2 - 2.0;
                if n1 < 1.0 || n2 < 1.0 || df <= 0.0 {
                    return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
                }
                let delta = solve_t_delta(df, ctx.alpha, ctx.tail_mode, target_power)?;
                *d = delta / ((n1 * n2) / (n1 + n2)).sqrt();
            }
        }
        ResolvedEffect::SingleT { d, .. } => {
            let df = n1 - 1.0;
            if df <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let delta = solve_t_delta(df, ctx.alpha, ctx.tail_mode, target_power)?;
            *d = delta / n1.sqrt();
        }
        ResolvedEffect::Anova { k, f, .. } => {
            *f = solve_anova_f(*k, n1, ctx.alpha, target_power)?;
        }
        ResolvedEffect::TwoProportions { .. } | ResolvedEffect::Correlation { .. } => {}
        ResolvedEffect::ChiSquare { df, w } => {
            if !n1.is_finite() || n1 <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            if target_power <= ctx.alpha {
                return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
            }
            let chi2_crit = chi2_isf(ctx.alpha, *df)?;
            let lambda = solve_chi2_lambda(chi2_crit, *df, target_power)?;
            *w = (lambda / n1).sqrt();
        }
        ResolvedEffect::LinearRegression { f2, sign, .. } => {
            let df = n1 - 2.0;
            if df <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let delta = solve_t_delta(df, ctx.alpha, ctx.tail_mode, target_power)?;
            *f2 = (delta * delta) / n1;
            *sign = if delta < 0.0 { -1.0 } else { 1.0 };
        }
        ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, hint_hr_gt1 } => {
            if target_power <= ctx.alpha && matches!(ctx.tail_mode, TailMode::TwoSided) {
                return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
            }
            let two_sided = matches!(ctx.tail_mode, TailMode::TwoSided);
            let k_eff = if ctx.target_events.is_some() && n2_explicit.is_none() {
                ctx.allocation_ratio
            } else {
                if !n1.is_finite() || !n2.is_finite() || n1 <= 0.0 || n2 <= 0.0 {
                    return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
                }
                n2 / n1
            };
            let hr_gt1 = match ctx.tail_mode {
                TailMode::OneSided(OneSidedDirection::Greater) => true,
                TailMode::OneSided(OneSidedDirection::Less) => false,
                TailMode::TwoSided => *hint_hr_gt1,
            };
            let fixed_events = match (ctx.target_events, *p_e1, *p_e2) {
                (Some(d), _, _) => Some(d),
                (None, Some(e1), Some(e2)) => Some(n1 * e1 + n2 * e2),
                (None, None, None) => Some(n1 + n2),
                _ => None,
            };
            if let Some(total_events) = fixed_events {
                let solved_hr = match ctx.survival_method {
                    SurvivalPowerMethod::Schoenfeld => {
                        schoenfeld_logrank_detectable_hr(total_events, ctx.alpha, target_power, k_eff, two_sided, hr_gt1)?
                    }
                    SurvivalPowerMethod::Freedman => freedman_logrank_detectable_hr(total_events, ctx.alpha, target_power, k_eff, two_sided, hr_gt1)?,
                };
                *hr = solved_hr;
            } else {
                // Fixed sample sizes (n1, n2) with only one arm event probability supplied:
                // total expected events D(HR) depends on HR via S_2 = S_1^HR (or S_1 = S_2^(1/HR)).
                let eval_ln_hr = |ln_hr: f64| -> f64 {
                    let cand_hr = ln_hr.exp();
                    let (e1, e2) = survival_arm_event_probs(cand_hr, *p_e1, *p_e2);
                    let d = n1 * e1 + n2 * e2;
                    survival_power_from_events(ctx.survival_method, d, cand_hr, ctx.alpha, k_eff, ctx.tail_mode)
                        .map_or(f64::NAN, |ev| ev.power - target_power)
                };
                let (lo, hi) = if hr_gt1 { (0.0, 20.0) } else { (-20.0, 0.0) };
                let f_lo = eval_ln_hr(lo);
                let f_hi = eval_ln_hr(hi);
                if !f_lo.is_finite() || !f_hi.is_finite() || f_lo * f_hi > 0.0 {
                    return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
                }
                let solved_ln_hr = brent_root(eval_ln_hr, lo, hi, ROOT_TOL)?;
                *hr = solved_ln_hr.exp();
            }
        }
    }
    Ok(())
}

// ============================================================================
// Integer Ceiling, Metadata Extraction & Public API
// ============================================================================

fn extract_input_n(req: &PowerAnalysisRequest, ctx: &ResolvedContext) -> Result<(f64, Option<f64>), StatsError> {
    if req.family == PowerTestFamily::LogRankSurvival
        && req.sample_size.is_none()
        && let Some(events) = ctx.target_events
    {
        let p_bar = match &ctx.effect {
            ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } => survival_pooled_event_prob(*hr, *p_e1, *p_e2, ctx.allocation_ratio),
            _ => 1.0,
        };
        let n1 = events / ((1.0 + ctx.allocation_ratio) * p_bar);
        if !n1.is_finite() || n1 <= 0.0 || n1 > MAX_CONTINUOUS_N {
            return Err(StatsError::InvalidParameter { name: "target_events", value: events });
        }
        return Ok((n1, None));
    }
    let is_welch = matches!(&ctx.effect, ResolvedEffect::UnpairedT { welch_sds: Some(_), .. });
    let is_two_arm = matches!(req.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival);
    let n2 = match req.sample_size_group2 {
        Some(v) => {
            if !is_two_arm {
                return Err(StatsError::IncompatibleAnalysisSpec { expected: "sample_size_group2 is only valid for two-sample designs" });
            }
            let min_n2 = if is_welch { MIN_WELCH_CONTINUOUS_N } else { 1.0 };
            if !v.is_finite() || v < min_n2 || v > MAX_CONTINUOUS_N {
                return Err(StatsError::InvalidParameter { name: "sample_size_group2", value: v });
            }
            Some(v)
        }
        None => None,
    };
    let n1 = req.sample_size.ok_or(StatsError::InvalidParameter { name: "sample_size", value: f64::NAN })?;
    let n_min = min_continuous_n_for(ctx, n2);
    if !n1.is_finite() || n1 < n_min || n1 > MAX_CONTINUOUS_N {
        return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
    }
    Ok((n1, n2))
}

fn min_group2_integer_n(ctx: &ResolvedContext) -> usize {
    match &ctx.effect {
        ResolvedEffect::UnpairedT { welch_sds: Some(_), .. } => 2,
        _ => 1,
    }
}

fn checked_two_sample_or_total_counts(ctx: &ResolvedContext, n1: usize, n2_explicit: Option<f64>) -> Result<(Option<usize>, usize), StatsError> {
    match ctx.family {
        PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival => {
            let n2_min = min_group2_integer_n(ctx);
            let mut n2 = match n2_explicit.or(ctx.fixed_n2) {
                Some(n2v) => f64_to_checked_usize("sample_size_group2", n2v.ceil())?,
                None => f64_to_checked_usize("sample_size", ((n1 as f64) * ctx.allocation_ratio).ceil())?,
            };
            n2 = n2.max(n2_min);
            if matches!(ctx.family, PowerTestFamily::TwoSampleUnpairedT) && n1.saturating_add(n2) <= 2 {
                n2 = n2.max(3usize.saturating_sub(n1));
            }
            let tot = n1.checked_add(n2).ok_or(StatsError::InvalidParameter { name: "total_n", value: f64::INFINITY })?;
            Ok((Some(n2), tot))
        }
        PowerTestFamily::OneWayAnova => {
            let k = match &ctx.effect {
                ResolvedEffect::Anova { k, .. } => *k,
                _ => 2,
            };
            let tot = k.checked_mul(n1).ok_or(StatsError::InvalidParameter { name: "total_n", value: f64::INFINITY })?;
            Ok((None, tot))
        }
        _ => Ok((None, n1)),
    }
}

fn ceiling_counts(ctx: &ResolvedContext, n1_cont: f64, n2_explicit: Option<f64>) -> Result<(usize, Option<usize>, usize), StatsError> {
    let min_int = min_integer_n_for_context(ctx, n2_explicit)?;
    let n1_ceil = f64_to_checked_usize("sample_size", n1_cont.ceil())?.max(min_int);
    let (n_group2, total_n) = checked_two_sample_or_total_counts(ctx, n1_ceil, n2_explicit)?;
    Ok((n1_ceil, n_group2, total_n))
}

struct DerivedEffectSummary {
    canonical: f64,
    raw: Option<f64>,
    implied_p2: Option<f64>,
    cohens_h: Option<f64>,
    implied_r_squared: Option<f64>,
}

fn summarize_effect(effect: &ResolvedEffect) -> DerivedEffectSummary {
    match effect {
        ResolvedEffect::UnpairedT { d, raw_scale_sd, .. } | ResolvedEffect::SingleT { d, raw_scale_sd } => {
            DerivedEffectSummary { canonical: *d, raw: raw_scale_sd.map(|sd| d * sd), implied_p2: None, cohens_h: None, implied_r_squared: None }
        }
        ResolvedEffect::Anova { f, within_sd, .. } => {
            DerivedEffectSummary { canonical: *f, raw: within_sd.map(|sd| f * sd), implied_p2: None, cohens_h: None, implied_r_squared: None }
        }
        ResolvedEffect::TwoProportions { p1, p2, h } => DerivedEffectSummary {
            canonical: *h,
            raw: match (p1, p2) {
                (Some(a), Some(b)) => Some(a - b),
                _ => None,
            },
            implied_p2: *p2,
            cohens_h: Some(*h),
            implied_r_squared: None,
        },
        ResolvedEffect::Correlation { r } => {
            DerivedEffectSummary { canonical: *r, raw: Some(*r), implied_p2: None, cohens_h: None, implied_r_squared: Some(r * r) }
        }
        ResolvedEffect::ChiSquare { w, .. } => {
            DerivedEffectSummary { canonical: *w, raw: None, implied_p2: None, cohens_h: None, implied_r_squared: None }
        }
        ResolvedEffect::LinearRegression { f2, sign, slope_scale } => DerivedEffectSummary {
            canonical: *f2,
            raw: slope_scale.map(|sc| *sign * f2.sqrt() * sc),
            implied_p2: None,
            cohens_h: None,
            implied_r_squared: Some(*f2 / (1.0 + *f2)),
        },
        ResolvedEffect::LogRankSurvival { hr, .. } => {
            DerivedEffectSummary { canonical: *hr, raw: Some(hr.ln()), implied_p2: None, cohens_h: None, implied_r_squared: None }
        }
    }
}

fn build_convention_notes(ctx: &ResolvedContext) -> Vec<String> {
    let mut notes = Vec::new();
    match ctx.family {
        PowerTestFamily::TwoSampleUnpairedT => {
            let alloc_desc = match ctx.fixed_n2 {
                Some(n2_fix) => format!("fixed n2 = {n2_fix:.1}"),
                None => format!("n2/n1 = {:.3}", ctx.allocation_ratio),
            };
            if matches!(&ctx.effect, ResolvedEffect::UnpairedT { welch_sds: Some(_), .. }) {
                notes.push(format!("Unpaired Welch t-test using exact unconditional power (Jan & Shieh 2011; {alloc_desc})."));
            } else {
                notes.push(format!("Unpaired Student t-test using exact noncentral-t distribution ({alloc_desc})."));
            }
        }
        PowerTestFamily::TwoSamplePairedT => {
            notes.push(String::from("Paired t-test using exact noncentral-t on paired differences (sigma_d = sigma * sqrt(2*(1 - r)))."));
        }
        PowerTestFamily::OneSampleT => {
            notes.push(String::from("One-sample t-test using exact noncentral-t distribution (df = n - 1)."));
        }
        PowerTestFamily::OneWayAnova => {
            notes.push(String::from("Balanced one-way ANOVA using exact noncentral-F distribution (lambda = k * n * f^2)."));
        }
        PowerTestFamily::TwoProportions => {
            let mode_str = match ctx.two_proportions_mode {
                TwoProportionsMethod::PooledNullUnpooledAlt => "pooled null SE / unpooled alternative SE",
                TwoProportionsMethod::Unpooled => "unpooled Wald SE",
                TwoProportionsMethod::CohensH => "arcsine Cohen's h approximation",
            };
            let cc = if ctx.continuity_correction { " with Yates/Fleiss continuity correction" } else { "" };
            notes.push(format!("Two-proportions normal approximation ({mode_str}{cc})."));
        }
        PowerTestFamily::Correlation => {
            let conv = match ctx.correlation_method {
                CorrelationPowerMethod::FisherZ => "Fisher z-transformation (z = atanh(r), SE = 1/sqrt(n - 3)) vs H0: r0 = 0",
                CorrelationPowerMethod::FisherZWithTCrit => "R pwr.r.test convention (exact t-transform r_c + bias-corrected Fisher z)",
                CorrelationPowerMethod::ExactTTransform => {
                    "Exact unconditional bivariate-normal r distribution (Fisher 1915 / Hotelling 1953 / Anderson Ch. 4, df = n - 2)"
                }
                CorrelationPowerMethod::ConditionalSlopeT => {
                    "Conditional fixed-x slope t-test (df = n - 2, lambda = n * f^2, aligned with SimpleLinearRegression)"
                }
            };
            notes.push(format!("Pearson correlation power via {conv}."));
        }
        PowerTestFamily::ChiSquare => {
            notes.push(String::from("Chi-square goodness-of-fit/contingency power via exact noncentral chi-square (lambda = N * w^2)."));
        }
        PowerTestFamily::SimpleLinearRegression => {
            notes.push(String::from("Simple linear regression slope test (u = 1, df = n - 2, lambda = n * f^2)."));
        }
        PowerTestFamily::LogRankSurvival => {
            let method_str = match ctx.survival_method {
                SurvivalPowerMethod::Schoenfeld => "Schoenfeld (1983)",
                SurvivalPowerMethod::Freedman => "Freedman (1982)",
            };
            let alloc_desc = match ctx.fixed_n2 {
                Some(n2_fix) => format!("fixed n2 = {n2_fix:.1}"),
                None => format!("n2/n1 = {:.3}", ctx.allocation_ratio),
            };
            notes.push(format!("Two-arm log-rank survival test via {method_str} formula ({alloc_desc})."));
        }
    }
    notes
}

fn verify_discrete_ceiling(
    ctx: &ResolvedContext,
    mut n_per_group: usize,
    mut n_group2: Option<usize>,
    mut total_n: usize,
    mut ceil_eval: PowerEval,
) -> Result<(usize, Option<usize>, usize, PowerEval), StatsError> {
    if ctx.solve_target != PowerSolveTarget::SampleSize {
        return Ok((n_per_group, n_group2, total_n, ceil_eval));
    }
    let Some(tp) = ctx.target_power else {
        return Ok((n_per_group, n_group2, total_n, ceil_eval));
    };
    let mut steps = 0usize;
    while ceil_eval.power + 1e-11 < tp {
        if steps >= MAX_DISCRETE_VERIFY_STEPS {
            return Err(StatsError::NotConverged { algorithm: "solve_power discrete ceiling verification" });
        }
        steps += 1;
        n_per_group = n_per_group.checked_add(1).ok_or(StatsError::InvalidParameter { name: "sample_size", value: f64::INFINITY })?;
        if (n_per_group as f64) > MAX_CONTINUOUS_N {
            return Err(StatsError::NotConverged { algorithm: "solve_power discrete ceiling verification" });
        }
        let (next_n2, next_total) = checked_two_sample_or_total_counts(ctx, n_per_group, None)?;
        n_group2 = next_n2;
        total_n = next_total;
        ceil_eval = eval_power_at(ctx, n_per_group as f64, n_group2.map(|v| v as f64))?;
    }
    Ok((n_per_group, n_group2, total_n, ceil_eval))
}

fn solve_power_core_with_ctx(req: &PowerAnalysisRequest) -> Result<(PowerAnalysisResult, ResolvedContext), StatsError> {
    let mut ctx = build_context(req)?;
    let (continuous_n, n2_explicit, power_at_continuous_n) = match ctx.solve_target {
        PowerSolveTarget::SampleSize => {
            let n_cont = solve_continuous_n(&ctx)?;
            let ev_cont = eval_power_at(&ctx, n_cont, None)?;
            (n_cont, None, ev_cont.power)
        }
        PowerSolveTarget::Power => {
            let (n1, n2) = extract_input_n(req, &ctx)?;
            let ev_cont = eval_power_at(&ctx, n1, n2)?;
            (n1, n2, ev_cont.power)
        }
        PowerSolveTarget::DetectableEffect => {
            let (n1, n2) = extract_input_n(req, &ctx)?;
            solve_detectable_effect(&mut ctx, n1, n2)?;
            // If LogRankSurvival solved DetectableEffect from target_events with single-arm event prob,
            // refresh continuous n1 using the solved HR's pooled event probability.
            let final_n1 = if req.family == PowerTestFamily::LogRankSurvival
                && req.sample_size.is_none()
                && let Some(events) = ctx.target_events
                && let ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } = &ctx.effect
            {
                let p_bar = survival_pooled_event_prob(*hr, *p_e1, *p_e2, ctx.allocation_ratio);
                events / ((1.0 + ctx.allocation_ratio) * p_bar)
            } else {
                n1
            };
            let ev_cont = eval_power_at(&ctx, final_n1, n2)?;
            (final_n1, n2, ev_cont.power)
        }
    };

    let (n1_ceil, n2_ceil, total_ceil) = ceiling_counts(&ctx, continuous_n, n2_explicit)?;
    let ceil_eval_init = eval_power_at(&ctx, n1_ceil as f64, n2_ceil.map(|v| v as f64))?;
    let (n_per_group, n_group2, total_n, ceil_eval) = verify_discrete_ceiling(&ctx, n1_ceil, n2_ceil, total_ceil, ceil_eval_init)?;
    let eff = summarize_effect(&ctx.effect);

    let (required_events, pooled_event_prob) = match &ctx.effect {
        ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } => {
            let n2_cont = n2_explicit.or(ctx.fixed_n2).unwrap_or(ctx.allocation_ratio * continuous_n);
            let k_eff = n2_cont / continuous_n;
            let (e1, e2) = survival_arm_event_probs(*hr, *p_e1, *p_e2);
            let p_bar = (e1 + k_eff * e2) / (1.0 + k_eff);
            let events = match (ctx.solve_target, ctx.target_events) {
                (PowerSolveTarget::Power | PowerSolveTarget::DetectableEffect, Some(d)) if req.sample_size.is_none() => d,
                _ => continuous_n * e1 + n2_cont * e2,
            };
            (Some(events), Some(p_bar))
        }
        _ => (None, None),
    };

    let result = PowerAnalysisResult {
        family: ctx.family,
        solve_target: ctx.solve_target,
        tail_mode: ctx.tail_mode,
        alpha: ctx.alpha,
        target_power: ctx.target_power,
        continuous_n,
        n_per_group,
        n_group2,
        total_n,
        power_at_continuous_n,
        achieved_power: ceil_eval.power,
        effect_size: eff.canonical,
        raw_effect_size: eff.raw,
        implied_p2: eff.implied_p2,
        cohens_h: eff.cohens_h,
        implied_r_squared: eff.implied_r_squared,
        required_events,
        pooled_event_prob,
        actual_df: ceil_eval.actual_df,
        numerator_df: ceil_eval.numerator_df,
        noncentrality_param: ceil_eval.noncentrality_param,
        critical_value: ceil_eval.critical_value,
        power_curve: Vec::new(),
        sensitivity_table: Vec::new(),
        notes: build_convention_notes(&ctx),
        design_analysis: None,
    };
    Ok((result, ctx))
}

fn solve_power_core(req: &PowerAnalysisRequest) -> Result<PowerAnalysisResult, StatsError> {
    solve_power_core_with_ctx(req).map(|(res, _)| res)
}

/// Solve a power, sample-size, or minimum-detectable-effect request across any of the 9 test
/// families, populating Stage 4 power curves and sensitivity tables.
///
/// # Errors
/// Returns [`StatsError`] if `alpha`, `target_power`, `sample_size`, `tail_mode`, or effect-size
/// parameters are invalid, incompatible, or cannot achieve the requested power.
pub fn solve_power(req: &PowerAnalysisRequest) -> Result<PowerAnalysisResult, StatsError> {
    let (mut res, ctx) = solve_power_core_with_ctx(req)?;

    let mut curve_req = req.clone();
    if req.solve_target == PowerSolveTarget::DetectableEffect {
        curve_req.effect = resolved_effect_to_spec(&res, &ctx.effect);
    }
    if let ResolvedEffect::Anova { k, .. } = &ctx.effect {
        curve_req.num_groups = Some(*k);
    }
    if req.sample_size.is_some() && req.sample_size_group2.is_some() {
        curve_req.allocation_ratio = ctx.allocation_ratio;
        if req.solve_target == PowerSolveTarget::SampleSize {
            curve_req.sample_size = None;
            curve_req.sample_size_group2 = None;
        }
    }
    let sens_req = curve_req.clone();
    if req.family == PowerTestFamily::LogRankSurvival {
        curve_req.target_events = None;
    }

    let min_curve_n = min_curve_integer_n(&ctx)?;
    let center_n = res.n_per_group.max(min_curve_n);
    let max_n = center_n.saturating_mul(2).max(min_curve_n.saturating_add(20)).min(1_000_000).max(center_n);
    let mut curve = compute_power_curve(&curve_req, min_curve_n, max_n, 41)?;
    if !curve.iter().any(|pt| (pt.n - (center_n as f64)).abs() < 0.5) {
        let mut center_ctx = build_context(&curve_req)?;
        center_ctx.solve_target = PowerSolveTarget::Power;
        if let Ok(ev) = eval_power_at(&center_ctx, center_n as f64, res.n_group2.map(|v| v as f64)) {
            curve.push(PowerCurvePoint { n: center_n as f64, power: ev.power, effect_size: res.effect_size, total_n: res.total_n as f64 });
            curve.sort_by(|a, b| a.n.total_cmp(&b.n));
        }
    }
    res.power_curve = curve;

    let can_build_sensitivity = match req.solve_target {
        PowerSolveTarget::DetectableEffect => true,
        _ => match &ctx.effect {
            ResolvedEffect::LogRankSurvival { hr, .. } => (*hr - 1.0).abs() > 0.0,
            _ => res.effect_size != 0.0,
        },
    };
    if can_build_sensitivity {
        let valid_alphas: Vec<f64> = DEFAULT_SENSITIVITY_ALPHAS.iter().copied().filter(|&a| a < 0.70).collect();
        if let Ok((table, omitted)) = compute_sensitivity_table_best_effort(&sens_req, &valid_alphas, DEFAULT_SENSITIVITY_POWERS) {
            res.sensitivity_table = table;
            if omitted > 0 {
                let total_cells = valid_alphas.len() * DEFAULT_SENSITIVITY_POWERS.len();
                res.notes.push(format!(
                    "Sensitivity table omitted {omitted} of {total_cells} (alpha, target power) cell(s) that are unachievable under the design constraints."
                ));
            }
        }
    }

    res.design_analysis = compute_design_analysis(req, &ctx, &res)?;
    Ok(res)
}

fn design_se_and_df(ctx: &ResolvedContext, n1: f64, n2_opt: Option<f64>) -> Result<(f64, f64), StatsError> {
    match (ctx.family, &ctx.effect) {
        (PowerTestFamily::TwoSampleUnpairedT, ResolvedEffect::UnpairedT { welch_sds: Some((_, sd1, sd2)), .. }) => {
            let n2 = n2_opt.or(ctx.fixed_n2).unwrap_or(ctx.allocation_ratio * n1);
            let se = (sd1 * sd1 / n1 + sd2 * sd2 / n2).sqrt();
            let df = welch_satterthwaite_df(n1, n2, *sd1, *sd2)?;
            Ok((se, df))
        }
        (PowerTestFamily::TwoSampleUnpairedT, ResolvedEffect::UnpairedT { raw_scale_sd, .. }) => {
            let n2 = n2_opt.or(ctx.fixed_n2).unwrap_or(ctx.allocation_ratio * n1);
            let sd = raw_scale_sd.unwrap_or(1.0);
            let se = sd * (1.0 / n1 + 1.0 / n2).sqrt();
            let df = n1 + n2 - 2.0;
            Ok((se, df))
        }
        (PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT, ResolvedEffect::SingleT { raw_scale_sd, .. }) => {
            let sd = raw_scale_sd.unwrap_or(1.0);
            let se = sd / n1.sqrt();
            let df = n1 - 1.0;
            Ok((se, df))
        }
        (PowerTestFamily::SimpleLinearRegression, ResolvedEffect::LinearRegression { slope_scale, .. }) => {
            let scale = slope_scale.unwrap_or(1.0);
            let se = scale / n1.sqrt();
            let df = n1 - 2.0;
            Ok((se, df))
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "t-test or simple linear regression family for design analysis" }),
    }
}

fn compute_design_analysis(
    req: &PowerAnalysisRequest,
    ctx: &ResolvedContext,
    res: &PowerAnalysisResult,
) -> Result<Option<DesignAnalysisOutcome>, StatsError> {
    if req.assumed_true_effect.is_none() && req.assumed_true_effect_range.is_none() {
        return Ok(None);
    }
    if !design_analysis_supports_family(ctx.family) {
        return Ok(Some(DesignAnalysisOutcome::NotApplicable { family: ctx.family }));
    }

    let (se_planned, df_planned) = design_se_and_df(ctx, res.n_per_group as f64, res.n_group2.map(|v| v as f64))?;
    let single = match req.assumed_true_effect {
        Some(d) => Some(retrodesign(d, se_planned, ctx.alpha, df_planned)?),
        None => None,
    };
    let range_points = match req.assumed_true_effect_range {
        Some([lo, hi]) => retrodesign_range(lo, hi, DEFAULT_RANGE_SWEEP_POINTS, se_planned, ctx.alpha, df_planned)?,
        None => Vec::new(),
    };
    let curve_assumed_effect = req.assumed_true_effect.unwrap_or_else(|| req.assumed_true_effect_range.map_or(0.0, |[lo, hi]| 0.5 * (lo + hi)));

    let mut curve_sweep = Vec::with_capacity(res.power_curve.len());
    for pt in &res.power_curve {
        let n2_pt = if ctx.family == PowerTestFamily::TwoSampleUnpairedT { Some((pt.total_n - pt.n).max(1.0)) } else { None };
        if let Ok((se_pt, df_pt)) = design_se_and_df(ctx, pt.n, n2_pt)
            && df_pt > 0.0
            && let Ok(rd) = retrodesign(curve_assumed_effect, se_pt, ctx.alpha, df_pt)
        {
            curve_sweep.push(DesignCurvePoint {
                n: pt.n,
                total_n: pt.total_n,
                df: df_pt,
                standard_error: se_pt,
                power: rd.power,
                type_s: rd.type_s,
                exaggeration: rd.exaggeration,
            });
        }
    }

    Ok(Some(DesignAnalysisOutcome::Computed(DesignAnalysisSummary {
        assumed_effect_source: req.assumed_effect_source.clone(),
        single,
        range_points,
        curve_sweep,
        curve_assumed_effect,
    })))
}

fn resolved_effect_to_spec(res: &PowerAnalysisResult, effect: &ResolvedEffect) -> PowerEffectSpec {
    match effect {
        ResolvedEffect::UnpairedT { welch_sds: Some((mean_diff, sd1, sd2)), .. } => {
            PowerEffectSpec::MeanDiffAndSd { mean_diff: *mean_diff, sd: *sd1, sd_group2: Some(*sd2), within_pair_correlation: None }
        }
        ResolvedEffect::TwoProportions { .. } => match res.implied_p2 {
            Some(p2) => PowerEffectSpec::TwoProportions { p1: derive_p1_from_p2_and_h(p2, res.effect_size), p2 },
            None => PowerEffectSpec::Standardized(res.effect_size),
        },
        ResolvedEffect::LinearRegression { f2, sign, slope_scale } => {
            let sigma_eps = slope_scale.unwrap_or(1.0);
            PowerEffectSpec::RegressionSlope { beta1: *sign * f2.sqrt() * sigma_eps, sigma_x: 1.0, sigma_eps }
        }
        ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } => {
            PowerEffectSpec::HazardRatio { hazard_ratio: *hr, event_prob_group1: *p_e1, event_prob_group2: *p_e2 }
        }
        _ => PowerEffectSpec::Standardized(res.effect_size),
    }
}

fn derive_p1_from_p2_and_h(p2: f64, h: f64) -> f64 {
    let angle = p2.sqrt().asin() + 0.5 * h;
    let s = angle.clamp_or_lo(0.0, std::f64::consts::FRAC_PI_2).sin();
    (s * s).clamp_or_lo(0.0, 1.0)
}

/// Evaluate the power-vs-sample-size curve across `[n_min, n_max]` using up to `num_points`
/// deduplicated integer sample sizes.
///
/// # Errors
/// Returns [`StatsError::InvalidParameter`] if `num_points > MAX_POWER_CURVE_POINTS`, `n_max` is
/// below the design minimum or exceeds the supported sample-size domain (`1e12`), or any request
/// parameter is invalid.
pub fn compute_power_curve(req: &PowerAnalysisRequest, n_min: usize, n_max: usize, num_points: usize) -> Result<Vec<PowerCurvePoint>, StatsError> {
    if num_points > MAX_POWER_CURVE_POINTS {
        return Err(StatsError::InvalidParameter { name: "num_points", value: num_points as f64 });
    }
    let mut curve_req = req.clone();
    curve_req.solve_target = PowerSolveTarget::Power;
    let ctx = build_context(&curve_req)?;
    let eff = summarize_effect(&ctx.effect);

    let min_allowed = min_curve_integer_n(&ctx)?;
    let lo = n_min.max(min_allowed);
    if n_max < lo || (n_max as f64) > MAX_CONTINUOUS_N {
        return Err(StatsError::InvalidParameter { name: "n_max", value: n_max as f64 });
    }
    if num_points == 0 {
        return Ok(Vec::new());
    }

    let design_pair =
        if matches!(ctx.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival)
            && let (Some(n1_raw), Some(n2_raw)) = (req.sample_size, req.sample_size_group2)
        {
            Some((f64_to_checked_usize("sample_size", n1_raw.ceil())?, n2_raw))
        } else {
            None
        };

    let n_values = sample_integer_grid(lo, n_max, num_points)?;
    let mut points = Vec::new();
    points.try_reserve_exact(n_values.len()).map_err(|_| StatsError::InvalidParameter { name: "num_points", value: n_values.len() as f64 })?;
    for n in n_values {
        let nf = n as f64;
        let explicit_n2 = match design_pair {
            Some((n1_ceil, n2_raw)) if n == n1_ceil => Some(n2_raw),
            _ => ctx.fixed_n2,
        };
        let (n2_int, total_int) = checked_two_sample_or_total_counts(&ctx, n, explicit_n2)?;
        let ev = eval_power_at(&ctx, nf, n2_int.map(|v| v as f64))?;
        points.push(PowerCurvePoint { n: nf, power: ev.power, effect_size: eff.canonical, total_n: total_int as f64 });
    }
    Ok(points)
}

fn sample_integer_grid(lo: usize, hi: usize, num_points: usize) -> Result<Vec<usize>, StatsError> {
    if num_points == 0 {
        return Ok(Vec::new());
    }
    if num_points > MAX_POWER_CURVE_POINTS {
        return Err(StatsError::InvalidParameter { name: "num_points", value: num_points as f64 });
    }
    if lo >= hi || num_points <= 1 {
        return Ok(vec![lo]);
    }
    let span = hi - lo;
    if span < num_points {
        let count = span.checked_add(1).ok_or(StatsError::InvalidParameter { name: "n_max", value: hi as f64 })?;
        let mut out = Vec::new();
        out.try_reserve_exact(count).map_err(|_| StatsError::InvalidParameter { name: "num_points", value: count as f64 })?;
        out.extend(lo..=hi);
        return Ok(out);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(num_points).map_err(|_| StatsError::InvalidParameter { name: "num_points", value: num_points as f64 })?;
    let denom = (num_points - 1) as f64;
    for i in 0..num_points {
        let frac = (i as f64) / denom;
        let delta = (frac * (span as f64)).round() as usize;
        let val = lo.saturating_add(delta).min(hi);
        if out.last().copied() != Some(val) {
            out.push(val);
        }
    }
    if out.last().copied() != Some(hi) {
        out.push(hi);
    }
    Ok(out)
}

fn prepare_sensitivity_base(req: &PowerAnalysisRequest) -> Result<(PowerAnalysisRequest, PowerSolveTarget), StatsError> {
    let mode = if req.solve_target == PowerSolveTarget::DetectableEffect { PowerSolveTarget::DetectableEffect } else { PowerSolveTarget::SampleSize };
    let mut base_req = req.clone();
    if mode == PowerSolveTarget::SampleSize {
        base_req.target_events = None;
    }
    if matches!(req.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival)
        && let (Some(n1_raw), Some(n2_raw)) = (req.sample_size, req.sample_size_group2)
    {
        let is_welch = is_welch_request(req);
        let min_n1 = if is_welch { MIN_WELCH_CONTINUOUS_N } else { 1.0 };
        let min_n2 = if is_welch { MIN_WELCH_CONTINUOUS_N } else { 1.0 };
        if !n1_raw.is_finite() || n1_raw < min_n1 || n1_raw > MAX_CONTINUOUS_N {
            return Err(StatsError::InvalidParameter { name: "sample_size", value: n1_raw });
        }
        if !n2_raw.is_finite() || n2_raw < min_n2 || n2_raw > MAX_CONTINUOUS_N {
            return Err(StatsError::InvalidParameter { name: "sample_size_group2", value: n2_raw });
        }
        base_req.allocation_ratio = validate_allocation_ratio(n2_raw / n1_raw)?;
        if mode == PowerSolveTarget::SampleSize {
            base_req.sample_size = None;
            base_req.sample_size_group2 = None;
        }
    }
    Ok((base_req, mode))
}

fn compute_sensitivity_table_best_effort(
    req: &PowerAnalysisRequest,
    alphas: &[f64],
    target_powers: &[f64],
) -> Result<(Vec<SensitivityCell>, usize), StatsError> {
    let (base_req, mode) = prepare_sensitivity_base(req)?;
    for &alpha in alphas {
        let _ = validate_prob_open("alpha", alpha)?;
    }
    for &tp in target_powers {
        let _ = validate_prob_open("target_power", tp)?;
    }
    let mut out = Vec::with_capacity(alphas.len().saturating_mul(target_powers.len()));
    let mut omitted = 0_usize;
    let mut first_err: Option<StatsError> = None;

    for &alpha in alphas {
        for &tp in target_powers {
            let mut cell_req = base_req.clone();
            cell_req.solve_target = mode;
            cell_req.alpha = alpha;
            cell_req.target_power = Some(tp);
            match solve_power_core(&cell_req) {
                Ok(solved) => out.push(SensitivityCell {
                    alpha,
                    target_power: tp,
                    sample_size: solved.n_per_group,
                    effect_size: solved.effect_size,
                    total_n: solved.total_n,
                    continuous_n: solved.continuous_n,
                }),
                Err(err) => {
                    omitted += 1;
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }
    }
    if out.is_empty()
        && let Some(err) = first_err
    {
        return Err(err);
    }
    Ok((out, omitted))
}

/// Compute a Stage 4 sensitivity matrix across every achievable `(alpha, target_power)` combination.
///
/// When `req.solve_target == PowerSolveTarget::DetectableEffect`, each cell reports the
/// minimum detectable effect size at `req.sample_size`; otherwise each cell reports the required
/// sample size (`sample_size`, `total_n`, `continuous_n`) at the configured effect size.
/// Individual cells that are mathematically unachievable under design constraints (for example,
/// a fixed second-group sample size power ceiling) are omitted while retaining all achievable
/// cells; an error is returned if inputs are invalid or no cell in a non-empty grid succeeds.
pub fn compute_sensitivity_table(req: &PowerAnalysisRequest, alphas: &[f64], target_powers: &[f64]) -> Result<Vec<SensitivityCell>, StatsError> {
    compute_sensitivity_table_best_effort(req, alphas, target_powers).map(|(cells, _)| cells)
}

/// Convert a serialized document [`curvebook_doc::PowerAnalysisSpec`] into a solver
/// [`PowerAnalysisRequest`].
#[must_use]
pub fn power_request_from_doc_spec(spec: &curvebook_doc::PowerAnalysisSpec) -> PowerAnalysisRequest {
    PowerAnalysisRequest {
        family: spec.family,
        solve_target: spec.solve_target,
        tail_mode: spec.tail_mode,
        alpha: spec.alpha,
        target_power: spec.target_power,
        sample_size: spec.sample_size,
        sample_size_group2: spec.sample_size_group2,
        allocation_ratio: spec.allocation_ratio,
        effect: spec.effect.clone(),
        num_groups: spec.num_groups,
        chi_square_df: spec.chi_square_df,
        two_proportions_mode: spec.two_proportions_mode,
        continuity_correction: spec.continuity_correction,
        correlation_method: spec.correlation_method,
        survival_method: spec.survival_method,
        target_events: spec.target_events,
        event_prob_group1: spec.event_prob_group1,
        event_prob_group2: spec.event_prob_group2,
        assumed_true_effect: spec.assumed_true_effect,
        assumed_true_effect_range: spec.assumed_true_effect_range,
        assumed_effect_source: spec.assumed_effect_source.clone(),
    }
}

/// Execute [`curvebook_doc::PowerAnalysisSpec`] and emit a complete [`ResultSheet`] containing
/// summary metrics, sensitivity table, power-curve tab, scalars, checklist, and `analyzable_data`.
pub fn run_power_analysis(_sheet: &DataSheet, spec: &AnalysisSpec, doc_power: &curvebook_doc::PowerAnalysisSpec) -> Result<ResultSheet, StatsError> {
    let req = power_request_from_doc_spec(doc_power);
    let solved = solve_power(&req)?;
    let mut res = init_result_sheet(spec)?;

    let solve_label = match solved.solve_target {
        PowerSolveTarget::SampleSize => "Required sample size",
        PowerSolveTarget::Power => "Achievable power (1 - beta)",
        PowerSolveTarget::DetectableEffect => "Minimum detectable effect",
    };
    let tail_label = match solved.tail_mode {
        TailMode::TwoSided => "Two-sided",
        TailMode::OneSided(OneSidedDirection::Greater) => "One-sided (greater)",
        TailMode::OneSided(OneSidedDirection::Less) => "One-sided (less)",
    };

    let sum_headers = vec![String::from("Estimate")];
    let mut sum_row_labels = vec![
        String::from("Test family"),
        String::from("Solve target"),
        String::from("Tail mode"),
        String::from("Significance level (alpha)"),
        String::from("Target power (1 - beta)"),
        String::from("Standardized effect size"),
        String::from("Raw effect size"),
        String::from("Sample size (n1 / per group)"),
        String::from("Sample size (group 2)"),
        String::from("Total N"),
        String::from("Achieved power"),
        String::from("Power at continuous N"),
        String::from("Continuous N"),
        String::from("Denominator df"),
        String::from("Critical threshold"),
        String::from("Noncentrality parameter"),
        String::from("Implied proportion p2"),
        String::from("Cohen's h"),
        String::from("Implied R^2"),
    ];
    let mut sum_rows = vec![
        vec![ResultCell::Text(String::from(solved.family.label()))],
        vec![ResultCell::Text(String::from(solve_label))],
        vec![ResultCell::Text(String::from(tail_label))],
        vec![num_cell(solved.alpha)],
        vec![opt_num_cell(solved.target_power)],
        vec![num_cell(solved.effect_size)],
        vec![opt_num_cell(solved.raw_effect_size)],
        vec![count_cell(solved.n_per_group)],
        vec![solved.n_group2.map_or(ResultCell::Empty, count_cell)],
        vec![count_cell(solved.total_n)],
        vec![num_cell(solved.achieved_power)],
        vec![num_cell(solved.power_at_continuous_n)],
        vec![num_cell(solved.continuous_n)],
        vec![opt_num_cell(solved.actual_df)],
        vec![num_cell(solved.critical_value)],
        vec![num_cell(solved.noncentrality_param)],
        vec![opt_num_cell(solved.implied_p2)],
        vec![opt_num_cell(solved.cohens_h)],
        vec![opt_num_cell(solved.implied_r_squared)],
    ];
    if solved.family == PowerTestFamily::LogRankSurvival {
        let method_label = match doc_power.survival_method {
            SurvivalPowerMethod::Schoenfeld => "Schoenfeld (1983)",
            SurvivalPowerMethod::Freedman => "Freedman (1982)",
        };
        sum_row_labels.push(String::from("Survival power method"));
        sum_rows.push(vec![ResultCell::Text(String::from(method_label))]);
        sum_row_labels.push(String::from("Required events (D)"));
        sum_rows.push(vec![opt_num_cell(solved.required_events)]);
        sum_row_labels.push(String::from("Pooled event probability"));
        sum_rows.push(vec![opt_num_cell(solved.pooled_event_prob)]);
    }
    if let Some(ref da) = solved.design_analysis {
        append_design_analysis_summary_rows(&mut sum_row_labels, &mut sum_rows, da);
    }
    res.tabs.push(build_tab("power-summary", "Power & Sample Size — Summary", ResultTabKind::MainSummary, sum_headers, sum_row_labels, sum_rows));

    if !solved.sensitivity_table.is_empty() {
        let sens_headers = vec![
            String::from("Alpha"),
            String::from("Target power"),
            String::from("Effect size"),
            String::from("Sample size (n1)"),
            String::from("Total N"),
        ];
        let mut sens_labels = Vec::with_capacity(solved.sensitivity_table.len());
        let mut sens_rows = Vec::with_capacity(solved.sensitivity_table.len());
        for (idx, cell) in solved.sensitivity_table.iter().enumerate() {
            sens_labels.push(format!("Scenario {}", idx + 1));
            sens_rows.push(vec![
                num_cell(cell.alpha),
                num_cell(cell.target_power),
                num_cell(cell.effect_size),
                count_cell(cell.sample_size),
                count_cell(cell.total_n),
            ]);
        }
        res.tabs.push(build_tab("power-sensitivity", "Sensitivity Matrix", ResultTabKind::MultipleComparisons, sens_headers, sens_labels, sens_rows));
    }

    if !solved.power_curve.is_empty() {
        let curve_headers =
            vec![String::from("Sample size (N)"), String::from("Power (1 - beta)"), String::from("Effect size"), String::from("Total N")];
        let mut curve_labels = Vec::with_capacity(solved.power_curve.len());
        let mut curve_rows = Vec::with_capacity(solved.power_curve.len());
        let mut xy = XyTable::new_with_x_mode(
            XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
            SubcolumnMode::Single,
            1,
            solved.power_curve.len(),
        )?;
        xy.x_title = String::from("Sample Size (N)");
        xy.data_sets[0].title = String::from("Power (1 - beta)");
        for (r, pt) in solved.power_curve.iter().enumerate() {
            curve_labels.push(format!("Point {}", r + 1));
            curve_rows.push(vec![num_cell(pt.n), num_cell(pt.power), num_cell(pt.effect_size), num_cell(pt.total_n)]);
            if r < xy.x_cells.len() {
                xy.x_cells[r][0] = Cell::number(pt.n);
            }
            if r < xy.data_sets[0].cells.len() {
                xy.data_sets[0].cells[r][0] = Cell::number(pt.power);
            }
        }
        res.tabs.push(build_tab("power-curve", "Power Curve", ResultTabKind::CurveCoordinates, curve_headers, curve_labels, curve_rows));
        let data_id = SheetId::try_new(format!("{}-curve-data", spec.id.as_str())).unwrap_or_else(|_| SheetId::new("power-curve-data"));
        let analyzable = DataSheet::new(data_id, "Power Curve Data", TableArchetype::Xy(xy))?;
        res.analyzable_data = Some(analyzable);
    }

    if let Some(DesignAnalysisOutcome::Computed(ref summary)) = solved.design_analysis {
        append_design_analysis_tabs(&mut res, summary);
    }

    push_scalar(&mut res, "Alpha", None, solved.alpha);
    if let Some(tp) = solved.target_power {
        push_scalar(&mut res, "TargetPower", None, tp);
    }
    push_scalar(&mut res, "EffectSize", None, solved.effect_size);
    if let Some(raw_eff) = solved.raw_effect_size {
        push_scalar(&mut res, "RawEffectSize", None, raw_eff);
    }
    push_scalar(&mut res, "NPerGroup", None, solved.n_per_group as f64);
    if let Some(n2) = solved.n_group2 {
        push_scalar(&mut res, "NGroup2", None, n2 as f64);
    }
    push_scalar(&mut res, "TotalN", None, solved.total_n as f64);
    push_scalar(&mut res, "AchievedPower", None, solved.achieved_power);
    push_scalar(&mut res, "PowerAtContinuousN", None, solved.power_at_continuous_n);
    push_scalar(&mut res, "ContinuousN", None, solved.continuous_n);
    push_scalar(&mut res, "CriticalValue", None, solved.critical_value);
    push_scalar(&mut res, "NoncentralityParam", None, solved.noncentrality_param);
    if let Some(df) = solved.actual_df {
        push_scalar(&mut res, "ActualDf", None, df);
    }
    if let Some(p2) = solved.implied_p2 {
        push_scalar(&mut res, "ImpliedP2", None, p2);
    }
    if let Some(h) = solved.cohens_h {
        push_scalar(&mut res, "CohensH", None, h);
    }
    if let Some(r2) = solved.implied_r_squared {
        push_scalar(&mut res, "ImpliedRSquared", None, r2);
    }
    if let Some(events) = solved.required_events {
        push_scalar(&mut res, "RequiredEvents", None, events);
    }
    if let Some(p_bar) = solved.pooled_event_prob {
        push_scalar(&mut res, "PooledEventProb", None, p_bar);
    }
    if let Some(DesignAnalysisOutcome::Computed(ref summary)) = solved.design_analysis
        && let Some(pt) = summary.single
    {
        push_scalar(&mut res, "AssumedTrueEffect", None, pt.assumed_true_effect);
        push_scalar(&mut res, "DesignStandardError", None, pt.standard_error);
        push_scalar(&mut res, "DesignPower", None, pt.power);
        if let Some(ts) = pt.type_s {
            push_scalar(&mut res, "TypeSErrorRate", None, ts);
        }
        if let Some(ex) = pt.exaggeration {
            push_scalar(&mut res, "ExaggerationRatio", None, ex);
        }
    }

    res.checklist.push(checklist_item(
        "Power & sample-size calculation",
        ChecklistStatus::Pass,
        Some(format!("n1 = {}, total N = {}, power = {:.4}", solved.n_per_group, solved.total_n, solved.achieved_power)),
        solved.notes.join(" "),
    ));
    sanitize_result_sheet_floats(&mut res)?;
    Ok(res)
}

fn append_design_analysis_summary_rows(sum_row_labels: &mut Vec<String>, sum_rows: &mut Vec<Vec<ResultCell>>, da: &DesignAnalysisOutcome) {
    match da {
        DesignAnalysisOutcome::NotApplicable { family } => {
            sum_row_labels.push(String::from("Design analysis (Type S / exaggeration)"));
            sum_rows.push(vec![ResultCell::Text(format!("Not applicable for {}", family.label()))]);
        }
        DesignAnalysisOutcome::Computed(summary) => {
            if let Some(ref src) = summary.assumed_effect_source {
                sum_row_labels.push(String::from("Assumed effect source"));
                sum_rows.push(vec![ResultCell::Text(src.clone())]);
            }
            if let Some(pt) = summary.single {
                sum_row_labels.push(String::from("Assumed true effect (from outside this study)"));
                sum_rows.push(vec![num_cell(pt.assumed_true_effect)]);
                sum_row_labels.push(String::from("Design standard error (s)"));
                sum_rows.push(vec![num_cell(pt.standard_error)]);
                sum_row_labels.push(String::from("Design-analysis power (at assumed D)"));
                sum_rows.push(vec![num_cell(pt.power)]);
                sum_row_labels.push(String::from("Type S error rate"));
                sum_rows.push(vec![pt.type_s.map_or_else(|| ResultCell::Text(String::from("Undefined")), num_cell)]);
                sum_row_labels.push(String::from("Exaggeration ratio (Type M)"));
                sum_rows.push(vec![pt.exaggeration.map_or_else(|| ResultCell::Text(String::from("Undefined")), num_cell)]);
            }
        }
    }
}

fn append_design_analysis_tabs(res: &mut ResultSheet, summary: &DesignAnalysisSummary) {
    if !summary.range_points.is_empty() {
        let range_headers = vec![
            String::from("Assumed true effect (D)"),
            String::from("Design SE (s)"),
            String::from("Power"),
            String::from("Type S error rate"),
            String::from("Exaggeration ratio (Type M)"),
        ];
        let mut range_labels = Vec::with_capacity(summary.range_points.len());
        let mut range_rows = Vec::with_capacity(summary.range_points.len());
        for (idx, pt) in summary.range_points.iter().enumerate() {
            range_labels.push(format!("Assumed D {}", idx + 1));
            range_rows.push(vec![
                num_cell(pt.assumed_true_effect),
                num_cell(pt.standard_error),
                num_cell(pt.power),
                pt.type_s.map_or_else(|| ResultCell::Text(String::from("Undefined")), num_cell),
                pt.exaggeration.map_or_else(|| ResultCell::Text(String::from("Undefined")), num_cell),
            ]);
        }
        res.tabs.push(build_tab(
            "design-analysis-range",
            "Design Analysis — Assumed Effect Range",
            ResultTabKind::MultipleComparisons,
            range_headers,
            range_labels,
            range_rows,
        ));
    }
    if !summary.curve_sweep.is_empty() {
        let sweep_headers = vec![
            String::from("Sample size (N)"),
            String::from("Total N"),
            String::from("Power"),
            String::from("Type S error rate"),
            String::from("Exaggeration ratio (Type M)"),
            String::from("Design SE (s)"),
        ];
        let mut sweep_labels = Vec::with_capacity(summary.curve_sweep.len());
        let mut sweep_rows = Vec::with_capacity(summary.curve_sweep.len());
        for (idx, pt) in summary.curve_sweep.iter().enumerate() {
            sweep_labels.push(format!("Point {}", idx + 1));
            sweep_rows.push(vec![
                num_cell(pt.n),
                num_cell(pt.total_n),
                num_cell(pt.power),
                opt_num_cell(pt.type_s),
                opt_num_cell(pt.exaggeration),
                num_cell(pt.standard_error),
            ]);
        }
        res.tabs.push(build_tab(
            "design-analysis-curve",
            "Design Analysis — Type S & Exaggeration Curve",
            ResultTabKind::CurveCoordinates,
            sweep_headers,
            sweep_labels,
            sweep_rows,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CorrelationPowerMethod, OneSidedDirection, PowerAnalysisRequest, PowerEffectSpec, PowerSolveTarget, PowerTestFamily, TailMode,
        TwoProportionsMethod, cohens_d_from_means, cohens_dz_from_correlation, cohens_f_from_means, cohens_f2_from_r_squared, cohens_f2_from_slope,
        cohens_h, compute_power_curve, compute_sensitivity_table, paired_sd_from_correlation, solve_power,
    };

    #[test]
    fn effect_size_conversions_match_analytical_identities() {
        assert!((cohens_d_from_means(12.0, 10.0, 4.0).unwrap() - 0.5).abs() < 1e-14);
        let sd_d = paired_sd_from_correlation(4.0, 0.7).unwrap();
        assert!((sd_d - 4.0 * (2.0 * 0.3_f64).sqrt()).abs() < 1e-14);
        let dz = cohens_dz_from_correlation(2.0, 4.0, 0.7).unwrap();
        assert!((dz - 2.0 / sd_d).abs() < 1e-14);

        let f = cohens_f_from_means(&[10.0, 10.0, 12.0, 12.0], 4.0).unwrap();
        assert!((f - 0.25).abs() < 1e-14);

        let h = cohens_h(0.5, 0.3).unwrap();
        assert!((h - (2.0 * 0.5_f64.sqrt().asin() - 2.0 * 0.3_f64.sqrt().asin())).abs() < 1e-14);

        assert!((cohens_f2_from_r_squared(0.2).unwrap() - 0.25).abs() < 1e-14);
        assert!((cohens_f2_from_slope(0.5, 2.0, 2.0).unwrap() - 0.25).abs() < 1e-14);
    }

    #[test]
    fn family_catalog_and_invalid_inputs_handled_cleanly() {
        assert_eq!(PowerTestFamily::ALL.len(), 9);
        assert!(!PowerTestFamily::OneWayAnova.supports_one_sided());
        assert!(!PowerTestFamily::ChiSquare.supports_one_sided());
        assert!(PowerTestFamily::TwoSampleUnpairedT.supports_one_sided());

        let bad_tail = PowerAnalysisRequest::one_way_anova(3, 0.25, 0.05, 0.80).with_tail(TailMode::ONE_SIDED_GREATER);
        assert!(solve_power(&bad_tail).is_err());

        let bad_alpha = PowerAnalysisRequest::unpaired_t(0.5, 1.2, 0.80);
        assert!(solve_power(&bad_alpha).is_err());

        let zero_eff = PowerAnalysisRequest::unpaired_t(0.0, 0.05, 0.80);
        assert!(solve_power(&zero_eff).is_err());

        let wrong_dir = PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80).with_tail(TailMode::OneSided(OneSidedDirection::Less));
        assert!(solve_power(&wrong_dir).is_err());

        let zero_power = PowerAnalysisRequest::unpaired_t(0.0, 0.05, 0.80).with_target(PowerSolveTarget::Power).with_sample_size(25.0);
        let res_null = solve_power(&zero_power).unwrap();
        assert!((res_null.achieved_power - 0.05).abs() < 1e-12);
    }

    #[test]
    fn power_curve_and_sensitivity_table_work_across_targets() {
        let req = PowerAnalysisRequest::unpaired_t(0.5, 0.05, 0.80);
        let res = solve_power(&req).unwrap();
        assert!(!res.power_curve.is_empty());
        assert_eq!(res.sensitivity_table.len(), 16);

        let curve = compute_power_curve(&req, 5, 100, 20).unwrap();
        assert_eq!(curve.first().unwrap().n, 5.0);
        assert_eq!(curve.last().unwrap().n, 100.0);
        for w in curve.windows(2) {
            assert!(w[1].n > w[0].n);
            assert!(w[1].power > w[0].power);
        }

        let mde_req = PowerAnalysisRequest::new(PowerTestFamily::TwoSampleUnpairedT)
            .with_target(PowerSolveTarget::DetectableEffect)
            .with_sample_size(64.0)
            .with_alpha(0.05)
            .with_target_power(0.80);
        let table = compute_sensitivity_table(&mde_req, &[0.05, 0.01], &[0.80, 0.90]).unwrap();
        assert_eq!(table.len(), 4);
        assert!(table[0].effect_size < table[1].effect_size); // higher power needs larger detectable d
        assert!(table[0].effect_size < table[2].effect_size); // stricter alpha needs larger detectable d

        let p2_req = PowerAnalysisRequest::new(PowerTestFamily::TwoProportions)
            .with_target(PowerSolveTarget::DetectableEffect)
            .with_sample_size(100.0)
            .with_effect(PowerEffectSpec::BaselineProportion { p1: 0.30 })
            .with_two_proportions_mode(TwoProportionsMethod::PooledNullUnpooledAlt);
        let p2_res = solve_power(&p2_req).unwrap();
        assert!(p2_res.implied_p2.is_some());

        let r_pwr = PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::FisherZWithTCrit);
        let r_res = solve_power(&r_pwr).unwrap();
        assert_eq!(r_res.n_per_group, 85);
    }
}

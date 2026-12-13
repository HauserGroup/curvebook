//! Power & sample-size specifications.

use crate::TableKind;
use crate::error::DocError;
use crate::ids::SheetId;

use super::is_default;

/// Supported hypothesis test families for power and sample-size planning (Cohen 1988).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum PowerTestFamily {
    /// Two-sample unpaired Student/Welch *t*-test via exact noncentral-*t* distribution (`df = n_1 + n_2 - 2`, Cohen's `d`).
    #[default]
    #[serde(alias = "unpairedt", alias = "twosampleunpairedt", alias = "independentt")]
    TwoSampleUnpairedT,
    /// Paired-differences *t*-test via exact noncentral-*t* distribution (`df = n - 1`, Cohen's `d_z`).
    #[serde(alias = "pairedt", alias = "twosamplepairedt", alias = "dependentt")]
    TwoSamplePairedT,
    /// One-sample *t*-test via exact noncentral-*t* distribution (`df = n - 1`, Cohen's `d`).
    #[serde(alias = "onesamplet", alias = "singlesamplet")]
    OneSampleT,
    /// Balanced `k`-group one-way fixed-effects ANOVA via exact noncentral-*F* distribution (`df_1 = k - 1`, `df_2 = k(n - 1)`, Cohen's `f`).
    #[serde(alias = "onewayanova", alias = "anova")]
    OneWayAnova,
    /// Two independent binomial proportions test (`p_1` vs `p_2`; Fleiss, Levin, & Paik 2003 / Cohen's `h`).
    #[serde(alias = "twoproportions", alias = "proportions")]
    TwoProportions,
    /// Bivariate Pearson correlation test `H_0: rho = 0` (`r` in `(-1, 1)`).
    #[serde(alias = "correlation", alias = "pearsoncorrelation")]
    Correlation,
    /// Contingency or goodness-of-fit chi-square test via exact noncentral `chi^2` distribution (`df > 0`, Cohen's `w`).
    #[serde(alias = "chisquare", alias = "chi2")]
    ChiSquare,
    /// Simple linear regression slope test via exact noncentral-*F* / *t* (`df_1 = 1`, `df_2 = n - 2`, Cohen's `f^2 = R^2 / (1 - R^2)`).
    #[serde(alias = "simplelinearregression", alias = "linearregression", alias = "regression")]
    SimpleLinearRegression,
    /// Two-arm log-rank survival comparison via Schoenfeld (1983) or Freedman (1982) event/sample-size formulas (Hazard Ratio).
    #[serde(alias = "logrank", alias = "log_rank", alias = "logranksurvival", alias = "survival")]
    LogRankSurvival,
}

impl PowerTestFamily {
    /// All nine supported power-analysis test families.
    pub const ALL: [Self; 9] = [
        Self::TwoSampleUnpairedT,
        Self::TwoSamplePairedT,
        Self::OneSampleT,
        Self::OneWayAnova,
        Self::TwoProportions,
        Self::Correlation,
        Self::ChiSquare,
        Self::SimpleLinearRegression,
        Self::LogRankSurvival,
    ];

    /// Neutral display label for titles, inspectors, and methods reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::TwoSampleUnpairedT => "Unpaired t test",
            Self::TwoSamplePairedT => "Paired t test",
            Self::OneSampleT => "One-sample t test",
            Self::OneWayAnova => "One-way ANOVA",
            Self::TwoProportions => "Two proportions",
            Self::Correlation => "Pearson correlation",
            Self::ChiSquare => "Chi-square test",
            Self::SimpleLinearRegression => "Simple linear regression",
            Self::LogRankSurvival => "Log-rank survival test",
        }
    }

    /// Canonical standardized effect-size metric label for this family.
    #[must_use]
    pub const fn default_effect_label(self) -> &'static str {
        match self {
            Self::TwoSampleUnpairedT | Self::OneSampleT => "Cohen's d",
            Self::TwoSamplePairedT => "Cohen's dz",
            Self::OneWayAnova => "Cohen's f",
            Self::TwoProportions => "Cohen's h",
            Self::Correlation => "Pearson r",
            Self::ChiSquare => "Cohen's w",
            Self::SimpleLinearRegression => "Cohen's f^2",
            Self::LogRankSurvival => "Hazard ratio (HR)",
        }
    }

    /// Return `true` when one-sided alternatives are meaningful for this family.
    #[must_use]
    pub const fn supports_one_sided(self) -> bool {
        !matches!(self, Self::OneWayAnova | Self::ChiSquare)
    }

    /// Default minimum valid integer primary sample size for this test family.
    ///
    /// Note that specific design contexts may permit smaller valid integer `n1` (for example,
    /// `Correlation` under [`CorrelationPowerMethod::ExactTTransform`] or
    /// [`CorrelationPowerMethod::ConditionalSlopeT`] allows `n = 3`, and homoscedastic
    /// `TwoSampleUnpairedT` with effective `n2 >= 2` allows `n1 = 1`).
    #[must_use]
    pub const fn min_integer_n(self) -> usize {
        match self {
            Self::TwoSampleUnpairedT | Self::TwoSamplePairedT | Self::OneSampleT | Self::OneWayAnova | Self::LogRankSurvival => 2,
            Self::SimpleLinearRegression => 3,
            Self::Correlation => 4,
            Self::TwoProportions | Self::ChiSquare => 1,
        }
    }
}

/// Required-events approximation formula for [`PowerTestFamily::LogRankSurvival`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum SurvivalPowerMethod {
    /// Schoenfeld (1983) log-hazard-ratio score approximation (default).
    #[default]
    #[serde(alias = "schoenfeld")]
    Schoenfeld,
    /// Freedman (1982) hazard-ratio proportion approximation.
    #[serde(alias = "freedman")]
    Freedman,
}

/// Direction for one-sided power hypothesis alternatives (`H1: theta > theta_0` vs `<`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum PowerOneSidedDirection {
    /// Upper-tail alternative `H_1: theta > theta_0`.
    #[default]
    Greater,
    /// Lower-tail alternative `H_1: theta < theta_0`.
    Less,
}

/// Hypothesis tail mode for power and sample-size calculations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize)]
pub enum PowerTailMode {
    /// Two-sided rejection region splitting `alpha / 2` in each tail.
    #[default]
    TwoSided,
    /// Directional one-sided rejection region at full `alpha` (rejected for omnibus `F` / `chi^2` families).
    OneSided(PowerOneSidedDirection),
}

impl<'de> serde::Deserialize<'de> for PowerTailMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum TailInput {
            Text(String),
            Tagged {
                #[serde(rename = "OneSided")]
                one_sided: PowerOneSidedDirection,
            },
        }
        match TailInput::deserialize(deserializer)? {
            TailInput::Tagged { one_sided } => Ok(Self::OneSided(one_sided)),
            TailInput::Text(raw) => match raw.trim().to_ascii_lowercase().as_str() {
                "twosided" | "two_sided" | "two-sided" => Ok(Self::TwoSided),
                "onesided" | "one_sided" | "one-sided" | "one_sided_greater" | "one-sided-greater" => {
                    Ok(Self::OneSided(PowerOneSidedDirection::Greater))
                }
                "one_sided_less" | "one-sided-less" => Ok(Self::OneSided(PowerOneSidedDirection::Less)),
                _ => Err(serde::de::Error::unknown_variant(&raw, &["TwoSided", "OneSided", "two_sided", "one_sided_greater", "one_sided_less"])),
            },
        }
    }
}

impl PowerTailMode {
    /// Convenience constant for upper-tail one-sided tests (`H1: effect > 0`).
    pub const ONE_SIDED_GREATER: Self = Self::OneSided(PowerOneSidedDirection::Greater);
    /// Convenience constant for lower-tail one-sided tests (`H1: effect < 0`).
    pub const ONE_SIDED_LESS: Self = Self::OneSided(PowerOneSidedDirection::Less);
}

/// Target unknown quantity solved by a power analysis specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum PowerSolveTarget {
    /// Solve required integer sample size (`n_1` / per-group `n` / total `N`) to achieve `target_power` at `alpha` and `effect`.
    #[default]
    #[serde(alias = "samplesize", alias = "n")]
    SampleSize,
    /// Evaluate achieved statistical power `1 - beta` in `(0, 1)` given `sample_size`, `alpha`, and `effect`.
    #[serde(alias = "power")]
    Power,
    /// Solve the minimum detectable effect size given `sample_size`, `alpha`, and `target_power`.
    #[serde(alias = "detectableeffect", alias = "effect", alias = "mde")]
    DetectableEffect,
}

/// Variance / standard-error approximation convention for [`PowerTestFamily::TwoProportions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum TwoProportionsMethod {
    /// Pooled proportion SE under `H_0` paired with unpooled binomial SE under `H_1` (Fleiss, Levin, & Paik 2003).
    #[default]
    PooledNullUnpooledAlt,
    /// Unpooled Wald SE `sqrt(p_1(1 - p_1)/n_1 + p_2(1 - p_2)/n_2)` under both `H_0` and `H_1`.
    Unpooled,
    /// Arcsine-transformed standardized effect `h = 2 arcsin(sqrt(p_1)) - 2 arcsin(sqrt(p_2))` normal approximation (Cohen 1988).
    CohensH,
}

/// Power-curve convention for [`PowerTestFamily::Correlation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum CorrelationPowerMethod {
    /// Classical Fisher `arctanh(r)` normal variance `1 / (n - 3)` with normal critical values (Fisher 1921; Cohen 1988).
    #[default]
    FisherZ,
    /// Exact `t_{n-2}` critical value transformed into sample-`r` cutoff, evaluated via Fisher `z` distribution under `H_1`.
    FisherZWithTCrit,
    /// Exact correlation distribution integration under bivariate normality for `H_0: rho = 0` vs `H_1: rho != 0`.
    ExactTTransform,
    /// Noncentral-*t* approximation treating standardized predictor *X* as fixed (`ncp = sqrt(n - 2) * rho / sqrt(1 - rho^2)`).
    ConditionalSlopeT,
}

/// Effect-size parameterization for [`PowerAnalysisSpec`].
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum PowerEffectSpec {
    /// Placeholder used solely when `solve_target == PowerSolveTarget::DetectableEffect` (`validate` rejects `Unspecified` for `SampleSize` and `Power` solves).
    #[default]
    Unspecified,
    /// Direct standardized effect size (`d` for unpaired/one-sample *t*, `d_z` for paired *t*, `f` for ANOVA, `h` for two proportions, `r` in `(-1, 1)` for correlation, `w` for chi-square, or `f^2` for simple linear regression).
    Standardized(f64),
    /// Raw mean difference and within-group standard deviation(s) for one-sample, unpaired, or correlated paired *t*-tests.
    MeanDiffAndSd {
        /// Hypothesized difference in means `mu_1 - mu_2` (or `mu - mu_0`) in data units.
        mean_diff: f64,
        /// Common (or group-1) population standard deviation `sigma > 0` in data units.
        sd: f64,
        /// Optional group-2 standard deviation `sigma_2 > 0` for unequal-SD two-sample planning; `None` assumes `sigma_2 == sd`.
        #[serde(default)]
        sd_group2: Option<f64>,
        /// Optional within-pair Pearson correlation `rho in [-1, 1)` converting marginal `(sd, sd_group2)` into `sd_diff = sqrt(sd_1^2 + sd_2^2 - 2 rho sd_1 sd_2)` for [`PowerTestFamily::TwoSamplePairedT`]; `None` treats `sd` directly.
        #[serde(default)]
        within_pair_correlation: Option<f64>,
    },
    /// Raw mean and standard deviation of paired differences `D = Y_1 - Y_2` (`d_z = mean_diff / sd_diff`).
    PairedDiff {
        /// Expected mean of paired differences in data units.
        mean_diff: f64,
        /// Standard deviation of paired differences (`> 0`) in data units.
        sd_diff: f64,
    },
    /// Explicit group means `mu_1, ..., mu_k` and common within-group SD `sigma > 0` for [`PowerTestFamily::OneWayAnova`] (`f = sigma_means / within_sd`).
    GroupMeansAndSd {
        /// Hypothesized population means across `k >= 2` groups in data units.
        means: Vec<f64>,
        /// Common within-group standard deviation (`> 0`) in data units.
        within_sd: f64,
    },
    /// Explicit group event proportions `(p_1, p_2)` in `[0, 1]` for [`PowerTestFamily::TwoProportions`].
    TwoProportions {
        /// Group-1 event proportion `p_1 in [0, 1]`.
        p1: f64,
        /// Group-2 event proportion `p_2 in [0, 1]`.
        p2: f64,
    },
    /// Reference baseline proportion `p_1 in [0, 1]` used when solving [`PowerSolveTarget::DetectableEffect`] for `p_2` in [`PowerTestFamily::TwoProportions`].
    BaselineProportion {
        /// Known control/baseline event proportion `p_1 in [0, 1]`.
        p1: f64,
    },
    /// Coefficient of determination `R^2 in [0, 1)` for [`PowerTestFamily::SimpleLinearRegression`] (`f^2 = R^2 / (1 - R^2)`).
    RSquared(f64),
    /// Raw slope `beta_1`, predictor SD `sigma_x > 0`, and residual SD `sigma_eps > 0` for [`PowerTestFamily::SimpleLinearRegression`].
    RegressionSlope {
        /// Hypothesized linear slope `beta_1` (`Y` units per `X` unit).
        beta1: f64,
        /// Standard deviation of predictor *X* (`> 0`).
        sigma_x: f64,
        /// Residual error standard deviation `sigma_epsilon > 0`.
        sigma_eps: f64,
    },
    /// Hazard ratio (`HR > 0`, `HR != 1`) and optional per-arm cumulative event probabilities for [`PowerTestFamily::LogRankSurvival`].
    HazardRatio {
        /// Alternative hazard ratio `HR = lambda_2 / lambda_1 > 0` (`HR != 1.0`).
        hazard_ratio: f64,
        /// Optional cumulative event probability in arm 1 (`(0, 1]`) for converting required events to sample size.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        event_prob_group1: Option<f64>,
        /// Optional cumulative event probability in arm 2 (`(0, 1]`) for converting required events to sample size.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        event_prob_group2: Option<f64>,
    },
}

/// First-class L1 document specification for statistical power, sample-size, and
/// minimum-detectable-effect calculations.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PowerAnalysisSpec {
    /// Target statistical hypothesis test family.
    pub family: PowerTestFamily,
    /// Which quantity (`SampleSize`, `Power`, or `DetectableEffect`) is solved for.
    pub solve_target: PowerSolveTarget,
    /// Two-sided vs directional one-sided rejection region.
    pub tail_mode: PowerTailMode,
    /// Two-sided or one-sided significance level `alpha` in `(0, 1)`.
    pub alpha: f64,
    /// Target statistical power `1 - beta` in `(0, 1)`; required (`Some`) when solving `SampleSize` or `DetectableEffect`, `None` (unused) when solving `Power`.
    #[serde(default)]
    pub target_power: Option<f64>,
    /// Primary sample size (`n1` for two-sample tests, per-group `n` for `OneWayAnova`, or total `N` for one-sample/correlation/chi-square/regression); required (`Some`) when solving `Power` or `DetectableEffect`, `None` when solving `SampleSize`.
    #[serde(default)]
    pub sample_size: Option<f64>,
    /// Optional explicit second-group sample size `n2 > 0` for two-sample tests; `None` derives `n2 = allocation_ratio * n1`.
    #[serde(default)]
    pub sample_size_group2: Option<f64>,
    /// Allocation ratio `k = n2 / n1 > 0` when `sample_size_group2` is `None`.
    pub allocation_ratio: f64,
    /// Effect-size specification (`Unspecified` allowed only when solving `DetectableEffect`).
    pub effect: PowerEffectSpec,
    /// Group count `k >= 2` for `OneWayAnova` (`None` defaults to `3` or `means.len()` when `GroupMeansAndSd` is supplied).
    #[serde(default)]
    pub num_groups: Option<usize>,
    /// Degrees of freedom `df > 0` for `ChiSquare`.
    pub chi_square_df: f64,
    /// Variance / SE convention for `TwoProportions`.
    pub two_proportions_mode: TwoProportionsMethod,
    /// Yates / Fleiss continuity correction for `TwoProportions`.
    pub continuity_correction: bool,
    /// Power-curve convention for `Correlation`.
    pub correlation_method: CorrelationPowerMethod,
    /// Optional linked `InfoSheet` supplying parameter hooks; `None` when standalone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info_sheet_id: Option<SheetId>,
    /// Survival required-events approximation formula (`Schoenfeld` or `Freedman`) for [`PowerTestFamily::LogRankSurvival`].
    #[serde(default, skip_serializing_if = "is_default")]
    pub survival_method: SurvivalPowerMethod,
    /// Optional target or available total event count `D > 0` for [`PowerTestFamily::LogRankSurvival`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_events: Option<f64>,
    /// Optional cumulative event probability `p_1 in (0, 1]` in arm 1 for [`PowerTestFamily::LogRankSurvival`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_prob_group1: Option<f64>,
    /// Optional cumulative event probability `p_2 in (0, 1]` in arm 2 for [`PowerTestFamily::LogRankSurvival`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_prob_group2: Option<f64>,
    /// Optional single assumed true effect *D* (from outside this study) for Gelman & Carlin (2014)
    /// design analysis (Type S error rate and exaggeration ratio). Never auto-filled from a result sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assumed_true_effect: Option<f64>,
    /// Optional plausible range `[D_min, D_max]` of assumed true effects (from outside this study)
    /// to sweep for Gelman & Carlin (2014) Type S error rate and exaggeration ratio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assumed_true_effect_range: Option<[f64; 2]>,
    /// Optional user-entered source/provenance label for the assumed true effect (e.g.
    /// `"prior meta-analysis"`), reported verbatim in results and methods prose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assumed_effect_source: Option<String>,
}

impl Default for PowerAnalysisSpec {
    fn default() -> Self {
        Self {
            family: PowerTestFamily::TwoSampleUnpairedT,
            solve_target: PowerSolveTarget::SampleSize,
            tail_mode: PowerTailMode::TwoSided,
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
            info_sheet_id: None,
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

impl PowerAnalysisSpec {
    /// Derive the default result-sheet title for this power specification.
    #[must_use]
    pub fn derive_auto_title(&self) -> String {
        format!("Power & sample size ({})", self.family.label())
    }

    /// Return the first non-finite float field path in this power specification, if any.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<&'static str> {
        if !self.alpha.is_finite() {
            return Some("power.alpha");
        }
        if self.target_power.is_some_and(|v| !v.is_finite()) {
            return Some("power.target_power");
        }
        if self.sample_size.is_some_and(|v| !v.is_finite()) {
            return Some("power.sample_size");
        }
        if self.sample_size_group2.is_some_and(|v| !v.is_finite()) {
            return Some("power.sample_size_group2");
        }
        if !self.allocation_ratio.is_finite() {
            return Some("power.allocation_ratio");
        }
        if !self.chi_square_df.is_finite() {
            return Some("power.chi_square_df");
        }
        if self.target_events.is_some_and(|v| !v.is_finite()) {
            return Some("power.target_events");
        }
        if self.event_prob_group1.is_some_and(|v| !v.is_finite()) {
            return Some("power.event_prob_group1");
        }
        if self.event_prob_group2.is_some_and(|v| !v.is_finite()) {
            return Some("power.event_prob_group2");
        }
        if self.assumed_true_effect.is_some_and(|v| !v.is_finite()) {
            return Some("power.assumed_true_effect");
        }
        if self.assumed_true_effect_range.is_some_and(|[lo, hi]| !lo.is_finite() || !hi.is_finite()) {
            return Some("power.assumed_true_effect_range");
        }
        match &self.effect {
            PowerEffectSpec::Unspecified => None,
            PowerEffectSpec::Standardized(v) => (!v.is_finite()).then_some("power.effect.standardized"),
            PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2, within_pair_correlation } => {
                if !mean_diff.is_finite()
                    || !sd.is_finite()
                    || sd_group2.is_some_and(|v| !v.is_finite())
                    || within_pair_correlation.is_some_and(|v| !v.is_finite())
                {
                    Some("power.effect.mean_diff_and_sd")
                } else {
                    None
                }
            }
            PowerEffectSpec::PairedDiff { mean_diff, sd_diff } => {
                (!mean_diff.is_finite() || !sd_diff.is_finite()).then_some("power.effect.paired_diff")
            }
            PowerEffectSpec::GroupMeansAndSd { means, within_sd } => {
                (!within_sd.is_finite() || means.iter().any(|m| !m.is_finite())).then_some("power.effect.group_means_and_sd")
            }
            PowerEffectSpec::TwoProportions { p1, p2 } => (!p1.is_finite() || !p2.is_finite()).then_some("power.effect.two_proportions"),
            PowerEffectSpec::BaselineProportion { p1 } => (!p1.is_finite()).then_some("power.effect.baseline_proportion"),
            PowerEffectSpec::RSquared(v) => (!v.is_finite()).then_some("power.effect.r_squared"),
            PowerEffectSpec::RegressionSlope { beta1, sigma_x, sigma_eps } => {
                (!beta1.is_finite() || !sigma_x.is_finite() || !sigma_eps.is_finite()).then_some("power.effect.regression_slope")
            }
            PowerEffectSpec::HazardRatio { hazard_ratio, event_prob_group1, event_prob_group2 } => {
                if !hazard_ratio.is_finite() || event_prob_group1.is_some_and(|v| !v.is_finite()) || event_prob_group2.is_some_and(|v| !v.is_finite())
                {
                    Some("power.effect.hazard_ratio")
                } else {
                    None
                }
            }
        }
    }

    /// Validate domain constraints that apply to every persisted [`PowerAnalysisSpec`],
    /// including unconfigured draft specifications (`PowerAnalysisSpec::default()`).
    pub fn validate_domain(&self) -> Result<(), DocError> {
        let invalid = |reason: &'static str| DocError::InvalidCellValue { archetype: TableKind::Column, row: 0, col: 0, reason };
        if let Some(reason) = self.first_non_finite_float() {
            return Err(invalid(reason));
        }
        if self.alpha <= 0.0 || self.alpha >= 1.0 {
            return Err(invalid("power.alpha must lie strictly in (0, 1)"));
        }
        if matches!(self.tail_mode, PowerTailMode::OneSided(_)) && !self.family.supports_one_sided() {
            return Err(invalid("one-sided tail mode is not supported for F/chi-square power tests"));
        }
        if let Some(pw) = self.target_power
            && (pw <= 0.0 || pw >= 1.0)
        {
            return Err(invalid("power.target_power must lie strictly in (0, 1)"));
        }
        if let Some(n) = self.sample_size
            && n <= 0.0
        {
            return Err(invalid("power.sample_size must be > 0"));
        }
        if let Some(n2) = self.sample_size_group2
            && n2 <= 0.0
        {
            return Err(invalid("power.sample_size_group2 must be > 0"));
        }
        if self.allocation_ratio <= 0.0 {
            return Err(invalid("power.allocation_ratio must be > 0"));
        }
        if self.chi_square_df <= 0.0 {
            return Err(invalid("power.chi_square_df must be > 0"));
        }
        if let Some(k) = self.num_groups
            && k < 2
        {
            return Err(invalid("power.num_groups must be >= 2"));
        }
        if let Some(d) = self.target_events
            && d <= 0.0
        {
            return Err(invalid("power.target_events must be > 0"));
        }
        if let Some(p) = self.event_prob_group1
            && (p <= 0.0 || p > 1.0)
        {
            return Err(invalid("power.event_prob_group1 must lie in (0, 1]"));
        }
        if let Some(p) = self.event_prob_group2
            && (p <= 0.0 || p > 1.0)
        {
            return Err(invalid("power.event_prob_group2 must lie in (0, 1]"));
        }
        if let Some([lo, hi]) = self.assumed_true_effect_range
            && lo > hi
        {
            return Err(invalid("power.assumed_true_effect_range must satisfy min <= max"));
        }
        if let Some(ref src) = self.assumed_effect_source
            && src.len() > 512
        {
            return Err(invalid("power.assumed_effect_source must be at most 512 bytes"));
        }
        match &self.effect {
            PowerEffectSpec::MeanDiffAndSd { sd, sd_group2, within_pair_correlation, .. } => {
                if *sd <= 0.0 || sd_group2.is_some_and(|s| s <= 0.0) {
                    return Err(invalid("power.effect standard deviation must be > 0"));
                }
                if within_pair_correlation.is_some_and(|r| !(-1.0..1.0).contains(&r)) {
                    return Err(invalid("power.effect within_pair_correlation must lie in [-1, 1)"));
                }
            }
            PowerEffectSpec::PairedDiff { sd_diff, .. } if *sd_diff <= 0.0 => {
                return Err(invalid("power.effect sd_diff must be > 0"));
            }
            PowerEffectSpec::GroupMeansAndSd { means, within_sd } => {
                if means.len() < 2 {
                    return Err(invalid("power.effect GroupMeansAndSd requires at least 2 means"));
                }
                if *within_sd <= 0.0 {
                    return Err(invalid("power.effect within_sd must be > 0"));
                }
            }
            PowerEffectSpec::TwoProportions { p1, p2 } if !(0.0..=1.0).contains(p1) || !(0.0..=1.0).contains(p2) => {
                return Err(invalid("power.effect proportions must lie in [0, 1]"));
            }
            PowerEffectSpec::BaselineProportion { p1 } if !(0.0..=1.0).contains(p1) => {
                return Err(invalid("power.effect baseline proportion must lie in [0, 1]"));
            }
            PowerEffectSpec::RSquared(r2) if *r2 < 0.0 || *r2 >= 1.0 => {
                return Err(invalid("power.effect R^2 must lie in [0, 1)"));
            }
            PowerEffectSpec::RegressionSlope { sigma_x, sigma_eps, .. } if *sigma_x <= 0.0 || *sigma_eps <= 0.0 => {
                return Err(invalid("power.effect regression SDs must be > 0"));
            }
            PowerEffectSpec::HazardRatio { hazard_ratio, event_prob_group1, event_prob_group2 } => {
                if *hazard_ratio <= 0.0 {
                    return Err(invalid("power.effect hazard_ratio must be > 0"));
                }
                if event_prob_group1.is_some_and(|p| p <= 0.0 || p > 1.0) || event_prob_group2.is_some_and(|p| p <= 0.0 || p > 1.0) {
                    return Err(invalid("power.effect survival event probabilities must lie in (0, 1]"));
                }
            }
            _ => {}
        }
        if let Some(ref info_id) = self.info_sheet_id {
            info_id.validate_non_empty_bounded()?;
        }
        Ok(())
    }

    /// Validate domain constraints on this power specification (`alpha`, `target_power`,
    /// sample sizes, allocation ratio, tail compatibility, and solver readiness).
    pub fn validate(&self) -> Result<(), DocError> {
        self.validate_domain()?;
        let invalid = |reason: &'static str| DocError::InvalidCellValue { archetype: TableKind::Column, row: 0, col: 0, reason };
        if self.solve_target != PowerSolveTarget::Power && self.target_power.is_none() {
            return Err(invalid("power.target_power is required when solving SampleSize or DetectableEffect"));
        }
        if self.solve_target != PowerSolveTarget::SampleSize && self.sample_size.is_none() {
            return Err(invalid("power.sample_size is required when solving Power or DetectableEffect"));
        }
        if self.solve_target != PowerSolveTarget::DetectableEffect && matches!(self.effect, PowerEffectSpec::Unspecified) {
            return Err(invalid("power.effect must be specified unless solving DetectableEffect"));
        }
        Ok(())
    }
}

impl<'de> serde::Deserialize<'de> for PowerAnalysisSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        #[serde(default)]
        struct RawPowerAnalysisSpec {
            family: PowerTestFamily,
            solve_target: PowerSolveTarget,
            tail_mode: PowerTailMode,
            alpha: f64,
            target_power: Option<f64>,
            sample_size: Option<f64>,
            sample_size_group2: Option<f64>,
            allocation_ratio: f64,
            chi_square_df: f64,
            num_groups: Option<usize>,
            two_proportions_mode: TwoProportionsMethod,
            continuity_correction: bool,
            correlation_method: CorrelationPowerMethod,
            effect: PowerEffectSpec,
            info_sheet_id: Option<SheetId>,
            survival_method: SurvivalPowerMethod,
            target_events: Option<f64>,
            event_prob_group1: Option<f64>,
            event_prob_group2: Option<f64>,
            assumed_true_effect: Option<f64>,
            assumed_true_effect_range: Option<[f64; 2]>,
            assumed_effect_source: Option<String>,
        }

        impl Default for RawPowerAnalysisSpec {
            fn default() -> Self {
                let d = PowerAnalysisSpec::default();
                Self {
                    family: d.family,
                    solve_target: d.solve_target,
                    tail_mode: d.tail_mode,
                    alpha: d.alpha,
                    target_power: d.target_power,
                    sample_size: d.sample_size,
                    sample_size_group2: d.sample_size_group2,
                    allocation_ratio: d.allocation_ratio,
                    chi_square_df: d.chi_square_df,
                    num_groups: d.num_groups,
                    two_proportions_mode: d.two_proportions_mode,
                    continuity_correction: d.continuity_correction,
                    correlation_method: d.correlation_method,
                    effect: d.effect,
                    info_sheet_id: d.info_sheet_id,
                    survival_method: d.survival_method,
                    target_events: d.target_events,
                    event_prob_group1: d.event_prob_group1,
                    event_prob_group2: d.event_prob_group2,
                    assumed_true_effect: d.assumed_true_effect,
                    assumed_true_effect_range: d.assumed_true_effect_range,
                    assumed_effect_source: d.assumed_effect_source,
                }
            }
        }

        let raw = RawPowerAnalysisSpec::deserialize(deserializer)?;
        let spec = Self {
            family: raw.family,
            solve_target: raw.solve_target,
            tail_mode: raw.tail_mode,
            alpha: raw.alpha,
            target_power: raw.target_power,
            sample_size: raw.sample_size,
            sample_size_group2: raw.sample_size_group2,
            allocation_ratio: raw.allocation_ratio,
            chi_square_df: raw.chi_square_df,
            num_groups: raw.num_groups,
            two_proportions_mode: raw.two_proportions_mode,
            continuity_correction: raw.continuity_correction,
            correlation_method: raw.correlation_method,
            effect: raw.effect,
            info_sheet_id: raw.info_sheet_id,
            survival_method: raw.survival_method,
            target_events: raw.target_events,
            event_prob_group1: raw.event_prob_group1,
            event_prob_group2: raw.event_prob_group2,
            assumed_true_effect: raw.assumed_true_effect,
            assumed_true_effect_range: raw.assumed_true_effect_range,
            assumed_effect_source: raw.assumed_effect_source,
        };
        spec.validate_domain().map_err(serde::de::Error::custom)?;
        Ok(spec)
    }
}

impl crate::schema::JsonSchema for PowerTestFamily {
    fn schema_name() -> &'static str {
        "PowerTestFamily"
    }

    fn json_schema() -> crate::schema::SchemaNode {
        crate::schema::enum_schema(&[
            "TwoSampleUnpairedT",
            "TwoSamplePairedT",
            "OneSampleT",
            "OneWayAnova",
            "TwoProportions",
            "Correlation",
            "ChiSquare",
            "SimpleLinearRegression",
            "LogRankSurvival",
        ])
        .with_title("PowerTestFamily")
    }
}

impl crate::schema::JsonSchema for SurvivalPowerMethod {
    fn schema_name() -> &'static str {
        "SurvivalPowerMethod"
    }

    fn json_schema() -> crate::schema::SchemaNode {
        crate::schema::enum_schema(&["Schoenfeld", "Freedman"]).with_title("SurvivalPowerMethod")
    }
}

impl crate::schema::JsonSchema for PowerSolveTarget {
    fn schema_name() -> &'static str {
        "PowerSolveTarget"
    }

    fn json_schema() -> crate::schema::SchemaNode {
        crate::schema::enum_schema(&["SampleSize", "Power", "DetectableEffect"]).with_title("PowerSolveTarget")
    }
}

impl crate::schema::JsonSchema for PowerTailMode {
    fn schema_name() -> &'static str {
        "PowerTailMode"
    }

    fn json_schema() -> crate::schema::SchemaNode {
        let dir = crate::schema::enum_schema(&["Greater", "Less"]);
        let one_sided = crate::schema::object_schema(vec![("OneSided", dir)], &["OneSided"], false);
        crate::schema::one_of_schema(vec![crate::schema::const_string_schema("TwoSided"), one_sided]).with_title("PowerTailMode")
    }
}

impl crate::schema::JsonSchema for TwoProportionsMethod {
    fn schema_name() -> &'static str {
        "TwoProportionsMethod"
    }

    fn json_schema() -> crate::schema::SchemaNode {
        crate::schema::enum_schema(&["PooledNullUnpooledAlt", "Unpooled", "CohensH"]).with_title("TwoProportionsMethod")
    }
}

impl crate::schema::JsonSchema for CorrelationPowerMethod {
    fn schema_name() -> &'static str {
        "CorrelationPowerMethod"
    }

    fn json_schema() -> crate::schema::SchemaNode {
        crate::schema::enum_schema(&["FisherZ", "FisherZWithTCrit", "ExactTTransform", "ConditionalSlopeT"]).with_title("CorrelationPowerMethod")
    }
}

impl crate::schema::JsonSchema for PowerEffectSpec {
    fn schema_name() -> &'static str {
        "PowerEffectSpec"
    }

    fn json_schema() -> crate::schema::SchemaNode {
        use crate::schema::{array_schema, nullable_schema, number_schema, object_schema, one_of_schema};
        one_of_schema(vec![
            crate::schema::const_string_schema("Unspecified"),
            object_schema(vec![("Standardized", number_schema())], &["Standardized"], false),
            object_schema(
                vec![(
                    "MeanDiffAndSd",
                    object_schema(
                        vec![
                            ("mean_diff", number_schema()),
                            ("sd", number_schema().with_minimum_f64(f64::MIN_POSITIVE)),
                            ("sd_group2", nullable_schema(number_schema())),
                            ("within_pair_correlation", nullable_schema(number_schema().with_minimum_f64(-1.0).with_maximum_f64(1.0))),
                        ],
                        &["mean_diff", "sd"],
                        false,
                    ),
                )],
                &["MeanDiffAndSd"],
                false,
            ),
            object_schema(
                vec![(
                    "PairedDiff",
                    object_schema(vec![("mean_diff", number_schema()), ("sd_diff", number_schema())], &["mean_diff", "sd_diff"], false),
                )],
                &["PairedDiff"],
                false,
            ),
            object_schema(
                vec![(
                    "GroupMeansAndSd",
                    object_schema(vec![("means", array_schema(number_schema())), ("within_sd", number_schema())], &["means", "within_sd"], false),
                )],
                &["GroupMeansAndSd"],
                false,
            ),
            object_schema(
                vec![(
                    "TwoProportions",
                    object_schema(
                        vec![
                            ("p1", number_schema().with_minimum_f64(0.0).with_maximum_f64(1.0)),
                            ("p2", number_schema().with_minimum_f64(0.0).with_maximum_f64(1.0)),
                        ],
                        &["p1", "p2"],
                        false,
                    ),
                )],
                &["TwoProportions"],
                false,
            ),
            object_schema(
                vec![(
                    "BaselineProportion",
                    object_schema(vec![("p1", number_schema().with_minimum_f64(0.0).with_maximum_f64(1.0))], &["p1"], false),
                )],
                &["BaselineProportion"],
                false,
            ),
            object_schema(vec![("RSquared", number_schema().with_minimum_f64(0.0).with_maximum_f64(1.0))], &["RSquared"], false),
            object_schema(
                vec![(
                    "RegressionSlope",
                    object_schema(
                        vec![("beta1", number_schema()), ("sigma_x", number_schema()), ("sigma_eps", number_schema())],
                        &["beta1", "sigma_x", "sigma_eps"],
                        false,
                    ),
                )],
                &["RegressionSlope"],
                false,
            ),
            object_schema(
                vec![(
                    "HazardRatio",
                    object_schema(
                        vec![
                            ("hazard_ratio", number_schema().with_minimum_f64(f64::MIN_POSITIVE)),
                            ("event_prob_group1", nullable_schema(number_schema().with_minimum_f64(0.0).with_maximum_f64(1.0))),
                            ("event_prob_group2", nullable_schema(number_schema().with_minimum_f64(0.0).with_maximum_f64(1.0))),
                        ],
                        &["hazard_ratio"],
                        false,
                    ),
                )],
                &["HazardRatio"],
                false,
            ),
        ])
        .with_title("PowerEffectSpec")
    }
}

impl crate::schema::JsonSchema for PowerAnalysisSpec {
    fn schema_name() -> &'static str {
        "PowerAnalysisSpec"
    }

    fn json_schema() -> crate::schema::SchemaNode {
        use crate::schema::{bool_schema, integer_schema, nullable_schema, number_schema, object_schema, ref_schema};
        object_schema(
            vec![
                ("family", PowerTestFamily::json_schema()),
                ("solve_target", PowerSolveTarget::json_schema()),
                ("tail_mode", PowerTailMode::json_schema()),
                ("alpha", number_schema().with_minimum_f64(0.0).with_maximum_f64(1.0)),
                ("target_power", nullable_schema(number_schema().with_minimum_f64(0.0).with_maximum_f64(1.0))),
                ("sample_size", nullable_schema(number_schema().with_minimum_f64(0.0))),
                ("sample_size_group2", nullable_schema(number_schema().with_minimum_f64(0.0))),
                ("allocation_ratio", number_schema().with_minimum_f64(f64::MIN_POSITIVE)),
                ("effect", PowerEffectSpec::json_schema()),
                ("num_groups", nullable_schema(integer_schema().with_minimum_i64(2))),
                ("chi_square_df", number_schema().with_minimum_f64(f64::MIN_POSITIVE)),
                ("two_proportions_mode", TwoProportionsMethod::json_schema()),
                ("continuity_correction", bool_schema()),
                ("correlation_method", CorrelationPowerMethod::json_schema()),
                ("info_sheet_id", nullable_schema(ref_schema(SheetId::schema_name()))),
                ("survival_method", SurvivalPowerMethod::json_schema()),
                ("target_events", nullable_schema(number_schema().with_minimum_f64(0.0))),
                ("event_prob_group1", nullable_schema(number_schema().with_minimum_f64(0.0).with_maximum_f64(1.0))),
                ("event_prob_group2", nullable_schema(number_schema().with_minimum_f64(0.0).with_maximum_f64(1.0))),
                ("assumed_true_effect", nullable_schema(number_schema())),
                ("assumed_true_effect_range", nullable_schema(crate::schema::array_schema(number_schema()))),
                ("assumed_effect_source", nullable_schema(crate::schema::string_schema())),
            ],
            &[
                "family",
                "solve_target",
                "tail_mode",
                "alpha",
                "allocation_ratio",
                "effect",
                "chi_square_df",
                "two_proportions_mode",
                "continuity_correction",
                "correlation_method",
            ],
            false,
        )
        .with_title("PowerAnalysisSpec")
    }
}

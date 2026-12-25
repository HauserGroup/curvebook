//! Standalone 4-stage Power & Sample Size Wizard backed by `curvebook-stats` (`R8.7`, `WF-15`).
//!
//! Provides complete state, validation, Stage 4 curve hover inspection, sensitivity table
//! projection, live sidebar recalculation, and GUI `Create` command emission producing both a
//! Power & Sample Size [`curvebook_doc::ResultSheet`] and linked [`curvebook_doc::GraphSheet`].

use std::sync::Arc;

use curvebook_doc::SheetId;
use curvebook_math::SafeClamp;
#[cfg(any(test, feature = "test-support"))]
use curvebook_stats::power::paired_sd_from_correlation;
use curvebook_stats::power::{
    CorrelationPowerMethod, OneSidedDirection, PowerAnalysisRequest, PowerAnalysisResult, PowerCurvePoint, PowerEffectSpec, PowerSolveTarget,
    PowerTestFamily, SurvivalPowerMethod, TailMode, TwoProportionsMethod, cohens_d_from_means, cohens_dz_from_correlation, cohens_f_from_means,
    solve_power,
};
use serde::{Deserialize, Serialize};

#[path = "power_wizard_create.rs"]
mod create;

/// Wizard step across the 4-stage Power & Sample Size flow (`docs/gui-workflows.md` §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PowerWizardStage {
    #[default]
    ExperimentDesign,
    EffectSize,
    SignificanceAndSolve,
    Results,
}

impl PowerWizardStage {
    /// All four stages in sequential wizard order.
    pub const ALL: [Self; 4] = [Self::ExperimentDesign, Self::EffectSize, Self::SignificanceAndSolve, Self::Results];

    /// Zero-based stage index (`0..=3`).
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::ExperimentDesign => 0,
            Self::EffectSize => 1,
            Self::SignificanceAndSolve => 2,
            Self::Results => 3,
        }
    }

    /// Construct a stage from a zero-based index (`0..=3`).
    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::ExperimentDesign),
            1 => Some(Self::EffectSize),
            2 => Some(Self::SignificanceAndSolve),
            3 => Some(Self::Results),
            _ => None,
        }
    }

    /// Next sequential stage, if any.
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        match self {
            Self::ExperimentDesign => Some(Self::EffectSize),
            Self::EffectSize => Some(Self::SignificanceAndSolve),
            Self::SignificanceAndSolve => Some(Self::Results),
            Self::Results => None,
        }
    }

    /// Previous sequential stage, if any.
    #[must_use]
    pub const fn prev(self) -> Option<Self> {
        match self {
            Self::ExperimentDesign => None,
            Self::EffectSize => Some(Self::ExperimentDesign),
            Self::SignificanceAndSolve => Some(Self::EffectSize),
            Self::Results => Some(Self::SignificanceAndSolve),
        }
    }

    /// Canonical title for stage breadcrumbs and snapshots.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ExperimentDesign => "1. Experiment Design",
            Self::EffectSize => "2. Effect Size",
            Self::SignificanceAndSolve => "3. Significance & Solve",
            Self::Results => "4. Results & Sensitivity",
        }
    }
}

/// How the user parameterizes the effect size in Stage 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PowerEffectInputMode {
    /// Direct standardized effect size (`d`, `d_z`, `f`, `h`, `r`, `w`, or `f^2`).
    #[default]
    Standardized,
    /// Compute from raw group means and standard deviations (with optional correlation `r` for paired *t*).
    MeansAndSd,
    /// Direct paired differences `(mean_diff, sigma_d)`.
    PairedDiffDirect,
    /// Two proportions `(p1, p2)` or baseline `p1`.
    Proportions,
    /// Regression coefficient of determination `R^2`.
    RegressionRSquared,
    /// Regression slope `(beta1, sigma_x, sigma_eps)`.
    RegressionSlope,
    /// Log-rank survival hazard ratio `HR` and optional per-arm cumulative event probabilities.
    HazardRatio,
}

/// Sheet identifiers produced when committing Stage 4 `Create` into the active project document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerWizardCreatedSheets {
    pub data_sheet_id: SheetId,
    pub info_sheet_id: Option<SheetId>,
    pub graph_sheet_id: Option<SheetId>,
    pub result_sheet_id: SheetId,
}

mod arc_opt_serde {
    use std::sync::Arc;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<T: Serialize, S: Serializer>(val: &Option<Arc<T>>, serializer: S) -> Result<S::Ok, S::Error> {
        val.as_deref().serialize(serializer)
    }

    pub(super) fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Arc<T>>, D::Error> {
        Ok(Option::<T>::deserialize(deserializer)?.map(Arc::new))
    }
}

#[derive(Debug, Clone, Default)]
struct CachedPowerRequest(Option<PowerAnalysisRequest>);

impl PartialEq for CachedPowerRequest {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// Calm guidance shown when the user has not yet entered an expected effect size (`SP11.1`).
pub const POWER_ENTER_EFFECT_PROMPT: &str = "Enter an expected effect size to calculate sample size / power.";

/// Calm guidance shown when solving for Two-Proportions MDE without a baseline proportion `p1`.
pub const POWER_ENTER_BASELINE_PROP_PROMPT: &str = "Enter a baseline proportion (p₁) to calculate the minimum detectable effect.";

/// Full interactive state for the standalone 4-stage Power & Sample Size Wizard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerWizardState {
    pub stage: PowerWizardStage,
    pub family: PowerTestFamily,
    pub solve_target: PowerSolveTarget,
    pub effect_mode: PowerEffectInputMode,

    // Standardized & raw effect parameters (Stage 2) — blank by default (`SP11.1`)
    #[serde(default)]
    pub standardized_effect: Option<f64>,
    #[serde(default)]
    pub mean_diff: Option<f64>,
    #[serde(default)]
    pub sd: Option<f64>,
    pub sd_group2: Option<f64>,
    #[serde(default)]
    pub within_pair_correlation: Option<f64>,
    #[serde(default)]
    pub paired_sd_diff: Option<f64>,
    #[serde(default)]
    pub group_means: Vec<Option<f64>>,
    pub anova_groups: usize,
    #[serde(default)]
    pub p1: Option<f64>,
    #[serde(default)]
    pub p2: Option<f64>,
    #[serde(default)]
    pub r_squared: Option<f64>,
    #[serde(default)]
    pub beta1: Option<f64>,
    #[serde(default)]
    pub sigma_x: Option<f64>,
    #[serde(default)]
    pub sigma_eps: Option<f64>,

    // Design & Significance parameters (Stage 1 / 2 / 3 & Stage 4 sidebar)
    pub two_tailed: bool,
    pub one_sided_greater: bool,
    pub alpha: f64,
    pub target_power: f64,
    pub sample_size: f64,
    pub sample_size_group2: Option<f64>,
    pub allocation_ratio: f64,
    pub chi_square_df: f64,
    pub two_proportions_mode: TwoProportionsMethod,
    pub continuity_correction: bool,
    pub correlation_method: CorrelationPowerMethod,

    // Live solve output + Stage 4 hover cursor state
    #[serde(with = "arc_opt_serde")]
    pub result: Option<Arc<PowerAnalysisResult>>,
    pub validation_error: Option<String>,
    #[serde(skip)]
    last_solved_request: CachedPowerRequest,
    pub hover_n: Option<f64>,
    pub hover_power: Option<f64>,
    pub hover_fraction_x: Option<f64>,
    pub created_sheets: Option<PowerWizardCreatedSheets>,

    // Pilot / survival-log-rank input drafts — blank by default (`SP11.1`)
    #[serde(default)]
    pub pilot_mean1: Option<f64>,
    #[serde(default)]
    pub pilot_mean2: Option<f64>,
    #[serde(default)]
    pub survival_log_rank: bool,
    #[serde(default)]
    pub survival_hazard_ratio: Option<f64>,
    #[serde(default)]
    pub survival_event_prob: Option<f64>,
    /// Whether `survival_event_prob` is explicitly supplied (`false` => events-only log-rank solve, `CB-1901`).
    #[serde(default)]
    pub survival_event_prob_set: bool,
    #[serde(default)]
    pub survival_event_prob_group2: Option<f64>,
    /// `(original, inverted)` hazard ratio while a one-sided direction holds the inverted value.
    #[serde(skip)]
    pub inverted_hazard_ratio: Option<(f64, f64)>,
    #[serde(default)]
    pub survival_method: SurvivalPowerMethod,
    #[serde(default)]
    pub target_events: Option<f64>,

    // Gelman & Carlin (2014) design analysis / retrodesign inputs (R26.15 / R26.19)
    #[serde(default)]
    pub retrodesign_enabled: bool,
    #[serde(default)]
    pub retrodesign_range_mode: bool,
    #[serde(default)]
    pub assumed_true_effect: Option<f64>,
    #[serde(default)]
    pub assumed_true_effect_range: Option<[f64; 2]>,
    #[serde(default)]
    pub assumed_effect_source: Option<String>,
}

impl Default for PowerWizardState {
    fn default() -> Self {
        Self {
            stage: PowerWizardStage::ExperimentDesign,
            family: PowerTestFamily::TwoSampleUnpairedT,
            solve_target: PowerSolveTarget::SampleSize,
            effect_mode: PowerEffectInputMode::Standardized,
            standardized_effect: None,
            mean_diff: None,
            sd: None,
            sd_group2: None,
            within_pair_correlation: None,
            paired_sd_diff: None,
            group_means: vec![None; 3],
            anova_groups: 3,
            p1: None,
            p2: None,
            r_squared: None,
            beta1: None,
            sigma_x: None,
            sigma_eps: None,
            two_tailed: true,
            one_sided_greater: true,
            alpha: 0.05,
            target_power: 0.80,
            sample_size: 26.0,
            sample_size_group2: None,
            allocation_ratio: 1.0,
            chi_square_df: 1.0,
            two_proportions_mode: TwoProportionsMethod::PooledNullUnpooledAlt,
            continuity_correction: false,
            correlation_method: CorrelationPowerMethod::FisherZ,
            result: None,
            validation_error: None,
            last_solved_request: CachedPowerRequest::default(),
            hover_n: None,
            hover_power: None,
            hover_fraction_x: None,
            created_sheets: None,
            pilot_mean1: None,
            pilot_mean2: None,
            survival_log_rank: false,
            survival_hazard_ratio: None,
            survival_event_prob: None,
            survival_event_prob_set: false,
            survival_event_prob_group2: None,
            inverted_hazard_ratio: None,
            survival_method: SurvivalPowerMethod::Schoenfeld,
            target_events: None,
            retrodesign_enabled: false,
            retrodesign_range_mode: false,
            assumed_true_effect: None,
            assumed_true_effect_range: None,
            assumed_effect_source: None,
        }
    }
}

impl PowerWizardState {
    /// Whether `family` supports pilot-study / raw means-and-SD input mode in Stage 2 (`CB-1899`).
    #[must_use]
    pub const fn supports_pilot_input_mode(family: PowerTestFamily) -> bool {
        !matches!(family, PowerTestFamily::Correlation | PowerTestFamily::ChiSquare)
    }

    /// Returns the calm next-step guidance prompt when the user has not yet entered a required
    /// expected effect size (or baseline proportion), or `None` once ready to calculate (`SP11.1`).
    #[must_use]
    pub fn awaiting_effect_prompt(&self) -> Option<&'static str> {
        if self.solve_target == PowerSolveTarget::DetectableEffect {
            if self.family == PowerTestFamily::TwoProportions && self.two_proportions_mode != TwoProportionsMethod::CohensH && self.p1.is_none() {
                return Some(POWER_ENTER_BASELINE_PROP_PROMPT);
            }
            return None;
        }
        matches!(self.build_effect_spec(), PowerEffectSpec::Unspecified).then_some(POWER_ENTER_EFFECT_PROMPT)
    }

    /// Whether the wizard is awaiting a user-supplied effect size (calm empty state, not an error).
    #[must_use]
    pub fn is_awaiting_effect_size(&self) -> bool {
        self.awaiting_effect_prompt().is_some()
    }

    /// Clear all effect-size and domain-assumption inputs back to blank (`PowerEffectSpec::Unspecified`).
    pub fn clear_effect_inputs(&mut self) {
        self.standardized_effect = None;
        self.mean_diff = None;
        self.sd = None;
        self.sd_group2 = None;
        self.within_pair_correlation = None;
        self.paired_sd_diff = None;
        self.group_means = vec![None; self.anova_groups.clamp_or_lo(2, 24)];
        self.p1 = None;
        self.p2 = None;
        self.r_squared = None;
        self.beta1 = None;
        self.sigma_x = None;
        self.sigma_eps = None;
        self.pilot_mean1 = None;
        self.pilot_mean2 = None;
        self.survival_hazard_ratio = None;
        self.survival_event_prob = None;
        self.survival_event_prob_set = false;
        self.survival_event_prob_group2 = None;
        self.inverted_hazard_ratio = None;
        self.result = None;
        self.validation_error = None;
        self.last_solved_request = CachedPowerRequest::default();
        self.clear_hover();
    }

    /// Synchronize survival log-rank proportions (`p1`, `p2`, and Cohen's `h`) from hazard ratio and event probability.
    pub fn sync_survival_proportions(&mut self) {
        let Some(hr_raw) = self.survival_hazard_ratio.filter(|v| v.is_finite() && *v > 0.0) else {
            self.survival_event_prob_group2 = None;
            return;
        };
        let hr = hr_raw.clamp_or_lo(0.10, 5.0);
        if self.family == PowerTestFamily::LogRankSurvival {
            self.effect_mode = PowerEffectInputMode::HazardRatio;
            self.standardized_effect = Some(hr);
        }
        let Some(ep_raw) = self.survival_event_prob.filter(|v| v.is_finite() && self.survival_event_prob_set) else {
            self.survival_event_prob_group2 = None;
            return;
        };
        let p1 = ep_raw.clamp_or_lo(0.05, 0.95);
        let s1 = (1.0 - p1).clamp_or_lo(0.01, 0.99);
        let s2 = s1.powf(hr).clamp_or_lo(0.01, 0.99);
        let p2 = (1.0 - s2).clamp_or_lo(0.01, 0.99);
        self.p1 = Some(p1);
        self.p2 = Some(p2);
        if self.family == PowerTestFamily::LogRankSurvival {
            self.survival_event_prob = Some(p1);
            self.survival_event_prob_group2 = Some(p2);
        } else {
            self.effect_mode = PowerEffectInputMode::Proportions;
            if let Ok(h) = curvebook_stats::power::cohens_h(p1, p2) {
                self.standardized_effect = Some(h.abs().max(0.05));
            }
        }
    }

    /// Align effect sign/direction with `one_sided_greater` when switching to a one-sided hypothesis (`CB-1902`).
    ///
    /// An inverted hazard ratio is restored exactly once the tail no longer requires the inversion.
    pub fn align_effect_direction_for_tail(&mut self) {
        if self.two_tailed || !self.family.supports_one_sided() {
            if self.family == PowerTestFamily::LogRankSurvival {
                self.undo_hazard_ratio_inversion();
            }
            return;
        }
        let want_negative = !self.one_sided_greater;
        let align_sign = |opt: &mut Option<f64>| {
            if let Some(v) = opt
                && v.is_finite()
                && *v != 0.0
            {
                *v = if want_negative { -v.abs() } else { v.abs() };
            }
        };
        match self.family {
            PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT => {
                align_sign(&mut self.standardized_effect);
                align_sign(&mut self.mean_diff);
                if let (Some(m1), Some(m2)) = (self.pilot_mean1, self.pilot_mean2)
                    && ((want_negative && m2 > m1) || (!want_negative && m2 < m1))
                {
                    std::mem::swap(&mut self.pilot_mean1, &mut self.pilot_mean2);
                }
            }
            PowerTestFamily::Correlation => {
                align_sign(&mut self.standardized_effect);
            }
            PowerTestFamily::SimpleLinearRegression => {
                align_sign(&mut self.beta1);
            }
            PowerTestFamily::TwoProportions => {
                align_sign(&mut self.standardized_effect);
                if let (Some(p1), Some(p2)) = (self.p1, self.p2)
                    && ((want_negative && p1 > p2) || (!want_negative && p1 < p2))
                {
                    std::mem::swap(&mut self.p1, &mut self.p2);
                }
            }
            PowerTestFamily::LogRankSurvival => {
                if let Some(hr) = self.survival_hazard_ratio {
                    let wrong_direction = (want_negative && hr > 1.0) || (!want_negative && hr < 1.0);
                    if hr.is_finite() && hr > 0.0 && wrong_direction && !self.undo_hazard_ratio_inversion() {
                        let inverted = (1.0 / hr).clamp_or_lo(0.10, 5.0);
                        self.set_hazard_ratio_and_event_probs(inverted);
                        self.inverted_hazard_ratio = Some((hr, inverted));
                    }
                }
            }
            PowerTestFamily::OneWayAnova | PowerTestFamily::ChiSquare => {}
        }
    }

    /// Set the hazard ratio and recompute the group-2 event probability that depends on it.
    fn set_hazard_ratio_and_event_probs(&mut self, hazard_ratio: f64) {
        self.survival_hazard_ratio = Some(hazard_ratio);
        if self.survival_event_prob_set {
            self.sync_survival_proportions();
        }
    }

    /// Restore the hazard ratio that a tail switch inverted, unless it was edited since.
    fn undo_hazard_ratio_inversion(&mut self) -> bool {
        match self.inverted_hazard_ratio.take() {
            Some((original, inverted)) if self.survival_hazard_ratio.is_some_and(|hr| inverted.to_bits() == hr.to_bits()) => {
                self.set_hazard_ratio_and_event_probs(original);
                true
            }
            _ => false,
        }
    }

    /// Set the active test family, normalize incompatible tail/input modes, and clear the effect
    /// size whenever switching across different effect-measure groups (`SP11.1`).
    pub fn set_family(&mut self, family: PowerTestFamily) {
        let prev_family = self.family;
        self.family = family;
        if !family.supports_one_sided() {
            self.two_tailed = true;
        }
        self.effect_mode = match family {
            PowerTestFamily::TwoProportions => PowerEffectInputMode::Proportions,
            PowerTestFamily::LogRankSurvival => PowerEffectInputMode::HazardRatio,
            PowerTestFamily::Correlation | PowerTestFamily::ChiSquare => PowerEffectInputMode::Standardized,
            PowerTestFamily::SimpleLinearRegression => {
                if matches!(self.effect_mode, PowerEffectInputMode::RegressionRSquared | PowerEffectInputMode::RegressionSlope) {
                    self.effect_mode
                } else {
                    PowerEffectInputMode::Standardized
                }
            }
            PowerTestFamily::TwoSamplePairedT => {
                if matches!(
                    self.effect_mode,
                    PowerEffectInputMode::Proportions
                        | PowerEffectInputMode::RegressionRSquared
                        | PowerEffectInputMode::RegressionSlope
                        | PowerEffectInputMode::HazardRatio
                ) {
                    PowerEffectInputMode::Standardized
                } else {
                    self.effect_mode
                }
            }
            _ => {
                if matches!(
                    self.effect_mode,
                    PowerEffectInputMode::Proportions
                        | PowerEffectInputMode::PairedDiffDirect
                        | PowerEffectInputMode::RegressionRSquared
                        | PowerEffectInputMode::RegressionSlope
                        | PowerEffectInputMode::HazardRatio
                ) {
                    PowerEffectInputMode::Standardized
                } else {
                    self.effect_mode
                }
            }
        };
        if Self::effect_metric_group(prev_family) != Self::effect_metric_group(family) {
            self.clear_effect_inputs();
        } else {
            self.align_effect_direction_for_tail();
        }
        let _ = self.recalculate();
    }

    /// Grouping key for compatible effect-size scales; switching across groups clears effect inputs.
    #[must_use]
    pub const fn effect_metric_group(family: PowerTestFamily) -> u8 {
        match family {
            PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT => 0,
            PowerTestFamily::OneWayAnova => 1,
            PowerTestFamily::TwoProportions => 2,
            PowerTestFamily::Correlation => 3,
            PowerTestFamily::ChiSquare => 4,
            PowerTestFamily::SimpleLinearRegression => 5,
            PowerTestFamily::LogRankSurvival => 6,
        }
    }

    /// Effective tail mode derived from `family`, `two_tailed`, and `one_sided_greater`.
    #[must_use]
    pub const fn effective_tail_mode(&self) -> TailMode {
        if self.two_tailed || !self.family.supports_one_sided() {
            TailMode::TwoSided
        } else if self.one_sided_greater {
            TailMode::OneSided(OneSidedDirection::Greater)
        } else {
            TailMode::OneSided(OneSidedDirection::Less)
        }
    }

    /// Derived paired difference standard deviation `sigma_d = sigma * sqrt(2 * (1 - r))`.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn computed_paired_sigma_d(&self) -> Option<f64> {
        paired_sd_from_correlation(self.sd?, self.within_pair_correlation?).ok()
    }

    /// Live standardized effect size implied by the current Stage 2 parameterization.
    #[must_use]
    pub fn derived_standardized_effect(&self) -> Option<f64> {
        match (self.family, self.effect_mode) {
            (_, PowerEffectInputMode::Standardized) => self.standardized_effect.filter(|v| v.is_finite()),
            (PowerTestFamily::TwoSamplePairedT, PowerEffectInputMode::MeansAndSd) => {
                cohens_dz_from_correlation(self.mean_diff?, self.sd?, self.within_pair_correlation?).ok()
            }
            (PowerTestFamily::TwoSamplePairedT, PowerEffectInputMode::PairedDiffDirect) => {
                let md = self.mean_diff?;
                let sdd = self.paired_sd_diff?;
                (sdd.is_finite() && sdd > 0.0 && md.is_finite()).then_some(md / sdd)
            }
            (PowerTestFamily::OneWayAnova, PowerEffectInputMode::MeansAndSd) => {
                let sd = self.sd?;
                let means: Option<Vec<f64>> = self.group_means.iter().copied().collect();
                let means = means?;
                cohens_f_from_means(&means, sd).ok()
            }
            (PowerTestFamily::TwoSampleUnpairedT, PowerEffectInputMode::MeansAndSd) => {
                let md = self.mean_diff?;
                let sd = self.sd?;
                if let Some(sd2) = self.sd_group2 {
                    let k = self.allocation_ratio;
                    if md.is_finite() && sd.is_finite() && sd > 0.0 && sd2.is_finite() && sd2 > 0.0 && k.is_finite() && k > 0.0 {
                        let eff_sd = ((k * sd * sd + sd2 * sd2) / (k + 1.0)).sqrt();
                        let d = md / eff_sd;
                        d.is_finite().then_some(d)
                    } else {
                        None
                    }
                } else {
                    cohens_d_from_means(md, 0.0, sd).ok()
                }
            }
            (_, PowerEffectInputMode::MeansAndSd) => cohens_d_from_means(self.mean_diff?, 0.0, self.sd?).ok(),
            (PowerTestFamily::TwoProportions, PowerEffectInputMode::Proportions) => curvebook_stats::power::cohens_h(self.p1?, self.p2?).ok(),
            (PowerTestFamily::SimpleLinearRegression, PowerEffectInputMode::RegressionRSquared) => {
                let r2 = self.r_squared?;
                (r2.is_finite() && (0.0..1.0).contains(&r2)).then(|| r2 / (1.0 - r2)).filter(|v| v.is_finite())
            }
            (PowerTestFamily::SimpleLinearRegression, PowerEffectInputMode::RegressionSlope) => {
                let beta1 = self.beta1?;
                let sigma_x = self.sigma_x?;
                let sigma_eps = self.sigma_eps?;
                if beta1.is_finite() && sigma_x.is_finite() && sigma_eps.is_finite() && sigma_x > 0.0 && sigma_eps > 0.0 {
                    let ratio = (beta1 * sigma_x) / sigma_eps;
                    let f2 = ratio * ratio;
                    f2.is_finite().then_some(f2)
                } else {
                    None
                }
            }
            (PowerTestFamily::LogRankSurvival, PowerEffectInputMode::HazardRatio) => {
                self.survival_hazard_ratio.filter(|hr| hr.is_finite() && *hr > 0.0)
            }
            _ => self.standardized_effect.filter(|v| v.is_finite()),
        }
    }

    /// Build a [`PowerAnalysisRequest`] from the current wizard parameters.
    #[must_use]
    pub fn to_request(&self) -> PowerAnalysisRequest {
        let mut req = PowerAnalysisRequest::new(self.family)
            .with_target(self.solve_target)
            .with_tail(self.effective_tail_mode())
            .with_alpha(self.alpha)
            .with_allocation_ratio(self.allocation_ratio)
            .with_chi_square_df(self.chi_square_df)
            .with_two_proportions_mode(self.two_proportions_mode)
            .with_continuity_correction(self.continuity_correction)
            .with_correlation_method(self.correlation_method)
            .with_survival_method(self.survival_method);

        if let Some(events) = self.target_events {
            req = req.with_target_events(events);
        }
        if self.family == PowerTestFamily::LogRankSurvival {
            req = req.with_survival_event_probs(
                self.survival_event_prob_set.then_some(self.survival_event_prob).flatten(),
                self.survival_event_prob_group2,
            );
        }

        if self.solve_target != PowerSolveTarget::Power {
            req.target_power = Some(self.target_power);
        } else {
            req.target_power = None;
        }
        if matches!(self.solve_target, PowerSolveTarget::Power | PowerSolveTarget::DetectableEffect) {
            req.sample_size = Some(self.sample_size);
            if matches!(self.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival) {
                req.sample_size_group2 = self.sample_size_group2;
            }
        }
        if self.family == PowerTestFamily::OneWayAnova {
            let k = if self.effect_mode == PowerEffectInputMode::MeansAndSd { self.group_means.len().max(2) } else { self.anova_groups.max(2) };
            req.num_groups = Some(k);
        }
        req.effect = self.build_effect_spec();
        if self.retrodesign_enabled {
            let src = self.assumed_effect_source.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned);
            req.assumed_effect_source = src;
            if self.retrodesign_range_mode {
                req.assumed_true_effect = None;
                req.assumed_true_effect_range = self.assumed_true_effect_range;
            } else {
                req.assumed_true_effect = self.assumed_true_effect;
                req.assumed_true_effect_range = None;
            }
        }
        req
    }

    /// Build a persistent document [`curvebook_doc::PowerAnalysisSpec`] capturing all wizard parameters.
    #[must_use]
    pub fn to_doc_spec(&self, info_sheet_id: Option<SheetId>) -> curvebook_doc::PowerAnalysisSpec {
        let req = self.to_request();
        curvebook_doc::PowerAnalysisSpec {
            family: req.family,
            solve_target: req.solve_target,
            tail_mode: req.tail_mode,
            alpha: req.alpha,
            target_power: req.target_power,
            sample_size: req.sample_size,
            sample_size_group2: req.sample_size_group2,
            allocation_ratio: req.allocation_ratio,
            effect: req.effect,
            num_groups: req.num_groups,
            chi_square_df: req.chi_square_df,
            two_proportions_mode: req.two_proportions_mode,
            continuity_correction: req.continuity_correction,
            correlation_method: req.correlation_method,
            info_sheet_id,
            survival_method: req.survival_method,
            target_events: req.target_events,
            event_prob_group1: req.event_prob_group1,
            event_prob_group2: req.event_prob_group2,
            assumed_true_effect: req.assumed_true_effect,
            assumed_true_effect_range: req.assumed_true_effect_range,
            assumed_effect_source: req.assumed_effect_source,
        }
    }

    /// Populate wizard fields from an existing L1 [`curvebook_doc::PowerAnalysisSpec`] (`Cmd+T` re-entry).
    pub fn sync_from_doc_spec(&mut self, spec: &curvebook_doc::PowerAnalysisSpec) {
        self.clear_effect_inputs();
        self.stage = PowerWizardStage::ExperimentDesign;
        self.family = spec.family;
        self.solve_target = spec.solve_target;
        match spec.tail_mode {
            TailMode::TwoSided => self.two_tailed = true,
            TailMode::OneSided(OneSidedDirection::Greater) => {
                self.two_tailed = false;
                self.one_sided_greater = true;
            }
            TailMode::OneSided(OneSidedDirection::Less) => {
                self.two_tailed = false;
                self.one_sided_greater = false;
            }
        }
        self.alpha = spec.alpha;
        if let Some(tp) = spec.target_power {
            self.target_power = tp;
        }
        if let Some(n) = spec.sample_size {
            self.sample_size = n;
        }
        self.sample_size_group2 = spec.sample_size_group2;
        self.allocation_ratio = spec.allocation_ratio;
        self.chi_square_df = spec.chi_square_df;
        self.two_proportions_mode = spec.two_proportions_mode;
        self.continuity_correction = spec.continuity_correction;
        self.correlation_method = spec.correlation_method;
        self.survival_log_rank = spec.family == PowerTestFamily::LogRankSurvival;
        self.survival_method = spec.survival_method;
        self.target_events = spec.target_events;
        self.survival_event_prob_set =
            spec.event_prob_group1.is_some() || matches!(spec.effect, PowerEffectSpec::HazardRatio { event_prob_group1: Some(_), .. });
        self.survival_event_prob = spec.event_prob_group1;
        self.survival_event_prob_group2 = spec.event_prob_group2;
        if let Some(k) = spec.num_groups {
            self.anova_groups = k.max(2);
            self.group_means = vec![None; self.anova_groups];
        }
        if self.family == PowerTestFamily::LogRankSurvival {
            self.effect_mode = PowerEffectInputMode::HazardRatio;
        }
        match &spec.effect {
            PowerEffectSpec::Unspecified => {}
            PowerEffectSpec::Standardized(d) => {
                self.effect_mode = PowerEffectInputMode::Standardized;
                self.standardized_effect = Some(*d);
            }
            PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2, within_pair_correlation } => {
                self.effect_mode = PowerEffectInputMode::MeansAndSd;
                self.mean_diff = Some(*mean_diff);
                self.sd = Some(*sd);
                self.sd_group2 = *sd_group2;
                self.within_pair_correlation = *within_pair_correlation;
            }
            PowerEffectSpec::PairedDiff { mean_diff, sd_diff } => {
                self.effect_mode = PowerEffectInputMode::PairedDiffDirect;
                self.mean_diff = Some(*mean_diff);
                self.paired_sd_diff = Some(*sd_diff);
            }
            PowerEffectSpec::GroupMeansAndSd { means, within_sd } => {
                self.effect_mode = PowerEffectInputMode::MeansAndSd;
                if !means.is_empty() {
                    self.group_means = means.iter().copied().map(Some).collect();
                    self.anova_groups = spec.num_groups.unwrap_or(means.len()).max(2);
                }
                self.sd = Some(*within_sd);
            }
            PowerEffectSpec::TwoProportions { p1, p2 } => {
                self.effect_mode = PowerEffectInputMode::Proportions;
                self.p1 = Some(*p1);
                self.p2 = Some(*p2);
            }
            PowerEffectSpec::BaselineProportion { p1 } => {
                self.effect_mode = PowerEffectInputMode::Proportions;
                self.p1 = Some(*p1);
            }
            PowerEffectSpec::RSquared(r2) => {
                self.effect_mode = PowerEffectInputMode::RegressionRSquared;
                self.r_squared = Some(*r2);
            }
            PowerEffectSpec::RegressionSlope { beta1, sigma_x, sigma_eps } => {
                self.effect_mode = PowerEffectInputMode::RegressionSlope;
                self.beta1 = Some(*beta1);
                self.sigma_x = Some(*sigma_x);
                self.sigma_eps = Some(*sigma_eps);
            }
            PowerEffectSpec::HazardRatio { hazard_ratio, event_prob_group1, event_prob_group2 } => {
                self.effect_mode = PowerEffectInputMode::HazardRatio;
                self.survival_hazard_ratio = Some(*hazard_ratio);
                if let Some(p1) = event_prob_group1 {
                    self.survival_event_prob = Some(*p1);
                    self.survival_event_prob_set = true;
                }
                if let Some(p2) = event_prob_group2 {
                    self.survival_event_prob_group2 = Some(*p2);
                }
            }
        }
        self.retrodesign_enabled = spec.assumed_true_effect.is_some() || spec.assumed_true_effect_range.is_some();
        self.retrodesign_range_mode = spec.assumed_true_effect.is_none() && spec.assumed_true_effect_range.is_some();
        self.assumed_true_effect = spec.assumed_true_effect;
        self.assumed_true_effect_range = spec.assumed_true_effect_range;
        self.assumed_effect_source.clone_from(&spec.assumed_effect_source);
        self.created_sheets = None;
        self.clear_hover();
        let _ = self.recalculate();
    }

    fn build_effect_spec(&self) -> PowerEffectSpec {
        if self.solve_target == PowerSolveTarget::DetectableEffect {
            return match self.family {
                PowerTestFamily::TwoProportions if self.effect_mode == PowerEffectInputMode::Proportions => {
                    self.p1.map_or(PowerEffectSpec::Unspecified, |p1| PowerEffectSpec::BaselineProportion { p1 })
                }
                _ => PowerEffectSpec::Unspecified,
            };
        }

        match (self.family, self.effect_mode) {
            (PowerTestFamily::Correlation | PowerTestFamily::ChiSquare, _) | (_, PowerEffectInputMode::Standardized) => {
                self.standardized_effect.map_or(PowerEffectSpec::Unspecified, PowerEffectSpec::Standardized)
            }
            (PowerTestFamily::TwoSamplePairedT, PowerEffectInputMode::MeansAndSd) => match (self.mean_diff, self.sd, self.within_pair_correlation) {
                (Some(mean_diff), Some(sd), Some(r)) => {
                    PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2: self.sd_group2, within_pair_correlation: Some(r) }
                }
                _ => PowerEffectSpec::Unspecified,
            },
            (PowerTestFamily::TwoSamplePairedT, PowerEffectInputMode::PairedDiffDirect) => match (self.mean_diff, self.paired_sd_diff) {
                (Some(mean_diff), Some(sd_diff)) => PowerEffectSpec::PairedDiff { mean_diff, sd_diff },
                _ => PowerEffectSpec::Unspecified,
            },
            (PowerTestFamily::OneWayAnova, PowerEffectInputMode::MeansAndSd) => {
                let Some(within_sd) = self.sd else {
                    return PowerEffectSpec::Unspecified;
                };
                let means: Option<Vec<f64>> = self.group_means.iter().copied().collect();
                match means {
                    Some(means) if means.len() >= 2 => PowerEffectSpec::GroupMeansAndSd { means, within_sd },
                    _ => PowerEffectSpec::Unspecified,
                }
            }
            (_, PowerEffectInputMode::MeansAndSd) => match (self.mean_diff, self.sd) {
                (Some(mean_diff), Some(sd)) => {
                    PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2: self.sd_group2, within_pair_correlation: None }
                }
                _ => PowerEffectSpec::Unspecified,
            },
            (PowerTestFamily::TwoProportions, PowerEffectInputMode::Proportions) => match (self.p1, self.p2) {
                (Some(p1), Some(p2)) => PowerEffectSpec::TwoProportions { p1, p2 },
                _ => PowerEffectSpec::Unspecified,
            },
            (PowerTestFamily::SimpleLinearRegression, PowerEffectInputMode::RegressionRSquared) => {
                self.r_squared.map_or(PowerEffectSpec::Unspecified, PowerEffectSpec::RSquared)
            }
            (PowerTestFamily::SimpleLinearRegression, PowerEffectInputMode::RegressionSlope) => match (self.beta1, self.sigma_x, self.sigma_eps) {
                (Some(beta1), Some(sigma_x), Some(sigma_eps)) => PowerEffectSpec::RegressionSlope { beta1, sigma_x, sigma_eps },
                _ => PowerEffectSpec::Unspecified,
            },
            (PowerTestFamily::LogRankSurvival, PowerEffectInputMode::HazardRatio) => match self.survival_hazard_ratio {
                Some(hazard_ratio) => PowerEffectSpec::HazardRatio {
                    hazard_ratio,
                    event_prob_group1: self.survival_event_prob_set.then_some(self.survival_event_prob).flatten(),
                    event_prob_group2: self.survival_event_prob_group2,
                },
                None => PowerEffectSpec::Unspecified,
            },
            _ => self.standardized_effect.map_or(PowerEffectSpec::Unspecified, PowerEffectSpec::Standardized),
        }
    }

    /// Recompute the power/sample-size/MDE result only when inputs differ from the last solved request.
    pub fn recalculate_if_needed(&mut self) -> Result<&PowerAnalysisResult, String> {
        let req = self.to_request();
        if let Some(prompt) = self.awaiting_effect_prompt() {
            self.last_solved_request.0 = Some(req);
            self.validation_error = None;
            self.result = None;
            self.clear_hover();
            return Err(String::from(prompt));
        }
        let needs_recalc = self.last_solved_request.0.as_ref() != Some(&req) || (self.result.is_none() && self.validation_error.is_none());
        if needs_recalc {
            return self.recalculate_with_request(req);
        }
        match self.result.as_deref() {
            Some(stored) => Ok(stored),
            None => Err(self.validation_error.clone().unwrap_or_default()),
        }
    }

    /// Recompute the power/sample-size/MDE result, updating `result` or `validation_error` live.
    pub fn recalculate(&mut self) -> Result<&PowerAnalysisResult, String> {
        let req = self.to_request();
        self.recalculate_with_request(req)
    }

    fn recalculate_with_request(&mut self, req: PowerAnalysisRequest) -> Result<&PowerAnalysisResult, String> {
        if let Some(prompt) = self.awaiting_effect_prompt() {
            self.last_solved_request.0 = Some(req);
            self.validation_error = None;
            self.result = None;
            self.clear_hover();
            return Err(String::from(prompt));
        }
        let solved = solve_power(&req);
        self.last_solved_request.0 = Some(req);
        match solved {
            Ok(res) => {
                self.validation_error = None;
                let hover_frac = self.hover_fraction_x;
                self.result = Some(Arc::new(res));
                if let Some(frac) = hover_frac {
                    self.hover_at_fraction(frac);
                } else {
                    self.clear_hover();
                }
                match self.result.as_deref() {
                    Some(stored) => Ok(stored),
                    None => Err(String::from("power result missing after calculation")),
                }
            }
            Err(err) => {
                let msg = err.to_string();
                self.validation_error = Some(msg.clone());
                self.result = None;
                self.clear_hover();
                Err(msg)
            }
        }
    }

    /// Validate whether the wizard can advance from `self.stage` toward `Results`.
    pub fn can_advance(&self) -> Result<(), String> {
        self.can_advance_from(self.stage)
    }

    fn can_advance_from(&self, stage: PowerWizardStage) -> Result<(), String> {
        if !self.alpha.is_finite() || !(0.0..1.0).contains(&self.alpha) || self.alpha <= 0.0 {
            return Err(String::from("Significance alpha must lie in (0, 1)."));
        }
        if self.solve_target != PowerSolveTarget::Power
            && (!self.target_power.is_finite() || self.target_power <= self.alpha || self.target_power >= 1.0)
        {
            return Err(String::from("Target power (1 - beta) must exceed alpha and be strictly less than 1.0."));
        }
        if stage == PowerWizardStage::EffectSize {
            if let Some(prompt) = self.awaiting_effect_prompt() {
                return Err(String::from(prompt));
            }
            if self.solve_target != PowerSolveTarget::DetectableEffect
                && self.derived_standardized_effect().is_none_or(|v| !v.is_finite() || v == 0.0)
            {
                return Err(String::from("Enter a non-zero finite effect size or raw group parameters."));
            }
        }
        if matches!(stage, PowerWizardStage::SignificanceAndSolve | PowerWizardStage::Results) {
            if let Some(prompt) = self.awaiting_effect_prompt() {
                return Err(String::from(prompt));
            }
            if let Some(ref err) = self.validation_error {
                return Err(err.clone());
            }
        }
        Ok(())
    }

    /// Validate whether the wizard can step directly from `self.stage` to `target`.
    pub fn can_step_to(&self, target: PowerWizardStage) -> Result<(), String> {
        if target.index() <= self.stage.index() {
            return Ok(());
        }
        let mut idx = self.stage.index();
        while idx < target.index() {
            if let Some(stage) = PowerWizardStage::from_index(idx) {
                self.can_advance_from(stage)?;
            }
            idx += 1;
        }
        Ok(())
    }

    /// Advance to the next stage if validation succeeds (running `recalculate` entering Stage 4).
    pub fn advance(&mut self) -> Result<PowerWizardStage, String> {
        self.can_advance()?;
        let next = self.stage.next().ok_or_else(|| String::from("Already on the final Power Wizard stage."))?;
        if matches!(next, PowerWizardStage::SignificanceAndSolve | PowerWizardStage::Results) {
            self.recalculate()?;
        }
        self.stage = next;
        Ok(next)
    }

    /// Step back to the previous stage.
    pub fn go_back(&mut self) -> Result<PowerWizardStage, String> {
        let prev = self.stage.prev().ok_or_else(|| String::from("Already on the first Power Wizard stage."))?;
        self.stage = prev;
        Ok(prev)
    }

    /// Move sequentially between wizard stages (`advance` validates each intermediate stage).
    pub fn step_to_stage(&mut self, target: PowerWizardStage) -> Result<(), String> {
        while self.stage.index() < target.index() {
            let _ = self.advance()?;
        }
        while self.stage.index() > target.index() {
            let _ = self.go_back()?;
        }
        Ok(())
    }

    /// Clear any Stage 4 curve hover readout.
    pub fn clear_hover(&mut self) {
        self.hover_n = None;
        self.hover_power = None;
        self.hover_fraction_x = None;
    }

    /// Update the Stage 4 interactive power-curve hover readout from normalized plot X in `[0.0, 1.0]`.
    pub fn hover_at_fraction(&mut self, fraction_x: f64) -> Option<(f64, f64)> {
        let curve = &self.result.as_ref()?.power_curve;
        if curve.is_empty() {
            return None;
        }
        let f = fraction_x.clamp_or_lo(0.0, 1.0);
        let n_min = curve.first().map_or(2.0, |p| p.n);
        let n_max = curve.last().map_or(n_min, |p| p.n);
        let target_n = n_min + f * (n_max - n_min);
        self.hover_fraction_x = Some(f);
        self.hover_at_n(target_n)
    }

    /// Interpolate/evaluate `(hover_n, hover_power)` on the Stage 4 curve at sample size `n`.
    pub fn hover_at_n(&mut self, n: f64) -> Option<(f64, f64)> {
        let curve = &self.result.as_ref()?.power_curve;
        if curve.is_empty() || !n.is_finite() {
            return None;
        }
        let clamped_n = n.clamp_or_lo(curve.first().map_or(n, |p| p.n), curve.last().map_or(n, |p| p.n));
        let power = interpolate_curve_power(curve, clamped_n)?;
        self.hover_n = Some(clamped_n);
        self.hover_power = Some(power);
        Some((clamped_n, power))
    }
}

fn interpolate_curve_power(curve: &[PowerCurvePoint], target_n: f64) -> Option<f64> {
    let first = curve.first()?;
    if target_n <= first.n {
        return Some(first.power);
    }
    for pair in curve.windows(2) {
        let [a, b] = pair else {
            continue;
        };
        if target_n >= a.n && target_n <= b.n {
            let span = (b.n - a.n).abs();
            if span < 1e-12 {
                return Some(a.power);
            }
            let t = (target_n - a.n) / (b.n - a.n);
            return Some((a.power + t * (b.power - a.power)).clamp_or_lo(0.0, 1.0));
        }
    }
    curve.last().map(|p| p.power)
}

#[cfg(test)]
#[path = "power_wizard_tests.rs"]
mod tests;

//! Conversion between the Power Wizard state and the persisted [`PowerAnalysisSpec`].
//!
//! The engine request is always derived from the spec, so the live result in the dialog and the
//! saved analysis cannot use different numbers.

use curvebook_doc::{PowerAnalysisSpec, SheetId};
use curvebook_math::SafeClamp;
use curvebook_stats::power::{
    OneSidedDirection, PowerAnalysisRequest, PowerEffectSpec, PowerSolveTarget, PowerTestFamily, TailMode, power_request_from_doc_spec,
};

use super::{MAX_ANOVA_GROUPS, PowerEffectInputMode, PowerWizardStage, PowerWizardState};

/// A saved spec next to the spec the wizard builds from it before any edit.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LoadedSpec {
    spec: PowerAnalysisSpec,
    built: PowerAnalysisSpec,
}

/// Inputs behind a derived group 2 event probability; it is dropped once any of them changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ArmTwoBasis {
    solve_target: PowerSolveTarget,
    hazard_ratio: Option<f64>,
    event_prob: Option<f64>,
}

/// Whether `p2` is the value that earlier versions derived from the hazard ratio and stored as if entered.
fn is_derived_arm_two(hazard_ratio: f64, p1: f64, p2: f64) -> bool {
    let from = |hr: f64, p1: f64| 1.0 - (1.0 - p1).powf(hr);
    let limited = from(hazard_ratio.clamp_or_lo(0.10, 5.0), p1.clamp_or_lo(0.05, 0.95)).clamp_or_lo(0.01, 0.99);
    (p2 - from(hazard_ratio, p1)).abs() < 1e-9 || (p2 - limited).abs() < 1e-9
}

impl PowerWizardState {
    /// Build a [`PowerAnalysisRequest`] from the current wizard parameters.
    #[must_use]
    pub fn to_request(&self) -> PowerAnalysisRequest {
        power_request_from_doc_spec(&self.to_doc_spec(None))
    }

    /// Build the persistent [`PowerAnalysisSpec`]; fields not edited since loading keep their saved value.
    #[must_use]
    pub fn to_doc_spec(&self, info_sheet_id: Option<SheetId>) -> PowerAnalysisSpec {
        let mut spec = self.keep_unedited_fields(self.build_doc_spec());
        spec.info_sheet_id = info_sheet_id;
        spec
    }

    /// Stop treating the current state as an edit of a saved spec.
    pub fn forget_loaded_spec(&mut self) {
        self.loaded = None;
        self.ui_memory.standalone_open_seq = self.ui_memory.standalone_open_seq.wrapping_add(1);
    }

    fn keep_unedited_fields(&self, built: PowerAnalysisSpec) -> PowerAnalysisSpec {
        let Some(loaded) = self.loaded.as_deref().filter(|l| l.spec.family == built.family && l.spec.solve_target == built.solve_target) else {
            return built;
        };
        let mut out = loaded.spec.clone();
        // Fields in one group describe one choice, so an edit replaces the whole group.
        macro_rules! take_edited {
            ($([$($field:ident),+]),+ $(,)?) => {
                $(if $(built.$field != loaded.built.$field)||+ {
                    $(out.$field = built.$field;)+
                })+
            };
        }
        take_edited!(
            [effect, event_prob_group1, event_prob_group2, num_groups],
            [sample_size, sample_size_group2, allocation_ratio, target_events],
            [assumed_true_effect, assumed_true_effect_range, assumed_effect_source],
            [tail_mode],
            [alpha],
            [target_power],
            [chi_square_df],
            [two_proportions_mode],
            [continuity_correction],
            [correlation_method],
            [survival_method],
        );
        out
    }

    fn build_doc_spec(&self) -> PowerAnalysisSpec {
        let log_rank = self.family == PowerTestFamily::LogRankSurvival;
        let fixed_size = self.solve_target != PowerSolveTarget::SampleSize;
        let target_events = self.target_events.filter(|_| log_rank && fixed_size);
        let fixed_n = fixed_size && target_events.is_none();
        let two_arms =
            matches!(self.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival);
        let (event_prob_group1, event_prob_group2) = if log_rank { self.event_probs() } else { (None, None) };
        let single_assumption = self.retrodesign_enabled && !self.retrodesign_range_mode;
        let range_assumption = self.retrodesign_enabled && self.retrodesign_range_mode;
        PowerAnalysisSpec {
            family: self.family,
            solve_target: self.solve_target,
            tail_mode: self.effective_tail_mode(),
            alpha: self.alpha,
            target_power: (self.solve_target != PowerSolveTarget::Power).then_some(self.target_power),
            sample_size: fixed_n.then_some(self.sample_size),
            sample_size_group2: self.sample_size_group2.filter(|_| fixed_n && two_arms),
            allocation_ratio: self.allocation_ratio,
            effect: self.build_effect_spec(),
            num_groups: (self.family == PowerTestFamily::OneWayAnova).then(|| {
                let from_means = self.effect_mode == PowerEffectInputMode::MeansAndSd;
                if from_means { self.group_means.len().max(2) } else { self.anova_groups.max(2) }
            }),
            chi_square_df: self.chi_square_df,
            two_proportions_mode: self.two_proportions_mode,
            continuity_correction: self.continuity_correction,
            correlation_method: self.correlation_method,
            info_sheet_id: None,
            survival_method: self.survival_method,
            target_events,
            event_prob_group1,
            event_prob_group2,
            assumed_true_effect: self.assumed_true_effect.filter(|_| single_assumption),
            assumed_true_effect_range: self.assumed_true_effect_range.filter(|_| range_assumption),
            assumed_effect_source: self
                .assumed_effect_source
                .as_deref()
                .map(str::trim)
                .filter(|s| self.retrodesign_enabled && !s.is_empty())
                .map(ToOwned::to_owned),
        }
    }

    /// Event probabilities used by the calculation; a blank group 2 is derived by the engine.
    fn event_probs(&self) -> (Option<f64>, Option<f64>) {
        if self.survival_event_prob_set { (self.survival_event_prob, self.effective_event_prob_group2()) } else { (None, None) }
    }

    /// Group 2 event probability, unless it was derived from inputs that have changed since.
    pub(super) fn effective_event_prob_group2(&self) -> Option<f64> {
        self.survival_event_prob_group2.filter(|_| self.arm_two_basis.is_none_or(|basis| basis == self.current_arm_two_basis()))
    }

    fn current_arm_two_basis(&self) -> ArmTwoBasis {
        ArmTwoBasis { solve_target: self.solve_target, hazard_ratio: self.effective_hazard_ratio(), event_prob: self.survival_event_prob }
    }

    /// Populate wizard fields from an existing [`PowerAnalysisSpec`] (`Cmd+T` re-entry).
    pub fn sync_from_doc_spec(&mut self, spec: &PowerAnalysisSpec) {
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
        self.survival_event_prob = spec.event_prob_group1;
        self.survival_event_prob_group2 = spec.event_prob_group2;
        if let Some(k) = spec.num_groups {
            self.anova_groups = k.max(2);
            self.group_means = vec![None; k.clamp_or_lo(2, MAX_ANOVA_GROUPS)];
        }
        if self.survival_log_rank {
            self.effect_mode = PowerEffectInputMode::HazardRatio;
        }
        self.load_effect(spec);
        self.ui_memory.last_pilot_mode = (self.effect_mode != PowerEffectInputMode::Standardized).then_some((self.family, self.effect_mode));
        self.survival_event_prob_set = self.survival_event_prob.is_some() || self.survival_event_prob_group2.is_some();
        if let (Some(hr), Some(p1), Some(p2)) = (self.effective_hazard_ratio(), self.survival_event_prob, self.survival_event_prob_group2)
            && self.survival_log_rank
            && is_derived_arm_two(hr, p1, p2)
        {
            self.arm_two_basis = Some(self.current_arm_two_basis());
        }
        self.retrodesign_enabled = spec.assumed_true_effect.is_some() || spec.assumed_true_effect_range.is_some();
        self.retrodesign_range_mode = spec.assumed_true_effect.is_none() && spec.assumed_true_effect_range.is_some();
        self.assumed_true_effect = spec.assumed_true_effect;
        self.assumed_true_effect_range = spec.assumed_true_effect_range;
        self.assumed_effect_source.clone_from(&spec.assumed_effect_source);
        self.created_sheets = None;
        self.loaded = Some(Box::new(LoadedSpec { spec: spec.clone(), built: self.build_doc_spec() }));
        self.clear_hover();
        let _ = self.recalculate();
    }

    fn load_effect(&mut self, spec: &PowerAnalysisSpec) {
        // See `build_detectable_effect_scale`: zero there means that no difference was entered.
        let entered = |v: f64| (spec.solve_target != PowerSolveTarget::DetectableEffect || v != 0.0).then_some(v);
        match &spec.effect {
            PowerEffectSpec::Unspecified => {}
            PowerEffectSpec::Standardized(d) => {
                self.effect_mode = PowerEffectInputMode::Standardized;
                self.standardized_effect = Some(*d);
                if self.survival_log_rank {
                    self.survival_hazard_ratio = Some(*d);
                }
            }
            PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2, within_pair_correlation } => {
                self.effect_mode = PowerEffectInputMode::MeansAndSd;
                self.mean_diff = entered(*mean_diff);
                self.sd = Some(*sd);
                self.sd_group2 = *sd_group2;
                // A paired plan saved without a correlation is calculated with r = 0, so show that.
                self.within_pair_correlation = within_pair_correlation.or((spec.family == PowerTestFamily::TwoSamplePairedT).then_some(0.0));
            }
            PowerEffectSpec::PairedDiff { mean_diff, sd_diff } => {
                self.effect_mode = PowerEffectInputMode::PairedDiffDirect;
                self.mean_diff = entered(*mean_diff);
                self.paired_sd_diff = Some(*sd_diff);
            }
            PowerEffectSpec::GroupMeansAndSd { means, within_sd } => {
                self.effect_mode = PowerEffectInputMode::MeansAndSd;
                self.sd = Some(*within_sd);
                match (spec.family, means.as_slice()) {
                    (PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::OneSampleT, [m1, m2]) => self.mean_diff = Some(m1 - m2),
                    (PowerTestFamily::OneSampleT, [mu]) => self.mean_diff = Some(*mu),
                    (_, []) => {}
                    _ => {
                        self.group_means = means.iter().copied().map(Some).collect();
                        self.anova_groups = spec.num_groups.unwrap_or(means.len()).max(2);
                    }
                }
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
                self.beta1 = entered(*beta1);
                self.sigma_x = Some(*sigma_x);
                self.sigma_eps = Some(*sigma_eps);
            }
            PowerEffectSpec::HazardRatio { hazard_ratio, event_prob_group1, event_prob_group2 } => {
                self.effect_mode = PowerEffectInputMode::HazardRatio;
                self.set_hazard_ratio(Some(*hazard_ratio));
                self.survival_event_prob = event_prob_group1.or(self.survival_event_prob);
                self.survival_event_prob_group2 = event_prob_group2.or(self.survival_event_prob_group2);
            }
        }
    }

    /// Scale of the raw data for a detectable-effect plan, so that the answer is also given in raw units.
    ///
    /// The expected difference or slope is not an input here; zero stands for "not entered".
    fn build_detectable_effect_scale(&self) -> PowerEffectSpec {
        if self.family == PowerTestFamily::TwoProportions {
            return self.p1.map_or(PowerEffectSpec::Unspecified, |p1| PowerEffectSpec::BaselineProportion { p1 });
        }
        let mean_diff = self.mean_diff.unwrap_or(0.0);
        let scale = match (self.family, self.effect_mode) {
            (PowerTestFamily::TwoSampleUnpairedT, PowerEffectInputMode::MeansAndSd) => {
                self.sd.map(|sd| PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2: self.sd_group2, within_pair_correlation: None })
            }
            (PowerTestFamily::OneSampleT, PowerEffectInputMode::MeansAndSd) => {
                self.sd.map(|sd| PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2: None, within_pair_correlation: None })
            }
            (PowerTestFamily::TwoSamplePairedT, PowerEffectInputMode::MeansAndSd) => self
                .sd
                .zip(self.within_pair_correlation)
                .map(|(sd, r)| PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2: self.sd_group2, within_pair_correlation: Some(r) }),
            (PowerTestFamily::TwoSamplePairedT, PowerEffectInputMode::PairedDiffDirect) => {
                self.paired_sd_diff.map(|sd_diff| PowerEffectSpec::PairedDiff { mean_diff, sd_diff })
            }
            (PowerTestFamily::OneWayAnova, PowerEffectInputMode::MeansAndSd) => self.group_means_effect(),
            (PowerTestFamily::SimpleLinearRegression, PowerEffectInputMode::RegressionSlope) => self
                .sigma_x
                .zip(self.sigma_eps)
                .map(|(sigma_x, sigma_eps)| PowerEffectSpec::RegressionSlope { beta1: self.beta1.unwrap_or(0.0), sigma_x, sigma_eps }),
            _ => None,
        };
        scale.unwrap_or(PowerEffectSpec::Unspecified)
    }

    fn group_means_effect(&self) -> Option<PowerEffectSpec> {
        let within_sd = self.sd?;
        let means: Vec<f64> = self.group_means.iter().copied().collect::<Option<_>>()?;
        (means.len() >= 2).then_some(PowerEffectSpec::GroupMeansAndSd { means, within_sd })
    }

    pub(super) fn build_effect_spec(&self) -> PowerEffectSpec {
        if self.solve_target == PowerSolveTarget::DetectableEffect {
            return self.build_detectable_effect_scale();
        }
        let effect = match (self.family, self.effect_mode) {
            (PowerTestFamily::TwoSamplePairedT, PowerEffectInputMode::MeansAndSd) => match (self.mean_diff, self.sd, self.within_pair_correlation) {
                (Some(mean_diff), Some(sd), Some(r)) => {
                    Some(PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2: self.sd_group2, within_pair_correlation: Some(r) })
                }
                _ => None,
            },
            (PowerTestFamily::TwoSamplePairedT, PowerEffectInputMode::PairedDiffDirect) => {
                self.mean_diff.zip(self.paired_sd_diff).map(|(mean_diff, sd_diff)| PowerEffectSpec::PairedDiff { mean_diff, sd_diff })
            }
            (PowerTestFamily::OneWayAnova, PowerEffectInputMode::MeansAndSd) => self.group_means_effect(),
            (PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::OneSampleT, PowerEffectInputMode::MeansAndSd) => {
                let sd_group2 = self.sd_group2.filter(|_| self.family == PowerTestFamily::TwoSampleUnpairedT);
                self.mean_diff.zip(self.sd).map(|(mean_diff, sd)| PowerEffectSpec::MeanDiffAndSd {
                    mean_diff,
                    sd,
                    sd_group2,
                    within_pair_correlation: None,
                })
            }
            (PowerTestFamily::TwoProportions, PowerEffectInputMode::Proportions) => {
                self.p1.zip(self.p2).map(|(p1, p2)| PowerEffectSpec::TwoProportions { p1, p2 })
            }
            (PowerTestFamily::SimpleLinearRegression, PowerEffectInputMode::RegressionRSquared) => self.r_squared.map(PowerEffectSpec::RSquared),
            (PowerTestFamily::SimpleLinearRegression, PowerEffectInputMode::RegressionSlope) => match (self.beta1, self.sigma_x, self.sigma_eps) {
                (Some(beta1), Some(sigma_x), Some(sigma_eps)) => Some(PowerEffectSpec::RegressionSlope { beta1, sigma_x, sigma_eps }),
                _ => None,
            },
            (PowerTestFamily::LogRankSurvival, PowerEffectInputMode::HazardRatio) => self.survival_hazard_ratio.map(|hazard_ratio| {
                let (event_prob_group1, event_prob_group2) = self.event_probs();
                PowerEffectSpec::HazardRatio { hazard_ratio, event_prob_group1, event_prob_group2 }
            }),
            _ => self.standardized_effect.map(PowerEffectSpec::Standardized),
        };
        effect.unwrap_or(PowerEffectSpec::Unspecified)
    }
}

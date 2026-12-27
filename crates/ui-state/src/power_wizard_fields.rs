//! Numeric effect inputs of the Power Wizard: one table for what each field accepts, stores, and steps to.
//!
//! Every way of entering a value (typing, step buttons, automation) goes through [`PowerWizardState::set_field`]
//! and [`PowerWizardState::step_field`]. A typed value outside [`PowerField::domain`] is refused, never changed.

use curvebook_math::SafeClamp;
use curvebook_stats::power::{PowerSolveTarget, PowerTestFamily};

use super::{PowerEffectInputMode, PowerWizardState};

/// One numeric input of the effect-size stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PowerField {
    StandardizedEffect,
    MeanDiff,
    Sd,
    SdGroup2,
    PairedSdDiff,
    Correlation,
    /// Zero-based position of the ANOVA group.
    GroupMean(usize),
    P1,
    P2,
    RSquared,
    Slope,
    SigmaX,
    SigmaEps,
    HazardRatio,
    EventProb,
    EventProbGroup2,
    TargetEvents,
}

/// Values a field accepts; the engine accepts exactly the same ones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PowerFieldDomain {
    AnyFinite,
    NonNegative,
    Positive,
    /// `lo < value < hi`.
    Open(f64, f64),
    /// `lo <= value < hi`.
    ClosedOpen(f64, f64),
    /// `lo < value <= hi`.
    OpenClosed(f64, f64),
    /// `lo <= value <= hi`.
    Closed(f64, f64),
}

impl PowerFieldDomain {
    /// Whether `value` is finite and inside the domain.
    #[must_use]
    pub fn contains(self, value: f64) -> bool {
        value.is_finite()
            && match self {
                Self::AnyFinite => true,
                Self::NonNegative => value >= 0.0,
                Self::Positive => value > 0.0,
                Self::Open(lo, hi) => value > lo && value < hi,
                Self::ClosedOpen(lo, hi) => value >= lo && value < hi,
                Self::OpenClosed(lo, hi) => value > lo && value <= hi,
                Self::Closed(lo, hi) => value >= lo && value <= hi,
            }
    }
}

const NAMED_FIELDS: [(&str, PowerField); 16] = [
    ("std", PowerField::StandardizedEffect),
    ("mean_diff", PowerField::MeanDiff),
    ("sd", PowerField::Sd),
    ("sd2", PowerField::SdGroup2),
    ("paired_sd", PowerField::PairedSdDiff),
    ("corr", PowerField::Correlation),
    ("p1", PowerField::P1),
    ("p2", PowerField::P2),
    ("r2", PowerField::RSquared),
    ("beta1", PowerField::Slope),
    ("sigma_x", PowerField::SigmaX),
    ("sigma_eps", PowerField::SigmaEps),
    ("hr", PowerField::HazardRatio),
    ("evprob", PowerField::EventProb),
    ("evprob2", PowerField::EventProbGroup2),
    ("events", PowerField::TargetEvents),
];

impl PowerField {
    /// Widget-id prefix of the field's row, for example `power.pilot.sd`.
    #[must_use]
    pub fn widget_prefix(self) -> String {
        if let Self::GroupMean(idx) = self {
            return format!("power.pilot.group_{idx}");
        }
        let name = NAMED_FIELDS.iter().find(|(_, field)| *field == self).map_or("", |(name, _)| *name);
        format!("power.pilot.{name}")
    }

    /// Field whose row uses `prefix` as its widget-id prefix.
    #[must_use]
    pub fn from_widget_prefix(prefix: &str) -> Option<Self> {
        let name = prefix.strip_prefix("power.pilot.")?;
        if let Some(idx) = name.strip_prefix("group_") {
            return idx.parse().ok().map(Self::GroupMean);
        }
        NAMED_FIELDS.iter().find(|(known, _)| *known == name).map(|(_, field)| *field)
    }

    /// Values accepted for this field in the plan described by `pw`.
    #[must_use]
    pub fn domain(self, pw: &PowerWizardState) -> PowerFieldDomain {
        match self {
            Self::StandardizedEffect => match pw.family {
                PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT => PowerFieldDomain::AnyFinite,
                PowerTestFamily::OneWayAnova | PowerTestFamily::ChiSquare | PowerTestFamily::SimpleLinearRegression => PowerFieldDomain::NonNegative,
                PowerTestFamily::TwoProportions => PowerFieldDomain::Closed(-std::f64::consts::PI, std::f64::consts::PI),
                PowerTestFamily::Correlation => PowerFieldDomain::Open(-1.0, 1.0),
                PowerTestFamily::LogRankSurvival => PowerFieldDomain::Positive,
            },
            Self::MeanDiff | Self::GroupMean(_) | Self::Slope => PowerFieldDomain::AnyFinite,
            Self::Sd | Self::SdGroup2 | Self::PairedSdDiff | Self::SigmaX | Self::SigmaEps | Self::HazardRatio | Self::TargetEvents => {
                PowerFieldDomain::Positive
            }
            Self::Correlation => PowerFieldDomain::ClosedOpen(-1.0, 1.0),
            Self::P1 if pw.solve_target == PowerSolveTarget::DetectableEffect => PowerFieldDomain::Open(0.0, 1.0),
            Self::P1 | Self::P2 => PowerFieldDomain::Closed(0.0, 1.0),
            Self::RSquared => PowerFieldDomain::ClosedOpen(0.0, 1.0),
            Self::EventProb | Self::EventProbGroup2 => PowerFieldDomain::OpenClosed(0.0, 1.0),
        }
    }
}

/// Remove binary rounding dust such as `0.15000000000000002` from a stepped or multiplied value.
#[must_use]
pub fn without_rounding_dust(value: f64) -> f64 {
    format!("{value:.11e}").parse().unwrap_or(value)
}

/// Value after one press of a step button, starting from `current` (or `start` for a blank field).
///
/// `lo..=hi` limits only where the buttons lead. A value already outside it stays put rather than
/// jumping against the pressed direction.
#[must_use]
pub fn step_within(current: Option<f64>, start: f64, delta: f64, lo: f64, hi: f64) -> f64 {
    let next = without_rounding_dust(current.unwrap_or(start) + delta).clamp_or_lo(lo, hi);
    match current {
        Some(from) if (delta > 0.0 && next < from) || (delta < 0.0 && next > from) => from,
        _ => next,
    }
}

impl PowerWizardState {
    /// Current value of `field`, exactly as the calculation uses it.
    #[must_use]
    pub fn field_value(&self, field: PowerField) -> Option<f64> {
        match field {
            PowerField::StandardizedEffect => self.standardized_effect,
            PowerField::MeanDiff => self.mean_diff,
            PowerField::Sd => self.sd,
            PowerField::SdGroup2 => self.sd_group2,
            PowerField::PairedSdDiff => self.paired_sd_diff,
            PowerField::Correlation => self.within_pair_correlation,
            PowerField::GroupMean(idx) => self.group_means.get(idx).copied().flatten(),
            PowerField::P1 => self.p1,
            PowerField::P2 => self.p2,
            PowerField::RSquared => self.r_squared,
            PowerField::Slope => self.beta1,
            PowerField::SigmaX => self.sigma_x,
            PowerField::SigmaEps => self.sigma_eps,
            PowerField::HazardRatio => self.survival_hazard_ratio,
            PowerField::EventProb => self.survival_event_prob.filter(|_| self.survival_event_prob_set),
            PowerField::EventProbGroup2 => self.effective_event_prob_group2().filter(|_| self.survival_event_prob_set),
            PowerField::TargetEvents => self.target_events,
        }
    }

    /// Store `value` in `field` unchanged; a value outside the field's domain leaves the field blank.
    ///
    /// Returns whether the value was accepted.
    pub fn set_field(&mut self, field: PowerField, value: Option<f64>) -> bool {
        let accepted = value.is_none_or(|v| field.domain(self).contains(v));
        let value = value.filter(|_| accepted);
        match field {
            PowerField::StandardizedEffect if self.family == PowerTestFamily::LogRankSurvival => self.set_hazard_ratio(value),
            PowerField::StandardizedEffect => self.standardized_effect = value,
            PowerField::MeanDiff => {
                self.mean_diff = value;
                if let (Some(m1), Some(md)) = (self.pilot_mean1, value) {
                    self.pilot_mean2 = Some(m1 + md);
                }
            }
            PowerField::Sd => self.sd = value,
            PowerField::SdGroup2 => self.sd_group2 = value,
            PowerField::PairedSdDiff => self.paired_sd_diff = value,
            PowerField::Correlation => self.within_pair_correlation = value,
            PowerField::GroupMean(idx) => {
                self.fit_group_means();
                if let Some(slot) = self.group_means.get_mut(idx) {
                    *slot = value;
                }
                self.effect_mode = PowerEffectInputMode::MeansAndSd;
            }
            PowerField::P1 => self.p1 = value,
            PowerField::P2 => self.p2 = value,
            PowerField::RSquared => self.r_squared = value,
            PowerField::Slope => self.beta1 = value,
            PowerField::SigmaX => self.sigma_x = value,
            PowerField::SigmaEps => self.sigma_eps = value,
            PowerField::HazardRatio => {
                self.survival_hazard_ratio = value;
                self.sync_hazard_ratio_effect();
            }
            PowerField::EventProb => {
                self.survival_event_prob = value;
                self.survival_event_prob_set |= value.is_some();
            }
            PowerField::EventProbGroup2 => {
                self.survival_event_prob_group2 = value;
                self.arm_two_basis = None;
                self.survival_event_prob_set |= value.is_some();
            }
            PowerField::TargetEvents => self.target_events = value,
        }
        if matches!(field, PowerField::Slope | PowerField::SigmaX | PowerField::SigmaEps) {
            self.effect_mode = PowerEffectInputMode::RegressionSlope;
        }
        let raw_scale_input = !matches!(
            field,
            PowerField::StandardizedEffect
                | PowerField::P1
                | PowerField::P2
                | PowerField::HazardRatio
                | PowerField::EventProb
                | PowerField::EventProbGroup2
                | PowerField::TargetEvents
        );
        if raw_scale_input && self.effect_mode != PowerEffectInputMode::Standardized {
            self.standardized_effect = self.derived_standardized_effect();
        }
        accepted
    }

    /// Apply one press of a step button (`direction` is `1` or `-1`).
    pub fn step_field(&mut self, field: PowerField, direction: i32) {
        let direction = f64::from(direction.signum());
        let current = self.field_value(field);
        let magnitude = |step: f64, lo: f64, hi: f64| step_within(current, 0.0, direction * step, lo, hi);
        // Signed fields keep their sign; a one-sided test fixes it.
        let signed = |step: f64, lo: f64, hi: f64| {
            let negative =
                if self.two_tailed || !self.family.supports_one_sided() { current.is_some_and(|v| v < 0.0) } else { !self.one_sided_greater };
            if negative { magnitude(step, -hi, -lo) } else { magnitude(step, lo, hi) }
        };
        let hazard_ratio = || step_within(current, 1.0, direction * 0.05, 0.10, 5.0);
        let next = match field {
            PowerField::StandardizedEffect => match self.family {
                PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT => signed(0.05, 0.05, 5.0),
                PowerTestFamily::TwoProportions => signed(0.05, 0.05, 3.0),
                PowerTestFamily::Correlation => signed(0.05, 0.05, 0.95),
                PowerTestFamily::SimpleLinearRegression => magnitude(0.05, 0.01, 5.0),
                PowerTestFamily::OneWayAnova | PowerTestFamily::ChiSquare => magnitude(0.05, 0.05, 5.0),
                PowerTestFamily::LogRankSurvival => hazard_ratio(),
            },
            PowerField::HazardRatio => hazard_ratio(),
            PowerField::MeanDiff => signed(0.5, 0.05, f64::MAX),
            PowerField::Slope => signed(0.2, 0.05, f64::MAX),
            PowerField::GroupMean(_) => magnitude(0.5, f64::MIN, f64::MAX),
            PowerField::Sd | PowerField::SdGroup2 | PowerField::PairedSdDiff => magnitude(0.5, 0.05, f64::MAX),
            PowerField::SigmaX | PowerField::SigmaEps => magnitude(0.25, 0.05, f64::MAX),
            PowerField::Correlation => magnitude(0.05, -0.90, 0.95),
            PowerField::P1 | PowerField::P2 => magnitude(0.05, 0.02, 0.98),
            PowerField::RSquared => magnitude(0.05, 0.01, 0.95),
            PowerField::EventProb | PowerField::EventProbGroup2 => magnitude(0.05, 0.05, 0.95),
            PowerField::TargetEvents => magnitude(1.0, 1.0, 100_000.0),
        };
        self.set_field(field, Some(next));
    }

    /// Match the number of group-mean boxes to the number of groups without inventing means.
    pub fn fit_group_means(&mut self) {
        self.anova_groups = self.anova_groups.clamp_or_lo(2, super::MAX_ANOVA_GROUPS);
        self.group_means.resize(self.anova_groups, None);
    }
}

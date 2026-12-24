//! Family-specific pilot effect-size input steppers and ANOVA group-mean synchronization for `power_studio`.

use curvebook_math::SafeClamp;
use curvebook_stats::power::PowerTestFamily;

use crate::i18n::tr;
use crate::power_wizard::{PowerEffectInputMode, PowerWizardState};

use super::super::PendingUiIntents;
use super::super::form_ctx::{FormCtx, SegmentItem, StepperRowSpec};
use super::edit_power_state;

/// Synchronize `pw.group_means` length with `pw.anova_groups` (padding or truncating cleanly).
pub fn sync_anova_group_means(pw: &mut PowerWizardState) {
    let k = pw.anova_groups.clamp_or_lo(2, 24);
    pw.anova_groups = k;
    if pw.group_means.len() > k {
        pw.group_means.truncate(k);
    } else if pw.group_means.len() < k {
        let base = pw.group_means.first().copied().unwrap_or(0.0);
        while pw.group_means.len() < k {
            let idx = pw.group_means.len() as f64;
            pw.group_means.push(base + idx * 0.4);
        }
    }
    if pw.family == PowerTestFamily::OneWayAnova
        && pw.effect_mode == PowerEffectInputMode::MeansAndSd
        && let Some(d) = pw.derived_standardized_effect()
    {
        pw.standardized_effect = d;
    }
}

pub(super) struct PilotStepperCfg<'a> {
    pub(super) id_prefix: &'a str,
    pub(super) label: &'a str,
    pub(super) value_text: &'a str,
    pub(super) derive_eff: bool,
}

pub(super) fn render_pilot_stepper(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    cfg: PilotStepperCfg<'_>,
    intents: &mut PendingUiIntents,
    mutate: impl FnOnce(&mut PowerWizardState, i32),
) {
    let delta = form.stepper_row(StepperRowSpec::new(cfg.id_prefix, cfg.label, cfg.value_text));
    if delta != 0 {
        edit_power_state(pw, intents, |next| {
            mutate(next, i32::from(delta));
            if cfg.derive_eff
                && let Some(d) = next.derived_standardized_effect()
            {
                next.standardized_effect = d;
            }
        });
    }
}

pub(super) fn render_stage2_log_rank_inputs(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    preset: &crate::i18n::LocalePreset,
    intents: &mut PendingUiIntents,
) {
    let hr_str = crate::grid_view::localize_decimal_str(format!("{:.2}", pw.survival_hazard_ratio), preset);
    let s_hr = form.stepper_row(StepperRowSpec::new("power.pilot.hr", tr(form.tokens.locale, "pw.pilot.hr"), &hr_str));
    if s_hr != 0 {
        edit_power_state(pw, intents, |next| {
            next.survival_hazard_ratio = (next.survival_hazard_ratio + f64::from(s_hr) * 0.05).clamp_or_lo(0.10, 5.0);
            if next.survival_event_prob_set {
                next.sync_survival_proportions();
            }
        });
    }
    let ev_str = if pw.survival_event_prob_set {
        crate::grid_view::localize_decimal_str(format!("{:.2}", pw.survival_event_prob), preset)
    } else {
        String::from("Not set (events only)")
    };
    let s_ev = form.stepper_row(StepperRowSpec::new("power.pilot.evprob", tr(form.tokens.locale, "pw.pilot.evprob"), &ev_str));
    if s_ev != 0 {
        edit_power_state(pw, intents, |next| {
            next.survival_event_prob_set = true;
            next.survival_event_prob = (next.survival_event_prob + f64::from(s_ev) * 0.05).clamp_or_lo(0.05, 0.95);
            next.sync_survival_proportions();
        });
    }
    if form.modal_checkbox(
        "power.pilot.evprob.events_only",
        "Events-only mode (do not convert required events to total subjects)",
        !pw.survival_event_prob_set,
        &crate::modal_predicates::ControlEnablement::enabled(),
    ) {
        edit_power_state(pw, intents, |next| {
            next.survival_event_prob_set = !next.survival_event_prob_set;
            if next.survival_event_prob_set {
                next.sync_survival_proportions();
            } else {
                next.survival_event_prob_group2 = None;
            }
        });
    }
}

pub(super) fn render_stage2_paired_t_inputs(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    preset: &crate::i18n::LocalePreset,
    intents: &mut PendingUiIntents,
) {
    if let Some(mode) = form.segmented_row([
        SegmentItem::new(
            "power.effect_mode.means_and_sd",
            "Means + SD + Correlation r",
            PowerEffectInputMode::MeansAndSd,
            pw.effect_mode == PowerEffectInputMode::MeansAndSd,
        ),
        SegmentItem::new(
            "power.effect_mode.paired_diff",
            "Direct Paired Diff (Δ, SD_d)",
            PowerEffectInputMode::PairedDiffDirect,
            pw.effect_mode == PowerEffectInputMode::PairedDiffDirect,
        ),
    ]) {
        edit_power_state(pw, intents, |next| {
            next.effect_mode = mode;
            if mode == PowerEffectInputMode::MeansAndSd {
                next.pilot_mean2 = next.pilot_mean1 + next.mean_diff;
            }
        });
    }
    let locale = form.tokens.locale;
    let one_sided_less = !pw.two_tailed && !pw.one_sided_greater && pw.family.supports_one_sided();
    let mean_diff_str = crate::grid_view::localize_decimal_str(format!("{:.2}", pw.mean_diff), preset);
    render_pilot_stepper(
        form,
        pw,
        PilotStepperCfg {
            id_prefix: "power.pilot.mean_diff",
            label: tr(locale, "pw.pilot.paired_diff"),
            value_text: &mean_diff_str,
            derive_eff: true,
        },
        intents,
        move |next, d| {
            let raw = next.mean_diff + f64::from(d) * 0.5;
            next.mean_diff = if one_sided_less { raw.min(-0.05) } else { raw.max(0.05) };
            next.pilot_mean2 = next.pilot_mean1 + next.mean_diff;
        },
    );
    if pw.effect_mode == PowerEffectInputMode::PairedDiffDirect {
        let paired_sd_str = crate::grid_view::localize_decimal_str(format!("{:.2}", pw.paired_sd_diff), preset);
        render_pilot_stepper(
            form,
            pw,
            PilotStepperCfg {
                id_prefix: "power.pilot.paired_sd",
                label: tr(locale, "pw.pilot.paired_sdd"),
                value_text: &paired_sd_str,
                derive_eff: true,
            },
            intents,
            |next, d| {
                next.paired_sd_diff = (next.paired_sd_diff + f64::from(d) * 0.5).max(0.05);
            },
        );
    } else {
        let sd_str = crate::grid_view::localize_decimal_str(format!("{:.2}", pw.sd), preset);
        render_pilot_stepper(
            form,
            pw,
            PilotStepperCfg { id_prefix: "power.pilot.sd", label: tr(locale, "pw.pilot.per_cond_sd"), value_text: &sd_str, derive_eff: true },
            intents,
            |next, d| {
                next.sd = (next.sd + f64::from(d) * 0.5).max(0.05);
            },
        );
        let corr_str = crate::grid_view::localize_decimal_str(format!("{:.2}", pw.within_pair_correlation), preset);
        render_pilot_stepper(
            form,
            pw,
            PilotStepperCfg { id_prefix: "power.pilot.corr", label: tr(locale, "pw.pilot.within_corr"), value_text: &corr_str, derive_eff: true },
            intents,
            |next, d| {
                next.within_pair_correlation = (next.within_pair_correlation + f64::from(d) * 0.05).clamp_or_lo(-0.90, 0.95);
            },
        );
    }
}

pub(super) fn render_stage2_anova_inputs(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    preset: &crate::i18n::LocalePreset,
    intents: &mut PendingUiIntents,
) {
    let k = pw.anova_groups.clamp_or_lo(2, 24);
    let mut cur_means = pw.group_means.clone();
    if cur_means.len() > k {
        cur_means.truncate(k);
    } else if cur_means.len() < k {
        let base = cur_means.first().copied().unwrap_or(0.0);
        while cur_means.len() < k {
            let idx = cur_means.len() as f64;
            cur_means.push(base + idx * 0.4);
        }
    }
    let render_group_rows = |sub: &mut FormCtx<'_>, intents: &mut PendingUiIntents| {
        for (g_idx, &g_val) in cur_means.iter().take(k).enumerate() {
            let pid = format!("power.pilot.group_{g_idx}");
            let lbl = format!("Group {} Mean", g_idx + 1);
            let val = crate::grid_view::localize_decimal_str(format!("{g_val:.2}"), preset);
            render_pilot_stepper(
                sub,
                pw,
                PilotStepperCfg { id_prefix: &pid, label: &lbl, value_text: &val, derive_eff: true },
                intents,
                |next, d| {
                    next.group_means = cur_means.clone();
                    if let Some(slot) = next.group_means.get_mut(g_idx) {
                        *slot += f64::from(d) * 0.5;
                    }
                    next.effect_mode = PowerEffectInputMode::MeansAndSd;
                },
            );
        }
    };
    if k > 8 {
        let tokens = form.tokens;
        egui::ScrollArea::vertical().id_salt("power.anova.groups_scroll").max_height(220.0).auto_shrink([false, true]).show(form.ui, |ui| {
            let mut scroll_form = FormCtx::modal(ui, tokens, form.meta);
            render_group_rows(&mut scroll_form, intents);
        });
    } else {
        render_group_rows(form, intents);
    }
    let sd_str = crate::grid_view::localize_decimal_str(format!("{:.2}", pw.sd), preset);
    render_pilot_stepper(
        form,
        pw,
        PilotStepperCfg {
            id_prefix: "power.pilot.sd",
            label: tr(form.tokens.locale, "pw.pilot.within_group_sd"),
            value_text: &sd_str,
            derive_eff: true,
        },
        intents,
        |next, d| {
            next.sd = (next.sd + f64::from(d) * 0.5).max(0.05);
        },
    );
}

pub(super) fn render_stage2_regression_inputs(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    preset: &crate::i18n::LocalePreset,
    intents: &mut PendingUiIntents,
) {
    if let Some(mode) = form.segmented_row([
        SegmentItem::new(
            "power.effect_mode.slope",
            "Slope (β₁, σ_x, σ_ε)",
            PowerEffectInputMode::RegressionSlope,
            pw.effect_mode == PowerEffectInputMode::RegressionSlope,
        ),
        SegmentItem::new(
            "power.effect_mode.r_squared",
            "Target R²",
            PowerEffectInputMode::RegressionRSquared,
            pw.effect_mode == PowerEffectInputMode::RegressionRSquared,
        ),
    ]) {
        edit_power_state(pw, intents, |next| next.effect_mode = mode);
    }
    let locale = form.tokens.locale;
    if pw.effect_mode == PowerEffectInputMode::RegressionRSquared {
        let r2_str = crate::grid_view::localize_decimal_str(format!("{:.3}", pw.r_squared), preset);
        render_pilot_stepper(
            form,
            pw,
            PilotStepperCfg { id_prefix: "power.pilot.r2", label: tr(locale, "pw.pilot.r2"), value_text: &r2_str, derive_eff: true },
            intents,
            |next, d| {
                next.r_squared = (next.r_squared + f64::from(d) * 0.05).clamp_or_lo(0.01, 0.95);
            },
        );
        return;
    }
    let one_sided_less = !pw.two_tailed && !pw.one_sided_greater && pw.family.supports_one_sided();
    let b1_str = crate::grid_view::localize_decimal_str(format!("{:.2}", pw.beta1), preset);
    render_pilot_stepper(
        form,
        pw,
        PilotStepperCfg { id_prefix: "power.pilot.beta1", label: tr(locale, "pw.pilot.slope"), value_text: &b1_str, derive_eff: true },
        intents,
        move |next, d| {
            let raw = next.beta1 + f64::from(d) * 0.2;
            next.beta1 = if one_sided_less { raw.min(-0.05) } else { raw.max(0.05) };
            next.effect_mode = PowerEffectInputMode::RegressionSlope;
        },
    );
    let sx_str = crate::grid_view::localize_decimal_str(format!("{:.2}", pw.sigma_x), preset);
    render_pilot_stepper(
        form,
        pw,
        PilotStepperCfg { id_prefix: "power.pilot.sigma_x", label: tr(locale, "pw.pilot.pred_sd"), value_text: &sx_str, derive_eff: true },
        intents,
        |next, d| {
            next.sigma_x = (next.sigma_x + f64::from(d) * 0.25).max(0.05);
            next.effect_mode = PowerEffectInputMode::RegressionSlope;
        },
    );
    let se_str = crate::grid_view::localize_decimal_str(format!("{:.2}", pw.sigma_eps), preset);
    render_pilot_stepper(
        form,
        pw,
        PilotStepperCfg { id_prefix: "power.pilot.sigma_eps", label: tr(locale, "pw.pilot.resid_sd"), value_text: &se_str, derive_eff: true },
        intents,
        |next, d| {
            next.sigma_eps = (next.sigma_eps + f64::from(d) * 0.25).max(0.05);
            next.effect_mode = PowerEffectInputMode::RegressionSlope;
        },
    );
}

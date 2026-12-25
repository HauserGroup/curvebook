//! Stages 1–3 of `Power & Sample Size Studio` (Experiment Design, Effect Size, Significance & Solve).

use curvebook_math::SafeClamp;
use curvebook_stats::power::{CorrelationPowerMethod, PowerSolveTarget, PowerTestFamily, TwoProportionsMethod};
use egui::Ui;

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::modal_predicates::{ControlEnablement, evaluate_dialog_widget};
use crate::power_wizard::{PowerEffectInputMode, PowerWizardStage, PowerWizardState};

use super::super::form_ctx::{FormCtx, RadioItem, SegmentItem, StepperRowSpec};
use super::super::stat_anova_modal::{ClippedTextSpec, render_clipped_text};
use super::super::stats_modals::{ModalActionButtonSpec, render_modal_action_button};
use super::super::ui_kit::{TickSliderSpec, TickSliderStop, tick_slider};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::inputs::{
    PilotNumericCfg, PilotRowCtx, render_pilot_numeric_row, render_stage2_anova_inputs, render_stage2_log_rank_inputs, render_stage2_paired_t_inputs,
    render_stage2_regression_inputs, sync_anova_group_means,
};
use super::{PowerResultsSubTab, PowerStudioEguiState, edit_power_state, render_calm_next_step_card};

pub(super) fn render_stage1_design(
    ui: &mut Ui,
    _app: &UiApp,
    pw: &PowerWizardState,
    state: &mut PowerStudioEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    let en = ControlEnablement::enabled();
    form.section_title_with_tooltip(
        tr(tokens.locale, "pw.section.families"),
        "Select the statistical test family (t-test, ANOVA, proportions, correlation, survival, or regression) for power planning.",
    );

    for (key, lbl, fam, is_surv) in [
        ("two_sample_t", "Unpaired Two-Group t-test", PowerTestFamily::TwoSampleUnpairedT, false),
        ("paired_t", "Paired / Matched t-test", PowerTestFamily::TwoSamplePairedT, false),
        ("one_sample_t", "One-Sample t-test", PowerTestFamily::OneSampleT, false),
        ("one_way_anova", "One-Way ANOVA (k groups)", PowerTestFamily::OneWayAnova, false),
        ("two_proportions", "Two Independent Proportions", PowerTestFamily::TwoProportions, false),
        ("survival_log_rank", "Survival Log-Rank (Schoenfeld)", PowerTestFamily::LogRankSurvival, true),
        ("correlation", "Pearson / Spearman Correlation", PowerTestFamily::Correlation, false),
        ("chi_square", "Chi-Square Goodness / Contingency", PowerTestFamily::ChiSquare, false),
        ("simple_linear", "Simple Linear Regression Slope", PowerTestFamily::SimpleLinearRegression, false),
    ] {
        let active = if is_surv {
            pw.family == PowerTestFamily::LogRankSurvival || (pw.survival_log_rank && pw.family == PowerTestFamily::TwoProportions)
        } else {
            !pw.survival_log_rank && pw.family == fam
        };
        if form.modal_radio(&format!("power.family.{key}"), lbl, active, &en) {
            let mut next = pw.clone();
            next.survival_log_rank = is_surv;
            next.set_family(fam);
            if is_surv {
                next.sync_survival_proportions();
                let _ = next.recalculate();
            }
            intents.push(UiIntent::UpdatePowerWizardState(Box::new(next)));
        }
    }

    form.ui.add_space(6.0);
    form.section_title_with_tooltip(tr(tokens.locale, "pw.section.solve_target"), tr(tokens.locale, "pw.solve.tooltip"));
    if let Some(target) = form.segmented_row([
        SegmentItem::new(
            "power.solve.sample_size",
            tr(tokens.locale, "pw.solve.sample_size"),
            PowerSolveTarget::SampleSize,
            pw.solve_target == PowerSolveTarget::SampleSize,
        ),
        SegmentItem::new(
            "power.solve.power",
            tr(tokens.locale, "pw.solve.power"),
            PowerSolveTarget::Power,
            pw.solve_target == PowerSolveTarget::Power,
        ),
        SegmentItem::new(
            "power.solve.effect",
            tr(tokens.locale, "pw.solve.detectable_effect"),
            PowerSolveTarget::DetectableEffect,
            pw.solve_target == PowerSolveTarget::DetectableEffect,
        ),
    ]) {
        edit_power_state(pw, intents, |next| next.solve_target = target);
    }

    if pw.family == PowerTestFamily::OneWayAnova {
        form.ui.add_space(4.0);
        let step = form.stepper_row(StepperRowSpec::new("power.design.anova_groups", "Number of Groups (k)", &pw.anova_groups.to_string()));
        if step != 0 {
            edit_power_state(pw, intents, |next| {
                next.anova_groups = (next.anova_groups as isize + step as isize).clamp_or_lo(2, 24) as usize;
                sync_anova_group_means(next);
            });
        }
    } else if pw.family == PowerTestFamily::ChiSquare {
        form.ui.add_space(4.0);
        let step =
            form.stepper_row(StepperRowSpec::new("power.design.chi2_df", "Chi-Square Degrees of Freedom (df)", &format!("{:.0}", pw.chi_square_df)));
        if step != 0 {
            edit_power_state(pw, intents, |next| {
                next.chi_square_df = (next.chi_square_df + f64::from(step)).clamp_or_lo(1.0, 40.0);
            });
        }
    }

    form.ui.add_space(8.0);
    let compute_en = if let Some(prompt) = pw.awaiting_effect_prompt() {
        ControlEnablement::disabled(prompt)
    } else if let Some(ref err) = pw.validation_error {
        ControlEnablement::disabled(err.clone())
    } else {
        ControlEnablement::enabled()
    };
    if render_modal_action_button(
        form.ui,
        tokens,
        form.meta,
        ModalActionButtonSpec {
            widget_id: "power.compute_defaults",
            label: "Calculate with α/Power Defaults →",
            primary: false,
            selected: false,
            enablement: &compute_en,
        },
    ) {
        let mut next = pw.clone();
        if next.recalculate().is_ok() {
            next.stage = PowerWizardStage::Results;
            state.results_tab = PowerResultsSubTab::NarrativeReport;
        }
        intents.push(UiIntent::UpdatePowerWizardState(Box::new(next)));
    }
}

const fn standardized_effect_allows_negative(family: PowerTestFamily) -> bool {
    matches!(
        family,
        PowerTestFamily::TwoSampleUnpairedT
            | PowerTestFamily::TwoSamplePairedT
            | PowerTestFamily::OneSampleT
            | PowerTestFamily::TwoProportions
            | PowerTestFamily::Correlation
    )
}

pub(super) fn render_stage2_effect(
    ui: &mut Ui,
    app: &UiApp,
    pw: &PowerWizardState,
    state: &mut PowerStudioEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        tr(tokens.locale, "pw.sec.effect_pilot"),
        "Enter the expected effect size directly or estimate it from pilot means, standard deviations, or proportions.",
    );
    if let Some(prompt) = pw.awaiting_effect_prompt() {
        form.ui.add_space(4.0);
        render_calm_next_step_card(
            &mut form,
            "power.effect.empty_prompt",
            prompt,
            Some("Enter a value below, switch to Pilot Data Inputs, or choose a Cohen benchmark as a reference."),
        );
        form.ui.add_space(4.0);
    } else if pw.solve_target == PowerSolveTarget::DetectableEffect {
        form.ui.add_space(4.0);
        render_calm_next_step_card(
            &mut form,
            "power.effect.mde_note",
            "Solving for minimum detectable effect — no expected effect size is required.",
            None,
        );
        form.ui.add_space(4.0);
    }
    if PowerWizardState::supports_pilot_input_mode(pw.family)
        && let Some(use_direct) = form.segmented_row([
            SegmentItem::new("power.effect_mode.pilot", "Pilot Data Inputs", false, pw.effect_mode != PowerEffectInputMode::Standardized),
            SegmentItem::new("power.effect_mode.direct", "Direct Standardized Effect", true, pw.effect_mode == PowerEffectInputMode::Standardized),
        ])
    {
        edit_power_state(pw, intents, |next| {
            if use_direct {
                next.effect_mode = PowerEffectInputMode::Standardized;
            } else {
                next.effect_mode = match next.family {
                    PowerTestFamily::TwoProportions => PowerEffectInputMode::Proportions,
                    PowerTestFamily::LogRankSurvival => PowerEffectInputMode::HazardRatio,
                    PowerTestFamily::SimpleLinearRegression => PowerEffectInputMode::RegressionSlope,
                    _ => PowerEffectInputMode::MeansAndSd,
                };
                if next.effect_mode == PowerEffectInputMode::MeansAndSd
                    && matches!(next.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT)
                    && let (Some(m1), Some(md)) = (next.pilot_mean1, next.mean_diff)
                {
                    next.pilot_mean2 = Some(m1 + md);
                } else if next.family == PowerTestFamily::OneWayAnova {
                    sync_anova_group_means(next);
                }
            }
            next.align_effect_direction_for_tail();
        });
    }

    form.ui.add_space(4.0);
    form.section_title_with_tooltip(
        "Cohen Benchmarks",
        "Conventional small, medium, and large standardized effect-size reference values when no pilot data are available.",
    );
    if let Some(k) = form.segmented_row([
        SegmentItem::new("power.pilot.preset.small", "Small", "small", false),
        SegmentItem::new("power.pilot.preset.medium", "Medium", "medium", false),
        SegmentItem::new("power.pilot.preset.large", "Large", "large", false),
    ]) {
        state.effect_input_errors.clear();
        state.effect_input_generation = state.effect_input_generation.wrapping_add(1);
        edit_power_state(pw, intents, |next| {
            let eff = match (next.family, k) {
                (PowerTestFamily::OneWayAnova, "small") => 0.10,
                (PowerTestFamily::OneWayAnova, "medium") => 0.25,
                (PowerTestFamily::OneWayAnova, _) => 0.40,
                (PowerTestFamily::Correlation | PowerTestFamily::ChiSquare, "small") => 0.10,
                (PowerTestFamily::Correlation | PowerTestFamily::ChiSquare, "medium") => 0.30,
                (PowerTestFamily::Correlation | PowerTestFamily::ChiSquare, _) => 0.50,
                (PowerTestFamily::SimpleLinearRegression, "small") => 0.02,
                (PowerTestFamily::SimpleLinearRegression, "medium") => 0.15,
                (PowerTestFamily::SimpleLinearRegression, _) => 0.35,
                (_, "small") => 0.20,
                (_, "medium") => 0.50,
                (_, _) => 0.80,
            };
            next.standardized_effect = Some(eff);
            next.effect_mode = PowerEffectInputMode::Standardized;
            if matches!(next.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT) {
                if let Some(sd) = next.sd.filter(|v| v.is_finite() && *v > 0.0) {
                    next.mean_diff = Some(eff * sd);
                    if let Some(m1) = next.pilot_mean1 {
                        next.pilot_mean2 = Some(m1 + eff * sd);
                    }
                }
            } else if next.family == PowerTestFamily::LogRankSurvival || (next.family == PowerTestFamily::TwoProportions && next.survival_log_rank) {
                next.survival_hazard_ratio = Some(match k {
                    "small" => 0.82,
                    "medium" => 0.65,
                    _ => 0.48,
                });
                next.sync_survival_proportions();
            } else if next.family == PowerTestFamily::TwoProportions {
                next.p1 = Some(0.30);
                next.p2 = Some(match k {
                    "small" => 0.40,
                    "medium" => 0.54,
                    _ => 0.68,
                });
                next.effect_mode = PowerEffectInputMode::Proportions;
            } else if next.family == PowerTestFamily::SimpleLinearRegression {
                next.r_squared = Some(eff / (1.0 + eff));
            }
            next.align_effect_direction_for_tail();
        });
    }

    form.ui.add_space(6.0);
    let preset = &app.locale_preset;
    let one_sided_less = !pw.two_tailed && !pw.one_sided_greater && pw.family.supports_one_sided();
    if pw.effect_mode == PowerEffectInputMode::Standardized {
        let hi = if pw.family == PowerTestFamily::Correlation { 0.95 } else { 5.0 };
        let lo = if pw.family == PowerTestFamily::SimpleLinearRegression { 0.01 } else { 0.05 };
        let allow_negative_std = one_sided_less && standardized_effect_allows_negative(pw.family);
        let mut ctx = PilotRowCtx { pw, state, preset, intents };
        render_pilot_numeric_row(
            &mut form,
            &mut ctx,
            PilotNumericCfg {
                id_prefix: "power.pilot.std",
                label: pw.family.default_effect_label(),
                value: pw.standardized_effect,
                decimals: 3,
                hint: "Value",
                derive_eff: false,
            },
            |next, val| next.standardized_effect = val,
            move |next, d| {
                let raw = next.standardized_effect.unwrap_or(0.0) + f64::from(d) * 0.05;
                next.standardized_effect = Some(if allow_negative_std { raw.clamp_or_lo(-hi, -lo) } else { raw.clamp_or_lo(lo, hi) });
            },
        );
    } else {
        match pw.family {
            PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::OneSampleT => {
                let mut ctx = PilotRowCtx { pw, state, preset, intents };
                render_pilot_numeric_row(
                    &mut form,
                    &mut ctx,
                    PilotNumericCfg {
                        id_prefix: "power.pilot.mean_diff",
                        label: tr(tokens.locale, "pw.pilot.mean_diff"),
                        value: pw.mean_diff,
                        decimals: 2,
                        hint: "Δ",
                        derive_eff: true,
                    },
                    |next, val| {
                        next.mean_diff = val;
                        if let (Some(m1), Some(md)) = (next.pilot_mean1, next.mean_diff) {
                            next.pilot_mean2 = Some(m1 + md);
                        }
                    },
                    move |next, d| {
                        let raw = next.mean_diff.unwrap_or(0.0) + f64::from(d) * 0.5;
                        next.mean_diff = Some(if one_sided_less { raw.min(-0.05) } else { raw.max(0.05) });
                        if let (Some(m1), Some(md)) = (next.pilot_mean1, next.mean_diff) {
                            next.pilot_mean2 = Some(m1 + md);
                        }
                    },
                );
                render_pilot_numeric_row(
                    &mut form,
                    &mut ctx,
                    PilotNumericCfg {
                        id_prefix: "power.pilot.sd",
                        label: tr(tokens.locale, "pw.pilot.common_sd"),
                        value: pw.sd,
                        decimals: 2,
                        hint: "SD",
                        derive_eff: true,
                    },
                    |next, val| next.sd = val,
                    |next, d| {
                        let raw = next.sd.unwrap_or(0.0) + f64::from(d) * 0.5;
                        next.sd = Some(raw.max(0.05));
                    },
                );
            }
            PowerTestFamily::TwoSamplePairedT => render_stage2_paired_t_inputs(&mut form, pw, state, preset, intents),
            PowerTestFamily::OneWayAnova => render_stage2_anova_inputs(&mut form, pw, state, preset, intents),
            PowerTestFamily::LogRankSurvival => render_stage2_log_rank_inputs(&mut form, pw, state, preset, intents),
            PowerTestFamily::TwoProportions if pw.survival_log_rank => render_stage2_log_rank_inputs(&mut form, pw, state, preset, intents),
            PowerTestFamily::TwoProportions => {
                let mut ctx = PilotRowCtx { pw, state, preset, intents };
                render_pilot_numeric_row(
                    &mut form,
                    &mut ctx,
                    PilotNumericCfg {
                        id_prefix: "power.pilot.p1",
                        label: tr(tokens.locale, "pw.pilot.p1"),
                        value: pw.p1,
                        decimals: 2,
                        hint: "p₁",
                        derive_eff: false,
                    },
                    |next, val| next.p1 = val,
                    |next, d| {
                        let raw = next.p1.unwrap_or(0.0) + f64::from(d) * 0.05;
                        next.p1 = Some(raw.clamp_or_lo(0.02, 0.98));
                    },
                );
                render_pilot_numeric_row(
                    &mut form,
                    &mut ctx,
                    PilotNumericCfg {
                        id_prefix: "power.pilot.p2",
                        label: tr(tokens.locale, "pw.pilot.p2"),
                        value: pw.p2,
                        decimals: 2,
                        hint: "p₂",
                        derive_eff: false,
                    },
                    |next, val| next.p2 = val,
                    |next, d| {
                        let raw = next.p2.unwrap_or(0.0) + f64::from(d) * 0.05;
                        next.p2 = Some(raw.clamp_or_lo(0.02, 0.98));
                    },
                );
            }
            PowerTestFamily::SimpleLinearRegression => render_stage2_regression_inputs(&mut form, pw, state, preset, intents),
            PowerTestFamily::Correlation | PowerTestFamily::ChiSquare => {
                let hi = if pw.family == PowerTestFamily::Correlation { 0.95 } else { 5.0 };
                let mut ctx = PilotRowCtx { pw, state, preset, intents };
                render_pilot_numeric_row(
                    &mut form,
                    &mut ctx,
                    PilotNumericCfg {
                        id_prefix: "power.pilot.std",
                        label: pw.family.default_effect_label(),
                        value: pw.standardized_effect,
                        decimals: 3,
                        hint: "Value",
                        derive_eff: false,
                    },
                    |next, val| next.standardized_effect = val,
                    move |next, d| {
                        let raw = next.standardized_effect.unwrap_or(0.0) + f64::from(d) * 0.05;
                        next.standardized_effect = Some(raw.clamp_or_lo(0.05, hi));
                    },
                );
            }
        }
    }

    form.ui.add_space(6.0);
    let derived = pw.derived_standardized_effect();
    let derived_text = match derived {
        Some(eff) => {
            let derived_eff_str = crate::grid_view::localize_decimal_str(format!("{eff:.3}"), preset);
            format!("Derived Standardized {}: {derived_eff_str}", pw.family.default_effect_label())
        }
        None => format!("Derived Standardized {}: —", pw.family.default_effect_label()),
    };
    render_clipped_text(
        form.ui,
        form.meta,
        ClippedTextSpec {
            widget_id: "power.effect.derived_summary",
            role: "status",
            text: &derived_text,
            font_size: tokens.metrics.font_ui_small_pt,
            color: if derived.is_some() { tokens.text_strong } else { tokens.text_muted },
            z_layer: ZLayer::ModalDialog,
            tooltip: None,
            record_meta: true,
        },
    );
}

pub(super) fn render_stage3_alpha_power(
    ui: &mut Ui,
    app: &UiApp,
    pw: &PowerWizardState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "3. Hypothesis Tail, Alpha & Target Power",
        "Configure one-sided vs. two-sided testing, Type I error rate (alpha), and desired statistical power (1 - beta).",
    );
    let one_en = if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }) {
        if pw.family.supports_one_sided() {
            ControlEnablement::enabled()
        } else {
            ControlEnablement::disabled("One-sided tests are not supported for omnibus ANOVA or chi-square families.")
        }
    } else {
        evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "power.one_sided")
    };
    if let Some(two_tailed) = form.radio_grid(
        [
            RadioItem::new("power.two_tailed", "Two-tailed test", true),
            RadioItem::new("power.one_sided", "One-sided test", false).with_enablement(one_en.clone()),
        ],
        |&v| pw.two_tailed == v,
    ) {
        edit_power_state(pw, intents, |next| {
            next.two_tailed = two_tailed;
            next.align_effect_direction_for_tail();
        });
    }

    if !pw.two_tailed
        && one_en.enabled
        && let Some(greater) = form.segmented_row([
            SegmentItem::new("power.tail.greater", "H₁ > 0 (Greater)", true, pw.one_sided_greater),
            SegmentItem::new("power.tail.less", "H₁ < 0 (Less)", false, !pw.one_sided_greater),
        ])
    {
        edit_power_state(pw, intents, |next| {
            next.one_sided_greater = greater;
            next.align_effect_direction_for_tail();
        });
    }

    form.ui.add_space(6.0);
    form.section_title_with_tooltip("Significance Threshold (Alpha)", "Maximum acceptable Type I (false-positive) error rate, conventionally 0.05.");
    if let Some(val) = form.segmented_row(
        [("010", 0.10), ("005", 0.05), ("001", 0.01), ("0001", 0.001)]
            .into_iter()
            .map(|(k, val)| SegmentItem::new(format!("power.stage3.alpha.{k}"), format!("α={val}"), val, (pw.alpha - val).abs() < 1e-4)),
    ) {
        edit_power_state(pw, intents, |next| next.alpha = val);
    }

    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        "Target Power (1 - β)",
        "Probability of detecting the specified true effect (1 minus Type II error rate), conventionally 0.80 or 0.90.",
    );
    let pwr_val_text = format!("{:.0}%", pw.target_power * 100.0);
    let pwr_stops = [
        TickSliderStop { value: 0.80, label: "80%", widget_id: Some("power.stage3.power.80") },
        TickSliderStop { value: 0.85, label: "85%", widget_id: Some("power.stage3.power.85") },
        TickSliderStop { value: 0.90, label: "90%", widget_id: Some("power.stage3.power.90") },
        TickSliderStop { value: 0.95, label: "95%", widget_id: Some("power.stage3.power.95") },
    ];
    let pwr_enabled = pw.solve_target != PowerSolveTarget::Power;
    let pwr_disabled_reason = (!pwr_enabled).then_some("Target power is solved automatically when solving for Power.");
    if let Some(val) = tick_slider(
        form.ui,
        form.tokens,
        form.meta,
        &TickSliderSpec {
            widget_id: "power.stage3.power_slider",
            label: "Target Power (1 \u{2212} \u{03b2})",
            value: pw.target_power,
            min: 0.50,
            max: 0.99,
            step: 0.01,
            value_text: &pwr_val_text,
            ticks: &pwr_stops,
            width: None,
            compact: false,
            enabled: pwr_enabled,
            disabled_reason: pwr_disabled_reason,
            tooltip: Some("Target statistical power (1 \u{2212} \u{03b2}) from 50% to 99%"),
            z_layer: ZLayer::ModalDialog,
        },
    ) {
        edit_power_state(pw, intents, |next| next.target_power = val.clamp_or_lo(0.50, 0.995));
    }

    if pw.family == PowerTestFamily::TwoProportions {
        form.ui.add_space(6.0);
        form.section_title_with_tooltip(
            "Proportions Variance Method",
            "Choose pooled vs. unpooled variance approximation when calculating power for two independent proportions.",
        );
        if let Some(m) = form.segmented_row([
            SegmentItem::new(
                "power.prop_method.pooled",
                "Pooled Null / Unpooled Alt",
                TwoProportionsMethod::PooledNullUnpooledAlt,
                pw.two_proportions_mode == TwoProportionsMethod::PooledNullUnpooledAlt,
            ),
            SegmentItem::new(
                "power.prop_method.unpooled",
                "Unpooled Wald SE",
                TwoProportionsMethod::Unpooled,
                pw.two_proportions_mode == TwoProportionsMethod::Unpooled,
            ),
            SegmentItem::new(
                "power.prop_method.cohens_h",
                "Arcsine Cohen's h",
                TwoProportionsMethod::CohensH,
                pw.two_proportions_mode == TwoProportionsMethod::CohensH,
            ),
        ]) {
            edit_power_state(pw, intents, |next| next.two_proportions_mode = m);
        }
        if form.modal_checkbox("power.continuity_correction", "Apply continuity correction", pw.continuity_correction, &ControlEnablement::enabled())
        {
            edit_power_state(pw, intents, |next| next.continuity_correction = !pw.continuity_correction);
        }
    } else if pw.family == PowerTestFamily::LogRankSurvival {
        form.ui.add_space(6.0);
        form.section_title_with_tooltip(
            "Survival Sample-Size Formula",
            "Choose Schoenfeld (log-rank hazard ratio) or Freedman formula to estimate required events and sample size.",
        );
        if let Some(m) = form.segmented_row([
            SegmentItem::new(
                "power.survival_method.schoenfeld",
                "Schoenfeld (1983)",
                curvebook_stats::power::SurvivalPowerMethod::Schoenfeld,
                pw.survival_method == curvebook_stats::power::SurvivalPowerMethod::Schoenfeld,
            ),
            SegmentItem::new(
                "power.survival_method.freedman",
                "Freedman (1982)",
                curvebook_stats::power::SurvivalPowerMethod::Freedman,
                pw.survival_method == curvebook_stats::power::SurvivalPowerMethod::Freedman,
            ),
        ]) {
            edit_power_state(pw, intents, |next| next.survival_method = m);
        }
    } else if pw.family == PowerTestFamily::Correlation {
        form.ui.add_space(6.0);
        form.section_title_with_tooltip(
            "Correlation Critical Estimator",
            "Choose Fisher z-transformation or exact t-distribution approximation for correlation power calculations.",
        );
        if let Some(m) = form.segmented_row([
            SegmentItem::new(
                "power.corr_method.fisher_z",
                "Fisher z",
                CorrelationPowerMethod::FisherZ,
                pw.correlation_method == CorrelationPowerMethod::FisherZ,
            ),
            SegmentItem::new(
                "power.corr_method.exact_t",
                "Exact t-transform",
                CorrelationPowerMethod::ExactTTransform,
                pw.correlation_method == CorrelationPowerMethod::ExactTTransform,
            ),
        ]) {
            edit_power_state(pw, intents, |next| next.correlation_method = m);
        }
    }
}

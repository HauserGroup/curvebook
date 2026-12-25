//! Persistent 35% live sensitivity sidebar for `Power & Sample Size Studio`.

use curvebook_math::SafeClamp;
use curvebook_stats::power::{PowerAnalysisResult, PowerSolveTarget, PowerTestFamily};
use egui::Ui;

use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::power_wizard::{PowerWizardStage, PowerWizardState};

use super::super::form_ctx::{FormCtx, StepperRowSpec};
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::retrodesign::render_sidebar_retrodesign_readout;
use super::{PowerStudioEguiState, edit_power_state, render_calm_next_step_card};

pub(super) fn localized_planned_power_label(locale: &str, res: &PowerAnalysisResult) -> String {
    if let Some(n2) = res.n_group2
        && n2 != res.n_per_group
    {
        return tr(locale, "pw.readout.power_at_n1_n2").replace("{n1}", &res.n_per_group.to_string()).replace("{n2}", &n2.to_string());
    }
    match res.family {
        PowerTestFamily::OneSampleT
        | PowerTestFamily::TwoSamplePairedT
        | PowerTestFamily::Correlation
        | PowerTestFamily::ChiSquare
        | PowerTestFamily::SimpleLinearRegression => tr(locale, "pw.readout.power_at_total_n").replace("{n}", &res.total_n.to_string()),
        PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::OneWayAnova | PowerTestFamily::LogRankSurvival => {
            tr(locale, "pw.readout.power_at_n").replace("{n}", &res.n_per_group.to_string())
        }
    }
}

pub(super) fn render_live_sidebar(
    ui: &mut Ui,
    pw: &PowerWizardState,
    preset: &crate::i18n::LocalePreset,
    state: &mut PowerStudioEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let locale = tokens.locale;
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        tr(locale, "pw.sidebar.heading"),
        "Adjust effect size, alpha, or allocation ratio interactively to see immediate changes in the power curve.",
    );
    let alpha_out = render_scrub_unit_field(
        form.ui,
        pw.alpha,
        &mut state.alpha_spinner,
        ScrubUnitFieldConfig {
            widget_id: "power.sidebar.alpha",
            label: tr(locale, "pw.sidebar.alpha"),
            command_id: None,
            min: 0.001,
            max: 0.25,
            step_per_pt: 0.001,
            decimals: 3,
            enabled: true,
            disabled_reason: None,
            allow_unit_switch: false,
            buffer_keyboard_steps: false,
            preset_stops: &[],
            z_layer: ZLayer::ModalDialog,
        },
        tokens,
        form.meta,
    );
    if let Some(next_alpha) = alpha_out.committed_value {
        edit_power_state(pw, intents, |next| next.alpha = next_alpha.clamp_or_lo(0.001, 0.25));
    }

    form.ui.add_space(4.0);
    let pwr_enabled = pw.solve_target != PowerSolveTarget::Power;
    let pwr_out = render_scrub_unit_field(
        form.ui,
        pw.target_power * 100.0,
        &mut state.power_spinner,
        ScrubUnitFieldConfig {
            widget_id: "power.sidebar.power",
            label: tr(locale, "pw.sidebar.target_power"),
            command_id: None,
            min: 50.0,
            max: 99.5,
            step_per_pt: 0.25,
            decimals: 1,
            enabled: pwr_enabled,
            disabled_reason: (!pwr_enabled).then_some("Target power is solved automatically when solving for Power."),
            allow_unit_switch: false,
            buffer_keyboard_steps: false,
            preset_stops: &[],
            z_layer: ZLayer::ModalDialog,
        },
        tokens,
        form.meta,
    );
    if let Some(next_pct) = pwr_out.committed_value {
        edit_power_state(pw, intents, |next| next.target_power = (next_pct / 100.0).clamp_or_lo(0.50, 0.995));
    }

    if pw.solve_target != PowerSolveTarget::SampleSize {
        form.ui.add_space(4.0);
        let step_n = form.stepper_row(StepperRowSpec::new("power.sidebar.n", tr(locale, "pw.sidebar.fixed_n"), &format!("{:.0}", pw.sample_size)));
        if step_n != 0 {
            edit_power_state(pw, intents, |next| {
                next.sample_size = (next.sample_size + f64::from(step_n) * 2.0).clamp_or_lo(4.0, 10_000.0);
            });
        }
    }

    form.ui.add_space(8.0);
    form.section_title_with_tooltip(tr(locale, "pw.readout.heading"), tr(locale, "pw.readout.tooltip"));
    if let Some(res) = &pw.result {
        let planned_power_lbl = localized_planned_power_label(locale, res);
        for (lbl, val) in [
            (tr(locale, "pw.readout.required_n_group"), res.n_per_group.to_string()),
            (tr(locale, "pw.readout.total_n"), res.total_n.to_string()),
            (planned_power_lbl.as_str(), crate::grid_view::localize_decimal_str(format!("{:.1}%", res.achieved_power * 100.0), preset)),
            (tr(locale, "pw.readout.std_effect"), crate::grid_view::localize_decimal_str(format!("{:.3}", res.effect_size), preset)),
            (tr(locale, "pw.readout.critical_threshold"), crate::grid_view::localize_decimal_str(format!("{:.3}", res.critical_value), preset)),
        ] {
            form.ui.horizontal(|ui| {
                ui.label(egui::RichText::new(lbl).small().color(tokens.text_muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(val).small().strong().color(tokens.text_strong));
                });
            });
        }
        render_sidebar_retrodesign_readout(&mut form, res, preset);
    } else if let Some(prompt) = pw.awaiting_effect_prompt() {
        let hint = match pw.stage {
            PowerWizardStage::ExperimentDesign => Some("Click Next to enter an expected effect size in Step 2."),
            PowerWizardStage::EffectSize => Some("Enter a standardized effect, pilot data, or a Cohen benchmark on the left."),
            _ => Some("Return to Step 2 (Effect Size) to supply an expected effect size."),
        };
        render_calm_next_step_card(&mut form, "power.sidebar.empty_prompt", prompt, hint);
    } else if let Some(err) = pw.validation_error.as_deref() {
        let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(tokens.error)).wrap());
        form.record_if_visible(
            &err_resp,
            crate::egui_shell::FrameInspectEntryInput::new("power.sidebar.validation_error", "alert", err).value(Some(serde_json::json!(err))),
        );
    }
    form.ui.add_space(6.0);
    let planning_note = tr(locale, "pw.note.planning_only");
    let note_resp = form.ui.add(egui::Label::new(egui::RichText::new(planning_note).small().color(tokens.text_muted)).wrap());
    form.record_visible(&note_resp, crate::egui_shell::FrameInspectEntryInput::new("power.sidebar.planning_note", "label", planning_note));
}

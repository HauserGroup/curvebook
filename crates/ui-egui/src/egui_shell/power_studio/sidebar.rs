//! Persistent 35% live sensitivity sidebar for `Power & Sample Size Studio`.

use curvebook_math::SafeClamp;
use curvebook_stats::power::PowerSolveTarget;
use egui::Ui;

use crate::inspect::ZLayer;
use crate::power_wizard::PowerWizardState;

use super::super::form_ctx::{FormCtx, StepperRowSpec};
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::{PowerStudioEguiState, edit_power_state};

pub(super) fn render_live_sidebar(
    ui: &mut Ui,
    pw: &PowerWizardState,
    state: &mut PowerStudioEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Live Sensitivity Controls",
        "Adjust effect size, alpha, or allocation ratio interactively to see immediate changes in the power curve.",
    );
    let alpha_out = render_scrub_unit_field(
        form.ui,
        pw.alpha,
        &mut state.alpha_spinner,
        ScrubUnitFieldConfig {
            widget_id: "power.sidebar.alpha",
            label: "Alpha (α)",
            command_id: None,
            min: 0.001,
            max: 0.25,
            step_per_pt: 0.001,
            decimals: 3,
            enabled: true,
            disabled_reason: None,
            allow_unit_switch: false,
            buffer_keyboard_steps: false,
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
            label: "Target Power",
            command_id: None,
            min: 50.0,
            max: 99.5,
            step_per_pt: 0.25,
            decimals: 1,
            enabled: pwr_enabled,
            disabled_reason: (!pwr_enabled).then_some("Target power is solved automatically when solving for Power."),
            allow_unit_switch: false,
            buffer_keyboard_steps: false,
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
        let step_n = form.stepper_row(StepperRowSpec::new("power.sidebar.n", "Fixed N/group", &format!("{:.0}", pw.sample_size)));
        if step_n != 0 {
            edit_power_state(pw, intents, |next| {
                next.sample_size = (next.sample_size + f64::from(step_n) * 2.0).clamp_or_lo(4.0, 10_000.0);
            });
        }
    }

    form.ui.add_space(8.0);
    form.section_title_with_tooltip(
        "Solved Readout",
        "Exact solved sample size, achieved power, or minimum detectable effect for the current design inputs.",
    );
    if let Some(res) = &pw.result {
        for (lbl, val) in [
            ("Required N/group", res.n_per_group.to_string()),
            ("Total Sample Size", res.total_n.to_string()),
            ("Achieved Power", format!("{:.1}%", res.achieved_power * 100.0)),
            ("Standardized Effect", format!("{:.3}", res.effect_size)),
            ("Critical Threshold", format!("{:.3}", res.critical_value)),
        ] {
            form.ui.horizontal(|ui| {
                ui.label(egui::RichText::new(lbl).small().color(tokens.text_muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(val).small().strong().color(tokens.text_strong));
                });
            });
        }
    }
}

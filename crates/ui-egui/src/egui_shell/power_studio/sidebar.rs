//! Persistent 35% live sensitivity sidebar for `Power & Sample Size Studio`.

use curvebook_stats::power::{PowerAnalysisResult, PowerSolveTarget, PowerTestFamily};
use egui::Ui;

use crate::grid_view::format_localized_draft_f64;
use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::power_wizard::{PowerField, PowerWizardStage, PowerWizardState, step_within, without_rounding_dust};

use super::super::form_ctx::{FormCtx, StepperRowSpec};
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::inputs::localized_prompt;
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
        edit_power_state(pw, intents, |next| next.alpha = without_rounding_dust(next_alpha));
    }

    form.ui.add_space(4.0);
    let pwr_enabled = pw.solve_target != PowerSolveTarget::Power;
    let pwr_out = render_scrub_unit_field(
        form.ui,
        without_rounding_dust(pw.target_power * 100.0),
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
        edit_power_state(pw, intents, |next| next.target_power = without_rounding_dust(next_pct / 100.0));
    }

    if pw.solve_target != PowerSolveTarget::SampleSize {
        form.ui.add_space(4.0);
        // A log-rank plan fixes either its number of events or its number of subjects.
        let planned_events = pw.target_events.filter(|_| pw.family == PowerTestFamily::LogRankSurvival);
        if let Some(events) = planned_events {
            let shown = format_localized_draft_f64(events, preset);
            let step = form.stepper_row(StepperRowSpec::new("power.sidebar.events", tr(locale, "pw.pilot.events"), &shown));
            if step != 0 {
                edit_power_state(pw, intents, |next| next.step_field(PowerField::TargetEvents, i32::from(step)));
            }
        } else {
            let shown = format_localized_draft_f64(pw.sample_size, preset);
            let step = form.stepper_row(StepperRowSpec::new("power.sidebar.n", tr(locale, "pw.sidebar.fixed_n"), &shown));
            if step != 0 {
                edit_power_state(pw, intents, |next| {
                    next.sample_size = step_within(Some(next.sample_size), 0.0, f64::from(step) * 2.0, 4.0, 10_000.0);
                });
            }
        }
    }

    form.ui.add_space(8.0);
    form.section_title_with_tooltip(tr(locale, "pw.readout.heading"), tr(locale, "pw.readout.tooltip"));
    // A refused entry leaves its field blank, so a result would not describe what the box shows.
    let refused = state.effect_input_errors.values().next().map(String::as_str);
    if let Some(res) = pw.result.as_ref().filter(|_| refused.is_none()) {
        let planned_power_lbl = localized_planned_power_label(locale, res);
        let mut rows: Vec<(&str, &str, String)> = Vec::with_capacity(6);
        if let Some(n2) = res.n_group2
            && n2 != res.n_per_group
        {
            rows.push(("power.readout.n_group1", tr(locale, "pw.readout.required_n_group1"), res.n_per_group.to_string()));
            rows.push(("power.readout.n_group2", tr(locale, "pw.readout.required_n_group2"), n2.to_string()));
        } else {
            rows.push(("power.readout.n_group", tr(locale, "pw.readout.required_n_group"), res.n_per_group.to_string()));
        }
        rows.push(("power.readout.total_n", tr(locale, "pw.readout.total_n"), res.total_n.to_string()));
        rows.push((
            "power.readout.planned_power",
            planned_power_lbl.as_str(),
            crate::grid_view::localize_decimal_str(format!("{:.1}%", res.achieved_power * 100.0), preset),
        ));
        rows.push((
            "power.readout.std_effect",
            tr(locale, "pw.readout.std_effect"),
            crate::grid_view::localize_decimal_str(format!("{:.3}", res.effect_size), preset),
        ));
        rows.push((
            "power.readout.critical_threshold",
            tr(locale, "pw.readout.critical_threshold"),
            crate::grid_view::localize_decimal_str(format!("{:.3}", res.critical_value), preset),
        ));
        for (wid, lbl, val) in rows {
            let val_resp = form
                .ui
                .horizontal(|ui| {
                    ui.label(egui::RichText::new(lbl).small().color(tokens.text_muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let resp = ui.label(egui::RichText::new(&val).small().strong().color(tokens.text_strong));
                        let val_a11y = format!("{lbl}: {val}");
                        let ak_lbl = val_a11y.clone();
                        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, val_a11y.clone()));
                        ui.ctx().accesskit_node_builder(resp.id, |node| node.set_label(ak_lbl));
                        resp
                    })
                    .inner
                })
                .inner;
            form.record_if_visible(&val_resp, crate::egui_shell::FrameInspectEntryInput::new(wid, "label", lbl).value(Some(serde_json::json!(val))));
        }
        render_sidebar_retrodesign_readout(&mut form, res, preset);
    } else if let Some(prompt) = pw.awaiting_effect_prompt().filter(|_| refused.is_none()) {
        let hint = match pw.stage {
            PowerWizardStage::ExperimentDesign => Some("Click Next to enter an expected effect size in Step 2."),
            PowerWizardStage::EffectSize => Some("Enter a standardized effect, pilot data, or a Cohen benchmark on the left."),
            _ => Some("Return to Step 2 (Effect Size) to supply an expected effect size."),
        };
        render_calm_next_step_card(&mut form, "power.sidebar.empty_prompt", localized_prompt(locale, prompt), hint);
    } else if let Some(err) = refused.or(pw.validation_error.as_deref()) {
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

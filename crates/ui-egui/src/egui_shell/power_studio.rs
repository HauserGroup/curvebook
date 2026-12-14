//! Four-stage `Power & Sample Size Studio` (`65%` left 3-tab narrative/curve/sensitivity matrix +
//! `35%` live sensitivity sidebar) in `egui 0.37` (`R15.4`, `gui-layout-spec.md` §8.13).

use curvebook_doc::AnalysisKind;
use curvebook_math::SafeClamp;
use curvebook_stats::power::{CorrelationPowerMethod, PowerAnalysisResult, PowerSolveTarget, PowerTestFamily, TwoProportionsMethod};
use egui::{
    Align2, Context, CornerRadius, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, scroll_area::ScrollBarVisibility,
};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::{ControlEnablement, evaluate_dialog_button, evaluate_dialog_widget};
use crate::power_wizard::{PowerEffectInputMode, PowerWizardStage, PowerWizardState};

use super::form_ctx::{FormCtx, RadioItem, SegmentItem, StepperRowSpec};
use super::inspect_bridge::ModalCaptureReport;
use super::stat_anova_modal::{ClippedTextSpec, render_clipped_text};
use super::stats_modals::{render_modal_action_button, show_analysis_modal};
use super::ui_kit::ModalShellSpec;
use super::ui_kit::{TickSliderSpec, TickSliderStop, tick_slider};
use super::unit_spinners::{ScrubUnitFieldConfig, ScrubUnitFieldState, ScrubUnitKind, render_scrub_unit_field};
use super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

/// Clone `pw`, mutate it, recalculate, and enqueue [`UiIntent::UpdatePowerWizardState`].
fn edit_power_state(pw: &PowerWizardState, intents: &mut PendingUiIntents, mutate: impl FnOnce(&mut PowerWizardState)) {
    let mut next = pw.clone();
    mutate(&mut next);
    let _ = next.recalculate();
    intents.push(UiIntent::UpdatePowerWizardState(Box::new(next)));
}

/// Three tabs rendered inside the `65%` Stage 4 results pane of `Power & Sample Size Studio`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PowerResultsSubTab {
    #[default]
    NarrativeReport,
    PowerCurve,
    SensitivityMatrix,
}

/// Persistent transient UI state for `render_power_studio_modal`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PowerStudioEguiState {
    pub results_tab: PowerResultsSubTab,
    pub alpha_spinner: ScrubUnitFieldState,
    pub power_spinner: ScrubUnitFieldState,
    pub hover_n: Option<u32>,
    pub narrative_copied: bool,
    pub last_copied_narrative: Option<String>,
    pub narrative_copy_error: Option<String>,
    pub last_edit_result_sheet_id: Option<curvebook_doc::SheetId>,
}

/// Clear transient Results sub-tab and hover state when the modal closes or commits.
pub(crate) fn reset_results_transient_state(state: &mut PowerStudioEguiState) {
    state.results_tab = PowerResultsSubTab::default();
    state.hover_n = None;
    state.narrative_copied = false;
    state.last_copied_narrative = None;
    state.narrative_copy_error = None;
    state.last_edit_result_sheet_id = None;
}

/// Return `true` when `ActiveDialog::PowerAndSampleSize` OR `EditAnalysisParameters` (`PowerAnalysis`) is open.
#[must_use]
pub fn is_power_studio_dialog_active(app: &UiApp) -> bool {
    match &app.canvas_dialogs.active_dialog {
        ActiveDialog::PowerAndSampleSize => true,
        ActiveDialog::EditAnalysisParameters { result_sheet_id } => {
            if let Some(spec) = app.canvas_dialogs.edit_params.draft.as_ref() {
                return matches!(spec.kind, AnalysisKind::PowerAnalysis(_));
            }
            app.document().result_sheet(result_sheet_id).is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::PowerAnalysis(_)))
        }
        _ => false,
    }
}

/// Render the 4-stage `Power & Sample Size Studio` modal when active.
pub fn render_power_studio_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut PowerStudioEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    if !is_power_studio_dialog_active(app) {
        reset_results_transient_state(state);
        return ModalCaptureReport::default();
    }

    // Initialize clean units for sidebar scrub fields once.
    if state.alpha_spinner.unit != ScrubUnitKind::Generic {
        state.alpha_spinner = ScrubUnitFieldState::new(ScrubUnitKind::Generic);
    }
    if state.power_spinner.unit != ScrubUnitKind::Percent {
        state.power_spinner = ScrubUnitFieldState::new(ScrubUnitKind::Percent);
    }

    if let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog {
        if state.last_edit_result_sheet_id.as_ref() != Some(result_sheet_id) {
            state.last_edit_result_sheet_id = Some(result_sheet_id.clone());
            let pw_cur = &app.canvas_dialogs.power_wizard;
            if pw_cur.family == PowerTestFamily::TwoProportions && pw_cur.survival_log_rank {
                edit_power_state(pw_cur, intents, |fixed| fixed.survival_log_rank = false);
            }
        }
    } else {
        state.last_edit_result_sheet_id = None;
    }

    let is_edit_mode = matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. });
    let pw = &app.canvas_dialogs.power_wizard;
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "w6.view.modal.power_and_sample_size");
    let solved_summary = format_power_banner(pw);

    let can_next = if is_edit_mode {
        if pw.stage.next().is_some() && pw.can_advance().is_ok() {
            ControlEnablement::enabled()
        } else {
            ControlEnablement::disabled("Complete current stage parameters before advancing.")
        }
    } else {
        evaluate_dialog_button(&app.canvas_dialogs, app.document(), "next").unwrap_or_else(ControlEnablement::enabled)
    };
    let can_back = if is_edit_mode {
        if pw.stage.prev().is_some() { ControlEnablement::enabled() } else { ControlEnablement::disabled("Already on the first stage.") }
    } else {
        evaluate_dialog_button(&app.canvas_dialogs, app.document(), "back").unwrap_or_else(ControlEnablement::enabled)
    };
    let can_create = evaluate_dialog_button(&app.canvas_dialogs, app.document(), "create").unwrap_or_else(ControlEnablement::enabled);
    let can_ok_edit = match &pw.validation_error {
        Some(err) => ControlEnablement::disabled(err.clone()),
        None => ControlEnablement::enabled(),
    };

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let capture = show_analysis_modal(
        ctx,
        tokens,
        meta,
        intents,
        state,
        ModalShellSpec::analysis_dialog(ctx, "dialog.power_and_sample_size", title, 880.0, 590.0)
            .with_banner(Some(&solved_summary), "power.status_banner")
            .with_body_scroll(false)
            .with_footer_reserve(42.0),
        |ui, _state, meta, intents| {
            ui.add_space(4.0);
            render_power_stage_stepper(ui, pw, tokens, meta, intents);
        },
        |ui, state, avail_w, avail_h, meta, intents| {
            let gap = 10.0;
            let left_w = ((avail_w - gap) * 0.65).floor().max(260.0);
            let right_w = (avail_w - left_w - gap).max(160.0);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                // 65% Primary Left Stage Pane
                ui.allocate_ui_with_layout(Vec2::new(left_w, avail_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                    let scroll_w = (left_w - 18.0).max(140.0);
                    egui::ScrollArea::vertical()
                        .id_salt("power_studio.left_scroll")
                        .max_height(avail_h)
                        .min_scrolled_height(avail_h)
                        .auto_shrink([false, false])
                        .scroll_source(egui::scroll_area::ScrollSource {
                            mouse_wheel: true,
                            scroll_bar: true,
                            ..egui::scroll_area::ScrollSource::NONE
                        })
                        .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
                        .show(ui, |ui| {
                            ui.set_width(scroll_w);
                            ui.set_max_width(scroll_w);
                            match pw.stage {
                                PowerWizardStage::ExperimentDesign => render_stage1_design(ui, app, pw, state, tokens, meta, intents),
                                PowerWizardStage::EffectSize => render_stage2_effect(ui, app, pw, tokens, meta, intents),
                                PowerWizardStage::SignificanceAndSolve => render_stage3_alpha_power(ui, app, pw, tokens, meta, intents),
                                PowerWizardStage::Results => render_stage4_results(ui, app, pw, state, tokens, meta, intents),
                            }
                        });
                });

                // 35% Persistent Live Sensitivity Sidebar
                ui.allocate_ui_with_layout(Vec2::new(right_w, avail_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                    let scroll_w = (right_w - 18.0).max(120.0);
                    egui::Frame::NONE
                        .fill(tokens.panel_bg)
                        .stroke(Stroke::new(1.0, tokens.border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Vec2::new(6.0, 6.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("power_studio.sidebar_scroll")
                                .max_height((avail_h - 12.0).max(60.0))
                                .min_scrolled_height((avail_h - 12.0).max(60.0))
                                .auto_shrink([false, false])
                                .scroll_source(egui::scroll_area::ScrollSource {
                                    mouse_wheel: true,
                                    scroll_bar: true,
                                    ..egui::scroll_area::ScrollSource::NONE
                                })
                                .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
                                .show(ui, |ui| {
                                    let inner_side_w = (scroll_w - 12.0).max(100.0);
                                    ui.set_width(inner_side_w);
                                    ui.set_max_width(inner_side_w);
                                    render_live_sidebar(ui, pw, state, tokens, meta, intents);
                                });
                        });
                });
            });
        },
        |ui, footer_state, meta, intents| {
            ui.horizontal(|ui| {
                if render_modal_action_button(ui, tokens, meta, "modal.back", "← Back", false, false, &can_back) {
                    if is_edit_mode {
                        let mut prev = pw.clone();
                        if prev.go_back().is_ok() {
                            intents.push(UiIntent::UpdatePowerWizardState(Box::new(prev)));
                        }
                    } else {
                        intents.push(UiIntent::CommitPowerWizard { action: String::from("back") });
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if is_edit_mode {
                        if render_modal_action_button(ui, tokens, meta, "modal.ok", tr(locale, "btn.ok"), true, false, &can_ok_edit) {
                            reset_results_transient_state(footer_state);
                            intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                        }
                        if pw.stage != PowerWizardStage::Results
                            && render_modal_action_button(ui, tokens, meta, "modal.next", "Next →", false, false, &can_next)
                        {
                            let mut next = pw.clone();
                            if next.advance().is_ok() {
                                intents.push(UiIntent::UpdatePowerWizardState(Box::new(next)));
                            }
                        }
                    } else if pw.stage == PowerWizardStage::Results {
                        if render_modal_action_button(ui, tokens, meta, "modal.ok", tr(locale, "w6.view.btn.create"), true, false, &can_create) {
                            reset_results_transient_state(footer_state);
                            intents.push(UiIntent::CommitPowerWizard { action: String::from("create") });
                        }
                    } else if render_modal_action_button(ui, tokens, meta, "modal.next", "Next →", true, false, &can_next) {
                        intents.push(UiIntent::CommitPowerWizard { action: String::from("next") });
                    }
                    if render_modal_action_button(
                        ui,
                        tokens,
                        meta,
                        "modal.cancel",
                        tr(locale, "btn.cancel"),
                        false,
                        false,
                        &ControlEnablement::enabled(),
                    ) {
                        reset_results_transient_state(footer_state);
                        if is_edit_mode {
                            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                        } else {
                            intents.push(UiIntent::CommitPowerWizard { action: String::from("cancel") });
                        }
                    }
                });
            });
        },
    );

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        reset_results_transient_state(state);
        if is_edit_mode {
            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        } else {
            intents.push(UiIntent::CommitPowerWizard { action: String::from("cancel") });
        }
    } else if !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
    {
        if is_edit_mode {
            if can_ok_edit.enabled {
                reset_results_transient_state(state);
                intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
            }
        } else if pw.stage == PowerWizardStage::Results {
            if can_create.enabled {
                reset_results_transient_state(state);
                intents.push(UiIntent::CommitPowerWizard { action: String::from("create") });
            }
        } else if can_next.enabled {
            intents.push(UiIntent::CommitPowerWizard { action: String::from("next") });
        }
    }

    capture
}

fn format_power_banner(pw: &PowerWizardState) -> String {
    if let Some(res) = &pw.result {
        let mut s = format!(
            "{}  |  N/group = {} (Total N = {})  |  Power = {:.1}%  |  Effect = {:.3}",
            res.family.label(),
            res.n_per_group,
            res.total_n,
            res.achieved_power * 100.0,
            res.effect_size
        );
        if let Some(n2) = res.n_group2
            && n2 != res.n_per_group
        {
            s.push_str(&format!(" (n₂={n2})"));
        }
        s
    } else if let Some(err) = pw.validation_error.as_deref() {
        format!("{}  |  Error: {err}", pw.family.label())
    } else {
        format!("{}  |  α = {:.3}  |  Target Power = {:.0}%", pw.family.label(), pw.alpha, pw.target_power * 100.0)
    }
}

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

fn render_power_stage_stepper(ui: &mut Ui, pw: &PowerWizardState, tokens: &Tokens, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    let can_advance = pw.can_advance().is_ok();
    let stage_keys = ["pw.stage.1", "pw.stage.2", "pw.stage.3", "pw.stage.4"];
    if let Some(stage) = form.segmented_row(PowerWizardStage::ALL.iter().enumerate().map(|(idx, &stage)| {
        let en = if stage.index() <= pw.stage.index() || can_advance {
            ControlEnablement::enabled()
        } else {
            ControlEnablement::disabled(pw.can_advance().err().unwrap_or_else(|| String::from("Complete current stage parameters first.")))
        };
        SegmentItem::new(format!("power.stage.{}", idx + 1), tr(tokens.locale, stage_keys[idx]), stage, pw.stage == stage).with_enablement(en)
    })) {
        let mut next = pw.clone();
        if next.step_to_stage(stage).is_ok() {
            intents.push(UiIntent::UpdatePowerWizardState(Box::new(next)));
        }
    }
}

fn render_stage1_design(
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
    form.section_title_with_tooltip(
        tr(tokens.locale, "pw.section.solve_target"),
        "Choose which quantity to solve for: required sample size (N), achieved power (1 - beta), or minimum detectable effect.",
    );
    if let Some(target) = form.segmented_row([
        SegmentItem::new("power.solve.sample_size", "Sample Size (N)", PowerSolveTarget::SampleSize, pw.solve_target == PowerSolveTarget::SampleSize),
        SegmentItem::new("power.solve.power", "Power (1 - β)", PowerSolveTarget::Power, pw.solve_target == PowerSolveTarget::Power),
        SegmentItem::new(
            "power.solve.effect",
            "Detectable Effect",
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
    if render_modal_action_button(form.ui, tokens, form.meta, "power.compute_defaults", "Compute Immediately with Defaults →", false, false, &en) {
        let mut next = pw.clone();
        if next.recalculate().is_ok() {
            next.stage = PowerWizardStage::Results;
            state.results_tab = PowerResultsSubTab::NarrativeReport;
        }
        intents.push(UiIntent::UpdatePowerWizardState(Box::new(next)));
    }
}

struct PilotStepperCfg<'a> {
    id_prefix: &'a str,
    label: &'a str,
    value_text: &'a str,
    derive_eff: bool,
}

fn render_pilot_stepper(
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

fn render_stage2_log_rank_inputs(form: &mut FormCtx<'_>, pw: &PowerWizardState, intents: &mut PendingUiIntents) {
    let s_hr =
        form.stepper_row(StepperRowSpec::new("power.pilot.hr", tr(form.tokens.locale, "pw.pilot.hr"), &format!("{:.2}", pw.survival_hazard_ratio)));
    if s_hr != 0 {
        edit_power_state(pw, intents, |next| {
            next.survival_hazard_ratio = (next.survival_hazard_ratio + f64::from(s_hr) * 0.05).clamp_or_lo(0.10, 5.0);
            next.sync_survival_proportions();
        });
    }
    let s_ev = form.stepper_row(StepperRowSpec::new(
        "power.pilot.evprob",
        tr(form.tokens.locale, "pw.pilot.evprob"),
        &format!("{:.2}", pw.survival_event_prob),
    ));
    if s_ev != 0 {
        edit_power_state(pw, intents, |next| {
            next.survival_event_prob = (next.survival_event_prob + f64::from(s_ev) * 0.05).clamp_or_lo(0.05, 0.95);
            next.sync_survival_proportions();
        });
    }
}

fn render_stage2_paired_t_inputs(form: &mut FormCtx<'_>, pw: &PowerWizardState, intents: &mut PendingUiIntents) {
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
    let mean_diff_str = format!("{:.2}", pw.mean_diff);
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
        |next, d| {
            next.mean_diff = (next.mean_diff + f64::from(d) * 0.5).max(0.05);
            next.pilot_mean2 = next.pilot_mean1 + next.mean_diff;
        },
    );
    if pw.effect_mode == PowerEffectInputMode::PairedDiffDirect {
        let paired_sd_str = format!("{:.2}", pw.paired_sd_diff);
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
        let sd_str = format!("{:.2}", pw.sd);
        render_pilot_stepper(
            form,
            pw,
            PilotStepperCfg { id_prefix: "power.pilot.sd", label: tr(locale, "pw.pilot.per_cond_sd"), value_text: &sd_str, derive_eff: true },
            intents,
            |next, d| {
                next.sd = (next.sd + f64::from(d) * 0.5).max(0.05);
            },
        );
        let corr_str = format!("{:.2}", pw.within_pair_correlation);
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

fn render_stage2_anova_inputs(form: &mut FormCtx<'_>, pw: &PowerWizardState, intents: &mut PendingUiIntents) {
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
            let val = format!("{g_val:.2}");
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
    let sd_str = format!("{:.2}", pw.sd);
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

fn render_stage2_regression_inputs(form: &mut FormCtx<'_>, pw: &PowerWizardState, intents: &mut PendingUiIntents) {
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
        let r2_str = format!("{:.3}", pw.r_squared);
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
    let b1_str = format!("{:.2}", pw.beta1);
    render_pilot_stepper(
        form,
        pw,
        PilotStepperCfg { id_prefix: "power.pilot.beta1", label: tr(locale, "pw.pilot.slope"), value_text: &b1_str, derive_eff: true },
        intents,
        |next, d| {
            next.beta1 = (next.beta1 + f64::from(d) * 0.2).max(0.05);
            next.effect_mode = PowerEffectInputMode::RegressionSlope;
        },
    );
    let sx_str = format!("{:.2}", pw.sigma_x);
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
    let se_str = format!("{:.2}", pw.sigma_eps);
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

fn render_stage2_effect(
    ui: &mut Ui,
    app: &UiApp,
    pw: &PowerWizardState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        tr(tokens.locale, "pw.sec.effect_pilot"),
        "Enter the expected effect size directly or estimate it from pilot means, standard deviations, or proportions.",
    );
    if let Some(use_direct) = form.segmented_row([
        SegmentItem::new("power.effect_mode.pilot", "Pilot Data Inputs", false, pw.effect_mode != PowerEffectInputMode::Standardized),
        SegmentItem::new("power.effect_mode.direct", "Direct Standardized Effect", true, pw.effect_mode == PowerEffectInputMode::Standardized),
    ]) {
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
                {
                    next.pilot_mean2 = next.pilot_mean1 + next.mean_diff;
                } else if next.family == PowerTestFamily::OneWayAnova {
                    sync_anova_group_means(next);
                }
            }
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
            next.standardized_effect = eff;
            next.effect_mode = PowerEffectInputMode::Standardized;
            if matches!(next.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT) {
                next.mean_diff = eff * next.sd.max(0.01);
                next.pilot_mean2 = next.pilot_mean1 + next.mean_diff;
            } else if next.family == PowerTestFamily::LogRankSurvival || (next.family == PowerTestFamily::TwoProportions && next.survival_log_rank) {
                next.survival_hazard_ratio = match k {
                    "small" => 0.82,
                    "medium" => 0.65,
                    _ => 0.48,
                };
                next.sync_survival_proportions();
            } else if next.family == PowerTestFamily::TwoProportions {
                next.p1 = 0.30;
                next.p2 = match k {
                    "small" => 0.40,
                    "medium" => 0.54,
                    _ => 0.68,
                };
                next.effect_mode = PowerEffectInputMode::Proportions;
            } else if next.family == PowerTestFamily::SimpleLinearRegression {
                next.r_squared = eff / (1.0 + eff);
            }
        });
    }

    form.ui.add_space(6.0);
    let _ = app;
    let eff = pw.derived_standardized_effect().unwrap_or(pw.standardized_effect);
    if pw.effect_mode == PowerEffectInputMode::Standardized {
        let eff_str = format!("{:.3}", pw.standardized_effect);
        render_pilot_stepper(
            &mut form,
            pw,
            PilotStepperCfg { id_prefix: "power.pilot.std", label: pw.family.default_effect_label(), value_text: &eff_str, derive_eff: false },
            intents,
            |next, d| {
                next.standardized_effect = (next.standardized_effect + f64::from(d) * 0.05).clamp_or_lo(0.05, 5.0);
            },
        );
    } else {
        match pw.family {
            PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::OneSampleT => {
                let md_str = format!("{:.2}", pw.mean_diff);
                render_pilot_stepper(
                    &mut form,
                    pw,
                    PilotStepperCfg {
                        id_prefix: "power.pilot.mean_diff",
                        label: tr(tokens.locale, "pw.pilot.mean_diff"),
                        value_text: &md_str,
                        derive_eff: true,
                    },
                    intents,
                    |next, d| {
                        next.mean_diff = (next.mean_diff + f64::from(d) * 0.5).max(0.05);
                        next.pilot_mean2 = next.pilot_mean1 + next.mean_diff;
                    },
                );
                let sd_str = format!("{:.2}", pw.sd);
                render_pilot_stepper(
                    &mut form,
                    pw,
                    PilotStepperCfg {
                        id_prefix: "power.pilot.sd",
                        label: tr(tokens.locale, "pw.pilot.common_sd"),
                        value_text: &sd_str,
                        derive_eff: true,
                    },
                    intents,
                    |next, d| {
                        next.sd = (next.sd + f64::from(d) * 0.5).max(0.05);
                    },
                );
            }
            PowerTestFamily::TwoSamplePairedT => render_stage2_paired_t_inputs(&mut form, pw, intents),
            PowerTestFamily::OneWayAnova => render_stage2_anova_inputs(&mut form, pw, intents),
            PowerTestFamily::LogRankSurvival => render_stage2_log_rank_inputs(&mut form, pw, intents),
            PowerTestFamily::TwoProportions if pw.survival_log_rank => render_stage2_log_rank_inputs(&mut form, pw, intents),
            PowerTestFamily::TwoProportions => {
                let p1_str = format!("{:.2}", pw.p1);
                render_pilot_stepper(
                    &mut form,
                    pw,
                    PilotStepperCfg { id_prefix: "power.pilot.p1", label: tr(tokens.locale, "pw.pilot.p1"), value_text: &p1_str, derive_eff: false },
                    intents,
                    |next, d| {
                        next.p1 = (next.p1 + f64::from(d) * 0.05).clamp_or_lo(0.02, 0.98);
                    },
                );
                let p2_str = format!("{:.2}", pw.p2);
                render_pilot_stepper(
                    &mut form,
                    pw,
                    PilotStepperCfg { id_prefix: "power.pilot.p2", label: tr(tokens.locale, "pw.pilot.p2"), value_text: &p2_str, derive_eff: false },
                    intents,
                    |next, d| {
                        next.p2 = (next.p2 + f64::from(d) * 0.05).clamp_or_lo(0.02, 0.98);
                    },
                );
            }
            PowerTestFamily::SimpleLinearRegression => render_stage2_regression_inputs(&mut form, pw, intents),
            PowerTestFamily::Correlation | PowerTestFamily::ChiSquare => {
                let hi = if pw.family == PowerTestFamily::Correlation { 0.95 } else { 5.0 };
                let eff_str = format!("{:.3}", pw.standardized_effect);
                render_pilot_stepper(
                    &mut form,
                    pw,
                    PilotStepperCfg {
                        id_prefix: "power.pilot.std",
                        label: pw.family.default_effect_label(),
                        value_text: &eff_str,
                        derive_eff: false,
                    },
                    intents,
                    move |next, d| {
                        next.standardized_effect = (next.standardized_effect + f64::from(d) * 0.05).clamp_or_lo(0.05, hi);
                    },
                );
            }
        }
    }

    form.ui.add_space(6.0);
    render_clipped_text(
        form.ui,
        form.meta,
        ClippedTextSpec {
            widget_id: "power.effect.derived_summary",
            role: "status",
            text: &format!("Derived Standardized {}: {eff:.3}", pw.family.default_effect_label()),
            font_size: 12.0,
            color: tokens.text_strong,
            z_layer: ZLayer::ModalDialog,
            tooltip: None,
            record_meta: true,
        },
    );
}

fn render_stage3_alpha_power(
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
        edit_power_state(pw, intents, |next| next.two_tailed = two_tailed);
    }

    if !pw.two_tailed
        && one_en.enabled
        && let Some(greater) = form.segmented_row([
            SegmentItem::new("power.tail.greater", "H₁ > 0 (Greater)", true, pw.one_sided_greater),
            SegmentItem::new("power.tail.less", "H₁ < 0 (Less)", false, !pw.one_sided_greater),
        ])
    {
        edit_power_state(pw, intents, |next| next.one_sided_greater = greater);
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
    if let Some(val) = tick_slider(
        form.ui,
        form.tokens,
        form.meta,
        &TickSliderSpec {
            widget_id: "power.stage3.power_slider",
            label: "Target Power (1 - β)",
            value: pw.target_power,
            min: 0.50,
            max: 0.99,
            step: 0.01,
            value_text: &pwr_val_text,
            ticks: &pwr_stops,
            width: None,
            compact: false,
            enabled: true,
            disabled_reason: None,
            tooltip: Some("Target statistical power (1 - β) from 50% to 99%"),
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

fn render_stage4_results(
    ui: &mut Ui,
    app: &UiApp,
    pw: &PowerWizardState,
    state: &mut PowerStudioEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    if let Some(tab) = form.segmented_row([
        SegmentItem::new(
            "power.tab.narrative",
            "Narrative Report",
            PowerResultsSubTab::NarrativeReport,
            state.results_tab == PowerResultsSubTab::NarrativeReport,
        ),
        SegmentItem::new("power.tab.curve", "Power Curve", PowerResultsSubTab::PowerCurve, state.results_tab == PowerResultsSubTab::PowerCurve),
        SegmentItem::new(
            "power.tab.sensitivity",
            "Sensitivity Matrix",
            PowerResultsSubTab::SensitivityMatrix,
            state.results_tab == PowerResultsSubTab::SensitivityMatrix,
        ),
    ]) {
        state.results_tab = tab;
    }
    form.ui.add_space(6.0);

    let Some(res) = &pw.result else {
        if let Some(err) = pw.validation_error.as_deref() {
            let resp = form.ui.add(egui::Label::new(egui::RichText::new(err).color(tokens.link_red)).wrap().selectable(true));
            form.record_response(
                &resp,
                crate::egui_shell::FrameInspectEntryInput::new("power.validation_error", "status", err).value(Some(json!(err))),
            );
        } else {
            form.ui.label(tr(tokens.locale, "pw.solving"));
        }
        return;
    };

    match state.results_tab {
        PowerResultsSubTab::NarrativeReport => {
            let narrative = build_narrative_paragraph(pw, res);
            if state.last_copied_narrative.as_deref() != Some(narrative.as_str()) {
                state.narrative_copied = false;
            }
            egui::Frame::NONE
                .fill(tokens.panel_bg)
                .stroke(Stroke::new(1.0, tokens.border))
                .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
                .inner_margin(Vec2::new(10.0, 8.0))
                .show(form.ui, |ui| {
                    let mut card = FormCtx::modal(ui, tokens, form.meta);
                    card.ui.label(
                        egui::RichText::new("Methods & Sample Size Narrative")
                            .font(crate::egui_shell::fonts::section_heading_font_id(card.ui.ctx(), tokens))
                            .strong()
                            .color(tokens.text_strong),
                    );
                    card.ui.add_space(4.0);
                    let resp = card.ui.label(egui::RichText::new(&narrative).color(tokens.text_primary));
                    card.record_response(
                        &resp,
                        crate::egui_shell::FrameInspectEntryInput::new("power.narrative.text", "label", &narrative).value(Some(json!(narrative))),
                    );
                });
            form.ui.add_space(6.0);
            if render_modal_action_button(
                form.ui,
                tokens,
                form.meta,
                "power.copy_narrative",
                if state.narrative_copied { "Copied to Clipboard ✓" } else { "Copy Narrative Report" },
                false,
                state.narrative_copied,
                &ControlEnablement::enabled(),
            ) {
                match app.write_clipboard_text(&narrative) {
                    Ok(status) if status.available => {
                        state.narrative_copied = true;
                        state.last_copied_narrative = Some(narrative);
                        state.narrative_copy_error = None;
                    }
                    Ok(status) => {
                        state.narrative_copied = false;
                        state.last_copied_narrative = None;
                        let detail = if status.detail.trim().is_empty() { "OS clipboard unavailable" } else { status.detail.as_str() };
                        state.narrative_copy_error = Some(format!("Could not copy narrative report to OS clipboard ({detail})."));
                    }
                    Err(err) => {
                        state.narrative_copied = false;
                        state.last_copied_narrative = None;
                        state.narrative_copy_error = Some(format!("Failed to copy narrative report to OS clipboard: {err}"));
                    }
                }
            }
            if let Some(copy_err) = state.narrative_copy_error.as_deref() {
                form.ui.add_space(4.0);
                let err_resp = form.ui.label(egui::RichText::new(copy_err).color(tokens.error).size(tokens.metrics.font_ui_section_pt));
                form.record_response(
                    &err_resp,
                    crate::egui_shell::FrameInspectEntryInput::new("power.copy_narrative.error", "status", copy_err).value(Some(json!(copy_err))),
                );
            }
        }
        PowerResultsSubTab::PowerCurve => {
            render_power_curve_plot(&mut form, res, state);
        }
        PowerResultsSubTab::SensitivityMatrix => {
            render_sensitivity_matrix_table(&mut form, pw, res, intents);
        }
    }
}

fn render_power_curve_plot(form: &mut FormCtx<'_>, res: &PowerAnalysisResult, state: &mut PowerStudioEguiState) {
    let tokens = form.tokens;
    form.section_title_with_tooltip(
        "Interactive Power vs. Sample Size Curve",
        "Visualizes how statistical power scales with sample size; hover points to inspect exact N and power pairs.",
    );
    let w = form.ui.available_width().clamp_or_lo(200.0, 560.0);
    let h = 210.0_f32;
    let (rect, resp) = form.ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    form.ui.painter().rect_filled(rect, CornerRadius::same(6), tokens.panel_bg);
    form.ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, tokens.border), StrokeKind::Inside);

    let plot = Rect::from_min_max(Pos2::new(rect.left() + 38.0, rect.top() + 14.0), Pos2::new(rect.right() - 14.0, rect.bottom() - 24.0));
    form.ui.painter().line_segment([plot.left_bottom(), plot.right_bottom()], Stroke::new(1.0, tokens.text_muted));
    form.ui.painter().line_segment([plot.left_top(), plot.left_bottom()], Stroke::new(1.0, tokens.text_muted));

    let min_n = res.power_curve.first().map_or(2.0, |p| p.n).max(1.0);
    let max_n = res.power_curve.last().map_or((res.n_per_group as f64 * 2.0).max(20.0), |p| p.n).max(min_n + 1.0);
    let to_screen = |n: f64, pwr: f64| -> Pos2 {
        let fx = ((n - min_n) / (max_n - min_n)).clamp_or_lo(0.0, 1.0) as f32;
        let fy = pwr.clamp_or_lo(0.0, 1.0) as f32;
        Pos2::new(plot.left() + fx * plot.width(), plot.bottom() - fy * plot.height())
    };

    // Target power horizontal threshold
    if let Some(tp) = res.target_power {
        let y_tp = plot.bottom() - (tp.clamp_or_lo(0.0, 1.0) as f32) * plot.height();
        form.ui.painter().line_segment([Pos2::new(plot.left(), y_tp), Pos2::new(plot.right(), y_tp)], Stroke::new(1.0, tokens.accent));
    }

    // Power curve polyline
    if res.power_curve.len() >= 2 {
        let pts: Vec<Pos2> = res.power_curve.iter().map(|pt| to_screen(pt.n, pt.power)).collect();
        form.ui.painter().add(egui::Shape::line(pts, Stroke::new(2.2, tokens.accent)));
    }

    // Solved (n_per_group, achieved_power) focal dot
    let solved_pt = to_screen(res.n_per_group as f64, res.achieved_power);
    form.ui.painter().circle_filled(solved_pt, 4.5, tokens.accent);

    // Interactive pointer crosshair hover
    let mut hover_desc = format!("Solved: N = {}, Power = {:.1}%", res.n_per_group, res.achieved_power * 100.0);
    if let Some(pos) = resp.hover_pos().filter(|p| plot.contains(*p)) {
        let frac = ((pos.x - plot.left()) / plot.width().max(1.0)).clamp_or_lo(0.0, 1.0);
        let n_hover = min_n + f64::from(frac) * (max_n - min_n);
        let nearest = res.power_curve.iter().min_by(|a, b| (a.n - n_hover).abs().total_cmp(&(b.n - n_hover).abs()));
        if let Some(pt) = nearest {
            let hp = to_screen(pt.n, pt.power);
            state.hover_n = Some(pt.n.round().max(1.0) as u32);
            form.ui.painter().line_segment([Pos2::new(hp.x, plot.top()), Pos2::new(hp.x, plot.bottom())], Stroke::new(1.0, tokens.border));
            form.ui.painter().circle_filled(hp, 4.0, tokens.link_blue);
            hover_desc = format!("N = {:.0}, Power = {:.1}%", pt.n, pt.power * 100.0);
        }
    }

    form.ui.painter().text(
        Pos2::new(plot.right(), plot.top() + 2.0),
        Align2::RIGHT_TOP,
        &hover_desc,
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_strong,
    );
    form.ui.painter().text(
        Pos2::new(plot.left(), plot.bottom() + 4.0),
        Align2::LEFT_TOP,
        format!("N={min_n:.0}"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
    );
    form.ui.painter().text(
        Pos2::new(plot.right(), plot.bottom() + 4.0),
        Align2::RIGHT_TOP,
        format!("N={max_n:.0}"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
    );

    form.record_response(
        &resp,
        crate::egui_shell::FrameInspectEntryInput::new("power.curve_hover", "image", &hover_desc)
            .value(Some(json!({ "hover_n": state.hover_n, "sensitivity_len": res.sensitivity_table.len() }))),
    );
}

fn render_sensitivity_matrix_table(form: &mut FormCtx<'_>, pw: &PowerWizardState, res: &PowerAnalysisResult, intents: &mut PendingUiIntents) {
    let tokens = form.tokens;
    let en = ControlEnablement::enabled();
    form.section_title_with_tooltip(
        tr(tokens.locale, "pw.section.sensitivity"),
        "Explore how required sample size or power shifts across a range of plausible effect sizes or dropout rates.",
    );
    egui::Grid::new("power_sensitivity_grid").striped(true).num_columns(5).show(form.ui, |ui| {
        let mut grid_form = FormCtx::modal(ui, tokens, form.meta);
        for hdr in ["α", "Power", "N/grp", "Total N", "Select"] {
            grid_form
                .ui
                .label(egui::RichText::new(hdr).font(super::fonts::section_heading_font_id(grid_form.ui.ctx(), tokens)).color(tokens.text_strong));
        }
        grid_form.ui.end_row();
        for (idx, cell) in res.sensitivity_table.iter().enumerate() {
            grid_form.ui.label(egui::RichText::new(format!("{:.3}", cell.alpha)).size(tokens.metrics.font_ui_body_pt));
            grid_form.ui.label(egui::RichText::new(format!("{:.0}%", cell.target_power * 100.0)).size(tokens.metrics.font_ui_body_pt));
            grid_form.ui.label(egui::RichText::new(cell.sample_size.to_string()).size(tokens.metrics.font_ui_body_pt));
            grid_form.ui.label(egui::RichText::new(cell.total_n.to_string()).size(tokens.metrics.font_ui_body_pt));
            let active = (pw.alpha - cell.alpha).abs() < 1e-4 && (pw.target_power - cell.target_power).abs() < 1e-3;
            if grid_form.modal_seg_btn(&format!("power.sensitivity.row.{idx}"), "Apply", active, &en) {
                edit_power_state(pw, intents, |next| {
                    next.alpha = cell.alpha;
                    next.target_power = cell.target_power;
                });
            }
            grid_form.ui.end_row();
        }
    });
}

fn render_live_sidebar(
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

/// Format the human-readable methods paragraph for the active power calculation result.
#[must_use]
pub fn build_narrative_paragraph(pw: &PowerWizardState, res: &PowerAnalysisResult) -> String {
    let tail = if pw.two_tailed { "two-tailed" } else { "one-tailed" };
    match pw.solve_target {
        PowerSolveTarget::SampleSize => format!(
            "For a {} {} test at α = {:.3} targeting {:.1}% statistical power with standardized effect {} = {:.3}, a required sample size of {} per group (total N = {}) achieves {:.1}% power (critical threshold = {:.3}).",
            tail,
            res.family.label(),
            res.alpha,
            pw.target_power * 100.0,
            pw.family.default_effect_label(),
            res.effect_size,
            res.n_per_group,
            res.total_n,
            res.achieved_power * 100.0,
            res.critical_value,
        ),
        PowerSolveTarget::Power => format!(
            "For a {} {} test at α = {:.3} with a fixed sample size of {} per group (total N = {}) and standardized effect {} = {:.3}, the achieved statistical power is {:.1}% (critical threshold = {:.3}).",
            tail,
            res.family.label(),
            res.alpha,
            res.n_per_group,
            res.total_n,
            pw.family.default_effect_label(),
            res.effect_size,
            res.achieved_power * 100.0,
            res.critical_value,
        ),
        PowerSolveTarget::DetectableEffect => format!(
            "For a {} {} test at α = {:.3} targeting {:.1}% power with {} per group (total N = {}), the minimum detectable standardized effect is {} = {:.3} (critical threshold = {:.3}).",
            tail,
            res.family.label(),
            res.alpha,
            pw.target_power * 100.0,
            res.n_per_group,
            res.total_n,
            pw.family.default_effect_label(),
            res.effect_size,
            res.critical_value,
        ),
    }
}

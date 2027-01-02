//! Four-stage `Power & Sample Size Studio` (`65%` left 3-tab narrative/curve/sensitivity matrix +
//! `35%` live sensitivity sidebar) in `egui 0.37` (`R15.4`, `gui-layout-spec.md` §8.13).

mod inputs;
mod results;
mod retrodesign;
mod sidebar;
mod stages;

use curvebook_doc::AnalysisKind;
use curvebook_stats::power::{PowerSolveTarget, PowerTestFamily};
use egui::{Context, CornerRadius, Key, Modifiers, Stroke, Ui, Vec2, scroll_area::ScrollBarVisibility};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::grid_view::format_localized_draft_f64;
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::{ControlEnablement, evaluate_dialog_button};
use crate::power_wizard::{PowerEffectInputMode, PowerWizardStage, PowerWizardState, without_rounding_dust};

use super::form_ctx::{FormCtx, SegmentItem};
use super::inspect_bridge::ModalCaptureReport;
use super::stats_modals::{AnalysisModalHost, ModalActionButtonSpec, render_method_reference_panel, render_modal_action_button, show_analysis_modal};
use super::ui_kit::ModalShellSpec;
use super::unit_spinners::{ScrubUnitFieldState, ScrubUnitKind};
use super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

pub use inputs::sync_anova_group_means;
pub(crate) use inputs::{apply_typed_allocation_ratio, apply_typed_effect_value};
pub use results::build_narrative_paragraph;

use results::render_stage4_results;
use sidebar::render_live_sidebar;
use stages::{render_stage1_design, render_stage2_effect, render_stage3_alpha_power};

/// Clone `pw`, mutate it, and enqueue [`UiIntent::UpdatePowerWizardState`] (solved once in the executor).
fn edit_power_state(pw: &PowerWizardState, intents: &mut PendingUiIntents, mutate: impl FnOnce(&mut PowerWizardState)) {
    let mut next = pw.clone();
    mutate(&mut next);
    intents.push(UiIntent::UpdatePowerWizardState(Box::new(next)));
}

/// Four tabs rendered inside the `65%` Stage 4 results pane of `Power & Sample Size Studio`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PowerResultsSubTab {
    #[default]
    NarrativeReport,
    PowerCurve,
    SensitivityMatrix,
    DesignAnalysis,
}

/// Render a calm, non-error next-step guidance card inside Power Studio (`SP11.1`).
pub(super) fn render_calm_next_step_card(form: &mut FormCtx<'_>, widget_id: &str, message: &str, hint: Option<&str>) {
    let tokens = form.tokens;
    let m = tokens.metrics;
    egui::Frame::NONE
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(m.stroke_thin_pt, tokens.border))
        .corner_radius(CornerRadius::same(m.radius_md))
        .inner_margin(Vec2::new(m.space_md, m.space_sm))
        .show(form.ui, |ui| {
            let mut card = FormCtx::modal(ui, tokens, form.meta);
            let resp = card.ui.add(egui::Label::new(egui::RichText::new(message).color(tokens.text_primary)).wrap());
            let ak_label = match hint {
                Some(h) if !h.trim().is_empty() => format!("{message} {h}"),
                _ => message.to_owned(),
            };
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, ak_label.clone()));
            card.record_if_visible(
                &resp,
                crate::egui_shell::FrameInspectEntryInput::new(widget_id, "status", message).value(Some(serde_json::json!(message))),
            );
            if let Some(sub) = hint
                && !sub.trim().is_empty()
            {
                card.ui.add_space(m.space_xs);
                card.ui.add(egui::Label::new(egui::RichText::new(sub).small().color(tokens.text_muted)).wrap());
            }
        });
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
    pub last_open_session_seq: u64,
    pub last_standalone_open_seq: u64,
    pub retrodesign_x_axis_is_n: bool,
    pub retrodesign_errors: std::collections::BTreeMap<String, String>,
    pub retrodesign_open_generation: u64,
    pub effect_input_errors: std::collections::BTreeMap<String, String>,
    pub effect_input_generation: u64,
    /// Plan shape behind the visible input rows; typed drafts and their errors belong to one shape.
    pub last_effect_context: Option<(PowerTestFamily, PowerEffectInputMode, PowerSolveTarget, PowerWizardStage)>,
    pub show_method_reference: bool,
    pub method_reference_focus: Option<crate::egui_shell::ui_kit::MethodReferenceDrillUp>,
}

/// Clear transient Results sub-tab, spinner editing/drag state, and validation drafts when the modal closes or commits.
pub(crate) fn reset_results_transient_state(state: &mut PowerStudioEguiState) {
    state.results_tab = PowerResultsSubTab::default();
    state.alpha_spinner = ScrubUnitFieldState::new(ScrubUnitKind::Generic);
    state.alpha_spinner.refuse_out_of_range = true;
    state.power_spinner = ScrubUnitFieldState::new(ScrubUnitKind::Percent);
    state.power_spinner.refuse_out_of_range = true;
    state.hover_n = None;
    state.narrative_copied = false;
    state.last_copied_narrative = None;
    state.narrative_copy_error = None;
    state.last_edit_result_sheet_id = None;
    state.retrodesign_x_axis_is_n = false;
    state.retrodesign_errors.clear();
    state.retrodesign_open_generation = state.retrodesign_open_generation.wrapping_add(1);
    state.effect_input_errors.clear();
    state.effect_input_generation = state.effect_input_generation.wrapping_add(1);
    state.last_effect_context = None;
    state.show_method_reference = false;
    state.method_reference_focus = None;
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
        state.alpha_spinner.refuse_out_of_range = true;
    }
    if state.power_spinner.unit != ScrubUnitKind::Percent {
        state.power_spinner = ScrubUnitFieldState::new(ScrubUnitKind::Percent);
        state.power_spinner.refuse_out_of_range = true;
    }

    if let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &app.canvas_dialogs.active_dialog {
        let ep_seq = app.canvas_dialogs.edit_params.open_session_seq;
        if state.last_edit_result_sheet_id.as_ref() != Some(result_sheet_id) || state.last_open_session_seq != ep_seq {
            reset_results_transient_state(state);
            state.last_edit_result_sheet_id = Some(result_sheet_id.clone());
            state.last_open_session_seq = ep_seq;
        }
    } else {
        let standalone_seq = app.canvas_dialogs.power_wizard.standalone_open_seq();
        if state.last_edit_result_sheet_id.take().is_some() || state.last_standalone_open_seq != standalone_seq {
            reset_results_transient_state(state);
            state.last_standalone_open_seq = standalone_seq;
        }
    }

    let is_edit_mode = matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. });
    let pw = &app.canvas_dialogs.power_wizard;
    let effect_context = Some((pw.family, pw.effect_mode, pw.solve_target, pw.stage));
    if state.last_effect_context != effect_context {
        state.last_effect_context = effect_context;
        state.effect_input_errors.clear();
        state.effect_input_generation = state.effect_input_generation.wrapping_add(1);
    }
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "w6.view.modal.power_and_sample_size");
    let first_effect_err = state.effect_input_errors.values().next().cloned();
    let solved_summary = format_power_banner(pw, first_effect_err.as_deref(), &app.locale_preset);
    let first_retro_err = state.retrodesign_errors.values().next().cloned();
    let can_next_base = if is_edit_mode {
        if pw.stage.next().is_none() {
            ControlEnablement::disabled("Already on the final Stage 4 (Results).")
        } else if let Err(reason) = pw.can_advance() {
            ControlEnablement::disabled(reason)
        } else {
            ControlEnablement::enabled()
        }
    } else {
        evaluate_dialog_button(&app.canvas_dialogs, app.document(), "next").unwrap_or_else(ControlEnablement::enabled)
    };
    let can_next = match first_effect_err.as_ref() {
        Some(err) if matches!(pw.stage, PowerWizardStage::ExperimentDesign | PowerWizardStage::EffectSize) && can_next_base.enabled => {
            ControlEnablement::disabled(err.clone())
        }
        _ => can_next_base,
    };
    let can_back = if is_edit_mode {
        if pw.stage.prev().is_some() { ControlEnablement::enabled() } else { ControlEnablement::disabled("Already on the first stage.") }
    } else {
        evaluate_dialog_button(&app.canvas_dialogs, app.document(), "back").unwrap_or_else(ControlEnablement::enabled)
    };
    let first_input_err = first_effect_err.as_ref().or(first_retro_err.as_ref());
    let can_create_base = evaluate_dialog_button(&app.canvas_dialogs, app.document(), "create").unwrap_or_else(ControlEnablement::enabled);
    let can_create = match first_input_err {
        Some(err) if can_create_base.enabled => ControlEnablement::disabled(err.clone()),
        _ => can_create_base,
    };
    let can_ok_edit = if let Some(prompt) = pw.awaiting_effect_prompt() {
        ControlEnablement::disabled(prompt)
    } else if let Some(ref err) = pw.validation_error {
        ControlEnablement::disabled(err.clone())
    } else if let Some(err) = first_input_err {
        ControlEnablement::disabled(err.clone())
    } else if pw.result.is_none() {
        ControlEnablement::disabled("Power calculation has no valid solved result.")
    } else {
        ControlEnablement::enabled()
    };

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, app, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.power_and_sample_size", title, 880.0, 670.0)
            .with_banner(Some(&solved_summary), "power.status_banner")
            .with_body_scroll(false)
            .with_footer_reserve(42.0),
        |ui, state, meta, intents| {
            ui.add_space(4.0);
            render_power_stage_stepper(ui, pw, state, tokens, meta, intents);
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
                            if state.show_method_reference {
                                let focus = state.method_reference_focus.clone();
                                render_method_reference_panel(
                                    ui,
                                    tokens,
                                    meta,
                                    locale,
                                    "Cohen (1988), Fleiss, Levin & Paik (2003), Schoenfeld (1983), Freedman (1982), and Gelman & Carlin (2014) retrodesign.",
                                    focus.as_ref(),
                                    &mut state.show_method_reference,
                                );
                                if !state.show_method_reference {
                                    state.method_reference_focus = None;
                                }
                                ui.add_space(tokens.metrics.space_sm);
                            }
                            match pw.stage {
                                PowerWizardStage::ExperimentDesign => render_stage1_design(ui, app, pw, state, tokens, meta, intents),
                                PowerWizardStage::EffectSize => render_stage2_effect(ui, app, pw, state, tokens, meta, intents),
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
                                    render_live_sidebar(ui, pw, &app.locale_preset, state, tokens, meta, intents);
                                });
                        });
                });
            });
        },
        |ui, footer_state, meta, intents| {
            ui.horizontal(|ui| {
                if render_modal_action_button(
                    ui,
                    tokens,
                    meta,
                    ModalActionButtonSpec { widget_id: "modal.back", label: "← Back", primary: false, selected: false, enablement: &can_back },
                ) {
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
                        if render_modal_action_button(
                            ui,
                            tokens,
                            meta,
                            ModalActionButtonSpec {
                                widget_id: "modal.ok",
                                label: tr(locale, "btn.ok"),
                                primary: true,
                                selected: false,
                                enablement: &can_ok_edit,
                            },
                        ) {
                            crate::egui_shell::ui_kit::dismiss_active_term_definition_popover(ui.ctx());
                            reset_results_transient_state(footer_state);
                            intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                        }
                        if pw.stage != PowerWizardStage::Results
                            && render_modal_action_button(
                                ui,
                                tokens,
                                meta,
                                ModalActionButtonSpec {
                                    widget_id: "modal.next",
                                    label: "Next →",
                                    primary: false,
                                    selected: false,
                                    enablement: &can_next,
                                },
                            )
                        {
                            let mut next = pw.clone();
                            if next.advance().is_ok() {
                                intents.push(UiIntent::UpdatePowerWizardState(Box::new(next)));
                            }
                        }
                    } else if pw.stage == PowerWizardStage::Results {
                        if render_modal_action_button(
                            ui,
                            tokens,
                            meta,
                            ModalActionButtonSpec {
                                widget_id: "modal.ok",
                                label: tr(locale, "w6.view.btn.create"),
                                primary: true,
                                selected: false,
                                enablement: &can_create,
                            },
                        ) {
                            crate::egui_shell::ui_kit::dismiss_active_term_definition_popover(ui.ctx());
                            reset_results_transient_state(footer_state);
                            intents.push(UiIntent::CommitPowerWizard { action: String::from("create") });
                        }
                    } else if render_modal_action_button(
                        ui,
                        tokens,
                        meta,
                        ModalActionButtonSpec { widget_id: "modal.next", label: "Next →", primary: true, selected: false, enablement: &can_next },
                    ) {
                        intents.push(UiIntent::CommitPowerWizard { action: String::from("next") });
                    }
                    if render_modal_action_button(
                        ui,
                        tokens,
                        meta,
                        ModalActionButtonSpec {
                            widget_id: "modal.cancel",
                            label: tr(locale, "btn.cancel"),
                            primary: false,
                            selected: false,
                            enablement: &ControlEnablement::enabled(),
                        },
                    ) {
                        crate::egui_shell::ui_kit::dismiss_active_term_definition_popover(ui.ctx());
                        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ui.ctx());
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

    let can_enter_submit = if is_edit_mode {
        can_ok_edit.enabled
    } else if pw.stage == PowerWizardStage::Results {
        can_create.enabled
    } else {
        can_next.enabled
    };
    handle_power_studio_post_frame(ctx, state, is_edit_mode, pw.stage, can_enter_submit, wants_kb_before, intents);

    capture
}

fn handle_power_studio_post_frame(
    ctx: &Context,
    state: &mut PowerStudioEguiState,
    is_edit_mode: bool,
    stage: PowerWizardStage,
    can_enter_submit: bool,
    wants_kb_before: bool,
    intents: &mut PendingUiIntents,
) {
    if let Some(drill_up) = crate::egui_shell::ui_kit::take_method_reference_drill_up(ctx) {
        state.show_method_reference = true;
        state.method_reference_focus = Some(drill_up);
        ctx.request_repaint();
    }

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        if state.show_method_reference {
            state.show_method_reference = false;
            state.method_reference_focus = None;
        } else {
            crate::egui_shell::ui_kit::dismiss_active_term_definition_popover(ctx);
            let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
            reset_results_transient_state(state);
            if is_edit_mode {
                intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
            } else {
                intents.push(UiIntent::CommitPowerWizard { action: String::from("cancel") });
            }
        }
    } else if can_enter_submit
        && !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
    {
        if is_edit_mode {
            crate::egui_shell::ui_kit::dismiss_active_term_definition_popover(ctx);
            reset_results_transient_state(state);
            intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
        } else if stage == PowerWizardStage::Results {
            crate::egui_shell::ui_kit::dismiss_active_term_definition_popover(ctx);
            reset_results_transient_state(state);
            intents.push(UiIntent::CommitPowerWizard { action: String::from("create") });
        } else {
            intents.push(UiIntent::CommitPowerWizard { action: String::from("next") });
        }
    }
}

fn format_power_banner(pw: &PowerWizardState, refused_input: Option<&str>, preset: &crate::i18n::LocalePreset) -> String {
    if let Some(res) = pw.result.as_ref().filter(|_| refused_input.is_none()) {
        let pwr_str = crate::grid_view::localize_decimal_str(format!("{:.1}", res.achieved_power * 100.0), preset);
        let eff_str = crate::grid_view::localize_decimal_str(format!("{:.3}", res.effect_size), preset);
        let mut s = format!(
            "{}  |  N/group = {} (Total N = {})  |  Power = {pwr_str}%  |  Effect = {eff_str}",
            res.family.label(),
            res.n_per_group,
            res.total_n
        );
        if let Some(n2) = res.n_group2
            && n2 != res.n_per_group
        {
            s.push_str(&format!(" (n₂={n2})"));
        }
        s
    } else if let Some(err) = refused_input.or(pw.validation_error.as_deref()) {
        format!("{}  |  Error: {err}", pw.family.label())
    } else {
        let alpha_str = format_localized_draft_f64(pw.alpha, preset);
        let power_str = format_localized_draft_f64(without_rounding_dust(pw.target_power * 100.0), preset);
        if pw.is_awaiting_effect_size() {
            format!("{}  |  α = {alpha_str}  |  Target Power = {power_str}%  |  Awaiting expected effect size", pw.family.label())
        } else {
            format!("{}  |  α = {alpha_str}  |  Target Power = {power_str}%", pw.family.label())
        }
    }
}

fn render_power_stage_stepper(
    ui: &mut Ui,
    pw: &PowerWizardState,
    state: &PowerStudioEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    let stage_keys = ["pw.stage.1", "pw.stage.2", "pw.stage.3", "pw.stage.4"];
    let first_effect_err = state.effect_input_errors.values().next().cloned();
    if let Some(stage) = form.segmented_row(PowerWizardStage::ALL.iter().enumerate().map(|(idx, &stage)| {
        let en = if stage.index() <= pw.stage.index() {
            ControlEnablement::enabled()
        } else if let Some(ref err) = first_effect_err
            && stage.index() > PowerWizardStage::EffectSize.index()
        {
            ControlEnablement::disabled(err.clone())
        } else if let Err(reason) = pw.can_step_to(stage) {
            ControlEnablement::disabled(reason)
        } else {
            ControlEnablement::enabled()
        };
        SegmentItem::new(format!("power.stage.{}", idx + 1), tr(tokens.locale, stage_keys[idx]), stage, pw.stage == stage).with_enablement(en)
    })) {
        let mut next = pw.clone();
        if next.step_to_stage(stage).is_ok() {
            intents.push(UiIntent::UpdatePowerWizardState(Box::new(next)));
        }
    }
}

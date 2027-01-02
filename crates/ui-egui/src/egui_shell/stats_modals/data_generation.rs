//! `dialogs_r9` data-generation modals (`RandomizeGroups`, `RandomSampleRows`, `SimulateDistributions`).

use curvebook_math::SafeClamp;
use egui::{Context, Key, Modifiers, Ui, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, RandomizationSchemeKind, SimDistKind, SimulatedDistColumnDraft};
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::{ControlEnablement, evaluate_dialog_button_for_app, evaluate_dialog_widget};

use crate::egui_shell::form_ctx::{FormCtx, RadioItem, SegmentItem, StepperRowSpec, U64InputSpec};
use crate::egui_shell::stat_anova_modal::column_titles_for_draft;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

use super::helpers::{AnalysisModalHost, ModalActionButtonSpec, render_modal_action_button, show_analysis_modal};
use super::{StatsModalFrameReport, StatsModalsEguiState};
use crate::egui_shell::ui_kit::ModalShellSpec;

// ============================================================================
// 3. R9 Simulation/Sampling/Randomize & ResultViewer Modals
// ============================================================================

/// Render `dialogs_r9` generation modals (`RandomizeGroups`, `RandomSampleRows`, `SimulateDistributions`).
pub fn render_dialogs_r9_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> StatsModalFrameReport {
    let locale = normalize_locale(&app.locale);
    let session_tag = match &app.canvas_dialogs.active_dialog {
        ActiveDialog::RandomizeGroups => Some("__r9.randomize_groups"),
        ActiveDialog::RandomSampleRows { .. } => Some("__r9.random_sample_rows"),
        ActiveDialog::SimulateDistributions => Some("__r9.simulate_distributions"),
        _ => None,
    };
    if let Some(tag) = session_tag
        && state.open_session_sheet_id.as_deref() != Some(tag)
    {
        state.open_session_sheet_id = Some(tag.to_owned());
        state.open_generation = state.open_generation.wrapping_add(1);
        state.numeric_field_errors.remove("rand_groups.seed");
        state.numeric_field_errors.remove("rand_sample.seed");
        state.numeric_field_errors.remove("sim_dist.seed");
    }
    let report = match &app.canvas_dialogs.active_dialog {
        ActiveDialog::RandomizeGroups => render_randomize_groups_modal(ctx, app, state, locale, tokens, meta, intents),
        ActiveDialog::RandomSampleRows { .. } => render_random_sample_modal(ctx, app, state, locale, tokens, meta, intents),
        ActiveDialog::SimulateDistributions => render_simulate_dist_modal(ctx, app, state, locale, tokens, meta, intents),
        _ => StatsModalFrameReport::default(),
    };
    if intents.intents().iter().any(|i| matches!(i, UiIntent::DialogButtonAction { action } if action == "cancel" || action == "ok")) {
        state.open_session_sheet_id = None;
        state.open_generation = state.open_generation.wrapping_add(1);
        state.numeric_field_errors.remove("rand_groups.seed");
        state.numeric_field_errors.remove("rand_sample.seed");
        state.numeric_field_errors.remove("sim_dist.seed");
    }
    report
}

fn weighted_group_sum(groups: &[(String, usize)]) -> usize {
    groups.iter().map(|(_, w)| *w).fold(0usize, usize::saturating_add).max(1)
}

fn default_permuted_block_size(w_sum: usize) -> usize {
    (w_sum.saturating_mul(2)).clamp_or_lo(w_sum, w_sum.max(64))
}

fn max_permuted_block_size(w_sum: usize) -> usize {
    (w_sum.max(64) / w_sum).max(1).saturating_mul(w_sum)
}

fn render_r9_footer(
    ui: &mut Ui,
    locale: &str,
    ok_en: &ControlEnablement,
    state: &mut StatsModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if render_modal_action_button(
            ui,
            tokens,
            meta,
            ModalActionButtonSpec { widget_id: "modal.ok", label: tr(locale, "btn.ok"), primary: true, selected: false, enablement: ok_en },
        ) {
            state.open_session_sheet_id = None;
            intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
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
            state.open_session_sheet_id = None;
            state.numeric_field_errors.remove("rand_groups.seed");
            state.numeric_field_errors.remove("rand_sample.seed");
            state.numeric_field_errors.remove("sim_dist.seed");
            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        }
    });
}

fn handle_r9_keyboard(ctx: &Context, ok_enabled: bool, state: &mut StatsModalsEguiState, intents: &mut PendingUiIntents) {
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        state.open_session_sheet_id = None;
        state.numeric_field_errors.remove("rand_groups.seed");
        state.numeric_field_errors.remove("rand_sample.seed");
        state.numeric_field_errors.remove("sim_dist.seed");
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if !ctx.egui_wants_keyboard_input() && ok_enabled && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
    {
        state.open_session_sheet_id = None;
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }
}

const SEED_VALIDATION_MSG: &str = "Seed must be a whole number from 1 to 9007199254740991.";

fn effective_r9_ok_enablement(app: &UiApp, state: &StatsModalsEguiState, error_key: &str) -> ControlEnablement {
    if let Some(err) = state.numeric_field_errors.get(error_key) {
        return ControlEnablement::disabled(err.clone());
    }
    evaluate_dialog_button_for_app(app, "ok").unwrap_or_else(ControlEnablement::enabled)
}

fn render_randomize_groups_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    locale: &str,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> StatsModalFrameReport {
    let rg = &app.canvas_dialogs.randomize_groups;
    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, app, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.randomize_groups", tr(locale, "w6.view.modal.randomize_groups"), 580.0, 460.0)
            .with_auto_height()
            .with_banner(Some("Generate balanced or permuted-block treatment group assignments."), "rand_groups.banner")
            .with_footer_reserve(40.0),
        |_, _, _, _| {},
        |ui, state, _w, _h, meta, intents| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            form.section_title_with_tooltip(
                "Treatment Arms Presets",
                "Quickly populate common treatment-arm labels and allocation ratios for study randomization.",
            );
            if let Some(raw) = form.segmented_row([
                SegmentItem::new("rand_groups.p2", "2 Arms (Ctrl / Tx)", "Control, Treatment", false),
                SegmentItem::new("rand_groups.p3", "3 Arms (Ctrl / Low / High)", "Control, Low Dose, High Dose", false),
                SegmentItem::new("rand_groups.pw", "Weighted 1:2", "Control:1, Treatment:2", false),
            ]) {
                let mut next = rg.clone();
                let _ = next.set_groups_from_str(raw);
                let w_sum = weighted_group_sum(&next.groups);
                next.block_sizes = vec![default_permuted_block_size(w_sum)];
                intents.push(UiIntent::UpdateRandomizeGroupsState(Box::new(next)));
            }
            let n_val = rg.subject_count.to_string();
            let step_n = form.stepper_row(StepperRowSpec::new("rand_groups.n", "Total Subjects (N)", &n_val));
            if step_n != 0 {
                let mut next = rg.clone();
                next.subject_count = if step_n > 0 { (rg.subject_count + 4).min(500) } else { rg.subject_count.saturating_sub(4).max(2) };
                intents.push(UiIntent::UpdateRandomizeGroupsState(Box::new(next)));
            }
            form.ui.add_space(4.0);
            form.section_title_with_tooltip(
                "Randomization Scheme",
                "Choose simple, permuted-block, or stratified randomization to balance treatment assignments.",
            );
            if let Some(scheme) = form.radio_grid(
                [
                    RadioItem::new("rand_groups.sch.balanced", "Complete balanced allocation", RandomizationSchemeKind::CompleteBalanced),
                    RadioItem::new(
                        "rand_groups.sch.balanced_unbiased",
                        "Complete balanced (unbiased)",
                        RandomizationSchemeKind::CompleteBalancedUnbiased,
                    ),
                    RadioItem::new("rand_groups.sch.block", "Permuted block randomization", RandomizationSchemeKind::PermutedBlock),
                ],
                |&s| rg.scheme == s,
            ) {
                let mut next = rg.clone();
                next.scheme = scheme;
                if scheme == RandomizationSchemeKind::PermutedBlock {
                    let w_sum = weighted_group_sum(&next.groups);
                    if next.block_sizes.first().copied().is_none_or(|b| b == 0 || !b.is_multiple_of(w_sum)) {
                        next.block_sizes = vec![default_permuted_block_size(w_sum)];
                    }
                }
                intents.push(UiIntent::UpdateRandomizeGroupsState(Box::new(next)));
            }
            if rg.scheme == RandomizationSchemeKind::PermutedBlock {
                let w_sum = weighted_group_sum(&rg.groups);
                let blk = rg.block_sizes.first().copied().unwrap_or(w_sum.saturating_mul(2));
                let max_blk = max_permuted_block_size(w_sum);
                let blk_val = blk.to_string();
                let step_b = form.stepper_row(StepperRowSpec::new("rand_groups.block", "Block Size", &blk_val));
                if step_b != 0 {
                    let mut next = rg.clone();
                    let next_blk = if step_b > 0 {
                        let mult = (blk / w_sum).saturating_add(1).saturating_mul(w_sum);
                        mult.clamp_or_lo(w_sum, max_blk)
                    } else {
                        let base = if blk.is_multiple_of(w_sum) { blk.saturating_sub(w_sum) } else { (blk / w_sum).saturating_mul(w_sum) };
                        base.clamp_or_lo(w_sum, max_blk)
                    };
                    next.block_sizes = vec![next_blk];
                    intents.push(UiIntent::UpdateRandomizeGroupsState(Box::new(next)));
                }
            }
            form.ui.add_space(4.0);
            let mut next_seed = None;
            form.horizontal(|row| {
                next_seed = row.u64_input(
                    U64InputSpec {
                        widget_id: "rand_groups.seed",
                        error_key: "rand_groups.seed",
                        draft_id: egui::Id::unique(("rand_groups.seed.draft", state.open_generation)),
                        label: "PRNG Seed:",
                        width_pt: 168.0,
                        current_value: rg.seed,
                        min: 1,
                        max: curvebook_platform::MAX_JS_SAFE_SEED,
                        invalid_message: SEED_VALIDATION_MSG,
                    },
                    &mut state.numeric_field_errors,
                );
            });
            if let Some(seed) = next_seed {
                let mut next = rg.clone();
                next.seed = seed;
                intents.push(UiIntent::UpdateRandomizeGroupsState(Box::new(next)));
            }
            if let Some(err) = state.numeric_field_errors.get("rand_groups.seed").cloned() {
                form.inline_field_error("rand_groups.seed.error", &err);
            }
        },
        |ui, state, meta, intents| {
            let ok_en = effective_r9_ok_enablement(app, state, "rand_groups.seed");
            render_r9_footer(ui, locale, &ok_en, state, tokens, meta, intents);
        },
    );
    let ok_en = effective_r9_ok_enablement(app, state, "rand_groups.seed");
    handle_r9_keyboard(ctx, ok_en.enabled, state, intents);
    StatsModalFrameReport::from(capture)
}

fn render_random_sample_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    locale: &str,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> StatsModalFrameReport {
    let rs = &app.canvas_dialogs.random_sample_rows;
    let doc = app.document();
    let max_sample_rows =
        rs.source_sheet_id.as_ref().and_then(|sid| doc.data_sheet(sid)).map_or(5000, |ds| ds.archetype.row_count().clamp_or_lo(1, 5000));
    let prop_en = if rs.stratify_column.is_none() {
        ControlEnablement::disabled("Proportional allocation requires selecting a stratification column.")
    } else {
        evaluate_dialog_widget(&app.canvas_dialogs, doc, "sample.proportional_allocation")
    };

    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, app, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.random_sample_rows", tr(locale, "cmd.table.randomSampleRows"), 660.0, 480.0)
            .with_auto_height()
            .with_banner(Some("Draw a simple or stratified random sample of rows using the recorded seed."), "rand_sample.banner")
            .with_footer_reserve(40.0),
        |_, _, _, _| {},
        |ui, state, avail_w, _h, meta, intents| {
            let titles = column_titles_for_draft(doc, rs.source_sheet_id.as_ref());
            let mut render_left = |ui: &mut Ui, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents| {
                let mut form = FormCtx::modal(ui, tokens, meta);
                form.section_title_with_tooltip("Source Data Table", "Select the data table from which rows will be randomly sampled.");
                for (idx, ds) in doc.data_sheets.iter().enumerate() {
                    let selected = rs.source_sheet_id.as_ref() == Some(&ds.id);
                    if form.modal_radio(&format!("rand_sample.src.{idx}"), &ds.title, selected, &ControlEnablement::enabled()) {
                        let mut next = rs.clone();
                        next.source_sheet_id = Some(ds.id.clone());
                        next.stratify_column = None;
                        next.proportional_allocation = false;
                        let ds_rows = ds.archetype.row_count().clamp_or_lo(1, 5000);
                        next.sample_size = next.sample_size.clamp_or_lo(1, ds_rows);
                        intents.push(UiIntent::UpdateRandomSampleRowsState(Box::new(next)));
                    }
                }
                form.ui.add_space(4.0);
                let n_val = rs.sample_size.to_string();
                let step_n = form.stepper_row(StepperRowSpec::new("rand_sample.n", "Sample Size (rows)", &n_val));
                if step_n != 0 {
                    let mut next = rs.clone();
                    next.sample_size = if step_n > 0 {
                        (rs.sample_size.saturating_add(5)).min(max_sample_rows)
                    } else {
                        rs.sample_size.saturating_sub(5).max(1).min(max_sample_rows)
                    };
                    intents.push(UiIntent::UpdateRandomSampleRowsState(Box::new(next)));
                }
                form.ui.add_space(4.0);
                let mut next_seed = None;
                form.horizontal(|row| {
                    next_seed = row.u64_input(
                        U64InputSpec {
                            widget_id: "rand_sample.seed",
                            error_key: "rand_sample.seed",
                            draft_id: egui::Id::unique(("rand_sample.seed.draft", state.open_generation)),
                            label: "PRNG Seed:",
                            width_pt: 168.0,
                            current_value: rs.seed,
                            min: 1,
                            max: curvebook_platform::MAX_JS_SAFE_SEED,
                            invalid_message: SEED_VALIDATION_MSG,
                        },
                        &mut state.numeric_field_errors,
                    );
                });
                if let Some(seed) = next_seed {
                    let mut next = rs.clone();
                    next.seed = seed;
                    intents.push(UiIntent::UpdateRandomSampleRowsState(Box::new(next)));
                }
                if let Some(err) = state.numeric_field_errors.get("rand_sample.seed").cloned() {
                    form.inline_field_error("rand_sample.seed.error", &err);
                }
            };
            let render_right = |ui: &mut Ui, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents| {
                let mut form = FormCtx::modal(ui, tokens, meta);
                form.section_title_with_tooltip(
                    "Stratification",
                    "Optionally sample proportionally or equally within strata defined by a categorical column.",
                );
                if form.modal_checkbox(
                    "sample.proportional_allocation",
                    "Proportional allocation across strata",
                    rs.proportional_allocation,
                    &prop_en,
                ) {
                    let mut next = rs.clone();
                    next.proportional_allocation = !rs.proportional_allocation;
                    intents.push(UiIntent::UpdateRandomSampleRowsState(Box::new(next)));
                }
                if form.modal_radio(
                    "rand_sample.strat.none",
                    "Unstratified simple random sample",
                    rs.stratify_column.is_none(),
                    &ControlEnablement::enabled(),
                ) {
                    let mut next = rs.clone();
                    next.stratify_column = None;
                    next.proportional_allocation = false;
                    intents.push(UiIntent::UpdateRandomSampleRowsState(Box::new(next)));
                }
                for (ci, t) in titles.iter().enumerate() {
                    if form.modal_radio(
                        &format!("rand_sample.strat.{ci}"),
                        &format!("Stratify by: {t}"),
                        rs.stratify_column == Some(ci),
                        &ControlEnablement::enabled(),
                    ) {
                        let mut next = rs.clone();
                        next.stratify_column = Some(ci);
                        intents.push(UiIntent::UpdateRandomSampleRowsState(Box::new(next)));
                    }
                }
            };
            if avail_w >= 480.0 {
                let left_w = (avail_w * 0.48).max(200.0);
                let right_w = (avail_w - left_w - 10.0).max(200.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(left_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(left_w);
                        render_left(ui, meta, intents);
                    });
                    ui.add_space(10.0);
                    ui.allocate_ui_with_layout(Vec2::new(right_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(right_w);
                        render_right(ui, meta, intents);
                    });
                });
            } else {
                render_left(ui, meta, intents);
                ui.add_space(4.0);
                render_right(ui, meta, intents);
            }
        },
        |ui, state, meta, intents| {
            let ok_en = effective_r9_ok_enablement(app, state, "rand_sample.seed");
            render_r9_footer(ui, locale, &ok_en, state, tokens, meta, intents);
        },
    );
    let ok_en = effective_r9_ok_enablement(app, state, "rand_sample.seed");
    handle_r9_keyboard(ctx, ok_en.enabled, state, intents);
    StatsModalFrameReport::from(capture)
}

fn render_simulate_dist_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    locale: &str,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> StatsModalFrameReport {
    let sd = &app.canvas_dialogs.simulate_distributions;
    let col_idx = sd.selected_col_idx.min(sd.columns.len().saturating_sub(1));

    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, app, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.simulate_distributions", tr(locale, "cmd.table.simulateDistributions"), 600.0, 480.0)
            .with_auto_height()
            .with_banner(Some("Simulate synthetic probability columns using a reproducible RNG seed."), "sim_dist.banner")
            .with_footer_reserve(40.0),
        |_, _, _, _| {},
        |ui, state, _w, _h, meta, intents| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            let rows_val = sd.n_rows.to_string();
            let step_rows = form.stepper_row(StepperRowSpec::new("sim_dist.rows", "Number of Rows", &rows_val));
            if step_rows != 0 {
                let mut next = sd.clone();
                next.n_rows = if step_rows > 0 { (sd.n_rows + 25).min(10_000) } else { sd.n_rows.saturating_sub(25).max(5) };
                intents.push(UiIntent::UpdateSimulateDistributionsState(Box::new(next)));
            }
            let mut next_seed = None;
            form.horizontal(|row| {
                next_seed = row.u64_input(
                    U64InputSpec {
                        widget_id: "sim_dist.seed",
                        error_key: "sim_dist.seed",
                        draft_id: egui::Id::unique(("sim_dist.seed.draft", state.open_generation)),
                        label: "PRNG Seed:",
                        width_pt: 168.0,
                        current_value: sd.seed,
                        min: 1,
                        max: curvebook_platform::MAX_JS_SAFE_SEED,
                        invalid_message: SEED_VALIDATION_MSG,
                    },
                    &mut state.numeric_field_errors,
                );
            });
            if let Some(seed) = next_seed {
                let mut next = sd.clone();
                next.seed = seed;
                intents.push(UiIntent::UpdateSimulateDistributionsState(Box::new(next)));
            }
            if let Some(err) = state.numeric_field_errors.get("sim_dist.seed").cloned() {
                form.inline_field_error("sim_dist.seed.error", &err);
            }
            if form.modal_checkbox(
                "simulate.use_multiple_variables",
                "Create Multiple Variables table",
                sd.use_multiple_variables,
                &ControlEnablement::enabled(),
            ) {
                let mut next = sd.clone();
                next.use_multiple_variables = !sd.use_multiple_variables;
                intents.push(UiIntent::UpdateSimulateDistributionsState(Box::new(next)));
            }
            form.ui.add_space(4.0);
            form.section_title_with_tooltip("Simulated Columns", "Configure the synthetic columns to generate with independent random draws.");
            let col_items = sd
                .columns
                .iter()
                .enumerate()
                .map(|(i, c)| SegmentItem::new(format!("sim_dist.col.{i}"), c.name.as_str(), Some(i), i == col_idx))
                .chain(std::iter::once(SegmentItem::new("sim_dist.add_col", "+ Add Column", None, false)));
            if let Some(choice) = form.segmented_row(col_items) {
                let mut next = sd.clone();
                match choice {
                    Some(i) => next.selected_col_idx = i.min(next.columns.len().saturating_sub(1)),
                    None => {
                        let idx = next.columns.len();
                        if idx < 12 {
                            next.columns.push(SimulatedDistColumnDraft { name: format!("Var {}", idx + 1), ..Default::default() });
                            next.selected_col_idx = idx;
                        }
                    }
                }
                intents.push(UiIntent::UpdateSimulateDistributionsState(Box::new(next)));
            }
            if let Some(col) = sd.columns.get(col_idx) {
                form.ui.add_space(4.0);
                form.section_title_with_tooltip(
                    "Distribution Family",
                    "Choose the probability distribution (Normal, Lognormal, Uniform, Poisson, Binomial, Exponential) for simulated values.",
                );
                if let Some(kind) = form.segmented_row([
                    SegmentItem::new("sim_dist.d.uni", "Uniform", SimDistKind::Uniform, col.distribution == SimDistKind::Uniform),
                    SegmentItem::new("sim_dist.d.gauss", "Gaussian", SimDistKind::Gaussian, col.distribution == SimDistKind::Gaussian),
                    SegmentItem::new("sim_dist.d.logn", "LogNormal", SimDistKind::LogNormal, col.distribution == SimDistKind::LogNormal),
                    SegmentItem::new("sim_dist.d.bin", "Binomial", SimDistKind::Binomial, col.distribution == SimDistKind::Binomial),
                    SegmentItem::new("sim_dist.d.pois", "Poisson", SimDistKind::Poisson, col.distribution == SimDistKind::Poisson),
                    SegmentItem::new("sim_dist.d.exp", "Exponential", SimDistKind::Exponential, col.distribution == SimDistKind::Exponential),
                ]) {
                    let mut next = sd.clone();
                    if let Some(c) = next.columns.get_mut(col_idx) {
                        c.distribution = kind;
                    }
                    intents.push(UiIntent::UpdateSimulateDistributionsState(Box::new(next)));
                }
                let fmt2 = |v: f64| crate::grid_view::localize_decimal_str(format!("{v:.2}"), &app.locale_preset);
                let (p1_lbl, p1_val, p2_opt) = match col.distribution {
                    SimDistKind::Uniform => ("Minimum", fmt2(col.min), Some(("Maximum", fmt2(col.max)))),
                    SimDistKind::Gaussian => ("Mean (μ)", fmt2(col.mean), Some(("SD (σ)", fmt2(col.sd)))),
                    SimDistKind::LogNormal => ("Log Mean", fmt2(col.mean_log), Some(("Log SD", fmt2(col.sd_log)))),
                    SimDistKind::Binomial => ("Trials (n)", col.trials.to_string(), Some(("Prob (p)", fmt2(col.p)))),
                    SimDistKind::Poisson => ("Lambda (λ)", fmt2(col.lambda), None),
                    SimDistKind::Exponential => ("Rate (λ)", fmt2(col.rate), None),
                };
                let s1 = form.stepper_row(StepperRowSpec::new("sim_dist.p1", p1_lbl, &p1_val));
                if s1 != 0 {
                    let mut next = sd.clone();
                    let s = if s1 > 0 { 1.0 } else { -1.0 };
                    if let Some(c) = next.columns.get_mut(col_idx) {
                        match c.distribution {
                            SimDistKind::Uniform => c.min = (c.min + s).min(c.max - 0.5),
                            SimDistKind::Gaussian => c.mean += s,
                            SimDistKind::LogNormal => c.mean_log += s * 0.25,
                            SimDistKind::Binomial => {
                                let t = i64::try_from(c.trials).unwrap_or(10) + if s > 0.0 { 1 } else { -1 };
                                c.trials = u64::try_from(t.clamp_or_lo(1, 500)).unwrap_or(10);
                            }
                            SimDistKind::Poisson => c.lambda = (c.lambda + s).clamp_or_lo(0.5, 500.0),
                            SimDistKind::Exponential => c.rate = (c.rate + s * 0.25).clamp_or_lo(0.05, 100.0),
                        }
                    }
                    intents.push(UiIntent::UpdateSimulateDistributionsState(Box::new(next)));
                }
                if let Some((p2_lbl, p2_val)) = p2_opt {
                    let s2 = form.stepper_row(StepperRowSpec::new("sim_dist.p2", p2_lbl, &p2_val));
                    if s2 != 0 {
                        let mut next = sd.clone();
                        let s = if s2 > 0 { 1.0 } else { -1.0 };
                        if let Some(c) = next.columns.get_mut(col_idx) {
                            match c.distribution {
                                SimDistKind::Uniform => c.max = (c.max + s).max(c.min + 0.5),
                                SimDistKind::Gaussian => c.sd = (c.sd + s * 0.5).clamp_or_lo(0.1, 1000.0),
                                SimDistKind::LogNormal => c.sd_log = (c.sd_log + s * 0.1).clamp_or_lo(0.05, 10.0),
                                SimDistKind::Binomial => c.p = (c.p + s * 0.05).clamp_or_lo(0.05, 0.95),
                                SimDistKind::Poisson | SimDistKind::Exponential => {}
                            }
                        }
                        intents.push(UiIntent::UpdateSimulateDistributionsState(Box::new(next)));
                    }
                }
            }
        },
        |ui, state, meta, intents| {
            let ok_en = effective_r9_ok_enablement(app, state, "sim_dist.seed");
            render_r9_footer(ui, locale, &ok_en, state, tokens, meta, intents);
        },
    );
    let ok_en = effective_r9_ok_enablement(app, state, "sim_dist.seed");
    handle_r9_keyboard(ctx, ok_en.enabled, state, intents);
    StatsModalFrameReport::from(capture)
}

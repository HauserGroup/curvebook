//! `Analyze Data...`, `DuplicateAnalysisPrompt`, and `Change Data Analyzed...` modals (§8.7).

use curvebook_doc::{PValueStackMethod, ProjectDocument, SheetId, TableArchetype, VariableRole};
use curvebook_math::SafeClamp;
use egui::{Context, Id, Key, Modifiers, TextEdit, Ui, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{
    ActiveDialog, AnalysisCatalogItem, AnalyzeDialogState, DoseResponseXScale, DuplicateChoice, VariableRoleFilter, catalog_item_by_id,
};
use crate::egui_shell::AnalyzePickerIntent;
use crate::i18n::{normalize_locale, table_kind_label, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::{ControlEnablement, evaluate_dialog_button, r7_correlation_heatmap_toggle, r10_pcr_outcome_column, source_table_shape};

use crate::egui_shell::stat_anova_modal::{
    ClippedTextSpec, StepperSpec, column_titles_for_draft, record_widget, render_clipped_text, render_modal_checkbox, render_modal_radio,
    render_modal_seg_btn, render_section_title, render_stepper_row,
};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

use super::helpers::{Wave4ModalShell, render_modal_action_button, render_mv_role_badge, resolve_source_data_sheet, show_wave4_modal};
use super::{StatsModalFrameReport, StatsModalsEguiState};

// ============================================================================
// 1. Analyze... Entry Picker, DuplicatePrompt, ChangeDataAnalyzed (§8.7)
// ============================================================================

/// Render native `egui` `Analyze Data...` modal (`ActiveDialog::AnalyzeSheet`).
pub fn render_analyze_sheet_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> StatsModalFrameReport {
    let ActiveDialog::AnalyzeSheet { .. } = &app.canvas_dialogs.active_dialog else {
        ctx.data_mut(|d| d.remove::<bool>(Id::unique("analyze_modal.init_focus")));
        return StatsModalFrameReport::default();
    };
    let az = &app.canvas_dialogs.analyze;
    let doc = app.document();
    let locale = normalize_locale(&app.locale);
    let total_compatible = az.curated_entries().len() + az.additional_compatible_entries().len();
    let src_name = az
        .source_sheet_id
        .as_ref()
        .and_then(|id| doc.data_sheet(id).map(|ds| ds.title.as_str()).or_else(|| doc.result_sheet(id).map(|rs| rs.title())))
        .unwrap_or("Active Sheet");
    let subtitle = if let Some(kind) = az.source_table_kind {
        format!("{src_name} ({})  |  {total_compatible} compatible analyses", table_kind_label(locale, kind))
    } else {
        format!("{src_name}  |  {total_compatible} compatible analyses")
    };

    let focus_key = Id::unique("analyze_modal.init_focus");
    if !ctx.data(|d| d.get_temp::<bool>(focus_key)).unwrap_or(false) {
        ctx.data_mut(|d| d.insert_temp(focus_key, true));
        state.analyze_focus_requested = true;
        state.analyze_query_draft = az.search_query.clone();
    } else if state.analyze_query_draft != az.search_query && !ctx.egui_wants_keyboard_input() {
        state.analyze_query_draft = az.search_query.clone();
    }

    let ok_en = evaluate_dialog_button(&app.canvas_dialogs, doc, "ok").unwrap_or_else(ControlEnablement::enabled);

    let capture = show_wave4_modal(
        ctx,
        tokens,
        meta,
        intents,
        state,
        Wave4ModalShell {
            widget_id: "dialog.analyze_sheet",
            title: tr(locale, "w6.view.modal.analyze_data"),
            subtitle_or_banner: Some(&subtitle),
            banner_widget_id: "analyze.status_banner",
            max_width_pt: 780.0,
            max_height_pt: 560.0,
            use_body_scroll: true,
            footer_reserve_pt: 40.0,
        },
        |ui, state, meta, intents| {
            ui.add_space(tokens.metrics.space_xs);
            ui.horizontal(|ui| {
                let clear_w = 74.0;
                let edit_w = (ui.available_width() - clear_w - tokens.metrics.space_md).max(120.0);
                let search_id = Id::unique("analyze.search.input");
                let search_resp = ui.add_sized(
                    Vec2::new(edit_w, tokens.metrics.min_hit_target_pt),
                    TextEdit::singleline(&mut state.analyze_query_draft).id(search_id).hint_text(tr(locale, "analyze.search.placeholder")),
                );
                if state.analyze_focus_requested {
                    search_resp.request_focus();
                    if !ctx.will_discard() {
                        state.analyze_focus_requested = false;
                    }
                }
                if search_resp.changed() {
                    intents.push(UiIntent::SetAnalyzeQuery { query: state.analyze_query_draft.clone() });
                }
                record_widget(
                    ui,
                    meta,
                    &search_resp,
                    "analyze.search",
                    "textbox",
                    "Search analyses",
                    None,
                    Some(json!(state.analyze_query_draft)),
                    true,
                    None,
                    ZLayer::ModalDialog,
                    false,
                    None,
                );

                if render_modal_action_button(ui, tokens, meta, "analyze.search.clear", "Clear", false, false, &ControlEnablement::enabled()) {
                    state.analyze_query_draft.clear();
                    state.analyze_focus_requested = true;
                    intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::ClearSearch));
                }
            });
        },
        |ui, _state, avail_w, _avail_h, meta, intents| {
            let narrow = avail_w < 540.0;
            if narrow {
                render_analyze_entries_pane(ui, app, az, locale, tokens, meta, intents);
                ui.add_space(tokens.metrics.space_md);
                render_analyze_datasets_pane(ui, app, az, locale, tokens, meta, intents);
            } else {
                let left_w = (avail_w * 0.52).max(240.0);
                let right_w = (avail_w - left_w - tokens.metrics.space_lg).max(180.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(left_w, ui.available_height()), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(left_w);
                        render_analyze_entries_pane(ui, app, az, locale, tokens, meta, intents);
                    });
                    ui.add_space(tokens.metrics.space_lg);
                    ui.allocate_ui_with_layout(Vec2::new(right_w, ui.available_height()), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(right_w);
                        render_analyze_datasets_pane(ui, app, az, locale, tokens, meta, intents);
                    });
                });
            }
        },
        |ui, _state, meta, intents| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if render_modal_action_button(ui, tokens, meta, "modal.ok", tr(locale, "btn.ok"), true, false, &ok_en) {
                        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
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
                        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                    }
                });
            });
        },
    );

    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) && ok_en.enabled {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }
    StatsModalFrameReport::from(capture)
}

fn render_wrapped_note(ui: &mut Ui, meta: &mut FrameInspectMeta, tokens: &Tokens, widget_id: &str, text: &str) {
    let resp = ui.add(egui::Label::new(egui::RichText::new(text).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted)).wrap());
    record_widget(ui, meta, &resp, widget_id, "status", text, None, None, true, None, ZLayer::ModalDialog, false, None);
}

fn render_analyze_entry_radio(
    ui: &mut Ui,
    app: &UiApp,
    item: &'static AnalysisCatalogItem,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let selected = app.canvas_dialogs.analyze.selected_entry_id.as_deref() == Some(item.id);
    let en = crate::modal_predicates::evaluate_dialog_widget(&app.canvas_dialogs, app.document(), &format!("analyze.entry.{}", item.id));
    if render_modal_radio(ui, tokens, meta, &format!("analyze.entry.{}", item.id), item.label, selected, &en) {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SelectCatalogEntry { entry_id: item.id.to_owned() }));
    }
}

fn render_analyze_entries_pane(
    ui: &mut Ui,
    app: &UiApp,
    az: &AnalyzeDialogState,
    locale: &str,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let query_active = !az.search_query.trim().is_empty();
    if query_active {
        render_section_title(ui, tokens, tr(locale, "analyze.section.matching"));
        let matches = az.ordered_matching_entries();
        if matches.is_empty() {
            let msg = az.empty_feedback().unwrap_or_else(|| String::from("No analyses match."));
            render_clipped_text(
                ui,
                meta,
                ClippedTextSpec {
                    widget_id: "analyze.empty_feedback",
                    role: "status",
                    text: &msg,
                    font_size: tokens.metrics.font_ui_small_pt,
                    color: tokens.text_muted,
                    z_layer: ZLayer::ModalDialog,
                    tooltip: Some(&msg),
                    record_meta: true,
                },
            );
            return;
        }
        for item in matches {
            render_analyze_entry_radio(ui, app, item, tokens, meta, intents);
        }
    } else {
        let curated = az.curated_entries();
        let extra = az.additional_compatible_entries();
        let expanded = az.show_all_analyses
            || az.selected_entry_id.as_deref().is_some_and(|sel| !curated.iter().any(|c| c.id == sel) && extra.iter().any(|e| e.id == sel));

        let heading = if let Some(kind) = az.source_table_kind {
            format!("{} ({})", tr(locale, "analyze.section.recommended"), table_kind_label(locale, kind))
        } else {
            tr(locale, "analyze.section.recommended").to_owned()
        };
        render_section_title(ui, tokens, &heading);

        if curated.is_empty() && extra.is_empty() {
            let msg = az.empty_feedback().unwrap_or_else(|| String::from("No analyses match."));
            render_clipped_text(
                ui,
                meta,
                ClippedTextSpec {
                    widget_id: "analyze.empty_feedback",
                    role: "status",
                    text: &msg,
                    font_size: tokens.metrics.font_ui_small_pt,
                    color: tokens.text_muted,
                    z_layer: ZLayer::ModalDialog,
                    tooltip: Some(&msg),
                    record_meta: true,
                },
            );
            return;
        }

        for item in &curated {
            render_analyze_entry_radio(ui, app, item, tokens, meta, intents);
        }

        if !extra.is_empty() {
            ui.add_space(tokens.metrics.space_xs);
            let toggle_label =
                if expanded { tr(locale, "analyze.show_fewer").to_owned() } else { format!("{} ({})", tr(locale, "analyze.show_all"), extra.len()) };
            let toggle_resp = crate::egui_shell::ui_kit::link_button(
                ui,
                tokens,
                meta,
                crate::egui_shell::ui_kit::LinkButtonSpec {
                    font_size: tokens.metrics.font_ui_small_pt,
                    max_width: Some(ui.available_width().max(tokens.metrics.min_hit_target_pt)),
                    min_height: tokens.metrics.min_hit_target_pt,
                    tooltip_mode: crate::egui_shell::ui_kit::TooltipMode::ModalAlwaysOpen,
                    ..crate::egui_shell::ui_kit::LinkButtonSpec::new("analyze.show_all_toggle", &toggle_label, ZLayer::ModalDialog)
                },
            );
            if toggle_resp.clicked() {
                intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetShowAll { show_all: !expanded }));
            }

            if expanded {
                ui.add_space(tokens.metrics.space_xs);
                render_section_title(ui, tokens, tr(locale, "analyze.section.more"));
                for item in &extra {
                    render_analyze_entry_radio(ui, app, item, tokens, meta, intents);
                }
            }
        }
    }

    if let Some(sel_item) = az.selected_entry_id.as_deref().and_then(catalog_item_by_id) {
        ui.add_space(tokens.metrics.space_sm);
        render_wrapped_note(ui, meta, tokens, "analyze.selected_summary", sel_item.summary);
    }

    // Matching existing duplicate notice if present
    let matching = az.matching_existing_analyses(app.document());
    if !matching.is_empty() {
        ui.add_space(tokens.metrics.space_sm);
        let msg = format!("Note: {} matching analysis sheet(s) already exist for this source.", matching.len());
        render_clipped_text(
            ui,
            meta,
            ClippedTextSpec {
                widget_id: "analyze.duplicate_hint",
                role: "status",
                text: &msg,
                font_size: tokens.metrics.font_ui_small_pt,
                color: tokens.text_muted,
                z_layer: ZLayer::ModalDialog,
                tooltip: Some(&msg),
                record_meta: true,
            },
        );
    }
}

fn summarize_source_column_roles(doc: &ProjectDocument, az: &AnalyzeDialogState) -> Option<String> {
    if !az.variable_candidates.is_empty() {
        let total = az.variable_candidates.len();
        let selected = if az.selected_data_sets.is_empty() {
            az.variable_candidates.iter().filter(|v| v.selected).count()
        } else {
            az.selected_data_sets.len().min(total)
        };
        let num_n = az.variable_candidates.iter().filter(|v| matches!(v.role, VariableRole::Continuous | VariableRole::Calculated)).count();
        let cat_n = az.variable_candidates.iter().filter(|v| v.role == VariableRole::Categorical).count();
        let lbl_n = az.variable_candidates.iter().filter(|v| v.role == VariableRole::Label).count();
        return Some(format!("Columns: {selected}/{total} selected ({num_n} NUM, {cat_n} CAT, {lbl_n} LBL)"));
    }
    let src_id = az.source_sheet_id.as_ref()?;
    let ds = resolve_source_data_sheet(doc, src_id)?;
    let count_selected = |total: usize| if az.selected_data_sets.is_empty() { total } else { az.selected_data_sets.len().min(total) };
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let x_title = if xy.x_title.trim().is_empty() { "X" } else { xy.x_title.trim() };
            let total = xy.data_sets.len();
            Some(format!("X: {x_title}  |  Y data sets: {}/{total}", count_selected(total)))
        }
        TableArchetype::Survival(s) => {
            let t_title = if s.time_title.trim().is_empty() { "Time" } else { s.time_title.trim() };
            let total = s.cohorts.len();
            Some(format!("Time: {t_title}  |  Cohorts: {}/{total}", count_selected(total)))
        }
        TableArchetype::Column(c) => {
            let total = c.data_sets.len();
            Some(format!("Groups: {}/{total} included", count_selected(total)))
        }
        TableArchetype::Grouped(g) => {
            let total = g.data_sets.len();
            Some(format!("Column groups: {}/{total} included", count_selected(total)))
        }
        TableArchetype::Contingency(c) => {
            let total = c.data_sets.len();
            Some(format!("Contingency columns: {}/{total} included", count_selected(total)))
        }
        TableArchetype::Nested(n) => {
            let total = n.groups.len();
            Some(format!("Nested groups: {}/{total} included", count_selected(total)))
        }
        TableArchetype::PartsOfWhole(p) => {
            let total = p.data_sets.len();
            Some(format!("Data sets: {}/{total} included", count_selected(total)))
        }
        TableArchetype::MultipleVariables(mv) => {
            let total = mv.variables.len();
            Some(format!("Variables: {}/{total} included", count_selected(total)))
        }
    }
}

fn render_analyze_datasets_pane(
    ui: &mut Ui,
    app: &UiApp,
    az: &AnalyzeDialogState,
    locale: &str,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let is_pca_or_pcr = matches!(az.selected_entry_id.as_deref(), Some("stats.pca" | "stats.pcr" | "pca" | "pcr"));
    let mut synced_pca_preds = az.pca_predictors.clone();
    for &c in &az.selected_data_sets {
        if !synced_pca_preds.contains(&c) {
            synced_pca_preds.push(c);
        }
    }
    synced_pca_preds.sort_unstable();

    if let Some(role_summary) = summarize_source_column_roles(app.document(), az) {
        render_clipped_text(
            ui,
            meta,
            ClippedTextSpec {
                widget_id: "analyze.column_roles_summary",
                role: "status",
                text: &role_summary,
                font_size: tokens.metrics.font_ui_small_pt,
                color: tokens.text_muted,
                z_layer: ZLayer::ModalDialog,
                tooltip: Some(&role_summary),
                record_meta: true,
            },
        );
        ui.add_space(tokens.metrics.space_xs);
    }

    if is_pca_or_pcr && !az.variable_candidates.is_empty() {
        render_section_title(ui, tokens, "PCA Predictors / PCR Outcome");
        let is_pcr = matches!(az.selected_entry_id.as_deref(), Some("stats.pcr" | "pcr"));
        for var in &az.variable_candidates {
            let pred_on = synced_pca_preds.contains(&var.col_index);
            ui.horizontal_wrapped(|ui| {
                let pred_lbl = if is_pcr { format!("Pred: {}", var.title) } else { format!("Predictor: {}", var.title) };
                if render_modal_checkbox(
                    ui,
                    tokens,
                    meta,
                    &format!("analyze.pca.pred.{}", var.col_index),
                    &pred_lbl,
                    pred_on,
                    &ControlEnablement::enabled(),
                ) {
                    let mut next = synced_pca_preds.clone();
                    if let Some(pos) = next.iter().position(|&c| c == var.col_index) {
                        next.remove(pos);
                    } else {
                        next.push(var.col_index);
                        next.sort_unstable();
                    }
                    intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetPcaPredictors { cols: next }));
                }
                if is_pcr {
                    let pcr_en = r10_pcr_outcome_column(var.col_index, &synced_pca_preds);
                    if render_modal_radio(
                        ui,
                        tokens,
                        meta,
                        &format!("analyze.pcr.outcome.{}", var.col_index),
                        "Outcome (Y)",
                        az.pcr_outcome_column == Some(var.col_index),
                        &pcr_en,
                    ) {
                        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetPcrOutcome { col: var.col_index }));
                    }
                }
            });
        }
        ui.add_space(tokens.metrics.space_sm);
    }

    if !az.variable_candidates.is_empty() {
        render_section_title(ui, tokens, "Variables & Role Filter");
        ui.horizontal_wrapped(|ui| {
            for (slug, lbl, target) in [
                ("all", "All", VariableRoleFilter::All),
                ("continuous", "Continuous", VariableRoleFilter::ContinuousOnly),
                ("categorical", "Categorical", VariableRoleFilter::CategoricalOnly),
                ("label", "Label", VariableRoleFilter::LabelOnly),
                ("calculated", "Calculated", VariableRoleFilter::CalculatedOnly),
            ] {
                if render_modal_seg_btn(
                    ui,
                    tokens,
                    meta,
                    &format!("analyze.mv.filter.{slug}"),
                    lbl,
                    az.role_filter == target,
                    &ControlEnablement::enabled(),
                ) {
                    intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetMvRoleFilter { filter: target }));
                }
            }
        });
        ui.add_space(tokens.metrics.space_xs);
        for var in az.filtered_variables() {
            let checked = if is_pca_or_pcr {
                synced_pca_preds.contains(&var.col_index)
            } else {
                az.selected_data_sets.contains(&var.col_index) || (az.selected_data_sets.is_empty() && var.selected)
            };
            ui.horizontal(|ui| {
                render_mv_role_badge(ui, tokens, var.role, var.role_inferred);
                if render_modal_checkbox(
                    ui,
                    tokens,
                    meta,
                    &format!("analyze.mv.var.{}", var.col_index),
                    &var.title,
                    checked,
                    &ControlEnablement::enabled(),
                ) {
                    if is_pca_or_pcr {
                        let mut next = synced_pca_preds.clone();
                        if let Some(pos) = next.iter().position(|&c| c == var.col_index) {
                            next.remove(pos);
                        } else {
                            next.push(var.col_index);
                            next.sort_unstable();
                        }
                        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetPcaPredictors { cols: next }));
                    } else {
                        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::ToggleMvVar { col: var.col_index }));
                    }
                }
            });
        }
    } else if let Some(src_id) = az.source_sheet_id.as_ref() {
        render_section_title(ui, tokens, "Data Sets / Columns");
        let titles = column_titles_for_draft(app.document(), Some(src_id));
        let all_selected = az.selected_data_sets.is_empty();
        if render_modal_checkbox(ui, tokens, meta, "analyze.dataset.all", "All Data Sets", all_selected, &ControlEnablement::enabled()) {
            intents.push(UiIntent::SetAnalyzeSelectedDatasets { cols: Vec::new() });
        }
        for (idx, col_title) in titles.iter().enumerate() {
            let checked = az.selected_data_sets.is_empty() || az.selected_data_sets.contains(&idx);
            let fallback_title;
            let label = if col_title.trim().is_empty() {
                fallback_title = format!("Data Set {}", curvebook_doc::default_column_label(idx));
                fallback_title.as_str()
            } else {
                col_title.as_str()
            };
            if render_modal_checkbox(ui, tokens, meta, &format!("analyze.dataset.{idx}"), label, checked, &ControlEnablement::enabled()) {
                let mut next: Vec<usize> = if az.selected_data_sets.is_empty() {
                    (0..titles.len()).collect()
                } else {
                    az.selected_data_sets.iter().copied().filter(|&c| c < titles.len()).collect()
                };
                next.sort_unstable();
                next.dedup();
                if let Some(pos) = next.iter().position(|&c| c == idx) {
                    if next.len() > 1 {
                        next.remove(pos);
                    }
                } else {
                    next.push(idx);
                    next.sort_unstable();
                    next.dedup();
                }
                if !titles.is_empty() && next.len() == titles.len() {
                    next.clear();
                }
                intents.push(UiIntent::SetAnalyzeSelectedDatasets { cols: next });
            }
        }
    }

    render_analyze_entry_specific_options(ui, app, az, locale, tokens, meta, intents);
}

fn render_analyze_dose_response_scale_section(
    ui: &mut Ui,
    app: &UiApp,
    az: &AnalyzeDialogState,
    locale: &str,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !matches!(az.selected_entry_id.as_deref(), Some("fit.nonlinear" | "nonlinear_regression" | "nonlinear")) || az.custom_dsl.is_some() {
        return;
    }
    ui.add_space(tokens.metrics.space_sm);
    render_section_title(ui, tokens, tr(locale, "analyze.dose_x_scale.heading"));
    let prompt = tr(locale, "analyze.dose_x_scale.prompt");
    render_wrapped_note(ui, meta, tokens, "analyze.dose_x_scale.prompt", prompt);
    let effective_scale = az.effective_dose_response_x_scale();
    if render_modal_radio(
        ui,
        tokens,
        meta,
        "analyze.dose_x_scale.raw",
        tr(locale, "analyze.dose_x_scale.raw"),
        effective_scale == DoseResponseXScale::Raw,
        &ControlEnablement::enabled(),
    ) {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetDoseResponseXScale { scale: DoseResponseXScale::Raw }));
    }
    if render_modal_radio(
        ui,
        tokens,
        meta,
        "analyze.dose_x_scale.log",
        tr(locale, "analyze.dose_x_scale.log"),
        effective_scale == DoseResponseXScale::LogTransformed,
        &ControlEnablement::enabled(),
    ) {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetDoseResponseXScale { scale: DoseResponseXScale::LogTransformed }));
    }

    let eq_id = if az.equation_id.trim().is_empty() { "log_agonist_vs_response_4pl" } else { az.equation_id.as_str() };
    let eq_name = curvebook_fit::get_builtin_model(eq_id).map_or_else(|| eq_id.to_owned(), |m| m.name().to_owned());
    let model_line = format!("{}: {eq_name}", tr(locale, "analyze.dose_x_scale.model"));
    render_wrapped_note(ui, meta, tokens, "analyze.dose_x_scale.model_summary", &model_line);

    render_analyze_log_x_scale_warning(ui, app, az, tokens, meta, intents);
}

fn render_analyze_log_x_scale_warning(
    ui: &mut Ui,
    app: &UiApp,
    az: &AnalyzeDialogState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Some(src_id) = az.source_sheet_id.as_ref() else {
        return;
    };
    let xs = crate::egui_shell::fit_modal::collect_sheet_active_x_values(app.document(), src_id, None, &az.mv_x_columns);
    let eq_id = if az.equation_id.trim().is_empty() { "log_agonist_vs_response_4pl" } else { az.equation_id.as_str() };
    let Some(warn) = curvebook_fit::detect_dose_response_x_scale_mismatch(eq_id, &xs) else {
        return;
    };
    let is_log_model = curvebook_fit::is_log_x_equation_id(eq_id);
    ui.add_space(tokens.metrics.space_sm);
    egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(egui::Stroke::new(tokens.metrics.stroke_thin_pt, tokens.warning))
        .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
        .inner_margin(Vec2::new(tokens.metrics.space_md, tokens.metrics.space_xs))
        .show(ui, |ui| {
            let alt_name = warn
                .suggested_equation_id
                .as_deref()
                .map(|alt_id| curvebook_fit::get_builtin_model(alt_id).map_or_else(|| alt_id.to_owned(), |m| m.name().to_owned()));
            let msg = if let Some(ref name) = alt_name {
                if is_log_model {
                    format!("X-scale mismatch: {} Suggested non-log counterpart: {name}.", warn.reason)
                } else {
                    format!("X-scale mismatch: {} Suggested log-transformed counterpart: {name}.", warn.reason)
                }
            } else {
                format!("X-scale mismatch: {} Transform X to log10(X) before fitting this log-X model.", warn.reason)
            };
            crate::egui_shell::stat_anova_modal::render_selectable_status_text(
                ui,
                meta,
                ClippedTextSpec {
                    widget_id: "analyze.warning.log_x_scale",
                    role: "status",
                    text: &msg,
                    font_size: tokens.metrics.font_ui_small_pt,
                    color: tokens.warning,
                    z_layer: ZLayer::ModalDialog,
                    tooltip: Some(&msg),
                    record_meta: true,
                },
            );
            if let (Some(alt_id), Some(name)) = (&warn.suggested_equation_id, &alt_name) {
                ui.add_space(tokens.metrics.space_xs);
                let switch_wid = if is_log_model { "analyze.warning.switch_non_log" } else { "analyze.warning.switch_log" };
                if render_modal_action_button(ui, tokens, meta, switch_wid, &format!("Switch to {name}"), false, false, &ControlEnablement::enabled())
                {
                    intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetEquationId { equation_id: alt_id.clone() }));
                }
            }
        });
}

fn render_analyze_outlier_options(
    ui: &mut Ui,
    az: &AnalyzeDialogState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    ui.add_space(6.0);
    render_section_title(ui, tokens, "Outlier Identification Mode");
    let is_grubbs = az.outlier_method == "grubbs";
    if render_modal_radio(ui, tokens, meta, "analyze.outlier.rout", "ROUT (Robust regression + FDR Q%)", !is_grubbs, &ControlEnablement::enabled()) {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetOutlierMethod { method: String::from("rout") }));
    }
    if render_modal_radio(ui, tokens, meta, "analyze.outlier.grubbs", "Grubbs' test (Alpha threshold)", is_grubbs, &ControlEnablement::enabled()) {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetOutlierMethod { method: String::from("grubbs") }));
    }
    let step = render_stepper_row(
        ui,
        tokens,
        meta,
        StepperSpec {
            id_prefix: "analyze.outlier.param",
            label: if is_grubbs { "Significance Alpha" } else { "Max Desired FDR Q (%)" },
            value_text: &if is_grubbs { format!("{:.3}", az.outlier_alpha) } else { format!("{:.1}%", az.outlier_fdr_q_percent) },
            enablement: &ControlEnablement::enabled(),
        },
    );
    if step < 0 {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::StepOutlierParam { delta: if is_grubbs { -0.01 } else { -1.0 } }));
    } else if step > 0 {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::StepOutlierParam { delta: if is_grubbs { 0.01 } else { 1.0 } }));
    }
    if is_grubbs
        && render_modal_checkbox(
            ui,
            tokens,
            meta,
            "analyze.outlier.iterative",
            "Iterative Grubbs (until no outlier)",
            az.outlier_iterative,
            &ControlEnablement::enabled(),
        )
    {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::ToggleOutlierIterative));
    }
}

fn render_analyze_corr_options(ui: &mut Ui, az: &AnalyzeDialogState, tokens: &Tokens, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let resolved_corr = curvebook_doc::CorrelationMethod::resolve(az.corr_spearman_rank, az.corr_method);
    ui.add_space(6.0);
    crate::egui_shell::stat_anova_modal::render_section_title(ui, tokens, "Correlation Options");
    for (wid, lbl, active) in [
        ("analyze.corr.pearson", "Pearson r", resolved_corr == curvebook_doc::CorrelationMethod::Pearson),
        ("analyze.corr.spearman", "Spearman r_s", resolved_corr == curvebook_doc::CorrelationMethod::Spearman),
        ("analyze.corr.kendall", tr(tokens.locale, "corr.method.kendall"), resolved_corr == curvebook_doc::CorrelationMethod::KendallTauB),
    ] {
        if render_modal_radio(ui, tokens, meta, wid, lbl, active, &ControlEnablement::enabled()) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from(wid) });
        }
    }
    if render_modal_checkbox(
        ui,
        tokens,
        meta,
        "analyze.correlation_all_pairs",
        "All pairwise matrix (enables correlation heatmap)",
        az.correlation_all_pairs,
        &ControlEnablement::enabled(),
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.correlation_all_pairs") });
    }
    if !az.correlation_all_pairs {
        ui.label(
            egui::RichText::new("Engine computes all selected column pairs; unchecking disables heatmap graph creation.")
                .small()
                .color(tokens.text_muted),
        );
    }
    let heat_en = r7_correlation_heatmap_toggle(az.correlation_all_pairs);
    if render_modal_checkbox(ui, tokens, meta, "analyze.correlation.heatmap", "Generate correlation heatmap graph", az.correlation_heatmap, &heat_en)
    {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.correlation.heatmap") });
    }
}

fn render_analyze_entry_specific_options(
    ui: &mut Ui,
    app: &UiApp,
    az: &AnalyzeDialogState,
    locale: &str,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    render_analyze_dose_response_scale_section(ui, app, az, locale, tokens, meta, intents);
    if matches!(az.selected_entry_id.as_deref(), Some("stats.outliers" | "outliers")) {
        render_analyze_outlier_options(ui, az, tokens, meta, intents);
    }
    if matches!(az.selected_entry_id.as_deref(), Some("stats.corr_matrix" | "correlation" | "correlation_matrix")) {
        render_analyze_corr_options(ui, az, tokens, meta, intents);
    }
    if matches!(az.selected_entry_id.as_deref(), Some("stats.pca" | "pca")) {
        ui.add_space(4.0);
        if render_modal_checkbox(
            ui,
            tokens,
            meta,
            "analyze.pca.biplot",
            tr(tokens.locale, "pca.generate_biplot"),
            az.pca_biplot,
            &ControlEnablement::enabled(),
        ) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.pca.biplot") });
        }
    }
    if matches!(az.selected_entry_id.as_deref(), Some("stats.clustering" | "clustering")) {
        ui.add_space(4.0);
        if render_modal_checkbox(
            ui,
            tokens,
            meta,
            "analyze.cluster.dendrogram",
            tr(tokens.locale, "cluster.generate_dendrogram"),
            az.clustering_dendrogram,
            &ControlEnablement::enabled(),
        ) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.cluster.dendrogram") });
        }
    }
    if matches!(az.selected_entry_id.as_deref(), Some("transform.curve_calculus" | "curve_calculus")) {
        ui.add_space(4.0);
        if render_modal_checkbox(
            ui,
            tokens,
            meta,
            "analyze.curve_calculus.create_graph",
            tr(tokens.locale, "curve_calc.create_graph"),
            az.curve_calculus_create_graph,
            &ControlEnablement::enabled(),
        ) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.curve_calculus.create_graph") });
        }
    }
    if az.selected_entry_id.as_deref() == Some("stats.pvalue_stack") {
        ui.add_space(6.0);
        crate::egui_shell::stat_anova_modal::render_section_title(ui, tokens, "P-Value Stack Options");
        let cur_method_lbl = az.pvalue_stack_method.label();
        let method_resp = crate::egui_shell::widgets::dropdown("analyze.pvalue_stack.method", cur_method_lbl)
            .show_ui(ui, |ui| {
                for m in PValueStackMethod::ALL {
                    if ui.selectable_label(m == az.pvalue_stack_method, m.label()).clicked() {
                        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetPValueStackMethod { method: m }));
                    }
                }
            })
            .response;
        record_widget(
            ui,
            meta,
            &method_resp,
            "analyze.pvalue_stack.method",
            "combobox",
            cur_method_lbl,
            None,
            Some(json!(cur_method_lbl)),
            true,
            None,
            ZLayer::ModalDialog,
            false,
            None,
        );

        let thresh_step = render_stepper_row(
            ui,
            tokens,
            meta,
            StepperSpec {
                id_prefix: "analyze.pvalue_stack.threshold",
                label: if az.pvalue_stack_method.is_fdr() { "Desired FDR Q" } else { "FWER Alpha" },
                value_text: &format!("{:.3}", az.pvalue_stack_threshold),
                enablement: &ControlEnablement::enabled(),
            },
        );
        if thresh_step != 0 {
            let next_t = (az.pvalue_stack_threshold + if thresh_step > 0 { 0.01 } else { -0.01 }).clamp_or_lo(0.001, 0.50);
            intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetPValueStackThreshold { threshold: next_t }));
        }

        let titles = column_titles_for_draft(app.document(), az.source_sheet_id.as_ref());
        let col_count = titles.len();
        let col_lbl = az
            .pvalue_stack_column
            .and_then(|c| titles.get(c).cloned().or_else(|| Some(format!("Col {}", c + 1))))
            .unwrap_or_else(|| String::from("All"));
        if render_modal_seg_btn(
            ui,
            tokens,
            meta,
            "analyze.pvalue_stack.column",
            &format!("Source Column: {col_lbl}"),
            false,
            &ControlEnablement::enabled(),
        ) {
            let next_col = if col_count == 0 {
                None
            } else {
                match az.pvalue_stack_column {
                    None => Some(0usize),
                    Some(c) if c + 1 < col_count => Some(c + 1),
                    Some(_) => None,
                }
            };
            intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetPValueStackColumn { column: next_col }));
        }
    }
    if matches!(az.selected_entry_id.as_deref(), Some("stats.factorial_anova" | "two_way_anova")) {
        ui.add_space(6.0);
        crate::egui_shell::stat_anova_modal::render_section_title(ui, tokens, "REML Residual Covariance Structure");
        let cov_en = crate::modal_predicates::evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "analyze.factorial.residual_covariance");
        let cov_lbl = match az.factorial_residual_covariance {
            curvebook_doc::ResidualCovariance::CompoundSymmetry => "Compound Symmetry",
            curvebook_doc::ResidualCovariance::Unstructured => "Unstructured",
        };
        if render_modal_seg_btn(ui, tokens, meta, "analyze.factorial.residual_covariance", cov_lbl, false, &cov_en) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.factorial.residual_covariance") });
        }
    }
}

/// Render `DuplicateAnalysisPrompt` disambiguation modal.
pub fn render_duplicate_analysis_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> StatsModalFrameReport {
    let ActiveDialog::DuplicateAnalysisPrompt { existing_result_ids, .. } = &app.canvas_dialogs.active_dialog else {
        return StatsModalFrameReport::default();
    };
    let locale = normalize_locale(&app.locale);
    let az = &app.canvas_dialogs.analyze;
    let doc = app.document();

    let capture = show_wave4_modal(
        ctx,
        tokens,
        meta,
        intents,
        state,
        Wave4ModalShell {
            widget_id: "dialog.duplicate_analysis",
            title: tr(locale, "w6.view.modal.analysis_already_exists"),
            subtitle_or_banner: Some("An analysis of this type already exists on this source sheet."),
            banner_widget_id: "analyze_picker.dup.banner",
            max_width_pt: 520.0,
            max_height_pt: 380.0,
            use_body_scroll: true,
            footer_reserve_pt: 40.0,
        },
        |_, _, _, _| {},
        |ui, _state, _w, _h, meta, intents| {
            let is_create = az.duplicate_choice == DuplicateChoice::CreateNew;
            if render_modal_radio(
                ui,
                tokens,
                meta,
                "analyze_picker.dup.create_new",
                "Create a new ResultSheet",
                is_create,
                &ControlEnablement::enabled(),
            ) {
                intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetDuplicateChoice { choice: DuplicateChoice::CreateNew }));
            }
            if render_modal_radio(
                ui,
                tokens,
                meta,
                "analyze_picker.dup.modify_existing",
                "Modify existing analysis parameters & results",
                !is_create,
                &ControlEnablement::enabled(),
            ) {
                intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetDuplicateChoice { choice: DuplicateChoice::ModifyExisting }));
            }

            if !is_create && !existing_result_ids.is_empty() {
                ui.add_space(tokens.metrics.space_sm);
                render_section_title(ui, tokens, tr(locale, "analyze_picker.dup.choose_existing"));
                let selected_id = az.duplicate_target_id.as_deref().or_else(|| existing_result_ids.first().map(SheetId::as_str)).unwrap_or("");
                let labels = crate::dialogs_canvas::format_duplicate_result_labels(doc, existing_result_ids);
                for (idx, (rid, lbl)) in existing_result_ids.iter().zip(labels.iter()).enumerate() {
                    if render_modal_radio(
                        ui,
                        tokens,
                        meta,
                        &format!("analyze_picker.dup.target.{idx}"),
                        lbl,
                        selected_id == rid.as_str(),
                        &ControlEnablement::enabled(),
                    ) {
                        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetDuplicateTarget { target_id: rid.as_str().to_owned() }));
                    }
                }
            }
        },
        |ui, _state, meta, intents| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if render_modal_action_button(ui, tokens, meta, "modal.ok", tr(locale, "btn.ok"), true, false, &ControlEnablement::enabled()) {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                }
                if render_modal_action_button(ui, tokens, meta, "modal.cancel", tr(locale, "btn.cancel"), false, false, &ControlEnablement::enabled())
                {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            });
        },
    );

    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }
    StatsModalFrameReport::from(capture)
}

/// Render `Change Data Analyzed...` retargeting modal.
pub fn render_change_data_analyzed_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> StatsModalFrameReport {
    let ActiveDialog::ChangeDataAnalyzed { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return StatsModalFrameReport::default();
    };
    let cd = &app.canvas_dialogs.change_data;
    let doc = app.document();
    let rs_title = doc.result_sheet(result_sheet_id).map_or("Result", |rs| rs.title());
    let subtitle = format!("Retargeting `{rs_title}` ({} candidate tables)", cd.candidates.len());
    let ok_en = cd
        .selected_target_id
        .as_ref()
        .map(|_| ControlEnablement::enabled())
        .unwrap_or_else(|| ControlEnablement::disabled("Select a compatible source DataSheet."));
    let locale = normalize_locale(&app.locale);

    let capture = show_wave4_modal(
        ctx,
        tokens,
        meta,
        intents,
        state,
        Wave4ModalShell {
            widget_id: "dialog.change_data_analyzed",
            title: tr(locale, "btn.change_data_analyzed"),
            subtitle_or_banner: Some(&subtitle),
            banner_widget_id: "change_data.status_banner",
            max_width_pt: 620.0,
            max_height_pt: 480.0,
            use_body_scroll: true,
            footer_reserve_pt: 40.0,
        },
        |_, _, _, _| {},
        |ui, _state, _w, _h, meta, intents| {
            render_section_title(ui, tokens, "Compatible Source DataSheets");
            if cd.candidates.is_empty() {
                render_clipped_text(
                    ui,
                    meta,
                    ClippedTextSpec {
                        widget_id: "change_data.empty",
                        role: "status",
                        text: "No DataSheets available in document.",
                        font_size: 11.5,
                        color: tokens.text_muted,
                        z_layer: ZLayer::ModalDialog,
                        tooltip: None,
                        record_meta: true,
                    },
                );
            } else {
                for (idx, cand) in cd.candidates.iter().enumerate() {
                    let selected = cd.selected_target_id.as_ref() == Some(&cand.sheet_id);
                    let en = if cand.compatible {
                        ControlEnablement::enabled()
                    } else {
                        ControlEnablement::disabled(cand.incompatible_reason.as_deref().unwrap_or("Incompatible table archetype"))
                    };
                    let (rows, cols, _) = source_table_shape(doc, Some(&cand.sheet_id));
                    let lbl = format!("{} [{} — {}×{}]", cand.title, cand.table_kind.label(), rows, cols);
                    if render_modal_radio(ui, tokens, meta, &format!("change_data.candidate.{idx}"), &lbl, selected, &en) {
                        intents.push(UiIntent::SelectRetargetSource { target_data_sheet_id: cand.sheet_id.clone() });
                    }
                }
            }

            if let Some(target_id) = &cd.selected_target_id {
                let titles = column_titles_for_draft(doc, Some(target_id));
                if !titles.is_empty() {
                    ui.add_space(8.0);
                    render_section_title(ui, tokens, "Columns Included After Retargeting");
                    if render_modal_checkbox(
                        ui,
                        tokens,
                        meta,
                        "change_data.col.all",
                        "All Columns",
                        cd.selected_data_sets.is_empty(),
                        &ControlEnablement::enabled(),
                    ) {
                        intents.push(UiIntent::SetRetargetSelectedDatasets { cols: Vec::new() });
                    }
                    for (ci, col_name) in titles.iter().enumerate() {
                        let on = cd.selected_data_sets.is_empty() || cd.selected_data_sets.contains(&ci);
                        if render_modal_checkbox(ui, tokens, meta, &format!("change_data.col.{ci}"), col_name, on, &ControlEnablement::enabled()) {
                            let mut next = if cd.selected_data_sets.is_empty() { (0..titles.len()).collect() } else { cd.selected_data_sets.clone() };
                            if let Some(pos) = next.iter().position(|&c| c == ci) {
                                if next.len() > 1 {
                                    next.remove(pos);
                                }
                            } else {
                                next.push(ci);
                                next.sort_unstable();
                                next.dedup();
                            }
                            if !titles.is_empty() && next.len() == titles.len() {
                                next.clear();
                            }
                            intents.push(UiIntent::SetRetargetSelectedDatasets { cols: next });
                        }
                    }
                }
            }
        },
        |ui, _state, meta, intents| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if render_modal_action_button(ui, tokens, meta, "modal.ok", tr(locale, "btn.ok"), true, false, &ok_en) {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                }
                if render_modal_action_button(ui, tokens, meta, "modal.cancel", tr(locale, "btn.cancel"), false, false, &ControlEnablement::enabled())
                {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            });
        },
    );

    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if !ctx.egui_wants_keyboard_input() && ok_en.enabled && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }
    StatsModalFrameReport::from(capture)
}

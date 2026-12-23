//! `Analyze Data...`, `DuplicateAnalysisPrompt`, and `Change Data Analyzed...` modals (§8.7).

use curvebook_doc::{DataSheet, PValueStackMethod, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, TableKind, VariableRole};
use curvebook_math::SafeClamp;
use egui::{Context, Id, Key, Modifiers, Ui, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{
    ActiveDialog, AnalysisCatalogItem, AnalyzeDialogState, DoseResponseXScale, DuplicateChoice, VariableRoleFilter, catalog_item_by_id,
    subcolumn_mode_label,
};
use crate::egui_shell::AnalyzePickerIntent;
use crate::i18n::{analysis_summary, analysis_title, normalize_locale, table_kind_label, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::{ControlEnablement, evaluate_dialog_button, r7_correlation_heatmap_toggle, r10_pcr_outcome_column};

use crate::egui_shell::form_ctx::{FormCtx, RadioItem, SegmentItem, StepperRowSpec};
use crate::egui_shell::inspect_bridge::ModalCaptureReport;
use crate::egui_shell::stat_anova_modal::{ClippedTextSpec, column_titles_for_draft, render_clipped_text};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

use super::StatsModalsEguiState;
use super::helpers::{
    AnalysisModalHost, ModalActionButtonSpec, XScaleWarningBannerSpec, render_modal_action_button, render_x_scale_warning_banner,
    resolve_source_data_sheet, show_analysis_modal,
};
use crate::egui_shell::ui_kit::ModalShellSpec;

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
) -> ModalCaptureReport {
    let ActiveDialog::AnalyzeSheet { .. } = &app.canvas_dialogs.active_dialog else {
        ctx.data_mut(|d| d.remove::<bool>(Id::unique("analyze_modal.init_focus")));
        return ModalCaptureReport::default();
    };
    let az = &app.canvas_dialogs.analyze;
    let doc = app.document();
    let locale = normalize_locale(&app.locale);
    let total_compatible = az.compatible_entry_count();
    let src_name = az
        .source_sheet_id
        .as_ref()
        .and_then(|id| doc.data_sheet(id).map(|ds| ds.title.as_str()).or_else(|| doc.result_sheet(id).map(|rs| rs.title())))
        .unwrap_or_else(|| tr(locale, "analyze.active_sheet"));
    let count_text = tr(locale, "analyze.compatible_count").replace("{n}", &total_compatible.to_string());
    let subtitle = if let Some(kind) = az.source_table_kind {
        format!("{src_name} ({})  |  {count_text}", table_kind_label(locale, kind))
    } else {
        format!("{src_name}  |  {count_text}")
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
    let validation_error = az.validation_error();
    let wants_kb_before = ctx.egui_wants_keyboard_input();

    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.analyze_sheet", tr(locale, "w6.view.modal.analyze_data"), 780.0, 640.0)
            .with_banner(validation_error.as_deref(), "analyze.status_banner")
            .with_footer_reserve(40.0),
        |ui, state, meta, intents| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            render_wrapped_note(&mut form, "analyze.subtitle", &subtitle);
            form.ui.add_space(tokens.metrics.space_xs);

            let mut source_choices: Vec<(SheetId, String)> = doc
                .data_sheets
                .iter()
                .map(|ds| (ds.id.clone(), format!("{} ({})", ds.title, table_kind_label(locale, ds.archetype.kind()))))
                .collect();
            for rs in &doc.result_sheets {
                if rs.analyzable_data.is_some() || az.source_sheet_id.as_ref() == Some(&rs.id) {
                    source_choices.push((rs.id.clone(), format!("{} (Result)", rs.title())));
                }
            }

            form.horizontal(|row| {
                if !source_choices.is_empty() {
                    let cur_label = az
                        .source_sheet_id
                        .as_ref()
                        .and_then(|cur| source_choices.iter().find(|(id, _)| id == cur).map(|(_, lbl)| lbl.clone()))
                        .unwrap_or_else(|| src_name.to_owned());
                    let mut picked: Option<SheetId> = None;
                    let drop_resp = crate::egui_shell::widgets::dropdown("analyze.source_table", cur_label)
                        .width(200.0)
                        .emphasized_border(true)
                        .show_ui(row.ui, |ui| {
                            for (sid, lbl) in &source_choices {
                                let is_cur = az.source_sheet_id.as_ref() == Some(sid);
                                if ui
                                    .add(crate::egui_shell::ui_kit::egui_button(ui, lbl, crate::egui_shell::ui_kit::ButtonRole::Toggle, is_cur))
                                    .clicked()
                                    && !is_cur
                                {
                                    picked = Some(sid.clone());
                                }
                            }
                        });
                    row.record_response(
                        &drop_resp.response,
                        crate::egui_shell::FrameInspectEntryInput::new("analyze.source_table", "combobox", "Source table")
                            .value(az.source_sheet_id.as_ref().map(|id| json!(id.as_str()))),
                    );
                    if let Some(next_id) = picked {
                        intents.push_ui("ui.analyze.open", json!({ "sheet_id": next_id.as_str() }));
                    }
                }
                let clear_lbl = tr(locale, "gallery.clear_selection");
                let clear_w = 88.0;
                let edit_w = (row.ui.available_width() - clear_w - tokens.metrics.space_md).max(120.0);
                let search_id = Id::unique("analyze.search.input");
                let search_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
                    ui.add_sized(
                        Vec2::new(edit_w, tokens.metrics.min_hit_target_pt),
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut state.analyze_query_draft)
                            .id(search_id)
                            .hint_text(tr(locale, "analyze.search.placeholder")),
                    )
                });
                if state.analyze_focus_requested {
                    search_resp.request_focus();
                    if !ctx.will_discard() {
                        state.analyze_focus_requested = false;
                    }
                }
                if search_resp.changed() {
                    intents.push(UiIntent::SetAnalyzeQuery { query: state.analyze_query_draft.clone() });
                }
                row.record_response(
                    &search_resp,
                    crate::egui_shell::FrameInspectEntryInput::new("analyze.search", "textbox", "Search analyses")
                        .value(Some(json!(state.analyze_query_draft))),
                );

                let clear_en = if state.analyze_query_draft.trim().is_empty() {
                    ControlEnablement::disabled(tr(locale, "analyze.search.clear_disabled"))
                } else {
                    ControlEnablement::enabled()
                };
                if render_modal_action_button(
                    row.ui,
                    tokens,
                    row.meta,
                    ModalActionButtonSpec {
                        widget_id: "analyze.search.clear",
                        label: clear_lbl,
                        primary: false,
                        selected: false,
                        enablement: &clear_en,
                    },
                ) {
                    state.analyze_query_draft.clear();
                    state.analyze_focus_requested = true;
                    intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::ClearSearch));
                }
            });
        },
        |ui, state, avail_w, _avail_h, meta, intents| {
            let narrow = avail_w < 540.0;
            if narrow {
                render_analyze_entries_pane(ui, app, az, locale, tokens, meta, intents);
                ui.add_space(tokens.metrics.space_md);
                let mut form = FormCtx::modal(ui, tokens, meta);
                render_analyze_datasets_pane(&mut form, app, state, az, locale, intents);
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
                        let mut form = FormCtx::modal(ui, tokens, meta);
                        render_analyze_datasets_pane(&mut form, app, state, az, locale, intents);
                    });
                });
            }
        },
        |ui, _state, meta, intents| {
            ui.horizontal(|ui| {
                render_ok_cancel_footer(ui, tokens, meta, locale, &ok_en, intents);
            });
        },
    );

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && ok_en.enabled
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
    {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }
    capture
}

fn render_ok_cancel_footer(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    ok_en: &ControlEnablement,
    intents: &mut PendingUiIntents,
) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if render_modal_action_button(
            ui,
            tokens,
            meta,
            ModalActionButtonSpec { widget_id: "modal.ok", label: tr(locale, "btn.ok"), primary: true, selected: false, enablement: ok_en },
        ) {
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
            let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ui.ctx());
            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        }
    });
}

fn render_wrapped_note(form: &mut FormCtx<'_>, widget_id: &str, text: &str) {
    let resp =
        form.ui.add(egui::Label::new(egui::RichText::new(text).size(form.tokens.metrics.font_ui_small_pt).color(form.tokens.text_muted)).wrap());
    form.record_response(&resp, crate::egui_shell::FrameInspectEntryInput::new(widget_id, "status", text));
}

fn render_analyze_entry_radio(form: &mut FormCtx<'_>, app: &UiApp, item: &'static AnalysisCatalogItem, intents: &mut PendingUiIntents) {
    let locale = normalize_locale(&app.locale);
    let selected = app.canvas_dialogs.analyze.selected_entry_id.as_deref() == Some(item.id);
    let en = crate::modal_predicates::evaluate_dialog_widget(&app.canvas_dialogs, app.document(), &format!("analyze.entry.{}", item.id));
    let label = analysis_title(locale, item.id, item.label);
    let summary = analysis_summary(locale, item.id, item.summary);
    if form.modal_radio_with_tooltip(&format!("analyze.entry.{}", item.id), label, selected, &en, summary) {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SelectCatalogEntry { entry_id: item.id.to_owned() }));
    }
}

fn analyze_category_rank(id: &str) -> (usize, &'static str) {
    if id.starts_with("transform.") {
        (3, "Transform & Clean")
    } else if id.starts_with("fit.")
        || matches!(id, "stats.simple_logistic" | "stats.glm" | "stats.passing_bablok" | "stats.corr_matrix" | "stats.ancova")
    {
        (0, "Curve Fitting & Regression")
    } else if matches!(
        id,
        "stats.descriptive"
            | "stats.normality"
            | "stats.frequency_distribution"
            | "stats.outliers"
            | "stats.levene"
            | "stats.pca"
            | "stats.pcr"
            | "stats.clustering"
            | "stats.multiple_imputation"
            | "stats.pvalue_stack"
    ) {
        (2, "Descriptive & QC")
    } else {
        (1, "Compare Groups")
    }
}

pub(super) const SEARCH_ALIAS_RULES: &[(&[&str], &[&str])] = &[
    (&["dose", "ic50", "ec50", "4pl", "sigmoid", "hill"], &["fit.nonlinear"]),
    (&["kaplan", "log-rank", "logrank"], &["stats.survival_km", "stats.survival_cox"]),
    (&["t-test", "ttest", "mann-whitney"], &["stats.two_group"]),
];

pub(super) fn search_alias_entry_ids(query_lc: &str) -> &'static [&'static str] {
    for &(triggers, ids) in SEARCH_ALIAS_RULES {
        if triggers.iter().any(|t| query_lc.contains(t)) {
            return ids;
        }
    }
    &[]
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
    let mut form = FormCtx::modal(ui, tokens, meta);
    let query_active = !az.search_query.trim().is_empty();
    if query_active {
        form.section_title_with_tooltip(
            tr(locale, "analyze.section.matching"),
            "Compatible analyses matching your search query for the selected data table.",
        );
        let mut matches = az.ordered_matching_entries();
        let q_lc = az.search_query.trim().to_ascii_lowercase();
        for &alias_id in search_alias_entry_ids(&q_lc) {
            if !matches.iter().any(|m| m.id == alias_id)
                && let Some(item) = catalog_item_by_id(alias_id)
            {
                matches.insert(0, item);
            }
        }
        if matches.is_empty() {
            let msg = az.empty_feedback().unwrap_or_else(|| String::from("No analyses match."));
            render_clipped_text(
                form.ui,
                form.meta,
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
            render_analyze_entry_radio(&mut form, app, item, intents);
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
        form.section_title_with_tooltip(
            &heading,
            "Most commonly used analyses for this table format. Expand below to browse all compatible methods.",
        );

        if curated.is_empty() && extra.is_empty() {
            let msg = az.empty_feedback().unwrap_or_else(|| String::from("No analyses match."));
            render_clipped_text(
                form.ui,
                form.meta,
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
            render_analyze_entry_radio(&mut form, app, item, intents);
        }

        if !extra.is_empty() {
            form.ui.add_space(tokens.metrics.space_xs);
            let toggle_label = if expanded {
                tr(locale, "analyze.show_fewer").to_owned()
            } else {
                format!("{} ({})", tr(locale, "analyze.show_all"), az.compatible_entry_count())
            };
            let toggle_resp = crate::egui_shell::ui_kit::link_button(
                form.ui,
                tokens,
                form.meta,
                crate::egui_shell::ui_kit::LinkButtonSpec {
                    font_size: tokens.metrics.font_ui_small_pt,
                    max_width: Some(form.ui.available_width().max(tokens.metrics.min_hit_target_pt)),
                    min_height: tokens.metrics.min_hit_target_pt,
                    tooltip_mode: crate::egui_shell::ui_kit::TooltipMode::ModalAlwaysOpen,
                    ..crate::egui_shell::ui_kit::LinkButtonSpec::new("analyze.show_all_toggle", &toggle_label, ZLayer::ModalDialog)
                },
            );
            if toggle_resp.clicked() {
                intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetShowAll { show_all: !expanded }));
            }

            if expanded {
                form.ui.add_space(tokens.metrics.space_xs);
                let mut grouped: [Vec<&'static AnalysisCatalogItem>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
                let titles = [
                    ("Curve Fitting & Regression", "Fit mathematical models or regression lines to relate variables."),
                    ("Compare Groups", "Test differences, agreement, or associations across groups or columns."),
                    ("Descriptive & QC", "Summarize distributions, check assumptions, and flag outliers."),
                    ("Transform & Clean", "Create derived tables by transforming, normalizing, or pruning values."),
                ];
                for &item in &extra {
                    let (rank, _) = analyze_category_rank(item.id);
                    grouped[rank].push(item);
                }
                for (rank, items) in grouped.iter().enumerate() {
                    if items.is_empty() {
                        continue;
                    }
                    form.ui.add_space(2.0);
                    form.section_title_with_tooltip(titles[rank].0, titles[rank].1);
                    for &item in items {
                        render_analyze_entry_radio(&mut form, app, item, intents);
                    }
                }
            }
        }
    }

    if let Some(sel_item) = az.selected_entry_id.as_deref().and_then(catalog_item_by_id) {
        let locale = normalize_locale(&app.locale);
        let sel_title = analysis_title(locale, sel_item.id, sel_item.label);
        let sel_summary = analysis_summary(locale, sel_item.id, sel_item.summary);
        form.ui.add_space(tokens.metrics.space_sm);
        form.ui.separator();
        form.ui.add_space(tokens.metrics.space_xxs);
        form.ui.label(egui::RichText::new(sel_title).size(tokens.metrics.font_ui_small_pt).strong().color(tokens.text_primary));
        render_wrapped_note(&mut form, "analyze.selected_summary", sel_summary);
    }

    // Matching existing duplicate notice if present
    let matching = az.matching_existing_analyses(app.document());
    if !matching.is_empty() {
        form.ui.add_space(tokens.metrics.space_sm);
        let msg = format!("Note: {} matching analysis sheet(s) already exist for this source.", matching.len());
        render_clipped_text(
            form.ui,
            form.meta,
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
        return Some(format!("Columns: {selected}/{total} selected"));
    }
    let src_id = az.source_sheet_id.as_ref()?;
    let ds = resolve_source_data_sheet(doc, src_id)?;
    let count_selected = |total: usize| if az.selected_data_sets.is_empty() { total } else { az.selected_data_sets.len().min(total) };
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let x = if xy.x_title.trim().is_empty() { "X" } else { xy.x_title.trim() };
            Some(format!("X: {x}  |  Y data sets: {}/{}", count_selected(xy.data_sets.len()), xy.data_sets.len()))
        }
        TableArchetype::Survival(s) => {
            let t = if s.time_title.trim().is_empty() { "Time" } else { s.time_title.trim() };
            Some(format!("Time: {t}  |  Cohorts: {}/{}", count_selected(s.cohorts.len()), s.cohorts.len()))
        }
        TableArchetype::Column(c) => Some(format!("Groups: {}/{} included", count_selected(c.data_sets.len()), c.data_sets.len())),
        TableArchetype::Grouped(g) => Some(format!("Column groups: {}/{} included", count_selected(g.data_sets.len()), g.data_sets.len())),
        TableArchetype::Contingency(c) => Some(format!("Contingency columns: {}/{} included", count_selected(c.data_sets.len()), c.data_sets.len())),
        TableArchetype::Nested(n) => Some(format!("Nested groups: {}/{} included", count_selected(n.groups.len()), n.groups.len())),
        TableArchetype::PartsOfWhole(p) => Some(format!("Data sets: {}/{} included", count_selected(p.data_sets.len()), p.data_sets.len())),
        TableArchetype::MultipleVariables(mv) => Some(format!("Variables: {}/{} included", count_selected(mv.variables.len()), mv.variables.len())),
    }
}

fn render_column_roles_summary(form: &mut FormCtx<'_>, summary: Option<&str>) {
    let Some(text) = summary else { return };
    let spec = ClippedTextSpec {
        widget_id: "analyze.column_roles_summary",
        role: "status",
        text,
        font_size: form.tokens.metrics.font_ui_small_pt,
        color: form.tokens.text_muted,
        z_layer: ZLayer::ModalDialog,
        tooltip: Some(text),
        record_meta: true,
    };
    render_clipped_text(form.ui, form.meta, spec);
    form.ui.add_space(form.tokens.metrics.space_xs);
}

fn render_analyze_datasets_pane(
    form: &mut FormCtx<'_>,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    az: &AnalyzeDialogState,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    let tokens = form.tokens;
    let en = ControlEnablement::enabled();
    let is_pca_or_pcr = matches!(az.selected_entry_id.as_deref(), Some("stats.pca" | "stats.pcr" | "pca" | "pcr"));
    let mut synced_pca_preds = az.mv_corr.pca_predictors.clone();
    for &c in &az.selected_data_sets {
        if !synced_pca_preds.contains(&c) {
            synced_pca_preds.push(c);
        }
    }
    synced_pca_preds.sort_unstable();

    let role_summary = summarize_source_column_roles(app.document(), az);

    if is_pca_or_pcr && !az.variable_candidates.is_empty() {
        form.section_title_with_tooltip(
            "PCA Predictors / PCR Outcome",
            "Choose predictor columns for PCA/PCR and, for PCR, select the single outcome (Y) column to model.",
        );
        let is_pcr = matches!(az.selected_entry_id.as_deref(), Some("stats.pcr" | "pcr"));
        for var in &az.variable_candidates {
            let pred_on = synced_pca_preds.contains(&var.col_index);
            form.horizontal_wrapped(|row| {
                let pred_lbl = if is_pcr { format!("Pred: {}", var.title) } else { format!("Predictor: {}", var.title) };
                if row.modal_checkbox(&format!("analyze.pca.pred.{}", var.col_index), &pred_lbl, pred_on, &en) {
                    let mut next = synced_pca_preds.clone();
                    crate::dialogs_canvas::toggle_sorted_col(&mut next, var.col_index);
                    intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetPcaPredictors { cols: next }));
                }
                if is_pcr {
                    let pcr_en = r10_pcr_outcome_column(var.col_index, &synced_pca_preds);
                    if row.modal_radio(
                        &format!("analyze.pcr.outcome.{}", var.col_index),
                        "Outcome (Y)",
                        az.mv_corr.pcr_outcome_column == Some(var.col_index),
                        &pcr_en,
                    ) {
                        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetPcrOutcome { col: var.col_index }));
                    }
                }
            });
        }
        form.ui.add_space(tokens.metrics.space_sm);
    }

    if !az.variable_candidates.is_empty() {
        let has_mixed_mv_roles = az.source_table_kind == Some(curvebook_doc::TableKind::MultipleVariables)
            && az.variable_candidates.iter().any(|v| !matches!(v.role, VariableRole::Continuous));
        form.section_title_with_tooltip(
            "Columns to analyze",
            "Choose which variables to include in this analysis. Unchecked columns remain untouched in the source table.",
        );
        render_column_roles_summary(form, role_summary.as_deref());
        if has_mixed_mv_roles {
            if let Some(target) = form.segmented_row([
                SegmentItem::new("analyze.mv.filter.all", "All", VariableRoleFilter::All, az.role_filter == VariableRoleFilter::All)
                    .with_tooltip("Show all variables regardless of role."),
                SegmentItem::new(
                    "analyze.mv.filter.continuous",
                    "Continuous",
                    VariableRoleFilter::ContinuousOnly,
                    az.role_filter == VariableRoleFilter::ContinuousOnly,
                )
                .with_tooltip("Show only continuous numeric variables."),
                SegmentItem::new(
                    "analyze.mv.filter.categorical",
                    "Categorical",
                    VariableRoleFilter::CategoricalOnly,
                    az.role_filter == VariableRoleFilter::CategoricalOnly,
                )
                .with_tooltip("Show only categorical grouping or factor variables."),
                SegmentItem::new("analyze.mv.filter.label", "Label", VariableRoleFilter::LabelOnly, az.role_filter == VariableRoleFilter::LabelOnly)
                    .with_tooltip("Show only text label or identifier columns."),
                SegmentItem::new(
                    "analyze.mv.filter.calculated",
                    "Calculated",
                    VariableRoleFilter::CalculatedOnly,
                    az.role_filter == VariableRoleFilter::CalculatedOnly,
                )
                .with_tooltip("Show only formula-derived calculated variables."),
            ]) {
                intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetMvRoleFilter { filter: target }));
            }
            form.ui.add_space(tokens.metrics.space_xs);
        }
        for var in az.filtered_variables() {
            let checked = if is_pca_or_pcr {
                synced_pca_preds.contains(&var.col_index)
            } else {
                az.selected_data_sets.contains(&var.col_index) || (az.selected_data_sets.is_empty() && var.selected)
            };
            form.horizontal(|row| {
                if row.modal_checkbox(&format!("analyze.mv.var.{}", var.col_index), &var.title, checked, &en) {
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
                if has_mixed_mv_roles && !matches!(var.role, VariableRole::Continuous) {
                    let tag = match var.role {
                        VariableRole::Categorical => "Categorical",
                        VariableRole::Label => "Label",
                        VariableRole::Calculated => "Calculated",
                        VariableRole::Continuous => "",
                    };
                    if !tag.is_empty() {
                        row.ui.label(egui::RichText::new(tag).small().color(tokens.text_muted));
                    }
                }
            });
        }
    } else if let Some(src_id) = az.source_sheet_id.as_ref() {
        form.section_title_with_tooltip(
            "Columns to analyze",
            "Choose which data columns (groups) to include in this analysis. Unchecked columns remain untouched in the source table.",
        );
        render_column_roles_summary(form, role_summary.as_deref());
        let titles = column_titles_for_draft(app.document(), Some(src_id));
        let all_selected = az.selected_data_sets.is_empty();
        if form.modal_checkbox_with_tooltip(
            "analyze.dataset.all",
            "All Data Sets",
            all_selected,
            &en,
            "Include every column in the table, and automatically include new columns added later.",
        ) {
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
            if form.modal_checkbox(&format!("analyze.dataset.{idx}"), label, checked, &en) {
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

    render_analyze_entry_specific_options(form, app, state, az, locale, intents);
}

fn render_analyze_dose_response_scale_section(
    form: &mut FormCtx<'_>,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    az: &AnalyzeDialogState,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    if !matches!(az.selected_entry_id.as_deref(), Some("fit.nonlinear" | "nonlinear_regression" | "nonlinear")) || az.custom_dsl.is_some() {
        return;
    }
    form.ui.add_space(form.tokens.metrics.space_sm);
    form.section_title_with_tooltip(
        tr(locale, "analyze.dose_x_scale.heading"),
        "Specify whether X values are already log-transformed or linear concentrations so EC50/IC50 fits use the right model.",
    );
    let prompt = tr(locale, "analyze.dose_x_scale.prompt");
    render_wrapped_note(form, "analyze.dose_x_scale.prompt", prompt);
    let effective_scale = az.effective_dose_response_x_scale();
    if let Some(scale) = form.radio_grid(
        [
            RadioItem::new("analyze.dose_x_scale.raw", tr(locale, "analyze.dose_x_scale.raw"), DoseResponseXScale::Raw),
            RadioItem::new("analyze.dose_x_scale.log", tr(locale, "analyze.dose_x_scale.log"), DoseResponseXScale::LogTransformed),
        ],
        |&s| effective_scale == s,
    ) {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetDoseResponseXScale { scale }));
    }

    let eq_id = if az.equation_id.trim().is_empty() { "log_agonist_vs_response_4pl" } else { az.equation_id.as_str() };
    let eq_name = curvebook_fit::get_builtin_model(eq_id).map_or_else(|| eq_id.to_owned(), |m| m.name().to_owned());
    let model_line = format!("{}: {eq_name}", tr(locale, "analyze.dose_x_scale.model"));
    render_wrapped_note(form, "analyze.dose_x_scale.model_summary", &model_line);

    render_analyze_log_x_scale_warning(form, app, state, az, intents);
}

fn render_analyze_log_x_scale_warning(
    form: &mut FormCtx<'_>,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    az: &AnalyzeDialogState,
    intents: &mut PendingUiIntents,
) {
    let Some(src_id) = az.source_sheet_id.as_ref() else {
        return;
    };
    let eq_id = if az.equation_id.trim().is_empty() { "log_agonist_vs_response_4pl" } else { az.equation_id.as_str() };
    let Some(warn) = crate::egui_shell::fit_modal::cached_dose_response_x_scale_warning(
        &mut state.dose_response_x_scale_cache,
        app.document(),
        app.mutation_seq(),
        src_id,
        eq_id,
        None,
        &az.mv_x_columns,
    ) else {
        return;
    };
    let banner = XScaleWarningBannerSpec {
        equation_id: eq_id,
        reason: &warn.reason,
        suggested_equation_id: warn.suggested_equation_id.as_deref(),
        status_widget_id: "analyze.warning.log_x_scale",
        switch_non_log_widget_id: "analyze.warning.switch_non_log",
        switch_log_widget_id: "analyze.warning.switch_log",
        use_segmented_switch: false,
    };
    if let Some(alt_id) = render_x_scale_warning_banner(form, banner) {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetEquationId { equation_id: alt_id }));
    }
}

fn render_analyze_outlier_options(
    form: &mut FormCtx<'_>,
    az: &AnalyzeDialogState,
    locale_preset: &crate::i18n::LocalePreset,
    intents: &mut PendingUiIntents,
) {
    form.ui.add_space(6.0);
    form.section_title("Outlier Identification Mode");
    let is_grubbs = az.outlier_method == "grubbs";
    if let Some(method) = form.radio_grid(
        [
            RadioItem::new("analyze.outlier.rout", "ROUT (Robust regression + FDR Q%)", "rout"),
            RadioItem::new("analyze.outlier.grubbs", "Grubbs' test (Alpha threshold)", "grubbs"),
        ],
        |&m| (m == "grubbs") == is_grubbs,
    ) {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetOutlierMethod { method: String::from(method) }));
    }
    let raw_val = if is_grubbs { format!("{:.3}", az.outlier_alpha) } else { format!("{:.1}%", az.outlier_fdr_q_percent) };
    let val_text = crate::grid_view::localize_decimal_str(raw_val, locale_preset);
    let step = form.stepper_row(StepperRowSpec::new(
        "analyze.outlier.param",
        if is_grubbs { "Significance Alpha" } else { "Max Desired FDR Q (%)" },
        &val_text,
    ));
    if step < 0 {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::StepOutlierParam { delta: if is_grubbs { -0.01 } else { -1.0 } }));
    } else if step > 0 {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::StepOutlierParam { delta: if is_grubbs { 0.01 } else { 1.0 } }));
    }
    if is_grubbs
        && form.modal_checkbox(
            "analyze.outlier.iterative",
            "Iterative Grubbs (until no outlier)",
            az.outlier_iterative,
            &ControlEnablement::enabled(),
        )
    {
        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::ToggleOutlierIterative));
    }
}

fn render_analyze_corr_options(form: &mut FormCtx<'_>, az: &AnalyzeDialogState, intents: &mut PendingUiIntents) {
    let resolved_corr = curvebook_doc::CorrelationMethod::resolve(az.corr_spearman_rank, az.corr_method);
    form.ui.add_space(6.0);
    form.section_title("Correlation Options");
    if let Some(wid) = form.radio_grid(
        [
            RadioItem::new("analyze.corr.pearson", "Pearson r", "analyze.corr.pearson"),
            RadioItem::new("analyze.corr.spearman", "Spearman r_s", "analyze.corr.spearman"),
            RadioItem::new("analyze.corr.kendall", tr(form.tokens.locale, "corr.method.kendall"), "analyze.corr.kendall"),
        ],
        |&wid| match wid {
            "analyze.corr.pearson" => resolved_corr == curvebook_doc::CorrelationMethod::Pearson,
            "analyze.corr.spearman" => resolved_corr == curvebook_doc::CorrelationMethod::Spearman,
            _ => resolved_corr == curvebook_doc::CorrelationMethod::KendallTauB,
        },
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from(wid) });
    }
    if form.modal_checkbox(
        "analyze.correlation_all_pairs",
        "All pairwise matrix (enables correlation heatmap)",
        az.mv_corr.correlation_all_pairs,
        &ControlEnablement::enabled(),
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.correlation_all_pairs") });
    }
    if !az.mv_corr.correlation_all_pairs {
        form.ui.label(
            egui::RichText::new("All selected column pairs are computed; unchecking disables heatmap graph creation.")
                .small()
                .color(form.tokens.text_muted),
        );
    }
    let heat_en = r7_correlation_heatmap_toggle(az.mv_corr.correlation_all_pairs);
    if form.modal_checkbox("analyze.correlation.heatmap", "Generate correlation heatmap graph", az.mv_corr.correlation_heatmap, &heat_en) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.correlation.heatmap") });
    }
}

fn render_analyze_entry_specific_options(
    form: &mut FormCtx<'_>,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    az: &AnalyzeDialogState,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    let en = ControlEnablement::enabled();
    render_analyze_dose_response_scale_section(form, app, state, az, locale, intents);
    if matches!(az.selected_entry_id.as_deref(), Some("stats.outliers" | "outliers")) {
        render_analyze_outlier_options(form, az, &app.locale_preset, intents);
    }
    if matches!(az.selected_entry_id.as_deref(), Some("stats.corr_matrix" | "correlation" | "correlation_matrix")) {
        render_analyze_corr_options(form, az, intents);
    }
    if matches!(az.selected_entry_id.as_deref(), Some("stats.pca" | "pca")) {
        form.ui.add_space(4.0);
        if form.modal_checkbox("analyze.pca.biplot", tr(form.tokens.locale, "pca.generate_biplot"), az.mv_corr.pca_biplot, &en) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.pca.biplot") });
        }
    }
    if matches!(az.selected_entry_id.as_deref(), Some("stats.clustering" | "clustering")) {
        form.ui.add_space(4.0);
        if form.modal_checkbox(
            "analyze.cluster.dendrogram",
            tr(form.tokens.locale, "cluster.generate_dendrogram"),
            az.mv_corr.clustering_dendrogram,
            &en,
        ) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.cluster.dendrogram") });
        }
    }
    if matches!(az.selected_entry_id.as_deref(), Some("transform.curve_calculus" | "curve_calculus")) {
        form.ui.add_space(4.0);
        if form.modal_checkbox(
            "analyze.curve_calculus.create_graph",
            tr(form.tokens.locale, "curve_calc.create_graph"),
            az.mv_corr.curve_calculus_create_graph,
            &en,
        ) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.curve_calculus.create_graph") });
        }
    }
    if az.selected_entry_id.as_deref() == Some("stats.pvalue_stack") {
        form.ui.add_space(6.0);
        form.section_title("P-Value Stack Options");
        let cur_method_lbl = az.pvalue_stack_method.label();
        let method_resp = crate::egui_shell::widgets::dropdown("analyze.pvalue_stack.method", cur_method_lbl)
            .emphasized_border(true)
            .show_ui(form.ui, |ui| {
                for m in PValueStackMethod::ALL {
                    if ui
                        .add(crate::egui_shell::ui_kit::egui_button(
                            ui,
                            m.label(),
                            crate::egui_shell::ui_kit::ButtonRole::Toggle,
                            m == az.pvalue_stack_method,
                        ))
                        .clicked()
                    {
                        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetPValueStackMethod { method: m }));
                    }
                }
            })
            .response;
        form.record_response(
            &method_resp,
            crate::egui_shell::FrameInspectEntryInput::new("analyze.pvalue_stack.method", "combobox", cur_method_lbl)
                .value(Some(json!(cur_method_lbl))),
        );

        let thresh_txt = crate::grid_view::localize_decimal_str(format!("{:.3}", az.pvalue_stack_threshold), &app.locale_preset);
        let thresh_step = form.stepper_row(StepperRowSpec::new(
            "analyze.pvalue_stack.threshold",
            if az.pvalue_stack_method.is_fdr() { "Desired FDR Q" } else { "FWER Alpha" },
            &thresh_txt,
        ));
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
        if form.modal_seg_btn("analyze.pvalue_stack.column", &format!("Source Column: {col_lbl}"), false, &en) {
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
        form.ui.add_space(6.0);
        form.section_title("REML Residual Covariance Structure");
        let cov_en = crate::modal_predicates::evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "analyze.factorial.residual_covariance");
        let cov_lbl = match az.factorial_residual_covariance {
            curvebook_doc::ResidualCovariance::CompoundSymmetry => "Compound Symmetry",
            curvebook_doc::ResidualCovariance::Unstructured => "Unstructured",
            curvebook_doc::ResidualCovariance::Ar1 => "AR(1)",
        };
        if form.modal_seg_btn("analyze.factorial.residual_covariance", cov_lbl, false, &cov_en) {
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
) -> ModalCaptureReport {
    let ActiveDialog::DuplicateAnalysisPrompt { existing_result_ids, .. } = &app.canvas_dialogs.active_dialog else {
        return ModalCaptureReport::default();
    };
    let locale = normalize_locale(&app.locale);
    let az = &app.canvas_dialogs.analyze;
    let doc = app.document();

    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.duplicate_analysis", tr(locale, "w6.view.modal.analysis_already_exists"), 520.0, 380.0)
            .with_banner(Some("An analysis of this type already exists on this source sheet."), "analyze_picker.dup.banner")
            .with_footer_reserve(40.0),
        |_, _, _, _| {},
        |ui, _state, _w, _h, meta, intents| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            let is_create = az.duplicate_choice == DuplicateChoice::CreateNew;
            if let Some(choice) = form.radio_grid(
                [
                    RadioItem::new("analyze_picker.dup.create_new", "Create a new result sheet", DuplicateChoice::CreateNew),
                    RadioItem::new(
                        "analyze_picker.dup.modify_existing",
                        "Modify existing analysis parameters & results",
                        DuplicateChoice::ModifyExisting,
                    ),
                ],
                |&c| az.duplicate_choice == c,
            ) {
                intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetDuplicateChoice { choice }));
            }

            if !is_create && !existing_result_ids.is_empty() {
                form.ui.add_space(tokens.metrics.space_sm);
                form.section_title(tr(locale, "analyze_picker.dup.choose_existing"));
                let selected_id = az.duplicate_target_id.as_deref().or_else(|| existing_result_ids.first().map(SheetId::as_str)).unwrap_or("");
                let labels = crate::dialogs_canvas::format_duplicate_result_labels(doc, existing_result_ids);
                let en = ControlEnablement::enabled();
                for (idx, (rid, lbl)) in existing_result_ids.iter().zip(labels.iter()).enumerate() {
                    if form.modal_radio(&format!("analyze_picker.dup.target.{idx}"), lbl, selected_id == rid.as_str(), &en) {
                        intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::SetDuplicateTarget { target_id: rid.as_str().to_owned() }));
                    }
                }
            }
        },
        |ui, _state, meta, intents| {
            render_ok_cancel_footer(ui, tokens, meta, locale, &ControlEnablement::enabled(), intents);
        },
    );

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if !ctx.egui_wants_keyboard_input() && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }
    capture
}

/// Render `Change Data Analyzed...` retargeting modal.
pub fn render_change_data_analyzed_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let ActiveDialog::ChangeDataAnalyzed { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return ModalCaptureReport::default();
    };
    let cd = &app.canvas_dialogs.change_data;
    let doc = app.document();
    let rs_title = doc.result_sheet(result_sheet_id).map_or("Result", |rs| rs.title());
    let subtitle = format!("Retargeting `{rs_title}` ({} candidate tables)", cd.candidates.len());
    let ok_en = cd
        .selected_target_id
        .as_ref()
        .map(|_| ControlEnablement::enabled())
        .unwrap_or_else(|| ControlEnablement::disabled("Select a compatible source data table."));
    let locale = normalize_locale(&app.locale);

    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.change_data_analyzed", tr(locale, "btn.change_data_analyzed"), 620.0, 480.0)
            .with_banner(Some(&subtitle), "change_data.status_banner")
            .with_footer_reserve(40.0),
        |_, _, _, _| {},
        |ui, _state, _w, _h, meta, intents| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            form.section_title_with_tooltip(
                "Compatible Source Data Tables",
                "Choose a compatible data table to feed this analysis. Incompatible table types are shown grayed out with the reason.",
            );
            if cd.candidates.is_empty() {
                render_clipped_text(
                    form.ui,
                    form.meta,
                    ClippedTextSpec {
                        widget_id: "change_data.empty",
                        role: "status",
                        text: "No data tables available in document.",
                        font_size: tokens.metrics.font_ui_small_pt,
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
                        ControlEnablement::disabled(cand.incompatible_reason.as_deref().unwrap_or("Incompatible table format"))
                    };
                    let lbl = format_retarget_candidate_label(doc, &cand.sheet_id, &cand.title, cand.table_kind, locale);
                    if form.modal_radio(&format!("change_data.candidate.{idx}"), &lbl, selected, &en) {
                        intents.push(UiIntent::SelectRetargetSource { target_data_sheet_id: cand.sheet_id.clone() });
                    }
                }
            }

            if let Some(target_id) = &cd.selected_target_id {
                let titles = column_titles_for_draft(doc, Some(target_id));
                if !titles.is_empty() {
                    let en = ControlEnablement::enabled();
                    form.ui.add_space(8.0);
                    form.section_title_with_tooltip(
                        "Columns Included After Retargeting",
                        "Choose which columns from the new source table will be included once this analysis is retargeted.",
                    );
                    if form.modal_checkbox_with_tooltip(
                        "change_data.col.all",
                        "All Columns",
                        cd.selected_data_sets.is_empty(),
                        &en,
                        "Include every column in the retargeted table, and automatically include new columns added later.",
                    ) {
                        intents.push(UiIntent::SetRetargetSelectedDatasets { cols: Vec::new() });
                    }
                    for (ci, col_name) in titles.iter().enumerate() {
                        let on = cd.selected_data_sets.is_empty() || cd.selected_data_sets.contains(&ci);
                        if form.modal_checkbox(&format!("change_data.col.{ci}"), col_name, on, &en) {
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
            render_ok_cancel_footer(ui, tokens, meta, locale, &ok_en, intents);
        },
    );

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if !ctx.egui_wants_keyboard_input()
        && ok_en.enabled
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
    {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }
    capture
}

/// Format a spelled-out, localized table structure summary (`"XY table · 20 rows, 7 data sets, 3 replicates"`).
pub(super) fn format_table_structure_summary(ds: &DataSheet, locale: &str) -> String {
    let (rows, cols) = (ds.archetype.row_count(), ds.archetype.column_count());
    let (k, t_word, r_word) = (table_kind_label(locale, ds.kind()), tr(locale, "table.dim.table"), tr(locale, "import_preview.unit.rows"));
    let col_unit = match &ds.archetype {
        TableArchetype::Xy(_) | TableArchetype::Grouped(_) | TableArchetype::PartsOfWhole(_) => tr(locale, "table.dim.data_sets"),
        TableArchetype::Column(_) | TableArchetype::Contingency(_) => tr(locale, "import_preview.unit.columns"),
        TableArchetype::Survival(_) => tr(locale, "table.dim.cohorts"),
        TableArchetype::MultipleVariables(_) => tr(locale, "table.dim.variables"),
        TableArchetype::Nested(_) => tr(locale, "table.dim.groups"),
    };
    let tail = match (&ds.archetype, ds.archetype.primary_subcolumn_mode()) {
        (_, Some(SubcolumnMode::RawReplicates(n))) if n > 1 => format!(", {n} {}", tr(locale, "table.dim.replicates")),
        (_, Some(SubcolumnMode::Single | SubcolumnMode::RawReplicates(_))) => String::new(),
        (_, Some(summary)) => format!(" ({})", subcolumn_mode_label(locale, summary)),
        (TableArchetype::Nested(nt), None) => {
            let n = nt.groups.iter().map(|g| g.subcolumn_titles.len()).max().unwrap_or(0);
            if n > 1 { format!(", {n} {}", tr(locale, "table.dim.subcolumns")) } else { String::new() }
        }
        (_, None) => String::new(),
    };
    format!("{k} {t_word} \u{00b7} {rows} {r_word}, {cols} {col_unit}{tail}")
}

pub(super) fn format_retarget_candidate_label(doc: &ProjectDocument, sheet_id: &SheetId, title: &str, kind: TableKind, locale: &str) -> String {
    match doc.data_sheet(sheet_id) {
        Some(ds) => format!("{title} \u{2014} {}", format_table_structure_summary(ds, locale)),
        None => format!("{title} \u{2014} {} {}", table_kind_label(locale, kind), tr(locale, "table.dim.table")),
    }
}

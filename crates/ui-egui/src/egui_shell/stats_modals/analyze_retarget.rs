//! `DuplicateAnalysisPrompt` and `Change Data Analyzed...` retargeting modals (`§8.7`).

use curvebook_doc::{DataSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, TableKind};
use egui::{Context, Key, Modifiers};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, DuplicateChoice, subcolumn_mode_label};
use crate::egui_shell::AnalyzePickerIntent;
use crate::egui_shell::form_ctx::{FormCtx, RadioItem};
use crate::egui_shell::inspect_bridge::ModalCaptureReport;
use crate::egui_shell::stat_anova_modal::{ClippedTextSpec, column_titles_for_draft, render_clipped_text, xy_with_x_column_titles};
use crate::egui_shell::ui_kit::ModalShellSpec;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::i18n::{normalize_locale, table_kind_label, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::StatsModalsEguiState;
use super::analyze_picker::render_ok_cancel_footer;
use super::helpers::{AnalysisModalHost, show_analysis_modal};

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

    let enter_guard = crate::egui_shell::ui_kit::ModalEnterGuard::capture(ctx);
    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, app, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.duplicate_analysis", tr(locale, "w6.view.modal.analysis_already_exists"), 520.0, 380.0)
            .with_auto_height()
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
    } else if enter_guard.consume_submit_enter(ctx, true) {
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

    let enter_guard = crate::egui_shell::ui_kit::ModalEnterGuard::capture(ctx);
    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, app, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.change_data_analyzed", tr(locale, "btn.change_data_analyzed"), 620.0, 480.0)
            .with_auto_height()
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
                let is_mv_analysis = cd
                    .result_sheet_id
                    .as_ref()
                    .and_then(|rid| doc.result_sheet(rid))
                    .is_some_and(|rs| matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::Multivariate(_)));
                let titles =
                    if is_mv_analysis { xy_with_x_column_titles(doc, Some(target_id)) } else { column_titles_for_draft(doc, Some(target_id)) };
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
                                    let _ = next.try_remove(pos);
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
    } else if enter_guard.consume_submit_enter(ctx, ok_en.enabled) {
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

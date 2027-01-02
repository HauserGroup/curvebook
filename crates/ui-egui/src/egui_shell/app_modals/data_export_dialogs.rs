//! Export All Data Tables Existing Files, CSV Export Options, and `.pzfx`/`.prism` Pre-Export Confirmation modals.

use egui::{Context, Key};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::{CsvExcludedExportMode, CsvExportTargetKind};
use crate::i18n::{normalize_locale, tr};

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ScrolledModalCfg, show_scrolled_modal};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::{AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, modal_bounds, render_trailing_modal_footer};

// ============================================================================
// 9b. Export All Data Tables: Existing Files Modal (R10.29)
// ============================================================================

/// Close the prompt and send the user's decision back to the desktop host, which holds the
/// folder and export options for the paused batch.
fn push_export_existing_files_choice(intents: &mut PendingUiIntents, choice: &str) {
    intents.push(UiIntent::CloseAllModals);
    intents.push(UiIntent::UiCommand { command_id: String::from("ui.export.allTablesCsv"), params: json!({ "on_existing": choice }) });
}

pub(super) fn render_export_all_tables_existing_files_modal(
    ctx: &Context,
    app: &UiApp,
    dir: &str,
    existing_files: &[String],
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "export.csv.existing_title");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 500.0);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        push_export_existing_files_choice(intents, "cancel");
    }

    show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique(("egui_shell_app_modal", "dialog.export_existing_files")),
            scroll_id: "app_modal.export_existing_files.scroll",
            widget_id: "dialog.export_existing_files",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 116.0).max(110.0),
            footer_separator: true,
        },
        intents,
        |_, _, _| {},
        |ui, meta, _| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            let dir_resp = form.ui.add(egui::Label::new(egui::RichText::new(dir).strong().color(tokens.text_primary)).wrap());
            form.record_text(&dir_resp, "export_existing_files.dir", dir);
            form.ui.add_space(6.0);

            let body = tr(locale, "export.csv.existing_body");
            let body_resp = form.ui.add(egui::Label::new(egui::RichText::new(body).color(tokens.text_primary)).wrap());
            form.record_text(&body_resp, "export_existing_files.body", body);
            form.ui.add_space(4.0);

            for (idx, name) in existing_files.iter().enumerate() {
                let resp = form.ui.add(egui::Label::new(egui::RichText::new(name).monospace().color(tokens.text_primary)).wrap());
                form.record_text(&resp, &format!("export_existing_files.file.{idx}"), name);
            }

            form.ui.add_space(8.0);
            let hint = tr(locale, "export.csv.existing_keep_hint");
            let hint_resp = form.ui.add(egui::Label::new(egui::RichText::new(hint).color(tokens.text_muted)).wrap());
            form.record_text(&hint_resp, "export_existing_files.hint", hint);
        },
        |ui, meta, intents| {
            let replace_lbl = tr(locale, "export.csv.existing_replace");
            let cancel_lbl = tr(locale, "btn.cancel");
            let keep_lbl = tr(locale, "export.csv.existing_keep_both");
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: &[replace_lbl], trailing_labels: &[cancel_lbl, keep_lbl], tokens },
                intents,
                |ui, meta, intents| {
                    if super::helpers::app_button_with_tooltip(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "export_existing_files.replace",
                            label: replace_lbl,
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                        tr(locale, "tooltip.app.csv_export.existing_replace"),
                    )
                    .clicked()
                    {
                        push_export_existing_files_choice(intents, "replace");
                    }
                },
                |ui, meta, intents| {
                    for (widget_id, label, selected, choice, tip_key) in [
                        ("modal.cancel", cancel_lbl, false, "cancel", None),
                        ("export_existing_files.keep_both", keep_lbl, true, "keep_both", Some("tooltip.app.csv_export.existing_keep")),
                    ] {
                        let role = if selected { AppBtnRole::Primary } else { AppBtnRole::FooterSecondary };
                        let btn = AppBtn { widget_id, label, command_id: None, selected, enabled: true, disabled_reason: None, role };
                        let resp = match tip_key {
                            Some(k) => super::helpers::app_button_with_tooltip(ui, meta, btn, tokens, tr(locale, k)),
                            None => app_button(ui, meta, btn, tokens),
                        };
                        if resp.clicked() {
                            push_export_existing_files_choice(intents, choice);
                        }
                    }
                },
            );
        },
    )
    .capture
}

// ============================================================================
// 10. CSV Export Options Modal (R10.29)
// ============================================================================

fn count_target_excluded_cells(doc: &curvebook_doc::ProjectDocument, target: &CsvExportTargetKind) -> usize {
    match target {
        CsvExportTargetKind::ResultSheet { .. } => 0,
        CsvExportTargetKind::DataTable { sheet_id } => doc.data_sheet(sheet_id).map_or(0, curvebook_format::count_excluded_cells),
        CsvExportTargetKind::DataTables { sheet_ids } => {
            sheet_ids.iter().filter_map(|id| doc.data_sheet(id)).map(curvebook_format::count_excluded_cells).sum()
        }
        CsvExportTargetKind::AllDataTables => doc.data_sheets.iter().map(curvebook_format::count_excluded_cells).sum(),
    }
}

fn emit_csv_export_intent(target: &CsvExportTargetKind, opts: &crate::dialogs_canvas::CsvExportOptionsState, intents: &mut PendingUiIntents) {
    let delimiter = opts.normalized_delimiter().to_string();
    let decimal_separator = opts.normalized_decimal_separator().to_string();
    let excluded_mode = opts.excluded_mode.as_str();
    let include_column_titles = opts.include_column_titles;
    match target {
        CsvExportTargetKind::ResultSheet { sheet_id } => {
            let mut params = serde_json::Map::new();
            params.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
            if let Some(tab_id) = &opts.tab_id {
                params.insert(String::from("tab_id"), json!(tab_id));
            }
            params.insert(String::from("delimiter"), json!(delimiter));
            params.insert(String::from("decimal_separator"), json!(decimal_separator));
            intents.push(UiIntent::EngineCommand { command_id: String::from("analysis.exportCsv"), params: Value::Object(params) });
        }
        CsvExportTargetKind::DataTable { sheet_id } => {
            intents.push(UiIntent::EngineCommand {
                command_id: String::from("table.exportCsv"),
                params: json!({
                    "sheet_id": sheet_id.as_str(),
                    "delimiter": delimiter,
                    "decimal_separator": decimal_separator,
                    "excluded_mode": excluded_mode,
                    "include_column_titles": include_column_titles,
                }),
            });
        }
        CsvExportTargetKind::DataTables { sheet_ids } => {
            for sheet_id in sheet_ids {
                intents.push(UiIntent::EngineCommand {
                    command_id: String::from("table.exportCsv"),
                    params: json!({
                        "sheet_id": sheet_id.as_str(),
                        "delimiter": delimiter,
                        "decimal_separator": decimal_separator,
                        "excluded_mode": excluded_mode,
                        "include_column_titles": include_column_titles,
                    }),
                });
            }
        }
        CsvExportTargetKind::AllDataTables => {
            intents.push(UiIntent::UiCommand {
                command_id: String::from("ui.export.allTablesCsv"),
                params: json!({
                    "delimiter": delimiter,
                    "decimal_separator": decimal_separator,
                    "excluded_mode": excluded_mode,
                    "include_column_titles": include_column_titles,
                }),
            });
        }
    }
    intents.push(UiIntent::CloseAllModals);
}

pub(super) fn render_csv_export_options_modal(
    ctx: &Context,
    app: &UiApp,
    target: &CsvExportTargetKind,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let doc = app.document();
    let (title, target_valid) = match target {
        CsvExportTargetKind::ResultSheet { sheet_id } => (tr(locale, "export.csv.title_results"), doc.result_sheet(sheet_id).is_some()),
        CsvExportTargetKind::DataTable { sheet_id } => (tr(locale, "export.csv.title_table"), doc.data_sheet(sheet_id).is_some()),
        CsvExportTargetKind::DataTables { sheet_ids } => {
            (tr(locale, "export.csv.title_selected_tables"), !sheet_ids.is_empty() && sheet_ids.iter().all(|id| doc.data_sheet(id).is_some()))
        }
        CsvExportTargetKind::AllDataTables => (tr(locale, "export.csv.title_all_tables"), !doc.data_sheets.is_empty()),
    };
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 480.0);

    let opts = app.canvas_dialogs.csv_export.clone();
    let affected_excluded_cells = count_target_excluded_cells(doc, target);
    let is_data_table_target = !matches!(target, CsvExportTargetKind::ResultSheet { .. });
    let mut changed = false;
    let enter_guard = crate::egui_shell::ui_kit::ModalEnterGuard::capture(ctx);

    let mut enter_export_opts: Option<crate::dialogs_canvas::CsvExportOptionsState> = None;
    let out = show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique(("egui_shell_app_modal", "dialog.csv_export_options")),
            scroll_id: "app_modal.csv_export.scroll",
            widget_id: "dialog.csv_export_options",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 116.0).max(120.0),
            footer_separator: true,
        },
        &mut (opts, &mut changed, &mut *intents, &mut enter_export_opts),
        |_, _, _| {},
        |ui, meta, (opts, changed, _, _)| {
            if let CsvExportTargetKind::ResultSheet { sheet_id } = target
                && let Some(res) = doc.result_sheet(sheet_id)
            {
                FormCtx::modal(ui, tokens, meta)
                    .section_title_with_tooltip(tr(locale, "export.csv.tabs_label"), tr(locale, "tooltip.app.csv_export.tabs"));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.set_max_width(body_w);
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "csv_export.tab.all",
                            label: tr(locale, "export.csv.all_tabs_tidy"),
                            command_id: None,
                            selected: opts.tab_id.is_none(),
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::Toggle,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        opts.tab_id = None;
                        **changed = true;
                    }
                    for (idx, tab) in res.tabs.iter().enumerate() {
                        let selected = opts.tab_id.as_deref() == Some(tab.id.as_str());
                        let wid = format!("csv_export.tab.{idx}");
                        if app_button(
                            ui,
                            meta,
                            AppBtn {
                                widget_id: &wid,
                                label: &tab.title,
                                command_id: None,
                                selected,
                                enabled: true,
                                disabled_reason: None,
                                role: AppBtnRole::Toggle,
                            },
                            tokens,
                        )
                        .clicked()
                        {
                            opts.tab_id = Some(tab.id.clone());
                            **changed = true;
                        }
                    }
                });
                ui.add_space(8.0);
            }

            FormCtx::modal(ui, tokens, meta)
                .section_title_with_tooltip(tr(locale, "export.csv.delimiter_label"), tr(locale, "tooltip.app.csv_export.delimiter"));
            ui.add_space(4.0);
            {
                let mut fctx = FormCtx::modal(ui, tokens, meta);
                let delim_items = [
                    RadioItem::new("csv_export.delim.comma", tr(locale, "export.csv.delim_comma"), ','),
                    RadioItem::new("csv_export.delim.semicolon", tr(locale, "export.csv.delim_semicolon"), ';'),
                    RadioItem::new("csv_export.delim.tab", tr(locale, "export.csv.delim_tab"), '\t'),
                ];
                let current_delim = opts.normalized_delimiter();
                if let Some(next_delim) = fctx.radio_grid(delim_items, |ch| *ch == current_delim)
                    && next_delim != current_delim
                {
                    opts.delimiter = next_delim;
                    **changed = true;
                }
            }

            ui.add_space(8.0);
            FormCtx::modal(ui, tokens, meta)
                .section_title_with_tooltip(tr(locale, "export.csv.decimal_label"), tr(locale, "tooltip.app.csv_export.decimal"));
            ui.add_space(4.0);
            {
                let mut fctx = FormCtx::modal(ui, tokens, meta);
                let dec_items = [
                    RadioItem::new("csv_export.decimal.period", tr(locale, "export.csv.decimal_period"), '.'),
                    RadioItem::new("csv_export.decimal.comma", tr(locale, "export.csv.decimal_comma"), ','),
                ];
                let current_dec = opts.normalized_decimal_separator();
                if let Some(next_dec) = fctx.radio_grid(dec_items, |ch| *ch == current_dec)
                    && next_dec != current_dec
                {
                    opts.decimal_separator = next_dec;
                    if next_dec == ',' && opts.normalized_delimiter() == ',' {
                        opts.delimiter = ';';
                    }
                    **changed = true;
                }
            }

            if is_data_table_target {
                ui.add_space(8.0);
                FormCtx::modal(ui, tokens, meta).section_title_with_tooltip(
                    "Excluded values",
                    "Choose how excluded cells are written: Marked keeps `*` / `[excluded]:...`, Blank emits empty fields, and Plain value emits raw values without flags.",
                );
                ui.add_space(4.0);
                {
                    let mut fctx = FormCtx::modal(ui, tokens, meta);
                    let excluded_items = [
                        RadioItem::new("csv_export.excluded_mode.marked", "Marked (*)", CsvExcludedExportMode::Marked),
                        RadioItem::new("csv_export.excluded_mode.blank", "Blank", CsvExcludedExportMode::Blank),
                        RadioItem::new("csv_export.excluded_mode.plain_value", "Plain value", CsvExcludedExportMode::PlainValue),
                    ];
                    let current_mode = opts.excluded_mode;
                    if let Some(next_mode) = fctx.radio_grid(excluded_items, |m| *m == current_mode)
                        && next_mode != current_mode
                    {
                        opts.excluded_mode = next_mode;
                        **changed = true;
                    }
                }
                if opts.excluded_mode.omits_exclusion_flags() && affected_excluded_cells > 0 {
                    ui.add_space(4.0);
                    let mode_lbl = if opts.excluded_mode == CsvExcludedExportMode::Blank { "blank fields" } else { "plain values" };
                    let noun = if affected_excluded_cells == 1 { "cell" } else { "cells" };
                    let notice = format!(
                        "{affected_excluded_cells} excluded {noun} will be exported as {mode_lbl}; exclusion flags are not embedded in this file."
                    );
                    let notice_resp = ui
                        .horizontal(|row| {
                            let icon_sz = tokens.metrics.font_ui_body_pt;
                            let (ir, _) = row.allocate_exact_size(egui::Vec2::splat(icon_sz), egui::Sense::hover());
                            crate::egui_shell::icons::paint_icon_at(
                                row.painter(),
                                ir.center(),
                                icon_sz,
                                crate::egui_shell::icons::IconId::WarningTriangle,
                                crate::egui_shell::icons::IconWeight::Regular,
                                tokens.warning,
                            );
                            row.add(egui::Label::new(egui::RichText::new(&notice).small().color(tokens.warning)).wrap())
                        })
                        .inner;
                    FormCtx::modal(ui, tokens, meta).record_text(&notice_resp, "csv_export.excluded_notice", &notice);
                }

                ui.add_space(8.0);
                let mut fctx = FormCtx::modal(ui, tokens, meta);
                if fctx.modal_checkbox_with_tooltip(
                    "csv_export.include_column_titles",
                    "Include column header titles",
                    opts.include_column_titles,
                    &crate::modal_predicates::ControlEnablement::enabled(),
                    "When unchecked, omits the header row so only data rows are exported.",
                ) {
                    opts.include_column_titles = !opts.include_column_titles;
                    **changed = true;
                }
            }

            ui.add_space(8.0);
            let hint = tr(locale, "export.csv.tsv_hint");
            let hint_resp = ui.add(egui::Label::new(egui::RichText::new(hint).small().color(tokens.text_muted)).wrap());
            FormCtx::modal(ui, tokens, meta).record_text(&hint_resp, "csv_export.tsv_hint", hint);
        },
        |ui, meta, (opts, changed, intents, enter_export_opts)| {
            if **changed {
                intents.push(UiIntent::UpdateCsvExportOptions(Box::new(opts.clone())));
            }
            **enter_export_opts = Some(opts.clone());
            let cancel_lbl = tr(locale, "btn.cancel");
            let export_lbl = tr(locale, "btn.export");
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: &[], trailing_labels: &[cancel_lbl, export_lbl], tokens },
                intents,
                |_, _, _| {},
                |ui, meta, intents| {
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.cancel",
                            label: cancel_lbl,
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::CloseAllModals);
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.ok",
                            label: export_lbl,
                            command_id: None,
                            selected: true,
                            enabled: target_valid,
                            disabled_reason: (!target_valid).then_some("No eligible sheet available to export"),
                            role: AppBtnRole::Primary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        emit_csv_export_intent(target, opts, intents);
                    }
                },
            );
        },
    );

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::CloseAllModals);
    } else if enter_guard.consume_submit_enter(ctx, target_valid)
        && let Some(final_opts) = enter_export_opts.as_ref()
    {
        emit_csv_export_intent(target, final_opts, intents);
    } else if !changed {
        let _ = crate::egui_shell::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents);
    }

    out.capture
}

// ============================================================================
// 11. `.pzfx` Pre-Export Confirmation Modal (§4.2, §6.1, §6.3)
// ============================================================================

fn pzfx_dropped_kind_label(locale: &str, kind: curvebook_format::PzfxDroppedKind) -> &'static str {
    use curvebook_format::PzfxDroppedKind;
    match kind {
        PzfxDroppedKind::AnalysesAndResults => tr(locale, "export.pzfx.kind.analyses"),
        PzfxDroppedKind::Graphs => tr(locale, "export.pzfx.kind.graphs"),
        PzfxDroppedKind::Layouts => tr(locale, "export.pzfx.kind.layouts"),
        PzfxDroppedKind::LiveLinks => tr(locale, "export.pzfx.kind.live_links"),
        PzfxDroppedKind::Images => tr(locale, "export.pzfx.kind.images"),
        PzfxDroppedKind::Checkpoints => tr(locale, "export.pzfx.kind.checkpoints"),
        PzfxDroppedKind::FormulasWrittenAsValues => tr(locale, "export.pzfx.kind.formulas"),
        PzfxDroppedKind::UnrepresentableTableFeatures => tr(locale, "export.pzfx.kind.unrepresentable"),
    }
}

pub(super) fn render_data_only_export_confirm_modal(
    ctx: &Context,
    app: &UiApp,
    preflight: &curvebook_format::PzfxExportPreflight,
    is_archive: bool,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let (title_key, dialog_id, scroll_id, prefix, data_only_key, structure_key, dropped_heading_key, confirm_cmd) = if is_archive {
        (
            "export.archive.confirm_title",
            "dialog.archive_export_confirm",
            "app_modal.archive_export_confirm.scroll",
            "archive_export_confirm",
            "export.archive.data_only_notice",
            "export.archive.structure_notice",
            "export.archive.dropped_heading",
            "project.exportPrism",
        )
    } else {
        (
            "export.pzfx.confirm_title",
            "dialog.pzfx_export_confirm",
            "app_modal.pzfx_export_confirm.scroll",
            "pzfx_export_confirm",
            "export.pzfx.data_only_notice",
            "export.pzfx.structure_notice",
            "export.pzfx.dropped_heading",
            "project.exportPzfx",
        )
    };
    let title = tr(locale, title_key);
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 540.0);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::CloseAllModals);
    }

    show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique(("egui_shell_app_modal", dialog_id)),
            scroll_id,
            widget_id: dialog_id,
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 116.0).max(120.0),
            footer_separator: true,
        },
        intents,
        |_, _, _| {},
        |ui, meta, _| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            let data_only = tr(locale, data_only_key);
            let data_only_resp = form.wrapped_prose(egui::RichText::new(data_only).color(tokens.text_primary));
            form.record_text(&data_only_resp, &format!("{prefix}.data_only_notice"), data_only);
            form.ui.add_space(6.0);

            let structure = tr(locale, structure_key);
            let structure_resp = form.wrapped_prose(egui::RichText::new(structure).color(tokens.text_muted));
            form.record_text(&structure_resp, &format!("{prefix}.structure_notice"), structure);
            form.ui.add_space(8.0);

            let dropped_heading = tr(locale, dropped_heading_key);
            let head_text = format!("{dropped_heading} ({})", preflight.total_dropped_count());
            let head_resp = form.ui.add(egui::Label::new(egui::RichText::new(&head_text).strong().color(tokens.text_strong)).wrap());
            form.record_text(&head_resp, &format!("{prefix}.dropped_heading"), &head_text);
            form.ui.add_space(4.0);

            for (idx, group) in preflight.dropped.iter().enumerate() {
                let kind_lbl = pzfx_dropped_kind_label(locale, group.kind);
                let header = format!("{kind_lbl} ({})", group.count);
                let hdr_resp = form
                    .ui
                    .horizontal(|row| {
                        let icon_sz = tokens.metrics.font_ui_body_pt;
                        let (ir, _) = row.allocate_exact_size(egui::Vec2::splat(icon_sz), egui::Sense::hover());
                        crate::egui_shell::icons::paint_icon_at(
                            row.painter(),
                            ir.center(),
                            icon_sz,
                            crate::egui_shell::icons::IconId::WarningTriangle,
                            crate::egui_shell::icons::IconWeight::Regular,
                            tokens.warning,
                        );
                        row.add(egui::Label::new(egui::RichText::new(&header).strong().color(tokens.warning)).wrap())
                    })
                    .inner;
                form.record_text(&hdr_resp, &format!("{prefix}.group.{idx}"), &header);
                if !group.items.is_empty() {
                    let items_text = group.items.join(", ");
                    let items_resp = form.ui.add(egui::Label::new(egui::RichText::new(&items_text).color(tokens.text_primary)).wrap());
                    form.record_text(&items_resp, &format!("{prefix}.group.{idx}.items"), &items_text);
                }
                form.ui.add_space(4.0);
            }
        },
        |ui, meta, intents| {
            let cancel_lbl = tr(locale, "btn.cancel");
            let export_lbl = tr(locale, "export.pzfx.confirm_action");
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: &[], trailing_labels: &[cancel_lbl, export_lbl], tokens },
                intents,
                |_, _, _| {},
                |ui, meta, intents| {
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.cancel",
                            label: cancel_lbl,
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::CloseAllModals);
                    }
                    let export_widget_id = if is_archive { "archive_export_confirm.export" } else { "pzfx_export_confirm.export" };
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: export_widget_id,
                            label: export_lbl,
                            command_id: Some(confirm_cmd),
                            selected: true,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::Primary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::EngineCommand { command_id: String::from(confirm_cmd), params: json!({}) });
                        intents.push(UiIntent::CloseAllModals);
                    }
                },
            );
        },
    )
    .capture
}

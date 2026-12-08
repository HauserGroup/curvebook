//! Compact `FormCtx` modals for PowerPoint (`.pptx`) and Word (`.docx`) export (`R17.9`).

use curvebook_doc::{ResultStatus, SheetId};
use egui::{Context, Key};

use crate::UiApp;
use crate::dialogs_canvas::{DocxMethodsScopeChoice, ExportDocxState, OoxmlVectorMode, PptxSlideSizeChoice};
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{CheckItem, FormCtx, SegmentItem};
use super::super::ui_kit::{ScrolledModalCfg, show_scrolled_modal};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalFrameReport;
use super::helpers::{AppBtn, app_button, modal_bounds, render_trailing_modal_footer, report_from_capture};

fn vector_mode_segments<'a>(locale: &'a str, prefix: &str, current: OoxmlVectorMode) -> Vec<SegmentItem<'a, OoxmlVectorMode>> {
    vec![
        SegmentItem::new(format!("{prefix}.svg"), tr(locale, "export.ooxml.vector_svg"), OoxmlVectorMode::Svg, current == OoxmlVectorMode::Svg),
        SegmentItem::new(format!("{prefix}.emf"), tr(locale, "export.ooxml.vector_emf"), OoxmlVectorMode::Emf, current == OoxmlVectorMode::Emf),
        SegmentItem::new(format!("{prefix}.png"), tr(locale, "export.ooxml.vector_png"), OoxmlVectorMode::Png, current == OoxmlVectorMode::Png),
    ]
}

// ============================================================================
// Export PowerPoint (.pptx) Modal
// ============================================================================

pub(super) fn render_export_pptx_modal(
    ctx: &Context,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> AppModalFrameReport {
    let locale = normalize_locale(&app.locale);
    let doc = app.document();
    let title = tr(locale, "export.pptx.title");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 560.0);

    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let can_export = app.canvas_dialogs.export_pptx.can_export(doc);

    let capture = show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique(("egui_shell_app_modal", "dialog.export_pptx")),
            scroll_id: "app_modal.export_pptx.scroll",
            widget_id: "dialog.export_pptx",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 112.0).max(110.0),
            footer_separator: true,
        },
        intents,
        |_, _, _| {},
        |ui, meta, intents| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            let mut draft = app.canvas_dialogs.export_pptx.clone();
            let mut dirty = false;

            form.section_title(tr(locale, "export.pptx.slides_section"));
            let mut items: Vec<CheckItem<'_, SheetId>> = Vec::new();
            for g in &doc.graph_sheets {
                let checked = draft.selected_sheet_ids.contains(&g.id);
                let label = if g.title.trim().is_empty() { g.id.as_str().to_owned() } else { g.title.clone() };
                items.push(CheckItem::new(format!("export_pptx.sheet.{}", g.id.as_str()), label, checked, g.id.clone()));
            }
            for l in &doc.layout_sheets {
                let checked = draft.selected_sheet_ids.contains(&l.id);
                let label = if l.title.trim().is_empty() { l.id.as_str().to_owned() } else { l.title.clone() };
                items.push(CheckItem::new(format!("export_pptx.sheet.{}", l.id.as_str()), label, checked, l.id.clone()));
            }
            if items.is_empty() {
                form.wrapped_prose(egui::RichText::new(tr(locale, "nav.disabled_need_graph_or_layout")).color(tokens.text_muted));
            } else {
                form.check_list(items, |sid| {
                    draft.toggle_sheet(doc, &sid);
                    dirty = true;
                });
            }

            form.ui.add_space(10.0);
            form.section_title(tr(locale, "export.pptx.slide_size"));
            let size_items = [
                SegmentItem::new(
                    "export_pptx.size.16x9",
                    tr(locale, "export.pptx.size_16x9"),
                    PptxSlideSizeChoice::Widescreen16x9,
                    draft.slide_size == PptxSlideSizeChoice::Widescreen16x9,
                ),
                SegmentItem::new(
                    "export_pptx.size.4x3",
                    tr(locale, "export.pptx.size_4x3"),
                    PptxSlideSizeChoice::Standard4x3,
                    draft.slide_size == PptxSlideSizeChoice::Standard4x3,
                ),
            ];
            if let Some(chosen) = form.segmented_row(size_items)
                && chosen != draft.slide_size
            {
                draft.slide_size = chosen;
                dirty = true;
            }

            form.ui.add_space(8.0);
            if form.modal_checkbox(
                "export_pptx.include_titles",
                tr(locale, "export.pptx.include_titles"),
                draft.include_titles,
                &ControlEnablement::enabled(),
            ) {
                draft.include_titles = !draft.include_titles;
                dirty = true;
            }

            form.ui.add_space(10.0);
            form.section_title(tr(locale, "export.ooxml.vector_mode"));
            let vec_items = vector_mode_segments(locale, "export_pptx.vector", draft.vector_mode);
            if let Some(chosen) = form.segmented_row(vec_items)
                && chosen != draft.vector_mode
            {
                draft.vector_mode = chosen;
                dirty = true;
            }

            if dirty {
                intents.push(UiIntent::UpdateExportPptxState(Box::new(draft)));
            }
        },
        |ui, meta, intents| {
            let cancel_lbl = tr(locale, "btn.cancel");
            let export_lbl = tr(locale, "btn.export");
            let disabled_reason = (!can_export).then(|| tr(locale, "export.pptx.need_selection"));
            render_trailing_modal_footer(
                ui,
                meta,
                body_w,
                &[],
                &[cancel_lbl, export_lbl],
                tokens,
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
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn { widget_id: "modal.ok", label: export_lbl, command_id: None, selected: true, enabled: can_export, disabled_reason },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push_engine("export.pptx", app.canvas_dialogs.export_pptx.commit_params(doc));
                        intents.push(UiIntent::CloseAllModals);
                    }
                },
            );
        },
    );

    if can_export && !wants_kb_before && !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
        intents.push_engine("export.pptx", app.canvas_dialogs.export_pptx.commit_params(doc));
        intents.push(UiIntent::CloseAllModals);
    }

    report_from_capture(capture)
}

// ============================================================================
// Export Word (.docx) Modal
// ============================================================================

pub(super) fn render_export_docx_modal(
    ctx: &Context,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> AppModalFrameReport {
    let locale = normalize_locale(&app.locale);
    let doc = app.document();
    let title = tr(locale, "export.docx.title");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 580.0);

    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let can_export = app.canvas_dialogs.export_docx.can_export(doc);

    let capture = show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique(("egui_shell_app_modal", "dialog.export_docx")),
            scroll_id: "app_modal.export_docx.scroll",
            widget_id: "dialog.export_docx",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 112.0).max(110.0),
            footer_separator: true,
        },
        intents,
        |_, _, _| {},
        |ui, meta, intents| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            let mut draft = app.canvas_dialogs.export_docx.clone();
            let mut dirty = false;

            let title_before = draft.title.clone();
            form.modal_textbox_row(
                intents,
                "export_docx.title",
                tr(locale, "export.docx.doc_title"),
                tr(locale, "export.docx.doc_title_hint"),
                &mut draft.title,
                (body_w - 150.0).max(160.0),
            );
            if draft.title != title_before {
                dirty = true;
            }

            form.ui.add_space(10.0);
            form.section_title(tr(locale, "export.docx.figures_section"));
            let mut fig_items: Vec<CheckItem<'_, SheetId>> = Vec::new();
            for g in &doc.graph_sheets {
                let checked = draft.selected_figure_ids.contains(&g.id);
                let label = if g.title.trim().is_empty() { g.id.as_str().to_owned() } else { g.title.clone() };
                fig_items.push(CheckItem::new(format!("export_docx.figure.{}", g.id.as_str()), label, checked, g.id.clone()));
            }
            for l in &doc.layout_sheets {
                let checked = draft.selected_figure_ids.contains(&l.id);
                let label = if l.title.trim().is_empty() { l.id.as_str().to_owned() } else { l.title.clone() };
                fig_items.push(CheckItem::new(format!("export_docx.figure.{}", l.id.as_str()), label, checked, l.id.clone()));
            }
            if fig_items.is_empty() {
                form.wrapped_prose(egui::RichText::new(tr(locale, "export.docx.no_figures")).color(tokens.text_muted));
            } else {
                form.check_list(fig_items, |sid| {
                    draft.toggle_figure(doc, &sid);
                    dirty = true;
                });
            }

            form.ui.add_space(10.0);
            form.section_title(tr(locale, "export.docx.results_section"));
            if doc.result_sheets.is_empty() {
                form.wrapped_prose(egui::RichText::new(tr(locale, "export.docx.no_results")).color(tokens.text_muted));
            } else {
                let failed_reason = tr(locale, "export.docx.failed_result_disabled");
                let mut res_items: Vec<CheckItem<'_, SheetId>> = Vec::with_capacity(doc.result_sheets.len());
                for r in &doc.result_sheets {
                    let is_failed = matches!(r.status, ResultStatus::Failed { .. });
                    let raw_title = r.title();
                    let base = if raw_title.trim().is_empty() { r.id.as_str().to_owned() } else { raw_title.to_owned() };
                    let label = if is_failed { format!("{base} ({failed_reason})") } else { base };
                    let checked = !is_failed && draft.selected_result_ids.contains(&r.id);
                    let item = CheckItem::new(format!("export_docx.result.{}", r.id.as_str()), label, checked, r.id.clone())
                        .with_enablement(if is_failed { ControlEnablement::disabled(failed_reason) } else { ControlEnablement::enabled() });
                    res_items.push(item);
                }
                form.check_list(res_items, |sid| {
                    draft.toggle_result(doc, &sid);
                    dirty = true;
                });
            }

            form.ui.add_space(10.0);
            let has_exportable_results = ExportDocxState::has_exportable_results(doc);
            let methods_enablement =
                if has_exportable_results { ControlEnablement::enabled() } else { ControlEnablement::disabled(tr(locale, "export.docx.no_results")) };
            if form.modal_checkbox(
                "export_docx.include_methods",
                tr(locale, "export.docx.include_methods"),
                draft.include_methods && has_exportable_results,
                &methods_enablement,
            ) {
                draft.include_methods = !draft.include_methods;
                dirty = true;
            }
            if draft.include_methods && has_exportable_results {
                form.ui.add_space(6.0);
                let scope_items = [
                    SegmentItem::new(
                        "export_docx.scope.methods",
                        tr(locale, "export.docx.scope_methods"),
                        DocxMethodsScopeChoice::Methods,
                        draft.methods_scope == DocxMethodsScopeChoice::Methods,
                    ),
                    SegmentItem::new(
                        "export_docx.scope.full",
                        tr(locale, "export.docx.scope_full"),
                        DocxMethodsScopeChoice::Full,
                        draft.methods_scope == DocxMethodsScopeChoice::Full,
                    ),
                ];
                if let Some(chosen) = form.segmented_row(scope_items)
                    && chosen != draft.methods_scope
                {
                    draft.methods_scope = chosen;
                    dirty = true;
                }
            }

            if !draft.resolved_figure_ids(doc).is_empty() {
                form.ui.add_space(10.0);
                form.section_title(tr(locale, "export.ooxml.vector_mode"));
                let vec_items = vector_mode_segments(locale, "export_docx.vector", draft.vector_mode);
                if let Some(chosen) = form.segmented_row(vec_items)
                    && chosen != draft.vector_mode
                {
                    draft.vector_mode = chosen;
                    dirty = true;
                }
            }

            if dirty {
                intents.push(UiIntent::UpdateExportDocxState(Box::new(draft)));
            }
        },
        |ui, meta, intents| {
            let cancel_lbl = tr(locale, "btn.cancel");
            let export_lbl = tr(locale, "btn.export");
            let disabled_reason = (!can_export).then(|| tr(locale, "export.docx.need_selection"));
            render_trailing_modal_footer(
                ui,
                meta,
                body_w,
                &[],
                &[cancel_lbl, export_lbl],
                tokens,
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
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn { widget_id: "modal.ok", label: export_lbl, command_id: None, selected: true, enabled: can_export, disabled_reason },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push_engine("export.docx", app.canvas_dialogs.export_docx.commit_params(doc));
                        intents.push(UiIntent::CloseAllModals);
                    }
                },
            );
        },
    );

    if can_export && !wants_kb_before && !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
        intents.push_engine("export.docx", app.canvas_dialogs.export_docx.commit_params(doc));
        intents.push(UiIntent::CloseAllModals);
    }

    report_from_capture(capture)
}

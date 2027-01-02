//! Compact `FormCtx` modals for PowerPoint (`.pptx`) and Word (`.docx`) export (`R17.9`).

use curvebook_doc::{ProjectDocument, ResultStatus, SheetId};
use egui::{Context, Key, Ui};
use serde_json::Value;

use crate::UiApp;
use crate::dialogs_canvas::{DocxMethodsScopeChoice, ExportDocxState, OoxmlVectorMode, PptxSlideSizeChoice};
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{CheckItem, FormCtx, SegmentItem};
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ScrolledModalCfg, show_scrolled_modal};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalsEguiState;
use super::helpers::{AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, modal_bounds, render_trailing_modal_footer};

fn vector_mode_segments<'a>(locale: &'a str, prefix: &str, current: OoxmlVectorMode) -> Vec<SegmentItem<'a, OoxmlVectorMode>> {
    vec![
        SegmentItem::new(format!("{prefix}.svg"), tr(locale, "export.ooxml.vector_svg"), OoxmlVectorMode::Svg, current == OoxmlVectorMode::Svg)
            .with_tooltip(tr(locale, "tooltip.app.office.vector_svg")),
        SegmentItem::new(format!("{prefix}.emf"), tr(locale, "export.ooxml.vector_emf"), OoxmlVectorMode::Emf, current == OoxmlVectorMode::Emf)
            .with_tooltip(tr(locale, "tooltip.app.office.vector_emf")),
        SegmentItem::new(format!("{prefix}.png"), tr(locale, "export.ooxml.vector_png"), OoxmlVectorMode::Png, current == OoxmlVectorMode::Png)
            .with_tooltip(tr(locale, "tooltip.app.office.vector_png")),
    ]
}

fn build_renderable_check_items<'a>(doc: &ProjectDocument, selected: &[SheetId], id_prefix: &str) -> Vec<CheckItem<'a, SheetId>> {
    let mut items: Vec<CheckItem<'a, SheetId>> = Vec::with_capacity(doc.graph_sheets.len() + doc.layout_sheets.len());
    for g in &doc.graph_sheets {
        let checked = selected.contains(&g.id);
        let label = if g.title.trim().is_empty() { g.id.as_str().to_owned() } else { g.title.clone() };
        items.push(CheckItem::new(format!("{id_prefix}.{}", g.id.as_str()), label, checked, g.id.clone()));
    }
    for l in &doc.layout_sheets {
        let checked = selected.contains(&l.id);
        let label = if l.title.trim().is_empty() { l.id.as_str().to_owned() } else { l.title.clone() };
        items.push(CheckItem::new(format!("{id_prefix}.{}", l.id.as_str()), label, checked, l.id.clone()));
    }
    items
}

struct OfficeExportModalSpec<'a, P: FnOnce() -> Value> {
    modal_widget_id: &'static str,
    scroll_id: &'static str,
    title: &'a str,
    width_pt: f32,
    can_export: bool,
    disabled_reason: Option<&'a str>,
    /// Host-routed engine command (`export.pptx` / `export.docx`) emitted on Export / Enter.
    export_command_id: &'static str,
    /// Parameters of the saved draft, built only when Export / Enter fires without a same-frame edit.
    current_params: P,
}

/// Renders a compact Office export modal and, on Export / Enter, emits the host-routed engine
/// command followed by `CloseAllModals`.
///
/// The command must stay an engine intent without a `path`: the desktop shell only opens the native
/// Save dialog for host-routed engine commands, and defers `CloseAllModals` until that dialog and the
/// export succeed. A `DialogButtonAction("ok")` would run the export in-app instead, which writes no
/// file (`CB-1151`). Parameters are built after the body has run, from the draft edited this frame
/// when there is one, so same-frame edits are not lost (`CB-1057`).
fn render_office_export_modal(
    ctx: &Context,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    spec: OfficeExportModalSpec<'_, impl FnOnce() -> Value>,
    render_body: impl FnOnce(&mut Ui, &mut FrameInspectMeta, &mut PendingUiIntents, f32) -> Option<Value>,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let (inner_w, max_h, body_w) = modal_bounds(ctx, spec.width_pt);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let can_export = spec.can_export;
    let enter_guard = crate::egui_shell::ui_kit::ModalEnterGuard::capture(ctx);
    let mut edited_params: Option<Value> = None;
    let mut export_requested = false;

    let out = show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique(("egui_shell_app_modal", spec.modal_widget_id)),
            scroll_id: spec.scroll_id,
            widget_id: spec.modal_widget_id,
            title: spec.title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 112.0).max(110.0),
            footer_separator: true,
        },
        intents,
        |_, _, _| {},
        |ui, meta, intents| edited_params = render_body(ui, meta, intents, body_w),
        |ui, meta, intents| {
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
                        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.ok",
                            label: export_lbl,
                            command_id: None,
                            selected: true,
                            enabled: can_export,
                            disabled_reason: spec.disabled_reason,
                            role: AppBtnRole::Primary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        export_requested = true;
                    }
                },
            );
        },
    );

    if enter_guard.consume_submit_enter(ctx, can_export) {
        export_requested = true;
    }

    if export_requested {
        let params = edited_params.unwrap_or_else(spec.current_params);
        intents.push_engine(spec.export_command_id, params);
        intents.push(UiIntent::CloseAllModals);
    } else if edited_params.is_none() {
        let _ = crate::egui_shell::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents);
    }

    out.capture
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
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let doc = app.document();
    let can_export = app.canvas_dialogs.export_pptx.can_export(doc);

    render_office_export_modal(
        ctx,
        app,
        tokens,
        meta,
        intents,
        OfficeExportModalSpec {
            modal_widget_id: "dialog.export_pptx",
            scroll_id: "app_modal.export_pptx.scroll",
            title: tr(locale, "export.pptx.title"),
            width_pt: 560.0,
            can_export,
            disabled_reason: (!can_export).then(|| tr(locale, "export.pptx.need_selection")),
            export_command_id: "export.pptx",
            current_params: || app.canvas_dialogs.export_pptx.commit_params(doc),
        },
        |ui, meta, intents, _body_w| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            let mut draft = app.canvas_dialogs.export_pptx.clone();
            let mut dirty = false;

            form.section_title_with_tooltip(tr(locale, "export.pptx.slides_section"), tr(locale, "tooltip.app.office.pptx_slides"));
            let items = build_renderable_check_items(doc, &draft.selected_sheet_ids, "export_pptx.sheet");
            if items.is_empty() {
                form.wrapped_prose(egui::RichText::new(tr(locale, "nav.disabled_need_graph_or_layout")).color(tokens.text_muted));
            } else {
                form.check_list(items, |sid| {
                    draft.toggle_sheet(doc, &sid);
                    dirty = true;
                });
            }

            form.ui.add_space(10.0);
            form.section_title_with_tooltip(tr(locale, "export.pptx.slide_size"), tr(locale, "tooltip.app.office.pptx_size"));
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
            if form.modal_checkbox_with_tooltip(
                "export_pptx.include_titles",
                tr(locale, "export.pptx.include_titles"),
                draft.include_titles,
                &ControlEnablement::enabled(),
                tr(locale, "tooltip.app.office.pptx_titles"),
            ) {
                draft.include_titles = !draft.include_titles;
                dirty = true;
            }

            form.ui.add_space(10.0);
            form.section_title_with_tooltip(tr(locale, "export.ooxml.vector_mode"), tr(locale, "tooltip.app.office.vector_mode"));
            let vec_items = vector_mode_segments(locale, "export_pptx.vector", draft.vector_mode);
            if let Some(chosen) = form.segmented_row(vec_items)
                && chosen != draft.vector_mode
            {
                draft.vector_mode = chosen;
                dirty = true;
            }

            if !dirty {
                return None;
            }
            let params = draft.commit_params(doc);
            intents.push(UiIntent::UpdateExportPptxState(Box::new(draft)));
            Some(params)
        },
    )
}

// ============================================================================
// Export Word (.docx) Modal
// ============================================================================

pub(super) fn render_export_docx_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut AppModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let doc = app.document();
    let can_export = app.canvas_dialogs.export_docx.can_export(doc);

    let capture = render_office_export_modal(
        ctx,
        app,
        tokens,
        meta,
        intents,
        OfficeExportModalSpec {
            modal_widget_id: "dialog.export_docx",
            scroll_id: "app_modal.export_docx.scroll",
            title: tr(locale, "export.docx.title"),
            width_pt: 580.0,
            can_export,
            disabled_reason: (!can_export).then(|| tr(locale, "export.docx.need_selection")),
            export_command_id: "export.docx",
            current_params: || app.canvas_dialogs.export_docx.commit_params(doc),
        },
        |ui, meta, intents, body_w| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            let mut draft = app.canvas_dialogs.export_docx.clone();
            let mut dirty = false;

            let title_before = draft.title.clone();
            let title_resp = form.modal_textbox_row(
                intents,
                crate::egui_shell::form_ctx::ModalTextboxSpec {
                    widget_id: "export_docx.title",
                    label: tr(locale, "export.docx.doc_title"),
                    hint: tr(locale, "export.docx.doc_title_hint"),
                    width: (body_w - 150.0).max(160.0),
                },
                &mut draft.title,
            );
            if state.export_docx_focus_requested {
                title_resp.request_focus();
                if !ctx.will_discard() {
                    state.export_docx_focus_requested = false;
                }
            }
            if draft.title != title_before {
                dirty = true;
            }

            form.ui.add_space(10.0);
            form.section_title_with_tooltip(tr(locale, "export.docx.figures_section"), tr(locale, "tooltip.app.office.docx_figures"));
            let fig_items = build_renderable_check_items(doc, &draft.selected_figure_ids, "export_docx.figure");
            if fig_items.is_empty() {
                form.wrapped_prose(egui::RichText::new(tr(locale, "export.docx.no_figures")).color(tokens.text_muted));
            } else {
                form.check_list(fig_items, |sid| {
                    draft.toggle_figure(doc, &sid);
                    dirty = true;
                });
            }

            form.ui.add_space(10.0);
            form.section_title_with_tooltip(tr(locale, "export.docx.results_section"), tr(locale, "tooltip.app.office.docx_results"));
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
            if form.modal_checkbox_with_tooltip(
                "export_docx.include_methods",
                tr(locale, "export.docx.include_methods"),
                draft.include_methods && has_exportable_results,
                &methods_enablement,
                tr(locale, "tooltip.app.office.docx_methods"),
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
                    )
                    .with_tooltip(tr(locale, "tooltip.app.office.docx_scope_methods")),
                    SegmentItem::new(
                        "export_docx.scope.full",
                        tr(locale, "export.docx.scope_full"),
                        DocxMethodsScopeChoice::Full,
                        draft.methods_scope == DocxMethodsScopeChoice::Full,
                    )
                    .with_tooltip(tr(locale, "tooltip.app.office.docx_scope_full")),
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
                form.section_title_with_tooltip(tr(locale, "export.ooxml.vector_mode"), tr(locale, "tooltip.app.office.vector_mode"));
                let vec_items = vector_mode_segments(locale, "export_docx.vector", draft.vector_mode);
                if let Some(chosen) = form.segmented_row(vec_items)
                    && chosen != draft.vector_mode
                {
                    draft.vector_mode = chosen;
                    dirty = true;
                }
            }

            if !dirty {
                return None;
            }
            let params = draft.commit_params(doc);
            intents.push(UiIntent::UpdateExportDocxState(Box::new(draft)));
            Some(params)
        },
    );

    if intents
        .intents()
        .iter()
        .any(|i| matches!(i, UiIntent::DialogButtonAction { action } if action == "cancel") || matches!(i, UiIntent::CloseAllModals))
    {
        state.export_docx_focus_requested = false;
        state.export_docx_was_open = false;
    }

    capture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_in_export_docx_title_textbox_does_not_submit_modal() {
        let mut doc = ProjectDocument::new("Docx Enter Test").unwrap();
        let layout = curvebook_doc::LayoutSheet::new(SheetId::try_new("layout-1").unwrap(), "L1", curvebook_doc::LayoutSpec::default()).unwrap();
        doc.layout_sheets.push(layout);
        let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let doc_snap = app.document().clone();
        app.canvas_dialogs.export_docx.seed_for_doc(&doc_snap);
        assert!(app.canvas_dialogs.export_docx.can_export(app.document()));
        let ctx = Context::default();
        let tokens = Tokens::default();
        let mut state = AppModalsEguiState::default();
        let raw_plain =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))), ..Default::default() };

        let mut meta0 = FrameInspectMeta::default();
        let mut out0 = ctx.run_ui(raw_plain(), |ui| {
            let _ = render_export_docx_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta0, &mut PendingUiIntents::default());
        });
        out0.textures_delta.clear();

        let title_id = meta0.entries.iter().find(|e| e.widget_id == "export_docx.title").expect("title input").egui_id;
        ctx.memory_mut(|m| m.request_focus(title_id));
        let mut out1 = ctx.run_ui(raw_plain(), |ui| {
            let _ = render_export_docx_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut PendingUiIntents::default());
        });
        out1.textures_delta.clear();

        let mut intents = PendingUiIntents::default();
        let mut out2 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))),
                events: vec![egui::Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                let _ = render_export_docx_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut intents);
            },
        );
        out2.textures_delta.clear();

        assert!(
            !intents.intents().iter().any(|i| matches!(i, UiIntent::CloseAllModals)),
            "pressing Enter inside export_docx.title must not prematurely export and close the modal"
        );
    }

    #[test]
    fn export_docx_modal_auto_focuses_title_on_open_and_reopen_without_stealing() {
        let mut doc = ProjectDocument::new("Docx Focus Test").unwrap();
        let layout = curvebook_doc::LayoutSheet::new(SheetId::try_new("layout-1").unwrap(), "L1", curvebook_doc::LayoutSpec::default()).unwrap();
        doc.layout_sheets.push(layout);
        let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let doc_snap = app.document().clone();
        assert!(app.canvas_dialogs.open_export_docx_for_doc(&doc_snap));

        let ctx = Context::default();
        let tokens = Tokens::default();
        let mut state = AppModalsEguiState::default();
        let raw_plain =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))), ..Default::default() };

        let mut meta0 = FrameInspectMeta::default();
        let mut out0 = ctx.run_ui(raw_plain(), |ui| {
            let _ = super::super::render_app_modal(ui.ctx(), &app, &mut state, false, &tokens, &mut meta0, &mut PendingUiIntents::default());
        });
        out0.textures_delta.clear();
        let title_id = meta0.entries.iter().find(|e| e.widget_id == "export_docx.title").expect("title input").egui_id;
        assert_eq!(ctx.memory(|m| m.focused()), Some(title_id), "export_docx.title must auto-focus on open");
        assert!(!state.export_docx_focus_requested, "focus request flag must clear after non-discarded pass");

        // Clearing focus must not cause export_docx.title to steal focus back on subsequent frames.
        ctx.memory_mut(|m| m.surrender_focus(title_id));
        let mut out1 = ctx.run_ui(raw_plain(), |ui| {
            let _ = super::super::render_app_modal(
                ui.ctx(),
                &app,
                &mut state,
                false,
                &tokens,
                &mut FrameInspectMeta::default(),
                &mut PendingUiIntents::default(),
            );
        });
        out1.textures_delta.clear();
        assert_ne!(ctx.memory(|m| m.focused()), Some(title_id), "export_docx.title must not steal focus after initial open");

        // Escape cancels and resets open state; reopening immediately re-focuses export_docx.title.
        let mut cancel_intents = PendingUiIntents::default();
        let mut out2 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))),
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                let _ =
                    super::super::render_app_modal(ui.ctx(), &app, &mut state, false, &tokens, &mut FrameInspectMeta::default(), &mut cancel_intents);
            },
        );
        out2.textures_delta.clear();
        assert!(cancel_intents.intents().iter().any(|i| matches!(i, UiIntent::DialogButtonAction { action } if action == "cancel")));
        assert!(!state.export_docx_focus_requested);

        assert!(app.canvas_dialogs.open_export_docx_for_doc(&doc_snap));
        let mut out3 = ctx.run_ui(raw_plain(), |ui| {
            let _ = super::super::render_app_modal(
                ui.ctx(),
                &app,
                &mut state,
                false,
                &tokens,
                &mut FrameInspectMeta::default(),
                &mut PendingUiIntents::default(),
            );
        });
        out3.textures_delta.clear();
        assert_eq!(ctx.memory(|m| m.focused()), Some(title_id), "export_docx.title must auto-focus on reopen");
    }
}

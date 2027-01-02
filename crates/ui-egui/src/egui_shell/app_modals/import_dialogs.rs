//! Import Warnings and Replace-or-Merge Import Project Mode modals (`R10.29`).

use egui::{Context, Key, Stroke};
use serde_json::json;

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ScrolledModalCfg, show_scrolled_modal};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::{AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, modal_bounds, render_trailing_modal_footer};

// ============================================================================
// 8. Import Warnings Modal (R10.29)
// ============================================================================

fn build_visual_import_summary(locale: &str, warnings: &[crate::ImportWarningItem]) -> Option<String> {
    let mut skipped_graphs = 0_usize;
    let mut skipped_layouts = 0_usize;
    let mut rebuilt_graphs = 0_usize;
    let mut rebuilt_layouts = 0_usize;

    for item in warnings {
        if !item.kind.eq_ignore_ascii_case("UnsupportedGraphOrLayout") {
            continue;
        }
        if item.message.contains(curvebook_format::REBUILT_GRAPH_WARNING_LABEL) {
            rebuilt_graphs = rebuilt_graphs.saturating_add(1);
            continue;
        }
        let src = item.source.trim();
        let is_layout = src.starts_with("layouts/") || src.eq_ignore_ascii_case("layout") || src.eq_ignore_ascii_case("layouts");
        if is_layout {
            if item.message.contains("rebuilt multi-panel layout") || item.message.contains("imported as a preview image") {
                rebuilt_layouts = rebuilt_layouts.saturating_add(1);
            } else {
                skipped_layouts = skipped_layouts.saturating_add(1);
            }
        } else {
            skipped_graphs = skipped_graphs.saturating_add(1);
        }
    }

    let mut parts = Vec::new();
    if skipped_graphs > 0 {
        parts.push(tr(locale, "import.warnings.graphs_skipped_summary").replace("{n}", &skipped_graphs.to_string()));
    }
    if skipped_layouts > 0 {
        parts.push(tr(locale, "import.warnings.layouts_skipped_summary").replace("{n}", &skipped_layouts.to_string()));
    }
    if rebuilt_graphs > 0 {
        parts.push(tr(locale, "import.warnings.graphs_rebuilt_summary").replace("{n}", &rebuilt_graphs.to_string()));
    }
    if rebuilt_layouts > 0 {
        parts.push(tr(locale, "import.warnings.layouts_rebuilt_summary").replace("{n}", &rebuilt_layouts.to_string()));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

pub(super) fn render_import_warnings_modal(
    ctx: &Context,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "import.warnings.title");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 580.0);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::CloseAllModals);
    }

    let state = &app.import_warnings;
    let count = state.warnings.len();

    let out = show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique(("egui_shell_app_modal", "dialog.import_warnings")),
            scroll_id: "app_modal.import_warnings.scroll",
            widget_id: "dialog.import_warnings",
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
            if count == 0 {
                let empty_lbl = tr(locale, "import.warnings.empty");
                let resp = ui.add(egui::Label::new(egui::RichText::new(empty_lbl).color(tokens.text_muted)).wrap());
                FormCtx::modal(ui, tokens, meta).record_text(&resp, "import_warnings.empty", empty_lbl);
                return;
            }

            let fallback_source = match state.command_id.as_str() {
                "table.importPzfx" => tr(locale, "w6.view.shell.filter_xml_project"),
                "table.importPrism" => tr(locale, "w6.view.shell.filter_archive"),
                "table.importXlsx" => tr(locale, "cmd.table.importXlsx"),
                _ => "",
            };
            let source_display = if state.source_label.is_empty() { fallback_source } else { state.source_label.as_str() };
            let summary = if source_display.is_empty() {
                format!("{count} warning{}", if count == 1 { "" } else { "s" })
            } else {
                format!("{count} warning{} — {source_display}", if count == 1 { "" } else { "s" })
            };
            let sum_resp = ui.add(egui::Label::new(egui::RichText::new(&summary).strong().color(tokens.text_primary)).wrap());
            FormCtx::modal(ui, tokens, meta).record_text(&sum_resp, "import_warnings.summary", &summary);
            if let Some(visual_summary) = build_visual_import_summary(locale, &state.warnings) {
                ui.add_space(4.0);
                let vis_resp = ui.add(egui::Label::new(egui::RichText::new(&visual_summary).color(tokens.text_primary)).wrap().selectable(true));
                FormCtx::modal(ui, tokens, meta).record_text(&vis_resp, "import_warnings.visual_summary", &visual_summary);
            }
            ui.add_space(6.0);

            for (idx, item) in state.warnings.iter().enumerate() {
                egui::Frame::group(ui.style()).fill(tokens.surface_bg).stroke(Stroke::new(1.0, tokens.border)).show(ui, |ui| {
                    ui.set_max_width((body_w - 18.0).max(140.0));
                    let header = match (item.kind.trim().is_empty(), item.source.trim().is_empty()) {
                        (false, false) => format!("[{}] {}", item.kind.trim(), item.source.trim()),
                        (false, true) => format!("[{}]", item.kind.trim()),
                        (true, false) => item.source.trim().to_owned(),
                        (true, true) => format!("#{}", idx + 1),
                    };
                    ui.add(egui::Label::new(egui::RichText::new(header).small().strong().color(tokens.warning)).wrap().selectable(true));
                    let msg_resp = ui.add(egui::Label::new(egui::RichText::new(&item.message).color(tokens.text_primary)).wrap().selectable(true));
                    let wid = format!("import_warnings.item.{idx}");
                    FormCtx::modal(ui, tokens, meta).record_text(&msg_resp, &wid, &item.message);
                });
                ui.add_space(4.0);
            }
        },
        |ui, meta, intents| {
            let copy_lbl = tr(locale, "import.warnings.copy_all");
            let close_lbl = tr(locale, "btn.close");
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: &[copy_lbl], trailing_labels: &[close_lbl], tokens },
                intents,
                |ui, meta, intents| {
                    if super::helpers::app_button_with_tooltip(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "import_warnings.copy_all",
                            label: copy_lbl,
                            command_id: None,
                            selected: false,
                            enabled: count > 0,
                            disabled_reason: (count == 0).then_some("No warnings to copy"),
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                        tr(locale, "tooltip.app.import.warnings_copy"),
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::CopyImportWarnings);
                    }
                },
                |ui, meta, intents| {
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.cancel",
                            label: close_lbl,
                            command_id: None,
                            selected: true,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::Primary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::CloseAllModals);
                    }
                },
            );
        },
    );
    let _ = crate::egui_shell::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents);
    out.capture
}

// ============================================================================
// 9. Replace-or-Merge Import Project Mode Modal (R10.29)
// ============================================================================

pub(super) struct ImportProjectModeSpec<'a> {
    pub(super) command_id: &'a str,
    pub(super) path: &'a str,
    pub(super) has_unsaved_changes: bool,
}

pub(super) fn render_import_project_mode_modal(
    ctx: &Context,
    app: &UiApp,
    spec: ImportProjectModeSpec<'_>,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let ImportProjectModeSpec { command_id, path, has_unsaved_changes } = spec;
    let locale = normalize_locale(&app.locale);
    let title = match command_id {
        "table.importPzfx" => tr(locale, "cmd.table.importPzfx"),
        "table.importPrism" => tr(locale, "cmd.table.importPrism"),
        "table.importXlsx" => tr(locale, "cmd.table.importXlsx"),
        _ => tr(locale, "import.mode.title"),
    };
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 540.0);
    let cmd_owned = command_id.to_owned();
    let path_owned = path.to_owned();

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::CloseAllModals);
    }

    let file_display = std::path::Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or(path);

    show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique(("egui_shell_app_modal", "dialog.import_project_mode")),
            scroll_id: "app_modal.import_project_mode.scroll",
            widget_id: "dialog.import_project_mode",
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
            let file_resp = ui.add(egui::Label::new(egui::RichText::new(file_display).strong().color(tokens.text_primary)).wrap());
            FormCtx::modal(ui, tokens, meta).record_text(&file_resp, "import_project_mode.file", file_display);
            ui.add_space(6.0);

            let body = tr(locale, "import.mode.body");
            let body_resp = ui.add(egui::Label::new(egui::RichText::new(body).color(tokens.text_primary)).wrap());
            FormCtx::modal(ui, tokens, meta).record_text(&body_resp, "import_project_mode.body", body);

            if has_unsaved_changes {
                ui.add_space(8.0);
                egui::Frame::group(ui.style()).fill(tokens.surface_bg).stroke(Stroke::new(1.5, tokens.warning)).show(ui, |ui| {
                    ui.set_max_width((body_w - 18.0).max(140.0));
                    let warn_text = tr(locale, "import.mode.unsaved_warning");
                    let warn_resp = ui.add(egui::Label::new(egui::RichText::new(warn_text).strong().color(tokens.warning)).wrap());
                    FormCtx::modal(ui, tokens, meta).record_text(&warn_resp, "import_project_mode.unsaved_warning", warn_text);
                });
            }
        },
        |ui, meta, intents| {
            let new_window_lbl = crate::i18n::tr_or_fallback(locale, "import.mode.open_in_new_window", "Open in new window");
            let open_new_lbl = tr(locale, "import.mode.open_as_new");
            let cancel_lbl = tr(locale, "btn.cancel");
            let add_lbl = tr(locale, "import.mode.add_to_project");
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: &[new_window_lbl, open_new_lbl], trailing_labels: &[cancel_lbl, add_lbl], tokens },
                intents,
                |ui, meta, intents| {
                    if super::helpers::app_button_with_tooltip(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "import_project_mode.new_window",
                            label: new_window_lbl,
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                        tr(locale, "tooltip.app.import.new_window"),
                    )
                    .clicked()
                    {
                        intents.push_ui(cmd_owned.clone(), json!({ "path": path_owned, "new_window": true }));
                        intents.push(UiIntent::CloseAllModals);
                    }
                    if super::helpers::app_button_with_tooltip(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "import_project_mode.replace",
                            label: open_new_lbl,
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                        tr(locale, "tooltip.app.import.replace"),
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::DialogButtonAction { action: String::from("__import_project_mode_replace") });
                    }
                },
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
                    if super::helpers::app_button_with_tooltip(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "import_project_mode.merge",
                            label: add_lbl,
                            command_id: None,
                            selected: true,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::Primary,
                        },
                        tokens,
                        tr(locale, "tooltip.app.import.merge"),
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::DialogButtonAction { action: String::from("__import_project_mode_merge") });
                    }
                },
            );
        },
    )
    .capture
}

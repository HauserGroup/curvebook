//! `ActiveDialog::ResultViewer` modal renderer.

use egui::{Context, Key, Modifiers};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, ResultSheetViewState};
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::ControlEnablement;

use crate::egui_shell::form_ctx::{FormCtx, SegmentItem};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

use super::helpers::{AnalysisModalHost, ModalActionButtonSpec, render_modal_action_button, show_analysis_modal};
use crate::egui_shell::inspect_bridge::ModalCaptureReport;
use crate::egui_shell::ui_kit::ModalShellSpec;

/// Render `ActiveDialog::ResultViewer` when explicitly requested.
pub fn render_result_viewer_modal(
    ctx: &Context,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let ActiveDialog::ResultViewer { result_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return ModalCaptureReport::default();
    };
    let doc = app.document();
    let rs = doc.result_sheet(result_sheet_id);
    let title = rs.map_or_else(|| tr(tokens.locale, "w6.view.modal.result_viewer").to_owned(), |r| r.title().to_owned());
    let tab_idx = app.canvas_dialogs.result_view.active_tab_index;
    let locale = normalize_locale(&app.locale);

    let mut dummy = ();
    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, tokens, meta, intents, state: &mut dummy },
        ModalShellSpec::analysis_dialog(ctx, "dialog.result_viewer", &title, 780.0, 560.0)
            .with_banner(rs.map(|r| r.analysis.effective_title()), "result_viewer.banner")
            .with_footer_reserve(40.0),
        |ui, _, meta, intents| {
            if let Some(res) = rs
                && !res.tabs.is_empty()
            {
                let eff_tab_idx = tab_idx.min(res.tabs.len() - 1);
                ui.add_space(4.0);
                let mut form = FormCtx::modal(ui, tokens, meta);
                if let Some(idx) = form.segmented_row(
                    res.tabs
                        .iter()
                        .enumerate()
                        .map(|(idx, tab)| SegmentItem::new(format!("result.tab.{idx}"), tab.title.as_str(), idx, idx == eff_tab_idx)),
                ) {
                    intents.push(UiIntent::SelectResultTab { index: idx, sheet_id: None });
                }
            }
        },
        |ui, _, _w, _h, _meta, _intents| {
            if let Some(res) = rs
                && !res.tabs.is_empty()
                && let Some(tab) = res.tabs.get(tab_idx.min(res.tabs.len() - 1))
            {
                let has_row_labels = !tab.row_labels.is_empty();
                let num_cols = tab.column_headers.len().max(1) + usize::from(has_row_labels);
                egui::Grid::new("result_viewer_table").striped(true).num_columns(num_cols).show(ui, |ui| {
                    if has_row_labels {
                        ui.label(egui::RichText::new("Row").strong().size(tokens.metrics.font_ui_body_pt).color(tokens.text_muted));
                    }
                    for hdr in &tab.column_headers {
                        ui.label(egui::RichText::new(hdr).strong().size(tokens.metrics.font_ui_body_pt).color(tokens.text_strong));
                    }
                    ui.end_row();
                    for (r_idx, row) in tab.rows.iter().take(120).enumerate() {
                        if has_row_labels {
                            let row_lbl = tab.row_labels.get(r_idx).map_or("", String::as_str);
                            ui.label(egui::RichText::new(row_lbl).strong().size(tokens.metrics.font_ui_body_pt).color(tokens.text_primary));
                        }
                        for cell in row {
                            let s = ResultSheetViewState::format_result_cell(cell, res.analysis.p_value_format);
                            ui.label(egui::RichText::new(s).size(tokens.metrics.font_ui_body_pt));
                        }
                        ui.end_row();
                    }
                });
                if tab.rows.len() > 120 {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!("Showing first 120 of {} rows — open the full ResultSheet to inspect all rows.", tab.rows.len()))
                            .small()
                            .color(tokens.text_muted),
                    );
                }
            } else {
                ui.label(tr(locale, "results.no_tabular"));
            }
        },
        |ui, _state, meta, intents| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if render_modal_action_button(
                    ui,
                    tokens,
                    meta,
                    ModalActionButtonSpec {
                        widget_id: "modal.ok",
                        label: tr(locale, "btn.ok"),
                        primary: true,
                        selected: false,
                        enablement: &ControlEnablement::enabled(),
                    },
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
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            });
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

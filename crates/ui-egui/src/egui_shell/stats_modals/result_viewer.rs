//! `ActiveDialog::ResultViewer` modal renderer.

use curvebook_doc::ResultCell;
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
        |ui, _, avail_w, _h, _meta, _intents| {
            if let Some(res) = rs
                && !res.tabs.is_empty()
                && let Some(tab) = res.tabs.get(tab_idx.min(res.tabs.len() - 1))
            {
                let eff_tab_idx = tab_idx.min(res.tabs.len() - 1);
                let has_row_labels = !tab.row_labels.is_empty();
                let data_col_count = tab.column_headers.len().max(1);
                let num_cols = data_col_count + usize::from(has_row_labels);
                let shown_rows = tab.rows.len().min(120);
                let num_font = crate::egui_shell::fonts::aligned_numeral_font_id(ui.ctx(), tokens);
                let body_font = egui::FontId::proportional(tokens.metrics.font_ui_body_pt);
                let row_h = tokens.metrics.min_hit_target_pt;
                let col_gap = tokens.metrics.space_md;
                let total_gap = col_gap * (num_cols.saturating_sub(1) as f32);
                let base_col_w = ((avail_w - total_gap).max(120.0) / (num_cols as f32)).max(96.0);
                let grid_label = format!("{} \u{2014} {}", res.title(), tab.title);

                egui::ScrollArea::horizontal().id_salt(("result_viewer_hscroll", res.id.as_str(), eff_tab_idx)).show(ui, |ui| {
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .id_salt(("result_viewer_grid", res.id.as_str(), eff_tab_idx))
                            .accessibility_role(egui::accesskit::Role::Grid)
                            .accessibility_label(grid_label),
                        |grid_ui| {
                            let grid_id = grid_ui.unique_id();
                            grid_ui.ctx().accesskit_node_builder(grid_id, |node| {
                                node.set_row_count(shown_rows + 1);
                                node.set_column_count(num_cols);
                            });

                            grid_ui.scope_builder(
                                egui::UiBuilder::new()
                                    .id_salt(("result_viewer_hdr_row", eff_tab_idx))
                                    .accessibility_role(egui::accesskit::Role::Row)
                                    .accessibility_parent(grid_id),
                                |row_ui| {
                                    row_ui.ctx().accesskit_node_builder(row_ui.unique_id(), |node| node.set_row_index(0));
                                    row_ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = col_gap;
                                        let mut col_i = 0usize;
                                        if has_row_labels {
                                            let r = ui
                                                .allocate_ui_with_layout(
                                                    egui::vec2(base_col_w, row_h),
                                                    egui::Layout::left_to_right(egui::Align::Center),
                                                    |cui| {
                                                        cui.label(
                                                            egui::RichText::new("Row")
                                                                .strong()
                                                                .size(tokens.metrics.font_ui_body_pt)
                                                                .color(tokens.text_muted),
                                                        )
                                                    },
                                                )
                                                .inner;
                                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ColumnHeader, true, String::from("Row")));
                                            ui.ctx().accesskit_node_builder(r.id, |node| {
                                                node.set_row_index(0);
                                                node.set_column_index(col_i);
                                            });
                                            col_i += 1;
                                        }
                                        for hdr in &tab.column_headers {
                                            let hdr_owned = hdr.clone();
                                            let r = ui
                                                .allocate_ui_with_layout(
                                                    egui::vec2(base_col_w, row_h),
                                                    egui::Layout::left_to_right(egui::Align::Center),
                                                    |cui| {
                                                        cui.label(
                                                            egui::RichText::new(hdr)
                                                                .strong()
                                                                .size(tokens.metrics.font_ui_body_pt)
                                                                .color(tokens.text_strong),
                                                        )
                                                    },
                                                )
                                                .inner;
                                            r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ColumnHeader, true, hdr_owned.clone()));
                                            ui.ctx().accesskit_node_builder(r.id, |node| {
                                                node.set_row_index(0);
                                                node.set_column_index(col_i);
                                            });
                                            col_i += 1;
                                        }
                                    });
                                },
                            );

                            for (r_idx, row) in tab.rows.iter().take(120).enumerate() {
                                let stripe_bg = if r_idx % 2 == 1 { tokens.surface_recessed } else { egui::Color32::TRANSPARENT };
                                grid_ui.scope_builder(
                                    egui::UiBuilder::new()
                                        .id_salt(("result_viewer_row", eff_tab_idx, r_idx))
                                        .accessibility_role(egui::accesskit::Role::Row)
                                        .accessibility_parent(grid_id),
                                    |row_ui| {
                                        row_ui.ctx().accesskit_node_builder(row_ui.unique_id(), |node| node.set_row_index(r_idx + 1));
                                        egui::Frame::NONE.fill(stripe_bg).show(row_ui, |row_ui| {
                                            row_ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = col_gap;
                                                let mut col_i = 0usize;
                                                if has_row_labels {
                                                    let row_lbl = tab.row_labels.get(r_idx).map_or("", String::as_str);
                                                    let acc = row_lbl.to_owned();
                                                    let r = ui
                                                        .allocate_ui_with_layout(
                                                            egui::vec2(base_col_w, row_h),
                                                            egui::Layout::left_to_right(egui::Align::Center),
                                                            |cui| {
                                                                cui.label(
                                                                    egui::RichText::new(row_lbl)
                                                                        .strong()
                                                                        .size(tokens.metrics.font_ui_body_pt)
                                                                        .color(tokens.text_primary),
                                                                )
                                                            },
                                                        )
                                                        .inner;
                                                    r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::RowHeader, true, acc.clone()));
                                                    ui.ctx().accesskit_node_builder(r.id, |node| {
                                                        node.set_row_index(r_idx + 1);
                                                        node.set_column_index(col_i);
                                                    });
                                                    col_i += 1;
                                                }
                                                for cell in row {
                                                    let s = ResultSheetViewState::format_result_cell(cell, res.analysis.p_value_format);
                                                    let is_numeric = matches!(
                                                        cell,
                                                        ResultCell::Number { .. }
                                                            | ResultCell::Integer(_)
                                                            | ResultCell::PValue { .. }
                                                            | ResultCell::ConfidenceInterval { .. }
                                                    );
                                                    let layout = if is_numeric {
                                                        egui::Layout::right_to_left(egui::Align::Center)
                                                    } else {
                                                        egui::Layout::left_to_right(egui::Align::Center)
                                                    };
                                                    let font = if is_numeric { num_font.clone() } else { body_font.clone() };
                                                    let acc = s.clone();
                                                    let r = ui
                                                        .allocate_ui_with_layout(egui::vec2(base_col_w, row_h), layout, |cui| {
                                                            cui.label(egui::RichText::new(&s).font(font).color(tokens.text_primary))
                                                        })
                                                        .inner;
                                                    r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Cell, true, acc.clone()));
                                                    ui.ctx().accesskit_node_builder(r.id, |node| {
                                                        node.set_row_index(r_idx + 1);
                                                        node.set_column_index(col_i);
                                                    });
                                                    col_i += 1;
                                                }
                                            });
                                        });
                                    },
                                );
                            }
                        },
                    );
                });
                if tab.rows.len() > 120 {
                    ui.add_space(tokens.metrics.space_xs);
                    ui.label(
                        egui::RichText::new(format!(
                            "Showing first 120 of {} rows — open the full result sheet to inspect all rows.",
                            tab.rows.len()
                        ))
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
                    let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ui.ctx());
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

//! `Print` modal (`gui-layout-spec.md` §8.14).

use curvebook_math::SafeClamp;
use curvebook_pdf::PdfColorSpace;
use egui::{Context, Key};

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ModalCloseSpec, ModalFrameCtx, ScrolledModalCfg, show_scrolled_modal_with_close};
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalsEguiState;
use super::helpers::{AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, modal_bounds, render_trailing_modal_footer};

// ============================================================================
// 5. Print & About Modals (§8.14)
// ============================================================================

pub(super) fn render_print_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut AppModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "toolbar.print");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 560.0);
    let pd = app.canvas_dialogs.print.clone();

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        state.reset_print_spinners();
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let close_lbl = tr(locale, "btn.close");
    let enter_guard = crate::egui_shell::ui_kit::ModalEnterGuard::capture(ctx);
    let out = show_scrolled_modal_with_close(
        ModalFrameCtx { ctx, tokens, meta },
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique(("egui_shell_app_modal", "dialog.print")),
            scroll_id: "app_modal.print.scroll",
            widget_id: "dialog.print",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 108.0).max(100.0),
            footer_separator: true,
        },
        ModalCloseSpec { widget_id: "dialog.print.close", label: close_lbl },
        &mut (&mut *state, &mut *intents),
        |_, _, _| {},
        |ui, meta, (state, intents)| {
            if pd.job.sheet_ids.len() > 1 {
                let sheet_summary = format!("{} ({})", tr(locale, "print.selected_sheets"), pd.job.sheet_ids.len());
                ui.label(egui::RichText::new(sheet_summary).color(tokens.text_muted));
                ui.add_space(4.0);
            }
            FormCtx::modal(ui, tokens, meta).section_title_with_tooltip(tr(locale, "print.printer_queue"), tr(locale, "tooltip.app.print.queue"));
            let mut queue_items: Vec<RadioItem<'_, Option<String>>> = vec![RadioItem::new("print.queue.default", tr(locale, "print.os_spool"), None)];
            for (idx, q) in pd.discovered_printers.iter().enumerate() {
                queue_items.push(RadioItem::new(format!("print.queue.{idx}"), q.as_str(), Some(q.clone())));
            }
            if let Some(picked_queue) = FormCtx::modal(ui, tokens, meta).radio_grid(queue_items, |q| *q == pd.selected_printer) {
                let mut next = pd.clone();
                next.selected_printer = picked_queue;
                intents.push(UiIntent::UpdatePrintDialogState(Box::new(next)));
            }

            ui.add_space(6.0);
            let copies_cfg = ScrubUnitFieldConfig {
                step_per_pt: 0.25,
                decimals: 0,
                allow_unit_switch: false,
                ..ScrubUnitFieldConfig::new("print.copies", tr(locale, "print.copies"), 1.0, 999.0)
            };
            let c_out = render_scrub_unit_field(ui, f64::from(pd.copies), &mut state.print_copies_spinner, copies_cfg, tokens, meta);
            if let Some(val) = c_out.committed_value {
                let mut next = pd.clone();
                next.update_copies(val.round().clamp_or_lo(1.0, 999.0) as u16);
                intents.push(UiIntent::UpdatePrintDialogState(Box::new(next)));
            }

            let scale_cfg = ScrubUnitFieldConfig {
                step_per_pt: 1.0,
                decimals: 0,
                allow_unit_switch: false,
                ..ScrubUnitFieldConfig::new("print.scale_percent", tr(locale, "print.physical_scale"), 10.0, 400.0)
            };
            let s_out = render_scrub_unit_field(ui, pd.job.scale_percent, &mut state.print_scale_spinner, scale_cfg, tokens, meta);
            if let Some(val) = s_out.committed_value {
                let mut next = pd.clone();
                next.job.scale_percent = val.clamp_or_lo(10.0, 400.0);
                intents.push(UiIntent::UpdatePrintDialogState(Box::new(next)));
            }

            ui.add_space(4.0);
            let mut crops = pd.job.crop_marks;
            let crop_lbl = tr(locale, "print.crop_marks");
            if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
                "print.crop_marks",
                crop_lbl,
                crops,
                &ControlEnablement::enabled(),
                tr(locale, "tooltip.app.print.crop_marks"),
            ) {
                crops = !crops;
                let mut next = pd.clone();
                next.job.crop_marks = crops;
                if !crops {
                    if pd.job.bleed_pt > 0.0 {
                        state.print_saved_bleed_pt = Some(pd.job.bleed_pt);
                    }
                    next.job.bleed_pt = 0.0;
                } else if next.job.bleed_pt == 0.0
                    && let Some(saved) = state.print_saved_bleed_pt.take()
                {
                    next.job.bleed_pt = saved;
                }
                intents.push(UiIntent::UpdatePrintDialogState(Box::new(next)));
            }

            if let Some(val) = super::super::graph_modals::render_length_spinner_pt(
                ui,
                super::super::graph_modals::LengthSpinnerSpec {
                    widget_id: "print.bleed_pt",
                    label: tr(locale, "print.bleed"),
                    value_pt: pd.job.bleed_pt,
                    min_pt: 0.0,
                    max_pt: 36.0,
                    step_pt: 0.5,
                    enabled: crops,
                    disabled_reason: (!crops).then(|| tr(locale, "print.bleed_disabled_reason")),
                },
                &mut state.print_bleed_spinner,
                tokens,
                meta,
            ) {
                let mut next = pd.clone();
                next.job.bleed_pt = val;
                intents.push(UiIntent::UpdatePrintDialogState(Box::new(next)));
            }

            ui.add_space(4.0);
            let mut cs_form = FormCtx::modal(ui, tokens, meta);
            cs_form.label_with_tooltip(tr(normalize_locale(&app.locale), "w5.export.colorspace"), tr(locale, "tooltip.app.print.color_space"));
            if let Some(cs) = cs_form.segmented_row([
                super::super::form_ctx::SegmentItem::new("print.cs.Srgb", "sRGB", PdfColorSpace::Srgb, pd.job.color_space == PdfColorSpace::Srgb)
                    .with_tooltip(tr(locale, "tooltip.app.export.color_srgb")),
                super::super::form_ctx::SegmentItem::new("print.cs.Cmyk", "CMYK", PdfColorSpace::Cmyk, pd.job.color_space == PdfColorSpace::Cmyk)
                    .with_tooltip(tr(locale, "tooltip.app.export.color_cmyk")),
                super::super::form_ctx::SegmentItem::new(
                    "print.cs.Grayscale",
                    tr(locale, "inspector.cvd.grayscale"),
                    PdfColorSpace::Grayscale,
                    pd.job.color_space == PdfColorSpace::Grayscale,
                )
                .with_tooltip(tr(locale, "tooltip.app.export.color_gray")),
            ]) {
                let mut next = pd.clone();
                next.job.color_space = cs;
                intents.push(UiIntent::UpdatePrintDialogState(Box::new(next)));
            }

            ui.add_space(4.0);
            let submit_os = pd.submit_to_os;
            let direct_lbl = tr(locale, "print.direct_queue");
            if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
                "print.submit_to_os",
                direct_lbl,
                submit_os,
                &ControlEnablement::enabled(),
                tr(locale, "tooltip.app.print.direct_queue"),
            ) {
                let mut next = pd.clone();
                next.submit_to_os = !submit_os;
                intents.push(UiIntent::UpdatePrintDialogState(Box::new(next)));
            }

            if let Some(status) = pd.last_status.as_deref()
                && !status.is_empty()
            {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(status).small().color(tokens.text_muted));
            }
        },
        |ui, meta, (_, intents)| {
            let system_dialog_lbl = tr(locale, "print.system_dialog");
            let cancel_lbl = tr(locale, "btn.cancel");
            let print_lbl = tr(locale, "print.commit");
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: &[system_dialog_lbl], trailing_labels: &[cancel_lbl, print_lbl], tokens },
                &mut **intents,
                |ui, meta, intents| {
                    if super::helpers::app_button_with_tooltip(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "print.system_dialog",
                            label: system_dialog_lbl,
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                        tr(locale, "tooltip.app.print.system_dialog"),
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::DialogButtonAction { action: String::from("__system_print_dialog") });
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
                        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.ok",
                            label: print_lbl,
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
                        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                    }
                },
            );
        },
    );

    if out.close_x_clicked {
        state.reset_print_spinners();
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if crate::egui_shell::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents) {
        state.reset_print_spinners();
    } else if enter_guard.consume_submit_enter(ctx, true) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }

    out.capture
}

/// Commit `modal.ok` on `ActiveDialog::Print`: either submit to the OS spooler when `submit_to_os`
/// is checked or open the native system print dialog, closing only when the handoff succeeds
/// (`CB-1863`).
pub(crate) fn commit_print_dialog_ok_action(app: &mut UiApp, act: &str) -> Result<serde_json::Value, curvebook_engine::EngineError> {
    let bad_input = |err: crate::UiError| curvebook_engine::EngineError::with_code(curvebook_engine::ErrorCode::BadInput, err.to_string());
    let submit = app.canvas_dialogs.print.submit_to_os;
    if submit {
        let (out, status) = app.execute_print_dialog_spool_with_status(true).map_err(bad_input)?;
        let succeeded = status.as_ref().is_some_and(|s| s.available);
        if succeeded {
            if let Some(msg) = app.canvas_dialogs.print.last_status.clone() {
                app.canvas_dialogs.push_status_notice(msg);
            }
            app.egui_views.app_modals.reset_print_spinners();
            app.canvas_dialogs.close_dialog();
        }
        Ok(serde_json::json!({
            "action": act,
            "printed": succeeded,
            "spooled": true,
            "submitted_to_os": succeeded,
            "closed": succeeded,
            "page_count": out.page_count,
            "last_status": app.canvas_dialogs.print.last_status,
        }))
    } else {
        let status = app.open_system_print_dialog().map_err(bad_input)?;
        let closed = status.available;
        if closed {
            if let Some(msg) = app.canvas_dialogs.print.last_status.clone() {
                app.canvas_dialogs.push_status_notice(msg);
            }
            app.egui_views.app_modals.reset_print_spinners();
            app.canvas_dialogs.close_dialog();
        }
        Ok(serde_json::json!({
            "action": act,
            "printed": false,
            "opened": status.available,
            "spooled": true,
            "submitted_to_os": false,
            "backend": status.backend,
            "detail": status.detail,
            "closed": closed,
            "last_status": app.canvas_dialogs.print.last_status,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cb_1863_print_ok_stages_system_dialog_and_stays_open_when_gui_launch_guarded() {
        let mut app = UiApp::new();
        app.execute_command(
            "sheet.createData",
            serde_json::json!({ "sheet_id": "ds-1", "title": "D", "kind": "xy", "rows": 2, "cols": 1, "auto_graph": true }),
        )
        .expect("create data");
        let gid = app.document().graph_sheets[0].id.clone();
        app.open_print_dialog_for(Some(&gid));
        assert!(!app.canvas_dialogs.print.submit_to_os);
        let res = commit_print_dialog_ok_action(&mut app, "ok").expect("print ok");
        assert_eq!(res["spooled"], serde_json::json!(true));
        if std::env::var_os("CURVEBOOK_ALLOW_OS_GUI_DIALOG").is_none() {
            assert_eq!(res["closed"], serde_json::json!(false), "must keep Print modal open with status when OS GUI launch is guarded");
            assert!(matches!(app.canvas_dialogs.active_dialog, crate::dialogs_canvas::ActiveDialog::Print { .. }));
            let status = app.canvas_dialogs.print.last_status.as_deref().unwrap_or("");
            assert!(status.contains("staged") && status.contains(".pdf"), "expected staged PDF status, got `{status}`");
        }
    }

    #[test]
    fn cb_1941_unchecking_crop_marks_zeroes_bleed_pt() {
        let mut app = UiApp::new();
        app.execute_command(
            "sheet.createData",
            serde_json::json!({ "sheet_id": "ds-1", "title": "D", "kind": "xy", "rows": 2, "cols": 1, "auto_graph": true }),
        )
        .expect("create data");
        let gid = app.document().graph_sheets[0].id.clone();
        app.open_print_dialog_for(Some(&gid));
        app.canvas_dialogs.print.job.crop_marks = true;
        app.canvas_dialogs.print.job.bleed_pt = 12.0;

        let ctx = Context::default();
        let tokens = Tokens::default();
        let mut state = AppModalsEguiState::default();
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))), ..Default::default() };
        for _ in 0..3 {
            meta = FrameInspectMeta::default();
            let mut out = ctx.run_ui(raw.clone(), |ui| {
                let _ = render_print_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta, &mut intents);
            });
            out.textures_delta.clear();
        }
        let rect = meta.find_by_widget_id("print.crop_marks").expect("crop marks checkbox").clipped_rect;
        let click_pos = rect.center();
        let mut meta2 = FrameInspectMeta::default();
        let mut intents2 = PendingUiIntents::default();
        for pressed in [true, false] {
            let mut input = raw.clone();
            input.events.push(egui::Event::PointerMoved(click_pos));
            input.events.push(egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let mut o = ctx.run_ui(input, |ui| {
                let _ = render_print_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta2, &mut intents2);
            });
            o.textures_delta.clear();
        }
        let updated = intents2
            .intents()
            .iter()
            .find_map(|i| match i {
                UiIntent::UpdatePrintDialogState(st) => Some(st),
                _ => None,
            })
            .expect("expected UpdatePrintDialogState after unchecking crop marks");
        assert!(!updated.job.crop_marks);
        assert_eq!(updated.job.bleed_pt, 0.0, "CB-1941: unchecking crop marks must clear bleed_pt");
    }
}

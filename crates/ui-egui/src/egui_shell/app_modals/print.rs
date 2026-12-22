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
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let close_lbl = tr(locale, "btn.close");
    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let (capture, close_clicked) = show_scrolled_modal_with_close(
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
                    if {
                        let _btn = AppBtn {
                            widget_id: "print.system_dialog",
                            label: system_dialog_lbl,
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::FooterSecondary,
                        };
                        let (_lbl, _en) = (_btn.label, _btn.enabled);
                        let _resp = app_button(ui, meta, _btn, tokens);
                        FormCtx::modal(ui, tokens, meta).attach_button_tooltip(_resp, _lbl, _en, tr(locale, "tooltip.app.print.system_dialog"))
                    }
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

    if close_clicked {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Enter)
    {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }

    capture
}

//! `Exclude with Reason...` modal renderer.

use curvebook_math::SafeClamp;
use egui::{Align, Context, Key, Layout, Modifiers, RichText};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, ExcludeWithReasonDialogState};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::{ModalCaptureSpec, finalize_egui_modal_response};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::modal_radio_pill;
use super::state::{TransformModalFrameReport, TransformModalsEguiState};

/// Render `Exclude with Reason...` modal when `ActiveDialog::ExcludeWithReason` is active.
pub fn render_exclude_with_reason_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut TransformModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> TransformModalFrameReport {
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. }) {
        state.exclude_session_synced = false;
        state.synced_exclude_tag.clear();
        return TransformModalFrameReport::default();
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    if !state.exclude_session_synced {
        state.exclude_session_synced = true;
        state.synced_exclude_tag = app.canvas_dialogs.exclude_with_reason.reason_tag.clone();
        state.exclude_reason_draft = app.canvas_dialogs.exclude_with_reason.reason_tag.clone();
        state.exclude_note_draft = app.canvas_dialogs.exclude_with_reason.note.clone();
    }

    let title = tr(tokens.locale, "w6.view.modal.exclude_with_reason");
    let vp = ctx.content_rect();
    let dlg_w = (vp.width() - 24.0).clamp_or_lo(280.0, 460.0);

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let modal_resp = egui::Modal::new(egui::Id::unique("egui_shell_exclude_reason_modal")).backdrop_color(tokens.scrim).show(ctx, |ui| {
        crate::egui_shell::ui_kit::apply_platform_scroll_style(ui, tokens);
        let inner_w = (dlg_w - 24.0).max(240.0);
        ui.set_width(inner_w);
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.label(RichText::new(title).font(crate::egui_shell::fonts::title_font_id(ui.ctx(), tokens)).color(tokens.text_strong));
        ui.add_space(6.0);
        ui.label(format!("Target cells selected: {}", app.canvas_dialogs.exclude_with_reason.coords.len()));
        ui.add_space(4.0);
        ui.label("Preset reason tags:");
        let mut preset_clicked = false;
        ui.horizontal_wrapped(|row| {
            for (idx, tag) in ExcludeWithReasonDialogState::preset_reason_tags().iter().enumerate() {
                if modal_radio_pill(
                    row,
                    tokens,
                    meta,
                    &format!("exclude.preset.{idx}"),
                    tag,
                    app.canvas_dialogs.exclude_with_reason.reason_tag == *tag,
                ) {
                    preset_clicked = true;
                    state.exclude_reason_draft = (*tag).to_owned();
                    intents.push(UiIntent::SetExcludeWithReason { reason_tag: Some((*tag).to_owned()), note: None });
                }
            }
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|row| {
            row.label("Reason Tag:");
            let reason_id = egui::Id::unique("exclude.reason_tag.input");
            if !preset_clicked
                && !row.ctx().memory(|m| m.has_focus(reason_id))
                && state.exclude_reason_draft != app.canvas_dialogs.exclude_with_reason.reason_tag
            {
                state.exclude_reason_draft = app.canvas_dialogs.exclude_with_reason.reason_tag.clone();
            }
            let tr_box = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut state.exclude_reason_draft)
                        .id(reason_id)
                        .hint_text("Reason tag")
                        .desired_width(180.0),
                )
            });
            FormCtx::modal(row, tokens, meta).record_modal(
                &tr_box,
                "exclude.reason_tag",
                "textbox",
                "Reason Tag",
                Some(state.exclude_reason_draft.clone()),
                true,
            );
            if tr_box.changed() {
                intents.push(UiIntent::SetExcludeWithReason { reason_tag: Some(state.exclude_reason_draft.clone()), note: None });
            }
        });
        ui.label("Audit Note:");
        let note_id = egui::Id::unique("exclude.note.input");
        if !ui.ctx().memory(|m| m.has_focus(note_id)) && state.exclude_note_draft != app.canvas_dialogs.exclude_with_reason.note {
            state.exclude_note_draft = app.canvas_dialogs.exclude_with_reason.note.clone();
        }
        let nr = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut state.exclude_note_draft)
                    .id(note_id)
                    .hint_text("Optional audit note")
                    .desired_rows(2)
                    .desired_width((dlg_w - 44.0).max(160.0)),
            )
        });
        FormCtx::modal(ui, tokens, meta).record_modal(&nr, "exclude.note", "textbox", "Audit Note", Some(state.exclude_note_draft.clone()), true);
        if nr.changed() {
            intents.push(UiIntent::SetExcludeWithReason { reason_tag: None, note: Some(state.exclude_note_draft.clone()) });
        }

        ui.add_space(8.0);
        ui.horizontal(|footer| {
            let cancel_lbl = tr(tokens.locale, "btn.cancel");
            let (cancel_resp, cancel_clicked) =
                crate::egui_shell::ui_kit::secondary_button(footer, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(cancel_lbl));
            if let Some(r) = cancel_resp.as_ref() {
                FormCtx::modal(footer, tokens, meta).record_modal(r, "modal.cancel", "button", cancel_lbl, None, true);
            }
            if cancel_clicked {
                intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
            }
            footer.with_layout(Layout::right_to_left(Align::Center), |rhs| {
                let ok_lbl = tr(tokens.locale, "btn.ok");
                let can_ok = !state.exclude_reason_draft.trim().is_empty() && !app.canvas_dialogs.exclude_with_reason.coords.is_empty();
                let (ok_resp, ok_clicked) = crate::egui_shell::ui_kit::primary_button(
                    rhs,
                    tokens,
                    None,
                    crate::egui_shell::ui_kit::ButtonSpec::new(ok_lbl).with_enabled(can_ok),
                );
                if let Some(r) = ok_resp.as_ref() {
                    FormCtx::modal(rhs, tokens, meta).record_modal(r, "modal.ok", "button", ok_lbl, None, can_ok);
                }
                if ok_clicked {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                }
            });
        });
    });

    let title_for_ak = title.to_owned();
    modal_resp.response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Dialog, true, title_for_ak.clone()));

    let capture = finalize_egui_modal_response(
        ctx,
        &modal_resp,
        ModalCaptureSpec { widget_id: "dialog.exclude_with_reason", title, z_dialog: ZLayer::ModalDialog },
        meta,
    );
    let can_ok = !state.exclude_reason_draft.trim().is_empty() && !app.canvas_dialogs.exclude_with_reason.coords.is_empty();
    let cmd_enter = ctx.input_mut(|i| {
        i.consume_key(Modifiers::COMMAND, Key::Enter) || i.consume_key(Modifiers::CTRL, Key::Enter) || i.consume_key(Modifiers::MAC_CMD, Key::Enter)
    });
    let plain_enter = !wants_kb_before && !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    if can_ok && (cmd_enter || plain_enter) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }
    TransformModalFrameReport {
        modal_open: true,
        dialog_rect_pt: capture.dialog_rect_pt,
        outside_click_captured: capture.outside_click_captured,
        outside_wheel_captured: capture.outside_wheel_captured,
    }
}

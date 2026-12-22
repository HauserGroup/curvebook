//! `Exclude with Reason...` modal renderer.

use curvebook_math::SafeClamp;
use egui::{Align, Context, Key, Layout, Modifiers, RichText, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, ExcludeWithReasonDialogState};
use crate::i18n::tr;

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ModalFrameCtx, ModalShellSpec, show_modal_shell};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::state::TransformModalsEguiState;

/// Render `Exclude with Reason...` modal when `ActiveDialog::ExcludeWithReason` is active.
pub fn render_exclude_with_reason_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut TransformModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. }) {
        state.exclude.session_synced = false;
        state.exclude.synced_tag.clear();
        return ModalCaptureReport::default();
    }

    if !state.exclude.session_synced {
        state.exclude.session_synced = true;
        state.exclude.synced_tag = app.canvas_dialogs.exclude_with_reason.reason_tag.clone();
        state.exclude.reason_draft = app.canvas_dialogs.exclude_with_reason.reason_tag.clone();
        state.exclude.note_draft = app.canvas_dialogs.exclude_with_reason.note.clone();
    }

    let title = tr(tokens.locale, "w6.view.modal.exclude_with_reason");
    let vp = ctx.content_rect();
    let dlg_w = (vp.width() - 24.0).clamp_or_lo(280.0, 460.0);

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let inner_w = (dlg_w - 24.0).max(240.0);
    let mut spec = ModalShellSpec::new(egui::Id::unique("egui_shell_exclude_reason_modal"), "dialog.exclude_with_reason", title);
    spec.min_size = Vec2::new(inner_w, 0.0);
    spec.max_size = Vec2::new(inner_w, 0.0);
    spec.show_close_x = true;
    spec.close_widget_id = Some("dialog.exclude_with_reason.close");
    spec.close_label = Some(tr(tokens.locale, "btn.close"));
    spec.post_header_space = 6.0;

    let mut shared = (state, intents);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut shared,
        |_, _, _| {},
        |ui, _w, _h, meta, (state, intents)| {
            ui.set_width(inner_w);
            let n_pts = app.canvas_dialogs.exclude_with_reason.coords.len();
            let count_copy = if n_pts == 1 { String::from("Exclude 1 data point") } else { format!("Exclude {n_pts} data points") };
            ui.label(RichText::new(count_copy).color(tokens.text_muted));
            ui.add_space(tokens.metrics.space_xs);
            FormCtx::modal(ui, tokens, meta).section_title("Reason");
            ui.add_space(tokens.metrics.space_xxs);
            let mut preset_clicked = false;
            let preset_items: Vec<RadioItem<'_, &str>> = ExcludeWithReasonDialogState::preset_reason_tags()
                .iter()
                .enumerate()
                .map(|(idx, &tag)| RadioItem::new(format!("exclude.preset.{idx}"), tag, tag))
                .collect();
            if let Some(tag) = FormCtx::modal(ui, tokens, meta).radio_grid(preset_items, |t| app.canvas_dialogs.exclude_with_reason.reason_tag == *t)
            {
                preset_clicked = true;
                state.exclude.reason_draft = tag.to_owned();
                intents.push(UiIntent::SetExcludeWithReason { reason_tag: Some(tag.to_owned()), note: None });
            }

            ui.add_space(tokens.metrics.space_xs);
            let min_h = tokens.metrics.min_hit_target_pt;
            ui.horizontal_wrapped(|row| {
                let reason_lbl = row.label("Custom reason:");
                let reason_id = egui::Id::unique("exclude.reason_tag.input");
                if !preset_clicked
                    && !row.ctx().memory(|m| m.has_focus(reason_id))
                    && state.exclude.reason_draft != app.canvas_dialogs.exclude_with_reason.reason_tag
                {
                    state.exclude.reason_draft = app.canvas_dialogs.exclude_with_reason.reason_tag.clone();
                }
                let tr_box = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add_sized(
                        Vec2::new(180.0, min_h),
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut state.exclude.reason_draft)
                            .id(reason_id)
                            .hint_text(RichText::new("Reason").color(tokens.text_muted)),
                    )
                })
                .labelled_by(reason_lbl.id);
                FormCtx::modal(row, tokens, meta).record_modal(
                    &tr_box,
                    "exclude.reason_tag",
                    "textbox",
                    "Reason",
                    Some(state.exclude.reason_draft.clone()),
                    true,
                );
                if tr_box.changed() {
                    intents.push(UiIntent::SetExcludeWithReason { reason_tag: Some(state.exclude.reason_draft.clone()), note: None });
                }
            });
            ui.add_space(tokens.metrics.space_xs);
            let note_lbl = ui.label("Note (optional)");
            let note_id = egui::Id::unique("exclude.note.input");
            if !ui.ctx().memory(|m| m.has_focus(note_id)) && state.exclude.note_draft != app.canvas_dialogs.exclude_with_reason.note {
                state.exclude.note_draft = app.canvas_dialogs.exclude_with_reason.note.clone();
            }
            let nr = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
                ui.add(
                    crate::egui_shell::ui_kit::multiline_text_edit(&mut state.exclude.note_draft)
                        .id(note_id)
                        .hint_text(RichText::new("Optional note").color(tokens.text_muted))
                        .desired_rows(2)
                        .desired_width((dlg_w - 44.0).max(160.0)),
                )
            })
            .labelled_by(note_lbl.id);
            FormCtx::modal(ui, tokens, meta).record_modal(
                &nr,
                "exclude.note",
                "textbox",
                "Note (optional)",
                Some(state.exclude.note_draft.clone()),
                true,
            );
            if nr.changed() {
                intents.push(UiIntent::SetExcludeWithReason { reason_tag: None, note: Some(state.exclude.note_draft.clone()) });
            }

            ui.add_space(tokens.metrics.space_md);
            ui.separator();
            ui.add_space(tokens.metrics.space_xs);
            ui.allocate_ui_with_layout(egui::Vec2::new(inner_w, tokens.metrics.min_hit_target_pt), Layout::right_to_left(Align::Center), |rhs| {
                let ok_lbl = "Exclude";
                let can_ok = !state.exclude.reason_draft.trim().is_empty() && !app.canvas_dialogs.exclude_with_reason.coords.is_empty();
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
                    let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(rhs.ctx());
                    intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                }

                let cancel_lbl = tr(tokens.locale, "btn.cancel");
                let (cancel_resp, cancel_clicked) =
                    crate::egui_shell::ui_kit::secondary_button(rhs, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(cancel_lbl));
                if let Some(r) = cancel_resp.as_ref() {
                    FormCtx::modal(rhs, tokens, meta).record_modal(r, "modal.cancel", "button", cancel_lbl, None, true);
                }
                if cancel_clicked {
                    let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(rhs.ctx());
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            });
        },
        |_, _, _| {},
    );

    let (state, intents) = shared;
    if out.close_x_clicked {
        let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }
    if super::super::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents) {
        let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
    }
    let can_ok = !state.exclude.reason_draft.trim().is_empty() && !app.canvas_dialogs.exclude_with_reason.coords.is_empty();
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if can_ok {
        let cmd_enter = crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::COMMAND, Key::Enter)
            || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::Enter)
            || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::MAC_CMD, Key::Enter);
        let plain_enter =
            crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, !wants_kb_before && !ctx.egui_wants_keyboard_input(), Modifiers::NONE, Key::Enter);
        if cmd_enter || plain_enter {
            let _ = super::super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
            intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
        }
    }
    out.capture
}

//! `Exclude with Reason...` modal renderer.

use curvebook_math::SafeClamp;
use egui::{Align, Context, Key, Layout, Modifiers, RichText, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, ExcludeWithReasonDialogState};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ButtonRole, ButtonSpec, ButtonWidth, ModalShellSpec, button, show_modal_shell};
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
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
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
    spec.render_default_title = false;
    spec.header_bottom_space = 0.0;

    let mut shared = (state, intents);
    let out = show_modal_shell(
        ctx,
        tokens,
        meta,
        spec,
        &mut shared,
        |_, _, _| {},
        |ui, _w, _h, meta, (state, intents)| {
            ui.set_width(inner_w);
            ui.horizontal(|hdr| {
                hdr.set_width(inner_w);
                hdr.label(RichText::new(title).font(crate::egui_shell::fonts::title_font_id(hdr.ctx(), tokens)).color(tokens.text_strong));
                let close_dim = tokens.metrics.min_hit_target_pt;
                let spacer = (hdr.available_width() - close_dim).max(tokens.metrics.space_sm);
                hdr.add_space(spacer);
                let (close_rect, close_resp) = hdr.allocate_exact_size(egui::Vec2::splat(close_dim), egui::Sense::click());
                if close_resp.hovered() || close_resp.has_focus() {
                    let border = if close_resp.has_focus() {
                        egui::Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
                    } else {
                        egui::Stroke::NONE
                    };
                    hdr.painter().rect(
                        close_rect,
                        egui::CornerRadius::same(tokens.metrics.radius_md),
                        tokens.hover_bg,
                        border,
                        egui::StrokeKind::Inside,
                    );
                }
                let fg = if close_resp.hovered() { tokens.text_primary } else { tokens.text_muted };
                crate::egui_shell::icons::paint_icon_at(
                    hdr.painter(),
                    close_rect.center(),
                    crate::egui_shell::icons::ICON_INLINE_PT,
                    crate::egui_shell::icons::IconId::X,
                    crate::egui_shell::icons::IconWeight::Regular,
                    fg,
                );
                let close_lbl = tr(tokens.locale, "btn.close");
                let close_a11y = close_lbl.to_owned();
                close_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, close_a11y.clone()));
                FormCtx::modal(hdr, tokens, meta).record_if_visible(
                    &close_resp,
                    "dialog.exclude_with_reason.close",
                    "button",
                    close_lbl,
                    None,
                    None,
                    true,
                    None,
                );
                if close_resp.clicked() {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            });
            ui.add_space(6.0);
            let n_pts = app.canvas_dialogs.exclude_with_reason.coords.len();
            let count_copy = if n_pts == 1 { String::from("Exclude 1 data point") } else { format!("Exclude {n_pts} data points") };
            ui.label(RichText::new(count_copy).color(tokens.text_muted));
            ui.add_space(6.0);
            ui.label(RichText::new("Reason").strong().color(tokens.text_strong));
            ui.add_space(2.0);
            let mut preset_clicked = false;
            ui.horizontal_wrapped(|row| {
                for (idx, tag) in ExcludeWithReasonDialogState::preset_reason_tags().iter().enumerate() {
                    let selected = app.canvas_dialogs.exclude_with_reason.reason_tag == *tag;
                    let role = if selected { ButtonRole::Toggle } else { ButtonRole::Secondary };
                    let (_, clicked) = button(
                        row,
                        tokens,
                        Some(meta),
                        role,
                        ButtonSpec {
                            widget_id: &format!("exclude.preset.{idx}"),
                            role: "radio",
                            a11y_role: egui::Role::RadioButton,
                            a11y_selectable: true,
                            width: ButtonWidth::FitText { min_w: 36.0, max_w: f32::INFINITY, pad_x: 16.0 },
                            height: tokens.metrics.min_hit_target_pt,
                            font_size: tokens.metrics.font_ui_body_pt,
                            radius: Some(tokens.metrics.radius_md),
                            selected,
                            border_override: (!selected).then_some(tokens.border),
                            value: Some(serde_json::json!(selected)),
                            z_layer: ZLayer::ModalDialog,
                            ..ButtonSpec::new(tag)
                        },
                    );
                    if clicked {
                        preset_clicked = true;
                        state.exclude.reason_draft = (*tag).to_owned();
                        intents.push(UiIntent::SetExcludeWithReason { reason_tag: Some((*tag).to_owned()), note: None });
                    }
                }
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|row| {
                row.label("Custom reason:");
                let reason_id = egui::Id::unique("exclude.reason_tag.input");
                if !preset_clicked
                    && !row.ctx().memory(|m| m.has_focus(reason_id))
                    && state.exclude.reason_draft != app.canvas_dialogs.exclude_with_reason.reason_tag
                {
                    state.exclude.reason_draft = app.canvas_dialogs.exclude_with_reason.reason_tag.clone();
                }
                let tr_box = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add(
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut state.exclude.reason_draft)
                            .id(reason_id)
                            .hint_text(RichText::new("Reason").color(tokens.text_muted))
                            .desired_width(180.0),
                    )
                });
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
            ui.add_space(4.0);
            ui.label("Note (optional)");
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
            });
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

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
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
                    intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                }

                let cancel_lbl = tr(tokens.locale, "btn.cancel");
                let (cancel_resp, cancel_clicked) =
                    crate::egui_shell::ui_kit::secondary_button(rhs, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(cancel_lbl));
                if let Some(r) = cancel_resp.as_ref() {
                    FormCtx::modal(rhs, tokens, meta).record_modal(r, "modal.cancel", "button", cancel_lbl, None, true);
                }
                if cancel_clicked {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            });
        },
        |_, _, _| {},
    );

    let (state, intents) = shared;
    let _ = super::super::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents);
    let can_ok = !state.exclude.reason_draft.trim().is_empty() && !app.canvas_dialogs.exclude_with_reason.coords.is_empty();
    let cmd_enter = crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::COMMAND, Key::Enter)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::CTRL, Key::Enter)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::MAC_CMD, Key::Enter);
    let plain_enter =
        crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, !wants_kb_before && !ctx.egui_wants_keyboard_input(), Modifiers::NONE, Key::Enter);
    if can_ok && (cmd_enter || plain_enter) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }
    out.capture
}

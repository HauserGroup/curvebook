//! `Checkpoints` modal.

use egui::{Context, Key, Stroke};

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ScrolledModalCfg, show_scrolled_modal};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalsEguiState;
use super::helpers::{AppBtn, app_button, app_button_with_tooltip, modal_bounds};

pub(super) fn render_checkpoints_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut AppModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "cmd.project.listCheckpoints");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 500.0);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        state.checkpoint_pending_restore_id = None;
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let mut name_draft = app.canvas_dialogs.checkpoints.name_draft.clone();
    let mut note_draft = app.canvas_dialogs.checkpoints.note_draft.clone();
    let doc = app.document();

    let capture = show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique(("egui_shell_app_modal", "dialog.checkpoints")),
            scroll_id: "app_modal.checkpoints.scroll",
            widget_id: "dialog.checkpoints",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 112.0).max(120.0),
            footer_separator: true,
        },
        &mut (&mut *state, &mut *intents),
        |_, _, _| {},
        |ui, meta, (state, intents)| {
            FormCtx::modal(ui, tokens, meta).section_title_with_tooltip("Create Checkpoint", tr(locale, "tooltip.app.checkpoints.create"));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(tr(locale, "modal.label.name"));
                let name_resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
                    ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut name_draft).desired_width((body_w - 64.0).max(120.0)))
                });
                FormCtx::modal(ui, tokens, meta).record_input(&name_resp, "checkpoints.name", "Checkpoint Name", &name_draft, true);
                if name_resp.changed() {
                    intents.push(UiIntent::SetCheckpointsDraft { name: Some(name_draft.clone()), note: None });
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(tr(locale, "modal.label.note"));
                let note_resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
                    ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut note_draft).desired_width((body_w - 64.0).max(120.0)))
                });
                FormCtx::modal(ui, tokens, meta).record_input(&note_resp, "checkpoints.note", "Checkpoint Note", &note_draft, true);
                if note_resp.changed() {
                    intents.push(UiIntent::SetCheckpointsDraft { name: None, note: Some(note_draft.clone()) });
                }
            });
            ui.add_space(6.0);
            let can_create = !name_draft.trim().is_empty();
            let create_resp = app_button_with_tooltip(
                ui,
                meta,
                AppBtn {
                    widget_id: "checkpoints.create",
                    label: tr(locale, "cmd.project.createCheckpoint"),
                    command_id: Some("project.createCheckpoint"),
                    selected: can_create,
                    enabled: can_create,
                    disabled_reason: (!can_create).then_some("Enter a checkpoint name"),
                },
                tokens,
                tr(locale, "tooltip.app.checkpoints.create"),
            );
            if create_resp.clicked() && can_create {
                intents.push(UiIntent::SetCheckpointsDraft { name: Some(name_draft.clone()), note: Some(note_draft.clone()) });
                intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            FormCtx::modal(ui, tokens, meta).section_title_with_tooltip("Saved Checkpoints", tr(locale, "tooltip.app.checkpoints.saved"));
            ui.add_space(4.0);

            if doc.checkpoints.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new("No checkpoints saved yet.").color(tokens.text_muted)).wrap());
            } else {
                for (idx, cp) in doc.checkpoints.iter().enumerate() {
                    egui::Frame::NONE
                        .fill(tokens.surface_bg)
                        .stroke(Stroke::new(1.0, tokens.border))
                        .corner_radius(egui::CornerRadius::same(4))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width((body_w - 18.0).max(120.0));
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new(&cp.name).strong());
                                if !cp.created_utc.is_empty() {
                                    ui.label(egui::RichText::new(&cp.created_utc).color(tokens.text_muted).small());
                                }
                            });
                            if !cp.note.is_empty() {
                                ui.add(egui::Label::new(egui::RichText::new(&cp.note).color(tokens.text_muted)).wrap());
                            }
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                let restore_wid = format!("checkpoints.restore.{idx}");
                                let confirm_wid = format!("checkpoints.restore.confirm.{idx}");
                                let cancel_restore_wid = format!("checkpoints.restore.cancel.{idx}");
                                let delete_wid = format!("checkpoints.delete.{idx}");
                                let awaiting_confirm = state.checkpoint_pending_restore_id.as_deref() == Some(cp.id.as_str());
                                if awaiting_confirm {
                                    if app_button(
                                        ui,
                                        meta,
                                        AppBtn {
                                            widget_id: &confirm_wid,
                                            label: tr(locale, "checkpoints.confirm_restore"),
                                            command_id: Some("project.restoreCheckpoint"),
                                            selected: true,
                                            enabled: true,
                                            disabled_reason: None,
                                        },
                                        tokens,
                                    )
                                    .clicked()
                                    {
                                        state.checkpoint_pending_restore_id = None;
                                        intents.push_exec(curvebook_engine::EngineCommand::ProjectRestoreCheckpoint(
                                            curvebook_engine::cmd::project::CheckpointRefParams { id: Some(cp.id.clone()), name: None },
                                        ));
                                    }
                                    if app_button(
                                        ui,
                                        meta,
                                        AppBtn {
                                            widget_id: &cancel_restore_wid,
                                            label: tr(locale, "btn.cancel"),
                                            command_id: None,
                                            selected: false,
                                            enabled: true,
                                            disabled_reason: None,
                                        },
                                        tokens,
                                    )
                                    .clicked()
                                    {
                                        state.checkpoint_pending_restore_id = None;
                                    }
                                    ui.label(
                                        egui::RichText::new("Replaces current unsaved edits (undoable via Edit > Undo).")
                                            .small()
                                            .color(tokens.text_muted),
                                    );
                                } else if app_button_with_tooltip(
                                    ui,
                                    meta,
                                    AppBtn {
                                        widget_id: &restore_wid,
                                        label: tr(locale, "cmd.project.restoreCheckpoint"),
                                        command_id: Some("project.restoreCheckpoint"),
                                        selected: false,
                                        enabled: true,
                                        disabled_reason: None,
                                    },
                                    tokens,
                                    tr(locale, "tooltip.app.checkpoints.restore"),
                                )
                                .clicked()
                                {
                                    state.checkpoint_pending_restore_id = Some(cp.id.clone());
                                }
                                if app_button_with_tooltip(
                                    ui,
                                    meta,
                                    AppBtn {
                                        widget_id: &delete_wid,
                                        label: tr(locale, "cmd.project.deleteCheckpoint"),
                                        command_id: Some("project.deleteCheckpoint"),
                                        selected: false,
                                        enabled: true,
                                        disabled_reason: None,
                                    },
                                    tokens,
                                    tr(locale, "tooltip.app.checkpoints.delete"),
                                )
                                .clicked()
                                {
                                    if state.checkpoint_pending_restore_id.as_deref() == Some(cp.id.as_str()) {
                                        state.checkpoint_pending_restore_id = None;
                                    }
                                    intents.push_exec(curvebook_engine::EngineCommand::ProjectDeleteCheckpoint(
                                        curvebook_engine::cmd::project::CheckpointRefParams { id: Some(cp.id.clone()), name: None },
                                    ));
                                }
                            });
                        });
                    ui.add_space(4.0);
                }
            }
        },
        |ui, meta, (state, intents)| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let close_lbl = tr(locale, "btn.cancel");
                if app_button(
                    ui,
                    meta,
                    AppBtn { widget_id: "modal.cancel", label: close_lbl, command_id: None, selected: false, enabled: true, disabled_reason: None },
                    tokens,
                )
                .clicked()
                {
                    state.checkpoint_pending_restore_id = None;
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            });
        },
    );

    if !app.canvas_dialogs.checkpoints.name_draft.trim().is_empty()
        && !ctx.egui_wants_keyboard_input()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Enter)
    {
        state.checkpoint_pending_restore_id = None;
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }

    capture
}

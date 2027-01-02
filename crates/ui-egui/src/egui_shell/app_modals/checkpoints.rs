//! `Checkpoints` modal.

use egui::{Context, Key, Stroke};

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ScrolledModalCfg, show_scrolled_modal};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalsEguiState;
use super::helpers::{AppBtn, AppBtnRole, app_button, modal_bounds};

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
        state.checkpoint_focus_requested = false;
        state.checkpoint_was_open = false;
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let mut name_draft = app.canvas_dialogs.checkpoints.name_draft.clone();
    let mut note_draft = app.canvas_dialogs.checkpoints.note_draft.clone();
    let doc = app.document();
    let enter_guard = crate::egui_shell::ui_kit::ModalEnterGuard::capture(ctx);

    let out = show_scrolled_modal(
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
            FormCtx::modal(ui, tokens, meta)
                .section_title_with_tooltip(tr(locale, "cmd.project.createCheckpoint"), tr(locale, "tooltip.app.checkpoints.create"));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(tr(locale, "modal.label.name"));
                let name_resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
                    ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut name_draft).desired_width((body_w - 64.0).max(120.0)))
                });
                if state.checkpoint_focus_requested {
                    name_resp.request_focus();
                    if !ctx.will_discard() {
                        state.checkpoint_focus_requested = false;
                    }
                }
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
            let create_role = if state.checkpoint_pending_restore_id.is_some() { AppBtnRole::Ghost } else { AppBtnRole::Primary };
            let create_resp = super::helpers::app_button_with_tooltip(
                ui,
                meta,
                AppBtn {
                    widget_id: "checkpoints.create",
                    label: tr(locale, "cmd.project.createCheckpoint"),
                    command_id: Some("project.createCheckpoint"),
                    selected: can_create && create_role == AppBtnRole::Primary,
                    enabled: can_create,
                    disabled_reason: (!can_create).then_some(tr(locale, "checkpoints.disabled.enter_name")),
                    role: create_role,
                },
                tokens,
                tr(locale, "tooltip.app.checkpoints.create"),
            );
            if create_resp.clicked() && can_create {
                state.checkpoint_focus_requested = false;
                state.checkpoint_was_open = false;
                intents.push(UiIntent::SetCheckpointsDraft { name: Some(name_draft.clone()), note: Some(note_draft.clone()) });
                intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            FormCtx::modal(ui, tokens, meta)
                .section_title_with_tooltip(tr(locale, "checkpoints.saved_section"), tr(locale, "tooltip.app.checkpoints.saved"));
            ui.add_space(4.0);

            if doc.checkpoints.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(tr(locale, "checkpoints.empty")).color(tokens.text_muted)).wrap());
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
                                            role: AppBtnRole::Primary,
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
                                            role: AppBtnRole::Ghost,
                                        },
                                        tokens,
                                    )
                                    .clicked()
                                    {
                                        state.checkpoint_pending_restore_id = None;
                                    }
                                    ui.label(egui::RichText::new(tr(locale, "checkpoints.restore_hint")).small().color(tokens.text_muted));
                                } else if super::helpers::app_button_with_tooltip(
                                    ui,
                                    meta,
                                    AppBtn {
                                        widget_id: &restore_wid,
                                        label: tr(locale, "cmd.project.restoreCheckpoint"),
                                        command_id: Some("project.restoreCheckpoint"),
                                        selected: false,
                                        enabled: true,
                                        disabled_reason: None,
                                        role: AppBtnRole::Ghost,
                                    },
                                    tokens,
                                    tr(locale, "tooltip.app.checkpoints.restore"),
                                )
                                .clicked()
                                {
                                    state.checkpoint_pending_restore_id = Some(cp.id.clone());
                                }
                                if super::helpers::app_button_with_tooltip(
                                    ui,
                                    meta,
                                    AppBtn {
                                        widget_id: &delete_wid,
                                        label: tr(locale, "cmd.project.deleteCheckpoint"),
                                        command_id: Some("project.deleteCheckpoint"),
                                        selected: false,
                                        enabled: true,
                                        disabled_reason: None,
                                        role: AppBtnRole::Ghost,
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
                    AppBtn {
                        widget_id: "modal.cancel",
                        label: close_lbl,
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
                    state.checkpoint_pending_restore_id = None;
                    state.checkpoint_focus_requested = false;
                    state.checkpoint_was_open = false;
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            });
        },
    );

    if enter_guard.consume_submit_enter(ctx, !app.canvas_dialogs.checkpoints.name_draft.trim().is_empty()) {
        state.checkpoint_pending_restore_id = None;
        state.checkpoint_focus_requested = false;
        state.checkpoint_was_open = false;
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    } else if state.checkpoint_pending_restore_id.is_none()
        && crate::egui_shell::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents)
    {
        state.checkpoint_focus_requested = false;
        state.checkpoint_was_open = false;
    }

    out.capture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_in_checkpoints_name_textbox_does_not_submit_modal() {
        let mut app = UiApp::new();
        app.canvas_dialogs.checkpoints.name_draft = String::from("Baseline");
        let ctx = Context::default();
        let tokens = Tokens::default();
        let mut state = AppModalsEguiState::default();
        let raw_plain =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))), ..Default::default() };

        let mut meta0 = FrameInspectMeta::default();
        let mut out0 = ctx.run_ui(raw_plain(), |ui| {
            let _ = render_checkpoints_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta0, &mut PendingUiIntents::default());
        });
        out0.textures_delta.clear();

        let name_id = meta0.entries.iter().find(|e| e.widget_id == "checkpoints.name").expect("name input").egui_id;
        ctx.memory_mut(|m| m.request_focus(name_id));
        let mut out1 = ctx.run_ui(raw_plain(), |ui| {
            let _ = render_checkpoints_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut PendingUiIntents::default());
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
                let _ = render_checkpoints_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut intents);
            },
        );
        out2.textures_delta.clear();

        assert!(
            !intents.intents().iter().any(|i| matches!(i, UiIntent::DialogButtonAction { action } if action == "ok")),
            "pressing Enter inside checkpoints.name must not prematurely submit Checkpoints modal"
        );
    }

    #[test]
    fn checkpoints_modal_auto_focuses_name_on_open_and_reopen_without_stealing() {
        let mut app = UiApp::new();
        let doc_snap = app.document().clone();
        app.canvas_dialogs.open_checkpoints(&doc_snap);

        let ctx = Context::default();
        let tokens = Tokens::default();
        let mut state = AppModalsEguiState::default();
        let raw_plain =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))), ..Default::default() };

        // First render via render_app_modal triggers open transition and focuses checkpoints.name.
        let mut meta0 = FrameInspectMeta::default();
        let mut out0 = ctx.run_ui(raw_plain(), |ui| {
            let _ = super::super::render_app_modal(ui.ctx(), &app, &mut state, false, &tokens, &mut meta0, &mut PendingUiIntents::default());
        });
        out0.textures_delta.clear();
        let name_id = meta0.entries.iter().find(|e| e.widget_id == "checkpoints.name").expect("name input").egui_id;
        let note_id = meta0.entries.iter().find(|e| e.widget_id == "checkpoints.note").expect("note input").egui_id;
        assert_eq!(ctx.memory(|m| m.focused()), Some(name_id), "checkpoints.name must auto-focus on open");
        assert!(!state.checkpoint_focus_requested, "focus request flag must clear after non-discarded pass");

        // Moving focus to checkpoints.note must not be stolen back on the next frame.
        ctx.memory_mut(|m| m.request_focus(note_id));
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
        assert_eq!(ctx.memory(|m| m.focused()), Some(note_id), "checkpoints.name must not steal focus after initial open");

        // Escape clears state; reopening immediately re-focuses checkpoints.name.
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
        assert!(!state.checkpoint_focus_requested);

        // Zero-idle-frame reopen still focuses checkpoints.name.
        app.canvas_dialogs.open_checkpoints(&doc_snap);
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
        assert_eq!(ctx.memory(|m| m.focused()), Some(name_id), "checkpoints.name must auto-focus on reopen");
    }
}

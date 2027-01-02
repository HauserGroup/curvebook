//! Recovery prompt modal for unsaved work left behind by an exit that did not ask.

use egui::{Context, Key, Stroke};

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ScrolledModalCfg, show_scrolled_modal};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::{
    AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, app_button_with_tooltip, app_destructive_button, modal_bounds,
    render_trailing_modal_footer,
};

/// Single left-behind unsaved workspace discovered at launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftBehindRecoveryItem {
    /// Opaque stable identifier used to route Restore / Discard actions back to the desktop host.
    pub id: String,
    /// Human-readable project title (empty falls back to localized `"Untitled Project"`).
    pub title: String,
    /// Optional original project filename (basename only, never raw internal recovery paths).
    pub source_file_name: Option<String>,
    /// Total number of sheets captured in the snapshot, when readable.
    pub sheet_count: Option<usize>,
    /// Whether the snapshot could not be parsed during startup inspection.
    pub unreadable: bool,
    /// Whether it is unreadable only because a newer CurveBook version saved it (the work is intact).
    pub newer_version: bool,
    /// Approximate age in whole days since this workspace was saved, when known.
    pub age_days: Option<u64>,
}

/// User action chosen inside the left-behind recovery prompt modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryPromptAction {
    /// Open the selected item in a new window while keeping remaining items untouched.
    Restore { id: String },
    /// Ask for confirmation inside the item's row before deleting it.
    AskDiscard { id: String },
    /// Withdraw the confirmation question and keep the item.
    CancelDiscard,
    /// Permanently delete the selected item (already confirmed) while keeping remaining items untouched.
    Discard { id: String },
    /// Permanently delete all eligible closed items at least 30 days old (user-triggered only).
    DiscardOlderThan30Days,
    /// Close the prompt and leave all remaining items untouched on disk for the next launch.
    Close,
}

/// Persistent modal state listing left-behind unsaved workspaces.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecoveryPromptState {
    pub items: Vec<LeftBehindRecoveryItem>,
    /// Item whose permanent deletion is waiting for confirmation.
    pub pending_discard_id: Option<String>,
}

fn format_item_details(locale: &str, item: &LeftBehindRecoveryItem) -> String {
    if item.unreadable {
        let key = if item.newer_version { "dialog.recovery.newer_version_detail" } else { "dialog.recovery.unreadable_detail" };
        return tr(locale, key).to_owned();
    }
    let source = match item.source_file_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(file) => tr(locale, "dialog.recovery.from_file").replace("{file}", file),
        None => tr(locale, "dialog.recovery.unsaved_project").to_owned(),
    };
    let base = match item.sheet_count {
        Some(1) => format!("{source} · {}", tr(locale, "dialog.recovery.sheet_count_one")),
        Some(count) => {
            let count_str = tr(locale, "dialog.recovery.sheet_count_many").replace("{count}", &count.to_string());
            format!("{source} · {count_str}")
        }
        None => source,
    };
    match item.age_days {
        Some(0) => format!("{base} · Today"),
        Some(1) => format!("{base} · 1 day ago"),
        Some(days) => format!("{base} · {days} days ago"),
        None => base,
    }
}

/// Name what will be lost and offer Cancel beside the named destructive button (`I4.5`).
fn render_discard_confirmation(
    ui: &mut egui::Ui,
    locale: &str,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    idx: usize,
    item: &LeftBehindRecoveryItem,
    display_title: &str,
) -> Option<RecoveryPromptAction> {
    let mut chosen = None;
    ui.add_space(8.0);
    let question = tr(locale, "dialog.recovery.confirm_discard").replace("{title}", display_title);
    let question_resp = ui.add(egui::Label::new(egui::RichText::new(&question).color(tokens.text_primary)).wrap());
    FormCtx::modal(ui, tokens, meta).record_text(&question_resp, &format!("recovery_prompt.discard_question.{idx}"), &question);
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let button = |widget_id, label| AppBtn {
            widget_id,
            label,
            command_id: None,
            selected: false,
            enabled: true,
            disabled_reason: None,
            role: AppBtnRole::FooterSecondary,
        };
        let cancel_wid = format!("recovery_prompt.discard_cancel.{idx}");
        if app_button(ui, meta, button(&cancel_wid, tr(locale, "btn.cancel")), tokens).clicked() {
            chosen = Some(RecoveryPromptAction::CancelDiscard);
        }
        let confirm_wid = format!("recovery_prompt.discard_confirm.{idx}");
        let confirm_lbl = tr(locale, "dialog.recovery.confirm_discard_action");
        if app_destructive_button(ui, meta, button(&confirm_wid, confirm_lbl), tokens).clicked() {
            chosen = Some(RecoveryPromptAction::Discard { id: item.id.clone() });
        }
    });
    chosen
}

pub(super) fn render_recovery_prompt_modal(
    ctx: &Context,
    app: &UiApp,
    state: &RecoveryPromptState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "dialog.recovery.title");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 560.0);

    // Escape withdraws a pending deletion, else closes; neither deletes anything. Bare Return/Enter
    // is never bound to Discard or to its confirmation (`I5.2`).
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        let action = if state.pending_discard_id.is_some() { RecoveryPromptAction::CancelDiscard } else { RecoveryPromptAction::Close };
        intents.push(UiIntent::ResolveRecoveryPrompt { action });
    }

    let close_lbl = tr(locale, "dialog.recovery.close");
    let close_tooltip = tr(locale, "dialog.recovery.close_tooltip");
    let restore_lbl = tr(locale, "dialog.recovery.restore");
    let restore_tooltip = tr(locale, "dialog.recovery.restore_tooltip");
    let discard_lbl = tr(locale, "dialog.recovery.discard");
    let discard_tooltip = tr(locale, "dialog.recovery.discard_tooltip");
    let untitled_lbl = tr(locale, "dialog.recovery.untitled");

    show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique("egui_shell_recovery_prompt_modal"),
            scroll_id: "app_modal.recovery_prompt.scroll",
            widget_id: "dialog.recovery_prompt",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 116.0).max(120.0),
            footer_separator: true,
        },
        intents,
        |_, _, _| {},
        |ui, meta, intents| {
            let body = tr(locale, "dialog.recovery.body");
            let body_resp = ui.add(egui::Label::new(egui::RichText::new(body).color(tokens.text_primary)).wrap());
            FormCtx::modal(ui, tokens, meta).record_text(&body_resp, "recovery_prompt.body", body);
            ui.add_space(10.0);

            for (idx, item) in state.items.iter().enumerate() {
                let display_title = if item.title.trim().is_empty() { untitled_lbl } else { item.title.trim() };
                let detail = format_item_details(locale, item);
                let title_wid = format!("recovery_prompt.item_title.{idx}");
                let detail_wid = format!("recovery_prompt.item_detail.{idx}");
                let restore_wid = format!("recovery_prompt.restore.{idx}");
                let discard_wid = format!("recovery_prompt.discard.{idx}");
                let confirming = state.pending_discard_id.as_deref() == Some(item.id.as_str());
                let restore_blocked =
                    if item.newer_version { "dialog.recovery.newer_version_disabled" } else { "dialog.recovery.unreadable_disabled" };

                egui::Frame::NONE
                    .fill(tokens.surface_bg)
                    .stroke(Stroke::new(1.0, if item.unreadable { tokens.warning } else { tokens.border }))
                    .corner_radius(egui::CornerRadius::same(4))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width((body_w - 18.0).max(160.0));
                        let title_resp = ui.add(egui::Label::new(egui::RichText::new(display_title).strong().color(tokens.text_primary)).wrap());
                        FormCtx::modal(ui, tokens, meta).record_text(&title_resp, &title_wid, display_title);
                        let detail_color = if item.unreadable { tokens.warning } else { tokens.text_muted };
                        let detail_resp = ui.add(egui::Label::new(egui::RichText::new(&detail).color(detail_color).small()).wrap());
                        FormCtx::modal(ui, tokens, meta).record_text(&detail_resp, &detail_wid, &detail);
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            let restore_resp = app_button_with_tooltip(
                                ui,
                                meta,
                                AppBtn {
                                    widget_id: &restore_wid,
                                    label: restore_lbl,
                                    command_id: None,
                                    selected: false,
                                    enabled: !item.unreadable,
                                    disabled_reason: item.unreadable.then(|| tr(locale, restore_blocked)),
                                    role: AppBtnRole::FooterSecondary,
                                },
                                tokens,
                                restore_tooltip,
                            );
                            if restore_resp.clicked() && !item.unreadable {
                                intents.push(UiIntent::ResolveRecoveryPrompt { action: RecoveryPromptAction::Restore { id: item.id.clone() } });
                            }
                            let discard_resp = app_destructive_button(
                                ui,
                                meta,
                                AppBtn {
                                    widget_id: &discard_wid,
                                    label: discard_lbl,
                                    command_id: None,
                                    selected: confirming,
                                    enabled: true,
                                    disabled_reason: None,
                                    role: AppBtnRole::FooterSecondary,
                                },
                                tokens,
                            );
                            let discard_resp =
                                FormCtx::modal(ui, tokens, meta).attach_button_tooltip(discard_resp, discard_lbl, true, discard_tooltip);
                            if discard_resp.clicked() {
                                intents.push(UiIntent::ResolveRecoveryPrompt { action: RecoveryPromptAction::AskDiscard { id: item.id.clone() } });
                            }
                        });
                        // The question opens below the row, so a second click in the same place cannot confirm it.
                        if confirming && let Some(action) = render_discard_confirmation(ui, locale, tokens, meta, idx, item, display_title) {
                            intents.push(UiIntent::ResolveRecoveryPrompt { action });
                        }
                    });
                ui.add_space(6.0);
            }
        },
        |ui, meta, intents| {
            let has_old_items = state.items.iter().any(|item| !item.unreadable && item.age_days.is_some_and(|d| d >= 30));
            let old_lbl = "Discard items older than 30 days";
            let leading: &[&str] = if has_old_items { &[old_lbl] } else { &[] };
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: leading, trailing_labels: &[close_lbl], tokens },
                intents,
                |ui, meta, intents| {
                    if has_old_items
                        && app_destructive_button(
                            ui,
                            meta,
                            AppBtn {
                                widget_id: "recovery_prompt.discard_older_30d",
                                label: old_lbl,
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
                        intents.push(UiIntent::ResolveRecoveryPrompt { action: RecoveryPromptAction::DiscardOlderThan30Days });
                    }
                },
                |ui, meta, intents| {
                    if app_button_with_tooltip(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "recovery_prompt.close",
                            label: close_lbl,
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                        close_tooltip,
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::ResolveRecoveryPrompt { action: RecoveryPromptAction::Close });
                    }
                },
            );
        },
    )
    .capture
}

//! Failed and empty state banners for `ResultSheet` views.

use curvebook_doc::{ResultSheet, ResultStatus};
use egui::{CornerRadius, RichText, Stroke, StrokeKind, vec2};
use serde_json::json;

use crate::egui_shell::ui_kit::{ButtonRole, StatusBadgeCue, StatusBadgeSpec, StatusBadgeTone, TooltipSpec, egui_button, show_tooltip, status_badge};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens};
use crate::i18n::tr_or_fallback;
use crate::inspect::ZLayer;
use crate::tr;

pub(super) fn render_failed_result_banner(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ResultStatus::Failed { code, message } = &rs.status else {
        return;
    };
    let failed_prefix = tr(tokens.locale, "results.analysis_failed");
    let fail_msg = format!("{failed_prefix} ({}): {message}", code.as_str());
    let banner_h = 30.0_f32;
    let banner_rect = ui.allocate_space(vec2(ui.available_width().max(1.0), banner_h)).1;
    let fill = tokens.error_bg;
    ui.painter().rect_filled(banner_rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(banner_rect, CornerRadius::ZERO, Stroke::new(tokens.metrics.stroke_thin_pt, tokens.error), StrokeKind::Inside);

    let inner = banner_rect.shrink2(vec2(tokens.metrics.space_md, tokens.metrics.space_xxs));
    let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
    bar_ui.set_clip_rect(banner_rect);

    let _ = status_badge(
        &mut bar_ui,
        tokens,
        StatusBadgeSpec::new("Error", StatusBadgeTone::Error).with_cue(StatusBadgeCue::Icon(crate::egui_shell::icons::IconId::XCircle)),
    );
    let text_budget = (inner.width() - 248.0).max(80.0);
    let lbl = bar_ui
        .allocate_ui_with_layout(vec2(text_budget, inner.height()), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(&fail_msg).size(tokens.metrics.font_ui_body_pt).color(tokens.error)).truncate().selectable(true))
        })
        .inner;
    let lbl = show_tooltip(&lbl, tokens, TooltipSpec::new(&fail_msg));
    meta.record_response(
        &bar_ui,
        &lbl,
        FrameInspectEntryInput {
            widget_id: "result.failed_banner",
            role: "status",
            label: &fail_msg,
            command_id: None,
            value: Some(json!(&fail_msg)),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );

    bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |btns| {
        let edit_lbl = tr(tokens.locale, "results.edit_params");
        let edit_btn =
            btns.add_enabled(enabled, egui_button(btns, RichText::new(edit_lbl).size(tokens.metrics.font_ui_body_pt), ButtonRole::Ghost, false));
        meta.record_response(
            btns,
            &edit_btn,
            FrameInspectEntryInput {
                widget_id: "result.failed.edit_params",
                role: "button",
                label: edit_lbl,
                command_id: Some("ui.editParams.open"),
                value: None,
                enabled,
                disabled_reason: (!enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
        if edit_btn.clicked() && enabled {
            intents.push_ui("ui.editParams.open", json!({ "sheet_id": rs.id.as_str() }));
        }
        let copy_lbl = tr(tokens.locale, "results.methods_copy");
        let copy_btn =
            btns.add_enabled(enabled, egui_button(btns, RichText::new(copy_lbl).size(tokens.metrics.font_ui_body_pt), ButtonRole::Ghost, false));
        meta.record_response(
            btns,
            &copy_btn,
            FrameInspectEntryInput {
                widget_id: "result.failed.copy",
                role: "button",
                label: copy_lbl,
                command_id: None,
                value: None,
                enabled,
                disabled_reason: (!enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
        if copy_btn.clicked() && enabled {
            btns.ctx().copy_text(fail_msg.clone());
        }
    });
}

pub(super) fn render_empty_or_failed_result_body(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.add_space(12.0);
        match &rs.status {
            ResultStatus::Failed { code, message } => {
                let failed_prefix = tr(tokens.locale, "results.analysis_failed");
                let fail_msg = format!("{failed_prefix} ({}): {message}", code.as_str());
                let lbl = ui.add(egui::Label::new(RichText::new(&fail_msg).color(tokens.link_red)).wrap().selectable(true));
                meta.record_response(
                    ui,
                    &lbl,
                    FrameInspectEntryInput {
                        widget_id: "result.failed.message",
                        role: "status",
                        label: &fail_msg,
                        command_id: None,
                        value: Some(json!(&fail_msg)),
                        enabled: true,
                        disabled_reason: None,
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                let copy_lbl = tr(tokens.locale, "results.methods_copy");
                let copy_btn = ui.add_enabled(enabled, egui_button(ui, copy_lbl, ButtonRole::Ghost, false));
                meta.record_response(
                    ui,
                    &copy_btn,
                    FrameInspectEntryInput {
                        widget_id: "result.failed.copy",
                        role: "button",
                        label: copy_lbl,
                        command_id: None,
                        value: None,
                        enabled,
                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if copy_btn.clicked() && enabled {
                    ui.ctx().copy_text(fail_msg);
                }
                let edit_lbl = tr(tokens.locale, "results.edit_params");
                let btn = ui.add_enabled(enabled, egui_button(ui, edit_lbl, ButtonRole::Ghost, false));
                meta.record_response(
                    ui,
                    &btn,
                    FrameInspectEntryInput {
                        widget_id: "result.failed.edit_params",
                        role: "button",
                        label: edit_lbl,
                        command_id: Some("ui.editParams.open"),
                        value: None,
                        enabled,
                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if btn.clicked() && enabled {
                    intents.push_ui("ui.editParams.open", json!({ "sheet_id": rs.id.as_str() }));
                }
            }
            ResultStatus::Dirty => {
                ui.colored_label(tokens.text_muted, tr_or_fallback(tokens.locale, "w6.view.results.status_pending", "Status: Recalculation pending"));
            }
            ResultStatus::UpToDate => {
                ui.colored_label(tokens.text_muted, tr(tokens.locale, "results.no_tabular_output"));
            }
            ResultStatus::Imported => {
                ui.colored_label(
                    tokens.text_muted,
                    tr_or_fallback(tokens.locale, "results.imported.empty_body", "Imported result snapshot (no tabular output stored)."),
                );
            }
            ResultStatus::ImportedStale => {
                ui.horizontal_wrapped(|ui| {
                    let _ = status_badge(ui, tokens, StatusBadgeSpec::new("Stale", StatusBadgeTone::Stale).with_cue(StatusBadgeCue::Dot));
                    ui.colored_label(
                        tokens.stale,
                        tr_or_fallback(
                            tokens.locale,
                            "results.imported.empty_stale_body",
                            "Imported result snapshot is stale (upstream data changed; no tabular output stored).",
                        ),
                    );
                });
            }
        }
    });
}

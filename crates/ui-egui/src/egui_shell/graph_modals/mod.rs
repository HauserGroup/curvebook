//! Graph & page-layout configuration modals in `egui 0.37` (`R15.4`, `gui-layout-spec.md`
//! §8.11B–D): `Change Graph Type`, `Pairwise Comparisons`, `Bubble Plot Channels`,
//! `Apply Style From`, `Format Selected Points`, `Insert Model Equation`, `Page Layout Composer`,
//! `Create New Graph`, `Equalize Scaling`, `Format Embedded Table`, and `Format Image`.

use curvebook_math::SafeClamp;
mod apply_style;
mod bubble_plot;
mod canvas_modals;
mod change_graph_type;
mod helpers;
mod insert_equation;
mod page_layout;
mod pairwise;
mod selected_points;
mod state;

use egui::scroll_area::ScrollBarVisibility;
use egui::{Context, Ui};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;

use super::inspect_bridge::{ModalCaptureSpec, finalize_egui_modal_response};
use super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

use apply_style::render_apply_style_body;
use bubble_plot::render_bubble_plot_body;
use canvas_modals::{render_create_graph_body, render_equalize_scaling_body, render_format_embedded_table_body, render_format_image_body};
use change_graph_type::render_change_graph_type_body;
use helpers::{ButtonEntry, GraphModalCtx, record_button, reset_all_graph_modal_transient_state};
use insert_equation::render_insert_equation_body;
use page_layout::render_page_layout_body;
use pairwise::render_pairwise_body;
use selected_points::render_format_selected_points_body;

pub(super) use change_graph_type::{active_graph_type_option_id, paint_graph_type_thumbnail};
pub(super) use helpers::{LengthSpinnerSpec, render_length_spinner_pt};
pub use state::{GraphModalEguiState, GraphModalFrameReport, GraphTypeFamily, is_graph_modal_active};

/// Reset all transient graph-modal drafts, spinners, and preview caches on dialog close.
pub(super) fn reset_graph_modal_on_close(state: &mut GraphModalEguiState) {
    reset_all_graph_modal_transient_state(state);
}

fn evaluate_graph_modal_button(app: &UiApp, _state: &GraphModalEguiState, action: &str) -> (bool, Option<String>) {
    if let Some(eval) = crate::modal_predicates::evaluate_dialog_button_for_app(app, action)
        && !eval.enabled
    {
        return (false, eval.disabled_reason);
    }
    (true, None)
}

fn sync_transient_sheet_state(app: &UiApp, state: &mut GraphModalEguiState) {
    if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::PageLayoutComposer { .. }) {
        let cur_id = app.canvas_dialogs.page_layout.layout_sheet_id.as_ref().map(|s| s.as_str().to_owned());
        if state.page_layout_last_sheet_id != cur_id {
            state.page_callout_draft.clear();
            state.page_layout_last_sheet_id = cur_id;
        }
    } else {
        state.page_callout_draft.clear();
        state.page_layout_last_sheet_id = None;
    }
    if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ChangeGraphType { .. }) {
        let cur_id = app.canvas_dialogs.change_graph_type.graph_sheet_id.as_ref().map(|s| s.as_str().to_owned());
        if state.change_graph_type_last_sheet_id != cur_id {
            state.graph_type_family = GraphTypeFamily::Recommended;
            state.graph_type_show_all = false;
            state.graph_type_preview_cache = None;
            state.change_graph_type_last_sheet_id = cur_id;
        }
    } else {
        state.graph_type_family = GraphTypeFamily::Recommended;
        state.graph_type_show_all = false;
        state.graph_type_preview_cache = None;
        state.change_graph_type_last_sheet_id = None;
    }
}

fn handle_post_modal_keys(
    ctx: &Context,
    gctx: &mut GraphModalCtx<'_>,
    state: &mut GraphModalEguiState,
    spinner_editing_before: bool,
    wants_kb_before: bool,
) {
    if !spinner_editing_before && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        reset_graph_modal_on_close(state);
        gctx.intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        return;
    }

    if !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && evaluate_graph_modal_button(gctx.app, state, "ok").0
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
    {
        gctx.intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }
}

/// Render the active graph or page-layout configuration modal when active.
pub fn render_graph_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut GraphModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> GraphModalFrameReport {
    sync_transient_sheet_state(app, state);
    let locale = normalize_locale(&app.locale);
    let (widget_id, title, preferred_w) = match &app.canvas_dialogs.active_dialog {
        ActiveDialog::ChangeGraphType { .. } => ("dialog.change_graph_type", tr(locale, "cmd.graph.setKind"), 760.0_f32),
        ActiveDialog::PairwiseComparisons { .. } => ("dialog.pairwise_comparisons", tr(locale, "inspector.pairwise_comparisons"), 600.0_f32),
        ActiveDialog::BubblePlotInspector { .. } => ("dialog.bubble_plot", tr(locale, "w6.view.modal.bubble_plot_channels"), 580.0_f32),
        ActiveDialog::ApplyStyleFrom { .. } => ("dialog.apply_style_from", tr(locale, "btn.apply_style_from"), 520.0_f32),
        ActiveDialog::FormatSelectedPoints { .. } => ("dialog.format_selected_points", tr(locale, "cmd.graph.formatSelectedPoints"), 540.0_f32),
        ActiveDialog::InsertModelEquation { .. } => ("dialog.insert_model_equation", tr(locale, "w6.view.modal.insert_model_equation"), 540.0_f32),
        ActiveDialog::PageLayoutComposer { .. } => ("dialog.page_layout_composer", tr(locale, "w6.view.modal.page_layout_composer"), 620.0_f32),
        ActiveDialog::CreateGraph { .. } => ("dialog.create_graph", tr(locale, "cmd.ui.graph.create.open"), 520.0_f32),
        ActiveDialog::EqualizeScaling { .. } => ("dialog.equalize_scaling", tr(locale, "cmd.ui.layout.equalizeScaling.open"), 500.0_f32),
        ActiveDialog::FormatEmbeddedTable { .. } => ("dialog.format_embedded_table", tr(locale, "cmd.ui.embeddedTable.format.open"), 520.0_f32),
        ActiveDialog::FormatImage { .. } => ("dialog.format_image", tr(locale, "cmd.ui.image.format.open"), 540.0_f32),
        _ => return GraphModalFrameReport::default(),
    };

    let screen = ctx.content_rect();
    let max_w = (screen.width() - 28.0).clamp_or_lo(260.0, 920.0);
    let max_h = (screen.height() - 28.0).clamp_or_lo(220.0, 660.0);
    let inner_w = max_w.min(preferred_w).max(260.0);
    let body_w = (inner_w - 28.0).max(200.0);

    let spinner_editing_before = state.any_spinner_editing();
    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let modal_resp = egui::Modal::new(egui::Id::unique(("egui_shell_graph_modal", widget_id))).backdrop_color(tokens.scrim).show(ctx, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.set_max_height(max_h);
        super::ui_kit::apply_platform_scroll_style(ui, tokens);

        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(inner_w);
            ui.label(egui::RichText::new(title).font(crate::egui_shell::fonts::title_font_id(ui.ctx(), tokens)).color(tokens.text_strong));
        });
        ui.add_space(4.0);

        let mut gctx = GraphModalCtx { app, tokens, locale, meta, intents, body_w };
        let footer_h = if inner_w < 460.0 { 68.0 } else { 42.0 };
        let body_h = (max_h - 46.0 - footer_h).max(110.0);

        egui::ScrollArea::vertical()
            .id_salt(("graph_modal.scroll", widget_id))
            .max_height(body_h)
            .auto_shrink([false, true])
            .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                ui.set_width(body_w);
                ui.set_max_width(body_w);
                render_dialog_scroll_body(ui, state, &mut gctx);
            });

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);
        render_dialog_footer(ui, state, &mut gctx);
    });

    modal_resp.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Dialog, true, title));
    let capture = finalize_egui_modal_response(ctx, &modal_resp, ModalCaptureSpec { widget_id, title, z_dialog: ZLayer::ModalDialog }, meta);
    if state.page_callout_draft.is_empty() && super::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, &modal_resp, intents) {
        reset_graph_modal_on_close(state);
    }
    let mut gctx = GraphModalCtx { app, tokens, locale, meta, intents, body_w };
    handle_post_modal_keys(ctx, &mut gctx, state, spinner_editing_before, wants_kb_before);
    GraphModalFrameReport {
        modal_open: true,
        dialog_rect_pt: capture.dialog_rect_pt,
        outside_click_captured: capture.outside_click_captured,
        outside_wheel_captured: capture.outside_wheel_captured,
    }
}

fn render_dialog_scroll_body(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>) {
    match &gctx.app.canvas_dialogs.active_dialog {
        ActiveDialog::ChangeGraphType { .. } => render_change_graph_type_body(ui, state, gctx),
        ActiveDialog::PairwiseComparisons { .. } => render_pairwise_body(ui, state, gctx),
        ActiveDialog::BubblePlotInspector { .. } => render_bubble_plot_body(ui, state, gctx),
        ActiveDialog::ApplyStyleFrom { .. } => render_apply_style_body(ui, gctx),
        ActiveDialog::FormatSelectedPoints { .. } => render_format_selected_points_body(ui, state, gctx),
        ActiveDialog::InsertModelEquation { .. } => render_insert_equation_body(ui, state, gctx),
        ActiveDialog::PageLayoutComposer { .. } => render_page_layout_body(ui, state, gctx),
        ActiveDialog::CreateGraph { .. } => render_create_graph_body(ui, gctx),
        ActiveDialog::EqualizeScaling { .. } => render_equalize_scaling_body(ui, gctx),
        ActiveDialog::FormatEmbeddedTable { .. } => render_format_embedded_table_body(ui, gctx),
        ActiveDialog::FormatImage { .. } => render_format_image_body(ui, gctx),
        _ => {}
    }
}

fn render_dialog_footer(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>) {
    let active = &gctx.app.canvas_dialogs.active_dialog;
    let supports_apply = matches!(
        active,
        ActiveDialog::ChangeGraphType { .. }
            | ActiveDialog::PairwiseComparisons { .. }
            | ActiveDialog::FormatEmbeddedTable { .. }
            | ActiveDialog::FormatImage { .. }
    );
    let ok_lbl = tr(gctx.locale, "btn.ok");
    let (ok_enabled, ok_reason) = evaluate_graph_modal_button(gctx.app, state, "ok");
    let cancel_lbl = tr(gctx.locale, "btn.cancel");

    ui.allocate_ui_with_layout(
        egui::vec2(gctx.body_w, gctx.tokens.metrics.min_hit_target_pt),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let (ok_resp, ok_clicked) = super::ui_kit::primary_button(
                ui,
                gctx.tokens,
                Some(gctx.meta),
                super::ui_kit::ButtonSpec {
                    widget_id: "modal.ok",
                    enabled: ok_enabled,
                    disabled_reason: ok_reason.as_deref(),
                    z_layer: ZLayer::ModalDialog,
                    ..super::ui_kit::ButtonSpec::new(ok_lbl)
                },
            );
            let _ = ok_resp;
            if ok_clicked && ok_enabled {
                gctx.intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
            }

            if supports_apply {
                let apply_lbl = tr(gctx.locale, "btn.apply");
                let (apply_enabled, apply_reason) = evaluate_graph_modal_button(gctx.app, state, "apply");
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: "modal.apply",
                        label: apply_lbl,
                        command_id: None,
                        selected: false,
                        enabled: apply_enabled,
                        disabled_reason: apply_reason.as_deref(),
                    },
                    gctx.tokens,
                )
                .clicked()
                    && apply_enabled
                {
                    gctx.intents.push(UiIntent::DialogButtonAction { action: String::from("apply") });
                }
            }

            if record_button(
                ui,
                gctx.meta,
                ButtonEntry { widget_id: "modal.cancel", label: cancel_lbl, command_id: None, selected: false, enabled: true, disabled_reason: None },
                gctx.tokens,
            )
            .clicked()
            {
                reset_graph_modal_on_close(state);
                gctx.intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
            }
        },
    );
}

#[cfg(test)]
mod tests;

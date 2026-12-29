//! Graph & page-layout configuration modals in `egui 0.37` (`R15.4`, `gui-layout-spec.md`
//! §8.11B–D): `Change Graph Type`, `Pairwise Comparisons`, `Bubble Plot Channels`,
//! `Apply Style From`, `Format Selected Points`, `Insert Model Equation`, `Page Layout Composer`,
//! `Create New Graph`, `Equalize Scaling`, `Format Embedded Table`, and `Format Image`.

use curvebook_math::SafeClamp;
mod apply_pipeline;
mod apply_style;
mod bubble_plot;
mod canvas_modals;
mod change_graph_type;
pub(crate) mod donor_picker;
mod helpers;
mod insert_equation;
mod page_layout;
mod pairwise;
mod selected_points;
mod state;

use egui::{Context, Ui, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;

use super::inspect_bridge::ModalCaptureReport;
use super::ui_kit::{ModalFrameCtx, ModalScrollMode, ModalShellSpec, show_modal_shell};
use super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

use apply_pipeline::render_apply_pipeline_body;
use apply_style::render_apply_style_body;
use bubble_plot::render_bubble_plot_body;
use canvas_modals::{render_create_graph_body, render_equalize_scaling_body, render_format_embedded_table_body, render_format_image_body};
use change_graph_type::render_change_graph_type_body;
use helpers::{ButtonEntry, GraphModalCtx, record_footer_button, reset_all_graph_modal_transient_state};
use insert_equation::render_insert_equation_body;
use page_layout::render_page_layout_body;
use pairwise::render_pairwise_body;
use selected_points::render_format_selected_points_body;

pub(super) use change_graph_type::{active_graph_type_option_id, paint_graph_type_thumbnail};
pub(super) use helpers::{LengthSpinnerSpec, render_length_spinner_pt};
pub use state::{GraphModalEguiState, GraphTypeFamily, is_graph_modal_active};

/// Reset all transient graph-modal drafts, spinners, and preview caches on dialog close.
pub(crate) fn reset_graph_modal_on_close(state: &mut GraphModalEguiState) {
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
    let open_seq = match &app.canvas_dialogs.active_dialog {
        ActiveDialog::PairwiseComparisons { .. } => app.canvas_dialogs.pairwise.open_session_seq,
        ActiveDialog::BubblePlotInspector { .. } => app.canvas_dialogs.bubble_plot.open_session_seq,
        ActiveDialog::FormatSelectedPoints { .. } => app.canvas_dialogs.format_points.open_session_seq,
        ActiveDialog::InsertModelEquation { .. } => app.canvas_dialogs.insert_model_equation.open_session_seq,
        ActiveDialog::EqualizeScaling { .. } => app.canvas_dialogs.equalize_scaling.open_session_seq,
        ActiveDialog::FormatImage { .. } => app.canvas_dialogs.format_image.open_session_seq,
        ActiveDialog::FormatEmbeddedTable { .. } => app.canvas_dialogs.format_embedded_table.open_session_seq,
        _ => 0,
    };
    let modal_key = (app.canvas_dialogs.active_dialog.clone(), open_seq);
    if state.last_modal_session_key.as_ref() != Some(&modal_key) {
        state.reset_all_spinners();
        state.clear_bubble_toggle_memory();
        state.last_modal_session_key = Some(modal_key);
    }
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
    enter_guard: super::ui_kit::ModalEnterGuard,
) {
    if !spinner_editing_before && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::Escape) {
        reset_graph_modal_on_close(state);
        let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        gctx.intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        return;
    }

    if enter_guard.consume_submit_enter(ctx, evaluate_graph_modal_button(gctx.app, state, "ok").0) {
        let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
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
) -> ModalCaptureReport {
    sync_transient_sheet_state(app, state);
    let locale = normalize_locale(&app.locale);
    let (widget_id, title, preferred_w) = match &app.canvas_dialogs.active_dialog {
        ActiveDialog::ChangeGraphType { .. } => ("dialog.change_graph_type", tr(locale, "cmd.graph.setKind"), 760.0_f32),
        ActiveDialog::PairwiseComparisons { .. } => ("dialog.pairwise_comparisons", tr(locale, "inspector.pairwise_comparisons"), 600.0_f32),
        ActiveDialog::BubblePlotInspector { .. } => ("dialog.bubble_plot", tr(locale, "w6.view.modal.bubble_plot_channels"), 580.0_f32),
        ActiveDialog::ApplyStyleFrom { .. } => ("dialog.apply_style_from", tr(locale, "btn.apply_style_from"), 520.0_f32),
        ActiveDialog::ApplyPipeline { .. } => ("dialog.apply_pipeline", tr(locale, "cmd.ui.applyPipeline.open"), 540.0_f32),
        ActiveDialog::FormatSelectedPoints { .. } => ("dialog.format_selected_points", tr(locale, "cmd.graph.formatSelectedPoints"), 540.0_f32),
        ActiveDialog::InsertModelEquation { .. } => ("dialog.insert_model_equation", tr(locale, "w6.view.modal.insert_model_equation"), 540.0_f32),
        ActiveDialog::PageLayoutComposer { .. } => ("dialog.page_layout_composer", tr(locale, "w6.view.modal.page_layout_composer"), 620.0_f32),
        ActiveDialog::CreateGraph { .. } => ("dialog.create_graph", tr(locale, "cmd.ui.graph.create.open"), 520.0_f32),
        ActiveDialog::EqualizeScaling { .. } => ("dialog.equalize_scaling", tr(locale, "cmd.ui.layout.equalizeScaling.open"), 500.0_f32),
        ActiveDialog::FormatEmbeddedTable { .. } => ("dialog.format_embedded_table", tr(locale, "cmd.ui.embeddedTable.format.open"), 520.0_f32),
        ActiveDialog::FormatImage { .. } => ("dialog.format_image", tr(locale, "cmd.ui.image.format.open"), 540.0_f32),
        _ => return ModalCaptureReport::default(),
    };

    let screen = ctx.content_rect();
    let max_w = (screen.width() - 28.0).clamp_or_lo(260.0, 920.0);
    let max_h = (screen.height() - 28.0).clamp_or_lo(220.0, 660.0);
    let inner_w = max_w.min(preferred_w).max(260.0);
    let body_w = (inner_w - 28.0).max(200.0);

    let spinner_editing_before = state.any_spinner_editing();
    let enter_guard = super::ui_kit::ModalEnterGuard::capture(ctx);
    let footer_h = if inner_w < 460.0 { 68.0 } else { 42.0 };
    let body_h = (max_h - 46.0 - footer_h).max(110.0);

    let mut spec = ModalShellSpec::new(egui::Id::unique(("egui_shell_graph_modal", widget_id)), widget_id, title);
    spec.scroll_id_salt = Some(egui::Id::unique(("graph_modal.scroll", widget_id)));
    spec.min_size = Vec2::new(inner_w, 0.0);
    spec.max_size = Vec2::new(inner_w, max_h);
    spec.scroll_mode = ModalScrollMode::Vertical { drag_scroll: true, gutter_pt: (inner_w - body_w).max(0.0), always_visible: false };
    spec.scroll_max_height = Some(body_h);
    spec.constrain_to_screen = true;

    let mut shared = (state, intents);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut shared,
        |_, _, _| {},
        |ui, _w, _h, meta, (state, intents)| {
            let mut gctx = GraphModalCtx { app, tokens, locale, meta, intents, body_w };
            render_dialog_scroll_body(ui, state, &mut gctx);
        },
        |ui, meta, (state, intents)| {
            ui.add_space(tokens.metrics.space_xs);
            super::widgets::divider(ui);
            ui.add_space(tokens.metrics.space_xs);
            let mut gctx = GraphModalCtx { app, tokens, locale, meta, intents, body_w };
            render_dialog_footer(ui, state, &mut gctx);
        },
    );

    let (state, intents) = shared;
    if state.page_callout_draft.is_empty() && super::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents) {
        reset_graph_modal_on_close(state);
        let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
    }
    let mut gctx = GraphModalCtx { app, tokens, locale, meta, intents, body_w };
    handle_post_modal_keys(ctx, &mut gctx, state, spinner_editing_before, enter_guard);
    out.capture
}

fn render_dialog_scroll_body(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>) {
    match &gctx.app.canvas_dialogs.active_dialog {
        ActiveDialog::ChangeGraphType { .. } => render_change_graph_type_body(ui, state, gctx),
        ActiveDialog::PairwiseComparisons { .. } => render_pairwise_body(ui, state, gctx),
        ActiveDialog::BubblePlotInspector { .. } => render_bubble_plot_body(ui, state, gctx),
        ActiveDialog::ApplyStyleFrom { .. } => render_apply_style_body(ui, gctx),
        ActiveDialog::ApplyPipeline { .. } => render_apply_pipeline_body(ui, gctx),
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
                let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(ui.ctx());
                gctx.intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
            }

            if supports_apply {
                let apply_lbl = tr(gctx.locale, "btn.apply");
                let (apply_enabled, apply_reason) = evaluate_graph_modal_button(gctx.app, state, "apply");
                if record_footer_button(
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

            if record_footer_button(
                ui,
                gctx.meta,
                ButtonEntry { widget_id: "modal.cancel", label: cancel_lbl, command_id: None, selected: false, enabled: true, disabled_reason: None },
                gctx.tokens,
            )
            .clicked()
            {
                reset_graph_modal_on_close(state);
                let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(ui.ctx());
                gctx.intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
            }
        },
    );
}

#[cfg(test)]
mod tests;

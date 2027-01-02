//! 3-branch `Hook Constant` browser modal (§8.9).

use curvebook_doc::HookSource;
use egui::{Context, Id, Key, Modifiers, Stroke, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, AvailableHookOption};
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::stat_anova_modal::{ClippedTextSpec, render_clipped_text};
use super::super::stats_modals::{AnalysisModalHost, ModalActionButtonSpec, render_modal_action_button, show_analysis_modal};
use super::super::ui_kit::ModalShellSpec;
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::FitModalEguiState;

fn render_hook_branch(
    form: &mut FormCtx<'_>,
    widget_id: &str,
    heading: &str,
    expanded: &mut bool,
    opts: &[(usize, &AvailableHookOption)],
    selected_index: Option<usize>,
    intents: &mut PendingUiIntents,
) {
    let en = ControlEnablement::enabled();
    let label = format!("{heading} ({})", opts.len());
    if form.modal_disclosure_with_tooltip(widget_id, &label, *expanded, 0, heading) {
        *expanded = !*expanded;
    }
    if *expanded {
        if opts.is_empty() {
            form.ui.label(egui::RichText::new("No matching constants in this section.").small().color(form.tokens.text_muted));
        }
        for &(idx, opt) in opts {
            if form.modal_radio(&format!("hook.item.{idx}"), &format!("{} = {}", opt.label, opt.preview_value), selected_index == Some(idx), &en) {
                intents.push(UiIntent::SelectHookConstant { index: Some(idx) });
            }
        }
    }
}

/// Render the 3-branch `Hook Constant` browser modal when `ActiveDialog::ConstantHookPicker` is active.
pub fn render_hook_constant_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut FitModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let ActiveDialog::ConstantHookPicker { .. } = &app.canvas_dialogs.active_dialog else {
        ctx.data_mut(|d| d.remove::<bool>(Id::unique("hook_modal.init_branches")));
        return ModalCaptureReport::default();
    };
    let hp = &app.canvas_dialogs.hook_picker;
    let init_key = Id::unique("hook_modal.init_branches");
    if !ctx.data(|d| d.get_temp::<bool>(init_key)).unwrap_or(false) {
        ctx.data_mut(|d| d.insert_temp(init_key, true));
        state.expand_info_branch = true;
        state.expand_analysis_branch = true;
        state.expand_document_branch = true;
        state.hook_search_draft = hp.search_query.clone();
    }

    let locale = normalize_locale(&app.locale);
    let target_desc =
        hp.target_parameter_name.as_deref().map_or_else(|| String::from("Link constant to target"), |p| format!("Binding parameter {p}"));
    let link_en = hp
        .selected_option()
        .map(|_| ControlEnablement::enabled())
        .unwrap_or_else(|| ControlEnablement::disabled("Select a constant from one of the three branches."));
    let wants_kb_before = ctx.egui_wants_keyboard_input();

    let capture = show_analysis_modal(
        AnalysisModalHost { ctx, app, tokens, meta, intents, state },
        ModalShellSpec::analysis_dialog(ctx, "dialog.constant_hook_picker", tr(locale, "w6.view.modal.hook_constant"), 640.0, 520.0)
            .with_auto_height()
            .with_banner(Some(&target_desc), "hook.target_banner")
            .with_footer_reserve(40.0),
        |ui, state, meta, intents| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            form.ui.add_space(4.0);
            form.horizontal(|row| {
                let hook_search_id = Id::unique("hook.search_input");
                if !row.ui.ctx().memory(|m| m.has_focus(hook_search_id)) && state.hook_search_draft != hp.search_query {
                    state.hook_search_draft = hp.search_query.clone();
                }
                let s_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
                    ui.add_sized(
                        Vec2::new((ui.available_width() - 64.0).max(120.0), row.tokens.metrics.min_hit_target_pt),
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut state.hook_search_draft)
                            .id(hook_search_id)
                            .hint_text("Search Info Constants, Fit Parameters, Result Summaries"),
                    )
                });
                row.record_response(
                    &s_resp,
                    crate::egui_shell::FrameInspectEntryInput::new("hook.search_input", "textbox", "Search Hooks")
                        .value(Some(serde_json::json!(state.hook_search_draft))),
                );
                if s_resp.changed() {
                    intents.push(UiIntent::SetHookPickerSearch { query: state.hook_search_draft.clone() });
                }
                if row.modal_seg_btn("hook.search_clear", "Clear", false, &ControlEnablement::enabled()) {
                    state.hook_search_draft.clear();
                    intents.push(UiIntent::ClearHookPickerSearch);
                }
            });
        },
        |ui, state, _w, _h, meta, intents| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            let filtered = hp.filtered_options();
            let mut info_opts = Vec::new();
            let mut analysis_opts = Vec::new();
            let mut doc_opts = Vec::new();
            for opt in filtered {
                if let Some(raw_idx) = hp.options.iter().position(|o| o == opt) {
                    match &opt.source {
                        HookSource::InfoConstant { .. } => info_opts.push((raw_idx, opt)),
                        HookSource::ResultScalar { .. } => analysis_opts.push((raw_idx, opt)),
                        HookSource::ColumnTitleValue { .. } | HookSource::FileConstant(_) => doc_opts.push((raw_idx, opt)),
                    }
                }
            }

            render_hook_branch(
                &mut form,
                "hook.branch.info",
                "Info Constants",
                &mut state.expand_info_branch,
                &info_opts,
                hp.selected_index,
                intents,
            );
            form.ui.add_space(4.0);
            render_hook_branch(
                &mut form,
                "hook.branch.analysis",
                "Fit Parameters & Analysis Results",
                &mut state.expand_analysis_branch,
                &analysis_opts,
                hp.selected_index,
                intents,
            );
            form.ui.add_space(4.0);
            render_hook_branch(
                &mut form,
                "hook.branch.document",
                "Result Summaries & Column Titles",
                &mut state.expand_document_branch,
                &doc_opts,
                hp.selected_index,
                intents,
            );

            if let Some(sel) = hp.selected_option() {
                form.ui.add_space(8.0);
                egui::Frame::NONE
                    .fill(tokens.surface_recessed)
                    .stroke(Stroke::new(1.0, tokens.divider))
                    .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
                    .inner_margin(Vec2::new(tokens.metrics.space_md, tokens.metrics.space_xs))
                    .show(form.ui, |ui| {
                        render_clipped_text(
                            ui,
                            form.meta,
                            ClippedTextSpec {
                                widget_id: "hook.preview",
                                role: "status",
                                text: &format!("Selected: {}  →  {}", sel.label, sel.preview_value),
                                font_size: tokens.metrics.font_ui_small_pt,
                                color: tokens.text_muted,
                                z_layer: ZLayer::ModalDialog,
                                tooltip: None,
                                record_meta: true,
                            },
                        );
                    });
            }
        },
        |ui, _state, meta, intents| {
            ui.horizontal(|ui| {
                if render_modal_action_button(
                    ui,
                    tokens,
                    meta,
                    ModalActionButtonSpec {
                        widget_id: "hook.unlink",
                        label: "Unlink",
                        primary: false,
                        selected: false,
                        enablement: &ControlEnablement::enabled(),
                    },
                ) {
                    intents.push(UiIntent::UnlinkHookConstant);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if render_modal_action_button(
                        ui,
                        tokens,
                        meta,
                        ModalActionButtonSpec { widget_id: "modal.ok", label: "Link Constant", primary: true, selected: false, enablement: &link_en },
                    ) {
                        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                    }
                    if render_modal_action_button(
                        ui,
                        tokens,
                        meta,
                        ModalActionButtonSpec {
                            widget_id: "modal.cancel",
                            label: tr(locale, "btn.cancel"),
                            primary: false,
                            selected: false,
                            enablement: &ControlEnablement::enabled(),
                        },
                    ) {
                        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ui.ctx());
                        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                    }
                });
            });
        },
    );

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && link_en.enabled
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
    {
        intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    }

    capture
}

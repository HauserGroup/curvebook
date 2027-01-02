//! Top-level `egui_shell` workspace/modal frame rendering, global shortcuts, and AccessKit verification (`R15.1`–`R15.5`).

use curvebook_engine::cmd;
use egui::{Key, Modifiers};
use serde_json::json;

use super::input::{ALPHA_KEYS, DIGIT_KEYS, FUNCTION_KEYS, PUNCT_KEYS};
use super::{HybridCoexistenceArbiter, HybridCoexistenceDecision, HybridModalSurface, ShellAboutFrameReport};
use crate::UiApp;
use crate::control_io::host_routing::contextual_command_params;
use crate::dialogs_canvas::ActiveDialog;
#[cfg(any(test, feature = "test-support"))]
use crate::egui_shell::FrameInspectEntryInput;
use crate::egui_shell::app_modals::{render_app_modal, render_decimal_format_popover};
use crate::egui_shell::center_stage::{CenterStageContext, render_center_stage};
use crate::egui_shell::command_palette::render_command_palette;
use crate::egui_shell::fit_modal::{render_fit_modal, render_hook_constant_modal};
use crate::egui_shell::graph_modals::render_graph_modal;
use crate::egui_shell::import_wizard::render_import_or_convert_modal;
use crate::egui_shell::leading_dock::{LeadingDockContext, render_leading_dock};
use crate::egui_shell::manage_vars_modal::render_manage_vars_modal;
use crate::egui_shell::power_studio::render_power_studio_modal;
use crate::egui_shell::stat_anova_modal::render_one_way_anova_modal;
use crate::egui_shell::stats_modals::{
    render_analyze_sheet_modal, render_change_data_analyzed_modal, render_dialogs_r9_modal, render_duplicate_analysis_modal, render_stat_params_modal,
};
use crate::egui_shell::status_footer::{StatusFooterContext, render_status_footer};
use crate::egui_shell::top_chrome::{TopChromeContext, TopChromeLiveViews, render_top_chrome};
use crate::egui_shell::trailing_studio::{TrailingStudioContext, render_trailing_studio_with_cache};
use crate::egui_shell::transform_modals::{render_exclude_with_reason_modal, render_transform_modal};
use crate::egui_shell::{EguiShellViewState, FrameInspectMeta, PendingUiIntents, ShellLayoutInput, Tokens, UiIntent};
#[cfg(any(test, feature = "test-support"))]
use crate::inspect::ZLayer;
use crate::interaction::KeyModifiers;
use crate::menus::{UI_COMMANDS, is_desktop_host_routed_command};
#[cfg(any(test, feature = "test-support"))]
use crate::tr;
use crate::workspace_nav::ActiveWorkspacePane;

/// Render a minimal `egui_shell` workspace + `About` modal view (`R15.1` b4/b5) using canonical
/// [`Tokens`], non-overlapping solid scrollbars, `100%` `ZLayer::ModalBackdrop` outside input
/// capture, [`FrameInspectMeta`], and [`PendingUiIntents`].
#[cfg(any(test, feature = "test-support"))]
pub fn render_minimal_shell_and_about(
    ui: &mut egui::Ui,
    app: &UiApp,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ShellAboutFrameReport {
    let ctx = ui.ctx().clone();
    ctx.enable_accesskit();
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    tokens.apply_to_ctx(&ctx);
    // Synchronize the active pass's `Ui` style immediately so pass-0 widgets do not inherit stale context visuals.
    tokens.apply_to_ui(ui);
    meta.begin_pass(&ctx);
    meta.locale = Some(app.locale.clone());

    let mut report = ShellAboutFrameReport::default();
    let modal_open = app.canvas_dialogs.active_dialog != ActiveDialog::None;

    render_top_about_only_bar(ui, app, modal_open, meta, intents);

    egui::CentralPanel::default().show(ui, |ui| {
        let panel_rect = ui.available_rect_before_wrap();
        report.regions.canvas_rect_pt = Some(panel_rect);
        crate::egui_shell::ui_kit::apply_platform_scroll_style(ui, &tokens);

        let scroll_out = egui::ScrollArea::vertical()
            .id_salt("egui_shell_workspace_scroll")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                ui.set_min_width((ui.available_width() - 24.0).max(80.0));
                for idx in 0..40 {
                    let row_title = if idx == 0 { "CurveBook Workspace Shell" } else { "Sheet Overview Entry" };
                    let row_label = format!("{row_title} #{idx}");
                    let row_resp = ui.add_enabled(
                        !modal_open,
                        crate::egui_shell::ui_kit::egui_button(ui, &row_label, crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
                    );
                    let wid = format!("toolbar.shell.row_{idx}");
                    meta.record_response(
                        ui,
                        &row_resp,
                        FrameInspectEntryInput {
                            widget_id: &wid,
                            role: "button",
                            label: &row_label,
                            command_id: None,
                            value: None,
                            enabled: !modal_open,
                            disabled_reason: modal_open.then_some("modal dialog is active"),
                            z_layer: ZLayer::Workspace,
                            ellipsized: false,
                            full_label: None,
                        },
                    );
                }
            });
        let bar_w = ui.spacing().scroll.bar_width.max(tokens.metrics.scroll_bar_hover_thickness);
        if scroll_out.inner_rect.is_positive() {
            report.scrollbar_rect_pt =
                Some(egui::Rect::from_min_max(egui::pos2((panel_rect.right() - bar_w).max(panel_rect.left()), panel_rect.top()), panel_rect.max));
        }
    });

    if app.canvas_dialogs.active_dialog == ActiveDialog::About {
        render_about_modal(&ctx, app, &tokens, meta, intents, &mut report);
    }

    report
}

/// Top-level `egui_shell` workspace/dialog frame entry point routed by headless `UiApp` inspection
/// & software screenshots (`lib.rs`).
pub fn render_egui_shell_frame(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ShellAboutFrameReport {
    render_egui_shell_frame_with_host(ui, app, views, meta, intents, false)
}

fn sync_scrub_owner_scope(
    ctx: &egui::Context,
    app: &UiApp,
    views: &EguiShellViewState,
    decision: &HybridCoexistenceDecision,
    host_close_dialog_open: bool,
) {
    let modal_surface_key = (std::mem::discriminant(&decision.modal_surface), app.canvas_dialogs.active_dialog.clone());
    let modal_scope_gen = ctx.data_mut(|d| {
        let key_id = egui::Id::unique("cb_scrub_modal_surface_key");
        let gen_id = egui::Id::unique("cb_scrub_modal_scope_gen");
        let prev = d.get_temp::<(std::mem::Discriminant<HybridModalSurface>, ActiveDialog)>(key_id);
        let mut generation = d.get_temp::<u64>(gen_id).unwrap_or(0);
        if prev.as_ref() != Some(&modal_surface_key) {
            generation = generation.wrapping_add(1);
            d.insert_temp(key_id, modal_surface_key);
            d.insert_temp(gen_id, generation);
        }
        generation
    });
    let dialog_open_seq: (u64, u64, u64) = if views.app_modals.preferences_open || app.egui_views.app_modals.preferences_open {
        (views.app_modals.preferences.open_session_seq, app.egui_views.app_modals.preferences.open_session_seq, 0)
    } else {
        match &app.canvas_dialogs.active_dialog {
            ActiveDialog::EditAnalysisParameters { .. } => (app.canvas_dialogs.edit_params.open_session_seq, 0, 0),
            ActiveDialog::PowerAndSampleSize => (app.canvas_dialogs.power_wizard.standalone_open_seq(), 0, 0),
            ActiveDialog::Print { .. } => (app.canvas_dialogs.print.open_session_seq, 0, 0),
            ActiveDialog::ExportFigure { .. } => {
                (app.canvas_dialogs.export_figure_open_seq, views.app_modals.export_session_seq, app.egui_views.app_modals.export_session_seq)
            }
            ActiveDialog::EqualizeScaling { .. } => (app.canvas_dialogs.equalize_scaling.open_session_seq, 0, 0),
            ActiveDialog::PairwiseComparisons { .. } => (app.canvas_dialogs.pairwise.open_session_seq, 0, 0),
            ActiveDialog::BubblePlotInspector { .. } => (app.canvas_dialogs.bubble_plot.open_session_seq, 0, 0),
            ActiveDialog::FormatSelectedPoints { .. } => (app.canvas_dialogs.format_points.open_session_seq, 0, 0),
            ActiveDialog::InsertModelEquation { .. } => (app.canvas_dialogs.insert_model_equation.open_session_seq, 0, 0),
            ActiveDialog::FormatImage { .. } => (app.canvas_dialogs.format_image.open_session_seq, 0, 0),
            ActiveDialog::FormatEmbeddedTable { .. } => (app.canvas_dialogs.format_embedded_table.open_session_seq, 0, 0),
            _ => (0, 0, 0),
        }
    };
    crate::egui_shell::unit_spinners::set_scrub_owner_scope(
        ctx,
        (
            app.document().active_sheet_id.as_ref().map(curvebook_doc::SheetId::as_str),
            app.active_modal_kind_with_views(views, host_close_dialog_open).map(|kind| format!("{kind:?}")),
            views.canvas_view.selected_panel_index,
            views.canvas_view.selected_graph_annotation,
            modal_scope_gen,
            dialog_open_seq,
        ),
    );
}

fn reset_inactive_modal_views(app: &UiApp, views: &mut EguiShellViewState, decision: &HybridCoexistenceDecision) {
    if !matches!(decision.modal_surface, HybridModalSurface::EguiStatParams) {
        views.stats_modals.open_session_sheet_id = None;
        views.stats_modals.numeric_field_errors.clear();
    }
    if !matches!(decision.modal_surface, HybridModalSurface::EguiFitModal) {
        views.fit_modal.open_session_sheet_id = None;
    }
    if !matches!(decision.modal_surface, HybridModalSurface::EguiPowerStudio)
        && (views.power_studio.last_edit_result_sheet_id.is_some()
            || views.power_studio.last_effect_context.is_some()
            || views.power_studio.narrative_copied
            || views.power_studio.hover_n.is_some()
            || !views.power_studio.retrodesign_errors.is_empty()
            || !views.power_studio.effect_input_errors.is_empty()
            || views.power_studio.alpha_spinner.editing
            || views.power_studio.power_spinner.editing)
    {
        crate::egui_shell::power_studio::reset_results_transient_state(&mut views.power_studio);
    }
    if !matches!(decision.modal_surface, HybridModalSurface::EguiGraphModal) {
        crate::egui_shell::graph_modals::reset_graph_modal_on_close(&mut views.graph_modals);
    }
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::Print { .. }) {
        views.app_modals.reset_print_spinners();
    }
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExportFigure { .. }) {
        views.app_modals.reset_export_figure();
    }
    if !matches!(decision.modal_surface, HybridModalSurface::None) {
        views.app_modals.insert_col_rows_popover = None;
    }
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ImportReshape) {
        views.import_wizard.reshape_initialized_for_open = false;
        views.import_wizard.reshape_last_frame = None;
    }
}

/// Full native `egui` workspace/dialog frame entry point supporting optional host close modal
/// arbitration from `CurveBookNativeApp` (`R15.5`).
pub fn render_egui_shell_frame_with_host(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    host_close_dialog_open: bool,
) -> ShellAboutFrameReport {
    let ctx = ui.ctx().clone();
    // Interactive desktop frames without live control or pending inspect requests opt out of
    // unconditional AccessKit tree building (`CB-1215`), letting `egui-winit` activate AccessKit
    // on demand when a platform assistive technology connects.
    let accesskit_gated = ctx.data(|d| d.get_temp::<bool>(egui::Id::NULL.with("cb.interactive_accesskit_gated"))).unwrap_or(false);
    if !accesskit_gated {
        ctx.enable_accesskit();
    }
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    tokens.apply_to_ctx(&ctx);
    // Synchronize the active pass's `Ui` style immediately so pass-0 widgets do not inherit stale context visuals.
    tokens.apply_to_ui(ui);
    // Always sync viewport/scale/pass metadata (`meta.viewport_rect` is read by production
    // clipping and hit-testing even when AccessKit / retained inspection entries are gated).
    meta.begin_pass(&ctx);
    if !accesskit_gated {
        meta.locale = Some(app.locale.clone());
    }

    let decision = HybridCoexistenceArbiter::evaluate_with_views(app, views, host_close_dialog_open);
    sync_scrub_owner_scope(&ctx, app, views, &decision, host_close_dialog_open);
    let mut report = ShellAboutFrameReport { decision: Some(decision), ..ShellAboutFrameReport::default() };

    views.sync_history_with_document(app.document());
    handle_shell_global_shortcuts(&ctx, app, views, &decision, intents);

    let content_rect = ctx.content_rect();
    let layout = tokens.metrics.solve_split_shell_layout_with_compact(
        ShellLayoutInput {
            viewport_w_pt: content_rect.width(),
            viewport_h_pt: content_rect.height(),
            empty_workspace: app.document().total_sheet_count() == 0,
            navigator_open: app.nav.navigator_open,
            inspector_open: app.nav.inspector_open,
            family_open: app.family_open,
            leading_user_collapsed: views.leading_collapsed_rail,
            trailing_user_collapsed: views.trailing_collapsed_rail,
            leading_width_override_pt: views.leading_width_pt,
            trailing_width_override_pt: views.trailing_width_pt,
            host_draws_menu_bar: app.host_draws_menu_bar,
            is_rtl: crate::i18n::is_rtl_locale(&app.locale),
        },
        app.split.enabled,
        app.compact_toolbar,
    );
    views.last_shell_layout = Some(layout);

    let enabled = !decision.modal_backdrop_active;
    let project_title = app
        .session()
        .file_path()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or_else(|| crate::i18n::tr(&app.locale, "w6.view.shell.filter_project"));
    let has_pending_edit = views.has_pending_edit(app.document());
    let had_pending_grid_edit = views.column_grid.inline_edit.is_some() || views.center_stage.secondary_column_grid.inline_edit.is_some();
    let live_top_chrome = TopChromeLiveViews::from_app_and_views(app, views);
    let (is_fullscreen, is_maximized) = ctx.input(|i| {
        let vp = i.viewport();
        (vp.fullscreen == Some(true), vp.maximized == Some(true))
    });
    let mut deferred_pre_stage_intents = PendingUiIntents::new();
    let top_rep = render_top_chrome(
        ui,
        app,
        &mut views.top_chrome,
        TopChromeContext {
            tokens: &tokens,
            decision: &decision,
            layout,
            launcher_open: views.launcher_open,
            host_draws_menu_bar: app.host_draws_menu_bar,
            is_fullscreen,
            is_maximized,
            project_title,
            dirty: app.session().is_dirty(),
            has_pending_edit,
            layout_dpi: views.trailing_studio.layout.dpi,
            search_recents: &views.search_recents,
            live: live_top_chrome,
        },
        meta,
        if had_pending_grid_edit { &mut deferred_pre_stage_intents } else { intents },
    );
    report.tier1_rect_pt = top_rep.tier1_rect_pt;
    report.tier2_rect_pt = top_rep.tier2_rect_pt;
    report.menu_popup_open = top_rep.menu_popup_open;

    let history_can_back = views.can_go_back();
    let history_can_forward = views.can_go_forward();
    let focused_secondary = views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
    let focused_sheet_id = app.split.focused_pane_sheet(app.document(), focused_secondary);
    let hover_readout = if app.split.enabled && focused_secondary {
        views.center_stage.secondary_canvas_view.hover_readout.clone()
    } else {
        views.canvas_view.hover_readout.clone()
    };
    let foot_rep = render_status_footer(
        ui,
        app,
        views,
        StatusFooterContext {
            tokens: &tokens,
            layout,
            history_can_back,
            history_can_forward,
            focused_sheet_id: focused_sheet_id.as_ref(),
            hover_readout: hover_readout.as_ref(),
            enabled,
        },
        meta,
        if had_pending_grid_edit { &mut deferred_pre_stage_intents } else { intents },
    );
    report.footer_rect_pt = foot_rep.footer_rect_pt;

    let lead_rep = render_leading_dock(
        ui,
        app,
        &mut views.leading_dock,
        LeadingDockContext {
            tokens: &tokens,
            layout,
            enabled,
            focused: app.nav.active_pane == ActiveWorkspacePane::Navigator,
            family_focused: app.nav.active_pane == ActiveWorkspacePane::FamilyStrip,
        },
        meta,
        if had_pending_grid_edit { &mut deferred_pre_stage_intents } else { intents },
    );
    report.leading_dock_rect_pt = lead_rep.dock_rect_pt;

    let inspector_target_sheet = app.split.effective_inspector_target(app.document());
    let inspector_canvas_view = if app.split.inspector_targets_secondary_pane(app.document(), focused_secondary) {
        &views.center_stage.secondary_canvas_view
    } else {
        &views.canvas_view
    };
    let (selected_panel_index, selected_graph_annotation) = inspector_canvas_view.selection_for_sheet(inspector_target_sheet);

    let mut studio_caches =
        crate::egui_shell::column_profile::StudioCaches { excluded: &mut views.excluded_cell_counts, column_profiles: &mut views.column_profiles };
    let trail_rep = render_trailing_studio_with_cache(
        ui,
        app,
        &mut views.trailing_studio,
        &mut studio_caches,
        TrailingStudioContext {
            tokens: &tokens,
            layout,
            enabled,
            focused: app.nav.active_pane == ActiveWorkspacePane::Inspector,
            selected_panel_index,
            selected_graph_annotation,
        },
        meta,
        if had_pending_grid_edit { &mut deferred_pre_stage_intents } else { intents },
    );
    report.trailing_dock_rect_pt = trail_rep.dock_rect_pt;

    egui::CentralPanel::default().frame(egui::Frame::NONE.fill(tokens.surface_backdrop)).show(ui, |ui| {
        let canvas_rect = ui.available_rect_before_wrap();
        report.regions.canvas_rect_pt = Some(canvas_rect);
        let stage_rep = render_center_stage(
            ui,
            app,
            views,
            CenterStageContext { tokens: &tokens, decision: &decision, layout, focused_pane: app.nav.active_pane, enabled },
            meta,
            intents,
        );
        if let Some(primary) = stage_rep.primary_rect_pt {
            report.regions.canvas_rect_pt = Some(primary);
        }
        report.scrollbar_rect_pt = stage_rep.scrollbar_rect_pt;
        report.center_stage_handled_natively = stage_rep.handled_natively;
        report.grid_overlay_shown = stage_rep.grid_overlay_shown;
    });
    if !deferred_pre_stage_intents.is_empty() {
        for it in deferred_pre_stage_intents.intents().iter().cloned() {
            intents.push(it);
        }
    }

    reset_inactive_modal_views(app, views, &decision);

    let active_sheet_id = app.document().active_sheet_id.as_ref().map(curvebook_doc::SheetId::as_str);
    if matches!(decision.modal_surface, HybridModalSurface::None) {
        let suppress_restore = views.column_grid.inline_edit.is_some() || views.center_stage.secondary_column_grid.inline_edit.is_some();
        if crate::egui_shell::ui_kit::restore_modal_opener_focus(&ctx, active_sheet_id, suppress_restore) {
            ctx.request_repaint();
        }
        crate::egui_shell::ui_kit::record_non_modal_focus(&ctx);
    } else {
        let modal_id = egui::Id::unique(("shell_modal_surface", std::mem::discriminant(&decision.modal_surface)));
        crate::egui_shell::ui_kit::capture_modal_opener_focus(&ctx, modal_id, active_sheet_id);
    }

    macro_rules! record_modal {
        ($rep:expr) => {{
            let r = $rep;
            report.apply_modal_capture(r.dialog_rect_pt, r.outside_click_captured, r.outside_wheel_captured);
            r
        }};
    }

    match decision.modal_surface {
        HybridModalSurface::EguiAbout
        | HybridModalSurface::EguiAppModal
        | HybridModalSurface::HostUnsavedClose
        | HybridModalSurface::EguiPreferences
        | HybridModalSurface::EguiFindReplace => {
            record_modal!(render_app_modal(&ctx, app, &mut views.app_modals, host_close_dialog_open, &tokens, meta, intents));
        }
        HybridModalSurface::EguiOneWayAnova => {
            let anova_rep = record_modal!(render_one_way_anova_modal(&ctx, app, &mut views.anova_modal, &tokens, meta, intents));
            report.resolved_test_banner = anova_rep.resolved_test_banner;
        }
        HybridModalSurface::EguiCommandPalette => {
            record_modal!(render_command_palette(&ctx, app, &mut views.command_palette, &views.search_recents, &tokens, meta, intents));
        }
        HybridModalSurface::EguiManageVariables => {
            record_modal!(render_manage_vars_modal(&ctx, app, &mut views.manage_vars_modal, &tokens, meta, intents));
        }
        HybridModalSurface::EguiImportWizard => {
            if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview) {
                record_modal!(super::super::import_preview::render_import_data_preview_modal(
                    &ctx,
                    app,
                    &mut views.import_preview,
                    &tokens,
                    meta,
                    intents
                ));
            } else {
                record_modal!(render_import_or_convert_modal(&ctx, app, &mut views.import_wizard, &tokens, meta, intents));
            }
        }
        HybridModalSurface::EguiTransformModal => {
            if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. }) {
                record_modal!(render_exclude_with_reason_modal(&ctx, app, &mut views.transform_modals, &tokens, meta, intents));
            } else {
                record_modal!(render_transform_modal(&ctx, app, &mut views.transform_modals, &tokens, meta, intents));
            }
        }
        HybridModalSurface::EguiAnalyzeSheet => {
            record_modal!(render_analyze_sheet_modal(&ctx, app, &mut views.stats_modals, &tokens, meta, intents));
        }
        HybridModalSurface::EguiDuplicateAnalysis => {
            record_modal!(render_duplicate_analysis_modal(&ctx, app, &mut views.stats_modals, &tokens, meta, intents));
        }
        HybridModalSurface::EguiChangeDataAnalyzed => {
            record_modal!(render_change_data_analyzed_modal(&ctx, app, &mut views.stats_modals, &tokens, meta, intents));
        }
        HybridModalSurface::EguiStatParams => {
            let st_rep = match &app.canvas_dialogs.active_dialog {
                ActiveDialog::RandomizeGroups | ActiveDialog::RandomSampleRows { .. } | ActiveDialog::SimulateDistributions => {
                    record_modal!(render_dialogs_r9_modal(&ctx, app, &mut views.stats_modals, &tokens, meta, intents))
                }
                _ => record_modal!(render_stat_params_modal(&ctx, app, &mut views.stats_modals, &tokens, meta, intents)),
            };
            if !st_rep.resolved_test_banner.is_empty() {
                report.resolved_test_banner = st_rep.resolved_test_banner;
            }
        }
        HybridModalSurface::EguiFitModal => {
            record_modal!(render_fit_modal(&ctx, app, &mut views.fit_modal, &tokens, meta, intents));
        }
        HybridModalSurface::EguiHookPicker => {
            record_modal!(render_hook_constant_modal(&ctx, app, &mut views.fit_modal, &tokens, meta, intents));
        }
        HybridModalSurface::EguiPowerStudio => {
            record_modal!(render_power_studio_modal(&ctx, app, &mut views.power_studio, &tokens, meta, intents));
        }
        HybridModalSurface::EguiGraphModal => {
            record_modal!(render_graph_modal(&ctx, app, &mut views.graph_modals, &tokens, meta, intents));
        }
        HybridModalSurface::EguiNavDeleteConfirm => {
            record_modal!(crate::egui_shell::leading_dock::render_navigator_delete_confirm_modal(
                &ctx,
                app,
                &mut views.leading_dock,
                &tokens,
                meta,
                intents,
            ));
        }
        HybridModalSurface::EguiFormulaOverwriteConfirm => {
            record_modal!(crate::egui_shell::trailing_studio::render_formula_overwrite_confirm_modal(
                &ctx,
                app,
                &mut views.trailing_studio.mv,
                &tokens,
                meta,
                intents,
            ));
        }
        HybridModalSurface::EguiProgressModal => {}
        HybridModalSurface::None => {
            crate::egui_shell::ui_kit::render_active_term_definition_popover(&ctx, &tokens, meta);
            crate::egui_shell::app_modals::render_insert_col_rows_popover(
                &ctx,
                app,
                &mut views.app_modals,
                top_rep.tier2_rect_pt,
                &tokens,
                meta,
                intents,
            );
        }
    }

    if let Some(url) = crate::egui_shell::ui_kit::take_term_manual_link_request(&ctx) {
        intents.push(UiIntent::OpenAllowlistedUrl { url });
    }

    let doc = app.document();
    let keep_decimal_popover = !decision.modal_backdrop_active
        && !live_top_chrome.is_stage_hidden(app)
        && views.app_modals.decimal_format_popover.as_ref().is_some_and(|p| {
            let sid = p.sheet_id();
            let exists = doc.data_sheet(sid).is_some() || doc.result_sheet(sid).is_some();
            exists && doc.active_sheet_id == p.opened_active_sheet_id
        });
    if !keep_decimal_popover {
        if views.app_modals.decimal_format_popover.is_some() {
            views.app_modals.decimal_format_popover = None;
            intents.push(UiIntent::CloseDecimalFormatPopover);
        }
    } else {
        render_decimal_format_popover(&ctx, app, &mut views.app_modals, top_rep.total_height_pt, &tokens, meta, intents);
    }

    // Catch-all boundary flush (`R17.10`, `#125`): if any intent was queued this frame while a
    // buffered small edit is still pending, flush the buffered edit FIRST so Undo, Save, Export,
    // shortcuts, and sibling inspector actions always see the stepped value. Skip when a new
    // buffered edit was staged this frame (e.g. switching between two buffered controls) so the
    // newly staged edit is not flushed out of order before the outgoing control's commit.
    let staged_this_frame = views.trailing_studio.is_staged_this_frame();
    if !staged_this_frame && !intents.is_empty() && views.trailing_studio.has_effective_pending_edit(app.document()) {
        for (cmd_id, params) in views.trailing_studio.take_all_pending_buffered_commands(app.document()).into_iter().rev() {
            intents.prepend_engine(cmd_id, params);
        }
    }
    // The same holds for an arrow-key nudge still waiting for its pause.
    if !intents.is_empty() {
        crate::egui_shell::canvas_view::flush_pending_nudge(app, &mut views.canvas_view, intents);
        crate::egui_shell::canvas_view::flush_pending_nudge(app, &mut views.center_stage.secondary_canvas_view, intents);
    }

    report
}

pub(crate) fn map_egui_key_to_shortcut_name(key: Key) -> Option<&'static str> {
    ALPHA_KEYS
        .iter()
        .chain(DIGIT_KEYS.iter())
        .find_map(|(k, name)| (*k == key).then_some(*name))
        .or_else(|| FUNCTION_KEYS.iter().find_map(|(k, name, _)| (*k == key).then_some(*name)))
        .or_else(|| PUNCT_KEYS.iter().find_map(|(k, name, _)| (*k == key).then_some(*name)))
        .or(match key {
            Key::Space => Some("Space"),
            Key::Tab => Some("Tab"),
            Key::Enter => Some("Enter"),
            Key::Backspace => Some("Backspace"),
            Key::Delete => Some("Delete"),
            Key::Insert => Some("Insert"),
            Key::Home => Some("Home"),
            Key::End => Some("End"),
            Key::PageUp => Some("PageUp"),
            Key::PageDown => Some("PageDown"),
            Key::ArrowUp => Some("ArrowUp"),
            Key::ArrowDown => Some("ArrowDown"),
            Key::ArrowLeft => Some("ArrowLeft"),
            Key::ArrowRight => Some("ArrowRight"),
            Key::Backslash => Some("\\"),
            Key::Semicolon => Some(";"),
            Key::Quote => Some("'"),
            Key::OpenBracket => Some("["),
            Key::CloseBracket => Some("]"),
            _ => None,
        })
}

const fn egui_mods_to_key_mods(m: Modifiers) -> KeyModifiers {
    KeyModifiers { shift: m.shift, ctrl: m.ctrl, alt: m.alt, meta: m.mac_cmd || (m.command && !m.ctrl) }
}

pub(crate) fn has_registered_shortcut(app: &UiApp, on_result_sheet: bool, key: Key, mods: Modifiers) -> bool {
    let Some(key_name) = map_egui_key_to_shortcut_name(key) else {
        return false;
    };
    let km = egui_mods_to_key_mods(mods);
    crate::interaction::build_shortcut_candidates(key_name, km)
        .into_iter()
        .any(|cand| app.shortcuts.handle_key_combo_for_context(&cand, on_result_sheet).is_some())
}

pub(crate) fn consume_matching_shortcut<F>(
    ctx: &egui::Context,
    app: &UiApp,
    on_result_sheet: bool,
    mut handles_command: F,
) -> Option<crate::menus::ShortcutMatch>
where
    F: FnMut(&str) -> bool,
{
    let text_edit_focused = crate::egui_shell::ui_kit::is_text_edit_focused(ctx);
    ctx.input_mut(|i| {
        let mut matched: Option<(usize, crate::menus::ShortcutMatch)> = None;
        for (idx, ev) in i.events.iter().enumerate() {
            if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev
                && !crate::egui_shell::ui_kit::should_suppress_window_shortcut_for_focus(text_edit_focused, *modifiers, *key)
                && let Some(key_name) = map_egui_key_to_shortcut_name(*key)
            {
                let km = egui_mods_to_key_mods(*modifiers);
                for candidate in crate::interaction::build_shortcut_candidates(key_name, km) {
                    if let Some(m) = app.shortcuts.handle_key_combo_for_context(&candidate, on_result_sheet)
                        && handles_command(&m.command_id)
                    {
                        matched = Some((idx, m));
                        break;
                    }
                }
            }
            if matched.is_some() {
                break;
            }
        }
        if let Some((idx, m)) = matched {
            let _ = i.events.try_remove(idx);
            Some(m)
        } else {
            None
        }
    })
}

/// Returns `true` when any primary or split canvas viewport has an active inline text session
/// or text-box editor, placing keyboard routing in typing scope so global/dock/tool shortcuts are
/// suppressed.
#[must_use]
pub(crate) fn is_inline_canvas_text_editing(views: &EguiShellViewState) -> bool {
    views.canvas_view.inline_text_session.is_some()
        || views.canvas_view.editing_textbox.is_some()
        || views.center_stage.secondary_canvas_view.inline_text_session.is_some()
        || views.center_stage.secondary_canvas_view.editing_textbox.is_some()
}

pub(super) const fn has_open_grid_inline_edit(views: &EguiShellViewState) -> bool {
    views.column_grid.inline_edit.is_some() || views.center_stage.secondary_column_grid.inline_edit.is_some()
}

fn handle_shell_global_shortcuts(
    ctx: &egui::Context,
    app: &UiApp,
    views: &EguiShellViewState,
    decision: &HybridCoexistenceDecision,
    intents: &mut PendingUiIntents,
) {
    let text_edit_focused =
        crate::egui_shell::ui_kit::is_text_edit_focused(ctx) || has_open_grid_inline_edit(views) || is_inline_canvas_text_editing(views);
    if decision.modal_backdrop_active || app.has_open_modal() || text_edit_focused {
        return;
    }

    let on_result_sheet = crate::interaction::resolve_result_sheet_for_shortcut(app, true).is_some();
    let on_sheet_stage = !views.launcher_open && !app.nav.welcome.open && !app.nav.gallery.open;
    let doc = app.document();
    let allow_empty_welcome_analyze = !app.nav.gallery.open && !views.launcher_open && doc.total_sheet_count() == 0;
    let on_searchable_sheet =
        on_sheet_stage && doc.active_sheet_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some());
    let on_graph_sheet = on_sheet_stage && doc.active_sheet_id.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some());
    let on_mutable_graph_sheet =
        on_sheet_stage && doc.active_sheet_id.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some() && !doc.is_sheet_frozen(id));
    let active_canvas_target = on_sheet_stage
        .then(|| doc.active_sheet_id.as_ref().filter(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()).cloned())
        .flatten();

    let label_has_selection = super::super::has_label_text_selection(ctx);
    let mut copy_handled = false;
    let mut paste_handled = false;

    while let Some(m) = consume_matching_shortcut(ctx, app, on_result_sheet, |cmd| {
        if cmd == "edit.copy" && label_has_selection {
            return false;
        }
        if matches!(
            cmd,
            "project.save"
                | "project.saveAs"
                | "project.open"
                | "file.open"
                | "file.save"
                | "file.save_as"
                | "window.new"
                | "window.close"
                | "app.quit"
        ) {
            return false;
        }
        if app.host_draws_menu_bar
            && !matches!(cmd, "edit.copy" | "edit.cut" | "edit.paste" | "edit.pasteImage" | "table.paste" | "table.pasteTranspose")
            && (is_desktop_host_routed_command(cmd) || cmd == "app.preferences")
        {
            return false;
        }
        match cmd {
            "ui.editParams.open" => on_sheet_stage && on_result_sheet,
            "ui.sheet.find" => on_searchable_sheet,
            "ui.analyze.open" => on_sheet_stage || allow_empty_welcome_analyze,
            "edit.undo" | "edit.redo" | "edit.copy" => on_sheet_stage,
            "edit.copyGraphStyle" => on_graph_sheet,
            "edit.pasteGraphStyle" => on_mutable_graph_sheet,
            "edit.cut" => {
                on_sheet_stage
                    && !matches!(app.nav.active_pane, ActiveWorkspacePane::Navigator | ActiveWorkspacePane::FamilyStrip)
                    && app.document().active_sheet_id.as_ref().and_then(|id| app.document().data_sheet(id)).is_some_and(|ds| !ds.frozen)
            }
            "edit.paste" | "edit.pasteImage" => active_canvas_target.is_some(),
            "table.paste" | "table.pasteTranspose" => {
                on_sheet_stage
                    && !matches!(app.nav.active_pane, ActiveWorkspacePane::Navigator | ActiveWorkspacePane::FamilyStrip)
                    && app.document().active_sheet_id.as_ref().and_then(|id| app.document().data_sheet(id)).is_some_and(|ds| !ds.frozen)
            }
            // Let LeadingDock / TrailingStudio / DataGrid own pane toggles, inline rename, and cell exclude/clear.
            "ui.navigator.toggle"
            | "ui.inspector.toggle"
            | "ui.family.toggle"
            | "sheet.rename"
            | "table.excludeCells"
            | "ui.grid.excludeWithReason"
            | "table.clearCells" => false,
            "ui.zoom.in" => {
                let custom = app.shortcuts.active_combo("ui.zoom.in").is_some_and(|c| c != "Cmd+=");
                active_canvas_target.is_some() || (on_sheet_stage && custom)
            }
            "ui.zoom.out" => {
                let custom = app.shortcuts.active_combo("ui.zoom.out").is_some_and(|c| c != "Cmd+-");
                active_canvas_target.is_some() || (on_sheet_stage && custom)
            }
            "ui.zoom.fitSheet" => {
                let doc = app.document();
                let canvas_moved = (app.canvas_dialogs.canvas.zoom - 1.0).abs() > 0.001
                    || app.canvas_dialogs.canvas.pan_pt.x.abs() > 0.001
                    || app.canvas_dialogs.canvas.pan_pt.y.abs() > 0.001
                    || views.canvas_view.pan_pt[0].abs() > 0.001
                    || views.canvas_view.pan_pt[1].abs() > 0.001;
                let ui_zoomed = (app.ui_scale() - 1.0).abs() > 0.001;
                on_sheet_stage && doc.total_sheet_count() > 0 && (canvas_moved || !ui_zoomed)
            }
            other if !on_sheet_stage && (is_stage_mutating_shortcut(other) || crate::menus::tooltips::command_requires_visible_stage(other)) => false,
            _ => true,
        }
    }) {
        match m.command_id.as_str() {
            "ui.editParams.open" => intents.push_ui("ui.editParams.open", json!({})),
            "ui.import.data.open" => intents
                .push(UiIntent::RequestSpreadsheetImport(crate::SpreadsheetImportRequest::choose_file(crate::SpreadsheetImportTrigger::Shortcut))),
            "app.preferences" => intents.push(UiIntent::OpenPreferences { category: None }),
            "ui.sheet.find" => intents.push(UiIntent::OpenSheetFind),
            "ui.palette.open" => intents.push(UiIntent::SetPaletteOpen { open: true }),
            "sheet.createData" => intents.push(UiIntent::SetLauncherOpen { open: true }),
            "edit.redo" => {
                let has_pending = views.has_pending_edit(app.document());
                if !has_pending && app.session().redo_depth() > 0 {
                    intents.push_engine("edit.redo", json!({}));
                }
            }
            "edit.undo" => {
                let has_pending = views.has_pending_edit(app.document());
                if app.session().undo_depth() > 0 || has_pending {
                    intents.push_engine("edit.undo", json!({}));
                }
            }
            "edit.copy" => {
                copy_handled = true;
                intents.push(UiIntent::WorkspaceCopy { dpi: crate::FIGURE_CLIPBOARD_DPI });
            }
            "edit.cut" => {
                intents.push(UiIntent::GridCutSelection);
            }
            "edit.paste" | "edit.pasteImage" => {
                paste_handled = true;
                if let Some(ref target_id) = active_canvas_target {
                    intents.push(UiIntent::CanvasPaste { target_sheet_id: target_id.clone(), anchor_pt: None });
                }
            }
            "table.paste" => {
                paste_handled = true;
                intents.push(UiIntent::OpenImportWizard {
                    origin: crate::ImportOriginKind::Clipboard,
                    is_live_link: false,
                    target_sheet_id: crate::control_io::host_routing::active_data_sheet_id(app.document()),
                });
            }
            "table.pasteTranspose" => {
                paste_handled = true;
                intents.push(UiIntent::GridPasteTransposeFromClipboard { start_coord: None });
            }
            "ui.split.toggle" => intents.push_ui("ui.split.toggle", json!({})),
            "ui.pane.cycle" => intents.push_ui("ui.pane.cycle", m.params),
            other => {
                let is_ui = UI_COMMANDS.iter().any(|spec| spec.id == other) || other.starts_with("ui.") || other.starts_with("app.");
                let empty_params = m.params.is_null() || m.params.as_object().is_some_and(serde_json::Map::is_empty);
                // Preserve missing-data feedback banner when Ctrl+Shift+A is pressed on an empty Welcome project (`keyboard_route_and_modal_enter`).
                if other == "ui.analyze.open" && allow_empty_welcome_analyze {
                    intents.push_ui("ui.analyze.open", json!({}));
                    continue;
                }
                let zoom_override = matches!(other, "ui.zoom.in" | "ui.zoom.out" | "ui.zoom.fitSheet");
                if !zoom_override && crate::menus::command_tooltip(app, other).is_some_and(|t| !t.enabled) {
                    continue;
                }
                if empty_params {
                    if let Some(route) = crate::egui_shell::command_palette::resolve_shell_command_route(app, other, is_ui) {
                        match route {
                            crate::egui_shell::command_palette::PaletteCommandRoute::UiCommand { command_id, params } => {
                                intents.push_ui(command_id, params);
                            }
                            crate::egui_shell::command_palette::PaletteCommandRoute::EngineCommand { command_id, params } => {
                                intents.push_engine(command_id, params);
                            }
                            crate::egui_shell::command_palette::PaletteCommandRoute::DirectIntent(intent) => {
                                intents.push(intent);
                            }
                        }
                    }
                } else if on_sheet_stage || !crate::menus::tooltips::command_requires_visible_stage(other) {
                    if is_ui {
                        intents.push_ui(other, m.params);
                    } else if cmd::registry().get(other).is_some() {
                        intents.push_engine(other, m.params);
                    }
                }
            }
        }
    }

    // Standard Windows/Linux Ctrl+Y Redo convenience fallback when `Ctrl+Y`/`Cmd+Y` is not bound
    // to another command and `edit.redo` remains on its default binding (`Cmd+Shift+Z`).
    let redo_y_allowed = on_sheet_stage
        && !cfg!(target_os = "macos")
        && app.shortcuts.active_combo("edit.redo") == Some("Cmd+Shift+Z")
        && !has_registered_shortcut(app, on_result_sheet, Key::Y, Modifiers::COMMAND)
        && !has_registered_shortcut(app, on_result_sheet, Key::Y, Modifiers::CTRL);
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, redo_y_allowed, Modifiers::CTRL, Key::Y)
        && !views.has_pending_edit(app.document())
        && app.session().redo_depth() > 0
    {
        intents.push_engine("edit.redo", json!({}));
    }

    // Convenience alias for Alt+Cmd+C / Ctrl+Alt+C (Copy Graph Style) and Alt+Cmd+V / Ctrl+Alt+V
    // (Paste Graph Style) when no registered shortcut claims the combo.
    let copy_style_alt_allowed = on_graph_sheet
        && !has_registered_shortcut(app, on_result_sheet, Key::C, Modifiers::COMMAND | Modifiers::ALT)
        && !has_registered_shortcut(app, on_result_sheet, Key::C, Modifiers::CTRL | Modifiers::ALT);
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, copy_style_alt_allowed, Modifiers::COMMAND | Modifiers::ALT, Key::C)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, copy_style_alt_allowed, Modifiers::CTRL | Modifiers::ALT, Key::C)
    {
        intents.push_ui("edit.copyGraphStyle", contextual_command_params(app, "edit.copyGraphStyle"));
    }
    let paste_style_alt_allowed = on_mutable_graph_sheet
        && !has_registered_shortcut(app, on_result_sheet, Key::V, Modifiers::COMMAND | Modifiers::ALT)
        && !has_registered_shortcut(app, on_result_sheet, Key::V, Modifiers::CTRL | Modifiers::ALT);
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, paste_style_alt_allowed, Modifiers::COMMAND | Modifiers::ALT, Key::V)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, paste_style_alt_allowed, Modifiers::CTRL | Modifiers::ALT, Key::V)
    {
        intents.push_ui("edit.pasteGraphStyle", contextual_command_params(app, "edit.pasteGraphStyle"));
    }

    let copy_default_bound =
        on_sheet_stage && !label_has_selection && !copy_handled && app.shortcuts.active_combo("edit.copy").is_none_or(|c| c == "Cmd+C");
    let copy_key_unbound = copy_default_bound
        && !has_registered_shortcut(app, on_result_sheet, Key::C, Modifiers::COMMAND)
        && !has_registered_shortcut(app, on_result_sheet, Key::C, Modifiers::CTRL);
    if on_sheet_stage && !label_has_selection && consume_clipboard_fallback(ctx, Key::C, copy_default_bound, copy_key_unbound, copy_handled, false) {
        intents.push(UiIntent::WorkspaceCopy { dpi: crate::FIGURE_CLIPBOARD_DPI });
    }

    if let Some(target_id) = active_canvas_target {
        let paste_default_bound = !paste_handled && app.shortcuts.active_combo("edit.paste").is_none_or(|c| c == "Cmd+V");
        let paste_key_unbound = paste_default_bound
            && !has_registered_shortcut(app, on_result_sheet, Key::V, Modifiers::COMMAND)
            && !has_registered_shortcut(app, on_result_sheet, Key::V, Modifiers::CTRL);
        if consume_clipboard_fallback(ctx, Key::V, paste_default_bound, paste_key_unbound, paste_handled, true) {
            intents.push(UiIntent::CanvasPaste { target_sheet_id: target_id, anchor_pt: None });
        }
    }
}

fn is_stage_mutating_shortcut(cmd: &str) -> bool {
    cmd.starts_with("table.")
        || cmd.starts_with("ui.table.")
        || cmd.starts_with("ui.grid.")
        || cmd.starts_with("ui.select.")
        || matches!(
            cmd,
            "edit.undo"
                | "edit.redo"
                | "edit.cut"
                | "edit.copy"
                | "edit.copyGraphStyle"
                | "edit.paste"
                | "edit.pasteImage"
                | "edit.pasteGraphStyle"
                | "edit.pasteResultTable"
                | "sheet.delete"
                | "sheet.duplicate"
                | "sheet.duplicateFamily"
                | "sheet.freeze"
                | "sheet.unfreeze"
        )
}

fn consume_clipboard_fallback(ctx: &egui::Context, key: Key, default_bound: bool, key_unbound: bool, already_handled: bool, is_paste: bool) -> bool {
    let mut hit = ctx.input_mut(|i| {
        let mut hit = false;
        i.events.retain(|ev| {
            let matches_ev = if is_paste { matches!(ev, egui::Event::Paste(_)) } else { matches!(ev, egui::Event::Copy) };
            if !matches_ev {
                return true;
            }
            if default_bound {
                hit = true;
                false
            } else {
                !already_handled
            }
        });
        hit
    });
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, key_unbound, Modifiers::COMMAND, key)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, key_unbound, Modifiers::CTRL, key)
        || crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, key_unbound, Modifiers::MAC_CMD, key)
    {
        hit = true;
    }
    hit
}

#[cfg(any(test, feature = "test-support"))]
fn render_top_about_only_bar(ui: &mut egui::Ui, app: &UiApp, modal_open: bool, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let about_label = tr(&app.locale, "menu.help.about");
    egui::Panel::top("egui_shell_minimal_top_bar").show(ui, |ui| {
        ui.horizontal(|ui| {
            let resp = ui.add_enabled(
                !modal_open,
                crate::egui_shell::ui_kit::egui_button(ui, about_label, crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
            );
            meta.record_response(
                ui,
                &resp,
                FrameInspectEntryInput {
                    widget_id: "toolbar.help.about",
                    role: "button",
                    label: about_label,
                    command_id: Some("app.about"),
                    value: None,
                    enabled: !modal_open,
                    disabled_reason: modal_open.then_some("modal dialog is active"),
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
            if resp.clicked() && !modal_open {
                intents.push_ui("app.about", json!({}));
            }
        });
    });
}

#[cfg(any(test, feature = "test-support"))]
fn render_about_modal(
    ctx: &egui::Context,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    report: &mut ShellAboutFrameReport,
) {
    let app_state = crate::egui_shell::app_modals::AppModalsEguiState::default();
    let app_rep = crate::egui_shell::app_modals::render_about_modal(ctx, app, &app_state, tokens, meta, intents);
    report.apply_modal_capture(app_rep.dialog_rect_pt, app_rep.outside_click_captured, app_rep.outside_wheel_captured);
}

#[cfg(any(test, feature = "test-support"))]
fn rects_overlap_significantly(a: egui::accesskit::Rect, b: egui::accesskit::Rect, tol: f64) -> bool {
    let x_overlap = a.x1.min(b.x1) - a.x0.max(b.x0);
    let y_overlap = a.y1.min(b.y1) - a.y0.max(b.y0);
    x_overlap > tol && y_overlap > tol
}

#[cfg(any(test, feature = "test-support"))]
fn is_interactive_child_role(role: egui::accesskit::Role) -> bool {
    use egui::accesskit::Role;
    matches!(
        role,
        Role::Button
            | Role::DefaultButton
            | Role::CheckBox
            | Role::RadioButton
            | Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::ComboBox
            | Role::Slider
            | Role::Tab
            | Role::MenuItem
            | Role::TreeItem
    )
}

/// Verify that no AccessKit `Role::ScrollBar` node overlaps any interactive child widget bounds
/// (`> 0.5 pt` in both X and Y).
///
/// # Errors
/// Returns a descriptive error naming the overlapping `ScrollBar` and child node on overlap.
#[cfg(any(test, feature = "test-support"))]
pub fn check_accesskit_scrollbar_non_overlap(update: &egui::accesskit::TreeUpdate) -> Result<(), String> {
    let mut scrollbars = Vec::new();
    let mut interactive = Vec::new();
    for (id, node) in &update.nodes {
        let Some(bounds) = node.bounds() else {
            continue;
        };
        if bounds.x1 <= bounds.x0 || bounds.y1 <= bounds.y0 {
            continue;
        }
        if node.role() == egui::accesskit::Role::ScrollBar {
            scrollbars.push((id, bounds, node.label().unwrap_or("scrollbar")));
        } else if is_interactive_child_role(node.role()) && !node.is_hidden() {
            interactive.push((id, bounds, node.label().unwrap_or("widget")));
        }
    }

    for (sb_id, sb_rect, sb_label) in &scrollbars {
        for (child_id, child_rect, child_label) in &interactive {
            if rects_overlap_significantly(*sb_rect, *child_rect, 0.5) {
                return Err(format!(
                    "AccessKit Role::ScrollBar ({sb_id:?}, `{sb_label}`) overlaps `{child_label}` ({child_id:?}): sb=({:.1},{:.1},{:.1},{:.1}) vs child=({:.1},{:.1},{:.1},{:.1})",
                    sb_rect.x0, sb_rect.y0, sb_rect.x1, sb_rect.y1, child_rect.x0, child_rect.y0, child_rect.x1, child_rect.y1,
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod shortcut_routing_tests {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, TableArchetype};
    use curvebook_engine::Session;

    use super::handle_shell_global_shortcuts;
    use crate::UiApp;
    use crate::egui_shell::{EguiShellViewState, PendingUiIntents, UiIntent};

    #[test]
    fn custom_shortcut_supplies_active_sheet_via_shell_route_cb1893() {
        let mut doc = ProjectDocument::default();
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col");
        doc.add_data_sheet(DataSheet::new("d1", "Data", TableArchetype::Column(col)).expect("ds")).expect("add");
        doc.select_in_navigator(&SheetId::new("d1")).expect("select");
        let mut app = UiApp::from_session(Session::from_document(doc));
        app.shortcuts.set_shortcut("sheet.duplicate", "Cmd+Alt+F8").expect("bind custom shortcut");

        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Key {
            key: egui::Key::F8,
            physical_key: Some(egui::Key::F8),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers { command: true, alt: true, ..egui::Modifiers::NONE },
        });
        let views = EguiShellViewState::default();
        let decision = super::HybridCoexistenceArbiter::evaluate(&app, false);
        let mut intents = PendingUiIntents::new();
        let mut out = ctx.run_ui(raw, |ui| {
            handle_shell_global_shortcuts(ui.ctx(), &app, &views, &decision, &mut intents);
        });
        out.textures_delta.clear();
        assert!(
            intents.intents().iter().any(|it| matches!(it, UiIntent::EngineCommand { command_id, params } if command_id == "sheet.duplicate" && params["sheet_id"] == serde_json::json!("d1"))),
            "custom shortcut must supply current sheet_id; got {:?}",
            intents.intents()
        );
    }

    #[test]
    fn undo_redo_and_paste_graph_style_shortcuts_respect_overlay_and_sheet_type_f21_f25() {
        let mut doc = ProjectDocument::default();
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col");
        doc.add_data_sheet(DataSheet::new("d1", "Data", TableArchetype::Column(col)).expect("ds")).expect("add");
        doc.select_in_navigator(&SheetId::new("d1")).expect("select");
        let mut app = UiApp::from_session(Session::from_document(doc));
        app.execute_command("table.setCell", serde_json::json!({ "sheet_id": "d1", "row": 0, "col": 0, "subcol": 0, "value": 42.0 })).expect("set");

        let run_key = |app: &UiApp, views: &EguiShellViewState, key: egui::Key, modifiers: egui::Modifiers| {
            let ctx = egui::Context::default();
            let mut raw = egui::RawInput::default();
            raw.events.push(egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers });
            let decision = super::HybridCoexistenceArbiter::evaluate(app, false);
            let mut intents = PendingUiIntents::new();
            let mut out = ctx.run_ui(raw, |ui| handle_shell_global_shortcuts(ui.ctx(), app, views, &decision, &mut intents));
            out.textures_delta.clear();
            intents
        };

        // F25: Cmd+Z must NOT fire behind Launcher / Welcome Hub / Gallery overlays.
        let launcher_views = EguiShellViewState { launcher_open: true, ..Default::default() };
        assert!(
            run_key(&app, &launcher_views, egui::Key::Z, egui::Modifiers::COMMAND).is_empty(),
            "F25: Cmd+Z must be blocked while Welcome Hub launcher is open"
        );
        app.nav.gallery.open = true;
        assert!(
            run_key(&app, &EguiShellViewState::default(), egui::Key::Z, egui::Modifiers::COMMAND).is_empty(),
            "F25: Cmd+Z must be blocked while Gallery overlay is open"
        );
        app.nav.gallery.open = false;

        // F21: Alt+Cmd+V (Paste Graph Style) must NOT fire when active sheet is a DataSheet.
        let style_intents =
            run_key(&app, &EguiShellViewState::default(), egui::Key::V, egui::Modifiers { command: true, alt: true, ..egui::Modifiers::NONE });
        assert!(style_intents.is_empty(), "F21: Alt+Cmd+V must be ignored on a DataSheet; got {:?}", style_intents.intents());
    }
}

//! Unsaved Changes and Find & Replace application modals.

use egui::{Context, Key};

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ScrolledModalCfg, show_scrolled_modal};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::{AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, app_destructive_button, modal_bounds, render_trailing_modal_footer};
use super::{AppModalsEguiState, UnsavedChangesPromptContext, UnsavedCloseAction, WriteConflictAction, WriteConflictKind, WriteConflictPrompt};

// ============================================================================
// 1. Unsaved Changes Modal
// ============================================================================

pub(super) fn render_unsaved_modal(
    ctx: &Context,
    app: &UiApp,
    state: &AppModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "w6.view.shell.unsaved_title");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 480.0);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::ResolveUnsavedChanges { action: UnsavedCloseAction::Cancel });
    }

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let out = show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique("egui_shell_unsaved_changes_modal"),
            scroll_id: "app_modal.unsaved.scroll",
            widget_id: "dialog.unsaved_changes",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 104.0).max(80.0),
            footer_separator: true,
        },
        intents,
        |_, _, _| {},
        |ui, _, _| {
            let prompt_txt = match state.unsaved_changes_context {
                UnsavedChangesPromptContext::ImportDataOpenAsNewProject => crate::i18n::tr_or_fallback(
                    locale,
                    "dialog.unsaved.import_new_project_prompt",
                    "You have unsaved changes. Save before replacing the current project with imported data?",
                ),
                UnsavedChangesPromptContext::NewProject => crate::i18n::tr_or_fallback(
                    locale,
                    "dialog.unsaved.new_project_prompt",
                    "You have unsaved changes. Save before creating a new project?",
                ),
                UnsavedChangesPromptContext::InstantiateTemplate => crate::i18n::tr_or_fallback(
                    locale,
                    "dialog.unsaved.new_project_prompt",
                    "You have unsaved changes. Save before replacing the current project with a template?",
                ),
                UnsavedChangesPromptContext::OpenExample { .. } => crate::i18n::tr_or_fallback(
                    locale,
                    "dialog.unsaved.open_example_prompt",
                    "You have unsaved changes. Save before opening the example project?",
                ),
                UnsavedChangesPromptContext::RecoveryLockLost => state.recovery_lock_lost_detail.as_deref().unwrap_or(
                    "This window's recovery lock was removed or replaced. Use Save As\u{2026} to keep a copy of your work, or choose Close Anyway to close this window.",
                ),
                UnsavedChangesPromptContext::WindowClose => tr(locale, "w6.view.shell.unsaved_prompt"),
            };
            ui.add(egui::Label::new(prompt_txt).wrap());
        },
        |ui, meta, intents| {
            let lock_lost = matches!(state.unsaved_changes_context, UnsavedChangesPromptContext::RecoveryLockLost);
            let dont_save_lbl = if lock_lost { "Close Anyway" } else { tr(locale, "w6.view.shell.dont_save") };
            let cancel_lbl = tr(locale, "btn.cancel");
            let save_lbl = if lock_lost { "Save As\u{2026}" } else { tr(locale, "menu.file.save") };
            let save_cmd = if lock_lost { "project.saveAs" } else { "project.save" };
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: &[dont_save_lbl], trailing_labels: &[cancel_lbl, save_lbl], tokens },
                intents,
                |ui, meta, intents| {
                    if app_destructive_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "dialog.button.dont_save",
                            label: dont_save_lbl,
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
                        intents.push(UiIntent::ResolveUnsavedChanges { action: UnsavedCloseAction::DontSave });
                    }
                },
                |ui, meta, intents| {
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "dialog.button.cancel",
                            label: cancel_lbl,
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
                        intents.push(UiIntent::ResolveUnsavedChanges { action: UnsavedCloseAction::Cancel });
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "dialog.button.save",
                            label: save_lbl,
                            command_id: Some(save_cmd),
                            selected: true,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::Primary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::ResolveUnsavedChanges { action: UnsavedCloseAction::Save });
                    }
                },
            );
        },
    );

    if !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Enter)
    {
        intents.push(UiIntent::ResolveUnsavedChanges { action: UnsavedCloseAction::Save });
    }

    out.capture
}

// ============================================================================
// 2. Write Conflict Modal (R30.1 / CB-179 / CB-181)
// ============================================================================

pub(super) fn render_write_conflict_modal(
    ctx: &Context,
    app: &UiApp,
    prompt: &WriteConflictPrompt,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let title = match prompt.kind {
        WriteConflictKind::ExternalModification => {
            crate::i18n::tr_or_fallback(locale, "dialog.write_conflict.external_title", "File Modified Externally")
        }
        WriteConflictKind::ReadOnlyTarget => crate::i18n::tr_or_fallback(locale, "dialog.write_conflict.readonly_title", "File Is Read-Only"),
    };
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 500.0);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::ResolveWriteConflict { action: WriteConflictAction::Cancel });
    }

    let allow_overwrite = prompt.kind == WriteConflictKind::ExternalModification;
    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let out = show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique("egui_shell_write_conflict_modal"),
            scroll_id: "app_modal.write_conflict.scroll",
            widget_id: "dialog.write_conflict",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 104.0).max(80.0),
            footer_separator: true,
        },
        intents,
        |_, _, _| {},
        |ui, _, _| {
            let summary = match prompt.kind {
                WriteConflictKind::ExternalModification => crate::i18n::tr_or_fallback(
                    locale,
                    "dialog.write_conflict.external_prompt",
                    "This project file changed on disk since you opened or last saved it. Choose Save As to keep both versions, or Overwrite to replace the file on disk.",
                ),
                WriteConflictKind::ReadOnlyTarget => crate::i18n::tr_or_fallback(
                    locale,
                    "dialog.write_conflict.readonly_prompt",
                    "This target file is marked read-only and cannot be overwritten directly. Choose Save As to save a new copy.",
                ),
            };
            ui.add(egui::Label::new(summary).wrap());
            if !prompt.path.trim().is_empty() {
                ui.add_space(6.0);
                ui.add(egui::Label::new(egui::RichText::new(&prompt.path).monospace().small()).wrap());
            }
        },
        |ui, meta, intents| {
            let overwrite_lbl = crate::i18n::tr_or_fallback(locale, "dialog.write_conflict.overwrite", "Overwrite");
            let cancel_lbl = tr(locale, "btn.cancel");
            let save_as_lbl = tr(locale, "menu.file.save_as");
            let leading: &[&str] = if allow_overwrite { &[overwrite_lbl] } else { &[] };
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: leading, trailing_labels: &[cancel_lbl, save_as_lbl], tokens },
                intents,
                |ui, meta, intents| {
                    if allow_overwrite
                        && app_destructive_button(
                            ui,
                            meta,
                            AppBtn {
                                widget_id: "dialog.button.overwrite",
                                label: overwrite_lbl,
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
                        intents.push(UiIntent::ResolveWriteConflict { action: WriteConflictAction::Overwrite });
                    }
                },
                |ui, meta, intents| {
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "dialog.button.cancel",
                            label: cancel_lbl,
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
                        intents.push(UiIntent::ResolveWriteConflict { action: WriteConflictAction::Cancel });
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "dialog.button.save_as",
                            label: save_as_lbl,
                            command_id: Some("file.save_as"),
                            selected: true,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::Primary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::ResolveWriteConflict { action: WriteConflictAction::SaveAs });
                    }
                },
            );
        },
    );

    if !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Enter)
    {
        intents.push(UiIntent::ResolveWriteConflict { action: WriteConflictAction::SaveAs });
    }

    out.capture
}

// ============================================================================
// 3. Find & Replace Modal
// ============================================================================

fn push_find_previous_on_active_sheet(app: &UiApp, state: &mut AppModalsEguiState, intents: &mut PendingUiIntents) {
    let find_query = state.find_replace.find_query.as_str();
    if find_query.is_empty() {
        return;
    }
    let doc = app.document();
    let Some(ds_id) = doc.active_sheet_id.as_ref().filter(|id| doc.data_sheet(id).is_some()).cloned() else {
        return;
    };
    let Some(ds) = doc.data_sheet(&ds_id) else {
        return;
    };
    let rows = ds.archetype.row_count();
    if rows == 0 {
        state.find_replace.match_count = 0;
        return;
    }
    let cols = ds.archetype.column_count();
    let match_case = state.find_replace.match_case;
    let match_entire_cell = state.find_replace.match_entire_cell;
    let query_lower = find_query.to_lowercase();
    let locale_preset = &app.locale_preset;
    let can_match_num = crate::egui_shell::intents::query_can_match_number(&query_lower, locale_preset);
    let query_cmp: &str = if match_case { find_query } else { &query_lower };
    let x_is_generated_seq = matches!(
        &ds.archetype,
        curvebook_doc::TableArchetype::Xy(xy) if matches!(xy.x_mode, curvebook_doc::XColumnMode::GeneratedSequence { .. })
    );
    let col_subcols: Vec<usize> = (0..cols).map(|c| crate::grid_view::data_set_subcolumn_count(&ds.archetype, c).max(1)).collect();

    enum MatchTarget {
        XCell { row: usize, subcol: usize },
        DataCell { coord: curvebook_tools::GridCellCoord },
    }

    let cur_pos_key = if let Some((xr, xs)) = app.grid.active_x_cell_for_sheet(&ds_id) {
        Some((xr, false, 0usize, xs))
    } else {
        app.grid.active_cell_for_sheet(&ds_id).map(|ac| (ac.row, true, ac.col, ac.subcol))
    };

    let scan_row_rev =
        |r: usize, upper_excl: Option<(usize, bool, usize, usize)>, lower_incl: Option<(usize, bool, usize, usize)>| -> Option<MatchTarget> {
            for c in (0..cols).rev() {
                let subcols = col_subcols.get(c).copied().unwrap_or(1);
                for s in (0..subcols).rev() {
                    let pos = (r, true, c, s);
                    if upper_excl.is_some_and(|u| pos >= u) || lower_incl.is_some_and(|l| pos < l) {
                        continue;
                    }
                    let Some(cell) = ds.archetype.data_cell(curvebook_doc::CellCoord::new(r, c, s)) else {
                        continue;
                    };
                    if crate::egui_shell::intents::match_cell_for_find(cell, query_cmp, match_case, match_entire_cell, can_match_num, locale_preset)
                        .is_some()
                    {
                        return Some(MatchTarget::DataCell { coord: curvebook_tools::GridCellCoord::new(r, c, s) });
                    }
                }
            }
            if !x_is_generated_seq {
                let mut x_subcols = 0usize;
                while ds.archetype.x_or_time_cell(r, x_subcols).is_some() {
                    x_subcols += 1;
                }
                for xs in (0..x_subcols).rev() {
                    let pos = (r, false, 0usize, xs);
                    if upper_excl.is_some_and(|u| pos >= u) || lower_incl.is_some_and(|l| pos < l) {
                        continue;
                    }
                    let Some(cell) = ds.archetype.x_or_time_cell(r, xs) else {
                        continue;
                    };
                    if crate::egui_shell::intents::match_cell_for_find(cell, query_cmp, match_case, match_entire_cell, can_match_num, locale_preset)
                        .is_some()
                    {
                        return Some(MatchTarget::XCell { row: r, subcol: xs });
                    }
                }
            }
            None
        };

    let chosen = if let Some(cur) = cur_pos_key {
        let start_row = cur.0.min(rows - 1);
        let before = (0..=start_row).rev().find_map(|r| scan_row_rev(r, Some(cur), None));
        before.or_else(|| (start_row..rows).rev().find_map(|r| scan_row_rev(r, None, Some(cur))))
    } else {
        (0..rows).rev().find_map(|r| scan_row_rev(r, None, None))
    };

    if let Some(target) = chosen {
        if state.find_replace.match_count == 0 {
            state.find_replace.match_count = 1;
        }
        match target {
            MatchTarget::XCell { row, subcol } => {
                intents.push(UiIntent::SelectXCell { sheet_id: ds_id, row, subcol });
            }
            MatchTarget::DataCell { coord } => {
                intents.push(UiIntent::SelectGridCell { sheet_id: Some(ds_id), coord });
            }
        }
    } else {
        state.find_replace.match_count = 0;
    }
}

pub(super) fn render_find_replace_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut AppModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "menu.edit.find");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 460.0);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::CloseFindReplace);
    }

    let mut enter_in_query = false;
    let mut shift_enter_in_query = false;
    let out = show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique("egui_shell_find_replace_modal"),
            scroll_id: "app_modal.find_replace.scroll",
            widget_id: "dialog.find_replace",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 108.0).max(90.0),
            footer_separator: true,
        },
        &mut (&mut *state, &mut *intents, &mut enter_in_query, &mut shift_enter_in_query),
        |_, _, _| {},
        |ui, meta, (state, _, enter_in_query, shift_enter_in_query)| {
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(body_w);
                ui.label(tr(locale, "find.label.find"));
                let q_resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
                    ui.add(
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut state.find_replace.find_query)
                            .desired_width((body_w - 110.0).max(120.0)),
                    )
                });
                if q_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    if ui.input(|i| i.modifiers.shift) {
                        **shift_enter_in_query = true;
                    } else {
                        **enter_in_query = true;
                    }
                }
                FormCtx::modal(ui, tokens, meta).record_input(
                    &q_resp,
                    "find_replace.query",
                    tr(locale, "find.label.find"),
                    &state.find_replace.find_query,
                    true,
                );
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(body_w);
                ui.label(tr(locale, "find.label.replace"));
                let r_resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
                    ui.add(
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut state.find_replace.replace_with)
                            .desired_width((body_w - 110.0).max(120.0)),
                    )
                });
                FormCtx::modal(ui, tokens, meta).record_input(
                    &r_resp,
                    "find_replace.replace",
                    tr(locale, "find.label.replace"),
                    &state.find_replace.replace_with,
                    true,
                );
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(body_w);
                let mc_lbl = tr(locale, "find.match_case");
                if FormCtx::modal(ui, tokens, meta).modal_checkbox(
                    "find_replace.match_case",
                    mc_lbl,
                    state.find_replace.match_case,
                    &ControlEnablement::enabled(),
                ) {
                    state.find_replace.match_case = !state.find_replace.match_case;
                }
                let ec_lbl = tr(locale, "find.match_entire_cell");
                if FormCtx::modal(ui, tokens, meta).modal_checkbox(
                    "find_replace.match_entire_cell",
                    ec_lbl,
                    state.find_replace.match_entire_cell,
                    &ControlEnablement::enabled(),
                ) {
                    state.find_replace.match_entire_cell = !state.find_replace.match_entire_cell;
                }
            });
            ui.add_space(4.0);
            let status_txt = format!("Matches found: {}", state.find_replace.match_count);
            let s_resp = ui.label(&status_txt);
            FormCtx::modal(ui, tokens, meta).record_text(&s_resp, "find_replace.status", &status_txt);
        },
        |ui, meta, (state, intents, _, _)| {
            let can_search = !state.find_replace.find_query.is_empty();
            let find_prev_lbl = tr(locale, "find.btn.previous");
            let find_lbl = tr(locale, "find.btn.next");
            let cancel_lbl = tr(locale, "btn.cancel");
            let replace_lbl = tr(locale, "find.btn.replace_all");
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: &[find_prev_lbl, replace_lbl], trailing_labels: &[cancel_lbl, find_lbl], tokens },
                &mut (&mut **state, &mut **intents),
                |ui, meta, (state, intents)| {
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "find_replace.find_prev",
                            label: find_prev_lbl,
                            command_id: None,
                            selected: false,
                            enabled: can_search,
                            disabled_reason: (!can_search).then_some("Enter search text first"),
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        push_find_previous_on_active_sheet(app, state, intents);
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "find_replace.replace_all",
                            label: replace_lbl,
                            command_id: None,
                            selected: false,
                            enabled: can_search,
                            disabled_reason: (!can_search).then_some("Enter search text first"),
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::ExecuteFindReplace {
                            replace_all: true,
                            find_query: state.find_replace.find_query.clone(),
                            replace_with: state.find_replace.replace_with.clone(),
                            match_case: state.find_replace.match_case,
                            match_entire_cell: state.find_replace.match_entire_cell,
                        });
                    }
                },
                |ui, meta, (state, intents)| {
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.cancel",
                            label: cancel_lbl,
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
                        intents.push(UiIntent::CloseFindReplace);
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "find_replace.find",
                            label: find_lbl,
                            command_id: None,
                            selected: true,
                            enabled: can_search,
                            disabled_reason: (!can_search).then_some("Enter search text first"),
                            role: AppBtnRole::Primary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        intents.push(UiIntent::ExecuteFindReplace {
                            replace_all: false,
                            find_query: state.find_replace.find_query.clone(),
                            replace_with: state.find_replace.replace_with.clone(),
                            match_case: state.find_replace.match_case,
                            match_entire_cell: state.find_replace.match_entire_cell,
                        });
                    }
                },
            );
        },
    );

    if !state.find_replace.find_query.is_empty() {
        let do_prev = shift_enter_in_query
            || (!ctx.egui_wants_keyboard_input() && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::SHIFT, Key::Enter));
        let do_next = enter_in_query
            || (!ctx.egui_wants_keyboard_input() && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Enter));
        if do_prev {
            push_find_previous_on_active_sheet(app, state, intents);
        } else if do_next {
            intents.push(UiIntent::ExecuteFindReplace {
                replace_all: false,
                find_query: state.find_replace.find_query.clone(),
                replace_with: state.find_replace.replace_with.clone(),
                match_case: state.find_replace.match_case,
                match_entire_cell: state.find_replace.match_entire_cell,
            });
        }
    } else if out.backdrop_clicked
        && state.find_replace.find_query.is_empty()
        && state.find_replace.replace_with.is_empty()
        && !egui::Popup::is_any_open(ctx)
    {
        intents.push(UiIntent::CloseFindReplace);
    }

    out.capture
}

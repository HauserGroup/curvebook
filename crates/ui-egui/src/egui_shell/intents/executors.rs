//! Private intent execution router and side-effect finalizer dispatched on settled
//! [`super::PendingUiIntents`] batches.

mod clipboard;
mod find_replace;
mod modals;
mod plate_map;
mod shell_commands;
mod workspace;

pub(crate) use find_replace::{match_cell_for_find, query_can_match_number};
pub(crate) use shell_commands::{
    FamilyGoToDownstreamOutcome, FamilyGoToSourceOutcome, FamilySelectOutcome, SplitToggleRequest, apply_brush_point, apply_clear_brush,
    apply_locale, apply_preview_filter, apply_theme_mode, apply_workspace_preset, collect_downstream_sheets_in_nav_order,
    execute_family_go_to_downstream, execute_family_go_to_source, execute_family_select_in_navigator, execute_family_toggle, execute_split_toggle,
    reset_workspace_layout, resolve_source_sheet_for,
};

use curvebook_doc::{ErrorCode, SheetId};
use curvebook_engine::EngineError;
use curvebook_math::SafeClamp;

use super::super::power_studio;
use super::{UiIntent, UiIntentOutcome};
use crate::UiApp;
use crate::control_io::dispatch_ui_command_as_ui;

fn created_sheet_id_from_outcome(command_id: &str, payload: &serde_json::Value) -> Option<SheetId> {
    let keys: &[&str] = match command_id {
        "sheet.createData" | "layout.create" => &["sheet_id", "new_sheet_id", "layout_sheet_id"],
        "sheet.duplicate" | "sheet.duplicateFamily" | "sheet.clonePipeline" | "sheet.extractResultTab" => {
            &["new_sheet_id", "sheet_id", "result_sheet_id"]
        }
        "graph.create" => &["graph_sheet_id", "sheet_id"],
        "analysis.run" => &["result_sheet_id", "output_sheet_id", "sheet_id"],
        "table.simulateXy"
        | "table.simulateDistributions"
        | "table.randomizeGroups"
        | "table.randomSampleRows"
        | "table.importPlateMap"
        | "table.importTidyLong"
        | "table.importCsv"
        | "table.importXlsx" => &["sheet_id", "new_sheet_id", "output_sheet_id", "result_sheet_id"],
        cmd if cmd.starts_with("transform.") => &["result_sheet_id", "output_sheet_id", "new_sheet_id", "sheet_id"],
        _ => return None,
    };
    for key in keys {
        if let Some(id_str) = payload.get(*key).and_then(serde_json::Value::as_str)
            && !id_str.trim().is_empty()
        {
            return Some(SheetId::new(id_str));
        }
    }
    None
}

pub(crate) fn finish_engine_intent_side_effects(
    app: &mut UiApp,
    command_id: &str,
    outcome: &curvebook_engine::CommandOutcome,
    prev_active_id: Option<&SheetId>,
) {
    super::finish_incremental_engine_side_effects(app, command_id, prev_active_id);
    if command_id == "layout.reorderPanel"
        && let Some(sheet_id_str) = outcome.payload.get("sheet_id").and_then(serde_json::Value::as_str)
        && let Some(old_index) = outcome.payload.get("old_index").and_then(serde_json::Value::as_u64).and_then(|v| usize::try_from(v).ok())
        && let Some(new_index) = outcome.payload.get("new_index").and_then(serde_json::Value::as_u64).and_then(|v| usize::try_from(v).ok())
    {
        let sheet_id = SheetId::new(sheet_id_str);
        app.egui_views.canvas_view.on_layout_panel_reordered(&sheet_id, old_index, new_index);
        app.egui_views.center_stage.secondary_canvas_view.on_layout_panel_reordered(&sheet_id, old_index, new_index);
    }
    if !matches!(command_id, "sheet.select" | "sheet.delete")
        && let Some(created_id) = created_sheet_id_from_outcome(command_id, &outcome.payload)
        && app.session.document().sheet_section(&created_id).is_some()
    {
        // Always navigate straight to a newly generated Result, Graph, Transform, or Simulated sheet (#39).
        if app.session.document().active_sheet_id.as_ref() != Some(&created_id) {
            let _ = app.execute_session_ui_cmd("sheet.select", serde_json::json!({ "sheet_id": created_id.as_str() }));
        }
        if app.split.enabled && prev_active_id != Some(&created_id) {
            let prev_in_primary = prev_active_id.is_some() && app.split.primary_sheet_id.as_ref() == prev_active_id;
            let prev_in_secondary = prev_active_id.is_some() && app.split.secondary_sheet_id.as_ref() == prev_active_id;
            if prev_in_primary {
                app.split.secondary_sheet_id = Some(created_id.clone());
                app.egui_views.center_stage.focused_split_pane = super::super::center_stage::SplitPaneSlot::Secondary;
            } else if prev_in_secondary {
                app.split.primary_sheet_id = Some(created_id.clone());
                app.egui_views.center_stage.focused_split_pane = super::super::center_stage::SplitPaneSlot::Primary;
            } else {
                app.sync_split_after_sheet_select(prev_active_id);
            }
        }
        app.nav.gallery.open = false;
        app.nav.welcome.open = false;
        app.egui_views.launcher_open = false;
        if command_id == "sheet.createData" {
            let initial_cell_kind = app.session.document().data_sheet(&created_id).map(|ds| {
                let has_editable_x = matches!(
                    &ds.archetype,
                    curvebook_doc::TableArchetype::Xy(xy) if !matches!(xy.x_mode, curvebook_doc::XColumnMode::GeneratedSequence { .. })
                ) || matches!(&ds.archetype, curvebook_doc::TableArchetype::Survival(_));
                (has_editable_x, ds.archetype.row_count(), ds.archetype.column_count())
            });
            if let Some((has_editable_x, rows, cols)) = initial_cell_kind {
                app.nav.active_pane = crate::workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid;
                if has_editable_x && rows > 0 {
                    app.grid.select_x_cell_for_sheet(&created_id, 0, 0);
                    app.focus_widget_id = Some(String::from("grid.xcell.0.0"));
                } else if rows > 0 && cols > 0 {
                    app.grid.select_single_for_sheet(&created_id, curvebook_tools::GridCellCoord::new(0, 0, 0));
                    app.focus_widget_id = Some(String::from("grid.cell.0.0.0"));
                }
            }
        }
        let doc = app.session.document();
        app.shell.canvas_dialogs.on_sheet_selected_with_auto_modal(doc, &created_id, false);
    }
}

fn prompt_unsaved_for_new_project(app: &mut UiApp) -> UiIntentOutcome {
    app.egui_views.app_modals.unsaved_changes_context = crate::egui_shell::app_modals::UnsavedChangesPromptContext::NewProject;
    app.egui_views.app_modals.unsaved_changes_open = true;
    UiIntentOutcome::ShellUpdated
}

fn prompt_unsaved_for_instantiate_template(app: &mut UiApp, params: serde_json::Value) -> UiIntentOutcome {
    app.egui_views.app_modals.pending_template_params = Some(params);
    app.egui_views.app_modals.unsaved_changes_context = crate::egui_shell::app_modals::UnsavedChangesPromptContext::InstantiateTemplate;
    app.egui_views.app_modals.unsaved_changes_open = true;
    UiIntentOutcome::ShellUpdated
}

fn execute_remove_graph_annotation(app: &mut UiApp, sheet_id: SheetId, removed_idx: usize) -> Result<UiIntentOutcome, EngineError> {
    let mut next_annots = app
        .session
        .document()
        .graph_sheet(&sheet_id)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("graph sheet `{}` not found", sheet_id.as_str())))?
        .spec
        .annotations
        .clone();
    let _ = next_annots
        .try_remove(removed_idx)
        .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("annotation index {removed_idx} out of range")))?;
    let outcome =
        app.execute_session_ui_cmd("graph.setSpec", serde_json::json!({ "sheet_id": sheet_id.as_str(), "spec": { "annotations": next_annots } }))?;
    app.egui_views.canvas_view.on_graph_annotation_removed(&sheet_id, removed_idx);
    app.egui_views.center_stage.secondary_canvas_view.on_graph_annotation_removed(&sheet_id, removed_idx);
    Ok(UiIntentOutcome::Engine { command_id: String::from("graph.setSpec"), outcome })
}

pub(super) fn apply_single_ui_intent(app: &mut UiApp, intent: UiIntent) -> Result<UiIntentOutcome, EngineError> {
    match intent {
        UiIntent::Exec(mut cmd) => {
            let cmd_id = cmd.command_id();
            if crate::control_io::host_routing::command_replaces_project(cmd_id, &serde_json::Value::Null) && app.session.is_dirty() {
                match cmd.as_ref() {
                    curvebook_engine::EngineCommand::ProjectNew(_) | curvebook_engine::EngineCommand::FileNew(_) => {
                        return Ok(prompt_unsaved_for_new_project(app));
                    }
                    curvebook_engine::EngineCommand::ProjectInstantiateTemplate(p) => {
                        let params = serde_json::to_value(p).unwrap_or_else(|_| serde_json::json!({}));
                        return Ok(prompt_unsaved_for_instantiate_template(app, params));
                    }
                    _ => {
                        return Err(EngineError::with_code(
                            ErrorCode::Conflict,
                            "unsaved changes exist; save or discard before replacing the current project",
                        ));
                    }
                }
            }
            let active_id = app.session.document().active_sheet_id.clone();
            super::fill_default_sheet_id_for_exec(&mut cmd, active_id.as_ref());
            let command_id = cmd.command_id().to_owned();
            let outcome = app.execute_typed(*cmd)?;
            finish_engine_intent_side_effects(app, &command_id, &outcome, active_id.as_ref());
            Ok(UiIntentOutcome::Engine { command_id, outcome })
        }
        UiIntent::EngineCommand { command_id, mut params } => {
            if crate::control_io::host_routing::command_replaces_project(&command_id, &params)
                && app.session.is_dirty()
                && params.get("force").and_then(serde_json::Value::as_bool) != Some(true)
            {
                return match command_id.as_str() {
                    "project.new" | "file.new" => Ok(prompt_unsaved_for_new_project(app)),
                    "project.instantiateTemplate" => Ok(prompt_unsaved_for_instantiate_template(app, params)),
                    _ => Err(EngineError::with_code(ErrorCode::Conflict, "unsaved changes exist; save or discard before opening another project")),
                };
            }
            let prev_active_id = app.session.document().active_sheet_id.clone();
            super::fill_default_sheet_id_for_wire(&command_id, &mut params, prev_active_id.as_ref());
            let outcome = app.execute_session_ui_cmd(&command_id, params)?;
            finish_engine_intent_side_effects(app, &command_id, &outcome, prev_active_id.as_ref());
            Ok(UiIntentOutcome::Engine { command_id, outcome })
        }
        UiIntent::EngineCommandGroup { commands } => {
            let last = app.execute_atomic_group(|app| {
                let mut last: Option<(String, curvebook_engine::CommandOutcome)> = None;
                for (command_id, params) in commands {
                    let outcome = app.execute_session_ui_cmd(&command_id, params)?;
                    last = Some((command_id, outcome));
                }
                Ok::<_, EngineError>(last)
            })?;
            Ok(match last {
                Some((command_id, outcome)) => UiIntentOutcome::Engine { command_id, outcome },
                None => UiIntentOutcome::ShellUpdated,
            })
        }
        UiIntent::UiCommand { command_id, params } => {
            if command_id == "edit.cut" {
                return modals::apply_grid_wizard_intent(app, UiIntent::GridCutSelection);
            }
            if command_id == "edit.copy" {
                return modals::apply_grid_wizard_intent(app, UiIntent::WorkspaceCopy { dpi: crate::FIGURE_CLIPBOARD_DPI });
            }
            if command_id == "edit.paste" {
                let doc = app.session.document();
                let active_id = doc.active_sheet_id.clone();
                if active_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some()) {
                    return modals::apply_grid_wizard_intent(app, UiIntent::GridPasteFromClipboard { start_coord: None });
                }
                if let Some(target_sheet_id) = crate::interaction::resolve_figure_sheet_for_shortcut(app) {
                    return modals::apply_grid_wizard_intent(app, UiIntent::CanvasPaste { target_sheet_id, anchor_pt: None });
                }
            }
            if command_id == "table.pasteTranspose" {
                return modals::apply_grid_wizard_intent(app, UiIntent::GridPasteTransposeFromClipboard { start_coord: None });
            }
            if matches!(command_id.as_str(), "ui.table.sortRowsAsc" | "ui.table.sortRowsDesc" | "ui.table.sortByRowTitles") {
                let explicit_scope = crate::control_io::host_routing::sort_rows_has_explicit_scope(Some(&params));
                if !explicit_scope && let Some(reason) = crate::menus::tooltips::sort_rows_disabled_reason(app.session.document()) {
                    return Err(EngineError::with_code(ErrorCode::Conflict, reason));
                }
                let sort_params = crate::control_io::host_routing::build_sort_rows_params(app, &command_id, Some(&params));
                let outcome = app.execute_session_ui_cmd("table.sortRows", sort_params)?;
                return Ok(UiIntentOutcome::Engine { command_id: String::from("table.sortRows"), outcome });
            }
            let result = dispatch_ui_command_as_ui(app, &command_id, &params)?;
            Ok(UiIntentOutcome::Ui { command_id, result })
        }
        UiIntent::SetTheme(mode) => {
            shell_commands::apply_theme_mode(app, mode);
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetLocale(locale) => {
            shell_commands::apply_locale(app, &locale);
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetNumberFormat(pref) => {
            shell_commands::apply_number_format(app, pref);
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetUiScale(scale) => {
            let clamped = if scale.is_finite() { scale.clamp_or_lo(0.75, 3.0) } else { 1.0 };
            app.theme.ui_scale = clamped;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SelectGridCell { sheet_id, coord } => {
            let target_sheet = sheet_id.or_else(|| app.document().active_sheet_id.clone());
            if let Some(sid) = target_sheet {
                app.grid.select_single_for_sheet(&sid, coord);
            }
            app.focus_widget_id = Some(format!("grid.cell.{}.{}.{}", coord.row, coord.col, coord.subcol));
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SelectXCell { sheet_id, row, subcol } => {
            app.grid.select_x_cell_for_sheet(&sheet_id, row, subcol);
            app.focus_widget_id = Some(format!("grid.xcell.{row}.{subcol}"));
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SelectXRange { sheet_id, anchor, active } => {
            let max_row = app.document().data_sheet(&sheet_id).map_or(usize::MAX, |ds| ds.archetype.row_count().saturating_sub(1));
            let r0 = anchor.0.min(active.0).min(max_row);
            let r1 = anchor.0.max(active.0).min(max_row);
            let rows: Vec<usize> = (r0..=r1).take(4_096).collect();
            app.grid.select_x_range_for_sheet(&sheet_id, anchor, active, rows);
            app.focus_widget_id = Some(format!("grid.xcell.{}.{}", active.0, active.1));
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::ExtendGridSelection { sheet_id, coord } => {
            let mut grid = std::mem::take(&mut app.grid);
            let target_id = sheet_id.or_else(|| app.document().active_sheet_id.clone());
            let brushed_sheet = if let Some(target_id) = target_id
                && let Some(ds) = app.document().data_sheet(&target_id)
            {
                grid.extend_shift_range(ds, coord);
                Some(target_id)
            } else {
                None
            };
            app.grid = grid;
            if let Some(active_id) = brushed_sheet {
                app.sync_brush_from_grid_selection(&active_id);
            }
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::ToggleGridCell { sheet_id, coord } => {
            let mut grid = std::mem::take(&mut app.grid);
            let target_id = sheet_id.or_else(|| app.document().active_sheet_id.clone());
            let brushed_sheet = if let Some(target_id) = target_id
                && let Some(ds) = app.document().data_sheet(&target_id)
            {
                grid.toggle_cmd_selection(ds, coord);
                Some(target_id)
            } else {
                None
            };
            app.grid = grid;
            if let Some(active_id) = brushed_sheet {
                app.sync_brush_from_grid_selection(&active_id);
            }
            app.focus_widget_id = Some(format!("grid.cell.{}.{}.{}", coord.row, coord.col, coord.subcol));
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetRowTitlesCollapsed { collapsed } => {
            let _ = crate::control_io::ui_commands::apply_row_titles_collapsed(app, Some(collapsed))?;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::DialogWidgetClick { widget_id } => {
            let result = super::super::dialog_actions::apply_dialog_widget_click(app, &widget_id)?;
            Ok(UiIntentOutcome::Ui { command_id: format!("dialog.widget:{widget_id}"), result })
        }
        UiIntent::DialogButtonAction { action } => {
            if super::super::dialog_actions::is_stale_gui_dialog_action(app, &action) {
                return Ok(UiIntentOutcome::ShellUpdated);
            }
            let result = super::super::dialog_actions::execute_dialog_button_action(app, &action)?;
            if !power_studio::is_power_studio_dialog_active(app) {
                power_studio::reset_results_transient_state(&mut app.egui_views.power_studio);
            }
            Ok(UiIntentOutcome::Ui { command_id: format!("dialog.button:{action}"), result: Some(result) })
        }
        UiIntent::SetTextFieldBuffer { widget_id, text } => {
            app.interaction.text_field_buffers.insert(widget_id.clone(), crate::interaction::TextFieldEditState::new(text, false));
            Ok(UiIntentOutcome::Ui { command_id: format!("textbox.sync:{widget_id}"), result: None })
        }
        UiIntent::OpenProjectFile { .. } => Ok(UiIntentOutcome::ShellUpdated),
        UiIntent::ClearRecentItems => {
            app.clear_recent_items();
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::CopyResultTable { sheet_id, force_full } => {
            let outcome = crate::dialogs_canvas::copy_result_table_to_clipboard(app, sheet_id.as_str(), force_full);
            Ok(UiIntentOutcome::Ui { command_id: outcome.command_id.unwrap_or(outcome.action), result: outcome.command_result })
        }
        UiIntent::SetFloatingNotePosition { sheet_id, note_id, pos_pt } => {
            if !pos_pt[0].is_finite() || !pos_pt[1].is_finite() {
                return Err(EngineError::with_code(ErrorCode::Conflict, "floating note position must be finite"));
            }
            let clamped = [pos_pt[0].clamp_or_lo(0.0, 2400.0) as f32, pos_pt[1].clamp_or_lo(0.0, 2400.0) as f32];
            let key = (sheet_id, note_id);
            app.egui_views.center_stage.note_positions_pt.insert(key.clone(), clamped);
            app.egui_views.center_stage.focused_floating_note_id = Some(key);
            app.nav.active_pane = crate::workspace_nav::ActiveWorkspacePane::FloatingNotes;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::ToggleFloatingNoteCollapsed { sheet_id, note_id } => {
            let doc_min = crate::workspace_nav::sheet_floating_notes(app.document(), &sheet_id)
                .iter()
                .find(|n| n.id.as_str() == note_id)
                .is_some_and(|n| n.minimized);
            let key = (sheet_id, note_id);
            let cur = app.nav.floating_notes_collapsed.get(&key).copied().unwrap_or(doc_min);
            let next = !cur;
            app.nav.floating_notes_collapsed.insert(key.clone(), next);
            app.egui_views.center_stage.note_collapsed.insert(key.clone(), next);
            app.egui_views.center_stage.focused_floating_note_id = Some(key);
            app.nav.active_pane = crate::workspace_nav::ActiveWorkspacePane::FloatingNotes;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::RequestDeleteSheet { sheet_id } => {
            let doc = app.session.document();
            let Some((_, confirm)) =
                super::super::leading_dock::build_delete_confirm_state(doc, std::slice::from_ref(&sheet_id), app.mutation_seq(), &app.locale)
            else {
                return Ok(UiIntentOutcome::ShellUpdated);
            };
            if !confirm.dependents.is_empty() || !confirm.affected_surviving.is_empty() {
                app.egui_views.leading_dock.delete_confirm = Some(confirm);
                Ok(UiIntentOutcome::ShellUpdated)
            } else {
                // `I4.5`: Leaf sheet with zero downstream dependents executes immediately with full Undo.
                let deleted_title = confirm.title;
                let target_id = confirm.sheet_id;
                let outcome = app.execute_session_ui_cmd("sheet.delete", serde_json::json!({ "sheet_id": target_id.as_str(), "cascade": false }))?;
                app.canvas_dialogs.publish_notice(
                    crate::dialogs_canvas::NoticeSeverity::Info,
                    format!("Deleted sheet \"{deleted_title}\"."),
                    Some(String::from("Use Edit \u{203a} Undo to restore it.")),
                    None,
                );
                Ok(UiIntentOutcome::Engine { command_id: String::from("sheet.delete"), outcome })
            }
        }
        UiIntent::RequestDeleteSheets { sheet_ids } => {
            let doc = app.session.document();
            let Some((plan, confirm)) = super::super::leading_dock::build_delete_confirm_state(doc, &sheet_ids, app.mutation_seq(), &app.locale)
            else {
                return Ok(UiIntentOutcome::ShellUpdated);
            };
            if !confirm.dependents.is_empty() || !confirm.affected_surviving.is_empty() {
                app.egui_views.leading_dock.delete_confirm = Some(confirm);
                Ok(UiIntentOutcome::ShellUpdated)
            } else {
                let count = plan.deleted_sheets.len();
                let single_title = confirm.title;
                let roots = confirm.sheet_ids;
                let last = app.execute_atomic_group(|app| {
                    let mut last: Option<curvebook_engine::CommandOutcome> = None;
                    for id in &roots {
                        let outcome = app.execute_session_ui_cmd("sheet.delete", serde_json::json!({ "sheet_id": id.as_str(), "cascade": true }))?;
                        last = Some(outcome);
                    }
                    Ok::<_, EngineError>(last)
                })?;
                let notice = if count <= 1 { format!("Deleted sheet \"{single_title}\".") } else { format!("Deleted {count} sheets.") };
                app.canvas_dialogs.publish_notice(
                    crate::dialogs_canvas::NoticeSeverity::Info,
                    notice,
                    Some(String::from("Use Edit \u{203a} Undo to restore.")),
                    None,
                );
                Ok(match last {
                    Some(outcome) => UiIntentOutcome::Engine { command_id: String::from("sheet.delete"), outcome },
                    None => UiIntentOutcome::ShellUpdated,
                })
            }
        }
        UiIntent::ClearHookPickerSearch => {
            app.canvas_dialogs.hook_picker.search_query.clear();
            app.interaction.text_field_buffers.remove("hook.search_input");
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::RemoveGraphAnnotation { sheet_id, removed_idx } => execute_remove_graph_annotation(app, sheet_id, removed_idx),
        UiIntent::AnalyzePicker(action) => super::stat_params::apply_analyze_picker_intent(app, action),
        UiIntent::StatParams(action) => super::stat_params::apply_stat_params_intent(app, action),
        UiIntent::FitUserEquation(action) => crate::egui_shell::fit_modal::apply_fit_user_equation_intent(app, action),
        other => workspace::apply_shell_workspace_intent(app, other),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::apply_single_ui_intent;
    use crate::UiApp;
    use crate::egui_shell::UiIntent;
    use crate::egui_shell::app_modals::{UnsavedChangesPromptContext, UnsavedCloseAction};

    #[test]
    fn instantiate_template_prompts_when_project_has_unsaved_edits_cb1864() {
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", json!({ "title": "Unsaved Work", "kind": "column", "cols": 1, "rows": 2 })).expect("dirty project");
        assert!(app.session.is_dirty());

        let tpl_params = json!({ "template_id": "dose_response_4pl" });
        let _ = apply_single_ui_intent(
            &mut app,
            UiIntent::EngineCommand { command_id: String::from("project.instantiateTemplate"), params: tpl_params.clone() },
        )
        .expect("prompt");
        assert!(app.egui_views.app_modals.unsaved_changes_open, "dirty project must prompt before template instantiation");
        assert_eq!(app.egui_views.app_modals.unsaved_changes_context, UnsavedChangesPromptContext::InstantiateTemplate);
        assert_eq!(app.document().data_sheets.len(), 1, "unsaved project must remain intact while prompt is open");

        // Save on an untitled dirty project defers to host Save As and MUST preserve pending_template_params.
        let _ = apply_single_ui_intent(&mut app, UiIntent::ResolveUnsavedChanges { action: UnsavedCloseAction::Save }).expect("save untitled");
        assert_eq!(app.egui_views.app_modals.pending_template_params, Some(tpl_params.clone()));
        assert_eq!(app.egui_views.app_modals.pending_unsaved_context, Some(UnsavedChangesPromptContext::InstantiateTemplate));
        assert_eq!(app.egui_views.app_modals.pending_unsaved_action, Some(UnsavedCloseAction::Save));
        assert_eq!(app.document().data_sheets.len(), 1);

        // Cancel clears pending_template_params and leaves the dirty project intact.
        app.egui_views.app_modals.unsaved_changes_open = true;
        app.egui_views.app_modals.unsaved_changes_context = UnsavedChangesPromptContext::InstantiateTemplate;
        let _ = apply_single_ui_intent(&mut app, UiIntent::ResolveUnsavedChanges { action: UnsavedCloseAction::Cancel }).expect("cancel");
        assert!(!app.egui_views.app_modals.unsaved_changes_open);
        assert_eq!(app.egui_views.app_modals.pending_template_params, None);
        assert_eq!(app.document().data_sheets.len(), 1);
    }

    #[test]
    fn saving_preferences_does_not_reapply_stale_ui_scale_cb1869() {
        let mut app = UiApp::new();
        let _ = apply_single_ui_intent(&mut app, UiIntent::OpenPreferences { category: None }).expect("open prefs 1");
        app.egui_views.app_modals.preferences.ui_scale_spinner.last_committed_value = Some(150.0);
        let _ = apply_single_ui_intent(&mut app, UiIntent::ClosePreferences { save: true }).expect("save prefs 1");
        assert!((app.ui_scale() - 1.5).abs() < 1e-3);

        // User resets zoom via shortcut, then re-opens Preferences and saves without touching scale.
        let _ = app.set_ui_scale(1.0);
        let _ = apply_single_ui_intent(&mut app, UiIntent::OpenPreferences { category: None }).expect("open prefs 2");
        let _ = apply_single_ui_intent(&mut app, UiIntent::ClosePreferences { save: true }).expect("save prefs 2");
        assert!((app.ui_scale() - 1.0).abs() < 1e-3, "stale 150% scale must not come back, got {}", app.ui_scale());
    }
}

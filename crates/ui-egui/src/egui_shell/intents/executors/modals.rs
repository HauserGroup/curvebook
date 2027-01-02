//! Modal dialog state, import/manage-variables wizard, preferences, and unsaved-changes intent
//! executors.

use curvebook_doc::{ErrorCode, SheetId};
use curvebook_engine::EngineError;
use curvebook_math::SafeClamp;

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, subcolumn_mode_wire_params};
use crate::egui_shell::intents::{UiIntent, UiIntentOutcome};
use crate::egui_shell::{dialog_actions, import_wizard, power_studio};

use super::{clipboard, find_replace, plate_map, workspace};

pub(super) fn apply_modal_and_wizard_intent(app: &mut UiApp, intent: UiIntent) -> Result<UiIntentOutcome, EngineError> {
    match intent {
        UiIntent::CloseAllModals => {
            app.import_warnings.panel_open = false;
            app.close_command_palette();
            app.canvas_dialogs.close_dialog();
            app.grid.variables_dialog.open = false;
            app.grid.import.open = false;
            app.egui_views.transform_modals.open_kind = None;
            app.egui_views.app_modals.close_all();
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetRetargetSelectedDatasets { cols } => {
            app.canvas_dialogs.change_data.selected_data_sets = cols;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::UpdateImportReshapeState(state) => {
            app.grid.import_reshape = *state;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetImportReshapePlateValuesText { text, ensure_default_roles } => {
            let parsed = app
                .grid
                .import_reshape
                .parse_plate_values_text(&text, &app.locale_preset)
                .map_err(|msg| EngineError::with_code(ErrorCode::BadInput, msg))?;
            app.grid.import_reshape.plate_values = parsed;
            if ensure_default_roles {
                let is_384 = app.grid.import_reshape.mode == crate::grid_view::ImportReshapeMode::Plate384;
                let expected = if is_384 { 384 } else { 96 };
                if app.grid.import_reshape.plate_roles.len() != expected {
                    app.grid.import_reshape.plate_roles = import_wizard::default_plate_roles(is_384, false);
                }
            }
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetConvertArchetypeTarget { target_kind } => {
            let mut working = app.canvas_dialogs.convert_archetype.clone();
            let prev_target = working.target_kind;
            working.set_target_kind(target_kind);
            if (working.target_kind != prev_target || !working.preview_ready)
                && let Some(intent) = working.preview_intent()
            {
                let out = app.execute_session_ui_cmd(&intent.command_id, intent.params)?;
                working.apply_preview_payload(&out.payload);
            }
            app.canvas_dialogs.convert_archetype = working;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetConvertArchetypeSubcolumnMode { target_mode } => {
            let mut working = app.canvas_dialogs.convert_archetype.clone();
            let prev_mode = working.target_subcolumn_mode;
            working.set_target_subcolumn_mode(target_mode);
            if (working.target_subcolumn_mode != prev_mode || !working.preview_ready)
                && let Some(intent) = working.preview_intent()
            {
                let out = app.execute_session_ui_cmd(&intent.command_id, intent.params)?;
                working.apply_preview_payload(&out.payload);
            }
            app.canvas_dialogs.convert_archetype = working;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::RequestTableSubcolumnMode { sheet_id, target_mode } => workspace::request_table_subcolumn_mode(app, sheet_id, target_mode),
        UiIntent::ConfirmTableSubcolumnMode { sheet_id } => {
            let pending = app.egui_views.trailing_studio.pending_subcolumn_confirm.take();
            let Some(pending) = pending.filter(|p| p.sheet_id == sheet_id) else {
                return Ok(UiIntentOutcome::ShellUpdated);
            };
            if pending.mutation_seq != app.mutation_seq() {
                return workspace::request_table_subcolumn_mode(app, pending.sheet_id, pending.target_mode);
            }
            let commit_params = subcolumn_mode_wire_params(&pending.sheet_id, pending.target_mode, true, false);
            let outcome = app.execute_command("table.setSubcolumnMode", commit_params)?;
            Ok(UiIntentOutcome::Engine { command_id: String::from("table.setSubcolumnMode"), outcome })
        }
        UiIntent::SetExcludeWithReason { reason_tag, note } => {
            if let Some(tag) = reason_tag {
                app.canvas_dialogs.exclude_with_reason.reason_tag = tag;
            }
            if let Some(n) = note {
                app.canvas_dialogs.exclude_with_reason.note = n;
            }
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::UpdateFormatSelectedPointsState(state) => {
            app.canvas_dialogs.format_points = *state;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::UpdateInsertModelEquationState(state) => {
            app.canvas_dialogs.insert_model_equation = *state;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetCommandPaletteQuery { query } => {
            app.canvas_dialogs.command_palette.query = query;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetCommandPaletteSelection { selected_index } => {
            app.canvas_dialogs.command_palette.selected_index = selected_index;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetHookPickerSearch { query } => {
            app.canvas_dialogs.hook_picker.search_query = query;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SetCheckpointsDraft { name, note } => {
            if let Some(n) = name {
                app.canvas_dialogs.checkpoints.name_draft = n;
            }
            if let Some(nt) = note {
                app.canvas_dialogs.checkpoints.note_draft = nt;
            }
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::OpenManageVariables { .. }
        | UiIntent::SelectManageVarColumn { .. }
        | UiIntent::StageManageVarRecode { .. }
        | UiIntent::ClearManageVarRecodes
        | UiIntent::ApplyManageVarRecodes { .. }
        | UiIntent::ApplyManageVarOrder { .. }
        | UiIntent::CloseManageVariables
        | UiIntent::CancelManageVariables { .. }
        | UiIntent::OpenImportWizard { .. }
        | UiIntent::UpdateImportWizard(_)
        | UiIntent::PasteClipboardIntoImportReshape
        | UiIntent::CloseImportWizard
        | UiIntent::RequestSpreadsheetImport(_)
        | UiIntent::UpdateImportDataPreview(_)
        | UiIntent::LoadImportDataPreviewPath { .. }
        | UiIntent::CommitImportDataPreview
        | UiIntent::OpenPlateMapFromImportPreview
        | UiIntent::CloseImportDataPreview
        | UiIntent::SavePlateMapFile { .. }
        | UiIntent::LoadPlateMapFile { .. }
        | UiIntent::LoadPlateLayoutFromSheet { .. }
        | UiIntent::ApplyPlateGridsText { .. }
        | UiIntent::OpenTransformModal { .. }
        | UiIntent::CloseTransformModal
        | UiIntent::GridCopySelection
        | UiIntent::GridCutSelection
        | UiIntent::GridPasteFromClipboard { .. }
        | UiIntent::GridPasteTransposeFromClipboard { .. }
        | UiIntent::PasteXCellText { .. }
        | UiIntent::WorkspaceCopy { .. }
        | UiIntent::CanvasPaste { .. }
        | UiIntent::PasteImageFromClipboard { .. } => apply_grid_wizard_intent(app, intent),
        UiIntent::SetAnalyzeQuery { .. }
        | UiIntent::SetAnalyzeSelectedDatasets { .. }
        | UiIntent::SetEditParamsDraft { .. }
        | UiIntent::SetEditParamsActiveTab { .. }
        | UiIntent::SetEditParamsConfidence { .. }
        | UiIntent::SelectRetargetSource { .. }
        | UiIntent::SelectHookConstant { .. }
        | UiIntent::UnlinkHookConstant
        | UiIntent::UpdatePowerWizardState(_)
        | UiIntent::CommitPowerWizard { .. }
        | UiIntent::UpdateChangeGraphTypeState(_)
        | UiIntent::UpdateBubblePlotState(_)
        | UiIntent::UpdatePairwiseState(_)
        | UiIntent::UpdatePageLayoutState(_)
        | UiIntent::UpdateExportFigureState(_)
        | UiIntent::UpdateExportPptxState(_)
        | UiIntent::UpdateExportDocxState(_)
        | UiIntent::SaveExportFigureDefault
        | UiIntent::RestoreExportFigureDefaults
        | UiIntent::SaveImportWizardPreset(_)
        | UiIntent::UpdatePrintDialogState(_)
        | UiIntent::UpdateCreateGraphState(_)
        | UiIntent::UpdateEqualizeScalingState(_)
        | UiIntent::UpdateFormatEmbeddedTableState(_)
        | UiIntent::UpdateFormatImageState(_)
        | UiIntent::UpdateApplyStyleState(_)
        | UiIntent::UpdateApplyPipelineState(_)
        | UiIntent::BrowseDonorProjectFile { .. }
        | UiIntent::LoadDonorProjectFile { .. }
        | UiIntent::ClearDonorProjectFile { .. }
        | UiIntent::UpdateRandomizeGroupsState(_)
        | UiIntent::UpdateRandomSampleRowsState(_)
        | UiIntent::UpdateSimulateDistributionsState(_)
        | UiIntent::SyncResultSelection { .. }
        | UiIntent::SetGallerySelection { .. }
        | UiIntent::SetGalleryViewOptions { .. }
        | UiIntent::OpenExportFigure { .. }
        | UiIntent::OpenPrintForSheets { .. }
        | UiIntent::OpenCsvExportForSheets { .. }
        | UiIntent::PlaceSelectedOntoNewLayout { .. } => apply_modal_state_intent(app, intent),
        UiIntent::OpenPreferences { .. }
        | UiIntent::ClosePreferences { .. }
        | UiIntent::SetShortcutBinding { .. }
        | UiIntent::ResetShortcutBinding { .. }
        | UiIntent::UpdatePreferencesDraft(_)
        | UiIntent::ResolveUnsavedChanges { .. }
        | UiIntent::ResolveWriteConflict { .. }
        | UiIntent::ResolveRecoveryPrompt { .. }
        | UiIntent::OpenFindReplace { .. }
        | UiIntent::CloseFindReplace
        | UiIntent::CloseShellActionModal
        | UiIntent::ToggleDecimalFormatPopover { .. }
        | UiIntent::CloseDecimalFormatPopover
        | UiIntent::ToggleInsertColRowsPopover { .. }
        | UiIntent::ExecuteFindReplace { .. }
        | UiIntent::CopyImportWarnings
        | UiIntent::UpdateCsvExportOptions(_) => apply_app_modal_intent(app, intent),
        UiIntent::OpenPaletteWithQuery { .. }
        | UiIntent::OpenAnalyzeWithCatalog { .. }
        | UiIntent::OpenFitWithEquation { .. }
        | UiIntent::JumpToDataColumn { .. }
        | UiIntent::OpenSheetFind
        | UiIntent::CloseSheetFind
        | UiIntent::RecordSearchRecent(_) => find_replace::apply_search_and_find_intent(app, intent),
        _ => Ok(UiIntentOutcome::ShellUpdated),
    }
}

pub(super) fn apply_grid_wizard_intent(app: &mut UiApp, intent: UiIntent) -> Result<UiIntentOutcome, EngineError> {
    match intent {
        UiIntent::OpenManageVariables { sheet_id, column } => {
            if app.egui_views.manage_vars_modal.target_sheet_id.as_ref() != Some(&sheet_id) {
                app.egui_views.manage_vars_modal.clear_transient_drafts();
            }
            app.egui_views.manage_vars_modal.target_sheet_id = Some(sheet_id.clone());
            if let Some(ds) = app.session.document().data_sheet(&sheet_id).cloned() {
                let col = column.unwrap_or(0).min(ds.archetype.column_count().saturating_sub(1));
                app.grid.variables_dialog.open_for_column(&ds, col);
            } else {
                app.grid.variables_dialog.open = true;
            }
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SelectManageVarColumn { sheet_id, column } => {
            app.egui_views.manage_vars_modal.target_sheet_id = Some(sheet_id.clone());
            if let Some(ds) = app.session.document().data_sheet(&sheet_id).cloned() {
                let col = column.min(ds.archetype.column_count().saturating_sub(1));
                app.grid.variables_dialog.open_for_column(&ds, col);
            }
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::StageManageVarRecode { from, to } => {
            app.grid.variables_dialog.add_recode_mapping(from, to);
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::ClearManageVarRecodes => {
            app.grid.variables_dialog.recode_mappings.clear();
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::ApplyManageVarRecodes { sheet_id } => {
            if let Some(tool_intent) = app.grid.variables_dialog.build_recode_command(&sheet_id) {
                let outcome = app.execute_session_ui_cmd(&tool_intent.command_id, tool_intent.params)?;
                app.grid.variables_dialog.recode_mappings.clear();
                if let Some(ds) = app.session.document().data_sheet(&sheet_id).cloned() {
                    app.grid.variables_dialog.sync_from_sheet(&ds);
                }
                return Ok(UiIntentOutcome::Engine { command_id: tool_intent.command_id, outcome });
            }
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::ApplyManageVarOrder { sheet_id, column, order, reference_level } => {
            if let Some(ds) = app.session.document().data_sheet(&sheet_id).cloned() {
                app.grid.variables_dialog.set_level_order(order.clone(), Some(&ds));
            }
            let params = serde_json::json!({
                "sheet_id": sheet_id.as_str(),
                "col": column,
                "order_spec": order,
                "reference_level": reference_level,
            });
            let outcome = app.execute_session_ui_cmd("table.setCategoricalOrder", params)?;
            if let Some(ds) = app.session.document().data_sheet(&sheet_id).cloned() {
                app.grid.variables_dialog.sync_from_sheet(&ds);
            }
            Ok(UiIntentOutcome::Engine { command_id: String::from("table.setCategoricalOrder"), outcome })
        }
        UiIntent::CloseManageVariables => {
            app.grid.variables_dialog.open = false;
            app.egui_views.manage_vars_modal.target_sheet_id = None;
            app.egui_views.manage_vars_modal.clear_transient_drafts();
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::CancelManageVariables { revert_steps } => {
            for _ in 0..revert_steps {
                let _ = app.execute_typed(curvebook_engine::EngineCommand::EditUndo(curvebook_engine::cmd::edit::EmptyEditParams {}));
            }
            app.grid.variables_dialog.recode_mappings.clear();
            app.grid.variables_dialog.open = false;
            app.egui_views.manage_vars_modal.target_sheet_id = None;
            app.egui_views.manage_vars_modal.clear_transient_drafts();
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::OpenImportWizard { origin, is_live_link, target_sheet_id } => {
            let target = target_sheet_id
                .or_else(|| app.session.document().active_sheet_id.as_ref().filter(|id| app.session.document().data_sheet(id).is_some()).cloned());
            let anchor: Option<curvebook_doc::CellCoord> = target.as_ref().and_then(|sid| app.grid.paste_anchor_for_sheet(sid)).map(Into::into);
            app.shell.grid.import.open_wizard(origin, is_live_link, target, app.session.path_policy().clone());
            if let Some(coord) = anchor {
                app.shell.grid.import.placement.anchor = coord;
            }
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::UpdateImportWizard(wizard) => {
            app.grid.import = *wizard;
            app.grid.import.path_policy = app.session.path_policy().clone();
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::PasteClipboardIntoImportReshape => {
            let Some(clip) = app.read_paste_text().map_err(|err| super::clipboard::clipboard_read_error(&err))? else {
                return Ok(UiIntentOutcome::ShellUpdated);
            };
            if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ImportReshape) || app.grid.import_reshape.open {
                if app.grid.import_reshape.mode == crate::grid_view::ImportReshapeMode::TidyLongPivot {
                    app.grid.import_reshape.tidy_csv = clip;
                    app.egui_views.import_wizard.tidy.tidy_csv_draft = app.grid.import_reshape.tidy_csv.clone();
                } else {
                    let parsed = app
                        .grid
                        .import_reshape
                        .parse_plate_values_text(&clip, &app.locale_preset)
                        .map_err(|msg| EngineError::with_code(ErrorCode::BadInput, msg))?;
                    app.grid.import_reshape.plate_values = parsed;
                    let expected = if app.grid.import_reshape.mode == crate::grid_view::ImportReshapeMode::Plate384 { 384 } else { 96 };
                    if app.grid.import_reshape.plate_roles.len() != expected {
                        app.grid.import_reshape.plate_roles = import_wizard::default_plate_roles(expected == 384, false);
                    }
                    app.egui_views.import_wizard.plate.values_draft = app.grid.import_reshape.format_plate_values_text(&app.locale_preset);
                }
            } else if app.grid.import.open {
                app.grid.import.apply_pasted_clipboard_text(clip.clone());
                app.egui_views.import_wizard.wizard.raw_source_draft = clip;
            }
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::CloseImportWizard => {
            app.grid.import.close_wizard();
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::RequestSpreadsheetImport(request) => {
            app.open_spreadsheet_import_request(&request).map_err(|msg| EngineError::with_code(ErrorCode::BadInput, msg))?;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::UpdateImportDataPreview(state) => {
            let mut next = *state;
            next.path_policy = app.session.path_policy().clone();
            app.grid.import = next;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::LoadImportDataPreviewPath { path } => {
            let policy = app.session.path_policy().clone();
            let has_content = app.document().total_sheet_count() > 0 || app.session.is_dirty();
            match app.grid.import.load_from_path(&path, &policy, has_content) {
                Ok(()) => {
                    app.grid.import.load_error = None;
                }
                Err(err) => {
                    app.grid.import.file_path = path;
                    app.grid.import.load_error = Some(err);
                    app.grid.import.touch();
                }
            }
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::CommitImportDataPreview => {
            if app.grid.import.destination == crate::import_state::SpreadsheetImportDestination::OpenAsNewProject && app.session.is_dirty() {
                app.egui_views.app_modals.unsaved_changes_context =
                    crate::egui_shell::app_modals::UnsavedChangesPromptContext::ImportDataOpenAsNewProject;
                app.egui_views.app_modals.unsaved_changes_open = true;
                return Ok(UiIntentOutcome::ShellUpdated);
            }
            crate::import_state::commit_spreadsheet_import_preview(app)
        }
        UiIntent::OpenPlateMapFromImportPreview => {
            crate::import_state::open_plate_map_editor_from_import_preview(app);
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::CloseImportDataPreview => {
            if app.canvas_dialogs.active_dialog == ActiveDialog::ImportDataPreview {
                app.canvas_dialogs.active_dialog = ActiveDialog::None;
                app.grid.import.column_roles.clear();
            }
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::SavePlateMapFile { path } => plate_map::execute_save_plate_map_file(app, &path),
        UiIntent::LoadPlateMapFile { path } => plate_map::execute_load_plate_map_file(app, &path),
        UiIntent::LoadPlateLayoutFromSheet { layout_sheet_id, x_grid_sheet_id, blank_labels, positive_control_labels } => {
            plate_map::execute_load_plate_layout_from_sheet(app, &layout_sheet_id, x_grid_sheet_id.as_ref(), blank_labels, positive_control_labels)
        }
        UiIntent::ApplyPlateGridsText { label_grid_text, x_grid_text, blank_labels, positive_control_labels } => {
            plate_map::execute_apply_plate_grids_text(app, &label_grid_text, &x_grid_text, blank_labels, positive_control_labels)
        }
        UiIntent::OpenTransformModal { sheet_id, kind } => {
            app.egui_views.transform_modals.open_kind = Some(kind);
            app.egui_views.transform_modals.target_sheet_id = Some(sheet_id);
            app.egui_views.transform_modals.synced_standalone_key = None;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::CloseTransformModal => {
            app.egui_views.transform_modals.open_kind = None;
            app.egui_views.transform_modals.synced_standalone_key = None;
            Ok(UiIntentOutcome::ShellUpdated)
        }
        UiIntent::GridCopySelection => clipboard::execute_grid_clipboard_copy(app, false),
        UiIntent::GridCutSelection => clipboard::execute_grid_clipboard_copy(app, true),
        UiIntent::GridPasteFromClipboard { start_coord } => clipboard::execute_grid_clipboard_paste_with_transpose(app, start_coord, false),
        UiIntent::GridPasteTransposeFromClipboard { start_coord } => clipboard::execute_grid_clipboard_paste_with_transpose(app, start_coord, true),
        UiIntent::PasteXCellText { sheet_id, x_row, x_subcol, text } => {
            let res = crate::grid_view::paste_text_into_active_x_cell(app, &sheet_id, x_row, x_subcol, &text)?;
            Ok(UiIntentOutcome::Ui { command_id: String::from("table.paste"), result: Some(res) })
        }
        UiIntent::WorkspaceCopy { dpi } => clipboard::execute_workspace_copy(app, dpi),
        UiIntent::CanvasPaste { target_sheet_id, anchor_pt } => clipboard::execute_canvas_paste(app, &target_sheet_id, anchor_pt),
        UiIntent::PasteImageFromClipboard { target_sheet_id, anchor_pt } => {
            clipboard::execute_paste_image_from_clipboard(app, &target_sheet_id, anchor_pt)
        }
        _ => Ok(UiIntentOutcome::ShellUpdated),
    }
}

fn sync_edit_params_from_power_wizard(app: &mut UiApp) {
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }) {
        return;
    }
    if let Some(spec) = &mut app.shell.canvas_dialogs.edit_params.draft
        && let curvebook_doc::AnalysisKind::PowerAnalysis(ref existing) = spec.kind
    {
        let info_id = existing.info_sheet_id.clone();
        spec.update_kind(curvebook_doc::AnalysisKind::PowerAnalysis(app.shell.canvas_dialogs.power_wizard.to_doc_spec(info_id)));
    }
}

struct KmDraftMultiplicitySnapshot {
    method: curvebook_doc::MultiplicityMethod,
    mv_group_column: Option<usize>,
    mv_group_columns: Vec<usize>,
    selected_data_sets: Vec<usize>,
}

fn km_draft_multiplicity_snapshot(spec: &curvebook_doc::AnalysisSpec) -> Option<KmDraftMultiplicitySnapshot> {
    match &spec.kind {
        curvebook_doc::AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier {
            multiplicity,
            mv_group_column,
            mv_group_columns,
            ..
        }) => Some(KmDraftMultiplicitySnapshot {
            method: multiplicity.method,
            mv_group_column: *mv_group_column,
            mv_group_columns: mv_group_columns.clone(),
            selected_data_sets: spec.selected_data_sets.clone(),
        }),
        _ => None,
    }
}

fn apply_modal_state_intent(app: &mut UiApp, intent: UiIntent) -> Result<UiIntentOutcome, EngineError> {
    match intent {
        UiIntent::SetAnalyzeQuery { query } => {
            let q_lc = query.trim().to_ascii_lowercase();
            let aliases = crate::egui_shell::stats_modals::search_alias_entry_ids(&q_lc);
            app.canvas_dialogs.analyze.set_search_query_with_aliases(query, aliases);
        }
        UiIntent::SetAnalyzeSelectedDatasets { cols } => {
            app.canvas_dialogs.analyze.selected_data_sets = cols;
            if let Some(src_id) = app.canvas_dialogs.analyze.source_sheet_id.clone()
                && let Some(ds) = app.session.document().resolve_source_data_sheet(&src_id).cloned()
            {
                app.canvas_dialogs.analyze.sync_km_default_multiplicity(&ds);
            }
            if app.canvas_dialogs.analyze.factorial_three_way
                && !crate::modal_predicates::evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "analyze.factorial.three_way").enabled
            {
                app.canvas_dialogs.analyze.factorial_three_way = false;
            }
        }
        UiIntent::SetEditParamsDraft { spec } => {
            let prev_km = app.canvas_dialogs.edit_params.draft.as_ref().and_then(km_draft_multiplicity_snapshot);
            let next_km = km_draft_multiplicity_snapshot(&spec);
            app.canvas_dialogs.edit_params.draft = Some(*spec);
            app.canvas_dialogs.edit_params.sync_rule_flags_from_kind();
            if let (Some(prev), Some(next)) = (prev_km, next_km) {
                if prev.method != next.method {
                    app.canvas_dialogs.edit_params.km_multiplicity_explicit = true;
                } else if prev.mv_group_column != next.mv_group_column
                    || prev.mv_group_columns != next.mv_group_columns
                    || prev.selected_data_sets != next.selected_data_sets
                {
                    app.shell.canvas_dialogs.edit_params.sync_pending_km_default_multiplicity(app.session.document());
                }
            }
        }
        UiIntent::SetEditParamsActiveTab { tab } => {
            app.canvas_dialogs.edit_params.active_tab = tab;
        }
        UiIntent::SetEditParamsConfidence { level } => {
            // Also moves the familywise alpha, which must equal `1 - confidence` outside FDR methods.
            if app.canvas_dialogs.edit_params.draft.is_some() {
                app.canvas_dialogs.edit_params.set_confidence_percent(level.percent()).map_err(|e| EngineError::new(e.to_string()))?;
            }
        }
        UiIntent::SelectRetargetSource { target_data_sheet_id } => {
            app.canvas_dialogs.change_data.select_target(&target_data_sheet_id).map_err(EngineError::new)?;
        }
        UiIntent::SelectHookConstant { index } => {
            app.canvas_dialogs.hook_picker.selected_index = index;
        }
        UiIntent::UnlinkHookConstant => {
            app.canvas_dialogs.hook_picker.selected_index = None;
        }
        UiIntent::UpdatePowerWizardState(state) => {
            app.canvas_dialogs.power_wizard = *state;
            let _ = app.canvas_dialogs.power_wizard.recalculate_if_needed();
            sync_edit_params_from_power_wizard(app);
        }
        UiIntent::CommitPowerWizard { action } => {
            if dialog_actions::is_stale_gui_dialog_action(app, &action) {
                return Ok(UiIntentOutcome::ShellUpdated);
            }
            let result = dialog_actions::execute_dialog_button_action(app, &action)?;
            if !power_studio::is_power_studio_dialog_active(app) {
                power_studio::reset_results_transient_state(&mut app.egui_views.power_studio);
            }
            return Ok(UiIntentOutcome::Ui { command_id: format!("power_wizard:{action}"), result: Some(result) });
        }
        UiIntent::UpdateChangeGraphTypeState(state) => app.canvas_dialogs.change_graph_type = *state,
        UiIntent::UpdateBubblePlotState(state) => app.canvas_dialogs.bubble_plot = *state,
        UiIntent::UpdatePairwiseState(state) => app.canvas_dialogs.pairwise = *state,
        UiIntent::UpdatePageLayoutState(state) => app.canvas_dialogs.page_layout = *state,
        UiIntent::UpdateExportFigureState(state) => app.canvas_dialogs.export_figure = *state,
        UiIntent::UpdateExportPptxState(state) => app.canvas_dialogs.export_pptx = *state,
        UiIntent::UpdateExportDocxState(state) => app.canvas_dialogs.export_docx = *state,
        UiIntent::SaveExportFigureDefault => {
            let current = app.canvas_dialogs.export_figure.clone();
            app.set_saved_export_figure_default(Some(current));
        }
        UiIntent::RestoreExportFigureDefaults => {
            app.canvas_dialogs.export_figure = crate::dialogs_canvas::ExportFigureState::default();
            if let ActiveDialog::ExportFigure { ref sheet_id } = app.canvas_dialogs.active_dialog {
                let sid = sheet_id.clone();
                let doc = app.session.document();
                app.shell.canvas_dialogs.export_figure.seed_from_sheet(doc, &sid);
            }
            app.set_saved_export_figure_default(None);
            app.egui_views.app_modals.reset_export_figure();
        }
        UiIntent::SaveImportWizardPreset(preset) => {
            app.set_saved_import_wizard_preset(preset.map(|b| *b));
        }
        UiIntent::UpdatePrintDialogState(state) => app.canvas_dialogs.print = *state,
        UiIntent::UpdateCreateGraphState(state) => app.canvas_dialogs.create_graph = *state,
        UiIntent::UpdateEqualizeScalingState(state) => app.canvas_dialogs.equalize_scaling = *state,
        UiIntent::UpdateFormatEmbeddedTableState(state) => app.canvas_dialogs.format_embedded_table = *state,
        UiIntent::UpdateFormatImageState(state) => app.canvas_dialogs.format_image = *state,
        UiIntent::UpdateApplyStyleState(state) => app.canvas_dialogs.apply_style = *state,
        UiIntent::UpdateApplyPipelineState(state) => app.canvas_dialogs.apply_pipeline = *state,
        UiIntent::BrowseDonorProjectFile { .. } => {}
        UiIntent::LoadDonorProjectFile { target, path } => load_external_donor_for_target(app, target, &path),
        UiIntent::ClearDonorProjectFile { target } => clear_external_donor_for_target(app, target),
        UiIntent::UpdateRandomizeGroupsState(state) => app.canvas_dialogs.randomize_groups = *state,
        UiIntent::UpdateRandomSampleRowsState(state) => app.canvas_dialogs.random_sample_rows = *state,
        UiIntent::UpdateSimulateDistributionsState(state) => app.canvas_dialogs.simulate_distributions = *state,
        UiIntent::SyncResultSelection { sheet_id, tab_index, anchor, focus } => {
            app.canvas_dialogs.result_view.bound_sheet_id = Some(sheet_id.as_str().to_owned());
            app.canvas_dialogs.result_view.bound_tab_idx = Some(tab_index);
            app.canvas_dialogs.result_view.selected_anchor = Some(anchor);
            app.canvas_dialogs.result_view.selected_focus = Some(focus);
        }
        UiIntent::SetGallerySelection { sheet_ids } => {
            app.nav.gallery.selected_ids = sheet_ids.into_iter().collect();
            let doc = app.session.document();
            app.shell.nav.sync_gallery(doc);
        }
        UiIntent::SetGalleryViewOptions { search_query, sort_order, current_family_only } => {
            let doc = app.session.document();
            if let Some(ref q) = search_query {
                app.shell.egui_views.center_stage.gallery_search = q.clone();
                app.shell.egui_views.center_stage.last_synced_gallery_search = q.clone();
            }
            app.shell.nav.set_gallery_view_options(doc, search_query, sort_order, current_family_only);
        }
        UiIntent::OpenExportFigure { sheet_id, target_selected } => {
            let doc = app.session.document();
            app.shell.canvas_dialogs.open_export_figure_for_doc(doc, &sheet_id);
            app.egui_views.app_modals.reset_export_figure();
            app.egui_views.app_modals.export_selected_gallery_scope = target_selected;
        }
        UiIntent::OpenPrintForSheets { sheet_ids } => {
            let doc = app.session.document();
            let valid: Vec<SheetId> = sheet_ids.into_iter().filter(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()).collect();
            if let Some(first) = valid.first() {
                app.open_print_dialog_for(Some(first));
                app.canvas_dialogs.print.job.sheet_ids = valid.clone();
                if valid.len() > 1 {
                    app.canvas_dialogs.print.job.title = Some(format!("{} sheets", valid.len()));
                }
            }
        }
        UiIntent::OpenCsvExportForSheets { sheet_ids } => {
            let doc = app.session.document();
            let valid: Vec<SheetId> = sheet_ids.into_iter().filter(|id| doc.data_sheet(id).is_some()).collect();
            if let Some(first) = valid.first().cloned() {
                app.shell.canvas_dialogs.csv_export.reset_for_locale(app.shell.locale_preset.decimal_separator);
                let target = if valid.len() == 1 {
                    crate::dialogs_canvas::CsvExportTargetKind::DataTable { sheet_id: first }
                } else {
                    crate::dialogs_canvas::CsvExportTargetKind::DataTables { sheet_ids: valid }
                };
                app.canvas_dialogs.active_dialog = ActiveDialog::CsvExportOptions(target);
            }
        }
        UiIntent::PlaceSelectedOntoNewLayout { graph_ids } => {
            return workspace::apply_place_selected_onto_new_layout(app, &graph_ids);
        }
        _ => {}
    }
    Ok(UiIntentOutcome::ShellUpdated)
}

fn load_external_donor_for_target(app: &mut UiApp, target: crate::egui_shell::DonorPickerTarget, raw_path: &str) {
    use crate::egui_shell::DonorPickerTarget;
    use crate::egui_shell::welcome_hub::CloneExternalDonorInfo;

    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        let msg = crate::i18n::tr(&app.locale, "donor.err_enter_path").to_owned();
        match target {
            DonorPickerTarget::ApplyPipeline => app.canvas_dialogs.apply_pipeline.set_external_error(String::new(), msg),
            DonorPickerTarget::ApplyStyle => app.canvas_dialogs.apply_style.set_external_error(String::new(), msg),
            DonorPickerTarget::ClonePipeline => app.egui_views.welcome_hub.set_external_clone_error(String::new(), msg),
        }
        return;
    }
    match app.session().path_policy().open_donor_document_via_policy(trimmed) {
        Ok((donor_doc, _warnings)) => match target {
            DonorPickerTarget::ApplyPipeline => {
                let donors = crate::dialogs_canvas::discover_pipeline_donor_candidates(&donor_doc);
                app.canvas_dialogs.apply_pipeline.set_external_donors(trimmed.to_owned(), donors);
            }
            DonorPickerTarget::ApplyStyle => {
                let graphs = donor_doc.graph_sheets.into_iter().map(|g| (g.id, g.title, g.spec)).collect();
                app.canvas_dialogs.apply_style.set_external_donors(trimmed.to_owned(), graphs);
            }
            DonorPickerTarget::ClonePipeline => {
                let donors = donor_doc.data_sheets.iter().map(CloneExternalDonorInfo::from_data_sheet).collect();
                app.egui_views.welcome_hub.set_external_clone_donors(trimmed.to_owned(), donors);
            }
        },
        Err(err) => {
            let msg = err.to_string();
            match target {
                DonorPickerTarget::ApplyPipeline => app.canvas_dialogs.apply_pipeline.set_external_error(trimmed.to_owned(), msg),
                DonorPickerTarget::ApplyStyle => app.canvas_dialogs.apply_style.set_external_error(trimmed.to_owned(), msg),
                DonorPickerTarget::ClonePipeline => app.egui_views.welcome_hub.set_external_clone_error(trimmed.to_owned(), msg),
            }
        }
    }
}

fn clear_external_donor_for_target(app: &mut UiApp, target: crate::egui_shell::DonorPickerTarget) {
    use crate::egui_shell::DonorPickerTarget;

    let doc = app.session.document();
    match target {
        DonorPickerTarget::ApplyPipeline => app.shell.canvas_dialogs.apply_pipeline.use_current_project(doc),
        DonorPickerTarget::ApplyStyle => app.shell.canvas_dialogs.apply_style.use_current_project(doc),
        DonorPickerTarget::ClonePipeline => app.shell.egui_views.welcome_hub.clear_external_clone_donor(doc),
    }
}

fn apply_app_modal_intent(app: &mut UiApp, intent: UiIntent) -> Result<UiIntentOutcome, EngineError> {
    match intent {
        UiIntent::OpenPreferences { category } => {
            app.shell.egui_views.app_modals.open_preferences(&app.shell.shortcuts, category);
            app.shell.egui_views.app_modals.preferences.capture_live_snapshot(crate::egui_shell::app_modals::PreferencesSnapshot {
                locale: app.shell.locale.clone(),
                theme_mode: app.shell.theme.mode,
                ui_scale: app.shell.theme.ui_scale,
                nesting_mode: app.shell.nav.nesting_mode,
                preview_filter: app.shell.preview_filter,
                compact_toolbar: app.shell.compact_toolbar,
                alt_selects_menu_bar: app.shell.alt_selects_menu_bar,
            });
        }
        UiIntent::ClosePreferences { save } => {
            if save {
                let scale_val = app.egui_views.app_modals.preferences.ui_scale_spinner.last_committed_value;
                if let Some(pct) = scale_val {
                    let scale = (pct / 100.0).clamp_or_lo(0.75, 3.0) as f32;
                    app.theme.ui_scale = scale;
                }
                if let Some(staged) = app.egui_views.app_modals.preferences.staged_shortcuts.take() {
                    app.shortcuts = staged;
                }
                app.egui_views.app_modals.preferences.initial_snapshot = None;
                app.egui_views.app_modals.preferences.reset_scale_spinner();
            } else {
                if let Some(snap) = app.egui_views.app_modals.preferences.initial_snapshot.take() {
                    app.set_theme_mode(snap.theme_mode);
                    let _ = app.set_ui_scale(snap.ui_scale);
                    let _ = app.set_locale(&snap.locale);
                    app.nav.nesting_mode = snap.nesting_mode;
                    app.preview_filter = snap.preview_filter;
                    app.compact_toolbar = snap.compact_toolbar;
                    app.alt_selects_menu_bar = snap.alt_selects_menu_bar;
                }
                app.egui_views.app_modals.preferences.reset_scale_spinner();
            }
            app.egui_views.app_modals.preferences.discard_shortcut_draft();
            app.egui_views.app_modals.preferences_open = false;
        }
        UiIntent::SetShortcutBinding { command_id, combo } => {
            let staged = app.shell.egui_views.app_modals.preferences.staged_shortcuts.get_or_insert_with(|| app.shell.shortcuts.clone());
            match staged.set_shortcut(&command_id, &combo) {
                Ok(()) => {
                    app.egui_views.app_modals.preferences.shortcut_conflict_error = None;
                }
                Err(err) => {
                    app.egui_views.app_modals.preferences.shortcut_conflict_error = Some(err.clone());
                    return Err(EngineError::with_code(ErrorCode::Conflict, err));
                }
            }
        }
        UiIntent::ResetShortcutBinding { command_id } => {
            let staged = app.shell.egui_views.app_modals.preferences.staged_shortcuts.get_or_insert_with(|| app.shell.shortcuts.clone());
            match command_id {
                Some(id) => {
                    if let Err(err) = staged.reset_shortcut(&id) {
                        app.egui_views.app_modals.preferences.shortcut_conflict_error = Some(err.clone());
                        return Err(EngineError::with_code(ErrorCode::Conflict, err));
                    }
                    app.egui_views.app_modals.preferences.shortcut_conflict_error = None;
                }
                None => {
                    staged.reset_all();
                    app.egui_views.app_modals.preferences.shortcut_conflict_error = None;
                }
            }
        }
        UiIntent::UpdatePreferencesDraft(mut draft) => {
            if draft.staged_shortcuts.is_none() {
                draft.staged_shortcuts = app.egui_views.app_modals.preferences.staged_shortcuts.take();
            }
            app.egui_views.app_modals.preferences = *draft;
        }
        UiIntent::ResolveUnsavedChanges { action } => {
            let prompt_ctx = app.egui_views.app_modals.unsaved_changes_context;
            app.egui_views.app_modals.unsaved_changes_open = false;
            app.egui_views.app_modals.unsaved_changes_context = crate::egui_shell::app_modals::UnsavedChangesPromptContext::WindowClose;
            if prompt_ctx == crate::egui_shell::app_modals::UnsavedChangesPromptContext::ImportDataOpenAsNewProject {
                match action {
                    crate::egui_shell::app_modals::UnsavedCloseAction::Cancel => {
                        // Return cleanly to the still-open unified Import Data preview.
                    }
                    crate::egui_shell::app_modals::UnsavedCloseAction::DontSave => {
                        return crate::import_state::commit_spreadsheet_import_preview(app);
                    }
                    crate::egui_shell::app_modals::UnsavedCloseAction::Save => {
                        if save_before_transition(app, action, prompt_ctx)? {
                            return crate::import_state::commit_spreadsheet_import_preview(app);
                        }
                    }
                }
            } else if prompt_ctx == crate::egui_shell::app_modals::UnsavedChangesPromptContext::NewProject {
                match action {
                    crate::egui_shell::app_modals::UnsavedCloseAction::Cancel => {}
                    crate::egui_shell::app_modals::UnsavedCloseAction::DontSave => {
                        let outcome = app.execute_session_ui_cmd("project.new", serde_json::json!({}))?;
                        return Ok(UiIntentOutcome::Engine { command_id: String::from("project.new"), outcome });
                    }
                    crate::egui_shell::app_modals::UnsavedCloseAction::Save => {
                        if save_before_transition(app, action, prompt_ctx)? {
                            let outcome = app.execute_session_ui_cmd("project.new", serde_json::json!({}))?;
                            return Ok(UiIntentOutcome::Engine { command_id: String::from("project.new"), outcome });
                        }
                    }
                }
            } else if prompt_ctx == crate::egui_shell::app_modals::UnsavedChangesPromptContext::InstantiateTemplate {
                match action {
                    crate::egui_shell::app_modals::UnsavedCloseAction::Cancel => {
                        app.egui_views.app_modals.pending_template_params = None;
                    }
                    crate::egui_shell::app_modals::UnsavedCloseAction::DontSave => {
                        if let Some(params) = app.egui_views.app_modals.pending_template_params.take() {
                            let outcome = app.execute_session_ui_cmd("project.instantiateTemplate", params)?;
                            app.egui_views.launcher_open = false;
                            app.nav.welcome.open = false;
                            return Ok(UiIntentOutcome::Engine { command_id: String::from("project.instantiateTemplate"), outcome });
                        }
                    }
                    crate::egui_shell::app_modals::UnsavedCloseAction::Save => {
                        if save_before_transition(app, action, prompt_ctx)?
                            && let Some(params) = app.egui_views.app_modals.pending_template_params.take()
                        {
                            let outcome = app.execute_session_ui_cmd("project.instantiateTemplate", params)?;
                            app.egui_views.launcher_open = false;
                            app.nav.welcome.open = false;
                            return Ok(UiIntentOutcome::Engine { command_id: String::from("project.instantiateTemplate"), outcome });
                        }
                    }
                }
            } else if let crate::egui_shell::app_modals::UnsavedChangesPromptContext::OpenExample { id: example_id, mode } = prompt_ctx {
                match action {
                    crate::egui_shell::app_modals::UnsavedCloseAction::Cancel => {}
                    crate::egui_shell::app_modals::UnsavedCloseAction::DontSave => {
                        let result = crate::control_io::ui_commands::open_example_project_in_app(app, example_id, mode, true)?;
                        return Ok(UiIntentOutcome::Ui { command_id: String::from("ui.project.openExample"), result: Some(result) });
                    }
                    crate::egui_shell::app_modals::UnsavedCloseAction::Save => {
                        if save_before_transition(app, action, prompt_ctx)? {
                            let result = crate::control_io::ui_commands::open_example_project_in_app(app, example_id, mode, true)?;
                            return Ok(UiIntentOutcome::Ui { command_id: String::from("ui.project.openExample"), result: Some(result) });
                        }
                    }
                }
            } else {
                app.egui_views.app_modals.pending_unsaved_action = Some(action);
                app.egui_views.app_modals.pending_unsaved_context = Some(prompt_ctx);
            }
        }
        UiIntent::ResolveWriteConflict { action } => {
            if let Some(prompt) = app.egui_views.app_modals.write_conflict_prompt.take() {
                app.egui_views.app_modals.pending_write_conflict_action = Some((action, prompt));
            }
        }
        UiIntent::ResolveRecoveryPrompt { action } => {
            use crate::egui_shell::app_modals::RecoveryPromptAction;
            let modals = &mut app.egui_views.app_modals;
            if let Some(prompt) = modals.recovery_prompt.as_mut() {
                match action {
                    RecoveryPromptAction::AskDiscard { id } => prompt.pending_discard_id = Some(id),
                    RecoveryPromptAction::CancelDiscard => prompt.pending_discard_id = None,
                    RecoveryPromptAction::Close => {
                        modals.recovery_prompt = None;
                        modals.pending_recovery_prompt_action = Some(action);
                    }
                    RecoveryPromptAction::Discard { .. } | RecoveryPromptAction::DiscardOlderThan30Days | RecoveryPromptAction::Restore { .. } => {
                        modals.pending_recovery_prompt_action = Some(action);
                    }
                }
            }
        }
        UiIntent::OpenFindReplace { initial_query } => {
            if let Some(q) = initial_query {
                app.egui_views.app_modals.find_replace.find_query = q;
            }
            app.egui_views.app_modals.find_replace_open = true;
        }
        UiIntent::CloseFindReplace => {
            app.egui_views.app_modals.find_replace_open = false;
            app.egui_views.app_modals.find_replace.match_count = 0;
            app.egui_views.app_modals.find_replace.status_message = None;
        }
        UiIntent::CloseShellActionModal => {
            app.egui_views.app_modals.shell_action = None;
        }
        UiIntent::CloseDecimalFormatPopover => {
            app.egui_views.app_modals.decimal_format_popover = None;
        }
        UiIntent::ToggleDecimalFormatPopover { anchor_rect } => {
            if app.egui_views.app_modals.decimal_format_popover.is_some() {
                app.egui_views.app_modals.decimal_format_popover = None;
            } else {
                let doc = app.session.document();
                let target_sheet = doc
                    .active_sheet_id
                    .clone()
                    .filter(|id| doc.data_sheet(id).is_some_and(|ds| !ds.frozen) || doc.result_sheet(id).is_some_and(|rs| !rs.is_imported()));
                if let Some(sheet_id) = target_sheet {
                    let preferred_col = app.shell.grid.active_cell_for_sheet(&sheet_id).map(|c| c.col);
                    app.egui_views.app_modals.decimal_format_popover =
                        crate::egui_shell::app_modals::build_decimal_format_popover(doc, &sheet_id, preferred_col, anchor_rect);
                }
            }
        }
        UiIntent::ToggleInsertColRowsPopover { anchor_rect } => {
            if app.egui_views.app_modals.insert_col_rows_popover.is_some() {
                app.egui_views.app_modals.insert_col_rows_popover = None;
            } else if crate::control_io::host_routing::is_sheet_stage_interactive(app) {
                let popover = {
                    let doc = app.session.document();
                    doc.active_sheet_id.clone().filter(|id| doc.data_sheet(id).is_some_and(|ds| !ds.frozen)).and_then(|sheet_id| {
                        let active_cell = app.shell.grid.active_cell_for_sheet(&sheet_id);
                        let at_row = active_cell.map(|c| c.row).or_else(|| app.shell.grid.active_x_cell_for_sheet(&sheet_id).map(|(r, _)| r));
                        let at_col = active_cell.map(|c| c.col);
                        crate::egui_shell::app_modals::build_insert_col_or_rows_popover(doc, &sheet_id, false, at_row, at_col, anchor_rect)
                    })
                };
                app.egui_views.app_modals.insert_col_rows_popover = popover;
            }
        }
        UiIntent::ExecuteFindReplace { replace_all, find_query, replace_with, match_case, match_entire_cell } => {
            return find_replace::apply_find_replace_on_active_sheet(app, replace_all, &find_query, &replace_with, match_case, match_entire_cell);
        }
        UiIntent::CopyImportWarnings => {
            if let Err(err) = app.copy_import_warnings_to_clipboard() {
                app.canvas_dialogs.publish_notice(
                    crate::dialogs_canvas::NoticeSeverity::Error,
                    format!("Could not copy import warnings: {err}"),
                    None,
                    Some(crate::dialogs_canvas::NoticeKey::Operation(String::from("import_warnings.copy"))),
                );
            }
        }
        UiIntent::UpdateCsvExportOptions(opts) => {
            app.canvas_dialogs.csv_export = *opts;
        }
        _ => {}
    }
    Ok(UiIntentOutcome::ShellUpdated)
}

fn save_before_transition(
    app: &mut UiApp,
    action: crate::egui_shell::app_modals::UnsavedCloseAction,
    prompt_ctx: crate::egui_shell::app_modals::UnsavedChangesPromptContext,
) -> Result<bool, EngineError> {
    if let Some(save_path) = app.session.file_path().map(|p| p.to_string_lossy().into_owned()) {
        let is_unpacked = app.session.file_path().is_some_and(curvebook_format::is_unpacked_project_dir);
        let _ = app.execute_typed(curvebook_engine::EngineCommand::ProjectSave(curvebook_engine::cmd::project::SaveProjectParams {
            path: Some(save_path),
            return_bytes: None,
            unpacked: Some(is_unpacked),
            overwrite: None,
        }))?;
        Ok(!app.session.is_dirty())
    } else {
        app.egui_views.app_modals.pending_unsaved_action = Some(action);
        app.egui_views.app_modals.pending_unsaved_context = Some(prompt_ctx);
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, MultivariateSpec, ProjectDocument, ResultSheet, SheetId, SubcolumnMode,
        TableArchetype, XyTable,
    };
    use curvebook_engine::Session;

    #[test]
    fn select_retarget_source_clears_stale_selected_data_sets_and_rejects_unknown() {
        let mut doc = ProjectDocument::new("Retarget").expect("doc");
        let xy = XyTable::new(SubcolumnMode::Single, 2, 3).expect("xy");
        doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).expect("xy ds")).expect("add xy");
        let col = ColumnTable::new(ColumnDesignHint::default(), 2, 3).expect("col");
        doc.add_data_sheet(DataSheet::new("col-1", "Col", TableArchetype::Column(col)).expect("col ds")).expect("add col");

        let mut spec = AnalysisSpec::new(
            "res-corr",
            "xy-1",
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { method: curvebook_doc::CorrelationMethod::Pearson }),
        )
        .expect("spec");
        spec.selected_data_sets = vec![0, 2];
        doc.add_result_sheet(ResultSheet::new(spec).expect("rs")).expect("add rs");

        let mut app = UiApp::from_session(Session::from_document(doc));
        let doc_snap = app.document().clone();
        assert!(app.canvas_dialogs.open_change_data_analyzed(&doc_snap, &SheetId::from("res-corr")));
        assert_eq!(app.canvas_dialogs.change_data.selected_target_id, Some(SheetId::from("xy-1")));
        assert_eq!(app.canvas_dialogs.change_data.selected_data_sets, vec![0, 2]);

        apply_modal_state_intent(&mut app, UiIntent::SelectRetargetSource { target_data_sheet_id: SheetId::from("col-1") }).expect("switch to col-1");
        assert_eq!(app.canvas_dialogs.change_data.selected_target_id, Some(SheetId::from("col-1")));
        assert!(
            app.canvas_dialogs.change_data.selected_data_sets.is_empty(),
            "switching retarget source must clear stale/wrong-base selected_data_sets"
        );
        assert!(
            apply_modal_state_intent(&mut app, UiIntent::SelectRetargetSource { target_data_sheet_id: SheetId::from("missing-sheet") }).is_err(),
            "unknown retarget sheet must fail via select_target"
        );
    }
}

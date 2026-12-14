//! Active modal dialog commit dispatch for desktop and control-IO hosts.

use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::interaction::{UiEventOutcome, clear_modal_text_buffers};
use crate::power_wizard::PowerWizardStage;

fn modal_commit_action_name(dialog: &ActiveDialog) -> Option<&'static str> {
    match dialog {
        ActiveDialog::ExcludeWithReason { .. } => Some("dialog.exclude_committed"),
        ActiveDialog::ExportPptx => Some("dialog.export_pptx_committed"),
        ActiveDialog::ExportDocx => Some("dialog.export_docx_committed"),
        ActiveDialog::ImportReshape => Some("dialog.import_reshape_committed"),
        ActiveDialog::RandomizeGroups => Some("dialog.randomize_groups_committed"),
        ActiveDialog::RandomSampleRows { .. } => Some("dialog.random_sample_rows_committed"),
        ActiveDialog::SimulateDistributions => Some("dialog.simulate_distributions_committed"),
        ActiveDialog::ConstantHookPicker { .. } => Some("dialog.constant_hook_committed"),
        ActiveDialog::BubblePlotInspector { .. } => Some("dialog.bubble_plot_committed"),
        ActiveDialog::InsertModelEquation { .. } => Some("dialog.insert_model_equation_committed"),
        ActiveDialog::ApplyStyleFrom { .. } => Some("dialog.apply_style_committed"),
        ActiveDialog::ApplyPipeline { .. } => Some("dialog.apply_pipeline_committed"),
        ActiveDialog::ChangeDataAnalyzed { .. } => Some("dialog.change_data_committed"),
        ActiveDialog::CreateGraph { .. } => Some("dialog.create_graph_committed"),
        ActiveDialog::EqualizeScaling { .. } => Some("dialog.equalize_scaling_committed"),
        ActiveDialog::FormatEmbeddedTable { .. } => Some("dialog.format_embedded_table_committed"),
        ActiveDialog::FormatImage { .. } => Some("dialog.format_image_committed"),
        _ => None,
    }
}

fn commit_dialog_via_dialog_actions(app: &mut UiApp, dialog: &ActiveDialog) -> Result<UiEventOutcome, String> {
    let is_modify_dup = app.canvas_dialogs.analyze.duplicate_choice == crate::dialogs_canvas::DuplicateChoice::ModifyExisting;
    let res = crate::egui_shell::dialog_actions::commit_active_dialog_action(app, "ok", &Value::Null).map_err(|e| e.to_string())?;
    let cmd_id = res.get("command_id").and_then(Value::as_str).map(str::to_owned);
    match dialog {
        ActiveDialog::AnalyzeSheet { .. } => {
            let action = if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::DuplicateAnalysisPrompt { .. }) {
                "dialog.duplicate_prompt"
            } else if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }) {
                "dialog.analyze_staged_settings"
            } else {
                "dialog.analyze_committed"
            };
            app.focus_widget_id = None;
            Ok(UiEventOutcome { handled: true, action: String::from(action), command_id: cmd_id, command_result: Some(res) })
        }
        ActiveDialog::DuplicateAnalysisPrompt { .. } => {
            let action = if is_modify_dup { "dialog.duplicate_modified_existing" } else { "dialog.duplicate_created_new" };
            app.focus_widget_id = None;
            Ok(UiEventOutcome { handled: true, action: String::from(action), command_id: cmd_id, command_result: Some(res) })
        }
        ActiveDialog::EditAnalysisParameters { .. } => {
            app.focus_widget_id = None;
            Ok(UiEventOutcome { handled: true, action: String::from("dialog.edit_params_committed"), command_id: cmd_id, command_result: Some(res) })
        }
        ActiveDialog::ConvertArchetype { .. } => {
            app.focus_widget_id = None;
            Ok(UiEventOutcome {
                handled: true,
                action: String::from("dialog.convert_archetype"),
                command_id: Some(String::from("table.convertArchetype")),
                command_result: Some(res),
            })
        }
        ActiveDialog::Checkpoints => Ok(UiEventOutcome {
            handled: true,
            action: String::from("dialog.checkpoint_created"),
            command_id: Some(String::from("project.createCheckpoint")),
            command_result: Some(res),
        }),
        ActiveDialog::ImportDataPreview => {
            if res.get("prompted_unsaved").and_then(Value::as_bool) == Some(true) {
                return Ok(UiEventOutcome { handled: true, action: String::from("dialog.import_data_preview_unsaved_guard"), ..Default::default() });
            }
            Ok(UiEventOutcome {
                handled: true,
                action: String::from("dialog.import_data_preview_committed"),
                command_id: cmd_id,
                command_result: res.get("payload").filter(|v| !v.is_null()).cloned(),
            })
        }
        ActiveDialog::Print { .. } => {
            app.focus_widget_id = None;
            Ok(UiEventOutcome {
                handled: true,
                action: String::from("dialog.print_committed"),
                command_id: Some(String::from("ui.print.open")),
                command_result: Some(json!({ "page_count": res["page_count"], "submitted_to_os": res["submitted_to_os"] })),
            })
        }
        ActiveDialog::ExportFigure { .. } => {
            app.focus_widget_id = None;
            let opts = res.get("export_options").cloned().unwrap_or(Value::Null);
            let mut payload =
                if let Some(arr) = res.get("payloads") { json!({ "exports": arr }) } else { res.get("payload").cloned().unwrap_or(Value::Null) };
            if let Some(obj) = payload.as_object_mut() {
                obj.insert(String::from("export_options"), opts);
            }
            Ok(UiEventOutcome { handled: true, action: String::from("dialog.export_committed"), command_id: cmd_id, command_result: Some(payload) })
        }
        ActiveDialog::FormatSelectedPoints { .. } => {
            app.focus_widget_id = None;
            Ok(UiEventOutcome {
                handled: true,
                action: String::from("dialog.format_points_committed"),
                command_id: cmd_id,
                command_result: res.get("outcomes").and_then(Value::as_array).and_then(|a| a.last()).cloned(),
            })
        }
        ActiveDialog::ChangeGraphType { .. } | ActiveDialog::PairwiseComparisons { .. } | ActiveDialog::PageLayoutComposer { .. } => {
            let action = match dialog {
                ActiveDialog::ChangeGraphType { .. } => "dialog.change_graph_type_committed",
                ActiveDialog::PairwiseComparisons { .. } => "dialog.pairwise_committed",
                _ => "dialog.page_layout_committed",
            };
            app.focus_widget_id = None;
            Ok(UiEventOutcome {
                handled: true,
                action: String::from(action),
                command_id: cmd_id,
                command_result: res.get("payloads").and_then(Value::as_array).and_then(|a| a.last()).cloned(),
            })
        }
        _ => {
            clear_modal_text_buffers(app);
            app.focus_widget_id = None;
            if let Some(action) = modal_commit_action_name(dialog) {
                Ok(UiEventOutcome { handled: true, action: String::from(action), command_id: cmd_id, command_result: res.get("payload").cloned() })
            } else {
                Ok(UiEventOutcome { handled: true, action: String::from("dialog.closed"), ..Default::default() })
            }
        }
    }
}

/// Commit the active modal dialog cleanly via `UiApp` state machines (never via `ui.answer_dialog`).
///
/// The `on_palette_command` callback handles executing the selected `CommandPalette` item ID using
/// the host's command router.
///
/// # Errors
/// Returns a descriptive error message when validation or engine execution fails.
pub fn commit_active_modal_dialog<F>(app: &mut UiApp, on_palette_command: F) -> Result<UiEventOutcome, String>
where
    F: FnOnce(&mut UiApp, &str) -> Result<UiEventOutcome, String>,
{
    let dialog = app.canvas_dialogs.active_dialog.clone();
    if dialog != ActiveDialog::None
        && let Some(eval) = crate::modal_predicates::evaluate_dialog_button_for_app(app, "ok")
        && !eval.enabled
    {
        return Err(eval.disabled_reason.unwrap_or_else(|| String::from("dialog button `ok` is currently disabled")));
    }
    match dialog {
        ActiveDialog::None => Ok(UiEventOutcome { handled: false, action: String::from("dialog.none"), ..Default::default() }),
        ActiveDialog::CommandPalette => {
            let hits = app.canvas_dialogs.command_palette.matches_for_session(app.session());
            let selected = hits.get(app.canvas_dialogs.command_palette.selected_index).or_else(|| hits.first()).cloned();
            let Some(hit) = selected else {
                app.canvas_dialogs.close_dialog();
                app.focus_widget_id = None;
                app.interaction.text_field_buffers.remove("palette.query");
                clear_modal_text_buffers(app);
                return Ok(UiEventOutcome { handled: true, action: String::from("palette.no_match"), ..Default::default() });
            };
            if !hit.enabled {
                return Err(format!("command `{}` is currently disabled", hit.id));
            }
            let _ = on_palette_command;
            app.focus_widget_id = None;
            app.interaction.text_field_buffers.remove("palette.query");
            clear_modal_text_buffers(app);
            let payload = crate::egui_shell::dialog_actions::commit_active_dialog_action(app, "ok", &Value::Null).map_err(|e| e.to_string())?;
            Ok(UiEventOutcome {
                handled: true,
                action: format!("palette:{}", hit.id),
                command_id: Some(hit.id.to_owned()),
                command_result: Some(payload),
            })
        }
        ActiveDialog::PowerAndSampleSize => {
            if app.canvas_dialogs.power_wizard.stage != PowerWizardStage::Results {
                let res = crate::egui_shell::dialog_actions::commit_active_dialog_action(app, "next", &Value::Null).map_err(|e| e.to_string())?;
                let stage = res.get("stage").and_then(Value::as_str).unwrap_or("");
                return Ok(UiEventOutcome { handled: true, action: format!("dialog.power_advance:{stage}"), ..Default::default() });
            }
            let payload = crate::egui_shell::dialog_actions::commit_active_dialog_action(app, "create", &Value::Null).map_err(|e| e.to_string())?;
            app.focus_widget_id = None;
            Ok(UiEventOutcome {
                handled: true,
                action: String::from("dialog.power_created"),
                command_id: Some(String::from("ui.powerWizard.create")),
                command_result: Some(payload),
            })
        }
        _ => commit_dialog_via_dialog_actions(app, &dialog),
    }
}

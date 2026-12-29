//! JSON-lines control request routing, command execution, and atomic batch handling.

use curvebook_doc::{ErrorCode, ProjectDocument, SheetId};
use curvebook_engine::services::inspect_document_control_json;
use curvebook_engine::{BatchCommandStep, Caller, EngineError, Session, cmd};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::i18n::{is_rtl_locale, locale_display_name};
use crate::menus::ui_commands::UI_COMMANDS;

use super::export_clipboard::{handle_doc_export, handle_render_pdf, handle_render_preview, handle_render_svg};
use super::host_routing;
use super::params::{
    bad_input_pointer_err, extract_command_descriptor, has_non_null_key, opt_bool_param, opt_non_empty_str_param, reject_unknown_keys,
    resolve_sheet_id_param,
};
use super::transport::MAX_CONTROL_LINE_BYTES;
use super::ui_commands::{
    active_dialog_name, active_pane_name, dispatch_ui_command_detailed, dispatch_ui_command_detailed_with_caller, lookup_sheet_dialog,
    lookup_ui_command_handler, physical_unit_name, theme_mode_name,
};
use super::{
    ControlCallError, ControlLoopAction, ControlPostRequestContext, ControlRecordedStep, ControlRequest, ControlResponse, engine_error_detail,
};

/// Hard bound on steps accepted in a single `command.batch` control request.
pub const MAX_CONTROL_BATCH_STEPS: usize = 1_000;

/// Dispatch one front-end UI command from [`UI_COMMANDS`].
///
/// Returns `Ok(None)` when `command_id` is not a front-end UI command so callers can delegate
/// to engine command execution cleanly.
///
/// Returns `true` when `method` is one of the 7 interactive GUI action entry points.
#[must_use]
pub(crate) fn is_gui_action_method(method: &str) -> bool {
    matches!(method, "ui.inspect" | "ui.screenshot" | "ui.pointer_gesture" | "ui.type_text" | "ui.press_key" | "ui.invoke_menu" | "ui.switch_tab")
}

/// Dispatch one of the 7 interactive GUI actions (`ui.inspect`, `ui.screenshot`,
/// `ui.pointer_gesture`, `ui.type_text`, `ui.press_key`, `ui.invoke_menu`, `ui.switch_tab`)
/// against `app` for in-process or control-channel callers (`R8.7`).
///
/// All workspace mutations invoked via these GUI interactions run as `Caller::Ui`.
///
/// # Errors
/// Returns a structured [`EngineError`] on invalid parameters, disabled UI controls/tabs/menus
/// (`ErrorCode::Conflict`), missing widgets (`ErrorCode::NotFound`), or path policy violations
/// (`ErrorCode::PathEscape`).
pub fn dispatch_gui_action(app: &mut UiApp, method: &str, params: Value) -> Result<Value, EngineError> {
    crate::egui_shell::inspect_bridge::dispatch_gui_action(app, method, params)
}

/// Dispatch a UI command using `Caller::Ui` privileges (invoked internally by menus, shortcuts,
/// and the command palette).
pub(crate) fn dispatch_ui_command_as_ui(app: &mut UiApp, command_id: &str, params: &Value) -> Result<Option<Value>, EngineError> {
    dispatch_ui_command_detailed_with_caller(app, command_id, params, true).map_err(|err| {
        if let Some(detail) = err.detail
            && let Ok(parsed) = serde_json::from_value::<EngineError>(detail)
        {
            return parsed;
        }
        EngineError::with_code(ErrorCode::Conflict, err.message)
    })
}

/// # Errors
/// Returns a descriptive error string when a recognized UI command fails validation or precondition checks.
pub fn dispatch_ui_command(app: &mut UiApp, command_id: &str, params: &Value) -> Result<Option<Value>, String> {
    dispatch_ui_command_detailed(app, command_id, params).map_err(|err| err.message)
}

pub(super) fn dispatch_request(app: &mut UiApp, req: ControlRequest) -> (ControlResponse, ControlLoopAction) {
    dispatch_request_inner(app, req, None, None, None)
}

pub(super) fn dispatch_request_with_hook<F>(app: &mut UiApp, req: ControlRequest, on_post_request: &mut F) -> (ControlResponse, ControlLoopAction)
where
    F: FnMut(&UiApp, &ControlPostRequestContext<'_>) -> Result<(), String>,
{
    let prev_undo_depth = app.session().undo_depth();
    let prev_redo_depth = app.session().redo_depth();
    let prev_dirty = app.session().is_dirty();
    let prev_mutation_seq = app.mutation_seq();
    let method = req.method.clone();
    let id = req.id.clone();
    let rollback_snap =
        (!host_routing::is_command_read_only(&method, Some(&req.params)) && method != "app.quit").then(|| app.snapshot_for_rollback());
    let mut steps = Vec::new();
    let mut rolled_back = false;
    let (mut response, action) = dispatch_request_inner(app, req, Some(&mut steps), Some(&mut rolled_back), rollback_snap.as_ref());
    if action != ControlLoopAction::Quit {
        let hook_ctx = ControlPostRequestContext {
            method: &method,
            steps: &steps,
            prev_undo_depth,
            prev_redo_depth,
            prev_dirty,
            prev_mutation_seq,
            rolled_back,
            request_ok: response.ok,
        };
        if let Err(err) = on_post_request(app, &hook_ctx) {
            if let Some(snap) = rollback_snap {
                app.restore_rollback_snapshot(snap);
            }
            response = ControlResponse::err(id, err);
        }
    }
    (response, action)
}

fn dispatch_request_inner(
    app: &mut UiApp,
    req: ControlRequest,
    mut recorded: Option<&mut Vec<ControlRecordedStep>>,
    rolled_back: Option<&mut bool>,
    outer_rollback: Option<&crate::UiAppRollbackSnapshot>,
) -> (ControlResponse, ControlLoopAction) {
    let ControlRequest { id, method, params } = req;
    if method == "app.quit" {
        if let Err(err) = reject_unknown_keys(&params, "app.quit", &[]) {
            return (ControlResponse::err_with_detail(id, err.into()), ControlLoopAction::Continue);
        }
        return (ControlResponse::ok(id, json!({ "quit": true })), ControlLoopAction::Quit);
    }

    let result = match method.as_str() {
        "command.run" => handle_command_run(app, &params, recorded.as_deref_mut()),
        "command.batch" => handle_command_batch(app, &params, recorded, rolled_back, outer_rollback),
        "engine.execute" => handle_engine_execute(app, &params, recorded),
        _ => dispatch_command_by_id(app, &method, params, recorded),
    };

    let response = match result {
        Ok(value) => ControlResponse::ok(id, value),
        Err(err) => ControlResponse::err_with_detail(id, err),
    };
    (response, ControlLoopAction::Continue)
}

fn project_save_recorded_params(params: Value, written_path: Option<&str>) -> Value {
    let cleaned_path = written_path.map(str::trim).filter(|s| !s.is_empty());
    let mut map = match params {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    for key in [
        "path",
        "file_path",
        "filePath",
        "output_path",
        "outputPath",
        "destination_path",
        "destinationPath",
        "unpacked_dir",
        "unpackedDir",
        "dir",
        "directory",
    ] {
        map.remove(key);
    }
    if let Some(path) = cleaned_path {
        map.insert(String::from("path"), Value::String(path.to_owned()));
    }
    Value::Object(map)
}

fn build_recorded_engine_step(command_id: String, params: Value, outcome: &curvebook_engine::CommandOutcome) -> ControlRecordedStep {
    let recorded_params = if command_id == "project.save" {
        let written_path = outcome.payload.get("path").and_then(Value::as_str);
        project_save_recorded_params(params, written_path)
    } else {
        curvebook_engine::Session::materialize_journal_params(&command_id, &params, outcome)
    };
    ControlRecordedStep { command_id, params: recorded_params, mutated: outcome.mutated }
}

fn dispatch_gui_action_and_record(
    app: &mut UiApp,
    command_id: &str,
    params: Value,
    recorded: Option<&mut Vec<ControlRecordedStep>>,
) -> Result<Value, ControlCallError> {
    let seq_before = app.mutation_seq();
    let undo_before = app.session().undo_depth();
    let redo_before = app.session().redo_depth();
    let dirty_before = app.session().is_dirty();
    let value = dispatch_gui_action(app, command_id, params.clone()).map_err(ControlCallError::from)?;
    if let Some(steps) = recorded {
        if command_id == "ui.invoke_menu"
            && value.get("command_id").and_then(Value::as_str) == Some("project.save")
            && !value.get("ui").and_then(Value::as_bool).unwrap_or(false)
        {
            let raw_params = params.get("params").cloned().unwrap_or(Value::Null);
            let written_path = value.pointer("/payload/path").and_then(Value::as_str);
            let recorded_params = project_save_recorded_params(raw_params, written_path);
            steps.push(ControlRecordedStep { command_id: String::from("project.save"), params: recorded_params, mutated: false });
        } else {
            let mutated = app.mutation_seq() != seq_before
                || app.session().undo_depth() != undo_before
                || app.session().redo_depth() != redo_before
                || (!dirty_before && app.session().is_dirty())
                || value.get("mutated").and_then(Value::as_bool).unwrap_or(false);
            if mutated {
                steps.push(ControlRecordedStep { command_id: command_id.to_owned(), params, mutated: true });
            }
        }
    }
    Ok(value)
}

fn dispatch_command_by_id(
    app: &mut UiApp,
    command_id: &str,
    params: Value,
    recorded: Option<&mut Vec<ControlRecordedStep>>,
) -> Result<Value, ControlCallError> {
    if is_gui_action_method(command_id) {
        return dispatch_gui_action_and_record(app, command_id, params, recorded);
    }
    match command_id {
        "ping" => {
            reject_unknown_keys(&params, "ping", &[])?;
            return Ok(json!({
                "pong": true,
                "bundled_fonts": crate::bundled_fonts_enabled(),
                "version": env!("CARGO_PKG_VERSION"),
            }));
        }
        "command.list" => {
            reject_unknown_keys(&params, "command.list", &[])?;
            return Ok(handle_command_list(app));
        }
        "doc.inspect" => return handle_doc_inspect(app.session().document(), app.session().is_dirty(), app.session().file_path(), &params),
        "doc.export" => return app.session().with_file_hooks(|| handle_doc_export(app, &params)),
        "render.svg" => return app.session().with_file_hooks(|| handle_render_svg(app, &params)),
        "render.pdf" => return app.session().with_file_hooks(|| handle_render_pdf(app, &params)),
        "render.preview" => return app.session().with_file_hooks(|| handle_render_preview(app, &params)),
        "ui.state" | "state.snapshot" => {
            reject_unknown_keys(&params, command_id, &[])?;
            return Ok(handle_ui_state(app));
        }
        _ => {}
    }
    let seq_before = app.mutation_seq();
    if let Some(ui_value) = dispatch_ui_command_detailed(app, command_id, &params)? {
        if let Some(steps) = recorded
            && app.mutation_seq() != seq_before
        {
            steps.push(ControlRecordedStep { command_id: command_id.to_owned(), params, mutated: true });
        }
        return Ok(ui_value);
    }
    let outcome = app.execute_control_command(command_id, params.clone())?;
    if let Some(steps) = recorded {
        steps.push(build_recorded_engine_step(command_id.to_owned(), params, &outcome));
    }
    serde_json::to_value(outcome).map_err(|err| ControlCallError::from(format!("failed to serialize command outcome: {err}")))
}

fn handle_command_list(app: &UiApp) -> Value {
    let engine_specs: Vec<_> = cmd::registry().specs().collect();
    let mut commands = Vec::with_capacity(engine_specs.len() + UI_COMMANDS.len());
    for spec in &engine_specs {
        let active_shortcut = app.shortcuts.active_combo(spec.id).unwrap_or(spec.shortcut);
        commands.push(json!({
            "id": spec.id,
            "label": spec.label,
            "menu_path": spec.menu_path,
            "shortcut": active_shortcut,
            "params_doc": spec.summary,
            "summary": spec.summary,
            "beginner": spec.beginner,
            "group": format!("{:?}", spec.group),
            "effects": spec.effects.flag_names(),
            "read_only": spec.effects.read_only_hint(),
            "destructive": spec.effects.destructive_hint(),
            "needs_consent": spec.effects.needs_consent(),
            "enabled": (spec.enabled)(&app.session),
            "ui": false,
        }));
    }
    for spec in UI_COMMANDS {
        let active_shortcut = app.shortcuts.active_combo(spec.id).unwrap_or(spec.shortcut);
        commands.push(json!({
            "id": spec.id,
            "label": spec.label,
            "menu_path": "UI",
            "shortcut": active_shortcut,
            "params_doc": spec.params_doc,
            "summary": spec.summary,
            "beginner": spec.beginner,
            "ui": true,
        }));
    }
    json!({
        "commands": commands,
        "engine_count": engine_specs.len(),
        "ui_count": UI_COMMANDS.len(),
    })
}

fn handle_command_run(app: &mut UiApp, params: &Value, recorded: Option<&mut Vec<ControlRecordedStep>>) -> Result<Value, ControlCallError> {
    let (command_id, cmd_params) = extract_command_descriptor(params, "command.run")?;
    if command_id == "app.quit" {
        return Err(ControlCallError::from("use top-level method 'app.quit' to shut down the control server"));
    }
    dispatch_command_by_id(app, &command_id, cmd_params, recorded)
}

struct AtomicBatchRollbackState {
    active: bool,
    prev_tracker: Option<crate::BatchUndoTracker>,
    baseline_session: Option<Session>,
    ui_shell: Option<Box<crate::UiShellState>>,
    any_non_read_only: bool,
    any_ui_shell_mutated: bool,
}

fn is_pure_engine_batch_step(cmd_id: &str) -> bool {
    !is_gui_action_method(cmd_id)
        && lookup_sheet_dialog(cmd_id).is_none()
        && lookup_ui_command_handler(cmd_id).is_none()
        && !cmd_id.starts_with("ui.")
        // Project lifecycle commands need UI pre-flush (pending notes/edits) and post-reset
        // of ephemeral drafts (`CB-1886`), so never bypass `execute_control_command`.
        && !cmd_id.starts_with("project.")
        && !cmd_id.starts_with("file.")
        && !matches!(
            cmd_id,
            "app.about"
                | "app.cite"
                | "app.feedback"
                | "app.manual"
                | "help.copy_troubleshooting_info"
                | "view.zoomActualSize"
                | "file.print"
                | "app.quit"
                | "ping"
                | "command.list"
                | "doc.inspect"
                | "doc.export"
                | "render.svg"
                | "render.pdf"
                | "render.preview"
                | "state.snapshot"
        )
        && cmd_id != "analysis.updateParams"
}

fn rollback_or_commit_partial_batch(
    app: &mut UiApp,
    rollback: AtomicBatchRollbackState,
    outer_rollback: Option<&crate::UiAppRollbackSnapshot>,
    recorded: Option<&mut Vec<ControlRecordedStep>>,
    batch_steps: Vec<ControlRecordedStep>,
    rolled_back: Option<&mut bool>,
) -> bool {
    if rollback.active {
        let _child_tracker = app.batch_undo_log.take();
        app.batch_undo_log = rollback.prev_tracker;
        if let Some(baseline) = rollback.baseline_session {
            app.session = baseline;
        } else if rollback.any_non_read_only
            && let Some(outer) = outer_rollback
        {
            app.session = outer.session.clone();
        }
        if let Some(ui_snap) = rollback.ui_shell {
            app.restore_ui_shell(ui_snap);
        } else if (rollback.any_non_read_only || rollback.any_ui_shell_mutated)
            && let Some(outer) = outer_rollback
        {
            app.restore_ui_shell(outer.shell.clone());
        } else {
            app.sync_views();
        }
        if let Some(flag) = rolled_back {
            *flag = true;
        }
        true
    } else {
        if let Some(out_steps) = recorded {
            out_steps.extend(batch_steps);
        }
        false
    }
}

fn finish_committed_atomic_batch(
    app: &mut UiApp,
    rollback: AtomicBatchRollbackState,
    outer_rollback: Option<&crate::UiAppRollbackSnapshot>,
    baseline_mutation_seq: u64,
) {
    if !rollback.active {
        return;
    }
    let child_tracker = app.batch_undo_log.take();
    let is_outermost = rollback.prev_tracker.is_none();
    app.batch_undo_log = rollback.prev_tracker;
    if let (Some(parent), Some(child)) = (app.batch_undo_log.as_mut(), child_tracker) {
        parent.merge_committed_child(child);
    } else if is_outermost {
        if let Some(baseline) = rollback.baseline_session {
            let _ = app.session.collapse_atomic_group(baseline);
            app.sync_views();
        } else if rollback.any_non_read_only
            && app.mutation_seq() != baseline_mutation_seq
            && let Some(outer) = outer_rollback
        {
            let _ = app.session.collapse_atomic_group(outer.session.clone());
            app.sync_views();
        }
    }
}

fn step_has_filesystem_side_effect(command_id: &str, params: &Value) -> bool {
    if let Some(spec) = curvebook_engine::cmd::registry().get(command_id)
        && spec.effects.contains(curvebook_engine::cmd::Effects::WRITES_FILESYSTEM)
    {
        return true;
    }
    !host_routing::is_command_read_only(command_id, Some(params)) && host_routing::has_non_null_path_param(params)
}

struct BatchFailureMeta<'a> {
    failed_index: Option<usize>,
    failed_command_id: Option<&'a str>,
    completed_steps: usize,
    rolled_back: bool,
    persisted_fs_steps: &'a [usize],
    cause: Option<Value>,
    completed_results: Option<&'a [Value]>,
}

fn build_batch_failure_detail(meta: BatchFailureMeta<'_>) -> Value {
    let mut details = serde_json::Map::new();
    if let Some(idx) = meta.failed_index {
        details.insert(String::from("failed_index"), json!(idx));
    }
    if let Some(cmd) = meta.failed_command_id {
        details.insert(String::from("failed_command_id"), json!(cmd));
    }
    details.insert(String::from("completed_steps"), json!(meta.completed_steps));
    details.insert(String::from("rolled_back"), json!(meta.rolled_back));
    details.insert(String::from("filesystem_side_effects_persisted"), json!(!meta.persisted_fs_steps.is_empty()));
    if !meta.persisted_fs_steps.is_empty() {
        details.insert(String::from("persisted_filesystem_steps"), json!(meta.persisted_fs_steps));
    }
    if let Some(completed) = meta.completed_results
        && !completed.is_empty()
        && serde_json::to_string(completed).map(|s| s.len() + 2048 < MAX_CONTROL_LINE_BYTES).unwrap_or(false)
    {
        details.insert(String::from("completed_results"), json!(completed));
    }
    let code = meta.cause.as_ref().and_then(|c| c.get("code")).and_then(Value::as_str).unwrap_or("BAD_INPUT").to_owned();
    if let Some(c) = meta.cause {
        details.insert(String::from("cause"), c);
    }
    // Mirror batch metadata inside `"details"` (read by MCP `parse_control_error`) while keeping
    // top-level fields alongside `"code"` for direct control-protocol callers (`AUD-13-13`).
    let mut map = details.clone();
    map.insert(String::from("code"), Value::String(code));
    map.insert(String::from("details"), Value::Object(details));
    Value::Object(map)
}

fn batch_step_failed_err(idx: usize, cmd_id: &str, reason: &str, meta: BatchFailureMeta<'_>) -> ControlCallError {
    let rolled_back = meta.rolled_back;
    ControlCallError {
        message: format!("batch step {idx} ({cmd_id}) failed (rolled_back={rolled_back}): {reason}"),
        detail: Some(build_batch_failure_detail(meta)),
    }
}

fn push_bounded_batch_entry(
    results: &mut Vec<Value>,
    accumulated_bytes: &mut usize,
    max_payload_bytes: usize,
    idx: usize,
    cmd_id: &str,
    val: Value,
) -> bool {
    let entry = json!({ "index": idx, "command": cmd_id, "result": val });
    let remaining = max_payload_bytes.saturating_sub(*accumulated_bytes);
    let Some(entry_bytes) = curvebook_engine::services::serialized_json_len_bounded(&entry, remaining) else {
        return false;
    };
    let Some(next_total) = accumulated_bytes.checked_add(entry_bytes.saturating_add(1)) else {
        return false;
    };
    if next_total > max_payload_bytes {
        return false;
    }
    *accumulated_bytes = next_total;
    results.push(entry);
    true
}

fn try_execute_pure_engine_atomic_batch(
    app: &mut UiApp,
    items: &[Value],
    recorded: Option<&mut Vec<ControlRecordedStep>>,
    rolled_back: Option<&mut bool>,
    outer_baseline: Option<&Session>,
) -> Option<Result<Value, ControlCallError>> {
    if app.batch_undo_log.is_some() {
        return None;
    }
    let mut steps = Vec::with_capacity(items.len());
    for item in items {
        let (cmd_id, nested_params) = extract_command_descriptor(item, "command.batch").ok()?;
        if !is_pure_engine_batch_step(&cmd_id) {
            return None;
        }
        steps.push(BatchCommandStep::new(cmd_id, nested_params));
    }
    let any_mutating = steps.iter().any(|s| !super::host_routing::is_command_read_only(&s.command_id, Some(&s.params)));
    let owned_baseline_for_frame_overflow = (outer_baseline.is_none() && any_mutating).then(|| app.session.clone());
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let rollback_pure = |app: &mut UiApp, owned: Option<Session>, outer: Option<&Session>, rolled_back: Option<&mut bool>| {
        if let Some(baseline) = owned {
            app.session = baseline;
        } else if let Some(baseline) = outer {
            app.session = baseline.clone();
        }
        app.sync_views();
        if let Some(flag) = rolled_back {
            *flag = true;
        }
    };
    match app.session.execute_batch_atomic(&steps, Caller::Control, &cancelled) {
        Ok(outcomes) => {
            let persisted_fs_steps: Vec<usize> =
                steps.iter().enumerate().filter_map(|(i, st)| step_has_filesystem_side_effect(&st.command_id, &st.params).then_some(i)).collect();
            let max_payload_bytes = curvebook_engine::services::MAX_BATCH_OUTCOME_BYTES.min(MAX_CONTROL_LINE_BYTES.saturating_sub(512));
            let mut accumulated_bytes: usize = 64;
            let mut results = Vec::with_capacity(outcomes.len());
            let mut any_mutated = false;
            for (idx, (step, outcome)) in steps.iter().zip(outcomes.iter()).enumerate() {
                any_mutated |= outcome.mutated;
                let val = match serde_json::to_value(outcome) {
                    Ok(v) => v,
                    Err(err) => {
                        rollback_pure(app, owned_baseline_for_frame_overflow, outer_baseline, rolled_back);
                        let reason = format!("failed to serialize command outcome: {err}");
                        return Some(Err(batch_step_failed_err(
                            idx,
                            &step.command_id,
                            &reason,
                            BatchFailureMeta {
                                failed_index: Some(idx),
                                failed_command_id: Some(&step.command_id),
                                completed_steps: results.len(),
                                rolled_back: true,
                                persisted_fs_steps: &persisted_fs_steps,
                                cause: Some(json!({ "code": "INTERNAL_ERROR", "reason": reason })),
                                completed_results: None,
                            },
                        )));
                    }
                };
                if !push_bounded_batch_entry(&mut results, &mut accumulated_bytes, max_payload_bytes, idx, &step.command_id, val) {
                    rollback_pure(app, owned_baseline_for_frame_overflow, outer_baseline, rolled_back);
                    return Some(Err(batch_step_failed_err(
                        idx,
                        &step.command_id,
                        &format!(
                            "command.batch serialized payload exceeds maximum outcome budget of {max_payload_bytes} bytes (maximum control line size {MAX_CONTROL_LINE_BYTES} bytes)"
                        ),
                        BatchFailureMeta {
                            failed_index: Some(idx),
                            failed_command_id: Some(&step.command_id),
                            completed_steps: results.len(),
                            rolled_back: true,
                            persisted_fs_steps: &persisted_fs_steps,
                            cause: Some(json!({
                                "code": "RESOURCE_LIMIT",
                                "max_batch_outcome_bytes": max_payload_bytes,
                                "max_control_line_bytes": MAX_CONTROL_LINE_BYTES,
                            })),
                            completed_results: None,
                        },
                    )));
                }
            }
            if any_mutated {
                app.mutation_seq.0 = app.mutation_seq.0.wrapping_add(1);
            }
            app.sync_views();
            if let Some(out_steps) = recorded {
                for (step, outcome) in steps.into_iter().zip(outcomes) {
                    out_steps.push(build_recorded_engine_step(step.command_id, step.params, &outcome));
                }
            }
            Some(Ok(json!({ "atomic": true, "count": results.len(), "results": results })))
        }
        Err(failure) => {
            let persisted_fs_steps: Vec<usize> = steps
                .iter()
                .take(failure.failed_index)
                .enumerate()
                .filter_map(|(i, st)| step_has_filesystem_side_effect(&st.command_id, &st.params).then_some(i))
                .collect();
            app.sync_views();
            if let Some(flag) = rolled_back {
                *flag = true;
            }
            Some(Err(batch_step_failed_err(
                failure.failed_index,
                &failure.failed_command_id,
                &failure.error.to_string(),
                BatchFailureMeta {
                    failed_index: Some(failure.failed_index),
                    failed_command_id: Some(&failure.failed_command_id),
                    completed_steps: failure.failed_index,
                    rolled_back: true,
                    persisted_fs_steps: &persisted_fs_steps,
                    cause: Some(engine_error_detail(&failure.error)),
                    completed_results: None,
                },
            )))
        }
    }
}

fn handle_command_batch(
    app: &mut UiApp,
    params: &Value,
    mut recorded: Option<&mut Vec<ControlRecordedStep>>,
    mut rolled_back: Option<&mut bool>,
    outer_rollback: Option<&crate::UiAppRollbackSnapshot>,
) -> Result<Value, ControlCallError> {
    reject_unknown_keys(params, "command.batch", &["commands", "atomic"])?;
    let Some(items) = params.get("commands").and_then(Value::as_array) else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "command.batch requires a 'commands' array").into());
    };
    let atomic = opt_bool_param(params, &["atomic"])
        .map_err(|_| bad_input_pointer_err("/atomic", "command.batch 'atomic' must be a boolean"))?
        .unwrap_or(false);
    if items.len() > MAX_CONTROL_BATCH_STEPS {
        if atomic && let Some(flag) = rolled_back {
            *flag = true;
        }
        let detail = build_batch_failure_detail(BatchFailureMeta {
            failed_index: None,
            failed_command_id: None,
            completed_steps: 0,
            rolled_back: atomic,
            persisted_fs_steps: &[],
            cause: Some(json!({ "code": "RESOURCE_LIMIT", "max_steps": MAX_CONTROL_BATCH_STEPS, "got": items.len() })),
            completed_results: None,
        });
        return Err(ControlCallError {
            message: format!("command.batch exceeds maximum step limit of {MAX_CONTROL_BATCH_STEPS} (got {})", items.len()),
            detail: Some(detail),
        });
    }
    if atomic
        && let Some(res) = try_execute_pure_engine_atomic_batch(
            app,
            items,
            recorded.as_deref_mut(),
            rolled_back.as_deref_mut(),
            outer_rollback.map(|snap| &snap.session),
        )
    {
        return res;
    }

    let baseline_mutation_seq = app.mutation_seq();
    let mut rollback = if atomic {
        let prev_tracker = app.batch_undo_log.take();
        app.batch_undo_log = Some(crate::BatchUndoTracker::for_session(app.session()));
        AtomicBatchRollbackState {
            active: true,
            prev_tracker,
            baseline_session: None,
            ui_shell: None,
            any_non_read_only: false,
            any_ui_shell_mutated: false,
        }
    } else {
        AtomicBatchRollbackState {
            active: false,
            prev_tracker: None,
            baseline_session: None,
            ui_shell: None,
            any_non_read_only: false,
            any_ui_shell_mutated: false,
        }
    };
    let mut batch_steps: Vec<ControlRecordedStep> = Vec::new();
    let mut persisted_fs_steps: Vec<usize> = Vec::new();
    let max_payload_bytes = curvebook_engine::services::MAX_BATCH_OUTCOME_BYTES.min(MAX_CONTROL_LINE_BYTES.saturating_sub(512));
    let mut accumulated_bytes: usize = 64;

    let mut results = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let (cmd_id, cmd_params) = match extract_command_descriptor(item, "command.batch") {
            Ok(pair) => pair,
            Err(err) => {
                let did_rollback = rollback_or_commit_partial_batch(app, rollback, outer_rollback, recorded, batch_steps, rolled_back);
                let detail = build_batch_failure_detail(BatchFailureMeta {
                    failed_index: Some(idx),
                    failed_command_id: None,
                    completed_steps: results.len(),
                    rolled_back: did_rollback,
                    persisted_fs_steps: &persisted_fs_steps,
                    cause: Some(engine_error_detail(&err)),
                    completed_results: (!did_rollback && !results.is_empty()).then_some(results.as_slice()),
                });
                return Err(ControlCallError { message: format!("batch step {idx}: {err} (rolled_back={did_rollback})"), detail: Some(detail) });
            }
        };
        if rollback.active {
            let read_only = super::host_routing::is_command_read_only(&cmd_id, Some(&cmd_params));
            let base_cmd = cmd_id.split(':').next().unwrap_or(cmd_id.as_str());
            // UI commands and dialog openers are document-read-only but still mutate UI shell state.
            let mutates_ui_shell = (cmd_id.starts_with("ui.") && !matches!(cmd_id.as_str(), "ui.state" | "ui.canvas.preflight"))
                || matches!(
                    base_cmd,
                    "result.inspect_diagnostics"
                        | "app.about"
                        | "app.cite"
                        | "app.feedback"
                        | "app.preferences"
                        | "file.print"
                        | "view.zoomActualSize"
                );
            if !read_only {
                rollback.any_non_read_only = true;
                if outer_rollback.is_none() && rollback.baseline_session.is_none() {
                    rollback.baseline_session = Some(app.session.clone());
                }
            }
            if !read_only || mutates_ui_shell {
                rollback.any_ui_shell_mutated = true;
                if outer_rollback.is_none() && rollback.ui_shell.is_none() {
                    rollback.ui_shell = Some(app.snapshot_ui_shell());
                }
            }
        }
        let step_writes_fs = step_has_filesystem_side_effect(&cmd_id, &cmd_params);
        let step_sink = recorded.as_ref().map(|_| &mut batch_steps);
        match dispatch_command_by_id(app, &cmd_id, cmd_params, step_sink) {
            Ok(val) => {
                if step_writes_fs {
                    persisted_fs_steps.push(idx);
                }
                let step_mutated = val.get("mutated").cloned().unwrap_or(Value::Null);
                if !push_bounded_batch_entry(&mut results, &mut accumulated_bytes, max_payload_bytes, idx, &cmd_id, val) {
                    let did_rollback = rollback_or_commit_partial_batch(app, rollback, outer_rollback, recorded, batch_steps, rolled_back);
                    let (completed_steps, summary_results, msg) = if did_rollback {
                        (
                            results.len(),
                            None,
                            format!(
                                "command.batch serialized payload exceeds maximum outcome budget of {max_payload_bytes} bytes (maximum control line size {MAX_CONTROL_LINE_BYTES} bytes)"
                            ),
                        )
                    } else {
                        // `CB-1664`: non-atomic step `idx` already ran and committed; return payload-free
                        // summary entries for steps `0..=idx` instead of hiding that they ran.
                        let mut summary: Vec<Value> = results
                            .iter()
                            .enumerate()
                            .map(|(pos, entry)| {
                                json!({
                                    "index": entry.get("index").and_then(Value::as_u64).unwrap_or(pos as u64),
                                    "command": entry.get("command").and_then(Value::as_str).unwrap_or(""),
                                    "result": {
                                        "mutated": entry.pointer("/result/mutated").cloned().unwrap_or(Value::Null),
                                        "outcome_truncated": true,
                                    },
                                })
                            })
                            .collect();
                        summary.push(json!({
                            "index": idx,
                            "command": cmd_id,
                            "result": { "mutated": step_mutated, "outcome_truncated": true },
                        }));
                        (
                            idx + 1,
                            Some(summary),
                            format!(
                                "command.batch committed steps 0..={idx}, but the serialized payload exceeds maximum outcome budget of {max_payload_bytes} bytes (maximum control line size {MAX_CONTROL_LINE_BYTES} bytes)"
                            ),
                        )
                    };
                    let mut cause = json!({
                        "code": "RESOURCE_LIMIT",
                        "max_batch_outcome_bytes": max_payload_bytes,
                        "max_control_line_bytes": MAX_CONTROL_LINE_BYTES,
                    });
                    if !did_rollback && let Some(obj) = cause.as_object_mut() {
                        obj.insert(String::from("committed"), json!(true));
                    }
                    let mut err = batch_step_failed_err(
                        idx,
                        &cmd_id,
                        &msg,
                        BatchFailureMeta {
                            failed_index: did_rollback.then_some(idx),
                            failed_command_id: did_rollback.then_some(cmd_id.as_str()),
                            completed_steps,
                            rolled_back: did_rollback,
                            persisted_fs_steps: &persisted_fs_steps,
                            cause: Some(cause),
                            completed_results: summary_results.as_deref(),
                        },
                    );
                    if !did_rollback && let Some(detail_obj) = err.detail.as_mut().and_then(Value::as_object_mut) {
                        detail_obj.insert(String::from("committed"), json!(true));
                        if let Some(inner) = detail_obj.get_mut("details").and_then(Value::as_object_mut) {
                            inner.insert(String::from("committed"), json!(true));
                        }
                    }
                    return Err(err);
                }
            }
            Err(err) => {
                let did_rollback = rollback_or_commit_partial_batch(app, rollback, outer_rollback, recorded, batch_steps, rolled_back);
                return Err(batch_step_failed_err(
                    idx,
                    &cmd_id,
                    &err.message,
                    BatchFailureMeta {
                        failed_index: Some(idx),
                        failed_command_id: Some(&cmd_id),
                        completed_steps: results.len(),
                        rolled_back: did_rollback,
                        persisted_fs_steps: &persisted_fs_steps,
                        cause: err.detail,
                        completed_results: (!did_rollback && !results.is_empty()).then_some(results.as_slice()),
                    },
                ));
            }
        }
    }

    finish_committed_atomic_batch(app, rollback, outer_rollback, baseline_mutation_seq);
    if let Some(out_steps) = recorded {
        out_steps.extend(batch_steps);
    }

    Ok(json!({ "atomic": atomic, "count": results.len(), "results": results }))
}

fn handle_engine_execute(app: &mut UiApp, params: &Value, recorded: Option<&mut Vec<ControlRecordedStep>>) -> Result<Value, ControlCallError> {
    reject_unknown_keys(params, "engine.execute", &["command_id", "command", "params"])?;
    if has_non_null_key(params, "command_id") && has_non_null_key(params, "command") {
        return Err(bad_input_pointer_err("/command", "engine.execute cannot specify both `command_id` and `command`").into());
    }
    let cmd_id = opt_non_empty_str_param(params, &["command_id", "command"])?
        .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "engine.execute requires non-empty 'command_id'"))?;
    let cmd_params = match params.get("params") {
        None | Some(Value::Null) => Value::Null,
        Some(other @ Value::Object(_)) => other.clone(),
        Some(_) => return Err(bad_input_pointer_err("/params", "engine.execute 'params' must be a JSON object or null").into()),
    };
    let outcome = app.execute_control_command(cmd_id, cmd_params.clone())?;
    if let Some(steps) = recorded {
        steps.push(build_recorded_engine_step(cmd_id.to_owned(), cmd_params, &outcome));
    }
    serde_json::to_value(outcome).map_err(|err| ControlCallError::from(format!("failed to serialize engine outcome: {err}")))
}

fn handle_ui_state(app: &mut UiApp) -> Value {
    app.sync_views();
    let doc = app.session().document();
    let layout_prefs = app.workspace_layout_preferences();
    json!({
        "title": doc.title,
        "sheet_count": doc.total_sheet_count(),
        "dirty": app.session().is_dirty(),
        "active_sheet_id": doc.active_sheet_id.as_ref().map(SheetId::as_str),
        "family_anchor_sheet_id": doc.family_anchor_sheet_id.as_ref().map(SheetId::as_str),
        "navigator_open": app.nav.navigator_open,
        "inspector_open": app.nav.inspector_open,
        "family_open": app.family_open,
        "leading_collapsed_rail": layout_prefs.leading_collapsed_rail,
        "trailing_collapsed_rail": layout_prefs.trailing_collapsed_rail,
        "leading_width_pt": layout_prefs.leading_width_pt,
        "trailing_width_pt": layout_prefs.trailing_width_pt,
        "nav_split_fraction": layout_prefs.nav_split_fraction,
        "gallery_open": app.nav.gallery.open,
        "active_pane": active_pane_name(app.nav.active_pane),
        "rulers_visible": app.canvas_dialogs.rulers_visible,
        "ruler_unit": physical_unit_name(app.canvas_dialogs.ruler_unit),
        "locale": app.locale,
        "locale_display_name": locale_display_name(&app.locale),
        "is_rtl": is_rtl_locale(&app.locale),
        "decimal_separator": app.locale_preset.decimal_separator.to_string(),
        "theme_mode": theme_mode_name(app.theme.mode),
        "wcag_aa": app.theme.meets_wcag_aa(),
        "zoom": app.canvas_dialogs.canvas.zoom,
        "active_dialog": active_dialog_name(&app.canvas_dialogs.active_dialog),
        "active_inspector": app.canvas_dialogs.active_inspector.label(),
        "command_palette_open": matches!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette),
        "welcome_open": app.nav.welcome.open,
        "split_enabled": app.split.enabled,
        "split_ratio": app.split.ratio,
        "preview_filter": app.preview_filter.as_str(),
        "brushed_cell": app.brushed_cell,
        "brushed_points": app.brushed_points,
        "selected_rows": app.document().active_sheet_id.as_ref().map_or(&[][..], |sid| app.grid.selected_rows_for_sheet(sid)),
        "inline_editor_active": app.inline_editor.active,
        "preflight_issue_count": app.canvas_dialogs.preflight_issues.len(),
    })
}

fn build_doc_inspect_inventory(doc: &ProjectDocument, dirty: bool) -> Value {
    let data_sheets: Vec<Value> = doc.data_sheets.iter().map(|s| json!({ "id": s.id, "title": s.title })).collect();
    let info_sheets: Vec<Value> = doc.info_sheets.iter().map(|s| json!({ "id": s.id, "title": s.title })).collect();
    let result_sheets: Vec<Value> = doc.result_sheets.iter().map(|s| json!({ "id": s.id, "title": s.title() })).collect();
    let graph_sheets: Vec<Value> = doc.graph_sheets.iter().map(|s| json!({ "id": s.id, "title": s.title })).collect();
    let layout_sheets: Vec<Value> = doc.layout_sheets.iter().map(|s| json!({ "id": s.id, "title": s.title })).collect();
    json!({
        "inventory_only": true,
        "active_sheet_id": doc.active_sheet_id,
        "dirty": dirty,
        "data_sheets": data_sheets,
        "info_sheets": info_sheets,
        "result_sheets": result_sheets,
        "graph_sheets": graph_sheets,
        "layout_sheets": layout_sheets,
    })
}

fn validate_doc_inspect_inventory_exclusivity(
    params: &Value,
    sheet_id: Option<&SheetId>,
    include_cells_opt: Option<bool>,
) -> Result<(), ControlCallError> {
    if sheet_id.is_some() {
        let ptr = if has_non_null_key(params, "sheet_id") { "/sheet_id" } else { "/sheetId" };
        return Err(bad_input_pointer_err(ptr, "doc.inspect cannot combine `inventory_only: true` with `sheet_id`").into());
    }
    if include_cells_opt == Some(true) {
        return Err(bad_input_pointer_err("/include_cells", "doc.inspect cannot combine `inventory_only: true` with `include_cells: true`").into());
    }
    Ok(())
}

fn handle_doc_inspect(doc: &ProjectDocument, dirty: bool, file_path: Option<&std::path::Path>, params: &Value) -> Result<Value, ControlCallError> {
    reject_unknown_keys(params, "doc.inspect", &["inventory_only", "include_cells", "sheet_id", "sheetId"])?;
    let inventory_only = opt_bool_param(params, &["inventory_only"])?.unwrap_or(false);
    let include_cells_opt = opt_bool_param(params, &["include_cells"])?;
    let sheet_id = resolve_sheet_id_param(params)?;
    if inventory_only {
        validate_doc_inspect_inventory_exclusivity(params, sheet_id.as_ref(), include_cells_opt)?;
        return Ok(build_doc_inspect_inventory(doc, dirty));
    }
    let include_cells = include_cells_opt.unwrap_or(false);
    let mut val = inspect_document_control_json(doc, dirty, file_path, sheet_id.as_ref(), include_cells)?;
    let Some(obj) = val.as_object_mut() else {
        return Ok(val);
    };
    if let Some(sid) = sheet_id.as_ref() {
        if let Some(ds) = doc.data_sheet(sid)
            && (include_cells || !ds.linked_regions.is_empty())
        {
            obj.insert(String::from("linked_regions_entries"), serde_json::to_value(&ds.linked_regions).unwrap_or(Value::Null));
        } else if let Some(gs) = doc.graph_sheet(sid) {
            obj.insert(String::from("spec_kind"), json!(gs.spec.kind));
            if !gs.spec.primary_source_sheet_id.as_str().is_empty() {
                obj.insert(String::from("primary_source_sheet_id"), json!(gs.spec.primary_source_sheet_id));
            }
            obj.insert(String::from("series_count"), json!(gs.spec.series.len()));
            obj.insert(String::from("annotations_count"), json!(gs.spec.annotations.len()));
            obj.insert(String::from("comparisons_count"), json!(gs.spec.comparisons.len()));
            let series_brief: Vec<Value> = gs
                .spec
                .series
                .iter()
                .map(|s| json!({ "legend_label": s.legend_label, "source_sheet_id": s.source_sheet_id, "data_set_index": s.data_set_index }))
                .collect();
            obj.insert(String::from("series_summary"), Value::Array(series_brief));
        } else if let Some(ls) = doc.layout_sheet(sid) {
            obj.insert(String::from("width"), json!(ls.spec.width));
            obj.insert(String::from("height"), json!(ls.spec.height));
            obj.insert(String::from("unit"), json!(ls.spec.unit));
            obj.insert(String::from("orientation"), json!(ls.spec.orientation));
            obj.insert(String::from("items_count"), json!(ls.spec.items.len()));
        }
        return Ok(val);
    }

    if let Some(Value::Array(data_arr)) = obj.get_mut("data_sheets") {
        for (entry, ds) in data_arr.iter_mut().zip(doc.data_sheets.iter()) {
            if let Some(m) = entry.as_object_mut() {
                m.insert(String::from("info_sheet_id"), json!(ds.info_sheet_id));
                m.insert(String::from("linked_regions_count"), json!(ds.linked_regions.len()));
                let deps = doc.upstream_dependencies(&ds.id);
                m.insert(String::from("upstream_dependencies"), json!(deps));
            }
        }
    }
    if let Some(Value::Array(info_arr)) = obj.get_mut("info_sheets") {
        for (entry, info) in info_arr.iter_mut().zip(doc.info_sheets.iter()) {
            if let Some(m) = entry.as_object_mut() {
                m.insert(String::from("linked_data_sheets"), json!(info.linked_data_sheets));
                m.insert(String::from("notes_markdown_len"), json!(info.notes_markdown.len()));
                m.insert(String::from("constants_entries"), json!(info.constants));
            }
        }
    }
    if let Some(Value::Array(res_arr)) = obj.get_mut("result_sheets") {
        for (entry, rs) in res_arr.iter_mut().zip(doc.result_sheets.iter()) {
            if let Some(m) = entry.as_object_mut() {
                m.insert(String::from("source_sheet_id"), json!(rs.analysis.source_sheet_id));
                if !rs.analysis.selected_data_sets.is_empty() {
                    m.insert(String::from("selected_data_sets"), json!(rs.analysis.selected_data_sets));
                }
                m.insert(String::from("has_analyzable_data"), json!(rs.analyzable_data.is_some()));
                m.insert(String::from("pairwise_comparisons_count"), json!(rs.pairwise_comparisons.len()));
                m.insert(String::from("fitted_curves_count"), json!(rs.fitted_curves.len()));
                if !rs.cell_details.is_empty() {
                    m.insert(String::from("cell_details"), json!(rs.cell_details));
                }
                if matches!(&rs.analysis.kind, curvebook_doc::AnalysisKind::NonlinearRegression(nl) if nl.method == curvebook_doc::FitMethod::RobustCauchy)
                {
                    m.insert(String::from("inference_availability"), Value::String(String::from("NotApplicableInRobustMode")));
                }
                m.insert(String::from("upstream_dependencies"), json!(doc.upstream_dependencies(&rs.id)));
            }
        }
    }
    if let Some(Value::Array(graph_arr)) = obj.get_mut("graph_sheets") {
        for (entry, gs) in graph_arr.iter_mut().zip(doc.graph_sheets.iter()) {
            if let Some(m) = entry.as_object_mut() {
                let deps = doc.upstream_dependencies(&gs.id);
                m.insert(String::from("spec_kind"), json!(gs.spec.kind));
                m.insert(String::from("primary_source_sheet_id"), json!(gs.spec.primary_source_sheet_id));
                m.insert(String::from("series_count"), json!(gs.spec.series.len()));
                m.insert(String::from("annotations_count"), json!(gs.spec.annotations.len()));
                m.insert(String::from("comparisons_count"), json!(gs.spec.comparisons.len()));
                m.insert(String::from("canvas_size_pt"), json!(gs.spec.canvas_size_pt));
                m.insert(String::from("frame_preset"), json!(gs.spec.frame_preset));
                m.insert(String::from("upstream_dependencies"), json!(deps));
            }
        }
    }
    if let Some(Value::Array(layout_arr)) = obj.get_mut("layout_sheets") {
        for (entry, ls) in layout_arr.iter_mut().zip(doc.layout_sheets.iter()) {
            if let Some(m) = entry.as_object_mut() {
                let deps = doc.upstream_dependencies(&ls.id);
                m.insert(String::from("width"), json!(ls.spec.width));
                m.insert(String::from("height"), json!(ls.spec.height));
                m.insert(String::from("unit"), json!(ls.spec.unit));
                m.insert(String::from("orientation"), json!(ls.spec.orientation));
                m.insert(String::from("page_size_pt"), json!(ls.spec.page_size_pt()));
                m.insert(String::from("items_count"), json!(ls.spec.items.len()));
                m.insert(String::from("upstream_dependencies"), json!(deps));
            }
        }
    }
    let mut hooks = Vec::new();
    for rs in &doc.result_sheets {
        for hook in rs.analysis.kind.hooked_sources() {
            hooks.push(json!({ "consumer_sheet_id": rs.id, "consumer_section": "analyses", "hook": hook }));
        }
    }
    for gs in &doc.graph_sheets {
        for hook in gs.spec.inline_hooks() {
            hooks.push(json!({ "consumer_sheet_id": gs.id, "consumer_section": "graphs", "hook": hook }));
        }
    }
    for ls in &doc.layout_sheets {
        for hook in ls.spec.inline_hooks() {
            hooks.push(json!({ "consumer_sheet_id": ls.id, "consumer_section": "layouts", "hook": hook }));
        }
    }
    obj.insert(String::from("hooks"), Value::Array(hooks));
    Ok(val)
}

#[cfg(test)]
mod batch_lifecycle_tests {
    use serde_json::json;

    use super::{ControlRequest, dispatch_request, is_pure_engine_batch_step};
    use crate::UiApp;

    #[test]
    fn project_lifecycle_commands_bypass_pure_engine_fast_path_and_flush_notes_cb1886() {
        assert!(!is_pure_engine_batch_step("project.save"));
        assert!(!is_pure_engine_batch_step("project.open"));
        assert!(!is_pure_engine_batch_step("project.new"));
        assert!(!is_pure_engine_batch_step("file.new"));
        assert!(is_pure_engine_batch_step("sheet.select"));

        let mut doc = curvebook_doc::ProjectDocument::default();
        doc.add_info_sheet(curvebook_doc::InfoSheet::new_preseeded("info-1", "Lab Notes").expect("info")).expect("add info");
        let info_id = curvebook_doc::SheetId::new("info-1");
        doc.select_in_navigator(&info_id).expect("select info");
        let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let widget_id = format!("info.notes.{info_id}");
        app.interaction.text_field_buffers.insert(widget_id.clone(), crate::interaction::TextFieldEditState::new("unsaved batch note", true));
        app.interaction.pending_info_notes_commit = Some(widget_id);

        let req = ControlRequest {
            id: serde_json::Value::String(String::from("b1")),
            method: String::from("command.batch"),
            params: json!({
                "atomic": true,
                "commands": [{ "command": "project.save", "params": { "return_bytes": true } }]
            }),
        };
        let (resp, _) = dispatch_request(&mut app, req);
        assert!(resp.ok, "batch project.save must succeed: {resp:?}");
        let note_text = app.document().info_sheet(&info_id).map(|i| i.notes_markdown.as_str());
        assert_eq!(note_text, Some("unsaved batch note"), "pending info notes must be flushed before batch project.save");
    }
}

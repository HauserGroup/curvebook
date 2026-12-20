//! Core MCP tool invocation dispatch (`tools/call`), `command_run`, and single-command execution.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::ErrorCode;
use curvebook_engine::EngineError;
use curvebook_engine::cmd::{Caller, registry};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::batch::{MAX_MCP_BATCH_RESULT_BYTES, format_command_outcome_json, handle_command_batch};
use super::catalog::handle_command_list;
use super::inspect::handle_doc_inspect;
use super::live_control::{execute_remote_command, is_ui_catalog_command, ui_command_requires_attach_error};
use super::{
    MAX_TOOL_RESULT_WIRE_BYTES, McpServerState, ToolCallError, ToolCallResult, deserialize_args, trim_required_non_empty,
    validate_command_params_value,
};
use crate::errors::{self, StructuredErrorPayload};
use crate::formats;
use crate::gui_tools as crate_gui_tools;
use crate::toolsets;

/// Dispatch an MCP `tools/call` invocation onto `state`, isolating every handler inside `run_guarded`.
pub fn call_tool(state: &mut McpServerState, name: &str, arguments: Value) -> Result<ToolCallResult, ToolCallError> {
    run_guarded_tool(name, || dispatch_tool_inner(state, name, arguments))
}

/// Dispatch an MCP `tools/call` invocation with an explicit cooperative cancellation token.
pub fn call_tool_with_cancel(
    state: &mut McpServerState,
    name: &str,
    arguments: Value,
    cancel: Arc<AtomicBool>,
) -> Result<ToolCallResult, ToolCallError> {
    let prev = state.set_active_cancel_token(Some(cancel));
    let res = run_guarded_tool(name, || dispatch_tool_inner(state, name, arguments));
    let _ = state.set_active_cancel_token(prev);
    res
}

pub(crate) fn run_guarded_tool<F>(op: &str, f: F) -> Result<ToolCallResult, ToolCallError>
where
    F: FnOnce() -> Result<ToolCallResult, ToolCallError>,
{
    match curvebook_engine::guard::run_guarded(op, || Ok(f())) {
        Ok(inner_res) => inner_res,
        Err(engine_err) => Ok(errors::result_from_engine_error(&engine_err)),
    }
}

fn dispatch_tool_inner(state: &mut McpServerState, name: &str, arguments: Value) -> Result<ToolCallResult, ToolCallError> {
    let args = arguments.as_object().ok_or_else(|| ToolCallError::InvalidParams(String::from("tool arguments must be an object")))?;

    if crate_gui_tools::is_gui_tool_name(name) {
        if state.is_gui_toolset_enabled() || state.has_gui_host() {
            return crate_gui_tools::dispatch_gui_tool(state, name, args);
        }
        return Err(ToolCallError::UnknownTool(name.to_owned()));
    }

    match name {
        "doc_inspect" => handle_doc_inspect(state, args),
        "open_file" => formats::handle_open_file(state, args),
        "save_file" => formats::handle_save_file(state, args),
        "command_list" => handle_command_list(state, args),
        "command_run" => handle_command_run(state, args),
        "command_batch" => handle_command_batch(state, args),
        "render_preview" => formats::handle_render_preview(state, args),
        "export" => formats::handle_export(state, args),
        "list_toolsets" => toolsets::handle_list_toolsets(state, args),
        "enable_toolset" => toolsets::handle_enable_toolset(state, args),
        _ => {
            if let Some(spec) = toolsets::find_command_spec_by_tool_name(name)
                && state.is_toolset_enabled(spec.group)
            {
                return handle_direct_command_tool(state, spec.id, Value::Object(args.clone()));
            }
            Err(ToolCallError::UnknownTool(name.to_owned()))
        }
    }
}

/// Encode an executed command's outcome within the MCP inline budget.
///
/// The command has already run (and any mutation is committed) by the time its outcome is
/// encoded, so an oversized outcome is reported with `committed: true` and the outcome's
/// `mutated` flag; a bare error would invite a retry that applies the mutation twice (`CB-1113`).
fn encode_bounded_command_result(command_id: &str, val: Value) -> Result<ToolCallResult, ToolCallError> {
    let mutated = val.get("mutated").cloned().unwrap_or(Value::Null);
    if let Some(res) = ToolCallResult::ok_json_bounded(val, MAX_MCP_BATCH_RESULT_BYTES, MAX_TOOL_RESULT_WIRE_BYTES)? {
        return Ok(res);
    }
    let err = EngineError::with_code(
        ErrorCode::ResourceLimit,
        format!(
            "command `{command_id}` ran, but its response exceeds maximum MCP inline budget ({MAX_MCP_BATCH_RESULT_BYTES} bytes raw / {MAX_TOOL_RESULT_WIRE_BYTES} bytes wire)"
        ),
    )
    .with_remediation(
        "The command was applied: do not re-run it when `mutated` is true. Inspect the result with `doc_inspect`, write large artifacts to a guarded `path` with `return_bytes: false`, or narrow queries using `tab_id`, `max_rows`, or `include_curves: false`.",
    )
    .with_details(json!({
        "command_id": command_id,
        "committed": true,
        "mutated": mutated,
        "max_inline_result_bytes": MAX_MCP_BATCH_RESULT_BYTES,
        "max_wire_bytes": MAX_TOOL_RESULT_WIRE_BYTES,
    }));
    Ok(errors::result_from_engine_error(&err))
}

fn handle_direct_command_tool(state: &mut McpServerState, command_id: &str, params: Value) -> Result<ToolCallResult, ToolCallError> {
    match execute_single_command(state, command_id, params) {
        Ok(val) => encode_bounded_command_result(command_id, val),
        Err(err) => Ok(errors::result_from_engine_error(&err)),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CommandRunArgs {
    pub(crate) command_id: String,
    #[serde(default)]
    pub(crate) params: Option<Value>,
}

fn handle_command_run(state: &mut McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    let parsed: CommandRunArgs = deserialize_args("command_run", args)?;
    let command_id = trim_required_non_empty(parsed.command_id, "command_id")?;
    let params = validate_command_params_value(parsed.params)?;
    match execute_single_command(state, &command_id, params) {
        Ok(val) => encode_bounded_command_result(&command_id, val),
        Err(err) => Ok(errors::result_from_engine_error(&err)),
    }
}

pub(super) fn execute_single_command(state: &mut McpServerState, command_id: &str, mut params: Value) -> Result<Value, EngineError> {
    let cancel = state.current_cancel_token();
    if cancel.load(Ordering::Acquire) {
        return Err(EngineError::with_code(ErrorCode::Cancelled, format!("command `{command_id}` cancelled")).with_retryable(true));
    }

    formats::sanitize_command_params(state, &mut params)?;

    if state.control_port().is_some() {
        return execute_remote_command(state, command_id, params).map_err(engine_error_from_payload);
    }

    if is_ui_catalog_command(command_id) {
        return Err(ui_command_requires_attach_error(command_id));
    }

    let Some(spec) = registry().get(command_id) else {
        let suggestions = suggest_command_ids(command_id);
        let hint = if suggestions.is_empty() {
            String::from("Call `command_list` to discover available engine and UI commands.")
        } else {
            format!("Did you mean: {}? Inspect schemas with `command_list({{\"command_id\":\"<id>\"}})`.", suggestions.join(", "))
        };
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("unknown command `{command_id}`"))
            .with_remediation(hint)
            .with_details(json!({ "command_id": command_id, "suggestions": suggestions })));
    };

    let mutates_document = spec.effects.contains(curvebook_engine::cmd::Effects::MUTATES_DOCUMENT);
    let (outcome, dirty) = state
        .try_mutate_active_session(mutates_document, |session| {
            let out = session.execute_with_caller(command_id, params, Caller::Mcp, &cancel)?;
            Ok::<_, EngineError>((out, session.is_dirty()))
        })
        .map_err(|mut err| {
            if err.code == ErrorCode::BadInput && err.remediation.is_none() {
                err.remediation =
                    Some(format!("Inspect expected fields via `command_list` (`{{\"command_id\":\"{command_id}\",\"include_schemas\":true}}`)."));
            }
            err
        })?;
    Ok(format_command_outcome_json(&outcome, dirty))
}

fn suggest_command_ids(raw: &str) -> Vec<String> {
    let normalized = raw.trim().replace('_', ".");
    curvebook_engine::cmd::fuzzy_suggest(&normalized, '.', registry().specs().map(|spec| spec.id), 3)
}

pub(crate) fn engine_error_from_payload(payload: StructuredErrorPayload) -> EngineError {
    let mut err = EngineError::with_code(payload.code, payload.message);
    err.retryable = payload.retryable;
    err.remediation = payload.remediation;
    err.details = payload.details;
    err
}

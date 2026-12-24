//! `command_batch` MCP tool handler, atomic rollback formatting, and progress streaming.

use std::sync::atomic::Ordering;

use curvebook_doc::ErrorCode;
use curvebook_engine::cmd::Caller;
use curvebook_engine::services::{BatchCommandStep, MAX_BATCH_OUTCOME_BYTES, serialized_json_len_bounded};
use curvebook_engine::{CommandOutcome, EngineError};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::dispatch::{CommandRunArgs, execute_single_command};
use super::live_control::{execute_live_command_batch, is_ui_catalog_command, ui_command_requires_attach_error};
use super::{
    MAX_BATCH_COMMANDS, MAX_TOOL_RESULT_WIRE_BYTES, McpServerState, ToolCallError, ToolCallResult, build_progress_notification, deserialize_args,
    trim_required_non_empty, validate_command_params_value,
};
use crate::errors::{self, StructuredErrorPayload};
use crate::formats;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CommandBatchArgs {
    pub(crate) commands: Vec<Value>,
    #[serde(default)]
    pub(crate) atomic: Option<bool>,
}

/// Maximum cumulative serialized result bytes retained across a `command_batch` or single
/// `command_run` / direct command tool response (`7 MiB`).
///
/// `ToolCallResult::ok_json_bounded` emits both `structuredContent` and `content[0].text`, so
/// capping raw payloads at `7 MiB` and checking the wire-escaped envelope against
/// [`MAX_TOOL_RESULT_WIRE_BYTES`] keeps responses strictly below `MAX_RESPONSE_BYTES` (`16 MiB`).
pub(super) const MAX_MCP_BATCH_RESULT_BYTES: usize = MAX_BATCH_OUTCOME_BYTES;

pub(super) fn handle_command_batch(state: &mut McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    let parsed: CommandBatchArgs = deserialize_args("command_batch", args)?;
    if parsed.commands.len() > MAX_BATCH_COMMANDS {
        return Err(ToolCallError::InvalidParams(format!("command_batch exceeds maximum {MAX_BATCH_COMMANDS} items")));
    }

    let atomic = parsed.atomic.unwrap_or(false);
    let mut parsed_items = Vec::with_capacity(parsed.commands.len());
    for (idx, item) in parsed.commands.into_iter().enumerate() {
        if !item.is_object() {
            return Err(ToolCallError::InvalidParams(format!("batch item {idx} must be an object")));
        }
        let item_args: CommandRunArgs =
            serde_json::from_value(item).map_err(|err| ToolCallError::InvalidParams(format!("invalid command_batch item {idx}: {err}")))?;
        let command_id = trim_required_non_empty(item_args.command_id, "command_id")
            .map_err(|_| ToolCallError::InvalidParams(format!("batch item {idx} requires non-empty string \"command_id\"")))?;
        let params = validate_command_params_value(item_args.params)
            .map_err(|_| ToolCallError::InvalidParams(format!("batch item {idx} \"params\" must be an object")))?;
        parsed_items.push((command_id, params));
    }

    execute_batch_items(state, parsed_items, atomic)
}

fn execute_batch_items(state: &mut McpServerState, items: Vec<(String, Value)>, atomic: bool) -> Result<ToolCallResult, ToolCallError> {
    if state.control_port().is_some() {
        return execute_live_command_batch(state, items, atomic);
    }

    if atomic {
        return execute_headless_atomic_batch(state, items);
    }

    let mut outcomes = Vec::with_capacity(items.len());
    let total = items.len() as u64;
    let cancel = state.current_cancel_token();
    // Reserve headroom for outer `{"atomic":false,"count":...,"results":[...]}` framing.
    let mut cumulative_bytes: usize = 64;

    for (idx, (command_id, params)) in items.into_iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            let err = EngineError::with_code(ErrorCode::Cancelled, format!("command `{command_id}` cancelled")).with_retryable(true);
            return Ok(build_non_atomic_failure_result(idx, command_id, &err, outcomes));
        }
        match execute_single_command(state, &command_id, params) {
            Ok(outcome) => {
                let entry = json!({ "index": idx, "ok": true, "outcome": outcome });
                let sep_bytes = usize::from(!outcomes.is_empty());
                let remaining = MAX_MCP_BATCH_RESULT_BYTES.saturating_sub(cumulative_bytes.saturating_add(sep_bytes));
                let Some(entry_bytes) = serialized_json_len_bounded(&entry, remaining) else {
                    // `CB-1113`: step `idx` already ran and is committed (non-atomic batches never
                    // roll back), so report it as executed with a truncated outcome and keep the
                    // earlier entries, which fit the budget by construction. Reporting it as failed
                    // invited a retry that re-applied the mutation.
                    let mutated = entry.pointer("/outcome/mutated").cloned().unwrap_or(Value::Null);
                    drop(entry);
                    let err = EngineError::with_code(
                        ErrorCode::ResourceLimit,
                        format!(
                            "command_batch cumulative result size exceeds maximum {MAX_MCP_BATCH_RESULT_BYTES} byte budget at step {idx} (`{command_id}`); the step ran and its outcome was omitted, and later steps did not run"
                        ),
                    )
                    .with_remediation(
                        "Do not re-run steps up to `truncated_index`: they were applied. Run the remaining steps in a new batch, inspect the result with `inspect_project`, or write large artifacts to a guarded `path` with `return_bytes: false`.",
                    )
                    .with_details(json!({
                        "command_id": command_id,
                        "truncated_index": idx,
                        "completed_count": idx + 1,
                        "committed": true,
                        "mutated": mutated,
                        "max_batch_result_bytes": MAX_MCP_BATCH_RESULT_BYTES,
                    }));
                    return Ok(build_non_atomic_truncated_result(idx, command_id, &err, outcomes, mutated));
                };
                cumulative_bytes = cumulative_bytes.saturating_add(sep_bytes).saturating_add(entry_bytes);
                outcomes.push(entry);
                state.emit_progress((idx + 1) as u64, Some(total), Some(command_id.as_str()));
            }
            Err(err) => {
                return Ok(build_non_atomic_failure_result(idx, command_id, &err, outcomes));
            }
        }
    }

    let count = outcomes.len();
    let summary_results = summarize_committed_headless_entries(&outcomes);
    let envelope = json!({
        "atomic": false,
        "count": count,
        "results": outcomes,
    });
    if let Some(res) = ToolCallResult::ok_json_bounded(envelope, MAX_MCP_BATCH_RESULT_BYTES, MAX_TOOL_RESULT_WIRE_BYTES)? {
        return Ok(res);
    }
    let err = EngineError::with_code(
        ErrorCode::ResourceLimit,
        format!(
            "command_batch committed all {count} command(s), but the wire-serialized response exceeds maximum {MAX_TOOL_RESULT_WIRE_BYTES} byte budget"
        ),
    )
    .with_remediation(
        "Do not retry this batch: all commands were committed. Inspect results with `inspect_project` or write large artifacts to a guarded `path` with `return_bytes: false`.",
    )
    .with_details(json!({
        "atomic": false,
        "committed": true,
        "count": count,
        "max_batch_result_bytes": MAX_MCP_BATCH_RESULT_BYTES,
        "max_wire_bytes": MAX_TOOL_RESULT_WIRE_BYTES,
    }));
    let payload = StructuredErrorPayload::from_engine_error(&err);
    Ok(build_committed_oversized_batch_result(&payload, false, count, summary_results, false, None))
}

fn execute_headless_atomic_batch(state: &mut McpServerState, items: Vec<(String, Value)>) -> Result<ToolCallResult, ToolCallError> {
    let cancel = state.current_cancel_token();
    let mut steps = Vec::with_capacity(items.len());
    for (idx, (command_id, mut params)) in items.into_iter().enumerate() {
        if let Err(err) = formats::sanitize_command_params(state, &mut params) {
            return Ok(build_atomic_failure_result(idx, command_id, &err, true, Vec::new(), Vec::new(), Some(state.session().is_dirty())));
        }
        if is_ui_catalog_command(&command_id) {
            let err = ui_command_requires_attach_error(&command_id);
            return Ok(build_atomic_failure_result(idx, command_id, &err, true, Vec::new(), Vec::new(), Some(state.session().is_dirty())));
        }
        steps.push(BatchCommandStep::new(command_id, params));
    }

    let progress_token = state.active_progress_token().cloned();
    let mut active_sink = state.take_notification_sink();
    let mut buffered_progress: Vec<Value> = Vec::new();

    let any_mutating_step = steps.iter().any(|step| {
        curvebook_engine::cmd::registry()
            .get(&step.command_id)
            .is_none_or(|spec| spec.effects.contains(curvebook_engine::cmd::Effects::MUTATES_DOCUMENT))
    });
    let exec_result = state.try_mutate_active_session(any_mutating_step, |session| {
        let outcomes = session.execute_batch_atomic_with_progress(&steps, Caller::Mcp, &cancel, |done, total, cmd_id| {
            if let Some(ref token) = progress_token {
                let notif = build_progress_notification(token, done as u64, Some(total as u64), Some(cmd_id));
                if let Some(sink) = active_sink.as_mut() {
                    sink(notif);
                } else {
                    buffered_progress.push(notif);
                }
            }
        })?;
        Ok::<_, Box<curvebook_engine::services::BatchStepFailure>>((outcomes, session.is_dirty()))
    });

    if let Some(sink) = active_sink {
        state.set_notification_sink(sink);
    }
    for notif in buffered_progress {
        state.emit_notification(notif);
    }

    match exec_result {
        Ok((outcomes, dirty)) => {
            let count = outcomes.len();
            let summary_results: Vec<Value> = outcomes
                .iter()
                .enumerate()
                .map(|(idx, out)| {
                    json!({
                        "index": idx,
                        "ok": true,
                        "command_id": out.command_id,
                        "mutated": out.mutated,
                        "outcome_truncated": true,
                    })
                })
                .collect();
            let results: Vec<Value> = outcomes
                .iter()
                .enumerate()
                .map(|(idx, out)| json!({ "index": idx, "ok": true, "outcome": format_command_outcome_json(out, dirty) }))
                .collect();
            let envelope = json!({
                "atomic": true,
                "count": count,
                "results": results,
            });
            if let Some(res) = ToolCallResult::ok_json_bounded(envelope, MAX_MCP_BATCH_RESULT_BYTES, MAX_TOOL_RESULT_WIRE_BYTES)? {
                return Ok(res);
            }
            let err = EngineError::with_code(
                ErrorCode::ResourceLimit,
                format!(
                    "atomic command_batch committed all {count} command(s), but the wrapped response exceeds maximum MCP budget ({MAX_MCP_BATCH_RESULT_BYTES} bytes raw / {MAX_TOOL_RESULT_WIRE_BYTES} bytes wire)"
                ),
            )
            .with_remediation(
                "Do not retry this batch: all commands were committed. Inspect results with `inspect_project` or write large artifacts to a guarded `path` with `return_bytes: false`.",
            )
            .with_details(json!({
                "atomic": true,
                "committed": true,
                "count": count,
                "dirty": dirty,
                "max_batch_result_bytes": MAX_MCP_BATCH_RESULT_BYTES,
                "max_wire_bytes": MAX_TOOL_RESULT_WIRE_BYTES,
            }));
            let payload = StructuredErrorPayload::from_engine_error(&err);
            Ok(build_committed_oversized_batch_result(&payload, true, count, summary_results, false, Some(dirty)))
        }
        Err(failure) => {
            let dirty = state.session().is_dirty();
            let mut completed: Vec<Value> = Vec::with_capacity(failure.completed_before_failure.len());
            let mut completed_bytes: usize = 64;
            let mut completed_exceeded = false;
            for (idx, out) in failure.completed_before_failure.iter().enumerate() {
                let entry = json!({ "index": idx, "ok": true, "outcome": format_command_outcome_json(out, dirty) });
                let sep_bytes = usize::from(!completed.is_empty());
                let remaining = MAX_MCP_BATCH_RESULT_BYTES.saturating_sub(completed_bytes.saturating_add(sep_bytes));
                let Some(entry_bytes) = serialized_json_len_bounded(&entry, remaining) else {
                    completed_exceeded = true;
                    break;
                };
                completed_bytes = completed_bytes.saturating_add(sep_bytes).saturating_add(entry_bytes);
                completed.push(entry);
            }
            if completed_exceeded {
                completed.clear();
            }
            let persisted_fs: Vec<Value> =
                failure.persisted_filesystem_steps.into_iter().map(|(idx, cmd_id)| json!({ "index": idx, "command_id": cmd_id })).collect();
            let res = build_atomic_failure_result(
                failure.failed_index,
                failure.failed_command_id.clone(),
                &failure.error,
                true,
                completed,
                persisted_fs.clone(),
                Some(dirty),
            );
            if serialized_json_len_bounded(&res, MAX_TOOL_RESULT_WIRE_BYTES).is_some() {
                return Ok(res);
            }
            Ok(build_atomic_failure_result(
                failure.failed_index,
                failure.failed_command_id,
                &failure.error,
                true,
                Vec::new(),
                persisted_fs,
                Some(dirty),
            ))
        }
    }
}

pub(super) struct AtomicFailureReport<'a> {
    pub idx: usize,
    pub command_id: String,
    pub err_payload: &'a StructuredErrorPayload,
    pub session_rolled_back: bool,
    pub completed_before_failure: Vec<Value>,
    pub persisted_fs_steps: Vec<Value>,
    pub reported_fs_persisted: bool,
    pub session_dirty: Option<bool>,
}

pub(super) fn build_atomic_failure_result(
    idx: usize,
    command_id: String,
    err: &EngineError,
    session_rolled_back: bool,
    completed_before_failure: Vec<Value>,
    persisted_fs_steps: Vec<Value>,
    session_dirty: Option<bool>,
) -> ToolCallResult {
    let err_payload = StructuredErrorPayload::from_engine_error(err);
    build_atomic_failure_result_from_payload(AtomicFailureReport {
        idx,
        command_id,
        err_payload: &err_payload,
        session_rolled_back,
        completed_before_failure,
        persisted_fs_steps,
        reported_fs_persisted: false,
        session_dirty,
    })
}

pub(super) fn build_atomic_failure_result_from_payload(report: AtomicFailureReport<'_>) -> ToolCallResult {
    let AtomicFailureReport {
        idx,
        command_id,
        err_payload,
        session_rolled_back,
        completed_before_failure,
        persisted_fs_steps,
        reported_fs_persisted,
        session_dirty,
    } = report;
    let mut extra = Map::new();
    extra.insert(String::from("failed_index"), json!(idx));
    extra.insert(String::from("failed_command_id"), json!(command_id));
    extra.insert(String::from("error"), json!(err_payload.message));
    let fs_persisted = reported_fs_persisted || !persisted_fs_steps.is_empty();
    let rolled_back = session_rolled_back && !fs_persisted;
    extra.insert(String::from("atomic"), json!(true));
    extra.insert(String::from("rolled_back"), json!(rolled_back));
    extra.insert(String::from("session_rolled_back"), json!(session_rolled_back));
    extra.insert(String::from("filesystem_side_effects_persisted"), json!(fs_persisted));
    if let Some(dirty) = session_dirty {
        extra.insert(String::from("dirty"), json!(dirty));
    }
    if fs_persisted {
        if !persisted_fs_steps.is_empty() {
            extra.insert(String::from("persisted_filesystem_steps"), Value::Array(persisted_fs_steps));
        }
        extra.insert(
            String::from("warning"),
            json!("In-memory session changes were rolled back, but earlier filesystem writes could not be reverted and remain on disk."),
        );
    }
    extra.insert(String::from("completed_before_failure"), Value::Array(completed_before_failure));
    errors::result_from_payload_with_extra(err_payload, extra)
}

pub(super) fn build_non_atomic_failure_result(idx: usize, command_id: String, err: &EngineError, outcomes: Vec<Value>) -> ToolCallResult {
    let failed_entry = json!({
        "index": idx,
        "ok": false,
        "command_id": command_id,
        "error": err.message(),
        "code": err.code,
    });
    build_non_atomic_stop_result(
        err,
        outcomes,
        failed_entry,
        [("failed_index", json!(idx)), ("failed_command_id", json!(command_id)), ("completed", json!(idx))],
    )
}

/// Stop a non-atomic batch after step `idx` ran but its outcome did not fit the result budget
/// (`CB-1113`): the step is listed as `ok: true` with `outcome_truncated`, and `completed`
/// counts it.
fn build_non_atomic_truncated_result(idx: usize, command_id: String, err: &EngineError, outcomes: Vec<Value>, mutated: Value) -> ToolCallResult {
    let truncated_entry = json!({
        "index": idx,
        "ok": true,
        "command_id": command_id,
        "outcome_truncated": true,
        "mutated": mutated,
    });
    build_non_atomic_stop_result(
        err,
        outcomes,
        truncated_entry,
        [("truncated_index", json!(idx)), ("truncated_command_id", json!(command_id)), ("completed", json!(idx + 1))],
    )
}

fn build_non_atomic_stop_result(err: &EngineError, mut outcomes: Vec<Value>, last_entry: Value, fields: [(&str, Value); 3]) -> ToolCallResult {
    let err_payload = StructuredErrorPayload::from_engine_error(err);
    let make_result = |results: Vec<Value>| {
        let mut extra = Map::new();
        for (key, value) in fields.clone() {
            extra.insert(String::from(key), value);
        }
        extra.insert(String::from("error"), json!(err.message()));
        extra.insert(String::from("atomic"), json!(false));
        if err_payload.details.as_ref().and_then(|d| d.get("committed")).and_then(Value::as_bool) == Some(true) {
            extra.insert(String::from("committed"), json!(true));
        }
        extra.insert(String::from("results"), Value::Array(results));
        errors::result_from_payload_with_extra(&err_payload, extra)
    };
    outcomes.push(last_entry.clone());
    let res = make_result(outcomes);
    if serialized_json_len_bounded(&res, MAX_TOOL_RESULT_WIRE_BYTES).is_some() {
        return res;
    }
    // `CB-608`: Fall back to compact failure payload when accumulated outcomes would overflow
    // the MCP transport wire limit.
    make_result(vec![last_entry])
}

/// Summarize committed batch entries without their payloads (`CB-1664`).
fn summarize_committed_headless_entries(outcomes: &[Value]) -> Vec<Value> {
    outcomes
        .iter()
        .enumerate()
        .map(|(pos, entry)| {
            let idx = entry.get("index").and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok()).unwrap_or(pos);
            let cmd_id = entry.pointer("/outcome/command_id").and_then(Value::as_str).unwrap_or("");
            let mutated = entry.pointer("/outcome/mutated").cloned().unwrap_or(Value::Null);
            json!({
                "index": idx,
                "ok": true,
                "command_id": cmd_id,
                "mutated": mutated,
                "outcome_truncated": true,
            })
        })
        .collect()
}

pub(super) fn summarize_committed_live_outcomes(outcomes: &[Value], items: &[(String, Value)]) -> Vec<Value> {
    outcomes
        .iter()
        .enumerate()
        .map(|(pos, entry)| {
            let idx = entry.get("index").and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok()).unwrap_or(pos);
            let cmd_id =
                entry.pointer("/outcome/command_id").and_then(Value::as_str).or_else(|| items.get(idx).map(|(c, _)| c.as_str())).unwrap_or("");
            let mutated = entry.pointer("/outcome/mutated").cloned().unwrap_or(Value::Null);
            json!({
                "index": idx,
                "ok": true,
                "command_id": cmd_id,
                "mutated": mutated,
                "outcome_truncated": true,
            })
        })
        .collect()
}

/// Build a bounded `ResourceLimit` result for a batch that committed all steps (`CB-1664`),
/// explicitly reporting `committed: true` and the payload-free list of completed commands.
pub(super) fn build_committed_oversized_batch_result(
    payload: &StructuredErrorPayload,
    atomic: bool,
    count: usize,
    summary_results: Vec<Value>,
    live_attach: bool,
    dirty: Option<bool>,
) -> ToolCallResult {
    let mut base = Map::new();
    base.insert(String::from("atomic"), json!(atomic));
    base.insert(String::from("committed"), json!(true));
    base.insert(String::from("count"), json!(count));
    base.insert(String::from("completed"), json!(count));
    if live_attach {
        base.insert(String::from("live_attach"), json!(true));
    }
    if let Some(is_dirty) = dirty {
        base.insert(String::from("dirty"), json!(is_dirty));
    }
    let mut with_results = base.clone();
    with_results.insert(String::from("results"), Value::Array(summary_results));
    let full = errors::result_from_payload_with_extra(payload, with_results);
    if serialized_json_len_bounded(&full, MAX_TOOL_RESULT_WIRE_BYTES).is_some() {
        return full;
    }
    errors::result_from_payload_with_extra(payload, base)
}

pub(super) fn format_command_outcome_json(outcome: &CommandOutcome, dirty: bool) -> Value {
    let mut payload = json!({
        "command_id": outcome.command_id,
        "mutated": outcome.mutated,
        "message": outcome.message,
        "payload": outcome.payload,
        "dirty": dirty,
    });
    if !outcome.warnings.is_empty()
        && let Some(map) = payload.as_object_mut()
    {
        map.insert(String::from("warnings"), json!(outcome.warnings));
    }
    payload
}

#[cfg(test)]
mod tests {
    use curvebook_doc::ErrorCode;
    use curvebook_engine::EngineError;
    use serde_json::{Value, json};

    use super::build_non_atomic_failure_result;
    use crate::tools::{MAX_TOOL_RESULT_WIRE_BYTES, serialized_json_len_bounded};

    #[test]
    fn cb_608_non_atomic_failure_caps_oversized_wire_payload() {
        // Construct outcomes whose double-serialized wire representation exceeds MAX_TOOL_RESULT_WIRE_BYTES.
        let big = "\"".repeat(3 * 1024 * 1024);
        let outcomes = vec![json!({ "index": 0, "ok": true, "outcome": { "payload": big } })];
        let err = EngineError::with_code(ErrorCode::BadInput, "step 1 failed");
        let res = build_non_atomic_failure_result(1, String::from("table.create"), &err, outcomes);
        assert!(res.is_error);
        assert!(
            serialized_json_len_bounded(&res, MAX_TOOL_RESULT_WIRE_BYTES).is_some(),
            "compact fallback failure payload must fit within MAX_TOOL_RESULT_WIRE_BYTES"
        );
        let sc = res.structured_content.as_ref().and_then(Value::as_object);
        assert_eq!(sc.and_then(|o| o.get("failed_index")), Some(&json!(1)));
        assert_eq!(sc.and_then(|o| o.get("completed")), Some(&json!(1)));
        assert_eq!(sc.and_then(|o| o.get("results")).and_then(Value::as_array).map(Vec::len), Some(1));
    }
}

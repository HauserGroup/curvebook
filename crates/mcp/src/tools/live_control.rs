//! In-process `GuiSessionHost` trait, live `--control` command forwarding, and loopback TCP client.

use std::sync::atomic::Ordering;

use curvebook_doc::ErrorCode;
use curvebook_engine::services::{command_step_writes_filesystem, serialized_json_len_bounded};
use curvebook_engine::{EngineError, Session};
use serde_json::{Map, Value, json};

use super::batch::{
    AtomicFailureReport, MAX_MCP_BATCH_RESULT_BYTES, build_atomic_failure_result, build_atomic_failure_result_from_payload,
    build_non_atomic_failure_result,
};
use super::{MAX_TOOL_RESULT_WIRE_BYTES, McpServerState, ToolCallError, ToolCallResult};
use crate::errors::{self, StructuredErrorPayload};
use crate::formats;
use crate::ui_catalog::UI_COMMANDS;

pub(crate) use control_client::MAX_CONTROL_RESPONSE_BYTES;

/// Host-supplied in-process GUI bridge implemented outside `crates/mcp` (`L6`/`L7`) so the 8
/// `gui` MCP tools can inspect and drive a live UI without `crates/mcp` depending on `ui-egui`.
pub trait GuiSessionHost {
    /// Execute a GUI control method (`ui.inspect`, `ui.screenshot`, `ui.pointer_gesture`, etc.).
    fn call_gui(&mut self, method: &str, params: Value) -> Result<Value, EngineError>;

    /// Optional shared backing [`Session`] when running alongside an in-process GUI app so core
    /// tools and MCP `resources/*` read and mutate the same document (`R2-S12-07`).
    fn hosted_session(&self) -> Option<&Session> {
        None
    }

    /// Mutably borrow the shared backing [`Session`] for core engine/file operations (`R2-S12-07`).
    fn hosted_session_mut(&mut self) -> Option<&mut Session> {
        None
    }

    /// Synchronize UI view state after direct mutations through [`Self::hosted_session_mut`].
    fn sync_after_session_mutation(&mut self) {}
}

pub(crate) fn dispatch_gui_backend(state: &mut McpServerState, method: &str, params: Value) -> Result<Value, StructuredErrorPayload> {
    if let Some(host) = state.gui_host.as_mut() {
        return host.call_gui(method, params).map_err(|err| StructuredErrorPayload::from_engine_error(&err));
    }
    if state.control_port().is_some() {
        return state.send_live_control(method, params);
    }
    Err(StructuredErrorPayload::new(
        ErrorCode::Conflict,
        format!("GUI tool method '{method}' requires an in-process GuiSessionHost or --control-port <PORT>"),
    )
    .with_remediation("Attach an in-process GuiSessionHost or pass `--control-port <PORT>` pointing to a running CurveBook window.")
    .with_details(json!({
        "method": method,
    })))
}

fn parse_batch_failure_header(msg: &str) -> Option<(usize, String, bool)> {
    let rest = msg.strip_prefix("batch step ")?;
    let (idx_str, rest) = rest.split_once(" (")?;
    let failed_index = idx_str.parse::<usize>().ok()?;
    let (cmd_id, rest) = rest.split_once(") failed (rolled_back=")?;
    let (rb_str, _) = rest.split_once(')')?;
    let rolled_back = match rb_str {
        "true" => true,
        "false" => false,
        _ => return None,
    };
    Some((failed_index, cmd_id.to_owned(), rolled_back))
}

fn normalize_live_batch_step_outcome(cmd_id: &str, raw_outcome: Value) -> Value {
    if cmd_id == "ping" || is_ui_catalog_command(cmd_id) {
        if raw_outcome.get("command_id").is_some() && raw_outcome.get("live_attach").is_some() {
            return raw_outcome;
        }
        let mutated = raw_outcome.get("mutated").and_then(Value::as_bool).unwrap_or(cmd_id != "ping" && !is_readonly_ui_catalog_command(cmd_id));
        return json!({
            "command_id": cmd_id,
            "mutated": mutated,
            "live_attach": true,
            "result": raw_outcome,
        });
    }
    raw_outcome
}

fn push_normalized_live_batch_entries(entries: &[Value], items: &[(String, Value)], out: &mut Vec<Value>) {
    for (pos, entry) in entries.iter().enumerate() {
        let idx = entry.get("index").and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok()).unwrap_or(pos);
        let cmd_id = entry
            .get("command")
            .or_else(|| entry.get("command_id"))
            .and_then(Value::as_str)
            .or_else(|| items.get(idx).map(|(c, _)| c.as_str()))
            .unwrap_or("");
        let raw_outcome = entry.get("result").or_else(|| entry.get("outcome")).cloned().unwrap_or(Value::Null);
        let outcome = normalize_live_batch_step_outcome(cmd_id, raw_outcome);
        out.push(json!({ "index": idx, "ok": true, "outcome": outcome }));
    }
}

pub(super) fn execute_live_command_batch(
    state: &mut McpServerState,
    mut items: Vec<(String, Value)>,
    atomic: bool,
) -> Result<ToolCallResult, ToolCallError> {
    let cancel = state.current_cancel_token();
    if cancel.load(Ordering::Acquire) {
        let first_cmd = items.first().map(|(c, _)| c.clone()).unwrap_or_default();
        let err = EngineError::with_code(ErrorCode::Cancelled, format!("command `{first_cmd}` cancelled")).with_retryable(true);
        return if atomic {
            Ok(build_atomic_failure_result(0, first_cmd, &err, true, Vec::new(), Vec::new(), None))
        } else {
            Ok(build_non_atomic_failure_result(0, first_cmd, &err, Vec::new()))
        };
    }

    for (idx, (command_id, params)) in items.iter_mut().enumerate() {
        if let Err(err) = formats::sanitize_command_params(state, params) {
            return if atomic {
                Ok(build_atomic_failure_result(idx, command_id.clone(), &err, true, Vec::new(), Vec::new(), None))
            } else {
                Ok(build_non_atomic_failure_result(idx, command_id.clone(), &err, Vec::new()))
            };
        }
    }

    let total = items.len() as u64;
    let commands_json: Vec<Value> = items.iter().map(|(cmd_id, params)| json!({ "command_id": cmd_id, "params": params })).collect();
    state.emit_progress(0, Some(total), Some("batch:start"));

    match state.send_live_control("command.batch", json!({ "atomic": atomic, "commands": commands_json })) {
        Ok(remote) => {
            let raw_results = remote.get("results").and_then(Value::as_array);
            let mut outcomes = Vec::with_capacity(raw_results.map_or(0, Vec::len));
            if let Some(entries) = raw_results {
                push_normalized_live_batch_entries(entries, &items, &mut outcomes);
            }
            let count = outcomes.len();
            state.emit_progress(count as u64, Some(total), Some("batch:done"));
            let envelope = json!({
                "atomic": atomic,
                "count": count,
                "results": outcomes,
            });
            if let Some(res) = ToolCallResult::ok_json_bounded(envelope, MAX_MCP_BATCH_RESULT_BYTES, MAX_TOOL_RESULT_WIRE_BYTES)? {
                return Ok(res);
            }
            let payload = StructuredErrorPayload::new(
                ErrorCode::ResourceLimit,
                format!(
                    "live command_batch response exceeds maximum MCP budget ({MAX_MCP_BATCH_RESULT_BYTES} bytes raw / {MAX_TOOL_RESULT_WIRE_BYTES} bytes wire)"
                ),
            )
            .with_remediation("Split the batch into smaller chunks or write large artifacts to a guarded `path` with `return_bytes: false`.")
            .with_details(json!({
                "atomic": atomic,
                "count": count,
                "live_attach": true,
                "max_batch_result_bytes": MAX_MCP_BATCH_RESULT_BYTES,
                "max_wire_bytes": MAX_TOOL_RESULT_WIRE_BYTES,
            }));
            Ok(errors::result_from_payload(&payload))
        }
        Err(err_payload) => {
            let parsed_header = parse_batch_failure_header(&err_payload.message);
            let detail_idx =
                err_payload.details.as_ref().and_then(|d| d.get("failed_index")).and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok());
            let detail_completed =
                err_payload.details.as_ref().and_then(|d| d.get("completed_steps")).and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok());
            let detail_cmd = err_payload.details.as_ref().and_then(|d| d.get("failed_command_id")).and_then(Value::as_str).map(ToOwned::to_owned);
            let detail_rb = err_payload.details.as_ref().and_then(|d| d.get("rolled_back")).and_then(Value::as_bool);
            let detail_fs_persisted = err_payload.details.as_ref().and_then(|d| d.get("filesystem_side_effects_persisted")).and_then(Value::as_bool);
            let detail_dirty = err_payload.details.as_ref().and_then(|d| d.get("dirty")).and_then(Value::as_bool);

            let is_response_overflow = err_payload.code == ErrorCode::ResourceLimit;
            let has_step_failure_loc = detail_idx.is_some() || detail_completed.is_some() || parsed_header.is_some();

            // Distinguish three live batch error shapes truthfully (`AUD-13-13`):
            // 1. Explicit step failure (`failed_index` / `completed_steps` / parsed header): steps `0..executed` ran.
            // 2. Post-execution response-frame overflow without step index: ALL steps may have run & written to disk.
            // 3. Pre-execution rejection (step cap, unauthorized, malformed batch): 0 steps ran, session untouched.
            let (failed_index, fs_scan_len, default_atomic_rolled_back) = if has_step_failure_loc {
                let idx = detail_idx.or_else(|| parsed_header.as_ref().map(|(i, _, _)| *i)).or(detail_completed).unwrap_or(0);
                let scan = detail_completed.unwrap_or(idx).min(items.len());
                (idx, scan, false)
            } else if is_response_overflow {
                (items.len().saturating_sub(1), items.len(), false)
            } else {
                (0, 0, true)
            };

            let failed_command_id = detail_cmd
                .or_else(|| parsed_header.as_ref().map(|(_, cmd, _)| cmd.clone()))
                .or_else(|| items.get(failed_index).map(|(c, _)| c.clone()))
                .unwrap_or_default();
            let reported_rolled_back = detail_rb.or_else(|| parsed_header.as_ref().map(|(_, _, rb)| *rb)).or_else(|| {
                if err_payload.message.contains("(rolled_back=true)") {
                    Some(true)
                } else if err_payload.message.contains("(rolled_back=false)") {
                    Some(false)
                } else {
                    None
                }
            });

            let mut persisted_fs_steps = Vec::new();
            for (idx, (cmd_id, params)) in items.iter().take(fs_scan_len).enumerate() {
                if command_step_writes_filesystem(cmd_id, params) {
                    persisted_fs_steps.push(json!({ "index": idx, "command_id": cmd_id }));
                }
            }

            if atomic {
                let session_rolled_back = reported_rolled_back.unwrap_or(default_atomic_rolled_back);
                return Ok(build_atomic_failure_result_from_payload(AtomicFailureReport {
                    idx: failed_index,
                    command_id: failed_command_id,
                    err_payload: &err_payload,
                    session_rolled_back,
                    completed_before_failure: Vec::new(),
                    persisted_fs_steps,
                    reported_fs_persisted: detail_fs_persisted.unwrap_or(false),
                    session_dirty: detail_dirty,
                }));
            }

            let fs_persisted = detail_fs_persisted.unwrap_or(false) || !persisted_fs_steps.is_empty();
            let mut extra = Map::new();
            extra.insert(String::from("failed_index"), json!(failed_index));
            extra.insert(String::from("failed_command_id"), json!(failed_command_id));
            extra.insert(String::from("error"), json!(err_payload.message));
            extra.insert(String::from("atomic"), json!(false));
            extra.insert(String::from("rolled_back"), json!(false));
            extra.insert(String::from("session_rolled_back"), json!(false));
            extra.insert(String::from("filesystem_side_effects_persisted"), json!(fs_persisted));
            if !persisted_fs_steps.is_empty() {
                extra.insert(String::from("persisted_filesystem_steps"), Value::Array(persisted_fs_steps));
            }
            let mut step_results = Vec::new();
            if let Some(completed_entries) = err_payload.details.as_ref().and_then(|d| d.get("completed_results")).and_then(Value::as_array) {
                push_normalized_live_batch_entries(completed_entries, &items, &mut step_results);
            }
            let failed_entry = json!({
                "index": failed_index,
                "ok": false,
                "command_id": failed_command_id,
                "error": err_payload.message,
                "code": err_payload.code,
            });
            step_results.push(failed_entry.clone());
            extra.insert(String::from("completed"), json!(fs_scan_len));
            let mut compact_extra = extra.clone();
            extra.insert(String::from("results"), Value::Array(step_results));
            let res = errors::result_from_payload_with_extra(&err_payload, extra);
            if serialized_json_len_bounded(&res, MAX_TOOL_RESULT_WIRE_BYTES).is_some() {
                return Ok(res);
            }
            compact_extra.insert(String::from("results"), Value::Array(vec![failed_entry]));
            Ok(errors::result_from_payload_with_extra(&err_payload, compact_extra))
        }
    }
}

pub(super) fn ui_command_requires_attach_error(command_id: &str) -> EngineError {
    EngineError::with_code(ErrorCode::Conflict, format!("UI command '{command_id}' requires attaching to a live desktop --control <port>"))
        .with_remediation("Attach `--control-port <port>` to a live desktop session or invoke a headless engine command.")
}

fn is_readonly_ui_catalog_command(command_id: &str) -> bool {
    if let Some(spec) = UI_COMMANDS.iter().find(|s| s.id == command_id) {
        let engine_ids = spec.headless.engine_commands();
        if !engine_ids.is_empty()
            && engine_ids.iter().all(|id| {
                curvebook_engine::cmd::registry().get(id).is_some_and(|cmd| !cmd.effects.contains(curvebook_engine::cmd::Effects::MUTATES_DOCUMENT))
            })
        {
            return true;
        }
    }
    matches!(command_id, "ui.screenshot" | "ui.result.applyRemediation" | "ui.result.inspectDiagnostics")
}

pub(super) fn execute_remote_command(state: &mut McpServerState, command_id: &str, params: Value) -> Result<Value, StructuredErrorPayload> {
    if command_id == "ping" || is_ui_catalog_command(command_id) {
        let res = state.send_live_control(command_id, params)?;
        let mutated = res.get("mutated").and_then(Value::as_bool).unwrap_or(command_id != "ping" && !is_readonly_ui_catalog_command(command_id));
        return Ok(json!({
            "command_id": command_id,
            "mutated": mutated,
            "live_attach": true,
            "result": res,
        }));
    }
    state.send_live_control("engine.execute", json!({ "command_id": command_id, "params": params }))
}

pub(super) fn is_ui_catalog_command(command_id: &str) -> bool {
    UI_COMMANDS.iter().any(|spec| spec.id == command_id)
}

pub(super) const fn is_attached(state: &McpServerState) -> bool {
    state.control_port.is_some()
}

pub(super) use self::control_client::*;

pub(super) mod control_client {
    use std::ffi::OsString;
    #[cfg(test)]
    use std::io::Read;
    use std::io::{self, BufRead, BufReader, Write};
    use std::net::{SocketAddr, TcpStream};
    #[cfg(test)]
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use curvebook_doc::ErrorCode;
    use curvebook_engine::EngineError;
    use serde::Deserialize;
    use serde_json::{Map, Value};

    use crate::errors::StructuredErrorPayload;

    const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
    const DEFAULT_IO_TIMEOUT: Duration = Duration::from_secs(30);
    const HEAVY_IO_TIMEOUT: Duration = Duration::from_secs(120);
    const MIN_CONFIGURED_IO_TIMEOUT_MS: u64 = 100;
    const MAX_CONFIGURED_IO_TIMEOUT_MS: u64 = 600_000;
    /// Proactively recycle idle pooled sockets below the server's `2s` `CONTROL_CLIENT_IDLE_TIMEOUT`.
    pub(crate) const POOL_IDLE_RECYCLE: Duration = Duration::from_millis(1_500);
    pub(crate) const MAX_CONTROL_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
    const MAX_CONTROL_TOKEN_BYTES: usize = 512;
    const MAX_CONTROL_TOKEN_FILE_BYTES: usize = 1024;

    pub(crate) fn io_timeout_for_method_with_env(
        method: &str,
        env_get: &impl Fn(&str) -> Option<OsString>,
    ) -> Result<Duration, StructuredErrorPayload> {
        if let Some(raw_ms) = env_get("CURVEBOOK_CONTROL_IO_TIMEOUT_MS").filter(|v| !v.to_string_lossy().trim().is_empty()) {
            let text = raw_ms
                .to_str()
                .ok_or_else(|| StructuredErrorPayload::new(ErrorCode::BadInput, "CURVEBOOK_CONTROL_IO_TIMEOUT_MS must be valid UTF-8"))?;
            let parsed = text.trim().parse::<u64>().map_err(|_| {
                StructuredErrorPayload::new(
                    ErrorCode::BadInput,
                    format!("invalid CURVEBOOK_CONTROL_IO_TIMEOUT_MS `{text}`: expected integer milliseconds in {MIN_CONFIGURED_IO_TIMEOUT_MS}..={MAX_CONFIGURED_IO_TIMEOUT_MS}"),
                )
            })?;
            if !(MIN_CONFIGURED_IO_TIMEOUT_MS..=MAX_CONFIGURED_IO_TIMEOUT_MS).contains(&parsed) {
                return Err(StructuredErrorPayload::new(
                    ErrorCode::BadInput,
                    format!("CURVEBOOK_CONTROL_IO_TIMEOUT_MS={parsed} out of range [{MIN_CONFIGURED_IO_TIMEOUT_MS}, {MAX_CONFIGURED_IO_TIMEOUT_MS}]"),
                ));
            }
            return Ok(Duration::from_millis(parsed));
        }
        let is_heavy = matches!(
            method,
            "doc.export"
                | "command.batch"
                | "engine.execute"
                | "project.open"
                | "project.merge"
                | "project.save"
                | "project.exportPzfx"
                | "project.exportPrism"
                | "project.instantiateTemplate"
                | "table.importPrism"
                | "table.importPzfx"
                | "table.importXlsx"
                | "table.importCsv"
                | "render.preview"
                | "render.pdf"
                | "render.svg"
                | "ui.screenshot"
        );
        Ok(if is_heavy { HEAVY_IO_TIMEOUT } else { DEFAULT_IO_TIMEOUT })
    }

    #[derive(Debug, Deserialize)]
    struct ControlResponse {
        id: String,
        ok: bool,
        #[serde(default)]
        result: Value,
        error: Option<String>,
        #[serde(default)]
        error_detail: Option<Value>,
    }

    pub(crate) fn validate_control_token(raw: &str) -> Result<String, String> {
        if raw.is_empty() {
            return Err(String::from("control token must not be empty"));
        }
        if raw.len() > MAX_CONTROL_TOKEN_BYTES {
            return Err(format!("control token length {} exceeds maximum {MAX_CONTROL_TOKEN_BYTES} bytes", raw.len()));
        }
        if raw.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
            return Err(String::from("control token must not contain whitespace or control characters"));
        }
        Ok(raw.to_owned())
    }

    fn map_platform_error(err: curvebook_platform::PlatformError) -> StructuredErrorPayload {
        match err {
            curvebook_platform::PlatformError::FileTooLarge { path, limit_bytes, .. } => {
                StructuredErrorPayload::new(ErrorCode::BadInput, format!("control token file `{path}` exceeds maximum {limit_bytes} bytes"))
            }
            curvebook_platform::PlatformError::InvalidPath { reason } => StructuredErrorPayload::new(ErrorCode::BadInput, reason),
            other => StructuredErrorPayload::new(ErrorCode::IoError, other.to_string()),
        }
    }

    #[cfg(test)]
    pub(crate) fn resolve_config_dir_with_env(env_get: &impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, StructuredErrorPayload> {
        let resolved = curvebook_platform::private_fs::resolve_control_token_dir_with_env(env_get).map_err(map_platform_error)?;
        curvebook_platform::private_fs::verify_private_secret_dir(&resolved.path, "config directory", false).map_err(map_platform_error)?;
        Ok(resolved.path)
    }

    #[cfg(test)]
    pub(crate) fn control_token_file_path_with_env(
        port: u16,
        env_get: &impl Fn(&str) -> Option<OsString>,
    ) -> Result<PathBuf, StructuredErrorPayload> {
        let dir = resolve_config_dir_with_env(env_get)?;
        Ok(curvebook_platform::private_fs::control_token_file_path(&dir, port))
    }

    pub(crate) fn resolve_default_control_token(port: u16) -> Result<Option<String>, StructuredErrorPayload> {
        resolve_default_control_token_with_env(port, &|key| std::env::var_os(key))
    }

    pub(crate) fn resolve_default_control_token_with_env(
        port: u16,
        env_get: &impl Fn(&str) -> Option<OsString>,
    ) -> Result<Option<String>, StructuredErrorPayload> {
        if let Some(raw_env) = env_get("CURVEBOOK_CONTROL_TOKEN") {
            let text =
                raw_env.to_str().ok_or_else(|| StructuredErrorPayload::new(ErrorCode::BadInput, "CURVEBOOK_CONTROL_TOKEN must be valid UTF-8"))?;
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                let tok = validate_control_token(trimmed)
                    .map_err(|err| StructuredErrorPayload::new(ErrorCode::BadInput, format!("invalid CURVEBOOK_CONTROL_TOKEN: {err}")))?;
                return Ok(Some(tok));
            }
        }

        let resolved = curvebook_platform::private_fs::resolve_control_token_dir_with_env(env_get).map_err(map_platform_error)?;
        let path = curvebook_platform::private_fs::control_token_file_path(&resolved.path, port);
        if let Err((is_perm_denied, err)) =
            curvebook_platform::private_fs::verify_private_secret_dir_checked(&resolved.path, "config directory", false)
        {
            if resolved.is_implicit_home
                && is_perm_denied
                && matches!(std::fs::symlink_metadata(&path), Err(meta_err) if meta_err.kind() == std::io::ErrorKind::NotFound)
            {
                return Ok(None);
            }
            return Err(map_platform_error(err));
        }
        let Some(buf) = curvebook_platform::private_fs::read_private_secret_file(&path, MAX_CONTROL_TOKEN_FILE_BYTES).map_err(map_platform_error)?
        else {
            return Ok(None);
        };
        let text = std::str::from_utf8(&buf)
            .map_err(|_| StructuredErrorPayload::new(ErrorCode::BadInput, format!("control token file `{}` is not valid UTF-8", path.display())))?;
        let trimmed = text.trim();
        let tok = validate_control_token(trimmed)
            .map_err(|err| StructuredErrorPayload::new(ErrorCode::BadInput, format!("invalid control token file `{}`: {err}", path.display())))?;
        Ok(Some(tok))
    }

    /// Persistent keep-alive loopback control connection with upfront `"auth"` handshake and
    /// proactive idle recycling (`POOL_IDLE_RECYCLE < 2s` server timeout).
    pub(crate) struct PooledControlConnection {
        port: u16,
        stream: TcpStream,
        reader: BufReader<TcpStream>,
        last_used: Instant,
        next_req_seq: u64,
        authenticated_token: Option<String>,
    }

    enum SendRpcError {
        PreWriteIo(StructuredErrorPayload),
        PreReadReset(StructuredErrorPayload),
        PostWriteIo(StructuredErrorPayload),
        Protocol(StructuredErrorPayload),
        Application(StructuredErrorPayload),
    }

    enum ReadLineError {
        /// Peer reset the connection before any response bytes arrived (RFC 1122 §4.2.2.13:
        /// peer closed before reading our request, e.g., idle timeout or one-shot server).
        PreReadReset(String),
        /// Clean EOF before any response bytes arrived (peer may have read the request).
        Eof(String),
        Io(String),
        Oversized(String),
    }

    pub(crate) fn is_unauthorized_error(payload: &StructuredErrorPayload) -> bool {
        let lower = payload.message.to_ascii_lowercase();
        lower.contains("unauthorized") || lower.contains("invalid or missing control authentication token")
    }

    fn is_read_only_control_method(method: &str, params: &Value) -> bool {
        match method {
            "ping" | "doc.inspect" | "ui.inspect" | "ui.state" | "command.list" | "state.snapshot" => true,
            "doc.export" | "ui.screenshot" => {
                !["path", "output_path"].iter().any(|key| params.get(*key).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()))
            }
            _ => false,
        }
    }

    /// Mark a failure that happened after the request bytes were sent.
    ///
    /// The desktop may already have executed the request, so only read-only methods are flagged
    /// `retryable`; a mutating request gets `retryable: false` and a remediation to check the
    /// current state first, so clients do not apply the mutation twice (`CB-1114`).
    fn post_write_failure(payload: StructuredErrorPayload, method: &str, params: &Value) -> StructuredErrorPayload {
        if is_read_only_control_method(method, params) {
            return payload.with_retryable(true);
        }
        payload.with_retryable(false).with_remediation(
            "The desktop may have applied this request before the connection failed. Check the current state with `doc_inspect` before retrying.",
        )
    }

    fn is_quit_control_method(method: &str, params: &Value) -> bool {
        method == "app.quit" || (method == "engine.execute" && params.get("command_id").and_then(Value::as_str) == Some("app.quit"))
    }

    impl PooledControlConnection {
        fn connect(port: u16, token: Option<&str>, io_timeout: Duration) -> Result<Self, StructuredErrorPayload> {
            if port == 0 {
                return Err(StructuredErrorPayload::new(ErrorCode::BadInput, "control port must be in 1..=65535"));
            }
            let validated_token =
                token.map(validate_control_token).transpose().map_err(|err| StructuredErrorPayload::new(ErrorCode::BadInput, err))?;
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|err| {
                StructuredErrorPayload::new(ErrorCode::IoError, format!("failed to connect to desktop control port 127.0.0.1:{port}: {err}"))
                    .with_retryable(true)
                    .with_remediation("Ensure the desktop control server is running and reachable on 127.0.0.1.")
            })?;
            let _ = stream.set_nodelay(true);
            let _ = stream.set_read_timeout(Some(io_timeout));
            let _ = stream.set_write_timeout(Some(io_timeout));

            let reader_stream = stream
                .try_clone()
                .map_err(|err| StructuredErrorPayload::new(ErrorCode::IoError, format!("control stream clone failed: {err}")).with_retryable(true))?;
            let mut reader = BufReader::new(reader_stream);

            if let Some(ref tok) = validated_token {
                let auth_env = serde_json::json!({
                    "id": "mcp-auth",
                    "method": "auth",
                    "params": { "token": tok },
                });
                let auth_bytes = serde_json::to_vec(&auth_env)
                    .map_err(|err| StructuredErrorPayload::new(ErrorCode::InternalError, format!("failed to encode control auth: {err}")))?;
                stream.write_all(&auth_bytes).and_then(|()| stream.write_all(b"\n")).and_then(|()| stream.flush()).map_err(|err| {
                    StructuredErrorPayload::new(ErrorCode::IoError, format!("control auth write failed: {err}")).with_retryable(true)
                })?;
                let auth_line = read_bounded_line(&mut reader, MAX_CONTROL_RESPONSE_BYTES).map_err(read_line_error_to_payload)?;
                let auth_resp: ControlResponse = serde_json::from_slice(&auth_line)
                    .map_err(|err| StructuredErrorPayload::new(ErrorCode::CorruptData, format!("invalid control auth response JSON: {err}")))?;
                if auth_resp.id != "mcp-auth" {
                    return Err(StructuredErrorPayload::new(
                        ErrorCode::CorruptData,
                        format!("mismatched control auth response id '{}'", auth_resp.id),
                    ));
                }
                if !auth_resp.ok {
                    return Err(parse_control_error(auth_resp.error, auth_resp.error_detail));
                }
            }

            Ok(Self { port, stream, reader, last_used: Instant::now(), next_req_seq: 1, authenticated_token: validated_token })
        }

        fn is_reusable(&self, port: u16, token: Option<&str>) -> bool {
            self.port == port
                && self.authenticated_token.as_deref() == token
                && self.last_used.elapsed() < POOL_IDLE_RECYCLE
                && self.reader.buffer().is_empty()
        }

        fn probe_peer_open(&self) -> bool {
            if self.stream.set_nonblocking(true).is_err() {
                return false;
            }
            let mut probe = [0_u8; 1];
            let alive = matches!(self.stream.peek(&mut probe), Err(ref err) if err.kind() == io::ErrorKind::WouldBlock);
            if self.stream.set_nonblocking(false).is_err() {
                return false;
            }
            alive
        }

        fn send_request(
            &mut self,
            method: &str,
            params: &Value,
            io_timeout: Duration,
            max_response_bytes: usize,
            probe_before_write: bool,
        ) -> Result<Value, SendRpcError> {
            let _ = self.stream.set_read_timeout(Some(io_timeout));
            let _ = self.stream.set_write_timeout(Some(io_timeout));

            let req_id = format!("mcp-{}", self.next_req_seq);
            self.next_req_seq = self.next_req_seq.saturating_add(1);

            let mut envelope = Map::with_capacity(3);
            envelope.insert(String::from("id"), Value::String(req_id.clone()));
            envelope.insert(String::from("method"), Value::String(method.to_owned()));
            envelope.insert(String::from("params"), params.clone());
            let mut payload = serde_json::to_vec(&Value::Object(envelope)).map_err(|err| {
                SendRpcError::Protocol(StructuredErrorPayload::new(ErrorCode::InternalError, format!("failed to encode control request: {err}")))
            })?;
            payload.push(b'\n');

            // Probe right before `write` (after serialization/timeouts) to minimize the TOCTOU
            // window against peers that closed an idle or single-request socket.
            if probe_before_write && !self.probe_peer_open() {
                return Err(SendRpcError::PreWriteIo(
                    StructuredErrorPayload::new(ErrorCode::IoError, "pooled control connection closed before write").with_retryable(true),
                ));
            }

            // Distinguish a zero-byte pre-write socket failure (safe to retry even for mutating
            // RPCs) from post-write / read failures (retryable only for known read-only methods).
            let written = match self.stream.write(&payload) {
                Ok(0) => {
                    return Err(SendRpcError::PreWriteIo(
                        StructuredErrorPayload::new(ErrorCode::IoError, "control write failed: closed connection").with_retryable(true),
                    ));
                }
                Ok(n) => n,
                Err(err) => {
                    return Err(SendRpcError::PreWriteIo(
                        StructuredErrorPayload::new(ErrorCode::IoError, format!("control write failed: {err}")).with_retryable(true),
                    ));
                }
            };
            if let Some(rest) = payload.get(written..)
                && !rest.is_empty()
                && let Err(err) = self.stream.write_all(rest)
            {
                return Err(SendRpcError::PostWriteIo(
                    StructuredErrorPayload::new(ErrorCode::IoError, format!("control write failed: {err}")).with_retryable(true),
                ));
            }
            if let Err(err) = self.stream.flush() {
                return Err(SendRpcError::PostWriteIo(
                    StructuredErrorPayload::new(ErrorCode::IoError, format!("control flush failed: {err}")).with_retryable(true),
                ));
            }

            let line_bytes = read_bounded_line(&mut self.reader, max_response_bytes).map_err(|err| match err {
                ReadLineError::PreReadReset(msg) => {
                    SendRpcError::PreReadReset(StructuredErrorPayload::new(ErrorCode::IoError, msg).with_retryable(true))
                }
                ReadLineError::Eof(msg) | ReadLineError::Io(msg) => {
                    SendRpcError::PostWriteIo(StructuredErrorPayload::new(ErrorCode::IoError, msg).with_retryable(true))
                }
                ReadLineError::Oversized(msg) => SendRpcError::Protocol(StructuredErrorPayload::new(ErrorCode::ResourceLimit, msg)),
            })?;
            let resp: ControlResponse = serde_json::from_slice(&line_bytes).map_err(|err| {
                SendRpcError::Protocol(StructuredErrorPayload::new(ErrorCode::CorruptData, format!("invalid control response JSON: {err}")))
            })?;
            if resp.id != req_id {
                return Err(SendRpcError::Protocol(StructuredErrorPayload::new(
                    ErrorCode::CorruptData,
                    format!("mismatched control response id '{}'", resp.id),
                )));
            }
            self.last_used = Instant::now();
            if !resp.ok {
                return Err(SendRpcError::Application(parse_control_error(resp.error, resp.error_detail)));
            }
            Ok(resp.result)
        }

        #[cfg(test)]
        pub(crate) fn backdate_last_used(&mut self, ago: Duration) {
            self.last_used = Instant::now().checked_sub(ago).unwrap_or_else(Instant::now);
        }
    }

    fn retry_on_fresh_connection(
        conn_slot: &mut Option<PooledControlConnection>,
        port: u16,
        token: Option<&str>,
        method: &str,
        params: &Value,
        io_timeout: Duration,
        is_quit: bool,
    ) -> Result<Value, StructuredErrorPayload> {
        let mut fresh = PooledControlConnection::connect(port, token, io_timeout)?;
        match fresh.send_request(method, params, io_timeout, MAX_CONTROL_RESPONSE_BYTES, false) {
            Ok(result) => {
                if !is_quit {
                    *conn_slot = Some(fresh);
                }
                Ok(result)
            }
            Err(SendRpcError::Application(app_err)) => {
                if !is_quit && !is_unauthorized_error(&app_err) {
                    *conn_slot = Some(fresh);
                }
                Err(app_err)
            }
            Err(SendRpcError::PostWriteIo(err)) => Err(post_write_failure(err, method, params)),
            Err(SendRpcError::PreWriteIo(err) | SendRpcError::PreReadReset(err) | SendRpcError::Protocol(err)) => Err(err),
        }
    }

    pub(crate) fn send_control_pooled(
        conn_slot: &mut Option<PooledControlConnection>,
        port: u16,
        token: Option<&str>,
        method: &str,
        params: &Value,
    ) -> Result<Value, StructuredErrorPayload> {
        if port == 0 {
            return Err(StructuredErrorPayload::new(ErrorCode::BadInput, "control port must be in 1..=65535"));
        }
        let io_timeout = io_timeout_for_method_with_env(method, &|key| std::env::var_os(key))?;
        let is_quit = is_quit_control_method(method, params);
        let read_only = is_read_only_control_method(method, params);

        let was_reused = if conn_slot.as_ref().is_some_and(|c| c.is_reusable(port, token)) {
            true
        } else {
            *conn_slot = None;
            false
        };

        if conn_slot.is_none() {
            *conn_slot = Some(PooledControlConnection::connect(port, token, io_timeout)?);
        }

        let first_attempt = match conn_slot.as_mut() {
            Some(conn) => conn.send_request(method, params, io_timeout, MAX_CONTROL_RESPONSE_BYTES, was_reused),
            None => return Err(StructuredErrorPayload::new(ErrorCode::InternalError, "pooled control connection missing")),
        };

        match first_attempt {
            Ok(result) => {
                if is_quit {
                    *conn_slot = None;
                }
                Ok(result)
            }
            Err(SendRpcError::Application(payload)) => {
                if is_quit || is_unauthorized_error(&payload) {
                    *conn_slot = None;
                }
                Err(payload)
            }
            Err(SendRpcError::Protocol(payload)) => {
                *conn_slot = None;
                Err(payload)
            }
            Err(SendRpcError::PreWriteIo(payload) | SendRpcError::PreReadReset(payload)) => {
                *conn_slot = None;
                if !was_reused {
                    return Err(payload);
                }
                retry_on_fresh_connection(conn_slot, port, token, method, params, io_timeout, is_quit)
            }
            Err(SendRpcError::PostWriteIo(payload)) => {
                *conn_slot = None;
                if !(was_reused && read_only) {
                    return Err(post_write_failure(payload, method, params));
                }
                retry_on_fresh_connection(conn_slot, port, token, method, params, io_timeout, is_quit)
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn send_control_on_io<R: Read, W: Write>(
        reader_io: &mut R,
        writer_io: &mut W,
        method: &str,
        params: Value,
        max_response_bytes: usize,
    ) -> Result<Value, String> {
        send_control_envelope_on_io(reader_io, writer_io, None, method, params, max_response_bytes).map_err(|payload| payload.message)
    }

    #[cfg(test)]
    pub(crate) fn send_control_with_token_on_io<R: Read, W: Write>(
        reader_io: &mut R,
        writer_io: &mut W,
        token: Option<&str>,
        method: &str,
        params: Value,
        max_response_bytes: usize,
    ) -> Result<Value, StructuredErrorPayload> {
        send_control_envelope_on_io(reader_io, writer_io, token, method, params, max_response_bytes)
    }

    #[cfg(test)]
    pub(crate) fn send_control_envelope_on_io<R: Read, W: Write>(
        reader_io: &mut R,
        writer_io: &mut W,
        token: Option<&str>,
        method: &str,
        params: Value,
        max_response_bytes: usize,
    ) -> Result<Value, StructuredErrorPayload> {
        let req_id = String::from("mcp-1");
        let mut envelope = Map::new();
        envelope.insert(String::from("id"), Value::String(req_id.clone()));
        if let Some(tok) = token {
            let validated = validate_control_token(tok).map_err(|err| StructuredErrorPayload::new(ErrorCode::BadInput, err))?;
            envelope.insert(String::from("token"), Value::String(validated));
        }
        envelope.insert(String::from("method"), Value::String(method.to_owned()));
        envelope.insert(String::from("params"), params);

        let payload = serde_json::to_vec(&Value::Object(envelope))
            .map_err(|err| StructuredErrorPayload::new(ErrorCode::InternalError, format!("failed to encode control request: {err}")))?;

        let mut reader = BufReader::new(reader_io);
        if payload.len() > 32 * 1024
            && let Some(tok) = token
        {
            let validated = validate_control_token(tok).map_err(|err| StructuredErrorPayload::new(ErrorCode::BadInput, err))?;
            let auth_env = serde_json::json!({
                "id": "mcp-auth",
                "method": "auth",
                "params": { "token": validated },
            });
            let auth_bytes = serde_json::to_vec(&auth_env)
                .map_err(|err| StructuredErrorPayload::new(ErrorCode::InternalError, format!("failed to encode control auth: {err}")))?;
            writer_io
                .write_all(&auth_bytes)
                .and_then(|()| writer_io.write_all(b"\n"))
                .and_then(|()| writer_io.flush())
                .map_err(|err| StructuredErrorPayload::new(ErrorCode::IoError, format!("control auth write failed: {err}")).with_retryable(true))?;
            let auth_line = read_bounded_line(&mut reader, max_response_bytes).map_err(read_line_error_to_payload)?;
            let auth_resp: ControlResponse = serde_json::from_slice(&auth_line)
                .map_err(|err| StructuredErrorPayload::new(ErrorCode::CorruptData, format!("invalid control auth response JSON: {err}")))?;
            if auth_resp.id != "mcp-auth" {
                return Err(StructuredErrorPayload::new(ErrorCode::CorruptData, format!("mismatched control auth response id '{}'", auth_resp.id)));
            }
            if !auth_resp.ok {
                return Err(parse_control_error(auth_resp.error, auth_resp.error_detail));
            }
        }

        writer_io
            .write_all(&payload)
            .and_then(|()| writer_io.write_all(b"\n"))
            .and_then(|()| writer_io.flush())
            .map_err(|err| StructuredErrorPayload::new(ErrorCode::IoError, format!("control write failed: {err}")).with_retryable(true))?;

        let line_bytes = read_bounded_line(&mut reader, max_response_bytes).map_err(read_line_error_to_payload)?;
        let resp: ControlResponse = serde_json::from_slice(&line_bytes)
            .map_err(|err| StructuredErrorPayload::new(ErrorCode::CorruptData, format!("invalid control response JSON: {err}")))?;
        if resp.id != req_id {
            return Err(StructuredErrorPayload::new(ErrorCode::CorruptData, format!("mismatched control response id '{}'", resp.id)));
        }
        if !resp.ok {
            return Err(parse_control_error(resp.error, resp.error_detail));
        }
        Ok(resp.result)
    }

    fn attach_batch_header_details(mut payload: StructuredErrorPayload, raw_error: Option<&str>) -> StructuredErrorPayload {
        if let Some(msg) = raw_error
            && let Some((failed_index, failed_command_id, rolled_back)) = super::parse_batch_failure_header(msg)
        {
            let mut details = match payload.details.take() {
                Some(Value::Object(map)) => map,
                Some(other) => {
                    let mut map = Map::new();
                    map.insert(String::from("inner"), other);
                    map
                }
                None => Map::new(),
            };
            details.entry(String::from("failed_index")).or_insert_with(|| serde_json::json!(failed_index));
            details.entry(String::from("failed_command_id")).or_insert_with(|| serde_json::json!(failed_command_id));
            details.entry(String::from("rolled_back")).or_insert_with(|| serde_json::json!(rolled_back));
            payload.details = Some(Value::Object(details));
        }
        payload
    }

    fn parse_control_error(error: Option<String>, error_detail: Option<Value>) -> StructuredErrorPayload {
        let raw_error_copy = error.clone();
        if let Some(detail) = error_detail {
            if let Ok(parsed) = serde_json::from_value::<StructuredErrorPayload>(detail.clone()) {
                return attach_batch_header_details(parsed, raw_error_copy.as_deref());
            }
            if let Ok(engine_err) = serde_json::from_value::<EngineError>(detail.clone()) {
                return attach_batch_header_details(StructuredErrorPayload::from_engine_error(&engine_err), raw_error_copy.as_deref());
            }
            if let Some(code_str) = detail.get("code").and_then(Value::as_str) {
                let code = if code_str == "unauthorized" { ErrorCode::BadInput } else { ErrorCode::from_code_str(code_str) };
                let msg = detail
                    .get("message")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                    .or(error)
                    .unwrap_or_else(|| String::from("desktop control command failed"));
                let mut payload = StructuredErrorPayload::new(code, msg);
                if let Some(retryable) = detail.get("retryable").and_then(Value::as_bool) {
                    payload = payload.with_retryable(retryable);
                }
                if let Some(rem) = detail.get("remediation").and_then(Value::as_str) {
                    payload = payload.with_remediation(rem);
                } else if code_str == "unauthorized" {
                    payload = payload.with_remediation(
                        "Pass matching --control-token-file <path>, set CURVEBOOK_CONTROL_TOKEN, or verify control-<port>.token in the config directory.",
                    );
                }
                if let Some(extra) = detail.get("details") {
                    payload = payload.with_details(extra.clone());
                }
                return attach_batch_header_details(payload, raw_error_copy.as_deref());
            }
        }
        let msg = error.unwrap_or_else(|| String::from("desktop control command failed"));
        let lower = msg.to_ascii_lowercase();
        if lower.contains("unauthorized") || lower.contains("invalid or missing control authentication token") {
            return StructuredErrorPayload::new(ErrorCode::BadInput, msg).with_remediation(
                "Pass matching --control-token-file <path>, set CURVEBOOK_CONTROL_TOKEN, or verify control-<port>.token in the config directory.",
            );
        }
        if lower.contains("disabled") || lower.contains("grayed") {
            return StructuredErrorPayload::new(ErrorCode::Conflict, msg);
        }
        if lower.contains("cancelled") {
            return StructuredErrorPayload::new(ErrorCode::Cancelled, msg).with_retryable(true);
        }
        if lower.contains("exceeds maximum control line size") || (lower.contains("control response") && lower.contains("exceeds")) {
            return StructuredErrorPayload::new(ErrorCode::ResourceLimit, msg);
        }
        StructuredErrorPayload::from_message(msg)
    }

    fn read_line_error_to_payload(err: ReadLineError) -> StructuredErrorPayload {
        match err {
            ReadLineError::Oversized(msg) => StructuredErrorPayload::new(ErrorCode::ResourceLimit, msg),
            ReadLineError::PreReadReset(msg) | ReadLineError::Eof(msg) | ReadLineError::Io(msg) => {
                StructuredErrorPayload::new(ErrorCode::IoError, msg).with_retryable(true)
            }
        }
    }

    fn read_bounded_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> Result<Vec<u8>, ReadLineError> {
        let mut buf = Vec::new();
        loop {
            let avail = reader.fill_buf().map_err(|err| {
                let msg = format!("control read failed: {err}");
                if buf.is_empty()
                    && matches!(err.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionAborted)
                {
                    ReadLineError::PreReadReset(msg)
                } else {
                    ReadLineError::Io(msg)
                }
            })?;
            if avail.is_empty() {
                if buf.is_empty() {
                    return Err(ReadLineError::Eof(String::from("desktop control connection closed without response")));
                }
                return Ok(buf);
            }
            if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
                let take = pos + 1;
                if buf.len().saturating_add(take) > max_bytes {
                    return Err(ReadLineError::Oversized(format!("control response exceeds {max_bytes} bytes")));
                }
                let chunk = avail.get(..take).ok_or_else(|| ReadLineError::Io(String::from("short control read buffer")))?;
                buf.extend_from_slice(chunk);
                reader.consume(take);
                return Ok(buf);
            }
            if buf.len().saturating_add(avail.len()) > max_bytes {
                return Err(ReadLineError::Oversized(format!("control response exceeds {max_bytes} bytes")));
            }
            let take = avail.len();
            buf.extend_from_slice(avail);
            reader.consume(take);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, ErrorKind, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::control_client::POOL_IDLE_RECYCLE;
    use crate::tools::McpServerState;

    #[test]
    fn pooled_control_connection_reuses_socket_recycles_after_idle_drops_on_quit_and_refreshes_stale_token() {
        let listener = match TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(err) if err.kind() == ErrorKind::PermissionDenied => return,
            Err(err) => panic!("bind loopback: {err}"),
        };
        let addr = listener.local_addr().expect("local_addr");
        let port = addr.port();
        match TcpStream::connect_timeout(&addr, Duration::from_millis(200)) {
            Ok(s) => {
                drop(s);
                let _ = listener.accept();
            }
            Err(err) if err.kind() == ErrorKind::PermissionDenied => return,
            Err(err) => panic!("probe connect: {err}"),
        }

        let accept_count = Arc::new(AtomicUsize::new(0));
        let auth_count = Arc::new(AtomicUsize::new(0));
        let accept_c = Arc::clone(&accept_count);
        let auth_c = Arc::clone(&auth_count);

        let server = thread::spawn(move || {
            // Expect 4 accepted connections:
            // 1) initial keep-alive conn serving 3 RPCs (ping, doc.inspect, ui.state) -> client recycles after idle
            // 2) recycled conn serving 1 RPC (ping) + app.quit -> client drops on quit
            // 3) stale-token conn rejected with unauthorized
            // 4) refreshed-token conn serving 1 RPC (ping) + drop-after-write mutating test (drops without reply)
            // 5) read-only mid-flight EOF retry test (drops first conn after read, succeeds on reconnect)
            let mut conn_idx = 0_usize;
            while let Ok((mut stream, _)) = listener.accept() {
                conn_idx += 1;
                accept_c.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(stream.try_clone().expect("clone"));
                let mut authed = false;
                loop {
                    let mut line = String::new();
                    let n = reader.read_line(&mut line).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    let req: Value = serde_json::from_str(&line).expect("req json");
                    let id = req["id"].as_str().unwrap_or("").to_owned();
                    let method = req["method"].as_str().unwrap_or("");
                    if method == "auth" {
                        auth_c.fetch_add(1, Ordering::SeqCst);
                        let tok = req["params"]["token"].as_str().unwrap_or("");
                        if tok == "fresh-tok" {
                            authed = true;
                            let resp = json!({ "id": id, "ok": true, "result": { "authenticated": true } });
                            let _ = writeln!(stream, "{resp}");
                            let _ = stream.flush();
                            continue;
                        }
                        let resp = json!({
                            "id": id,
                            "ok": false,
                            "error": "unauthorized: invalid control token",
                            "error_detail": { "code": "unauthorized", "message": "unauthorized: invalid control token" }
                        });
                        let _ = writeln!(stream, "{resp}");
                        let _ = stream.flush();
                        break;
                    }
                    assert!(authed, "every request on conn #{conn_idx} must arrive after upfront auth handshake");
                    if method == "drop.mutating" || (method == "ping" && req["params"]["drop_once"] == json!(true) && conn_idx == 5) {
                        // Simulate server dropping connection AFTER reading request bytes.
                        break;
                    }
                    let resp = json!({ "id": id, "ok": true, "result": { "method": method, "id": id, "conn": conn_idx } });
                    let _ = writeln!(stream, "{resp}");
                    let _ = stream.flush();
                    if method == "app.quit" || method == "test.stop" {
                        return;
                    }
                }
            }
        });

        let mut state = McpServerState::with_control_port(port).expect("port");
        let resolve_calls = Arc::new(AtomicUsize::new(0));
        let resolve_c = Arc::clone(&resolve_calls);
        let mut resolver = move |_p: u16| {
            resolve_c.fetch_add(1, Ordering::SeqCst);
            Ok(Some(String::from("fresh-tok")))
        };

        // 1. Three sequential RPCs reuse ONE TCP connection, ONE upfront auth handshake, ONE token resolution, monotonic IDs.
        let r1 = state.send_live_control_with_resolver("ping", json!({}), &mut resolver).expect("r1");
        let r2 = state.send_live_control_with_resolver("doc.inspect", json!({}), &mut resolver).expect("r2");
        let r3 = state.send_live_control_with_resolver("ui.state", json!({}), &mut resolver).expect("r3");
        assert_eq!((&r1["conn"], &r2["conn"], &r3["conn"]), (&json!(1), &json!(1), &json!(1)));
        assert_eq!((&r1["id"], &r2["id"], &r3["id"]), (&json!("mcp-1"), &json!("mcp-2"), &json!("mcp-3")));
        assert_eq!(resolve_calls.load(Ordering::SeqCst), 1, "default token must be cached across RPCs");
        assert_eq!(accept_count.load(Ordering::SeqCst), 1);
        assert_eq!(auth_count.load(Ordering::SeqCst), 1);
        assert!(state.has_pooled_control_connection());

        // 2. Proactive idle recycle (>= 1.5s) opens conn #2 before server's 2s idle timeout.
        state.backdate_pooled_control_connection(POOL_IDLE_RECYCLE + Duration::from_millis(50));
        let r4 = state.send_live_control_with_resolver("ping", json!({}), &mut resolver).expect("r4");
        assert_eq!(r4["conn"], json!(2));
        assert_eq!(r4["id"], json!("mcp-1"), "recycled connection resets req sequence");

        // 3. `app.quit` drops the pooled connection immediately.
        // Use a non-terminating quit check? Wait: server exits on app.quit above — let's test quit at the end!
        // Instead first test stale-token invalidation + 1-shot refresh!
        state.seed_cached_default_token_for_test(Some(String::from("stale-tok")));
        let r5 = state.send_live_control_with_resolver("ping", json!({}), &mut resolver).expect("stale token must refresh once and succeed");
        assert_eq!(r5["conn"], json!(4), "conn #3 rejected stale token, conn #4 authenticated refreshed token");
        assert_eq!(resolve_calls.load(Ordering::SeqCst), 2, "unauthorized must re-read default token exactly once");

        // 4. Mutating RPC that gets EOF AFTER write must NOT retry!
        let mut_err = state.send_live_control_with_resolver("drop.mutating", json!({}), &mut resolver).expect_err("mutating EOF must fail");
        assert_eq!(mut_err.code, curvebook_doc::ErrorCode::IoError);
        // CB-1114: the desktop may already have run it, so the client must not be told to retry.
        assert!(!mut_err.retryable, "post-write failure of a mutating RPC must not be retryable: {mut_err:?}");
        assert!(mut_err.remediation.as_deref().is_some_and(|r| r.contains("may have applied")), "{mut_err:?}");
        assert!(!state.has_pooled_control_connection(), "IO error must drop pooled connection");

        // 5. Read-only RPC on a reused connection that gets EOF AFTER write auto-reconnects and succeeds!
        let prime = state.send_live_control_with_resolver("ping", json!({}), &mut resolver).expect("prime conn #5");
        assert_eq!(prime["conn"], json!(5));
        let retried = state.send_live_control_with_resolver("ping", json!({ "drop_once": true }), &mut resolver).expect("read-only must retry");
        assert_eq!(retried["conn"], json!(6), "read-only EOF on reused conn must reconnect to conn #6");

        // 6. `app.quit` drops pooled connection and cleanly terminates server.
        let quit = state.send_live_control_with_resolver("app.quit", json!({}), &mut resolver).expect("quit");
        assert_eq!(quit["method"], json!("app.quit"));
        assert!(!state.has_pooled_control_connection(), "app.quit must drop pooled connection");

        server.join().expect("server thread");
    }

    #[test]
    fn is_readonly_ui_catalog_command_classifies_readonly_and_mutating_commands() {
        use super::is_readonly_ui_catalog_command;

        assert!(is_readonly_ui_catalog_command("ui.screenshot"));
        assert!(is_readonly_ui_catalog_command("ui.result.applyRemediation"));
        assert!(is_readonly_ui_catalog_command("ui.result.inspectDiagnostics"));
        assert!(!is_readonly_ui_catalog_command("file.new"));
        assert!(!is_readonly_ui_catalog_command("edit.undo"));
        assert!(!is_readonly_ui_catalog_command("unknown.command"));
    }
}

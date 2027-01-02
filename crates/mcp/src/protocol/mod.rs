//! JSON-RPC 2.0 transport and MCP message framing over arbitrary `BufRead + Write` streams.
//!
//! Supports both LSP-style `Content-Length: N\r\n\r\n` framing and newline-delimited JSON-RPC,
//! enforcing strict size caps and zero-panic error reporting on malformed or adversarial inputs.

mod framing;
mod live_resources;
mod queue;
pub(crate) mod tasks;
#[cfg(test)]
mod tasks_tests;
#[cfg(test)]
mod tests;

use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::sync::OnceLock;

use curvebook_doc::ErrorCode;
use curvebook_engine::services::BoundedVecWriter;
use curvebook_math::SafeClamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::SERVER_NAME;
use crate::errors::{self, StructuredErrorPayload};
use crate::prompts::{get_prompt, list_prompts};
use crate::resources::{ResourceError, list_resource_templates, list_resources, read_resource};
use crate::tools::{McpLogLevel, McpServerState, ToolCallError, call_tool, list_tools_for_state};

use framing::{NextFrame, read_next_frame, write_frame, write_json_value, write_response};
#[cfg(test)]
use framing::{write_json_value_with_limit, write_response_with_limit};
use live_resources::{list_live_resources, read_live_resource};
#[cfg(test)]
use queue::serve_concurrent_inner;
pub use queue::{serve_concurrent, serve_concurrent_with_limits};
pub use tasks::{DEFAULT_POLL_INTERVAL_MS, DEFAULT_TASK_TTL_MS, MAX_CONCURRENT_TASKS, MAX_RETAINED_TASKS, MAX_TASK_TTL_MS, TaskStatus};

/// Latest MCP protocol revision supported by this server (`MCP 2.0`).
pub const MCP_PROTOCOL_VERSION: &str = "2026-07-28";

/// Latest stateful `initialize` protocol revision returned as fallback when a legacy client
/// omits `protocolVersion` or requests an unrecognized revision during `initialize`.
pub const LEGACY_INITIALIZE_PROTOCOL_VERSION: &str = "2025-11-25";

/// Guidance string advertised to MCP clients during `initialize` and `server/discover`.
pub const SERVER_INSTRUCTIONS: &str = concat!(
    "CurveBook MCP server for scientific tables, statistical analysis, curve fitting, and publication figures. ",
    "Lifecycle & default workflow: start or reset a blank workspace with `create_project`, open/import files with `open_file`, inspect state with `inspect_project` (supports `detail: 'compact'|'standard'|'full'`, `sections`, `sheet_id`, `tab_id`, `max_rows`, `max_scalars`) or resources (`sheet://<id>`, `result://<id>?include_curves=false`), fetch a single-call Markdown result summary (what ran, settings, sample sizes/exclusions, result tables, assumption checklist, and pre-flight audit notices) via `run_command` (`result.generateReport` with `include_audit: true`), discover commands with `list_commands` (`filter`, `group`, `command_id`, `include_schemas`), mutate/analyze in memory with `run_command` / `run_command_batch`, preview graphs with `render_preview`, persist native projects with `save_file`, and export figures, tables, or interchange files with `export_file`. ",
    "Optional progressive toolsets: call `list_toolsets` / `enable_toolset` (emits `notifications/tools/list_changed`) only if you want direct per-command tools or the `gui` toolset exposed in `tools/list`. ",
    "Use `fit.run` `method: 'rout'` + `identify_unstable_parameters: true` for dose-response outlier detection and identifiability diagnostics, inspect tool `annotations` before mutating/filesystem calls, and pass string arguments to `prompts/list` + `prompts/get`. ",
    "When using the `gui` toolset, prefer `ui_inspect` (AccessKit tree) and `inspect_project` to verify state, controls, and loaded data; reserve `ui_screenshot` for visual/layout checks and scope `target` (e.g. `'canvas'` or `'dialog'`) when inspecting a single panel or modal. ",
    "Multilingual guidance: canonical commands, schemas, error codes, and the primary UI are English; communicate explanations, statistical interpretations, and workflow guidance in the user's language (keeping canonical test and parameter identifiers clear). Keep the UI locale on `'en'` unless the user explicitly asks for a non-English UI locale via `ui.locale.set`; pass explicit `csv_options` (`delimiter`, `decimal_separator`) for regional spreadsheets rather than changing UI language. ",
    "Reference docs: https://curvebook.org/manual/v",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR"),
    "/automation/mcp.html",
);

/// MCP protocol revisions supported by this server across legacy stateful `initialize` and
/// stateless MCP 2.0 per-request `_meta` versioning.
pub const SUPPORTED_PROTOCOL_VERSIONS: [&str; 5] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25", "2026-07-28"];

/// Legacy stateful MCP protocol revisions negotiated during `initialize`.
pub const LEGACY_INITIALIZE_PROTOCOL_VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

/// MCP 2.0 `_meta` key declaring the per-request protocol version.
pub const META_PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";

/// MCP 2.0 `_meta` key declaring per-request client capabilities (including extensions).
pub const META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";

/// MCP 2.0 `_meta` key carrying `serverInfo` on `server/discover` responses.
pub const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// Official MCP 2.0 Tasks extension identifier (`SEP-2663`).
pub const EXT_TASKS: &str = "io.modelcontextprotocol/tasks";

/// Cache TTL advertised on `server/discover` responses (1 hour, private scope).
const DISCOVER_TTL_MS: u64 = 3_600_000;

/// Compact 64x64 CurveBook PNG app icon embedded offline for `serverInfo.icons`.
const SERVER_ICON_PNG_64: &[u8] = include_bytes!("../../../../assets/app-icon/hicolor/64x64/apps/org.curvebook.CurveBook.png");

fn server_icon_data_uri() -> &'static str {
    static ICON_URI: OnceLock<String> = OnceLock::new();
    ICON_URI.get_or_init(|| format!("data:image/png;base64,{}", curvebook_platform::base64::encode(SERVER_ICON_PNG_64))).as_str()
}

/// Maximum JSON-RPC payload size accepted by default (16 MiB).
pub const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;

/// Maximum serialized JSON-RPC response payload size emitted by default (16 MiB).
pub const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum pending frames buffered between the MCP stdio reader and dispatcher.
pub const MAX_QUEUED_FRAMES: usize = 64;

/// Maximum aggregate payload bytes buffered between the MCP stdio reader and dispatcher (32 MiB).
pub const MAX_QUEUED_BYTES: usize = 32 * 1024 * 1024;

/// Maximum oversized frame bytes safely drained before closing the transport (64 MiB).
pub const MAX_DRAIN_BYTES: usize = 64 * 1024 * 1024;

/// Maximum leading payload bytes inspected for best-effort JSON-RPC `"id"` extraction
/// when draining an oversized frame.
pub(super) const ID_SNIFF_BYTES: usize = 16 * 1024;

/// Maximum bytes permitted in a single framing header line (8 KiB).
pub const MAX_HEADER_LINE_BYTES: usize = 8 * 1024;

/// Maximum number of header lines permitted in a single `Content-Length` frame.
pub const MAX_HEADER_COUNT: usize = 32;

/// Maximum elements allowed inside a single JSON-RPC batch request array.
pub const MAX_BATCH_LEN: usize = 256;

/// JSON-RPC 2.0 Parse error code.
pub const ERR_PARSE_ERROR: i64 = -32700;

/// JSON-RPC 2.0 Invalid Request error code.
pub const ERR_INVALID_REQUEST: i64 = -32600;

/// JSON-RPC 2.0 Method not found error code.
pub const ERR_METHOD_NOT_FOUND: i64 = -32601;

/// JSON-RPC 2.0 Invalid params error code.
pub const ERR_INVALID_PARAMS: i64 = -32602;

/// JSON-RPC 2.0 Internal error code.
pub const ERR_INTERNAL_ERROR: i64 = -32603;

/// JSON-RPC server-busy error code returned when the bounded stdio queue is full.
pub const ERR_SERVER_BUSY: i64 = -32000;

/// MCP Resource not found error code.
pub const ERR_RESOURCE_NOT_FOUND: i64 = -32002;

/// MCP 2.0 `UnsupportedProtocolVersionError` code returned when a per-request `_meta` protocol
/// version is not in [`SUPPORTED_PROTOCOL_VERSIONS`].
pub const ERR_UNSUPPORTED_PROTOCOL_VERSION: i64 = -32022;

/// Wire framing mode detected for an inbound JSON-RPC message and mirrored on outbound replies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FramingMode {
    /// LSP / stdio MCP `Content-Length: N\r\n\r\n` header framing.
    #[default]
    ContentLength,
    /// Line-delimited JSON-RPC (`<json>\n`).
    Newline,
}

/// JSON-RPC 2.0 error payload object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// Outbound JSON-RPC 2.0 response envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: &'static str,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    /// Construct a successful JSON-RPC 2.0 response.
    #[must_use]
    pub fn ok(id: Value, result: Value) -> Self {
        Self { jsonrpc: "2.0", id, result: Some(result), error: None }
    }

    /// Construct an error JSON-RPC 2.0 response.
    #[must_use]
    pub fn err(id: Value, code: i64, message: impl Into<String>, data: Option<Value>) -> Self {
        Self { jsonrpc: "2.0", id, result: None, error: Some(JsonRpcError { code, message: message.into(), data }) }
    }
}

/// Run the MCP server on process stdin/stdout using a fresh headless `Session`.
pub fn run_stdio() -> io::Result<()> {
    let mut state = McpServerState::new();
    run_stdio_with_state(&mut state)
}

/// Run the MCP server on process stdin/stdout driven by an explicit [`McpServerState`].
pub fn run_stdio_with_state(state: &mut McpServerState) -> io::Result<()> {
    let mut writer = BufWriter::new(io::stdout());
    let reader = BufReader::new(io::stdin());
    serve_concurrent(reader, &mut writer, state, MAX_REQUEST_BYTES)
}

/// Run the MCP server on process stdin/stdout attached to a live desktop `--control <port>` loop.
pub fn run_stdio_with_control_port(port: u16) -> Result<(), String> {
    run_stdio_with_control_port_options(port, None)
}

/// Run the MCP server on process stdin/stdout attached to a live desktop `--control <port>` loop
/// with an optional `--control-token`.
pub fn run_stdio_with_control_port_options(port: u16, control_token: Option<&str>) -> Result<(), String> {
    let mut state = McpServerState::with_control_port(port)?;
    if let Some(token) = control_token {
        state.set_control_token(Some(token))?;
    }
    run_stdio_with_state(&mut state).map_err(|err| format!("stdio transport error: {err}"))
}

/// Serve MCP JSON-RPC 2.0 requests until EOF using [`MAX_REQUEST_BYTES`].
pub fn serve<R: BufRead, W: Write>(reader: &mut R, writer: &mut W, state: &mut McpServerState) -> io::Result<()> {
    serve_with_max_bytes(reader, writer, state, MAX_REQUEST_BYTES)
}

/// Serve MCP JSON-RPC 2.0 requests until EOF with an explicit per-request byte ceiling
/// clamped to `1..=MAX_REQUEST_BYTES`.
pub fn serve_with_max_bytes<R: BufRead, W: Write>(reader: &mut R, writer: &mut W, state: &mut McpServerState, max_bytes: usize) -> io::Result<()> {
    let mut last_mode = FramingMode::Newline;
    let effective_max = max_bytes.clamp_or_lo(1, MAX_REQUEST_BYTES);
    loop {
        match read_next_frame(reader, effective_max, last_mode)? {
            NextFrame::Eof => return Ok(()),
            NextFrame::Payload { bytes, mode } => {
                last_mode = mode;
                dispatch_and_write_payload(&bytes, mode, writer, state)?;
            }
            NextFrame::RecoverableError { id, mode, code, message } => {
                last_mode = mode;
                let resp = JsonRpcResponse::err(id, code, message, None);
                write_response(writer, &resp, mode)?;
            }
            NextFrame::FatalError { id, mode, code, message } => {
                let resp = JsonRpcResponse::err(id, code, message, None);
                write_response(writer, &resp, mode)?;
                return Ok(());
            }
        }
    }
}

enum DispatchOutput {
    Single(JsonRpcResponse),
    PreSerialized(Vec<u8>),
}

impl DispatchOutput {
    fn into_value(self) -> Option<Value> {
        match self {
            Self::Single(resp) => serde_json::to_value(resp).ok(),
            Self::PreSerialized(bytes) => serde_json::from_slice(&bytes).ok(),
        }
    }
}

pub(super) fn dispatch_and_write_payload<W: Write>(bytes: &[u8], mode: FramingMode, writer: &mut W, state: &mut McpServerState) -> io::Result<()> {
    let mut streamed_rx = None;
    if !state.has_notification_sink() {
        let (notif_tx, notif_rx) = std::sync::mpsc::channel::<Value>();
        state.set_notification_sink(Box::new(move |notif| {
            let _ = notif_tx.send(notif);
        }));
        streamed_rx = Some(notif_rx);
    }
    let reply = dispatch_payload_typed(bytes, state);
    if let Some(notif_rx) = streamed_rx {
        let _ = state.take_notification_sink();
        for notif in notif_rx.try_iter() {
            write_json_value(writer, &notif, mode)?;
        }
    }
    if let Some(reply) = reply {
        match reply {
            DispatchOutput::Single(resp) => write_response(writer, &resp, mode)?,
            DispatchOutput::PreSerialized(json_bytes) => write_frame(writer, &json_bytes, mode)?,
        }
    }
    for notif in state.take_pending_notifications() {
        write_json_value(writer, &notif, mode)?;
    }
    Ok(())
}

/// Dispatch a single raw JSON-RPC payload slice against `state`, returning `Some(Value)` when a
/// response is required or `None` when all processed items were notifications.
#[must_use]
pub fn dispatch_payload(payload: &[u8], state: &mut McpServerState) -> Option<Value> {
    dispatch_payload_typed(payload, state).and_then(DispatchOutput::into_value)
}

fn dispatch_payload_typed(payload: &[u8], state: &mut McpServerState) -> Option<DispatchOutput> {
    let value: Value = match serde_json::from_slice(payload) {
        Ok(v) => v,
        Err(err) => {
            return Some(DispatchOutput::Single(JsonRpcResponse::err(Value::Null, ERR_PARSE_ERROR, format!("parse error: {err}"), None)));
        }
    };
    dispatch_json_value_typed(value, state)
}

/// Dispatch an already-parsed JSON `Value` (single object or batch array) against `state`.
#[must_use]
pub fn dispatch_json_value(value: Value, state: &mut McpServerState) -> Option<Value> {
    dispatch_json_value_typed(value, state).and_then(DispatchOutput::into_value)
}

fn dispatch_json_value_typed(value: Value, state: &mut McpServerState) -> Option<DispatchOutput> {
    match value {
        Value::Object(obj) => dispatch_single(&obj, state).map(DispatchOutput::Single),
        Value::Array(items) => dispatch_batch_typed(&items, state, MAX_RESPONSE_BYTES),
        _ => Some(DispatchOutput::Single(JsonRpcResponse::err(Value::Null, ERR_INVALID_REQUEST, "invalid JSON-RPC request", None))),
    }
}

#[cfg(test)]
fn dispatch_batch_with_max_response_bytes(items: &[Value], state: &mut McpServerState, max_response_bytes: usize) -> Option<Value> {
    dispatch_batch_typed(items, state, max_response_bytes).and_then(DispatchOutput::into_value)
}

fn dispatch_batch_typed(items: &[Value], state: &mut McpServerState, max_response_bytes: usize) -> Option<DispatchOutput> {
    if items.is_empty() {
        return Some(DispatchOutput::Single(JsonRpcResponse::err(Value::Null, ERR_INVALID_REQUEST, "empty JSON-RPC batch", None)));
    }
    if items.len() > MAX_BATCH_LEN {
        return Some(DispatchOutput::Single(JsonRpcResponse::err(
            Value::Null,
            ERR_INVALID_REQUEST,
            format!("batch length {} exceeds maximum {MAX_BATCH_LEN}", items.len()),
            None,
        )));
    }

    // `CB-1125`: reserve room for one compact per-id error for every element up front, so that
    // when a reply overflows the budget the batch still answers every id: replies already
    // serialized are kept, the overflowing (already executed) element gets a `ResourceLimit`
    // error, and the remaining elements, which are never dispatched, get a "not executed" error.
    let reserve = items.iter().fold(0usize, |acc, item| acc.saturating_add(batch_budget_error_len(item)));
    let Some(reply_limit) = max_response_bytes.checked_sub(reserve.saturating_add(2)) else {
        return Some(DispatchOutput::Single(batch_overflow_error(max_response_bytes)));
    };

    let mut body: Vec<u8> = Vec::new();
    let mut reply_count: usize = 0;

    for (idx, item) in items.iter().enumerate() {
        let reply = match item {
            Value::Object(obj) => dispatch_single(obj, state),
            _ => Some(JsonRpcResponse::err(Value::Null, ERR_INVALID_REQUEST, "invalid batch request element", None)),
        };
        let Some(r) = reply else { continue };
        let mut writer = BoundedVecWriter::new(reply_limit.saturating_sub(body.len()));
        if serde_json::to_writer(&mut writer, &r).is_err() || writer.exceeded() {
            drop(writer);
            push_batch_reply(&mut body, &mut reply_count, &batch_budget_error(r.id, true, max_response_bytes));
            for skipped in items.get(idx + 1..).unwrap_or_default() {
                if let Some(id) = skipped_batch_reply_id(skipped) {
                    push_batch_reply(&mut body, &mut reply_count, &batch_budget_error(id, false, max_response_bytes));
                }
            }
            break;
        }
        push_batch_bytes(&mut body, &mut reply_count, writer.as_slice());
    }

    if reply_count == 0 {
        return None;
    }
    if body.len().checked_add(1).is_none_or(|n| n > max_response_bytes) {
        return Some(DispatchOutput::Single(batch_overflow_error(max_response_bytes)));
    }
    body.push(b']');
    Some(DispatchOutput::PreSerialized(body))
}

/// The single null-id error used when a batch's budget cannot hold even its per-id errors.
fn batch_overflow_error(max_response_bytes: usize) -> JsonRpcResponse {
    JsonRpcResponse::err(Value::Null, ERR_INTERNAL_ERROR, format!("batch response exceeds maximum {max_response_bytes} bytes"), None)
}

/// The id a skipped batch element would have been answered with, or `None` for notifications and
/// elements that would not get a reply.
fn skipped_batch_reply_id(item: &Value) -> Option<Value> {
    item.as_object().and_then(|obj| extract_request_id(obj).ok().flatten())
}

/// Compact per-id error for a batch element whose reply did not fit (`executed`) or that was never
/// dispatched because the budget ran out (`!executed`).
fn batch_budget_error(id: Value, executed: bool, max_response_bytes: usize) -> JsonRpcResponse {
    let (message, retryable) = if executed {
        (format!("request ran, but its reply exceeds the {max_response_bytes}-byte batch response budget"), false)
    } else {
        (format!("request not executed: the {max_response_bytes}-byte batch response budget was exhausted"), true)
    };
    rpc_error_from_payload(
        id,
        StructuredErrorPayload::new(ErrorCode::ResourceLimit, message).with_retryable(retryable).with_details(json!({ "executed": executed })),
    )
}

/// Upper bound on the bytes the budget error for `item` takes in the batch array (with its comma).
fn batch_budget_error_len(item: &Value) -> usize {
    let id = item.as_object().and_then(|obj| obj.get("id")).cloned().unwrap_or(Value::Null);
    let id = if matches!(id, Value::Null | Value::String(_) | Value::Number(_)) { id } else { Value::Null };
    [true, false]
        .into_iter()
        .map(|executed| serde_json::to_vec(&batch_budget_error(id.clone(), executed, usize::MAX)).map_or(usize::MAX, |v| v.len()))
        .max()
        .unwrap_or(usize::MAX)
        .saturating_add(1)
}

fn push_batch_bytes(body: &mut Vec<u8>, reply_count: &mut usize, bytes: &[u8]) {
    body.push(if *reply_count == 0 { b'[' } else { b',' });
    body.extend_from_slice(bytes);
    *reply_count += 1;
}

fn push_batch_reply(body: &mut Vec<u8>, reply_count: &mut usize, reply: &JsonRpcResponse) {
    if let Ok(bytes) = serde_json::to_vec(reply) {
        push_batch_bytes(body, reply_count, &bytes);
    }
}

fn dispatch_single(obj: &Map<String, Value>, state: &mut McpServerState) -> Option<JsonRpcResponse> {
    let Ok(req_id) = extract_request_id(obj) else {
        return Some(JsonRpcResponse::err(Value::Null, ERR_INVALID_REQUEST, "\"id\" must be string, number, or null", None));
    };
    let reply_id = req_id.clone().unwrap_or(Value::Null);

    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(JsonRpcResponse::err(reply_id, ERR_INVALID_REQUEST, "missing or invalid \"jsonrpc\": \"2.0\" field", None));
    }

    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return Some(JsonRpcResponse::err(reply_id, ERR_INVALID_REQUEST, "missing or non-string \"method\" field", None));
    };

    let params = match obj.get("params") {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(v @ (Value::Object(_) | Value::Array(_))) => v.clone(),
        Some(_) => {
            return Some(JsonRpcResponse::err(reply_id, ERR_INVALID_REQUEST, "\"params\" must be an object or array when present", None));
        }
    };

    dispatch_method(req_id, method, params, state)
}

fn extract_request_id(obj: &Map<String, Value>) -> Result<Option<Value>, ()> {
    let Some(raw) = obj.get("id") else {
        return Ok(None);
    };
    match raw {
        Value::Null | Value::String(_) | Value::Number(_) => Ok(Some(raw.clone())),
        Value::Bool(_) | Value::Array(_) | Value::Object(_) => Err(()),
    }
}

fn dispatch_method(req_id: Option<Value>, method: &str, params: Value, state: &mut McpServerState) -> Option<JsonRpcResponse> {
    if is_notification_method(method, req_id.is_none()) {
        // `handle_initialize` marks the session initialized; ignore `notifications/initialized`
        // (and legacy `initialized`) prior to `initialize` so a premature notification neither
        // bypasses `require_initialize` nor blocks the subsequent `initialize` handshake.
        if method == "notifications/cancelled"
            && let Some(target_id) = extract_cancelled_request_id(&params)
        {
            let _ = state.cancel_request(target_id);
        }
        return req_id.map(|id| JsonRpcResponse::ok(id, json!({})));
    }

    let id = req_id?;
    let request_protocol_version = match validate_request_meta_protocol_version(&params) {
        Ok(ver) => ver,
        Err(err_resp) => return Some(err_resp(id)),
    };
    let use_v2_result_envelope = match request_protocol_version {
        Some(ver) => ver == MCP_PROTOCOL_VERSION,
        None => state.is_v2_discovered() && !state.is_initialized(),
    };
    if method == "ping" {
        return Some(stamp_v2_result_type(JsonRpcResponse::ok(id, json!({})), use_v2_result_envelope));
    }
    if state.is_shutting_down() {
        return Some(JsonRpcResponse::err(id, ERR_INVALID_REQUEST, "server is shutting down", None));
    }
    if method == "server/discover" {
        state.mark_v2_discovered();
        return Some(handle_server_discover(id, &params, state));
    }
    if method == "initialize" {
        if state.is_initialized() {
            return Some(JsonRpcResponse::err(id, ERR_INVALID_REQUEST, "session is already initialized", None));
        }
        return Some(handle_initialize(id, &params, state));
    }
    if method == "shutdown" {
        state.mark_shutting_down();
        return Some(stamp_v2_result_type(JsonRpcResponse::ok(id, json!({})), use_v2_result_envelope));
    }
    let is_stateless_v2 = request_protocol_version == Some(MCP_PROTOCOL_VERSION);
    if state.requires_initialize() && !state.is_initialized() && !is_stateless_v2 {
        return Some(JsonRpcResponse::err(id, ERR_INVALID_REQUEST, "server is not initialized; call initialize first", None));
    }

    let (cancel_token, _active_guard) = state.cancellation_registry().begin_request(&id);
    let prev_token = state.set_active_cancel_token(Some(cancel_token));
    let response = match method {
        "tools/list" => handle_tools_list(id, &params, state),
        "tools/call" => handle_tools_call(id, params, state),
        "tasks/get" => handle_tasks_get(id, &params, state),
        "tasks/list" => handle_tasks_list(id, &params, state),
        "tasks/result" => handle_tasks_result(id, &params, state),
        "tasks/cancel" => handle_tasks_cancel(id, &params, state),
        "resources/list" => handle_resources_list(id, &params, state),
        "resources/templates/list" => handle_resources_templates_list(id, &params),
        "resources/read" => handle_resources_read(id, &params, state),
        "prompts/list" => handle_prompts_list(id, &params),
        "prompts/get" => handle_prompts_get(id, &params),
        "completions/complete" => handle_completions_complete(id, &params, state),
        "logging/setLevel" => handle_logging_set_level(id, &params, state),
        _ => JsonRpcResponse::err(id, ERR_METHOD_NOT_FOUND, format!("method not found: {method}"), None),
    };
    let _ = state.set_active_cancel_token(prev_token);
    Some(stamp_v2_result_type(response, use_v2_result_envelope))
}

pub(super) fn stamp_v2_result_type(mut response: JsonRpcResponse, enabled: bool) -> JsonRpcResponse {
    if enabled && let Some(Value::Object(map)) = response.result.as_mut() {
        map.entry(String::from("resultType")).or_insert_with(|| Value::String(String::from("complete")));
    }
    response
}

pub(super) fn extract_cancelled_request_id(params: &Value) -> Option<&Value> {
    let map = params.as_object()?;
    let candidate = map.get("requestId").or_else(|| map.get("id"))?;
    match candidate {
        Value::String(s) if !s.is_empty() => Some(candidate),
        Value::Number(_) => Some(candidate),
        _ => None,
    }
}

fn is_notification_method(method: &str, is_notification: bool) -> bool {
    is_notification || matches!(method, "notifications/initialized" | "initialized" | "notifications/cancelled")
}

fn rpc_error_from_payload(id: Value, payload: StructuredErrorPayload) -> JsonRpcResponse {
    JsonRpcResponse::err(id, ERR_INTERNAL_ERROR, payload.message.clone(), Some(payload.to_value()))
}

fn run_guarded_rpc<F>(id: Value, op: &str, f: F) -> JsonRpcResponse
where
    F: FnOnce(&Value) -> Result<JsonRpcResponse, curvebook_engine::EngineError>,
{
    match curvebook_engine::guard::run_guarded(op, || f(&id)) {
        Ok(resp) => resp,
        Err(err) => rpc_error_from_payload(id, StructuredErrorPayload::from_engine_error(&err)),
    }
}

fn validate_request_meta_protocol_version(params: &Value) -> Result<Option<&'static str>, Box<dyn FnOnce(Value) -> JsonRpcResponse>> {
    let Some(map) = params.as_object() else {
        return Ok(None);
    };
    let Some(meta_val) = map.get("_meta") else {
        return Ok(None);
    };
    if meta_val.is_null() {
        return Ok(None);
    }
    let Some(meta) = meta_val.as_object() else {
        return Err(Box::new(|id| JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "\"_meta\" must be an object", None)));
    };
    let Some(raw_ver) = meta.get(META_PROTOCOL_VERSION) else {
        return Ok(None);
    };
    if raw_ver.is_null() {
        return Ok(None);
    }
    let Some(requested) = raw_ver.as_str().filter(|s| !s.trim().is_empty()) else {
        return Err(Box::new(|id| {
            JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "\"_meta.io.modelcontextprotocol/protocolVersion\" must be a non-empty string", None)
        }));
    };
    for candidate in SUPPORTED_PROTOCOL_VERSIONS {
        if requested == candidate {
            return Ok(Some(candidate));
        }
    }
    let requested_owned = requested.to_owned();
    Err(Box::new(move |id| {
        JsonRpcResponse::err(
            id,
            ERR_UNSUPPORTED_PROTOCOL_VERSION,
            format!("Unsupported protocol version: {requested_owned}"),
            Some(json!({
                "requested": requested_owned,
                "supported": SUPPORTED_PROTOCOL_VERSIONS,
            })),
        )
    }))
}

fn server_info_json() -> Value {
    json!({
        "name": SERVER_NAME,
        "title": "CurveBook",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Offline biostatistics, curve fitting, ANOVA, survival, .pzfx/.prism import, and publication graphs.",
        "websiteUrl": "https://curvebook.org",
        "icons": [
            {
                "src": server_icon_data_uri(),
                "mimeType": "image/png",
                "sizes": ["64x64"]
            }
        ]
    })
}

/// The capability object `initialize` and `server/discover` advertise in headless mode.
///
/// Public so the published MCP server card embeds this value instead of a hand-copied literal
/// that could drift from what the server actually returns (`CB-1141`).
#[must_use]
pub fn server_capabilities() -> Value {
    server_capabilities_with_tasks(true)
}

/// The capability object `initialize` and `server/discover` advertise for a specific server state.
///
/// Omits `io.modelcontextprotocol/tasks` when running in `--control-port` / live-attach or GUI-host
/// mode where `tools/call` executes synchronously.
#[must_use]
pub fn server_capabilities_for_state(state: &McpServerState) -> Value {
    let supports_tasks = state.control_port().is_none() && !state.has_gui_host();
    server_capabilities_with_tasks(supports_tasks)
}

fn server_capabilities_with_tasks(supports_tasks: bool) -> Value {
    let mut caps = json!({
        "tools": {
            "listChanged": true
        },
        "resources": {
            "subscribe": false,
            "listChanged": true
        },
        "prompts": {
            "listChanged": false
        },
        "completions": {},
        "logging": {}
    });
    if supports_tasks && let Some(obj) = caps.as_object_mut() {
        obj.insert(
            String::from("extensions"),
            json!({
                EXT_TASKS: {
                    "list": {},
                    "cancel": true,
                    "requests": {
                        "tools": {
                            "call": {}
                        }
                    }
                }
            }),
        );
    }
    caps
}

fn handle_server_discover(id: Value, params: &Value, state: &McpServerState) -> JsonRpcResponse {
    if !params.is_object() {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "server/discover params must be an object", None);
    }
    let info = server_info_json();
    JsonRpcResponse::ok(
        id,
        json!({
            "resultType": "complete",
            "supportedVersions": SUPPORTED_PROTOCOL_VERSIONS,
            "capabilities": server_capabilities_for_state(state),
            "serverInfo": info,
            "_meta": {
                META_SERVER_INFO: server_info_json()
            },
            "instructions": SERVER_INSTRUCTIONS,
            "ttlMs": DISCOVER_TTL_MS,
            "cacheScope": "private"
        }),
    )
}

fn handle_initialize(id: Value, params: &Value, state: &mut McpServerState) -> JsonRpcResponse {
    if !params.is_object() {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "initialize params must be an object", None);
    }
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let negotiated = negotiate_protocol_version(requested);
    state.mark_initialized();
    JsonRpcResponse::ok(
        id,
        json!({
            "protocolVersion": negotiated,
            "capabilities": server_capabilities_for_state(state),
            "serverInfo": server_info_json(),
            "instructions": SERVER_INSTRUCTIONS
        }),
    )
}

fn negotiate_protocol_version(requested: Option<&str>) -> &'static str {
    if let Some(req) = requested {
        for candidate in LEGACY_INITIALIZE_PROTOCOL_VERSIONS {
            if req == candidate {
                return candidate;
            }
        }
    }
    LEGACY_INITIALIZE_PROTOCOL_VERSION
}

fn handle_tasks_get(id: Value, params: &Value, state: &mut McpServerState) -> JsonRpcResponse {
    let Some(map) = params.as_object() else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "tasks/get params must be an object", None);
    };
    let Some(task_id) = map.get("taskId").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "tasks/get requires a non-empty string \"taskId\"", None);
    };
    let registry = state.task_registry();
    match registry.get_task(task_id, state) {
        Ok(result) => JsonRpcResponse::ok(id, result),
        Err((code, msg)) => JsonRpcResponse::err(id, code, msg, None),
    }
}

fn handle_tasks_list(id: Value, params: &Value, state: &McpServerState) -> JsonRpcResponse {
    if !params.is_object() {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "tasks/list params must be an object", None);
    }
    match state.task_registry().list_tasks() {
        Ok(result) => JsonRpcResponse::ok(id, result),
        Err((code, msg)) => JsonRpcResponse::err(id, code, msg, None),
    }
}

fn handle_tasks_result(id: Value, params: &Value, state: &mut McpServerState) -> JsonRpcResponse {
    let Some(map) = params.as_object() else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "tasks/result params must be an object", None);
    };
    let Some(task_id) = map.get("taskId").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "tasks/result requires a non-empty string \"taskId\"", None);
    };
    let registry = state.task_registry();
    match registry.get_task_result(task_id, state) {
        Ok(result) => JsonRpcResponse::ok(id, result),
        Err((code, msg, data)) => JsonRpcResponse::err(id, code, msg, data),
    }
}

fn handle_tasks_cancel(id: Value, params: &Value, state: &mut McpServerState) -> JsonRpcResponse {
    let Some(map) = params.as_object() else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "tasks/cancel params must be an object", None);
    };
    let Some(task_id) = map.get("taskId").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "tasks/cancel requires a non-empty string \"taskId\"", None);
    };
    match state.task_registry().cancel_task(task_id) {
        Ok(result) => JsonRpcResponse::ok(id, result),
        Err((code, msg)) => JsonRpcResponse::err(id, code, msg, None),
    }
}

fn handle_tools_list(id: Value, params: &Value, state: &mut McpServerState) -> JsonRpcResponse {
    if !params.is_object() {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "tools/list params must be an object", None);
    }
    JsonRpcResponse::ok(id, json!({ "tools": list_tools_for_state(state) }))
}

fn handle_completions_complete(id: Value, params: &Value, state: &mut McpServerState) -> JsonRpcResponse {
    match crate::completions::handle_complete(params, state) {
        Ok(result) => JsonRpcResponse::ok(id, result),
        Err((code, msg)) => JsonRpcResponse::err(id, code, msg, None),
    }
}

fn handle_logging_set_level(id: Value, params: &Value, state: &mut McpServerState) -> JsonRpcResponse {
    let Some(map) = params.as_object() else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "logging/setLevel params must be an object", None);
    };
    let Some(raw_level) = map.get("level").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "logging/setLevel requires a non-empty string \"level\"", None);
    };
    let Some(level) = McpLogLevel::parse(raw_level) else {
        return JsonRpcResponse::err(
            id,
            ERR_INVALID_PARAMS,
            format!("unsupported logging level '{raw_level}'; expected one of: debug, info, notice, warning, error, critical, alert, emergency"),
            None,
        );
    };
    state.set_log_level(Some(level));
    JsonRpcResponse::ok(id, json!({}))
}

fn extract_progress_token(map: &Map<String, Value>) -> Result<Option<Value>, &'static str> {
    let Some(meta) = map.get("_meta") else {
        return Ok(None);
    };
    if meta.is_null() {
        return Ok(None);
    }
    let Some(meta_obj) = meta.as_object() else {
        return Err("tools/call \"_meta\" must be an object");
    };
    let Some(tok) = meta_obj.get("progressToken") else {
        return Ok(None);
    };
    if tok.is_null() {
        return Ok(None);
    }
    match tok {
        Value::String(s) if !s.is_empty() => Ok(Some(tok.clone())),
        Value::Number(_) => Ok(Some(tok.clone())),
        _ => Err("tools/call \"_meta.progressToken\" must be a non-empty string or number"),
    }
}

fn spec_params_may_rename_sheet(cmd_id: &str, params: Option<&Value>) -> bool {
    matches!(cmd_id, "graph.setSpec" | "layout.setSpec")
        && params.is_some_and(|p| p.get("title").is_some_and(|v| !v.is_null()) || p.pointer("/spec/title").is_some_and(|v| !v.is_null()))
}

fn tool_may_change_sheet_inventory(name: &str, arguments: &Value) -> bool {
    match crate::tools::canonical_core_tool_name(name) {
        "inspect_project" | "audit_project" | "list_commands" | "list_toolsets" | "enable_toolset" | "render_preview" | "export_file"
        | "save_file" | "ui_inspect" | "ui_screenshot" | "ui_switch_tab" => false,
        "create_project" | "open_file" | "ui_pointer_gesture" | "ui_type_text" | "ui_press_key" | "ui_invoke_menu" => true,
        "run_command" => arguments
            .get("command_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .is_none_or(|cmd| command_id_may_change_sheet_inventory(cmd) || spec_params_may_rename_sheet(cmd, arguments.get("params"))),
        "run_command_batch" => arguments.get("commands").and_then(Value::as_array).is_none_or(|items| {
            items.iter().any(|item| {
                item.get("command_id")
                    .or_else(|| item.get("command"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .is_none_or(|cmd| command_id_may_change_sheet_inventory(cmd) || spec_params_may_rename_sheet(cmd, item.get("params")))
            })
        }),
        _ => crate::toolsets::find_command_spec_by_tool_name(name)
            .is_none_or(|spec| command_id_may_change_sheet_inventory(spec.id) || spec_params_may_rename_sheet(spec.id, Some(arguments))),
    }
}

fn payload_reports_sheet_change(val: &Value) -> bool {
    let has_non_empty = |key: &str| val.get(key).and_then(Value::as_array).is_some_and(|arr| !arr.is_empty());
    if has_non_empty("created_sheets") || has_non_empty("deleted_sheets") {
        return true;
    }
    val.get("command_id").and_then(Value::as_str).is_some_and(command_id_may_change_sheet_inventory)
}

fn command_id_may_change_sheet_inventory(cmd_id: &str) -> bool {
    let Some(spec) = curvebook_engine::cmd::registry().get(cmd_id) else {
        return matches!(cmd_id, "file.new" | "graph.duplicate" | "layout.duplicate");
    };
    if !spec.effects.contains(curvebook_engine::cmd::Effects::MUTATES_DOCUMENT) {
        return false;
    }
    matches!(spec.group, curvebook_engine::cmd::CommandGroup::Sheet | curvebook_engine::cmd::CommandGroup::Edit)
        || matches!(
            cmd_id,
            "project.new"
                | "project.open"
                | "project.openExample"
                | "project.merge"
                | "project.instantiateTemplate"
                | "project.restoreCheckpoint"
                | "table.importCsv"
                | "table.importXlsx"
                | "table.importPzfx"
                | "table.importPrism"
                | "table.importPlateMap"
                | "table.importTidyLong"
                | "table.simulateDistributions"
                | "table.simulateXy"
                | "analysis.add"
                | "analysis.run"
                | "analyze.run"
                | "stats.run"
                | "fit.run"
                | "transform.run"
                | "graph.create"
                | "graph.initialize"
                | "graph.duplicate"
                | "info.create"
                | "layout.create"
                | "layout.duplicate"
        )
}

fn ui_tool_result_reports_no_mutation(name: &str, result: &crate::tools::ToolCallResult) -> bool {
    if !matches!(name, "ui_pointer_gesture" | "ui_type_text" | "ui_press_key" | "ui_invoke_menu") {
        return false;
    }
    let Some(sc) = result.structured_content.as_ref() else {
        return false;
    };
    sc.get("mutated").and_then(Value::as_bool) == Some(false) && !payload_reports_sheet_change(sc)
}

fn live_tool_result_reports_sheet_change(name: &str, result: &crate::tools::ToolCallResult) -> bool {
    if matches!(name, "open_file" | "create_project") {
        return true;
    }
    let Some(sc) = result.structured_content.as_ref() else {
        return false;
    };
    if payload_reports_sheet_change(sc) {
        return true;
    }
    sc.get("results").and_then(Value::as_array).is_some_and(|results| {
        results
            .iter()
            .any(|entry| entry.get("ok").and_then(Value::as_bool) == Some(true) && entry.get("outcome").is_some_and(payload_reports_sheet_change))
    })
}

fn handle_tools_call(id: Value, params: Value, state: &mut McpServerState) -> JsonRpcResponse {
    let Some(map) = params.as_object() else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "tools/call params must be an object", None);
    };
    let Some(name) = map.get("name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "tools/call requires a non-empty string \"name\"", None);
    };
    let arguments = match map.get("arguments") {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(v) if v.is_object() => v.clone(),
        Some(_) => {
            return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "tools/call \"arguments\" must be an object", None);
        }
    };
    let progress_token = match extract_progress_token(map) {
        Ok(tok) => tok,
        Err(msg) => return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, msg, None),
    };
    let task_opt_in = match tasks::extract_task_opt_in(map) {
        Ok(opt) => opt,
        Err(msg) => return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, msg, None),
    };

    if let Some(task_options) = task_opt_in
        && state.control_port().is_none()
        && !state.has_gui_host()
        && tasks::is_task_eligible_tool(name, &arguments)
    {
        return match state.task_registry().submit_tool_task(state, name.to_owned(), arguments, task_options) {
            Ok(create_task_result) => JsonRpcResponse::ok(id, create_task_result),
            Err((code, msg)) => JsonRpcResponse::err(id, code, msg, None),
        };
    }

    let may_change_sheets = tool_may_change_sheet_inventory(name, &arguments);
    let is_non_atomic_batch =
        crate::tools::canonical_core_tool_name(name) == "run_command_batch" && arguments.get("atomic").and_then(Value::as_bool) != Some(true);
    // `CB-1670`: in headless mode, always compare the in-memory sheet inventory hash before and
    // after every tool call so no command that creates, deletes, or renames sheets can be missed.
    let before_hash = if state.control_port().is_none() { Some(state.sheet_inventory_hash()) } else { None };
    let prev_progress = state.set_active_progress_token(progress_token);
    let call_res = call_tool(state, name, arguments);
    let _ = state.set_active_progress_token(prev_progress);
    if let Some(before) = before_hash
        && state.control_port().is_none()
        && state.sheet_inventory_hash() != before
    {
        state.queue_resources_list_changed();
    } else if may_change_sheets
        && state.control_port().is_some()
        && let Ok(ref result) = call_res
        && (!result.is_error || is_non_atomic_batch)
        && !ui_tool_result_reports_no_mutation(name, result)
    {
        let reported_change = live_tool_result_reports_sheet_change(name, result);
        let snap_res =
            state.send_live_control("doc.inspect", json!({ "inventory_only": true })).or_else(|_| state.send_live_control("doc.inspect", json!({})));
        if let Ok(snap) = snap_res {
            match state.update_live_inventory_hash(&snap) {
                Some(true) => state.queue_resources_list_changed(),
                None if reported_change => state.queue_resources_list_changed(),
                _ => {}
            }
        }
    }

    match call_res {
        Ok(result) => JsonRpcResponse::ok(id, result.into_value()),
        Err(ToolCallError::UnknownTool(unknown)) => {
            let hint = if crate::gui_tools::is_gui_tool_name(&unknown) {
                format!("unknown tool: {unknown} (belongs to disabled `gui` toolset; call `enable_toolset` with `{{\"group\":\"gui\"}}`)")
            } else if let Some(spec) = crate::toolsets::find_command_spec_by_tool_name(&unknown) {
                format!(
                    "unknown tool: {unknown} (belongs to disabled `{}` toolset; call `enable_toolset` with `{{\"group\":\"{}\"}}` or run `run_command` with `command_id: \"{}\"`)",
                    spec.group.as_str(),
                    spec.group.as_str(),
                    spec.id,
                )
            } else {
                let tools = list_tools_for_state(state);
                let names = tools.iter().map(|t| t.name.as_str());
                match curvebook_engine::cmd::suggest::closest_match(&unknown, names) {
                    Some(suggestion) => {
                        format!(
                            "unknown tool: {unknown}; did you mean `{suggestion}`? (check `tools/list` or call `list_toolsets` / `list_commands`)"
                        )
                    }
                    None => format!("unknown tool: {unknown} (check `tools/list` or call `list_toolsets` / `list_commands`)"),
                }
            };
            JsonRpcResponse::err(id, ERR_INVALID_PARAMS, hint, None)
        }
        Err(ToolCallError::InvalidParams(msg)) => JsonRpcResponse::err(id, ERR_INVALID_PARAMS, msg, None),
        Err(ToolCallError::Execution(msg)) => JsonRpcResponse::ok(id, errors::result_from_error_message(msg).into_value()),
    }
}

fn handle_resources_list(id: Value, params: &Value, state: &mut McpServerState) -> JsonRpcResponse {
    if !params.is_object() {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "resources/list params must be an object", None);
    }
    run_guarded_rpc(id, "mcp.resources_list", |req_id| {
        if state.control_port().is_some() {
            return Ok(match list_live_resources(state) {
                Ok(resources) => JsonRpcResponse::ok(req_id.clone(), json!({ "resources": resources })),
                Err(payload) => rpc_error_from_payload(req_id.clone(), payload),
            });
        }
        Ok(JsonRpcResponse::ok(req_id.clone(), json!({ "resources": list_resources(state.session().document()) })))
    })
}

fn handle_resources_templates_list(id: Value, params: &Value) -> JsonRpcResponse {
    if !params.is_object() {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "resources/templates/list params must be an object", None);
    }
    JsonRpcResponse::ok(id, json!({ "resourceTemplates": list_resource_templates() }))
}

fn handle_resources_read(id: Value, params: &Value, state: &mut McpServerState) -> JsonRpcResponse {
    let Some(map) = params.as_object() else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "resources/read params must be an object", None);
    };
    let Some(uri) = map.get("uri").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "resources/read requires a non-empty string \"uri\"", None);
    };
    run_guarded_rpc(id, "mcp.resources_read", |req_id| {
        let result = if state.control_port().is_some() {
            read_live_resource(state, uri)
        } else {
            state.session().with_file_hooks(|| read_resource(state.session().document(), uri))
        };
        Ok(match result {
            Ok(contents) => JsonRpcResponse::ok(req_id.clone(), json!({ "contents": contents })),
            Err(ResourceError::InvalidUri(msg)) => JsonRpcResponse::err(req_id.clone(), ERR_INVALID_PARAMS, msg, None),
            Err(ResourceError::NotFound(msg)) => JsonRpcResponse::err(req_id.clone(), ERR_RESOURCE_NOT_FOUND, msg, Some(json!({ "uri": uri }))),
            Err(ResourceError::ResourceLimit { message, remediation }) => rpc_error_from_payload(
                req_id.clone(),
                StructuredErrorPayload::new(ErrorCode::ResourceLimit, message).with_remediation(remediation).with_details(json!({ "uri": uri })),
            ),
            Err(ResourceError::Internal(msg)) => JsonRpcResponse::err(req_id.clone(), ERR_INTERNAL_ERROR, msg, None),
        })
    })
}

fn handle_prompts_list(id: Value, params: &Value) -> JsonRpcResponse {
    if !params.is_object() {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "prompts/list params must be an object", None);
    }
    JsonRpcResponse::ok(id, json!({ "prompts": list_prompts() }))
}

fn handle_prompts_get(id: Value, params: &Value) -> JsonRpcResponse {
    let Some(map) = params.as_object() else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "prompts/get params must be an object", None);
    };
    let Some(name) = map.get("name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) else {
        return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "prompts/get requires a non-empty string \"name\"", None);
    };
    let arguments = match map.get("arguments") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(obj)) => obj.clone(),
        Some(_) => {
            return JsonRpcResponse::err(id, ERR_INVALID_PARAMS, "prompts/get \"arguments\" must be an object", None);
        }
    };

    match get_prompt(name, &arguments) {
        Ok(result) => match serde_json::to_value(result) {
            Ok(val) => JsonRpcResponse::ok(id, val),
            Err(err) => JsonRpcResponse::err(id, ERR_INTERNAL_ERROR, format!("failed to encode prompt result: {err}"), None),
        },
        Err(msg) => JsonRpcResponse::err(id, ERR_INVALID_PARAMS, msg, None),
    }
}

#[cfg(test)]
mod inventory_tests {
    use super::tool_may_change_sheet_inventory;
    use serde_json::json;

    #[test]
    fn cell_and_style_mutations_do_not_trigger_sheet_inventory_refresh() {
        for cmd in ["table.setCells", "graph.setAxes", "graph.setSpec", "layout.setSpec"] {
            assert!(
                !tool_may_change_sheet_inventory("command_run", &json!({ "command_id": cmd })),
                "command_run({cmd}) should not claim to change sheet inventory"
            );
            assert!(
                !tool_may_change_sheet_inventory("command_batch", &json!({ "commands": [{ "command_id": cmd }] })),
                "command_batch([{cmd}]) should not claim to change sheet inventory"
            );
        }
        for tool in ["table_set_cells", "graph_set_axes", "graph_set_spec", "layout_set_spec"] {
            assert!(!tool_may_change_sheet_inventory(tool, &json!({})), "expanded tool `{tool}` should not claim to change sheet inventory");
        }
        for cmd in ["sheet.createData", "sheet.delete", "graph.create", "layout.create", "project.open", "edit.undo"] {
            assert!(
                tool_may_change_sheet_inventory("command_run", &json!({ "command_id": cmd })),
                "command_run({cmd}) must trigger sheet inventory refresh"
            );
        }
        assert!(tool_may_change_sheet_inventory(
            "command_batch",
            &json!({ "commands": [{ "command_id": "table.setCells" }, { "command_id": "graph.create" }] })
        ));
    }
}

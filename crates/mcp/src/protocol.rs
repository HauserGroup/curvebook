//! JSON-RPC 2.0 transport and MCP message framing over arbitrary `BufRead + Write` streams.
//!
//! Supports both LSP-style `Content-Length: N\r\n\r\n` framing and newline-delimited JSON-RPC,
//! enforcing strict size caps and zero-panic error reporting on malformed or adversarial inputs.

use curvebook_math::SafeClamp;
use curvebook_platform::sync::Mutex;
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::sync::{Arc, OnceLock, mpsc};

use curvebook_doc::ErrorCode;
use curvebook_engine::services::{BoundedVecWriter, serialized_json_len_bounded};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::SERVER_NAME;
use crate::errors::{self, StructuredErrorPayload};
use crate::prompts::{get_prompt, list_prompts};
use crate::resources::{ResourceContent, ResourceDescriptor};
use crate::resources::{ResourceError, list_resource_templates, list_resources, read_resource};
use crate::tools::{McpLogLevel, McpServerState, ToolCallError, call_tool, decode_base64, encode_base64, list_tools_for_state};

/// Latest MCP protocol revision advertised by this server during `initialize` when the client
/// requests an unsupported revision or omits `protocolVersion`.
pub const MCP_PROTOCOL_VERSION: &str = "2025-11-25";

/// Guidance string advertised to MCP clients during `initialize`.
pub const SERVER_INSTRUCTIONS: &str = concat!(
    "CurveBook MCP server for scientific tables, statistical analysis, curve fitting, and publication figures. ",
    "Inspect state with `doc_inspect` (supports `detail: 'compact'|'standard'|'full'`, `sections`, `sheet_id`, `tab_id`, `max_rows`, `max_scalars`) or resources (`sheet://<id>`, `result://<id>?include_curves=false`). ",
    "Discover commands with `command_list` (`filter`, `group`, `command_id`, `include_schemas`) and `list_toolsets` / `enable_toolset` (emits `notifications/tools/list_changed`). ",
    "Use `fit.run` `method: 'rout'` + `identify_unstable_parameters: true` for dose-response outlier detection and identifiability diagnostics, inspect tool `annotations` before mutating/filesystem calls, and pass string arguments to `prompts/list` + `prompts/get`. ",
    "Reference docs: https://curvebook.org/manual/v",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR"),
    "/automation/mcp.html",
);

/// MCP protocol revisions accepted when explicitly requested by a client during `initialize`.
pub const SUPPORTED_PROTOCOL_VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

/// Compact 64x64 CurveBook PNG app icon embedded offline for `serverInfo.icons`.
const SERVER_ICON_PNG_64: &[u8] = include_bytes!("../../../assets/app-icon/hicolor/64x64/apps/org.curvebook.CurveBook.png");

fn server_icon_data_uri() -> &'static str {
    static ICON_URI: OnceLock<String> = OnceLock::new();
    ICON_URI.get_or_init(|| format!("data:image/png;base64,{}", encode_base64(SERVER_ICON_PNG_64))).as_str()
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
const ID_SNIFF_BYTES: usize = 16 * 1024;

/// Maximum bytes permitted in a single framing header line (8 KiB).
pub const MAX_HEADER_LINE_BYTES: usize = 8 * 1024;

/// Maximum number of header lines permitted in a single `Content-Length` frame.
pub const MAX_HEADER_COUNT: usize = 32;

/// Maximum elements allowed inside a single JSON-RPC batch request array.
pub const MAX_BATCH_LEN: usize = 256;

/// Bounded chunk size used when reading `Content-Length` bodies without pre-allocating huge buffers.
const READ_CHUNK_BYTES: usize = 8 * 1024;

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

enum ReadLineOutcome {
    Line(Vec<u8>),
    Eof(Vec<u8>),
    TooLong { id: Value, looks_like_header: bool },
    DrainLimitExceeded,
}

enum NextFrame {
    Payload { bytes: Vec<u8>, mode: FramingMode },
    RecoverableError { id: Value, mode: FramingMode, code: i64, message: String },
    FatalError { id: Value, mode: FramingMode, code: i64, message: String },
    Eof,
}

/// Run the MCP server on process stdin/stdout using a fresh headless `Session`.
pub fn run_stdio() -> io::Result<()> {
    let mut state = McpServerState::new();
    run_stdio_with_state(&mut state)
}

/// Run the MCP server on process stdin/stdout driven by an explicit [`McpServerState`].
pub fn run_stdio_with_state(state: &mut McpServerState) -> io::Result<()> {
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    let reader = BufReader::new(io::stdin());
    serve_concurrent(reader, &mut writer, state, MAX_REQUEST_BYTES)
}

enum QueuedFrame {
    Payload { bytes: Vec<u8>, mode: FramingMode },
    RecoverableError { id: Value, mode: FramingMode, code: i64, message: String },
}

enum TerminalEvent {
    Eof,
    FatalError { id: Value, mode: FramingMode, code: i64, message: String },
    IoError(io::Error),
}

enum PoppedItem {
    OverloadError { id: Value, mode: FramingMode },
    Frame(QueuedFrame),
    Terminal(TerminalEvent),
}

#[derive(Default)]
struct QueueState {
    frames: VecDeque<QueuedFrame>,
    queued_bytes: usize,
    overload_errors: VecDeque<(Value, FramingMode)>,
    terminal: Option<TerminalEvent>,
    peak_frames: usize,
    peak_bytes: usize,
    closed: bool,
    reader_done: bool,
}

struct BoundedFrameQueue {
    inner: Mutex<QueueState>,
    wake_tx: mpsc::SyncSender<()>,
    max_frames: usize,
    max_bytes: usize,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct QueueSnapshot {
    queued_frames: usize,
    queued_bytes: usize,
    overload_errors: usize,
    peak_frames: usize,
    peak_bytes: usize,
    closed: bool,
}

impl BoundedFrameQueue {
    fn new(max_frames: usize, max_bytes: usize) -> (Self, mpsc::Receiver<()>) {
        let (wake_tx, wake_rx) = mpsc::sync_channel::<()>(1);
        (Self { inner: Mutex::named("mcp.stdio_frame_queue", QueueState::default()), wake_tx, max_frames, max_bytes }, wake_rx)
    }

    fn notify_consumer(&self) {
        let _ = self.wake_tx.try_send(());
    }

    fn is_closed(&self) -> bool {
        self.inner.lock().map_or(true, |state| state.closed)
    }

    fn try_push_payload(&self, bytes: Vec<u8>, mode: FramingMode) -> bool {
        let frame_len = bytes.len();
        {
            let Ok(mut state) = self.inner.lock() else {
                return false;
            };
            if state.closed {
                return false;
            }
            if state.frames.len() < self.max_frames && state.queued_bytes.saturating_add(frame_len) <= self.max_bytes {
                state.queued_bytes = state.queued_bytes.saturating_add(frame_len);
                state.frames.push_back(QueuedFrame::Payload { bytes, mode });
                state.peak_frames = state.peak_frames.max(state.frames.len());
                state.peak_bytes = state.peak_bytes.max(state.queued_bytes);
                drop(state);
                self.notify_consumer();
                return true;
            }
        }

        // Queue is full: sniff best-effort JSON-RPC id, drop payload immediately to release
        // memory, and continue reading stdin so cancellation frames are never stalled.
        let id = sniff_payload_id(&bytes);
        drop(bytes);
        if !id.is_null() {
            let Ok(mut state) = self.inner.lock() else {
                return false;
            };
            if state.closed {
                return false;
            }
            if state.overload_errors.len() < MAX_QUEUED_FRAMES {
                state.overload_errors.push_back((id, mode));
                drop(state);
                self.notify_consumer();
            }
        }
        true
    }

    fn try_push_recoverable_error(&self, id: Value, mode: FramingMode, code: i64, message: String) -> bool {
        let notify = {
            let Ok(mut state) = self.inner.lock() else {
                return false;
            };
            if state.closed {
                return false;
            }
            if state.frames.len() < self.max_frames {
                state.frames.push_back(QueuedFrame::RecoverableError { id, mode, code, message });
                state.peak_frames = state.peak_frames.max(state.frames.len());
                true
            } else if !id.is_null() && state.overload_errors.len() < MAX_QUEUED_FRAMES {
                state.overload_errors.push_back((id, mode));
                true
            } else {
                false
            }
        };
        if notify {
            self.notify_consumer();
        }
        true
    }

    fn push_terminal(&self, event: TerminalEvent) {
        let notify = {
            let Ok(mut state) = self.inner.lock() else {
                return;
            };
            if !state.closed && state.terminal.is_none() {
                state.terminal = Some(event);
                true
            } else {
                false
            }
        };
        if notify {
            self.notify_consumer();
        }
    }

    fn mark_reader_done(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.reader_done = true;
        }
        self.notify_consumer();
    }

    fn close_and_clear(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.closed = true;
            state.frames.clear();
            state.overload_errors.clear();
            state.terminal = None;
            state.queued_bytes = 0;
        }
        self.notify_consumer();
    }

    fn pop_next(&self, wake_rx: &mpsc::Receiver<()>) -> Option<PoppedItem> {
        loop {
            {
                let Ok(mut state) = self.inner.lock() else {
                    return None;
                };
                if state.closed {
                    return None;
                }
                if let Some((id, mode)) = state.overload_errors.pop_front() {
                    return Some(PoppedItem::OverloadError { id, mode });
                }
                if let Some(frame) = state.frames.pop_front() {
                    if let QueuedFrame::Payload { ref bytes, .. } = frame {
                        state.queued_bytes = state.queued_bytes.saturating_sub(bytes.len());
                    }
                    return Some(PoppedItem::Frame(frame));
                }
                if let Some(terminal) = state.terminal.take() {
                    return Some(PoppedItem::Terminal(terminal));
                }
                if state.reader_done {
                    return None;
                }
            }
            if wake_rx.recv().is_err() {
                return None;
            }
        }
    }

    #[cfg(test)]
    fn snapshot(&self) -> QueueSnapshot {
        match self.inner.lock() {
            Ok(state) => QueueSnapshot {
                queued_frames: state.frames.len(),
                queued_bytes: state.queued_bytes,
                overload_errors: state.overload_errors.len(),
                peak_frames: state.peak_frames,
                peak_bytes: state.peak_bytes,
                closed: state.closed,
            },
            Err(_) => QueueSnapshot { queued_frames: 0, queued_bytes: 0, overload_errors: 0, peak_frames: 0, peak_bytes: 0, closed: true },
        }
    }
}

struct QueueConsumerGuard<'a>(&'a BoundedFrameQueue);

impl Drop for QueueConsumerGuard<'_> {
    fn drop(&mut self) {
        self.0.close_and_clear();
    }
}

struct QueueReaderGuard<'a>(&'a BoundedFrameQueue);

impl Drop for QueueReaderGuard<'_> {
    fn drop(&mut self) {
        self.0.mark_reader_done();
    }
}

fn sniff_payload_id(bytes: &[u8]) -> Value {
    let prefix = bytes.get(..ID_SNIFF_BYTES).unwrap_or(bytes);
    extract_jsonrpc_id_prefix(prefix)
}

/// Serve MCP JSON-RPC 2.0 requests using a dedicated reader thread so `notifications/cancelled`
/// frames arriving while a compute call is in flight immediately signal the active request's
/// cooperative `AtomicBool` cancel flag (`AUD-13-22`).
///
/// Pending frames between the reader thread and dispatcher are bounded by [`MAX_QUEUED_FRAMES`]
/// and [`MAX_QUEUED_BYTES`].
pub fn serve_concurrent<R: BufRead + Send + 'static, W: Write>(
    reader: R,
    writer: &mut W,
    state: &mut McpServerState,
    max_bytes: usize,
) -> io::Result<()> {
    serve_concurrent_with_limits(reader, writer, state, max_bytes, MAX_QUEUED_FRAMES, MAX_QUEUED_BYTES)
}

/// Serve MCP JSON-RPC 2.0 requests concurrently with explicit per-frame byte, queued frame count,
/// and aggregate queued byte limits clamped to `1..=MAX_REQUEST_BYTES`, `1..=MAX_QUEUED_FRAMES`,
/// and `1..=MAX_QUEUED_BYTES`.
pub fn serve_concurrent_with_limits<R: BufRead + Send + 'static, W: Write>(
    reader: R,
    writer: &mut W,
    state: &mut McpServerState,
    max_bytes: usize,
    max_queued_frames: usize,
    max_queued_bytes: usize,
) -> io::Result<()> {
    let (serve_res, _queue, _reader_thread) = serve_concurrent_inner(reader, writer, state, max_bytes, max_queued_frames, max_queued_bytes)?;
    serve_res
}

fn serve_concurrent_inner<R: BufRead + Send + 'static, W: Write>(
    mut reader: R,
    writer: &mut W,
    state: &mut McpServerState,
    max_bytes: usize,
    max_queued_frames: usize,
    max_queued_bytes: usize,
) -> io::Result<(io::Result<()>, Arc<BoundedFrameQueue>, std::thread::JoinHandle<()>)> {
    let effective_max = max_bytes.clamp_or_lo(1, MAX_REQUEST_BYTES);
    let effective_max_frames = max_queued_frames.clamp_or_lo(1, MAX_QUEUED_FRAMES);
    let effective_max_bytes = max_queued_bytes.clamp_or_lo(1, MAX_QUEUED_BYTES);
    let cancel_registry = state.cancellation_registry();
    let (queue, wake_rx) = BoundedFrameQueue::new(effective_max_frames, effective_max_bytes);
    let queue = Arc::new(queue);
    let reader_queue = Arc::clone(&queue);

    let reader_thread = std::thread::Builder::new().name(String::from("mcp-stdio-reader")).spawn(move || {
        let _reader_guard = QueueReaderGuard(&reader_queue);
        let mut last_mode = FramingMode::Newline;
        loop {
            if reader_queue.is_closed() {
                break;
            }
            match read_next_frame(&mut reader, effective_max, last_mode) {
                Ok(NextFrame::Eof) => {
                    reader_queue.push_terminal(TerminalEvent::Eof);
                    break;
                }
                Ok(NextFrame::Payload { bytes, mode }) => {
                    last_mode = mode;
                    if intercept_cancellation_frame(&bytes, &cancel_registry) {
                        continue;
                    }
                    if !reader_queue.try_push_payload(bytes, mode) {
                        break;
                    }
                }
                Ok(NextFrame::RecoverableError { id, mode, code, message }) => {
                    last_mode = mode;
                    if !reader_queue.try_push_recoverable_error(id, mode, code, message) {
                        break;
                    }
                }
                Ok(NextFrame::FatalError { id, mode, code, message }) => {
                    reader_queue.push_terminal(TerminalEvent::FatalError { id, mode, code, message });
                    break;
                }
                Err(err) => {
                    reader_queue.push_terminal(TerminalEvent::IoError(err));
                    break;
                }
            }
        }
    })?;

    let serve_result = (|| -> io::Result<()> {
        let _consumer_guard = QueueConsumerGuard(&queue);
        while let Some(item) = queue.pop_next(&wake_rx) {
            match item {
                PoppedItem::OverloadError { id, mode } => {
                    let resp = JsonRpcResponse::err(id, ERR_SERVER_BUSY, "server busy: pending request queue limit exceeded", None);
                    write_response(writer, &resp, mode)?;
                }
                PoppedItem::Frame(QueuedFrame::Payload { bytes, mode }) => {
                    dispatch_and_write_payload(&bytes, mode, writer, state)?;
                }
                PoppedItem::Frame(QueuedFrame::RecoverableError { id, mode, code, message }) => {
                    let resp = JsonRpcResponse::err(id, code, message, None);
                    write_response(writer, &resp, mode)?;
                }
                PoppedItem::Terminal(TerminalEvent::Eof) => return Ok(()),
                PoppedItem::Terminal(TerminalEvent::FatalError { id, mode, code, message }) => {
                    let resp = JsonRpcResponse::err(id, code, message, None);
                    write_response(writer, &resp, mode)?;
                    return Ok(());
                }
                PoppedItem::Terminal(TerminalEvent::IoError(err)) => return Err(err),
            }
        }
        Ok(())
    })();

    Ok((serve_result, queue, reader_thread))
}

fn intercept_cancellation_frame(bytes: &[u8], cancel_registry: &crate::tools::CancellationRegistry) -> bool {
    let Ok(val) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    match val {
        Value::Object(ref obj) => {
            if obj.get("id").is_none()
                && obj.get("method").and_then(Value::as_str) == Some("notifications/cancelled")
                && let Some(params) = obj.get("params")
            {
                if let Some(target_id) = extract_cancelled_request_id(params) {
                    let _ = cancel_registry.cancel(target_id);
                }
                return true;
            }
            false
        }
        Value::Array(ref items) => {
            for item in items {
                if let Some(obj) = item.as_object()
                    && obj.get("id").is_none()
                    && obj.get("method").and_then(Value::as_str) == Some("notifications/cancelled")
                    && let Some(params) = obj.get("params")
                    && let Some(target_id) = extract_cancelled_request_id(params)
                {
                    let _ = cancel_registry.cancel(target_id);
                }
            }
            false
        }
        _ => false,
    }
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

fn dispatch_and_write_payload<W: Write>(bytes: &[u8], mode: FramingMode, writer: &mut W, state: &mut McpServerState) -> io::Result<()> {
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

    // Reserve 1 byte for the closing `]` while streaming replies directly into one bounded buffer.
    let body_limit = max_response_bytes.saturating_sub(1);
    let mut writer = BoundedVecWriter::new(body_limit);
    let mut reply_count: usize = 0;

    for item in items {
        let reply = match item {
            Value::Object(obj) => dispatch_single(obj, state),
            _ => Some(JsonRpcResponse::err(Value::Null, ERR_INVALID_REQUEST, "invalid batch request element", None)),
        };
        if let Some(r) = reply {
            let prefix: &[u8] = if reply_count == 0 { b"[" } else { b"," };
            let write_res = writer.write_all(prefix).and_then(|()| {
                serde_json::to_writer(&mut writer, &r).map_err(|err| {
                    if writer.exceeded() {
                        io::Error::new(io::ErrorKind::WriteZero, "batch response exceeds byte limit")
                    } else {
                        io::Error::other(err)
                    }
                })
            });
            if write_res.is_err() {
                return Some(DispatchOutput::Single(JsonRpcResponse::err(
                    Value::Null,
                    ERR_INTERNAL_ERROR,
                    format!("batch response exceeds maximum {max_response_bytes} bytes"),
                    None,
                )));
            }
            reply_count += 1;
        }
    }

    if reply_count == 0 {
        return None;
    }
    let mut bytes = writer.into_inner();
    if bytes.len().checked_add(1).is_none_or(|n| n > max_response_bytes) {
        return Some(DispatchOutput::Single(JsonRpcResponse::err(
            Value::Null,
            ERR_INTERNAL_ERROR,
            format!("batch response exceeds maximum {max_response_bytes} bytes"),
            None,
        )));
    }
    bytes.push(b']');
    Some(DispatchOutput::PreSerialized(bytes))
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
    if method == "ping" {
        return Some(JsonRpcResponse::ok(id, json!({})));
    }
    if state.is_shutting_down() {
        return Some(JsonRpcResponse::err(id, ERR_INVALID_REQUEST, "server is shutting down", None));
    }
    if method == "initialize" {
        if state.is_initialized() {
            return Some(JsonRpcResponse::err(id, ERR_INVALID_REQUEST, "session is already initialized", None));
        }
        return Some(handle_initialize(id, &params, state));
    }
    if method == "shutdown" {
        state.mark_shutting_down();
        return Some(JsonRpcResponse::ok(id, json!({})));
    }
    if state.requires_initialize() && !state.is_initialized() {
        return Some(JsonRpcResponse::err(id, ERR_INVALID_REQUEST, "server is not initialized; call initialize first", None));
    }

    let (cancel_token, _active_guard) = state.cancellation_registry().begin_request(&id);
    let prev_token = state.set_active_cancel_token(Some(cancel_token));
    let response = match method {
        "tools/list" => handle_tools_list(id, &params, state),
        "tools/call" => handle_tools_call(id, params, state),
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
    Some(response)
}

fn extract_cancelled_request_id(params: &Value) -> Option<&Value> {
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
            "capabilities": {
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
            },
            "serverInfo": {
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
            },
            "instructions": SERVER_INSTRUCTIONS
        }),
    )
}

fn negotiate_protocol_version(requested: Option<&str>) -> &'static str {
    if let Some(req) = requested {
        for candidate in SUPPORTED_PROTOCOL_VERSIONS {
            if req == candidate {
                return candidate;
            }
        }
    }
    MCP_PROTOCOL_VERSION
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

fn command_id_may_mutate_doc(command_id: &str) -> bool {
    if command_id == "ping" || command_id.starts_with("ui.") {
        return false;
    }
    match curvebook_engine::cmd::registry().get(command_id) {
        Some(spec) => spec.effects.contains(curvebook_engine::cmd::Effects::MUTATES_DOCUMENT),
        None => true,
    }
}

fn tool_may_change_sheet_inventory(name: &str, arguments: &Value) -> bool {
    match name {
        "doc_inspect" | "command_list" | "list_toolsets" | "enable_toolset" | "render_preview" | "export" | "save_file" | "ui_inspect"
        | "ui_screenshot" | "ui_switch_tab" => false,
        "open_file" | "ui_pointer_gesture" | "ui_type_text" | "ui_press_key" | "ui_invoke_menu" => true,
        "command_run" => arguments.get("command_id").and_then(Value::as_str).map(str::trim).is_none_or(command_id_may_mutate_doc),
        "command_batch" => arguments.get("commands").and_then(Value::as_array).is_none_or(|items| {
            items.iter().any(|item| {
                item.get("command_id").or_else(|| item.get("command")).and_then(Value::as_str).map(str::trim).is_none_or(command_id_may_mutate_doc)
            })
        }),
        _ => crate::toolsets::find_command_spec_by_tool_name(name)
            .is_none_or(|spec| spec.effects.contains(curvebook_engine::cmd::Effects::MUTATES_DOCUMENT)),
    }
}

fn payload_reports_sheet_change(val: &Value) -> bool {
    let has_non_empty = |key: &str| val.get(key).and_then(Value::as_array).is_some_and(|arr| !arr.is_empty());
    if has_non_empty("created_sheets") || has_non_empty("deleted_sheets") {
        return true;
    }
    val.get("command_id").and_then(Value::as_str).is_some_and(|cmd_id| {
        cmd_id.starts_with("sheet.")
            || matches!(
                cmd_id,
                "file.new"
                    | "project.open"
                    | "project.merge"
                    | "project.instantiateTemplate"
                    | "table.importCsv"
                    | "table.importXlsx"
                    | "table.importPzfx"
                    | "table.importPrism"
                    | "table.importPlateMap"
                    | "analysis.add"
                    | "stats.run"
                    | "fit.run"
                    | "transform.run"
                    | "graph.create"
                    | "layout.create"
                    | "edit.undo"
                    | "edit.redo"
            )
    })
}

fn live_tool_result_reports_sheet_change(name: &str, result: &crate::tools::ToolCallResult) -> bool {
    if name == "open_file" {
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

    let may_change_sheets = tool_may_change_sheet_inventory(name, &arguments);
    let is_non_atomic_batch = name == "command_batch" && arguments.get("atomic").and_then(Value::as_bool) != Some(true);
    let before_hash = if may_change_sheets && state.control_port().is_none() { Some(state.sheet_inventory_hash()) } else { None };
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
    {
        let reported_change = live_tool_result_reports_sheet_change(name, result);
        if let Ok(snap) = state.send_live_control("doc.inspect", json!({})) {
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
                    "unknown tool: {unknown} (belongs to disabled `{}` toolset; call `enable_toolset` with `{{\"group\":\"{}\"}}` or run `command_run` with `command_id: \"{}\"`)",
                    spec.group.as_str(),
                    spec.group.as_str(),
                    spec.id,
                )
            } else {
                format!("unknown tool: {unknown} (check `tools/list` or call `list_toolsets` / `command_list`)")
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
        if state.control_port().is_some() {
            return Ok(match read_live_resource(state, uri) {
                Ok(contents) => JsonRpcResponse::ok(req_id.clone(), json!({ "contents": contents })),
                Err(ResourceError::InvalidUri(msg)) => JsonRpcResponse::err(req_id.clone(), ERR_INVALID_PARAMS, msg, None),
                Err(ResourceError::NotFound(msg)) => JsonRpcResponse::err(req_id.clone(), ERR_RESOURCE_NOT_FOUND, msg, Some(json!({ "uri": uri }))),
                Err(ResourceError::ResourceLimit { message, remediation }) => rpc_error_from_payload(
                    req_id.clone(),
                    StructuredErrorPayload::new(ErrorCode::ResourceLimit, message).with_remediation(remediation).with_details(json!({ "uri": uri })),
                ),
                Err(ResourceError::Internal(msg)) => JsonRpcResponse::err(req_id.clone(), ERR_INTERNAL_ERROR, msg, None),
            });
        }

        Ok(match read_resource(state.session().document(), uri) {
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

fn list_live_resources(state: &mut McpServerState) -> Result<Vec<ResourceDescriptor>, StructuredErrorPayload> {
    fn json_array<'a>(v: &'a Value, key: &str) -> &'a [Value] {
        v.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
    }
    fn json_str<'a>(v: &'a Value, key: &str, fallback: &'a str) -> &'a str {
        v.get(key).and_then(Value::as_str).unwrap_or(fallback)
    }
    fn json_u64(v: &Value, key: &str) -> u64 {
        v.get(key).and_then(Value::as_u64).unwrap_or(0)
    }

    let snap = state.send_live_control("doc.inspect", json!({}))?;
    state.seed_live_inventory_hash(&snap);
    let mut out = Vec::new();

    for ds in json_array(&snap, "data_sheets") {
        let id = json_str(ds, "id", "");
        let title = json_str(ds, "title", id);
        if !id.is_empty() {
            out.push(ResourceDescriptor {
                uri: format!("sheet://{id}"),
                name: title.to_owned(),
                title: Some(title.to_owned()),
                description: format!("{title} (DataSheet: {}, {}x{})", json_str(ds, "kind", "data"), json_u64(ds, "rows"), json_u64(ds, "cols")),
                mime_type: String::from("application/json"),
            });
        }
    }
    for info in json_array(&snap, "info_sheets") {
        let id = json_str(info, "id", "");
        let title = json_str(info, "title", id);
        if !id.is_empty() {
            out.push(ResourceDescriptor {
                uri: format!("sheet://{id}"),
                name: title.to_owned(),
                title: Some(title.to_owned()),
                description: format!("{title} (InfoSheet, {} constant(s))", json_u64(info, "constants")),
                mime_type: String::from("application/json"),
            });
        }
    }
    for rs in json_array(&snap, "result_sheets") {
        let id = json_str(rs, "id", "");
        let title = json_str(rs, "title", id);
        if !id.is_empty() {
            out.push(ResourceDescriptor {
                uri: format!("sheet://{id}"),
                name: title.to_owned(),
                title: Some(title.to_owned()),
                description: format!("{title} (ResultSheet, {} tab(s))", json_u64(rs, "tabs")),
                mime_type: String::from("application/json"),
            });
            out.push(ResourceDescriptor {
                uri: format!("result://{id}"),
                name: format!("{title} JSON Export"),
                title: Some(format!("{title} (Result JSON)")),
                description: format!("{title} (ResultSheet JSON export)"),
                mime_type: String::from("application/json"),
            });
        }
    }
    for gs in json_array(&snap, "graph_sheets") {
        let id = json_str(gs, "id", "");
        let title = json_str(gs, "title", id);
        if !id.is_empty() {
            out.push(ResourceDescriptor {
                uri: format!("sheet://{id}"),
                name: title.to_owned(),
                title: Some(title.to_owned()),
                description: format!("{title} (GraphSheet, {})", json_str(gs, "kind", "Graph")),
                mime_type: String::from("application/json"),
            });
            out.push(ResourceDescriptor {
                uri: format!("graph://{id}"),
                name: format!("{title} (Graph)"),
                title: Some(format!("{title} (Rendered Image)")),
                description: format!("Rendered graph image for '{id}' (supports ?format=png|svg&dpi=18..600)"),
                mime_type: String::from("image/png"),
            });
        }
    }
    for ls in json_array(&snap, "layout_sheets") {
        let id = json_str(ls, "id", "");
        let title = json_str(ls, "title", id);
        if !id.is_empty() {
            out.push(ResourceDescriptor {
                uri: format!("sheet://{id}"),
                name: title.to_owned(),
                title: Some(title.to_owned()),
                description: format!("{title} (LayoutSheet, {} item(s))", json_u64(ls, "items")),
                mime_type: String::from("application/json"),
            });
            out.push(ResourceDescriptor {
                uri: format!("graph://{id}"),
                name: format!("{title} (Layout)"),
                title: Some(format!("{title} (Rendered Image)")),
                description: format!("Rendered layout image for '{id}' ({} item(s); supports ?format=png|svg&dpi=18..600)", json_u64(ls, "items")),
                mime_type: String::from("image/png"),
            });
        }
    }
    Ok(out)
}

fn summarize_live_fitted_curve_value(curve: &Value) -> Value {
    let Some(obj) = curve.as_object() else {
        return curve.clone();
    };
    let points_count = obj.get("points").and_then(Value::as_array).map_or(0, Vec::len);
    json!({
        "data_set_index": obj.get("data_set_index").cloned().unwrap_or(Value::Null),
        "equation_id": obj.get("equation_id").cloned().unwrap_or(Value::Null),
        "converged": obj.get("converged").cloned().unwrap_or(Value::Bool(false)),
        "ambiguous": obj.get("ambiguous").cloned().unwrap_or(Value::Bool(false)),
        "points_count": points_count,
        "points_omitted": true,
    })
}

fn apply_live_resource_query_to_json(val: &mut Value, id_str: &str, query: &crate::resources::ResourceQuery) -> Result<(), ResourceError> {
    let Some(obj) = val.as_object_mut() else {
        return Ok(());
    };
    let include_curves = query.include_curves.unwrap_or(!query.detail_summary);
    if !include_curves && let Some(Value::Array(curves)) = obj.get_mut("fitted_curves") {
        for curve in curves.iter_mut() {
            *curve = summarize_live_fitted_curve_value(curve);
        }
    }

    if let Some(row_cap) = query.max_rows
        && let Some(csv) = obj.get("csv_preview").and_then(Value::as_str).map(str::to_owned)
    {
        let (sliced, truncated) = curvebook_engine::services::truncate_csv_preview_records(&csv, row_cap);
        obj.insert(String::from("csv_preview"), Value::String(sliced));
        if truncated {
            obj.insert(String::from("csv_preview_truncated"), Value::Bool(true));
        }
    }

    let tabs_key = if obj.get("tabs_data").is_some_and(Value::is_array) {
        Some("tabs_data")
    } else if obj.get("tabs").is_some_and(Value::is_array) {
        Some("tabs")
    } else {
        None
    };

    if let Some(target_tab) = query.tab_id.as_deref() {
        let available: Vec<String> = tabs_key
            .and_then(|k| obj.get(k))
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(|t| t.get("id").and_then(Value::as_str).or_else(|| t.as_str()).map(str::to_owned)).collect())
            .unwrap_or_default();
        if !available.iter().any(|id| id == target_tab) {
            return Err(ResourceError::NotFound(format!(
                "tab_id '{target_tab}' not found on '{id_str}'; available tab_ids: {}",
                available.join(", ")
            )));
        }
        if let Some(k) = tabs_key
            && let Some(Value::Array(arr)) = obj.get_mut(k)
        {
            arr.retain(|t| t.get("id").and_then(Value::as_str).or_else(|| t.as_str()) == Some(target_tab));
        }
    }

    if let Some(row_cap) = query.max_rows
        && let Some(k) = tabs_key
        && let Some(Value::Array(arr)) = obj.get_mut(k)
    {
        let mut any_truncated = false;
        for tab in arr.iter_mut() {
            if let Some(tab_obj) = tab.as_object_mut() {
                let mut tab_truncated = false;
                let mut orig_rows = 0usize;
                if let Some(Value::Array(rows)) = tab_obj.get_mut("rows")
                    && rows.len() > row_cap
                {
                    orig_rows = rows.len();
                    rows.truncate(row_cap);
                    tab_truncated = true;
                    any_truncated = true;
                }
                if let Some(Value::Array(labels)) = tab_obj.get_mut("row_labels")
                    && labels.len() > row_cap
                {
                    labels.truncate(row_cap);
                }
                if tab_truncated {
                    tab_obj.insert(String::from("total_rows"), json!(orig_rows));
                    tab_obj.insert(String::from("truncated"), Value::Bool(true));
                }
            }
        }
        if any_truncated {
            obj.insert(String::from("tabs_truncated"), Value::Bool(true));
        }
    }

    Ok(())
}

fn read_live_resource(state: &mut McpServerState, uri: &str) -> Result<Vec<ResourceContent>, ResourceError> {
    let trimmed = uri.trim();
    if let Some(sheet_raw) = trimmed.strip_prefix("sheet://") {
        let (id_part, query) = crate::resources::split_resource_query(sheet_raw)?;
        let id_str = id_part.trim();
        if id_str.is_empty() {
            return Err(ResourceError::InvalidUri(String::from("sheet:// URI requires a non-empty sheet id")));
        }
        let mut val = state
            .send_live_control("doc.inspect", json!({ "sheet_id": id_str, "include_cells": true }))
            .map_err(|err| map_live_resource_error(uri, &err))?;
        let section_raw = val.get("section").and_then(Value::as_str).map(str::to_ascii_lowercase).unwrap_or_default();
        let norm_section = if section_raw == "results" { "analyses" } else { section_raw.as_str() };
        crate::resources::validate_sheet_query_for_section(norm_section, &query)?;
        let is_result = norm_section == "analyses";
        if is_result
            && let Ok(exported) = state.send_live_control("doc.export", json!({ "format": "json", "sheet_id": id_str, "pretty": false }))
            && let Some(b64) = exported.get("data_base64").and_then(Value::as_str)
            && let Ok(bytes) = decode_base64(b64)
            && let Ok(parsed_rs) = serde_json::from_slice::<crate::resources::ExportedResultSheet>(&bytes)
        {
            if let Some(target_tab) = query.tab_id.as_deref()
                && !parsed_rs.tabs.iter().any(|t| t.id == target_tab)
            {
                let available: Vec<&str> = parsed_rs.tabs.iter().map(|t| t.id.as_str()).collect();
                return Err(ResourceError::NotFound(format!(
                    "tab_id '{target_tab}' not found on '{id_str}'; available tab_ids: {}",
                    available.join(", ")
                )));
            }
            let deps: Vec<curvebook_doc::SheetId> = val
                .get("upstream_dependencies")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(Value::as_str).map(curvebook_doc::SheetId::new).collect())
                .unwrap_or_default();
            let view = crate::resources::ResultSheetView::from_exported(&parsed_rs);
            let out = crate::resources::format_result_sheet_as_sheet_resource(trimmed, &view, &deps, &query);
            let text = serde_json::to_string_pretty(&out).map_err(|err| ResourceError::Internal(format!("resource JSON serialize failed: {err}")))?;
            return Ok(vec![ResourceContent { uri: trimmed.to_owned(), mime_type: String::from("application/json"), text: Some(text), blob: None }]);
        }
        apply_live_resource_query_to_json(&mut val, id_str, &query)?;
        crate::resources::normalize_live_non_analysis_sheet_resource(&mut val, trimmed);
        if is_result && let Some(obj) = val.as_object_mut() {
            obj.insert(String::from("section"), Value::String(String::from("analyses")));
            if let Some(tabs_data) = obj.remove("tabs_data") {
                obj.insert(String::from("tabs"), tabs_data);
            }
            if let Some(scalars_data) = obj.remove("scalars_data") {
                obj.insert(String::from("scalars"), scalars_data);
            }
            if let Some(checklist_entries) = obj.remove("checklist_entries") {
                obj.insert(String::from("checklist"), checklist_entries);
            }
        }
        let text = serde_json::to_string_pretty(&val).map_err(|err| ResourceError::Internal(format!("resource JSON serialize failed: {err}")))?;
        return Ok(vec![ResourceContent { uri: trimmed.to_owned(), mime_type: String::from("application/json"), text: Some(text), blob: None }]);
    }
    if let Some(result_raw) = trimmed.strip_prefix("result://") {
        let (id_part, query) = crate::resources::split_resource_query(result_raw)?;
        if query.format.is_some() {
            return Err(ResourceError::InvalidUri(String::from("`format` query parameter applies only to `graph://` resources")));
        }
        if query.dpi.is_some() {
            return Err(ResourceError::InvalidUri(String::from("`dpi` query parameter applies only to `graph://` resources")));
        }
        let id_str = id_part.trim();
        if id_str.is_empty() {
            return Err(ResourceError::InvalidUri(String::from("result:// URI requires a non-empty result sheet id")));
        }
        let exported = state
            .send_live_control("doc.export", json!({ "format": "json", "sheet_id": id_str, "pretty": true, "require_section": "results" }))
            .map_err(|err| map_live_resource_error(uri, &err))?;
        if let Some(section) = exported.get("section").and_then(Value::as_str)
            && !(section.eq_ignore_ascii_case("results") || section.eq_ignore_ascii_case("analyses"))
        {
            return Err(ResourceError::NotFound(format!("resource not found: {trimmed}")));
        }
        let b64 = exported
            .get("data_base64")
            .and_then(Value::as_str)
            .ok_or_else(|| ResourceError::Internal(String::from("live doc.export response missing data_base64")))?;
        let include_curves = query.include_curves.unwrap_or(!query.detail_summary);
        if include_curves && query.tab_id.is_none() && query.max_rows.is_none() {
            crate::resources::check_resource_base64_budget(trimmed, b64, crate::resources::RESULT_RESOURCE_REMEDIATION)?;
            let bytes = decode_base64(b64).map_err(|err| ResourceError::Internal(format!("invalid base64 in live doc.export: {err}")))?;
            let raw_text = String::from_utf8(bytes).map_err(|err| ResourceError::Internal(format!("UTF-8 decode failed: {err}")))?;
            crate::resources::check_resource_text_budget(trimmed, &raw_text, crate::resources::RESULT_RESOURCE_REMEDIATION)?;
            return Ok(vec![ResourceContent {
                uri: trimmed.to_owned(),
                mime_type: String::from("application/json"),
                text: Some(raw_text),
                blob: None,
            }]);
        }
        let bytes = decode_base64(b64).map_err(|err| ResourceError::Internal(format!("invalid base64 in live doc.export: {err}")))?;
        let raw_text = String::from_utf8(bytes).map_err(|err| ResourceError::Internal(format!("UTF-8 decode failed: {err}")))?;
        let mut parsed: Value =
            serde_json::from_str(&raw_text).map_err(|err| ResourceError::Internal(format!("live result JSON parse failed: {err}")))?;
        apply_live_resource_query_to_json(&mut parsed, id_str, &query)?;
        let mut writer = BoundedVecWriter::new(crate::formats::MAX_INLINE_EXPORT_BYTES);
        if let Err(err) = serde_json::to_writer(&mut writer, &parsed) {
            if writer.exceeded() {
                return Err(ResourceError::ResourceLimit {
                    message: format!(
                        "resource `{trimmed}` exceeds maximum inline resource budget of {} bytes",
                        crate::formats::MAX_INLINE_EXPORT_BYTES
                    ),
                    remediation: crate::resources::RESULT_RESOURCE_REMEDIATION.to_owned(),
                });
            }
            return Err(ResourceError::Internal(format!("resource JSON serialize failed: {err}")));
        }
        let filtered_text = String::from_utf8(writer.into_inner()).map_err(|err| ResourceError::Internal(format!("resource UTF-8 error: {err}")))?;
        crate::resources::check_resource_text_budget(trimmed, &filtered_text, crate::resources::RESULT_RESOURCE_REMEDIATION)?;
        return Ok(vec![ResourceContent {
            uri: trimmed.to_owned(),
            mime_type: String::from("application/json"),
            text: Some(filtered_text),
            blob: None,
        }]);
    }
    if let Some(graph_raw) = trimmed.strip_prefix("graph://") {
        let (id_part, query) = crate::resources::split_resource_query(graph_raw)?;
        let id_str = id_part.trim();
        if id_str.is_empty() {
            return Err(ResourceError::InvalidUri(String::from("graph:// URI requires a non-empty graph or layout sheet id")));
        }
        crate::resources::validate_graph_query(&query)?;
        let export_params = crate::resources::read_live_graph_resource_params(id_str, &query);
        let exported = state.send_live_control("doc.export", export_params).map_err(|err| map_live_resource_error(uri, &err))?;
        if let Some(section) = exported.get("section").and_then(Value::as_str)
            && !(section.eq_ignore_ascii_case("graphs") || section.eq_ignore_ascii_case("layouts"))
        {
            return Err(ResourceError::NotFound(format!("resource not found: {trimmed}")));
        }
        let b64 = exported
            .get("data_base64")
            .and_then(Value::as_str)
            .ok_or_else(|| ResourceError::Internal(String::from("live doc.export response missing data_base64")))?;
        crate::resources::check_resource_base64_budget(trimmed, b64, crate::resources::GRAPH_RESOURCE_REMEDIATION)?;
        return match query.format.unwrap_or(crate::resources::GraphResourceFormat::Png) {
            crate::resources::GraphResourceFormat::Png => {
                Ok(vec![ResourceContent { uri: trimmed.to_owned(), mime_type: String::from("image/png"), text: None, blob: Some(b64.to_owned()) }])
            }
            crate::resources::GraphResourceFormat::Svg => {
                let bytes = decode_base64(b64).map_err(|err| ResourceError::Internal(format!("invalid base64 in live doc.export: {err}")))?;
                crate::resources::check_resource_inline_bytes(trimmed, bytes.len(), crate::resources::GRAPH_RESOURCE_REMEDIATION)?;
                let svg = String::from_utf8(bytes).map_err(|err| ResourceError::Internal(format!("SVG UTF-8 decode failed: {err}")))?;
                crate::resources::check_resource_text_budget(trimmed, &svg, crate::resources::GRAPH_RESOURCE_REMEDIATION)?;
                Ok(vec![ResourceContent { uri: trimmed.to_owned(), mime_type: String::from("image/svg+xml"), text: Some(svg), blob: None }])
            }
        };
    }
    Err(ResourceError::InvalidUri(format!("unsupported resource URI scheme '{trimmed}'; expected sheet://<id>, result://<id>, or graph://<id>")))
}

fn map_live_resource_error(uri: &str, err: &StructuredErrorPayload) -> ResourceError {
    if err.code == ErrorCode::NotFound || err.message.contains("not found") {
        ResourceError::NotFound(format!("resource not found: {uri}"))
    } else if err.code == ErrorCode::ResourceLimit {
        ResourceError::ResourceLimit {
            message: err.message.clone(),
            remediation: err
                .remediation
                .clone()
                .unwrap_or_else(|| String::from("Narrow the resource query parameters or use the `export` tool with `output_path`.")),
        }
    } else {
        ResourceError::Internal(err.message.clone())
    }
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

fn read_next_frame<R: BufRead>(reader: &mut R, max_bytes: usize, fallback_mode: FramingMode) -> io::Result<NextFrame> {
    let effective_max = max_bytes.clamp_or_lo(1, MAX_REQUEST_BYTES);
    let Some(first_byte) = skip_leading_ascii_whitespace(reader)? else {
        return Ok(NextFrame::Eof);
    };

    if first_byte == b'{' || first_byte == b'[' {
        return read_json_newline_frame(reader, effective_max);
    }

    match read_line_bytes(reader, MAX_HEADER_LINE_BYTES)? {
        ReadLineOutcome::Eof(first_line) if is_ascii_blank(&first_line) => Ok(NextFrame::Eof),
        ReadLineOutcome::Line(first_line) | ReadLineOutcome::Eof(first_line) => {
            if looks_like_header_line(&first_line) {
                return read_content_length_frame(reader, first_line, effective_max);
            }
            if first_line.len() > effective_max {
                return Ok(NextFrame::RecoverableError {
                    id: Value::Null,
                    mode: FramingMode::Newline,
                    code: ERR_INVALID_REQUEST,
                    message: format!("line exceeds maximum request size of {effective_max} bytes"),
                });
            }
            Ok(NextFrame::Payload { bytes: first_line, mode: fallback_or_newline(fallback_mode) })
        }
        ReadLineOutcome::TooLong { looks_like_header: true, .. } => Ok(NextFrame::FatalError {
            id: Value::Null,
            mode: FramingMode::ContentLength,
            code: ERR_INVALID_REQUEST,
            message: format!("header line exceeds maximum {MAX_HEADER_LINE_BYTES} bytes"),
        }),
        ReadLineOutcome::TooLong { id, looks_like_header: false } => Ok(NextFrame::RecoverableError {
            id,
            mode: FramingMode::Newline,
            code: ERR_INVALID_REQUEST,
            message: format!("line exceeds maximum request size of {} bytes", effective_max.min(MAX_HEADER_LINE_BYTES)),
        }),
        ReadLineOutcome::DrainLimitExceeded => Ok(NextFrame::FatalError {
            id: Value::Null,
            mode: FramingMode::ContentLength,
            code: ERR_INVALID_REQUEST,
            message: format!("oversized header/newline frame exceeds maximum drain ceiling of {MAX_DRAIN_BYTES} bytes"),
        }),
    }
}

fn fallback_or_newline(last_mode: FramingMode) -> FramingMode {
    let _ = last_mode;
    FramingMode::Newline
}

fn skip_leading_ascii_whitespace<R: BufRead>(reader: &mut R) -> io::Result<Option<u8>> {
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(None);
        }
        if let Some((pos, &first)) = avail.iter().enumerate().find(|(_, b)| !b.is_ascii_whitespace()) {
            reader.consume(pos);
            return Ok(Some(first));
        }
        let n = avail.len();
        reader.consume(n);
    }
}

fn read_json_newline_frame<R: BufRead>(reader: &mut R, effective_max: usize) -> io::Result<NextFrame> {
    match read_line_bytes(reader, effective_max)? {
        ReadLineOutcome::Line(bytes) | ReadLineOutcome::Eof(bytes) => Ok(NextFrame::Payload { bytes, mode: FramingMode::Newline }),
        ReadLineOutcome::TooLong { id, .. } => Ok(NextFrame::RecoverableError {
            id,
            mode: FramingMode::Newline,
            code: ERR_INVALID_REQUEST,
            message: format!("line exceeds maximum request size of {effective_max} bytes"),
        }),
        ReadLineOutcome::DrainLimitExceeded => Ok(NextFrame::FatalError {
            id: Value::Null,
            mode: FramingMode::Newline,
            code: ERR_INVALID_REQUEST,
            message: format!("oversized newline frame exceeds maximum drain ceiling of {MAX_DRAIN_BYTES} bytes"),
        }),
    }
}

fn read_content_length_frame<R: BufRead>(reader: &mut R, first_line: Vec<u8>, max_bytes: usize) -> io::Result<NextFrame> {
    let mut header_lines = vec![first_line];
    let mut terminated_cleanly = false;

    while header_lines.len() <= MAX_HEADER_COUNT {
        match read_line_bytes(reader, MAX_HEADER_LINE_BYTES)? {
            ReadLineOutcome::TooLong { .. } | ReadLineOutcome::DrainLimitExceeded => {
                return Ok(NextFrame::FatalError {
                    id: Value::Null,
                    mode: FramingMode::ContentLength,
                    code: ERR_INVALID_REQUEST,
                    message: format!("header line exceeds maximum {MAX_HEADER_LINE_BYTES} bytes"),
                });
            }
            ReadLineOutcome::Eof(tail) => {
                if is_ascii_blank(&tail) {
                    break;
                }
                return Ok(NextFrame::FatalError {
                    id: Value::Null,
                    mode: FramingMode::ContentLength,
                    code: ERR_PARSE_ERROR,
                    message: String::from("unexpected EOF while reading framing headers"),
                });
            }
            ReadLineOutcome::Line(line) => {
                if is_header_terminator(&line) {
                    terminated_cleanly = true;
                    break;
                }
                header_lines.push(line);
            }
        }
    }

    if !terminated_cleanly {
        return Ok(NextFrame::FatalError {
            id: Value::Null,
            mode: FramingMode::ContentLength,
            code: ERR_INVALID_REQUEST,
            message: String::from("framing header block missing blank separator or exceeded header cap"),
        });
    }

    let content_length = match parse_headers_content_length(&header_lines, max_bytes) {
        Ok(len) => len,
        Err((code, message)) => {
            return Ok(NextFrame::FatalError { id: Value::Null, mode: FramingMode::ContentLength, code, message });
        }
    };

    if content_length > MAX_DRAIN_BYTES {
        return Ok(NextFrame::FatalError {
            id: Value::Null,
            mode: FramingMode::ContentLength,
            code: ERR_INVALID_REQUEST,
            message: format!("Content-Length {content_length} exceeds maximum {max_bytes} bytes (and drain limit {MAX_DRAIN_BYTES} bytes)"),
        });
    }

    if content_length > max_bytes {
        return drain_oversized_content_length_frame(reader, content_length, max_bytes);
    }

    read_exact_body(reader, content_length)
}

fn parse_headers_content_length(header_lines: &[Vec<u8>], max_bytes: usize) -> Result<usize, (i64, String)> {
    let mut content_length: Option<usize> = None;

    for raw in header_lines {
        let line_str = std::str::from_utf8(raw).map_err(|_| (ERR_PARSE_ERROR, String::from("header contains invalid UTF-8")))?;
        let trimmed = line_str.trim_end_matches(['\r', '\n']);
        let Some((name, value)) = trimmed.split_once(':') else {
            return Err((ERR_INVALID_REQUEST, String::from("malformed framing header without ':'")));
        };
        if name.is_empty() || !name.bytes().all(is_http_token_byte) {
            return Err((ERR_INVALID_REQUEST, String::from("invalid framing header name")));
        }
        if name.eq_ignore_ascii_case("content-length") {
            if content_length.is_some() {
                return Err((ERR_INVALID_REQUEST, String::from("duplicate Content-Length header")));
            }
            let parsed = parse_content_length_value(value, max_bytes)?;
            content_length = Some(parsed);
        }
    }

    content_length.ok_or((ERR_INVALID_REQUEST, String::from("missing Content-Length header")))
}

fn parse_content_length_value(raw: &str, max_bytes: usize) -> Result<usize, (i64, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err((ERR_INVALID_REQUEST, String::from("Content-Length must be a non-negative integer")));
    }
    trimmed.parse::<usize>().map_err(|_| (ERR_INVALID_REQUEST, format!("Content-Length exceeds maximum {max_bytes} bytes")))
}

fn read_exact_body<R: BufRead>(reader: &mut R, len: usize) -> io::Result<NextFrame> {
    if len == 0 {
        return Ok(NextFrame::Payload { bytes: Vec::new(), mode: FramingMode::ContentLength });
    }

    let mut body = Vec::new();
    while body.len() < len {
        let remaining = len - body.len();
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(NextFrame::FatalError {
                id: Value::Null,
                mode: FramingMode::ContentLength,
                code: ERR_PARSE_ERROR,
                message: format!("unexpected EOF after {} of {len} Content-Length bytes", body.len()),
            });
        }
        let take = avail.len().min(remaining).min(READ_CHUNK_BYTES);
        let chunk = avail.get(..take).ok_or_else(|| io::Error::other("short fill_buf slice"))?;
        body.extend_from_slice(chunk);
        reader.consume(take);
    }

    Ok(NextFrame::Payload { bytes: body, mode: FramingMode::ContentLength })
}

fn drain_oversized_content_length_frame<R: BufRead>(reader: &mut R, content_length: usize, max_bytes: usize) -> io::Result<NextFrame> {
    let mut drained = 0usize;
    let mut sniff_prefix = Vec::new();
    let sniff_cap = ID_SNIFF_BYTES.min(content_length);

    while drained < content_length {
        let remaining = content_length - drained;
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(NextFrame::FatalError {
                id: extract_jsonrpc_id_prefix(&sniff_prefix),
                mode: FramingMode::ContentLength,
                code: ERR_INVALID_REQUEST,
                message: format!("Content-Length {content_length} exceeds maximum {max_bytes} bytes (unexpected EOF after {drained} bytes)"),
            });
        }
        let take = avail.len().min(remaining).min(READ_CHUNK_BYTES);
        if sniff_prefix.len() < sniff_cap {
            let keep = take.min(sniff_cap - sniff_prefix.len());
            if let Some(chunk) = avail.get(..keep) {
                sniff_prefix.extend_from_slice(chunk);
            }
        }
        reader.consume(take);
        drained += take;
    }

    let id = extract_jsonrpc_id_prefix(&sniff_prefix);
    Ok(NextFrame::RecoverableError {
        id,
        mode: FramingMode::ContentLength,
        code: ERR_INVALID_REQUEST,
        message: format!("Content-Length {content_length} exceeds maximum {max_bytes} bytes"),
    })
}

fn read_line_bytes<R: BufRead>(reader: &mut R, max_bytes: usize) -> io::Result<ReadLineOutcome> {
    let mut buf = Vec::new();
    let sniff_cap = ID_SNIFF_BYTES.min(max_bytes);
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(ReadLineOutcome::Eof(buf));
        }

        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if buf.len().saturating_add(take) > max_bytes {
                if buf.len() < sniff_cap {
                    let keep = take.min(sniff_cap - buf.len());
                    if let Some(chunk) = avail.get(..keep) {
                        buf.extend_from_slice(chunk);
                    }
                }
                reader.consume(take);
                return Ok(ReadLineOutcome::TooLong { id: extract_jsonrpc_id_prefix(&buf), looks_like_header: has_header_name_prefix(&buf) });
            }
            let chunk = avail.get(..take).ok_or_else(|| io::Error::other("short fill_buf line slice"))?;
            buf.extend_from_slice(chunk);
            reader.consume(take);
            return Ok(ReadLineOutcome::Line(buf));
        }

        if buf.len().saturating_add(avail.len()) > max_bytes {
            let avail_len = avail.len();
            if buf.len() < sniff_cap {
                let keep = avail_len.min(sniff_cap - buf.len());
                if let Some(chunk) = avail.get(..keep) {
                    buf.extend_from_slice(chunk);
                }
            }
            reader.consume(avail_len);
            if !drain_until_newline_bounded(reader, MAX_DRAIN_BYTES)? {
                return Ok(ReadLineOutcome::DrainLimitExceeded);
            }
            return Ok(ReadLineOutcome::TooLong { id: extract_jsonrpc_id_prefix(&buf), looks_like_header: has_header_name_prefix(&buf) });
        }

        let take = avail.len();
        buf.extend_from_slice(avail);
        reader.consume(take);
    }
}

fn drain_until_newline_bounded<R: BufRead>(reader: &mut R, max_drain: usize) -> io::Result<bool> {
    let mut drained = 0usize;
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(true);
        }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if drained.saturating_add(take) > max_drain {
                return Ok(false);
            }
            reader.consume(take);
            return Ok(true);
        }
        let len = avail.len();
        drained = drained.saturating_add(len);
        if drained > max_drain {
            return Ok(false);
        }
        reader.consume(len);
    }
}

fn extract_jsonrpc_id_prefix(prefix: &[u8]) -> Value {
    let mut i = skip_ascii_ws(prefix, 0);
    if prefix.get(i).copied() != Some(b'{') {
        return Value::Null;
    }
    i += 1;

    loop {
        i = skip_ascii_ws(prefix, i);
        let Some((key, next_pos)) = scan_json_string(prefix, i) else {
            return Value::Null;
        };
        i = skip_ascii_ws(prefix, next_pos);
        if prefix.get(i).copied() != Some(b':') {
            return Value::Null;
        }
        i = skip_ascii_ws(prefix, i + 1);

        if key == "id" {
            return parse_jsonrpc_id_at(prefix, i);
        }

        let Some(after_val) = skip_json_value(prefix, i) else {
            return Value::Null;
        };
        i = skip_ascii_ws(prefix, after_val);
        if prefix.get(i).copied() != Some(b',') {
            return Value::Null;
        }
        i += 1;
    }
}

fn parse_jsonrpc_id_at(bytes: &[u8], start: usize) -> Value {
    let Some(&first) = bytes.get(start) else {
        return Value::Null;
    };
    match first {
        b'"' => scan_json_string(bytes, start).map_or(Value::Null, |(s, _)| Value::String(s)),
        b'n' => Value::Null,
        b'-' | b'0'..=b'9' => {
            let mut end = start;
            while let Some(&b) = bytes.get(end) {
                if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E') {
                    end += 1;
                } else {
                    break;
                }
            }
            if end == bytes.len() {
                return Value::Null;
            }
            let Some(num_bytes) = bytes.get(start..end) else {
                return Value::Null;
            };
            match serde_json::from_slice::<Value>(num_bytes) {
                Ok(v @ Value::Number(_)) => v,
                _ => Value::Null,
            }
        }
        _ => Value::Null,
    }
}

fn skip_ascii_ws(bytes: &[u8], mut pos: usize) -> usize {
    while bytes.get(pos).is_some_and(u8::is_ascii_whitespace) {
        pos += 1;
    }
    pos
}

fn scan_json_string(bytes: &[u8], start: usize) -> Option<(String, usize)> {
    if bytes.get(start).copied() != Some(b'"') {
        return None;
    }
    let end = scan_json_string_end(bytes, start)?;
    let slice = bytes.get(start..end)?;
    let s: String = serde_json::from_slice(slice).ok()?;
    Some((s, end))
}

fn scan_json_string_end(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start).copied() != Some(b'"') {
        return None;
    }
    let mut pos = start + 1;
    let mut escaped = false;
    while let Some(&b) = bytes.get(pos) {
        pos += 1;
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            return Some(pos);
        }
    }
    None
}

fn skip_json_value(bytes: &[u8], start: usize) -> Option<usize> {
    let pos = skip_ascii_ws(bytes, start);
    let &first = bytes.get(pos)?;
    match first {
        b'"' => scan_json_string_end(bytes, pos),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut i = pos;
            while let Some(&b) = bytes.get(i) {
                match b {
                    b'"' => {
                        i = scan_json_string_end(bytes, i)?;
                    }
                    b'{' | b'[' => {
                        depth += 1;
                        i += 1;
                    }
                    b'}' | b']' => {
                        depth = depth.checked_sub(1)?;
                        i += 1;
                        if depth == 0 {
                            return Some(i);
                        }
                    }
                    _ => i += 1,
                }
            }
            None
        }
        _ => {
            let mut i = pos;
            while let Some(&b) = bytes.get(i) {
                if matches!(b, b',' | b'}' | b']') || b.is_ascii_whitespace() {
                    return Some(i);
                }
                i += 1;
            }
            None
        }
    }
}

fn has_header_name_prefix(bytes: &[u8]) -> bool {
    let trimmed = trim_ascii_whitespace(bytes);
    let Some(colon_pos) = trimmed.iter().position(|&b| b == b':') else {
        return false;
    };
    colon_pos > 0 && trimmed.get(..colon_pos).is_some_and(|name| name.iter().copied().all(is_http_token_byte))
}

fn looks_like_header_line(bytes: &[u8]) -> bool {
    let trimmed = trim_ascii_whitespace(bytes);
    let Some(colon_pos) = trimmed.iter().position(|&b| b == b':') else {
        return false;
    };
    if colon_pos == 0 {
        return false;
    }
    let Some(name) = trimmed.get(..colon_pos) else {
        return false;
    };
    if !name.iter().copied().all(is_http_token_byte) {
        return false;
    }
    name.eq_ignore_ascii_case(b"content-length") || name.eq_ignore_ascii_case(b"content-type") || bytes.ends_with(b"\r\n")
}

fn is_header_terminator(bytes: &[u8]) -> bool {
    bytes == b"\r\n" || bytes == b"\n"
}

fn is_ascii_blank(bytes: &[u8]) -> bool {
    bytes.iter().all(u8::is_ascii_whitespace)
}

fn trim_ascii_whitespace(mut bytes: &[u8]) -> &[u8] {
    while let Some((&b, rest)) = bytes.split_first() {
        if b.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    while let Some((&b, rest)) = bytes.split_last() {
        if b.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

const fn is_http_token_byte(b: u8) -> bool {
    matches!(
        b,
        b'0'..=b'9'
            | b'A'..=b'Z'
            | b'a'..=b'z'
            | b'!'
            | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'\''
            | b'*'
            | b'+'
            | b'-'
            | b'.'
            | b'^'
            | b'_'
            | b'`'
            | b'|'
            | b'~'
    )
}

fn build_oversized_response_fallback(id: Value, max_response_bytes: usize) -> JsonRpcResponse {
    let message = format!("response payload exceeds maximum {max_response_bytes} bytes");
    let with_id = JsonRpcResponse::err(id, ERR_INTERNAL_ERROR, message.clone(), None);
    if serialized_json_len_bounded(&with_id, max_response_bytes).is_some() {
        with_id
    } else {
        JsonRpcResponse::err(Value::Null, ERR_INTERNAL_ERROR, message, None)
    }
}

fn write_response<W: Write>(writer: &mut W, response: &JsonRpcResponse, mode: FramingMode) -> io::Result<()> {
    write_response_with_limit(writer, response, mode, MAX_RESPONSE_BYTES)
}

fn write_response_with_limit<W: Write>(writer: &mut W, response: &JsonRpcResponse, mode: FramingMode, max_response_bytes: usize) -> io::Result<()> {
    let mut buf = BoundedVecWriter::new(max_response_bytes);
    match serde_json::to_writer(&mut buf, response) {
        Ok(()) => write_frame(writer, buf.as_slice(), mode),
        Err(_) if buf.exceeded() => {
            let fallback = build_oversized_response_fallback(response.id.clone(), max_response_bytes);
            let bytes = serde_json::to_vec(&fallback).map_err(io::Error::other)?;
            write_frame(writer, &bytes, mode)
        }
        Err(err) => Err(io::Error::other(err)),
    }
}

fn write_json_value<W: Write>(writer: &mut W, value: &Value, mode: FramingMode) -> io::Result<()> {
    write_json_value_with_limit(writer, value, mode, MAX_RESPONSE_BYTES)
}

fn write_json_value_with_limit<W: Write>(writer: &mut W, value: &Value, mode: FramingMode, max_response_bytes: usize) -> io::Result<()> {
    let mut buf = BoundedVecWriter::new(max_response_bytes);
    match serde_json::to_writer(&mut buf, value) {
        Ok(()) => write_frame(writer, buf.as_slice(), mode),
        Err(_) if buf.exceeded() => {
            let id = value
                .as_object()
                .and_then(|obj| obj.get("id"))
                .filter(|v| matches!(v, Value::Null | Value::String(_) | Value::Number(_)))
                .cloned()
                .unwrap_or(Value::Null);
            let fallback = build_oversized_response_fallback(id, max_response_bytes);
            let bytes = serde_json::to_vec(&fallback).map_err(io::Error::other)?;
            write_frame(writer, &bytes, mode)
        }
        Err(err) => Err(io::Error::other(err)),
    }
}

fn write_frame<W: Write>(writer: &mut W, json_bytes: &[u8], mode: FramingMode) -> io::Result<()> {
    match mode {
        FramingMode::ContentLength => {
            write!(writer, "Content-Length: {}\r\n\r\n", json_bytes.len())?;
            writer.write_all(json_bytes)?;
        }
        FramingMode::Newline => {
            writer.write_all(json_bytes)?;
            writer.write_all(b"\n")?;
        }
    }
    writer.flush()
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use serde_json::{Value, json};

    use super::{
        ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_METHOD_NOT_FOUND, ERR_PARSE_ERROR, FramingMode, MAX_DRAIN_BYTES, MAX_REQUEST_BYTES, serve,
        serve_with_max_bytes,
    };
    use crate::tools::McpServerState;

    fn frame_content_length(body: &str) -> Vec<u8> {
        format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }

    fn decode_content_length_frames(raw: &[u8]) -> Vec<Value> {
        let mut cursor = raw;
        let mut out = Vec::new();
        while !cursor.is_empty() {
            let text = std::str::from_utf8(cursor).expect("valid utf8");
            let (headers, rest) = text.split_once("\r\n\r\n").expect("header separator");
            let len: usize = headers.strip_prefix("Content-Length: ").expect("content-length prefix").trim().parse().expect("length");
            let body = &rest.as_bytes()[..len];
            out.push(serde_json::from_slice(body).expect("json body"));
            cursor = &rest.as_bytes()[len..];
        }
        out
    }

    #[test]
    fn content_length_initialize_notification_ping_and_tools_list() {
        let mut input = Vec::new();
        input.extend(frame_content_length(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#));
        input.extend(frame_content_length(r#"{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}"#));
        input.extend(frame_content_length(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#));
        input.extend(frame_content_length(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#));

        let mut reader = Cursor::new(input);
        let mut output = Vec::new();
        let mut state = McpServerState::new();
        serve(&mut reader, &mut output, &mut state).expect("serve");

        let replies = decode_content_length_frames(&output);
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["id"], json!(1));
        assert_eq!(replies[0]["result"]["protocolVersion"], json!("2024-11-05"));
        assert_eq!(replies[0]["result"]["serverInfo"]["name"], json!("curvebook"));
        assert!(replies[0]["result"]["instructions"].as_str().is_some_and(|s| !s.is_empty()));
        assert_eq!(replies[0]["result"]["capabilities"]["tools"]["listChanged"], json!(true));
        assert!(replies[0]["result"]["capabilities"]["resources"].is_object());
        assert!(replies[0]["result"]["capabilities"]["prompts"].is_object());
        assert_eq!(replies[1]["id"], json!(2));
        assert_eq!(replies[1]["result"], json!({}));
        assert_eq!(replies[2]["id"], json!(3));
        assert_eq!(replies[2]["result"]["tools"].as_array().expect("tools").len(), 10);
    }

    #[test]
    fn newline_framing_errors_and_batch() {
        let script = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":\"p1\",\"method\":\"ping\"}\n",
            "{not valid json}\n",
            "{\"jsonrpc\":\"1.0\",\"id\":9,\"method\":\"ping\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"nope\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":11,\"method\":\"tools/call\",\"params\":{\"name\":\"missing_tool\"}}\n",
            "[{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"},{\"jsonrpc\":\"2.0\",\"id\":12,\"method\":\"ping\"}]\n",
            "[]\n",
        );

        let mut reader = Cursor::new(script.as_bytes());
        let mut output = Vec::new();
        let mut state = McpServerState::new();
        serve(&mut reader, &mut output, &mut state).expect("serve");

        let lines: Vec<Value> = String::from_utf8(output).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json line")).collect();
        assert_eq!(lines.len(), 7);
        assert_eq!(lines[0]["id"], json!("p1"));
        assert_eq!(lines[1]["error"]["code"], json!(ERR_PARSE_ERROR));
        assert_eq!(lines[2]["error"]["code"], json!(ERR_INVALID_REQUEST));
        assert_eq!(lines[3]["error"]["code"], json!(ERR_METHOD_NOT_FOUND));
        assert_eq!(lines[4]["error"]["code"], json!(ERR_INVALID_PARAMS));
        assert_eq!(lines[5].as_array().expect("batch").len(), 1);
        assert_eq!(lines[5][0]["id"], json!(12));
        assert_eq!(lines[6]["error"]["code"], json!(ERR_INVALID_REQUEST));
    }

    #[test]
    fn oversized_content_length_is_rejected_without_oom() {
        let raw = b"Content-Length: 999999999999\r\n\r\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}";
        let mut reader = Cursor::new(&raw[..]);
        let mut output = Vec::new();
        let mut state = McpServerState::new();
        serve_with_max_bytes(&mut reader, &mut output, &mut state, 1024).expect("serve");
        let replies = decode_content_length_frames(&output);
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0]["error"]["code"], json!(ERR_INVALID_REQUEST));
        assert_eq!(FramingMode::ContentLength, FramingMode::ContentLength);
    }

    #[test]
    fn oversized_content_length_frame_drains_preserves_id_and_keeps_session_alive() {
        let mut input = Vec::new();
        input.extend(frame_content_length(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#));

        let big_pad = "x".repeat(2048);
        let oversized_str_id = format!(r#"{{"jsonrpc":"2.0","id":"big-1","method":"ping","params":{{"pad":"{big_pad}"}}}}"#);
        input.extend(frame_content_length(&oversized_str_id));
        input.extend(frame_content_length(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#));

        let oversized_num_id = format!(r#"{{"jsonrpc":"2.0","id":99,"method":"tools/call","params":{{"blob":"{big_pad}"}}}}"#);
        input.extend(frame_content_length(&oversized_num_id));
        input.extend(frame_content_length(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#));

        let mut reader = Cursor::new(input);
        let mut output = Vec::new();
        let mut state = McpServerState::new();
        serve_with_max_bytes(&mut reader, &mut output, &mut state, 1024).expect("serve");

        let replies = decode_content_length_frames(&output);
        assert_eq!(replies.len(), 5, "all requests before and after oversized frames must be answered");
        assert_eq!(replies[0]["id"], json!(0));
        assert_eq!(replies[1]["id"], json!("big-1"));
        assert_eq!(replies[1]["error"]["code"], json!(ERR_INVALID_REQUEST));
        assert_eq!(replies[2]["id"], json!(2));
        assert_eq!(replies[2]["result"], json!({}));
        assert_eq!(replies[3]["id"], json!(99));
        assert_eq!(replies[3]["error"]["code"], json!(ERR_INVALID_REQUEST));
        assert_eq!(replies[4]["id"], json!(3));
        assert!(replies[4]["result"]["tools"].is_array());
    }

    #[test]
    fn default_serve_drains_17mib_content_length_and_answers_next_request() {
        let mut input = Vec::new();
        input.extend(frame_content_length(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#));
        let pad = "a".repeat(17 * 1024 * 1024 - 128);
        let oversized = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":{{"data":"{pad}"}}}}"#);
        assert!(oversized.len() > MAX_REQUEST_BYTES);
        assert!(oversized.len() < MAX_DRAIN_BYTES);
        input.extend(frame_content_length(&oversized));
        input.extend(frame_content_length(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#));

        let mut reader = Cursor::new(input);
        let mut output = Vec::new();
        let mut state = McpServerState::new();
        serve(&mut reader, &mut output, &mut state).expect("serve");

        let replies = decode_content_length_frames(&output);
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["id"], json!(0));
        assert_eq!(replies[1]["id"], json!(1));
        assert_eq!(replies[1]["error"]["code"], json!(ERR_INVALID_REQUEST));
        assert_eq!(replies[2]["id"], json!(2));
        assert_eq!(replies[2]["result"], json!({}));
    }

    #[test]
    fn oversized_newline_frame_drains_preserves_id_and_recovers() {
        let big = "z".repeat(2048);
        let script = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":\"nl-1\",\"method\":\"ping\",\"params\":{{\"x\":\"{big}\"}}}}\n{{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}}\n"
        );
        let mut reader = Cursor::new(script.into_bytes());
        let mut output = Vec::new();
        let mut state = McpServerState::new();
        serve_with_max_bytes(&mut reader, &mut output, &mut state, 1024).expect("serve");

        let lines: Vec<Value> = String::from_utf8(output).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json line")).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["id"], json!("nl-1"));
        assert_eq!(lines[0]["error"]["code"], json!(ERR_INVALID_REQUEST));
        assert_eq!(lines[1]["id"], json!(7));
        assert_eq!(lines[1]["result"], json!({}));
    }

    #[test]
    fn rv15_serve_with_max_bytes_clamps_both_framings_and_enforces_first_header_cap() {
        // 1. Oversized FIRST header line (> 8 KiB) must be rejected at MAX_HEADER_LINE_BYTES without buffering 16 MiB.
        for huge_first_hdr in [
            format!("X-First-Huge: {}\r\nContent-Length: 2\r\n\r\n{{}}", "a".repeat(super::MAX_HEADER_LINE_BYTES + 512)),
            format!("Content-Length: {:0>9000}\r\n\r\n{{}}", 2),
        ] {
            let mut reader = Cursor::new(huge_first_hdr.into_bytes());
            let mut output = Vec::new();
            let mut state = McpServerState::new();
            serve(&mut reader, &mut output, &mut state).expect("serve oversized first header");
            let replies = decode_content_length_frames(&output);
            assert_eq!(replies.len(), 1);
            assert_eq!(replies[0]["error"]["code"], json!(ERR_INVALID_REQUEST));
            assert!(replies[0]["error"]["message"].as_str().is_some_and(|m| m.contains(&super::MAX_HEADER_LINE_BYTES.to_string())));
        }

        // 2. Single-line JSON-RPC requests starting with `{` or `[` larger than 8 KiB still succeed up to effective_max.
        let pad_12k = "p".repeat(12 * 1024);
        let jsonl_12k = format!("  {{\"jsonrpc\":\"2.0\",\"id\":\"ok-12k\",\"method\":\"ping\",\"params\":{{\"pad\":\"{pad_12k}\"}}}}\n");
        let mut reader = Cursor::new(jsonl_12k.into_bytes());
        let mut output = Vec::new();
        let mut state = McpServerState::new();
        serve_with_max_bytes(&mut reader, &mut output, &mut state, 32 * 1024).expect("serve 12k jsonl");
        let reply: Value = serde_json::from_slice(&output).expect("valid jsonl reply");
        assert_eq!(reply["id"], json!("ok-12k"));
        assert_eq!(reply["result"], json!({}));

        // 3. Passing max_bytes > MAX_REQUEST_BYTES clamps Content-Length body limit to MAX_REQUEST_BYTES (16 MiB).
        let over_16m_pad = "b".repeat(MAX_REQUEST_BYTES + 2048);
        let over_16m_body = format!(r#"{{"jsonrpc":"2.0","id":"cl-clamp","method":"ping","params":{{"x":"{over_16m_pad}"}}}}"#);
        let mut cl_input = frame_content_length(&over_16m_body);
        cl_input.extend(frame_content_length(r#"{"jsonrpc":"2.0","id":"cl-next","method":"ping"}"#));
        let mut reader = Cursor::new(cl_input);
        let mut output = Vec::new();
        let mut state = McpServerState::new();
        serve_with_max_bytes(&mut reader, &mut output, &mut state, MAX_REQUEST_BYTES * 4).expect("serve clamped CL");
        let cl_replies = decode_content_length_frames(&output);
        assert_eq!(cl_replies.len(), 2);
        assert_eq!(cl_replies[0]["id"], json!("cl-clamp"));
        assert_eq!(cl_replies[0]["error"]["code"], json!(ERR_INVALID_REQUEST));
        assert!(cl_replies[0]["error"]["message"].as_str().is_some_and(|m| m.contains(&MAX_REQUEST_BYTES.to_string())));
        assert_eq!(cl_replies[1]["id"], json!("cl-next"));
        assert_eq!(cl_replies[1]["result"], json!({}));

        // 4. Passing max_bytes = 0 clamps to 1 cleanly for both framings without panicking.
        let mut zero_out = Vec::new();
        let mut state = McpServerState::new();
        serve_with_max_bytes(&mut Cursor::new(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n".to_vec()), &mut zero_out, &mut state, 0)
            .expect("zero max_bytes");
        let zero_reply: Value = serde_json::from_slice(&zero_out).expect("zero jsonl reply");
        assert_eq!(zero_reply["error"]["code"], json!(ERR_INVALID_REQUEST));
    }

    #[test]
    fn rv18_initialize_and_shutdown_lifecycle_guards_preserve_stateless_default() {
        // Strict require_initialize rejects operational calls before initialize, allows ping, then succeeds after initialize.
        let mut strict = McpServerState::new().with_require_initialize(true);
        let mut out = Vec::new();
        let pre_init = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\"}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\"}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"shutdown\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/list\"}\n",
        );
        serve(&mut Cursor::new(pre_init.as_bytes()), &mut out, &mut strict).expect("serve lifecycle");
        let replies: Vec<Value> = String::from_utf8(out).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json")).collect();
        assert_eq!(replies.len(), 7);
        assert_eq!(replies[0]["error"]["code"], json!(ERR_INVALID_REQUEST), "pre-init tools/list must fail when require_initialize is set");
        assert_eq!(replies[1]["result"], json!({}), "ping remains available before initialize");
        assert_eq!(replies[2]["result"]["protocolVersion"], json!("2024-11-05"));
        assert_eq!(replies[3]["error"]["code"], json!(ERR_INVALID_REQUEST), "duplicate initialize must fail");
        assert!(replies[4]["result"]["tools"].is_array(), "tools/list succeeds once initialized");
        assert_eq!(replies[5]["result"], json!({}), "shutdown succeeds");
        assert_eq!(replies[6]["error"]["code"], json!(ERR_INVALID_REQUEST), "post-shutdown tools/list must fail");
    }

    #[test]
    fn initialize_negotiates_modern_protocol_revisions_and_advertises_server_info() {
        for version in ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"] {
            let mut state = McpServerState::new();
            let req = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": version }
            });
            let resp = super::dispatch_json_value(req, &mut state).expect("initialize response");
            let result = &resp["result"];
            assert_eq!(result["protocolVersion"], json!(version));
            assert_eq!(result["serverInfo"]["name"], json!(super::SERVER_NAME));
            assert_eq!(result["serverInfo"]["title"], json!("CurveBook"));
            assert_eq!(result["serverInfo"]["websiteUrl"], json!("https://curvebook.org"));
            assert!(result["serverInfo"]["description"].as_str().is_some_and(|s| !s.is_empty()));
        }

        // Unsupported or omitted protocolVersion falls back to the latest supported revision.
        for params in [json!({ "protocolVersion": "1999-01-01" }), json!({})] {
            let mut state = McpServerState::new();
            let req = json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": params });
            let resp = super::dispatch_json_value(req, &mut state).expect("fallback initialize response");
            let result = &resp["result"];
            assert_eq!(result["protocolVersion"], json!(super::MCP_PROTOCOL_VERSION));
            assert_eq!(result["protocolVersion"], json!("2025-11-25"));
        }
    }

    #[test]
    fn initialize_advertises_offline_icons_resources_list_changed_and_logging_capability() {
        let mut state = McpServerState::new();
        let req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-11-25" }
        });
        let resp = super::dispatch_json_value(req, &mut state).expect("initialize response");
        let result = &resp["result"];
        assert_eq!(result["capabilities"]["resources"]["subscribe"], json!(false));
        assert_eq!(result["capabilities"]["resources"]["listChanged"], json!(true));
        assert_eq!(result["capabilities"]["logging"], json!({}));

        let icons = result["serverInfo"]["icons"].as_array().expect("serverInfo.icons array");
        assert!(!icons.is_empty(), "serverInfo.icons must include at least one offline icon");
        let icon = &icons[0];
        assert_eq!(icon["mimeType"], json!("image/png"));
        assert_eq!(icon["sizes"], json!(["64x64"]));
        let src = icon["src"].as_str().expect("icon src string");
        let b64 = src.strip_prefix("data:image/png;base64,").expect("offline PNG data URI");
        let decoded = crate::tools::decode_base64(b64).expect("valid base64 icon payload");
        assert!(decoded.starts_with(b"\x89PNG\r\n\x1a\n"), "decoded icon must be a valid PNG");
    }

    #[test]
    fn logging_set_level_filters_and_emits_notifications_message() {
        use crate::tools::McpLogLevel;

        let mut state = McpServerState::new();
        assert_eq!(state.log_level(), None);

        // Unset log level suppresses notifications/message.
        state.emit_log(McpLogLevel::Error, "curvebook.test", json!({ "msg": "suppressed" }));
        assert!(state.pending_notifications().is_empty());

        // Invalid or missing level rejected with ERR_INVALID_PARAMS.
        for bad_params in [json!({}), json!({ "level": "verbose" }), json!({ "level": 42 })] {
            let resp =
                super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "logging/setLevel", "params": bad_params }), &mut state)
                    .expect("error response");
            assert_eq!(resp["error"]["code"], json!(ERR_INVALID_PARAMS));
        }

        // All 8 RFC 5424 levels accepted.
        for lvl in ["debug", "info", "notice", "warning", "error", "critical", "alert", "emergency"] {
            let resp = super::dispatch_json_value(
                json!({ "jsonrpc": "2.0", "id": 2, "method": "logging/setLevel", "params": { "level": lvl } }),
                &mut state,
            )
            .expect("setLevel ok");
            assert_eq!(resp["result"], json!({}));
            assert_eq!(state.log_level().map(McpLogLevel::as_str), Some(lvl));
        }

        // Set threshold to warning: info suppressed, warning and error emitted.
        let _ = super::dispatch_json_value(
            json!({ "jsonrpc": "2.0", "id": 3, "method": "logging/setLevel", "params": { "level": "warning" } }),
            &mut state,
        );
        state.emit_log(McpLogLevel::Info, "curvebook.test", json!("skip"));
        state.emit_log(McpLogLevel::Warning, "curvebook.test", json!("warn-1"));
        state.emit_log(McpLogLevel::Error, "curvebook.test", json!("err-1"));

        let drained = state.take_pending_notifications();
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0]["method"], json!("notifications/message"));
        assert_eq!(drained[0]["params"]["level"], json!("warning"));
        assert_eq!(drained[0]["params"]["logger"], json!("curvebook.test"));
        assert_eq!(drained[0]["params"]["data"], json!("warn-1"));
        assert_eq!(drained[1]["params"]["level"], json!("error"));

        // Wire test: open_file with non-numeric CSV cells emits notifications/message before reply.
        let dir = std::env::temp_dir().join(format!("curvebook-mcp-log-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let csv_path = dir.join("warn_cells.csv");
        std::fs::write(&csv_path, "X,Y\n1,2.5\n2,N/A\n3,4.0\n").expect("write csv");

        let mut wire_state = McpServerState::with_workdir(&dir).expect("workdir state");
        let script = format!(
            "{}\n{}\n",
            json!({ "jsonrpc": "2.0", "id": 10, "method": "logging/setLevel", "params": { "level": "warning" } }),
            json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": { "name": "open_file", "arguments": { "path": "warn_cells.csv" } }
            }),
        );
        let mut out = Vec::new();
        let serve_res = serve(&mut Cursor::new(script.into_bytes()), &mut out, &mut wire_state);
        let _ = std::fs::remove_dir_all(&dir);
        serve_res.expect("serve open_file");
        let frames: Vec<Value> = String::from_utf8(out).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json")).collect();
        // Frame 0: logging/setLevel ok
        // Frame 1: notifications/message (curvebook.import warning)
        // Frame 2: tools/call response (id: 11)
        // Frame 3: notifications/resources/list_changed
        assert_eq!(frames.len(), 4, "frames: {frames:?}");
        assert_eq!(frames[0]["id"], json!(10));
        assert_eq!(frames[1]["method"], json!("notifications/message"));
        assert_eq!(frames[1]["params"]["level"], json!("warning"));
        assert_eq!(frames[1]["params"]["logger"], json!("curvebook.import"));
        assert_eq!(frames[2]["id"], json!(11));
        assert_eq!(frames[2]["result"]["isError"], json!(false));
        assert_eq!(frames[3]["method"], json!("notifications/resources/list_changed"));
    }

    #[test]
    fn resources_list_changed_emitted_on_sheet_create_and_delete_only() {
        let mut state = McpServerState::new();
        let script = format!(
            "{}\n{}\n{}\n",
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": "doc_inspect", "arguments": {} }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "command_run",
                    "arguments": {
                        "command_id": "sheet.createData",
                        "params": { "sheet_id": "data-1", "title": "Dose Response", "kind": "XY" }
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "command_run",
                    "arguments": {
                        "command_id": "sheet.delete",
                        "params": { "sheet_id": "data-1" }
                    }
                }
            }),
        );

        let mut out = Vec::new();
        serve(&mut Cursor::new(script.into_bytes()), &mut out, &mut state).expect("serve");
        let frames: Vec<Value> = String::from_utf8(out).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json")).collect();
        // Frame 0: doc_inspect reply (no list_changed)
        // Frame 1: table.create reply
        // Frame 2: notifications/resources/list_changed
        // Frame 3: sheet.delete reply
        // Frame 4: notifications/resources/list_changed
        assert_eq!(frames.len(), 5, "frames: {frames:?}");
        assert_eq!(frames[0]["id"], json!(1));
        assert_eq!(frames[1]["id"], json!(2));
        assert_eq!(frames[1]["result"]["isError"], json!(false));
        assert_eq!(frames[2]["method"], json!("notifications/resources/list_changed"));
        assert_eq!(frames[3]["id"], json!(3));
        assert_eq!(frames[3]["result"]["isError"], json!(false));
        assert_eq!(frames[4]["method"], json!("notifications/resources/list_changed"));
    }

    #[test]
    fn command_batch_streams_progress_notifications_over_newline_and_content_length() {
        let batch_req = |id: i64, token: Value| {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": {
                    "name": "command_batch",
                    "arguments": {
                        "commands": [
                            { "command_id": "sheet.createData", "params": { "sheet_id": "d-1", "title": "T1", "kind": "XY" } },
                            { "command_id": "sheet.createData", "params": { "sheet_id": "d-2", "title": "T2", "kind": "Column" } },
                            { "command_id": "sheet.rename", "params": { "sheet_id": "d-2", "title": "T2 Renamed" } }
                        ]
                    },
                    "_meta": { "progressToken": token }
                }
            })
        };

        // 1. Newline-delimited JSON-RPC framing
        let mut nl_state = McpServerState::new();
        let nl_input = format!("{}\n", batch_req(10, json!("batch-tok-1")));
        let mut nl_out = Vec::new();
        serve(&mut Cursor::new(nl_input.into_bytes()), &mut nl_out, &mut nl_state).expect("serve nl");
        let nl_frames: Vec<Value> = String::from_utf8(nl_out).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json")).collect();
        assert_eq!(nl_frames.len(), 5, "3 progress + 1 reply + 1 resources/list_changed; got: {nl_frames:?}");
        for (idx, expected_cmd) in ["sheet.createData", "sheet.createData", "sheet.rename"].into_iter().enumerate() {
            assert_eq!(nl_frames[idx]["method"], json!("notifications/progress"));
            assert_eq!(nl_frames[idx]["params"]["progressToken"], json!("batch-tok-1"));
            assert_eq!(nl_frames[idx]["params"]["progress"], json!((idx + 1) as u64));
            assert_eq!(nl_frames[idx]["params"]["total"], json!(3));
            assert_eq!(nl_frames[idx]["params"]["message"], json!(expected_cmd));
        }
        assert_eq!(nl_frames[3]["id"], json!(10));
        assert_eq!(nl_frames[3]["result"]["isError"], json!(false));
        assert_eq!(nl_frames[4]["method"], json!("notifications/resources/list_changed"));

        // 2. Content-Length framing with numeric progressToken
        let mut cl_state = McpServerState::new();
        let cl_body = batch_req(20, json!(42)).to_string();
        let cl_input = frame_content_length(&cl_body);
        let mut cl_out = Vec::new();
        serve(&mut Cursor::new(cl_input), &mut cl_out, &mut cl_state).expect("serve cl");
        let cl_frames = decode_content_length_frames(&cl_out);
        assert_eq!(cl_frames.len(), 5, "got: {cl_frames:?}");
        assert_eq!(cl_frames[0]["method"], json!("notifications/progress"));
        assert_eq!(cl_frames[0]["params"]["progressToken"], json!(42));
        assert_eq!(cl_frames[0]["params"]["progress"], json!(1));
        assert_eq!(cl_frames[1]["params"]["progress"], json!(2));
        assert_eq!(cl_frames[2]["params"]["progress"], json!(3));
        assert_eq!(cl_frames[3]["id"], json!(20));
        assert_eq!(cl_frames[4]["method"], json!("notifications/resources/list_changed"));

        // 3. Direct live sink callback fires mid-flight before dispatch_json_value returns
        let (tx, rx) = std::sync::mpsc::channel::<Value>();
        let mut sink_state = McpServerState::new();
        sink_state.set_notification_sink(Box::new(move |notif| {
            let _ = tx.send(notif);
        }));
        let reply = super::dispatch_json_value(batch_req(30, json!("live-tok")), &mut sink_state).expect("reply");
        assert_eq!(reply["id"], json!(30));
        let received: Vec<Value> = rx.try_iter().collect();
        assert_eq!(received.len(), 3);
        assert_eq!(received[0]["params"]["progressToken"], json!("live-tok"));
        assert_eq!(received[2]["params"]["progress"], json!(3));
        assert!(sink_state.active_progress_token().is_none(), "progress token must be restored after tools/call");
    }

    #[test]
    fn completions_complete_capability_and_dispatch() {
        let mut state = McpServerState::new();
        let init = super::dispatch_json_value(
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "test", "version": "1.0" } }
            }),
            &mut state,
        )
        .expect("init reply");
        assert!(init["result"]["capabilities"]["completions"].is_object());

        let resp = super::dispatch_json_value(
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "completions/complete",
                "params": {
                    "ref": { "type": "ref/prompt", "name": "anova_multiple_comparisons" },
                    "argument": { "name": "design", "value": "w" }
                }
            }),
            &mut state,
        )
        .expect("completions reply");
        assert_eq!(resp["result"]["completion"]["values"], json!(["welch"]));
        assert_eq!(resp["result"]["completion"]["total"], json!(1));
        assert_eq!(resp["result"]["completion"]["hasMore"], json!(false));
    }

    struct ChannelReader {
        rx: std::sync::mpsc::Receiver<Vec<u8>>,
        buf: std::collections::VecDeque<u8>,
        chunks_pulled: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl ChannelReader {
        fn new(rx: std::sync::mpsc::Receiver<Vec<u8>>, chunks_pulled: std::sync::Arc<std::sync::atomic::AtomicUsize>) -> Self {
            Self { rx, buf: std::collections::VecDeque::new(), chunks_pulled }
        }
    }

    impl std::io::Read for ChannelReader {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            while self.buf.is_empty() {
                match self.rx.recv() {
                    Ok(chunk) if !chunk.is_empty() => {
                        self.buf.extend(chunk);
                        self.chunks_pulled.fetch_add(1, std::sync::atomic::Ordering::Release);
                    }
                    Ok(_) => continue,
                    Err(_) => return Ok(0),
                }
            }
            let n = out.len().min(self.buf.len());
            if let Some(dst_slice) = out.get_mut(..n) {
                for dst in dst_slice {
                    *dst = self.buf.pop_front().unwrap_or(0);
                }
            }
            Ok(n)
        }
    }

    struct GateGuiHost {
        started: Option<std::sync::mpsc::Sender<()>>,
        release: std::sync::mpsc::Receiver<()>,
    }

    impl crate::tools::GuiSessionHost for GateGuiHost {
        fn call_gui(&mut self, _method: &str, _params: Value) -> Result<Value, curvebook_engine::EngineError> {
            if let Some(tx) = self.started.take() {
                let _ = tx.send(());
            }
            let _ = self.release.recv_timeout(std::time::Duration::from_secs(5));
            Ok(json!({ "ok": true }))
        }
    }

    fn wait_for_atomic_at_least(counter: &std::sync::atomic::AtomicUsize, target: usize, timeout: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        while std::time::Instant::now() < deadline {
            if counter.load(std::sync::atomic::Ordering::Acquire) >= target {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        counter.load(std::sync::atomic::Ordering::Acquire) >= target
    }

    #[test]
    fn serve_concurrent_bounds_frame_count_and_bytes_under_flood() {
        use std::io::BufReader;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::mpsc;
        use std::time::Duration;

        // 1. Frame-count bound: max_queued_frames = 4, generous byte limit.
        {
            let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>();
            let (started_tx, started_rx) = mpsc::channel::<()>();
            let (release_tx, release_rx) = mpsc::channel::<()>();
            let chunks_pulled = Arc::new(AtomicUsize::new(0));
            let chunks_for_sender = Arc::clone(&chunks_pulled);

            let mut state = McpServerState::with_gui_host(Box::new(GateGuiHost { started: Some(started_tx), release: release_rx }));
            let sender = std::thread::spawn(move || {
                let active_req = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "ui_inspect", "arguments": {} } });
                let _ = in_tx.send(format!("{active_req}\n").into_bytes());
                assert!(started_rx.recv_timeout(Duration::from_secs(5)).is_ok(), "active request did not start");

                // Flood 20 valid frames while request 1 is blocked.
                for id in 2..=21 {
                    let ping = json!({ "jsonrpc": "2.0", "id": id, "method": "ping" });
                    let _ = in_tx.send(format!("{ping}\n").into_bytes());
                }
                // Wait until the reader thread has pulled all 21 chunks (1 active + 20 flooded).
                assert!(wait_for_atomic_at_least(&chunks_for_sender, 21, Duration::from_secs(5)), "reader did not drain flooded chunks");
                // Send one more frame so we know the 21st chunk was fully parsed and enqueued/dropped.
                let _ = in_tx.send(format!("{}\n", json!({ "jsonrpc": "2.0", "id": 22, "method": "ping" })).into_bytes());
                assert!(wait_for_atomic_at_least(&chunks_for_sender, 22, Duration::from_secs(5)));
                std::thread::sleep(Duration::from_millis(10));

                let _ = release_tx.send(());
                drop(in_tx);
            });

            let mut output = Vec::new();
            let (serve_res, queue, reader_handle) = super::serve_concurrent_inner(
                BufReader::new(ChannelReader::new(in_rx, chunks_pulled)),
                &mut output,
                &mut state,
                super::MAX_REQUEST_BYTES,
                4,
                64 * 1024,
            )
            .expect("spawn reader");
            serve_res.expect("serve frame-cap flood");
            sender.join().expect("sender thread");
            reader_handle.join().expect("reader thread clean exit");

            let snap = queue.snapshot();
            assert!(snap.peak_frames <= 4, "peak queued frames {} exceeded cap 4", snap.peak_frames);
            assert_eq!(snap.peak_frames, 4, "expected queue to reach frame cap 4 under flood");
            assert!(snap.peak_bytes <= 64 * 1024, "peak queued bytes {} exceeded cap", snap.peak_bytes);
            assert_eq!(snap.queued_frames, 0, "queued_frames must be 0 after completion");
            assert_eq!(snap.queued_bytes, 0, "queued_bytes must be 0 after completion");
            assert!(snap.closed);

            let replies: Vec<Value> =
                String::from_utf8(output).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json reply")).collect();
            let busy_count = replies.iter().filter(|r| r["error"]["code"] == json!(super::ERR_SERVER_BUSY)).count();
            let ok_count = replies.iter().filter(|r| r.get("result").is_some()).count();
            assert!(busy_count >= 16, "expected >= 16 ERR_SERVER_BUSY replies, got {busy_count}");
            assert!(ok_count >= 1, "expected active request and queued pings to succeed, got {ok_count}");
            assert_eq!(replies.len(), 22, "every request id 1..=22 must receive either ok or server-busy");
        }

        // 2. Byte bound: max_queued_frames = 64, tight byte cap = 512 bytes.
        {
            let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>();
            let (started_tx, started_rx) = mpsc::channel::<()>();
            let (release_tx, release_rx) = mpsc::channel::<()>();
            let chunks_pulled = Arc::new(AtomicUsize::new(0));
            let chunks_for_sender = Arc::clone(&chunks_pulled);

            let mut state = McpServerState::with_gui_host(Box::new(GateGuiHost { started: Some(started_tx), release: release_rx }));
            let sender = std::thread::spawn(move || {
                let active_req = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "ui_inspect", "arguments": {} } });
                let _ = in_tx.send(format!("{active_req}\n").into_bytes());
                assert!(started_rx.recv_timeout(Duration::from_secs(5)).is_ok(), "active request did not start");

                let pad = "p".repeat(160);
                for id in 2..=11 {
                    let ping = json!({ "jsonrpc": "2.0", "id": id, "method": "ping", "params": { "pad": pad } });
                    let _ = in_tx.send(format!("{ping}\n").into_bytes());
                }
                assert!(wait_for_atomic_at_least(&chunks_for_sender, 11, Duration::from_secs(5)));
                std::thread::sleep(Duration::from_millis(10));

                let _ = release_tx.send(());
                drop(in_tx);
            });

            let mut output = Vec::new();
            let (serve_res, queue, reader_handle) = super::serve_concurrent_inner(
                BufReader::new(ChannelReader::new(in_rx, Arc::clone(&chunks_pulled))),
                &mut output,
                &mut state,
                super::MAX_REQUEST_BYTES,
                64,
                512,
            )
            .expect("spawn reader");
            serve_res.expect("serve byte-cap flood");
            sender.join().expect("sender thread");
            reader_handle.join().expect("reader thread clean exit");

            let snap = queue.snapshot();
            assert!(snap.peak_frames <= 64);
            assert!(snap.peak_bytes <= 512, "peak queued bytes {} exceeded cap 512", snap.peak_bytes);
            assert!(snap.peak_bytes > 0, "expected at least one payload buffered before hitting byte cap");
            assert_eq!(snap.queued_frames, 0);
            assert_eq!(snap.queued_bytes, 0);
            assert!(snap.closed);

            let replies: Vec<Value> =
                String::from_utf8(output).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json reply")).collect();
            let busy_count = replies.iter().filter(|r| r["error"]["code"] == json!(super::ERR_SERVER_BUSY)).count();
            assert!(busy_count >= 7, "expected >= 7 ERR_SERVER_BUSY replies under 512-byte cap, got {busy_count}");
            assert_eq!(replies.len(), 11);
            assert_eq!(chunks_pulled.load(Ordering::Acquire), 11);
        }
    }

    #[test]
    fn serve_concurrent_delivers_cancellation_when_data_queue_is_full() {
        use std::io::BufReader;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        struct CancelWaitHost {
            reg_slot: Arc<curvebook_platform::sync::Mutex<Option<crate::tools::CancellationRegistry>>>,
            started: Option<mpsc::Sender<()>>,
            observed: Arc<AtomicBool>,
        }

        impl crate::tools::GuiSessionHost for CancelWaitHost {
            fn call_gui(&mut self, _method: &str, _params: Value) -> Result<Value, curvebook_engine::EngineError> {
                if let Some(tx) = self.started.take() {
                    let _ = tx.send(());
                }
                let reg = self
                    .reg_slot
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .ok_or_else(|| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::InternalError, "missing reg"))?;
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline {
                    if reg.is_cancelled(&json!(42)) {
                        self.observed.store(true, Ordering::Release);
                        return Err(curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::Cancelled, "cancelled in flight"));
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Ok(json!({ "timed_out": true }))
            }
        }

        let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>();
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let reg_slot = Arc::new(curvebook_platform::sync::Mutex::named("test.mcp_reg_slot", None));
        let observed = Arc::new(AtomicBool::new(false));
        let chunks_pulled = Arc::new(AtomicUsize::new(0));
        let chunks_for_sender = Arc::clone(&chunks_pulled);

        let mut state = McpServerState::with_gui_host(Box::new(CancelWaitHost {
            reg_slot: Arc::clone(&reg_slot),
            started: Some(started_tx),
            observed: Arc::clone(&observed),
        }));
        if let Ok(mut guard) = reg_slot.lock() {
            *guard = Some(state.cancellation_registry());
        }

        let sender = std::thread::spawn(move || {
            let active = json!({ "jsonrpc": "2.0", "id": 42, "method": "tools/call", "params": { "name": "ui_inspect", "arguments": {} } });
            let _ = in_tx.send(format!("{active}\n").into_bytes());
            assert!(started_rx.recv_timeout(Duration::from_secs(5)).is_ok(), "active request did not start");

            // Completely fill and overflow max_queued_frames = 2 with 10 ping requests.
            for id in 100..=109 {
                let _ = in_tx.send(format!("{}\n", json!({ "jsonrpc": "2.0", "id": id, "method": "ping" })).into_bytes());
            }
            assert!(wait_for_atomic_at_least(&chunks_for_sender, 11, Duration::from_secs(5)));
            std::thread::sleep(Duration::from_millis(10));

            // Now send cancellation while the data queue is completely full.
            let cancel = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 42 } });
            let _ = in_tx.send(format!("{cancel}\n").into_bytes());
            assert!(wait_for_atomic_at_least(&chunks_for_sender, 12, Duration::from_secs(5)));
            drop(in_tx);
        });

        let mut output = Vec::new();
        let (serve_res, queue, reader_handle) = super::serve_concurrent_inner(
            BufReader::new(ChannelReader::new(in_rx, chunks_pulled)),
            &mut output,
            &mut state,
            super::MAX_REQUEST_BYTES,
            2,
            4096,
        )
        .expect("spawn reader");
        serve_res.expect("serve cancellation under full queue");
        sender.join().expect("sender thread");
        reader_handle.join().expect("reader thread clean exit");

        assert!(observed.load(Ordering::Acquire), "cancellation flag must be triggered promptly even while data queue is full");
        let snap = queue.snapshot();
        assert!(snap.peak_frames <= 2, "peak_frames {} exceeded 2", snap.peak_frames);
        assert_eq!(snap.queued_frames, 0);
        assert_eq!(snap.queued_bytes, 0);
        assert!(snap.closed);

        let replies: Vec<Value> = String::from_utf8(output).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json reply")).collect();
        let active_reply = replies.iter().find(|r| r["id"] == json!(42)).expect("reply for active request 42");
        assert_eq!(active_reply["result"]["isError"], json!(true));
        assert_eq!(active_reply["result"]["structuredContent"]["code"], json!("cancelled"));
        let busy_count = replies.iter().filter(|r| r["error"]["code"] == json!(super::ERR_SERVER_BUSY)).count();
        assert!(busy_count >= 8, "expected >= 8 ERR_SERVER_BUSY replies, got {busy_count}");
    }

    #[test]
    fn serve_concurrent_releases_capacity_and_exits_reader_on_dispatch_error_eof_and_broken_pipe() {
        use std::io::{self, BufReader, Write};
        use std::sync::Arc;
        use std::sync::atomic::AtomicUsize;
        use std::sync::mpsc;
        use std::time::Duration;

        // 1. Dispatch errors + clean EOF release all capacity and exit reader cleanly.
        {
            let script = concat!(
                "{not valid json}\n",
                "{\"jsonrpc\":\"1.0\",\"id\":1,\"method\":\"ping\"}\n",
                "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"unknown_method\"}\n",
                "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"missing_tool\"}}\n",
                "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"ping\"}\n",
            );
            let mut output = Vec::new();
            let mut state = McpServerState::new();
            let (serve_res, queue, reader_handle) =
                super::serve_concurrent_inner(Cursor::new(script.as_bytes().to_vec()), &mut output, &mut state, super::MAX_REQUEST_BYTES, 8, 4096)
                    .expect("spawn reader");
            serve_res.expect("dispatch errors + EOF must return Ok");
            reader_handle.join().expect("reader thread clean exit on EOF");

            let snap = queue.snapshot();
            assert_eq!(snap.queued_frames, 0);
            assert_eq!(snap.queued_bytes, 0);
            assert_eq!(snap.overload_errors, 0);
            assert!(snap.closed);

            let replies: Vec<Value> = String::from_utf8(output).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json")).collect();
            assert_eq!(replies.len(), 5);
            assert_eq!(replies[0]["error"]["code"], json!(ERR_PARSE_ERROR));
            assert_eq!(replies[1]["error"]["code"], json!(ERR_INVALID_REQUEST));
            assert_eq!(replies[2]["error"]["code"], json!(ERR_METHOD_NOT_FOUND));
            assert_eq!(replies[3]["error"]["code"], json!(ERR_INVALID_PARAMS));
            assert_eq!(replies[4]["id"], json!(4));
            assert_eq!(replies[4]["result"], json!({}));
        }

        // 2. Failing Write (BrokenPipe) immediately clears buffered frames/bytes via RAII guard and exits reader cleanly.
        {
            struct BrokenPipeWriter;
            impl Write for BrokenPipeWriter {
                fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                    Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
                }
                fn flush(&mut self) -> io::Result<()> {
                    Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
                }
            }

            let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>();
            let (started_tx, started_rx) = mpsc::channel::<()>();
            let (release_tx, release_rx) = mpsc::channel::<()>();
            let chunks_pulled = Arc::new(AtomicUsize::new(0));
            let chunks_for_sender = Arc::clone(&chunks_pulled);

            let mut state = McpServerState::with_gui_host(Box::new(GateGuiHost { started: Some(started_tx), release: release_rx }));
            let sender = std::thread::spawn(move || {
                let active = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "ui_inspect", "arguments": {} } });
                let _ = in_tx.send(format!("{active}\n").into_bytes());
                assert!(started_rx.recv_timeout(Duration::from_secs(5)).is_ok(), "active request did not start");

                // Buffer 4 frames + 2 overload frames while request 1 is active.
                for id in 2..=7 {
                    let _ = in_tx.send(format!("{}\n", json!({ "jsonrpc": "2.0", "id": id, "method": "ping" })).into_bytes());
                }
                assert!(wait_for_atomic_at_least(&chunks_for_sender, 7, Duration::from_secs(5)));
                std::thread::sleep(Duration::from_millis(10));

                // Release request 1 so consumer tries to write its reply and hits BrokenPipe.
                let _ = release_tx.send(());
                // Keep channel open briefly then send one trailing frame so reader observes `closed == true` and exits.
                std::thread::sleep(Duration::from_millis(30));
                let _ = in_tx.send(format!("{}\n", json!({ "jsonrpc": "2.0", "id": 99, "method": "ping" })).into_bytes());
                drop(in_tx);
            });

            let mut writer = BrokenPipeWriter;
            let (serve_res, queue, reader_handle) = super::serve_concurrent_inner(
                BufReader::new(ChannelReader::new(in_rx, chunks_pulled)),
                &mut writer,
                &mut state,
                super::MAX_REQUEST_BYTES,
                4,
                4096,
            )
            .expect("spawn reader");

            let err = serve_res.expect_err("BrokenPipe writer must propagate io::Error");
            assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);

            // Immediately on return from serve_concurrent_inner, RAII guard must have cleared all buffered state.
            let snap = queue.snapshot();
            assert!(snap.closed, "queue must be marked closed on writer failure");
            assert_eq!(snap.queued_frames, 0, "queued_frames must be cleared on writer failure");
            assert_eq!(snap.queued_bytes, 0, "queued_bytes must be cleared on writer failure");
            assert_eq!(snap.overload_errors, 0, "overload_errors must be cleared on writer failure");

            sender.join().expect("sender thread");
            reader_handle.join().expect("reader thread must exit cleanly after BrokenPipe");
        }
    }

    #[test]
    fn dispatch_batch_with_max_response_bytes_rejects_oversized_batch_and_stops_early() {
        let mut state = McpServerState::new();
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        });
        let _ = super::dispatch_json_value(init_req, &mut state);

        // Two ping replies plus a mutating sheet creation that must NOT run once budget is exceeded.
        let batch = vec![
            json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "command_run",
                    "arguments": {
                        "command_id": "sheet.createData",
                        "params": { "sheet_id": "should_not_exist", "title": "Late", "kind": "xy" }
                    }
                }
            }),
        ];
        // One ping reply is ~36 bytes (`{"jsonrpc":"2.0","id":1,"result":{}}`), so 60 bytes fits
        // the first reply but rejects the second before reaching item 3.
        let reply = super::dispatch_batch_with_max_response_bytes(&batch, &mut state, 60).expect("error reply");
        assert!(reply.is_object(), "oversized batch must collapse to a single JSON-RPC error object: {reply}");
        assert_eq!(reply["id"], Value::Null);
        assert_eq!(reply["error"]["code"], json!(super::ERR_INTERNAL_ERROR));
        assert!(
            reply["error"]["message"].as_str().is_some_and(|m| m.contains("batch response exceeds maximum 60 bytes")),
            "unexpected error message: {reply}"
        );
        assert!(
            state.session().document().data_sheet(&curvebook_doc::SheetId::new("should_not_exist")).is_none(),
            "remaining batch items after budget overflow must not be dispatched"
        );
    }

    #[test]
    fn write_json_value_and_write_response_reject_oversized_payload_preserving_id() {
        let big_payload = "x".repeat(512);
        let oversized_obj = json!({
            "jsonrpc": "2.0",
            "id": "req-42",
            "result": { "blob": big_payload }
        });
        let mut out = Vec::new();
        super::write_json_value_with_limit(&mut out, &oversized_obj, FramingMode::Newline, 128).expect("write fallback");
        let parsed: Value = serde_json::from_slice(&out).expect("valid fallback json");
        assert_eq!(parsed["id"], json!("req-42"));
        assert_eq!(parsed["error"]["code"], json!(super::ERR_INTERNAL_ERROR));
        assert!(parsed["error"]["message"].as_str().is_some_and(|m| m.contains("response payload exceeds maximum 128 bytes")));

        // Array payload (no top-level `id`) falls back to `id: null`.
        let oversized_arr = json!([oversized_obj]);
        let mut out_arr = Vec::new();
        super::write_json_value_with_limit(&mut out_arr, &oversized_arr, FramingMode::ContentLength, 128).expect("write array fallback");
        let frames = decode_content_length_frames(&out_arr);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0]["id"], Value::Null);
        assert_eq!(frames[0]["error"]["code"], json!(super::ERR_INTERNAL_ERROR));

        // `write_response_with_limit` also enforces the ceiling and preserves numeric id.
        let resp = super::JsonRpcResponse::ok(json!(7), json!({ "blob": "y".repeat(512) }));
        let mut out_resp = Vec::new();
        super::write_response_with_limit(&mut out_resp, &resp, FramingMode::Newline, 128).expect("write response fallback");
        let parsed_resp: Value = serde_json::from_slice(&out_resp).expect("valid fallback response");
        assert_eq!(parsed_resp["id"], json!(7));
        assert_eq!(parsed_resp["error"]["code"], json!(super::ERR_INTERNAL_ERROR));
        assert!(parsed_resp["error"]["message"].as_str().is_some_and(|m| m.contains("response payload exceeds maximum 128 bytes")));

        // Oversized string `id` that would push the fallback error envelope over `max_response_bytes`
        // must collapse to `id: null` so the emitted frame stays within the limit.
        let huge_id_resp = super::JsonRpcResponse::ok(json!("z".repeat(96)), json!({ "blob": "y".repeat(512) }));
        let mut out_huge_id = Vec::new();
        super::write_response_with_limit(&mut out_huge_id, &huge_id_resp, FramingMode::Newline, 128).expect("write null-id fallback");
        let trimmed = out_huge_id.strip_suffix(b"\n").unwrap_or(&out_huge_id);
        assert!(trimmed.len() <= 128, "fallback frame with oversized id must fit within 128 bytes (got {})", trimmed.len());
        let parsed_huge: Value = serde_json::from_slice(trimmed).expect("valid null-id fallback response");
        assert_eq!(parsed_huge["id"], Value::Null);
        assert_eq!(parsed_huge["error"]["code"], json!(super::ERR_INTERNAL_ERROR));
    }
}

//! Local JSON-lines control channel and publication clipboard/print payload builders
//! (`docs/control-protocol.md`, `docs/architecture.md`).

mod dispatch;
mod export_clipboard;
pub mod host_routing;
mod params;
mod transport;
pub(crate) mod ui_commands;

#[cfg(test)]
mod parity_guard_tests;
#[cfg(test)]
mod tests;

use curvebook_engine::EngineError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use curvebook_platform::{CONTROL_AUTH_TOKEN_BYTES, ControlAuth, MAX_CONTROL_TOKEN_BYTES};

pub use crate::os_integration::ClipboardBundle;
pub use crate::os_integration::{
    OsAdapterAvailability, OsAdapterStatus, build_cf_html_payload, discover_os_printers, open_os_print_preview_dialog,
    open_os_print_preview_dialog_titled, open_os_system_print_dialog_titled, read_os_clipboard_pdf_bytes, read_os_clipboard_text, read_os_pasteboard,
    submit_os_print_job, submit_os_print_pdf_bytes, write_os_clipboard_bundle, write_os_pasteboard,
};
pub(crate) use dispatch::dispatch_ui_command_as_ui;
pub use dispatch::{MAX_CONTROL_BATCH_STEPS, dispatch_gui_action, dispatch_ui_command};
pub use export_clipboard::{PrintJobSpec, PrintSpoolOutput};
pub(crate) use params::{
    bad_input_pointer_err, first_non_null_key, has_non_null_key, opt_bool_param, opt_finite_f64_param, opt_non_empty_str_param, opt_str_param,
    parse_bounded_u32, reject_unknown_keys, reject_unknown_keys_in_object, require_params_object_or_null,
};
pub use transport::{
    CONTROL_AUTH_FAILURE_DELAY, CONTROL_CLIENT_IDLE_TIMEOUT, CONTROL_HTTP_FORBIDDEN_RESPONSE, CONTROL_LINE_READ_DEADLINE, CONTROL_PRE_AUTH_LIFETIME,
    CONTROL_REQUEST_QUEUE_CAPACITY, ControlAdmissionError, ControlClientPool, ControlClientSlotGuard, ControlLineReadStatus, LoopbackListener,
    LoopbackStream, MAX_AUTHENTICATED_CONTROL_CLIENTS, MAX_CONTROL_LINE_BYTES, MAX_LIVE_PRE_AUTH_CONTROL_THREADS, MAX_PRE_AUTH_CONTROL_CLIENTS,
    MAX_PRE_AUTH_CONTROL_LINE_BYTES, MAX_PRE_AUTH_EMPTY_LINES, MAX_PRE_AUTH_FAILURES, bind_control_tcp_listener, build_control_stream_evict_hook,
    drain_oversized_control_reader_briefly, handle_control_line, handle_control_line_with_action, is_http_request_line, parse_control_port,
    parse_control_request, read_bounded_control_line_with_deadlines, read_bounded_control_line_with_eviction,
    read_bounded_control_line_with_shutdown, recv_control_reply_bounded, run_control_tcp_server, serve_control_listener,
    serve_control_listener_with_hook, serve_control_stream, serve_control_stream_with_quit, serve_control_stream_with_quit_and_hook,
    serve_control_stream_with_quit_and_token, validate_loopback_addr,
};
pub(crate) use ui_commands::open_graph_inspector_direct;

#[cfg(test)]
use dispatch::{dispatch_request, dispatch_request_with_hook};
#[cfg(test)]
use transport::{serialize_response, serve_control_listener_with_handler, serve_control_stream_with_handler};
#[cfg(test)]
use ui_commands::dispatch_ui_edit_params_open;

/// Control-loop continuation directive returned alongside a serialized response line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlLoopAction {
    Continue,
    Quit,
}

/// JSON-lines control request message received from automation or MCP clients.
///
/// Accepts both `{"id": "1", "method": "...", "params": {...}}` and
/// `{"id": 1, "op": "...", ...}` wire encodings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlRequest {
    #[serde(default)]
    pub id: Value,
    #[serde(alias = "op", default)]
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// Recorded execution summary for a single engine command invoked by a control request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlRecordedStep {
    pub command_id: String,
    pub params: Value,
    pub mutated: bool,
}

/// Snapshot of recorded command steps and pre-request session state passed to post-request
/// persistence hooks (e.g. WAL journaling and snapshot checkpoints).
#[derive(Debug, Clone)]
pub struct ControlPostRequestContext<'a> {
    pub method: &'a str,
    pub steps: &'a [ControlRecordedStep],
    pub prev_undo_depth: usize,
    pub prev_redo_depth: usize,
    pub prev_dirty: bool,
    pub prev_mutation_seq: u64,
    pub rolled_back: bool,
    pub request_ok: bool,
}

/// JSON-lines control response emitted by [`handle_control_line`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlResponse {
    pub id: Value,
    pub ok: bool,
    pub result: Value,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error_detail: Option<Value>,
}

impl ControlResponse {
    pub(super) fn ok(id: Value, result: Value) -> Self {
        Self { id, ok: true, result, error: None, error_detail: None }
    }

    pub(super) fn err(id: Value, message: impl Into<String>) -> Self {
        Self { id, ok: false, result: Value::Null, error: Some(message.into()), error_detail: None }
    }

    pub(super) fn err_with_detail(id: Value, error: ControlCallError) -> Self {
        Self { id, ok: false, result: Value::Null, error: Some(error.message), error_detail: error.detail }
    }
}

#[derive(Debug)]
pub(super) struct ControlCallError {
    pub(super) message: String,
    pub(super) detail: Option<Value>,
}

impl From<String> for ControlCallError {
    fn from(message: String) -> Self {
        Self { message, detail: None }
    }
}

impl From<&'static str> for ControlCallError {
    fn from(message: &'static str) -> Self {
        Self { message: message.to_owned(), detail: None }
    }
}

impl From<EngineError> for ControlCallError {
    fn from(err: EngineError) -> Self {
        Self { message: err.to_string(), detail: Some(engine_error_detail(&err)) }
    }
}

impl From<crate::UiError> for ControlCallError {
    fn from(err: crate::UiError) -> Self {
        match err {
            crate::UiError::Engine(engine_err) => Self::from(engine_err),
            other => Self { message: other.to_string(), detail: None },
        }
    }
}

pub(super) fn engine_error_detail(err: &EngineError) -> Value {
    serde_json::to_value(err).unwrap_or_else(|_| {
        json!({
            "code": err.code.as_str(),
            "category": err.category,
            "message": err.message(),
            "retryable": err.retryable,
            "remediation": err.remediation,
            "details": err.details,
        })
    })
}

pub(super) fn map_ui_err<E: Into<ControlCallError>>(res: Result<Value, E>) -> Result<Value, ControlCallError> {
    res.map_err(Into::into)
}

//! Control-IO authentication handshake, request parsing, panic guarding, and response serialization.

use std::panic::{AssertUnwindSafe, catch_unwind};

use curvebook_doc::ErrorCode;
use curvebook_engine::EngineError;
use curvebook_platform::{ControlAuth, PendingControlChallenge};
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::control_io::dispatch::dispatch_request;
use crate::control_io::host_routing;
use crate::control_io::{ControlLoopAction, ControlRequest, ControlResponse};

use super::limits::MAX_CONTROL_LINE_BYTES;

#[derive(Debug, Default)]
pub(super) struct ControlConnAuthState {
    pub(super) authenticated: bool,
    pub(super) pending_challenge: Option<PendingControlChallenge>,
}

pub(super) struct AuthenticatedLineOutcome {
    pub(super) response_json: String,
    pub(super) action: ControlLoopAction,
}

fn guard_control_line(line: &str, f: impl FnOnce() -> (String, ControlLoopAction)) -> (String, ControlLoopAction) {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(output) => output,
        Err(payload) => (serialize_response(&panic_control_response(extract_best_effort_request_id(line), &*payload)), ControlLoopAction::Continue),
    }
}

pub(super) enum PreAuthFrameVerdict {
    Unauthorized(String),
    ChallengeIssued(String),
    AuthHandshakeOk(String),
    InlineTokenCommandOk,
}

fn extract_param_str<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get("params").and_then(Value::as_object).and_then(|params| params.get(key)).and_then(Value::as_str)
}

pub(super) fn evaluate_pre_auth_line(
    trimmed: &str,
    auth: &ControlAuth,
    pending_challenge: &mut Option<PendingControlChallenge>,
) -> PreAuthFrameVerdict {
    let Ok(raw) = serde_json::from_str::<Value>(trimmed) else {
        *pending_challenge = None;
        return PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(
            Value::String(String::new()),
            "authentication required",
        )));
    };
    let Some(obj) = raw.as_object() else {
        *pending_challenge = None;
        return PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(
            Value::String(String::new()),
            "authentication required",
        )));
    };
    let id = obj.get("id").cloned().unwrap_or_else(|| Value::String(String::new()));
    let raw_method = obj.get("method").or_else(|| obj.get("op")).and_then(Value::as_str).map(str::trim);
    if raw_method == Some("auth_challenge") {
        let Some(client_nonce) = extract_param_str(obj, "client_nonce") else {
            *pending_challenge = None;
            return PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(
                id,
                "invalid or missing auth_challenge client_nonce",
            )));
        };
        return match auth.begin_server_challenge(client_nonce) {
            Ok(Some((pending, server_nonce, server_proof))) => {
                *pending_challenge = Some(pending);
                PreAuthFrameVerdict::ChallengeIssued(serialize_response(&ControlResponse::ok(
                    id,
                    json!({ "server_nonce": server_nonce, "server_proof": server_proof }),
                )))
            }
            Ok(None) => {
                *pending_challenge = None;
                PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(
                    id,
                    "invalid or missing auth_challenge client_nonce",
                )))
            }
            Err(_) => {
                *pending_challenge = None;
                PreAuthFrameVerdict::Unauthorized(serialize_response(&ControlResponse::err(id, "control authentication entropy unavailable")))
            }
        };
    }
    if raw_method == Some("auth_response") {
        // Consume the single-use challenge before verifying so it is cleared on both success and failure.
        let Some(pending) = pending_challenge.take() else {
            return PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(
                id,
                "missing or already-used auth_challenge",
            )));
        };
        let valid = extract_param_str(obj, "client_proof").is_some_and(|proof| auth.verify_challenge_response(pending, proof));
        if valid {
            return PreAuthFrameVerdict::AuthHandshakeOk(serialize_response(&ControlResponse::ok(id, json!({ "authenticated": true }))));
        }
        return PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(
            id,
            "invalid or missing auth_response client_proof",
        )));
    }
    *pending_challenge = None;
    if raw_method == Some("auth") {
        let valid = extract_auth_handshake_token(obj).is_some_and(|tok| auth.verify(tok));
        if valid {
            return PreAuthFrameVerdict::AuthHandshakeOk(serialize_response(&ControlResponse::ok(id, json!({ "authenticated": true }))));
        }
        return PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(
            id,
            "invalid or missing control authentication token",
        )));
    }
    if let Err(reason) = authorize_request_envelope(obj, auth, false) {
        return PreAuthFrameVerdict::Unauthorized(serialize_response(&unauthorized_control_response(id, reason)));
    }
    PreAuthFrameVerdict::InlineTokenCommandOk
}

pub(super) fn handle_authenticated_control_line<F>(
    app: &mut UiApp,
    line: &str,
    auth: &ControlAuth,
    auth_state: &mut ControlConnAuthState,
    handler: &mut F,
) -> (String, ControlLoopAction)
where
    F: FnMut(&mut UiApp, ControlRequest) -> (ControlResponse, ControlLoopAction),
{
    let outcome = handle_authenticated_control_line_outcome(app, line, auth, auth_state, handler);
    (outcome.response_json, outcome.action)
}

pub(super) fn handle_authenticated_control_line_outcome<F>(
    app: &mut UiApp,
    line: &str,
    auth: &ControlAuth,
    auth_state: &mut ControlConnAuthState,
    handler: &mut F,
) -> AuthenticatedLineOutcome
where
    F: FnMut(&mut UiApp, ControlRequest) -> (ControlResponse, ControlLoopAction),
{
    match catch_unwind(AssertUnwindSafe(|| process_authenticated_line(app, line, auth, auth_state, handler))) {
        Ok(outcome) => outcome,
        Err(payload) => AuthenticatedLineOutcome {
            response_json: serialize_response(&panic_control_response(extract_best_effort_request_id(line), &*payload)),
            action: ControlLoopAction::Continue,
        },
    }
}

fn process_authenticated_line<F>(
    app: &mut UiApp,
    line: &str,
    auth: &ControlAuth,
    auth_state: &mut ControlConnAuthState,
    handler: &mut F,
) -> AuthenticatedLineOutcome
where
    F: FnMut(&mut UiApp, ControlRequest) -> (ControlResponse, ControlLoopAction),
{
    let raw: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(err) => {
            auth_state.pending_challenge = None;
            let resp = if auth_state.authenticated {
                ControlResponse::err(Value::String(String::new()), format!("invalid control JSON: {err}"))
            } else {
                unauthorized_control_response(Value::String(String::new()), "authentication required")
            };
            return AuthenticatedLineOutcome { response_json: serialize_response(&resp), action: ControlLoopAction::Continue };
        }
    };
    let Some(obj) = raw.as_object() else {
        auth_state.pending_challenge = None;
        let resp = if auth_state.authenticated {
            ControlResponse::err(Value::String(String::new()), "control request must be a JSON object")
        } else {
            unauthorized_control_response(Value::String(String::new()), "authentication required")
        };
        return AuthenticatedLineOutcome { response_json: serialize_response(&resp), action: ControlLoopAction::Continue };
    };

    let id = obj.get("id").cloned().unwrap_or_else(|| Value::String(String::new()));
    let raw_method = obj.get("method").or_else(|| obj.get("op")).and_then(Value::as_str).map(str::trim);

    if raw_method == Some("auth_challenge") {
        let Some(client_nonce) = extract_param_str(obj, "client_nonce") else {
            auth_state.pending_challenge = None;
            return AuthenticatedLineOutcome {
                response_json: serialize_response(&unauthorized_control_response(id, "invalid or missing auth_challenge client_nonce")),
                action: ControlLoopAction::Continue,
            };
        };
        let resp = match auth.begin_server_challenge(client_nonce) {
            Ok(Some((pending, server_nonce, server_proof))) => {
                auth_state.pending_challenge = Some(pending);
                ControlResponse::ok(id, json!({ "server_nonce": server_nonce, "server_proof": server_proof }))
            }
            Ok(None) => {
                auth_state.pending_challenge = None;
                unauthorized_control_response(id, "invalid or missing auth_challenge client_nonce")
            }
            Err(_) => {
                auth_state.pending_challenge = None;
                ControlResponse::err(id, "control authentication entropy unavailable")
            }
        };
        return AuthenticatedLineOutcome { response_json: serialize_response(&resp), action: ControlLoopAction::Continue };
    }

    if raw_method == Some("auth_response") {
        let Some(pending) = auth_state.pending_challenge.take() else {
            auth_state.authenticated = false;
            return AuthenticatedLineOutcome {
                response_json: serialize_response(&unauthorized_control_response(id, "missing or already-used auth_challenge")),
                action: ControlLoopAction::Continue,
            };
        };
        let valid = extract_param_str(obj, "client_proof").is_some_and(|proof| auth.verify_challenge_response(pending, proof));
        auth_state.authenticated = valid;
        let resp = if valid {
            ControlResponse::ok(id, json!({ "authenticated": true }))
        } else {
            unauthorized_control_response(id, "invalid or missing auth_response client_proof")
        };
        return AuthenticatedLineOutcome { response_json: serialize_response(&resp), action: ControlLoopAction::Continue };
    }

    auth_state.pending_challenge = None;

    if raw_method == Some("auth") {
        let valid = extract_auth_handshake_token(obj).is_some_and(|tok| auth.verify(tok));
        auth_state.authenticated = valid;
        let resp = if valid {
            ControlResponse::ok(id, json!({ "authenticated": true }))
        } else {
            unauthorized_control_response(id, "invalid or missing control authentication token")
        };
        return AuthenticatedLineOutcome { response_json: serialize_response(&resp), action: ControlLoopAction::Continue };
    }

    if let Err(reason) = authorize_request_envelope(obj, auth, auth_state.authenticated) {
        return AuthenticatedLineOutcome {
            response_json: serialize_response(&unauthorized_control_response(id, reason)),
            action: ControlLoopAction::Continue,
        };
    }

    let Some(method) = raw_method.filter(|s| !s.is_empty()) else {
        let resp = ControlResponse::err(id, "missing non-empty 'method' or 'op' field");
        return AuthenticatedLineOutcome { response_json: serialize_response(&resp), action: ControlLoopAction::Continue };
    };

    let params = host_routing::normalize_control_request_params(method, obj);
    let req = ControlRequest { id, method: method.to_owned(), params };
    let (response, action) = handler(app, req);
    AuthenticatedLineOutcome { response_json: serialize_response(&response), action }
}

fn extract_auth_handshake_token(obj: &Map<String, Value>) -> Option<&str> {
    let top = obj.get("token");
    let nested = obj.get("params").and_then(Value::as_object).and_then(|params| params.get("token"));
    match (top, nested) {
        (Some(a), Some(b)) => {
            let sa = a.as_str()?;
            let sb = b.as_str()?;
            if sa == sb { Some(sa) } else { None }
        }
        (Some(val), None) | (None, Some(val)) => val.as_str(),
        (None, None) => None,
    }
}

fn authorize_request_envelope(obj: &Map<String, Value>, auth: &ControlAuth, connection_authenticated: bool) -> Result<(), &'static str> {
    if let Some(token_val) = obj.get("token") {
        let matched = token_val.as_str().is_some_and(|candidate| auth.verify(candidate));
        if matched {
            return Ok(());
        }
        return Err("invalid control authentication token");
    }
    if connection_authenticated {
        return Ok(());
    }
    Err("authentication required")
}

fn unauthorized_control_response(id: Value, detail: &str) -> ControlResponse {
    let message = format!("unauthorized: {detail}");
    ControlResponse {
        id,
        ok: false,
        result: Value::Null,
        error: Some(message.clone()),
        error_detail: Some(json!({
            "code": "unauthorized",
            "category": "policy",
            "message": message,
            "retryable": false,
            "remediation": "Authenticate with `{\"method\":\"auth\",\"params\":{\"token\":\"<token>\"}}` or include top-level `\"token\"`.",
        })),
    }
}

fn extract_panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(msg) = payload.downcast_ref::<&str>() {
        if msg.trim().is_empty() { String::from("empty panic payload") } else { (*msg).to_owned() }
    } else if let Some(msg) = payload.downcast_ref::<String>() {
        if msg.trim().is_empty() { String::from("empty panic payload") } else { msg.clone() }
    } else {
        String::from("unknown panic payload")
    }
}

fn panic_control_response(id: Value, payload: &(dyn std::any::Any + Send)) -> ControlResponse {
    let panic_msg = extract_panic_message(payload);
    let err = EngineError::with_code(ErrorCode::InternalPanic, format!("internal control panic: {panic_msg}"))
        .with_remediation("Inspect application state before retrying the control command.");
    ControlResponse::err_with_detail(id, err.into())
}

fn extract_best_effort_request_id(line: &str) -> Value {
    serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|val| val.as_object().and_then(|obj| obj.get("id")).cloned())
        .unwrap_or_else(|| Value::String(String::new()))
}

/// Handle a single in-process JSON-lines request against `app` and return serialized JSON response text.
///
/// Always emits a structured JSON [`ControlResponse`] even on parse, validation, or handler-panic failures.
#[must_use]
pub fn handle_control_line(app: &mut UiApp, line: &str) -> String {
    handle_control_line_with_action(app, line).0
}

/// Handle a single in-process JSON-lines request against `app` and return `(response_json, loop_action)`.
#[must_use]
pub fn handle_control_line_with_action(app: &mut UiApp, line: &str) -> (String, ControlLoopAction) {
    guard_control_line(line, || match parse_control_request(line) {
        Ok(req) => {
            let (response, action) = dispatch_request(app, req);
            (serialize_response(&response), action)
        }
        Err((id, message)) => (serialize_response(&ControlResponse::err(id, message)), ControlLoopAction::Continue),
    })
}

/// Parse a raw JSON-lines control request into a normalized [`ControlRequest`].
///
/// # Errors
/// Returns `(request_id, error_message)` if `line` is not valid JSON, not a JSON object,
/// or lacks a non-empty `method`/`op` field.
pub fn parse_control_request(line: &str) -> Result<ControlRequest, (Value, String)> {
    let raw: Value = serde_json::from_str(line).map_err(|err| (Value::String(String::new()), format!("invalid control JSON: {err}")))?;
    let Some(obj) = raw.as_object() else {
        return Err((Value::String(String::new()), String::from("control request must be a JSON object")));
    };
    let id = obj.get("id").cloned().unwrap_or_else(|| Value::String(String::new()));
    let Some(method) = obj.get("method").or_else(|| obj.get("op")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
        return Err((id, String::from("missing non-empty 'method' or 'op' field")));
    };

    let params = host_routing::normalize_control_request_params(method, obj);
    Ok(ControlRequest { id, method: method.to_owned(), params })
}

pub(in crate::control_io) fn serialize_response(resp: &ControlResponse) -> String {
    const FALLBACK: &str = "{\"id\":\"\",\"ok\":false,\"result\":null,\"error\":\"serialization failure\"}";
    let max_json_bytes = MAX_CONTROL_LINE_BYTES.saturating_sub(1);
    let Ok(encoded) = serde_json::to_string(resp) else {
        return String::from(FALLBACK);
    };
    if encoded.len() <= max_json_bytes {
        return encoded;
    }

    let bounded_id = match serde_json::to_string(&resp.id) {
        Ok(id_json) if id_json.len() <= 1024 => resp.id.clone(),
        _ => Value::String(String::new()),
    };
    let overflow = ControlResponse::err(
        bounded_id,
        format!("control response ({} bytes) exceeds maximum control line size of {MAX_CONTROL_LINE_BYTES} bytes", encoded.len()),
    );
    match serde_json::to_string(&overflow) {
        Ok(text) if text.len() <= max_json_bytes => text,
        _ => String::from(FALLBACK),
    }
}

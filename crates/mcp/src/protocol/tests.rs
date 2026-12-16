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
        let req = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": version } });
        let resp = super::dispatch_json_value(req, &mut state).expect("initialize response");
        let result = &resp["result"];
        assert_eq!(result["protocolVersion"], json!(version));
        assert_eq!(result["serverInfo"]["name"], json!(super::SERVER_NAME));
        assert_eq!(result["serverInfo"]["title"], json!("CurveBook"));
        assert_eq!(result["serverInfo"]["websiteUrl"], json!("https://curvebook.org"));
        assert!(result["serverInfo"]["description"].as_str().is_some_and(|s| !s.is_empty()));
        assert_eq!(result["instructions"], json!(super::SERVER_INSTRUCTIONS));
    }

    // Verify `SERVER_INSTRUCTIONS` carries GUI inspection vs. screenshot guidance with live tool names.
    for token in ["`gui`", "`ui_inspect`", "AccessKit", "`doc_inspect`", "`ui_screenshot`", "`target`"] {
        assert!(super::SERVER_INSTRUCTIONS.contains(token), "SERVER_INSTRUCTIONS missing {token}");
    }
    assert!(crate::GUI_TOOL_NAMES.contains(&"ui_inspect") && crate::GUI_TOOL_NAMES.contains(&"ui_screenshot"));
    assert!(crate::list_tools().iter().any(|tool| tool.name == "doc_inspect"));

    // Unsupported or omitted protocolVersion falls back to the latest legacy initialize revision.
    for params in [json!({ "protocolVersion": "1999-01-01" }), json!({})] {
        let mut state = McpServerState::new();
        let req = json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": params });
        let resp = super::dispatch_json_value(req, &mut state).expect("fallback initialize response");
        let result = &resp["result"];
        assert_eq!(result["protocolVersion"], json!(super::LEGACY_INITIALIZE_PROTOCOL_VERSION));
        assert_eq!(result["protocolVersion"], json!("2025-11-25"));
    }
}

#[test]
fn initialize_advertises_offline_icons_resources_list_changed_and_logging_capability() {
    let mut state = McpServerState::new();
    let req = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-11-25" } });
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
    let decoded = curvebook_platform::base64::decode_allowing_empty(b64).expect("valid base64 icon payload");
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
        let resp = super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "logging/setLevel", "params": bad_params }), &mut state)
            .expect("error response");
        assert_eq!(resp["error"]["code"], json!(ERR_INVALID_PARAMS));
    }

    // All 8 RFC 5424 levels accepted.
    for lvl in ["debug", "info", "notice", "warning", "error", "critical", "alert", "emergency"] {
        let resp =
            super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 2, "method": "logging/setLevel", "params": { "level": lvl } }), &mut state)
                .expect("setLevel ok");
        assert_eq!(resp["result"], json!({}));
        assert_eq!(state.log_level().map(McpLogLevel::as_str), Some(lvl));
    }

    // Set threshold to warning: info suppressed, warning and error emitted.
    let _ =
        super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 3, "method": "logging/setLevel", "params": { "level": "warning" } }), &mut state);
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

        let replies: Vec<Value> = String::from_utf8(output).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json reply")).collect();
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

        let replies: Vec<Value> = String::from_utf8(output).expect("utf8").lines().map(|l| serde_json::from_str(l).expect("json reply")).collect();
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

    // CB-1125: with room for the per-id errors, an overflowing batch still answers every id. The
    // mutating element before the overflow keeps its reply, the overflowing element (which ran) gets
    // a ResourceLimit error marked executed, and later elements are not run and say so.
    let create = |id: u64, sheet_id: &str| {
        json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": "command_run", "arguments": {
                "command_id": "sheet.createData", "params": { "sheet_id": sheet_id, "title": sheet_id, "kind": "xy" }
            } }
        })
    };
    let batch = vec![
        create(10, "before_overflow"),
        json!({ "jsonrpc": "2.0", "id": 11, "method": "tools/list" }),
        create(12, "after_overflow"),
        json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": {} }),
    ];
    let reply = super::dispatch_batch_with_max_response_bytes(&batch, &mut state, 8 * 1024).expect("batch reply");
    let replies = reply.as_array().unwrap_or_else(|| panic!("overflowing batch must still reply with an array: {reply}"));
    assert!(serde_json::to_vec(&reply).expect("encode").len() <= 8 * 1024);
    let ids: Vec<&Value> = replies.iter().map(|r| &r["id"]).collect();
    assert_eq!(ids, [&json!(10), &json!(11), &json!(12)], "every request id must be answered once: {reply}");
    assert_eq!(replies[0]["result"]["isError"], json!(false), "pre-overflow mutating reply must be kept: {reply}");
    assert_eq!(replies[1]["error"]["data"]["code"], json!("resource_limit"));
    assert_eq!(replies[1]["error"]["data"]["details"]["executed"], json!(true));
    assert_eq!(replies[2]["error"]["data"]["code"], json!("resource_limit"));
    assert_eq!(replies[2]["error"]["data"]["details"]["executed"], json!(false));
    assert_eq!(replies[2]["error"]["data"]["retryable"], json!(true));
    let doc = state.session().document();
    assert!(doc.data_sheet(&curvebook_doc::SheetId::new("before_overflow")).is_some());
    assert!(doc.data_sheet(&curvebook_doc::SheetId::new("after_overflow")).is_none(), "elements after the overflow must not run");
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

#[test]
fn meta_protocol_version_validation_and_stateless_require_initialize_bypass() {
    let mut strict = McpServerState::new().with_require_initialize(true);

    // Unsupported per-request `_meta` protocolVersion returns `-32022` with `data.{requested, supported}`.
    let bad = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list",
            "params": {
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "1999-01-01"
                }
            }
        }),
        &mut strict,
    )
    .expect("unsupported version response");
    assert_eq!(bad["error"]["code"], json!(super::ERR_UNSUPPORTED_PROTOCOL_VERSION));
    assert_eq!(bad["error"]["data"]["requested"], json!("1999-01-01"));
    assert_eq!(bad["error"]["data"]["supported"], json!(super::SUPPORTED_PROTOCOL_VERSIONS));

    // Malformed non-string `_meta.io.modelcontextprotocol/protocolVersion` returns `-32602`.
    let malformed = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": {
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": 20260728
                }
            }
        }),
        &mut strict,
    )
    .expect("malformed version response");
    assert_eq!(malformed["error"]["code"], json!(super::ERR_INVALID_PARAMS));

    // Legacy revision in `_meta` without prior `initialize` still obeys `require_initialize`.
    let legacy_uninit = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/list",
            "params": {
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2025-11-25"
                }
            }
        }),
        &mut strict,
    )
    .expect("legacy uninit response");
    assert_eq!(legacy_uninit["error"]["code"], json!(super::ERR_INVALID_REQUEST));

    // Stateless MCP 2.0 (`2026-07-28`) succeeds without calling `initialize`.
    let stateless = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/list",
            "params": {
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28"
                }
            }
        }),
        &mut strict,
    )
    .expect("stateless tools/list response");
    assert!(stateless["result"]["tools"].is_array(), "stateless 2026-07-28 request must bypass require_initialize: {stateless}");
    assert!(!strict.is_initialized(), "stateless request must not mutate legacy initialized state");
}

#[test]
fn server_discover_returns_capabilities_versions_and_identity_without_initialize() {
    let mut strict = McpServerState::new().with_require_initialize(true);
    let resp = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": "disc-1",
            "method": "server/discover",
            "params": {}
        }),
        &mut strict,
    )
    .expect("server/discover response");
    let result = &resp["result"];
    assert_eq!(result["resultType"], json!("complete"));
    assert_eq!(result["supportedVersions"], json!(super::SUPPORTED_PROTOCOL_VERSIONS));
    assert_eq!(result["serverInfo"]["name"], json!(super::SERVER_NAME));
    assert_eq!(result["_meta"][super::META_SERVER_INFO]["name"], json!(super::SERVER_NAME));
    assert_eq!(result["capabilities"]["extensions"][super::EXT_TASKS]["cancel"], json!(true));
    assert_eq!(result["cacheScope"], json!("private"));
    assert!(result["ttlMs"].as_u64().is_some_and(|ttl| ttl > 0));
    assert!(result["instructions"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(!strict.is_initialized());
}

#[test]
fn async_task_lifecycle_completes_commits_session_and_supports_cancel_and_conflict() {
    let mut state = McpServerState::new();

    // Submit an opt-in async `command_batch` creating a data sheet and running Welch's t-test.
    let create = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "command_batch",
                "arguments": {
                    "atomic": true,
                    "commands": [
                        { "command_id": "sheet.createData", "params": { "sheet_id": "async_data", "kind": "Column", "rows": 3, "cols": 2 } },
                        { "command_id": "table.setTitles", "params": { "sheet_id": "async_data", "titles": ["Ctrl", "Drug"] } },
                        { "command_id": "table.paste", "params": { "sheet_id": "async_data", "start_row": 0, "start_col": 0, "text": "10\t20\n11\t22\n12\t24" } },
                        { "command_id": "stats.run", "params": { "source_sheet_id": "async_data", "sheet_id": "async_ttest", "kind": "welch_t" } }
                    ]
                },
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientCapabilities": {
                        "extensions": {
                            "io.modelcontextprotocol/tasks": {}
                        }
                    }
                }
            }
        }),
        &mut state,
    )
    .expect("create task response");

    assert_eq!(create["result"]["resultType"], json!("task"), "expected CreateTaskResult: {create}");
    let task_id = create["result"]["taskId"].as_str().expect("taskId string").to_owned();
    assert_eq!(create["result"]["status"], json!("working"));

    // Poll `tasks/get` until terminal.
    let mut final_poll = Value::Null;
    for _ in 0..200 {
        let poll = super::dispatch_json_value(
            json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tasks/get",
                "params": { "taskId": task_id }
            }),
            &mut state,
        )
        .expect("tasks/get response");
        if poll["result"]["status"] != json!("working") {
            final_poll = poll;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(final_poll["result"]["status"], json!("completed"), "expected completed task: {final_poll}");
    assert_eq!(final_poll["result"]["result"]["isError"], json!(false));
    assert!(
        state.session().document().result_sheet(&curvebook_doc::SheetId::new("async_ttest")).is_some(),
        "completed async task must commit updated session to McpServerState"
    );
    let notifs = state.take_pending_notifications();
    assert!(
        notifs.iter().any(|n| n.get("method") == Some(&json!("notifications/resources/list_changed"))),
        "committing an async task that adds sheets must emit notifications/resources/list_changed: {notifs:?}"
    );

    // Unknown taskId returns `-32602` on both `tasks/get` and `tasks/cancel`.
    let unknown_get =
        super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 12, "method": "tasks/get", "params": { "taskId": "task-missing" } }), &mut state)
            .expect("unknown task get");
    assert_eq!(unknown_get["error"]["code"], json!(super::ERR_INVALID_PARAMS));
    let unknown_cancel = super::dispatch_json_value(
        json!({ "jsonrpc": "2.0", "id": 13, "method": "tasks/cancel", "params": { "taskId": "task-missing" } }),
        &mut state,
    )
    .expect("unknown task cancel");
    assert_eq!(unknown_cancel["error"]["code"], json!(super::ERR_INVALID_PARAMS));

    // Concurrent session mutation while an async task is in flight must produce a Conflict failure
    // rather than silently clobbering the newer mutation.
    let create_conflict = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 14,
            "method": "tools/call",
            "params": {
                "name": "command_run",
                "arguments": {
                    "command_id": "stats.run",
                    "params": { "source_sheet_id": "async_data", "sheet_id": "conflict_ttest", "kind": "welch_t" }
                },
                "task": { "ttlMs": 60_000 }
            }
        }),
        &mut state,
    )
    .expect("create conflict task");
    let conflict_id = create_conflict["result"]["taskId"].as_str().expect("conflict taskId").to_owned();
    // Mutate the session synchronously before polling the task.
    let _ = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 15,
            "method": "tools/call",
            "params": {
                "name": "command_run",
                "arguments": {
                    "command_id": "sheet.createData",
                    "params": { "sheet_id": "concurrent_sheet", "kind": "Column", "rows": 2, "cols": 1 }
                }
            }
        }),
        &mut state,
    )
    .expect("concurrent mutation");

    let mut conflict_poll = Value::Null;
    for _ in 0..200 {
        let poll = super::dispatch_json_value(
            json!({
                "jsonrpc": "2.0",
                "id": 16,
                "method": "tasks/get",
                "params": { "taskId": conflict_id }
            }),
            &mut state,
        )
        .expect("conflict poll");
        if poll["result"]["status"] != json!("working") {
            conflict_poll = poll;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(conflict_poll["result"]["status"], json!("failed"), "expected conflict failure: {conflict_poll}");
    assert_eq!(conflict_poll["result"]["error"]["code"], json!("conflict"));
    assert!(
        state.session().document().data_sheet(&curvebook_doc::SheetId::new("concurrent_sheet")).is_some(),
        "newer synchronous mutation must remain intact after task conflict"
    );

    // Cooperative `tasks/cancel` acknowledges with `{}` on a known task.
    let create_cancel = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 17,
            "method": "tools/call",
            "params": {
                "name": "command_batch",
                "arguments": {
                    "commands": (0..64).map(|i| json!({
                        "command_id": "stats.run",
                        "params": { "source_sheet_id": "async_data", "sheet_id": format!("cancel_t_{i}"), "kind": "welch_t" }
                    })).collect::<Vec<_>>()
                },
                "task": {}
            }
        }),
        &mut state,
    )
    .expect("create cancel task");
    let cancel_id = create_cancel["result"]["taskId"].as_str().expect("cancel taskId").to_owned();
    let cancel_ack = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 18,
            "method": "tasks/cancel",
            "params": { "taskId": cancel_id }
        }),
        &mut state,
    )
    .expect("cancel ack");
    let cancel_accepted = cancel_ack.get("result") == Some(&json!({}));
    if !cancel_accepted {
        assert_eq!(cancel_ack["error"]["code"], json!(ERR_INVALID_PARAMS), "already-terminal task must reject tasks/cancel: {cancel_ack}");
    }

    let mut cancel_poll = Value::Null;
    for _ in 0..200 {
        let poll = super::dispatch_json_value(
            json!({
                "jsonrpc": "2.0",
                "id": 19,
                "method": "tasks/get",
                "params": { "taskId": cancel_id }
            }),
            &mut state,
        )
        .expect("cancel poll");
        if poll["result"]["status"] != json!("working") {
            cancel_poll = poll;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if cancel_accepted {
        assert_eq!(cancel_poll["result"]["status"], json!("cancelled"), "accepted cancel must never commit as completed: {cancel_poll}");
    } else {
        assert_eq!(cancel_poll["result"]["status"], json!("completed"), "rejected cancel must correspond to already-completed task: {cancel_poll}");
    }
}

#[test]
fn async_tasks_regressions_ttl_cancel_generation_eligibility_and_session_cap() {
    use super::tasks::{MAX_RETAINED_SESSIONS, is_task_eligible_tool};

    // CB-733: project.recalculate is task-eligible, legacy project.recompute is not.
    assert!(is_task_eligible_tool("command_run", &json!({ "command_id": "project.recalculate", "params": {} })));
    assert!(is_task_eligible_tool("project_recalculate", &json!({})));
    assert!(!is_task_eligible_tool("command_run", &json!({ "command_id": "project.recompute", "params": {} })));

    // CB-1112: a batch is task-eligible only when no step writes files or launches a process,
    // because a cancelled or conflicting task cannot roll back a file it already wrote.
    let batch = |ids: &[&str]| json!({ "commands": ids.iter().map(|id| json!({ "command_id": id, "params": {} })).collect::<Vec<_>>() });
    assert!(is_task_eligible_tool("command_batch", &batch(&["sheet.createData", "project.recalculate"])));
    assert!(!is_task_eligible_tool("command_batch", &batch(&["project.recalculate", "project.save"])));
    assert!(!is_task_eligible_tool("command_batch", &batch(&["sheet.createData", "table.exportCsv"])));
    assert!(!is_task_eligible_tool("command_batch", &batch(&["no.such.command"])));
    assert!(!is_task_eligible_tool("command_batch", &json!({ "commands": "project.save" })));
    assert!(!is_task_eligible_tool("command_run", &json!({ "command_id": "project.save", "params": {} })));

    let mut state = McpServerState::new();
    let _ = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "command_run",
                "arguments": {
                    "command_id": "sheet.createData",
                    "params": {
                        "sheet_id": "reg_data",
                        "title": "Regression Data",
                        "kind": "column",
                        "cols": 2,
                        "rows": 4
                    }
                }
            }
        }),
        &mut state,
    );
    let _ = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "command_run",
                "arguments": {
                    "command_id": "table.setCells",
                    "params": {
                        "sheet_id": "reg_data",
                        "edits": [
                            { "row": 0, "col": 0, "value": 1.0 },
                            { "row": 1, "col": 0, "value": 2.0 },
                            { "row": 2, "col": 0, "value": 3.0 },
                            { "row": 3, "col": 0, "value": 4.0 },
                            { "row": 0, "col": 1, "value": 5.0 },
                            { "row": 1, "col": 1, "value": 6.0 },
                            { "row": 2, "col": 1, "value": 7.0 },
                            { "row": 3, "col": 1, "value": 8.0 }
                        ]
                    }
                }
            }
        }),
        &mut state,
    );

    // CB-696: Read-only and failing `command_run` calls must NOT bump `session_mutation_generation`.
    let gen_before = state.session_mutation_generation();
    let ro_resp = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "command_run",
                "arguments": { "command_id": "project.inspect", "params": {} }
            }
        }),
        &mut state,
    )
    .expect("read-only command_run");
    assert_eq!(ro_resp["result"]["isError"], json!(false));
    assert_eq!(state.session_mutation_generation(), gen_before, "read-only command must not bump generation");

    let fail_resp = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "command_run",
                "arguments": { "command_id": "table.deleteColumn", "params": { "sheet_id": "nonexistent", "column_index": 0 } }
            }
        }),
        &mut state,
    )
    .expect("failing command_run");
    assert_eq!(fail_resp["result"]["isError"], json!(true));
    assert_eq!(state.session_mutation_generation(), gen_before, "failed command must not bump generation");

    // CB-733 + CB-696: Submit `project.recalculate` as an async task, interleave a read-only call, and verify clean completion.
    let create_recalc = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "command_run",
                "arguments": { "command_id": "project.recalculate", "params": {} },
                "task": { "ttlMs": 5000 }
            }
        }),
        &mut state,
    )
    .expect("recalc task");
    assert_eq!(create_recalc["result"]["resultType"], json!("task"));
    let recalc_id = create_recalc["result"]["taskId"].as_str().expect("recalc taskId").to_owned();

    // Interleave read-only command while task is in flight.
    let _ = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "command_run", "arguments": { "command_id": "project.inspect", "params": {} } }
        }),
        &mut state,
    );

    let mut recalc_done = Value::Null;
    for _ in 0..200 {
        let poll =
            super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 6, "method": "tasks/get", "params": { "taskId": recalc_id } }), &mut state)
                .expect("recalc poll");
        if poll["result"]["status"] != json!("working") {
            recalc_done = poll;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(recalc_done["result"]["status"], json!("completed"), "read-only interleave must not conflict: {recalc_done}");

    // CB-695: Cancelling an already-completed task returns ERR_INVALID_PARAMS (-32602).
    let cancel_terminal =
        super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 7, "method": "tasks/cancel", "params": { "taskId": recalc_id } }), &mut state)
            .expect("cancel terminal");
    assert_eq!(cancel_terminal["error"]["code"], json!(ERR_INVALID_PARAMS));

    // CB-776: Submitting more than MAX_RETAINED_SESSIONS unpolled mutating tasks evicts oldest retained sessions.
    let mut task_ids = Vec::new();
    for i in 0..(MAX_RETAINED_SESSIONS + 2) {
        let created = super::dispatch_json_value(
            json!({
                "jsonrpc": "2.0",
                "id": 100 + i,
                "method": "tools/call",
                "params": {
                    "name": "command_run",
                    "arguments": {
                        "command_id": "stats.run",
                        "params": { "source_sheet_id": "reg_data", "sheet_id": format!("cap_t_{i}"), "kind": "welch_t" }
                    },
                    "task": { "ttlMs": 60000 }
                }
            }),
            &mut state,
        )
        .expect("create cap task");
        task_ids.push(created["result"]["taskId"].as_str().expect("cap taskId").to_owned());
        // Wait for worker to finish before submitting the next so we don't hit MAX_CONCURRENT_TASKS.
        for _ in 0..200 {
            if state.task_registry().active_count() == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    // The earliest unpolled task should have had its retained session evicted and report failed/conflict.
    let first_poll =
        super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 200, "method": "tasks/get", "params": { "taskId": task_ids[0] } }), &mut state)
            .expect("poll evicted task");
    assert_eq!(first_poll["result"]["status"], json!("failed"), "oldest unpolled session should be evicted: {first_poll}");
    assert_eq!(first_poll["result"]["error"]["code"], json!("conflict"));
}

#[test]
fn async_task_opt_in_on_file_writing_command_batch_runs_synchronously() {
    // CB-1112: a task-opted `command_batch` with a `project.save` step must not run in a background
    // task, where a later conflict or cancel would discard the session but keep the written file.
    let temp = curvebook_testkit::harness::TempDirGuard::new("mcp-async-batch-save").unwrap();
    let mut state = McpServerState::with_workdir(temp.path()).expect("workdir");
    state.session_mut().execute("project.new", json!({ "title": "Batch save" })).expect("create project");
    let created = super::dispatch_json_value(
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {
                "name": "command_batch", "task": { "ttlMs": 60000 },
                "arguments": { "commands": [
                    { "command_id": "sheet.createData", "params": { "sheet_id": "batch-sheet", "kind": "column" } },
                    { "command_id": "project.save", "params": { "path": "batch.curvebook" } }
                ] }
            }
        }),
        &mut state,
    )
    .expect("response");
    assert!(created["result"].get("taskId").is_none(), "file-writing batch must not become a task: {created}");
    assert_eq!(created["result"]["isError"], false, "{created}");
    assert_eq!(state.task_registry().active_count(), 0);
    assert!(state.session().document().data_sheets.iter().any(|s| s.id.as_str() == "batch-sheet"));
    assert!(state.session().file_path().is_some_and(|p| p.ends_with("batch.curvebook")));
    assert!(!state.session().is_dirty());
}

#[test]
fn saving_through_command_tools_invalidates_pending_session_replacement() {
    use std::time::{Duration, Instant};

    let temp = curvebook_testkit::harness::TempDirGuard::new("mcp-async-save").unwrap();
    for (tool, arguments) in [
        ("command_run", json!({ "command_id": "project.save", "params": { "path": "single.curvebook" } })),
        ("command_batch", json!({ "atomic": true, "commands": [{ "command_id": "project.save", "params": { "path": "batch.curvebook" } }] })),
    ] {
        let mut state = McpServerState::with_workdir(temp.path()).expect("workdir");
        state.session_mut().execute("project.new", json!({ "title": "Async save" })).expect("create project");
        let dispatch = |state: &mut McpServerState, method, params| {
            super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }), state).expect("response")
        };
        let created = dispatch(
            &mut state,
            "tools/call",
            json!({
                "name": "command_batch", "task": { "ttlMs": 60000 },
                "arguments": { "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "task-sheet", "kind": "column" } }] }
            }),
        );
        let task_id = created["result"]["taskId"].as_str().expect("task id");
        let deadline = Instant::now() + Duration::from_secs(10);
        while state.task_registry().active_count() > 0 {
            assert!(Instant::now() < deadline, "worker did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }

        let save = dispatch(&mut state, "tools/call", json!({ "name": tool, "arguments": arguments }));
        assert_eq!(save["result"]["isError"], false, "{save}");
        let saved_path = state.session().file_path().expect("saved path").to_path_buf();
        let saved_fingerprint = state.session().file_fingerprint().expect("saved fingerprint").clone();
        let polled = dispatch(&mut state, "tasks/get", json!({ "taskId": task_id }));
        assert_eq!(polled["result"]["status"], "failed", "{polled}");
        assert_eq!(polled["result"]["error"]["code"], "conflict");
        assert_eq!(state.session().file_path(), Some(saved_path.as_path()));
        assert_eq!(state.session().file_fingerprint(), Some(&saved_fingerprint));
        assert!(!state.session().is_dirty());
    }
}

#[test]
fn live_attach_capabilities_omit_tasks_extension() {
    let mut state = McpServerState::new();
    state.set_control_port(Some(42123)).expect("set control port");

    let disc = super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {} }), &mut state).unwrap();
    assert!(disc["result"]["capabilities"].get("extensions").is_none(), "live-attach discover must omit tasks extension: {disc}");

    let init = super::dispatch_json_value(
        json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": { "protocolVersion": "2025-11-25" } }),
        &mut state,
    )
    .unwrap();
    assert!(init["result"]["capabilities"].get("extensions").is_none(), "live-attach initialize must omit tasks extension: {init}");
}

#[test]
fn tasks_list_and_tasks_result_return_task_inventory_and_completed_payload() {
    use std::time::{Duration, Instant};

    let mut state = McpServerState::new();
    let dispatch = |state: &mut McpServerState, method, params| {
        super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }), state).expect("response")
    };
    let empty_list = dispatch(&mut state, "tasks/list", json!({}));
    assert_eq!(empty_list["result"]["tasks"], json!([]));

    let created = dispatch(
        &mut state,
        "tools/call",
        json!({
            "name": "command_batch",
            "task": { "ttlMs": 60000 },
            "arguments": { "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "t-list-1", "kind": "column" } }] }
        }),
    );
    let task_id = created["result"]["taskId"].as_str().expect("task id").to_owned();
    let deadline = Instant::now() + Duration::from_secs(10);
    while state.task_registry().active_count() > 0 {
        assert!(Instant::now() < deadline, "worker did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }

    let listed = dispatch(&mut state, "tasks/list", json!({}));
    let tasks = listed["result"]["tasks"].as_array().expect("tasks array");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["taskId"], task_id);
    assert_eq!(tasks[0]["status"], "completed");

    let result = dispatch(&mut state, "tasks/result", json!({ "taskId": task_id }));
    assert_eq!(result["result"]["isError"], json!(false), "{result}");
    assert!(state.session().document().data_sheet(&curvebook_doc::SheetId::new("t-list-1")).is_some());
}

#[test]
fn command_id_may_change_sheet_inventory_covers_r34_9_commands() {
    for cmd_id in [
        "analysis.run",
        "analyze.run",
        "project.new",
        "project.openExample",
        "project.restoreCheckpoint",
        "table.importTidyLong",
        "graph.duplicate",
        "layout.duplicate",
        "table.simulateDistributions",
    ] {
        assert!(super::command_id_may_change_sheet_inventory(cmd_id), "expected `{cmd_id}` to report potential sheet inventory change");
    }
}

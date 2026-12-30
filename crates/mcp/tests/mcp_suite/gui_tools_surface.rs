//! Integration tests for the 7-tool progressive `gui` MCP surface and
//! `GuiSessionHost` / `--control-port` routing.

use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use curvebook_doc::ErrorCode;
use curvebook_engine::EngineError;
use curvebook_mcp::{ContentBlock, GUI_TOOL_NAMES, McpServerState, SERVER_INSTRUCTIONS, call_tool, list_gui_tools, list_tools, list_tools_for_state};
use serde_json::{Value, json};

use super::common::{RecordingGuiHost, ToolCallCase, ToolExpect, call_ok_json, loopback_required, noop_check, rpc_roundtrip, run_tool_cases};

#[test]
fn gui_tools_route_through_gui_session_host_including_png_screenshot_and_tsv() {
    let (host, calls, next_error, _) = RecordingGuiHost::with_controls();
    let mut state = McpServerState::with_gui_host(Box::new(host));

    let inspect_res = call_tool(&mut state, "ui_inspect", json!({ "scope": "dialog", "include_bounds": true })).expect("ui_inspect");
    assert!(!inspect_res.is_error);

    let shot_reply = rpc_roundtrip(
        &mut state,
        2,
        "tools/call",
        json!({ "name": "ui_screenshot", "arguments": { "target": "workspace", "width_px": 320, "height_px": 200, "dpi": 144 } }),
    )
    .expect("ui_screenshot rpc");
    assert_eq!(shot_reply["result"]["isError"], json!(false));
    let content = shot_reply["result"]["content"].as_array().expect("content array");
    assert_eq!(
        (content.len(), &content[0]["type"], &content[0]["mimeType"], &content[1]["type"]),
        (2, &json!("image"), &json!("image/png"), &json!("text"))
    );
    assert!(!content[0]["data"].as_str().expect("png b64").is_empty());
    let meta = &shot_reply["result"]["structuredContent"];
    assert_eq!((&meta["format"], &meta["width_px"], &meta["height_px"]), (&json!("png"), &json!(320), &json!(200)));
    assert!(meta.get("data_base64").is_none(), "base64 must not be duplicated inside structuredContent");

    let tsv = "  X\tY1\tY2\n1\t2.5\t3.0\n";
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "ui_pointer_gesture",
                tool: "ui_pointer_gesture",
                args: json!({ "action": "Drag", "widget_id": "pt_0", "to_x": 250.5, "to_y": 120.0, "modifiers": ["cmd", "shift"] }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "ui_type_text",
                tool: "ui_type_text",
                args: json!({ "text": tsv, "widget_id": "grid_cell_0_0", "clear_existing": true, "commit_enter": false }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "ui_press_key",
                tool: "ui_press_key",
                args: json!({ "key": "t", "modifiers": { "cmd": true } }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "ui_invoke_menu_path",
                tool: "ui_invoke_menu",
                args: json!({ "path": "Analyze > Column Analyses > One-way ANOVA" }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "ui_invoke_menu_command",
                tool: "ui_invoke_menu",
                args: json!({ "command_id": "stats.run" }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "ui_switch_tab_label",
                tool: "ui_switch_tab",
                args: json!({ "tab": "multiple_comparisons" }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "ui_switch_tab_sheet",
                tool: "ui_switch_tab",
                args: json!({ "sheet_id": "result-1" }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "ui_switch_tab_widget",
                tool: "ui_switch_tab",
                args: json!({ "widget_id": "dialog_tabs" }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
        ],
    )
    .expect("gui forward cases");

    // Backend EngineError propagates with canonical structured fields.
    *next_error.lock_or_recover().expect("lock err") =
        Some(EngineError::with_code(ErrorCode::Conflict, "Repeated Measures tab is disabled").with_remediation("Select matched pairing first."));
    run_tool_cases(
        &mut state,
        &[ToolCallCase {
            label: "disabled_tab_err",
            tool: "ui_switch_tab",
            args: json!({ "tab": "repeated_measures" }),
            expect: ToolExpect::IsErrorCode("conflict"),
            check: |v| {
                assert_eq!(v["remediation"], json!("Select matched pairing first."));
                Ok(())
            },
        }],
    )
    .expect("disabled tab error");

    let host_guard = calls.lock_or_recover().expect("lock calls");
    let methods: Vec<&str> = host_guard.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(
        methods,
        vec![
            "ui.inspect",
            "ui.screenshot",
            "ui.pointer_gesture",
            "ui.type_text",
            "ui.press_key",
            "ui.invoke_menu",
            "ui.invoke_menu",
            "ui.switch_tab",
            "ui.switch_tab",
            "ui.switch_tab",
            "ui.switch_tab",
        ]
    );
    assert_eq!(host_guard[2].1["action"], json!("drag"));
    assert_eq!(host_guard[2].1["modifiers"], json!({ "shift": true, "ctrl": false, "alt": false, "meta": true }));
    assert_eq!(host_guard[3].1["text"], json!(tsv));
    assert_eq!(host_guard[4].1["modifiers"], json!({ "shift": false, "ctrl": false, "alt": false, "meta": true }));
}

#[test]
fn gui_tools_return_conflict_when_unattached_and_route_over_control_port() {
    let mut unattached = McpServerState::new();
    call_ok_json(&mut unattached, "enable_toolset", json!({ "group": "gui" })).expect("enable gui toolset");
    run_tool_cases(
        &mut unattached,
        &[ToolCallCase {
            label: "unattached_ui_inspect",
            tool: "ui_inspect",
            args: json!({ "scope": "all" }),
            expect: ToolExpect::IsErrorCode("conflict"),
            check: |payload| {
                assert_eq!(payload["category"], json!("state"));
                assert!(payload["remediation"].as_str().is_some_and(|r| r.contains("GuiSessionHost") && r.contains("--control-port")));
                Ok(())
            },
        }],
    )
    .expect("unattached conflict");

    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            assert!(!loopback_required(), "FAIL-CLOSED loopback bind denied under CI/CURVEBOOK_REQUIRE_LOOPBACK: {err}");
            let mut attached = McpServerState::with_control_port(59999).expect("control port state");
            call_ok_json(&mut attached, "enable_toolset", json!({ "group": "gui" })).expect("enable gui toolset");
            assert!(call_tool(&mut attached, "ui_inspect", json!({ "scope": "grid" })).expect("sandbox err").is_error);
            return;
        }
        Err(err) => panic!("unexpected loopback bind error: {err}"),
    };
    let probe_addr = listener.local_addr().expect("local addr");
    let port = probe_addr.port();
    match TcpStream::connect_timeout(&probe_addr, Duration::from_millis(200)) {
        Ok(stream) => {
            drop(stream);
            let _ = listener.accept();
        }
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            assert!(!loopback_required(), "FAIL-CLOSED loopback connect denied under CI/CURVEBOOK_REQUIRE_LOOPBACK: {err}");
            let mut attached = McpServerState::with_control_port(port).expect("control port state");
            call_ok_json(&mut attached, "enable_toolset", json!({ "group": "gui" })).expect("enable gui toolset");
            let inspect = call_tool(&mut attached, "ui_inspect", json!({ "scope": "grid" })).expect("sandbox err");
            assert!(inspect.is_error);
            let detail = inspect.structured_content.expect("structured error");
            assert_eq!(detail["code"], json!("io_error"));
            assert!(detail["message"].as_str().is_some_and(|m| m.contains("failed to connect")));
            return;
        }
        Err(err) => panic!("unexpected loopback connect probe error: {err}"),
    }

    let server = thread::spawn(move || -> Result<(), String> {
        for expected in 0..3 {
            let (mut stream, _) = listener.accept().map_err(|e| format!("accept: {e}"))?;
            let mut line = String::new();
            let cloned = stream.try_clone().map_err(|e| format!("clone: {e}"))?;
            BufReader::new(cloned).read_line(&mut line).map_err(|e| format!("read req: {e}"))?;
            let req: Value = serde_json::from_str(&line).map_err(|e| format!("req json: {e}"))?;
            let id = req["id"].as_str().ok_or_else(|| String::from("missing id"))?;
            let resp = match expected {
                0 => {
                    assert_eq!((&req["method"], &req["params"]["scope"]), (&json!("ui.inspect"), &json!("grid")));
                    json!({ "id": id, "ok": true, "result": { "scope": "grid", "active_sheet": "data-1" } })
                }
                1 => {
                    assert_eq!(req["method"], json!("ui.screenshot"));
                    json!({
                        "id": id, "ok": true,
                        "result": { "width_px": 256, "height_px": 160, "dpi": 72, "data_base64": RecordingGuiHost::TINY_PNG_B64 }
                    })
                }
                _ => json!({
                    "id": id, "ok": false, "error": "menu command currently disabled",
                    "error_detail": {
                        "code": "conflict", "category": "state", "message": "menu item disabled by remote host",
                        "retryable": false, "remediation": "Open a sheet first.", "details": { "remote": true }
                    }
                }),
            };
            let encoded = serde_json::to_vec(&resp).map_err(|e| format!("encode resp: {e}"))?;
            stream
                .write_all(&encoded)
                .and_then(|()| stream.write_all(b"\n"))
                .and_then(|()| stream.flush())
                .map_err(|e| format!("write resp: {e}"))?;
        }
        Ok(())
    });

    let mut attached = McpServerState::with_control_port(port).expect("control port state");
    call_ok_json(&mut attached, "enable_toolset", json!({ "group": "gui" })).expect("enable gui toolset");
    let inspect = call_ok_json(&mut attached, "ui_inspect", json!({ "scope": "grid" })).expect("remote ui_inspect");
    assert_eq!(inspect["active_sheet"], json!("data-1"));

    let shot = call_tool(&mut attached, "ui_screenshot", json!({ "width_px": 256, "height_px": 160 })).expect("remote ui_screenshot");
    assert!(!shot.is_error);
    assert!(matches!(&shot.content[0], ContentBlock::Image { mime_type, .. } if mime_type == "image/png"));

    run_tool_cases(
        &mut attached,
        &[ToolCallCase {
            label: "remote_err",
            tool: "ui_invoke_menu",
            args: json!({ "command_id": "file.open" }),
            expect: ToolExpect::IsErrorCode("conflict"),
            check: |d| {
                assert_eq!(d["remediation"], json!("Open a sheet first."));
                Ok(())
            },
        }],
    )
    .expect("remote error");
    server.join().expect("control server thread").expect("control server io");
}

#[test]
fn normal_mode_preserves_defaults_and_supports_progressive_gui_toolset() {
    let mut state = McpServerState::new();
    assert_eq!(list_tools_for_state(&state).len(), list_tools().len());

    let init = rpc_roundtrip(&mut state, 1, "initialize", json!({ "protocolVersion": "2024-11-05" })).expect("initialize");
    assert_eq!(init["result"]["instructions"], json!(SERVER_INSTRUCTIONS));

    let enable_reply =
        rpc_roundtrip(&mut state, 2, "tools/call", json!({ "name": "enable_toolset", "arguments": { "group": "gui" } })).expect("enable gui");
    assert_eq!(
        (
            &enable_reply["result"]["isError"],
            &enable_reply["result"]["structuredContent"]["changed"],
            &enable_reply["result"]["structuredContent"]["enabled_groups"]
        ),
        (&json!(false), &json!(true), &json!(["gui"]))
    );

    let names: Vec<String> = list_tools_for_state(&state).into_iter().map(|t| t.name).collect();
    assert_eq!(names.len(), 19);
    for expected in GUI_TOOL_NAMES {
        assert!(names.contains(&expected.to_owned()), "missing gui tool {expected}");
    }

    let disable_reply = call_ok_json(&mut state, "enable_toolset", json!({ "group": "gui", "enabled": false })).expect("disable gui");
    assert_eq!(disable_reply["enabled_groups"], json!([]));
    assert_eq!(list_tools_for_state(&state).len(), 12);

    let (host, _) = RecordingGuiHost::new();
    let mut hosted = McpServerState::with_gui_host(Box::new(host));
    assert_eq!(list_tools_for_state(&hosted).len(), 19);
    run_tool_cases(
        &mut hosted,
        &[
            ToolCallCase { label: "hosted_doc_inspect", tool: "doc_inspect", args: json!({}), expect: ToolExpect::Ok, check: noop_check },
            ToolCallCase { label: "hosted_ui_inspect", tool: "ui_inspect", args: json!({}), expect: ToolExpect::Ok, check: noop_check },
        ],
    )
    .expect("hosted calls");
}

#[test]
fn gui_tools_parameter_validation_rejects_malformed_inputs() {
    let (host, _) = RecordingGuiHost::new();
    let mut state = McpServerState::with_gui_host(Box::new(host));
    let cases: Vec<ToolCallCase> = [
        ("ui_inspect", json!({ "scope": "invalid_scope" })),
        ("ui_screenshot", json!({ "width_px": 16 })),
        ("ui_pointer_gesture", json!({ "action": "click", "x": 10.0 })),
        ("ui_pointer_gesture", json!({ "action": "drag", "widget_id": "pt_0" })),
        ("ui_pointer_gesture", json!({ "action": "spin", "widget_id": "pt_0" })),
        ("ui_type_text", json!({ "text": 42 })),
        ("ui_press_key", json!({ "key": "   " })),
        ("ui_invoke_menu", json!({})),
        ("ui_switch_tab", json!({})),
        ("ui_switch_tab", json!({ "tab": -1 })),
        ("ui_switch_tab", json!({ "tab": "   " })),
    ]
    .into_iter()
    .map(|(tool, args)| ToolCallCase { label: tool, tool, args, expect: ToolExpect::InvalidParams, check: noop_check })
    .collect();
    run_tool_cases(&mut state, &cases).expect("malformed gui tool cases");
}

#[test]
fn gui_tools_forward_extended_parameters() {
    let (host, shared) = RecordingGuiHost::new();
    let mut state = McpServerState::with_gui_host(Box::new(host));

    run_tool_cases(
        &mut state,
        &[
            ToolCallCase { label: "scope_workspace", tool: "ui_inspect", args: json!({ "scope": "workspace" }), expect: ToolExpect::Ok, check: noop_check },
            ToolCallCase { label: "scope_toolbar", tool: "ui_inspect", args: json!({ "scope": "toolbar" }), expect: ToolExpect::Ok, check: noop_check },
            ToolCallCase { label: "scope_tabs", tool: "ui_inspect", args: json!({ "scope": "tabs" }), expect: ToolExpect::Ok, check: noop_check },
            ToolCallCase { label: "full_window", tool: "ui_screenshot", args: json!({ "target": "full_window", "width_px": 640, "height_px": 400 }), expect: ToolExpect::Ok, check: noop_check },
            ToolCallCase {
                label: "power_hover",
                tool: "ui_pointer_gesture",
                args: json!({ "action": "hover", "widget_id": "power.curve_hover", "hover_fraction_x": 0.45, "hover_n": 18.0, "metrics": { "width_px": 1280.0, "height_px": 800.0, "scale_factor": 1.0 } }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase { label: "invoke_params", tool: "ui_invoke_menu", args: json!({ "command_id": "sheet.createData", "params": { "kind": "Column", "rows": 5, "cols": 3 } }), expect: ToolExpect::Ok, check: noop_check },
            ToolCallCase { label: "switch_sheet", tool: "ui_switch_tab", args: json!({ "sheet_id": "result-1" }), expect: ToolExpect::Ok, check: noop_check },
            ToolCallCase { label: "switch_int", tool: "ui_switch_tab", args: json!({ "tab": 2 }), expect: ToolExpect::Ok, check: noop_check },
            ToolCallCase { label: "canonical_metrics", tool: "ui_pointer_gesture", args: json!({ "action": "click", "widget_id": "btn.ok", "metrics": { "logical_width": 1440.0, "logical_height": 900.0, "scale_factor": 2.0 } }), expect: ToolExpect::Ok, check: noop_check },
            ToolCallCase { label: "alias_metrics", tool: "ui_inspect", args: json!({ "scope": "canvas", "include_bounds": true, "metrics": { "width_px": 1600.0, "height_px": 1000.0, "scale_factor": 1.5 } }), expect: ToolExpect::Ok, check: noop_check },
        ],
    )
    .expect("forward extended params");

    let calls = shared.lock_or_recover().expect("lock calls");
    assert_eq!(calls[3].1["target"], json!("full_window"));
    assert_eq!((&calls[4].1["hover_fraction_x"], &calls[4].1["hover_n"]), (&json!(0.45), &json!(18.0)));
    assert_eq!(calls[4].1["metrics"], json!({ "logical_width": 1280.0, "logical_height": 800.0, "scale_factor": 1.0 }));
    assert!(calls[4].1["metrics"].get("width_px").is_none() && calls[4].1["metrics"].get("height_px").is_none());
    assert_eq!((&calls[5].1["params"]["kind"], &calls[6].1["sheet_id"], &calls[7].1["tab"]), (&json!("Column"), &json!("result-1"), &json!("2")));
    assert_eq!(calls[8].1["metrics"], json!({ "logical_width": 1440.0, "logical_height": 900.0, "scale_factor": 2.0 }));
    assert_eq!(calls[9].1["metrics"], json!({ "logical_width": 1600.0, "logical_height": 1000.0, "scale_factor": 1.5 }));
}

#[test]
fn gui_tools_worst_case_annotations_cover_all_seven_tools() {
    let expected = [
        ("ui_inspect", true, false, true, false),
        ("ui_screenshot", false, true, true, true),
        ("ui_pointer_gesture", false, true, false, true),
        ("ui_type_text", false, true, false, true),
        ("ui_press_key", false, true, false, true),
        ("ui_invoke_menu", false, true, false, true),
        ("ui_switch_tab", false, false, true, false),
    ];
    let gui_defs = list_gui_tools();
    assert_eq!(gui_defs.len(), GUI_TOOL_NAMES.len());
    let ui_inspect_metrics =
        gui_defs[0].input_schema.pointer("/properties/metrics/properties").and_then(Value::as_object).expect("ui_inspect metrics schema");
    for key in ["logical_width", "logical_height", "scale_factor"] {
        assert!(ui_inspect_metrics.contains_key(key), "ui_inspect schema missing `{key}`");
    }

    let mut enabled_state = McpServerState::new();
    call_ok_json(&mut enabled_state, "enable_toolset", json!({ "group": "gui" })).expect("enable gui toolset");
    let full_defs = list_tools_for_state(&enabled_state);
    let wire_list = rpc_roundtrip(&mut enabled_state, 10, "tools/list", json!({})).expect("tools/list");
    let wire_tools = wire_list["result"]["tools"].as_array().expect("wire tools array");

    for (idx, &(name, ro, destr, idemp, open_w)) in expected.iter().enumerate() {
        assert_eq!(gui_defs[idx].name, name);
        let expected_json = json!({ "readOnlyHint": ro, "destructiveHint": destr, "idempotentHint": idemp, "openWorldHint": open_w });
        assert_eq!(serde_json::to_value(gui_defs[idx].annotations).unwrap(), expected_json, "list_gui_tools mismatch for {name}");
        let exposed = full_defs.iter().find(|t| t.name == name).expect("enabled gui tool missing");
        assert_eq!(serde_json::to_value(exposed.annotations).unwrap(), expected_json, "enabled gui toolset mismatch for {name}");
        let wire_tool = wire_tools.iter().find(|t| t["name"] == json!(name)).expect("wire gui tool missing");
        assert_eq!(wire_tool["annotations"], expected_json, "wire tools/list mismatch for {name}");
    }
}

#[test]
fn cb_1669_large_screenshot_saved_to_path_succeeds_without_inline_limit_error() {
    let tmp = crate::common::TempDir::new("cb1669-shot").expect("temp dir");
    let shot_path = tmp.child("large.png");
    let huge_b64 = "A".repeat((curvebook_mcp::MAX_INLINE_EXPORT_BYTES / 3 + 500) * 4);
    let mut state = McpServerState::with_control_port(49888).expect("port").with_control_handler(move |method, params| {
        assert_eq!(method, "ui.screenshot");
        Ok(json!({
            "path": params["path"],
            "width_px": 4096,
            "height_px": 2160,
            "data_base64": huge_b64,
        }))
    });
    call_ok_json(&mut state, "enable_toolset", json!({ "group": "gui" })).expect("enable gui");
    let res = call_tool(&mut state, "ui_screenshot", json!({ "path": shot_path.display().to_string() })).expect("ui_screenshot");
    assert!(!res.is_error, "CB-1669: large screenshot with path must not fail with inline limit: {:?}", res.structured_content);
    let sc = res.structured_content.as_ref().expect("structuredContent");
    assert_eq!(sc.get("path").and_then(Value::as_str), Some(shot_path.to_string_lossy().as_ref()));
    assert!(sc.get("data_base64").is_none());
}

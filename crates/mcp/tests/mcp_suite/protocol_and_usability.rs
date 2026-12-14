//! MCP JSON-RPC protocol, resource templates, concurrent cancellation, token compaction,
//! schema strictness, UI metrics normalization, and robust-fit status rendering.

use std::collections::VecDeque;
use std::fs;
use std::io::{BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistItem, ChecklistStatus, CurveSamplePoint, DataSheet, DescriptiveSpec, ErrorCode, FittedCurveOverlay,
    LinearRegressionSpec, ProjectDocument, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SubcolumnMode,
    TableArchetype, XyTable,
};
use curvebook_engine::{EngineError, Session};
use curvebook_format::ZipWriter;
use curvebook_mcp::{
    ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, GUI_TOOL_NAMES, GuiSessionHost, McpServerState, ResourceError, ResourceTemplateDescriptor, call_tool,
    dispatch_json_value, list_gui_tools, list_prompts, list_resource_templates, read_resource, serve_concurrent,
};
use serde_json::{Value, json};

use super::common::{
    RecordedCalls, RecordingGuiHost, RpcCase, TempDir, TestResult, ToolCallCase, ToolExpect, call_ok_json, encode_base64, first_text_json,
    noop_check, rpc_roundtrip, run_command_steps, run_ndjson_batch, run_rpc_cases, run_tool_cases,
};

fn assert_canonical_templates(reply: &Value) -> TestResult {
    let raw = reply.pointer("/result/resourceTemplates").ok_or_else(|| format!("missing result.resourceTemplates in {reply}"))?;
    let parsed: Vec<ResourceTemplateDescriptor> = serde_json::from_value(raw.clone()).map_err(|e| format!("decode resourceTemplates: {e}"))?;
    assert_eq!(parsed, list_resource_templates());
    assert_eq!(parsed.len(), 3, "expected sheet://, result://, and graph:// templates: {raw}");

    let arr = raw.as_array().ok_or("resourceTemplates must be an array")?;
    let uris: Vec<&str> = arr.iter().filter_map(|t| t.get("uriTemplate").and_then(Value::as_str)).collect();
    assert_eq!(uris, vec!["sheet://{id}", "result://{id}", "graph://{id}"]);
    for tmpl in arr {
        let expected_mime = if tmpl.get("uriTemplate") == Some(&json!("graph://{id}")) { "image/png" } else { "application/json" };
        assert_eq!(tmpl.get("mimeType"), Some(&json!(expected_mime)));
        assert!(tmpl.get("name").and_then(Value::as_str).is_some_and(|s| !s.is_empty()));
        assert!(tmpl.get("title").and_then(Value::as_str).is_some_and(|s| !s.is_empty()));
        assert!(tmpl.get("description").and_then(Value::as_str).is_some_and(|s| !s.is_empty()));
    }
    Ok(())
}

#[test]
fn resources_templates_list_headless() -> TestResult {
    let mut normal = McpServerState::new();
    run_rpc_cases(
        &mut normal,
        1,
        &[RpcCase {
            label: "headless_templates",
            method: "resources/templates/list",
            params: json!({}),
            expected_err_code: None,
            check: assert_canonical_templates,
        }],
    )?;
    let omitted = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/templates/list" }), &mut normal)
        .ok_or("expected reply when params omitted")?;
    assert_canonical_templates(&omitted)
}

#[test]
fn resources_templates_list_live_attach() -> TestResult {
    let mut live_normal =
        McpServerState::with_control_port(49601).map_err(|e| format!("with_control_port: {e}"))?.with_control_handler(|method, _| match method {
            "ping" => Ok(json!({ "pong": true })),
            other => Err(format!("unexpected remote method {other}")),
        });
    run_rpc_cases(
        &mut live_normal,
        1,
        &[RpcCase {
            label: "live_templates",
            method: "resources/templates/list",
            params: json!({}),
            expected_err_code: None,
            check: assert_canonical_templates,
        }],
    )
}

#[test]
fn resources_templates_list_rejects_non_object_params() -> TestResult {
    let mut state = McpServerState::new();
    run_rpc_cases(
        &mut state,
        1,
        &[RpcCase {
            label: "bad_params",
            method: "resources/templates/list",
            params: json!([]),
            expected_err_code: Some(ERR_INVALID_PARAMS),
            check: noop_check,
        }],
    )
}

#[test]
fn premature_notifications_initialized_does_not_break_initialize_handshake() -> TestResult {
    let mut state = McpServerState::new();
    let replies = run_ndjson_batch(
        &mut state,
        &[
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} }),
            json!({ "jsonrpc": "2.0", "method": "initialized" }),
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } }),
        ],
    )?;
    assert_eq!(replies.len(), 2, "notifications must not emit responses: {replies:?}");
    assert_eq!(replies[0].pointer("/result/protocolVersion"), Some(&json!("2024-11-05")));
    assert!(state.is_initialized());
    assert_eq!(replies[1].pointer("/error/code"), Some(&json!(ERR_INVALID_REQUEST)));

    let mut strict = McpServerState::new().with_require_initialize(true);
    let strict_replies = run_ndjson_batch(
        &mut strict,
        &[
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} }),
            json!({ "jsonrpc": "2.0", "id": 10, "method": "tools/list" }),
            json!({ "jsonrpc": "2.0", "id": 11, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } }),
            json!({ "jsonrpc": "2.0", "id": 12, "method": "tools/list" }),
            json!({ "jsonrpc": "2.0", "id": 13, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } }),
        ],
    )?;
    assert_eq!(strict_replies.len(), 4);
    assert_eq!(strict_replies[0].pointer("/error/code"), Some(&json!(ERR_INVALID_REQUEST)));
    assert_eq!(strict_replies[1].pointer("/result/protocolVersion"), Some(&json!("2024-11-05")));
    assert!(strict_replies[2].pointer("/result/tools").is_some_and(Value::is_array));
    assert_eq!(strict_replies[3].pointer("/error/code"), Some(&json!(ERR_INVALID_REQUEST)));
    let scalar_err = dispatch_json_value(json!(42), &mut state).ok_or("expected ERR_INVALID_REQUEST for scalar JSON-RPC")?;
    assert_eq!(scalar_err.pointer("/error/code"), Some(&json!(ERR_INVALID_REQUEST)));
    Ok(())
}

#[test]
fn serve_concurrent_delivers_cancel_while_request_in_flight() -> TestResult {
    struct ChanRead(mpsc::Receiver<Vec<u8>>, VecDeque<u8>);
    impl Read for ChanRead {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            while self.1.is_empty() {
                match self.0.recv() {
                    Ok(c) if !c.is_empty() => self.1.extend(c),
                    Ok(_) => continue,
                    Err(_) => return Ok(0),
                }
            }
            let n = out.len().min(self.1.len());
            for dst in &mut out[..n] {
                *dst = self.1.pop_front().unwrap_or(0);
            }
            Ok(n)
        }
    }
    struct SlotCancelHost {
        reg_slot: Arc<curvebook_platform::sync::Mutex<Option<curvebook_mcp::CancellationRegistry>>>,
        started: Option<mpsc::Sender<()>>,
        observed: Arc<AtomicBool>,
    }
    impl GuiSessionHost for SlotCancelHost {
        fn call_gui(&mut self, _: &str, _: Value) -> Result<Value, EngineError> {
            if let Some(tx) = self.started.take() {
                let _ = tx.send(());
            }
            let reg = self.reg_slot.lock().ok().and_then(|g| g.clone()).ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "no reg"))?;
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                if reg.is_cancelled(&json!(42)) {
                    self.observed.store(true, Ordering::Release);
                    return Err(EngineError::with_code(ErrorCode::Cancelled, "cancelled in flight"));
                }
                thread::sleep(Duration::from_millis(5));
            }
            Ok(json!({ "timed_out": true }))
        }
    }

    let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>();
    let reg_slot = Arc::new(curvebook_platform::sync::Mutex::named("test.reg_slot", None));
    let (s_tx, s_rx) = mpsc::channel::<()>();
    let observed = Arc::new(AtomicBool::new(false));
    let mut state = McpServerState::with_gui_host(Box::new(SlotCancelHost {
        reg_slot: Arc::clone(&reg_slot),
        started: Some(s_tx),
        observed: Arc::clone(&observed),
    }));
    if let Ok(mut g) = reg_slot.lock() {
        *g = Some(state.cancellation_registry());
    }
    let sender = thread::spawn(move || {
        let _ = in_tx.send(
            format!("{}\n", json!({ "jsonrpc": "2.0", "id": 42, "method": "tools/call", "params": { "name": "ui_inspect", "arguments": {} } }))
                .into_bytes(),
        );
        if s_rx.recv_timeout(Duration::from_secs(2)).is_ok() {
            let _ = in_tx
                .send(format!("{}\n", json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 42 } })).into_bytes());
        }
        thread::sleep(Duration::from_millis(50));
    });
    let mut output = Vec::new();
    serve_concurrent(BufReader::new(ChanRead(in_rx, VecDeque::new())), &mut output, &mut state, 1024 * 1024).map_err(|e| e.to_string())?;
    let _ = sender.join();
    assert!(observed.load(Ordering::Acquire));
    let reply: Value = serde_json::from_str(String::from_utf8(output).map_err(|e| e.to_string())?.trim()).map_err(|e| e.to_string())?;
    assert_eq!(
        (&reply["id"], &reply["result"]["isError"], &reply["result"]["structuredContent"]["code"]),
        (&json!(42), &json!(true), &json!("cancelled"))
    );
    Ok(())
}

fn call_compact_json_ok(state: &mut McpServerState, name: &str, args: Value) -> TestResult<Value> {
    let res = call_tool(state, name, args).map_err(|e| format!("call_tool({name}): {e}"))?;
    if res.is_error {
        return Err(format!("expected success for `{name}`, got error: {:?}", res.structured_content));
    }
    let text = res
        .content
        .first()
        .map(|b| match b {
            curvebook_mcp::ContentBlock::Text { text } => text.as_str(),
            _ => "",
        })
        .unwrap_or("");
    if text.contains('\n') {
        return Err(format!("expected compact single-line JSON in content[0].text for `{name}`, got newlines"));
    }
    res.structured_content.ok_or_else(|| format!("missing structuredContent on `{name}`"))
}

#[test]
fn doc_inspect_compact_sections_limits_and_single_sheet_graph_trimming() -> TestResult {
    let mut state = McpServerState::new();
    let xs = [-9.0_f64, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0, -2.0];
    let mut edits = Vec::new();
    for (r, x) in xs.iter().enumerate() {
        let y = 10.0 + 90.0 / (1.0 + 10.0_f64.powf(x - (-6.0)));
        edits.push(json!({ "row": r, "col": 0, "subcol": 0, "value": y - 0.5 }));
        edits.push(json!({ "row": r, "col": 0, "subcol": 1, "value": y + 0.5 }));
    }
    run_command_steps(
        &mut state,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "xy-1", "title": "Dose Series", "kind": "xy", "rows": 8, "cols": 1, "replicates": 2, "auto_family": true, "info_sheet_id": "info-1", "graph_sheet_id": "graph-1" }),
            ),
            ("table.setXCells", json!({ "sheet_id": "xy-1", "values": xs })),
            ("table.setCells", json!({ "sheet_id": "xy-1", "edits": edits })),
            (
                "fit.run",
                json!({ "sheet_id": "fit-1", "source_sheet_id": "xy-1", "equation_id": "log_inhibitor_vs_response_4pl", "identify_unstable_parameters": true }),
            ),
        ],
    )?;

    let standard = call_compact_json_ok(&mut state, "doc_inspect", json!({}))?;
    assert!(
        standard.pointer("/sheets/analyses").is_none()
            && standard.pointer("/sheets/graphs").is_none()
            && standard.pointer("/sheets/layouts").is_none()
    );
    assert!(standard.pointer("/sheets/data").is_some() && standard["analyses"].as_array().map(Vec::len) == Some(1));

    let compact = call_compact_json_ok(&mut state, "doc_inspect", json!({ "detail": "compact" }))?;
    assert!(compact["analyses"][0].get("scalars").is_none() && compact["analyses"][0]["scalars_count"].as_u64().unwrap_or(0) > 0);
    assert!(compact.pointer("/variables/result_scalars").is_none() && compact.pointer("/variables/result_scalars_count").is_some());

    let graphs_only = call_compact_json_ok(&mut state, "doc_inspect", json!({ "detail": "compact", "sections": ["graphs"] }))?;
    assert!(
        graphs_only.get("sheets").is_none() && graphs_only.get("analyses").is_none() && graphs_only["graphs"].as_array().map(Vec::len) == Some(1)
    );

    let graph_meta = call_compact_json_ok(&mut state, "doc_inspect", json!({ "sheet_id": "graph-1", "include_cells": false }))?;
    assert!(graph_meta.get("spec").is_none() && graph_meta.get("series_summary").is_some());
    assert!(call_compact_json_ok(&mut state, "doc_inspect", json!({ "sheet_id": "graph-1", "detail": "full" }))?.get("spec").is_some());

    let data_rows_3 = call_compact_json_ok(&mut state, "doc_inspect", json!({ "sheet_id": "xy-1", "include_cells": true, "max_rows": 3 }))?;
    let csv = data_rows_3["csv_preview"].as_str().ok_or("missing csv_preview")?;
    assert!(data_rows_3["csv_preview_truncated"] == json!(true) && csv.lines().count() <= 4);

    let fit_tab = call_compact_json_ok(
        &mut state,
        "doc_inspect",
        json!({ "sheet_id": "fit-1", "include_cells": true, "tab_id": "nonlinear_parameters", "max_rows": 2 }),
    )?;
    let tabs = fit_tab["tabs"].as_array().ok_or("missing tabs")?;
    assert_eq!((tabs.len(), &tabs[0]["id"], tabs[0]["rows"].as_array().map(Vec::len)), (1, &json!("nonlinear_parameters"), Some(2)));
    assert!(tabs[0]["rows"][0][0].is_number() && fit_tab["tab_ids"].as_array().is_some_and(|ids| ids.contains(&json!("nonlinear_residuals"))));

    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "bad_detail",
                tool: "doc_inspect",
                args: json!({ "detail": "verbose" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "bad_sections",
                tool: "doc_inspect",
                args: json!({ "sections": ["bogus"] }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "bad_max_rows",
                tool: "doc_inspect",
                args: json!({ "max_rows": 0 }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
        ],
    )
}

#[test]
fn command_list_list_toolsets_and_compacted_tool_schemas() -> TestResult {
    let mut state = McpServerState::new();
    let list_default = call_compact_json_ok(&mut state, "command_list", json!({}))?;
    let fit_entry =
        list_default["commands"].as_array().ok_or("missing commands")?.iter().find(|c| c["id"] == json!("fit.run")).ok_or("missing fit.run")?;
    assert!(fit_entry.get("input_schema").is_none() && fit_entry.get("beginner").is_none());

    let by_tool_name = call_compact_json_ok(&mut state, "command_list", json!({ "command_id": "table_exclude_cells_with_reason" }))?;
    let single = by_tool_name["commands"].as_array().ok_or("missing commands")?;
    assert_eq!((single.len(), &single[0]["id"]), (1, &json!("table.excludeCellsWithReason")));
    let schema_val = &single[0]["input_schema"];
    assert!(!serde_json::to_string(schema_val).map_err(|e| e.to_string())?.contains("\"$schema\""));
    assert!(
        schema_val.pointer("/properties/note/anyOf").is_none() && schema_val.pointer("/properties/note/type") == Some(&json!(["string", "null"]))
    );

    let slim_ts = call_compact_json_ok(&mut state, "list_toolsets", json!({ "include_tools": false }))?;
    assert!(!slim_ts["toolsets"].as_array().ok_or("missing toolsets")?.iter().any(|g| g.get("tools").is_some()));

    call_compact_json_ok(&mut state, "enable_toolset", json!({ "group": "analysis" }))?;
    let tools_rpc = rpc_roundtrip(&mut state, 1, "tools/list", json!({}))?;
    let tools = tools_rpc["result"]["tools"].as_array().ok_or("tools array")?;
    assert!(tools.iter().find(|t| t["name"] == json!("fit_run")).ok_or("missing fit_run")?.pointer("/inputSchema/properties/method").is_some());
    let stats_kind_desc = tools
        .iter()
        .find(|t| t["name"] == json!("stats_run"))
        .ok_or("missing stats_run")?
        .pointer("/inputSchema/properties/kind/description")
        .and_then(Value::as_str)
        .unwrap_or("");
    assert!(stats_kind_desc.contains("one_way_anova") && stats_kind_desc.contains("mann_whitney"));
    Ok(())
}

#[test]
fn actionable_error_hints_and_messy_csv_open_warnings() -> TestResult {
    let dir = TempDir::new("hints")?;
    let messy = dir.child("messy.csv");
    fs::write(&messy, "Run 1 Preamble;;\nDose;Ctrl;Drug\n1;100.5;ND\n10;99.2;42.1\n").map_err(|e| e.to_string())?;

    let mut state = McpServerState::with_workdir(&dir.path).map_err(|e| e.to_string())?;
    let opened = call_compact_json_ok(
        &mut state,
        "open_file",
        json!({ "path": messy.display().to_string(), "target_kind": "xy", "delimiter": ";", "sheet_id": "messy-1" }),
    )?;
    assert!(!opened["warnings"].as_array().ok_or("expected warnings")?.is_empty() && opened.get("next_step_hint").and_then(Value::as_str).is_some());

    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "missing_reason",
                tool: "command_run",
                args: json!({ "command_id": "table.excludeCellsWithReason", "params": { "sheet_id": "messy-1", "row": 1, "col": 0 } }),
                expect: ToolExpect::IsError,
                check: |sc| {
                    assert!(sc["remediation"].as_str().unwrap_or("").contains("command_list"));
                    Ok(())
                },
            },
            ToolCallCase {
                label: "fuzzy_cmd",
                tool: "command_run",
                args: json!({ "command_id": "table.exclude", "params": {} }),
                expect: ToolExpect::IsError,
                check: |sc| {
                    assert!(sc["remediation"].as_str().unwrap_or("").contains("table.excludeCells"));
                    Ok(())
                },
            },
            ToolCallCase {
                label: "fuzzy_kind",
                tool: "command_run",
                args: json!({ "command_id": "stats.run", "params": { "source_sheet_id": "messy-1", "kind": "anova_one_way" } }),
                expect: ToolExpect::IsError,
                check: |sc| {
                    assert!(sc["remediation"].as_str().unwrap_or("").contains("one_way_anova"));
                    Ok(())
                },
            },
        ],
    )?;

    run_rpc_cases(
        &mut state,
        7,
        &[RpcCase {
            label: "disabled_tool_hint",
            method: "tools/call",
            params: json!({ "name": "sheet_create_data", "arguments": {} }),
            expected_err_code: Some(ERR_INVALID_PARAMS),
            check: |r| {
                let msg = r["error"]["message"].as_str().unwrap_or("");
                assert!(msg.contains("enable_toolset") && msg.contains("sheet.createData"));
                Ok(())
            },
        }],
    )?;
    assert_eq!(list_prompts().len(), 7);
    Ok(())
}

#[test]
fn resources_read_supports_compact_query_controls() -> TestResult {
    let mut state = McpServerState::new();
    let xs: Vec<f64> = (-11..=0).map(f64::from).collect();
    let edits: Vec<Value> = xs
        .iter()
        .enumerate()
        .map(|(r, x)| json!({ "row": r, "col": 0, "subcol": 0, "value": 5.0 + 95.0 / (1.0 + 10.0_f64.powf(x - (-6.0))) }))
        .collect();
    run_command_steps(
        &mut state,
        &[
            ("sheet.createData", json!({ "sheet_id": "xy-q", "title": "XY Query", "kind": "xy", "rows": 12, "cols": 1 })),
            ("table.setXCells", json!({ "sheet_id": "xy-q", "values": xs })),
            ("table.setCells", json!({ "sheet_id": "xy-q", "edits": edits })),
            ("fit.run", json!({ "sheet_id": "fit-q", "source_sheet_id": "xy-q", "equation_id": "log_inhibitor_vs_response_4pl" })),
        ],
    )?;

    let doc = state.session().document();
    let sv: Value =
        serde_json::from_str(read_resource(doc, "sheet://xy-q?max_rows=5").map_err(|e| format!("{e}"))?[0].text.as_deref().ok_or("missing text")?)
            .map_err(|e| e.to_string())?;
    assert!(sv["csv_preview_truncated"] == json!(true) && sv["csv_preview"].as_str().is_some_and(|c| c.lines().count() <= 6));

    let rv: Value = serde_json::from_str(
        read_resource(doc, "result://fit-q?include_curves=false&tab_id=nonlinear_parameters").map_err(|e| format!("{e}"))?[0]
            .text
            .as_deref()
            .ok_or("missing text")?,
    )
    .map_err(|e| e.to_string())?;
    assert_eq!(
        (
            &rv["fitted_curves"][0]["points_omitted"],
            rv["fitted_curves"][0].get("points").is_none(),
            rv["tabs"].as_array().map(Vec::len),
            &rv["tabs"][0]["id"]
        ),
        (&json!(true), true, Some(1), &json!("nonlinear_parameters"))
    );
    assert!(read_resource(doc, "result://fit-q?bogus=1").is_err() && read_resource(doc, "result://fit-q?tab_id=nonexistent").is_err());

    let mut dense = ProjectDocument::new("Fit Study").map_err(|e| e.to_string())?;
    let mut rs =
        ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    rs.status = ResultStatus::UpToDate;
    rs.scalars.push(ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(0), value: 2.5, units: None });
    let num = |v: f64| ResultCell::Number { value: v, prefix: None, units: None };
    rs.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Val")],
        row_labels: vec![String::from("R1"), String::from("R2"), String::from("R3")],
        rows: vec![vec![num(1.0)], vec![num(2.0)], vec![num(3.0)]],
        footnotes: vec![String::from("note")],
    });
    rs.tabs.push(ResultTab {
        id: String::from("extra"),
        title: String::from("Extra"),
        kind: ResultTabKind::Residuals,
        column_headers: vec![String::from("Val")],
        row_labels: vec![String::from("E1")],
        rows: vec![vec![num(9.0)]],
        footnotes: Vec::new(),
    });
    rs.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: (0..500)
            .map(|i| CurveSamplePoint { x: f64::from(i), y: f64::from(i) * 2.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None })
            .collect(),
    });
    dense.add_result_sheet(rs).map_err(|e| e.to_string())?;
    let parsed: Value = serde_json::from_str(
        read_resource(&dense, "result://r1?include_curves=false&tab_id=summary&max_rows=2").map_err(|e| format!("{e}"))?[0]
            .text
            .as_deref()
            .ok_or("missing text")?,
    )
    .map_err(|e| e.to_string())?;
    assert_eq!(
        (
            parsed["tabs"].as_array().map(Vec::len),
            &parsed["tabs"][0]["id"],
            parsed["tabs"][0]["rows"].as_array().map(Vec::len),
            parsed["tabs"][0]["row_labels"].as_array().map(Vec::len)
        ),
        (Some(1), &json!("summary"), Some(2), Some(2))
    );
    assert_eq!(
        (
            &parsed["fitted_curves"][0]["points_count"],
            &parsed["fitted_curves"][0]["points_omitted"],
            parsed["fitted_curves"][0].get("points").is_none(),
            parsed.get("eliminated_outliers").is_some()
        ),
        (&json!(500), &json!(true), true, true)
    );
    assert!(matches!(read_resource(&dense, "result://r1?tab_id=does_not_exist"), Err(ResourceError::NotFound(_))));

    let res_b64 = encode_base64(serde_json::to_string(&json!({
        "id": "r1", "title": "Fit", "status": "UpToDate",
        "tabs": [{ "id": "summary", "title": "Summary", "column_headers": ["V"], "row_labels": ["R1", "R2", "R3"], "rows": [[1], [2], [3]], "footnotes": [] }, { "id": "residuals", "title": "Residuals", "column_headers": ["Res"], "row_labels": ["R1"], "rows": [[0.1]], "footnotes": [] }],
        "fitted_curves": [{ "data_set_index": 0, "equation_id": "linear", "converged": true, "ambiguous": false, "points": [{ "x": 0.0, "y": 1.0 }, { "x": 1.0, "y": 2.0 }] }]
    })).map_err(|e| e.to_string())?.as_bytes());
    let mut live = McpServerState::with_control_port(49808).map_err(|e| e.to_string())?.with_control_handler(move |method, params| match method {
        "state.snapshot" => Ok(json!({ "active_sheet_id": "d1" })),
        "doc.inspect" => match params.get("sheet_id").and_then(Value::as_str) {
            None => Ok(json!({ "title": "Live", "counts": { "total": 2 }, "data_sheets": [{ "id": "d1" }], "result_sheets": [{ "id": "r1", "scalars": [{ "key": "a" }] }], "graph_sheets": [{ "id": "g1", "spec": { "heavy": true } }] })),
            Some("d1") => Ok(json!({ "id": "d1", "section": "Data", "csv_preview": "X,Y\n1,10\n2,20\n3,30\n4,40" })),
            Some("r1") => Ok(json!({ "id": "r1", "section": "Results", "tabs_data": [{ "id": "summary", "rows": [[1], [2], [3]], "row_labels": ["a", "b", "c"] }, { "id": "residuals", "rows": [[0.1]], "row_labels": ["a"] }], "scalars_data": [{ "key": "k1" }, { "key": "k2" }, { "key": "k3" }] })),
            Some(other) => Err(format!("sheet `{other}` not found")),
        },
        "doc.export" => Ok(json!({ "data_base64": res_b64 })),
        _ => Err(format!("unexpected {method}")),
    });

    run_rpc_cases(
        &mut live,
        1,
        &[
            RpcCase {
                label: "live_sheet_max_rows",
                method: "resources/read",
                params: json!({ "uri": "sheet://d1?max_rows=2" }),
                expected_err_code: None,
                check: |r| {
                    let sv2: Value = serde_json::from_str(r["result"]["contents"][0]["text"].as_str().ok_or("text")?).map_err(|e| e.to_string())?;
                    assert_eq!((&sv2["csv_preview"], &sv2["csv_preview_truncated"]), (&json!("X,Y\n1,10\n2,20"), &json!(true)));
                    Ok(())
                },
            },
            RpcCase {
                label: "live_res_filtered",
                method: "resources/read",
                params: json!({ "uri": "result://r1?include_curves=false&tab_id=summary&max_rows=1" }),
                expected_err_code: None,
                check: |r| {
                    let rv2: Value = serde_json::from_str(r["result"]["contents"][0]["text"].as_str().ok_or("text")?).map_err(|e| e.to_string())?;
                    assert_eq!(
                        (
                            rv2["tabs"].as_array().map(Vec::len),
                            rv2["tabs"][0]["rows"].as_array().map(Vec::len),
                            &rv2["fitted_curves"][0]["points_omitted"],
                            &rv2["fitted_curves"][0]["points_count"]
                        ),
                        (Some(1), Some(1), &json!(true), &json!(2))
                    );
                    Ok(())
                },
            },
            RpcCase {
                label: "live_bad_tab",
                method: "resources/read",
                params: json!({ "uri": "result://r1?tab_id=missing" }),
                expected_err_code: Some(-32002),
                check: noop_check,
            },
        ],
    )?;

    let ov = call_compact_json_ok(&mut live, "doc_inspect", json!({ "sections": ["data"], "detail": "compact" }))?;
    assert!(ov["sheets"]["data"].is_array() && ov.get("graphs").is_none() && ov.get("analyses").is_none());
    let sf = call_compact_json_ok(&mut live, "doc_inspect", json!({ "sheet_id": "r1", "tab_id": "summary", "max_rows": 2, "max_scalars": 1 }))?;
    assert_eq!(
        (
            sf["section"].as_str(),
            sf["tabs"].as_array().map(Vec::len),
            sf["tabs"][0]["rows"].as_array().map(Vec::len),
            sf["scalars"].as_array().map(Vec::len),
            &sf["scalars_truncated"],
            sf["tab_ids"].as_array().map(Vec::len),
        ),
        (Some("analyses"), Some(1), Some(2), Some(1), &json!(true), Some(2))
    );
    Ok(())
}

fn call_tool_json(state: &mut McpServerState, id: u64, name: &str, args: Value) -> Value {
    dispatch_json_value(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } }), state)
        .expect("jsonrpc tools/call reply")
}

fn structured_error_code(resp: &Value) -> Option<String> {
    (resp.pointer("/result/isError") == Some(&json!(true)))
        .then(|| resp.pointer("/result/structuredContent/code").and_then(Value::as_str).map(str::to_owned))
        .flatten()
}

fn result_payload_json(resp: &Value) -> Value {
    assert_ne!(resp.pointer("/result/isError"), Some(&json!(true)), "unexpected error tool response: {resp}");
    if let Some(sc) = resp.pointer("/result/structuredContent")
        && !sc.is_null()
    {
        return sc.clone();
    }
    serde_json::from_str(resp.pointer("/result/content/0/text").and_then(Value::as_str).expect("tool text")).expect("tool json")
}

#[test]
fn fa_sec21_01_and_02_ui_metrics_schema_and_normalization() {
    let gui_tools = list_gui_tools();
    for tool_name in ["ui_pointer_gesture", "ui_inspect"] {
        let def = gui_tools.iter().find(|t| t.name == tool_name).expect("gui tool definition");
        let metrics = &def.input_schema["properties"]["metrics"];
        assert_eq!((&metrics["type"], &metrics["additionalProperties"]), (&json!("object"), &json!(false)));
        let props = metrics["properties"].as_object().expect("metrics properties object");
        for key in ["logical_width", "logical_height", "scale_factor", "width_px", "height_px"] {
            assert!(props.contains_key(key), "{tool_name} missing `{key}`");
        }
    }

    let (host, calls) = RecordingGuiHost::new();
    let mut state = McpServerState::with_gui_host(Box::new(host));
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "gesture_px",
                tool: "ui_pointer_gesture",
                args: json!({ "action": "click", "x": 120.0, "y": 80.0, "metrics": { "width_px": 1200.0, "height_px": 800.0, "scale_factor": 2.0 } }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "inspect_px",
                tool: "ui_inspect",
                args: json!({ "scope": "workspace", "include_bounds": true, "metrics": { "width_px": 1024.0, "height_px": 768.0 } }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "inspect_canon",
                tool: "ui_inspect",
                args: json!({ "metrics": { "logical_width": 1440.0, "logical_height": 900.0, "scale_factor": 1.5 } }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
        ],
    )
    .expect("valid metrics");

    let recorded = calls.lock_or_recover().expect("lock recorded");
    assert_eq!(recorded.len(), 3);
    assert_eq!(
        recorded[0],
        (
            String::from("ui.pointer_gesture"),
            json!({ "action": "click", "x": 120.0, "y": 80.0, "metrics": { "logical_width": 1200.0, "logical_height": 800.0, "scale_factor": 2.0 } })
        )
    );
    assert_eq!(
        recorded[1],
        (
            String::from("ui.inspect"),
            json!({ "scope": "workspace", "include_bounds": true, "metrics": { "logical_width": 1024.0, "logical_height": 768.0 } })
        )
    );
    assert_eq!(
        recorded[2],
        (String::from("ui.inspect"), json!({ "metrics": { "logical_width": 1440.0, "logical_height": 900.0, "scale_factor": 1.5 } }))
    );
    drop(recorded);

    for bad_metrics in [
        json!("not-an-object"),
        json!({ "logical_width": 1200.0, "width_px": 900.0, "logical_height": 800.0 }),
        json!({ "width_px": "1200" }),
        json!({ "logical_width": 0.0, "logical_height": 800.0 }),
        json!({ "logical_width": 1200.0, "logical_height": -1.0 }),
        json!({ "logical_width": 1200.0, "logical_height": 800.0, "scale_factor": 0.0 }),
        json!({ "logical_width": 1200.0, "logical_height": 800.0, "dpi": 150 }),
    ] {
        for (tool, args) in [
            ("ui_pointer_gesture", json!({ "action": "click", "x": 10.0, "y": 10.0, "metrics": bad_metrics.clone() })),
            ("ui_inspect", json!({ "metrics": bad_metrics.clone() })),
        ] {
            let res = call_tool(&mut state, tool, args);
            assert!(
                matches!(&res, Err(curvebook_mcp::ToolCallError::InvalidParams(_))) || matches!(&res, Ok(ok) if ok.is_error),
                "{tool} accepted {bad_metrics}: {res:?}"
            );
        }
    }
    assert_eq!(calls.lock_or_recover().expect("lock calls").len(), 3, "invalid metrics must not forward to GUI host");
}

#[test]
fn fa_sec21_03_headless_doc_inspect_and_resource_bounding() {
    let mut doc = ProjectDocument::new("Large Sheet Preview Audit").expect("new doc");
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 250).expect("xy table");
    xy.data_sets[0].title = format!("LongSeries_{}", "X".repeat(320));
    for r in 0..250 {
        xy.x_cells[r][0] = Cell::number(r as f64);
        xy.data_sets[0].cells[r][0] = Cell::text(format!("val_{r:03}_{}", "V".repeat(400)));
    }
    doc.add_data_sheet(DataSheet::new("big_data", "Big Data Table", TableArchetype::Xy(xy)).expect("big_ds")).expect("add");

    let mut result =
        ResultSheet::new(AnalysisSpec::new("big_result", "big_data", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec"))
            .expect("rs");
    result.status = ResultStatus::UpToDate;
    result.tabs.push(ResultTab {
        id: String::from("tab_rows"),
        title: String::from("Many Rows"),
        kind: ResultTabKind::MainSummary,
        column_headers: (0..10).map(|c| format!("C{c}")).collect(),
        row_labels: (0..180).map(|r| format!("R{r}")).collect(),
        rows: (0..180).map(|r| (0..10).map(|c| ResultCell::Number { value: (r * 10 + c) as f64, prefix: None, units: None }).collect()).collect(),
        footnotes: vec![],
    });
    result.tabs.push(ResultTab {
        id: String::from("tab_cols"),
        title: String::from("Many Cols"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: (0..80).map(|c| format!("WideCol{c}")).collect(),
        row_labels: (0..25).map(|r| format!("Row{r}")).collect(),
        rows: (0..25).map(|r| (0..80).map(|c| ResultCell::Number { value: (r * 80 + c) as f64, prefix: None, units: None }).collect()).collect(),
        footnotes: vec![],
    });
    for t in 2..35 {
        result.tabs.push(ResultTab {
            id: format!("tab_{t}"),
            title: format!("Extra {t}"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("K"), String::from("V")],
            row_labels: vec![format!("row_{t}")],
            rows: vec![vec![ResultCell::Text(format!("k{t}")), ResultCell::Number { value: t as f64, prefix: None, units: None }]],
            footnotes: vec![],
        });
    }
    for c in 0..150 {
        result.checklist.push(ChecklistItem {
            assumption: format!("Check #{c}"),
            status: ChecklistStatus::Pass,
            diagnostic_metric: None,
            explanation: String::from("ok"),
            remediation: None,
        });
    }
    for s in 0..2200 {
        result.scalars.push(ResultScalarEntry { key: format!("scalar_{s:04}"), data_set_index: None, value: s as f64, units: None });
    }
    doc.add_result_sheet(result).expect("add big_result");

    let mut state = McpServerState::from_session(Session::from_document(doc));
    let data_json = result_payload_json(&call_tool_json(&mut state, 1, "doc_inspect", json!({ "sheet_id": "big_data", "include_cells": true })));
    let csv_preview = data_json["csv_preview"].as_str().expect("csv_preview");
    assert_eq!((&data_json["rows"], &data_json["csv_preview_truncated"]), (&json!(250), &json!(true)));
    assert!(csv_preview.len() <= 65_536 && csv_preview.lines().count() <= 101);

    let res_json = result_payload_json(&call_tool_json(&mut state, 2, "doc_inspect", json!({ "sheet_id": "big_result", "include_cells": true })));
    let res_read =
        dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/read", "params": { "uri": "sheet://big_result" } }), &mut state)
            .expect("reply");
    let res_res_json: Value = serde_json::from_str(res_read["result"]["contents"][0]["text"].as_str().expect("text")).expect("json");
    assert_eq!(res_json["tabs_count"], json!(35));
    for payload in [&res_json, &res_res_json] {
        let tabs = payload["tabs"].as_array().expect("tabs array");
        assert_eq!((&payload["tabs_truncated"], tabs.len()), (&json!(true), 32));
        assert!(
            tabs[0]["rows"].as_array().map(Vec::len).unwrap_or(999) <= 100 && tabs[1]["column_headers"].as_array().map(Vec::len).unwrap_or(999) <= 64
        );
        assert_eq!(
            (
                &payload["checklist_truncated"],
                payload["checklist"].as_array().map(Vec::len),
                &payload["scalars_truncated"],
                payload["scalars"].as_array().map(Vec::len)
            ),
            (&json!(true), Some(128), &json!(true), Some(2048))
        );
    }

    let summary_json = result_payload_json(&call_tool_json(&mut state, 4, "doc_inspect", json!({})));
    let summaries = summary_json["analyses"].as_array().expect("analyses summary");
    assert_eq!(
        (summaries.len(), &summaries[0]["tabs_count"], &summaries[0]["scalars_truncated"], summaries[0]["scalars"].as_array().map(Vec::len)),
        (1, &json!(35), &json!(true), Some(2048))
    );
    // CB-1128: `max_scalars` also bounds `variables.result_scalars`, which used to copy every
    // scalar of every result sheet into the overview with no cap or truncation flag.
    let vars = &summary_json["variables"];
    assert_eq!(
        (vars["result_scalars"].as_array().map(Vec::len), &vars["result_scalars_truncated"], &vars["result_scalars_count"]),
        (Some(2048), &json!(true), &json!(2200))
    );
    let small_json = result_payload_json(&call_tool_json(&mut state, 5, "doc_inspect", json!({ "max_scalars": 3 })));
    assert_eq!(small_json["variables"]["result_scalars"].as_array().map(Vec::len), Some(3));
    assert_eq!(small_json["analyses"][0]["scalars"].as_array().map(Vec::len), Some(3));
}

#[test]
fn fa_sec21_04_live_report_import_uses_path_for_prism_and_pzfx() {
    let dir = TempDir::new("live-import-path").unwrap();
    let (pzfx_path, archive_file) = (dir.child("assay.pzfx"), dir.child("bundle.prism"));
    fs::write(&pzfx_path, r#"<PrismFile><Title>Cleanroom Enzyme Assay</Title><TableSequence><Table ID="tbl1" TableType="XY"><Title>Michaelis Data</Title><XColumn><Title>Substrate</Title><Subcolumn><d>1</d><d>5</d><d>10</d></Subcolumn></XColumn><YColumn><Title>Velocity</Title><Subcolumn><d>4.2</d><d>14.1</d><d>21.3</d></Subcolumn></YColumn></Table></TableSequence></PrismFile>"#).expect("write pzfx");

    let mut zw = ZipWriter::new();
    zw.add_file("manifest.json", br#"{"title":"Archive","sheets":[{"id":"dose","title":"Dose","kind":"xy","csv_path":"tables/dose.csv"}]}"#.to_vec())
        .expect("zip manifest");
    zw.add_file("tables/dose.csv", b"Dose,Response\n-8,5\n-6,50\n-4,95\n".to_vec()).expect("zip table");
    fs::write(&archive_file, zw.finish().expect("finish zip")).expect("write zip archive");

    let recorded: RecordedCalls = Arc::new(curvebook_platform::sync::Mutex::named("test.live_report", Vec::new()));
    let rec = Arc::clone(&recorded);
    let mut live_state = McpServerState::with_control_port(49777).expect("with_control_port").with_control_handler(move |method, params| {
        rec.lock_or_recover().expect("lock").push((method.to_string(), params.clone()));
        match method {
            "ping" => Ok(json!({ "pong": true })),
            "engine.execute" => Ok(json!({ "command_id": params["command_id"], "ok": true })),
            "command.batch" => Ok(json!({ "ok": true, "results": params["commands"].as_array().map(Vec::len).unwrap_or(0) })),
            other => Err(format!("unexpected method {other}")),
        }
    });

    let _ = result_payload_json(&call_tool_json(
        &mut live_state,
        1,
        "open_file",
        json!({ "path": pzfx_path.display().to_string(), "sheet_id": "custom_pzfx", "append": true }),
    ));
    let _ = result_payload_json(&call_tool_json(&mut live_state, 2, "open_file", json!({ "path": archive_file.display().to_string() })));

    let calls = recorded.lock_or_recover().expect("lock recorded");
    let exec_calls: Vec<&Value> = calls.iter().filter(|(m, _)| m == "engine.execute").map(|(_, p)| p).collect();
    let batch_calls: Vec<&Value> = calls.iter().filter(|(m, _)| m == "command.batch").map(|(_, p)| p).collect();
    assert_eq!((exec_calls.len(), batch_calls.len()), (1, 1));
    assert_eq!((&exec_calls[0]["command_id"], &exec_calls[0]["params"]["merge"]), (&json!("table.importPzfx"), &json!(true)));
    assert!(exec_calls[0]["params"].get("path").and_then(Value::as_str).is_some() && exec_calls[0]["params"].get("xml").is_none());
    let archive_step = &batch_calls[0]["commands"][1];
    assert_eq!((&archive_step["command"], &archive_step["params"]["merge"]), (&json!("table.importPrism"), &json!(false)));
    assert!(archive_step["params"].get("path").and_then(Value::as_str).is_some() && archive_step["params"].get("archive_base64").is_none());
}

#[test]
fn fa_sec21_05_reject_unknown_args_on_all_18_builtin_tools() {
    let dir = TempDir::new("unknown-args").unwrap();
    let sample_csv = dir.child("sample.csv");
    fs::write(&sample_csv, "X,Y\n1,2\n3,4\n").expect("write csv");

    let (gui_host, gui_calls) = RecordingGuiHost::new();
    let mut state = McpServerState::with_workdir(&dir.path).expect("with_workdir");
    state.set_gui_host(Some(Box::new(gui_host)));
    call_ok_json(&mut state, "enable_toolset", json!({ "group": "gui" })).expect("enable gui toolset");

    let listed = curvebook_mcp::list_tools_for_state(&state);
    for name in [
        "doc_inspect",
        "open_file",
        "save_file",
        "render_preview",
        "export",
        "command_list",
        "command_run",
        "command_batch",
        "list_toolsets",
        "enable_toolset",
    ]
    .into_iter()
    .chain(GUI_TOOL_NAMES)
    {
        assert!(listed.iter().any(|t| t.name == name), "missing tool `{name}`");
    }

    for (idx, (name, args)) in [
        ("doc_inspect", json!({ "unexpected": true })),
        ("open_file", json!({ "path": sample_csv.display().to_string(), "unexpected": 1 })),
        ("save_file", json!({ "path": "out.curvebook", "unexpected": 1 })),
        ("render_preview", json!({ "target": "document", "unexpected": 1 })),
        ("export", json!({ "path": "out.csv", "format": "csv", "unexpected": 1 })),
        ("command_list", json!({ "unexpected": "x" })),
        ("command_run", json!({ "command_id": "sheet.select", "unexpected": true })),
        ("command_batch", json!({ "commands": [], "unexpected": true })),
        ("command_batch", json!({ "commands": [{ "command_id": "sheet.createData", "parameters": { "sheet_id": "mine", "kind": "column" } }] })),
        ("list_toolsets", json!({ "unexpected": true })),
        ("enable_toolset", json!({ "group": "stats", "unexpected": true })),
        ("ui_inspect", json!({ "scope": "window", "unexpected": true })),
        ("ui_screenshot", json!({ "target": "workspace", "format": "png", "unexpected": true })),
        ("ui_pointer_gesture", json!({ "action": "click", "x": 1.0, "y": 2.0, "unexpected": true })),
        ("ui_type_text", json!({ "text": "abc", "unexpected": true })),
        ("ui_press_key", json!({ "key": "Enter", "unexpected": true })),
        ("ui_invoke_menu", json!({ "command_id": "file.new", "unexpected": true })),
        ("ui_switch_tab", json!({ "tab": "graphs", "unexpected": true })),
        ("ui_press_key", json!({ "key": "Enter", "modifiers": { "shift": true, "bogus": true } })),
    ]
    .into_iter()
    .enumerate()
    {
        let resp = call_tool_json(&mut state, (idx + 1) as u64, name, args);
        assert!(resp["error"]["code"] == json!(-32602) || structured_error_code(&resp).as_deref() == Some("bad_input"), "{name}: {resp}");
    }

    let (hidden_host, _) = RecordingGuiHost::new();
    let mut non_gui = McpServerState::with_gui_host(Box::new(hidden_host));
    let hidden_gui = call_tool_json(&mut non_gui, 100, "ui_inspect", json!({ "bogus": 1 }));
    assert!(hidden_gui["error"].is_object() || structured_error_code(&hidden_gui).is_some());
    assert!(gui_calls.lock_or_recover().expect("lock gui_calls").is_empty(), "rejected GUI requests must never reach host");
}

#[test]
fn fa_sec04_04_csv_export_fails_closed_on_failed_result_sheet() {
    let dir = TempDir::new("failed-result-csv").unwrap();
    let mut doc = ProjectDocument::new("Failed Result Sheet Audit").expect("new doc");
    doc.add_data_sheet(DataSheet::new("data_tbl", "Data", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy"))).expect("ds"))
        .expect("add");
    let mut failed_res =
        ResultSheet::new(AnalysisSpec::new("failed_res", "data_tbl", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("analysis"))
            .expect("rs");
    failed_res.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("insufficient replicates") };
    failed_res.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Mean"), String::from("SD")],
        row_labels: vec![String::from("Row1")],
        rows: vec![vec![ResultCell::Number { value: 1.5, prefix: None, units: None }, ResultCell::Number { value: 0.7, prefix: None, units: None }]],
        footnotes: vec![],
    });
    doc.add_result_sheet(failed_res).expect("add failed_res");

    let mut state = McpServerState::from_session(Session::from_document(doc));
    state.set_workdir(Some(&dir.path)).expect("workdir");

    for (id, file, args) in [
        (1, "default.csv", json!({ "path": "default.csv", "format": "csv", "sheet_id": "failed_res" })),
        (2, "tab.csv", json!({ "path": "tab.csv", "format": "csv", "sheet_id": "failed_res", "tab_id": "summary" })),
        (3, "tidy.csv", json!({ "path": "tidy.csv", "format": "csv", "sheet_id": "failed_res", "tidy": true })),
        (4, "explicit.csv", json!({ "path": "explicit.csv", "format": "csv", "sheet_id": "failed_res", "tab_id": "summary", "tidy": false })),
    ] {
        let resp = call_tool_json(&mut state, id, "export", args);
        assert_eq!(resp["result"]["isError"], json!(true), "export to {file} must fail: {resp}");
        assert!(!dir.child(file).exists(), "failed ResultSheet export must not create {file}");
    }
}

#[test]
fn r45_mcp_robust_fit_renders_not_applicable_status_and_rsdr() {
    fn rpc_matching(state: &mut McpServerState, req: &Value) -> Value {
        let input = super::common::frame_cl(req).unwrap();
        let mut output = Vec::new();
        curvebook_mcp::serve(&mut std::io::Cursor::new(input), &mut output, state).unwrap();
        super::common::decode_cl_frames(&output).unwrap().into_iter().find(|r| r.get("id") == req.get("id")).unwrap()
    }
    let mut state = McpServerState::new();
    rpc_matching(
        &mut state,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "enable_toolset", "arguments": { "groups": ["table", "analysis"] } } }),
    );
    for (id, cmd, params) in [
        (
            2,
            "sheet.createData",
            json!({ "sheet_id": "xy-1", "title": "Decay", "kind": "xy", "rows": 7, "cols": 1, "replicates": 1, "auto_graph": false }),
        ),
        (
            3,
            "table.setXCells",
            json!({ "sheet_id": "xy-1", "edits": [{ "row": 0, "value": 0.0 }, { "row": 1, "value": 1.0 }, { "row": 2, "value": 2.0 }, { "row": 3, "value": 4.0 }, { "row": 4, "value": 8.0 }, { "row": 5, "value": 12.0 }] }),
        ),
        (
            4,
            "table.setCells",
            json!({ "sheet_id": "xy-1", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 100.0 }, { "row": 1, "col": 0, "subcol": 0, "value": 74.1 }, { "row": 2, "col": 0, "subcol": 0, "value": 54.9 }, { "row": 3, "col": 0, "subcol": 0, "value": 30.1 }, { "row": 4, "col": 0, "subcol": 0, "value": 9.1 }, { "row": 5, "col": 0, "subcol": 0, "value": 2.7 }, { "row": 6, "col": 0, "subcol": 0, "value": 50.0 }] }),
        ),
    ] {
        first_text_json(&rpc_matching(&mut state, &json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "command_run", "arguments": { "command_id": cmd, "params": params } } }))["result"]).unwrap();
    }

    let fit_cmd = first_text_json(&rpc_matching(
        &mut state,
        &json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "command_run", "arguments": { "command_id": "fit.run", "params": { "sheet_id": "fit-robust", "source_sheet_id": "xy-1", "kind": "one_phase_decay", "method": "robust", "confidence_bands": true, "prediction_bands": true, "emit_covariance_tab": true, "interpolate_unknowns": true, "comparison": { "method": "f_test", "alternative_equation_id": "straight_line" } } } } }),
    )["result"]).unwrap();
    assert_eq!(fit_cmd["payload"]["inference_availability"], json!("NotApplicableInRobustMode"));
    assert!(fit_cmd["payload"]["scalars"]["RSDR"]["value"].as_f64().is_some_and(f64::is_finite));

    let inspected = first_text_json(&rpc_matching(&mut state, &json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": { "name": "doc_inspect", "arguments": { "sheet_id": "fit-robust", "include_cells": true } } }))["result"]).unwrap();
    assert_eq!(inspected["inference_availability"], json!("NotApplicableInRobustMode"));
    let tabs_str = serde_json::to_string(&inspected["tabs"]).unwrap();
    assert!(tabs_str.contains("Not applicable") && tabs_str.contains("NotApplicableInRobustMode"));
    assert!(!inspected["tabs"].as_array().unwrap().iter().any(|t| t["id"] == "nonlinear_covariance"));

    for (id, uri, expected_text) in [(7, "sheet://fit-robust", false), (8, "result://fit-robust", true)] {
        let reply = rpc_matching(&mut state, &json!({ "jsonrpc": "2.0", "id": id, "method": "resources/read", "params": { "uri": uri } }));
        let text = reply["result"]["contents"][0]["text"].as_str().unwrap();
        if expected_text {
            assert!(text.contains("\"Not applicable\"") && text.contains("NotApplicableInRobustMode"));
        } else {
            let val: Value = serde_json::from_str(text).unwrap();
            assert_eq!(val["inference_availability"], json!("NotApplicableInRobustMode"));
            assert!(val["scalars"].as_array().unwrap().iter().any(|s| s["key"] == "RSDR"));
        }
    }
}

#[test]
fn cb092_to_cb096_truncation_live_batch_gui_gate_prompts_and_inspect_filters() -> TestResult {
    // CB-094: GUI tools stay non-callable when gui toolset is disabled, and toggle with enable_toolset.
    let mut gated =
        McpServerState::with_control_port(49911)?.with_control_handler(|method, _params| Ok(json!({ "menu_invoked": method == "ui.invoke_menu" })));
    assert!(
        matches!(call_tool(&mut gated, "ui_invoke_menu", json!({ "command_id": "file.new" })), Err(curvebook_mcp::ToolCallError::UnknownTool(_))),
        "ui_invoke_menu must fail while gui toolset is disabled"
    );
    call_ok_json(&mut gated, "enable_toolset", json!({ "group": "gui", "enabled": true }))?;
    let gui_ok = call_ok_json(&mut gated, "ui_invoke_menu", json!({ "command_id": "file.new" }))?;
    assert_eq!(gui_ok["menu_invoked"], json!(true));
    call_ok_json(&mut gated, "enable_toolset", json!({ "group": "gui", "enabled": false }))?;
    assert!(
        matches!(call_tool(&mut gated, "ui_invoke_menu", json!({ "command_id": "file.new" })), Err(curvebook_mcp::ToolCallError::UnknownTool(_))),
        "ui_invoke_menu must reject again after explicit disable"
    );

    // CB-095: prompts/get rejects unknown keys and invalid enum values with -32602.
    let mut prompt_state = McpServerState::new();
    run_rpc_cases(
        &mut prompt_state,
        10,
        &[
            RpcCase {
                label: "bad_paired_val",
                method: "prompts/get",
                params: json!({ "name": "choose_two_group_test", "arguments": { "paired": "yes", "parametric": "true" } }),
                expected_err_code: Some(-32602),
                check: noop_check,
            },
            RpcCase {
                label: "unknown_prompt_key",
                method: "prompts/get",
                params: json!({ "name": "choose_two_group_test", "arguments": { "sheet": "col-1" } }),
                expected_err_code: Some(-32602),
                check: noop_check,
            },
            RpcCase {
                label: "bad_response_type",
                method: "prompts/get",
                params: json!({ "name": "dose_response_curve_fit", "arguments": { "response_type": "inverse_agonist" } }),
                expected_err_code: Some(-32602),
                check: noop_check,
            },
            RpcCase {
                label: "bad_export_format",
                method: "prompts/get",
                params: json!({ "name": "publication_figure_checklist", "arguments": { "target_format": "bmp" } }),
                expected_err_code: Some(-32602),
                check: noop_check,
            },
        ],
    )?;

    // CB-092 + CB-096: result:// truncation flags + total_rows, and inapplicable doc_inspect / sheet:// params rejected.
    let mut doc = ProjectDocument::new("CB-092/096").map_err(|e| e.to_string())?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5).map_err(|e| e.to_string())?;
    for r in 0..5 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number((r * 2) as f64);
    }
    doc.add_data_sheet(DataSheet::new("d-1", "Data", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut rs = ResultSheet::new(
        AnalysisSpec::new("r-1", "d-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let num = |v: f64| ResultCell::Number { value: v, prefix: None, units: None };
    rs.tabs.push(ResultTab {
        id: String::from("big"),
        title: String::from("Big"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Val")],
        row_labels: (0..6).map(|i| format!("r{i}")).collect(),
        rows: (0..6).map(|i| vec![num(i as f64)]).collect(),
        footnotes: vec![],
    });
    rs.tabs.push(ResultTab {
        id: String::from("small"),
        title: String::from("Small"),
        kind: ResultTabKind::Residuals,
        column_headers: vec![String::from("Val")],
        row_labels: vec![String::from("r0")],
        rows: vec![vec![num(1.0)]],
        footnotes: vec![],
    });
    doc.add_result_sheet(rs).map_err(|e| e.to_string())?;

    let trunc: Value =
        serde_json::from_str(read_resource(&doc, "result://r-1?max_rows=2").map_err(|e| format!("{e}"))?[0].text.as_deref().ok_or("missing text")?)
            .map_err(|e| e.to_string())?;
    assert_eq!(trunc["tabs_truncated"], json!(true));
    assert_eq!(
        (&trunc["tabs"][0]["truncated"], &trunc["tabs"][0]["total_rows"], trunc["tabs"][0]["rows"].as_array().map(Vec::len)),
        (&json!(true), &json!(6), Some(2))
    );
    assert!(trunc["tabs"][1].get("truncated").is_none() && trunc["tabs"][1].get("total_rows").is_none());

    assert!(matches!(read_resource(&doc, "sheet://d-1?tab_id=zzz"), Err(ResourceError::InvalidUri(_))));
    assert!(matches!(read_resource(&doc, "sheet://d-1?include_curves=true"), Err(ResourceError::InvalidUri(_))));

    let mut inspect_state = McpServerState::from_session(Session::from_document(doc));
    run_tool_cases(
        &mut inspect_state,
        &[
            ToolCallCase {
                label: "overview_tab_id",
                tool: "doc_inspect",
                args: json!({ "tab_id": "big" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "overview_max_rows",
                tool: "doc_inspect",
                args: json!({ "max_rows": 5 }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "data_tab_id",
                tool: "doc_inspect",
                args: json!({ "sheet_id": "d-1", "tab_id": "no-such-tab" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "data_max_scalars",
                tool: "doc_inspect",
                args: json!({ "sheet_id": "d-1", "max_scalars": 5 }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
        ],
    )?;

    // CB-093: live non-atomic command_batch failure preserves completed step outcomes alongside error.
    let listener = match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => return Ok(()),
        Err(err) => return Err(format!("bind loopback: {err}")),
    };
    let port = listener.local_addr().map_err(|e| format!("local_addr: {e}"))?.port();
    let handle = std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Write};
        if let Ok((mut stream, _)) = listener.accept() {
            let mut line = String::new();
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let _ = reader.read_line(&mut line);
            let req: Value = serde_json::from_str(&line).unwrap_or_else(|_| json!({}));
            let req_id = req.get("id").cloned().unwrap_or(json!(1));
            let resp = json!({
                "id": req_id,
                "ok": false,
                "error": "batch step 1 (table.setCells) failed (rolled_back=false): sheet missing",
                "error_detail": {
                    "code": "NOT_FOUND",
                    "message": "batch step 1 (table.setCells) failed (rolled_back=false): sheet missing",
                    "details": {
                        "failed_index": 1,
                        "failed_command_id": "table.setCells",
                        "completed_steps": 1,
                        "rolled_back": false,
                        "completed_results": [
                            { "index": 0, "command": "sheet.createData", "result": { "mutated": true, "created_sheets": ["b1"], "payload": { "sheet_id": "b1" } } }
                        ]
                    }
                }
            });
            let _ = writeln!(stream, "{resp}");
        }
    });
    let mut live_batch = McpServerState::with_control_port(port)?;
    let batch_res = call_tool(
        &mut live_batch,
        "command_batch",
        json!({
            "atomic": false,
            "commands": [
                { "command_id": "sheet.createData", "params": { "sheet_id": "b1", "kind": "column" } },
                { "command_id": "table.setCells", "params": { "sheet_id": "missing", "edits": [] } }
            ]
        }),
    )
    .map_err(|e| format!("{e}"))?;
    let _ = handle.join();
    assert!(batch_res.is_error);
    let sc = batch_res.structured_content.ok_or("missing structured_content")?;
    let results = sc["results"].as_array().ok_or("missing results")?;
    assert_eq!(
        (
            sc["completed"].as_u64(),
            results.len(),
            &results[0]["index"],
            &results[0]["ok"],
            &results[0]["outcome"]["payload"]["sheet_id"],
            &results[1]["index"],
            &results[1]["ok"],
        ),
        (Some(1), 2, &json!(0), &json!(true), &json!("b1"), &json!(1), &json!(false))
    );
    Ok(())
}

#[test]
fn bounded_tool_results_command_batch_and_resources_enforce_mcp_budgets() -> TestResult {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, CurveSamplePoint, DescriptiveSpec, FittedCurveOverlay, ProjectDocument, ResultSheet};
    use curvebook_engine::Session;
    use curvebook_mcp::{McpServerState, ToolCallResult, call_tool, dispatch_json_value};

    // 1. CB-343: ToolCallResult::ok_json_bounded matches exact serialized wire length, rejects
    // quote-escaping wire overflow even when raw JSON fits max_raw_bytes, and into_value() equals to_value().
    let quote_heavy = json!({ "q": "\"".repeat(200) });
    let exact_res = ToolCallResult::ok_json_value(quote_heavy.clone()).map_err(|e| format!("{e}"))?;
    assert_eq!(exact_res.clone().into_value(), serde_json::to_value(&exact_res).map_err(|e| format!("{e}"))?);
    let exact_wire_len = serde_json::to_vec(&exact_res).map_err(|e| format!("{e}"))?.len();
    let raw_len = serde_json::to_vec(&quote_heavy).map_err(|e| format!("{e}"))?.len();
    assert!(exact_wire_len > raw_len * 2 + 100, "quote escaping must expand wire size beyond 2x raw");
    assert!(ToolCallResult::ok_json_bounded(quote_heavy.clone(), raw_len, exact_wire_len).map_err(|e| format!("{e}"))?.is_some());
    assert!(
        ToolCallResult::ok_json_bounded(quote_heavy.clone(), raw_len, exact_wire_len - 1).map_err(|e| format!("{e}"))?.is_none(),
        "ok_json_bounded must reject 1 byte over exact wire-escaped budget"
    );
    assert!(
        ToolCallResult::ok_json_bounded(quote_heavy, raw_len - 1, exact_wire_len + 1024).map_err(|e| format!("{e}"))?.is_none(),
        "ok_json_bounded must also reject 1 byte over max_raw_bytes"
    );

    // 2. CB-309 + CB-287: live command_run, direct enabled command tool, and live command_batch (atomic & non-atomic)
    // enforce byte budgets and return structured ResourceLimit errors instead of transport -32603 overflow.
    let huge_str = "x".repeat(curvebook_engine::services::MAX_BATCH_OUTCOME_BYTES + 1024);
    let huge_run = huge_str.clone();
    let mut live_cmd = McpServerState::with_control_port(49872).map_err(|e| e.to_string())?.with_control_handler(move |method, _params| {
        if method == "command.batch" {
            Ok(json!({ "results": [{ "index": 0, "command": "project.inspect", "result": { "blob": huge_run } }] }))
        } else {
            Ok(json!({ "command_id": "table.exportCsv", "mutated": false, "payload": { "csv": huge_run } }))
        }
    });
    let _ = call_tool(&mut live_cmd, "enable_toolset", json!({ "group": "table" })).map_err(|e| format!("{e}"))?;

    let run_res = call_tool(&mut live_cmd, "command_run", json!({ "command_id": "table.exportCsv", "params": { "sheet_id": "d1" } }))
        .map_err(|e| format!("{e}"))?;
    assert!(run_res.is_error, "oversized command_run must return ResourceLimit");
    assert_eq!(run_res.structured_content.as_ref().and_then(|v| v.get("code")), Some(&json!("resource_limit")));

    let direct_res = call_tool(&mut live_cmd, "table_export_csv", json!({ "sheet_id": "d1" })).map_err(|e| format!("{e}"))?;
    assert!(direct_res.is_error, "oversized direct command tool must return ResourceLimit");
    assert_eq!(direct_res.structured_content.as_ref().and_then(|v| v.get("code")), Some(&json!("resource_limit")));

    for atomic in [false, true] {
        let batch_res =
            call_tool(&mut live_cmd, "command_batch", json!({ "atomic": atomic, "commands": [{ "command_id": "project.inspect", "params": {} }] }))
                .map_err(|e| format!("{e}"))?;
        assert!(batch_res.is_error, "oversized live command_batch (atomic={atomic}) must return ResourceLimit");
        assert_eq!(batch_res.structured_content.as_ref().and_then(|v| v.get("code")), Some(&json!("resource_limit")));
    }

    // 3. CB-309: headless result:// resource exceeding MAX_INLINE_EXPORT_BYTES returns structured ResourceLimit
    // with query-parameter remediation, while `?include_curves=false` succeeds.
    let mut doc = ProjectDocument::new("Large Result Resource").map_err(|e| e.to_string())?;
    let spec = AnalysisSpec::new("res-big", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).map_err(|e| e.to_string())?;
    let mut rs = ResultSheet::new(spec).map_err(|e| e.to_string())?;
    let points: Vec<CurveSamplePoint> = (0..120_000)
        .map(|i| CurveSamplePoint {
            x: i as f64 * 0.01,
            y: (i as f64 * 0.01).sin(),
            ci_lower: Some(0.0),
            ci_upper: Some(1.0),
            pred_lower: None,
            pred_upper: None,
        })
        .collect();
    rs.fitted_curves.push(FittedCurveOverlay { data_set_index: 0, equation_id: String::from("linear"), points, converged: true, ambiguous: false });
    doc.add_result_sheet(rs).map_err(|e| e.to_string())?;
    let mut state = McpServerState::from_session(Session::from_document(doc));
    let _ = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), &mut state);

    let full_reply =
        dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/read", "params": { "uri": "result://res-big" } }), &mut state)
            .ok_or("missing result resource reply")?;
    assert_eq!(full_reply["error"]["data"]["code"], json!("resource_limit"), "expected resource_limit: {full_reply}");
    assert!(
        full_reply["error"]["data"]["remediation"].as_str().is_some_and(|r| r.contains("include_curves=false")),
        "remediation must advise include_curves=false: {full_reply}"
    );

    let compact_reply = dispatch_json_value(
        json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/read", "params": { "uri": "result://res-big?include_curves=false" } }),
        &mut state,
    )
    .ok_or("missing filtered result resource reply")?;
    assert!(compact_reply.get("error").is_none(), "filtered result:// must succeed: {compact_reply}");

    // 4. CB-309: live result:// and graph:// reject oversized data_base64 BEFORE decoding.
    let bad_oversized_b64 = "!".repeat((curvebook_mcp::MAX_INLINE_EXPORT_BYTES / 3 + 3) * 4);
    let mut live_res =
        McpServerState::with_control_port(49873).map_err(|e| e.to_string())?.with_control_handler(move |method, params| match method {
            "doc.inspect" => {
                let sec = if params["sheet_id"] == "g1" { "graphs" } else { "results" };
                Ok(json!({ "section": sec }))
            }
            "doc.export" => Ok(json!({ "data_base64": bad_oversized_b64 })),
            other => panic!("unexpected live control method: {other}"),
        });
    let _ = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), &mut live_res);

    for (uri, hint) in [("result://r1", "include_curves=false"), ("graph://g1?format=png", "dpi"), ("graph://g1?format=svg", "output_path")] {
        let reply = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 9, "method": "resources/read", "params": { "uri": uri } }), &mut live_res)
            .ok_or("missing live resource reply")?;
        assert_eq!(reply["error"]["data"]["code"], json!("resource_limit"), "{uri}: {reply}");
        assert!(reply["error"]["data"]["remediation"].as_str().is_some_and(|r| r.contains(hint)), "{uri}: remediation missing `{hint}`: {reply}");
    }

    // 5. CB-287 + CB-343: quote-heavy payload whose raw CommandOutcome fits under 7 MiB
    // (`MAX_BATCH_OUTCOME_BYTES`) but whose double-serialized wire ToolCallResult exceeds 16 MiB
    // must return structured ResourceLimit in both headless `command_run` and `atomic: true` `command_batch`.
    let mut quote_doc = ProjectDocument::new("Quote Escape Overflow").map_err(|e| e.to_string())?;
    let mut q_col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::default(), 1, 20).map_err(|e| e.to_string())?;
    let quote_cell = "\"".repeat(85_000); // CSV doubles each `"` (~3.4 MiB raw CSV -> ~6.8 MiB JSON -> ~20.4 MiB double-escaped wire)
    if let Some(ds_col) = q_col.data_sets.first_mut() {
        for r in 0..20 {
            if let Some(slot) = ds_col.cells.get_mut(r).and_then(|row| row.first_mut()) {
                *slot = curvebook_doc::Cell::text(quote_cell.clone());
            }
        }
    }
    quote_doc
        .add_data_sheet(curvebook_doc::DataSheet::new("q1", "Quotes", curvebook_doc::TableArchetype::Column(q_col)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut quote_state = McpServerState::from_session(Session::from_document(quote_doc));
    let q_run = call_tool(&mut quote_state, "command_run", json!({ "command_id": "table.exportCsv", "params": { "sheet_id": "q1" } }))
        .map_err(|e| format!("{e}"))?;
    assert!(q_run.is_error, "quote-heavy headless command_run must return ResourceLimit");
    assert_eq!(q_run.structured_content.as_ref().and_then(|v| v.get("code")), Some(&json!("resource_limit")));

    let q_atomic = call_tool(
        &mut quote_state,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [{ "command_id": "table.exportCsv", "params": { "sheet_id": "q1" } }]
        }),
    )
    .map_err(|e| format!("{e}"))?;
    assert!(q_atomic.is_error, "quote-heavy headless atomic command_batch must return ResourceLimit");
    assert_eq!(q_atomic.structured_content.as_ref().and_then(|v| v.get("code")), Some(&json!("resource_limit")));

    Ok(())
}

#[test]
fn live_single_roundtrip_resources_live_list_changed_and_streaming_atomic_progress() -> TestResult {
    use std::sync::Arc;

    use curvebook_mcp::{McpServerState, dispatch_json_value};
    use curvebook_platform::sync::Mutex;

    // 1. CB-341 + CB-289: live result:// and graph:// issue ONE doc.export roundtrip (no doc.inspect pre-check),
    // and live_attach emits notifications/resources/list_changed only when mutating tools change sheet inventory.
    let calls: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::named("test.live_calls", Vec::new()));
    let calls_c = Arc::clone(&calls);
    let sheets: Arc<Mutex<Vec<Value>>> =
        Arc::new(Mutex::named("test.live_sheets", vec![json!({ "id": "d1", "title": "Data 1", "kind": "column", "rows": 2, "cols": 1 })]));
    let sheets_c = Arc::clone(&sheets);
    let res_b64 = encode_base64(br#"{"id":"r1","title":"Result 1","status":"UpToDate","tabs":[],"scalars":[]}"#);
    let svg_b64 = encode_base64(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>");

    let mut live = McpServerState::with_control_port(49875).map_err(|e| e.to_string())?.with_control_handler(move |method, params| {
        calls_c.lock().expect("lock").push(method.to_owned());
        match method {
            "doc.inspect" => {
                let ds = sheets_c.lock().expect("lock").clone();
                Ok(json!({
                    "title": "Live",
                    "counts": { "total": ds.len() },
                    "data_sheets": ds,
                    "info_sheets": [],
                    "result_sheets": [{ "id": "r1", "title": "Result 1" }],
                    "graph_sheets": [{ "id": "g1", "title": "Graph 1" }],
                    "layout_sheets": []
                }))
            }
            "doc.export" => match params.get("format").and_then(Value::as_str) {
                Some("json") => {
                    assert_eq!(params.get("require_section"), Some(&json!("results")), "result:// must send require_section=results");
                    if params.get("sheet_id") == Some(&json!("d1")) {
                        Err(String::from("sheet 'd1' not found in section 'results'"))
                    } else {
                        Ok(json!({ "section": "results", "data_base64": res_b64 }))
                    }
                }
                Some("svg") => Ok(json!({ "section": "graphs", "data_base64": svg_b64 })),
                other => Err(format!("unexpected format {other:?}")),
            },
            "engine.execute" => {
                let cmd = params.get("command_id").and_then(Value::as_str).unwrap_or("");
                if cmd == "sheet.createData" {
                    sheets_c.lock().expect("lock").push(json!({ "id": "d2", "title": "Data 2", "kind": "column", "rows": 2, "cols": 1 }));
                    Ok(json!({ "command_id": cmd, "mutated": true, "created_sheets": ["d2"], "payload": { "sheet_id": "d2" } }))
                } else {
                    Ok(json!({ "command_id": cmd, "mutated": cmd != "project.inspect", "payload": {} }))
                }
            }
            "command.batch" => Ok(json!({
                "results": [
                    { "index": 0, "command": "project.inspect", "result": { "command_id": "project.inspect", "mutated": false } },
                    { "index": 1, "command": "project.inspect", "result": { "command_id": "project.inspect", "mutated": false } }
                ]
            })),
            other => Err(format!("unexpected live method {other}")),
        }
    });

    let _ = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), &mut live);

    // Single-roundtrip result:// and graph:// reads (zero doc.inspect pre-checks!).
    calls.lock().expect("lock").clear();
    let r_ok = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/read", "params": { "uri": "result://r1" } }), &mut live)
        .ok_or("missing result reply")?;
    assert!(r_ok.get("error").is_none(), "result://r1 failed: {r_ok}");
    assert_eq!(*calls.lock().expect("lock"), vec!["doc.export"]);

    calls.lock().expect("lock").clear();
    let r_wrong_sec =
        dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/read", "params": { "uri": "result://d1" } }), &mut live)
            .ok_or("missing wrong-section reply")?;
    assert_eq!(r_wrong_sec["error"]["code"], json!(-32002), "result://d1 must return NotFound: {r_wrong_sec}");
    assert_eq!(*calls.lock().expect("lock"), vec!["doc.export"]);

    calls.lock().expect("lock").clear();
    let g_ok = dispatch_json_value(
        json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/read", "params": { "uri": "graph://g1?format=svg" } }),
        &mut live,
    )
    .ok_or("missing graph reply")?;
    assert!(g_ok.get("error").is_none(), "graph://g1 failed: {g_ok}");
    assert_eq!(*calls.lock().expect("lock"), vec!["doc.export"]);

    // Seed inventory via resources/list, then verify:
    // - read-only command_run (`project.inspect`) skips post-call doc.inspect & emits 0 notifications
    // - unchanged mutating command (`table.setCell`) runs 1 post-call doc.inspect & emits 0 notifications
    // - sheet-creating command (`sheet.createData`) runs 1 post-call doc.inspect & emits notifications/resources/list_changed!
    let _ = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 5, "method": "resources/list", "params": {} }), &mut live);
    let _ = live.take_pending_notifications();

    calls.lock().expect("lock").clear();
    let _ = dispatch_json_value(
        json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": { "name": "command_run", "arguments": { "command_id": "project.inspect", "params": {} } } }),
        &mut live,
    );
    assert_eq!(*calls.lock().expect("lock"), vec!["engine.execute"], "read-only command_run must not issue post-call doc.inspect");
    assert!(live.take_pending_notifications().is_empty());

    calls.lock().expect("lock").clear();
    let _ = dispatch_json_value(
        json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": "command_run", "arguments": { "command_id": "table.setCell", "params": { "sheet_id": "d1", "row": 0, "col": 0, "value": 1.0 } } } }),
        &mut live,
    );
    assert_eq!(*calls.lock().expect("lock"), vec!["engine.execute", "doc.inspect"]);
    assert!(live.take_pending_notifications().is_empty(), "unchanged sheet inventory must not emit list_changed");

    calls.lock().expect("lock").clear();
    let _ = dispatch_json_value(
        json!({ "jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": { "name": "command_run", "arguments": { "command_id": "sheet.createData", "params": { "sheet_id": "d2", "kind": "column" } } } }),
        &mut live,
    );
    assert_eq!(*calls.lock().expect("lock"), vec!["engine.execute", "doc.inspect"]);
    let notifs = live.take_pending_notifications();
    assert!(
        notifs.iter().any(|n| n.get("method") == Some(&json!("notifications/resources/list_changed"))),
        "live sheet creation must emit notifications/resources/list_changed: {notifs:?}"
    );

    // 2. CB-289: live command_batch emits start (0/2) and completion (2/2) progress notifications.
    let live_prog: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::named("test.live_prog", Vec::new()));
    let live_prog_c = Arc::clone(&live_prog);
    live.set_notification_sink(Box::new(move |n| {
        live_prog_c.lock().expect("lock").push(n);
    }));
    let _ = dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": {
                "name": "command_batch",
                "arguments": {
                    "atomic": true,
                    "commands": [
                        { "command_id": "project.inspect", "params": {} },
                        { "command_id": "project.inspect", "params": {} }
                    ]
                },
                "_meta": { "progressToken": "live-tok" }
            }
        }),
        &mut live,
    );
    let live_events = live_prog.lock().expect("lock").clone();
    assert_eq!(live_events.len(), 2, "expected start + done progress on live batch: {live_events:?}");
    assert_eq!((&live_events[0]["params"]["progress"], &live_events[0]["params"]["total"]), (&json!(0), &json!(2)));
    assert_eq!((&live_events[1]["params"]["progress"], &live_events[1]["params"]["total"]), (&json!(2), &json!(2)));

    // 3. CB-289: headless atomic command_batch streams progress LIVE during execution even before rollback on failure.
    let mut headless = McpServerState::new();
    let _ = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), &mut headless);
    let streamed: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::named("test.streamed_prog", Vec::new()));
    let streamed_c = Arc::clone(&streamed);
    headless.set_notification_sink(Box::new(move |n| {
        streamed_c.lock().expect("lock").push(n);
    }));
    let fail_reply = dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "command_batch",
                "arguments": {
                    "atomic": true,
                    "commands": [
                        { "command_id": "sheet.createData", "params": { "sheet_id": "prog-1", "title": "P1", "kind": "column", "rows": 2, "cols": 1 } },
                        { "command_id": "table.setCell", "params": { "sheet_id": "prog-1", "row": 0, "col": 0, "value": 9.0 } },
                        { "command_id": "nonexistent.step", "params": {} }
                    ]
                },
                "_meta": { "progressToken": "atomic-tok" }
            }
        }),
        &mut headless,
    )
    .ok_or("missing atomic batch reply")?;
    assert_eq!(fail_reply["result"]["isError"], json!(true));
    assert!(headless.session().document().data_sheet(&curvebook_doc::SheetId::new("prog-1")).is_none(), "atomic batch must roll back");
    let prog_events = streamed.lock().expect("lock").clone();
    assert_eq!(prog_events.len(), 2, "steps 1 and 2 must stream progress live before step 3 rolls back: {prog_events:?}");
    assert_eq!(
        (&prog_events[0]["params"]["progress"], &prog_events[0]["params"]["total"], &prog_events[0]["params"]["message"]),
        (&json!(1), &json!(3), &json!("sheet.createData"))
    );
    assert_eq!(
        (&prog_events[1]["params"]["progress"], &prog_events[1]["params"]["total"], &prog_events[1]["params"]["message"]),
        (&json!(2), &json!(3), &json!("table.setCell"))
    );

    Ok(())
}

#[test]
fn mcp_2_0_stateless_discover_version_error_and_backwards_compat_over_stdio() -> TestResult {
    let mut state = McpServerState::new().with_require_initialize(true);
    let replies = run_ndjson_batch(
        &mut state,
        &[
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "server/discover",
                "params": {
                    "_meta": {
                        "io.modelcontextprotocol/protocolVersion": "2026-07-28"
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/list",
                "params": {
                    "_meta": {
                        "io.modelcontextprotocol/protocolVersion": "2099-01-01"
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "doc_inspect",
                    "arguments": { "include_cells": false },
                    "_meta": {
                        "io.modelcontextprotocol/protocolVersion": "2026-07-28"
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": { "name": "legacy-client", "version": "1.0" }
                }
            }),
        ],
    )?;

    assert_eq!(replies.len(), 4, "expected 4 JSON-RPC replies: {replies:?}");
    assert_eq!(replies[0].pointer("/result/resultType"), Some(&json!("complete")));
    assert!(
        replies[0]
            .pointer("/result/supportedVersions")
            .and_then(Value::as_array)
            .is_some_and(|arr| arr.contains(&json!("2026-07-28")) && arr.contains(&json!("2024-11-05"))),
        "server/discover must advertise both 2026-07-28 and legacy revisions: {}",
        replies[0]
    );
    assert_eq!(replies[1].pointer("/error/code"), Some(&json!(curvebook_mcp::ERR_UNSUPPORTED_PROTOCOL_VERSION)));
    assert_eq!(replies[1].pointer("/error/data/requested"), Some(&json!("2099-01-01")));
    assert_eq!(replies[2].pointer("/result/isError"), Some(&json!(false)));
    assert_eq!(replies[3].pointer("/result/protocolVersion"), Some(&json!("2025-11-25")));
    Ok(())
}

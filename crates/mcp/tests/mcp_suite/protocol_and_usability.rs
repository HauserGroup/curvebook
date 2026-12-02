//! MCP JSON-RPC protocol, resource templates, concurrent cancellation, token compaction,
//! schema strictness, UI metrics normalization, and robust-fit status rendering.

use std::collections::VecDeque;
use std::fs;
use std::io::{BufReader, Cursor, Read};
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
    dispatch_json_value, list_gui_tools, list_prompts, list_resource_templates, list_tools_for_state, read_resource, serve, serve_concurrent,
};
use curvebook_platform::sync::Mutex;
use serde_json::{Value, json};

use super::common::{TempDir, TempDir as TempWorkdir, decode_cl_frames, encode_base64, frame_cl, rpc_roundtrip};

type TestResult<T = ()> = Result<T, String>;

fn assert_canonical_templates(reply: &Value) -> TestResult {
    let raw = reply.pointer("/result/resourceTemplates").ok_or_else(|| format!("missing result.resourceTemplates in {reply}"))?;
    let parsed: Vec<ResourceTemplateDescriptor> =
        serde_json::from_value(raw.clone()).map_err(|err| format!("failed to decode resourceTemplates: {err}"))?;
    assert_eq!(parsed, list_resource_templates());
    assert_eq!(parsed.len(), 2, "expected exactly sheet:// and result:// templates: {raw}");

    let arr = raw.as_array().ok_or_else(|| format!("resourceTemplates must be an array: {raw}"))?;
    let uris: Vec<&str> = arr.iter().filter_map(|t| t.get("uriTemplate").and_then(Value::as_str)).collect();
    assert_eq!(uris, vec!["sheet://{id}", "result://{id}"]);
    for tmpl in arr {
        assert_eq!(tmpl.get("mimeType"), Some(&json!("application/json")));
        assert!(tmpl.get("name").and_then(Value::as_str).is_some_and(|s| !s.is_empty()));
        assert!(tmpl.get("description").and_then(Value::as_str).is_some_and(|s| !s.is_empty()));
    }
    Ok(())
}

#[test]
fn resources_templates_list_headless() -> TestResult {
    let mut normal = McpServerState::new();
    let reply = rpc_roundtrip(&mut normal, 1, "resources/templates/list", json!({}))?;
    assert_canonical_templates(&reply)?;

    // Omitting `params` defaults to an empty object and also succeeds.
    let omitted = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/templates/list" }), &mut normal)
        .ok_or_else(|| String::from("expected reply when params omitted"))?;
    assert_canonical_templates(&omitted)?;
    Ok(())
}

#[test]
fn resources_templates_list_live_attach() -> TestResult {
    let mut live_normal = McpServerState::with_control_port(49601).map_err(|e| format!("with_control_port: {e}"))?.with_control_handler(
        |method, _params| match method {
            "ping" => Ok(json!({ "pong": true })),
            other => Err(format!("unexpected remote method {other}")),
        },
    );
    let normal_reply = rpc_roundtrip(&mut live_normal, 1, "resources/templates/list", json!({}))?;
    assert_canonical_templates(&normal_reply)?;
    Ok(())
}

#[test]
fn resources_templates_list_rejects_non_object_params() -> TestResult {
    let mut state = McpServerState::new();
    let reply = rpc_roundtrip(&mut state, 1, "resources/templates/list", json!([]))?;
    assert_eq!(reply.pointer("/error/code"), Some(&json!(ERR_INVALID_PARAMS)));
    Ok(())
}

#[test]
fn premature_notifications_initialized_does_not_break_initialize_handshake() -> TestResult {
    // 1. Default session: premature `notifications/initialized` (and legacy `initialized`)
    //    must neither mark initialized nor break the subsequent `initialize` handshake.
    let mut state = McpServerState::new();
    let script = concat!(
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\",\"params\":{}}\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"initialized\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\"}}\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\",\"params\":{}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\"}}\n",
    );
    let mut out = Vec::new();
    serve(&mut Cursor::new(script.as_bytes()), &mut out, &mut state).map_err(|e| format!("serve: {e}"))?;
    let text = String::from_utf8(out).map_err(|e| format!("utf8: {e}"))?;
    let replies: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).map_err(|e| format!("json line: {e}"))).collect::<TestResult<Vec<_>>>()?;

    assert_eq!(replies.len(), 2, "notifications must not emit responses: {replies:?}");
    assert_eq!(replies.first().and_then(|r| r.pointer("/result/protocolVersion")), Some(&json!("2024-11-05")));
    assert!(state.is_initialized());
    assert_eq!(replies.get(1).and_then(|r| r.pointer("/error/code")), Some(&json!(ERR_INVALID_REQUEST)));

    // 2. Strict `require_initialize` session: premature `notifications/initialized` must NOT
    //    satisfy `require_initialize`; operational calls stay rejected until `initialize` runs.
    let mut strict = McpServerState::new().with_require_initialize(true);
    let strict_script = concat!(
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\",\"params\":{}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"tools/list\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":11,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\"}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":12,\"method\":\"tools/list\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":13,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\"}}\n",
    );
    let mut strict_out = Vec::new();
    serve(&mut Cursor::new(strict_script.as_bytes()), &mut strict_out, &mut strict).map_err(|e| format!("serve strict: {e}"))?;
    let strict_text = String::from_utf8(strict_out).map_err(|e| format!("utf8 strict: {e}"))?;
    let strict_replies: Vec<Value> =
        strict_text.lines().map(|l| serde_json::from_str(l).map_err(|e| format!("json line: {e}"))).collect::<TestResult<Vec<_>>>()?;

    assert_eq!(strict_replies.len(), 4);
    assert_eq!(strict_replies.first().and_then(|r| r.pointer("/error/code")), Some(&json!(ERR_INVALID_REQUEST)));
    assert_eq!(strict_replies.get(1).and_then(|r| r.pointer("/result/protocolVersion")), Some(&json!("2024-11-05")));
    assert!(strict_replies.get(2).and_then(|r| r.pointer("/result/tools")).is_some_and(Value::is_array));
    assert_eq!(strict_replies.get(3).and_then(|r| r.pointer("/error/code")), Some(&json!(ERR_INVALID_REQUEST)));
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

fn call_json_ok(state: &mut McpServerState, name: &str, args: Value) -> Result<Value, String> {
    let res = call_tool(state, name, args).map_err(|err| format!("call_tool({name}): {err}"))?;
    if res.is_error {
        return Err(format!("expected success for `{name}`, got error: {:?}", res.structured_content));
    }
    let text = res
        .content
        .first()
        .map(|b| match b {
            curvebook_mcp::ContentBlock::Text { text } => text.as_str(),
            curvebook_mcp::ContentBlock::Image { .. } => "",
        })
        .unwrap_or("");
    if text.contains('\n') {
        return Err(format!("expected compact single-line JSON in content[0].text for `{name}`, got newlines"));
    }
    res.structured_content.ok_or_else(|| format!("missing structuredContent on `{name}`"))
}

#[test]
fn doc_inspect_compact_sections_limits_and_single_sheet_graph_trimming() -> Result<(), String> {
    let mut state = McpServerState::new();
    call_json_ok(
        &mut state,
        "command_run",
        json!({
            "command_id": "sheet.createData",
            "params": {
                "sheet_id": "xy-1",
                "title": "Dose Series",
                "kind": "xy",
                "rows": 8,
                "cols": 1,
                "replicates": 2,
                "auto_family": true,
                "info_sheet_id": "info-1",
                "graph_sheet_id": "graph-1"
            }
        }),
    )?;
    let xs = [-9.0_f64, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0, -2.0];
    call_json_ok(&mut state, "command_run", json!({ "command_id": "table.setXCells", "params": { "sheet_id": "xy-1", "values": xs } }))?;
    let mut edits = Vec::new();
    for (r, x) in xs.iter().enumerate() {
        let y = 10.0 + 90.0 / (1.0 + 10.0_f64.powf(x - (-6.0)));
        edits.push(json!({ "row": r, "col": 0, "subcol": 0, "value": y - 0.5 }));
        edits.push(json!({ "row": r, "col": 0, "subcol": 1, "value": y + 0.5 }));
    }
    call_json_ok(&mut state, "command_run", json!({ "command_id": "table.setCells", "params": { "sheet_id": "xy-1", "edits": edits } }))?;
    call_json_ok(
        &mut state,
        "command_run",
        json!({
            "command_id": "fit.run",
            "params": {
                "sheet_id": "fit-1",
                "source_sheet_id": "xy-1",
                "equation_id": "log_inhibitor_vs_response_4pl",
                "identify_unstable_parameters": true
            }
        }),
    )?;

    // Root `standard` avoids duplicating `analyses`/`graphs`/`layouts` under `sheets`.
    let standard = call_json_ok(&mut state, "doc_inspect", json!({}))?;
    if standard.pointer("/sheets/analyses").is_some() || standard.pointer("/sheets/graphs").is_some() || standard.pointer("/sheets/layouts").is_some()
    {
        return Err(format!("root doc_inspect should not duplicate analyses/graphs/layouts inside sheets: {standard}"));
    }
    if standard.pointer("/sheets/data").is_none() || standard["analyses"].as_array().map(Vec::len) != Some(1) {
        return Err(format!("root doc_inspect missing sheets.data or analyses: {standard}"));
    }

    // `detail: "compact"` omits large scalar arrays and result_scalars duplication.
    let compact = call_json_ok(&mut state, "doc_inspect", json!({ "detail": "compact" }))?;
    if compact["analyses"][0].get("scalars").is_some() {
        return Err(format!("compact detail must omit analyses[0].scalars: {compact}"));
    }
    if compact["analyses"][0]["scalars_count"].as_u64().unwrap_or(0) == 0 {
        return Err(format!("compact detail missing scalars_count: {compact}"));
    }
    if compact.pointer("/variables/result_scalars").is_some() || compact.pointer("/variables/result_scalars_count").is_none() {
        return Err(format!("compact detail must replace result_scalars with result_scalars_count: {compact}"));
    }

    // `sections` scopes root summary strictly to requested keys.
    let graphs_only = call_json_ok(&mut state, "doc_inspect", json!({ "detail": "compact", "sections": ["graphs"] }))?;
    if graphs_only.get("sheets").is_some() || graphs_only.get("analyses").is_some() || graphs_only["graphs"].as_array().map(Vec::len) != Some(1) {
        return Err(format!("sections=['graphs'] leaked unrequested sections: {graphs_only}"));
    }

    // Single GraphSheet without `include_cells` omits bloated `spec`, while `detail: "full"` restores it.
    let graph_meta = call_json_ok(&mut state, "doc_inspect", json!({ "sheet_id": "graph-1", "include_cells": false }))?;
    if graph_meta.get("spec").is_some() || graph_meta.get("series_summary").is_none() {
        return Err(format!("graph include_cells=false should omit spec and provide series_summary: {graph_meta}"));
    }
    let graph_full = call_json_ok(&mut state, "doc_inspect", json!({ "sheet_id": "graph-1", "detail": "full" }))?;
    if graph_full.get("spec").is_none() {
        return Err(format!("graph detail=full missing spec: {graph_full}"));
    }

    // `max_rows` bounds Data CSV preview; `tab_id` + compact cell rendering trims ResultSheet inspect.
    let data_rows_3 = call_json_ok(&mut state, "doc_inspect", json!({ "sheet_id": "xy-1", "include_cells": true, "max_rows": 3 }))?;
    let csv = data_rows_3["csv_preview"].as_str().ok_or("missing csv_preview")?;
    if data_rows_3["csv_preview_truncated"] != json!(true) || csv.lines().count() > 4 {
        return Err(format!("expected max_rows=3 truncation, got lines={} payload={data_rows_3}", csv.lines().count()));
    }

    let fit_tab = call_json_ok(
        &mut state,
        "doc_inspect",
        json!({ "sheet_id": "fit-1", "include_cells": true, "tab_id": "nonlinear_parameters", "max_rows": 2 }),
    )?;
    let tabs = fit_tab["tabs"].as_array().ok_or("missing tabs")?;
    if tabs.len() != 1 || tabs[0]["id"] != json!("nonlinear_parameters") {
        return Err(format!("expected single nonlinear_parameters tab, got {fit_tab}"));
    }
    if tabs[0]["rows"].as_array().map(Vec::len) != Some(2) {
        return Err(format!("expected max_rows=2 on ResultTab, got {tabs:?}"));
    }
    if !tabs[0]["rows"][0][0].is_number() {
        return Err(format!("expected compact numeric ResultCell in doc_inspect, got {}", tabs[0]["rows"][0][0]));
    }
    if fit_tab["tab_ids"].as_array().is_none_or(|ids| !ids.contains(&json!("nonlinear_residuals"))) {
        return Err(format!("expected tab_ids discovery list, got {fit_tab}"));
    }

    // Invalid option values return ERR_INVALID_PARAMS (-32602).
    assert!(call_tool(&mut state, "doc_inspect", json!({ "detail": "verbose" })).is_err());
    assert!(call_tool(&mut state, "doc_inspect", json!({ "sections": ["bogus"] })).is_err());
    assert!(call_tool(&mut state, "doc_inspect", json!({ "max_rows": 0 })).is_err());
    Ok(())
}

#[test]
fn command_list_list_toolsets_and_compacted_tool_schemas() -> Result<(), String> {
    let mut state = McpServerState::new();

    // Default `command_list({})` omits 106 raw schemas and empty boilerplate fields.
    let list_default = call_json_ok(&mut state, "command_list", json!({}))?;
    let cmds = list_default["commands"].as_array().ok_or("missing commands")?;
    let fit_entry = cmds.iter().find(|c| c["id"] == json!("fit.run")).ok_or("missing fit.run")?;
    if fit_entry.get("input_schema").is_some() || fit_entry.get("beginner").is_some() {
        return Err(format!("default command_list should omit input_schema/beginner: {fit_entry}"));
    }

    // Exact `command_id` lookup defaults `include_schemas: true`, and normalizes tool names too.
    let by_tool_name = call_json_ok(&mut state, "command_list", json!({ "command_id": "table_exclude_cells_with_reason" }))?;
    let single = by_tool_name["commands"].as_array().ok_or("missing commands")?;
    if single.len() != 1 || single[0]["id"] != json!("table.excludeCellsWithReason") {
        return Err(format!("expected single command_id match, got {by_tool_name}"));
    }
    let schema_val = &single[0]["input_schema"];
    let schema_str = serde_json::to_string(schema_val).map_err(|e| e.to_string())?;
    if schema_str.contains("\"$schema\"") {
        return Err(format!("expected compacted schema without $schema boilerplate: {schema_str}"));
    }
    if schema_val.pointer("/properties/note/anyOf").is_some() || schema_val.pointer("/properties/note/type") != Some(&json!(["string", "null"])) {
        return Err(format!("expected nullable `note` collapsed to [\"string\", \"null\"]: {schema_val}"));
    }

    // `list_toolsets` supports `include_tools: false` and `group` filter cleanly.
    let slim_ts = call_json_ok(&mut state, "list_toolsets", json!({ "include_tools": false }))?;
    let ts_arr = slim_ts["toolsets"].as_array().ok_or("missing toolsets")?;
    if ts_arr.iter().any(|g| g.get("tools").is_some()) {
        return Err(format!("include_tools=false should omit tools arrays: {slim_ts}"));
    }

    // Enabled `fit_run` exposes `method` (ROUT / robust / least_squares) and `stats_run` documents kinds.
    call_json_ok(&mut state, "enable_toolset", json!({ "group": "analysis" }))?;
    let tools_rpc = rpc_roundtrip(&mut state, 1, "tools/list", json!({}))?;
    let tools = tools_rpc["result"]["tools"].as_array().ok_or("tools array")?;
    let fit_tool = tools.iter().find(|t| t["name"] == json!("fit_run")).ok_or("missing fit_run")?;
    if fit_tool.pointer("/inputSchema/properties/method").is_none() {
        return Err(format!("fit_run missing `method` property in MCP schema: {fit_tool}"));
    }
    let stats_tool = tools.iter().find(|t| t["name"] == json!("stats_run")).ok_or("missing stats_run")?;
    let stats_kind_desc = stats_tool.pointer("/inputSchema/properties/kind/description").and_then(Value::as_str).unwrap_or("");
    if !stats_kind_desc.contains("one_way_anova") || !stats_kind_desc.contains("mann_whitney") {
        return Err(format!("stats_run kind description missing shorthand examples: {stats_kind_desc}"));
    }
    Ok(())
}

#[test]
fn actionable_error_hints_and_messy_csv_open_warnings() -> Result<(), String> {
    let dir = TempWorkdir::new("hints")?;
    let messy = dir.path.join("messy.csv");
    fs::write(&messy, "Run 1 Preamble;;\nDose;Ctrl;Drug\n1;100.5;ND\n10;99.2;42.1\n").map_err(|e| e.to_string())?;

    let mut state = McpServerState::with_workdir(&dir.path).map_err(|e| e.to_string())?;
    let opened = call_json_ok(
        &mut state,
        "open_file",
        json!({ "path": messy.display().to_string(), "target_kind": "xy", "delimiter": ";", "sheet_id": "messy-1" }),
    )?;
    let warnings = opened["warnings"].as_array().ok_or_else(|| format!("expected open_file messy-CSV warnings: {opened}"))?;
    if warnings.is_empty() || opened.get("next_step_hint").and_then(Value::as_str).is_none() {
        return Err(format!("expected non-empty warnings + next_step_hint: {opened}"));
    }

    // Missing required parameter gets command_list schema hint.
    let excl_err = call_tool(
        &mut state,
        "command_run",
        json!({ "command_id": "table.excludeCellsWithReason", "params": { "sheet_id": "messy-1", "row": 1, "col": 0 } }),
    )
    .map_err(|e| e.to_string())?;
    if !excl_err.is_error {
        return Err(String::from("expected missing reason_tag error"));
    }
    let excl_sc = excl_err.structured_content.ok_or("missing excl structuredContent")?;
    if !excl_sc["remediation"].as_str().unwrap_or("").contains("command_list") {
        return Err(format!("expected command_list hint on missing required field: {excl_sc}"));
    }

    // Unknown command ID suggests closest registry commands.
    let unk_err = call_tool(&mut state, "command_run", json!({ "command_id": "table.exclude", "params": {} })).map_err(|e| e.to_string())?;
    let unk_sc = unk_err.structured_content.ok_or("missing unknown command structuredContent")?;
    if !unk_sc["remediation"].as_str().unwrap_or("").contains("table.excludeCells") {
        return Err(format!("expected fuzzy table.excludeCells suggestion: {unk_sc}"));
    }

    // Unknown stats kind suggests `one_way_anova` for `"anova_one_way"`.
    let kind_err = call_tool(
        &mut state,
        "command_run",
        json!({ "command_id": "stats.run", "params": { "source_sheet_id": "messy-1", "kind": "anova_one_way" } }),
    )
    .map_err(|e| e.to_string())?;
    let kind_sc = kind_err.structured_content.ok_or("missing bad kind structuredContent")?;
    if !kind_sc["remediation"].as_str().unwrap_or("").contains("one_way_anova") {
        return Err(format!("expected fuzzy one_way_anova suggestion: {kind_sc}"));
    }

    // Disabled toolset RPC error points directly to `enable_toolset` + `command_run`.
    let disabled_rpc = rpc_roundtrip(&mut state, 7, "tools/call", json!({ "name": "sheet_create_data", "arguments": {} }))?;
    if disabled_rpc["error"]["code"] != json!(ERR_INVALID_PARAMS) {
        return Err(format!("expected ERR_INVALID_PARAMS for disabled tool: {disabled_rpc}"));
    }
    let msg = disabled_rpc["error"]["message"].as_str().unwrap_or("");
    if !msg.contains("enable_toolset") || !msg.contains("sheet.createData") {
        return Err(format!("disabled tool error missing actionable recovery hint: {msg}"));
    }

    // Prompt catalog exposes all 3 built-in scientific prompts after prompt enrichment.
    let prompts = list_prompts();
    if prompts.len() != 3 {
        return Err(String::from("expected 3 prompts"));
    }
    Ok(())
}

#[test]
fn resources_read_supports_compact_query_controls() -> Result<(), String> {
    let mut state = McpServerState::new();
    call_json_ok(
        &mut state,
        "command_run",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "xy-q", "title": "XY Query", "kind": "xy", "rows": 12, "cols": 1 } }),
    )?;
    let xs: Vec<f64> = (-11..=0).map(f64::from).collect();
    call_json_ok(&mut state, "command_run", json!({ "command_id": "table.setXCells", "params": { "sheet_id": "xy-q", "values": xs } }))?;
    let edits: Vec<Value> = xs
        .iter()
        .enumerate()
        .map(|(r, x)| json!({ "row": r, "col": 0, "subcol": 0, "value": 5.0 + 95.0 / (1.0 + 10.0_f64.powf(x - (-6.0))) }))
        .collect();
    call_json_ok(&mut state, "command_run", json!({ "command_id": "table.setCells", "params": { "sheet_id": "xy-q", "edits": edits } }))?;
    call_json_ok(
        &mut state,
        "command_run",
        json!({ "command_id": "fit.run", "params": { "sheet_id": "fit-q", "source_sheet_id": "xy-q", "equation_id": "log_inhibitor_vs_response_4pl" } }),
    )?;

    let doc = state.session().document();
    let sheet_rows = read_resource(doc, "sheet://xy-q?max_rows=5").map_err(|e| format!("{e}"))?;
    let sv: Value = serde_json::from_str(&sheet_rows[0].text).map_err(|e| e.to_string())?;
    if sv["csv_preview_truncated"] != json!(true) || sv["csv_preview"].as_str().is_none_or(|c| c.lines().count() > 6) {
        return Err(format!("expected sheet max_rows=5 truncation: {sv}"));
    }

    let res_no_curves = read_resource(doc, "result://fit-q?include_curves=false&tab_id=nonlinear_parameters").map_err(|e| format!("{e}"))?;
    let rv: Value = serde_json::from_str(&res_no_curves[0].text).map_err(|e| e.to_string())?;
    if rv["fitted_curves"][0]["points_omitted"] != json!(true) || rv["fitted_curves"][0].get("points").is_some() {
        return Err(format!("expected dense curve points omitted: {rv}"));
    }
    if rv["tabs"].as_array().map(Vec::len) != Some(1) || rv["tabs"][0]["id"] != json!("nonlinear_parameters") {
        return Err(format!("expected tab_id filter on result:// resource: {rv}"));
    }

    assert!(read_resource(doc, "result://fit-q?bogus=1").is_err());
    assert!(read_resource(doc, "result://fit-q?tab_id=nonexistent").is_err());

    // Dense 500-point result projection omits points, slices tab rows + row_labels, and retains eliminated_outliers.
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
        &read_resource(&dense, "result://r1?include_curves=false&tab_id=summary&max_rows=2").map_err(|e| format!("{e}"))?[0].text,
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

    // Live-attach resources/read query stripping + doc_inspect sections/detail/tab_id/max_rows/max_scalars.
    let res_b64 = encode_base64(serde_json::to_string(&json!({
        "id": "r1", "title": "Fit", "status": "UpToDate",
        "tabs": [
            { "id": "summary", "title": "Summary", "column_headers": ["V"], "row_labels": ["R1", "R2", "R3"], "rows": [[1], [2], [3]], "footnotes": [] },
            { "id": "residuals", "title": "Residuals", "column_headers": ["Res"], "row_labels": ["R1"], "rows": [[0.1]], "footnotes": [] }
        ],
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
    let sheet_r = dispatch_json_value(
        json!({ "jsonrpc": "2.0", "id": 1, "method": "resources/read", "params": { "uri": "sheet://d1?max_rows=2" } }),
        &mut live,
    )
    .ok_or("sheet reply")?;
    let sv2: Value = serde_json::from_str(sheet_r["result"]["contents"][0]["text"].as_str().ok_or("text")?).map_err(|e| e.to_string())?;
    assert_eq!((&sv2["csv_preview"], &sv2["csv_preview_truncated"]), (&json!("X,Y\n1,10\n2,20"), &json!(true)));
    let res_r = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/read", "params": { "uri": "result://r1?include_curves=false&tab_id=summary&max_rows=1" } }), &mut live).ok_or("res reply")?;
    let rv2: Value = serde_json::from_str(res_r["result"]["contents"][0]["text"].as_str().ok_or("text")?).map_err(|e| e.to_string())?;
    assert_eq!(
        (
            rv2["tabs"].as_array().map(Vec::len),
            rv2["tabs"][0]["rows"].as_array().map(Vec::len),
            &rv2["fitted_curves"][0]["points_omitted"],
            &rv2["fitted_curves"][0]["points_count"]
        ),
        (Some(1), Some(1), &json!(true), &json!(2))
    );
    let bad_tab = dispatch_json_value(
        json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/read", "params": { "uri": "result://r1?tab_id=missing" } }),
        &mut live,
    )
    .ok_or("bad tab")?;
    assert_eq!(bad_tab["error"]["code"], json!(-32002));
    let ov = call_json_ok(&mut live, "doc_inspect", json!({ "sections": ["data"], "detail": "compact" }))?;
    assert!(ov.get("data_sheets").is_some() && ov.get("graph_sheets").is_none() && ov.get("result_sheets").is_none());
    let sf = call_json_ok(&mut live, "doc_inspect", json!({ "sheet_id": "r1", "tab_id": "summary", "max_rows": 2, "max_scalars": 1 }))?;
    assert_eq!(
        (
            sf["tabs_data"].as_array().map(Vec::len),
            sf["tabs_data"][0]["rows"].as_array().map(Vec::len),
            sf["scalars_data"].as_array().map(Vec::len),
            &sf["scalars_truncated"]
        ),
        (Some(1), Some(2), Some(1), &json!(true))
    );
    Ok(())
}

type RecordedCalls = Arc<Mutex<Vec<(String, Value)>>>;

struct RecordingGuiHost {
    calls: RecordedCalls,
}

impl RecordingGuiHost {
    fn new() -> (Self, RecordedCalls) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        (Self { calls: Arc::clone(&calls) }, calls)
    }
}

impl GuiSessionHost for RecordingGuiHost {
    fn call_gui(&mut self, method: &str, params: Value) -> Result<Value, EngineError> {
        self.calls.lock().expect("lock calls").push((method.to_string(), params));
        Ok(json!({ "ok": true, "method": method }))
    }
}

fn call_tool_json(state: &mut McpServerState, id: u64, name: &str, args: Value) -> Value {
    dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": args
            }
        }),
        state,
    )
    .expect("jsonrpc tools/call reply")
}

fn structured_error_code(resp: &Value) -> Option<String> {
    if resp.pointer("/result/isError") != Some(&json!(true)) {
        return None;
    }
    resp.pointer("/result/structuredContent/code").and_then(Value::as_str).map(str::to_owned)
}

fn result_payload_json(resp: &Value) -> Value {
    assert_ne!(resp.pointer("/result/isError"), Some(&json!(true)), "unexpected error tool response: {resp}");
    if let Some(sc) = resp.pointer("/result/structuredContent")
        && !sc.is_null()
    {
        return sc.clone();
    }
    let text = resp.pointer("/result/content/0/text").and_then(Value::as_str).expect("tool text content");
    serde_json::from_str(text).expect("tool JSON content")
}

#[test]
fn fa_sec21_01_and_02_ui_metrics_schema_and_normalization() {
    let gui_tools = list_gui_tools();
    for tool_name in ["ui_pointer_gesture", "ui_inspect"] {
        let def = gui_tools.iter().find(|t| t.name == tool_name).expect("gui tool definition");
        let metrics = &def.input_schema["properties"]["metrics"];
        assert_eq!(metrics["type"], json!("object"), "{tool_name} metrics schema must be object");
        assert_eq!(metrics["additionalProperties"], json!(false), "{tool_name} metrics must set additionalProperties: false");
        let props = metrics["properties"].as_object().expect("metrics properties object");
        for key in ["logical_width", "logical_height", "scale_factor", "width_px", "height_px"] {
            assert!(props.contains_key(key), "{tool_name} missing metrics property `{key}`");
        }
    }

    let (host, calls) = RecordingGuiHost::new();
    let mut state = McpServerState::with_gui_host(Box::new(host));

    let gesture_px = call_tool(
        &mut state,
        "ui_pointer_gesture",
        json!({
            "action": "click",
            "x": 120.0,
            "y": 80.0,
            "metrics": { "width_px": 1200.0, "height_px": 800.0, "scale_factor": 2.0 }
        }),
    )
    .expect("ui_pointer_gesture px normalization");
    assert!(!gesture_px.is_error);

    let inspect_px = call_tool(
        &mut state,
        "ui_inspect",
        json!({
            "scope": "workspace",
            "include_bounds": true,
            "metrics": { "width_px": 1024.0, "height_px": 768.0 }
        }),
    )
    .expect("ui_inspect px normalization");
    assert!(!inspect_px.is_error);

    let inspect_canonical = call_tool(
        &mut state,
        "ui_inspect",
        json!({
            "metrics": { "logical_width": 1440.0, "logical_height": 900.0, "scale_factor": 1.5 }
        }),
    )
    .expect("ui_inspect canonical metrics");
    assert!(!inspect_canonical.is_error);

    let recorded = calls.lock().expect("lock recorded");
    assert_eq!(recorded.len(), 3);
    assert_eq!(
        recorded[0],
        (
            String::from("ui.pointer_gesture"),
            json!({
                "action": "click",
                "x": 120.0,
                "y": 80.0,
                "metrics": {
                    "logical_width": 1200.0,
                    "logical_height": 800.0,
                    "scale_factor": 2.0
                }
            })
        )
    );
    assert_eq!(
        recorded[1],
        (
            String::from("ui.inspect"),
            json!({
                "scope": "workspace",
                "include_bounds": true,
                "metrics": {
                    "logical_width": 1024.0,
                    "logical_height": 768.0
                }
            })
        )
    );
    assert_eq!(
        recorded[2],
        (
            String::from("ui.inspect"),
            json!({
                "metrics": {
                    "logical_width": 1440.0,
                    "logical_height": 900.0,
                    "scale_factor": 1.5
                }
            })
        )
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
        let gesture_res =
            call_tool(&mut state, "ui_pointer_gesture", json!({ "action": "click", "x": 10.0, "y": 10.0, "metrics": bad_metrics.clone() }));
        let gesture_rejected = match &gesture_res {
            Err(curvebook_mcp::ToolCallError::InvalidParams(_)) => true,
            Ok(ok) => ok.is_error,
            Err(_) => false,
        };
        assert!(gesture_rejected, "gesture accepted invalid metrics: {bad_metrics} -> {gesture_res:?}");

        let inspect_res = call_tool(&mut state, "ui_inspect", json!({ "metrics": bad_metrics.clone() }));
        let inspect_rejected = match &inspect_res {
            Err(curvebook_mcp::ToolCallError::InvalidParams(_)) => true,
            Ok(ok) => ok.is_error,
            Err(_) => false,
        };
        assert!(inspect_rejected, "inspect accepted invalid metrics: {bad_metrics} -> {inspect_res:?}");
    }

    assert_eq!(calls.lock().expect("lock calls").len(), 3, "invalid metrics must not forward to GUI host");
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
    let big_ds = DataSheet::new("big_data", "Big Data Table", TableArchetype::Xy(xy)).expect("big_ds");
    doc.add_data_sheet(big_ds).expect("add big_data");

    let analysis = AnalysisSpec::new("big_result", "big_data", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("analysis spec");
    let mut result = ResultSheet::new(analysis).expect("result sheet");
    result.status = ResultStatus::UpToDate;

    let tab0 = ResultTab {
        id: String::from("tab_rows"),
        title: String::from("Many Rows"),
        kind: ResultTabKind::MainSummary,
        column_headers: (0..10).map(|c| format!("C{c}")).collect(),
        row_labels: (0..180).map(|r| format!("R{r}")).collect(),
        rows: (0..180).map(|r| (0..10).map(|c| ResultCell::Number { value: (r * 10 + c) as f64, prefix: None, units: None }).collect()).collect(),
        footnotes: vec![],
    };
    result.tabs.push(tab0);

    let tab1 = ResultTab {
        id: String::from("tab_cols"),
        title: String::from("Many Cols"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: (0..80).map(|c| format!("WideCol{c}")).collect(),
        row_labels: (0..25).map(|r| format!("Row{r}")).collect(),
        rows: (0..25).map(|r| (0..80).map(|c| ResultCell::Number { value: (r * 80 + c) as f64, prefix: None, units: None }).collect()).collect(),
        footnotes: vec![],
    };
    result.tabs.push(tab1);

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

    let data_resp = call_tool_json(&mut state, 1, "doc_inspect", json!({ "sheet_id": "big_data", "include_cells": true }));
    let data_json = result_payload_json(&data_resp);
    assert_eq!(data_json["rows"], json!(250), "data_json={data_json}");
    assert_eq!(data_json["csv_preview_truncated"], json!(true));
    let csv_preview = data_json["csv_preview"].as_str().expect("csv_preview");
    assert!(csv_preview.len() <= 65_536, "csv_preview exceeded 64 KiB cap: {}", csv_preview.len());
    assert!(csv_preview.lines().count() <= 101, "csv_preview exceeded 100 data rows: {}", csv_preview.lines().count());

    let res_resp = call_tool_json(&mut state, 2, "doc_inspect", json!({ "sheet_id": "big_result", "include_cells": true }));
    let res_json = result_payload_json(&res_resp);
    assert_eq!(res_json["tabs_truncated"], json!(true), "res_json={res_json}");
    assert_eq!(res_json["tabs_count"], json!(35));
    let tabs = res_json["tabs"].as_array().expect("tabs array");
    assert_eq!(tabs.len(), 32);
    assert!(tabs[0]["rows"].as_array().map(Vec::len).unwrap_or(999) <= 100);
    assert!(tabs[1]["column_headers"].as_array().map(Vec::len).unwrap_or(999) <= 64);
    assert_eq!(res_json["checklist_truncated"], json!(true));
    assert_eq!(res_json["checklist"].as_array().map(Vec::len), Some(128));
    assert_eq!(res_json["scalars_truncated"], json!(true));
    assert_eq!(res_json["scalars"].as_array().map(Vec::len), Some(2048));

    let res_read =
        dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/read", "params": { "uri": "sheet://big_result" } }), &mut state)
            .expect("jsonrpc resources/read reply");
    let res_text = res_read["result"]["contents"][0]["text"].as_str().expect("resource result text");
    let res_res_json: Value = serde_json::from_str(res_text).expect("resource json");
    assert_eq!(res_res_json["tabs_truncated"], json!(true));
    assert_eq!(res_res_json["tabs"].as_array().map(Vec::len), Some(32));
    assert!(res_res_json["tabs"][0]["rows"].as_array().map(Vec::len).unwrap_or(999) <= 100);
    assert_eq!(res_res_json["checklist_truncated"], json!(true));
    assert_eq!(res_res_json["checklist"].as_array().map(Vec::len), Some(128));
    assert_eq!(res_res_json["scalars_truncated"], json!(true));
    assert_eq!(res_res_json["scalars"].as_array().map(Vec::len), Some(2048));

    let summary_resp = call_tool_json(&mut state, 4, "doc_inspect", json!({}));
    let summary_json = result_payload_json(&summary_resp);
    let summaries = summary_json["analyses"].as_array().expect("analyses summary");
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0]["tabs_count"], json!(35));
    assert_eq!(summaries[0]["scalars_truncated"], json!(true));
    assert_eq!(summaries[0]["scalars"].as_array().map(Vec::len), Some(2048));
}

#[test]
fn fa_sec21_04_live_report_import_uses_path_for_prism_and_pzfx() {
    let dir = TempDir::new("live-import-path").unwrap();
    let pzfx_path = dir.path.join("assay.pzfx");
    let archive_file = dir.path.join("bundle.prism");

    let pzfx_xml = r#"<PrismFile>
  <Title>Cleanroom Enzyme Assay</Title>
  <TableSequence>
    <Table ID="tbl1" TableType="XY">
      <Title>Michaelis Data</Title>
      <XColumn><Title>Substrate</Title><Subcolumn><d>1</d><d>5</d><d>10</d></Subcolumn></XColumn>
      <YColumn><Title>Velocity</Title><Subcolumn><d>4.2</d><d>14.1</d><d>21.3</d></Subcolumn></YColumn>
    </Table>
  </TableSequence>
</PrismFile>"#;
    fs::write(&pzfx_path, pzfx_xml).expect("write pzfx");

    let mut zw = ZipWriter::new();
    let manifest = br#"{"title":"Archive","sheets":[{"id":"dose","title":"Dose","kind":"xy","csv_path":"tables/dose.csv"}]}"#;
    let table_csv = b"Dose,Response\n-8,5\n-6,50\n-4,95\n";
    zw.add_file("manifest.json", manifest.to_vec()).expect("zip manifest");
    zw.add_file("tables/dose.csv", table_csv.to_vec()).expect("zip table");
    fs::write(&archive_file, zw.finish().expect("finish zip")).expect("write zip archive");

    let recorded: RecordedCalls = Arc::new(Mutex::new(Vec::new()));
    let rec = Arc::clone(&recorded);
    let mut live_state = McpServerState::with_control_port(49777).expect("with_control_port").with_control_handler(move |method, params| {
        rec.lock().expect("lock").push((method.to_string(), params.clone()));
        match method {
            "ping" => Ok(json!({ "pong": true })),
            "engine.execute" => Ok(json!({
                "command_id": params["command_id"],
                "ok": true
            })),
            "command.batch" => Ok(json!({
                "ok": true,
                "results": params["commands"].as_array().map(|c| c.len()).unwrap_or(0)
            })),
            other => Err(format!("unexpected method {other}")),
        }
    });

    let pzfx_resp = call_tool_json(
        &mut live_state,
        1,
        "open_file",
        json!({ "path": pzfx_path.display().to_string(), "sheet_id": "custom_pzfx", "append": true }),
    );
    let _ = result_payload_json(&pzfx_resp);

    let archive_resp = call_tool_json(&mut live_state, 2, "open_file", json!({ "path": archive_file.display().to_string() }));
    let _ = result_payload_json(&archive_resp);

    let calls = recorded.lock().expect("lock recorded");
    let exec_calls: Vec<&Value> = calls.iter().filter(|(m, _)| m == "engine.execute").map(|(_, p)| p).collect();
    let batch_calls: Vec<&Value> = calls.iter().filter(|(m, _)| m == "command.batch").map(|(_, p)| p).collect();
    assert_eq!(exec_calls.len(), 1, "expected 1 live engine.execute call, got {calls:?}");
    assert_eq!(batch_calls.len(), 1, "expected 1 live command.batch call, got {calls:?}");

    let pzfx_cmd = exec_calls[0];
    assert_eq!(pzfx_cmd["command_id"], json!("table.importPzfx"));
    assert!(pzfx_cmd["params"].get("path").and_then(Value::as_str).is_some(), "pzfx import must forward params.path");
    assert!(pzfx_cmd["params"].get("xml").is_none(), "pzfx import must not serialize full XML inline");
    assert_eq!(pzfx_cmd["params"]["merge"], json!(true));

    let archive_step = &batch_calls[0]["commands"][1];
    assert_eq!(archive_step["command"], json!("table.importPrism"));
    assert!(archive_step["params"].get("path").and_then(Value::as_str).is_some(), "archive import must forward params.path");
    assert_eq!(archive_step["params"]["merge"], json!(false));
    assert!(archive_step["params"].get("archive_base64").is_none(), "archive import must not allocate base64 archive inline");
}

#[test]
fn fa_sec21_05_reject_unknown_args_on_all_18_builtin_tools() {
    let dir = TempDir::new("unknown-args").unwrap();
    let sample_csv = dir.path.join("sample.csv");
    fs::write(&sample_csv, "X,Y\n1,2\n3,4\n").expect("write csv");

    let (gui_host, gui_calls) = RecordingGuiHost::new();
    let mut state = McpServerState::with_workdir(&dir.path).expect("with_workdir");
    state.set_gui_host(Some(Box::new(gui_host)));
    let _ = call_tool(&mut state, "enable_toolset", json!({ "group": "gui" })).expect("enable gui toolset");

    let all_tools = list_tools_for_state(&state);
    let core_names = [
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
    ];
    for name in core_names.into_iter().chain(GUI_TOOL_NAMES) {
        assert!(all_tools.iter().any(|t| t.name == name), "missing tool `{name}`");
    }

    let cases: [(&str, Value); 17] = [
        ("doc_inspect", json!({ "unexpected": true })),
        ("open_file", json!({ "path": sample_csv.display().to_string(), "unexpected": 1 })),
        ("save_file", json!({ "path": "out.curvebook", "unexpected": 1 })),
        ("render_preview", json!({ "target": "document", "unexpected": 1 })),
        ("export", json!({ "path": "out.csv", "format": "csv", "unexpected": 1 })),
        ("command_list", json!({ "unexpected": "x" })),
        ("command_run", json!({ "command_id": "sheet.select", "unexpected": true })),
        ("command_batch", json!({ "commands": [], "unexpected": true })),
        ("list_toolsets", json!({ "unexpected": true })),
        ("enable_toolset", json!({ "group": "stats", "unexpected": true })),
        ("ui_inspect", json!({ "scope": "window", "unexpected": true })),
        ("ui_screenshot", json!({ "target": "workspace", "format": "png", "unexpected": true })),
        ("ui_pointer_gesture", json!({ "action": "click", "x": 1.0, "y": 2.0, "unexpected": true })),
        ("ui_type_text", json!({ "text": "abc", "unexpected": true })),
        ("ui_press_key", json!({ "key": "Enter", "unexpected": true })),
        ("ui_invoke_menu", json!({ "command_id": "file.new", "unexpected": true })),
        ("ui_switch_tab", json!({ "tab": "graphs", "unexpected": true })),
    ];

    for (idx, (name, args)) in cases.iter().enumerate() {
        let resp = call_tool_json(&mut state, (idx + 1) as u64, name, args.clone());
        let is_rejected = resp["error"]["code"] == json!(-32602) || structured_error_code(&resp).as_deref() == Some("bad_input");
        assert!(is_rejected, "tool `{name}` did not reject unknown args with -32602/bad_input: {resp}");
    }

    let modifier_resp = call_tool_json(&mut state, 99, "ui_press_key", json!({ "key": "Enter", "modifiers": { "shift": true, "bogus": true } }));
    assert!(modifier_resp["error"]["code"] == json!(-32602) || structured_error_code(&modifier_resp).as_deref() == Some("bad_input"));

    let (hidden_host, _) = RecordingGuiHost::new();
    let mut non_gui = McpServerState::with_gui_host(Box::new(hidden_host));
    let hidden_gui = call_tool_json(&mut non_gui, 100, "ui_inspect", json!({ "bogus": 1 }));
    assert!(hidden_gui["error"].is_object() || structured_error_code(&hidden_gui).is_some());

    assert!(gui_calls.lock().expect("lock gui_calls").is_empty(), "rejected GUI requests must never reach host");
}

#[test]
fn fa_sec04_04_csv_export_fails_closed_on_failed_result_sheet() {
    let dir = TempDir::new("failed-result-csv").unwrap();
    let mut doc = ProjectDocument::new("Failed Result Sheet Audit").expect("new doc");
    let xy = XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy table");
    let ds = DataSheet::new("data_tbl", "Data", TableArchetype::Xy(xy)).expect("data sheet");
    doc.add_data_sheet(ds).expect("add data");

    let analysis = AnalysisSpec::new("failed_res", "data_tbl", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("analysis");
    let mut failed_res = ResultSheet::new(analysis).expect("failed_res");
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
        assert_eq!(resp["result"]["isError"], json!(true), "export to {file} must fail on Failed ResultSheet: {resp}");
        assert!(!dir.path.join(file).exists(), "failed ResultSheet export must not create {file}");
    }
}

fn run_rpc(state: &mut McpServerState, req: &Value) -> Value {
    let input = frame_cl(req).unwrap();
    let mut output = Vec::new();
    serve(&mut Cursor::new(input), &mut output, state).unwrap();
    let replies = decode_cl_frames(&output).unwrap();
    replies.into_iter().find(|r| r.get("id") == req.get("id")).unwrap()
}

fn call_tool_cl(state: &mut McpServerState, id: i64, name: &str, arguments: Value) -> Value {
    let resp = run_rpc(
        state,
        &json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }),
    );
    assert!(resp.get("error").is_none(), "unexpected JSON-RPC error: {resp}");
    assert_eq!(resp.pointer("/result/isError"), Some(&json!(false)), "tool `{name}` failed: {resp}");
    let text = resp.pointer("/result/content/0/text").and_then(Value::as_str).unwrap();
    serde_json::from_str(text).unwrap()
}

#[test]
fn r45_mcp_robust_fit_renders_not_applicable_status_and_rsdr() {
    let mut state = McpServerState::new();
    call_tool_cl(&mut state, 1, "enable_toolset", json!({ "groups": ["table", "analysis"] }));

    call_tool_cl(
        &mut state,
        2,
        "command_run",
        json!({
            "command_id": "sheet.createData",
            "params": {
                "sheet_id": "xy-1",
                "title": "Decay",
                "kind": "xy",
                "rows": 7,
                "cols": 1,
                "replicates": 1,
                "auto_graph": false
            }
        }),
    );
    call_tool_cl(
        &mut state,
        3,
        "command_run",
        json!({
            "command_id": "table.setXCells",
            "params": {
                "sheet_id": "xy-1",
                "edits": [
                    { "row": 0, "value": 0.0 },
                    { "row": 1, "value": 1.0 },
                    { "row": 2, "value": 2.0 },
                    { "row": 3, "value": 4.0 },
                    { "row": 4, "value": 8.0 },
                    { "row": 5, "value": 12.0 }
                ]
            }
        }),
    );
    call_tool_cl(
        &mut state,
        4,
        "command_run",
        json!({
            "command_id": "table.setCells",
            "params": {
                "sheet_id": "xy-1",
                "edits": [
                    { "row": 0, "col": 0, "subcol": 0, "value": 100.0 },
                    { "row": 1, "col": 0, "subcol": 0, "value": 74.1 },
                    { "row": 2, "col": 0, "subcol": 0, "value": 54.9 },
                    { "row": 3, "col": 0, "subcol": 0, "value": 30.1 },
                    { "row": 4, "col": 0, "subcol": 0, "value": 9.1 },
                    { "row": 5, "col": 0, "subcol": 0, "value": 2.7 },
                    { "row": 6, "col": 0, "subcol": 0, "value": 50.0 }
                ]
            }
        }),
    );

    let fit_cmd = call_tool_cl(
        &mut state,
        5,
        "command_run",
        json!({
            "command_id": "fit.run",
            "params": {
                "sheet_id": "fit-robust",
                "source_sheet_id": "xy-1",
                "kind": "one_phase_decay",
                "method": "robust",
                "confidence_bands": true,
                "prediction_bands": true,
                "emit_covariance_tab": true,
                "interpolate_unknowns": true,
                "comparison": { "method": "f_test", "alternative_equation_id": "straight_line" }
            }
        }),
    );
    assert_eq!(fit_cmd["payload"]["inference_availability"], json!("NotApplicableInRobustMode"));
    assert!(fit_cmd["payload"]["scalars"]["RSDR"]["value"].as_f64().is_some_and(f64::is_finite));

    let inspected = call_tool_cl(&mut state, 6, "doc_inspect", json!({ "sheet_id": "fit-robust", "include_cells": true }));
    assert_eq!(inspected["inference_availability"], json!("NotApplicableInRobustMode"));
    let tabs_str = serde_json::to_string(&inspected["tabs"]).unwrap();
    assert!(tabs_str.contains("Not applicable"));
    assert!(tabs_str.contains("NotApplicableInRobustMode"));
    assert!(!inspected["tabs"].as_array().unwrap().iter().any(|t| t["id"] == "nonlinear_covariance"));

    let sheet_read =
        run_rpc(&mut state, &json!({ "jsonrpc": "2.0", "id": 7, "method": "resources/read", "params": { "uri": "sheet://fit-robust" } }));
    let sheet_text = sheet_read["result"]["contents"][0]["text"].as_str().unwrap();
    let sheet_val: Value = serde_json::from_str(sheet_text).unwrap();
    assert_eq!(sheet_val["inference_availability"], json!("NotApplicableInRobustMode"));
    assert!(sheet_val["scalars"].as_array().unwrap().iter().any(|s| s["key"] == "RSDR"));

    let res_read = run_rpc(&mut state, &json!({ "jsonrpc": "2.0", "id": 8, "method": "resources/read", "params": { "uri": "result://fit-robust" } }));
    let res_text = res_read["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(res_text.contains("\"Not applicable\""));
    assert!(res_text.contains("NotApplicableInRobustMode"));
}

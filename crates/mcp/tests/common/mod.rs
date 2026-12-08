#![forbid(unsafe_code)]
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Shared test helpers for `crates/mcp` integration suites.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ConstantValue, CurveSamplePoint, DataSheet, FittedCurveOverlay, GraphSheet, InfoSheet, NonlinearFitSpec,
    ProjectDocument, RegressionOverlaySpec, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_engine::{Caller, EngineError, Session};
use curvebook_format::{ZipWriter, save_project_file};
use curvebook_mcp::{ContentBlock, GuiSessionHost, McpServerState, ToolCallError, ToolCallResult, call_tool, serve};
use curvebook_platform::sync::Mutex;
use serde_json::{Value, json};

pub type TestResult<T = ()> = Result<T, String>;
pub type RecordedCalls = Arc<Mutex<Vec<(String, Value)>>>;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    fn create(prefix: &str, canonicalize: bool) -> Result<Self, String> {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("cb-mcp-{prefix}-{}-{seq}", std::process::id()));
        if dir.exists() {
            let _ = fs::remove_dir_all(&dir);
        }
        fs::create_dir_all(&dir).map_err(|err| format!("create temp dir `{}`: {err}", dir.display()))?;
        let path = if canonicalize { fs::canonicalize(&dir).unwrap_or(dir) } else { dir };
        Ok(Self { path })
    }

    pub fn new(prefix: &str) -> Result<Self, String> {
        Self::create(prefix, false)
    }

    pub fn new_canonical(prefix: &str) -> Result<Self, String> {
        Self::create(prefix, true)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn child(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub fn env_truthy(var: &str) -> bool {
    std::env::var(var).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

pub fn loopback_required() -> bool {
    env_truthy("CI") || env_truthy("CURVEBOOK_REQUIRE_LOOPBACK")
}

pub fn frame_cl(body: &Value) -> Result<Vec<u8>, String> {
    let raw = serde_json::to_string(body).map_err(|err| format!("serialize request: {err}"))?;
    Ok(format!("Content-Length: {}\r\n\r\n{raw}", raw.len()).into_bytes())
}

pub fn decode_cl_frames(raw: &[u8]) -> Result<Vec<Value>, String> {
    let mut cursor = raw;
    let mut out = Vec::new();
    while !cursor.is_empty() {
        let text = std::str::from_utf8(cursor).map_err(|err| format!("valid utf8: {err}"))?;
        let (headers, rest) = text.split_once("\r\n\r\n").ok_or_else(|| String::from("header separator"))?;
        let len_str = headers.strip_prefix("Content-Length: ").ok_or_else(|| String::from("content-length header"))?.trim();
        let len: usize = len_str.parse().map_err(|err| format!("valid integer: {err}"))?;
        let Some((body, tail)) = rest.as_bytes().split_at_checked(len) else {
            return Err(format!("truncated body: expected {len} bytes, found {}", rest.len()));
        };
        out.push(serde_json::from_slice(body).map_err(|err| format!("json frame: {err}"))?);
        cursor = tail;
    }
    Ok(out)
}

pub fn run_cl_rpc(state: &mut McpServerState, req: &Value) -> Result<Value, String> {
    let input = frame_cl(req)?;
    let mut output = Vec::new();
    serve(&mut Cursor::new(input), &mut output, state).map_err(|err| format!("serve: {err}"))?;
    let mut replies: Vec<Value> = decode_cl_frames(&output)?.into_iter().filter(|frame| frame.get("id").is_some()).collect();
    if replies.len() != 1 {
        return Err(format!("expected 1 response for request {req}, got {}", replies.len()));
    }
    Ok(replies.remove(0))
}

pub fn rpc_roundtrip(state: &mut McpServerState, id: i64, method: &str, params: Value) -> Result<Value, String> {
    let framed = frame_cl(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params,
    }))?;
    let mut out = Vec::new();
    serve(&mut Cursor::new(framed), &mut out, state).map_err(|err| format!("serve {method}: {err}"))?;
    decode_cl_frames(&out)?.into_iter().next().ok_or_else(|| format!("expected response frame for {method}"))
}

pub fn parse_result_json(result: &ToolCallResult) -> Result<Value, String> {
    if let Some(structured) = &result.structured_content {
        return Ok(structured.clone());
    }
    let text = result
        .content
        .iter()
        .find_map(|block| match block {
            ContentBlock::Text { text } => Some(text.as_str()),
            ContentBlock::Image { .. } => None,
        })
        .ok_or_else(|| String::from("tool result missing text block"))?;
    serde_json::from_str(text).map_err(|err| format!("invalid JSON tool payload: {err}"))
}

pub fn encode_base64(bytes: &[u8]) -> String {
    curvebook_platform::base64::encode(bytes)
}

pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    curvebook_platform::base64::decode(input).map_err(|err| err.to_string())
}

pub fn call_ok_json(state: &mut McpServerState, name: &str, args: Value) -> TestResult<Value> {
    let result = call_tool(state, name, args).map_err(|err| format!("{name} protocol failed: {err:?}"))?;
    if result.is_error {
        return Err(format!("expected {name} to succeed, got error: {:?}", result.structured_content));
    }
    parse_result_json(&result)
}

pub fn call_err_json(state: &mut McpServerState, name: &str, args: Value) -> TestResult<Value> {
    let result = call_tool(state, name, args).map_err(|err| format!("{name} protocol failed: {err:?}"))?;
    if !result.is_error {
        return Err(format!("expected {name} to fail, got ok: {:?}", result.structured_content));
    }
    parse_result_json(&result)
}

pub fn call_rpc_tool(state: &mut McpServerState, id: i64, name: &str, arguments: Value) -> TestResult<Value> {
    let resp = run_cl_rpc(state, &json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": arguments } }))?;
    if resp.get("error").is_some() {
        return Err(format!("unexpected JSON-RPC error for {name}: {resp}"));
    }
    resp.get("result").cloned().ok_or_else(|| format!("missing result for {name}: {resp}"))
}

pub fn first_text_json(tool_res: &Value) -> TestResult<Value> {
    if tool_res.get("isError") != Some(&json!(false)) {
        return Err(format!("tool failed: {tool_res}"));
    }
    let text = tool_res.pointer("/content/0/text").and_then(Value::as_str).ok_or_else(|| String::from("first block text missing"))?;
    serde_json::from_str(text).map_err(|err| format!("valid JSON in tool text block: {err}"))
}

pub fn run_ndjson_batch(state: &mut McpServerState, requests: &[Value]) -> TestResult<Vec<Value>> {
    let mut wire = String::new();
    for req in requests {
        wire.push_str(&serde_json::to_string(req).map_err(|err| format!("serialize request: {err}"))?);
        wire.push('\n');
    }
    let mut output = Vec::new();
    serve(&mut Cursor::new(wire.as_bytes()), &mut output, state).map_err(|err| format!("serve ndjson: {err}"))?;
    let text = String::from_utf8(output).map_err(|err| format!("valid utf8: {err}"))?;
    let frames: Vec<Value> =
        text.lines().map(|line| serde_json::from_str(line).map_err(|err| format!("json response: {err}"))).collect::<Result<_, _>>()?;
    Ok(frames.into_iter().filter(|frame| frame.get("id").is_some()).collect())
}

pub fn run_command_steps(state: &mut McpServerState, steps: &[(&str, Value)]) -> TestResult {
    for (command_id, params) in steps {
        call_ok_json(state, "command_run", json!({ "command_id": command_id, "params": params }))?;
    }
    Ok(())
}

pub fn noop_check(_: &Value) -> TestResult {
    Ok(())
}

/// Declarative JSON-RPC round-trip case executed against `McpServerState`.
pub struct RpcCase {
    pub label: &'static str,
    pub method: &'static str,
    pub params: Value,
    pub expected_err_code: Option<i64>,
    pub check: fn(&Value) -> TestResult,
}

pub fn run_rpc_cases(state: &mut McpServerState, start_id: i64, cases: &[RpcCase]) -> TestResult {
    for (idx, case) in cases.iter().enumerate() {
        let reply = rpc_roundtrip(state, start_id + idx as i64, case.method, case.params.clone())?;
        if let Some(code) = case.expected_err_code {
            if reply.pointer("/error/code") != Some(&json!(code)) {
                return Err(format!("{}: expected JSON-RPC error code {code}, got {reply}", case.label));
            }
        } else if reply.get("error").is_some() {
            return Err(format!("{}: unexpected JSON-RPC error: {reply}", case.label));
        }
        (case.check)(&reply).map_err(|e| format!("{}: {e}", case.label))?;
    }
    Ok(())
}

pub enum ToolExpect {
    Ok,
    IsError,
    IsErrorCode(&'static str),
    InvalidParams,
}

/// Declarative `call_tool` case executed against `McpServerState`.
pub struct ToolCallCase {
    pub label: &'static str,
    pub tool: &'static str,
    pub args: Value,
    pub expect: ToolExpect,
    pub check: fn(&Value) -> TestResult,
}

pub fn run_tool_cases(state: &mut McpServerState, cases: &[ToolCallCase]) -> TestResult {
    for case in cases {
        let res = call_tool(state, case.tool, case.args.clone());
        match case.expect {
            ToolExpect::InvalidParams => match res {
                Err(ToolCallError::InvalidParams(_)) => {}
                other => return Err(format!("{}: expected InvalidParams, got {other:?}", case.label)),
            },
            ToolExpect::Ok => {
                let r = res.map_err(|e| format!("{}: protocol error: {e:?}", case.label))?;
                if r.is_error {
                    return Err(format!("{}: expected success, got error {:?}", case.label, r.structured_content));
                }
                let val = parse_result_json(&r)?;
                (case.check)(&val).map_err(|e| format!("{}: {e}", case.label))?;
            }
            ToolExpect::IsError => {
                let r = res.map_err(|e| format!("{}: protocol error: {e:?}", case.label))?;
                if !r.is_error {
                    return Err(format!("{}: expected isError=true, got {r:?}", case.label));
                }
                let val = parse_result_json(&r)?;
                (case.check)(&val).map_err(|e| format!("{}: {e}", case.label))?;
            }
            ToolExpect::IsErrorCode(code) => {
                let r = res.map_err(|e| format!("{}: protocol error: {e:?}", case.label))?;
                if !r.is_error {
                    return Err(format!("{}: expected isError=true ({code}), got {r:?}", case.label));
                }
                let val = parse_result_json(&r)?;
                if val.get("code").and_then(Value::as_str) != Some(code) {
                    return Err(format!("{}: expected error code `{code}`, got {val}", case.label));
                }
                (case.check)(&val).map_err(|e| format!("{}: {e}", case.label))?;
            }
        }
    }
    Ok(())
}

pub type NextGuiError = Arc<Mutex<Option<EngineError>>>;
pub type NextGuiReply = Arc<Mutex<Option<Value>>>;

/// Shared `GuiSessionHost` recording calls and supporting scripted errors, replies, or a hosted `Session`.
pub struct RecordingGuiHost {
    pub calls: RecordedCalls,
    pub next_error: NextGuiError,
    pub next_reply: NextGuiReply,
    pub session: Option<Session>,
}

impl RecordingGuiHost {
    pub const TINY_PNG_B64: &'static str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

    pub fn new() -> (Self, RecordedCalls) {
        let calls = Arc::new(Mutex::named("test.gui.calls", Vec::new()));
        let host = Self {
            calls: Arc::clone(&calls),
            next_error: Arc::new(Mutex::named("test.gui.next_err", None)),
            next_reply: Arc::new(Mutex::named("test.gui.next_reply", None)),
            session: None,
        };
        (host, calls)
    }

    pub fn with_controls() -> (Self, RecordedCalls, NextGuiError, NextGuiReply) {
        let (host, calls) = Self::new();
        let next_error = Arc::clone(&host.next_error);
        let next_reply = Arc::clone(&host.next_reply);
        (host, calls, next_error, next_reply)
    }

    pub fn with_session(session: Session) -> (Self, RecordedCalls, NextGuiReply) {
        let (mut host, calls) = Self::new();
        host.session = Some(session);
        let next_reply = Arc::clone(&host.next_reply);
        (host, calls, next_reply)
    }
}

impl GuiSessionHost for RecordingGuiHost {
    fn call_gui(&mut self, method: &str, params: Value) -> Result<Value, EngineError> {
        if let Ok(mut g) = self.calls.lock_or_recover() {
            g.push((method.to_owned(), params.clone()));
        }
        if let Ok(mut err_slot) = self.next_error.lock_or_recover()
            && let Some(err) = err_slot.take()
        {
            return Err(err);
        }
        if let Ok(mut reply_slot) = self.next_reply.lock_or_recover()
            && let Some(reply) = reply_slot.take()
        {
            return Ok(reply);
        }
        match method {
            "ui.screenshot" => Ok(json!({
                "format": "png",
                "target": params.get("target").cloned().unwrap_or_else(|| json!("workspace")),
                "width_px": params.get("width_px").cloned().unwrap_or_else(|| json!(1024)),
                "height_px": params.get("height_px").cloned().unwrap_or_else(|| json!(640)),
                "dpi": params.get("dpi").cloned().unwrap_or_else(|| json!(144)),
                "bytes_len": 68,
                "data_base64": Self::TINY_PNG_B64,
            })),
            _ => Ok(json!({ "ok": true, "method": method, "params": params })),
        }
    }

    fn hosted_session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    fn hosted_session_mut(&mut self) -> Option<&mut Session> {
        self.session.as_mut()
    }

    fn sync_after_session_mutation(&mut self) {}
}

/// Reusable export/import test fixture builders for MCP suites.
pub struct ExportFixture {
    pub state: McpServerState,
    pub doc: ProjectDocument,
    pub cb_path: PathBuf,
}

impl ExportFixture {
    pub fn workdir_study(dir: &TempDir) -> TestResult<Self> {
        let mut doc = ProjectDocument::new("MCP Export Surface Study").map_err(|e| e.to_string())?;
        let mut info = InfoSheet::new_preseeded("info-1", "Protocol").map_err(|e| e.to_string())?;
        info.set_constant("Date", ConstantValue::Date(String::from("2026-09-01")), None).map_err(|e| e.to_string())?;
        doc.add_info_sheet(info).map_err(|e| e.to_string())?;

        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).map_err(|e| e.to_string())?;
        xy.x_cells[0][0] = Cell::number(1.0);
        xy.x_cells[1][0] = Cell::number(2.0);
        xy.data_sets[0].cells[0][0] = Cell::number(5.0);
        xy.data_sets[0].cells[1][0] = Cell::number(10.0);
        let ds = DataSheet::new("xy-1", "Response", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?;
        let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("gr-1"), &ds).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        doc.add_graph_sheet(gs).map_err(|e| e.to_string())?;
        doc.add_result_sheet(
            ResultSheet::new(AnalysisSpec::new("res-1", "xy-1", AnalysisKind::DescriptiveStats(Default::default())).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

        let cb_path = dir.child("study.curvebook");
        save_project_file(&cb_path, &doc).map_err(|e| e.to_string())?;

        let mut state = McpServerState::with_workdir(dir.path()).map_err(|e| e.to_string())?;
        call_ok_json(&mut state, "open_file", json!({ "path": "study.curvebook" }))?;
        call_ok_json(
            &mut state,
            "command_run",
            json!({ "command_id": "table.setCell", "params": { "sheet_id": "xy-1", "row": 0, "col": 0, "value": 6.5 } }),
        )?;
        let doc = state.session().document().clone();
        Ok(Self { state, doc, cb_path })
    }

    pub fn pending_fit_graph(status: ResultStatus) -> TestResult<McpServerState> {
        let mut doc = ProjectDocument::new("Pending fit").map_err(|e| e.to_string())?;
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).map_err(|e| e.to_string())?;
        for (r, (x, y)) in [(1.0, 10.0), (2.0, 21.0), (3.0, 29.0)].into_iter().enumerate() {
            xy.set_x_cell(r, Cell::number(x)).map_err(|e| e.to_string())?;
            xy.data_sets[0].cells[r][0] = Cell::number(y);
        }
        let ds = DataSheet::new("d", "Dose response", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds.clone()).map_err(|e| e.to_string())?;
        let mut res = ResultSheet::new(
            AnalysisSpec::new("fit", "d", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear")))).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        res.status = status;
        let pt = |x: f64, y: f64| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
        res.fitted_curves.push(FittedCurveOverlay {
            data_set_index: 0,
            equation_id: String::from("linear"),
            converged: true,
            ambiguous: false,
            points: vec![pt(1.0, 10.0), pt(3.0, 30.0)],
        });
        doc.add_result_sheet(res).map_err(|e| e.to_string())?;
        let mut graph = GraphSheet::new_uninitialized_for_data("g", &ds).map_err(|e| e.to_string())?;
        graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new("fit"),
            sample_segments: 20,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: false,
        });
        doc.add_graph_sheet(graph).map_err(|e| e.to_string())?;
        Ok(McpServerState::from_session(Session::from_document(doc)))
    }

    pub fn xlsx_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut zw = ZipWriter::new();
        for (name, xml) in entries {
            zw.add_file(name, xml.as_bytes().to_vec()).expect("add zip entry");
        }
        zw.finish().expect("finish zip")
    }

    pub fn live_engine_session(port: u16, desktop: &Arc<Mutex<Session>>) -> McpServerState {
        let desktop_handler = Arc::clone(desktop);
        McpServerState::with_control_port(port).expect("control port").with_control_handler(move |method, params| match method {
            "engine.execute" => {
                let cmd_id = params.get("command_id").and_then(Value::as_str).ok_or_else(|| String::from("missing command_id"))?;
                let cmd_params = params.get("params").cloned().unwrap_or_else(|| json!({}));
                let cancel = std::sync::atomic::AtomicBool::new(false);
                let mut guard = desktop_handler.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
                match guard.execute_with_caller(cmd_id, cmd_params, Caller::Control, &cancel) {
                    Ok(outcome) => Ok(json!({ "command_id": cmd_id, "mutated": outcome.mutated, "payload": outcome.payload })),
                    Err(err) => Err(err.message().to_owned()),
                }
            }
            other => Err(format!("unexpected live method {other}")),
        })
    }
}

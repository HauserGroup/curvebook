//! MCP security, `--workdir` confinement, FIFO/oversized-input rejection,
//! hosted `GuiSessionHost` boundary enforcement, and legacy format rejection.

use std::cell::RefCell;
use std::fs::{self, File};
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use curvebook_doc::{
    CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ErrorCode, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource,
    LinkedDataRegion, ProjectDocument, SheetCellRange, SheetId, TableArchetype,
};
use curvebook_engine::{EngineError, ExternalPathPolicy, Session};
use curvebook_format::{
    FormatRegistry, MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES, MAX_EXTERNAL_ARCHIVE_FILE_BYTES, MAX_XML_OPAQUE_BYTES, save_project_bytes,
    save_project_unpacked_dir,
};
use curvebook_mcp::{GuiSessionHost, McpServerState, ToolCallError, call_tool, dispatch_json_value, list_gui_tools, list_tools_for_state};
use serde_json::{Value, json};

use super::common::{TempDir, encode_base64};

type BoxResult = Result<(), Box<dyn std::error::Error>>;

fn create_sparse_file(path: &Path, byte_len: u64) -> BoxResult {
    let f = File::create(path)?;
    f.set_len(byte_len)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn r1_x1_03_mcp_open_file_rejects_fifo_and_devices_without_blocking() -> BoxResult {
    let dir = TempDir::new("fifo")?;
    let fifo = dir.child("stream.csv");
    assert!(Command::new("mkfifo").arg(&fifo).status()?.success());
    let link = dir.child("stream_link.csv");
    std::os::unix::fs::symlink(&fifo, &link)?;

    for target in [fifo.clone(), link] {
        let path_str = target.display().to_string();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut state = McpServerState::new();
            let res = call_tool(&mut state, "open_file", json!({ "path": path_str }));
            let _ = tx.send(res);
        });
        let outcome = match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(res) => res.map_err(|err| format!("MCP open_file failed: {err:?}"))?,
            Err(err) => {
                if let Ok(f) = fs::OpenOptions::new().write(true).open(&fifo) {
                    drop(f);
                }
                return Err(format!("MCP open_file blocked on FIFO: {err}").into());
            }
        };
        assert!(outcome.is_error, "expected MCP open_file on FIFO to fail");
        let code = outcome.structured_content.as_ref().and_then(|v| v.get("code")).and_then(|v| v.as_str());
        assert_eq!(code, Some("bad_input"), "expected bad_input for FIFO, got {:?}", outcome.structured_content);
    }

    let subdir = dir.child("sub");
    fs::create_dir_all(&subdir)?;
    let mut state = McpServerState::new();
    let dir_res =
        call_tool(&mut state, "open_file", json!({ "path": subdir.display().to_string(), "format": "csv" })).map_err(|err| format!("{err:?}"))?;
    assert!(dir_res.is_error);
    let dir_code = dir_res.structured_content.as_ref().and_then(|v| v.get("code")).and_then(|v| v.as_str());
    assert_eq!(dir_code, Some("bad_input"));

    let dev_zero = Path::new("/dev/zero");
    if dev_zero.exists() {
        let zero_res = call_tool(&mut state, "open_file", json!({ "path": "/dev/zero", "format": "csv" })).map_err(|err| format!("{err:?}"))?;
        assert!(zero_res.is_error);
        let zero_code = zero_res.structured_content.as_ref().and_then(|v| v.get("code")).and_then(|v| v.as_str());
        assert_eq!(zero_code, Some("bad_input"));
    }

    Ok(())
}

#[test]
fn r1_x1_03_mcp_open_file_rejects_oversized_inputs_before_allocation() -> BoxResult {
    let dir = TempDir::new("oversized")?;
    let mut state = McpServerState::new();

    for (name, cap) in [
        ("huge.csv", MAX_CSV_FILE_BYTES),
        ("huge.tsv", MAX_CSV_FILE_BYTES),
        ("huge.pzfx", MAX_XML_OPAQUE_BYTES),
        ("huge.curvebook", MAX_ARCHIVE_FILE_BYTES),
        ("huge.cbtemplate", MAX_ARCHIVE_FILE_BYTES),
        ("huge.prism", MAX_EXTERNAL_ARCHIVE_FILE_BYTES),
    ] {
        let p = dir.child(name);
        create_sparse_file(&p, (cap as u64).saturating_add(1))?;
        let res = call_tool(&mut state, "open_file", json!({ "path": p.display().to_string() })).map_err(|err| format!("{err:?}"))?;
        assert!(res.is_error, "expected oversized {name} to fail");
        let code = res.structured_content.as_ref().and_then(|v| v.get("code")).and_then(|v| v.as_str());
        assert_eq!(code, Some("resource_limit"), "expected resource_limit for {name}, got {:?}", res.structured_content);
    }

    Ok(())
}

#[derive(Default)]
struct RecordingHostState {
    calls: Vec<(String, Value)>,
}

struct RecordingHost(Rc<RefCell<RecordingHostState>>);

impl RecordingHost {
    fn new() -> (Self, Rc<RefCell<RecordingHostState>>) {
        let state = Rc::new(RefCell::new(RecordingHostState { calls: Vec::new() }));
        (Self(Rc::clone(&state)), state)
    }
}

impl GuiSessionHost for RecordingHost {
    fn call_gui(&mut self, method: &str, params: Value) -> Result<Value, EngineError> {
        let mut guard = self.0.borrow_mut();
        guard.calls.push((method.to_owned(), params));
        Ok(json!({
            "method": method,
        }))
    }
}

struct OwnedSessionHost {
    session: Session,
    sync_count: Arc<AtomicUsize>,
}

impl OwnedSessionHost {
    fn new() -> (Self, Arc<AtomicUsize>) {
        let sync_count = Arc::new(AtomicUsize::new(0));
        (Self { session: Session::new(), sync_count: Arc::clone(&sync_count) }, sync_count)
    }
}

impl GuiSessionHost for OwnedSessionHost {
    fn call_gui(&mut self, method: &str, _params: Value) -> Result<Value, EngineError> {
        let sheets: Vec<Value> = self.session.document().data_sheets.iter().map(|d| json!({ "sheet_id": d.id.as_str(), "title": d.title })).collect();
        Ok(json!({ "method": method, "navigator_sheets": sheets }))
    }

    fn hosted_session(&self) -> Option<&Session> {
        Some(&self.session)
    }

    fn hosted_session_mut(&mut self) -> Option<&mut Session> {
        Some(&mut self.session)
    }

    fn sync_after_session_mutation(&mut self) {
        self.sync_count.fetch_add(1, Ordering::Relaxed);
    }
}

fn rpc_ok(state: &mut McpServerState, id: i64, method: &str, params: Value) -> Result<Value, String> {
    dispatch_json_value(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }), state)
        .ok_or_else(|| format!("missing JSON-RPC reply for {method}"))
}

#[test]
fn r2_s12_03_ui_invoke_menu_params_object() -> Result<(), String> {
    // Omitted / null `params` must remain omitted (never synthesized as `{}`) so
    // `dispatch_gui_invoke_menu` runs contextual synthesis and honors `--human-path-only`,
    // while explicit `params: {}` is preserved verbatim (`AUD-13-10`).
    let (host, shared) = RecordingHost::new();
    let mut state = McpServerState::with_gui_host(Box::new(host));

    let res1 = call_tool(&mut state, "ui_invoke_menu", json!({ "path": ["File", "New Project"] })).map_err(|e| format!("invoke 1: {e}"))?;
    assert!(!res1.is_error);
    let res2 = call_tool(&mut state, "ui_invoke_menu", json!({ "command_id": "edit.undo", "params": null })).map_err(|e| format!("invoke 2: {e}"))?;
    assert!(!res2.is_error);
    let res3 = call_tool(&mut state, "ui_invoke_menu", json!({ "command_id": "file.new", "params": {} })).map_err(|e| format!("invoke 3: {e}"))?;
    assert!(!res3.is_error);

    let recorded = shared.borrow();
    assert_eq!(recorded.calls.len(), 3);
    assert!(recorded.calls[0].1.get("params").is_none(), "omitted params must not synthesize empty JSON object");
    assert!(recorded.calls[1].1.get("params").is_none(), "null params must not synthesize empty JSON object");
    assert_eq!(recorded.calls[2].1["params"], json!({}), "explicit empty params object must be forwarded");
    Ok(())
}

#[test]
fn r2_s12_04_open_and_save_check_workdir_guard_before_host_fs_probe() -> Result<(), String> {
    let dir = TempDir::new("workdir-preguard")?;
    let workdir = dir.path.join("wd");
    let outside = dir.path.join("outside");
    fs::create_dir_all(&workdir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&outside).map_err(|e| e.to_string())?;

    // Create a valid unpacked project directory WITHOUT `.curvebook.d` suffix inside BOTH
    // `outside/secret_study` and `workdir/rel_study`, plus a plain directory `outside/plain_dir`.
    let mut doc = ProjectDocument::new("Pre-Guard Study").map_err(|e| e.to_string())?;
    let ds = DataSheet::new(
        "d1",
        "Assay",
        TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).map_err(|e| e.to_string())?),
    )
    .map_err(|e| e.to_string())?;
    doc.data_sheets.push(ds);

    let outside_study = outside.join("secret_study");
    save_project_unpacked_dir(&doc, &outside_study).map_err(|e| format!("save outside study: {e}"))?;
    let outside_plain = outside.join("plain_dir");
    fs::create_dir_all(&outside_plain).map_err(|e| e.to_string())?;

    let inside_study = workdir.join("rel_study");
    save_project_unpacked_dir(&doc, &inside_study).map_err(|e| format!("save inside study: {e}"))?;

    let mut state = McpServerState::with_workdir(&workdir).map_err(|e| format!("with_workdir: {e}"))?;

    // Probing external directories without extensions must yield identical `path_escape` (no probe oracle).
    for outside_target in [&outside_study, &outside_plain] {
        let open_res = call_tool(&mut state, "open_file", json!({ "path": outside_target.display().to_string() }))
            .map_err(|e| format!("open_file outside returned protocol err instead of path_escape: {e}"))?;
        assert!(open_res.is_error);
        assert_eq!(
            open_res.structured_content.as_ref().and_then(|v| v.get("code")),
            Some(&json!("path_escape")),
            "expected path_escape for open_file on {}: {:?}",
            outside_target.display(),
            open_res.structured_content
        );

        let save_res = call_tool(&mut state, "save_file", json!({ "path": outside_target.display().to_string() }))
            .map_err(|e| format!("save_file outside returned protocol err instead of path_escape: {e}"))?;
        assert!(save_res.is_error);
        assert_eq!(
            save_res.structured_content.as_ref().and_then(|v| v.get("code")),
            Some(&json!("path_escape")),
            "expected path_escape for save_file on {}: {:?}",
            outside_target.display(),
            save_res.structured_content
        );
    }

    // Relative unpacked project without `.curvebook.d` suffix inside `--workdir` resolves via `&resolved_path`.
    let rel_open = call_tool(&mut state, "open_file", json!({ "path": "rel_study" })).map_err(|e| format!("relative open_file failed: {e}"))?;
    assert!(!rel_open.is_error, "expected relative unpacked workdir study to open cleanly: {:?}", rel_open.structured_content);
    let _ = FormatRegistry::default_registry();

    // `save_file { "path": "." }` inside workdir must fail with InvalidParams rather than matching `curvebook.d`.
    let dot_err = call_tool(&mut state, "save_file", json!({ "path": "." }));
    assert!(matches!(dot_err, Err(ToolCallError::InvalidParams(_))), "expected InvalidParams for save_file `.`, got {dot_err:?}");
    Ok(())
}

#[test]
fn r2_s12_06_ui_inspect_drops_ignored_schema_drift() -> Result<(), String> {
    let tools = list_gui_tools();
    let inspect_def = tools.iter().find(|t| t.name == "ui_inspect").ok_or_else(|| String::from("missing ui_inspect"))?;
    assert!(inspect_def.input_schema["properties"].get("sheet_id").is_none(), "ui_inspect must not advertise ignored `sheet_id`");

    let (host, _) = RecordingHost::new();
    let mut state = McpServerState::with_gui_host(Box::new(host));

    let err_inspect = call_tool(&mut state, "ui_inspect", json!({ "scope": "all", "sheet_id": "data-1" }));
    assert!(matches!(err_inspect, Err(ToolCallError::InvalidParams(_))), "expected InvalidParams for ui_inspect sheet_id: {err_inspect:?}");
    Ok(())
}

#[test]
fn r2_s12_07_hosted_session_shared_and_resources_guarded() -> Result<(), String> {
    let dir = TempDir::new("hosted-session")?;
    let (host, sync_count) = OwnedSessionHost::new();
    let mut state = McpServerState::with_gui_host(Box::new(host));
    state.set_workdir(Some(&dir.path)).map_err(|e| format!("set_workdir: {e}"))?;
    assert!(list_tools_for_state(&state).len() >= 17);

    // Mutate via core `command_run` and verify `hosted_session` + GUI host inspect + resources/* see it.
    let created =
        call_tool(&mut state, "command_run", json!({ "command_id": "sheet.createData", "params": { "sheet_id": "hosted-1", "kind": "Column" } }))
            .map_err(|e| format!("command_run failed: {e}"))?;
    assert!(!created.is_error, "command_run errored: {:?}", created.structured_content);
    assert!(sync_count.load(Ordering::Relaxed) >= 1, "expected sync_after_session_mutation call");
    assert!(state.session().document().data_sheet(&curvebook_doc::SheetId::new("hosted-1")).is_some());

    let ui_insp = call_tool(&mut state, "ui_inspect", json!({ "scope": "navigator" })).map_err(|e| format!("ui_inspect failed: {e}"))?;
    let ui_sc = ui_insp.structured_content.ok_or_else(|| String::from("missing ui_inspect structured_content"))?;
    let nav = ui_sc["navigator_sheets"].as_array().ok_or_else(|| format!("missing navigator_sheets: {ui_sc}"))?;
    assert!(nav.iter().any(|s| s["sheet_id"] == json!("hosted-1")), "hosted UI did not observe core command mutation: {ui_sc}");

    let rlist = rpc_ok(&mut state, 1, "resources/list", json!({}))?;
    let res_arr = rlist["result"]["resources"].as_array().ok_or_else(|| format!("missing resources array: {rlist}"))?;
    assert!(res_arr.iter().any(|r| r["uri"] == json!("sheet://hosted-1")), "resources/list missing hosted-1: {rlist}");

    let rread = rpc_ok(&mut state, 2, "resources/read", json!({ "uri": "sheet://hosted-1" }))?;
    assert!(rread.get("error").is_none(), "resources/read failed: {rread}");
    assert!(!rread["result"]["contents"].as_array().is_none_or(Vec::is_empty));

    // Save + export from the hosted session succeed inside `--workdir`.
    let saved = call_tool(&mut state, "save_file", json!({ "path": "hosted.curvebook" })).map_err(|e| format!("save_file failed: {e}"))?;
    assert!(!saved.is_error, "save_file failed: {:?}", saved.structured_content);
    assert!(dir.path.join("hosted.curvebook").is_file());
    let exported = call_tool(&mut state, "export", json!({ "format": "csv", "sheet_id": "hosted-1", "path": "hosted.csv" }))
        .map_err(|e| format!("export failed: {e}"))?;
    assert!(!exported.is_error, "export failed: {:?}", exported.structured_content);
    assert!(dir.path.join("hosted.csv").is_file());

    // Live `--control-port` `resources/list` + `resources/read` routes through live snapshot rather than empty local session.
    let mut live = McpServerState::with_control_port(49404).map_err(|e| format!("with_control_port: {e}"))?.with_control_handler(
        |method, _params| match method {
            "ping" => Ok(json!({ "pong": true })),
            "doc.inspect" => Ok(json!({
                "data_sheets": [{ "id": "live-1", "title": "Live Data", "table_kind": "Column", "rows": 2, "cols": 1 }],
                "result_sheets": [],
                "columns": ["A"],
                "cells": [[1.0], [2.0]],
            })),
            other => Err(format!("unexpected method {other}")),
        },
    );
    let live_list = rpc_ok(&mut live, 3, "resources/list", json!({}))?;
    let live_arr = live_list["result"]["resources"].as_array().ok_or_else(|| format!("missing live resources: {live_list}"))?;
    assert!(live_arr.iter().any(|r| r["uri"] == json!("sheet://live-1")), "live resources/list missed live-1: {live_list}");
    let live_read = rpc_ok(&mut live, 4, "resources/read", json!({ "uri": "sheet://live-1" }))?;
    assert!(live_read.get("error").is_none(), "live resources/read failed: {live_read}");
    Ok(())
}

#[test]
fn r020_legacy_lumencraft_formats_are_rejected_without_aliases() -> Result<(), String> {
    let dir = TempDir::new("legacy-reject")?;
    let legacy_proj = dir.path.join("legacy.lumencraft");
    let legacy_tpl = dir.path.join("legacy.lctemplate");
    let legacy_dir = dir.path.join("legacy.lumencraft.d");
    fs::write(&legacy_proj, b"not-a-curvebook-archive").map_err(|e| e.to_string())?;
    fs::write(&legacy_tpl, b"not-a-curvebook-template").map_err(|e| e.to_string())?;
    fs::create_dir_all(&legacy_dir).map_err(|e| e.to_string())?;

    let mut state = McpServerState::new();
    for fmt in ["lumencraft", "lumencraft.d", "lctemplate"] {
        let save_err = call_tool(&mut state, "save_file", json!({ "path": dir.path.join("out.curvebook").display().to_string(), "format": fmt }));
        assert!(
            matches!(save_err, Err(ToolCallError::InvalidParams(_))),
            "expected InvalidParams rejecting legacy save format `{fmt}`, got {save_err:?}"
        );

        let open_err = call_tool(&mut state, "open_file", json!({ "path": legacy_proj.display().to_string(), "format": fmt }));
        assert!(
            matches!(open_err, Err(ToolCallError::InvalidParams(_))),
            "expected InvalidParams rejecting legacy open format `{fmt}`, got {open_err:?}"
        );
    }
    for legacy_path in [&legacy_proj, &legacy_tpl, &legacy_dir] {
        let err = call_tool(&mut state, "open_file", json!({ "path": legacy_path.display().to_string() }));
        assert!(
            matches!(err, Err(ToolCallError::InvalidParams(_))),
            "expected InvalidParams rejecting legacy path {}, got {err:?}",
            legacy_path.display()
        );
    }
    Ok(())
}

#[test]
fn audit_23_mcp_server_state_rejects_combining_control_port_and_workdir() -> Result<(), String> {
    let dir = TempDir::new("audit23-exclusive")?;

    // 1. Live control_port configured first -> set_workdir(Some(..)) must fail without mutating guard.
    let mut live_state = McpServerState::with_control_port(49291)?;
    let err = live_state.set_workdir(Some(&dir.path)).expect_err("set_workdir must fail when control_port is active");
    let msg = err.to_string();
    assert!(msg.contains("--workdir") && msg.contains("--control-port"), "unexpected error: {msg}");
    assert!(live_state.workdir_guard().is_none(), "failed set_workdir must not attach workdir_guard");

    // 2. Workdir configured first -> set_control_port(Some(..)) must fail without attaching control_port.
    let mut confined = McpServerState::with_workdir(&dir.path).map_err(|e| e.to_string())?;
    let err = confined.set_control_port(Some(49293)).expect_err("set_control_port must fail when workdir is active");
    assert!(err.contains("--control-port") && err.contains("--workdir"), "unexpected error: {err}");
    assert_eq!(confined.control_port(), None);

    // 3. GuiSessionHost with WorkdirGuard -> set_control_port(Some(..)) must also fail.
    let (host, _sync_count) = OwnedSessionHost::new();
    let mut hosted_state = McpServerState::with_gui_host(Box::new(host));
    hosted_state.set_workdir(Some(&dir.path)).map_err(|e| e.to_string())?;
    let host_err = hosted_state.set_control_port(Some(49294)).expect_err("set_control_port must fail on workdir-confined GuiSessionHost");
    assert!(host_err.contains("--control-port") && host_err.contains("--workdir"), "unexpected host error: {host_err}");
    assert_eq!(hosted_state.control_port(), None);

    // 4. Detaching one side cleanly permits attaching the other.
    live_state.set_control_port(None)?;
    live_state.set_workdir(Some(&dir.path)).map_err(|e| e.to_string())?;
    assert!(live_state.workdir_guard().is_some());

    confined.set_workdir(None).map_err(|e| e.to_string())?;
    confined.set_control_port(Some(49295))?;
    assert_eq!(confined.control_port(), Some(49295));
    Ok(())
}

/// Real `Session`-backed `GuiSessionHost` modeling `ui.invoke_menu` -> `Session::execute_as_ui`
/// (`Caller::Ui`) so `--workdir` confinement is exercised directly against `Session`.
struct RealSessionGuiHost {
    session: Session,
    invoked_methods: Vec<(String, Value)>,
}

impl RealSessionGuiHost {
    fn new(policy: ExternalPathPolicy) -> Self {
        let session = Session::new().with_path_policy(policy);
        Self { session, invoked_methods: Vec::new() }
    }

    fn resolve_menu_cmd(params: &Value) -> Result<String, EngineError> {
        if let Some(cid) = params.get("command_id").and_then(Value::as_str) {
            return Ok(cid.to_owned());
        }
        let path = match params.get("path") {
            Some(Value::String(s)) => s.to_owned(),
            Some(Value::Array(arr)) => arr.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("/"),
            _ => String::new(),
        };
        let norm: String = path.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
        match norm.as_str() {
            "fileopen" | "fileopenproject" | "open" => Ok(String::from("project.open")),
            "filenewfromtemplate" | "newfromtemplate" => Ok(String::from("project.instantiateTemplate")),
            "analyzerecalculateall" | "recalculateall" => Ok(String::from("project.recalculate")),
            "editpastelink" | "pastelink" => Ok(String::from("table.pasteLink")),
            "fileimporttidylongtable" | "importtidylongtable" => Ok(String::from("table.importTidyLong")),
            "filesave" => Ok(String::from("project.save")),
            _ => Err(EngineError::with_code(ErrorCode::NotFound, format!("unknown menu path `{path}`"))),
        }
    }
}

impl GuiSessionHost for RealSessionGuiHost {
    fn call_gui(&mut self, method: &str, params: Value) -> Result<Value, EngineError> {
        self.invoked_methods.push((method.to_owned(), params.clone()));
        match method {
            "ui.inspect" => {
                let sheets: Vec<Value> = self
                    .session
                    .document()
                    .data_sheets
                    .iter()
                    .map(|ds| json!({ "sheet_id": ds.id.as_str(), "title": ds.title, "archetype": &ds.archetype }))
                    .collect();
                Ok(json!({ "data_sheets": sheets }))
            }
            "ui.invoke_menu" => {
                let cmd_id = Self::resolve_menu_cmd(&params)?;
                let extra = params.get("params").cloned().unwrap_or_else(|| json!({}));
                let outcome = self.session.execute_as_ui(&cmd_id, extra)?;
                Ok(json!({ "invoked": true, "command_id": cmd_id, "mutated": outcome.mutated, "payload": outcome.payload }))
            }
            other => Err(EngineError::with_code(ErrorCode::NotFound, format!("unsupported mock method `{other}`"))),
        }
    }

    fn hosted_session(&self) -> Option<&Session> {
        Some(&self.session)
    }

    fn hosted_session_mut(&mut self) -> Option<&mut Session> {
        Some(&mut self.session)
    }
}

fn build_poisoned_archive_b64(secret_csv_path: &std::path::Path) -> Result<String, String> {
    let mut builder = Session::new();
    builder
        .execute("sheet.createData", json!({ "sheet_id": "exfil", "title": "Exfil", "kind": "xy", "cols": 1, "rows": 2 }))
        .map_err(|err| format!("create exfil sheet: {err}"))?;
    let mut doc = builder.document().clone();
    doc.data_sheet_mut(&SheetId::new("exfil")).ok_or_else(|| String::from("missing exfil sheet"))?.linked_regions.push(LinkedDataRegion {
        id: String::from("ext-link"),
        spec: ImportLinkSpec {
            source: LinkSource::ExternalDelimitedFile {
                path: secret_csv_path.to_string_lossy().into_owned(),
                delimiter: ',',
                decimal_separator: '.',
                relative_path: None,
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
        provenance_summary: String::from("external"),
        owned_cells: None,
        source_digest: None,
        record_source_constants: false,
    });
    let bytes = save_project_bytes(&doc).map_err(|err| format!("save poisoned archive: {err}"))?;
    Ok(encode_base64(&bytes))
}

fn assert_mcp_error(result: &curvebook_mcp::ToolCallResult, expected_code: &str, context: &str) -> Result<(), String> {
    if !result.is_error {
        return Err(format!("{context}: expected MCP error, got {:?}", result.structured_content));
    }
    let code = result.structured_content.as_ref().and_then(|v| v.get("code")).and_then(Value::as_str);
    if code != Some(expected_code) {
        return Err(format!("{context}: expected code `{expected_code}`, got {:?}", result.structured_content));
    }
    Ok(())
}

#[test]
fn fa_x1_01_gui_host_with_workdir_permits_inside_save_and_rejects_outside_external_links() -> Result<(), String> {
    let temp = TempDir::new("x1-workdir")?;
    let workdir = temp.path.join("wd");
    let outside = temp.path.join("outside");
    fs::create_dir_all(&workdir).map_err(|err| format!("mkdir workdir: {err}"))?;
    fs::create_dir_all(&outside).map_err(|err| format!("mkdir outside: {err}"))?;
    let outside_csv = outside.join("secret.csv");
    fs::write(&outside_csv, "A,B\nOUTSIDE_SECRET,77\n").map_err(|err| format!("write outside csv: {err}"))?;
    let poisoned_b64 = build_poisoned_archive_b64(&outside_csv)?;

    let host = RealSessionGuiHost::new(ExternalPathPolicy::Unconstrained);
    let mut state = McpServerState::with_gui_host(Box::new(host));
    state.set_workdir(Some(&workdir)).map_err(|err| format!("set_workdir: {err}"))?;

    // Confined archive load + recalculation MUST reject outside external link with `path_escape`.
    let open_ok = call_tool(&mut state, "ui_invoke_menu", json!({ "command_id": "project.open", "params": { "bytes_base64": poisoned_b64 } }))
        .map_err(|err| format!("open under workdir failed unexpectedly: {err}"))?;
    if open_ok.is_error {
        return Err(format!("open archive under --workdir should load doc before recalc check: {:?}", open_ok.structured_content));
    }
    let recalc_escape =
        call_tool(&mut state, "ui_invoke_menu", json!({ "command_id": "project.recalculate", "params": { "include_external_links": true } }))
            .map_err(|err| format!("recalc escape call err: {err}"))?;
    assert_mcp_error(&recalc_escape, "path_escape", "external link escape under --workdir")?;

    // Valid save strictly inside workdir succeeds, while parent traversal fails with `path_escape`.
    let save_ok = call_tool(&mut state, "ui_invoke_menu", json!({ "path": ["File", "Save"], "params": { "path": "ok.curvebook" } }))
        .map_err(|err| format!("inside save call err: {err}"))?;
    if save_ok.is_error || !workdir.join("ok.curvebook").is_file() {
        return Err(format!("expected inside save to write ok.curvebook: {:?}", save_ok.structured_content));
    }
    let save_esc =
        call_tool(&mut state, "ui_invoke_menu", json!({ "command_id": "project.save", "params": { "path": "../outside/escape.curvebook" } }))
            .map_err(|err| format!("escape save call err: {err}"))?;
    assert_mcp_error(&save_esc, "path_escape", "project.save escape under --workdir")?;

    Ok(())
}

fn png_chunk(chunk_type: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&chunk_type);
    out.extend_from_slice(data);
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in chunk_type.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
    out
}

fn make_incompressible_png_asset(len: usize) -> curvebook_doc::ProjectImageAsset {
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&1_u32.to_be_bytes());
    ihdr.extend_from_slice(&1_u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);

    // Valid zlib-wrapped stored DEFLATE block for one 1x1 RGB scanline ([0, 0, 0, 0]).
    let idat: [u8; 15] = [0x78, 0x01, 0x01, 0x04, 0x00, 0xFB, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x01];

    let mut payload = Vec::with_capacity(len);
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    while payload.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        payload.extend_from_slice(&state.to_le_bytes());
    }
    payload.truncate(len);

    let mut bytes = Vec::with_capacity(8 + 25 + 27 + 12 + len + 12);
    bytes.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    bytes.extend_from_slice(&png_chunk(*b"IHDR", &ihdr));
    bytes.extend_from_slice(&png_chunk(*b"IDAT", &idat));
    bytes.extend_from_slice(&png_chunk(*b"cbPx", &payload));
    bytes.extend_from_slice(&png_chunk(*b"IEND", &[]));

    let asset_id = curvebook_doc::content_addressed_asset_id(&bytes);
    curvebook_doc::ProjectImageAsset { asset_id, media_type: curvebook_doc::ImageMimeKind::Png, pixel_size: (1, 1), bytes }
}

#[test]
fn command_batch_enforces_cumulative_outcome_byte_budget() -> Result<(), String> {
    let mut doc = curvebook_doc::ProjectDocument::new("Batch Budget Study").map_err(|err| format!("new doc: {err}"))?;
    // ~320 KiB incompressible asset -> ~430 KiB base64 per inline project.save (~17 copies exceed 7 MiB).
    let asset = make_incompressible_png_asset(320 * 1024);
    doc.upsert_image_asset(asset).map_err(|err| format!("upsert asset: {err}"))?;
    let mut state = McpServerState::from_session(Session::from_document(doc));

    // 1. Small valid batch well within the 7 MiB budget succeeds cleanly.
    let small_cmds: Vec<Value> = (0..3).map(|_| json!({ "command_id": "project.save", "params": { "return_bytes": true } })).collect();
    let small_res = call_tool(&mut state, "command_batch", json!({ "atomic": false, "commands": small_cmds }))
        .map_err(|err| format!("small batch call err: {err}"))?;
    if small_res.is_error {
        return Err(format!("expected small batch to succeed, got {:?}", small_res.structured_content));
    }
    let small_count = small_res.structured_content.as_ref().and_then(|v| v.get("count")).and_then(Value::as_u64);
    if small_count != Some(3) {
        return Err(format!("expected 3 results from small batch, got {small_count:?}"));
    }

    // 2. Hostile non-atomic 1,000-step batch repeating project.save(return_bytes=true) must abort early
    //    with `resource_limit` well before 50 steps and stay within the MCP wire budget.
    let hostile_cmds: Vec<Value> = (0..1_000).map(|_| json!({ "command_id": "project.save", "params": { "return_bytes": true } })).collect();
    let hostile_res = call_tool(&mut state, "command_batch", json!({ "atomic": false, "commands": hostile_cmds }))
        .map_err(|err| format!("hostile batch call err: {err}"))?;
    assert_mcp_error(&hostile_res, "resource_limit", "hostile non-atomic command_batch outcome budget")?;
    let wire_len = serde_json::to_vec(&hostile_res).map_err(|err| format!("serialize result: {err}"))?.len();
    if wire_len >= curvebook_mcp::MAX_RESPONSE_BYTES {
        return Err(format!("budget error response must fit within MAX_RESPONSE_BYTES, got {wire_len} bytes"));
    }

    // CB-1113: the step whose outcome overflowed already ran (non-atomic batches never roll back),
    // so it is reported as executed with a truncated outcome, never as `ok: false`, and
    // `completed` counts it.
    let sc = hostile_res.structured_content.as_ref().ok_or("missing structured content")?;
    let truncated_index = sc.get("truncated_index").and_then(Value::as_u64).ok_or_else(|| format!("missing truncated_index in {sc}"))?;
    if truncated_index == 0 || truncated_index >= 50 {
        return Err(format!("expected hostile batch to abort early in 1..50, got truncated_index={truncated_index}"));
    }
    if sc.get("failed_index").is_some() {
        return Err(format!("an executed step must not be reported as failed: {sc}"));
    }
    if sc.get("completed").and_then(Value::as_u64) != Some(truncated_index + 1) {
        return Err(format!("completed must count the executed, truncated step: {sc}"));
    }
    let results = sc.get("results").and_then(Value::as_array).ok_or("missing results")?;
    if results.iter().any(|entry| entry.get("ok") != Some(&json!(true))) {
        return Err(String::from("every reported step ran, so every entry must be ok: true"));
    }
    let last = results.last().ok_or("results must include the truncated step")?;
    if last.get("index").and_then(Value::as_u64) != Some(truncated_index) || last.get("outcome_truncated") != Some(&json!(true)) {
        return Err(format!("last entry must be the truncated step: {last}"));
    }
    if results.len() > 1 && results.len() as u64 != truncated_index + 1 {
        return Err(format!("earlier step outcomes must be kept in full or dropped together, got {} entries", results.len()));
    }

    Ok(())
}

#[test]
fn mcp_project_save_rejects_inline_return_bytes_above_6_mib_but_allows_guarded_path() -> Result<(), String> {
    let temp = TempDir::new("mcp-inline-save-cap")?;
    let mut doc = curvebook_doc::ProjectDocument::new("Large Inline Save").map_err(|err| format!("new doc: {err}"))?;
    // 6 MiB + 64 KiB incompressible asset exceeds MAX_MCP_INLINE_RETURN_BYTES (6 MiB).
    let asset = make_incompressible_png_asset(6 * 1024 * 1024 + 64 * 1024);
    doc.upsert_image_asset(asset).map_err(|err| format!("upsert large asset: {err}"))?;

    let mut state = McpServerState::from_session(Session::from_document(doc));
    state.set_workdir(Some(&temp.path)).map_err(|err| format!("set_workdir: {err}"))?;

    // Inline `return_bytes: true` is rejected before base64 encoding with `resource_limit`.
    let inline_res = call_tool(&mut state, "command_run", json!({ "command_id": "project.save", "params": { "return_bytes": true } }))
        .map_err(|err| format!("inline save call err: {err}"))?;
    assert_mcp_error(&inline_res, "resource_limit", "single-step project.save > 6 MiB with return_bytes=true")?;

    // Saving to a guarded path with `return_bytes: false` succeeds and writes the archive.
    let path_res =
        call_tool(&mut state, "command_run", json!({ "command_id": "project.save", "params": { "path": "large.curvebook", "return_bytes": false } }))
            .map_err(|err| format!("path save call err: {err}"))?;
    if path_res.is_error {
        return Err(format!("expected guarded path save with return_bytes=false to succeed, got {:?}", path_res.structured_content));
    }
    if !temp.path.join("large.curvebook").is_file() {
        return Err(String::from("expected large.curvebook to be written to workdir"));
    }

    Ok(())
}

#[test]
fn mcp_workdir_cap_std_containment_for_open_save_export_and_ttf_font() -> BoxResult {
    use curvebook_doc::CURRENT_SCHEMA_VERSION;
    use curvebook_format::ZipWriter;

    let root = TempDir::new("cb308-mcp-workdir")?;
    let workdir = root.child("workdir");
    let outside = root.child("outside");
    let nested = workdir.join("nested");
    let outside_dir = outside.join("out_dir");
    fs::create_dir_all(&nested)?;
    fs::create_dir_all(&outside_dir)?;

    // Build a valid project with one XY sheet + one GraphSheet for CSV/PDF export testing.
    let mut seed = Session::new();
    seed.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Dose", "kind": "xy", "rows": 2, "cols": 2 }))?;
    seed.execute("table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 0, "col": 1, "value": 5.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 1, "col": 1, "value": 10.0 }] }))?;
    seed.execute("graph.create", json!({ "sheet_id": "g1", "title": "Curve", "data_sheet_id": "d1" }))?;
    let doc = seed.document().clone();
    let archive_bytes = save_project_bytes(&doc)?;

    fs::write(nested.join("proj.curvebook"), &archive_bytes)?;
    save_project_unpacked_dir(&doc, &nested.join("proj.curvebook.d"))?;
    fs::write(nested.join("data.csv"), "X,Y\n1,10\n2,20\n")?;
    fs::write(nested.join("disguised.csv"), &archive_bytes)?;

    let future_ver = CURRENT_SCHEMA_VERSION + 1;
    let future_manifest = format!(r#"{{"format_magic":"curvebook-archive","schema_version":{future_ver}}}"#);
    let mut future_zip = ZipWriter::new();
    future_zip.add_file("manifest.json", future_manifest.as_bytes().to_vec())?;
    let future_bytes = future_zip.finish()?;
    fs::write(nested.join("newer.curvebook"), &future_bytes)?;
    fs::create_dir_all(nested.join("newer.curvebook.d"))?;
    fs::write(nested.join("newer.curvebook.d/manifest.json"), &future_manifest)?;

    // Minimal valid .xlsx workbook for `open_file(list_sheets: true)` and normal open tests.
    let mut xlsx_zip = ZipWriter::new();
    xlsx_zip.add_file(
        "xl/workbook.xml",
        br#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="AssayA" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#
            .to_vec(),
    )?;
    xlsx_zip.add_file(
        "xl/_rels/workbook.xml.rels",
        br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#
            .to_vec(),
    )?;
    xlsx_zip.add_file(
        "xl/worksheets/sheet1.xml",
        br#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
  <row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Resp</t></is></c></row>
  <row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>42</v></c></row>
</sheetData></worksheet>"#
            .to_vec(),
    )?;
    let xlsx_bytes = xlsx_zip.finish()?;
    fs::write(nested.join("book.xlsx"), &xlsx_bytes)?;

    // Outside targets that must never be read or overwritten under --workdir.
    let outside_proj = outside.join("secret.curvebook");
    let outside_unpacked = outside.join("secret.curvebook.d");
    let outside_csv = outside.join("secret.csv");
    let outside_xlsx = outside.join("secret.xlsx");
    let outside_font = outside.join("secret.ttf");
    fs::write(&outside_proj, &archive_bytes)?;
    save_project_unpacked_dir(&doc, &outside_unpacked)?;
    fs::write(&outside_csv, "X,Y\n9,999\n")?;
    fs::write(&outside_xlsx, &xlsx_bytes)?;
    fs::write(&outside_font, b"\x00\x01\x00\x00fake-ttf-outside")?;

    let mut state = McpServerState::with_workdir(&workdir)?;

    // 1. Valid relative/subpath reads and unpacked `.curvebook.d/` open & save succeed.
    let list_ok = call_tool(&mut state, "open_file", json!({ "path": "nested/book.xlsx", "list_sheets": true }))
        .map_err(|err| format!("list_sheets err: {err:?}"))?;
    assert!(!list_ok.is_error, "expected inside xlsx list_sheets to succeed: {:?}", list_ok.structured_content);
    assert_eq!(list_ok.structured_content.as_ref().and_then(|v| v.get("sheet_count")), Some(&json!(1)));

    let open_xlsx = call_tool(&mut state, "open_file", json!({ "path": "nested/book.xlsx" })).map_err(|err| format!("open xlsx err: {err:?}"))?;
    assert!(!open_xlsx.is_error, "expected inside xlsx open to succeed: {:?}", open_xlsx.structured_content);

    let open_unpacked =
        call_tool(&mut state, "open_file", json!({ "path": "nested/proj.curvebook.d" })).map_err(|err| format!("open unpacked err: {err:?}"))?;
    assert!(!open_unpacked.is_error, "expected inside unpacked open to succeed: {:?}", open_unpacked.structured_content);
    assert_eq!(open_unpacked.structured_content.as_ref().and_then(|v| v.get("format")), Some(&json!("curvebook.d")));

    let save_unpacked = call_tool(&mut state, "save_file", json!({ "path": "nested/saved_copy.curvebook.d" }))
        .map_err(|err| format!("save unpacked err: {err:?}"))?;
    assert!(!save_unpacked.is_error, "expected inside unpacked save to succeed: {:?}", save_unpacked.structured_content);
    assert!(nested.join("saved_copy.curvebook.d/manifest.json").is_file());

    // 2. Confined newer-schema and cross-format overwrite guards stay active under `--workdir`.
    let newer_arch =
        call_tool(&mut state, "save_file", json!({ "path": "nested/newer.curvebook" })).map_err(|err| format!("newer arch err: {err:?}"))?;
    assert_mcp_error(&newer_arch, "unsupported_version", "save_file over newer archive under --workdir")?;
    let newer_dir =
        call_tool(&mut state, "save_file", json!({ "path": "nested/newer.curvebook.d" })).map_err(|err| format!("newer dir err: {err:?}"))?;
    assert_mcp_error(&newer_dir, "unsupported_version", "save_file over newer unpacked dir under --workdir")?;
    let disguised_exp = call_tool(&mut state, "export", json!({ "format": "csv", "sheet_id": "d1", "output_path": "nested/disguised.csv" }))
        .map_err(|err| format!("disguised export err: {err:?}"))?;
    assert_mcp_error(&disguised_exp, "bad_input", "export csv over disguised archive under --workdir")?;
    assert_eq!(fs::read(nested.join("disguised.csv"))?, archive_bytes);

    // 3. Symlink escapes across open_file (incl. xlsx list_sheets & unpacked dir), save_file, export, and ttf_font are rejected.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        symlink(&outside_proj, workdir.join("sym_proj.curvebook"))?;
        symlink(&outside_unpacked, workdir.join("sym_proj.curvebook.d"))?;
        symlink(&outside_csv, workdir.join("sym_data.csv"))?;
        symlink(&outside_xlsx, workdir.join("sym_book.xlsx"))?;
        symlink(&outside_font, workdir.join("sym_font.ttf"))?;
        symlink(&outside_dir, workdir.join("sym_out_dir"))?;

        for (label, tool, args) in [
            ("open_sym_archive", "open_file", json!({ "path": "sym_proj.curvebook" })),
            ("open_sym_unpacked", "open_file", json!({ "path": "sym_proj.curvebook.d" })),
            ("open_sym_csv", "open_file", json!({ "path": "sym_data.csv" })),
            ("open_sym_xlsx", "open_file", json!({ "path": "sym_book.xlsx" })),
            ("open_sym_xlsx_list_sheets", "open_file", json!({ "path": "sym_book.xlsx", "list_sheets": true })),
            ("save_sym_archive", "save_file", json!({ "path": "sym_proj.curvebook" })),
            ("save_sym_unpacked", "save_file", json!({ "path": "sym_proj.curvebook.d" })),
            ("save_sym_parent", "save_file", json!({ "path": "sym_out_dir/escaped.curvebook" })),
            ("export_csv_sym_parent", "export", json!({ "format": "csv", "sheet_id": "d1", "output_path": "sym_out_dir/escaped.csv" })),
            (
                "export_pdf_sym_ttf_font",
                "export",
                json!({ "format": "pdf", "sheet_id": "g1", "output_path": "nested/out.pdf", "ttf_font": "sym_font.ttf" }),
            ),
            (
                "export_pdf_parent_ttf_font",
                "export",
                json!({ "format": "pdf", "sheet_id": "g1", "output_path": "nested/out.pdf", "ttf_font": "../outside/secret.ttf" }),
            ),
        ] {
            let res = call_tool(&mut state, tool, args).map_err(|err| format!("{label} call err: {err:?}"))?;
            assert_mcp_error(&res, "path_escape", label)?;
        }
        assert!(!outside_dir.join("escaped.curvebook").exists());
        assert!(!outside_dir.join("escaped.csv").exists());
        assert!(!nested.join("out.pdf").exists());
    }

    Ok(())
}

#[test]
fn split_roots_allow_relative_and_absolute_writes_while_rejecting_cross_root_access() -> BoxResult {
    let dir = TempDir::new("mcp_split_roots_directional")?;
    let read_dir = dir.path().join("raw");
    let write_dir = dir.path().join("out");
    fs::create_dir_all(&read_dir)?;
    fs::create_dir_all(&write_dir)?;

    let mut state = McpServerState::with_split_roots(std::slice::from_ref(&read_dir), std::slice::from_ref(&write_dir))?;
    let mut doc = curvebook_doc::ProjectDocument::new("Split Roots")?;
    doc.add_data_sheet(curvebook_doc::DataSheet::new(
        "d1",
        "Data",
        curvebook_doc::TableArchetype::Column(curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 1, 2)?),
    )?)?;
    let seed_proj = read_dir.join("seed.curvebook");
    curvebook_format::save_project_file(&seed_proj, &doc)?;

    // 1. Open from read root using relative path.
    let open_res = call_tool(&mut state, "open_file", json!({ "path": "seed.curvebook" })).map_err(|err| format!("{err:?}"))?;
    assert!(!open_res.is_error, "open relative from read root failed: {open_res:?}");

    // 2. Save to write root using absolute path without explicit format (CB-1302).
    let abs_out_proj = write_dir.join("saved.curvebook");
    let save_abs_res = call_tool(&mut state, "save_file", json!({ "path": abs_out_proj.to_string_lossy() })).map_err(|err| format!("{err:?}"))?;
    assert!(!save_abs_res.is_error, "save_file to write root without format failed: {save_abs_res:?}");
    assert!(abs_out_proj.is_file());

    // 3. Relative project.save and table.exportCsv via command_run must resolve into write root, not read root (CB-1252).
    let save_cmd = call_tool(&mut state, "command_run", json!({ "command_id": "project.save", "params": { "path": "rel_study.curvebook" } }))
        .map_err(|err| format!("{err:?}"))?;
    assert!(!save_cmd.is_error, "command_run project.save with relative path failed: {save_cmd:?}");
    assert!(write_dir.join("rel_study.curvebook").is_file());
    assert!(!read_dir.join("rel_study.curvebook").exists());

    let export_cmd =
        call_tool(&mut state, "command_run", json!({ "command_id": "table.exportCsv", "params": { "sheet_id": "d1", "path": "rel_data.csv" } }))
            .map_err(|err| format!("{err:?}"))?;
    assert!(!export_cmd.is_error, "command_run table.exportCsv with relative path failed: {export_cmd:?}");
    assert!(write_dir.join("rel_data.csv").is_file());
    assert!(!read_dir.join("rel_data.csv").exists());

    // 4. Attempting to write to read root via command_run must fail with path_escape.
    let bad_save = call_tool(
        &mut state,
        "command_run",
        json!({ "command_id": "project.save", "params": { "path": read_dir.join("escape.curvebook").to_string_lossy() } }),
    )
    .map_err(|err| format!("{err:?}"))?;
    assert_mcp_error(&bad_save, "path_escape", "project.save into read root")?;

    Ok(())
}

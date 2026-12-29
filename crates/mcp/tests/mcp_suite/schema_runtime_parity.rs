//! MCP schema-vs-runtime parity guard (`same-everywhere`):
//! 1. Exhaustive unknown-key and schema-property/enum parity across every core and GUI tool.
//! 2. Mode-specific inapplicable-option and contradictory-flag refusal across `inspect_project`,
//!    `list_commands`, `list_toolsets`, `enable_toolset`, `ui_pointer_gesture`, `ui_switch_tab`,
//!    `open_file`, `export_file`, and `sheet://`/`graph://` resources.
//! 3. Headless vs live-attach `inspect_project` `max_scalars` parity for `variables.result_scalars`.

use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

use curvebook_doc::{
    AnalysisKind, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, GraphSheet, InfoSheet, LayoutSheet, LayoutSpec, ProjectDocument,
    SheetId, TableArchetype,
};
use curvebook_engine::{Caller, Session};
use curvebook_format::ZipWriter;
use curvebook_format::registry::DESC_PRISM;
use curvebook_mcp::{McpServerState, ResourceError, ToolCallError, call_tool, list_gui_tools, list_tools, read_resource};
use curvebook_platform::sync::Mutex;
use serde_json::{Map, Value, json};

use super::common::{RecordingGuiHost, TempDir, TestResult, call_ok_json};

const UNKNOWN_PROBE_KEY: &str = "__unknown_parity_probe__";

/// Audited allowlist for intentionally hidden legacy runtime parameters/aliases that are pinned
/// by backwards-compatibility tests and deliberately omitted from the public MCP schemas.
const LEGACY_RUNTIME_ALIASES: &[(&str, &str)] = &[
    ("export_file", "path"),
    ("export_file", "experimental"),
    ("save_file", "format:pzfx"),
    ("save_file", "format:.prism"),
    ("list_commands", "detail:summary"),
    ("open_file", "subcolumn_mode:none"),
    ("ui_pointer_gesture", "action:tap"),
    ("ui_pointer_gesture", "action:scroll"),
];

fn make_rich_project_session() -> Result<Session, String> {
    let mut doc = ProjectDocument::new("Parity Study").map_err(|e| e.to_string())?;
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).map_err(|e| e.to_string())?;
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Treated");
    for r in 0..5 {
        col.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(10.0 + r as f64);
        col.data_sets[1].cells[r][0] = curvebook_doc::Cell::number(20.0 + r as f64 * 1.5);
    }
    let ds = DataSheet::new("d1", "Assay", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
    let gs = GraphSheet::new_uninitialized_for_data("g1", &ds).map_err(|e| e.to_string())?;
    let info = InfoSheet::new_preseeded("info1", "Study Info").map_err(|e| e.to_string())?;
    let layout = LayoutSheet::new("l1", "Figure 1", LayoutSpec::default()).map_err(|e| e.to_string())?;
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    doc.add_info_sheet(info).map_err(|e| e.to_string())?;
    doc.add_graph_sheet(gs).map_err(|e| e.to_string())?;
    doc.add_layout_sheet(layout).map_err(|e| e.to_string())?;

    let mut session = Session::from_document(doc);
    let kind = AnalysisKind::DescriptiveStats(DescriptiveSpec::for_new_analysis());
    session.execute("analysis.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": kind })).map_err(|e| e.to_string())?;
    Ok(session)
}

fn write_minimal_xlsx(path: &std::path::Path) -> Result<(), String> {
    let mut zip = ZipWriter::new();
    zip.add_file(
        "xl/workbook.xml",
        b"<?xml version=\"1.0\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"S1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>".to_vec(),
    )
    .map_err(|e| e.to_string())?;
    zip.add_file(
        "xl/_rels/workbook.xml.rels",
        b"<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>".to_vec(),
    )
    .map_err(|e| e.to_string())?;
    zip.add_file(
        "xl/worksheets/sheet1.xml",
        b"<?xml version=\"1.0\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData></worksheet>".to_vec(),
    )
    .map_err(|e| e.to_string())?;
    fs::write(path, zip.finish().map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

fn make_live_session_state(session: Session) -> McpServerState {
    let shared = Arc::new(Mutex::named("test.schema_parity.live", session));
    let shared_for_handler = Arc::clone(&shared);
    McpServerState::with_control_port(49411).expect("control port").with_control_handler(move |method, params| {
        let mut guard = shared_for_handler.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
        match method {
            "state.snapshot" => Ok(json!({
                "active_sheet_id": "d1",
                "title": guard.document().title,
                "dirty": guard.is_dirty(),
            })),
            "doc.inspect" => {
                if let Some(sid) = params.get("sheet_id").and_then(Value::as_str) {
                    let id = SheetId::new(sid);
                    if let Some(rs) = guard.document().result_sheet(&id) {
                        return Ok(json!({
                            "section": "analyses",
                            "id": rs.id.as_str(),
                            "title": rs.title(),
                            "status": rs.status,
                            "tabs_count": rs.tabs.len(),
                            "scalars_count": rs.scalars.len(),
                            "checklist_count": rs.checklist.len(),
                        }));
                    }
                    return Err(format!("unknown sheet {sid}"));
                }
                let doc = guard.document();
                let data_sheets: Vec<Value> = doc
                    .data_sheets
                    .iter()
                    .map(|ds| {
                        json!({
                            "id": ds.id.as_str(),
                            "title": ds.title,
                            "kind": ds.kind().label(),
                            "rows": ds.archetype.row_count(),
                            "columns": ds.archetype.column_count(),
                        })
                    })
                    .collect();
                let result_sheets: Vec<Value> = doc
                    .result_sheets
                    .iter()
                    .map(|rs| {
                        json!({
                            "id": rs.id.as_str(),
                            "title": rs.title(),
                            "source_sheet_id": rs.analysis.source_sheet_id.as_ref().map(SheetId::as_str),
                            "status": rs.status,
                            "tabs_count": rs.tabs.len(),
                            "scalars_count": rs.scalars.len(),
                            "checklist_count": rs.checklist.len(),
                        })
                    })
                    .collect();
                Ok(json!({
                    "title": doc.title,
                    "schema_version": doc.schema_version,
                    "dirty": guard.is_dirty(),
                    "counts": {
                        "total": doc.total_sheet_count(),
                        "data": doc.data_sheets.len(),
                        "info": doc.info_sheets.len(),
                        "analyses": doc.result_sheets.len(),
                        "graphs": doc.graph_sheets.len(),
                        "layouts": doc.layout_sheets.len(),
                    },
                    "data_sheets": data_sheets,
                    "info_sheets": [],
                    "result_sheets": result_sheets,
                    "graph_sheets": [],
                    "layout_sheets": [],
                    "hooks": [],
                }))
            }
            "doc.export" => {
                let fmt_str = params.get("format").and_then(Value::as_str).unwrap_or("json");
                let fmt = curvebook_engine::services::DocumentExportFormat::parse(fmt_str).map_err(|e| e.to_string())?;
                if fmt == curvebook_engine::services::DocumentExportFormat::Json {
                    let sid = params.get("sheet_id").and_then(Value::as_str).ok_or_else(|| String::from("missing sheet_id"))?;
                    let rs = guard.document().result_sheet(&SheetId::new(sid)).ok_or_else(|| format!("missing result {sid}"))?;
                    let text = curvebook_format::export_result_sheet_json(rs, false).map_err(|e| e.to_string())?;
                    let data_base64 = curvebook_platform::base64::encode(text.as_bytes());
                    return Ok(json!({ "data_base64": data_base64 }));
                }
                let doc = guard.document();
                let mut spec = curvebook_engine::services::ExportOptionsSpec::new(fmt);
                spec.sheet_id = params.get("sheet_id").and_then(Value::as_str).map(SheetId::new);
                spec.tab_id = params.get("tab_id").and_then(Value::as_str).map(str::to_owned);
                let explicit_tidy = params.get("tidy").and_then(Value::as_bool);
                spec.tidy = match explicit_tidy {
                    Some(v) => v,
                    None if matches!(
                        fmt,
                        curvebook_engine::services::DocumentExportFormat::Csv | curvebook_engine::services::DocumentExportFormat::Tsv
                    ) && spec.tab_id.is_none() =>
                    {
                        let target = curvebook_engine::services::resolve_csv_export_target(doc, spec.sheet_id.as_ref(), spec.tab_id.as_deref(), true)
                            .map_err(|e| e.to_string())?;
                        let is_data = match &target {
                            curvebook_engine::services::ExportTarget::Explicit(id)
                            | curvebook_engine::services::ExportTarget::AutoOrExplicit(Some(id)) => doc.data_sheet(id).is_some(),
                            curvebook_engine::services::ExportTarget::AutoOrExplicit(None) => {
                                doc.result_sheets.is_empty() && !doc.data_sheets.is_empty()
                            }
                        };
                        !is_data
                    }
                    None => spec.tab_id.is_none(),
                };
                let req = spec.into_artifact_request(doc, true).map_err(|e| e.to_string())?;
                let art = curvebook_engine::services::export_document_artifact(doc, &req, None, "doc.export").map_err(|e| e.to_string())?;
                Ok(json!({
                    "sheet_id": art.target_id,
                    "data_base64": curvebook_platform::base64::encode(&art.bytes),
                }))
            }
            "engine.execute" => {
                let cmd_id = params.get("command_id").and_then(Value::as_str).ok_or_else(|| String::from("missing command_id"))?;
                let cmd_params = params.get("params").cloned().unwrap_or_else(|| json!({}));
                let out = guard
                    .execute_with_caller(cmd_id, cmd_params, Caller::Control, &std::sync::atomic::AtomicBool::new(false))
                    .map_err(|e| e.message().to_owned())?;
                serde_json::to_value(out).map_err(|e| e.to_string())
            }
            other => Err(format!("unexpected live method {other}")),
        }
    })
}

fn assert_invalid_params(res: Result<curvebook_mcp::ToolCallResult, ToolCallError>, label: &str) -> TestResult {
    if matches!(res, Err(ToolCallError::InvalidParams(_))) {
        Ok(())
    } else {
        Err(format!("{label}: expected ToolCallError::InvalidParams, got {res:?}"))
    }
}

#[test]
fn mcp_catalog_and_gui_schemas_match_runtime() -> TestResult {
    let dir = TempDir::new("mcp-schema-runtime-parity")?;
    let (host, _) = RecordingGuiHost::new();
    let mut state = McpServerState::from_session(make_rich_project_session()?);
    state.set_gui_host(Some(Box::new(host)));

    let core = list_tools();
    let gui = list_gui_tools();
    let all_tools: Vec<_> = core.iter().chain(gui.iter()).collect();
    assert!(!core.is_empty() && gui.len() == 7, "expected core tools and 7 GUI tools");

    // 1. Every core & GUI tool declares `additionalProperties: false` and rejects unknown keys.
    for def in &all_tools {
        assert_eq!(
            def.input_schema.get("additionalProperties"),
            Some(&json!(false)),
            "tool `{}` schema must declare additionalProperties: false",
            def.name
        );
        let mut args = Map::new();
        args.insert(String::from(UNKNOWN_PROBE_KEY), json!(true));
        let err = call_tool(&mut state, &def.name, Value::Object(args));
        assert_invalid_params(err, &format!("unknown_key({})", def.name))?;
    }

    // 2. Documented catalog schema contracts stay aligned with runtime implementation.
    let find_tool = |name: &str| all_tools.iter().find(|t| t.name == name).copied().ok_or_else(|| format!("missing tool {name}"));

    let export_def = find_tool("export_file")?;
    let export_dpi_desc = export_def.input_schema.pointer("/properties/dpi/description").and_then(Value::as_str).unwrap_or("");
    assert!(export_dpi_desc.contains("default: 300"), "export_file dpi schema should document runtime default 300, got: {export_dpi_desc}");
    let export_tiff_desc = export_def.input_schema.pointer("/properties/tiff_compression/description").and_then(Value::as_str).unwrap_or("");
    assert!(
        export_tiff_desc.contains("default: 'deflate'"),
        "export_file tiff_compression schema should document runtime default 'deflate', got: {export_tiff_desc}"
    );
    let preview_def = find_tool("render_preview")?;
    let preview_dpi_desc = preview_def.input_schema.pointer("/properties/dpi/description").and_then(Value::as_str).unwrap_or("");
    assert!(preview_dpi_desc.contains("default: 144"), "render_preview dpi schema should remain at 144, got: {preview_dpi_desc}");
    let svg_prec_desc = export_def.input_schema.pointer("/properties/svg_precision/description").and_then(Value::as_str).unwrap_or("");
    assert!(svg_prec_desc.contains("default: 3"), "export_file svg_precision schema should document runtime default 3, got: {svg_prec_desc}");
    let pretty_desc = export_def.input_schema.pointer("/properties/pretty/description").and_then(Value::as_str).unwrap_or("");
    assert!(
        pretty_desc.contains("svg") && pretty_desc.contains("json"),
        "export_file pretty schema should document both svg and json, got: {pretty_desc}"
    );

    let enable_def = find_tool("enable_toolset")?;
    let group_enum: BTreeSet<&str> =
        enable_def.input_schema.pointer("/properties/group/enum").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let groups_enum: BTreeSet<&str> = enable_def
        .input_schema
        .pointer("/properties/groups/items/enum")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(group_enum, groups_enum, "enable_toolset `group` and `groups[]` enum sets must match");
    assert!(groups_enum.contains("all") && groups_enum.contains("gui"));

    let open_def = find_tool("open_file")?;
    let target_kind_enum: BTreeSet<&str> = open_def
        .input_schema
        .pointer("/properties/target_kind/enum")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for expected in
        ["xy", "column", "grouped", "contingency", "survival", "parts_of_whole", "partsofwhole", "multiple_variables", "multiplevariables", "nested"]
    {
        assert!(target_kind_enum.contains(expected), "open_file target_kind enum missing `{expected}`");
    }

    for gui_tool in ["ui_inspect", "ui_pointer_gesture"] {
        let def = find_tool(gui_tool)?;
        let mprops = def.input_schema.pointer("/properties/metrics/properties").ok_or("missing metrics properties")?;
        assert_eq!(mprops["logical_width"]["minimum"], json!(160.0), "{gui_tool} logical_width min");
        assert_eq!(mprops["logical_width"]["maximum"], json!(16384.0), "{gui_tool} logical_width max");
        assert_eq!(mprops["logical_height"]["minimum"], json!(120.0), "{gui_tool} logical_height min");
        assert_eq!(mprops["logical_height"]["maximum"], json!(16384.0), "{gui_tool} logical_height max");
        assert_eq!(mprops["scale_factor"]["minimum"], json!(0.5), "{gui_tool} scale_factor min");
        assert_eq!(mprops["scale_factor"]["maximum"], json!(8.0), "{gui_tool} scale_factor max");
    }

    // 3. Verify audited legacy runtime aliases remain functional (and keep the allowlist honest).
    let csv_path = dir.child("legacy.csv");
    fs::write(&csv_path, "X,Y\n1,2\n3,4\n").map_err(|e| e.to_string())?;
    let legacy_checks: Vec<(&str, &str, Result<curvebook_mcp::ToolCallResult, ToolCallError>)> = vec![
        (
            "export_file",
            "path",
            call_tool(&mut state, "export_file", json!({ "format": "svg", "sheet_id": "g1", "path": dir.child("legacy.svg").display().to_string() })),
        ),
        ("export_file", "experimental", call_tool(&mut state, "export_file", json!({ "format": DESC_PRISM.id, "experimental": true }))),
        (
            "save_file",
            "format:pzfx",
            call_tool(&mut state, "save_file", json!({ "format": "pzfx", "path": dir.child("legacy.pzfx").display().to_string() })),
        ),
        (
            "save_file",
            "format:.prism",
            call_tool(&mut state, "save_file", json!({ "format": DESC_PRISM.id, "path": dir.child("legacy.prism").display().to_string() })),
        ),
        ("list_commands", "detail:summary", call_tool(&mut state, "list_commands", json!({ "detail": "summary", "group": "project" }))),
        (
            "open_file",
            "subcolumn_mode:none",
            call_tool(&mut state, "open_file", json!({ "path": csv_path.display().to_string(), "subcolumn_mode": "none" })),
        ),
        ("ui_pointer_gesture", "action:tap", call_tool(&mut state, "ui_pointer_gesture", json!({ "action": "tap", "widget_id": "btn.ok" }))),
        (
            "ui_pointer_gesture",
            "action:scroll",
            call_tool(&mut state, "ui_pointer_gesture", json!({ "action": "scroll", "widget_id": "canvas", "delta_y": -20.0 })),
        ),
    ];
    let checked_keys: BTreeSet<(&str, &str)> = legacy_checks.iter().map(|(t, k, _)| (*t, *k)).collect();
    let allowlist_keys: BTreeSet<(&str, &str)> = LEGACY_RUNTIME_ALIASES.iter().copied().collect();
    assert_eq!(checked_keys, allowlist_keys, "LEGACY_RUNTIME_ALIASES allowlist must stay 1-to-1 with verified checks");
    for (tool, alias, res) in legacy_checks {
        let ok = res.map_err(|e| format!("legacy alias {tool} ({alias}) failed with protocol error: {e:?}"))?;
        assert!(!ok.is_error, "legacy alias {tool} ({alias}) returned tool error: {:?}", ok.structured_content);
    }

    Ok(())
}

#[test]
fn mcp_mode_specific_inapplicable_options_and_contradictions_refused() -> TestResult {
    let dir = TempDir::new("mcp-mode-refusals")?;
    let xlsx_path = dir.child("book.xlsx");
    write_minimal_xlsx(&xlsx_path)?;
    let xlsx_s = xlsx_path.display().to_string();

    let (host, _) = RecordingGuiHost::new();
    let mut state = McpServerState::from_session(make_rich_project_session()?);
    state.set_gui_host(Some(Box::new(host)));

    // 1. `inspect_project`: `include_cells` on root overview, `max_scalars` with sections excluding analyses/variables, and `tab_id` + `include_cells: false`.
    assert_invalid_params(call_tool(&mut state, "inspect_project", json!({ "include_cells": true })), "inspect_project root include_cells=true")?;
    assert_invalid_params(call_tool(&mut state, "inspect_project", json!({ "include_cells": false })), "inspect_project root include_cells=false")?;
    assert_invalid_params(
        call_tool(&mut state, "inspect_project", json!({ "sections": ["data"], "max_scalars": 5 })),
        "inspect_project max_scalars on sections=[data]",
    )?;
    assert_invalid_params(
        call_tool(&mut state, "inspect_project", json!({ "sections": ["graphs", "layouts"], "max_scalars": 5 })),
        "inspect_project max_scalars on sections=[graphs,layouts]",
    )?;
    call_ok_json(&mut state, "inspect_project", json!({ "sections": ["variables"], "max_scalars": 2 }))?;
    call_ok_json(&mut state, "inspect_project", json!({ "sections": ["analyses"], "max_scalars": 2 }))?;
    assert_invalid_params(
        call_tool(&mut state, "inspect_project", json!({ "sheet_id": "r1", "tab_id": "summary", "include_cells": false })),
        "inspect_project tab_id + include_cells=false",
    )?;

    // 2. `list_commands`: detail=full + include_schemas=false omits UI params_doc, and contradictory filters are refused.
    let full_no_schemas = call_ok_json(&mut state, "list_commands", json!({ "detail": "full", "include_schemas": false }))?;
    let cmds = full_no_schemas["commands"].as_array().ok_or("missing commands array")?;
    assert!(cmds.iter().any(|c| c["ui"] == json!(true)), "expected UI commands when include_ui omitted");
    assert!(
        cmds.iter().all(|c| c.get("input_schema").is_none() && c.get("params_doc").is_none()),
        "detail=full + include_schemas=false must omit both input_schema and params_doc"
    );
    for (label, args) in [
        ("ui_only+include_ui=false", json!({ "ui_only": true, "include_ui": false })),
        ("group+ui_only=true", json!({ "group": "stats", "ui_only": true })),
        ("group+include_ui=true", json!({ "group": "stats", "include_ui": true })),
        ("group+include_ui=false", json!({ "group": "stats", "include_ui": false })),
    ] {
        assert_invalid_params(call_tool(&mut state, "list_commands", args), &format!("list_commands {label}"))?;
    }

    // 3. `list_toolsets` & `enable_toolset`.
    assert_invalid_params(
        call_tool(&mut state, "list_toolsets", json!({ "include_tools": false, "detail": "full" })),
        "list_toolsets include_tools=false + detail=full",
    )?;
    call_ok_json(&mut state, "list_toolsets", json!({ "include_tools": false, "detail": "compact" }))?;
    assert_invalid_params(call_tool(&mut state, "enable_toolset", json!({ "group": "stats", "groups": [] })), "enable_toolset group + empty groups")?;
    call_ok_json(&mut state, "enable_toolset", json!({ "groups": ["all"] }))?;

    // 4. `ui_pointer_gesture`, `ui_switch_tab`, and `MetricsArgs` bounds.
    for (label, tool, args) in [
        ("widget_id+target_id", "ui_pointer_gesture", json!({ "action": "click", "widget_id": "a", "target_id": "b" })),
        ("widget_id+xy", "ui_pointer_gesture", json!({ "action": "click", "widget_id": "a", "x": 10.0, "y": 20.0 })),
        ("click+to_widget_id", "ui_pointer_gesture", json!({ "action": "click", "widget_id": "a", "to_widget_id": "b" })),
        ("hover+to_xy", "ui_pointer_gesture", json!({ "action": "hover", "widget_id": "a", "to_x": 10.0, "to_y": 20.0 })),
        (
            "drag+to_widget+to_xy",
            "ui_pointer_gesture",
            json!({ "action": "drag", "widget_id": "a", "to_widget_id": "b", "to_x": 10.0, "to_y": 20.0 }),
        ),
        ("click+delta_y", "ui_pointer_gesture", json!({ "action": "click", "widget_id": "a", "delta_y": -10.0 })),
        ("click+hover_fraction_x", "ui_pointer_gesture", json!({ "action": "click", "widget_id": "a", "hover_fraction_x": 0.5 })),
        ("wheel+hover_n", "ui_pointer_gesture", json!({ "action": "wheel", "widget_id": "a", "delta_y": 10.0, "hover_n": 12.0 })),
        ("metrics_width_too_small", "ui_inspect", json!({ "metrics": { "logical_width": 100.0, "logical_height": 800.0 } })),
        ("metrics_width_too_large", "ui_inspect", json!({ "metrics": { "logical_width": 20000.0, "logical_height": 800.0 } })),
        ("metrics_height_too_small", "ui_pointer_gesture", json!({ "action": "click", "x": 10.0, "y": 10.0, "metrics": { "logical_height": 80.0 } })),
        ("metrics_scale_too_small", "ui_inspect", json!({ "metrics": { "scale_factor": 0.25 } })),
        ("metrics_scale_too_large", "ui_inspect", json!({ "metrics": { "scale_factor": 9.0 } })),
        ("switch_tab_both", "ui_switch_tab", json!({ "tab": "data", "tab_id": "results" })),
        ("switch_tab_sheet_and_tab", "ui_switch_tab", json!({ "sheet_id": "r1", "tab": "summary" })),
        ("switch_tab_sheet_and_tab_id", "ui_switch_tab", json!({ "sheet_id": "r1", "tab_id": "summary" })),
        ("switch_tab_sheet_and_widget", "ui_switch_tab", json!({ "sheet_id": "r1", "widget_id": "dialog_tabs" })),
        ("switch_tab_tab_and_widget", "ui_switch_tab", json!({ "tab": "summary", "widget_id": "dialog_tabs" })),
        ("switch_tab_tab_id_and_widget", "ui_switch_tab", json!({ "tab_id": "summary", "widget_id": "dialog_tabs" })),
        ("invoke_menu_path_and_cmd", "ui_invoke_menu", json!({ "path": "File > Save", "command_id": "file.save" })),
    ] {
        assert_invalid_params(call_tool(&mut state, tool, args), &format!("{tool} {label}"))?;
    }

    // 5. `open_file` contradictory `has_header` + `header_rows` on `.xlsx`.
    assert_invalid_params(
        call_tool(&mut state, "open_file", json!({ "path": xlsx_s, "has_header": false, "header_rows": 2 })),
        "open_file xlsx has_header=false header_rows=2",
    )?;
    assert_invalid_params(
        call_tool(&mut state, "open_file", json!({ "path": xlsx_s, "has_header": true, "header_rows": 0 })),
        "open_file xlsx has_header=true header_rows=0",
    )?;

    // 6. `export_file` refuses explicit `false` on inapplicable `transparent_bg`, `grayscale`, `svg_outline_text`, `pdf_outline_text`, and `all_graphs`.
    for (label, args) in [
        ("pdf+transparent_bg=false", json!({ "format": "pdf", "sheet_id": "g1", "transparent_bg": false })),
        ("jpg+transparent_bg=false", json!({ "format": "jpg", "sheet_id": "g1", "transparent_bg": false })),
        ("emf+transparent_bg=false", json!({ "format": "emf", "sheet_id": "g1", "transparent_bg": false })),
        ("csv+transparent_bg=false", json!({ "format": "csv", "sheet_id": "d1", "transparent_bg": false })),
        ("pzfx+transparent_bg=false", json!({ "format": "pzfx", "transparent_bg": false })),
        ("svg+grayscale=false", json!({ "format": "svg", "sheet_id": "g1", "grayscale": false })),
        ("png+svg_outline_text=false", json!({ "format": "png", "sheet_id": "g1", "svg_outline_text": false })),
        ("svg+pdf_outline_text=false", json!({ "format": "svg", "sheet_id": "g1", "pdf_outline_text": false })),
        ("png+all_graphs=false", json!({ "format": "png", "sheet_id": "g1", "all_graphs": false })),
        ("pzfx+grayscale=false", json!({ "format": "pzfx", "grayscale": false })),
        ("pzfx+all_graphs=false", json!({ "format": "pzfx", "all_graphs": false })),
    ] {
        assert_invalid_params(call_tool(&mut state, "export_file", args), &format!("export_file {label}"))?;
    }
    for fmt in ["png", "svg", "tiff"] {
        call_ok_json(&mut state, "export_file", json!({ "format": fmt, "sheet_id": "g1", "transparent_bg": false }))?;
    }

    // 7. MCP Resources refuse `dpi` on `graph://?format=svg` and `detail` on non-analysis `sheet://`.
    let doc = state.session().document();
    for bad_uri in [
        "graph://g1?format=svg&dpi=300",
        "sheet://d1?detail=summary",
        "sheet://info1?detail=full",
        "sheet://g1?detail=summary",
        "sheet://l1?detail=summary",
    ] {
        let res = read_resource(doc, bad_uri);
        assert!(matches!(res, Err(ResourceError::InvalidUri(_))), "expected InvalidUri for `{bad_uri}`, got {res:?}");
    }
    assert!(read_resource(doc, "sheet://r1?detail=summary").is_ok(), "sheet://r1?detail=summary should remain valid");
    assert!(read_resource(doc, "graph://g1?format=png&dpi=144").is_ok(), "graph://g1?format=png&dpi=144 should remain valid");

    // 8. Non-contradictory `open_file` xlsx `header_rows: 0` succeeds.
    call_ok_json(&mut state, "open_file", json!({ "path": xlsx_path.display().to_string(), "header_rows": 0 }))?;
    Ok(())
}

#[test]
fn mcp_inspect_project_headless_vs_live_attach_max_scalars_parity() -> TestResult {
    let session_headless = make_rich_project_session()?;
    let total_scalars = session_headless.document().result_sheet(&SheetId::new("r1")).ok_or("missing r1")?.scalars.len();
    assert!(total_scalars > 2, "expected descriptive stats to produce > 2 scalars, got {total_scalars}");

    let mut headless = McpServerState::from_session(session_headless.clone());
    let mut live = make_live_session_state(session_headless);

    let args = json!({ "sections": ["analyses", "variables"], "max_scalars": 2 });
    let h_out = call_ok_json(&mut headless, "inspect_project", args.clone())?;
    let l_out = call_ok_json(&mut live, "inspect_project", args)?;

    let h_vars = &h_out["variables"];
    let l_vars = &l_out["variables"];
    assert_eq!(h_vars["result_scalars"].as_array().map(Vec::len), Some(2));
    assert_eq!(l_vars["result_scalars"].as_array().map(Vec::len), Some(2), "live-attach variables.result_scalars must honor max_scalars");
    assert_eq!(h_vars["result_scalars_truncated"], json!(true));
    assert_eq!(l_vars["result_scalars_truncated"], json!(true));
    assert_eq!(h_vars["result_scalars_count"], json!(total_scalars));
    assert_eq!(l_vars["result_scalars_count"], json!(total_scalars));
    assert_eq!(h_vars["result_scalars"], l_vars["result_scalars"], "headless and live-attach truncated result_scalars must match");

    // Live-attach also refuses `tab_id` + `include_cells: false` and root-overview `include_cells`.
    assert_invalid_params(
        call_tool(&mut live, "inspect_project", json!({ "sheet_id": "r1", "tab_id": "summary", "include_cells": false })),
        "live inspect_project tab_id + include_cells=false",
    )?;
    assert_invalid_params(call_tool(&mut live, "inspect_project", json!({ "include_cells": true })), "live inspect_project root include_cells=true")?;
    assert_invalid_params(
        call_tool(&mut live, "inspect_project", json!({ "include_cells": false })),
        "live inspect_project root include_cells=false",
    )?;

    Ok(())
}

#[test]
fn mcp_export_file_csv_tsv_omitted_sheet_and_tidy_match_headless_and_live_attach() -> TestResult {
    for (case_label, active_sheet_id, include_result, expected_sheet, expect_tidy_header) in [
        ("active_result_sheet", Some("r1"), true, "r1", true),
        ("active_graph_prefers_result", Some("g1"), true, "r1", true),
        ("active_data_sheet", Some("d1"), true, "d1", false),
        ("data_only_project", None, false, "d1", false),
    ] {
        let mut session = if include_result {
            make_rich_project_session()?
        } else {
            let mut doc = ProjectDocument::new("Data Only").map_err(|e| e.to_string())?;
            let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).map_err(|e| e.to_string())?;
            col.data_sets[0].title = String::from("Control");
            col.data_sets[1].title = String::from("Treated");
            for r in 0..3 {
                col.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(1.0 + r as f64);
                col.data_sets[1].cells[r][0] = curvebook_doc::Cell::number(4.0 + r as f64);
            }
            doc.add_data_sheet(DataSheet::new("d1", "Assay", TableArchetype::Column(col)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            Session::from_document(doc)
        };
        if let Some(active) = active_sheet_id {
            session.execute("sheet.select", json!({ "sheet_id": active })).map_err(|e| e.to_string())?;
        }

        let mut headless = McpServerState::from_session(session.clone());
        let mut live = make_live_session_state(session);

        for fmt in ["csv", "tsv"] {
            let h_res =
                call_tool(&mut headless, "export_file", json!({ "format": fmt })).map_err(|e| format!("{case_label}/{fmt} headless err: {e:?}"))?;
            let l_res = call_tool(&mut live, "export_file", json!({ "format": fmt })).map_err(|e| format!("{case_label}/{fmt} live err: {e:?}"))?;
            assert!(!h_res.is_error, "{case_label}/{fmt} headless error: {:?}", h_res.structured_content);
            assert!(!l_res.is_error, "{case_label}/{fmt} live error: {:?}", l_res.structured_content);

            let h_sc = h_res.structured_content.as_ref().ok_or("missing headless structured_content")?;
            let l_sc = l_res.structured_content.as_ref().ok_or("missing live structured_content")?;
            assert_eq!(h_sc["sheet_id"], json!(expected_sheet), "{case_label}/{fmt} headless sheet_id");
            assert_eq!(l_sc["sheet_id"], json!(expected_sheet), "{case_label}/{fmt} live sheet_id");
            assert_eq!(h_res.content, l_res.content, "{case_label}/{fmt}: headless and live-attach CSV/TSV content must match bit-for-bit");

            let text = match h_res.content.first() {
                Some(curvebook_mcp::ContentBlock::Text { text }) => text.as_str(),
                other => return Err(format!("{case_label}/{fmt}: expected text block, got {other:?}")),
            };
            let first_line = text.lines().next().unwrap_or("");
            if expect_tidy_header {
                assert!(
                    first_line.contains("tab_id") || first_line.contains("row"),
                    "{case_label}/{fmt}: expected tidy ResultSheet CSV header, got `{first_line}`"
                );
            } else {
                assert!(
                    first_line.contains("Control") && first_line.contains("Treated"),
                    "{case_label}/{fmt}: expected wide DataSheet CSV header, got `{first_line}`"
                );
            }
        }
    }
    Ok(())
}

fn read_tiff_compression_tag(bytes: &[u8]) -> Result<u16, String> {
    if bytes.len() < 8 {
        return Err(String::from("TIFF payload shorter than 8-byte header"));
    }
    let little = match &bytes[0..4] {
        b"II*\0" => true,
        b"MM\0*" => false,
        other => return Err(format!("invalid TIFF header magic: {other:?}")),
    };
    let read_u16 = |off: usize| -> Result<u16, String> {
        let slice: [u8; 2] =
            bytes.get(off..off + 2).ok_or_else(|| format!("TIFF u16 out of bounds at {off}"))?.try_into().map_err(|e| format!("{e}"))?;
        Ok(if little { u16::from_le_bytes(slice) } else { u16::from_be_bytes(slice) })
    };
    let read_u32 = |off: usize| -> Result<u32, String> {
        let slice: [u8; 4] =
            bytes.get(off..off + 4).ok_or_else(|| format!("TIFF u32 out of bounds at {off}"))?.try_into().map_err(|e| format!("{e}"))?;
        Ok(if little { u32::from_le_bytes(slice) } else { u32::from_be_bytes(slice) })
    };
    let ifd_off = usize::try_from(read_u32(4)?).map_err(|e| format!("{e}"))?;
    let entry_count = usize::from(read_u16(ifd_off)?);
    for idx in 0..entry_count {
        let entry_off = ifd_off + 2 + idx * 12;
        if read_u16(entry_off)? == 259 {
            return read_u16(entry_off + 8);
        }
    }
    Err(String::from("TIFF IFD missing Compression tag (259)"))
}

#[test]
fn mcp_export_file_defaults_match_engine_300_dpi_deflate_and_strict_limits() -> TestResult {
    let mut state = McpServerState::from_session(make_rich_project_session()?);

    // 1. `render_preview` keeps 144 DPI preview default.
    let preview = call_ok_json(&mut state, "render_preview", json!({ "sheet_id": "g1" }))?;
    assert_eq!(preview["dpi"], json!(144), "render_preview must keep 144 DPI default");

    // 2. `export_file` PNG defaults to 300 DPI matching Engine `DEFAULT_EXPORT_DPI`.
    let png = call_ok_json(&mut state, "export_file", json!({ "format": "png", "sheet_id": "g1" }))?;
    assert_eq!(png["dpi"], json!(300), "export_file PNG must default to 300 DPI");
    let preview_w = preview["width_px"].as_u64().ok_or("preview width_px")?;
    let png_w = png["width_px"].as_u64().ok_or("png width_px")?;
    assert!(png_w > preview_w, "300 DPI PNG ({png_w}px) must exceed 144 DPI preview ({preview_w}px)");

    // 3. `export_file` TIFF defaults to 300 DPI and Deflate compression (TIFF tag 259 == 8).
    let tiff = call_ok_json(&mut state, "export_file", json!({ "format": "tiff", "sheet_id": "g1" }))?;
    assert_eq!(tiff["dpi"], json!(300), "export_file TIFF must default to 300 DPI");
    let tiff_b64 = tiff["data"].as_str().ok_or("missing inline tiff base64 data")?;
    let tiff_bytes = curvebook_platform::base64::decode(tiff_b64).map_err(|e| format!("decode tiff: {e}"))?;
    let compression_tag = read_tiff_compression_tag(&tiff_bytes)?;
    assert_eq!(compression_tag, 8, "default TIFF compression must be Deflate (tag 259 == 8), got {compression_tag}");

    // 4. `export_file` enforces `StrictLimits` (refuses extreme DPI past MAX_RASTER_DIM_PX / MAX_RASTER_PIXELS on the US Letter layout `l1` instead of silently capping).
    let oversized = call_tool(&mut state, "export_file", json!({ "format": "png", "sheet_id": "l1", "dpi": 2400 }))
        .map_err(|e| format!("unexpected protocol err: {e:?}"))?;
    assert!(oversized.is_error, "export_file PNG at 2400 DPI on layout l1 exceeding raster budget must fail under StrictLimits");
    assert_eq!(oversized.structured_content.as_ref().and_then(|v| v.get("code")), Some(&json!("resource_limit")));

    // 5. Live-attach `doc.export` forwards 300 DPI and `deflate` TIFF compression by default.
    let forwarded: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::named("test.export_defaults.live", Vec::new()));
    let forwarded_clone = Arc::clone(&forwarded);
    let tiny_png = curvebook_platform::base64::encode(b"\x89PNG\r\n\x1a\n");
    let mut live = McpServerState::with_control_port(49412)?.with_control_handler(move |method, params| {
        assert_eq!(method, "doc.export");
        if let Ok(mut guard) = forwarded_clone.lock_or_recover() {
            guard.push(params.clone());
        }
        Ok(json!({ "sheet_id": "g1", "width_px": 1500, "height_px": 1000, "dpi": 300, "data_base64": tiny_png }))
    });
    call_ok_json(&mut live, "export_file", json!({ "format": "png", "sheet_id": "g1" }))?;
    call_ok_json(&mut live, "export_file", json!({ "format": "tiff", "sheet_id": "g1" }))?;
    let recorded = forwarded.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0]["dpi"], json!(300), "live PNG export must forward dpi=300");
    assert_eq!(recorded[1]["dpi"], json!(300), "live TIFF export must forward dpi=300");
    assert_eq!(recorded[1]["tiff_compression"], json!("deflate"), "live TIFF export must forward tiff_compression=deflate");

    Ok(())
}

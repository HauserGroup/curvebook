//! MCP tool invocation dispatch, `doc_inspect`, `command_run`, and `command_batch`.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{CiBound, ErrorCode, ProjectDocument, ResultCell, ResultScalarEntry, ResultTab, SheetId, SheetSection};
use curvebook_engine::cmd::{Caller, registry};
use curvebook_engine::services::{
    BatchCommandStep, MAX_BATCH_OUTCOME_BYTES, inspect_project_summary, inspect_sheet_detail, serialized_json_len_bounded,
};
use curvebook_engine::{CommandOutcome, EngineError, Session};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::catalog::handle_command_list;
use super::gui_tools::{execute_live_command_batch, execute_remote_command, is_ui_catalog_command, ui_command_requires_attach_error};
use super::{
    MAX_BATCH_COMMANDS, MAX_TOOL_RESULT_WIRE_BYTES, McpServerState, ToolCallError, ToolCallResult, build_progress_notification, deserialize_args,
    trim_opt_non_empty, trim_required_non_empty, validate_command_params_value,
};
use crate::errors::{self, StructuredErrorPayload};
use crate::formats;
use crate::gui_tools as crate_gui_tools;
use crate::resources::{ExportedResultSheet, ResultSheetView, slice_preview_vec, slice_result_tabs_preview_with_opts};
use crate::toolsets;

/// Dispatch an MCP `tools/call` invocation onto `state`, isolating every handler inside `run_guarded`.
pub fn call_tool(state: &mut McpServerState, name: &str, arguments: Value) -> Result<ToolCallResult, ToolCallError> {
    run_guarded_tool(name, || dispatch_tool_inner(state, name, arguments))
}

/// Dispatch an MCP `tools/call` invocation with an explicit cooperative cancellation token.
pub fn call_tool_with_cancel(
    state: &mut McpServerState,
    name: &str,
    arguments: Value,
    cancel: Arc<AtomicBool>,
) -> Result<ToolCallResult, ToolCallError> {
    let prev = state.set_active_cancel_token(Some(cancel));
    let res = run_guarded_tool(name, || dispatch_tool_inner(state, name, arguments));
    let _ = state.set_active_cancel_token(prev);
    res
}

pub(crate) fn run_guarded_tool<F>(op: &str, f: F) -> Result<ToolCallResult, ToolCallError>
where
    F: FnOnce() -> Result<ToolCallResult, ToolCallError>,
{
    match curvebook_engine::guard::run_guarded(op, || Ok(f())) {
        Ok(inner_res) => inner_res,
        Err(engine_err) => Ok(errors::result_from_engine_error(&engine_err)),
    }
}

fn dispatch_tool_inner(state: &mut McpServerState, name: &str, arguments: Value) -> Result<ToolCallResult, ToolCallError> {
    let args = arguments.as_object().ok_or_else(|| ToolCallError::InvalidParams(String::from("tool arguments must be an object")))?;

    if crate_gui_tools::is_gui_tool_name(name) {
        if state.is_gui_toolset_enabled() || state.has_gui_host() {
            return crate_gui_tools::dispatch_gui_tool(state, name, args);
        }
        return Err(ToolCallError::UnknownTool(name.to_owned()));
    }

    match name {
        "doc_inspect" => handle_doc_inspect(state, args),
        "open_file" => formats::handle_open_file(state, args),
        "save_file" => formats::handle_save_file(state, args),
        "command_list" => handle_command_list(state, args),
        "command_run" => handle_command_run(state, args),
        "command_batch" => handle_command_batch(state, args),
        "render_preview" => formats::handle_render_preview(state, args),
        "export" => formats::handle_export(state, args),
        "list_toolsets" => toolsets::handle_list_toolsets(state, args),
        "enable_toolset" => toolsets::handle_enable_toolset(state, args),
        _ => {
            if let Some(spec) = toolsets::find_command_spec_by_tool_name(name)
                && state.is_toolset_enabled(spec.group)
            {
                return handle_direct_command_tool(state, spec.id, Value::Object(args.clone()));
            }
            Err(ToolCallError::UnknownTool(name.to_owned()))
        }
    }
}

fn encode_bounded_command_result(command_id: &str, val: Value) -> Result<ToolCallResult, ToolCallError> {
    if let Some(res) = ToolCallResult::ok_json_bounded(val, MAX_MCP_BATCH_RESULT_BYTES, MAX_TOOL_RESULT_WIRE_BYTES)? {
        return Ok(res);
    }
    let err = EngineError::with_code(
        ErrorCode::ResourceLimit,
        format!(
            "command `{command_id}` response exceeds maximum MCP inline budget ({MAX_MCP_BATCH_RESULT_BYTES} bytes raw / {MAX_TOOL_RESULT_WIRE_BYTES} bytes wire)"
        ),
    )
    .with_remediation(
        "Write large artifacts to a guarded `path` with `return_bytes: false`, or narrow queries using `tab_id`, `max_rows`, or `include_curves: false`.",
    )
    .with_details(json!({
        "command_id": command_id,
        "max_inline_result_bytes": MAX_MCP_BATCH_RESULT_BYTES,
        "max_wire_bytes": MAX_TOOL_RESULT_WIRE_BYTES,
    }));
    Ok(errors::result_from_engine_error(&err))
}

fn handle_direct_command_tool(state: &mut McpServerState, command_id: &str, params: Value) -> Result<ToolCallResult, ToolCallError> {
    match execute_single_command(state, command_id, params) {
        Ok(val) => encode_bounded_command_result(command_id, val),
        Err(err) => Ok(errors::result_from_engine_error(&err)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InspectDetail {
    Compact,
    Standard,
    Full,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DocInspectArgs {
    #[serde(default)]
    sheet_id: Option<String>,
    #[serde(default)]
    include_cells: Option<bool>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    sections: Option<Vec<String>>,
    #[serde(default)]
    tab_id: Option<String>,
    #[serde(default)]
    max_rows: Option<u32>,
    #[serde(default)]
    max_scalars: Option<u32>,
}

fn parse_inspect_detail(raw: Option<String>) -> Result<InspectDetail, ToolCallError> {
    match trim_opt_non_empty(raw, "detail")? {
        None => Ok(InspectDetail::Standard),
        Some(val) => match val.to_ascii_lowercase().as_str() {
            "compact" => Ok(InspectDetail::Compact),
            "standard" => Ok(InspectDetail::Standard),
            "full" => Ok(InspectDetail::Full),
            _ => Err(ToolCallError::InvalidParams(format!("unsupported doc_inspect `detail` '{val}'; expected 'compact', 'standard', or 'full'"))),
        },
    }
}

fn parse_inspect_sections(raw: Option<Vec<String>>) -> Result<Option<BTreeSet<String>>, ToolCallError> {
    const VALID_SECTIONS: [&str; 7] = ["data", "info", "analyses", "graphs", "layouts", "variables", "hooks"];
    let Some(items) = raw else {
        return Ok(None);
    };
    let mut set = BTreeSet::new();
    for item in items {
        let norm = item.trim().to_ascii_lowercase();
        if !VALID_SECTIONS.contains(&norm.as_str()) {
            return Err(ToolCallError::InvalidParams(format!(
                "unsupported doc_inspect section '{item}'; expected one of: data, info, analyses, graphs, layouts, variables, hooks"
            )));
        }
        set.insert(norm);
    }
    Ok(Some(set))
}

fn parse_bounded_limit(raw: Option<u32>, key: &str, max: usize, default: usize) -> Result<usize, ToolCallError> {
    let Some(v) = raw else {
        return Ok(default);
    };
    let n = v as usize;
    if n == 0 || n > max {
        return Err(ToolCallError::InvalidParams(format!("`{key}` must be in 1..={max}, got {v}")));
    }
    Ok(n)
}

fn validate_doc_inspect_target_params(
    section: Option<&str>,
    sections_present: bool,
    include_cells: bool,
    detail: InspectDetail,
    tab_id_present: bool,
    max_rows_present: bool,
    max_scalars_present: bool,
) -> Result<(), ToolCallError> {
    let Some(sec) = section else {
        if tab_id_present {
            return Err(ToolCallError::InvalidParams(String::from("`tab_id` applies only when inspecting a single ResultSheet (`sheet_id`)")));
        }
        if max_rows_present {
            return Err(ToolCallError::InvalidParams(String::from(
                "`max_rows` applies only when inspecting a single DataSheet or ResultSheet (`sheet_id`)",
            )));
        }
        return Ok(());
    };
    if sections_present {
        return Err(ToolCallError::InvalidParams(String::from("`sections` applies only to project overview inspection (omit `sheet_id`)")));
    }
    if sec != "analyses" && tab_id_present {
        return Err(ToolCallError::InvalidParams(format!("`tab_id` applies only to ResultSheet (`analyses`) targets, not `{sec}` sheets")));
    }
    if sec != "analyses" && max_scalars_present {
        return Err(ToolCallError::InvalidParams(format!(
            "`max_scalars` applies only to project overview or ResultSheet (`analyses`) targets, not `{sec}` sheets"
        )));
    }
    if !matches!(sec, "data" | "analyses") && max_rows_present {
        return Err(ToolCallError::InvalidParams(format!("`max_rows` applies only to `data` and `analyses` sheets, not `{sec}` sheets")));
    }
    let fetch_cells = include_cells || detail == InspectDetail::Full;
    if sec == "data" && max_rows_present && !fetch_cells {
        return Err(ToolCallError::InvalidParams(String::from("`max_rows` on a `data` sheet requires `include_cells: true` or `detail: \"full\"`")));
    }
    if sec == "analyses" && max_rows_present && !(fetch_cells || tab_id_present) {
        return Err(ToolCallError::InvalidParams(String::from(
            "`max_rows` on an `analyses` sheet requires `include_cells: true`, `detail: \"full\"`, or `tab_id`",
        )));
    }
    Ok(())
}

fn handle_doc_inspect(state: &mut McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    if state.current_cancel_token().load(Ordering::Acquire) {
        return Ok(errors::result_from_code(ErrorCode::Cancelled, "doc_inspect cancelled before execution"));
    }
    let parsed: DocInspectArgs = deserialize_args("doc_inspect", args)?;
    let max_rows_present = parsed.max_rows.is_some();
    let max_scalars_present = parsed.max_scalars.is_some();
    let sheet_id = trim_opt_non_empty(parsed.sheet_id, "sheet_id")?;
    let include_cells = parsed.include_cells.unwrap_or(false);
    let detail = parse_inspect_detail(parsed.detail)?;
    let sections = parse_inspect_sections(parsed.sections)?;
    let tab_id = trim_opt_non_empty(parsed.tab_id, "tab_id")?;
    let max_rows = parse_bounded_limit(parsed.max_rows, "max_rows", crate::resources::MAX_CSV_PREVIEW_ROWS, crate::resources::MAX_CSV_PREVIEW_ROWS)?;
    let max_scalars = parse_bounded_limit(
        parsed.max_scalars,
        "max_scalars",
        crate::resources::MAX_RESULT_PREVIEW_SCALARS,
        crate::resources::MAX_RESULT_PREVIEW_SCALARS,
    )?;

    if sheet_id.is_none() {
        validate_doc_inspect_target_params(None, sections.is_some(), include_cells, detail, tab_id.is_some(), max_rows_present, max_scalars_present)?;
    }

    if let Some(port) = state.control_port() {
        if sheet_id.is_none() {
            let snapshot = match state.send_live_control("state.snapshot", json!({})) {
                Ok(v) => v,
                Err(payload) => return Ok(errors::result_from_payload(&payload)),
            };
            let doc_summary = match state.send_live_control("doc.inspect", json!({})) {
                Ok(v) => v,
                Err(_) => json!({}),
            };
            state.seed_live_inventory_hash(&doc_summary);
            let mut out = build_live_overview_summary(state, doc_summary, &snapshot, detail, sections.as_ref(), max_scalars);
            if let Some(obj) = out.as_object_mut() {
                obj.insert(String::from("mode"), Value::String(String::from("live_attach")));
                obj.insert(String::from("control_port"), json!(port));
                obj.insert(String::from("snapshot"), snapshot);
            }
            return ToolCallResult::ok_json(&out);
        }
        let target_id = sheet_id.unwrap_or_default();
        let fetch_cells = include_cells || detail == InspectDetail::Full || tab_id.is_some();
        let params = json!({
            "sheet_id": target_id,
            "include_cells": fetch_cells,
        });
        return match state.send_live_control("doc.inspect", params) {
            Ok(mut remote) => {
                let sec_lower = remote.get("section").and_then(Value::as_str).map(str::to_ascii_lowercase).unwrap_or_default();
                let norm_sec = if sec_lower == "results" { "analyses" } else { sec_lower.as_str() };
                if !norm_sec.is_empty() {
                    validate_doc_inspect_target_params(
                        Some(norm_sec),
                        sections.is_some(),
                        include_cells,
                        detail,
                        tab_id.is_some(),
                        max_rows_present,
                        max_scalars_present,
                    )?;
                }
                if norm_sec == "analyses"
                    && let Ok(exported) = state.send_live_control("doc.export", json!({ "format": "json", "sheet_id": target_id, "pretty": false }))
                    && let Some(b64) = exported.get("data_base64").and_then(Value::as_str)
                    && let Ok(bytes) = super::decode_base64(b64)
                    && let Ok(parsed_rs) = serde_json::from_slice::<ExportedResultSheet>(&bytes)
                {
                    let deps: Vec<SheetId> = remote
                        .get("upstream_dependencies")
                        .and_then(Value::as_array)
                        .map(|arr| arr.iter().filter_map(Value::as_str).map(SheetId::new).collect())
                        .unwrap_or_default();
                    let view = ResultSheetView::from_exported(&parsed_rs);
                    let mut val = match format_result_sheet_inspect(&view, &deps, fetch_cells, detail, tab_id.as_deref(), max_rows, max_scalars) {
                        Ok(v) => v,
                        Err(err_payload) => return Ok(errors::result_from_payload(&err_payload)),
                    };
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert(String::from("mode"), Value::String(String::from("live_attach")));
                        obj.insert(String::from("control_port"), json!(port));
                    }
                    return ToolCallResult::ok_json(&val);
                }

                if let Err(err_payload) = apply_live_sheet_inspect_filters(&mut remote, fetch_cells, detail, tab_id.as_deref(), max_rows, max_scalars)
                {
                    return Ok(errors::result_from_payload(&err_payload));
                }
                if let Some(obj) = remote.as_object_mut() {
                    if !norm_sec.is_empty() {
                        finalize_non_analysis_sheet_inspect(obj, norm_sec, fetch_cells, detail == InspectDetail::Full, max_rows);
                    }
                    obj.insert(String::from("mode"), Value::String(String::from("live_attach")));
                    obj.insert(String::from("control_port"), json!(port));
                }
                ToolCallResult::ok_json(&remote)
            }
            Err(payload) => Ok(errors::result_from_payload(&payload)),
        };
    }

    let doc = state.session().document();
    if let Some(target_id) = sheet_id {
        let target = SheetId::new(target_id);
        let Some(section) = doc.sheet_section(&target) else {
            return Ok(errors::result_from_code(
                ErrorCode::NotFound,
                format!("sheet '{}' not found; call `doc_inspect` with no `sheet_id` to list valid sheet IDs", target.as_str()),
            ));
        };
        let sec_name = match section {
            SheetSection::Data => "data",
            SheetSection::Info => "info",
            SheetSection::Analyses => "analyses",
            SheetSection::Graphs => "graphs",
            SheetSection::Layouts => "layouts",
        };
        validate_doc_inspect_target_params(
            Some(sec_name),
            sections.is_some(),
            include_cells,
            detail,
            tab_id.is_some(),
            max_rows_present,
            max_scalars_present,
        )?;
        return inspect_single_sheet(doc, &target, include_cells, detail, tab_id.as_deref(), max_rows, max_scalars);
    }

    let summary = build_document_summary(state.session(), detail, sections.as_ref(), max_scalars);
    ToolCallResult::ok_json(&summary)
}

fn normalize_live_data_sheets(src: Option<&Map<String, Value>>, full_detail: bool) -> Value {
    let list: Vec<Value> = src
        .and_then(|m| m.get("data_sheets"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|ds| {
                    let mut m = Map::new();
                    if let Some(obj) = ds.as_object() {
                        m.insert(String::from("id"), obj.get("id").cloned().unwrap_or(Value::Null));
                        for key in ["title", "kind", "rows"] {
                            if let Some(v) = obj.get(key) {
                                m.insert(String::from(key), v.clone());
                            }
                        }
                        if let Some(v) = obj.get("columns").or_else(|| obj.get("cols")) {
                            m.insert(String::from("columns"), v.clone());
                        }
                        let frozen = obj.get("frozen").and_then(Value::as_bool).unwrap_or(false);
                        if full_detail || frozen {
                            m.insert(String::from("frozen"), Value::Bool(frozen));
                        }
                        let info_id = obj.get("info_sheet_id").cloned().unwrap_or(Value::Null);
                        if full_detail || !info_id.is_null() {
                            m.insert(String::from("info_sheet_id"), info_id);
                        }
                        let lr_count = obj.get("linked_regions_count").or_else(|| obj.get("linked_regions")).and_then(Value::as_u64).unwrap_or(0);
                        if full_detail || lr_count > 0 {
                            m.insert(String::from("linked_regions_count"), json!(lr_count));
                        }
                        let deps = obj.get("upstream_dependencies").cloned().unwrap_or_else(|| json!([]));
                        if full_detail || deps.as_array().is_some_and(|a| !a.is_empty()) {
                            m.insert(String::from("upstream_dependencies"), deps);
                        }
                    }
                    Value::Object(m)
                })
                .collect()
        })
        .unwrap_or_default();
    Value::Array(list)
}

fn normalize_live_info_sheets(src: Option<&Map<String, Value>>, full_detail: bool) -> Value {
    let list: Vec<Value> = src
        .and_then(|m| m.get("info_sheets"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|info| {
                    let mut m = Map::new();
                    if let Some(obj) = info.as_object() {
                        m.insert(String::from("id"), obj.get("id").cloned().unwrap_or(Value::Null));
                        if let Some(v) = obj.get("title") {
                            m.insert(String::from("title"), v.clone());
                        }
                        let linked = obj.get("linked_data_sheets").cloned().unwrap_or_else(|| json!([]));
                        if full_detail || linked.as_array().is_some_and(|a| !a.is_empty()) {
                            m.insert(String::from("linked_data_sheets"), linked);
                        }
                        let const_count = obj.get("constants").and_then(Value::as_u64).unwrap_or(0);
                        m.insert(String::from("constants"), json!(const_count));
                        let notes_len = obj.get("notes_markdown_len").and_then(Value::as_u64).unwrap_or(0);
                        if full_detail || notes_len > 0 {
                            m.insert(String::from("notes_markdown_len"), json!(notes_len));
                        }
                    }
                    Value::Object(m)
                })
                .collect()
        })
        .unwrap_or_default();
    Value::Array(list)
}

fn normalize_live_graphs(src: Option<&Map<String, Value>>, full_detail: bool) -> Value {
    let list: Vec<Value> = src
        .and_then(|m| m.get("graph_sheets"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|gs| {
                    let mut m = Map::new();
                    if let Some(obj) = gs.as_object() {
                        m.insert(String::from("id"), obj.get("id").cloned().unwrap_or(Value::Null));
                        if let Some(v) = obj.get("title") {
                            m.insert(String::from("title"), v.clone());
                        }
                        if let Some(v) = obj.get("spec_kind").or_else(|| obj.get("kind")) {
                            m.insert(String::from("kind"), v.clone());
                        }
                        let primary = obj.get("primary_source_sheet_id").and_then(Value::as_str).unwrap_or("");
                        if full_detail || !primary.is_empty() {
                            m.insert(String::from("primary_source_sheet_id"), json!(primary));
                        }
                        for key in ["initialized", "series_count"] {
                            if let Some(v) = obj.get(key) {
                                m.insert(String::from(key), v.clone());
                            }
                        }
                        if full_detail {
                            for key in ["canvas_size_pt", "frame_preset"] {
                                if let Some(v) = obj.get(key) {
                                    m.insert(String::from(key), v.clone());
                                }
                            }
                        }
                        for key in ["annotations_count", "comparisons_count"] {
                            let count = obj.get(key).and_then(Value::as_u64).unwrap_or(0);
                            if full_detail || count > 0 {
                                m.insert(String::from(key), json!(count));
                            }
                        }
                        let deps = obj.get("upstream_dependencies").cloned().unwrap_or_else(|| json!([]));
                        if full_detail || deps.as_array().is_some_and(|a| !a.is_empty()) {
                            m.insert(String::from("upstream_dependencies"), deps);
                        }
                    }
                    Value::Object(m)
                })
                .collect()
        })
        .unwrap_or_default();
    Value::Array(list)
}

fn normalize_live_layouts(src: Option<&Map<String, Value>>, full_detail: bool) -> Value {
    let list: Vec<Value> = src
        .and_then(|m| m.get("layout_sheets"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|ls| {
                    let mut m = Map::new();
                    if let Some(obj) = ls.as_object() {
                        m.insert(String::from("id"), obj.get("id").cloned().unwrap_or(Value::Null));
                        for key in ["title", "width", "height", "unit", "orientation"] {
                            if let Some(v) = obj.get(key) {
                                m.insert(String::from(key), v.clone());
                            }
                        }
                        if full_detail && let Some(v) = obj.get("page_size_pt") {
                            m.insert(String::from("page_size_pt"), v.clone());
                        }
                        if let Some(v) = obj.get("items_count").or_else(|| obj.get("items")) {
                            m.insert(String::from("items_count"), v.clone());
                        }
                        let deps = obj.get("upstream_dependencies").cloned().unwrap_or_else(|| json!([]));
                        if full_detail || deps.as_array().is_some_and(|a| !a.is_empty()) {
                            m.insert(String::from("upstream_dependencies"), deps);
                        }
                    }
                    Value::Object(m)
                })
                .collect()
        })
        .unwrap_or_default();
    Value::Array(list)
}

fn build_live_variables_value(
    src: Option<&Map<String, Value>>,
    exported_analyses: &[ExportedResultSheet],
    raw_results: &[Value],
    detail: InspectDetail,
) -> Option<Value> {
    let full_detail = detail == InspectDetail::Full;
    let compact_detail = detail == InspectDetail::Compact;
    let mut info_constants = Vec::new();
    if let Some(info_arr) = src.and_then(|m| m.get("info_sheets")).and_then(Value::as_array) {
        for info in info_arr {
            let info_id = info.get("id").and_then(Value::as_str).unwrap_or("");
            if let Some(entries) = info.get("constants_entries").and_then(Value::as_array) {
                for c in entries {
                    let mut m = Map::new();
                    m.insert(String::from("info_sheet_id"), json!(info_id));
                    m.insert(String::from("name"), c.get("name").cloned().unwrap_or(Value::Null));
                    m.insert(String::from("value"), c.get("value").cloned().unwrap_or(Value::Null));
                    let units = c.get("units").cloned().unwrap_or(Value::Null);
                    if full_detail || !units.is_null() {
                        m.insert(String::from("units"), units);
                    }
                    info_constants.push(Value::Object(m));
                }
            }
        }
    }
    if compact_detail && info_constants.is_empty() && raw_results.is_empty() {
        return None;
    }
    let mut result_scalars = Vec::new();
    let mut total_result_scalars = 0_usize;
    for rs in exported_analyses {
        total_result_scalars += rs.scalars.len();
        if !compact_detail {
            for s in &rs.scalars {
                let mut m = Map::new();
                m.insert(String::from("result_sheet_id"), json!(rs.id));
                m.insert(String::from("key"), json!(s.key));
                m.insert(String::from("value"), json!(s.value));
                if full_detail || s.data_set_index.is_some() {
                    m.insert(String::from("data_set_index"), json!(s.data_set_index));
                }
                if full_detail || s.units.is_some() {
                    m.insert(String::from("units"), json!(s.units));
                }
                result_scalars.push(Value::Object(m));
            }
        }
    }
    if exported_analyses.is_empty() {
        for entry in raw_results {
            if let Some(sc) = entry.get("scalars").and_then(Value::as_u64) {
                total_result_scalars += sc as usize;
            } else if let Some(arr) = entry.get("scalars").and_then(Value::as_array) {
                total_result_scalars += arr.len();
                if !compact_detail {
                    let rid = entry.get("id").and_then(Value::as_str).unwrap_or("");
                    for s in arr {
                        let mut m = Map::new();
                        m.insert(String::from("result_sheet_id"), json!(rid));
                        if let Some(k) = s.get("key") {
                            m.insert(String::from("key"), k.clone());
                        }
                        if let Some(v) = s.get("value") {
                            m.insert(String::from("value"), v.clone());
                        }
                        result_scalars.push(Value::Object(m));
                    }
                }
            }
        }
    }
    let mut vars = Map::new();
    if full_detail || !info_constants.is_empty() {
        vars.insert(String::from("info_constants"), Value::Array(info_constants));
    }
    if compact_detail {
        vars.insert(String::from("result_scalars_count"), json!(total_result_scalars));
    } else {
        vars.insert(String::from("result_scalars"), Value::Array(result_scalars));
    }
    Some(Value::Object(vars))
}

fn build_live_overview_summary(
    state: &mut McpServerState,
    doc_summary: Value,
    snapshot: &Value,
    detail: InspectDetail,
    sections: Option<&BTreeSet<String>>,
    max_scalars: usize,
) -> Value {
    let full_detail = detail == InspectDetail::Full;
    let compact_detail = detail == InspectDetail::Compact;
    let want = |name: &str| sections.is_none_or(|set| set.contains(name));

    let src = doc_summary.as_object();
    let total_sheet_count = src
        .and_then(|m| m.get("total_sheet_count").or_else(|| m.get("counts").and_then(|c| c.get("total"))))
        .and_then(Value::as_u64)
        .unwrap_or_else(|| {
            let len_of = |k: &str| src.and_then(|m| m.get(k)).and_then(Value::as_array).map_or(0, Vec::len) as u64;
            len_of("data_sheets") + len_of("info_sheets") + len_of("result_sheets") + len_of("graph_sheets") + len_of("layout_sheets")
        });

    let mut root = Map::new();
    root.insert(String::from("title"), src.and_then(|m| m.get("title")).cloned().unwrap_or_else(|| json!("")));
    root.insert(String::from("schema_version"), src.and_then(|m| m.get("schema_version")).cloned().unwrap_or_else(|| json!(0)));
    root.insert(String::from("file_path"), src.and_then(|m| m.get("file_path")).cloned().unwrap_or(Value::Null));
    root.insert(String::from("dirty"), src.and_then(|m| m.get("dirty")).cloned().unwrap_or(Value::Bool(false)));
    root.insert(String::from("total_sheet_count"), json!(total_sheet_count));

    let active_sheet_id = src
        .and_then(|m| m.get("active_sheet_id"))
        .filter(|v| !v.is_null())
        .or_else(|| snapshot.get("active_sheet_id").filter(|v| !v.is_null()))
        .cloned();
    if full_detail || active_sheet_id.is_some() {
        root.insert(String::from("active_sheet_id"), active_sheet_id.unwrap_or(Value::Null));
    }
    let family_anchor = src.and_then(|m| m.get("family_anchor_sheet_id")).filter(|v| !v.is_null()).cloned();
    if full_detail || family_anchor.is_some() {
        root.insert(String::from("family_anchor_sheet_id"), family_anchor.unwrap_or(Value::Null));
    }

    if want("data") || want("info") {
        let mut sheets_obj = Map::new();
        if want("data") {
            sheets_obj.insert(String::from("data"), normalize_live_data_sheets(src, full_detail));
        }
        if want("info") {
            sheets_obj.insert(String::from("info"), normalize_live_info_sheets(src, full_detail));
        }
        root.insert(String::from("sheets"), Value::Object(sheets_obj));
    }

    let mut exported_analyses: Vec<ExportedResultSheet> = Vec::new();
    let raw_results = src.and_then(|m| m.get("result_sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    if want("analyses") || (want("variables") && !compact_detail) {
        let mut analyses_list = Vec::with_capacity(raw_results.len());
        for entry in &raw_results {
            let rid = entry.get("id").and_then(Value::as_str).unwrap_or("");
            if !rid.is_empty()
                && let Ok(exported) = state.send_live_control("doc.export", json!({ "format": "json", "sheet_id": rid, "pretty": false }))
                && let Some(b64) = exported.get("data_base64").and_then(Value::as_str)
                && let Ok(bytes) = super::decode_base64(b64)
                && let Ok(parsed_rs) = serde_json::from_slice::<ExportedResultSheet>(&bytes)
            {
                let view = ResultSheetView::from_exported(&parsed_rs);
                let deps: Vec<SheetId> = entry
                    .get("upstream_dependencies")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(Value::as_str).map(SheetId::new).collect())
                    .unwrap_or_default();
                analyses_list.push(summarize_result_sheet_view(&view, &deps, detail, max_scalars));
                exported_analyses.push(parsed_rs);
                continue;
            }
            analyses_list.push(normalize_live_result_summary_fallback(entry, detail, max_scalars));
        }
        if want("analyses") {
            root.insert(String::from("analyses"), Value::Array(analyses_list));
        }
    }

    if want("graphs") {
        root.insert(String::from("graphs"), normalize_live_graphs(src, full_detail));
    }
    if want("layouts") {
        root.insert(String::from("layouts"), normalize_live_layouts(src, full_detail));
    }
    if want("variables")
        && let Some(vars) = build_live_variables_value(src, &exported_analyses, &raw_results, detail)
        && !(compact_detail && sections.is_none() && vars.as_object().is_some_and(|o| o.get("info_constants").is_none()) && raw_results.is_empty())
    {
        root.insert(String::from("variables"), vars);
    }
    if want("hooks") {
        let hooks = src.and_then(|m| m.get("hooks")).and_then(Value::as_array).cloned().unwrap_or_default();
        if full_detail || !hooks.is_empty() {
            root.insert(String::from("hooks"), Value::Array(hooks));
        }
    }

    Value::Object(root)
}

fn normalize_live_result_summary_fallback(entry: &Value, detail: InspectDetail, max_scalars: usize) -> Value {
    let full_detail = detail == InspectDetail::Full;
    let compact_detail = detail == InspectDetail::Compact;
    let mut m = Map::new();
    m.insert(String::from("section"), json!("analyses"));
    if let Some(obj) = entry.as_object() {
        for key in ["id", "title", "source_sheet_id", "status", "has_analyzable_data"] {
            if let Some(v) = obj.get(key) {
                m.insert(String::from(key), v.clone());
            }
        }
        let tabs_count = obj.get("tabs_count").or_else(|| obj.get("tabs")).and_then(Value::as_u64).unwrap_or(0);
        m.insert(String::from("tabs_count"), json!(tabs_count));
        if let Some(Value::Array(scalars)) = obj.get("scalars") {
            let total = scalars.len();
            let truncated = total > max_scalars;
            m.insert(String::from("scalars_count"), json!(total));
            if !compact_detail {
                let sliced: Vec<Value> = scalars.iter().take(max_scalars).cloned().collect();
                m.insert(String::from("scalars"), Value::Array(sliced));
                m.insert(String::from("scalars_truncated"), json!(truncated));
            } else if truncated {
                m.insert(String::from("scalars_truncated"), json!(true));
            }
        } else {
            let sc = obj.get("scalars_count").or_else(|| obj.get("scalars")).and_then(Value::as_u64).unwrap_or(0);
            m.insert(String::from("scalars_count"), json!(sc));
            if !compact_detail {
                m.insert(String::from("scalars"), json!([]));
                m.insert(String::from("scalars_truncated"), json!(false));
            }
        }
        let chk_count = obj.get("checklist_count").or_else(|| obj.get("checklist")).and_then(Value::as_u64).unwrap_or(0);
        m.insert(String::from("checklist_count"), json!(chk_count));
        if full_detail && let Some(deps) = obj.get("upstream_dependencies") {
            m.insert(String::from("upstream_dependencies"), deps.clone());
        }
    }
    Value::Object(m)
}

fn finalize_non_analysis_sheet_inspect(obj: &mut Map<String, Value>, section: &str, fetch_detail_cells: bool, full_detail: bool, max_rows: usize) {
    obj.insert(String::from("section"), Value::String(section.to_owned()));
    match section {
        "data" => {
            obj.remove("cols");
            if let Some(entries) = obj.remove("linked_regions_entries") {
                if full_detail || entries.as_array().is_some_and(|a| !a.is_empty()) {
                    obj.insert(String::from("linked_regions"), entries);
                } else {
                    obj.remove("linked_regions");
                }
            } else if obj.get("linked_regions").is_some_and(Value::is_u64) {
                obj.remove("linked_regions");
            }
            if !full_detail {
                strip_empty_or_null(obj, &["info_sheet_id", "upstream_dependencies"]);
            }
            if fetch_detail_cells {
                if let Some(csv) = obj.get("csv_preview").and_then(Value::as_str).map(str::to_owned) {
                    let (sliced, was_truncated) = truncate_csv_preview_lines(&csv, max_rows);
                    let prev_trunc = obj.get("csv_preview_truncated").and_then(Value::as_bool).unwrap_or(false);
                    obj.insert(String::from("csv_preview"), Value::String(sliced));
                    obj.insert(String::from("csv_preview_truncated"), Value::Bool(prev_trunc || was_truncated));
                }
            } else {
                obj.remove("csv_preview");
                obj.remove("csv_preview_truncated");
            }
        }
        "info" => {
            if let Some(entries) = obj.remove("constants_entries") {
                if fetch_detail_cells || entries.as_array().is_some_and(|a| !a.is_empty()) {
                    obj.insert(String::from("constants"), entries);
                } else {
                    obj.remove("constants");
                }
            }
            if !fetch_detail_cells || obj.get("notes_markdown").and_then(Value::as_str).is_some_and(str::is_empty) {
                obj.remove("notes_markdown");
            }
            if !full_detail {
                strip_empty_or_null(obj, &["linked_data_sheets", "upstream_dependencies"]);
            }
        }
        "graphs" => {
            if let Some(spec_kind) = obj.remove("spec_kind") {
                obj.insert(String::from("kind"), spec_kind);
            }
            obj.remove("width_pt");
            obj.remove("height_pt");
            if !fetch_detail_cells {
                obj.remove("spec");
            }
            if !full_detail {
                strip_empty_or_null(obj, &["primary_source_sheet_id", "upstream_dependencies"]);
            }
        }
        "layouts" => {
            obj.remove("items");
            obj.remove("width_pt");
            obj.remove("height_pt");
            if !fetch_detail_cells {
                obj.remove("spec");
            }
            if !full_detail {
                strip_empty_or_null(obj, &["upstream_dependencies"]);
            }
        }
        _ => {}
    }
}

fn truncate_csv_preview_lines(csv: &str, max_rows: usize) -> (String, bool) {
    curvebook_engine::services::truncate_csv_preview_records(csv, max_rows)
}

fn apply_live_sheet_inspect_filters(
    remote: &mut Value,
    include_cells: bool,
    detail: InspectDetail,
    tab_id: Option<&str>,
    max_rows: usize,
    max_scalars: usize,
) -> Result<(), StructuredErrorPayload> {
    let Some(obj) = remote.as_object_mut() else {
        return Ok(());
    };

    if let Some(csv) = obj.get("csv_preview").and_then(Value::as_str).map(str::to_owned) {
        let (sliced, was_truncated) = truncate_csv_preview_lines(&csv, max_rows);
        obj.insert(String::from("csv_preview"), Value::String(sliced));
        if was_truncated {
            obj.insert(String::from("csv_preview_truncated"), Value::Bool(true));
        }
    }

    if let Some(tabs_data) = obj.remove("tabs_data") {
        obj.insert(String::from("tabs"), tabs_data);
    }
    if let Some(scalars_data) = obj.remove("scalars_data") {
        obj.insert(String::from("scalars"), scalars_data);
    }
    if let Some(checklist_entries) = obj.remove("checklist_entries") {
        obj.insert(String::from("checklist"), checklist_entries);
    }
    let tabs_key = if obj.get("tabs").is_some_and(Value::is_array) { Some("tabs") } else { None };

    if let Some(k) = tabs_key
        && let Some(Value::Array(arr)) = obj.get(k)
    {
        let tab_ids: Vec<Value> = arr.iter().filter_map(|t| t.get("id").cloned()).collect();
        obj.insert(String::from("tabs_count"), json!(arr.len()));
        obj.insert(String::from("tab_ids"), Value::Array(tab_ids));
    }

    if let Some(want_tab) = tab_id {
        let available: Vec<String> = tabs_key
            .and_then(|k| obj.get(k))
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(|t| t.get("id").and_then(Value::as_str).or_else(|| t.as_str()).map(str::to_owned)).collect())
            .unwrap_or_default();
        if !available.iter().any(|id| id == want_tab) {
            let sheet_label = obj.get("id").and_then(Value::as_str).unwrap_or("sheet");
            return Err(StructuredErrorPayload::new(
                ErrorCode::NotFound,
                format!("tab_id '{want_tab}' not found on '{sheet_label}'; available tab_ids: {}", available.join(", ")),
            ));
        }
        if let Some(k) = tabs_key
            && let Some(Value::Array(arr)) = obj.get_mut(k)
        {
            arr.retain(|t| t.get("id").and_then(Value::as_str).or_else(|| t.as_str()) == Some(want_tab));
        }
    }

    if let Some(k) = tabs_key
        && let Some(Value::Array(arr)) = obj.get_mut(k)
    {
        let mut any_tab_truncated = false;
        for tab in arr.iter_mut() {
            if let Some(tab_obj) = tab.as_object_mut() {
                if let Some(Value::Array(rows)) = tab_obj.get_mut("rows")
                    && rows.len() > max_rows
                {
                    rows.truncate(max_rows);
                    any_tab_truncated = true;
                }
                if let Some(Value::Array(labels)) = tab_obj.get_mut("row_labels")
                    && labels.len() > max_rows
                {
                    labels.truncate(max_rows);
                }
            }
        }
        obj.insert(String::from("tabs_truncated"), Value::Bool(any_tab_truncated));
    }

    if let Some(Value::Array(arr)) = obj.get_mut("scalars") {
        let total_scalars = arr.len();
        let truncated = total_scalars > max_scalars;
        if truncated {
            arr.truncate(max_scalars);
        }
        obj.insert(String::from("scalars_count"), json!(total_scalars));
        obj.insert(String::from("scalars_truncated"), Value::Bool(truncated));
    }

    if detail == InspectDetail::Compact && !include_cells {
        obj.remove("csv_preview");
        obj.remove("scalars");
        obj.remove("spec");
        if tab_id.is_none() {
            obj.remove("tabs");
        }
    }

    Ok(())
}

fn inspect_single_sheet(
    doc: &ProjectDocument,
    target: &SheetId,
    include_cells: bool,
    detail: InspectDetail,
    tab_id: Option<&str>,
    max_rows: usize,
    max_scalars: usize,
) -> Result<ToolCallResult, ToolCallError> {
    let Some(section) = doc.sheet_section(target) else {
        return Ok(errors::result_from_code(
            ErrorCode::NotFound,
            format!("sheet '{}' not found; call `doc_inspect` with no `sheet_id` to list valid sheet IDs", target.as_str()),
        ));
    };
    let full_detail = detail == InspectDetail::Full;
    let fetch_detail_cells = include_cells || full_detail;
    let mut service_detail = match inspect_sheet_detail(doc, target, false) {
        Ok(val) => val,
        Err(err) => return Ok(errors::result_from_engine_error(&err)),
    };

    match section {
        SheetSection::Data => {
            if let Some(obj) = service_detail.as_object_mut() {
                if let Some(ds) = doc.data_sheet(target) {
                    if fetch_detail_cells {
                        match crate::resources::build_csv_preview_with_limit(ds, max_rows) {
                            Ok((csv_preview, truncated)) => {
                                obj.insert(String::from("csv_preview"), Value::String(csv_preview));
                                obj.insert(String::from("csv_preview_truncated"), Value::Bool(truncated));
                            }
                            Err(err) => return Ok(errors::result_from_code(ErrorCode::InternalError, err.to_string())),
                        }
                    }
                    if full_detail || !ds.linked_regions.is_empty() {
                        obj.insert(String::from("linked_regions_entries"), serde_json::to_value(&ds.linked_regions).unwrap_or(Value::Null));
                    }
                }
                finalize_non_analysis_sheet_inspect(obj, "data", fetch_detail_cells, full_detail, max_rows);
            }
            ToolCallResult::ok_json(&service_detail)
        }
        SheetSection::Info => {
            if let Some(obj) = service_detail.as_object_mut() {
                if let Some(info) = doc.info_sheet(target) {
                    if fetch_detail_cells || !info.constants.is_empty() {
                        obj.insert(String::from("constants_entries"), serde_json::to_value(&info.constants).unwrap_or_else(|_| json!([])));
                    }
                    if fetch_detail_cells && !info.notes_markdown.is_empty() {
                        obj.insert(String::from("notes_markdown"), Value::String(info.notes_markdown.clone()));
                    }
                }
                finalize_non_analysis_sheet_inspect(obj, "info", fetch_detail_cells, full_detail, max_rows);
            }
            ToolCallResult::ok_json(&service_detail)
        }
        SheetSection::Analyses => {
            let Some(rs) = doc.result_sheet(target) else {
                return Ok(errors::result_from_code(ErrorCode::NotFound, format!("sheet '{}' not found", target.as_str())));
            };
            let deps = doc.upstream_dependencies(target);
            let view = ResultSheetView::from_sheet(rs);
            match format_result_sheet_inspect(&view, &deps, fetch_detail_cells, detail, tab_id, max_rows, max_scalars) {
                Ok(val) => ToolCallResult::ok_json(&val),
                Err(payload) => Ok(errors::result_from_payload(&payload)),
            }
        }
        SheetSection::Graphs => {
            if let Some(obj) = service_detail.as_object_mut() {
                if let Some(gs) = doc.graph_sheet(target) {
                    obj.insert(String::from("spec_kind"), json!(gs.spec.kind));
                    if !gs.spec.primary_source_sheet_id.as_str().is_empty() {
                        obj.insert(String::from("primary_source_sheet_id"), json!(gs.spec.primary_source_sheet_id));
                    }
                    obj.insert(String::from("series_count"), json!(gs.spec.series.len()));
                    obj.insert(String::from("annotations_count"), json!(gs.spec.annotations.len()));
                    obj.insert(String::from("comparisons_count"), json!(gs.spec.comparisons.len()));
                    let series_brief: Vec<Value> = gs
                        .spec
                        .series
                        .iter()
                        .map(|s| json!({ "legend_label": s.legend_label, "source_sheet_id": s.source_sheet_id, "data_set_index": s.data_set_index }))
                        .collect();
                    obj.insert(String::from("series_summary"), Value::Array(series_brief));
                    if fetch_detail_cells {
                        obj.insert(String::from("spec"), serde_json::to_value(&gs.spec).unwrap_or(Value::Null));
                    }
                }
                finalize_non_analysis_sheet_inspect(obj, "graphs", fetch_detail_cells, full_detail, max_rows);
            }
            ToolCallResult::ok_json(&service_detail)
        }
        SheetSection::Layouts => {
            if let Some(obj) = service_detail.as_object_mut() {
                if let Some(ls) = doc.layout_sheet(target) {
                    obj.insert(String::from("width"), json!(ls.spec.width));
                    obj.insert(String::from("height"), json!(ls.spec.height));
                    obj.insert(String::from("unit"), json!(ls.spec.unit));
                    obj.insert(String::from("orientation"), json!(ls.spec.orientation));
                    obj.insert(String::from("items_count"), json!(ls.spec.items.len()));
                    if fetch_detail_cells {
                        obj.insert(String::from("spec"), serde_json::to_value(&ls.spec).unwrap_or(Value::Null));
                    }
                }
                finalize_non_analysis_sheet_inspect(obj, "layouts", fetch_detail_cells, full_detail, max_rows);
            }
            ToolCallResult::ok_json(&service_detail)
        }
    }
}

fn build_document_summary(session: &Session, detail: InspectDetail, sections: Option<&BTreeSet<String>>, max_scalars: usize) -> Value {
    let doc = session.document();
    let Ok(project) = inspect_project_summary(doc, session.is_dirty(), session.file_path(), None) else {
        return json!({});
    };
    let full_detail = detail == InspectDetail::Full;
    let compact_detail = detail == InspectDetail::Compact;
    let want = |name: &str| sections.is_none_or(|set| set.contains(name));

    let mut root = Map::new();
    root.insert(String::from("title"), json!(project.title));
    root.insert(String::from("schema_version"), json!(project.schema_version));
    root.insert(String::from("file_path"), json!(project.file_path));
    root.insert(String::from("dirty"), json!(project.dirty));
    root.insert(String::from("total_sheet_count"), json!(project.total_sheet_count));
    if full_detail || project.active_sheet_id.is_some() {
        root.insert(String::from("active_sheet_id"), json!(project.active_sheet_id));
    }
    if full_detail || project.family_anchor_sheet_id.is_some() {
        root.insert(String::from("family_anchor_sheet_id"), json!(project.family_anchor_sheet_id));
    }

    if want("data") || want("info") {
        let mut sheets_obj = Map::new();
        if want("data") {
            let data_list: Vec<Value> = project
                .data_sheets
                .iter()
                .map(|ds| {
                    let mut m = Map::new();
                    m.insert(String::from("id"), json!(ds.id));
                    m.insert(String::from("title"), json!(ds.title));
                    m.insert(String::from("kind"), json!(ds.kind_label));
                    m.insert(String::from("rows"), json!(ds.rows));
                    m.insert(String::from("columns"), json!(ds.cols));
                    if full_detail || ds.frozen {
                        m.insert(String::from("frozen"), json!(ds.frozen));
                    }
                    if full_detail || ds.info_sheet_id.is_some() {
                        m.insert(String::from("info_sheet_id"), json!(ds.info_sheet_id));
                    }
                    if full_detail || ds.linked_regions > 0 {
                        m.insert(String::from("linked_regions_count"), json!(ds.linked_regions));
                    }
                    if full_detail || !ds.upstream_dependencies.is_empty() {
                        m.insert(String::from("upstream_dependencies"), json!(ds.upstream_dependencies));
                    }
                    Value::Object(m)
                })
                .collect();
            sheets_obj.insert(String::from("data"), Value::Array(data_list));
        }
        if want("info") {
            let info_list: Vec<Value> = project
                .info_sheets
                .iter()
                .map(|info| {
                    let mut m = Map::new();
                    m.insert(String::from("id"), json!(info.id));
                    m.insert(String::from("title"), json!(info.title));
                    if full_detail || !info.linked_data_sheets.is_empty() {
                        m.insert(String::from("linked_data_sheets"), json!(info.linked_data_sheets));
                    }
                    m.insert(String::from("constants"), json!(info.constants));
                    if full_detail || info.notes_len > 0 {
                        m.insert(String::from("notes_markdown_len"), json!(info.notes_len));
                    }
                    Value::Object(m)
                })
                .collect();
            sheets_obj.insert(String::from("info"), Value::Array(info_list));
        }
        root.insert(String::from("sheets"), Value::Object(sheets_obj));
    }

    if want("analyses") {
        let analyses_list: Vec<Value> = doc
            .result_sheets
            .iter()
            .map(|rs| {
                let deps = doc.upstream_dependencies(&rs.id);
                let view = ResultSheetView::from_sheet(rs);
                summarize_result_sheet_view(&view, &deps, detail, max_scalars)
            })
            .collect();
        root.insert(String::from("analyses"), Value::Array(analyses_list));
    }

    if want("graphs") {
        let graphs_list: Vec<Value> = doc
            .graph_sheets
            .iter()
            .map(|gs| {
                let deps = doc.upstream_dependencies(&gs.id);
                let mut m = Map::new();
                m.insert(String::from("id"), json!(gs.id));
                m.insert(String::from("title"), json!(gs.title));
                m.insert(String::from("kind"), json!(gs.spec.kind));
                if full_detail || !gs.spec.primary_source_sheet_id.as_str().is_empty() {
                    m.insert(String::from("primary_source_sheet_id"), json!(gs.spec.primary_source_sheet_id));
                }
                m.insert(String::from("initialized"), json!(gs.initialized));
                m.insert(String::from("series_count"), json!(gs.spec.series.len()));
                if full_detail {
                    m.insert(String::from("canvas_size_pt"), json!(gs.spec.canvas_size_pt));
                    m.insert(String::from("frame_preset"), json!(gs.spec.frame_preset));
                }
                if full_detail || !gs.spec.annotations.is_empty() {
                    m.insert(String::from("annotations_count"), json!(gs.spec.annotations.len()));
                }
                if full_detail || !gs.spec.comparisons.is_empty() {
                    m.insert(String::from("comparisons_count"), json!(gs.spec.comparisons.len()));
                }
                if full_detail || !deps.is_empty() {
                    m.insert(String::from("upstream_dependencies"), json!(deps));
                }
                Value::Object(m)
            })
            .collect();
        root.insert(String::from("graphs"), Value::Array(graphs_list));
    }

    if want("layouts") {
        let layouts_list: Vec<Value> = doc
            .layout_sheets
            .iter()
            .map(|ls| {
                let deps = doc.upstream_dependencies(&ls.id);
                let mut m = Map::new();
                m.insert(String::from("id"), json!(ls.id));
                m.insert(String::from("title"), json!(ls.title));
                m.insert(String::from("width"), json!(ls.spec.width));
                m.insert(String::from("height"), json!(ls.spec.height));
                m.insert(String::from("unit"), json!(ls.spec.unit));
                if full_detail {
                    m.insert(String::from("page_size_pt"), json!(ls.spec.page_size_pt()));
                }
                m.insert(String::from("orientation"), json!(ls.spec.orientation));
                m.insert(String::from("items_count"), json!(ls.spec.items.len()));
                if full_detail || !deps.is_empty() {
                    m.insert(String::from("upstream_dependencies"), json!(deps));
                }
                Value::Object(m)
            })
            .collect();
        root.insert(String::from("layouts"), Value::Array(layouts_list));
    }

    if want("variables") || want("hooks") {
        let (variables, hooks) = collect_variables_and_hooks(doc, detail);
        if want("variables")
            && !(compact_detail && sections.is_none() && doc.info_sheets.iter().all(|i| i.constants.is_empty()) && doc.result_sheets.is_empty())
        {
            root.insert(String::from("variables"), variables);
        }
        if want("hooks") && (full_detail || !hooks.is_empty()) {
            root.insert(String::from("hooks"), Value::Array(hooks));
        }
    }

    Value::Object(root)
}

fn strip_empty_or_null(obj: &mut Map<String, Value>, keys: &[&str]) {
    for &key in keys {
        let remove = match obj.get(key) {
            Some(Value::Null) => true,
            Some(Value::Array(arr)) => arr.is_empty(),
            _ => false,
        };
        if remove {
            obj.remove(key);
        }
    }
}

fn compact_scalar_value(s: &ResultScalarEntry, full_detail: bool) -> Value {
    if full_detail {
        return json!({
            "key": s.key,
            "data_set_index": s.data_set_index,
            "value": s.value,
            "units": s.units,
        });
    }
    let mut m = Map::new();
    m.insert(String::from("key"), json!(s.key));
    m.insert(String::from("value"), json!(s.value));
    if let Some(dsi) = s.data_set_index {
        m.insert(String::from("data_set_index"), json!(dsi));
    }
    if let Some(units) = &s.units {
        m.insert(String::from("units"), json!(units));
    }
    Value::Object(m)
}

fn compact_result_tabs_value(tabs: &[ResultTab]) -> Value {
    let out: Vec<Value> = tabs
        .iter()
        .map(|tab| {
            let rows: Vec<Value> = tab.rows.iter().map(|row| Value::Array(row.iter().map(compact_result_cell_value).collect())).collect();
            let mut m = Map::new();
            m.insert(String::from("id"), json!(tab.id));
            m.insert(String::from("title"), json!(tab.title));
            m.insert(String::from("kind"), json!(tab.kind));
            m.insert(String::from("column_headers"), json!(tab.column_headers));
            if !tab.row_labels.is_empty() {
                m.insert(String::from("row_labels"), json!(tab.row_labels));
            }
            m.insert(String::from("rows"), Value::Array(rows));
            if !tab.footnotes.is_empty() {
                m.insert(String::from("footnotes"), json!(tab.footnotes));
            }
            Value::Object(m)
        })
        .collect();
    Value::Array(out)
}

fn compact_result_cell_value(cell: &ResultCell) -> Value {
    match cell {
        ResultCell::Empty => Value::Null,
        ResultCell::Boolean(b) => Value::Bool(*b),
        ResultCell::Text(s) => Value::String(s.clone()),
        ResultCell::Number { value, prefix: None, units: None } => json!(value),
        ResultCell::Integer(n) => json!(n),
        ResultCell::Number { value, prefix, units } => {
            let mut m = Map::new();
            m.insert(String::from("value"), json!(value));
            if let Some(p) = prefix {
                m.insert(String::from("prefix"), json!(p));
            }
            if let Some(u) = units {
                m.insert(String::from("units"), json!(u));
            }
            Value::Object(m)
        }
        ResultCell::ConfidenceInterval { lower, upper } => {
            let bound = |b: &CiBound| match b {
                CiBound::Finite(v) => json!(v),
                CiBound::Open => Value::String(String::from("open")),
                CiBound::Unavailable => Value::String(String::from("unavailable")),
            };
            json!({ "ci": [bound(lower), bound(upper)] })
        }
        ResultCell::PValue { raw, formatted, stars } => {
            json!({ "p": raw, "formatted": formatted, "stars": stars })
        }
    }
}

fn format_result_sheet_inspect(
    view: &ResultSheetView<'_>,
    deps: &[SheetId],
    fetch_detail_cells: bool,
    detail: InspectDetail,
    tab_id: Option<&str>,
    max_rows: usize,
    max_scalars: usize,
) -> Result<Value, StructuredErrorPayload> {
    let full_detail = detail == InspectDetail::Full;
    let mut val = summarize_result_sheet_view(view, deps, detail, max_scalars);
    if let Some(obj) = val.as_object_mut() {
        let tab_ids: Vec<&str> = view.tabs.iter().map(|t| t.id.as_str()).collect();
        obj.insert(String::from("tab_ids"), json!(tab_ids));
        if fetch_detail_cells || tab_id.is_some() {
            if let Some(target_tab) = tab_id
                && !view.tabs.iter().any(|t| t.id == target_tab)
            {
                return Err(StructuredErrorPayload::new(
                    ErrorCode::NotFound,
                    format!("tab_id '{target_tab}' not found on result sheet '{}'", view.id.as_str()),
                )
                .with_remediation(format!("Choose one of `tab_ids`: {}", tab_ids.join(", "))));
            }
            let (tabs_preview, tabs_truncated) = slice_result_tabs_preview_with_opts(view.tabs, max_rows, tab_id);
            let tabs_val = if full_detail {
                serde_json::to_value(&tabs_preview).unwrap_or_else(|_| json!([]))
            } else {
                compact_result_tabs_value(&tabs_preview)
            };
            obj.insert(String::from("tabs"), tabs_val);
            obj.insert(String::from("tabs_truncated"), Value::Bool(tabs_truncated));
            let (checklist_preview, checklist_truncated) = slice_preview_vec(view.checklist, crate::resources::MAX_RESULT_PREVIEW_CHECKLIST);
            obj.insert(String::from("checklist"), serde_json::to_value(&checklist_preview).unwrap_or_else(|_| json!([])));
            obj.insert(String::from("checklist_truncated"), Value::Bool(checklist_truncated));
        }
    }
    Ok(val)
}

fn summarize_result_sheet_view(view: &ResultSheetView<'_>, deps: &[SheetId], detail: InspectDetail, max_scalars: usize) -> Value {
    let full_detail = detail == InspectDetail::Full;
    let compact_detail = detail == InspectDetail::Compact;
    let total_scalars = view.scalars.len();
    let scalars_truncated = total_scalars > max_scalars;
    let mut m = Map::new();
    m.insert(String::from("section"), json!("analyses"));
    m.insert(String::from("id"), json!(view.id));
    m.insert(String::from("title"), json!(view.title));
    m.insert(String::from("source_sheet_id"), json!(view.source_sheet_id));
    if full_detail || !view.selected_data_sets.is_empty() {
        m.insert(String::from("selected_data_sets"), json!(view.selected_data_sets));
    }
    m.insert(String::from("status"), json!(view.status));
    if full_detail || view.has_analyzable_data {
        m.insert(String::from("has_analyzable_data"), json!(view.has_analyzable_data));
    }
    m.insert(String::from("tabs_count"), json!(view.tabs.len()));
    m.insert(String::from("scalars_count"), json!(total_scalars));
    if !compact_detail {
        let scalars_preview: Vec<Value> = view.scalars.iter().take(max_scalars).map(|s| compact_scalar_value(s, full_detail)).collect();
        m.insert(String::from("scalars"), Value::Array(scalars_preview));
        m.insert(String::from("scalars_truncated"), json!(scalars_truncated));
    } else if scalars_truncated {
        m.insert(String::from("scalars_truncated"), json!(true));
    }
    if full_detail || !view.pairwise_comparisons.is_empty() {
        m.insert(String::from("pairwise_comparisons_count"), json!(view.pairwise_comparisons.len()));
    }
    if full_detail || !view.fitted_curves.is_empty() {
        m.insert(String::from("fitted_curves_count"), json!(view.fitted_curves.len()));
    }
    m.insert(String::from("checklist_count"), json!(view.checklist.len()));
    if !view.cell_details.is_empty() {
        m.insert(String::from("cell_details"), json!(view.cell_details));
    }
    if full_detail || !deps.is_empty() {
        m.insert(String::from("upstream_dependencies"), json!(deps));
    }
    if view.is_robust_cauchy {
        m.insert(String::from("inference_availability"), Value::String(String::from("NotApplicableInRobustMode")));
    }
    Value::Object(m)
}

fn collect_variables_and_hooks(doc: &ProjectDocument, detail: InspectDetail) -> (Value, Vec<Value>) {
    let full_detail = detail == InspectDetail::Full;
    let compact_detail = detail == InspectDetail::Compact;
    let mut info_constants = Vec::new();
    for info in &doc.info_sheets {
        for c in &info.constants {
            let mut m = Map::new();
            m.insert(String::from("info_sheet_id"), json!(info.id));
            m.insert(String::from("name"), json!(c.name));
            m.insert(String::from("value"), json!(c.value));
            if full_detail || c.units.is_some() {
                m.insert(String::from("units"), json!(c.units));
            }
            info_constants.push(Value::Object(m));
        }
    }

    let mut result_scalars = Vec::new();
    let mut total_result_scalars = 0_usize;
    let mut hooks = Vec::new();
    for rs in &doc.result_sheets {
        total_result_scalars += rs.scalars.len();
        if !compact_detail {
            for s in &rs.scalars {
                let mut m = Map::new();
                m.insert(String::from("result_sheet_id"), json!(rs.id));
                m.insert(String::from("key"), json!(s.key));
                m.insert(String::from("value"), json!(s.value));
                if full_detail || s.data_set_index.is_some() {
                    m.insert(String::from("data_set_index"), json!(s.data_set_index));
                }
                if full_detail || s.units.is_some() {
                    m.insert(String::from("units"), json!(s.units));
                }
                result_scalars.push(Value::Object(m));
            }
        }
        for hook in rs.analysis.kind.hooked_sources() {
            hooks.push(json!({ "consumer_sheet_id": rs.id, "consumer_section": "analyses", "hook": hook }));
        }
    }

    for gs in &doc.graph_sheets {
        for hook in gs.spec.inline_hooks() {
            hooks.push(json!({ "consumer_sheet_id": gs.id, "consumer_section": "graphs", "hook": hook }));
        }
    }
    for ls in &doc.layout_sheets {
        for hook in ls.spec.inline_hooks() {
            hooks.push(json!({ "consumer_sheet_id": ls.id, "consumer_section": "layouts", "hook": hook }));
        }
    }

    let mut vars = Map::new();
    if full_detail || !info_constants.is_empty() {
        vars.insert(String::from("info_constants"), Value::Array(info_constants));
    }
    if compact_detail {
        vars.insert(String::from("result_scalars_count"), json!(total_result_scalars));
    } else {
        vars.insert(String::from("result_scalars"), Value::Array(result_scalars));
    }
    (Value::Object(vars), hooks)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandRunArgs {
    command_id: String,
    #[serde(default)]
    params: Option<Value>,
}

fn handle_command_run(state: &mut McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    let parsed: CommandRunArgs = deserialize_args("command_run", args)?;
    let command_id = trim_required_non_empty(parsed.command_id, "command_id")?;
    let params = validate_command_params_value(parsed.params)?;
    match execute_single_command(state, &command_id, params) {
        Ok(val) => encode_bounded_command_result(&command_id, val),
        Err(err) => Ok(errors::result_from_engine_error(&err)),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandBatchArgs {
    commands: Vec<Value>,
    #[serde(default)]
    atomic: Option<bool>,
}

fn handle_command_batch(state: &mut McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    let parsed: CommandBatchArgs = deserialize_args("command_batch", args)?;
    if parsed.commands.len() > MAX_BATCH_COMMANDS {
        return Err(ToolCallError::InvalidParams(format!("command_batch exceeds maximum {MAX_BATCH_COMMANDS} items")));
    }

    let atomic = parsed.atomic.unwrap_or(false);
    let mut parsed_items = Vec::with_capacity(parsed.commands.len());
    for (idx, item) in parsed.commands.into_iter().enumerate() {
        if !item.is_object() {
            return Err(ToolCallError::InvalidParams(format!("batch item {idx} must be an object")));
        }
        let item_args: CommandRunArgs =
            serde_json::from_value(item).map_err(|err| ToolCallError::InvalidParams(format!("invalid command_batch item {idx}: {err}")))?;
        let command_id = trim_required_non_empty(item_args.command_id, "command_id")
            .map_err(|_| ToolCallError::InvalidParams(format!("batch item {idx} requires non-empty string \"command_id\"")))?;
        let params = validate_command_params_value(item_args.params)
            .map_err(|_| ToolCallError::InvalidParams(format!("batch item {idx} \"params\" must be an object")))?;
        parsed_items.push((command_id, params));
    }

    execute_batch_items(state, parsed_items, atomic)
}

/// Maximum cumulative serialized result bytes retained across a `command_batch` or single
/// `command_run` / direct command tool response (`7 MiB`).
///
/// `ToolCallResult::ok_json_bounded` emits both `structuredContent` and `content[0].text`, so
/// capping raw payloads at `7 MiB` and checking the wire-escaped envelope against
/// [`MAX_TOOL_RESULT_WIRE_BYTES`] keeps responses strictly below `MAX_RESPONSE_BYTES` (`16 MiB`).
pub(super) const MAX_MCP_BATCH_RESULT_BYTES: usize = MAX_BATCH_OUTCOME_BYTES;

fn execute_batch_items(state: &mut McpServerState, items: Vec<(String, Value)>, atomic: bool) -> Result<ToolCallResult, ToolCallError> {
    if state.control_port().is_some() {
        return execute_live_command_batch(state, items, atomic);
    }

    if atomic {
        return execute_headless_atomic_batch(state, items);
    }

    let mut outcomes = Vec::with_capacity(items.len());
    let total = items.len() as u64;
    let cancel = state.current_cancel_token();
    // Reserve headroom for outer `{"atomic":false,"count":...,"results":[...]}` framing.
    let mut cumulative_bytes: usize = 64;

    for (idx, (command_id, params)) in items.into_iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            let err = EngineError::with_code(ErrorCode::Cancelled, format!("command `{command_id}` cancelled")).with_retryable(true);
            return Ok(build_non_atomic_failure_result(idx, command_id, &err, outcomes));
        }
        match execute_single_command(state, &command_id, params) {
            Ok(outcome) => {
                let entry = json!({ "index": idx, "ok": true, "outcome": outcome });
                let sep_bytes = usize::from(!outcomes.is_empty());
                let remaining = MAX_MCP_BATCH_RESULT_BYTES.saturating_sub(cumulative_bytes.saturating_add(sep_bytes));
                let Some(entry_bytes) = serialized_json_len_bounded(&entry, remaining) else {
                    let completed_count = outcomes.len();
                    drop(entry);
                    let err = EngineError::with_code(
                        ErrorCode::ResourceLimit,
                        format!(
                            "command_batch cumulative result size exceeds maximum {MAX_MCP_BATCH_RESULT_BYTES} byte budget at step {idx} (`{command_id}`)"
                        ),
                    )
                    .with_remediation("Split the batch into smaller chunks or write large artifacts to a guarded `path` with `return_bytes: false`.")
                    .with_details(json!({
                        "command_id": command_id,
                        "failed_index": idx,
                        "completed_count": completed_count,
                        "max_batch_result_bytes": MAX_MCP_BATCH_RESULT_BYTES,
                    }));
                    return Ok(build_non_atomic_failure_result(idx, command_id, &err, Vec::new()));
                };
                cumulative_bytes = cumulative_bytes.saturating_add(sep_bytes).saturating_add(entry_bytes);
                outcomes.push(entry);
                state.emit_progress((idx + 1) as u64, Some(total), Some(command_id.as_str()));
            }
            Err(err) => {
                return Ok(build_non_atomic_failure_result(idx, command_id, &err, outcomes));
            }
        }
    }

    let count = outcomes.len();
    let envelope = json!({
        "atomic": false,
        "count": count,
        "results": outcomes,
    });
    if let Some(res) = ToolCallResult::ok_json_bounded(envelope, MAX_MCP_BATCH_RESULT_BYTES, MAX_TOOL_RESULT_WIRE_BYTES)? {
        return Ok(res);
    }
    let err = EngineError::with_code(
        ErrorCode::ResourceLimit,
        format!("command_batch wire-serialized response exceeds maximum {MAX_TOOL_RESULT_WIRE_BYTES} byte budget"),
    )
    .with_remediation("Split the batch into smaller chunks or write large artifacts to a guarded `path` with `return_bytes: false`.")
    .with_details(json!({
        "atomic": false,
        "count": count,
        "max_batch_result_bytes": MAX_MCP_BATCH_RESULT_BYTES,
        "max_wire_bytes": MAX_TOOL_RESULT_WIRE_BYTES,
    }));
    Ok(errors::result_from_engine_error(&err))
}

fn execute_headless_atomic_batch(state: &mut McpServerState, items: Vec<(String, Value)>) -> Result<ToolCallResult, ToolCallError> {
    let cancel = state.current_cancel_token();
    let mut steps = Vec::with_capacity(items.len());
    for (idx, (command_id, mut params)) in items.into_iter().enumerate() {
        if let Err(err) = formats::sanitize_command_params(state, &mut params) {
            return Ok(build_atomic_failure_result(idx, command_id, &err, true, Vec::new(), Vec::new(), Some(state.session().is_dirty())));
        }
        if is_ui_catalog_command(&command_id) {
            let err = ui_command_requires_attach_error(&command_id);
            return Ok(build_atomic_failure_result(idx, command_id, &err, true, Vec::new(), Vec::new(), Some(state.session().is_dirty())));
        }
        steps.push(BatchCommandStep::new(command_id, params));
    }

    let progress_token = state.active_progress_token().cloned();
    let mut active_sink = state.take_notification_sink();
    let mut buffered_progress: Vec<Value> = Vec::new();

    let exec_result = state.mutate_active_session(|session| {
        let outcomes = session.execute_batch_atomic_with_progress(&steps, Caller::Mcp, &cancel, |done, total, cmd_id| {
            if let Some(ref token) = progress_token {
                let notif = build_progress_notification(token, done as u64, Some(total as u64), Some(cmd_id));
                if let Some(sink) = active_sink.as_mut() {
                    sink(notif);
                } else {
                    buffered_progress.push(notif);
                }
            }
        })?;
        Ok::<_, Box<curvebook_engine::services::BatchStepFailure>>((outcomes, session.is_dirty()))
    });

    if let Some(sink) = active_sink {
        state.set_notification_sink(sink);
    }
    for notif in buffered_progress {
        state.emit_notification(notif);
    }

    match exec_result {
        Ok((outcomes, dirty)) => {
            let count = outcomes.len();
            let results: Vec<Value> = outcomes
                .iter()
                .enumerate()
                .map(|(idx, out)| json!({ "index": idx, "ok": true, "outcome": format_command_outcome_json(out, dirty) }))
                .collect();
            let envelope = json!({
                "atomic": true,
                "count": count,
                "results": results,
            });
            if let Some(res) = ToolCallResult::ok_json_bounded(envelope, MAX_MCP_BATCH_RESULT_BYTES, MAX_TOOL_RESULT_WIRE_BYTES)? {
                return Ok(res);
            }
            let err = EngineError::with_code(
                ErrorCode::ResourceLimit,
                format!(
                    "atomic command_batch wrapped response exceeds maximum MCP budget ({MAX_MCP_BATCH_RESULT_BYTES} bytes raw / {MAX_TOOL_RESULT_WIRE_BYTES} bytes wire)"
                ),
            )
            .with_remediation("Split the batch into smaller chunks or write large artifacts to a guarded `path` with `return_bytes: false`.")
            .with_details(json!({
                "atomic": true,
                "committed": true,
                "count": count,
                "dirty": dirty,
                "max_batch_result_bytes": MAX_MCP_BATCH_RESULT_BYTES,
                "max_wire_bytes": MAX_TOOL_RESULT_WIRE_BYTES,
            }));
            Ok(errors::result_from_engine_error(&err))
        }
        Err(failure) => {
            let dirty = state.session().is_dirty();
            let mut completed: Vec<Value> = Vec::with_capacity(failure.completed_before_failure.len());
            let mut completed_bytes: usize = 64;
            let mut completed_exceeded = false;
            for (idx, out) in failure.completed_before_failure.iter().enumerate() {
                let entry = json!({ "index": idx, "ok": true, "outcome": format_command_outcome_json(out, dirty) });
                let sep_bytes = usize::from(!completed.is_empty());
                let remaining = MAX_MCP_BATCH_RESULT_BYTES.saturating_sub(completed_bytes.saturating_add(sep_bytes));
                let Some(entry_bytes) = serialized_json_len_bounded(&entry, remaining) else {
                    completed_exceeded = true;
                    break;
                };
                completed_bytes = completed_bytes.saturating_add(sep_bytes).saturating_add(entry_bytes);
                completed.push(entry);
            }
            if completed_exceeded {
                completed.clear();
            }
            let persisted_fs: Vec<Value> =
                failure.persisted_filesystem_steps.into_iter().map(|(idx, cmd_id)| json!({ "index": idx, "command_id": cmd_id })).collect();
            let res = build_atomic_failure_result(
                failure.failed_index,
                failure.failed_command_id.clone(),
                &failure.error,
                true,
                completed,
                persisted_fs.clone(),
                Some(dirty),
            );
            if serialized_json_len_bounded(&res, MAX_TOOL_RESULT_WIRE_BYTES).is_some() {
                return Ok(res);
            }
            Ok(build_atomic_failure_result(
                failure.failed_index,
                failure.failed_command_id,
                &failure.error,
                true,
                Vec::new(),
                persisted_fs,
                Some(dirty),
            ))
        }
    }
}

pub(super) fn build_atomic_failure_result(
    idx: usize,
    command_id: String,
    err: &EngineError,
    session_rolled_back: bool,
    completed_before_failure: Vec<Value>,
    persisted_fs_steps: Vec<Value>,
    session_dirty: Option<bool>,
) -> ToolCallResult {
    let err_payload = StructuredErrorPayload::from_engine_error(err);
    build_atomic_failure_result_from_payload(
        idx,
        command_id,
        &err_payload,
        session_rolled_back,
        completed_before_failure,
        persisted_fs_steps,
        false,
        session_dirty,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_atomic_failure_result_from_payload(
    idx: usize,
    command_id: String,
    err_payload: &StructuredErrorPayload,
    session_rolled_back: bool,
    completed_before_failure: Vec<Value>,
    persisted_fs_steps: Vec<Value>,
    reported_fs_persisted: bool,
    session_dirty: Option<bool>,
) -> ToolCallResult {
    let mut extra = Map::new();
    extra.insert(String::from("failed_index"), json!(idx));
    extra.insert(String::from("failed_command_id"), json!(command_id));
    extra.insert(String::from("error"), json!(err_payload.message));
    let fs_persisted = reported_fs_persisted || !persisted_fs_steps.is_empty();
    let rolled_back = session_rolled_back && !fs_persisted;
    extra.insert(String::from("atomic"), json!(true));
    extra.insert(String::from("rolled_back"), json!(rolled_back));
    extra.insert(String::from("session_rolled_back"), json!(session_rolled_back));
    extra.insert(String::from("filesystem_side_effects_persisted"), json!(fs_persisted));
    if let Some(dirty) = session_dirty {
        extra.insert(String::from("dirty"), json!(dirty));
    }
    if fs_persisted {
        if !persisted_fs_steps.is_empty() {
            extra.insert(String::from("persisted_filesystem_steps"), Value::Array(persisted_fs_steps));
        }
        extra.insert(
            String::from("warning"),
            json!("In-memory session changes were rolled back, but earlier filesystem writes could not be reverted and remain on disk."),
        );
    }
    extra.insert(String::from("completed_before_failure"), Value::Array(completed_before_failure));
    errors::result_from_payload_with_extra(err_payload, extra)
}

pub(super) fn build_non_atomic_failure_result(idx: usize, command_id: String, err: &EngineError, mut outcomes: Vec<Value>) -> ToolCallResult {
    let err_payload = StructuredErrorPayload::from_engine_error(err);
    let mut extra = Map::new();
    extra.insert(String::from("failed_index"), json!(idx));
    extra.insert(String::from("failed_command_id"), json!(command_id));
    extra.insert(String::from("error"), json!(err.message()));
    outcomes.push(json!({
        "index": idx,
        "ok": false,
        "command_id": command_id,
        "error": err.message(),
        "code": err.code,
    }));
    extra.insert(String::from("atomic"), json!(false));
    extra.insert(String::from("completed"), json!(idx));
    extra.insert(String::from("results"), Value::Array(outcomes));
    errors::result_from_payload_with_extra(&err_payload, extra)
}

fn format_command_outcome_json(outcome: &CommandOutcome, dirty: bool) -> Value {
    let mut payload = json!({
        "command_id": outcome.command_id,
        "mutated": outcome.mutated,
        "message": outcome.message,
        "payload": outcome.payload,
        "dirty": dirty,
    });
    if !outcome.warnings.is_empty()
        && let Some(map) = payload.as_object_mut()
    {
        map.insert(String::from("warnings"), json!(outcome.warnings));
    }
    payload
}

fn execute_single_command(state: &mut McpServerState, command_id: &str, mut params: Value) -> Result<Value, EngineError> {
    let cancel = state.current_cancel_token();
    if cancel.load(Ordering::Acquire) {
        return Err(EngineError::with_code(ErrorCode::Cancelled, format!("command `{command_id}` cancelled")).with_retryable(true));
    }

    formats::sanitize_command_params(state, &mut params)?;

    if state.control_port().is_some() {
        return execute_remote_command(state, command_id, params).map_err(engine_error_from_payload);
    }

    if is_ui_catalog_command(command_id) {
        return Err(ui_command_requires_attach_error(command_id));
    }

    if registry().get(command_id).is_none() {
        let suggestions = suggest_command_ids(command_id);
        let hint = if suggestions.is_empty() {
            String::from("Call `command_list` to discover available engine and UI commands.")
        } else {
            format!("Did you mean: {}? Inspect schemas with `command_list({{\"command_id\":\"<id>\"}})`.", suggestions.join(", "))
        };
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("unknown command `{command_id}`"))
            .with_remediation(hint)
            .with_details(json!({ "command_id": command_id, "suggestions": suggestions })));
    }

    let (outcome, dirty) = state
        .mutate_active_session(|session| {
            let out = session.execute_with_caller(command_id, params, Caller::Mcp, &cancel)?;
            Ok::<_, EngineError>((out, session.is_dirty()))
        })
        .map_err(|mut err| {
            if err.code == ErrorCode::BadInput && err.remediation.is_none() {
                err.remediation =
                    Some(format!("Inspect expected fields via `command_list` (`{{\"command_id\":\"{command_id}\",\"include_schemas\":true}}`)."));
            }
            err
        })?;
    Ok(format_command_outcome_json(&outcome, dirty))
}

fn suggest_command_ids(raw: &str) -> Vec<String> {
    let normalized = raw.trim().replace('_', ".");
    curvebook_engine::cmd::fuzzy_suggest(&normalized, '.', registry().specs().map(|spec| spec.id), 3)
}

pub(crate) fn engine_error_from_payload(payload: StructuredErrorPayload) -> EngineError {
    let mut err = EngineError::with_code(payload.code, payload.message);
    err.retryable = payload.retryable;
    err.remediation = payload.remediation;
    err.details = payload.details;
    err
}

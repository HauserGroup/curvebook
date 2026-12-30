//! `doc_inspect` MCP tool handler and headless project/sheet summary formatting.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use curvebook_doc::{CiBound, ErrorCode, ProjectDocument, ResultCell, ResultScalarEntry, ResultTab, SheetId, SheetSection};
use curvebook_engine::Session;
use curvebook_engine::services::{inspect_project_summary, inspect_sheet_detail};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{MAX_TOOL_RESULT_WIRE_BYTES, McpServerState, ToolCallError, ToolCallResult, deserialize_args, trim_opt_non_empty};
use crate::errors::{self, StructuredErrorPayload};
use crate::live_inspect::{
    apply_live_sheet_inspect_filters, build_live_overview_summary, extract_upstream_dependencies, fetch_exported_result_sheet,
    finalize_non_analysis_sheet_inspect, normalize_live_section_name,
};
use crate::resources::{ResultSheetView, slice_preview_vec, slice_result_tabs_preview_with_opts};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InspectDetail {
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
    sections: Option<&BTreeSet<String>>,
    explicit_include_cells: Option<bool>,
    detail: InspectDetail,
    tab_id_present: bool,
    max_rows_present: bool,
    max_scalars_present: bool,
) -> Result<(), ToolCallError> {
    if tab_id_present && explicit_include_cells == Some(false) {
        return Err(ToolCallError::InvalidParams(String::from("`tab_id` cannot be combined with `include_cells: false`")));
    }
    let include_cells = explicit_include_cells.unwrap_or(false);
    let Some(sec) = section else {
        if explicit_include_cells.is_some() {
            return Err(ToolCallError::InvalidParams(String::from("`include_cells` applies only when inspecting a single sheet (`sheet_id`)")));
        }
        if tab_id_present {
            return Err(ToolCallError::InvalidParams(String::from("`tab_id` applies only when inspecting a single ResultSheet (`sheet_id`)")));
        }
        if max_rows_present {
            return Err(ToolCallError::InvalidParams(String::from(
                "`max_rows` applies only when inspecting a single DataSheet or ResultSheet (`sheet_id`)",
            )));
        }
        if max_scalars_present && sections.is_some_and(|secs| !secs.contains("analyses") && !secs.contains("variables")) {
            return Err(ToolCallError::InvalidParams(String::from(
                "`max_scalars` applies only when `sections` includes \"analyses\" or \"variables\"",
            )));
        }
        return Ok(());
    };
    if sections.is_some() {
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

pub(super) fn handle_doc_inspect(state: &mut McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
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
        validate_doc_inspect_target_params(
            None,
            sections.as_ref(),
            parsed.include_cells,
            detail,
            tab_id.is_some(),
            max_rows_present,
            max_scalars_present,
        )?;
    } else if tab_id.is_some() && parsed.include_cells == Some(false) {
        return Err(ToolCallError::InvalidParams(String::from("`tab_id` cannot be combined with `include_cells: false`")));
    }

    if let Some(port) = state.control_port() {
        if sheet_id.is_none() {
            let snapshot = match state.send_live_control("state.snapshot", json!({})) {
                Ok(v) => v,
                Err(payload) => return Ok(errors::result_from_payload(&payload)),
            };
            let doc_summary = match state.send_live_control("doc.inspect", json!({})) {
                Ok(v) => v,
                Err(payload) => return Ok(errors::result_from_payload(&payload)),
            };
            state.seed_live_inventory_hash(&doc_summary);
            let mut out = build_live_overview_summary(state, doc_summary, &snapshot, detail, sections.as_ref(), max_scalars);
            if let Some(obj) = out.as_object_mut() {
                obj.insert(String::from("mode"), Value::String(String::from("live_attach")));
                obj.insert(String::from("control_port"), json!(port));
                obj.insert(String::from("snapshot"), snapshot);
            }
            return encode_doc_inspect_result(out);
        }
        let target_id = sheet_id.unwrap_or_default();
        let fetch_cells = include_cells || detail == InspectDetail::Full || tab_id.is_some();
        let params = json!({
            "sheet_id": target_id,
            "include_cells": fetch_cells,
        });
        return match state.send_live_control("doc.inspect", params) {
            Ok(mut remote) => {
                let norm_sec = normalize_live_section_name(&remote);
                if !norm_sec.is_empty() {
                    validate_doc_inspect_target_params(
                        Some(&norm_sec),
                        sections.as_ref(),
                        parsed.include_cells,
                        detail,
                        tab_id.is_some(),
                        max_rows_present,
                        max_scalars_present,
                    )?;
                }
                if norm_sec == "analyses"
                    && let Some(parsed_rs) = fetch_exported_result_sheet(state, &target_id)
                {
                    let deps = extract_upstream_dependencies(&remote);
                    let view = ResultSheetView::from_exported(&parsed_rs);
                    let mut val = match format_result_sheet_inspect(&view, &deps, fetch_cells, detail, tab_id.as_deref(), max_rows, max_scalars) {
                        Ok(v) => v,
                        Err(err_payload) => return Ok(errors::result_from_payload(&err_payload)),
                    };
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert(String::from("mode"), Value::String(String::from("live_attach")));
                        obj.insert(String::from("control_port"), json!(port));
                    }
                    return encode_doc_inspect_result(val);
                }

                if let Err(err_payload) = apply_live_sheet_inspect_filters(&mut remote, fetch_cells, detail, tab_id.as_deref(), max_rows, max_scalars)
                {
                    return Ok(errors::result_from_payload(&err_payload));
                }
                if let Some(obj) = remote.as_object_mut() {
                    if !norm_sec.is_empty() {
                        finalize_non_analysis_sheet_inspect(obj, &norm_sec, fetch_cells, detail == InspectDetail::Full, max_rows);
                    }
                    obj.insert(String::from("mode"), Value::String(String::from("live_attach")));
                    obj.insert(String::from("control_port"), json!(port));
                }
                encode_doc_inspect_result(remote)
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
                format!("sheet '{}' not found; call `inspect_project` with no `sheet_id` to list valid sheet IDs", target.as_str()),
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
            sections.as_ref(),
            parsed.include_cells,
            detail,
            tab_id.is_some(),
            max_rows_present,
            max_scalars_present,
        )?;
        return inspect_single_sheet(doc, &target, include_cells, detail, tab_id.as_deref(), max_rows, max_scalars);
    }

    let summary = build_document_summary(state.session(), detail, sections.as_ref(), max_scalars);
    encode_doc_inspect_result(summary)
}

/// Maximum `cell_details` records listed per result sheet summary (`CB-1128`).
const MAX_SUMMARY_CELL_DETAILS: usize = 256;

/// Encode a `doc_inspect` result within the MCP wire budget.
///
/// An oversized inspection returns a `ResourceLimit` error that names the narrower requests
/// (`detail: "compact"`, `sections`, `sheet_id`, `max_scalars`, `max_rows`) instead of falling
/// through to the transport's generic oversized-response error (`CB-1128`).
fn encode_doc_inspect_result(value: Value) -> Result<ToolCallResult, ToolCallError> {
    if let Some(res) = ToolCallResult::ok_json_bounded(value, MAX_TOOL_RESULT_WIRE_BYTES, MAX_TOOL_RESULT_WIRE_BYTES)? {
        return Ok(res);
    }
    let payload = StructuredErrorPayload::new(
        ErrorCode::ResourceLimit,
        format!("doc_inspect response exceeds maximum MCP inline budget ({MAX_TOOL_RESULT_WIRE_BYTES} bytes wire)"),
    )
    .with_remediation(
        "Request less: pass `detail: \"compact\"`, limit `sections` (for example `[\"data\"]`), inspect one `sheet_id` at a time, or lower `max_scalars` / `max_rows`.",
    )
    .with_details(json!({ "max_wire_bytes": MAX_TOOL_RESULT_WIRE_BYTES }));
    Ok(errors::result_from_payload(&payload))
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
            format!("sheet '{}' not found; call `inspect_project` with no `sheet_id` to list valid sheet IDs", target.as_str()),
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
            encode_doc_inspect_result(service_detail)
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
            encode_doc_inspect_result(service_detail)
        }
        SheetSection::Analyses => {
            let Some(rs) = doc.result_sheet(target) else {
                return Ok(errors::result_from_code(ErrorCode::NotFound, format!("sheet '{}' not found", target.as_str())));
            };
            let deps = doc.upstream_dependencies(target);
            let view = ResultSheetView::from_sheet(rs);
            match format_result_sheet_inspect(&view, &deps, fetch_detail_cells, detail, tab_id, max_rows, max_scalars) {
                Ok(val) => encode_doc_inspect_result(val),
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
            encode_doc_inspect_result(service_detail)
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
            encode_doc_inspect_result(service_detail)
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
        let (variables, hooks) = collect_variables_and_hooks(doc, detail, max_scalars);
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

pub(crate) fn strip_empty_or_null(obj: &mut Map<String, Value>, keys: &[&str]) {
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

pub(crate) fn summarize_result_sheet_view(view: &ResultSheetView<'_>, deps: &[SheetId], detail: InspectDetail, max_scalars: usize) -> Value {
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
        // Cap per-cell detail records, so many result sheets with dense cell annotations cannot
        // blow the overview past the response budget (`CB-1128`).
        let (cell_details, cell_details_truncated) = slice_preview_vec(view.cell_details, MAX_SUMMARY_CELL_DETAILS);
        m.insert(String::from("cell_details"), json!(cell_details));
        if cell_details_truncated {
            m.insert(String::from("cell_details_count"), json!(view.cell_details.len()));
            m.insert(String::from("cell_details_truncated"), json!(true));
        }
    }
    if full_detail || !deps.is_empty() {
        m.insert(String::from("upstream_dependencies"), json!(deps));
    }
    if view.is_robust_cauchy {
        m.insert(String::from("inference_availability"), Value::String(String::from("NotApplicableInRobustMode")));
    }
    Value::Object(m)
}

fn collect_variables_and_hooks(doc: &ProjectDocument, detail: InspectDetail, max_scalars: usize) -> (Value, Vec<Value>) {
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
    let mut result_scalars_truncated = false;
    let mut hooks = Vec::new();
    for rs in &doc.result_sheets {
        total_result_scalars += rs.scalars.len();
        if !compact_detail {
            // `max_scalars` is the documented per-ResultSheet scalar cap; apply it here as well
            // as under `analyses[]`, so it bounds the overview (`CB-1128`).
            result_scalars_truncated |= rs.scalars.len() > max_scalars;
            for s in rs.scalars.iter().take(max_scalars) {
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
        if result_scalars_truncated {
            vars.insert(String::from("result_scalars_count"), json!(total_result_scalars));
            vars.insert(String::from("result_scalars_truncated"), json!(true));
        }
    }
    (Value::Object(vars), hooks)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::encode_doc_inspect_result;
    use crate::tools::MAX_TOOL_RESULT_WIRE_BYTES;

    #[test]
    fn oversized_doc_inspect_result_is_a_resource_limit_error_naming_narrower_requests() {
        // CB-1128: an oversized overview used to reach the transport's generic overflow error.
        let res = encode_doc_inspect_result(json!({ "blob": "x".repeat(MAX_TOOL_RESULT_WIRE_BYTES / 2) })).expect("encode");
        assert!(res.is_error);
        let sc = res.structured_content.as_ref().and_then(Value::as_object).expect("structured error");
        assert_eq!(sc.get("code"), Some(&json!("resource_limit")));
        let remediation = sc.get("remediation").and_then(Value::as_str).unwrap_or_default();
        assert!(remediation.contains("compact") && remediation.contains("sections"), "{remediation}");
        assert!(!encode_doc_inspect_result(json!({ "ok": true })).expect("encode small").is_error);
    }

    #[test]
    fn parse_bounded_limit_enforces_inclusive_bounds_and_default() {
        use super::parse_bounded_limit;

        assert_eq!(parse_bounded_limit(None, "max_rows", 100, 25).expect("default"), 25);
        assert_eq!(parse_bounded_limit(Some(1), "max_rows", 100, 25).expect("lower bound"), 1);
        assert_eq!(parse_bounded_limit(Some(100), "max_rows", 100, 25).expect("upper bound"), 100);
        assert!(parse_bounded_limit(Some(0), "max_rows", 100, 25).is_err(), "zero must be rejected");
        assert!(parse_bounded_limit(Some(101), "max_rows", 100, 25).is_err(), "above max must be rejected");
    }
}

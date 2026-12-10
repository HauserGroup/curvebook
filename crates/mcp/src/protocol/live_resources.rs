//! Live desktop `--control` MCP `resources/list` and `resources/read` adapters.

use curvebook_doc::ErrorCode;
use curvebook_engine::services::BoundedVecWriter;
use curvebook_platform::base64::decode_allowing_empty;
use serde_json::{Value, json};

use crate::errors::StructuredErrorPayload;
use crate::live_inspect::{
    build_live_resource_descriptors, extract_upstream_dependencies, fetch_exported_result_sheet, normalize_live_non_analysis_sheet_resource,
    normalize_live_section_name, remap_live_analysis_collection_keys,
};
use crate::resources::{ResourceContent, ResourceDescriptor, ResourceError, ResourceQuery, ResultSheetView};
use crate::tools::McpServerState;

pub(super) fn list_live_resources(state: &mut McpServerState) -> Result<Vec<ResourceDescriptor>, StructuredErrorPayload> {
    let snap = state.send_live_control("doc.inspect", json!({}))?;
    state.seed_live_inventory_hash(&snap);
    Ok(build_live_resource_descriptors(&snap))
}

fn summarize_live_fitted_curve_value(curve: &Value) -> Value {
    let Some(obj) = curve.as_object() else {
        return curve.clone();
    };
    let points_count = obj.get("points").and_then(Value::as_array).map_or(0, Vec::len);
    json!({
        "data_set_index": obj.get("data_set_index").cloned().unwrap_or(Value::Null),
        "equation_id": obj.get("equation_id").cloned().unwrap_or(Value::Null),
        "converged": obj.get("converged").cloned().unwrap_or(Value::Bool(false)),
        "ambiguous": obj.get("ambiguous").cloned().unwrap_or(Value::Bool(false)),
        "points_count": points_count,
        "points_omitted": true,
    })
}

fn apply_live_resource_query_to_json(val: &mut Value, id_str: &str, query: &ResourceQuery) -> Result<(), ResourceError> {
    let Some(obj) = val.as_object_mut() else {
        return Ok(());
    };
    let include_curves = query.include_curves.unwrap_or(!query.detail_summary);
    if !include_curves && let Some(Value::Array(curves)) = obj.get_mut("fitted_curves") {
        for curve in curves.iter_mut() {
            *curve = summarize_live_fitted_curve_value(curve);
        }
    }

    if let Some(row_cap) = query.max_rows
        && let Some(csv) = obj.get("csv_preview").and_then(Value::as_str).map(str::to_owned)
    {
        let (sliced, truncated) = curvebook_engine::services::truncate_csv_preview_records(&csv, row_cap);
        obj.insert(String::from("csv_preview"), Value::String(sliced));
        if truncated {
            obj.insert(String::from("csv_preview_truncated"), Value::Bool(true));
        }
    }

    let tabs_key = if obj.get("tabs_data").is_some_and(Value::is_array) {
        Some("tabs_data")
    } else if obj.get("tabs").is_some_and(Value::is_array) {
        Some("tabs")
    } else {
        None
    };

    if let Some(target_tab) = query.tab_id.as_deref() {
        let available: Vec<String> = tabs_key
            .and_then(|k| obj.get(k))
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(|t| t.get("id").and_then(Value::as_str).or_else(|| t.as_str()).map(str::to_owned)).collect())
            .unwrap_or_default();
        if !available.iter().any(|id| id == target_tab) {
            return Err(ResourceError::NotFound(format!(
                "tab_id '{target_tab}' not found on '{id_str}'; available tab_ids: {}",
                available.join(", ")
            )));
        }
        if let Some(k) = tabs_key
            && let Some(Value::Array(arr)) = obj.get_mut(k)
        {
            arr.retain(|t| t.get("id").and_then(Value::as_str).or_else(|| t.as_str()) == Some(target_tab));
        }
    }

    if let Some(row_cap) = query.max_rows
        && let Some(k) = tabs_key
        && let Some(Value::Array(arr)) = obj.get_mut(k)
    {
        let mut any_truncated = false;
        for tab in arr.iter_mut() {
            if let Some(tab_obj) = tab.as_object_mut() {
                let mut tab_truncated = false;
                let mut orig_rows = 0usize;
                if let Some(Value::Array(rows)) = tab_obj.get_mut("rows")
                    && rows.len() > row_cap
                {
                    orig_rows = rows.len();
                    rows.truncate(row_cap);
                    tab_truncated = true;
                    any_truncated = true;
                }
                if let Some(Value::Array(labels)) = tab_obj.get_mut("row_labels")
                    && labels.len() > row_cap
                {
                    labels.truncate(row_cap);
                }
                if tab_truncated {
                    tab_obj.insert(String::from("total_rows"), json!(orig_rows));
                    tab_obj.insert(String::from("truncated"), Value::Bool(true));
                }
            }
        }
        if any_truncated {
            obj.insert(String::from("tabs_truncated"), Value::Bool(true));
        }
    }

    Ok(())
}

pub(super) fn read_live_resource(state: &mut McpServerState, uri: &str) -> Result<Vec<ResourceContent>, ResourceError> {
    let trimmed = uri.trim();
    if let Some(sheet_raw) = trimmed.strip_prefix("sheet://") {
        let (id_part, query) = crate::resources::split_resource_query(sheet_raw)?;
        let id_str = id_part.trim();
        if id_str.is_empty() {
            return Err(ResourceError::InvalidUri(String::from("sheet:// URI requires a non-empty sheet id")));
        }
        let mut val = state
            .send_live_control("doc.inspect", json!({ "sheet_id": id_str, "include_cells": true }))
            .map_err(|err| map_live_resource_error(uri, &err))?;
        let norm_section = normalize_live_section_name(&val);
        crate::resources::validate_sheet_query_for_section(&norm_section, &query)?;
        let is_result = norm_section == "analyses";
        if is_result && let Some(parsed_rs) = fetch_exported_result_sheet(state, id_str) {
            if let Some(target_tab) = query.tab_id.as_deref()
                && !parsed_rs.tabs.iter().any(|t| t.id == target_tab)
            {
                let available: Vec<&str> = parsed_rs.tabs.iter().map(|t| t.id.as_str()).collect();
                return Err(ResourceError::NotFound(format!(
                    "tab_id '{target_tab}' not found on '{id_str}'; available tab_ids: {}",
                    available.join(", ")
                )));
            }
            let deps = extract_upstream_dependencies(&val);
            let view = ResultSheetView::from_exported(&parsed_rs);
            let out = crate::resources::format_result_sheet_as_sheet_resource(trimmed, &view, &deps, &query);
            let text = serde_json::to_string_pretty(&out).map_err(|err| ResourceError::Internal(format!("resource JSON serialize failed: {err}")))?;
            return Ok(vec![ResourceContent { uri: trimmed.to_owned(), mime_type: String::from("application/json"), text: Some(text), blob: None }]);
        }
        apply_live_resource_query_to_json(&mut val, id_str, &query)?;
        normalize_live_non_analysis_sheet_resource(&mut val, trimmed);
        if is_result && let Some(obj) = val.as_object_mut() {
            remap_live_analysis_collection_keys(obj);
        }
        let text = serde_json::to_string_pretty(&val).map_err(|err| ResourceError::Internal(format!("resource JSON serialize failed: {err}")))?;
        return Ok(vec![ResourceContent { uri: trimmed.to_owned(), mime_type: String::from("application/json"), text: Some(text), blob: None }]);
    }
    if let Some(result_raw) = trimmed.strip_prefix("result://") {
        let (id_part, query) = crate::resources::split_resource_query(result_raw)?;
        if query.format.is_some() {
            return Err(ResourceError::InvalidUri(String::from("`format` query parameter applies only to `graph://` resources")));
        }
        if query.dpi.is_some() {
            return Err(ResourceError::InvalidUri(String::from("`dpi` query parameter applies only to `graph://` resources")));
        }
        let id_str = id_part.trim();
        if id_str.is_empty() {
            return Err(ResourceError::InvalidUri(String::from("result:// URI requires a non-empty result sheet id")));
        }
        let exported = state
            .send_live_control("doc.export", json!({ "format": "json", "sheet_id": id_str, "pretty": true, "require_section": "results" }))
            .map_err(|err| map_live_resource_error(uri, &err))?;
        if let Some(section) = exported.get("section").and_then(Value::as_str)
            && !(section.eq_ignore_ascii_case("results") || section.eq_ignore_ascii_case("analyses"))
        {
            return Err(ResourceError::NotFound(format!("resource not found: {trimmed}")));
        }
        let b64 = exported
            .get("data_base64")
            .and_then(Value::as_str)
            .ok_or_else(|| ResourceError::Internal(String::from("live doc.export response missing data_base64")))?;
        let include_curves = query.include_curves.unwrap_or(!query.detail_summary);
        if include_curves && query.tab_id.is_none() && query.max_rows.is_none() {
            crate::resources::check_resource_base64_budget(trimmed, b64, crate::resources::RESULT_RESOURCE_REMEDIATION)?;
            let bytes = decode_allowing_empty(b64).map_err(|err| ResourceError::Internal(format!("invalid base64 in live doc.export: {err}")))?;
            let raw_text = String::from_utf8(bytes).map_err(|err| ResourceError::Internal(format!("UTF-8 decode failed: {err}")))?;
            crate::resources::check_resource_text_budget(trimmed, &raw_text, crate::resources::RESULT_RESOURCE_REMEDIATION)?;
            return Ok(vec![ResourceContent {
                uri: trimmed.to_owned(),
                mime_type: String::from("application/json"),
                text: Some(raw_text),
                blob: None,
            }]);
        }
        let bytes = decode_allowing_empty(b64).map_err(|err| ResourceError::Internal(format!("invalid base64 in live doc.export: {err}")))?;
        let raw_text = String::from_utf8(bytes).map_err(|err| ResourceError::Internal(format!("UTF-8 decode failed: {err}")))?;
        let mut parsed: Value =
            serde_json::from_str(&raw_text).map_err(|err| ResourceError::Internal(format!("live result JSON parse failed: {err}")))?;
        apply_live_resource_query_to_json(&mut parsed, id_str, &query)?;
        let mut writer = BoundedVecWriter::new(crate::formats::MAX_INLINE_EXPORT_BYTES);
        if let Err(err) = serde_json::to_writer(&mut writer, &parsed) {
            if writer.exceeded() {
                return Err(ResourceError::ResourceLimit {
                    message: format!(
                        "resource `{trimmed}` exceeds maximum inline resource budget of {} bytes",
                        crate::formats::MAX_INLINE_EXPORT_BYTES
                    ),
                    remediation: crate::resources::RESULT_RESOURCE_REMEDIATION.to_owned(),
                });
            }
            return Err(ResourceError::Internal(format!("resource JSON serialize failed: {err}")));
        }
        let filtered_text = String::from_utf8(writer.into_inner()).map_err(|err| ResourceError::Internal(format!("resource UTF-8 error: {err}")))?;
        crate::resources::check_resource_text_budget(trimmed, &filtered_text, crate::resources::RESULT_RESOURCE_REMEDIATION)?;
        return Ok(vec![ResourceContent {
            uri: trimmed.to_owned(),
            mime_type: String::from("application/json"),
            text: Some(filtered_text),
            blob: None,
        }]);
    }
    if let Some(graph_raw) = trimmed.strip_prefix("graph://") {
        let (id_part, query) = crate::resources::split_resource_query(graph_raw)?;
        let id_str = id_part.trim();
        if id_str.is_empty() {
            return Err(ResourceError::InvalidUri(String::from("graph:// URI requires a non-empty graph or layout sheet id")));
        }
        crate::resources::validate_graph_query(&query)?;
        let export_params = crate::resources::read_live_graph_resource_params(id_str, &query);
        let exported = state.send_live_control("doc.export", export_params).map_err(|err| map_live_resource_error(uri, &err))?;
        if let Some(section) = exported.get("section").and_then(Value::as_str)
            && !(section.eq_ignore_ascii_case("graphs") || section.eq_ignore_ascii_case("layouts"))
        {
            return Err(ResourceError::NotFound(format!("resource not found: {trimmed}")));
        }
        let b64 = exported
            .get("data_base64")
            .and_then(Value::as_str)
            .ok_or_else(|| ResourceError::Internal(String::from("live doc.export response missing data_base64")))?;
        crate::resources::check_resource_base64_budget(trimmed, b64, crate::resources::GRAPH_RESOURCE_REMEDIATION)?;
        return match query.format.unwrap_or(crate::resources::GraphResourceFormat::Png) {
            crate::resources::GraphResourceFormat::Png => {
                Ok(vec![ResourceContent { uri: trimmed.to_owned(), mime_type: String::from("image/png"), text: None, blob: Some(b64.to_owned()) }])
            }
            crate::resources::GraphResourceFormat::Svg => {
                let bytes = decode_allowing_empty(b64).map_err(|err| ResourceError::Internal(format!("invalid base64 in live doc.export: {err}")))?;
                crate::resources::check_resource_inline_bytes(trimmed, bytes.len(), crate::resources::GRAPH_RESOURCE_REMEDIATION)?;
                let svg = String::from_utf8(bytes).map_err(|err| ResourceError::Internal(format!("SVG UTF-8 decode failed: {err}")))?;
                crate::resources::check_resource_text_budget(trimmed, &svg, crate::resources::GRAPH_RESOURCE_REMEDIATION)?;
                Ok(vec![ResourceContent { uri: trimmed.to_owned(), mime_type: String::from("image/svg+xml"), text: Some(svg), blob: None }])
            }
        };
    }
    Err(ResourceError::InvalidUri(format!("unsupported resource URI scheme '{trimmed}'; expected sheet://<id>, result://<id>, or graph://<id>")))
}

fn map_live_resource_error(uri: &str, err: &StructuredErrorPayload) -> ResourceError {
    if err.code == ErrorCode::NotFound || err.message.contains("not found") {
        ResourceError::NotFound(format!("resource not found: {uri}"))
    } else if err.code == ErrorCode::ResourceLimit {
        ResourceError::ResourceLimit {
            message: err.message.clone(),
            remediation: err
                .remediation
                .clone()
                .unwrap_or_else(|| String::from("Narrow the resource query parameters or use the `export` tool with `output_path`.")),
        }
    } else {
        ResourceError::Internal(err.message.clone())
    }
}

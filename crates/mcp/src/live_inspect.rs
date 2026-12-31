//! Shared live-desktop `--control` `doc.inspect` / `doc.export` JSON adapter.
//!
//! Normalizes the desktop control server's raw wire JSON (`cols`, `linked_regions_entries`,
//! `constants_entries`, `tabs_data`, `scalars_data`, `checklist_entries`, `"results"` section,
//! `spec_kind`, `items`, `width_pt`/`height_pt`) into the canonical MCP schemas consumed by
//! `doc_inspect`, `resources/list`, and `resources/read` without altering the `--control` wire
//! contract (`CB-367`).

use std::collections::BTreeSet;

use curvebook_doc::{ErrorCode, SheetId};
use serde_json::{Map, Value, json};

use crate::errors::StructuredErrorPayload;
use crate::resources::{ExportedResultSheet, ResourceDescriptor, ResultSheetView};
use crate::tools::McpServerState;
use crate::tools::inspect::{InspectDetail, strip_empty_or_null, summarize_result_sheet_view};

/// Normalize a live control `section` field (`"results"` -> `"analyses"`, ASCII-lowercased).
#[must_use]
pub(crate) fn normalize_live_section_name(val: &Value) -> String {
    let lower = val.get("section").and_then(Value::as_str).map(str::to_ascii_lowercase).unwrap_or_default();
    if lower == "results" { String::from("analyses") } else { lower }
}

/// Extract canonical [`SheetId`] upstream dependencies from a live `doc.inspect` JSON object.
#[must_use]
pub(crate) fn extract_upstream_dependencies(val: &Value) -> Vec<SheetId> {
    val.get("upstream_dependencies")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(SheetId::new).collect())
        .unwrap_or_default()
}

/// Fetch and deserialize an [`ExportedResultSheet`] over live control `doc.export` (`format=json`).
pub(crate) fn fetch_exported_result_sheet(state: &mut McpServerState, sheet_id: &str) -> Option<ExportedResultSheet> {
    if sheet_id.is_empty() {
        return None;
    }
    let exported = state.send_live_control("doc.export", json!({ "format": "json", "sheet_id": sheet_id, "pretty": false })).ok()?;
    let b64 = exported.get("data_base64").and_then(Value::as_str)?;
    let bytes = curvebook_platform::base64::decode_allowing_empty(b64).ok()?;
    serde_json::from_slice::<ExportedResultSheet>(&bytes).ok()
}

/// Rename live desktop analysis collection keys (`tabs_data`, `scalars_data`, `checklist_entries`)
/// onto canonical MCP `tabs` / `scalars` / `checklist` fields.
pub(crate) fn remap_live_analysis_collection_keys(obj: &mut Map<String, Value>) {
    if let Some(tabs_data) = obj.remove("tabs_data") {
        obj.insert(String::from("tabs"), tabs_data);
    }
    if let Some(scalars_data) = obj.remove("scalars_data") {
        obj.insert(String::from("scalars"), scalars_data);
    }
    if let Some(checklist_entries) = obj.remove("checklist_entries") {
        obj.insert(String::from("checklist"), checklist_entries);
    }
}

/// Build MCP `resources/list` descriptors from a raw live `doc.inspect` overview snapshot.
#[must_use]
pub(crate) fn build_live_resource_descriptors(snap: &Value) -> Vec<ResourceDescriptor> {
    fn json_array<'a>(v: &'a Value, key: &str) -> &'a [Value] {
        v.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
    }
    fn json_str<'a>(v: &'a Value, key: &str, fallback: &'a str) -> &'a str {
        v.get(key).and_then(Value::as_str).unwrap_or(fallback)
    }
    fn json_u64(v: &Value, key: &str) -> u64 {
        v.get(key).and_then(Value::as_u64).unwrap_or(0)
    }

    let mut out = Vec::new();
    for ds in json_array(snap, "data_sheets") {
        let id = json_str(ds, "id", "");
        let title = json_str(ds, "title", id);
        if !id.is_empty() {
            let cols = ds.get("columns").or_else(|| ds.get("cols")).and_then(Value::as_u64).unwrap_or(0);
            out.push(ResourceDescriptor {
                uri: crate::resources::resource_uri("sheet", id),
                name: title.to_owned(),
                title: Some(title.to_owned()),
                description: format!("{title} (DataSheet: {}, {}x{cols})", json_str(ds, "kind", "data"), json_u64(ds, "rows")),
                mime_type: String::from("application/json"),
            });
        }
    }
    for info in json_array(snap, "info_sheets") {
        let id = json_str(info, "id", "");
        let title = json_str(info, "title", id);
        if !id.is_empty() {
            out.push(ResourceDescriptor {
                uri: crate::resources::resource_uri("sheet", id),
                name: title.to_owned(),
                title: Some(title.to_owned()),
                description: format!("{title} (InfoSheet, {} constant(s))", json_u64(info, "constants")),
                mime_type: String::from("application/json"),
            });
        }
    }
    for rs in json_array(snap, "result_sheets") {
        let id = json_str(rs, "id", "");
        let title = json_str(rs, "title", id);
        if !id.is_empty() {
            let tabs = rs.get("tabs_count").or_else(|| rs.get("tabs")).and_then(Value::as_u64).unwrap_or(0);
            out.push(ResourceDescriptor {
                uri: crate::resources::resource_uri("sheet", id),
                name: title.to_owned(),
                title: Some(title.to_owned()),
                description: format!("{title} (ResultSheet, {tabs} tab(s))"),
                mime_type: String::from("application/json"),
            });
            out.push(ResourceDescriptor {
                uri: crate::resources::resource_uri("result", id),
                name: format!("{title} JSON Export"),
                title: Some(format!("{title} (Result JSON)")),
                description: format!("{title} (ResultSheet JSON export)"),
                mime_type: String::from("application/json"),
            });
        }
    }
    for gs in json_array(snap, "graph_sheets") {
        let id = json_str(gs, "id", "");
        let title = json_str(gs, "title", id);
        if !id.is_empty() {
            let kind = gs.get("spec_kind").or_else(|| gs.get("kind")).and_then(Value::as_str).unwrap_or("Graph");
            out.push(ResourceDescriptor {
                uri: crate::resources::resource_uri("sheet", id),
                name: title.to_owned(),
                title: Some(title.to_owned()),
                description: format!("{title} (GraphSheet, {kind})"),
                mime_type: String::from("application/json"),
            });
            out.push(ResourceDescriptor {
                uri: crate::resources::resource_uri("graph", id),
                name: format!("{title} (Graph)"),
                title: Some(format!("{title} (Rendered Image)")),
                description: format!("Rendered graph image for '{id}' (supports ?format=png|svg&dpi=18..600)"),
                mime_type: String::from("image/png"),
            });
        }
    }
    for ls in json_array(snap, "layout_sheets") {
        let id = json_str(ls, "id", "");
        let title = json_str(ls, "title", id);
        if !id.is_empty() {
            let items = ls.get("items_count").or_else(|| ls.get("items")).and_then(Value::as_u64).unwrap_or(0);
            out.push(ResourceDescriptor {
                uri: crate::resources::resource_uri("sheet", id),
                name: title.to_owned(),
                title: Some(title.to_owned()),
                description: format!("{title} (LayoutSheet, {items} item(s))"),
                mime_type: String::from("application/json"),
            });
            out.push(ResourceDescriptor {
                uri: crate::resources::resource_uri("graph", id),
                name: format!("{title} (Layout)"),
                title: Some(format!("{title} (Rendered Image)")),
                description: format!("Rendered layout image for '{id}' ({items} item(s); supports ?format=png|svg&dpi=18..600)"),
                mime_type: String::from("image/png"),
            });
        }
    }
    out
}

/// Normalize a raw live `doc.inspect` project overview + `state.snapshot` into the canonical
/// headless `doc_inspect` overview schema.
pub(crate) fn build_live_overview_summary(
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
            // `CB-640`: Compact overviews never need dense curve/tab payloads or scalar previews;
            // use the live snapshot summary directly to avoid O(R) synchronous `doc.export` RPCs.
            if !compact_detail {
                let rid = entry.get("id").and_then(Value::as_str).unwrap_or("");
                if let Some(parsed_rs) = fetch_exported_result_sheet(state, rid) {
                    let view = ResultSheetView::from_exported(&parsed_rs);
                    let deps = extract_upstream_dependencies(entry);
                    analyses_list.push(summarize_result_sheet_view(&view, &deps, detail, max_scalars));
                    exported_analyses.push(parsed_rs);
                    continue;
                }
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
        && let Some(vars) = build_live_variables_value(src, &exported_analyses, &raw_results, detail, max_scalars)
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

fn normalize_non_analysis_common_wire_keys(obj: &mut Map<String, Value>, section: &str) {
    match section {
        "data" => {
            obj.remove("cols");
        }
        "graphs" => {
            obj.remove("width_pt");
            obj.remove("height_pt");
        }
        "layouts" => {
            obj.remove("items");
            obj.remove("width_pt");
            obj.remove("height_pt");
        }
        _ => {}
    }
}

/// Normalize a non-analysis (`data`/`info`/`graphs`/`layouts`) single-sheet JSON payload for
/// `doc_inspect` (shared between live-attach and headless `inspect_sheet_detail`).
pub(crate) fn finalize_non_analysis_sheet_inspect(
    obj: &mut Map<String, Value>,
    section: &str,
    fetch_detail_cells: bool,
    full_detail: bool,
    max_rows: usize,
) {
    obj.insert(String::from("section"), Value::String(section.to_owned()));
    normalize_non_analysis_common_wire_keys(obj, section);
    match section {
        "data" => {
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
                    let (sliced, was_truncated) = curvebook_engine::services::truncate_csv_preview_records(&csv, max_rows);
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
            if !fetch_detail_cells {
                for key in ["spec", "exact_values", "exact_values_truncated", "omissions", "signed_comparisons"] {
                    obj.remove(key);
                }
            }
            if !full_detail {
                strip_empty_or_null(
                    obj,
                    &["primary_source_sheet_id", "upstream_dependencies", "empty_view_reason", "comparison_unavailable_reason", "caption"],
                );
            }
        }
        "layouts" => {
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

/// Normalize a raw live `doc.inspect` single-sheet response into the canonical `sheet://<id>`
/// resource schema for non-analysis sections.
pub(crate) fn normalize_live_non_analysis_sheet_resource(val: &mut Value, uri: &str) {
    let section = normalize_live_section_name(val);
    let Some(obj) = val.as_object_mut() else {
        return;
    };
    obj.insert(String::from("uri"), Value::String(uri.to_owned()));
    if !section.is_empty() {
        obj.insert(String::from("section"), Value::String(section.clone()));
    }
    normalize_non_analysis_common_wire_keys(obj, &section);
    match section.as_str() {
        "data" => {
            if let Some(entries) = obj.remove("linked_regions_entries") {
                obj.insert(String::from("linked_regions"), entries);
            } else if obj.get("linked_regions").is_some_and(Value::is_u64) {
                obj.insert(String::from("linked_regions"), json!([]));
            }
        }
        "info" => {
            if let Some(entries) = obj.remove("constants_entries") {
                obj.insert(String::from("constants"), entries);
            }
        }
        "graphs" => {
            for key in [
                "kind",
                "spec_kind",
                "primary_source_sheet_id",
                "series_count",
                "annotations_count",
                "comparisons_count",
                "series_summary",
                "accessible_overview",
                "caption",
                "is_empty_view",
                "empty_view_reason",
                "units",
                "omissions",
                "signed_comparisons",
                "comparison_unavailable_reason",
                "exact_values",
                "exact_values_truncated",
            ] {
                obj.remove(key);
            }
        }
        "layouts" => {
            for key in ["width", "height", "unit", "orientation", "items_count"] {
                obj.remove(key);
            }
        }
        _ => {}
    }
}

/// Apply `doc_inspect` fallback filtering (`tab_id`, `max_rows`, `max_scalars`, `detail`) to a
/// raw live `doc.inspect` single-sheet response when `doc.export` JSON is unavailable.
pub(crate) fn apply_live_sheet_inspect_filters(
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
        let (sliced, was_truncated) = curvebook_engine::services::truncate_csv_preview_records(&csv, max_rows);
        obj.insert(String::from("csv_preview"), Value::String(sliced));
        if was_truncated {
            obj.insert(String::from("csv_preview_truncated"), Value::Bool(true));
        }
    }

    remap_live_analysis_collection_keys(obj);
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
    max_scalars: usize,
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
    let mut result_scalars_truncated = false;
    for rs in exported_analyses {
        total_result_scalars += rs.scalars.len();
        if !compact_detail {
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
    }
    if exported_analyses.is_empty() {
        for entry in raw_results {
            if let Some(sc) = entry.get("scalars").and_then(Value::as_u64) {
                total_result_scalars += sc as usize;
            } else if let Some(arr) = entry.get("scalars").and_then(Value::as_array) {
                total_result_scalars += arr.len();
                if !compact_detail {
                    result_scalars_truncated |= arr.len() > max_scalars;
                    let rid = entry.get("id").and_then(Value::as_str).unwrap_or("");
                    for s in arr.iter().take(max_scalars) {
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
        if result_scalars_truncated {
            vars.insert(String::from("result_scalars_count"), json!(total_result_scalars));
            vars.insert(String::from("result_scalars_truncated"), json!(true));
        }
    }
    Some(Value::Object(vars))
}

fn normalize_live_result_summary_fallback(entry: &Value, detail: InspectDetail, max_scalars: usize) -> Value {
    let full_detail = detail == InspectDetail::Full;
    let compact_detail = detail == InspectDetail::Compact;
    let mut m = Map::new();
    m.insert(String::from("section"), json!("analyses"));
    if let Some(obj) = entry.as_object() {
        for key in ["id", "title"] {
            if let Some(v) = obj.get(key) {
                m.insert(String::from(key), v.clone());
            }
        }
        m.insert(String::from("source_sheet_id"), obj.get("source_sheet_id").cloned().unwrap_or(Value::Null));
        let selected_ds = obj.get("selected_data_sets").cloned().unwrap_or_else(|| json!([]));
        if full_detail || selected_ds.as_array().is_some_and(|a| !a.is_empty()) {
            m.insert(String::from("selected_data_sets"), selected_ds);
        }
        if let Some(v) = obj.get("status") {
            m.insert(String::from("status"), v.clone());
        }
        let has_analyzable = obj.get("has_analyzable_data").and_then(Value::as_bool).unwrap_or(false);
        if full_detail || has_analyzable {
            m.insert(String::from("has_analyzable_data"), json!(has_analyzable));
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
            } else if sc as usize > max_scalars {
                m.insert(String::from("scalars_truncated"), json!(true));
            }
        }
        let pairwise_count = obj.get("pairwise_comparisons_count").and_then(Value::as_u64).unwrap_or(0);
        if full_detail || pairwise_count > 0 {
            m.insert(String::from("pairwise_comparisons_count"), json!(pairwise_count));
        }
        let curves_count = obj.get("fitted_curves_count").and_then(Value::as_u64).unwrap_or(0);
        if full_detail || curves_count > 0 {
            m.insert(String::from("fitted_curves_count"), json!(curves_count));
        }
        let chk_count = obj.get("checklist_count").or_else(|| obj.get("checklist")).and_then(Value::as_u64).unwrap_or(0);
        m.insert(String::from("checklist_count"), json!(chk_count));
        if let Some(cd) = obj.get("cell_details")
            && cd.as_object().is_some_and(|o| !o.is_empty())
        {
            m.insert(String::from("cell_details"), cd.clone());
        }
        let deps = obj.get("upstream_dependencies").cloned().unwrap_or_else(|| json!([]));
        if full_detail || deps.as_array().is_some_and(|a| !a.is_empty()) {
            m.insert(String::from("upstream_dependencies"), deps);
        }
        if let Some(inf) = obj.get("inference_availability") {
            m.insert(String::from("inference_availability"), inf.clone());
        }
    }
    Value::Object(m)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        apply_live_sheet_inspect_filters, build_live_resource_descriptors, finalize_non_analysis_sheet_inspect,
        normalize_live_non_analysis_sheet_resource, normalize_live_section_name,
    };
    use crate::tools::inspect::InspectDetail;

    #[test]
    fn normalize_live_section_name_maps_results_to_analyses() {
        assert_eq!(normalize_live_section_name(&json!({ "section": "Results" })), "analyses");
        assert_eq!(normalize_live_section_name(&json!({ "section": "DATA" })), "data");
        assert_eq!(normalize_live_section_name(&json!({})), "");
    }

    #[test]
    fn build_live_resource_descriptors_covers_all_sections_and_prefers_columns_over_cols() {
        let snap = json!({
            "data_sheets": [{ "id": "xy-1", "title": "Dose", "kind": "Xy", "rows": 8, "cols": 3 }],
            "info_sheets": [{ "id": "info-1", "title": "Notes", "constants": 2 }],
            "result_sheets": [{ "id": "res-1", "title": "Fit", "tabs": 2 }],
            "graph_sheets": [{ "id": "g-1", "title": "Curve", "kind": "Xy" }],
            "layout_sheets": [{ "id": "l-1", "title": "Fig 1", "items": 1 }]
        });
        let descriptors = build_live_resource_descriptors(&snap);
        let uris: Vec<&str> = descriptors.iter().map(|d| d.uri.as_str()).collect();
        assert_eq!(
            uris,
            vec!["sheet://xy-1", "sheet://info-1", "sheet://res-1", "result://res-1", "sheet://g-1", "graph://g-1", "sheet://l-1", "graph://l-1"]
        );
        assert!(descriptors[0].description.contains("8x3"), "desc: {}", descriptors[0].description);
    }

    #[test]
    fn non_analysis_normalization_aligns_resource_and_inspect_wire_keys() {
        let mut data_res = json!({
            "section": "Data",
            "id": "d1",
            "cols": 2,
            "columns": 2,
            "linked_regions": 1,
            "linked_regions_entries": [{ "start_row": 0 }]
        });
        normalize_live_non_analysis_sheet_resource(&mut data_res, "sheet://d1");
        assert_eq!(data_res["uri"], "sheet://d1");
        assert_eq!(data_res["section"], "data");
        assert!(data_res.get("cols").is_none());
        assert_eq!(data_res["linked_regions"], json!([{ "start_row": 0 }]));

        let mut graph_inspect = json!({
            "section": "Graphs",
            "id": "g1",
            "spec_kind": "Xy",
            "width_pt": 360.0,
            "height_pt": 240.0,
            "spec": { "title": "Plot" },
            "upstream_dependencies": []
        });
        finalize_non_analysis_sheet_inspect(graph_inspect.as_object_mut().expect("graph object"), "graphs", false, false, 10);
        assert_eq!(graph_inspect["kind"], "Xy");
        assert!(graph_inspect.get("width_pt").is_none());
        assert!(graph_inspect.get("spec").is_none());
        assert!(graph_inspect.get("upstream_dependencies").is_none());
    }

    #[test]
    fn apply_live_sheet_inspect_filters_remaps_analysis_collections_and_truncates() {
        let mut raw = json!({
            "section": "results",
            "id": "res-1",
            "tabs_data": [
                { "id": "summary", "rows": [[1], [2], [3]], "row_labels": ["a", "b", "c"] },
                { "id": "diag", "rows": [[9]] }
            ],
            "scalars_data": [{ "key": "a" }, { "key": "b" }, { "key": "c" }],
            "checklist_entries": [{ "id": "ok" }]
        });
        apply_live_sheet_inspect_filters(&mut raw, true, InspectDetail::Standard, Some("summary"), 2, 2).expect("filter ok");
        assert!(raw.get("tabs_data").is_none());
        assert_eq!(raw["tabs_count"], json!(2));
        assert_eq!(raw["tab_ids"], json!(["summary", "diag"]));
        assert_eq!(raw["tabs"].as_array().map(Vec::len), Some(1));
        assert_eq!(raw["tabs"][0]["rows"].as_array().map(Vec::len), Some(2));
        assert_eq!(raw["tabs"][0]["row_labels"].as_array().map(Vec::len), Some(2));
        assert_eq!(raw["tabs_truncated"], json!(true));
        assert_eq!(raw["scalars_count"], json!(3));
        assert_eq!(raw["scalars"].as_array().map(Vec::len), Some(2));
        assert_eq!(raw["scalars_truncated"], json!(true));
        assert_eq!(raw["checklist"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn cb_640_compact_live_overview_skips_per_result_export_rpcs() {
        let mut state = crate::tools::McpServerState::new();
        let snap = json!({
            "schema_version": 11,
            "title": "Live Demo",
            "data_sheets": [{ "id": "d1", "title": "Data 1", "kind": "Xy", "rows": 5, "cols": 2 }],
            "result_sheets": [
                { "id": "r1", "title": "Fit 1", "source_sheet_id": "d1", "status": "UpToDate", "tabs": 2, "scalars": 4, "checklist": 1 },
                { "id": "r2", "title": "Fit 2", "source_sheet_id": "d1", "status": "UpToDate", "tabs": 1, "scalars": 3, "checklist": 0 }
            ]
        });
        let out = super::build_live_overview_summary(&mut state, snap.clone(), &snap, InspectDetail::Compact, None, 25);
        let analyses = out.get("analyses").and_then(serde_json::Value::as_array).expect("analyses array");
        assert_eq!(analyses.len(), 2);
        assert_eq!(analyses[0]["id"], json!("r1"));
        assert_eq!(analyses[0]["scalars_count"], json!(4));
        assert!(analyses[0].get("scalars").is_none());
        assert_eq!(out["variables"]["result_scalars_count"], json!(7));
    }
}

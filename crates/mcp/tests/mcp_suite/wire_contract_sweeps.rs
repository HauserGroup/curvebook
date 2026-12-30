//! Strict MCP wire-contract sweeps:
//! 1. Unknown-key rejection across EVERY MCP tool (core, progressive GUI, and all per-command
//!    toolsets) with both bare unknown-key payloads and unknown keys alongside required fields.
//! 2. Invalid-enum rejection across EVERY schema-declared enum property in EVERY MCP tool.

use std::collections::BTreeSet;

use curvebook_engine::cmd::CommandGroup;
use curvebook_mcp::{
    MCP_PROTOCOL_VERSION, META_PROTOCOL_VERSION, McpServerState, ToolCallError, call_tool, dispatch_json_value, list_tools_for_state,
};
use serde_json::{Map, Value, json};

use super::common::{RecordingGuiHost, TestResult, call_ok_json};

const UNKNOWN_KEY: &str = "__unknown_mcp_wire_key_probe__";
const UNKNOWN_NESTED_KEY: &str = "__unknown_mcp_nested_key_probe__";
const INVALID_ENUM_SENTINEL: &str = "__invalid_mcp_enum_probe__";

fn make_full_surface_state() -> Result<McpServerState, String> {
    let (host, _calls, _next_err, _) = RecordingGuiHost::with_controls();
    let mut state = McpServerState::with_gui_host(Box::new(host));
    let groups: Vec<&str> = CommandGroup::all().iter().map(|g| g.as_str()).collect();
    call_ok_json(&mut state, "enable_toolset", json!({ "groups": groups }))?;
    call_ok_json(&mut state, "enable_toolset", json!({ "group": "gui" }))?;
    // Seed basic sheets so commands whose `enabled` predicate requires data/MV/graph sheets are active.
    for (cmd_id, params) in [
        ("sheet.createData", json!({ "sheet_id": "xy-1", "title": "XY", "kind": "xy", "cols": 2, "rows": 4 })),
        ("sheet.createData", json!({ "sheet_id": "col-1", "title": "Col", "kind": "column", "cols": 2, "rows": 4 })),
        (
            "sheet.createData",
            json!({
                "sheet_id": "mv-1",
                "title": "MV",
                "kind": "multiple_variables",
                "cols": 2,
                "rows": 3,
                "variables": [
                    { "title": "Cohort", "role": "Categorical" },
                    { "title": "Score", "role": "Continuous" }
                ]
            }),
        ),
        ("sheet.createData", json!({ "sheet_id": "nested-1", "title": "Nested", "kind": "nested", "cols": 2, "rows": 3, "replicates": 2 })),
        ("graph.create", json!({ "sheet_id": "gr-1", "data_sheet_id": "col-1", "kind": "column" })),
        ("layout.create", json!({ "sheet_id": "lay-1", "title": "Layout 1" })),
        ("project.createCheckpoint", json!({ "name": "cp-1" })),
        ("sheet.rename", json!({ "sheet_id": "col-1", "title": "Col 2" })),
        ("edit.undo", json!({})),
    ] {
        call_ok_json(&mut state, "command_run", json!({ "command_id": cmd_id, "params": params }))?;
    }
    Ok(state)
}

fn assert_mcp_rejected(state: &mut McpServerState, tool_name: &str, args: Value, context: &str) -> Result<(), String> {
    match call_tool(state, tool_name, args) {
        Err(ToolCallError::InvalidParams(_)) => Ok(()),
        Err(other) => Err(format!("tool `{tool_name}` ({context}) returned unexpected error variant: {other:?}")),
        Ok(res) => {
            if !res.is_error {
                return Err(format!("tool `{tool_name}` ({context}) unexpectedly succeeded: {:?}", res.structured_content));
            }
            if let Some(sc) = &res.structured_content
                && let Some(msg) = sc.get("message").and_then(Value::as_str)
                && msg.contains("recovered from internal panic")
            {
                return Err(format!("tool `{tool_name}` ({context}) panicked: {msg}"));
            }
            Ok(())
        }
    }
}

fn synthesize_minimal_value(schema: &Value, depth: usize) -> Value {
    if depth > 10 {
        return Value::Null;
    }
    let Some(obj) = schema.as_object() else {
        return Value::Null;
    };
    if let Some(Value::Array(variants)) = obj.get("enum")
        && let Some(first) = variants.first()
    {
        return first.clone();
    }
    if let Some(c) = obj.get("const") {
        return c.clone();
    }
    for comb in ["oneOf", "anyOf"] {
        if let Some(Value::Array(alts)) = obj.get(comb) {
            for alt in alts {
                if alt.get("type").and_then(Value::as_str) != Some("null") {
                    return synthesize_minimal_value(alt, depth + 1);
                }
            }
        }
    }
    let primary_type = match obj.get("type") {
        Some(Value::String(s)) => Some(s.as_str()),
        Some(Value::Array(arr)) => arr.iter().filter_map(Value::as_str).find(|t| *t != "null"),
        _ => None,
    };
    match primary_type {
        Some("string") => json!("probe"),
        Some("boolean") => json!(false),
        Some("integer") => json!(obj.get("minimum").and_then(Value::as_i64).unwrap_or(0).max(0)),
        Some("number") => {
            let min = obj.get("minimum").and_then(Value::as_f64).unwrap_or(0.0);
            json!(if min > 0.0 { min } else { 1.0 })
        }
        Some("array") => {
            let min_items = obj.get("minItems").and_then(Value::as_u64).unwrap_or(0) as usize;
            if min_items == 0 {
                json!([])
            } else {
                let item = obj.get("items").map_or(Value::Null, |it| synthesize_minimal_value(it, depth + 1));
                Value::Array(vec![item; min_items.min(2)])
            }
        }
        Some("object") => synthesize_required_object(obj, depth + 1),
        _ => {
            if obj.contains_key("properties") {
                synthesize_required_object(obj, depth + 1)
            } else {
                Value::Null
            }
        }
    }
}

fn synthesize_required_object(obj: &Map<String, Value>, depth: usize) -> Value {
    let mut map = Map::new();
    let props = obj.get("properties").and_then(Value::as_object);
    if let Some(Value::Array(req)) = obj.get("required") {
        for key in req.iter().filter_map(Value::as_str) {
            let val = props.and_then(|p| p.get(key)).map_or_else(|| json!("probe"), |s| synthesize_minimal_value(s, depth + 1));
            map.insert(key.to_owned(), val);
        }
    }
    Value::Object(map)
}

fn is_closed_object_schema(obj: &Map<String, Value>) -> bool {
    if obj.get("additionalProperties") == Some(&Value::Bool(false)) {
        return true;
    }
    obj.get("properties").is_some_and(Value::is_object) && obj.get("additionalProperties").is_none()
}

fn schema_has_string_enum(schema: &Value) -> bool {
    let Some(obj) = schema.as_object() else {
        return false;
    };
    if let Some(Value::Array(variants)) = obj.get("enum")
        && variants.iter().any(Value::is_string)
    {
        return true;
    }
    if obj.get("const").is_some_and(Value::is_string) {
        return true;
    }
    for comb in ["anyOf", "oneOf"] {
        if let Some(Value::Array(alts)) = obj.get(comb)
            && alts.iter().any(schema_has_string_enum)
        {
            return true;
        }
    }
    false
}

fn collect_enum_probes(schema: &Value, prefix: &mut Vec<String>, out: &mut Vec<Vec<String>>, depth: usize) {
    if depth > 10 {
        return;
    }
    let Some(obj) = schema.as_object() else {
        return;
    };
    if let Some(Value::Object(props)) = obj.get("properties") {
        for (k, prop_schema) in props {
            prefix.push(k.clone());
            if schema_has_string_enum(prop_schema) {
                out.push(prefix.clone());
            } else {
                collect_enum_probes(prop_schema, prefix, out, depth + 1);
            }
            prefix.pop();
        }
    }
    for comb in ["anyOf", "oneOf"] {
        if let Some(Value::Array(alts)) = obj.get(comb) {
            for alt in alts {
                if alt.get("properties").is_some() {
                    collect_enum_probes(alt, prefix, out, depth + 1);
                }
            }
        }
    }
}

fn build_payload_at_path(root_schema: &Value, path: &[String], leaf_value: Value) -> Value {
    fn recurse(schema: &Value, path: &[String], leaf_value: Value, depth: usize) -> Value {
        let Some(obj) = schema.as_object() else {
            return leaf_value;
        };
        if path.is_empty() {
            return leaf_value;
        }
        let effective_obj = if obj.get("properties").and_then(Value::as_object).is_some_and(|p| p.contains_key(&path[0])) {
            obj
        } else {
            let mut found = None;
            for comb in ["anyOf", "oneOf"] {
                if let Some(Value::Array(alts)) = obj.get(comb) {
                    for alt in alts {
                        if let Some(alt_obj) = alt.as_object()
                            && alt_obj.get("properties").and_then(Value::as_object).is_some_and(|p| p.contains_key(&path[0]))
                        {
                            found = Some(alt_obj);
                            break;
                        }
                    }
                }
            }
            found.unwrap_or(obj)
        };
        let mut base = match synthesize_required_object(effective_obj, depth + 1) {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        let key = &path[0];
        let child_val = if path.len() == 1 {
            leaf_value
        } else if let Some(child_schema) = effective_obj.get("properties").and_then(Value::as_object).and_then(|p| p.get(key)) {
            recurse(child_schema, &path[1..], leaf_value, depth + 1)
        } else {
            leaf_value
        };
        base.insert(key.clone(), child_val);
        Value::Object(base)
    }
    recurse(root_schema, path, leaf_value, 0)
}

#[test]
fn mcp_all_tools_reject_unknown_keys() -> TestResult {
    let mut state = make_full_surface_state()?;
    let tools = list_tools_for_state(&state);
    assert!(tools.len() >= 130, "expected full MCP surface (core + gui + all engine toolsets), got {}", tools.len());

    let mut checked = BTreeSet::new();
    let mut nested_checks = 0usize;

    for tool in &tools {
        let Some(root_obj) = tool.input_schema.as_object() else {
            return Err(format!("MCP tool `{}` input_schema is not an object", tool.name));
        };
        if is_closed_object_schema(root_obj) {
            let mut bare = Map::new();
            bare.insert(UNKNOWN_KEY.to_owned(), json!(true));
            assert_mcp_rejected(&mut state, &tool.name, Value::Object(bare), "bare unknown key")?;

            let mut with_req = match synthesize_required_object(root_obj, 0) {
                Value::Object(m) => m,
                _ => Map::new(),
            };
            with_req.insert(UNKNOWN_KEY.to_owned(), json!("unexpected"));
            assert_mcp_rejected(&mut state, &tool.name, Value::Object(with_req), "unknown key with required fields")?;
        }
        if let Some(Value::Object(props)) = root_obj.get("properties") {
            for (prop_name, prop_schema) in props {
                let closed_nested = prop_schema.as_object().is_some_and(is_closed_object_schema)
                    || prop_schema
                        .get("anyOf")
                        .or_else(|| prop_schema.get("oneOf"))
                        .and_then(Value::as_array)
                        .is_some_and(|alts| alts.iter().any(|a| a.as_object().is_some_and(is_closed_object_schema)));
                if closed_nested {
                    let mut nested_val = Map::new();
                    nested_val.insert(UNKNOWN_NESTED_KEY.to_owned(), json!(123));
                    let payload = build_payload_at_path(&tool.input_schema, std::slice::from_ref(prop_name), Value::Object(nested_val));
                    assert_mcp_rejected(&mut state, &tool.name, payload, &format!("nested unknown key under `{prop_name}`"))?;
                    nested_checks += 1;
                }
            }
        }
        checked.insert(tool.name.clone());
    }

    assert_eq!(checked.len(), tools.len());
    assert!(nested_checks > 0, "expected nested unknown-key probes across MCP tools");
    Ok(())
}

#[test]
fn mcp_all_tools_reject_invalid_enums() -> TestResult {
    let mut state = make_full_surface_state()?;
    let tools = list_tools_for_state(&state);

    let mut total_enum_checks = 0usize;
    let mut tools_with_enums = BTreeSet::new();

    for tool in &tools {
        let mut prefix = Vec::new();
        let mut enum_paths = Vec::new();
        collect_enum_probes(&tool.input_schema, &mut prefix, &mut enum_paths, 0);

        for path in enum_paths {
            let payload = build_payload_at_path(&tool.input_schema, &path, json!(INVALID_ENUM_SENTINEL));
            let joined = path.join(".");
            assert_mcp_rejected(&mut state, &tool.name, payload, &format!("invalid enum at `{joined}`"))?;
            total_enum_checks += 1;
            tools_with_enums.insert(tool.name.clone());
        }
    }

    assert!(total_enum_checks >= 25, "expected >=25 enum probes across MCP tools, got {total_enum_checks}");
    assert!(tools_with_enums.len() >= 15, "expected >=15 MCP tools with enum probes, got {}", tools_with_enums.len());
    Ok(())
}

#[test]
fn mcp_v2_stateless_requests_include_result_type_complete_across_all_methods() -> TestResult {
    let mut state = make_full_surface_state()?;
    let v2_meta = json!({ META_PROTOCOL_VERSION: MCP_PROTOCOL_VERSION });

    let cases: Vec<(&str, Value)> = vec![
        ("ping", json!({ "_meta": v2_meta })),
        ("tools/list", json!({ "_meta": v2_meta })),
        ("tools/call", json!({ "name": "doc_inspect", "arguments": {}, "_meta": v2_meta })),
        ("resources/list", json!({ "_meta": v2_meta })),
        ("resources/templates/list", json!({ "_meta": v2_meta })),
        ("resources/read", json!({ "uri": "sheet://xy-1", "_meta": v2_meta })),
        ("prompts/list", json!({ "_meta": v2_meta })),
        ("prompts/get", json!({ "name": "dose_response_curve_fit", "_meta": v2_meta })),
        (
            "completions/complete",
            json!({
                "ref": { "type": "ref/prompt", "name": "dose_response_curve_fit" },
                "argument": { "name": "model", "value": "4" },
                "_meta": v2_meta
            }),
        ),
        ("logging/setLevel", json!({ "level": "info", "_meta": v2_meta })),
    ];

    for (idx, (method, params)) in cases.into_iter().enumerate() {
        let resp = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": idx + 1, "method": method, "params": params }), &mut state)
            .ok_or_else(|| format!("missing response for {method}"))?;
        assert!(resp.get("error").is_none(), "{method} failed unexpectedly: {resp}");
        assert_eq!(resp["result"]["resultType"], json!("complete"), "{method} under MCP 2026-07-28 must include resultType='complete': {resp}");
    }

    // Async task creation must preserve resultType='task' rather than overwriting with 'complete'.
    let mut headless = McpServerState::new();
    let create = dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/call",
            "params": {
                "name": "command_batch",
                "arguments": {
                    "atomic": true,
                    "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "v2_task_sheet", "kind": "Column", "rows": 2, "cols": 2 } }]
                },
                "_meta": {
                    META_PROTOCOL_VERSION: MCP_PROTOCOL_VERSION,
                    "io.modelcontextprotocol/clientCapabilities": {
                        "extensions": { "io.modelcontextprotocol/tasks": {} }
                    }
                }
            }
        }),
        &mut headless,
    )
    .ok_or("missing create task response")?;
    assert_eq!(create["result"]["resultType"], json!("task"), "async CreateTaskResult must preserve resultType='task': {create}");

    let task_id = create["result"]["taskId"].as_str().ok_or("missing taskId")?.to_owned();
    let get_resp = dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 100,
            "method": "tasks/get",
            "params": { "taskId": task_id, "_meta": v2_meta }
        }),
        &mut headless,
    )
    .ok_or("missing tasks/get response")?;
    assert_eq!(get_resp["result"]["resultType"], json!("complete"), "tasks/get under MCP 2026-07-28 must include resultType='complete': {get_resp}");
    Ok(())
}

#[test]
fn mcp_v2_post_discover_requests_without_meta_include_result_type_complete() -> TestResult {
    let mut state = make_full_surface_state()?;
    let disc = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {} }), &mut state)
        .ok_or("missing server/discover response")?;
    assert_eq!(disc["result"]["resultType"], json!("complete"));

    for (idx, (method, params)) in [
        ("ping", json!({})),
        ("tools/list", json!({})),
        ("tools/call", json!({ "name": "doc_inspect", "arguments": {} })),
        ("resources/list", json!({})),
        ("prompts/list", json!({})),
        ("shutdown", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        let resp = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": idx + 2, "method": method, "params": params }), &mut state)
            .ok_or_else(|| format!("missing response for {method}"))?;
        assert!(resp.get("error").is_none(), "{method} failed unexpectedly: {resp}");
        assert_eq!(
            resp["result"]["resultType"],
            json!("complete"),
            "{method} after server/discover must include resultType='complete' even without per-request _meta: {resp}"
        );
    }
    Ok(())
}

#[test]
fn mcp_v2_shutdown_with_meta_includes_result_type_complete_and_legacy_omits_it() -> TestResult {
    let mut v2_state = make_full_surface_state()?;
    let v2_resp = dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "shutdown",
            "params": { "_meta": { META_PROTOCOL_VERSION: MCP_PROTOCOL_VERSION } }
        }),
        &mut v2_state,
    )
    .ok_or("missing v2 shutdown response")?;
    assert!(v2_resp.get("error").is_none(), "v2 shutdown failed: {v2_resp}");
    assert_eq!(v2_resp["result"]["resultType"], json!("complete"), "v2 shutdown must include resultType='complete': {v2_resp}");

    let mut legacy_state = McpServerState::new();
    let _ = dispatch_json_value(
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-11-25" } }),
        &mut legacy_state,
    );
    let legacy_resp = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 2, "method": "shutdown", "params": {} }), &mut legacy_state)
        .ok_or("missing legacy shutdown response")?;
    assert!(legacy_resp.get("error").is_none(), "legacy shutdown failed: {legacy_resp}");
    assert!(legacy_resp["result"].get("resultType").is_none(), "legacy shutdown must omit resultType: {legacy_resp}");
    Ok(())
}

#[test]
fn mcp_legacy_initialize_sessions_omit_result_type() -> TestResult {
    let mut state = McpServerState::new();
    // Even if server/discover was probed first, negotiating legacy initialize selects the legacy wire format.
    let _ = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {} }), &mut state);
    let init =
        dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": { "protocolVersion": "2025-11-25" } }), &mut state)
            .ok_or("missing initialize response")?;
    assert!(init["result"].get("resultType").is_none(), "legacy initialize must omit resultType: {init}");

    for (idx, (method, params)) in [
        ("ping", json!({})),
        ("tools/list", json!({})),
        ("tools/call", json!({ "name": "doc_inspect", "arguments": {} })),
        ("tools/list", json!({ "_meta": { META_PROTOCOL_VERSION: "2025-11-25" } })),
    ]
    .into_iter()
    .enumerate()
    {
        let resp = dispatch_json_value(json!({ "jsonrpc": "2.0", "id": idx + 3, "method": method, "params": params }), &mut state)
            .ok_or_else(|| format!("missing response for {method}"))?;
        assert!(resp.get("error").is_none(), "{method} failed unexpectedly: {resp}");
        assert!(resp["result"].get("resultType").is_none(), "legacy {method} must omit resultType: {resp}");
    }
    Ok(())
}

#[test]
fn list_toolsets_accepts_json_null_for_optional_group_and_detail() -> TestResult {
    let mut state = McpServerState::new();
    let resp = dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/call",
            "params": {
                "name": "list_toolsets",
                "arguments": { "group": null, "detail": null }
            }
        }),
        &mut state,
    )
    .ok_or("missing list_toolsets response")?;
    assert!(resp.get("error").is_none(), "list_toolsets with null optional params must not fail: {resp}");
    assert_eq!(resp["result"]["isError"], json!(false), "list_toolsets with null optional params must succeed: {resp}");
    assert!(resp["result"]["structuredContent"]["toolsets"].as_array().is_some_and(|a| !a.is_empty()));
    Ok(())
}

#[test]
fn inspect_project_preserves_achieved_power_key_and_rejects_conflicting_aliases() -> TestResult {
    let mut state = McpServerState::new();
    call_ok_json(
        &mut state,
        "run_command",
        json!({
            "command_id": "sheet.createData",
            "params": { "sheet_id": "src-xy", "title": "Seed", "kind": "xy", "cols": 1, "rows": 2 }
        }),
    )?;
    call_ok_json(
        &mut state,
        "run_command",
        json!({
            "command_id": "analysis.run",
            "params": {
                "sheet_id": "power-1",
                "source_sheet_id": "src-xy",
                "kind": {
                    "PowerAnalysis": {
                        "family": "TwoSampleUnpairedT",
                        "solve_target": "SampleSize",
                        "tail_mode": "TwoSided",
                        "alpha": 0.05,
                        "target_power": 0.80,
                        "sample_size": null,
                        "sample_size_group2": null,
                        "allocation_ratio": 1.0,
                        "effect": { "Standardized": 0.8 },
                        "num_groups": null,
                        "chi_square_df": 1.0,
                        "two_proportions_mode": "PooledNullUnpooledAlt",
                        "continuity_correction": false,
                        "correlation_method": "ExactTTransform"
                    }
                }
            }
        }),
    )?;

    let inspected = call_ok_json(&mut state, "inspect_project", json!({ "sheet_id": "power-1", "detail": "full", "max_scalars": 64 }))?;
    let scalars = inspected["scalars"].as_array().ok_or("inspect_project missing `scalars` array")?;
    assert_eq!(inspected["scalars_count"], json!(scalars.len()));
    let achieved: Vec<&Value> = scalars.iter().filter(|s| s["key"] == json!("AchievedPower")).collect();
    assert_eq!(achieved.len(), 1, "AchievedPower must appear exactly once in MCP inspect_project: {scalars:?}");
    let achieved_val = achieved[0]["value"].as_f64().ok_or("AchievedPower value must be numeric")?;
    assert!((0.80..=1.0).contains(&achieved_val));
    assert!(achieved[0]["data_set_index"].is_null());

    // Conflicting retired alias + canonical key must fail with typed bad_input on MCP run_command.
    let err = call_tool(
        &mut state,
        "run_command",
        json!({ "command_id": "sheet.rename", "params": { "id": "src-xy", "sheet_id": "src-xy", "title": "Nope" } }),
    )
    .map_err(|e| e.to_string())?;
    assert!(err.is_error, "conflicting alias+canonical keys must fail on MCP");
    let sc = err.structured_content.as_ref().ok_or("missing structuredContent on error")?;
    assert_eq!(sc["code"], json!("bad_input"));
    Ok(())
}

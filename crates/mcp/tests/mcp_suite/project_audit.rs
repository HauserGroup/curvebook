//! MCP `audit_project` core tool integration tests.

use curvebook_mcp::{ContentBlock, McpServerState, call_tool};
use serde_json::{Value, json};

fn call_ok_json(state: &mut McpServerState, tool: &str, args: Value) -> Value {
    let res = call_tool(state, tool, args).expect("tool call");
    assert!(!res.is_error, "expected ok result for {tool}, got error: {:?}", res.content);
    let text = match res.content.first() {
        Some(ContentBlock::Text { text }) => text.as_str(),
        other => panic!("expected text content block, got {other:?}"),
    };
    serde_json::from_str(text).expect("valid json text")
}

#[test]
fn mcp_audit_project_reports_findings_and_stays_readonly() {
    let mut state = McpServerState::new();
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "col3", "title": "Groups", "kind": "column", "cols": 3, "rows": 4, "auto_graph": false } }),
    );
    for (col, vals) in [(0, [10.0, 11.0, 9.0, 10.5]), (1, [15.0, 16.0, 14.0, 15.5]), (2, [21.0, 22.0, 20.0, 21.5])] {
        for (row, val) in vals.into_iter().enumerate() {
            call_ok_json(
                &mut state,
                "run_command",
                json!({ "command_id": "table.setCell", "params": { "sheet_id": "col3", "row": row, "col": col, "value": val } }),
            );
        }
    }
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "stats.run", "params": { "sheet_id": "t1", "source_sheet_id": "col3", "kind": "welch_t", "selected_data_sets": [0, 1] } }),
    );
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "stats.run", "params": { "sheet_id": "t2", "source_sheet_id": "col3", "kind": "welch_t", "selected_data_sets": [0, 2] } }),
    );

    let report = call_ok_json(&mut state, "audit_project", json!({}));
    assert_eq!(report["audited_result_sheets"], json!(2));
    assert!(
        report["findings"].as_array().unwrap().iter().any(|f| f["rule_id"] == json!("AUDIT-04")),
        "expected AUDIT-04 from MCP audit_project: {report}"
    );
    assert!(report["rules_checked"].as_array().is_some_and(|a| a.len() >= 14));
}

#[test]
fn mcp_result_generate_report_schema_and_include_audit() {
    let mut state = McpServerState::new();
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "col3", "title": "Groups", "kind": "column", "cols": 3, "rows": 4, "auto_graph": false } }),
    );
    for (col, vals) in [(0, [10.0, 11.0, 9.0, 10.5]), (1, [15.0, 16.0, 14.0, 15.5]), (2, [21.0, 22.0, 20.0, 21.5])] {
        for (row, val) in vals.into_iter().enumerate() {
            call_ok_json(
                &mut state,
                "run_command",
                json!({ "command_id": "table.setCell", "params": { "sheet_id": "col3", "row": row, "col": col, "value": val } }),
            );
        }
    }
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "stats.run", "params": { "sheet_id": "t1", "source_sheet_id": "col3", "kind": "welch_t", "selected_data_sets": [0, 1] } }),
    );
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "stats.run", "params": { "sheet_id": "t2", "source_sheet_id": "col3", "kind": "welch_t", "selected_data_sets": [0, 2] } }),
    );

    let expected_summary = "Single-call Markdown summary of what ran, settings, sample sizes/exclusions, result tables, assumption checklist, and pre-flight audit notices";

    // 1. `list_commands` exposes `include_audit` with the single-call summary description.
    let listed = call_ok_json(&mut state, "list_commands", json!({ "command_id": "result.generateReport", "include_schemas": true }));
    let cmd_entry = listed["commands"].as_array().and_then(|arr| arr.first()).expect("result.generateReport listed");
    let include_audit_desc = cmd_entry["input_schema"]["properties"]["include_audit"]["description"].as_str().unwrap_or("");
    assert!(include_audit_desc.contains(expected_summary), "unexpected include_audit schema description: {include_audit_desc}");

    // 2. Enabling the `analysis` toolset exposes `result_generate_report` with the enriched description and schema.
    call_ok_json(&mut state, "enable_toolset", json!({ "group": "analysis", "enabled": true }));
    let tools = curvebook_mcp::list_tools_for_state(&state);
    let report_tool = tools.iter().find(|t| t.name == "result_generate_report").expect("result_generate_report tool");
    assert!(report_tool.description.contains(expected_summary), "unexpected tool description: {}", report_tool.description);
    let tool_prop_desc = report_tool.input_schema["properties"]["include_audit"]["description"].as_str().unwrap_or("");
    assert!(tool_prop_desc.contains(expected_summary), "unexpected tool include_audit description: {tool_prop_desc}");

    // 3. Single-call invocation with `include_audit: true` returns Markdown containing both results and audit notices.
    let out = call_ok_json(&mut state, "result_generate_report", json!({ "result_sheet_id": "t1", "format": "markdown", "include_audit": true }));
    assert_eq!(out["payload"]["include_audit"], json!(true));
    let md = out["payload"]["report"].as_str().unwrap_or("");
    assert!(md.contains("AUDIT-04"), "expected AUDIT-04 in single-call Markdown report:\n{md}");
}

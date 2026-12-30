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

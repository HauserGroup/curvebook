use serde_json::json;

use crate::tools::McpServerState;

#[test]
fn live_attach_capabilities_omit_tasks_extension() {
    let mut state = McpServerState::new();
    state.set_control_port(Some(42123)).expect("set control port");

    let disc = super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {} }), &mut state).unwrap();
    assert!(disc["result"]["capabilities"].get("extensions").is_none(), "live-attach discover must omit tasks extension: {disc}");

    let init = super::dispatch_json_value(
        json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": { "protocolVersion": "2025-11-25" } }),
        &mut state,
    )
    .unwrap();
    assert!(init["result"]["capabilities"].get("extensions").is_none(), "live-attach initialize must omit tasks extension: {init}");
}

#[test]
fn tasks_list_and_tasks_result_return_task_inventory_and_completed_payload() {
    use std::time::{Duration, Instant};

    let mut state = McpServerState::new();
    let dispatch = |state: &mut McpServerState, method, params| {
        super::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }), state).expect("response")
    };
    let empty_list = dispatch(&mut state, "tasks/list", json!({}));
    assert_eq!(empty_list["result"]["tasks"], json!([]));

    let created = dispatch(
        &mut state,
        "tools/call",
        json!({
            "name": "command_batch",
            "task": { "ttlMs": 60000 },
            "arguments": { "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "t-list-1", "kind": "column" } }] }
        }),
    );
    let task_id = created["result"]["taskId"].as_str().expect("task id").to_owned();
    let deadline = Instant::now() + Duration::from_secs(10);
    while state.task_registry().active_count() > 0 {
        assert!(Instant::now() < deadline, "worker did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }

    let listed = dispatch(&mut state, "tasks/list", json!({}));
    let tasks = listed["result"]["tasks"].as_array().expect("tasks array");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["taskId"], task_id);
    assert_eq!(tasks[0]["status"], "completed");

    let result = dispatch(&mut state, "tasks/result", json!({ "taskId": task_id }));
    assert_eq!(result["result"]["isError"], json!(false), "{result}");
    assert!(state.session().document().data_sheet(&curvebook_doc::SheetId::new("t-list-1")).is_some());
}

#[test]
fn command_id_may_change_sheet_inventory_covers_r34_9_commands() {
    for cmd_id in [
        "analysis.run",
        "analyze.run",
        "project.new",
        "project.openExample",
        "project.restoreCheckpoint",
        "table.importTidyLong",
        "graph.duplicate",
        "layout.duplicate",
        "table.simulateDistributions",
    ] {
        assert!(super::command_id_may_change_sheet_inventory(cmd_id), "expected `{cmd_id}` to report potential sheet inventory change");
    }
}

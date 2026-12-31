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

#[test]
fn task_registry_reaps_completed_handles_and_joins_on_drop() {
    use std::time::{Duration, Instant};

    let mut state = McpServerState::new();
    let registry = state.task_registry();
    let created = registry
        .submit_tool_task(
            &state,
            String::from("command_batch"),
            json!({ "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "t-reap-1", "kind": "column" } }] }),
            super::tasks::TaskRequestOptions::default(),
        )
        .expect("submit task");
    let task_id = created["taskId"].as_str().expect("taskId").to_owned();

    let deadline = Instant::now() + Duration::from_secs(5);
    while registry.active_count() > 0 {
        assert!(Instant::now() < deadline, "task worker did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Wait briefly for OS thread exit after finish_task, then verify opportunistic reap via tasks/get.
    let deadline_reap = Instant::now() + Duration::from_secs(2);
    while registry.tracked_handle_count() > 0 && Instant::now() < deadline_reap {
        let _ = registry.get_task(&task_id, &mut state);
        if registry.tracked_handle_count() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(registry.tracked_handle_count(), 0, "completed worker JoinHandle must be reaped opportunistically");

    // Held task cancelled & joined cleanly when McpServerState drops.
    let (entered_rx, release_tx) = registry.arm_next_worker_start_gate();
    let _created2 = registry
        .submit_tool_task(
            &state,
            String::from("command_batch"),
            json!({ "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "t-drop-1", "kind": "column" } }] }),
            super::tasks::TaskRequestOptions::default(),
        )
        .expect("submit gated task");
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("worker entered gate");
    assert_eq!(registry.tracked_handle_count(), 1);
    let _ = release_tx.send(());
    drop(state);
    assert_eq!(registry.tracked_handle_count(), 0, "McpServerState::drop must cancel and join worker handles");
}

#[test]
fn mark_shutting_down_drops_pooled_control_connection_immediately() {
    use std::io::{BufRead, BufReader, ErrorKind, Write};
    use std::net::TcpListener;

    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return,
        Err(err) => panic!("bind loopback: {err}"),
    };
    let port = listener.local_addr().expect("local addr").port();
    let token = "shutdown-test-token-0001";
    let server = std::thread::spawn(move || {
        let server_auth = curvebook_platform::ControlAuth::from_token(token).expect("server auth");
        let Ok((mut stream, _)) = listener.accept() else {
            return false;
        };
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let mut pending = None;
        loop {
            let mut line = String::new();
            let n = reader.read_line(&mut line).unwrap_or(0);
            if n == 0 {
                return true;
            }
            let req: serde_json::Value = serde_json::from_str(&line).expect("req json");
            let id = req["id"].as_str().unwrap_or("").to_owned();
            let method = req["method"].as_str().unwrap_or("");
            let resp = if method == "auth_challenge" {
                let cnonce = req["params"]["client_nonce"].as_str().unwrap_or("");
                let (p, snonce, sproof) = server_auth.begin_server_challenge(cnonce).expect("challenge").expect("valid nonce");
                pending = Some(p);
                json!({ "id": id, "ok": true, "result": { "server_nonce": snonce, "server_proof": sproof } })
            } else if method == "auth_response" {
                let cproof = req["params"]["client_proof"].as_str().unwrap_or("");
                let ok = pending.take().is_some_and(|p| server_auth.verify_challenge_response(p, cproof));
                json!({ "id": id, "ok": ok, "result": { "authenticated": ok } })
            } else {
                json!({ "id": id, "ok": true, "result": { "pong": true } })
            };
            let _ = writeln!(stream, "{resp}");
            let _ = stream.flush();
        }
    });

    let mut state = McpServerState::with_control_port(port).expect("with_control_port").with_control_token(token).expect("token");
    let reply = state.send_live_control("ping", json!({})).expect("ping via pooled connection");
    assert_eq!(reply["pong"], json!(true));
    assert!(state.has_pooled_control_connection(), "control connection should be pooled after ping");

    state.mark_shutting_down();
    assert!(!state.has_pooled_control_connection(), "mark_shutting_down must drop pooled control connection immediately");
    assert!(server.join().expect("server thread"), "peer must observe immediate EOF on mark_shutting_down");
}

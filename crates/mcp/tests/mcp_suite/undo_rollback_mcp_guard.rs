//! Full-codebase `undo-and-rollback` MCP guard (`docs/audit/classes.md`).
//!
//! Guards `CB-1663`: when a live `--control-port` connection drops or returns a corrupt frame
//! after an atomic `command_batch` is sent, MCP must report an unknown outcome rather than
//! fabricating `rolled_back: true` / `session_rolled_back: true`.

use std::io::{BufRead, BufReader, ErrorKind};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use curvebook_mcp::McpServerState;
use serde_json::json;

use super::common::{TestResult, call_err_json};

#[test]
fn mcp_live_atomic_batch_connection_loss_never_misreports_rolled_back() -> TestResult {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return Ok(()),
        Err(err) => return Err(format!("bind loopback: {err}")),
    };
    let addr = listener.local_addr().map_err(|e| format!("local_addr: {e}"))?;
    let port = addr.port();
    match TcpStream::connect_timeout(&addr, Duration::from_millis(200)) {
        Ok(stream) => {
            drop(stream);
            let _ = listener.accept();
        }
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return Ok(()),
        Err(err) => return Err(format!("probe connect: {err}")),
    }

    // Mock desktop that reads the `command.batch` request and immediately closes
    // the socket without replying (simulating crash/disconnect after batch dispatch).
    let handle = thread::spawn(move || {
        if let Ok((stream, _)) = listener.accept() {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            assert!(line.contains("command.batch"), "mock desktop expected command.batch request, got: {line}");
            // Drop connection immediately without sending a reply to `command.batch`.
            drop(reader);
        }
    });

    let mut state = McpServerState::with_control_port(port)?;
    let err = call_err_json(
        &mut state,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "sheet.createData", "params": { "sheet_id": "s1", "kind": "column", "cols": 2, "rows": 3 } },
                { "command_id": "table.setCell", "params": { "sheet_id": "s1", "row": 0, "col": 0, "value": 42.0 } }
            ]
        }),
    )?;

    assert_ne!(err.get("rolled_back"), Some(&json!(true)), "CB-1663: lost live atomic batch must never fabricate rolled_back=true: {err}");
    assert_ne!(
        err.get("session_rolled_back"),
        Some(&json!(true)),
        "CB-1663: lost live atomic batch must never fabricate session_rolled_back=true: {err}"
    );
    assert_eq!(err.get("outcome"), Some(&json!("unknown")), "CB-1663: lost live atomic batch must report outcome='unknown': {err}");

    let _ = handle.join();
    Ok(())
}

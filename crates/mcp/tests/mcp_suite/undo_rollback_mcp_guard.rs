//! Full-codebase `undo-and-rollback` MCP guard (`docs/audit/classes.md`).
//!
//! Guards `CB-1663`: when a live `--control-port` connection drops or returns a corrupt frame
//! after an atomic `command_batch` is sent, MCP must report an unknown outcome rather than
//! fabricating `rolled_back: true` / `session_rolled_back: true`.

use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use curvebook_mcp::McpServerState;
use serde_json::{Value, json};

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

    // Mock desktop that authenticates, reads the `command.batch` request, and immediately closes
    // the socket without replying (simulating crash/disconnect after batch dispatch).
    let handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut line = String::new();
            // 1. Read auth line (if any) or direct command.batch line.
            if reader.read_line(&mut line).is_ok() {
                if let Ok(req) = serde_json::from_str::<Value>(&line)
                    && req.get("method").and_then(Value::as_str) == Some("auth")
                {
                    let id = req.get("id").and_then(Value::as_str).unwrap_or("auth-1");
                    let resp = json!({ "id": id, "ok": true, "result": { "authenticated": true } });
                    let _ = stream.write_all(format!("{resp}\n").as_bytes());
                    let _ = stream.flush();
                    line.clear();
                    let _ = reader.read_line(&mut line);
                }
            }
            // Drop connection immediately without sending a reply to `command.batch`.
            drop(stream);
        }
    });

    let mut state = McpServerState::with_control_port(port)?.with_control_token("test-token-cb1663")?;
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

    assert_ne!(
        err.get("rolled_back"),
        Some(&json!(true)),
        "CB-1663: lost live atomic batch must never fabricate rolled_back=true: {err}"
    );
    assert_ne!(
        err.get("session_rolled_back"),
        Some(&json!(true)),
        "CB-1663: lost live atomic batch must never fabricate session_rolled_back=true: {err}"
    );
    assert_eq!(
        err.get("outcome"),
        Some(&json!("unknown")),
        "CB-1663: lost live atomic batch must report outcome='unknown': {err}"
    );

    let _ = handle.join();
    Ok(())
}

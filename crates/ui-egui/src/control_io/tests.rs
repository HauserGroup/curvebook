fn dispatch_json(app: &mut crate::UiApp, req: &serde_json::Value) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    Ok(serde_json::from_str(&app.dispatch_control_line(&req.to_string()))?)
}

#[test]
fn r29_8_pane_cycle_skips_collapsed_inspector_and_visits_expanded_inspector() -> Result<(), Box<dyn std::error::Error>> {
    use crate::UiApp;
    use crate::workspace_nav::ActiveWorkspacePane;

    let mut app = UiApp::new();
    app.egui_views.trailing_collapsed_rail = false;
    let fwd = app.handle_key_combo("F6")?.ok_or("F6 should reach expanded Inspector")?;
    assert_eq!((fwd.command_id.as_str(), app.nav.active_pane), ("ui.pane.cycle", ActiveWorkspacePane::Inspector));
    let rev = app.handle_key_combo("Shift+F6")?.ok_or("Shift+F6 should return to MainCanvasOrGrid")?;
    assert_eq!((rev.command_id.as_str(), app.nav.active_pane), ("ui.pane.cycle", ActiveWorkspacePane::MainCanvasOrGrid));
    Ok(())
}

#[test]
fn wave3_shortcuts_gallery_rulers_and_pane_cycle() -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::json;

    use crate::UiApp;
    use crate::workspace_nav::ActiveWorkspacePane;

    let mut app = UiApp::new();
    assert_eq!(app.nav.active_pane, ActiveWorkspacePane::MainCanvasOrGrid);
    assert!(!app.nav.gallery.open);
    assert!(!app.canvas_dialogs.rulers_visible);

    // F6 forward and Shift+F6 reverse pane cycling through UiApp::handle_key_combo.
    // Inspector starts collapsed to its rail (I4.6), so visible panes are [Navigator, MainCanvasOrGrid].
    let fwd = app.handle_key_combo("F6")?.ok_or("F6 should match ui.pane.cycle")?;
    assert_eq!(fwd.command_id, "ui.pane.cycle");
    assert!(fwd.ui);
    assert_eq!(app.nav.active_pane, ActiveWorkspacePane::Navigator);

    let rev = app.handle_key_combo("Shift+F6")?.ok_or("Shift+F6 should match ui.pane.cycle")?;
    assert_eq!(rev.command_id, "ui.pane.cycle");
    assert_eq!(app.nav.active_pane, ActiveWorkspacePane::MainCanvasOrGrid);

    // Custom shortcut set -> command.list reflects override -> handle_key_combo dispatches -> reset restores default.
    let set_reply = dispatch_json(
        &mut app,
        &json!({"id": 1, "method": "ui.shortcut.set", "params": {"command_id": "ui.gallery.toggle", "shortcut": "Ctrl+Shift+G"}}),
    )?;
    assert_eq!(set_reply["ok"], json!(true));
    assert_eq!(set_reply["result"]["shortcut"], json!("Ctrl+Shift+G"));

    let list_reply = dispatch_json(&mut app, &json!({"id": 2, "method": "command.list"}))?;
    let gallery_entry = list_reply["result"]["commands"]
        .as_array()
        .and_then(|arr| arr.iter().find(|entry| entry["id"] == "ui.gallery.toggle"))
        .ok_or("missing ui.gallery.toggle in command.list")?;
    assert_eq!(gallery_entry["shortcut"], json!("Ctrl+Shift+G"));

    let gallery_key = app.handle_key_combo("shift + ctrl + g")?.ok_or("custom gallery shortcut must match")?;
    assert_eq!(gallery_key.command_id, "ui.gallery.toggle");
    assert!(app.nav.gallery.open);

    let reset_reply = dispatch_json(&mut app, &json!({"id": 3, "method": "ui.shortcut.reset", "params": {"command_id": "ui.gallery.toggle"}}))?;
    assert_eq!(reset_reply["ok"], json!(true));
    assert!(app.handle_key_combo("Ctrl+Shift+G")?.is_none());

    // Create one data sheet so Portfolio Gallery filter returns a concrete card.
    app.execute_command("sheet.createData", json!({ "kind": "xy", "title": "Gallery Table", "auto_family": false }))?;

    // Control-line dispatch for ui.gallery.toggle, ui.rulers.toggle, ui.pane.cycle.
    let gallery_filter = dispatch_json(&mut app, &json!({"id": 4, "method": "ui.gallery.toggle", "params": {"open": true, "folder": "data"}}))?;
    assert_eq!(gallery_filter["ok"], json!(true));
    assert_eq!(gallery_filter["result"]["filter_folder"], json!("data"));
    assert_eq!(gallery_filter["result"]["card_count"], json!(1));

    let rulers_reply = dispatch_json(&mut app, &json!({"id": 5, "method": "ui.rulers.toggle", "params": {"visible": true, "unit": "mm"}}))?;
    assert_eq!(rulers_reply["ok"], json!(true));
    assert_eq!(rulers_reply["result"]["rulers_visible"], json!(true));
    assert_eq!(rulers_reply["result"]["unit"], json!("mm"));

    // Family starts open by default (R31.9), so reverse pane cycle from MainCanvasOrGrid lands on FamilyStrip.
    let pane_reply = dispatch_json(&mut app, &json!({"id": 6, "method": "ui.pane.cycle", "params": {"reverse": true}}))?;
    assert_eq!(pane_reply["ok"], json!(true));
    assert_eq!(pane_reply["result"]["active_pane"], json!("FamilyStrip"));

    let state = dispatch_json(&mut app, &json!({"id": 7, "method": "ui.state"}))?;
    assert_eq!(state["result"]["gallery_open"], json!(true));
    assert_eq!(state["result"]["rulers_visible"], json!(true));
    assert_eq!(state["result"]["ruler_unit"], json!("mm"));
    assert_eq!(state["result"]["active_pane"], json!("FamilyStrip"));
    assert_eq!(state["result"]["family_open"], json!(true));

    Ok(())
}

#[test]
fn r10_41_family_toggle_and_workspace_reset_control_dispatch() -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::json;

    use crate::UiApp;

    let mut app = UiApp::new();
    let fam_reply = dispatch_json(&mut app, &json!({"id": 1, "method": "ui.family.toggle"}))?;
    assert_eq!(fam_reply["result"]["family_open"], json!(false));
    let nav_cycle = dispatch_json(&mut app, &json!({"id": 2, "method": "ui.pane.cycle", "params": {"reverse": true}}))?;
    assert_eq!(nav_cycle["result"]["active_pane"], json!("Navigator"));
    let reset_ws = dispatch_json(&mut app, &json!({"id": 3, "method": "ui.workspace.reset"}))?;
    assert_eq!(reset_ws["ok"], json!(true));
    assert_eq!(
        (&reset_ws["result"]["navigator_open"], &reset_ws["result"]["family_open"], &reset_ws["result"]["inspector_open"]),
        (&json!(true), &json!(true), &json!(true))
    );
    Ok(())
}

#[test]
fn wave3_locale_set_covers_all_locales_and_rtl() -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::json;

    use crate::UiApp;
    use crate::i18n::LOCALES;

    let mut app = UiApp::new();
    assert_eq!(LOCALES.len(), 17);

    for &locale in LOCALES {
        let reply = dispatch_json(&mut app, &json!({"id": 1, "method": "ui.locale.set", "params": {"locale": locale}}))?;
        assert_eq!(reply["ok"], json!(true), "locale {locale} failed: {reply}");
    }

    let state_he = dispatch_json(&mut app, &json!({"id": 2, "method": "ui.state"}))?;
    assert_eq!(state_he["result"]["locale"], json!("he"));
    assert_eq!(state_he["result"]["is_rtl"], json!(true));

    let reply_en = dispatch_json(&mut app, &json!({"id": 3, "method": "ui.locale.set", "params": {"locale": "en"}}))?;
    assert_eq!(reply_en["ok"], json!(true));
    let state_en = dispatch_json(&mut app, &json!({"id": 4, "method": "ui.state"}))?;
    assert_eq!(state_en["result"]["locale"], json!("en"));
    assert_eq!(state_en["result"]["is_rtl"], json!(false));

    Ok(())
}

#[test]
fn control_response_includes_structured_error_detail_for_engine_failures() -> Result<(), Box<dyn std::error::Error>> {
    use super::ControlResponse;
    use serde_json::json;
    let mut app = crate::UiApp::new();

    // Unknown engine command via command.run emits backward-compatible `error` + structured `error_detail`.
    let unknown = dispatch_json(
        &mut app,
        &json!({
            "id": 10,
            "method": "command.run",
            "params": { "command": "no.such.command", "params": {} }
        }),
    )?;
    assert_eq!(unknown["ok"], json!(false));
    let err_str = unknown["error"].as_str().ok_or("missing legacy error string")?;
    let detail = &unknown["error_detail"];
    assert_eq!(detail["code"], json!("not_found"));
    assert_eq!(detail["category"], json!("state"));
    assert!(detail["message"].as_str().is_some_and(|m| err_str.contains(m)));
    assert_eq!(detail["retryable"], json!(false));
    assert!(detail.get("remediation").is_some());
    assert!(detail.get("details").is_some());

    // Frozen-sheet engine failure via engine.execute includes structured remediation/details.
    let created = dispatch_json(
        &mut app,
        &json!({
            "id": 11,
            "method": "sheet.createData",
            "params": { "kind": "xy", "title": "Frozen Data", "auto_family": false }
        }),
    )?;
    let sheet_id = created["result"]["payload"]["sheet_id"].as_str().ok_or("missing sheet_id")?.to_owned();
    let froze = dispatch_json(
        &mut app,
        &json!({
            "id": 12,
            "method": "sheet.freeze",
            "params": { "sheet_id": sheet_id }
        }),
    )?;
    assert_eq!(froze["ok"], json!(true));
    assert!(froze.as_object().is_some_and(|obj| !obj.contains_key("error_detail")));

    let frozen_rename = dispatch_json(
        &mut app,
        &json!({
            "id": 13,
            "method": "engine.execute",
            "params": { "command_id": "sheet.rename", "params": { "sheet_id": sheet_id, "title": "Blocked" } }
        }),
    )?;
    assert_eq!(frozen_rename["ok"], json!(false));
    let rename_err = frozen_rename["error"].as_str().ok_or("missing frozen error string")?;
    assert!(rename_err.contains("frozen") || rename_err.contains("Frozen"));
    assert_eq!(frozen_rename["error_detail"]["code"], json!("frozen_sheet"));
    assert_eq!(frozen_rename["error_detail"]["category"], json!("state"));
    assert_eq!(frozen_rename["error_detail"]["retryable"], json!(false));
    assert!(frozen_rename["error_detail"]["message"].as_str().is_some_and(|m| rename_err.contains(m)));

    // Command batch propagates engine failure error_detail too.
    let batch_err = dispatch_json(
        &mut app,
        &json!({
            "id": 14,
            "method": "command.batch",
            "params": {
                "atomic": true,
                "commands": [{ "command": "sheet.rename", "params": { "sheet_id": sheet_id, "title": "Still Blocked" } }]
            }
        }),
    )?;
    assert_eq!(batch_err["ok"], json!(false));
    assert_eq!(batch_err["error_detail"]["code"], json!("frozen_sheet"));

    // Invalid control JSON line omits `error_detail` and deserializes legacy ControlResponse payloads cleanly.
    let bad_json: ControlResponse = serde_json::from_str(&app.dispatch_control_line("{not-json"))?;
    assert!(!bad_json.ok);
    assert!(bad_json.error.is_some());
    assert_eq!(bad_json.error_detail, None);
    let legacy: ControlResponse = serde_json::from_str(r#"{"id":1,"ok":false,"result":null,"error":"legacy"}"#)?;
    assert_eq!(legacy.error.as_deref(), Some("legacy"));
    assert_eq!(legacy.error_detail, None);

    Ok(())
}

#[test]
fn control_auth_token_generation_validation_and_constant_time_verify() -> Result<(), Box<dyn std::error::Error>> {
    use super::{CONTROL_AUTH_TOKEN_BYTES, ControlAuth};

    let a = ControlAuth::generate()?;
    let b = ControlAuth::generate()?;
    assert_eq!(a.as_str().len(), CONTROL_AUTH_TOKEN_BYTES * 2);
    assert!(a.as_str().bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')));
    assert_ne!(a.as_str(), b.as_str());
    assert!(a.verify(a.as_str()));
    assert!(!a.verify(b.as_str()));
    assert!(!a.verify(""));
    assert!(!a.verify(&format!("{}x", a.as_str())));
    assert_eq!(format!("{a:?}"), "ControlAuth([REDACTED])");

    assert!(ControlAuth::from_token("").is_err());
    assert!(ControlAuth::from_token("has space").is_err());
    assert!(ControlAuth::from_token("has\nnewline").is_err());
    assert!(ControlAuth::from_token("a".repeat(600)).is_err());
    let explicit = ControlAuth::from_token("sample-explicit-secret")?;
    assert!(explicit.verify("sample-explicit-secret"));
    assert!(!explicit.verify("sample-explicit-secre"));
    Ok(())
}

#[test]
fn control_stream_rejects_http_and_unauthenticated_before_dispatch() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{BufReader, Cursor};

    use super::{CONTROL_HTTP_FORBIDDEN_RESPONSE, ControlAuth, serve_control_stream_with_quit};
    use crate::UiApp;

    let auth = ControlAuth::from_token("sample-stream-secret")?;
    let mut app = UiApp::new();

    let http_attack = concat!(
        "POST / HTTP/1.1\r\n",
        "Host: 127.0.0.1:9001\r\n",
        "Origin: https://attacker.example\r\n",
        "Content-Type: text/plain\r\n",
        "Content-Length: 74\r\n",
        "\r\n",
        "{\"id\":\"pwn\",\"method\":\"sheet.createData\",\"params\":{\"sheet_id\":\"s1\"}}\n"
    );
    let mut http_reader = BufReader::new(Cursor::new(http_attack.as_bytes()));
    let mut http_out = Vec::new();
    let quit = serve_control_stream_with_quit(&mut app, &mut http_reader, &mut http_out, &auth)?;
    assert!(!quit);
    assert_eq!(String::from_utf8(http_out)?, CONTROL_HTTP_FORBIDDEN_RESPONSE);
    assert!(app.document().data_sheets.is_empty(), "HTTP body command must never run");

    let script = concat!(
        "{\"id\":1,\"method\":\"ping\"}\n",
        "{\"id\":2,\"method\":\"sheet.createData\",\"token\":\"wrong\",\"params\":{\"sheet_id\":\"s1\"}}\n",
        "{\"id\":3,\"method\":\"app.quit\"}\n",
        "{\"id\":4,\"method\":\"ping\",\"token\":\"sample-stream-secret\"}\n",
        "{\"id\":5,\"method\":\"ping\"}\n",
        "{\"id\":6,\"method\":\"auth\",\"params\":{\"token\":\"wrong\"}}\n",
        "{\"id\":7,\"method\":\"auth\",\"params\":{\"token\":\"sample-stream-secret\"}}\n",
        "{\"id\":8,\"method\":\"ping\",\"token\":\"wrong\"}\n",
        "{\"id\":9,\"method\":\"sheet.createData\",\"params\":{\"sheet_id\":\"s-ok\",\"title\":\"OK\"}}\n",
        "{\"id\":10,\"method\":\"app.quit\"}\n"
    );
    let mut reader = BufReader::new(Cursor::new(script.as_bytes()));
    let mut out = Vec::new();
    let quit = serve_control_stream_with_quit(&mut app, &mut reader, &mut out, &auth)?;
    assert!(quit);

    let lines: Vec<serde_json::Value> = String::from_utf8(out)?.lines().map(serde_json::from_str).collect::<Result<Vec<_>, _>>()?;
    assert_eq!(lines.len(), 10);
    for unauth_idx in [0usize, 1, 2, 4, 5, 7] {
        assert_eq!(lines[unauth_idx]["ok"], serde_json::json!(false), "expected failure at idx {unauth_idx}");
        assert!(
            lines[unauth_idx]["error"].as_str().is_some_and(|e| e.contains("unauthorized")),
            "expected unauthorized error at idx {unauth_idx}: {}",
            lines[unauth_idx]
        );
        assert_eq!(lines[unauth_idx]["error_detail"]["code"], serde_json::json!("unauthorized"));
    }
    assert_eq!(lines[3]["ok"], serde_json::json!(true));
    assert_eq!(lines[6]["ok"], serde_json::json!(true));
    assert_eq!(lines[6]["result"]["authenticated"], serde_json::json!(true));
    assert_eq!(lines[8]["ok"], serde_json::json!(true));
    assert_eq!(lines[9]["result"]["quit"], serde_json::json!(true));
    assert_eq!(app.document().data_sheets.len(), 1);
    assert_eq!(app.document().data_sheets[0].id.as_str(), "s-ok");
    Ok(())
}

#[test]
#[allow(clippy::panic)]
fn control_server_panic_guard_keeps_stream_and_tcp_listener_alive() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{BufReader, BufWriter, Cursor, ErrorKind, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;

    use super::{
        ControlAuth, ControlLoopAction, ControlRequest, ControlResponse, bind_control_tcp_listener, dispatch_request,
        serve_control_listener_with_handler, serve_control_stream_with_handler,
    };
    use crate::UiApp;

    let auth = ControlAuth::from_token("sample-panic-guard-token")?;
    let mut app = UiApp::new();
    let stream_input = concat!(
        "{\"id\":\"a\",\"method\":\"auth\",\"params\":{\"token\":\"sample-panic-guard-token\"}}\n",
        "{\"id\":\"boom-1\",\"method\":\"test.panic\"}\n",
        "{\"id\":\"ok-after\",\"method\":\"ping\"}\n",
        "{\"id\":\"q\",\"method\":\"app.quit\"}\n"
    );
    let mut reader = BufReader::new(Cursor::new(stream_input.as_bytes()));
    let mut out = Vec::new();
    let quit = serve_control_stream_with_handler(&mut app, &mut reader, &mut out, &auth, |ui, req: ControlRequest| {
        if req.method == "test.panic" {
            panic!("simulated handler panic for R1-S10-03");
        }
        dispatch_request(ui, req)
    })?;
    assert!(quit);

    let stream_lines: Vec<serde_json::Value> = String::from_utf8(out)?.lines().map(serde_json::from_str).collect::<Result<Vec<_>, _>>()?;
    assert_eq!(stream_lines.len(), 4);
    assert_eq!(stream_lines[0]["ok"], serde_json::json!(true));
    assert_eq!(stream_lines[1]["id"], serde_json::json!("boom-1"));
    assert_eq!(stream_lines[1]["ok"], serde_json::json!(false));
    assert_eq!(stream_lines[1]["error_detail"]["code"], serde_json::json!("internal_panic"));
    assert!(stream_lines[1]["error"].as_str().is_some_and(|e| e.contains("simulated handler panic for R1-S10-03")));
    assert_eq!(stream_lines[2]["id"], serde_json::json!("ok-after"));
    assert_eq!(stream_lines[2]["ok"], serde_json::json!(true));
    assert_eq!(stream_lines[3]["result"]["quit"], serde_json::json!(true));

    let listener = match bind_control_tcp_listener(SocketAddr::from(([127, 0, 0, 1], 0))) {
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return Ok(()),
        other => other?,
    };
    let addr = listener.local_addr()?;
    match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
        Ok(probe) => {
            drop(probe);
            let _ = listener.accept();
        }
        Err(err) if matches!(err.kind(), ErrorKind::PermissionDenied | ErrorKind::TimedOut) => return Ok(()),
        Err(err) => return Err(Box::new(err)),
    }

    let token_owned = auth.as_str().to_owned();
    let client = std::thread::spawn(move || -> Result<Vec<serde_json::Value>, String> {
        let mut results = Vec::new();
        {
            let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let reader_stream = stream.try_clone().map_err(|e| e.to_string())?;
            let mut r = BufReader::new(reader_stream);
            let mut w = BufWriter::new(stream);
            for req in [
                format!("{{\"id\":1,\"method\":\"auth\",\"params\":{{\"token\":\"{token_owned}\"}}}}\n"),
                String::from("{\"id\":2,\"method\":\"test.panic\"}\n"),
                String::from("{\"id\":3,\"method\":\"ping\"}\n"),
            ] {
                w.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
                w.flush().map_err(|e| e.to_string())?;
                let mut line = String::new();
                std::io::BufRead::read_line(&mut r, &mut line).map_err(|e| e.to_string())?;
                results.push(serde_json::from_str(&line).map_err(|e| e.to_string())?);
            }
        }
        {
            let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let reader_stream = stream.try_clone().map_err(|e| e.to_string())?;
            let mut r = BufReader::new(reader_stream);
            let mut w = BufWriter::new(stream);
            for req in [
                format!("{{\"id\":4,\"method\":\"ping\",\"token\":\"{token_owned}\"}}\n"),
                format!("{{\"id\":5,\"method\":\"app.quit\",\"token\":\"{token_owned}\"}}\n"),
            ] {
                w.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
                w.flush().map_err(|e| e.to_string())?;
                let mut line = String::new();
                std::io::BufRead::read_line(&mut r, &mut line).map_err(|e| e.to_string())?;
                results.push(serde_json::from_str(&line).map_err(|e| e.to_string())?);
            }
        }
        Ok(results)
    });

    let mut tcp_app = UiApp::new();
    serve_control_listener_with_handler(&mut tcp_app, &listener, &auth, |ui, req| -> (ControlResponse, ControlLoopAction) {
        if req.method == "test.panic" {
            panic!("tcp handler boom");
        }
        dispatch_request(ui, req)
    })?;
    let responses = client.join().map_err(|_| "client thread panicked")??;
    assert_eq!(responses.len(), 5);
    assert_eq!(responses[0]["ok"], serde_json::json!(true));
    assert_eq!(responses[1]["ok"], serde_json::json!(false));
    assert_eq!(responses[1]["error_detail"]["code"], serde_json::json!("internal_panic"));
    assert_eq!(responses[2]["ok"], serde_json::json!(true));
    assert_eq!(responses[3]["ok"], serde_json::json!(true));
    assert_eq!(responses[4]["result"]["quit"], serde_json::json!(true));
    Ok(())
}

#[test]
fn r1_s10_04_idle_client_timeout_drops_only_stalled_connection() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{self, BufRead, Read};

    use super::{ControlAuth, dispatch_request, serve_control_stream_with_handler};
    use crate::UiApp;

    struct PartialThenTimeoutReader {
        step: usize,
    }

    impl Read for PartialThenTimeoutReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::TimedOut, "simulated idle read timeout"))
        }
    }

    impl BufRead for PartialThenTimeoutReader {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            match self.step {
                0 => {
                    self.step = 1;
                    Ok(b"{\"id\":1")
                }
                _ => Err(io::Error::new(io::ErrorKind::TimedOut, "simulated idle read timeout")),
            }
        }

        fn consume(&mut self, _amt: usize) {}
    }

    let auth = ControlAuth::from_token("timeout-stream-secret")?;
    let mut app = UiApp::new();
    let mut reader = PartialThenTimeoutReader { step: 0 };
    let mut out = Vec::new();
    let quit = serve_control_stream_with_handler(&mut app, &mut reader, &mut out, &auth, dispatch_request)?;
    assert!(!quit, "idle client timeout must close only the stalled stream, not quit server");
    assert!(out.is_empty(), "partial unframed JSON must not produce a response");

    {
        use std::io::{BufReader, BufWriter, ErrorKind, Write};
        use std::net::{SocketAddr, TcpStream};
        use std::time::Duration;

        use super::{bind_control_tcp_listener, serve_control_listener};

        let listener = match bind_control_tcp_listener(SocketAddr::from(([127, 0, 0, 1], 0))) {
            Err(err) if err.kind() == ErrorKind::PermissionDenied => return Ok(()),
            other => other?,
        };
        let addr = listener.local_addr()?;
        match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
            Ok(probe) => {
                drop(probe);
                let _ = listener.accept();
            }
            Err(err) if matches!(err.kind(), ErrorKind::PermissionDenied | ErrorKind::TimedOut) => return Ok(()),
            Err(err) => return Err(Box::new(err)),
        }

        let server_auth = auth.clone();
        let server = std::thread::spawn(move || {
            let mut srv_app = UiApp::new();
            serve_control_listener(&mut srv_app, &listener, &server_auth)
        });

        let mut stalled = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
        stalled.write_all(b"{\"id\":1")?;
        stalled.flush()?;
        std::thread::sleep(Duration::from_millis(150));

        let client_b = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
        let _ = client_b.set_read_timeout(Some(Duration::from_secs(4)));
        let mut r = BufReader::new(client_b.try_clone()?);
        let mut w = BufWriter::new(client_b);
        let tok = auth.as_str();
        w.write_all(format!("{{\"id\":2,\"method\":\"ping\",\"token\":\"{tok}\"}}\n").as_bytes())?;
        w.flush()?;
        let mut reply = String::new();
        std::io::BufRead::read_line(&mut r, &mut reply)?;
        let parsed: serde_json::Value = serde_json::from_str(&reply)?;
        assert_eq!(parsed["ok"], serde_json::json!(true), "second client should succeed once stalled client times out: {parsed}");

        w.write_all(format!("{{\"id\":3,\"method\":\"app.quit\",\"token\":\"{tok}\"}}\n").as_bytes())?;
        w.flush()?;
        drop(stalled);
        let server_res = server.join().map_err(|_| "server thread panicked")?;
        assert!(server_res.is_ok(), "server should exit cleanly after app.quit: {server_res:?}");
    }

    Ok(())
}

#[test]
fn r1_s10_05_batch_step_limit_and_max_frame_size_enforced() -> Result<(), Box<dyn std::error::Error>> {
    use super::{ControlResponse, MAX_CONTROL_BATCH_STEPS, MAX_CONTROL_LINE_BYTES, handle_control_line, serialize_response};
    use crate::UiApp;

    let mut app = UiApp::new();
    let initial_rulers = app.canvas_dialogs.rulers_visible;

    // 1. Reject batches exceeding MAX_CONTROL_BATCH_STEPS immediately without executing/mutating.
    let mut too_many = vec![serde_json::json!({"command": "ui.rulers.toggle"})];
    too_many.extend((0..MAX_CONTROL_BATCH_STEPS).map(|_| serde_json::json!({"command": "ui.zoom.fitSheet"})));
    assert_eq!(too_many.len(), MAX_CONTROL_BATCH_STEPS + 1);
    let req = serde_json::json!({
        "id": "too-many",
        "method": "command.batch",
        "params": { "atomic": true, "commands": too_many }
    })
    .to_string();
    let raw_resp = handle_control_line(&mut app, &req);
    let parsed: serde_json::Value = serde_json::from_str(&raw_resp)?;
    assert_eq!(parsed["id"], serde_json::json!("too-many"));
    assert_eq!(parsed["ok"], serde_json::json!(false));
    assert!(parsed["error"].as_str().is_some_and(|e| e.contains("maximum step limit")));
    assert_eq!(app.canvas_dialogs.rulers_visible, initial_rulers);

    // 2. Reject cumulative batch payloads exceeding MAX_CONTROL_LINE_BYTES and preserve atomic rollback.
    let mut big_csv = String::from("Label\n");
    let row_text = "value-0123456789abcdef-0123456789abcdef\n";
    for _ in 0..1_200 {
        big_csv.push_str(row_text);
    }
    app.execute_command("table.importCsv", serde_json::json!({ "sheet_id": "d-big", "archetype": "column", "csv": big_csv }))?;
    let mut overflowing_cmds = vec![serde_json::json!({"command": "ui.rulers.toggle"})];
    overflowing_cmds.extend((0..500).map(|_| serde_json::json!({"command": "table.exportCsv", "params": {"sheet_id": "d-big"}})));
    let overflow_req = serde_json::json!({
        "id": "overflow-batch",
        "method": "command.batch",
        "params": { "atomic": true, "commands": overflowing_cmds }
    })
    .to_string();
    let overflow_resp = handle_control_line(&mut app, &overflow_req);
    assert!(overflow_resp.len() < MAX_CONTROL_LINE_BYTES);
    let overflow_parsed: serde_json::Value = serde_json::from_str(&overflow_resp)?;
    assert_eq!(overflow_parsed["id"], serde_json::json!("overflow-batch"));
    assert_eq!(overflow_parsed["ok"], serde_json::json!(false));
    assert!(overflow_parsed["error"].as_str().is_some_and(|e| e.contains("maximum control line size")));
    assert_eq!(app.canvas_dialogs.rulers_visible, initial_rulers, "atomic batch must roll back before returning frame overflow");

    // 3. Enforce MAX_CONTROL_LINE_BYTES directly in serialize_response, preserving bounded ID.
    let oversized = ControlResponse::ok(serde_json::json!("big-frame"), serde_json::json!({ "blob": "x".repeat(MAX_CONTROL_LINE_BYTES) }));
    let bounded = serialize_response(&oversized);
    assert!(bounded.len() < MAX_CONTROL_LINE_BYTES);
    let bounded_val: serde_json::Value = serde_json::from_str(&bounded)?;
    assert_eq!(bounded_val["id"], serde_json::json!("big-frame"));
    assert_eq!(bounded_val["ok"], serde_json::json!(false));
    assert!(bounded_val["error"].as_str().is_some_and(|e| e.contains("exceeds maximum control line size")));

    Ok(())
}

#[test]
fn r1_s10_06_atomic_batch_rollback_preserves_multi_entry_undo_and_clean_state() -> Result<(), Box<dyn std::error::Error>> {
    use super::{ControlRequest, dispatch_request_with_hook, handle_control_line};
    use crate::UiApp;

    let mut app = UiApp::new();
    app.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "ds-base", "title": "Base", "cols": 2, "rows": 10 }))?;
    for step in 0..12 {
        app.execute_command(
            "table.setCells",
            serde_json::json!({
                "sheet_id": "ds-base",
                "edits": [{ "row": 0, "col": 0, "value": f64::from(step + 1) }]
            }),
        )?;
    }
    // Mark session saved/clean at undo_depth = 13 while retaining full prior undo stack.
    app.session_mut().set_file_path(Some(std::path::PathBuf::from("project.curvebook")), true);
    let baseline_undo_depth = app.session().undo_depth();
    assert!(baseline_undo_depth >= 13);
    assert!(!app.session().is_dirty());
    let baseline_doc = app.document().clone();
    let baseline_locale = app.locale.clone();
    let baseline_rulers = app.canvas_dialogs.rulers_visible;

    // 1. Read-only atomic batch succeeds without mutating dirty/undo state.
    let ro_req = ControlRequest {
        id: serde_json::json!("ro-1"),
        method: String::from("command.batch"),
        params: serde_json::json!({
            "atomic": true,
            "commands": [
                { "command": "project.inspect", "params": {} },
                { "command": "table.exportCsv", "params": { "sheet_id": "ds-base" } }
            ]
        }),
    };
    let mut ro_rolled_back = true;
    let (ro_resp, _) = dispatch_request_with_hook(&mut app, ro_req, &mut |_app_ref, ctx| {
        ro_rolled_back = ctx.rolled_back;
        Ok(())
    });
    assert!(ro_resp.ok, "unexpected ro_resp failure: {:?}", ro_resp.error);
    assert!(!ro_rolled_back);
    assert_eq!(app.session().undo_depth(), baseline_undo_depth);
    assert!(!app.session().is_dirty());

    // 2. Mixed document + UI atomic batch rolls back via session undo without dropping prior undo history.
    let fail_req = ControlRequest {
        id: serde_json::json!("fail-1"),
        method: String::from("command.batch"),
        params: serde_json::json!({
            "atomic": true,
            "commands": [
                { "command": "sheet.createData", "params": { "sheet_id": "temp-fail", "title": "Temp" } },
                { "command": "table.setCells", "params": { "sheet_id": "ds-base", "edits": [{ "row": 0, "col": 0, "value": 999.0 }] } },
                { "command": "ui.locale.set", "params": { "locale": "de" } },
                { "command": "ui.rulers.toggle", "params": { "visible": !baseline_rulers } },
                { "command": "nonexistent.command", "params": {} }
            ]
        }),
    };
    let mut saw_rolled_back = false;
    let mut saw_steps = usize::MAX;
    let (fail_resp, _) = dispatch_request_with_hook(&mut app, fail_req, &mut |_app_ref, ctx| {
        saw_rolled_back = ctx.rolled_back;
        saw_steps = ctx.steps.len();
        Ok(())
    });
    assert!(!fail_resp.ok);
    assert!(saw_rolled_back, "hook must observe rolled_back=true so WAL ignores undo-driven redo depth change");
    assert_eq!(saw_steps, 0);
    assert_eq!(app.document(), &baseline_doc);
    assert_eq!(app.session().undo_depth(), baseline_undo_depth);
    assert!(!app.session().is_dirty());
    assert_eq!(app.session().file_path(), Some(std::path::Path::new("project.curvebook")));
    assert_eq!(app.locale, baseline_locale);
    assert_eq!(app.canvas_dialogs.rulers_visible, baseline_rulers);

    // 3. Atomic rollback when session was already dirty + batch undoes pre-batch entry then mutates forward.
    app.execute_command("table.setCells", serde_json::json!({ "sheet_id": "ds-base", "edits": [{ "row": 1, "col": 0, "value": 42.0 }] }))?;
    assert!(app.session().is_dirty());
    let dirty_doc = app.document().clone();
    let dirty_undo = app.session().undo_depth();
    let undo_then_mutate_req = serde_json::json!({
        "id": "fail-undo-mutate",
        "method": "command.batch",
        "params": {
            "atomic": true,
            "commands": [
                { "command": "edit.undo", "params": {} },
                { "command": "sheet.createData", "params": { "sheet_id": "temp-2", "title": "Temp2" } },
                { "command": "nonexistent.command", "params": {} }
            ]
        }
    })
    .to_string();
    let undo_mutate_resp: serde_json::Value = serde_json::from_str(&handle_control_line(&mut app, &undo_then_mutate_req))?;
    assert_eq!(undo_mutate_resp["ok"], serde_json::json!(false));
    assert_eq!(app.document(), &dirty_doc);
    assert_eq!(app.session().undo_depth(), dirty_undo);
    assert!(app.session().is_dirty());

    Ok(())
}

#[test]
fn r1_s10_08_strict_ui_parameter_validation_rejects_wrong_types() -> Result<(), Box<dyn std::error::Error>> {
    use super::handle_control_line;
    use crate::{ActiveDialog, UiApp};

    let mut app = UiApp::new();
    app.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "ds-1", "title": "Data", "cols": 2, "rows": 4 }))?;
    app.execute_command(
        "table.setCells",
        serde_json::json!({
            "sheet_id": "ds-1",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 },
                { "row": 1, "col": 0, "value": 2.0 },
                { "row": 2, "col": 0, "value": 3.0 },
                { "row": 0, "col": 1, "value": 4.0 },
                { "row": 1, "col": 1, "value": 5.0 },
                { "row": 2, "col": 1, "value": 7.0 }
            ]
        }),
    )?;
    let g = app.execute_command("graph.create", serde_json::json!({ "data_sheet_id": "ds-1", "kind": "column", "title": "G1" }))?;
    let graph_id = g.payload["sheet_id"].as_str().ok_or("missing graph_id")?.to_owned();
    let an = app.execute_command(
        "analysis.run",
        serde_json::json!({
            "source_sheet_id": "ds-1",
            "kind": {
                "DescriptiveStats": {
                    "aggregation": "RowMeans",
                    "custom_upper_percentile": null,
                    "run_normality_battery": true,
                    "hypothetical_value": null
                }
            }
        }),
    )?;
    let res_id = an.payload["sheet_id"].as_str().ok_or("missing result_id")?.to_owned();

    // Set recognizable shortcut + ruler + split state that wrong-typed params must NOT clobber.
    app.shortcuts.set_shortcut("ui.gallery.toggle", "Alt+Shift+G")?;
    let custom_shortcut = app.shortcuts.active_combo("ui.gallery.toggle").ok_or("missing shortcut")?.to_owned();
    let initial_rulers = app.canvas_dialogs.rulers_visible;
    let initial_split = app.split.enabled;

    let bad_cases = [
        serde_json::json!({"id": 1, "method": "ui.rulers.toggle", "params": {"visible": "false"}}),
        serde_json::json!({"id": 2, "method": "ui.rulers.toggle", "params": {"unit": 123}}),
        serde_json::json!({"id": 3, "method": "ui.shortcut.reset", "params": {"command_id": 123}}),
        serde_json::json!({"id": 4, "method": "ui.shortcut.reset", "params": {"command_id": ""}}),
        serde_json::json!({"id": 5, "method": "ui.shortcut.set", "params": {"command_id": "ui.gallery.toggle", "shortcut": 99}}),
        serde_json::json!({"id": 6, "method": "ui.gridOverlay.toggle", "params": {"visible": "no"}}),
        serde_json::json!({"id": 7, "method": "ui.split.toggle", "params": {"enabled": "no"}}),
        serde_json::json!({"id": 8, "method": "ui.split.toggle", "params": {"ratio": "half"}}),
        serde_json::json!({"id": 9, "method": "ui.result.inspectDiagnostics", "params": {"result_sheet_id": res_id, "tab_index": "foo"}}),
        serde_json::json!({"id": 10, "method": "ui.inspector.open", "params": {"sheet_id": graph_id, "axis": 123}}),
        serde_json::json!({"id": 11, "method": "ui.inspector.open", "params": {"sheet_id": graph_id, "axis": "z"}}),
        serde_json::json!({"id": 12, "method": "ui.print.open", "params": {"printer": 123}}),
        serde_json::json!({"id": 13, "method": "ui.print.open", "params": {"copies": "two"}}),
        serde_json::json!({"id": 14, "method": "ui.formatPoints.open", "params": {"sheet_id": graph_id, "points": [{"series_index": "foo", "point_index": 0}]}}),
        serde_json::json!({"id": 15, "method": "ui.formatPoints.open", "params": {"sheet_id": graph_id, "points": "bad"}}),
        serde_json::json!({"id": 16, "method": "ui.navigator.toggle", "params": "wrong-type"}),
        serde_json::json!({"id": 17, "method": "ui.invoke_menu", "params": {"command_id": 123, "path": "File"}}),
        serde_json::json!({"id": 18, "method": "ui.invoke_menu", "params": {"command_id": "ui.gallery.toggle", "params": "not-an-object"}}),
        serde_json::json!({"id": 19, "method": "ui.inspect", "params": {"include_bounds": "yes"}}),
        serde_json::json!({"id": 20, "method": "command.batch", "params": {"atomic": "yes", "commands": []}}),
    ];

    for req in bad_cases {
        let reply_str = handle_control_line(&mut app, &req.to_string());
        let parsed: serde_json::Value = serde_json::from_str(&reply_str)?;
        assert_eq!(parsed["ok"], serde_json::json!(false), "expected validation failure for request {req}: {reply_str}");
    }

    // Verify none of the rejected requests silently triggered defaults or reset_all().
    assert_eq!(app.shortcuts.active_combo("ui.gallery.toggle"), Some(custom_shortcut.as_str()));
    assert_eq!(app.canvas_dialogs.rulers_visible, initial_rulers);
    assert_eq!(app.split.enabled, initial_split);

    // Open FormatSelectedPoints dialog and confirm retired ui.answer_dialog is rejected cleanly.
    let open_reply: serde_json::Value = serde_json::from_str(&handle_control_line(
        &mut app,
        &serde_json::json!({
            "id": "open-fp",
            "method": "ui.formatPoints.open",
            "params": { "sheet_id": graph_id, "points": [{ "series_index": 0, "point_index": 0 }] }
        })
        .to_string(),
    ))?;
    assert_eq!(open_reply["ok"], serde_json::json!(true));

    let retired_reply: serde_json::Value = serde_json::from_str(&handle_control_line(
        &mut app,
        &serde_json::json!({"id": "ans1", "method": "ui.answer_dialog", "params": {"action": "ok"}}).to_string(),
    ))?;
    assert_eq!(retired_reply["ok"], serde_json::json!(false), "retired ui.answer_dialog must be rejected: {retired_reply}");
    assert_ne!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "rejected ui.answer_dialog must not commit/close dialog");

    Ok(())
}

#[test]
fn doc_export_supports_emf_tsv_pdf_version_ttf_font_and_direct_path() -> Result<(), Box<dyn std::error::Error>> {
    use super::handle_control_line;
    use crate::UiApp;

    let mut app = UiApp::new();
    app.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "ds-exp", "title": "ExportData", "cols": 2, "rows": 3 }))?;
    app.execute_command(
        "table.setCells",
        serde_json::json!({
            "sheet_id": "ds-exp",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 },
                { "row": 1, "col": 0, "value": 2.0 },
                { "row": 0, "col": 1, "value": 10.0 },
                { "row": 1, "col": 1, "value": 20.0 }
            ]
        }),
    )?;
    let g = app.execute_command("graph.create", serde_json::json!({ "data_sheet_id": "ds-exp", "kind": "xy", "title": "ExportGraph" }))?;
    let graph_id = g.payload["sheet_id"].as_str().ok_or("missing graph_id")?.to_owned();

    let dir = std::env::temp_dir().join(format!("cb_control_doc_export_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;

    // 1. Inline TSV uses tab delimiter; csv_delimiter overrides it.
    let tsv_reply: serde_json::Value = serde_json::from_str(&handle_control_line(
        &mut app,
        &serde_json::json!({ "id": "tsv-1", "method": "doc.export", "params": { "format": "tsv", "sheet_id": "ds-exp" } }).to_string(),
    ))?;
    assert_eq!(tsv_reply["ok"], serde_json::json!(true), "tsv export failed: {tsv_reply}");
    let tsv_b64 = tsv_reply["result"]["data_base64"].as_str().ok_or("missing tsv base64")?;
    let tsv_text = String::from_utf8(curvebook_platform::base64::decode(tsv_b64)?)?;
    assert!(tsv_text.contains('\t'), "expected tab delimiter in TSV export: {tsv_text:?}");

    let semi_reply: serde_json::Value = serde_json::from_str(&handle_control_line(
        &mut app,
        &serde_json::json!({ "id": "tsv-2", "method": "doc.export", "params": { "format": "tsv", "sheet_id": "ds-exp", "csv_delimiter": ";" } })
            .to_string(),
    ))?;
    assert_eq!(semi_reply["ok"], serde_json::json!(true));
    let semi_text = String::from_utf8(curvebook_platform::base64::decode(semi_reply["result"]["data_base64"].as_str().ok_or("missing b64")?)?)?;
    assert!(semi_text.contains(';'), "expected explicit delimiter override: {semi_text:?}");

    // 2. Direct-to-disk EMF export creates parent dir and omits data_base64.
    let emf_path = dir.join("nested").join("figure.emf");
    let emf_reply: serde_json::Value = serde_json::from_str(&handle_control_line(
        &mut app,
        &serde_json::json!({
            "id": "emf-1",
            "method": "doc.export",
            "params": { "format": "emf", "sheet_id": graph_id, "path": emf_path.display().to_string() }
        })
        .to_string(),
    ))?;
    assert_eq!(emf_reply["ok"], serde_json::json!(true), "emf export failed: {emf_reply}");
    assert_eq!(emf_reply["result"]["exported"], serde_json::json!(true));
    assert!(emf_reply["result"].get("data_base64").is_none(), "direct path export must omit data_base64: {emf_reply}");
    let emf_bytes = std::fs::read(&emf_path)?;
    assert_eq!(emf_reply["result"]["bytes_written"], serde_json::json!(emf_bytes.len()));
    assert!(emf_bytes.len() > 44 && emf_bytes.get(40..44) == Some(b" EMF"), "expected valid EMF signature");

    // 3. PDF 1.4 with embedded TrueType font via ttf_font writes directly to disk.
    let ttf_path = dir.join("minimal.ttf");
    std::fs::write(&ttf_path, curvebook_text::build_minimal_truetype_font())?;
    let pdf_path = dir.join("figure_v14.pdf");
    let pdf_reply: serde_json::Value = serde_json::from_str(&handle_control_line(
        &mut app,
        &serde_json::json!({
            "id": "pdf-1",
            "method": "doc.export",
            "params": {
                "format": "pdf",
                "sheet_id": graph_id,
                "pdf_version": "1.4",
                "ttf_font": ttf_path.display().to_string(),
                "path": pdf_path.display().to_string()
            }
        })
        .to_string(),
    ))?;
    assert_eq!(pdf_reply["ok"], serde_json::json!(true), "pdf export failed: {pdf_reply}");
    assert_eq!(pdf_reply["result"]["exported"], serde_json::json!(true));
    assert!(pdf_reply["result"].get("data_base64").is_none());
    let pdf_bytes = std::fs::read(&pdf_path)?;
    assert!(pdf_bytes.starts_with(b"%PDF-1.4\n"), "expected PDF 1.4 header");
    let pdf_latin1: String = pdf_bytes.iter().map(|&b| char::from(b)).collect();
    assert!(
        pdf_latin1.contains("/Subtype /Type0") && pdf_latin1.contains("/Subtype /CIDFontType2") && pdf_latin1.contains("/FontFile2"),
        "expected embedded Type0/CIDFontType2 TrueType font in PDF"
    );

    // 4. Invalid ttf_font file is rejected cleanly.
    let bad_ttf = dir.join("not_a_font.ttf");
    std::fs::write(&bad_ttf, b"not a valid sfnt binary")?;
    let bad_font_reply: serde_json::Value = serde_json::from_str(&handle_control_line(
        &mut app,
        &serde_json::json!({
            "id": "pdf-bad-font",
            "method": "doc.export",
            "params": { "format": "pdf", "sheet_id": graph_id, "ttf_font": bad_ttf.display().to_string() }
        })
        .to_string(),
    ))?;
    assert_eq!(bad_font_reply["ok"], serde_json::json!(false));

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn gap_06_m1_doc_export_transparent_bg_policy_and_path_warnings() -> Result<(), Box<dyn std::error::Error>> {
    use super::handle_control_line;
    use crate::UiApp;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CurveSamplePoint, DataSheet, FittedCurveOverlay, GraphSheet, NonlinearFitSpec, ProjectDocument,
        RegressionOverlaySpec, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };

    let mut base_doc = ProjectDocument::new("Transparent Export")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    for (r, (x, y)) in [(1.0, 10.0), (2.0, 21.0), (3.0, 29.0)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x))?;
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new("ds-tb", "Dose Response", TableArchetype::Xy(xy))?;
    base_doc.add_data_sheet(ds.clone())?;
    let graph = GraphSheet::new_uninitialized_for_data("g-tb", &ds)?;
    base_doc.add_graph_sheet(graph)?;
    let graph_id = String::from("g-tb");
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(base_doc));

    // 1. Supported figure formats honor `transparent_bg: true`.
    let svg_opaque: serde_json::Value = serde_json::from_str(&handle_control_line(
        &mut app,
        &serde_json::json!({ "id": "svg-op", "method": "doc.export", "params": { "format": "svg", "sheet_id": graph_id, "transparent_bg": false } })
            .to_string(),
    ))?;
    let svg_trans: serde_json::Value = serde_json::from_str(&handle_control_line(
        &mut app,
        &serde_json::json!({ "id": "svg-tr", "method": "doc.export", "params": { "format": "svg", "sheet_id": graph_id, "transparent_bg": true } })
            .to_string(),
    ))?;
    assert_eq!(svg_opaque["ok"], serde_json::json!(true));
    assert_eq!(svg_trans["ok"], serde_json::json!(true));
    assert_ne!(svg_opaque["result"]["data_base64"], svg_trans["result"]["data_base64"], "transparent SVG must differ from opaque SVG");

    for fmt in ["png", "tiff"] {
        let reply: serde_json::Value = serde_json::from_str(&handle_control_line(
            &mut app,
            &serde_json::json!({ "id": fmt, "method": "doc.export", "params": { "format": fmt, "sheet_id": graph_id, "dpi": 72, "transparent_bg": true } }).to_string(),
        ))?;
        assert_eq!(reply["ok"], serde_json::json!(true), "{fmt} with transparent_bg=true failed: {reply}");
    }

    // 2. Unsupported formats reject `transparent_bg: true` with structured `bad_input` rather than silently ignoring it.
    for (fmt, sheet) in [("pdf", graph_id.as_str()), ("emf", graph_id.as_str()), ("csv", "ds-tb"), ("tsv", "ds-tb"), ("json", "ds-tb")] {
        let err_reply: serde_json::Value = serde_json::from_str(&handle_control_line(
            &mut app,
            &serde_json::json!({ "id": format!("bad-{fmt}"), "method": "doc.export", "params": { "format": fmt, "sheet_id": sheet, "transparent_bg": true } }).to_string(),
        ))?;
        assert_eq!(err_reply["ok"], serde_json::json!(false), "{fmt} must reject transparent_bg=true: {err_reply}");
        assert_eq!(err_reply["error_detail"]["code"], serde_json::json!("bad_input"), "{fmt}: {err_reply}");
        assert_eq!(err_reply["error_detail"]["details"]["pointer"], serde_json::json!("/transparent_bg"), "{fmt}: {err_reply}");
    }

    // 3. Explicit `transparent_bg: false` on opaque formats is also rejected with structured `bad_input` (D8a-1).
    for fmt in ["pdf", "emf"] {
        let err_reply: serde_json::Value = serde_json::from_str(&handle_control_line(
            &mut app,
            &serde_json::json!({ "id": format!("bad-false-{fmt}"), "method": "doc.export", "params": { "format": fmt, "sheet_id": graph_id, "transparent_bg": false } }).to_string(),
        ))?;
        assert_eq!(err_reply["ok"], serde_json::json!(false), "{fmt} must reject transparent_bg=false: {err_reply}");
        assert_eq!(err_reply["error_detail"]["code"], serde_json::json!("bad_input"), "{fmt}: {err_reply}");
        assert_eq!(err_reply["error_detail"]["details"]["pointer"], serde_json::json!("/transparent_bg"), "{fmt}: {err_reply}");
    }

    // 4. Direct-to-disk `doc.export` on a graph with a pending (`Dirty`) regression fit emits `exported: true` + `warnings`.
    let mut doc = app.document().clone();
    let mut res =
        ResultSheet::new(AnalysisSpec::new("fit-dirty", "ds-tb", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear"))))?)?;
    res.status = ResultStatus::Dirty;
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 1.0, y: 10.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 3.0, y: 30.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    doc.add_result_sheet(res)?;
    let g_sheet = doc.graph_sheet_mut(&SheetId::new(&graph_id)).ok_or("missing graph")?;
    g_sheet.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-dirty"),
        sample_segments: 16,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let mut app_dirty = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let dir = std::env::temp_dir().join(format!("cb_control_doc_export_warn_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let out_svg = dir.join("dirty.svg");
    let warn_reply: serde_json::Value = serde_json::from_str(&handle_control_line(
        &mut app_dirty,
        &serde_json::json!({ "id": "warn-svg", "method": "doc.export", "params": { "format": "svg", "sheet_id": graph_id, "path": out_svg.display().to_string() } }).to_string(),
    ))?;
    assert_eq!(warn_reply["ok"], serde_json::json!(true), "dirty svg export failed: {warn_reply}");
    assert_eq!(warn_reply["result"]["exported"], serde_json::json!(true));
    let warnings = warn_reply["result"]["warnings"].as_array().ok_or("missing warnings array")?;
    assert!(
        warnings.iter().any(|w| w["code"] == serde_json::json!("pending_regression_result")),
        "expected pending_regression_result warning in doc.export path response: {warnings:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn live_control_screenshots_result_chaining_cluster_append_and_r9_7_policy() -> Result<(), Box<dyn std::error::Error>> {
    use super::dispatch_gui_action;
    use crate::UiApp;
    use crate::dialogs_canvas::{ActiveDialog, AssumptionDiagnosticBanner};
    use curvebook_doc::{AnalysisKind, CellCoord, CellValue, ChecklistStatus, ErrorCode, SheetId, TableArchetype, VariableRole};
    use serde_json::{Value, json};

    let mut app = UiApp::new();

    // 1. Disabled menu refuses with Conflict on empty workspace.
    let disabled = dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.formatPoints.open" }));
    assert_eq!(disabled.as_ref().err().map(|e| e.code), Some(ErrorCode::Conflict));

    // 2. Create heteroscedastic Column table, paste TSV via ui.type_text, run One-Way ANOVA.
    app.execute_command("sheet.createData", json!({ "sheet_id": "col-1", "kind": "column", "cols": 3, "rows": 5, "auto_graph": false }))?;
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "grid.cell.0.0.0" }))?;
    dispatch_gui_action(
        &mut app,
        "ui.type_text",
        json!({
            "widget_id": "grid.cell.0.0.0",
            "text": "10.0\t20.0\t50.0\n10.1\t35.0\t120.0\n10.2\t12.0\t30.0\n10.0\t48.0\t160.0\n10.1\t22.0\t95.0",
            "clear_existing": true
        }),
    )?;
    let commit_pending_analyze = |app: &mut UiApp| -> Result<(), Box<dyn std::error::Error>> {
        dispatch_gui_action(app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "modal.ok" }))?;
        assert!(app.canvas_dialogs.edit_params.pending_create);
        dispatch_gui_action(app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "modal.ok" }))?;
        Ok(())
    };
    dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "path": "Analyze/Analyze" }))?;
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "analyze.entry.stats.one_way_anova" }))?;
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "modal.ok" }))?;
    assert!(app.canvas_dialogs.edit_params.pending_create);
    // Opt into Ordinary one-way ANOVA (equal variances assumed) to exercise the variance-violation banner.
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "edit.anova.ordinary" }))?;
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "modal.ok" }))?;
    let res_id = app.document().result_sheets.last().ok_or("missing anova result sheet")?.id.as_str().to_owned();

    // 3. Open EditAnalysisParameters via Cmd+Shift+R; verify R1 disabled tab, invalid confidence guard,
    //    all 5 ui.screenshot targets, wheel alias, and Escape close.
    let press_edit = dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "r", "modifiers": { "meta": true, "shift": true } }))?;
    assert_eq!(press_edit.get("result_sheet_id").and_then(Value::as_str), Some(res_id.as_str()));
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    assert_eq!(
        dispatch_gui_action(&mut app, "ui.switch_tab", json!({ "tab": "repeated_measures" })).as_ref().err().map(|e| e.code),
        Some(ErrorCode::Conflict)
    );
    assert!(app.canvas_dialogs.edit_params.set_confidence_percent(150.0).is_err());
    for target in ["full_window", "workspace", "viewport", "canvas", "dialog"] {
        let shot = dispatch_gui_action(&mut app, "ui.screenshot", json!({ "target": target, "width_px": 480, "height_px": 320 }))?;
        let b64 = shot.get("data_base64").and_then(Value::as_str).ok_or("missing data_base64")?;
        assert!(b64.starts_with("iVBORw0KGgo"), "screenshot `{target}` must start with PNG magic prefix");
        assert!(shot.get("bytes_len").and_then(Value::as_u64).unwrap_or(0) > 64);
        assert!(shot.get("path").is_some_and(Value::is_null));
    }
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "wheel", "x": 400.0, "y": 240.0, "delta_y": 120.0 }))?;
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Escape" }))?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None);

    // 4. R9.7 diagnostics-only banner & applyRemediation rejection (zero mutation).
    let snap = dispatch_gui_action(&mut app, "ui.inspect", json!({ "scope": "all", "include_bounds": true }))?;
    assert!(snap.get("result_diagnostic_banner").is_some_and(Value::is_object));
    let rs_sid = SheetId::try_new(&res_id)?;
    let banner =
        AssumptionDiagnosticBanner::from_result(app.document().result_sheet(&rs_sid).ok_or("missing rs")?).ok_or("expected diagnostic banner")?;
    assert!(matches!(banner.severity, ChecklistStatus::Violated | ChecklistStatus::Warn));
    let undo_before = app.session().undo_depth();
    let count_before = app.document().result_sheets.len();
    // R27.2: Switch Interpret to Methods so the bottom banner surfaces when testing banner click.
    app.egui_views.trailing_studio.results_tab = crate::egui_shell::trailing_studio::ResultsStudioTab::Methods;
    let banner_click = dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "result.diagnostic_banner" }))?;
    assert_eq!(banner_click["mutated"], json!(false));
    assert_eq!(app.session().undo_depth(), undo_before);
    let rem_err = dispatch_gui_action(
        &mut app,
        "ui.invoke_menu",
        json!({ "command_id": "ui.result.applyRemediation", "params": { "result_sheet_id": res_id } }),
    )
    .err()
    .ok_or("applyRemediation must fail under QOL-7 diagnostics-only policy")?;
    assert!(rem_err.message().contains("diagnostics_only_policy"));
    assert_eq!(app.document().result_sheets.len(), count_before);

    // 5. ResultSheet -> Analyze... automatic sheet.extractResultTab chaining & ui.result.appendClusterColumn.
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "mv-1", "kind": "multiple_variables", "cols": 3, "rows": 6, "variables": ["F1", "F2", "F3"], "auto_family": false }),
    )?;
    app.execute_command(
        "table.setCells",
        json!({
            "sheet_id": "mv-1",
            "rows": [[1.0, 1.0, 2.0], [1.1, 0.9, 2.1], [0.9, 1.1, 1.9], [10.0, 10.0, 8.0], [10.2, 9.8, 8.2], [9.9, 10.1, 7.9]]
        }),
    )?;
    app.execute_command(
        "analysis.run",
        json!({ "source_sheet_id": "mv-1", "sheet_id": "res-pca", "kind": { "Multivariate": { "Pca": { "standardize": true, "parallel_analysis_seed": 7 } } } }),
    )?;
    app.execute_command("sheet.select", json!({ "sheet_id": "res-pca" }))?;
    let pca_sid = SheetId::try_new("res-pca")?;
    let scores_tab = app
        .document()
        .result_sheet(&pca_sid)
        .and_then(|rs| rs.tabs.iter().find(|t| t.id.contains("score")).or_else(|| rs.tabs.first()))
        .map(|t| t.id.clone())
        .ok_or("missing PCA tab")?;
    dispatch_gui_action(&mut app, "ui.switch_tab", json!({ "tab": scores_tab }))?;
    dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "path": "Analyze/Analyze" }))?;
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "analyze.entry.stats.descriptive" }))?;
    commit_pending_analyze(&mut app)?;
    let downstream_rs = app.document().result_sheets.last().ok_or("missing downstream ResultSheet")?;
    assert!(matches!(downstream_rs.analysis.kind, AnalysisKind::DescriptiveStats(_)));

    app.execute_command("sheet.select", json!({ "sheet_id": "mv-1" }))?;
    dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.analyze.open" }))?;
    app.canvas_dialogs.analyze.cluster_k_means_k = Some(2);
    app.canvas_dialogs.analyze.force_create_new_once = true;
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "analyze.search" }))?;
    dispatch_gui_action(&mut app, "ui.type_text", json!({ "text": "stats.clustering" }))?;
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "analyze.entry.stats.clustering" }))?;
    commit_pending_analyze(&mut app)?;
    let cl_id = app.document().result_sheets.last().ok_or("missing cluster sheet")?.id.as_str().to_owned();
    dispatch_gui_action(&mut app, "ui.switch_tab", json!({ "sheet_id": cl_id }))?;
    let append1 = dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.result.appendClusterColumn" }))?;
    assert_eq!(append1.pointer("/result/updated_existing").and_then(Value::as_bool), Some(false));
    let mv_sid = SheetId::try_new("mv-1")?;
    let mv_ds = app.document().data_sheet(&mv_sid).ok_or("missing mv-1")?;
    let TableArchetype::MultipleVariables(ref mv_tbl) = mv_ds.archetype else {
        return Err("expected MultipleVariables archetype".into());
    };
    assert_eq!(mv_tbl.variables.len(), 4);
    assert_eq!(mv_tbl.variables[3].title, "Cluster");
    assert_eq!(mv_tbl.variables[3].role, VariableRole::Categorical);
    assert!(matches!(mv_ds.archetype.data_cell(CellCoord::new(0, 3, 0)).map(|c| &c.value), Some(CellValue::Text(s)) if s.starts_with("Cluster ")));
    let append2 = dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.result.appendClusterColumn" }))?;
    assert_eq!(append2.pointer("/result/updated_existing").and_then(Value::as_bool), Some(true));
    Ok(())
}

#[test]
fn v9_edit_params_and_change_data_refuse_imported_result_sheets() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, ResultSheet, SheetId, TableArchetype};
    use serde_json::json;

    use super::dispatch_ui_edit_params_open;
    use crate::UiApp;

    let mut doc = ProjectDocument::new("Imported UI Guard")?;
    doc.add_data_sheet(DataSheet::new("d1", "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?))?)?;
    let imp_spec = AnalysisSpec::new_imported_snapshot("imp-1", Some(SheetId::new("d1")), "Imported ANOVA")?;
    let imp = ResultSheet::new_imported(imp_spec, "external_archive", "One-way ANOVA", "Snapshot from external archive")?;
    doc.add_result_sheet(imp)?;
    doc.active_sheet_id = Some(SheetId::new("imp-1"));

    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let snap = app.document().clone();
    let imp_id = SheetId::new("imp-1");
    assert!(!app.canvas_dialogs.open_edit_parameters(&snap, &imp_id), "open_edit_parameters must refuse imported sheets");
    assert!(!app.canvas_dialogs.open_change_data_analyzed(&snap, &imp_id), "open_change_data_analyzed must refuse imported sheets");

    let err = dispatch_ui_edit_params_open(&mut app, &json!({ "result_sheet_id": "imp-1" }))
        .expect_err("ui.editParams.open must return a read-only error for imported results");
    assert!(err.to_string().contains("read-only imported snapshot"), "unexpected error message: {err}");
    Ok(())
}

#[test]
fn shared_bounded_control_line_reader_handles_eof_oversized_timeout_and_shutdown() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{self, BufRead, Cursor, Read};
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    use super::{ControlLineReadStatus, drain_oversized_control_reader_briefly, read_bounded_control_line_with_deadlines};

    let shutdown = AtomicBool::new(false);
    let timeout = Duration::from_millis(50);

    // 1. Complete line followed by EOF.
    let mut cursor = Cursor::new(b"hello\n".to_vec());
    assert_eq!(
        read_bounded_control_line_with_deadlines(&mut cursor, 16, timeout, timeout, &shutdown)?,
        ControlLineReadStatus::Line(b"hello\n".to_vec())
    );
    assert_eq!(read_bounded_control_line_with_deadlines(&mut cursor, 16, timeout, timeout, &shutdown)?, ControlLineReadStatus::Eof);

    // 2. Oversized line rejected without consuming past cap; drain clears remainder cleanly.
    let mut big = Cursor::new(b"0123456789abcdef\nnext\n".to_vec());
    assert_eq!(read_bounded_control_line_with_deadlines(&mut big, 8, timeout, timeout, &shutdown)?, ControlLineReadStatus::Oversized);
    drain_oversized_control_reader_briefly(&mut big);
    assert_eq!(read_bounded_control_line_with_deadlines(&mut big, 16, timeout, timeout, &shutdown)?, ControlLineReadStatus::Line(b"next\n".to_vec()));

    // 3. Shutdown flag terminates immediately.
    let stopped = AtomicBool::new(true);
    let mut untouched = Cursor::new(b"ping\n".to_vec());
    assert_eq!(read_bounded_control_line_with_deadlines(&mut untouched, 16, timeout, timeout, &stopped)?, ControlLineReadStatus::Shutdown);

    // 4. Repeated WouldBlock trips idle timeout cleanly.
    struct AlwaysWouldBlock;
    impl Read for AlwaysWouldBlock {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::WouldBlock, "stalled"))
        }
    }
    impl BufRead for AlwaysWouldBlock {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            std::thread::sleep(Duration::from_millis(5));
            Err(io::Error::new(io::ErrorKind::WouldBlock, "stalled"))
        }
        fn consume(&mut self, _amt: usize) {}
    }
    let mut stalled = AlwaysWouldBlock;
    assert_eq!(
        read_bounded_control_line_with_deadlines(&mut stalled, 16, Duration::from_millis(20), Duration::from_millis(20), &shutdown)?,
        ControlLineReadStatus::IdleTimeout
    );
    Ok(())
}

#[test]
fn workspace_presets_family_navigation_axes_and_ui_diagnostics_routing() -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::json;

    use crate::egui_shell::trailing_studio::{GraphStudioTab, ResultsStudioTab};
    use crate::{UiApp, WorkspacePreset};

    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-f", "kind": "column", "cols": 2, "rows": 4, "auto_family": false }))?;
    for col in 0..2 {
        for row in 0..4 {
            app.execute_command("table.setCell", json!({ "sheet_id": "ds-f", "row": row, "col": col, "value": 10.0 + (row + col * 3) as f64 }))?;
        }
    }
    app.execute_command("analysis.run", json!({ "source_sheet_id": "ds-f", "sheet_id": "rs-f", "kind": "unpaired_t_test" }))?;
    app.execute_command("graph.create", json!({ "sheet_id": "gs-f", "data_sheet_id": "ds-f" }))?;
    app.sync_views();

    // 1. All 5 Workspace Presets apply distinct layouts and report active preset accurately.
    for (name, expected_preset) in [
        ("data_prep", WorkspacePreset::DataPrep),
        ("modeling", WorkspacePreset::Modeling),
        ("publication", WorkspacePreset::Publication),
        ("compact", WorkspacePreset::Compact),
        ("default", WorkspacePreset::Default),
    ] {
        super::dispatch_ui_command_as_ui(&mut app, "ui.workspace.preset", &json!({ "preset": name }))?;
        assert_eq!(app.active_workspace_preset(), Some(expected_preset));
    }

    // 2. Family navigation commands move between source and downstream sheets without changing scope,
    //    and select the scoped family in Navigator.
    app.execute_command("sheet.select", json!({ "sheet_id": "rs-f" }))?;
    super::dispatch_ui_command_as_ui(&mut app, "ui.family.goToSource", &json!({}))?;
    assert_eq!(app.document().active_sheet_id.as_ref().map(|s| s.as_str()), Some("ds-f"));
    assert_eq!(app.document().family_anchor_sheet_id.as_ref().map(|s| s.as_str()), Some("rs-f"));

    super::dispatch_ui_command_as_ui(&mut app, "ui.family.goToDownstream", &json!({}))?;
    assert_ne!(app.document().active_sheet_id.as_ref().map(|s| s.as_str()), Some("ds-f"));
    assert_eq!(app.document().family_anchor_sheet_id.as_ref().map(|s| s.as_str()), Some("rs-f"));

    // Scoped on rs-f: family is {ds-f, rs-f} (2 sheets).
    super::dispatch_ui_command_as_ui(&mut app, "ui.family.selectInNavigator", &json!({}))?;
    assert_eq!(app.egui_views.leading_dock.selected_sheet_ids.len(), 2);

    // Re-scoping on ds-f includes all 3 sheets ({ds-f, rs-f, gs-f}).
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-f", "mode": "navigator" }))?;
    super::dispatch_ui_command_as_ui(&mut app, "ui.family.selectInNavigator", &json!({}))?;
    assert_eq!(app.egui_views.leading_dock.selected_sheet_ids.len(), 3);

    // 3. `ui.inspector.openAxes` opens the Trailing Studio directly on Graph Axes.
    app.execute_command("sheet.select", json!({ "sheet_id": "gs-f" }))?;
    app.nav.inspector_open = false;
    super::dispatch_ui_command_as_ui(&mut app, "ui.inspector.openAxes", &json!({}))?;
    assert!(app.nav.inspector_open && !app.egui_views.trailing_collapsed_rail);
    assert_eq!(app.egui_views.trailing_studio.graph_tab, GraphStudioTab::Axes);

    // 4. `ui.result.inspectDiagnostics`: headless preserves closed inspector; UI opens Trailing Studio on Interpret & Diagnostics.
    app.execute_command("sheet.select", json!({ "sheet_id": "rs-f" }))?;
    app.nav.inspector_open = false;
    app.egui_views.trailing_collapsed_rail = true;
    super::dispatch_ui_command(&mut app, "ui.result.inspectDiagnostics", &json!({}))?;
    assert!(!app.nav.inspector_open);

    super::dispatch_ui_command_as_ui(&mut app, "ui.result.inspectDiagnostics", &json!({}))?;
    assert!(app.nav.inspector_open && !app.egui_views.trailing_collapsed_rail);
    assert_eq!(app.egui_views.trailing_studio.results_tab, ResultsStudioTab::Assumptions);
    Ok(())
}

#[test]
fn control_client_pool_evicts_oldest_pre_auth_and_caps_authenticated_independently() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{ControlClientPool, MAX_AUTHENTICATED_CONTROL_CLIENTS, MAX_PRE_AUTH_CONTROL_CLIENTS};

    let pool = ControlClientPool::new();
    let evicted_hooks_called = Arc::new(AtomicUsize::new(0));

    // Fill pre-auth queue to cap (16); none evicted yet.
    let mut pre_auth_slots = Vec::new();
    for _ in 0..MAX_PRE_AUTH_CONTROL_CLIENTS {
        let counter = Arc::clone(&evicted_hooks_called);
        let slot = pool
            .admit_pre_auth(Some(Box::new(move || {
                counter.fetch_add(1, Ordering::AcqRel);
            })))
            .expect("pre-auth admission must succeed while authenticated pool is empty");
        assert!(!slot.is_evicted());
        pre_auth_slots.push(slot);
    }
    assert_eq!(pool.pre_auth_count(), MAX_PRE_AUTH_CONTROL_CLIENTS);
    assert_eq!(evicted_hooks_called.load(Ordering::Acquire), 0);

    // Admitting one more evicts the oldest pre-auth slot and invokes its hook outside the lock.
    let mut newest = pool.admit_pre_auth(None).expect("pre-auth admission must evict oldest rather than fail");
    assert!(pre_auth_slots[0].is_evicted());
    assert!(!pre_auth_slots[1].is_evicted());
    assert_eq!(evicted_hooks_called.load(Ordering::Acquire), 1);
    assert_eq!(pool.pre_auth_count(), MAX_PRE_AUTH_CONTROL_CLIENTS);

    // Evicted slot cannot promote; newest slot promotes idempotently.
    assert!(!pre_auth_slots[0].promote_to_authenticated());
    assert!(newest.promote_to_authenticated());
    assert!(newest.promote_to_authenticated(), "promotion must be idempotent");
    assert_eq!(pool.authenticated_count(), 1);
    assert_eq!(pool.pre_auth_count(), MAX_PRE_AUTH_CONTROL_CLIENTS - 1);

    drop(pre_auth_slots);
    assert_eq!(pool.pre_auth_count(), 0);

    // Fill remaining authenticated slots up to MAX_AUTHENTICATED_CONTROL_CLIENTS (32).
    let mut authed = vec![newest];
    for _ in 1..MAX_AUTHENTICATED_CONTROL_CLIENTS {
        let mut slot = pool.admit_pre_auth(None).expect("admission succeeds below authenticated cap");
        assert!(slot.promote_to_authenticated());
        authed.push(slot);
    }
    assert_eq!(pool.authenticated_count(), MAX_AUTHENTICATED_CONTROL_CLIENTS);
    assert!(pool.admit_pre_auth(None).is_err(), "authenticated cap must reject new admissions");

    // Releasing one authenticated slot immediately allows a new admission + promotion.
    drop(authed.pop());
    assert_eq!(pool.authenticated_count(), MAX_AUTHENTICATED_CONTROL_CLIENTS - 1);
    let mut next = pool.admit_pre_auth(None).expect("freed authenticated slot allows admission");
    assert!(next.promote_to_authenticated());
    assert_eq!(pool.authenticated_count(), MAX_AUTHENTICATED_CONTROL_CLIENTS);
    drop(next);
    drop(authed);
    assert_eq!(pool.authenticated_count(), 0);
}

#[test]
fn read_bounded_control_line_with_eviction_observes_evicted_and_hard_deadline() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{self, BufRead, Read};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::{ControlLineReadStatus, MAX_PRE_AUTH_CONTROL_LINE_BYTES, read_bounded_control_line_with_eviction};

    struct WouldBlockReader;
    impl Read for WouldBlockReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(Duration::from_millis(5));
            Err(io::Error::new(io::ErrorKind::WouldBlock, "idle"))
        }
    }
    impl BufRead for WouldBlockReader {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            std::thread::sleep(Duration::from_millis(5));
            Err(io::Error::new(io::ErrorKind::WouldBlock, "idle"))
        }
        fn consume(&mut self, _amt: usize) {}
    }

    let shutdown = AtomicBool::new(false);
    let evicted = AtomicBool::new(true);
    let mut reader = WouldBlockReader;
    let status = read_bounded_control_line_with_eviction(
        &mut reader,
        MAX_PRE_AUTH_CONTROL_LINE_BYTES,
        Duration::from_secs(2),
        Duration::from_secs(2),
        None,
        &shutdown,
        Some(&evicted),
    )?;
    assert_eq!(status, ControlLineReadStatus::Shutdown);

    evicted.store(false, Ordering::Release);
    let hard_deadline = Instant::now() + Duration::from_millis(30);
    let status = read_bounded_control_line_with_eviction(
        &mut reader,
        MAX_PRE_AUTH_CONTROL_LINE_BYTES,
        Duration::from_secs(2),
        Duration::from_secs(2),
        Some(hard_deadline),
        &shutdown,
        Some(&evicted),
    )?;
    assert_eq!(status, ControlLineReadStatus::IdleTimeout);
    Ok(())
}

#[test]
fn ui_error_engine_preserves_structured_control_call_error_detail() {
    let engine_err = curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::NotFound, "sheet `missing` not found");
    let call_err = super::ControlCallError::from(crate::UiError::from(engine_err));
    assert!(call_err.message.contains("missing"));
    assert_eq!(call_err.detail.as_ref().and_then(|v| v.get("code")).and_then(serde_json::Value::as_str), Some("not_found"));

    let param_err = super::ControlCallError::from(crate::UiError::InvalidParam(String::from("bad dpi")));
    assert_eq!(param_err.message, "bad dpi");
    assert!(param_err.detail.is_none());
}

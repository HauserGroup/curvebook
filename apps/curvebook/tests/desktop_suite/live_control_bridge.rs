//! Live `--control` bridge, shared desktop window, GeometryStamp DPI settlement, frame hardening, and pointer gestures.
#![forbid(unsafe_code)]

use std::fs;
use std::io::{self, BufRead, BufReader, Cursor, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use curvebook::desktop_host::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};
use curvebook::gui_window::{CurveBookNativeApp, LiveControlChannel, LiveControlRequest};
use curvebook::live_control::{LiveControlBridge, serve_live_control_io, spawn_live_control_accept_loop};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CellCoord, LinearRegressionSpec, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
    SheetId,
};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::{JOURNAL_FILE_NAME, LOCKFILE_NAME, open_project_file};
use curvebook_platform::sync::Mutex;
use curvebook_ui_egui::theme::UiThemeMode;
use curvebook_ui_egui::{ActiveDialog, CONTROL_HTTP_FORBIDDEN_RESPONSE, ControlAuth, MAX_CONTROL_LINE_BYTES, UiApp, ViewportMetrics};
use eframe::egui;
use serde_json::{Value, json};

use crate::common::{
    InteractiveControlClient, NativeHarness, TempDirGuard, bind_loopback_probe_listener, bounds_rect, connect_loopback_rw, decode_base64,
    dispatch_via_bridge, drive_live_window_until_quit, new_egui_context, open_host_window, png_dimensions, read_jsonl_values, reserve_ephemeral_port,
    run_scripted_live_control, send_json_line, start_live_control_server_on_listener, step_window_frame,
};

fn find_grid_cell<'a>(inspect_resp: &'a Value, widget_id: &str) -> Option<&'a Value> {
    inspect_resp.pointer("/result/grid_cells")?.as_array()?.iter().find(|n| n.get("widget_id").and_then(Value::as_str) == Some(widget_id))
}

fn open_recovered_window(
    recovery_dir: &std::path::Path,
    owner: &str,
) -> Result<(DesktopHostRuntime, curvebook::desktop_host::DesktopWindowId), Box<dyn std::error::Error>> {
    let (session, journal, report) = Session::open_dir_with_recovery(recovery_dir, owner, 300_000, 1_000)?;
    let vp = ViewportMetrics::new(1280.0, 800.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        recovery_root: Some(recovery_dir.to_path_buf()),
        initial_viewport: vp,
        ..DesktopHostConfig::default()
    });
    let wid = rt.open_window_with_recovery(session, vp, recovery_dir.to_path_buf(), journal, Some(report))?;
    Ok((rt, wid))
}

fn drive_until(app: &mut CurveBookNativeApp, ctx: &egui::Context, done: &AtomicBool, secs: u64) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while !done.load(Ordering::Acquire) && Instant::now() < deadline {
        step_window_frame(app, ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn send_ok(w: &mut io::BufWriter<TcpStream>, r: &mut BufReader<TcpStream>, req: &Value) -> Result<Value, String> {
    let resp = send_json_line(w, r, req).map_err(|e| e.to_string())?;
    assert_eq!(resp["ok"], json!(true), "req {req} failed: {resp}");
    Ok(resp)
}

#[test]
fn shared_live_window_human_and_control_edits_render_repaint_and_persist() -> Result<(), Box<dyn std::error::Error>> {
    let Some((listener, addr)) = bind_loopback_probe_listener()? else { return Ok(()) };
    let tmp = TempDirGuard::new("shared-live-session")?;
    let (recovery_dir, save_path) = (tmp.child("recovery"), tmp.child("shared-study.curvebook"));
    let (mut rt, win_id) = open_recovered_window(&recovery_dir, "r73-live-owner")?;
    rt.dispatch(DesktopHostEvent::MenuAction { window_id: win_id, command_id: String::from("ui.rulers.toggle") })?;
    rt.window_mut(win_id)?
        .execute_and_journal("sheet.createData", json!({ "sheet_id": "human-ds", "title": "Human Table", "kind": "column", "cols": 1, "rows": 2 }))?;
    rt.window_mut(win_id)?.execute_and_journal("table.setCell", json!({ "sheet_id": "human-ds", "row": 0, "col": 0, "value": 11.25 }))?;

    let auth = ControlAuth::generate()?;
    let (mut server_guard, channel) = start_live_control_server_on_listener(listener, auth.clone())?;
    let ctx = new_egui_context();
    let repaint_count = Arc::new(AtomicUsize::new(0));
    let repaint_cb = Arc::clone(&repaint_count);
    ctx.set_request_repaint_callback(move |_| {
        repaint_cb.fetch_add(1, Ordering::Relaxed);
    });

    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_live_control(channel);
    step_window_frame(&mut app, &ctx);
    let _ = app.runtime_mut().dispatch(DesktopHostEvent::RedrawRequested { window_id: win_id })?;
    let initial_rgba = app.runtime().window(win_id)?.last_frame().ok_or("missing initial frame")?.rgba_bytes.clone();
    assert!(app.runtime().window(win_id)?.window_title().contains("Untitled *"));

    let repaints_before = repaint_count.load(Ordering::Relaxed);
    let (token_owned, save_path_str) = (auth.as_str().to_owned(), save_path.display().to_string());
    let (agent_done, human_done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (agent_done_c, human_done_c) = (Arc::clone(&agent_done), Arc::clone(&human_done));

    let client = std::thread::spawn(move || -> Result<(), String> {
        {
            let (mut r, mut w) = connect_loopback_rw(addr)?;
            let resp = send_json_line(&mut w, &mut r, &json!({"id": "unauth", "method": "ping"})).map_err(|e| e.to_string())?;
            assert_eq!((&resp["ok"], &resp["error_detail"]["code"]), (&json!(false), &json!("unauthorized")));
        }
        {
            let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            s.write_all(b"POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\n\r\n{}").map_err(|e| e.to_string())?;
            s.flush().map_err(|e| e.to_string())?;
            let mut reply = String::new();
            s.read_to_string(&mut reply).map_err(|e| e.to_string())?;
            assert_eq!(reply, CONTROL_HTTP_FORBIDDEN_RESPONSE);
        }
        {
            let (mut r, mut w) = connect_loopback_rw(addr)?;
            send_ok(&mut w, &mut r, &json!({"id": "a0", "method": "auth", "params": {"token": token_owned}}))?;
            assert_eq!(send_ok(&mut w, &mut r, &json!({"id": "a1", "method": "ui.state"}))?["result"]["rulers_visible"], json!(true));
            let insp = send_ok(&mut w, &mut r, &json!({"id": "a2", "method": "doc.inspect"}))?;
            assert!(insp["result"]["data_sheets"].as_array().is_some_and(|a| a.iter().any(|ds| ds["id"] == "human-ds")));
            for req in [
                json!({"id": "a3", "method": "sheet.createData", "params": {"sheet_id": "agent-xy", "graph_sheet_id": "agent-graph", "title": "Agent Curve", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": true}}),
                json!({"id": "a4", "method": "table.setXCells", "params": {"sheet_id": "agent-xy", "values": [1.0, 2.0, 3.0, 4.0]}}),
                json!({"id": "a5", "method": "table.setCells", "params": {"sheet_id": "agent-xy", "rows": [[10.0], [20.0], [40.0], [80.0]]}}),
                json!({"id": "a6", "method": "fit.run", "params": {"source_sheet_id": "agent-xy", "sheet_id": "agent-fit", "kind": "linear"}}),
                json!({"id": "a7", "method": "ui.theme.set", "params": {"mode": "dark"}}),
            ] {
                send_ok(&mut w, &mut r, &req)?;
            }
        }
        agent_done_c.store(true, Ordering::Release);
        let wait = Instant::now() + Duration::from_secs(5);
        while !human_done_c.load(Ordering::Acquire) {
            if Instant::now() >= wait {
                return Err(String::from("timed out waiting for mid-session human edit"));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        for (idx, req) in [
            json!({"id": "m1", "method": "doc.inspect", "token": token_owned}),
            json!({"id": "m2", "method": "render.preview", "token": token_owned, "params": {"sheet_id": "agent-graph", "width_px": 320, "height_px": 200}}),
            json!({"id": "m3", "method": "doc.export", "token": token_owned, "params": {"format": "svg", "sheet_id": "agent-graph"}}),
            json!({"id": "m4", "method": "ui.screenshot", "token": token_owned, "params": {"width_px": 320, "height_px": 200}}),
            json!({"id": "m5", "method": "engine.execute", "token": token_owned, "params": {"command_id": "project.save", "params": {"path": save_path_str}}}),
            json!({"id": "m6", "method": "ui.state", "token": token_owned}),
            json!({"id": "m7", "method": "app.quit", "token": token_owned}),
        ].into_iter().enumerate() {
            let (mut r, mut w) = connect_loopback_rw(addr)?;
            let resp = send_ok(&mut w, &mut r, &req)?;
            match idx {
                0 => assert!(resp["result"]["data_sheets"].as_array().is_some_and(|s| s.iter().any(|ds| ds["id"] == "human-mid"))),
                1 | 3 => assert!(resp["result"]["data_base64"].as_str().is_some_and(|b| b.starts_with("iVBORw0K"))),
                2 => assert!(resp["result"]["data_base64"].as_str().is_some_and(|b| !b.is_empty())),
                5 => assert_eq!(resp["result"]["dirty"], json!(false)),
                6 => assert_eq!(resp["result"]["quit"], json!(true)),
                _ => {}
            }
        }
        Ok(())
    });

    drive_until(&mut app, &ctx, &agent_done, 5);
    assert!(agent_done.load(Ordering::Acquire));
    app.runtime_mut().window_mut(win_id)?.execute_and_journal(
        "sheet.createData",
        json!({ "sheet_id": "human-mid", "title": "Human Mid-Session", "kind": "column", "cols": 1, "rows": 2 }),
    )?;
    app.runtime_mut()
        .window_mut(win_id)?
        .execute_and_journal("table.setCell", json!({ "sheet_id": "human-mid", "row": 0, "col": 0, "value": 77.5 }))?;
    human_done.store(true, Ordering::Release);

    let saw_close = drive_live_window_until_quit(&mut app, &ctx, Duration::from_secs(10));
    client.join().map_err(|_| "client panicked")??;
    assert!(app.close_confirmed() && saw_close && repaint_count.load(Ordering::Relaxed) > repaints_before);
    let _ = app.runtime_mut().dispatch(DesktopHostEvent::RedrawRequested { window_id: win_id })?;
    assert_ne!(initial_rgba, app.runtime().window(win_id)?.last_frame().ok_or("missing post frame")?.rgba_bytes);
    assert!(
        app.runtime().window(win_id)?.window_title() == "shared-study.curvebook — CurveBook" && !app.runtime().window(win_id)?.has_unsaved_changes()
    );

    app.finish_exit();
    server_guard.stop();
    assert!(!recovery_dir.join(LOCKFILE_NAME).exists());
    let reopened = open_project_file(&save_path)?;
    for (sid, r, expected) in [("human-ds", 0, 11.25), ("human-mid", 0, 77.5), ("agent-xy", 3, 80.0)] {
        assert_eq!(
            reopened.data_sheet(&SheetId::new(sid)).ok_or("missing sheet")?.cell(CellCoord::new(r, 0, 0)).and_then(|c| c.active_number()),
            Some(expected)
        );
    }
    assert!(reopened.result_sheet(&SheetId::new("agent-fit")).is_some() && reopened.graph_sheet(&SheetId::new("agent-graph")).is_some());
    Ok(())
}

#[test]
fn shared_live_window_shares_human_and_agent_state() -> Result<(), Box<dyn std::error::Error>> {
    let Some((listener, addr)) = bind_loopback_probe_listener()? else { return Ok(()) };
    let (mut rt, win_id) = open_host_window(true, false, None, 1280.0, 800.0)?;
    rt.dispatch(DesktopHostEvent::MenuAction { window_id: win_id, command_id: String::from("ui.rulers.toggle") })?;
    let auth = ControlAuth::generate()?;
    let (mut server_guard, channel) = start_live_control_server_on_listener(listener, auth.clone())?;
    let ctx = new_egui_context();
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_live_control(channel);

    let (token_owned, done) = (auth.as_str().to_owned(), Arc::new(AtomicBool::new(false)));
    let done_bg = Arc::clone(&done);
    let client = std::thread::spawn(move || -> Result<(), String> {
        let (mut r, mut w) = connect_loopback_rw(addr)?;
        for req in [
            json!({"id": "g0", "method": "auth", "params": {"token": token_owned}}),
            json!({"id": "g1", "method": "ping"}),
            json!({"id": "g2", "method": "ui.state"}),
            json!({"id": "g3", "method": "ui.invoke_menu", "params": {"path": "Analyze/Power and Sample Size"}}),
            json!({"id": "n0", "method": "ui.pointer_gesture", "params": {"action": "click", "widget_id": "dialog.button.next"}}),
            json!({"id": "e0", "method": "ui.pointer_gesture", "params": {"action": "click", "widget_id": "power.pilot.preset.medium"}}),
            json!({"id": "n1", "method": "ui.pointer_gesture", "params": {"action": "click", "widget_id": "dialog.button.next"}}),
            json!({"id": "n2", "method": "ui.pointer_gesture", "params": {"action": "click", "widget_id": "dialog.button.next"}}),
            json!({"id": "g4", "method": "ui.pointer_gesture", "params": {"action": "click", "widget_id": "dialog.button.create"}}),
            json!({"id": "g5", "method": "ui.screenshot", "params": {"target": "full_window"}}),
            json!({"id": "g6", "method": "app.quit"}),
        ] {
            let resp = send_ok(&mut w, &mut r, &req)?;
            if req["id"] == "g2" {
                assert_eq!(resp["result"]["rulers_visible"], json!(true));
            }
            if req["id"] == "g5" {
                assert!(resp["result"]["data_base64"].as_str().is_some_and(|b| b.starts_with("iVBORw0K")));
            }
        }
        done_bg.store(true, Ordering::Release);
        Ok(())
    });

    drive_until(&mut app, &ctx, &done, 10);
    client.join().map_err(|_| "client panicked")??;
    let live_ui = app.runtime().window(win_id)?.app();
    assert!(live_ui.canvas_dialogs.active_dialog == ActiveDialog::None && live_ui.document().total_sheet_count() >= 3);
    app.finish_exit();
    server_guard.stop();
    Ok(())
}

#[test]
fn shared_live_window_wal_recovery_and_human_close_unblocks_server() -> Result<(), Box<dyn std::error::Error>> {
    let Some((listener, addr)) = bind_loopback_probe_listener()? else { return Ok(()) };
    let tmp = TempDirGuard::new("live-wal-close")?;
    let recovery_dir = tmp.child("recovery");
    let (rt, win_id) = open_recovered_window(&recovery_dir, "r73-wal-owner")?;
    let auth = ControlAuth::generate()?;
    let (mut server_guard, channel) = start_live_control_server_on_listener(listener, auth.clone())?;
    let ctx = new_egui_context();
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_live_control(channel);

    let (done_tx, token_owned) = (Arc::new(AtomicBool::new(false)), auth.as_str().to_owned());
    let done_rx = Arc::clone(&done_tx);
    let client = std::thread::spawn(move || -> Result<(), String> {
        let (mut r, mut w) = connect_loopback_rw(addr)?;
        for req in [
            json!({"id": "w1", "method": "sheet.createData", "token": token_owned, "params": {"sheet_id": "wal-win-1", "title": "WAL Live", "kind": "column", "cols": 1, "rows": 2}}),
            json!({"id": "w2", "method": "table.setCell", "token": token_owned, "params": {"sheet_id": "wal-win-1", "row": 0, "col": 0, "value": 99.5}}),
        ] {
            send_ok(&mut w, &mut r, &req)?;
        }
        done_rx.store(true, Ordering::Release);
        Ok(())
    });

    drive_until(&mut app, &ctx, &done_tx, 5);
    client.join().map_err(|_| "wal client panicked")??;
    assert!(recovery_dir.join(JOURNAL_FILE_NAME).is_file());
    app.finish_exit();
    assert!(server_guard.shutdown_flag().load(Ordering::Acquire));
    server_guard.stop();
    assert!(!recovery_dir.join(LOCKFILE_NAME).exists());

    let (mut rec_session, rec_journal, _) = Session::open_dir_with_recovery(&recovery_dir, "verify-live-wal", 5_000, 2_000)?;
    assert_eq!(
        rec_session
            .document()
            .data_sheet(&SheetId::new("wal-win-1"))
            .ok_or("missing WAL sheet")?
            .cell(CellCoord::new(0, 0, 0))
            .and_then(|c| c.active_number()),
        Some(99.5)
    );
    let _ = rec_session.close_journal_cleanly(rec_journal)?;
    Ok(())
}

#[test]
fn live_control_server_rejects_oversized_frames_and_serves_concurrent_clients() -> Result<(), Box<dyn std::error::Error>> {
    let Some((listener, addr)) = bind_loopback_probe_listener()? else { return Ok(()) };
    let (rt, win_id) = open_host_window(false, false, None, 960.0, 640.0)?;
    let auth = ControlAuth::generate()?;
    let (mut server_guard, channel) = start_live_control_server_on_listener(listener, auth.clone())?;
    let ctx = new_egui_context();
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_live_control(channel);

    let token_owned = auth.as_str().to_owned();
    let client = std::thread::spawn(move || -> Result<(), String> {
        {
            let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            let mut reader = BufReader::new(s.try_clone().map_err(|e| e.to_string())?);
            let prefix = format!("{{\"id\":\"big\",\"token\":\"{token_owned}\",\"method\":\"ping\",\"pad\":\"");
            let _ = s.write_all(prefix.as_bytes());
            let (chunk, mut sent) = (vec![b'a'; 64 * 1024], prefix.len());
            while sent <= MAX_CONTROL_LINE_BYTES {
                match s.write_all(&chunk) {
                    Err(e) if matches!(e.kind(), ErrorKind::BrokenPipe | ErrorKind::ConnectionReset) => break,
                    Err(e) => return Err(e.to_string()),
                    Ok(()) => sent += chunk.len(),
                }
            }
            let _ = s.write_all(b"\"}\n");
            let _ = s.flush();
            let mut line = String::new();
            reader.read_line(&mut line).map_err(|e| e.to_string())?;
            let resp: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            assert!(resp["ok"] == json!(false) && resp["error"].as_str().is_some_and(|e| e.contains("exceeds")));
        }
        {
            let idle = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
            let (mut r, mut w) = connect_loopback_rw(addr)?;
            assert_eq!(
                send_json_line(&mut w, &mut r, &json!({"id": "c1", "method": "ping", "token": token_owned})).map_err(|e| e.to_string())?["ok"],
                json!(true)
            );
            assert_eq!(
                send_json_line(&mut w, &mut r, &json!({"id": "c2", "method": "app.quit", "token": token_owned})).map_err(|e| e.to_string())?["result"]
                    ["quit"],
                json!(true)
            );
            drop(idle);
        }
        Ok(())
    });

    assert!(drive_live_window_until_quit(&mut app, &ctx, Duration::from_secs(10)));
    client.join().map_err(|_| "concurrent client panicked")??;
    app.finish_exit();
    server_guard.stop();
    Ok(())
}

#[test]
fn live_control_frame_handles_invalid_utf8_auth_downgrade_and_http() -> Result<(), Box<dyn std::error::Error>> {
    let (mut rt, win_id) = open_host_window(false, false, None, 800.0, 600.0)?;
    let win = rt.window_mut(win_id)?;
    let auth = ControlAuth::from_token("r73-edge-case-token")?;

    let empty = win.dispatch_live_control_frame_with_hook(b"   \n", &auth, false, |_, _| Ok(()))?;
    assert!(empty.response_bytes.is_empty() && !empty.close_connection);

    let utf8_val: Value =
        serde_json::from_slice(&win.dispatch_live_control_frame_with_hook(b"\xff\xfe{\"id\":1}\n", &auth, true, |_, _| Ok(()))?.response_bytes)?;
    assert!(utf8_val["ok"] == json!(false) && utf8_val["error"].as_str().is_some_and(|e| e.contains("UTF-8")));

    let auth_ok = win.dispatch_live_control_frame_with_hook(
        format!("{{\"id\":1,\"method\":\"auth\",\"params\":{{\"token\":\"{}\"}}}}\n", auth.as_str()).as_bytes(),
        &auth,
        false,
        |_, _| Ok(()),
    )?;
    assert_eq!(auth_ok.auth_succeeded, Some(true));

    let bad_json: Value =
        serde_json::from_slice(&win.dispatch_live_control_frame_with_hook(b"{broken-json\n", &auth, true, |_, _| Ok(()))?.response_bytes)?;
    assert!(bad_json["error"].as_str().is_some_and(|e| e.contains("invalid control JSON")));

    let auth_bad = win.dispatch_live_control_frame_with_hook(
        b"{\"id\":2,\"method\":\"auth\",\"params\":{\"token\":\"wrong-secret\"}}\n",
        &auth,
        true,
        |_, _| Ok(()),
    )?;
    assert_eq!(auth_bad.auth_succeeded, Some(false));

    let rejected: Value = serde_json::from_slice(
        &win.dispatch_live_control_frame_with_hook(b"{\"id\":3,\"method\":\"ping\"}\n", &auth, false, |_, _| Ok(()))?.response_bytes,
    )?;
    assert_eq!(rejected["error_detail"]["code"], json!("unauthorized"));

    let http_out = win.dispatch_live_control_frame_with_hook(b"GET / HTTP/1.1\r\n", &auth, true, |_, _| Ok(()))?;
    assert!(String::from_utf8(http_out.response_bytes)? == CONTROL_HTTP_FORBIDDEN_RESPONSE && http_out.close_connection && !http_out.quit);
    Ok(())
}

#[test]
fn egui_live_control_column_scroll_inspect_click_screenshot() -> Result<(), Box<dyn std::error::Error>> {
    let (rt, win_id) = open_host_window(false, false, None, 1280.0, 800.0)?;
    let auth = ControlAuth::generate()?;
    let (bridge, channel) = LiveControlBridge::new(auth.clone());
    let (mut client, mut srv_reader, mut srv_writer) = InteractiveControlClient::pair(Some(Duration::from_millis(20)));
    let bridge_srv = bridge.clone();
    let srv_handle = std::thread::spawn(move || -> io::Result<()> { serve_live_control_io(&mut srv_reader, &mut srv_writer, &bridge_srv, |_| {}) });

    let (token, resize_trigger, resize_settled) = (auth.as_str().to_owned(), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (rt_c, rs_c) = (Arc::clone(&resize_trigger), Arc::clone(&resize_settled));

    let client_handle = std::thread::spawn(move || -> Result<(), String> {
        let m = json!({ "logical_width": 1280.0, "logical_height": 800.0, "scale_factor": 1.0 });
        for req in [
            json!({ "id": "0", "method": "auth", "params": { "token": token } }),
            json!({ "id": "1", "method": "sheet.createData", "params": { "sheet_id": "col-ctrl", "title": "Control Scroll Column", "kind": "column", "cols": 4, "rows": 80, "auto_graph": false } }),
            json!({ "id": "c0", "method": "table.setCell", "params": { "sheet_id": "col-ctrl", "row": 0, "col": 0, "value": 10.5 } }),
            json!({ "id": "c45", "method": "table.setCell", "params": { "sheet_id": "col-ctrl", "row": 45, "col": 1, "value": 987.65 } }),
        ] {
            assert_eq!(client.send(&req)?.get("ok"), Some(&json!(true)));
        }

        let pre = client.send(&json!({ "id": "2", "method": "ui.inspect", "params": { "scope": "grid", "include_bounds": true, "metrics": m } }))?;
        let top_bounds = bounds_rect(find_grid_cell(&pre, "grid.cell.0.0.0").ok_or("missing cell 0.0.0")?).ok_or("missing bounds")?;
        assert!(top_bounds[2] > 0.0 && top_bounds[3] > 0.0 && find_grid_cell(&pre, "grid.cell.45.1.0").and_then(bounds_rect).is_none());

        let pre_shot = client.send(
            &json!({ "id": "3", "method": "ui.screenshot", "params": { "target": "full_window", "width_px": 1280, "height_px": 800, "dpi": 96 } }),
        )?;
        let pre_png = decode_base64(pre_shot.pointer("/result/data_base64").and_then(Value::as_str).ok_or("missing pre png")?)?;
        assert_eq!(png_dimensions(&pre_png), Some((1280, 800)));

        let mut target_bounds = None;
        for step in 0..16 {
            assert_eq!(client.send(&json!({ "id": format!("s{step}"), "method": "ui.pointer_gesture", "params": { "action": "scroll", "x": top_bounds[0] + top_bounds[2] * 0.5, "y": top_bounds[1] + top_bounds[3] * 0.5, "delta_x": 0.0, "delta_y": -180.0, "metrics": m } }))?.get("ok"), Some(&json!(true)));
            let mid = client.send(
                &json!({ "id": format!("m{step}"), "method": "ui.inspect", "params": { "scope": "grid", "include_bounds": true, "metrics": m } }),
            )?;
            if let Some(cell) = find_grid_cell(&mid, "grid.cell.45.1.0")
                && let Some(b) = bounds_rect(cell)
                && b[2] > 0.0
                && b[3] > 0.0
                && b[1] + b[3] <= 660.0
            {
                assert_eq!(cell.pointer("/value/text"), Some(&json!("987.65")));
                target_bounds = Some(b);
                break;
            }
        }
        let tb = target_bounds.ok_or("scrolling did not reveal grid.cell.45.1.0")?;
        assert_eq!(client.send(&json!({ "id": "4", "method": "ui.pointer_gesture", "params": { "action": "click", "x": tb[0] + tb[2] * 0.5, "y": tb[1] + tb[3] * 0.5, "metrics": m } }))?.get("ok"), Some(&json!(true)));
        let post = client.send(&json!({ "id": "5", "method": "ui.inspect", "params": { "scope": "grid", "include_bounds": true, "metrics": m } }))?;
        let active = post.pointer("/result/grid_selection/active_cell").ok_or("missing active_cell")?;
        assert_eq!((active.get("row"), active.get("col")), (Some(&json!(45)), Some(&json!(1))));

        let post_shot = client.send(
            &json!({ "id": "6", "method": "ui.screenshot", "params": { "target": "full_window", "width_px": 1280, "height_px": 800, "dpi": 96 } }),
        )?;
        let post_png = decode_base64(post_shot.pointer("/result/data_base64").and_then(Value::as_str).ok_or("missing post png")?)?;
        assert!(png_dimensions(&post_png) == Some((1280, 800)) && pre_png != post_png);

        rt_c.store(true, Ordering::Release);
        let wait_start = Instant::now();
        while !rs_c.load(Ordering::Acquire) {
            if wait_start.elapsed() > Duration::from_secs(5) {
                return Err(String::from("timed out waiting for GeometryStamp resize settle"));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let shot = client.send(&json!({ "id": "7", "method": "ui.screenshot", "params": { "target": "full_window" } }))?;
        assert_eq!(
            (shot.pointer("/result/width_px"), shot.pointer("/result/height_px"), shot.pointer("/result/dpi")),
            (Some(&json!(1680)), Some(&json!(1050)), Some(&json!(144)))
        );
        assert_eq!(
            png_dimensions(&decode_base64(shot.pointer("/result/data_base64").and_then(Value::as_str).ok_or("missing resized")?)?),
            Some((1680, 1050))
        );
        let insp = client.send(&json!({ "id": "7b", "method": "ui.inspect", "params": { "scope": "grid", "include_bounds": true } }))?;
        let rb = bounds_rect(find_grid_cell(&insp, "grid.cell.45.1.0").ok_or("missing resized cell")?).ok_or("missing resized bounds")?;
        assert!(rb[2] > 0.0 && rb[3] > 0.0 && rb[0] + rb[2] <= 1680.0 && rb[1] + rb[3] <= 1050.0 && rb != tb);
        assert_eq!(client.send(&json!({ "id": "8", "method": "app.quit" }))?.pointer("/result/quit"), Some(&json!(true)));
        Ok(())
    });

    let ctx = new_egui_context();
    let mut native = CurveBookNativeApp::new(rt, win_id, None).with_live_control(channel);
    let deadline = Instant::now() + Duration::from_secs(15);
    while !client_handle.is_finished() && Instant::now() < deadline {
        let resized = resize_trigger.load(Ordering::Acquire);
        let (size, scale) = if resized { (egui::vec2(1120.0, 700.0), 1.5) } else { (egui::vec2(1280.0, 800.0), 1.0) };
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            focused: true,
            viewports: [(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(scale), ..Default::default() })]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        native.drain_synthetic_events_into(&mut raw);
        let mut out = ctx.run_ui(raw, |ui| native.step_ui(ui));
        out.textures_delta.clear();
        if resized && native.geometry_stamp().is_some_and(|s| s.settled && s.physical_width_px == 1680 && s.physical_height_px == 1050) {
            resize_settled.store(true, Ordering::Release);
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    bridge.signal_shutdown();
    client_handle.join().map_err(|_| "client panicked")??;
    srv_handle.join().map_err(|_| "server panicked")??;
    native.finish_exit();
    Ok(())
}

#[test]
fn cli_ui_backend_egui_env_override_live_control_and_preferences_ui_scale() -> Result<(), Box<dyn std::error::Error>> {
    let bin = env!("CARGO_BIN_EXE_curvebook");
    let help = Command::new(bin).arg("--help").output()?;
    assert!(help.status.success() && String::from_utf8_lossy(&help.stdout).contains("--ui-backend"));
    for bad in ["--ui-backend=unknown_backend", "--ui-backend=legacy"] {
        assert!(!Command::new(bin).arg(bad).output()?.status.success());
    }
    assert!(!Command::new(bin).env("CURVEBOOK_UI_BACKEND", "legacy").arg("--headless-once").output()?.status.success());

    let dir = TempDirGuard::new("cb-bin-egui")?;
    let ok = Command::new(bin)
        .env("CURVEBOOK_UI_BACKEND", "egui")
        .args(["--headless-once", "--portable-dir"])
        .arg(dir.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()?;
    assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));

    let auth = ControlAuth::generate()?;
    let (bridge, channel) = LiveControlBridge::new(auth.clone());
    let (rt, win_id) = open_host_window(true, false, None, 800.0, 500.0)?;
    let ctx = new_egui_context();
    let mut native = CurveBookNativeApp::new(rt, win_id, None).with_live_control(channel);
    let script = format!(
        "{{\"id\":\"0\",\"method\":\"auth\",\"params\":{{\"token\":\"{}\"}}}}\n{{\"id\":\"1\",\"method\":\"doc.inspect\"}}\n{{\"id\":\"2\",\"method\":\"ui.inspect\",\"params\":{{}}}}\n{{\"id\":\"3\",\"method\":\"ui.screenshot\",\"params\":{{\"width_px\":400,\"height_px\":260,\"dpi\":96}}}}\n{{\"id\":\"4\",\"method\":\"ui.invoke_menu\",\"params\":{{\"command_id\":\"ui.theme.set\",\"params\":{{\"mode\":\"dark\"}}}}}}\n",
        auth.as_str()
    );
    let replies = run_scripted_live_control(&mut native, &ctx, &bridge, script, |_| egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 500.0))),
        ..Default::default()
    })?;
    assert!(replies.len() == 5 && replies.iter().all(|r| r["ok"] == json!(true)) && replies[2]["result"]["toolbar"].is_array());
    assert_eq!((&replies[3]["result"]["width_px"], &replies[3]["result"]["height_px"]), (&json!(400), &json!(260)));
    assert_eq!(png_dimensions(&decode_base64(replies[3]["result"]["data_base64"].as_str().ok_or("missing b64")?)?), Some((400, 260)));
    if let Ok(Some(port)) = reserve_ephemeral_port() {
        assert!(port > 0);
    }
    Ok(())
}

#[test]
fn live_control_ui_scale_1_5_does_not_double_scale_inspect_or_screenshot() -> Result<(), Box<dyn std::error::Error>> {
    let (mut rt, win_id) = open_host_window(true, false, None, 800.0, 500.0)?;
    {
        let app = rt.window_mut(win_id)?.app_mut();
        app.set_ui_scale(1.5);
        let _ = app.dispatch_control_line(r#"{"id":"open-about","method":"app.about"}"#);
    }
    let auth = ControlAuth::generate()?;
    let (bridge, channel) = LiveControlBridge::new(auth.clone());
    let ctx = new_egui_context();
    let mut native = CurveBookNativeApp::new(rt, win_id, None).with_live_control(channel);
    let raw_for_ctx = |c: &egui::Context| {
        let ppp = c.pixels_per_point().max(1.0);
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0 / ppp, 750.0 / ppp))),
            viewports: [(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() })]
                .into_iter()
                .collect(),
            ..Default::default()
        }
    };
    for _ in 0..4 {
        let mut out = ctx.run_ui(raw_for_ctx(&ctx), |ui| native.step_ui(ui));
        out.textures_delta.clear();
        if native.geometry_stamp().is_some_and(|s| s.matches_target(1200, 750, 1.5)) {
            break;
        }
    }
    assert!(native.geometry_stamp().ok_or("missing stamp")?.matches_target(1200, 750, 1.5));

    let script = format!(
        "{{\"id\":\"a\",\"method\":\"auth\",\"params\":{{\"token\":\"{}\"}}}}\n{{\"id\":\"s\",\"method\":\"ui.screenshot\",\"params\":{{\"target\":\"full_window\"}}}}\n{{\"id\":\"i\",\"method\":\"ui.inspect\",\"params\":{{\"scope\":\"dialog\",\"include_bounds\":true}}}}\n",
        auth.as_str()
    );
    let replies = run_scripted_live_control(&mut native, &ctx, &bridge, script, raw_for_ctx)?;
    assert_eq!((&replies[1]["ok"], &replies[1]["result"]["width_px"], &replies[1]["result"]["height_px"]), (&json!(true), &json!(1200), &json!(750)));
    assert_eq!(png_dimensions(&decode_base64(replies[1]["result"]["data_base64"].as_str().ok_or("missing b64")?)?), Some((1200, 750)));
    let bounds = replies[2]["result"]["dialog"]["bounds"].as_array().ok_or("missing dialog.bounds")?;
    let [bx, by, bw, bh] = [0, 1, 2, 3].map(|i| bounds.get(i).and_then(Value::as_f64).unwrap_or(-1.0));
    assert!(replies[2]["ok"] == json!(true) && bx >= 0.0 && by >= 0.0 && bx + bw <= 1202.0 && by + bh <= 752.0 && bw < 760.0);
    Ok(())
}

#[test]
fn secondary_window_prefs_sync_per_request_token_64k_lift_and_live_screenshot_tab_idle() -> Result<(), Box<dyn std::error::Error>> {
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let persisted = Arc::new(Mutex::named("test.prefs", Vec::<(String, UiThemeMode)>::new()));
    let p_hook = Arc::clone(&persisted);
    rt.set_preferences_init_hook(|app: &mut UiApp| {
        let _ = app.set_locale("de");
        app.set_theme_mode(UiThemeMode::Dark);
    });
    rt.set_preferences_persist_hook(move |app: &UiApp| {
        if let Ok(mut g) = p_hook.lock() {
            g.push((app.locale.clone(), app.theme.mode));
        }
    });
    let w1 = rt.open_window(None, ViewportMetrics::default())?;
    let w2 = rt.dispatch(DesktopHostEvent::MenuAction { window_id: w1, command_id: String::from("window.new") })?.opened_window_id.ok_or("win2")?;
    assert_eq!((rt.window(w1)?.app().locale.as_str(), rt.window(w2)?.app().theme.mode), ("de", UiThemeMode::Dark));
    let _ = rt.dispatch(DesktopHostEvent::MenuAction { window_id: w1, command_id: String::from("ui.locale.set:fr") })?;
    let _ = rt.dispatch(DesktopHostEvent::MenuAction { window_id: w1, command_id: String::from("ui.theme.set") })?;
    let mode = rt.window(w1)?.app().theme.mode;
    assert!(mode != UiThemeMode::Dark && rt.window(w2)?.app().locale == "fr" && rt.window(w2)?.app().theme.mode == mode);
    let _ = rt.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w2, force: false })?;
    assert_eq!(persisted.lock().map_err(|e| e.to_string())?.last(), Some(&(String::from("fr"), mode)));

    let td = TempDirGuard::new("token-64k-canon")?;
    let (wd, sub) = (td.child("wd"), td.child("wd").join("sub"));
    fs::create_dir_all(&sub)?;
    let mut rt_io = DesktopHostRuntime::new(DesktopHostConfig {
        recovery_root: None,
        path_policy: ExternalPathPolicy::workdir(&wd)?,
        ..DesktopHostConfig::default()
    });
    let wio = rt_io.open_window(None, ViewportMetrics::default())?;
    let (bridge, channel) = LiveControlBridge::new(ControlAuth::from_token("rem-hosts-token-1321")?);
    let frames = format!(
        "{}\n{}\n",
        json!({ "id": "f1", "token": "rem-hosts-token-1321", "method": "engine.execute", "params": { "command_id": "project.save", "params": { "path": "sub/saved.curvebook" } } }),
        json!({ "id": "f2", "token": "rem-hosts-token-1321", "method": "engine.execute", "params": { "command_id": "sheet.createData", "params": { "sheet_id": "d2", "title": "x".repeat(70 * 1024), "kind": "Column" } } }),
    );
    let io_h = std::thread::spawn(move || -> io::Result<Vec<u8>> {
        let (mut r, mut w) = (BufReader::new(Cursor::new(frames.into_bytes())), Vec::new());
        serve_live_control_io(&mut r, &mut w, &bridge, |_| {})?;
        Ok(w)
    });
    while let Ok(req) = channel.request_rx.recv() {
        let _ = req.reply_tx.send(
            rt_io
                .window_mut(wio)?
                .dispatch_live_control_frame_with_hook(&req.raw_bytes, &req.auth, req.conn_authenticated, |_, _| Ok(()))
                .map_err(String::from),
        );
    }
    let replies = read_jsonl_values(&io_h.join().map_err(|_| "io panic")??)?;
    assert!(replies.len() == 2 && replies[0]["ok"] == json!(true) && !replies[1]["error"].as_str().unwrap_or("").contains("control line exceeds"));
    assert_eq!(rt_io.window(wio)?.app().session().file_path(), Some(fs::canonicalize(sub.join("saved.curvebook"))?.as_path()));

    let mut doc = ProjectDocument::new("GUI Window Study")?;
    let mut rs = ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?)?;
    rs.status = ResultStatus::UpToDate;
    for (id, title, kind, v) in [("tab_a", "Tab A", ResultTabKind::MainSummary, 1.0), ("tab_b", "Tab B", ResultTabKind::Residuals, 2.0)] {
        rs.tabs.push(ResultTab {
            id: id.into(),
            title: title.into(),
            kind,
            column_headers: vec!["V".into()],
            row_labels: vec!["1".into()],
            rows: vec![vec![ResultCell::Number { value: v, prefix: None, units: None }]],
            footnotes: Vec::new(),
        });
    }
    doc.add_result_sheet(rs)?;
    let _ = doc.select_in_navigator(&SheetId::new("r1"));
    let (rt_g, wg) = open_host_window(true, false, Some(Session::from_document(doc)), 1024.0, 680.0)?;
    let (req_tx, req_rx) = mpsc::channel::<LiveControlRequest>();
    let ch = LiveControlChannel {
        request_rx: req_rx,
        egui_ctx_cell: Arc::new(std::sync::OnceLock::new()),
        shutdown: Arc::new(AtomicBool::new(false)),
        post_hook: None,
    };
    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt_g, wg, None).with_live_control(ch), egui::vec2(1024.0, 680.0));
    let repaints = Arc::new(AtomicUsize::new(0));
    let repaints_cb = Arc::clone(&repaints);
    h.ctx.set_request_repaint_callback(move |_| {
        repaints_cb.fetch_add(1, Ordering::Relaxed);
    });
    h.settle(3);

    let send = |payload: Value,
                authed: bool|
     -> Result<mpsc::Receiver<Result<curvebook::desktop_host::LiveControlFrameOutput, String>>, Box<dyn std::error::Error>> {
        let (tx, rx) = mpsc::channel();
        req_tx.send(LiveControlRequest {
            raw_bytes: format!("{payload}\n").into_bytes(),
            auth: ControlAuth::from_token("rem-hosts-token-gui")?,
            conn_authenticated: authed,
            evicted: None,
            reply_tx: tx,
        })?;
        Ok(rx)
    };
    let rx_shot =
        send(json!({ "id": "s1", "token": "rem-hosts-token-gui", "method": "ui.screenshot", "params": { "target": "full_window" } }), false)?;
    let rx_tab = send(json!({ "id": "t1", "token": "rem-hosts-token-gui", "method": "ui.switch_tab", "params": { "tab": 1 } }), false)?;
    h.settle(12);
    let shot_out = rx_shot.recv_timeout(Duration::from_secs(2))??;
    let sj: Value = serde_json::from_slice(&shot_out.response_bytes)?;
    assert!(
        shot_out.auth_succeeded == Some(true)
            && (&sj["ok"], &sj["result"]["region"], &sj["result"]["format"], &sj["result"]["mime_type"])
                == (&json!(true), &json!("full_window"), &json!("png"), &json!("image/png"))
    );
    assert!(
        sj["result"]["bytes_len"].as_u64().is_some_and(|n| n > 0)
            && sj["result"]["path"].is_null()
            && sj["result"]["data_base64"].as_str().is_some_and(|s| !s.is_empty())
            && sj["result"].get("png_base64").is_none()
    );
    let tj: Value = serde_json::from_slice(&rx_tab.recv_timeout(Duration::from_secs(2))??.response_bytes)?;
    assert_eq!((&tj["ok"], &tj["result"]["tab_id"], h.ui_app(wg)?.canvas_dialogs.result_view.active_tab_index), (&json!(true), &json!("tab_b"), 1));

    let rx_ws = send(json!({ "id": "ws", "method": "ui.screenshot", "params": { "target": "workspace", "scale_factor": 2.0 } }), true)?;
    let rx_nodlg = send(json!({ "id": "nd", "method": "ui.screenshot", "params": { "region": "dialog" } }), true)?;
    h.settle(12);
    let wsj: Value = serde_json::from_slice(&rx_ws.recv_timeout(Duration::from_secs(2))??.response_bytes)?;
    assert_eq!((&wsj["ok"], &wsj["result"]["region"], &wsj["result"]["dpi"]), (&json!(true), &json!("workspace"), &json!(192)));
    let ndj: Value = serde_json::from_slice(&rx_nodlg.recv_timeout(Duration::from_secs(2))??.response_bytes)?;
    assert_eq!((&ndj["ok"], &ndj["error_detail"]["code"]), (&json!(false), &json!("conflict")));

    h.ui_app_mut(wg)?.canvas_dialogs.active_dialog = ActiveDialog::About;
    h.settle(3);
    let rx_dlg = send(json!({ "id": "dg", "method": "ui.screenshot", "params": { "target": "dialog" } }), true)?;
    h.settle(8);
    let dgj: Value = serde_json::from_slice(&rx_dlg.recv_timeout(Duration::from_secs(2))??.response_bytes)?;
    assert!(dgj["ok"] == json!(true) && dgj["result"]["region"] == json!("dialog") && dgj["result"]["bytes_len"].as_u64().is_some_and(|n| n > 0));
    h.ui_app_mut(wg)?.canvas_dialogs.active_dialog = ActiveDialog::None;
    h.settle(3);

    #[cfg(unix)]
    {
        let (real_file, link_path) = (td.child("real.png"), td.child("link.png"));
        fs::write(&real_file, b"untouched")?;
        std::os::unix::fs::symlink(&real_file, &link_path)?;
        let rx_sym = send(
            json!({ "id": "sy", "method": "ui.screenshot", "params": { "target": "full_window", "path": link_path.display().to_string() } }),
            true,
        )?;
        h.settle(12);
        let syj: Value = serde_json::from_slice(&rx_sym.recv_timeout(Duration::from_secs(2))??.response_bytes)?;
        assert!(syj["ok"] == json!(false) && fs::read(&real_file)? == b"untouched");
    }

    repaints.store(0, Ordering::Relaxed);
    let _ = h.step_events(Vec::new());
    assert_eq!(repaints.load(Ordering::Relaxed), 0);
    Ok(())
}

#[test]
fn pointer_gesture_validation_fifo_and_deferred_quit() -> Result<(), Box<dyn std::error::Error>> {
    let mut sess = Session::new();
    sess.execute("sheet.createData", json!({ "sheet_id": "col-1", "title": "Groups", "kind": "column", "cols": 3, "rows": 4, "auto_graph": false }))?;
    let (rt, wid) = open_host_window(true, false, Some(sess), 1280.0, 800.0)?;
    let (bridge, channel) = LiveControlBridge::new(ControlAuth::generate()?);
    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None).with_live_control(channel)).with_scale(1.0);
    let _ = h.step_events(Vec::new());

    let worker = std::thread::spawn(move || -> Result<(Vec<Value>, Value, Value), String> {
        let mut errors = Vec::new();
        for bad in [
            json!({ "id": "missing-target", "method": "ui.pointer_gesture", "params": { "action": "click" } }),
            json!({ "id": "partial-xy", "method": "ui.pointer_gesture", "params": { "action": "click", "x": 120.0 } }),
            json!({ "id": "ambiguous", "method": "ui.pointer_gesture", "params": { "action": "click", "widget_id": "toolbar.analyze", "x": 10.0, "y": 10.0 } }),
            json!({ "id": "unknown-wid", "method": "ui.pointer_gesture", "params": { "action": "click", "widget_id": "no.such.widget" } }),
            json!({ "id": "bad-action", "method": "ui.pointer_gesture", "params": { "action": "teleport", "x": 50.0, "y": 50.0 } }),
        ] {
            errors.push(dispatch_via_bridge(&bridge, &bad).map_err(|e| e.to_string())?);
        }
        let b2 = bridge.clone();
        let (click_ready_tx, click_ready_rx) = std::sync::mpsc::sync_channel::<()>(0);
        let h_click = std::thread::spawn(move || {
            let _ = click_ready_tx.send(());
            dispatch_via_bridge(
                &b2,
                &json!({ "id": "fifo-1", "method": "ui.pointer_gesture", "params": { "action": "click", "widget_id": "toolbar.analyze" } }),
            )
            .map_err(|e| e.to_string())
        });
        let _ = click_ready_rx.recv();
        let h_quit = std::thread::spawn(move || {
            dispatch_via_bridge(&bridge, &json!({ "id": "fifo-2-quit", "method": "app.quit", "params": {} })).map_err(|e| e.to_string())
        });
        Ok((errors, h_click.join().map_err(|_| String::from("click panicked"))??, h_quit.join().map_err(|_| String::from("quit panicked"))??))
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let _ = h.step_events(Vec::new());
        if h.app.close_confirmed() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let (errs, click_resp, quit_resp) = worker.join().map_err(|_| "worker panicked")??;
    assert!(errs.iter().all(|e| e["ok"] == json!(false)) && errs[3]["error_detail"]["code"] == json!("not_found"));
    assert!((&click_resp["ok"], &quit_resp["ok"]) == (&json!(true), &json!(true)) && h.app.close_confirmed());
    Ok(())
}

struct DelayedSharedWriter {
    sink: Arc<Mutex<Vec<u8>>>,
    flushed: Arc<AtomicBool>,
    writes: usize,
}
impl Write for DelayedSharedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.writes += 1;
        if self.writes >= 2 {
            std::thread::sleep(Duration::from_millis(60));
        }
        self.sink.lock().map_err(|_| io::Error::other("poisoned sink"))?.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.writes >= 2 {
            self.flushed.store(true, Ordering::Release);
        }
        Ok(())
    }
}

#[test]
fn pathless_or_post_mutated_save_and_live_quit_drain() -> Result<(), Box<dyn std::error::Error>> {
    let auth = ControlAuth::generate()?;
    let tok = auth.as_str().to_owned();
    let (bridge, channel) = LiveControlBridge::new(auth);
    let (accept_tx, accept_rx) = mpsc::channel::<Vec<u8>>();
    let accept_rx = Mutex::named("live_ctrl_accept_rx", accept_rx);
    let (sink, flushed) = (Arc::new(Mutex::named("live_ctrl_sink", Vec::<u8>::new())), Arc::new(AtomicBool::new(false)));
    let (sink_c, flushed_c) = (Arc::clone(&sink), Arc::clone(&flushed));

    let mut guard = spawn_live_control_accept_loop(
        bridge,
        move || match accept_rx.lock().map_err(|_| io::Error::other("poisoned"))?.recv_timeout(Duration::from_millis(20)) {
            Ok(bytes) => Ok(bytes),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(ErrorKind::WouldBlock, "idle")),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::new(ErrorKind::BrokenPipe, "closed")),
        },
        move |wire_bytes, bridge_ref| {
            let mut reader = BufReader::new(Cursor::new(wire_bytes));
            let mut writer = DelayedSharedWriter { sink: Arc::clone(&sink_c), flushed: Arc::clone(&flushed_c), writes: 0 };
            serve_live_control_io(&mut reader, &mut writer, bridge_ref, |_| {})
        },
    )?;

    accept_tx.send(
        format!("{{\"id\":1,\"method\":\"auth\",\"params\":{{\"token\":\"{tok}\"}}}}\n{{\"id\":2,\"method\":\"app.quit\",\"params\":{{}}}}\n")
            .into_bytes(),
    )?;
    while let Ok(req) = channel.request_rx.recv_timeout(Duration::from_secs(3)) {
        let is_quit = String::from_utf8_lossy(&req.raw_bytes).contains("\"app.quit\"");
        let (body, auth_ok) = if is_quit {
            (&br#"{"id":2,"ok":true,"result":{"quit":true}}"#[..], None)
        } else {
            (&br#"{"id":1,"ok":true,"result":{"authenticated":true}}"#[..], Some(true))
        };
        let mut bytes = body.to_vec();
        bytes.push(b'\n');
        let _ = req.reply_tx.send(Ok(curvebook::desktop_host::LiveControlFrameOutput {
            response_bytes: bytes,
            quit: is_quit,
            close_connection: is_quit,
            auth_succeeded: auth_ok,
        }));
        if is_quit {
            break;
        }
    }
    drop(channel);
    guard.stop();
    assert!(flushed.load(Ordering::Acquire));
    let reply_lines = read_jsonl_values(&sink.lock().map_err(|_| "poisoned sink")?)?;
    assert!(reply_lines.len() == 2 && (&reply_lines[1]["id"], &reply_lines[1]["ok"]) == (&json!(2), &json!(true)));

    let tmp = TempDirGuard::new("cb-batch-save")?;
    let save_path = tmp.child("journal-save.curvebook");
    let (mut rt, wid) = open_host_window(false, false, None, 1024.0, 640.0)?;
    let mut raw = serde_json::to_vec(&json!({
        "id": 99, "method": "command.batch",
        "params": { "commands": [
            { "command": "sheet.createData", "params": { "sheet_id": "d1", "title": "First", "kind": "column" } },
            { "command": "project.save", "params": { "path": save_path.to_string_lossy(), "unpacked": false } },
            { "command": "sheet.createData", "params": { "sheet_id": "d2", "title": "Second", "kind": "column" } }
        ] }
    }))?;
    raw.push(b'\n');
    let out = rt.window_mut(wid)?.dispatch_live_control_frame_with_hook(&raw, &ControlAuth::generate()?, true, |_, _| Ok(()))?;
    let resp: Value = serde_json::from_slice(&out.response_bytes)?;
    assert!(
        resp["ok"] == json!(true)
            && rt.window(wid)?.has_unsaved_changes()
            && rt.window(wid)?.dirty_commands().contains(&String::from("sheet.createData"))
    );
    Ok(())
}

#[test]
fn pathless_return_bytes_save_preserves_dirty_state_and_disk_file() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("cb009-pathless-save")?;
    let save_path = tmp.child("saved-study.curvebook");
    let auth = ControlAuth::generate()?;
    let (mut rt, wid) = open_host_window(false, false, None, 1024.0, 640.0)?;
    {
        let win = rt.window_mut(wid)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "d1", "title": "Study", "kind": "column", "cols": 1, "rows": 2 }))?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 }))?;
        win.execute_and_journal("project.save", json!({ "path": save_path.to_string_lossy() }))?;
        assert!(!win.has_unsaved_changes());
    }
    let disk_before = fs::read(&save_path)?;

    // Mutate the file-backed window so it becomes dirty.
    {
        let win = rt.window_mut(wid)?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 99.0 }))?;
        assert!(win.has_unsaved_changes() && win.app().session().is_dirty());
    }

    // Dispatch pathless `project.save` with `return_bytes: true` across direct, `command.run`,
    // `engine.execute`, and `ui.invoke_menu` control frames.
    for (idx, req) in [
        json!({ "id": "rb-1", "method": "project.save", "params": { "return_bytes": true } }),
        json!({ "id": "rb-2", "method": "command.run", "params": { "command": "project.save", "params": { "return_bytes": true } } }),
        json!({ "id": "rb-3", "method": "engine.execute", "params": { "command_id": "project.save", "params": { "return_bytes": true } } }),
        json!({ "id": "rb-4", "method": "ui.invoke_menu", "params": { "command_id": "project.save", "params": { "return_bytes": true } } }),
    ]
    .into_iter()
    .enumerate()
    {
        let mut raw = serde_json::to_vec(&req)?;
        raw.push(b'\n');
        let win = rt.window_mut(wid)?;
        let out = win.dispatch_live_control_frame_with_hook(&raw, &auth, true, |_, _| Ok(()))?;
        let resp: Value = serde_json::from_slice(&out.response_bytes)?;
        assert_eq!(resp["ok"], json!(true), "req {idx} failed: {resp}");
        assert_eq!(resp["result"]["payload"]["path"], Value::Null, "req {idx} must report null path");
        let b64 = resp["result"]["payload"]["bytes_base64"].as_str().ok_or("missing bytes_base64")?;
        let decoded = decode_base64(b64)?;
        let in_mem_doc = curvebook_format::open_project_bytes(&decoded)?;
        assert_eq!(
            in_mem_doc.data_sheet(&SheetId::new("d1")).and_then(|d| d.cell(CellCoord::new(0, 0, 0))).and_then(|c| c.active_number()),
            Some(99.0)
        );
        assert_eq!(fs::read(&save_path)?, disk_before, "disk archive must remain unchanged after req {idx}");
        assert!(win.has_unsaved_changes(), "window must remain dirty after pathless return_bytes save {idx}");
        assert!(win.app().session().is_dirty());
        assert!(win.window_title().contains(" *"));
    }
    Ok(())
}

#[test]
fn live_control_server_closes_after_three_pre_auth_failures() -> Result<(), Box<dyn std::error::Error>> {
    let Some((listener, addr)) = bind_loopback_probe_listener()? else { return Ok(()) };
    let (rt, win_id) = open_host_window(false, false, None, 960.0, 640.0)?;
    let auth = ControlAuth::generate()?;
    let (mut server_guard, channel) = start_live_control_server_on_listener(listener, auth.clone())?;
    let ctx = new_egui_context();
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_live_control(channel);

    let token_owned = auth.as_str().to_owned();
    let client = std::thread::spawn(move || -> Result<(), String> {
        {
            let (mut r, mut w) = connect_loopback_rw(addr)?;
            for idx in 1..=3 {
                let resp =
                    send_json_line(&mut w, &mut r, &json!({"id": format!("live-bad-{idx}"), "method": "auth", "params": {"token": "wrong-secret"}}))
                        .map_err(|e| e.to_string())?;
                assert_eq!(resp["ok"], json!(false));
                assert_eq!(resp.pointer("/error_detail/code"), Some(&json!("unauthorized")));
            }
            let _ = w.write_all(b"{\"id\":\"live-bad-4\",\"method\":\"ping\"}\n");
            let _ = w.flush();
            let mut fourth = String::new();
            match r.read_line(&mut fourth) {
                Ok(0) => {}
                Err(err) if matches!(err.kind(), ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof) => {}
                Ok(n) => return Err(format!("expected live control EOF after 3 auth failures, got {n} bytes: {fourth:?}")),
                Err(err) => return Err(format!("unexpected read error on 4th live attempt: {err}")),
            }
        }
        {
            let (mut r, mut w) = connect_loopback_rw(addr)?;
            let quit = send_ok(&mut w, &mut r, &json!({"id": "q", "method": "app.quit", "token": token_owned}))?;
            assert_eq!(quit["result"]["quit"], json!(true));
        }
        Ok(())
    });

    assert!(drive_live_window_until_quit(&mut app, &ctx, Duration::from_secs(10)));
    client.join().map_err(|_| "live auth failure client panicked")??;
    app.finish_exit();
    server_guard.stop();
    Ok(())
}

#[test]
fn live_control_server_pre_auth_saturation_does_not_block_legitimate_client() -> Result<(), Box<dyn std::error::Error>> {
    let Some((listener, addr)) = bind_loopback_probe_listener()? else { return Ok(()) };
    let (rt, win_id) = open_host_window(false, false, None, 960.0, 640.0)?;
    let auth = ControlAuth::generate()?;
    let (mut server_guard, channel) = start_live_control_server_on_listener(listener, auth.clone())?;
    let ctx = new_egui_context();
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_live_control(channel);

    let token_owned = auth.as_str().to_owned();
    let client = std::thread::spawn(move || -> Result<(), String> {
        let mut unauth_sockets = Vec::with_capacity(32);
        for _ in 0..32 {
            let s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
            unauth_sockets.push(s);
        }
        std::thread::sleep(Duration::from_millis(80));

        let start = Instant::now();
        let (mut r, mut w) = connect_loopback_rw(addr)?;
        let auth_resp = send_ok(&mut w, &mut r, &json!({"id": "la1", "method": "auth", "params": {"token": token_owned}}))?;
        assert_eq!(auth_resp["result"]["authenticated"], json!(true));
        let ping_resp = send_ok(&mut w, &mut r, &json!({"id": "lp1", "method": "ping"}))?;
        assert_eq!(ping_resp["ok"], json!(true));
        assert!(start.elapsed() < Duration::from_millis(1200), "legitimate live client must succeed promptly under pre-auth saturation");
        let quit_resp = send_ok(&mut w, &mut r, &json!({"id": "lq1", "method": "app.quit"}))?;
        assert_eq!(quit_resp["result"]["quit"], json!(true));
        drop(unauth_sockets);
        Ok(())
    });

    assert!(drive_live_window_until_quit(&mut app, &ctx, Duration::from_secs(10)));
    client.join().map_err(|_| "live saturation client panicked")??;
    app.finish_exit();
    server_guard.stop();
    Ok(())
}

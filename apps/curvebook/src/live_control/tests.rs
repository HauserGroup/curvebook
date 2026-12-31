#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, BufWriter, Cursor, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use curvebook_ui_egui::{ControlAuth, UiApp, bind_control_tcp_listener, serve_control_listener};
use serde_json::{Value, json};

use super::{
    LiveControlBridge, LiveReadStatus, MAX_CONCURRENT_CONTROL_CLIENTS, MAX_PRE_AUTH_CONTROL_LINE_BYTES, read_bounded_control_line_with_deadlines,
    serve_live_control_io, spawn_live_control_accept_loop_with_reject, write_busy_control_error,
};
use crate::desktop_host::LiveControlFrameOutput;

fn probe_loopback_listener() -> Result<Option<(std::net::TcpListener, SocketAddr)>, Box<dyn std::error::Error>> {
    let listener = match bind_control_tcp_listener(SocketAddr::from(([127, 0, 0, 1], 0))) {
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return Ok(None),
        other => other?,
    };
    let addr = listener.local_addr()?;
    match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
        Ok(probe) => {
            drop(probe);
            let _ = listener.accept();
            Ok(Some((listener, addr)))
        }
        Err(err) if matches!(err.kind(), ErrorKind::PermissionDenied | ErrorKind::TimedOut) => Ok(None),
        Err(err) => Err(Box::new(err)),
    }
}

#[test]
fn rv10_32_idle_clients_plus_33rd_rejects_without_blocking_and_34th_succeeds_after_slot_release() -> Result<(), Box<dyn std::error::Error>> {
    let auth = ControlAuth::from_token("rv10-slot-secret")?;
    let (bridge, channel) = LiveControlBridge::new(auth.clone());

    // Channel-driven synthetic streams prove exact 32-slot concurrency without requiring OS sockets.
    let (accept_tx, accept_rx) = mpsc::channel::<mpsc::Receiver<u8>>();
    let rejected_count = Arc::new(AtomicUsize::new(0));
    let rejected_bg = Arc::clone(&rejected_count);
    let served_count = Arc::new(AtomicUsize::new(0));
    let served_bg = Arc::clone(&served_count);

    let mut guard = spawn_live_control_accept_loop_with_reject(
        bridge.clone(),
        move || match accept_rx.recv_timeout(Duration::from_millis(10)) {
            Ok(client_rx) => Ok(client_rx),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(ErrorKind::WouldBlock, "idle")),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::new(ErrorKind::WouldBlock, "closed")),
        },
        move |client_rx: mpsc::Receiver<u8>, client_bridge: &LiveControlBridge| {
            if !super::promote_current_live_control_slot() {
                return Ok(());
            }
            served_bg.fetch_add(1, Ordering::AcqRel);
            while !client_bridge.is_shutdown() {
                match client_rx.recv_timeout(Duration::from_millis(20)) {
                    Ok(_) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            Ok(())
        },
        move |_excess_rx| {
            rejected_bg.fetch_add(1, Ordering::AcqRel);
        },
    )?;

    let mut idle_senders = Vec::with_capacity(MAX_CONCURRENT_CONTROL_CLIENTS);
    let wait_deadline = Instant::now() + Duration::from_secs(5);
    for expected in 1..=MAX_CONCURRENT_CONTROL_CLIENTS {
        let (tx, rx) = mpsc::channel::<u8>();
        accept_tx.send(rx)?;
        idle_senders.push(tx);
        // Wait for this synthetic client to promote out of the 16-slot pre-auth pool
        // before enqueueing more, so the accept loop never evicts unpromoted test slots.
        while served_count.load(Ordering::Acquire) < expected && Instant::now() < wait_deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert_eq!(served_count.load(Ordering::Acquire), MAX_CONCURRENT_CONTROL_CLIENTS);

    // 33rd connection arrives while all 32 slots are idle: must be rejected immediately (never served inline!).
    let (_tx33, rx33) = mpsc::channel::<u8>();
    accept_tx.send(rx33)?;
    let rej_deadline = Instant::now() + Duration::from_millis(500);
    while rejected_count.load(Ordering::Acquire) == 0 && Instant::now() < rej_deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rejected_count.load(Ordering::Acquire), 1, "33rd client must be rejected immediately without blocking accept loop");
    assert_eq!(served_count.load(Ordering::Acquire), MAX_CONCURRENT_CONTROL_CLIENTS);

    // Drop 1 idle slot -> 34th connection must immediately acquire the freed slot and be served.
    drop(idle_senders.pop());
    std::thread::sleep(Duration::from_millis(40));
    let (tx34, rx34) = mpsc::channel::<u8>();
    accept_tx.send(rx34)?;
    let slot_deadline = Instant::now() + Duration::from_secs(1);
    while served_count.load(Ordering::Acquire) < MAX_CONCURRENT_CONTROL_CLIENTS + 1 && Instant::now() < slot_deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(served_count.load(Ordering::Acquire), MAX_CONCURRENT_CONTROL_CLIENTS + 1, "closing 1 slot must let next client succeed");

    let _ = tx34.send(1);
    drop(idle_senders);
    drop(channel);
    guard.stop();

    // Also run over real loopback TCP sockets whenever permitted by the execution environment.
    let Some((listener, addr)) = probe_loopback_listener()? else {
        return Ok(());
    };
    listener.set_nonblocking(true)?;
    let (tcp_bridge, tcp_channel) = LiveControlBridge::new(auth.clone());
    let responder = std::thread::spawn(move || {
        while !tcp_channel.shutdown.load(Ordering::Acquire) {
            if let Ok(req) = tcp_channel.request_rx.recv_timeout(Duration::from_millis(20)) {
                let body = b"{\"id\":\"ok\",\"ok\":true,\"result\":{\"pong\":true},\"error\":null}\n".to_vec();
                let _ = req.reply_tx.send(Ok(LiveControlFrameOutput {
                    response_bytes: body,
                    quit: false,
                    close_connection: false,
                    auth_succeeded: Some(true),
                }));
            }
        }
    });
    let mut tcp_guard = spawn_live_control_accept_loop_with_reject(
        tcp_bridge.clone(),
        move || listener.accept().map(|(s, _)| s),
        |mut s: TcpStream, b: &LiveControlBridge| {
            s.set_nonblocking(false)?;
            s.set_read_timeout(Some(Duration::from_millis(100)))?;
            s.set_write_timeout(Some(Duration::from_secs(2)))?;
            let mut reader = BufReader::new(s.try_clone()?);
            serve_live_control_io(&mut reader, &mut s, b, |_| {})
        },
        |mut busy: TcpStream| {
            let _ = busy.set_nonblocking(false);
            let _ = busy.set_write_timeout(Some(Duration::from_millis(50)));
            write_busy_control_error(&mut busy);
            let _ = busy.shutdown(Shutdown::Both);
        },
    )?;

    let mut tcp_authed = Vec::with_capacity(MAX_CONCURRENT_CONTROL_CLIENTS);
    let auth_line = format!("{{\"id\":\"auth\",\"method\":\"auth\",\"params\":{{\"token\":\"{}\"}}}}\n", auth.as_str());
    // Authenticate in batches of 8 (well below the 16-slot pre-auth cap) so the accept loop
    // drains each burst without 32 separate 10ms poll sleeps; on slower macOS CI runners,
    // 32 sequential round-trips can exceed the 2s `CONTROL_CLIENT_IDLE_TIMEOUT` for early slots.
    const AUTH_BATCH_SIZE: usize = 8;
    while tcp_authed.len() < MAX_CONCURRENT_CONTROL_CLIENTS {
        let batch_len = (MAX_CONCURRENT_CONTROL_CLIENTS - tcp_authed.len()).min(AUTH_BATCH_SIZE);
        let mut batch = Vec::with_capacity(batch_len);
        for _ in 0..batch_len {
            let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
            s.set_read_timeout(Some(Duration::from_secs(2)))?;
            s.write_all(auth_line.as_bytes())?;
            s.flush()?;
            batch.push(s);
        }
        for s in batch {
            let mut r = BufReader::new(s.try_clone()?);
            let mut reply = String::new();
            r.read_line(&mut reply)?;
            let parsed: Value = serde_json::from_str(&reply)?;
            assert_eq!(parsed["ok"], json!(true));
            tcp_authed.push(s);
        }
    }

    // 33rd TCP connection arrives while all 32 authenticated slots are occupied: immediate busy error.
    let busy_conn = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
    busy_conn.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut busy_line = String::new();
    let _ = BufReader::new(busy_conn).read_line(&mut busy_line)?;
    if !busy_line.is_empty() {
        let busy_json: Value = serde_json::from_str(&busy_line)?;
        assert_eq!(busy_json["ok"], json!(false));
        assert!(busy_json["error"].as_str().is_some_and(|m| m.contains("busy")));
    }

    // Closing 1 authenticated TCP slot immediately lets a legitimate client succeed.
    if let Some(released) = tcp_authed.pop() {
        let _ = released.shutdown(Shutdown::Both);
        drop(released);
    }
    std::thread::sleep(Duration::from_millis(80));
    let legit = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
    legit.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut legit_r = BufReader::new(legit.try_clone()?);
    let mut legit_w = BufWriter::new(legit);
    legit_w.write_all(format!("{{\"id\":\"ok\",\"method\":\"ping\",\"token\":\"{}\"}}\n", auth.as_str()).as_bytes())?;
    legit_w.flush()?;
    let mut legit_reply = String::new();
    legit_r.read_line(&mut legit_reply)?;
    let legit_json: Value = serde_json::from_str(&legit_reply)?;
    assert_eq!(legit_json["ok"], json!(true));

    drop(tcp_authed);
    tcp_bridge.signal_shutdown();
    tcp_guard.stop();
    let _ = responder.join();
    Ok(())
}

#[test]
fn rv11_accept_loop_continues_past_transient_and_fd_exhaustion_errors() -> Result<(), Box<dyn std::error::Error>> {
    let auth = ControlAuth::from_token("rv11-transient-secret")?;
    let (bridge, _channel) = LiveControlBridge::new(auth);

    let mut events: VecDeque<io::Result<usize>> = VecDeque::from(vec![
        Err(io::Error::new(ErrorKind::WouldBlock, "would block")),
        Err(io::Error::new(ErrorKind::Interrupted, "EINTR")),
        Err(io::Error::new(ErrorKind::ConnectionAborted, "ECONNABORTED")),
        Err(io::Error::new(ErrorKind::ConnectionReset, "ECONNRESET")),
        Err(io::Error::new(ErrorKind::TimedOut, "ETIMEDOUT")),
        Err(io::Error::from_raw_os_error(24)), // EMFILE on Unix
        Err(io::Error::other("simulated ENFILE fd exhaustion")),
        Ok(99usize),
    ]);

    let accepted_stream_id = Arc::new(AtomicUsize::new(0));
    let accepted_bg = Arc::clone(&accepted_stream_id);
    let mut guard = super::spawn_live_control_accept_loop(
        bridge.clone(),
        move || events.pop_front().unwrap_or_else(|| Err(io::Error::new(ErrorKind::WouldBlock, "done"))),
        move |stream_id: usize, b: &LiveControlBridge| {
            accepted_bg.store(stream_id, Ordering::Release);
            b.signal_shutdown();
            Ok(())
        },
    )?;

    let deadline = Instant::now() + Duration::from_secs(2);
    while accepted_stream_id.load(Ordering::Acquire) != 99 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(accepted_stream_id.load(Ordering::Acquire), 99, "accept loop must survive all transient errors and serve subsequent stream");
    guard.stop();
    Ok(())
}

struct TrickleReader {
    delay: Duration,
    byte: [u8; 1],
}

impl Read for TrickleReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        std::thread::sleep(self.delay);
        if let Some(slot) = buf.first_mut() {
            *slot = b'a';
            Ok(1)
        } else {
            Ok(0)
        }
    }
}

impl BufRead for TrickleReader {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        std::thread::sleep(self.delay);
        self.byte = *b"a";
        Ok(&self.byte)
    }

    fn consume(&mut self, _amt: usize) {}
}

#[test]
fn rv12_slowloris_trickle_hits_wall_clock_deadline_and_pre_auth_cap_is_enforced() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Trickling 1 byte every 15ms (faster than idle timeout) must still hit the per-line wall-clock deadline.
    let shutdown = AtomicBool::new(false);
    let mut trickle = TrickleReader { delay: Duration::from_millis(15), byte: [0] };
    let start = Instant::now();
    let outcome = read_bounded_control_line_with_deadlines(
        &mut trickle,
        MAX_PRE_AUTH_CONTROL_LINE_BYTES,
        Duration::from_millis(200),
        Duration::from_millis(65),
        &shutdown,
    )?;
    assert_eq!(outcome, LiveReadStatus::IdleTimeout, "slowloris trickle must time out at per-line deadline");
    assert!(start.elapsed() < Duration::from_secs(1), "deadline should trip promptly");

    // 2. Unauthenticated client sending > MAX_PRE_AUTH_CONTROL_LINE_BYTES (64 KiB) is rejected at 64 KiB,
    //    whereas an authenticated connection succeeds with > 64 KiB frames.
    let auth = ControlAuth::from_token("rv12-preauth-secret")?;
    let (bridge, channel) = LiveControlBridge::new(auth.clone());
    let worker = std::thread::spawn(move || {
        while let Ok(req) = channel.request_rx.recv() {
            let text = String::from_utf8_lossy(&req.raw_bytes);
            let is_auth = text.contains("\"method\":\"auth\"");
            let out = LiveControlFrameOutput {
                response_bytes: b"{\"id\":1,\"ok\":true,\"result\":{\"ok\":true},\"error\":null}\n".to_vec(),
                quit: text.contains("\"app.quit\""),
                close_connection: false,
                auth_succeeded: is_auth.then_some(true),
            };
            let _ = req.reply_tx.send(Ok(out));
        }
    });

    // Unauthenticated 70 KiB line -> rejected with 65536-byte error.
    let unauth_big = format!("{{\"id\":1,\"method\":\"ping\",\"pad\":\"{}\"}}\n", "x".repeat(MAX_PRE_AUTH_CONTROL_LINE_BYTES + 1024));
    let mut unauth_reader = Cursor::new(unauth_big.into_bytes());
    let mut unauth_out = Vec::new();
    let mut oversized_called = false;
    serve_live_control_io(&mut unauth_reader, &mut unauth_out, &bridge, |_| {
        oversized_called = true;
    })?;
    assert!(oversized_called, "pre-auth >64 KiB line must trigger oversized rejection");
    let unauth_resp: Value = serde_json::from_slice(&unauth_out)?;
    assert_eq!(unauth_resp["ok"], json!(false));
    assert!(unauth_resp["error"].as_str().is_some_and(|e| e.contains(&MAX_PRE_AUTH_CONTROL_LINE_BYTES.to_string())));

    // Authenticated connection -> 90 KiB (> 64 KiB) command line succeeds!
    let mut authed_wire = format!("{{\"id\":1,\"method\":\"auth\",\"params\":{{\"token\":\"{}\"}}}}\n", auth.as_str());
    authed_wire.push_str(&format!("{{\"id\":2,\"method\":\"ping\",\"pad\":\"{}\"}}\n", "y".repeat(MAX_PRE_AUTH_CONTROL_LINE_BYTES + 24 * 1024)));
    let mut authed_reader = Cursor::new(authed_wire.into_bytes());
    let mut authed_out = Vec::new();
    serve_live_control_io(&mut authed_reader, &mut authed_out, &bridge, |_| {})?;
    let lines: Vec<Value> = String::from_utf8(authed_out)?.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
    assert_eq!(lines.len(), 2, "both auth and >64 KiB post-auth command must succeed");
    assert_eq!(lines[0]["ok"], json!(true));
    assert_eq!(lines[1]["ok"], json!(true));

    drop(bridge);
    let _ = worker.join();
    Ok(())
}

#[test]
fn rv54_headless_control_listener_serves_concurrent_clients_while_stalled_clients_hold_sockets() -> Result<(), Box<dyn std::error::Error>> {
    let Some((listener, addr)) = probe_loopback_listener()? else {
        return Ok(());
    };

    let auth = ControlAuth::generate()?;
    let server_auth = auth.clone();
    let server = std::thread::spawn(move || -> io::Result<usize> {
        let mut app = UiApp::new();
        serve_control_listener(&mut app, &listener, &server_auth)?;
        Ok(app.document().data_sheets.len())
    });

    // Open 4 stalled connections writing partial JSON without a newline.
    let mut stalled_conns = Vec::new();
    for _ in 0..4 {
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
        s.write_all(b"{\"id\":\"stalled\"")?;
        s.flush()?;
        stalled_conns.push(s);
    }

    // Legitimate client must succeed IMMEDIATELY (< 500ms, well below the 2s idle timeout!).
    let fast_start = Instant::now();
    let tok = auth.as_str();
    {
        let client = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
        client.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut r = BufReader::new(client.try_clone()?);
        let mut w = BufWriter::new(client);
        w.write_all(
            format!(
                "{{\"id\":1,\"method\":\"sheet.createData\",\"token\":\"{tok}\",\"params\":{{\"sheet_id\":\"rv54-1\",\"title\":\"Concurrent\"}}}}\n"
            )
            .as_bytes(),
        )?;
        w.flush()?;
        let mut reply = String::new();
        r.read_line(&mut reply)?;
        let parsed: Value = serde_json::from_str(&reply)?;
        assert_eq!(parsed["ok"], json!(true));
        assert!(fast_start.elapsed() < Duration::from_millis(1200), "stalled clients must not block concurrent headless control clients");

        w.write_all(format!("{{\"id\":2,\"method\":\"app.quit\",\"token\":\"{tok}\"}}\n").as_bytes())?;
        w.flush()?;
        reply.clear();
        let _ = r.read_line(&mut reply);
    }

    let sheet_count = server.join().map_err(|_| "headless server panicked")??;
    assert_eq!(sheet_count, 1);
    drop(stalled_conns);
    Ok(())
}

#[test]
fn r16_24_pin_live_screenshot_reply_envelope_exact_boundary() {
    let req_id = json!("live-shot-pin");
    let png = vec![0x89u8; 512];
    let dest = "/tmp/live_shot_pin.png";

    let shot_input = |max_line_bytes| super::LiveScreenshotPayloadInput {
        request_id: &req_id,
        region_raw: "full_window",
        width_px: 640,
        height_px: 480,
        dpi: 144,
        png: &png,
        validated_path: Some(dest),
        max_line_bytes,
    };

    // Compute exact serialized control reply envelope length with inline data_base64.
    let inline_payload = super::finalize_live_screenshot_payload_with_limit(&shot_input(16 * 1024)).expect("inline fits within generous limit");
    let exact_inline_len = super::control_bridge::serialized_control_reply_len(&req_id, &inline_payload).expect("envelope len");

    // 1. At exact reply-envelope length -> inline succeeds with `data_base64` and no `inline_omitted`.
    let at_limit =
        super::finalize_live_screenshot_payload_with_limit(&shot_input(exact_inline_len)).expect("inline fits at exact reply envelope length");
    assert!(at_limit["data_base64"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(at_limit.get("inline_omitted").is_none());
    assert!(at_limit.get("data_base64_omitted").is_none());

    // 2. One byte below reply-envelope length WITH `path` -> falls back with `inline_omitted: true`
    //    (and NOT offscreen `data_base64_omitted` / `omitted_reason`).
    let fallback =
        super::finalize_live_screenshot_payload_with_limit(&shot_input(exact_inline_len - 1)).expect("fallback metadata fits within limit");
    assert_eq!(fallback["inline_omitted"], json!(true));
    assert!(fallback.get("data_base64").is_none());
    assert!(fallback.get("data_base64_omitted").is_none());
    assert!(fallback.get("omitted_reason").is_none());

    // 3. Exact metadata reply-envelope boundary.
    let exact_meta_len = super::control_bridge::serialized_control_reply_len(&req_id, &fallback).expect("meta envelope len");
    let at_meta_limit =
        super::finalize_live_screenshot_payload_with_limit(&shot_input(exact_meta_len)).expect("metadata fits at exact reply envelope length");
    assert_eq!(at_meta_limit["inline_omitted"], json!(true));
    let over_meta_limit = super::finalize_live_screenshot_payload_with_limit(&shot_input(exact_meta_len - 1))
        .expect_err("metadata 1 byte over reply envelope length must fail");
    assert_eq!(over_meta_limit.code, curvebook_doc::ErrorCode::ResourceLimit);
}

#[test]
fn r16_24_pin_live_indexed_tab_switch_normalization_and_lookup() {
    let (norm, idx) = super::control_bridge::normalize_indexed_switch_tab_params(&json!({ "tab": 1 })).expect("numeric tab");
    assert_eq!(idx, Some(1));
    assert_eq!(norm["tab"], json!("1"));

    let (norm_str, idx_str) = super::control_bridge::normalize_indexed_switch_tab_params(&json!({ "tab_id": "2" })).expect("string numeric tab_id");
    assert_eq!(idx_str, Some(2));
    assert_eq!(norm_str["tab_id"], json!("2"));

    let neg_err = super::control_bridge::normalize_indexed_switch_tab_params(&json!({ "tab": -1 })).expect_err("negative index rejected");
    assert_eq!(neg_err.code, curvebook_doc::ErrorCode::BadInput);

    let mut meta = curvebook_ui_egui::egui_shell::FrameInspectMeta::default();
    let rect = eframe::egui::Rect::from_min_size(eframe::egui::pos2(0.0, 0.0), eframe::egui::vec2(60.0, 20.0));
    for id in ["edit.tab.model", "edit.tab.options", "result.tab.0"] {
        let egui_id = eframe::egui::Id::unique(id);
        meta.entries.push(curvebook_ui_egui::egui_shell::FrameInspectNodeMeta {
            egui_id,
            accesskit_id: egui_id.accesskit_id(),
            widget_id: id.to_owned(),
            role: String::from("tab"),
            label: id.to_owned(),
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            unclipped_rect: rect,
            clipped_rect: rect,
            z_layer: curvebook_ui_egui::inspect::ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
            action_rank: None,
        });
    }
    let hit = super::control_bridge::find_indexed_tab_widget_in_meta(&meta, 1).expect("index 1 in edit.tab.*");
    assert_eq!(hit.widget_id, "edit.tab.options");
    assert!(super::control_bridge::find_indexed_tab_widget_in_meta(&meta, 2).is_none());
}

#[test]
fn pre_auth_flood_with_stalled_ui_consumer_bounds_threads_and_queue_and_skips_evicted_frames() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_ui_egui::control_io::{CONTROL_REQUEST_QUEUE_CAPACITY, MAX_LIVE_PRE_AUTH_CONTROL_THREADS, MAX_PRE_AUTH_CONTROL_CLIENTS};
    use curvebook_ui_egui::interaction::ViewportMetrics;

    use crate::desktop_host::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};
    use crate::gui_window::CurveBookNativeApp;

    let auth = ControlAuth::from_token("preauth-flood-windowed-secret")?;
    let (bridge, channel) = LiveControlBridge::new(auth.clone());

    let viewport = ViewportMetrics::new(800.0, 600.0, 1.0);
    let mut runtime = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        recovery_root: None,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let outcome = runtime.dispatch(DesktopHostEvent::WindowOpened { initial_file: None, viewport })?;
    let win_id = outcome.window_id.ok_or("missing opened window id")?;
    let mut app = CurveBookNativeApp::new(runtime, win_id, None).with_live_control(channel);
    let ctx = eframe::egui::Context::default();

    let (accept_tx, accept_rx) = mpsc::channel::<(Vec<u8>, mpsc::Sender<Vec<u8>>)>();
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let completed_count = Arc::new(AtomicUsize::new(0));
    let in_flight_bg = Arc::clone(&in_flight);
    let max_in_flight_bg = Arc::clone(&max_in_flight);
    let completed_serve = Arc::clone(&completed_count);
    let completed_reject = Arc::clone(&completed_count);

    let mut guard = spawn_live_control_accept_loop_with_reject(
        bridge.clone(),
        move || match accept_rx.recv_timeout(Duration::from_millis(5)) {
            Ok(item) => Ok(item),
            Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::new(ErrorKind::WouldBlock, "idle")),
        },
        move |(wire_bytes, reply_tx): (Vec<u8>, mpsc::Sender<Vec<u8>>), client_bridge: &LiveControlBridge| {
            let current = in_flight_bg.fetch_add(1, Ordering::AcqRel) + 1;
            max_in_flight_bg.fetch_max(current, Ordering::AcqRel);
            let mut reader = Cursor::new(wire_bytes);
            let mut out = Vec::new();
            let res = serve_live_control_io(&mut reader, &mut out, client_bridge, |_| {});
            let _ = reply_tx.send(out);
            in_flight_bg.fetch_sub(1, Ordering::AcqRel);
            completed_serve.fetch_add(1, Ordering::AcqRel);
            res
        },
        move |(_wire_bytes, reply_tx)| {
            let _ = reply_tx.send(Vec::new());
            completed_reject.fetch_add(1, Ordering::AcqRel);
        },
    )?;

    // Flood 64 unauthenticated connections sending complete frames while the UI consumer is stalled.
    let mut flood_receivers = Vec::with_capacity(64);
    for i in 0..64usize {
        let (out_tx, out_rx) = mpsc::channel();
        let frame = format!("{{\"id\":\"flood-{i}\",\"method\":\"ping\"}}\n").into_bytes();
        accept_tx.send((frame, out_tx))?;
        flood_receivers.push(out_rx);
        // Pace slightly so the accept loop processes admissions and FIFO evictions continuously.
        if i % 8 == 7 {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    // Wait up to 500 ms for all evicted/rejected pre-auth handlers (>= 48 of 64) to exit promptly;
    // active clients must stay <= 32 throughout and settle to <= MAX_PRE_AUTH_CONTROL_CLIENTS (16).
    let min_exited = 64 - MAX_PRE_AUTH_CONTROL_CLIENTS;
    let settle_deadline = Instant::now() + Duration::from_millis(500);
    let mut max_guard_clients = 0usize;
    while Instant::now() < settle_deadline {
        let active = guard.active_client_count();
        max_guard_clients = max_guard_clients.max(active);
        assert!(
            active <= MAX_LIVE_PRE_AUTH_CONTROL_THREADS,
            "active_clients ({active}) exceeded MAX_LIVE_PRE_AUTH_CONTROL_THREADS ({MAX_LIVE_PRE_AUTH_CONTROL_THREADS})"
        );
        if completed_count.load(Ordering::Acquire) >= min_exited && active <= MAX_PRE_AUTH_CONTROL_CLIENTS {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    assert!(
        completed_count.load(Ordering::Acquire) >= min_exited,
        "evicted/rejected pre-auth handlers must finish within 500ms: completed {} < {min_exited}",
        completed_count.load(Ordering::Acquire)
    );
    assert!(
        max_in_flight.load(Ordering::Acquire) <= MAX_LIVE_PRE_AUTH_CONTROL_THREADS,
        "max in-flight pre-auth threads ({}) exceeded ceiling ({MAX_LIVE_PRE_AUTH_CONTROL_THREADS})",
        max_in_flight.load(Ordering::Acquire)
    );
    assert!(
        max_guard_clients <= MAX_LIVE_PRE_AUTH_CONTROL_THREADS,
        "max guard active_clients ({max_guard_clients}) exceeded ceiling ({MAX_LIVE_PRE_AUTH_CONTROL_THREADS})"
    );
    assert!(
        guard.active_client_count() <= MAX_PRE_AUTH_CONTROL_CLIENTS,
        "evicted pre-auth threads must exit promptly (< 500ms); still active: {}",
        guard.active_client_count()
    );
    drop(flood_receivers);

    // Now run poll_live_control: evicted frames must be skipped, so processed count <= 16 (and <= 48).
    let processed = app.poll_live_control(&ctx);
    assert!(
        processed <= CONTROL_REQUEST_QUEUE_CAPACITY,
        "queued requests ({processed}) must never exceed CONTROL_REQUEST_QUEUE_CAPACITY ({CONTROL_REQUEST_QUEUE_CAPACITY})"
    );
    assert!(
        processed <= MAX_PRE_AUTH_CONTROL_CLIENTS,
        "evicted pre-auth frames must be skipped by poll_live_control; processed {processed} > {MAX_PRE_AUTH_CONTROL_CLIENTS}"
    );

    // A legitimate authenticated request arriving immediately afterward must succeed.
    let (legit_tx, legit_rx) = mpsc::channel();
    let legit_frame = format!("{{\"id\":\"legit-1\",\"method\":\"ping\",\"token\":\"{}\"}}\n", auth.as_str()).into_bytes();
    accept_tx.send((legit_frame, legit_tx))?;
    let legit_deadline = Instant::now() + Duration::from_secs(2);
    let mut legit_bytes = None;
    while Instant::now() < legit_deadline {
        let _ = app.poll_live_control(&ctx);
        if let Ok(bytes) = legit_rx.try_recv() {
            legit_bytes = Some(bytes);
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let legit_out = legit_bytes.ok_or("timed out waiting for legitimate authenticated request reply")?;
    let legit_json: Value = serde_json::from_slice(&legit_out)?;
    assert_eq!(legit_json["ok"], json!(true), "legitimate authenticated client must succeed after pre-auth flood: {legit_json}");
    assert_eq!(legit_json["id"], json!("legit-1"));

    bridge.signal_shutdown();
    guard.stop();
    Ok(())
}

fn build_test_live_window(channel: super::LiveControlChannel) -> Result<crate::gui_window::CurveBookNativeApp, Box<dyn std::error::Error>> {
    use curvebook_format::{CrashRecoveryJournal, MemoryJournalBackend};
    use curvebook_ui_egui::interaction::ViewportMetrics;

    use crate::desktop_host::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};
    use crate::gui_window::CurveBookNativeApp;

    let viewport = ViewportMetrics::new(800.0, 600.0, 1.0);
    let mut runtime = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        recovery_root: None,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let outcome = runtime.dispatch(DesktopHostEvent::WindowOpened { initial_file: None, viewport })?;
    let win_id = outcome.window_id.ok_or("missing opened window id")?;
    let (journal, _) = CrashRecoveryJournal::open_or_recover(MemoryJournalBackend::new(), "live-slot-test", 60_000, 1_000)?;
    runtime.window_mut(win_id)?.attach_recovery_journal(journal);
    Ok(CurveBookNativeApp::new(runtime, win_id, None).with_live_control(channel))
}

#[test]
fn live_pre_auth_slot_cap_rejects_inline_token_mutation_and_quit_before_dispatch() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_ui_egui::control_io::ControlClientPool;

    let auth = ControlAuth::from_token("live-slot-cap-preauth-secret")?;
    let tok = auth.as_str().to_owned();
    let (bridge, channel) = LiveControlBridge::new(auth.clone());
    let mut app = build_test_live_window(channel)?;
    let ctx = eframe::egui::Context::default();

    // Fill 31 authenticated slots, pre-admit 5 clients while 1 slot remains, then promote slot 32.
    let pool = ControlClientPool::new();
    let mut held_slots = Vec::with_capacity(MAX_CONCURRENT_CONTROL_CLIENTS);
    for _ in 0..(MAX_CONCURRENT_CONTROL_CLIENTS - 1) {
        let mut slot = pool.admit_pre_auth(None)?;
        assert!(slot.promote_to_authenticated());
        held_slots.push(slot);
    }
    let mut slot_32 = pool.admit_pre_auth(None)?;
    let mut slot_bad = pool.admit_pre_auth(None)?;
    let mut slot_mut = pool.admit_pre_auth(None)?;
    let mut slot_quit = pool.admit_pre_auth(None)?;
    let mut slot_auth = pool.admit_pre_auth(None)?;
    assert!(slot_32.promote_to_authenticated());
    assert_eq!(pool.authenticated_count(), MAX_CONCURRENT_CONTROL_CLIENTS);

    // 1. Bad inline token while 32 slots are full replies unauthorized without touching pool or UI queue.
    let mut bad_reader =
        Cursor::new(b"{\"id\":\"bad\",\"method\":\"sheet.createData\",\"token\":\"wrong\",\"params\":{\"sheet_id\":\"bad-s\"}}\n".to_vec());
    let mut bad_out = Vec::new();
    super::serve_live_control_io_with_slot(&mut bad_reader, &mut bad_out, &bridge, Some(&mut slot_bad), |_| {})?;
    let bad_json: Value = serde_json::from_slice(&bad_out)?;
    assert_eq!(bad_json["ok"], json!(false));
    assert_eq!(bad_json.pointer("/error_detail/code"), Some(&json!("unauthorized")));
    assert_eq!(app.poll_live_control(&ctx), 0);

    // 2. Valid inline token on mutating command while 32 slots are full replies busy without UI mutation or WAL write.
    let mut mut_reader = Cursor::new(
        format!("{{\"id\":\"mut\",\"method\":\"sheet.createData\",\"token\":\"{tok}\",\"params\":{{\"sheet_id\":\"blocked\",\"title\":\"No\"}}}}\n")
            .into_bytes(),
    );
    let mut mut_out = Vec::new();
    super::serve_live_control_io_with_slot(&mut mut_reader, &mut mut_out, &bridge, Some(&mut slot_mut), |_| {})?;
    let mut_json: Value = serde_json::from_slice(&mut_out)?;
    assert_eq!(mut_json["ok"], json!(false));
    assert!(mut_json["error"].as_str().is_some_and(|e| e.contains("busy")));
    assert_eq!(app.poll_live_control(&ctx), 0);
    let win_id = app.active_window_id();
    let win = app.runtime.window(win_id)?;
    assert!(win.app().document().data_sheets.is_empty(), "blocked inline-token mutation must not modify UiApp");
    assert!(!win.has_unsaved_changes(), "blocked inline-token mutation must not dirty window or WAL");

    // 3. Valid inline token on `app.quit` while 32 slots are full replies busy without shutting down.
    let mut quit_reader = Cursor::new(format!("{{\"id\":\"q33\",\"method\":\"app.quit\",\"token\":\"{tok}\"}}\n").into_bytes());
    let mut quit_out = Vec::new();
    super::serve_live_control_io_with_slot(&mut quit_reader, &mut quit_out, &bridge, Some(&mut slot_quit), |_| {})?;
    let quit_json: Value = serde_json::from_slice(&quit_out)?;
    assert_eq!(quit_json["ok"], json!(false));
    assert!(quit_json["error"].as_str().is_some_and(|e| e.contains("busy")));
    assert_eq!(app.poll_live_control(&ctx), 0);
    assert!(!bridge.is_shutdown());
    assert!(!app.close_confirmed());

    // 4. Valid `"auth"` handshake while 32 slots are full also replies busy without touching UI queue.
    let mut auth_reader = Cursor::new(format!("{{\"id\":\"a33\",\"method\":\"auth\",\"params\":{{\"token\":\"{tok}\"}}}}\n").into_bytes());
    let mut auth_out = Vec::new();
    super::serve_live_control_io_with_slot(&mut auth_reader, &mut auth_out, &bridge, Some(&mut slot_auth), |_| {})?;
    let auth_json: Value = serde_json::from_slice(&auth_out)?;
    assert_eq!(auth_json["ok"], json!(false));
    assert!(auth_json["error"].as_str().is_some_and(|e| e.contains("busy")));
    assert_eq!(app.poll_live_control(&ctx), 0);

    drop((slot_32, held_slots));
    Ok(())
}

#[test]
fn live_promoted_inline_token_quit_and_conn_auth_semantics() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_ui_egui::control_io::ControlClientPool;

    let auth = ControlAuth::from_token("live-promoted-quit-auth-secret")?;
    let tok = auth.as_str().to_owned();
    let ctx = eframe::egui::Context::default();

    // 1. CB-290: One-shot promoted inline-token `app.quit` writes ack, flushes, and signals shutdown.
    let (bridge, channel) = LiveControlBridge::new(auth.clone());
    let mut app = build_test_live_window(channel)?;
    let pool = ControlClientPool::new();
    let mut slot_ok_quit = pool.admit_pre_auth(None)?;
    let bridge_bg = bridge.clone();
    let quit_wire = format!("{{\"id\":\"q-ok\",\"method\":\"app.quit\",\"token\":\"{tok}\"}}\n").into_bytes();
    let quit_thread = std::thread::spawn(move || -> io::Result<Vec<u8>> {
        let mut r = Cursor::new(quit_wire);
        let mut w = Vec::new();
        super::serve_live_control_io_with_slot(&mut r, &mut w, &bridge_bg, Some(&mut slot_ok_quit), |_| {})?;
        Ok(w)
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while !quit_thread.is_finished() && Instant::now() < deadline {
        let _ = app.poll_live_control(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    let ok_quit_bytes = quit_thread.join().map_err(|_| "quit thread panicked")??;
    let ok_quit_json: Value = serde_json::from_slice(&ok_quit_bytes)?;
    assert_eq!(ok_quit_json["id"], json!("q-ok"));
    assert_eq!(ok_quit_json["ok"], json!(true));
    assert_eq!(ok_quit_json.pointer("/result/quit"), Some(&json!(true)));
    assert!(bridge.is_shutdown());
    assert!(app.close_confirmed());

    // 2. Inline-token promotion preserves `conn_authenticated = false` on subsequent tokenless frames.
    let (bridge2, channel2) = LiveControlBridge::new(auth);
    let mut app2 = build_test_live_window(channel2)?;
    let script = format!(
        "{{\"id\":\"i1\",\"method\":\"ping\",\"token\":\"{tok}\"}}\n\
         {{\"id\":\"i2\",\"method\":\"ping\"}}\n\
         {{\"id\":\"i3\",\"method\":\"auth\",\"params\":{{\"token\":\"{tok}\"}}}}\n\
         {{\"id\":\"i4\",\"method\":\"ping\"}}\n\
         {{\"id\":\"i5\",\"method\":\"auth\",\"params\":{{\"token\":\"wrong\"}}}}\n\
         {{\"id\":\"i6\",\"method\":\"ping\"}}\n"
    );
    let bridge2_bg = bridge2.clone();
    let seq_thread = std::thread::spawn(move || -> io::Result<Vec<u8>> {
        let mut r = Cursor::new(script.into_bytes());
        let mut w = Vec::new();
        serve_live_control_io(&mut r, &mut w, &bridge2_bg, |_| {})?;
        Ok(w)
    });
    let seq_deadline = Instant::now() + Duration::from_secs(2);
    while !seq_thread.is_finished() && Instant::now() < seq_deadline {
        let _ = app2.poll_live_control(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    let seq_bytes = seq_thread.join().map_err(|_| "seq thread panicked")??;
    let seq_replies: Vec<Value> = String::from_utf8(seq_bytes)?.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
    assert_eq!(seq_replies.len(), 6);
    assert_eq!(seq_replies[0]["ok"], json!(true));
    assert_eq!(seq_replies[1].pointer("/error_detail/code"), Some(&json!("unauthorized")));
    assert_eq!(seq_replies[2]["result"]["authenticated"], json!(true));
    assert_eq!(seq_replies[3]["ok"], json!(true));
    assert_eq!(seq_replies[4].pointer("/error_detail/code"), Some(&json!("unauthorized")));
    assert_eq!(seq_replies[5].pointer("/error_detail/code"), Some(&json!("unauthorized")));
    Ok(())
}

#[test]
fn live_authenticated_send_respects_deadline_requests_repaint_and_preserves_slow_reply_wait() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_ui_egui::control_io::CONTROL_REQUEST_QUEUE_CAPACITY;

    let auth = ControlAuth::from_token("live-send-deadline-secret")?;
    let (bridge, channel) = LiveControlBridge::new(auth.clone());
    let ctx = eframe::egui::Context::default();
    let repaints = Arc::new(AtomicUsize::new(0));
    let repaints_cb = Arc::clone(&repaints);
    ctx.set_request_repaint_callback(move |_| {
        repaints_cb.fetch_add(1, Ordering::AcqRel);
    });
    let _ = channel.egui_ctx_cell.set(ctx);

    // Saturate the 48-entry inbound queue while the UI loop does not drain.
    for _ in 0..CONTROL_REQUEST_QUEUE_CAPACITY {
        let (tx, _rx) = mpsc::channel();
        bridge
            .request_tx
            .try_send(super::LiveControlRequest {
                raw_bytes: b"{\"id\":\"fill\",\"method\":\"ping\"}\n".to_vec(),
                auth: auth.clone(),
                conn_authenticated: true,
                evicted: None,
                reply_tx: tx,
            })
            .map_err(|_| "failed to fill live control queue")?;
    }

    let start = Instant::now();
    let timed_out = bridge.dispatch_frame_with_options(
        b"{\"id\":\"sat\",\"method\":\"ping\"}\n".to_vec(),
        super::LiveDispatchOptions {
            conn_authenticated: true,
            queue_authenticated: true,
            evicted: None,
            reply_deadline: None,
            send_timeout: Duration::from_millis(60),
        },
    );
    let elapsed = start.elapsed();
    assert!(timed_out.is_none(), "saturated live queue must fail cleanly at send deadline");
    assert!(elapsed >= Duration::from_millis(45) && elapsed < Duration::from_millis(500), "unexpected send deadline elapsed {elapsed:?}");
    assert!(repaints.load(Ordering::Acquire) > 0, "TrySendError::Full must request an egui repaint");

    // Drain the queue and verify a slow reply (> send_timeout) still completes without timing out.
    while channel.request_rx.try_recv().is_ok() {}
    let slow_worker = std::thread::spawn(move || {
        if let Ok(req) = channel.request_rx.recv_timeout(Duration::from_secs(1)) {
            std::thread::sleep(Duration::from_millis(120));
            let _ = req.reply_tx.send(Ok(LiveControlFrameOutput {
                response_bytes: b"{\"id\":\"slow\",\"ok\":true,\"result\":{\"done\":true},\"error\":null}\n".to_vec(),
                quit: false,
                close_connection: false,
                auth_succeeded: None,
            }));
        }
    });
    let slow_out = bridge
        .dispatch_frame_with_options(
            b"{\"id\":\"slow\",\"method\":\"fit.run\"}\n".to_vec(),
            super::LiveDispatchOptions {
                conn_authenticated: true,
                queue_authenticated: true,
                evicted: None,
                reply_deadline: None,
                send_timeout: Duration::from_millis(50),
            },
        )
        .ok_or("slow reply after successful enqueue must not be cut short by send deadline")?;
    let slow_json: Value = serde_json::from_slice(&slow_out.response_bytes)?;
    assert_eq!(slow_json["ok"], json!(true));
    assert_eq!(slow_json["id"], json!("slow"));
    let _ = slow_worker.join();
    Ok(())
}

#[test]
fn live_control_mutual_challenge_response_and_single_use_replay_rejection() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_platform::{decode_hex_32, encode_hex_32};

    let Some((listener, addr)) = probe_loopback_listener()? else {
        return Ok(());
    };
    listener.set_nonblocking(true)?;
    let auth = ControlAuth::from_token("live-mutual-challenge-secret")?;
    let (bridge, channel) = LiveControlBridge::new(auth.clone());

    let responder = std::thread::spawn(move || {
        while !channel.shutdown.load(Ordering::Acquire) {
            if let Ok(req) = channel.request_rx.recv_timeout(Duration::from_millis(20)) {
                let parsed: Value = serde_json::from_slice(&req.raw_bytes).unwrap_or_else(|_| json!({}));
                let id = parsed.get("id").cloned().unwrap_or_else(|| json!(""));
                let method = parsed.get("method").and_then(Value::as_str).unwrap_or("");
                let quit = method == "app.quit";
                let body =
                    format!("{}\n", json!({ "id": id, "ok": true, "result": { "method": method, "authed": req.conn_authenticated }, "error": null }));
                let _ = req.reply_tx.send(Ok(LiveControlFrameOutput {
                    response_bytes: body.into_bytes(),
                    quit,
                    close_connection: quit,
                    auth_succeeded: None,
                }));
            }
        }
    });

    let mut guard = spawn_live_control_accept_loop_with_reject(
        bridge.clone(),
        move || listener.accept().map(|(s, _)| s),
        |mut s: TcpStream, b: &LiveControlBridge| {
            s.set_nonblocking(false)?;
            s.set_read_timeout(Some(Duration::from_millis(100)))?;
            s.set_write_timeout(Some(Duration::from_secs(2)))?;
            let mut reader = BufReader::new(s.try_clone()?);
            serve_live_control_io(&mut reader, &mut s, b, |_| {})
        },
        |mut busy: TcpStream| {
            write_busy_control_error(&mut busy);
            let _ = busy.shutdown(Shutdown::Both);
        },
    )?;

    let send_json = |w: &mut BufWriter<TcpStream>, r: &mut BufReader<TcpStream>, v: &Value| -> io::Result<Value> {
        writeln!(w, "{v}")?;
        w.flush()?;
        let mut line = String::new();
        r.read_line(&mut line)?;
        serde_json::from_str(&line).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))
    };

    // 1. Failed auth_response clears the single-use challenge so subsequent valid proof is rejected.
    let s1 = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
    s1.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut r1 = BufReader::new(s1.try_clone()?);
    let mut w1 = BufWriter::new(s1);
    let cnonce1 = ControlAuth::generate_nonce()?;
    let ch1 = send_json(
        &mut w1,
        &mut r1,
        &json!({
            "id": "mcp-auth-1",
            "method": "auth_challenge",
            "params": { "client_nonce": encode_hex_32(&cnonce1) }
        }),
    )?;
    assert_eq!(ch1["ok"], json!(true));
    let snonce1 = decode_hex_32(ch1["result"]["server_nonce"].as_str().ok_or("missing server_nonce")?).ok_or("bad snonce")?;
    let sproof1 = decode_hex_32(ch1["result"]["server_proof"].as_str().ok_or("missing server_proof")?).ok_or("bad sproof")?;
    assert!(auth.verify_server_proof(&cnonce1, &snonce1, &sproof1));

    let bad_resp = send_json(
        &mut w1,
        &mut r1,
        &json!({
            "id": "mcp-auth-2",
            "method": "auth_response",
            "params": { "client_proof": encode_hex_32(&[0x22_u8; 32]) }
        }),
    )?;
    assert_eq!(bad_resp["ok"], json!(false));

    let real_proof1 = encode_hex_32(&auth.client_proof(&cnonce1, &snonce1));
    let retry_same_challenge = send_json(
        &mut w1,
        &mut r1,
        &json!({
            "id": "mcp-auth-3",
            "method": "auth_response",
            "params": { "client_proof": real_proof1 }
        }),
    )?;
    assert_eq!(retry_same_challenge["ok"], json!(false));
    assert!(retry_same_challenge["error"].as_str().is_some_and(|e| e.contains("missing or already-used auth_challenge")));
    drop((r1, w1));

    // 2. Valid mutual handshake succeeds, authenticates ping, and rejects replay of auth_response.
    let s2 = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
    s2.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut r2 = BufReader::new(s2.try_clone()?);
    let mut w2 = BufWriter::new(s2);
    let cnonce2 = ControlAuth::generate_nonce()?;
    let ch2 = send_json(
        &mut w2,
        &mut r2,
        &json!({
            "id": "mcp-auth-1",
            "method": "auth_challenge",
            "params": { "client_nonce": encode_hex_32(&cnonce2) }
        }),
    )?;
    assert_eq!(ch2["ok"], json!(true));
    let snonce2 = decode_hex_32(ch2["result"]["server_nonce"].as_str().ok_or("missing server_nonce")?).ok_or("bad snonce")?;
    let sproof2 = decode_hex_32(ch2["result"]["server_proof"].as_str().ok_or("missing server_proof")?).ok_or("bad sproof")?;
    assert!(auth.verify_server_proof(&cnonce2, &snonce2, &sproof2));

    let cproof2 = encode_hex_32(&auth.client_proof(&cnonce2, &snonce2));
    let ok2 = send_json(
        &mut w2,
        &mut r2,
        &json!({
            "id": "mcp-auth-2",
            "method": "auth_response",
            "params": { "client_proof": cproof2 }
        }),
    )?;
    assert_eq!(ok2["ok"], json!(true));
    assert_eq!(ok2["result"]["authenticated"], json!(true));

    let ping = send_json(&mut w2, &mut r2, &json!({ "id": "p-1", "method": "ping" }))?;
    assert_eq!(ping["ok"], json!(true));
    assert_eq!(ping["result"]["authed"], json!(true));

    let replay = send_json(
        &mut w2,
        &mut r2,
        &json!({
            "id": "replay-1",
            "method": "auth_response",
            "params": { "client_proof": cproof2 }
        }),
    )?;
    assert_eq!(replay["ok"], json!(false));
    assert!(replay["error"].as_str().is_some_and(|e| e.contains("missing or already-used auth_challenge")));
    drop((r2, w2));

    // 3. Legacy raw `auth` remains accepted for backward compatibility.
    let s3 = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
    s3.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut r3 = BufReader::new(s3.try_clone()?);
    let mut w3 = BufWriter::new(s3);
    let leg = send_json(
        &mut w3,
        &mut r3,
        &json!({
            "id": "leg-1",
            "method": "auth",
            "params": { "token": auth.as_str() }
        }),
    )?;
    assert_eq!(leg["ok"], json!(true));
    let quit = send_json(&mut w3, &mut r3, &json!({ "id": "q-1", "method": "app.quit" }))?;
    assert_eq!(quit["ok"], json!(true));
    drop((r3, w3));

    guard.stop();
    let _ = responder.join();
    Ok(())
}

#[test]
fn live_ui_screenshot_and_inspect_enforce_strict_params_and_preserve_flat_viewport() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::ErrorCode;
    use curvebook_ui_egui::egui_shell::GeometryStamp;
    use curvebook_ui_egui::interaction::ViewportMetrics;

    use crate::desktop_host::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};
    use crate::gui_window::CurveBookNativeApp;

    let initial_vp = ViewportMetrics::new(1024.0, 640.0, 1.0);
    let mut runtime = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        recovery_root: None,
        initial_viewport: initial_vp,
        ..DesktopHostConfig::default()
    });
    let outcome = runtime.dispatch(DesktopHostEvent::WindowOpened { initial_file: None, viewport: initial_vp })?;
    let win_id = outcome.window_id.ok_or("missing opened window id")?;
    let mut app = CurveBookNativeApp::new(runtime, win_id, None);
    let ctx = eframe::egui::Context::default();
    let stamp = GeometryStamp { frame_seq: 1, pass_nr: 1, physical_width_px: 1024, physical_height_px: 640, scale_bps: 10_000, settled: true };

    // 1. Live `ui.screenshot` rejects unknown keys, duplicate region/target, dpi+scale_factor, out-of-range scale_factor, and NUL path.
    for (params, expected_ptr, label) in [
        (json!({ "__unknown_live_probe__": true }), "/__unknown_live_probe__", "unknown key"),
        (json!({ "region": "canvas", "target": "full_window" }), "/target", "region+target"),
        (json!({ "dpi": 144, "scale_factor": 2.0 }), "/scale_factor", "dpi+scale_factor"),
        (json!({ "scale_factor": 99.0 }), "/scale_factor", "out-of-range scale_factor"),
        (json!({ "path": "bad\0shot.png" }), "/path", "NUL byte path"),
    ] {
        let err = app.handle_live_ui_screenshot(&json!("shot-err"), stamp, &params).err().ok_or(format!("expected {label} to fail"))?;
        assert_eq!(err.code, ErrorCode::BadInput, "{label}: expected BadInput, got {err:?}");
        assert_eq!(
            err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str),
            Some(expected_ptr),
            "{label}: unexpected error details {:?}",
            err.details
        );
    }

    // 2. Live `ui.inspect` preserves flat viewport overrides (`width`/`height`/`dpi`), falls back to live stamp when omitted,
    //    and enforces aligned MCP bounds (`width >= 160`).
    let flat_wh_params = json!({ "width": 1440.0, "height": 900.0 });
    let flat_wh = super::ui_dispatch::resolve_live_inspect_params(stamp, &flat_wh_params)?;
    assert!((flat_wh.metrics.logical_width - 1440.0).abs() < 1e-6);
    assert!((flat_wh.metrics.logical_height - 900.0).abs() < 1e-6);
    assert!((flat_wh.metrics.scale_factor - 1.0).abs() < 1e-6);

    let flat_dpi_params = json!({ "dpi": 192 });
    let flat_dpi = super::ui_dispatch::resolve_live_inspect_params(stamp, &flat_dpi_params)?;
    assert!((flat_dpi.metrics.scale_factor - 2.0).abs() < 1e-6);

    let omitted_params = json!({ "scope": "canvas" });
    let omitted = super::ui_dispatch::resolve_live_inspect_params(stamp, &omitted_params)?;
    assert!((omitted.metrics.logical_width - 1024.0).abs() < 1e-6);
    assert!((omitted.metrics.logical_height - 640.0).abs() < 1e-6);
    assert!((omitted.metrics.scale_factor - 1.0).abs() < 1e-6);

    let _snap = app.handle_live_ui_inspect(&ctx, stamp, &json!({ "width": 1440.0, "height": 900.0 }))?;
    let low_w = app.handle_live_ui_inspect(&ctx, stamp, &json!({ "width": 159.0 })).err().ok_or("expected width=159 to fail")?;
    assert_eq!(low_w.code, ErrorCode::BadInput);
    assert_eq!(low_w.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/width"));

    Ok(())
}

#[test]
fn live_control_stop_shuts_down_stalled_active_tcp_clients_promptly() -> Result<(), Box<dyn std::error::Error>> {
    let Some((listener, addr)) = probe_loopback_listener()? else {
        return Ok(());
    };
    listener.set_nonblocking(true)?;
    let auth = ControlAuth::from_token("stop-stalled-client-secret")?;
    let (bridge, _channel) = LiveControlBridge::new(auth);
    let client_entered = Arc::new(AtomicBool::new(false));
    let client_entered_bg = Arc::clone(&client_entered);

    let mut guard = spawn_live_control_accept_loop_with_reject(
        bridge.clone(),
        move || listener.accept().map(|(s, _)| s),
        move |mut stream: TcpStream, _b: &LiveControlBridge| {
            stream.set_nonblocking(false)?;
            // Simulate a long blocking read/write timeout (e.g. CONTROL_CLIENT_IDLE_TIMEOUT = 2s+).
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            stream.set_write_timeout(Some(Duration::from_secs(5)))?;
            client_entered_bg.store(true, Ordering::Release);
            let mut buf = [0u8; 16];
            let _ = stream.read(&mut buf);
            Ok(())
        },
        |_busy| {},
    )?;

    let stalled_peer = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
    let enter_deadline = Instant::now() + Duration::from_secs(2);
    while !client_entered.load(Ordering::Acquire) && Instant::now() < enter_deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(client_entered.load(Ordering::Acquire), "stalled client must have entered handler");

    let stop_started = Instant::now();
    guard.stop();
    let elapsed = stop_started.elapsed();
    drop(stalled_peer);

    assert!(elapsed < Duration::from_millis(1200), "LiveControlServerGuard::stop must shut down stalled TCP clients promptly (elapsed={elapsed:?})");
    assert_eq!(guard.active_client_count(), 0, "stalled client thread must exit after socket shutdown");
    Ok(())
}

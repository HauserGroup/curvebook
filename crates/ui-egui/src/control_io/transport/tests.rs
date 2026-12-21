use std::io::{self, BufRead, BufReader, BufWriter, ErrorKind, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use curvebook_platform::ControlAuth;
use serde_json::{Value, json};

use super::{
    CONTROL_REQUEST_QUEUE_CAPACITY, ControlClientPool, MAX_LIVE_PRE_AUTH_CONTROL_THREADS, MAX_PRE_AUTH_CONTROL_CLIENTS, bind_control_tcp_listener,
    recv_control_reply_bounded, serve_control_listener_with_handler,
};
use crate::UiApp;
use crate::control_io::{ControlLoopAction, ControlResponse};

#[test]
fn pre_auth_live_thread_ceiling_rejects_beyond_double_pre_auth_cap_until_evicted_guard_drops() {
    let pool = ControlClientPool::new();
    assert_eq!(MAX_LIVE_PRE_AUTH_CONTROL_THREADS, MAX_PRE_AUTH_CONTROL_CLIENTS * 2);

    // Wave 1: fill the 16 active pre-auth slots.
    let mut first_wave = Vec::with_capacity(MAX_PRE_AUTH_CONTROL_CLIENTS);
    for _ in 0..MAX_PRE_AUTH_CONTROL_CLIENTS {
        let slot = pool.admit_pre_auth(None).expect("wave 1 pre-auth admission must succeed");
        assert!(!slot.is_evicted());
        first_wave.push(slot);
    }
    assert_eq!(pool.pre_auth_count(), MAX_PRE_AUTH_CONTROL_CLIENTS);
    assert_eq!(pool.live_pre_auth_thread_count(), MAX_PRE_AUTH_CONTROL_CLIENTS);

    // Wave 2: admit 16 more while wave 1 guards remain alive (evicting wave 1, hitting ceiling 32).
    let mut second_wave = Vec::with_capacity(MAX_PRE_AUTH_CONTROL_CLIENTS);
    for _ in 0..MAX_PRE_AUTH_CONTROL_CLIENTS {
        let slot = pool.admit_pre_auth(None).expect("wave 2 pre-auth admission must succeed below live thread ceiling");
        assert!(!slot.is_evicted());
        second_wave.push(slot);
    }
    assert!(first_wave.iter().all(|slot| slot.is_evicted()));
    assert!(second_wave.iter().all(|slot| !slot.is_evicted()));
    assert_eq!(pool.pre_auth_count(), MAX_PRE_AUTH_CONTROL_CLIENTS);
    assert_eq!(pool.live_pre_auth_thread_count(), MAX_LIVE_PRE_AUTH_CONTROL_THREADS);

    // 33rd admission must be rejected immediately without evicting wave 2.
    assert!(pool.admit_pre_auth(None).is_err(), "33rd pre-auth admission must fail at live thread ceiling");
    assert!(!second_wave[0].is_evicted(), "rejected admission must not evict an active pre-auth slot");
    assert_eq!(pool.live_pre_auth_thread_count(), MAX_LIVE_PRE_AUTH_CONTROL_THREADS);

    // Dropping one evicted guard frees one live-thread slot and allows admission again.
    drop(first_wave.pop());
    assert_eq!(pool.live_pre_auth_thread_count(), MAX_LIVE_PRE_AUTH_CONTROL_THREADS - 1);
    let replacement = pool.admit_pre_auth(None).expect("dropping one evicted guard must allow a new admission");
    assert_eq!(pool.live_pre_auth_thread_count(), MAX_LIVE_PRE_AUTH_CONTROL_THREADS);
    assert!(second_wave[0].is_evicted());

    drop(replacement);
    drop(second_wave);
    drop(first_wave);
    assert_eq!(pool.live_pre_auth_thread_count(), 0);
    assert_eq!(pool.pre_auth_count(), 0);
}

#[test]
fn headless_evicted_waiter_exits_promptly_and_authenticated_client_succeeds() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Evicted waiter wakes from recv_control_reply_bounded within < 200 ms without receiving a reply.
    let (_reply_tx, reply_rx) = mpsc::channel::<u32>();
    let shutdown = Arc::new(AtomicBool::new(false));
    let evicted = Arc::new(AtomicBool::new(false));
    let evict_bg = Arc::clone(&evicted);
    let evictor = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(15));
        evict_bg.store(true, Ordering::Release);
    });
    let start = Instant::now();
    let reply = recv_control_reply_bounded(&reply_rx, &shutdown, Some(evicted.as_ref()), Some(Instant::now() + Duration::from_secs(2)));
    let elapsed = start.elapsed();
    let _ = evictor.join();
    assert!(reply.is_none(), "evicted waiter must return None without waiting for reply");
    assert!(elapsed < Duration::from_millis(200), "evicted waiter took {elapsed:?}, expected < 200ms");

    // 2. Deadline expiration also wakes promptly without waiting for a reply.
    let (_deadline_tx, deadline_rx) = mpsc::channel::<u32>();
    let dl_start = Instant::now();
    let dl_reply = recv_control_reply_bounded(&deadline_rx, &shutdown, None, Some(Instant::now() + Duration::from_millis(20)));
    assert!(dl_reply.is_none());
    assert!(dl_start.elapsed() < Duration::from_millis(200));

    // 2b. A reply queued immediately before shutdown (e.g. `app.quit`) must still be delivered,
    //     while an empty channel under shutdown returns None immediately.
    let (quit_tx, quit_rx) = mpsc::channel::<u32>();
    quit_tx.send(42)?;
    let shutdown_set = AtomicBool::new(true);
    assert_eq!(recv_control_reply_bounded(&quit_rx, &shutdown_set, None, None), Some(42));
    let (_empty_tx, empty_rx) = mpsc::channel::<u32>();
    let empty_start = Instant::now();
    assert_eq!(recv_control_reply_bounded(&empty_rx, &shutdown_set, None, None), None);
    assert!(empty_start.elapsed() < Duration::from_millis(100));

    // 3. End-to-end headless loopback server: flood pre-auth connections while consumer is briefly
    //    busy, verify evicted frames are skipped and a legitimate authenticated client succeeds.
    assert_eq!(CONTROL_REQUEST_QUEUE_CAPACITY, 48);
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

    let auth = ControlAuth::from_token("headless-eviction-bounds-secret")?;
    let server_auth = auth.clone();
    let release_gate = Arc::new(AtomicBool::new(false));
    let gate_bg = Arc::clone(&release_gate);
    let handler_calls = Arc::new(AtomicUsize::new(0));
    let calls_bg = Arc::clone(&handler_calls);
    let server = std::thread::spawn(move || -> std::io::Result<()> {
        let mut app = UiApp::new();
        serve_control_listener_with_handler(&mut app, &listener, &server_auth, move |_app, req| {
            calls_bg.fetch_add(1, Ordering::AcqRel);
            if req.method == "gate.hold" {
                let deadline = Instant::now() + Duration::from_secs(2);
                while !gate_bg.load(Ordering::Acquire) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(5));
                }
                return (ControlResponse::ok(req.id, json!({ "released": true })), ControlLoopAction::Continue);
            }
            if req.method == "app.quit" {
                return (ControlResponse::ok(req.id, json!({ "quit": true })), ControlLoopAction::Quit);
            }
            (ControlResponse::ok(req.id, json!({ "method": req.method })), ControlLoopAction::Continue)
        })
    });

    // Hold the consumer inside one authenticated request so queued pre-auth frames pile up and get evicted.
    let tok = auth.as_str().to_owned();
    let gate_tok = tok.clone();
    let gate_client = std::thread::spawn(move || -> std::io::Result<Value> {
        let conn = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
        conn.set_read_timeout(Some(Duration::from_secs(3)))?;
        let mut r = BufReader::new(conn.try_clone()?);
        let mut w = BufWriter::new(conn);
        w.write_all(format!("{{\"id\":\"gate\",\"method\":\"gate.hold\",\"token\":\"{gate_tok}\"}}\n").as_bytes())?;
        w.flush()?;
        let mut line = String::new();
        r.read_line(&mut line)?;
        serde_json::from_str(&line).map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e))
    });

    let wait_gate = Instant::now() + Duration::from_secs(1);
    while handler_calls.load(Ordering::Acquire) == 0 && Instant::now() < wait_gate {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(handler_calls.load(Ordering::Acquire), 1);

    // Open 24 pre-auth connections sending complete frames; the oldest 8 are FIFO-evicted while consumer is gated.
    let mut flood_conns = Vec::new();
    for i in 0..24usize {
        if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
            let _ = s.write_all(format!("{{\"id\":\"evict-{i}\",\"method\":\"ping\"}}\n").as_bytes());
            let _ = s.flush();
            flood_conns.push(s);
        }
    }
    // Release the gate and immediately send a legitimate authenticated request + quit.
    release_gate.store(true, Ordering::Release);
    let gate_resp = gate_client.join().map_err(|_| "gate client panicked")??;
    assert_eq!(gate_resp["ok"], json!(true));

    let legit = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
    legit.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut r = BufReader::new(legit.try_clone()?);
    let mut w = BufWriter::new(legit);
    w.write_all(format!("{{\"id\":\"ok-1\",\"method\":\"ping\",\"token\":\"{tok}\"}}\n").as_bytes())?;
    w.flush()?;
    let mut reply = String::new();
    r.read_line(&mut reply)?;
    let parsed: Value = serde_json::from_str(&reply)?;
    assert_eq!(parsed["ok"], json!(true));
    assert_eq!(parsed["id"], json!("ok-1"));

    w.write_all(format!("{{\"id\":\"bye\",\"method\":\"app.quit\",\"token\":\"{tok}\"}}\n").as_bytes())?;
    w.flush()?;
    reply.clear();
    let _ = r.read_line(&mut reply);

    drop(flood_conns);
    server.join().map_err(|_| "headless server panicked")??;
    Ok(())
}

fn connect_headless_rw(addr: SocketAddr) -> io::Result<(BufReader<TcpStream>, BufWriter<TcpStream>)> {
    let conn = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    conn.set_read_timeout(Some(Duration::from_secs(2)))?;
    conn.set_write_timeout(Some(Duration::from_secs(2)))?;
    let r = BufReader::new(conn.try_clone()?);
    Ok((r, BufWriter::new(conn)))
}

fn send_headless_json(w: &mut BufWriter<TcpStream>, r: &mut BufReader<TcpStream>, req: &Value) -> io::Result<Value> {
    w.write_all(req.to_string().as_bytes())?;
    w.write_all(b"\n")?;
    w.flush()?;
    let mut line = String::new();
    r.read_line(&mut line)?;
    serde_json::from_str(&line).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))
}

fn assert_tcp_eof(r: &mut BufReader<TcpStream>) -> Result<(), Box<dyn std::error::Error>> {
    let mut extra = String::new();
    match r.read_line(&mut extra) {
        Ok(0) => Ok(()),
        Err(err) if matches!(err.kind(), ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof) => Ok(()),
        Ok(n) => Err(format!("expected closed socket after busy rejection, got {n} bytes: {extra:?}").into()),
        Err(err) => Err(Box::new(err)),
    }
}

#[test]
fn headless_pre_auth_slot_cap_rejects_inline_token_mutation_and_quit_before_dispatch() -> Result<(), Box<dyn std::error::Error>> {
    use super::MAX_AUTHENTICATED_CONTROL_CLIENTS;
    use crate::control_io::dispatch::dispatch_request;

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

    let auth = ControlAuth::from_token("headless-slot-cap-preauth-secret")?;
    let server_auth = auth.clone();
    let handler_calls = Arc::new(AtomicUsize::new(0));
    let calls_bg = Arc::clone(&handler_calls);
    let server = std::thread::spawn(move || -> io::Result<usize> {
        let mut app = UiApp::new();
        serve_control_listener_with_handler(&mut app, &listener, &server_auth, move |ui, req| {
            calls_bg.fetch_add(1, Ordering::AcqRel);
            dispatch_request(ui, req)
        })?;
        Ok(app.document().data_sheets.len())
    });

    let tok = auth.as_str().to_owned();
    // Fill 31 authenticated slots via socket-thread `"auth"` handshakes.
    let mut held = Vec::with_capacity(MAX_AUTHENTICATED_CONTROL_CLIENTS);
    for i in 0..(MAX_AUTHENTICATED_CONTROL_CLIENTS - 1) {
        let (mut r, mut w) = connect_headless_rw(addr)?;
        let resp = send_headless_json(&mut w, &mut r, &json!({"id": format!("a-{i}"), "method": "auth", "params": {"token": tok}}))?;
        assert_eq!(resp["ok"], json!(true));
        held.push((r, w));
    }

    // Pre-admit 4 clients while 1 authenticated slot remains free; synchronize each with a bad probe
    // so all 4 are guaranteed inside `serve_headless_tcp_client` before slot 32 promotes.
    let (mut r32, mut w32) = connect_headless_rw(addr)?;
    let (mut r_bad, mut w_bad) = connect_headless_rw(addr)?;
    let (mut r_mut, mut w_mut) = connect_headless_rw(addr)?;
    let (mut r_quit, mut w_quit) = connect_headless_rw(addr)?;
    for (r, w) in [(&mut r_bad, &mut w_bad), (&mut r_mut, &mut w_mut), (&mut r_quit, &mut w_quit)] {
        let probe = send_headless_json(w, r, &json!({"id": "probe", "method": "ping", "token": "wrong"}))?;
        assert_eq!(probe.pointer("/error_detail/code"), Some(&json!("unauthorized")));
    }

    // Promote client 32 -> all 32 authenticated slots are now occupied; consumer handler still untouched.
    let auth32 = send_headless_json(&mut w32, &mut r32, &json!({"id": "a-31", "method": "auth", "params": {"token": tok}}))?;
    assert_eq!(auth32["ok"], json!(true));
    assert_eq!(handler_calls.load(Ordering::Acquire), 0, "pre-auth handshakes and failures must not touch consumer queue");

    // 1. Bad inline token while 32 slots are full returns unauthorized (never leaks busy slot state).
    let bad_resp = send_headless_json(
        &mut w_bad,
        &mut r_bad,
        &json!({"id": "bad-full", "method": "sheet.createData", "token": "still-wrong", "params": {"sheet_id": "bad-s"}}),
    )?;
    assert_eq!(bad_resp["ok"], json!(false));
    assert_eq!(bad_resp.pointer("/error_detail/code"), Some(&json!("unauthorized")));

    // 2. Valid inline token on a mutating command while 32 slots are full returns busy + closes without dispatch.
    let mut_resp = send_headless_json(
        &mut w_mut,
        &mut r_mut,
        &json!({"id": "mut-33", "method": "sheet.createData", "token": tok, "params": {"sheet_id": "blocked-s", "title": "Blocked"}}),
    )?;
    assert_eq!(mut_resp["ok"], json!(false));
    assert!(mut_resp["error"].as_str().is_some_and(|m| m.contains("busy")));
    assert_tcp_eof(&mut r_mut)?;

    // 3. Valid inline token on `app.quit` while 32 slots are full returns busy + closes without stopping server.
    let quit_resp = send_headless_json(&mut w_quit, &mut r_quit, &json!({"id": "quit-33", "method": "app.quit", "token": tok}))?;
    assert_eq!(quit_resp["ok"], json!(false));
    assert!(quit_resp["error"].as_str().is_some_and(|m| m.contains("busy")));
    assert_tcp_eof(&mut r_quit)?;
    assert_eq!(handler_calls.load(Ordering::Acquire), 0, "rejected inline-token frames must never execute on consumer");

    // Server is still alive: slot 32 responds to ping.
    let alive = send_headless_json(&mut w32, &mut r32, &json!({"id": "alive", "method": "ping"}))?;
    assert_eq!(alive["ok"], json!(true));

    // Release slot 32 and verify an inline-token connection keeps `conn_authenticated = false` on subsequent frames.
    drop((r32, w32));
    std::thread::sleep(Duration::from_millis(60));
    let (mut r_in, mut w_in) = connect_headless_rw(addr)?;
    let in1 = send_headless_json(&mut w_in, &mut r_in, &json!({"id": "in-1", "method": "ping", "token": tok}))?;
    assert_eq!(in1["ok"], json!(true));
    let in2 = send_headless_json(&mut w_in, &mut r_in, &json!({"id": "in-2", "method": "ping"}))?;
    assert_eq!(in2["ok"], json!(false));
    assert_eq!(in2.pointer("/error_detail/code"), Some(&json!("unauthorized")));
    let bye = send_headless_json(&mut w_in, &mut r_in, &json!({"id": "in-quit", "method": "app.quit", "token": tok}))?;
    assert_eq!(bye.pointer("/result/quit"), Some(&json!(true)));

    drop((r_bad, w_bad, r_mut, w_mut, r_quit, w_quit, r_in, w_in, held));
    let sheet_count = server.join().map_err(|_| "headless server panicked")??;
    assert_eq!(sheet_count, 0, "blocked inline-token sheet.createData must never mutate UiApp");
    Ok(())
}

#[test]
fn headless_authenticated_send_respects_deadline_when_queue_saturated() -> Result<(), Box<dyn std::error::Error>> {
    use super::auth_protocol::ControlConnAuthState;
    use super::server::{HeadlessClientRequest, send_headless_request_authenticated_with_deadline};

    let (req_tx, req_rx) = mpsc::sync_channel::<HeadlessClientRequest>(1);
    let shutdown = AtomicBool::new(false);
    let (tx0, _rx0) = mpsc::channel();
    req_tx.try_send(HeadlessClientRequest {
        line: String::from("{}"),
        auth_state: ControlConnAuthState { authenticated: true, pending_challenge: None },
        reply_tx: tx0,
    })?;

    let (tx1, _rx1) = mpsc::channel();
    let start = Instant::now();
    let sent = send_headless_request_authenticated_with_deadline(
        &req_tx,
        HeadlessClientRequest {
            line: String::from("{\"id\":1}"),
            auth_state: ControlConnAuthState { authenticated: true, pending_challenge: None },
            reply_tx: tx1,
        },
        &shutdown,
        Duration::from_millis(60),
    );
    let elapsed = start.elapsed();
    assert!(!sent, "saturated queue must time out at send deadline");
    assert!(elapsed >= Duration::from_millis(45) && elapsed < Duration::from_millis(500), "unexpected send timeout elapsed {elapsed:?}");

    // When the consumer drains one slot before the deadline, send succeeds cleanly.
    let drainer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        let _ = req_rx.recv();
        req_rx.recv_timeout(Duration::from_millis(500)).ok().map(|r| r.line)
    });
    let (tx2, _rx2) = mpsc::channel();
    let delivered = send_headless_request_authenticated_with_deadline(
        &req_tx,
        HeadlessClientRequest {
            line: String::from("{\"id\":2}"),
            auth_state: ControlConnAuthState { authenticated: true, pending_challenge: None },
            reply_tx: tx2,
        },
        &shutdown,
        Duration::from_millis(300),
    );
    assert!(delivered, "draining one queue slot before send deadline must allow delivery");
    let received = drainer.join().map_err(|_| "drainer panicked")?;
    assert_eq!(received.as_deref(), Some("{\"id\":2}"));
    Ok(())
}

#[test]
fn headless_control_mutual_challenge_response_and_single_use_replay_rejection() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_platform::{decode_hex_32, encode_hex_32};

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

    let auth = ControlAuth::from_token("headless-mutual-challenge-secret")?;
    let server_auth = auth.clone();
    let server = std::thread::spawn(move || -> io::Result<()> {
        let mut app = UiApp::new();
        serve_control_listener_with_handler(&mut app, &listener, &server_auth, |_app, req| {
            let action = if req.method == "app.quit" { ControlLoopAction::Quit } else { ControlLoopAction::Continue };
            (ControlResponse::ok(req.id, json!({ "method": req.method })), action)
        })
    });

    // 1. Failed auth_response clears the single-use challenge so retrying with the real proof is still rejected.
    let (mut r_fail, mut w_fail) = connect_headless_rw(addr)?;
    let cnonce1 = ControlAuth::generate_nonce()?;
    let ch1 = send_headless_json(
        &mut w_fail,
        &mut r_fail,
        &json!({
            "id": "c-1",
            "method": "auth_challenge",
            "params": { "client_nonce": encode_hex_32(&cnonce1) }
        }),
    )?;
    assert_eq!(ch1["ok"], json!(true));
    let snonce1 = decode_hex_32(ch1["result"]["server_nonce"].as_str().ok_or("missing server_nonce")?).ok_or("bad snonce")?;
    let sproof1 = decode_hex_32(ch1["result"]["server_proof"].as_str().ok_or("missing server_proof")?).ok_or("bad sproof")?;
    assert!(auth.verify_server_proof(&cnonce1, &snonce1, &sproof1));

    let bad_resp = send_headless_json(
        &mut w_fail,
        &mut r_fail,
        &json!({
            "id": "c-2",
            "method": "auth_response",
            "params": { "client_proof": encode_hex_32(&[0x11_u8; 32]) }
        }),
    )?;
    assert_eq!(bad_resp["ok"], json!(false));
    assert_eq!(bad_resp.pointer("/error_detail/code"), Some(&json!("unauthorized")));

    // Now send the REAL client_proof for ch1: must be rejected because ch1 was cleared on failure!
    let real_proof1 = encode_hex_32(&auth.client_proof(&cnonce1, &snonce1));
    let replay_after_fail = send_headless_json(
        &mut w_fail,
        &mut r_fail,
        &json!({
            "id": "c-3",
            "method": "auth_response",
            "params": { "client_proof": real_proof1 }
        }),
    )?;
    assert_eq!(replay_after_fail["ok"], json!(false));
    assert!(replay_after_fail["error"].as_str().is_some_and(|e| e.contains("missing or already-used auth_challenge")));
    drop((r_fail, w_fail));

    // 2. Valid mutual handshake succeeds, authenticates subsequent commands, and rejects replay of auth_response.
    let (mut r_ok, mut w_ok) = connect_headless_rw(addr)?;
    let cnonce2 = ControlAuth::generate_nonce()?;
    let ch2 = send_headless_json(
        &mut w_ok,
        &mut r_ok,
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
    let authed = send_headless_json(
        &mut w_ok,
        &mut r_ok,
        &json!({
            "id": "mcp-auth-2",
            "method": "auth_response",
            "params": { "client_proof": cproof2 }
        }),
    )?;
    assert_eq!(authed["ok"], json!(true));
    assert_eq!(authed["result"]["authenticated"], json!(true));

    let ping = send_headless_json(&mut w_ok, &mut r_ok, &json!({ "id": "p-1", "method": "ping" }))?;
    assert_eq!(ping["ok"], json!(true));
    assert_eq!(ping["result"]["method"], json!("ping"));

    // Replay of auth_response after success must be rejected (and clears connection auth).
    let replay_after_ok = send_headless_json(
        &mut w_ok,
        &mut r_ok,
        &json!({
            "id": "replay-1",
            "method": "auth_response",
            "params": { "client_proof": cproof2 }
        }),
    )?;
    assert_eq!(replay_after_ok["ok"], json!(false));
    assert!(replay_after_ok["error"].as_str().is_some_and(|e| e.contains("missing or already-used auth_challenge")));
    drop((r_ok, w_ok));

    // 3. Legacy raw `auth` remains accepted for backward compatibility and can shut down server.
    let (mut r_leg, mut w_leg) = connect_headless_rw(addr)?;
    let leg = send_headless_json(
        &mut w_leg,
        &mut r_leg,
        &json!({
            "id": "leg-1",
            "method": "auth",
            "params": { "token": auth.as_str() }
        }),
    )?;
    assert_eq!(leg["ok"], json!(true));
    let quit = send_headless_json(&mut w_leg, &mut r_leg, &json!({ "id": "q-1", "method": "app.quit" }))?;
    assert_eq!(quit["ok"], json!(true));
    drop((r_leg, w_leg));

    server.join().map_err(|_| "headless server panicked")??;
    Ok(())
}

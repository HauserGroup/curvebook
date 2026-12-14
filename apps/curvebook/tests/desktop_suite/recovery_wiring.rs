#![forbid(unsafe_code)]

use std::fs;
use std::io::Write;
use std::net::SocketAddr;
use std::process::Command;
use std::time::Duration;

use curvebook::desktop_host::{
    DesktopHostConfig, DesktopHostRuntime, DesktopWindowId, dir_has_unrecovered_crash, open_dir_with_policy_safe_recovery,
    open_fresh_journal_for_seeded_session,
};
use curvebook::gui_window::CurveBookNativeApp;
use curvebook_doc::{CellCoord, SheetId};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::{
    CrashRecoveryJournal, DirectoryJournalBackend, JOURNAL_FILE_NAME, JournalBackend, LOCKFILE_NAME, SNAPSHOT_FILE_NAME, save_project_file,
};
use curvebook_ui_egui::ControlAuth;
use curvebook_ui_egui::interaction::ViewportMetrics;
use eframe::egui;
use serde_json::{Value, json};

use crate::common::{
    ChildGuard, NativeHarness, TempDirGuard, now_epoch_ms, reserve_ephemeral_port, send_control_lines, send_json_line, tcp_connect_loopback,
    wait_for_token_file,
};

fn open_recovered_window(
    recovery_dir: &std::path::Path,
    owner: &str,
    viewport: ViewportMetrics,
) -> Result<(DesktopHostRuntime, DesktopWindowId), Box<dyn std::error::Error>> {
    let (session, journal, report) = Session::open_dir_with_recovery(recovery_dir, owner, 2_000, 1_000)?;
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_dir.to_path_buf()), ..DesktopHostConfig::default() });
    let win_id = rt.open_window_with_recovery(session, viewport, recovery_dir.to_path_buf(), journal, Some(report))?;
    Ok((rt, win_id))
}

#[test]
fn r1_s11_01_default_single_instance_control_stream_journals_and_recovers_after_crash() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("s11-stream")?;
    let recovery_dir = dir.child("recovery");
    let auth = ControlAuth::from_token("test-recovery-wiring-secret-token")?;
    let viewport = ViewportMetrics::new(800.0, 600.0, 1.0);

    {
        let (mut rt, win_id) = open_recovered_window(&recovery_dir, "single-inst-1", viewport)?;
        let win = rt.window_mut(win_id)?;
        assert!(win.has_recovery_journal());

        let reqs = [
            json!({ "id": "r1", "method": "engine.execute", "token": auth.as_str(), "params": { "command_id": "sheet.createData", "params": { "sheet_id": "ctrl-ds", "title": "Control WAL", "kind": "column", "cols": 2, "rows": 4 } } }),
            json!({ "id": "r2", "method": "command.run", "token": auth.as_str(), "command": "table.setCell", "params": { "sheet_id": "ctrl-ds", "row": 0, "col": 0, "value": 12.5 } }),
            json!({ "id": "r3", "method": "command.run", "token": auth.as_str(), "command": "table.setCell", "params": { "sheet_id": "ctrl-ds", "row": 0, "col": 0, "value": 99.0 } }),
            json!({ "id": "r4", "method": "command.batch", "token": auth.as_str(), "params": { "atomic": true, "commands": [
                { "command": "table.setCell", "params": { "sheet_id": "ctrl-ds", "row": 1, "col": 0, "value": 5.0 } },
                { "command": "no.such.command", "params": {} }
            ] } }),
            json!({ "id": "r5", "method": "command.run", "token": auth.as_str(), "command": "edit.undo", "params": {} }),
            json!({ "id": "r6", "method": "table.setCell", "token": auth.as_str(), "params": { "sheet_id": "ctrl-ds", "row": 1, "col": 0, "value": 34.5 } }),
        ];
        let (lines, quit) = send_control_lines(win, &auth, &reqs)?;
        assert!(!quit && lines.len() == 6);
        assert_eq!(
            lines.iter().map(|v| v["ok"].as_bool()).collect::<Vec<_>>(),
            vec![Some(true), Some(true), Some(true), Some(false), Some(true), Some(true)]
        );
        assert!(recovery_dir.join(SNAPSHOT_FILE_NAME).is_file() && recovery_dir.join(JOURNAL_FILE_NAME).is_file());
        drop(rt);
    }

    let mut rec_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let rec_win_id = rec_rt.recover_window_from_dir(recovery_dir.clone(), viewport, 5_000)?;
    {
        let rec_win = rec_rt.window(rec_win_id)?;
        assert!(rec_win.recovered_from_crash());
        let ds = rec_win.app().session().document().data_sheet(&SheetId::new("ctrl-ds")).ok_or("missing recovered ctrl-ds")?;
        assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(12.5));
        assert_eq!(ds.cell(CellCoord::new(1, 0, 0)).and_then(|c| c.active_number()), Some(34.5));
    }
    rec_rt.close_all_force()?;
    assert!(!recovery_dir.join(LOCKFILE_NAME).exists());
    assert!(fs::read(recovery_dir.join(JOURNAL_FILE_NAME)).unwrap_or_default().is_empty());
    Ok(())
}

#[test]
fn r1_s11_01_and_s06_03_binary_default_launch_and_control_recovery() -> Result<(), Box<dyn std::error::Error>> {
    let bin = env!("CARGO_BIN_EXE_curvebook");
    let dir = TempDirGuard::new("s11-bin")?;
    let data_dir = dir.child("curvebook-data");
    let recovery_dir = data_dir.join("recovery");

    // 1. Clean default launch releases lockfile.
    let clean_out = Command::new(bin).env("HOME", dir.path()).args(["--headless-once", "--portable-dir"]).arg(dir.path()).output()?;
    assert!(clean_out.status.success() && !recovery_dir.join(LOCKFILE_NAME).exists());

    // 2. R1-S06-03: interior corrupt WAL line heals on launch without aborting.
    {
        let (mut s, mut j, _) = Session::open_dir_with_recovery(&recovery_dir, "precrash-owner", 1_000, 1)?;
        s.execute_and_record(
            &mut j,
            "sheet.createData",
            json!({ "sheet_id": "surviving-sheet", "title": "Intact Pre-Corrupt", "kind": "column", "cols": 1, "rows": 2 }),
        )?;
        let mut f = fs::OpenOptions::new().append(true).open(recovery_dir.join(JOURNAL_FILE_NAME))?;
        f.write_all(b"{\"format_version\":1,\"seq\":2,\"torn_interior")?;
        f.sync_data()?;
        s.execute_and_record(&mut j, "table.setCell", json!({ "sheet_id": "surviving-sheet", "row": 0, "col": 0, "value": 7.0 }))?;
        drop(j.abandon());
    }
    let heal_out = Command::new(bin).env("HOME", dir.path()).args(["--headless-once", "--portable-dir"]).arg(dir.path()).output()?;
    assert!(heal_out.status.success() && String::from_utf8_lossy(&heal_out.stderr).contains("curvebook recovery warning"));

    let (mut reopened, heal_journal, _) = Session::open_dir_with_recovery(&recovery_dir, "verify-heal", 2_000, now_epoch_ms() + 10)?;
    let healed_ds = reopened.document().data_sheet(&SheetId::new("surviving-sheet")).ok_or("missing surviving-sheet")?;
    assert_eq!(healed_ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(7.0));
    let _ = reopened.close_journal_cleanly(heal_journal)?;

    // 3. Default single-instance --control SIGKILL crash recovery over loopback TCP.
    let Some(port) = reserve_ephemeral_port()? else {
        return Ok(());
    };
    let portable_token_path = data_dir.join(format!("control-{port}.token"));
    let private_cfg_dir = dir.child("private-control-cfg");
    let token_path = private_cfg_dir.join(format!("control-{port}.token"));
    let mut guard = ChildGuard(
        Command::new(bin)
            .env("HOME", dir.path())
            .env("CURVEBOOK_CONFIG_DIR", &private_cfg_dir)
            .args(["--portable-dir"])
            .arg(dir.path())
            .args(["--control", &port.to_string()])
            .spawn()?,
    );
    let token = wait_for_token_file(&mut guard.0, &token_path, Duration::from_secs(10))?;
    assert!(!portable_token_path.exists(), "control token must not be created inside portable curvebook-data directory");

    let Some((mut r, mut w)) = tcp_connect_loopback(SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(2))? else {
        return Ok(());
    };
    for req in [
        json!({ "id": "tcp-1", "method": "engine.execute", "token": token, "params": { "command_id": "sheet.createData", "params": { "sheet_id": "tcp-sheet", "title": "TCP Recovered", "kind": "column", "cols": 1, "rows": 2 } } }),
        json!({ "id": "tcp-2", "method": "table.setCell", "token": token, "params": { "sheet_id": "tcp-sheet", "row": 0, "col": 0, "value": 42.25 } }),
    ] {
        assert_eq!(send_json_line(&mut w, &mut r, &req)?["ok"], json!(true));
    }
    drop((r, w));

    assert!(recovery_dir.join(JOURNAL_FILE_NAME).is_file());
    let _ = guard.0.kill();
    let _ = guard.0.wait();

    let (mut rec_tcp, rec_tcp_journal, tcp_report) =
        Session::open_dir_with_recovery(&recovery_dir, "post-sigkill-relaunch", 5_000, now_epoch_ms().saturating_add(400_000))?;
    assert!(tcp_report.recovered_from_stale_lock.is_some() && tcp_report.recovered_commands.len() == 2);
    let tcp_ds = rec_tcp.document().data_sheet(&SheetId::new("tcp-sheet")).ok_or("missing recovered tcp-sheet")?;
    assert_eq!(tcp_ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(42.25));
    let _ = rec_tcp.close_journal_cleanly(rec_tcp_journal)?;
    Ok(())
}

#[test]
fn r1_s11_03_lease_renewal_new_instance_isolation_and_multiwindow_close_all_force() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("s11-03-renewal-and-new-instance")?;
    let recovery_root = dir.child("recovery-root");
    let viewport = ViewportMetrics::new(800.0, 520.0, 2.0);

    let mut primary_rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let w1 = primary_rt.open_window(None, viewport)?;
    let initial_acquired = DirectoryJournalBackend::open_dir(&recovery_root)?.read_lease()?.ok_or("missing primary lease")?.acquired_epoch_ms;
    std::thread::sleep(Duration::from_millis(15));
    let _ = primary_rt
        .window_mut(w1)?
        .execute_and_journal("sheet.createData", json!({ "sheet_id": "renew-ds", "title": "Renew", "kind": "column", "cols": 1, "rows": 1 }))?;
    let after_fast_cmd = DirectoryJournalBackend::open_dir(&recovery_root)?.read_lease()?.ok_or("missing throttled lease")?.acquired_epoch_ms;
    assert_eq!(after_fast_cmd, initial_acquired, "default 5-min TTL lease must throttle rewrites within the 30s renewal window (CB-345)");

    // With a short TTL (40 ms -> 10 ms renewal interval), a mutating command after 15 ms renews the lockfile.
    let short_dir = dir.child("short-ttl-recovery");
    let (short_session, short_journal, short_report) = Session::open_dir_with_recovery(&short_dir, "short-ttl-owner", 40, now_epoch_ms())?;
    let mut short_rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(short_dir.clone()), ..DesktopHostConfig::default() });
    let ws = short_rt.open_window_with_recovery(short_session, viewport, short_dir.clone(), short_journal, Some(short_report))?;
    let short_initial = DirectoryJournalBackend::open_dir(&short_dir)?.read_lease()?.ok_or("missing short lease")?.acquired_epoch_ms;
    std::thread::sleep(Duration::from_millis(15));
    let _ = short_rt
        .window_mut(ws)?
        .execute_and_journal("sheet.createData", json!({ "sheet_id": "short-ds", "title": "Short", "kind": "column", "cols": 1, "rows": 1 }))?;
    let short_renewed = DirectoryJournalBackend::open_dir(&short_dir)?.read_lease()?.ok_or("missing renewed short lease")?.acquired_epoch_ms;
    assert!(short_renewed >= short_initial + 10, "short-TTL lease must renew once its throttled interval elapses");
    short_rt.close_all_force()?;

    let mut isolated_rt =
        DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), new_instance: true, ..DesktopHostConfig::default() });
    let iso_w = isolated_rt.open_window(None, viewport)?;
    let iso_dir = isolated_rt.window(iso_w)?.recovery_dir().ok_or("missing isolated dir")?.to_path_buf();
    assert!(iso_dir != recovery_root && iso_dir.join(LOCKFILE_NAME).is_file() && recovery_root.join(LOCKFILE_NAME).is_file());
    isolated_rt.close_all_force()?;
    assert!(!iso_dir.join(LOCKFILE_NAME).exists() && recovery_root.join(LOCKFILE_NAME).is_file());

    let w2 = primary_rt.open_window(None, viewport)?;
    let w2_dir = primary_rt.window(w2)?.recovery_dir().ok_or("missing w2 dir")?.to_path_buf();
    assert!(w2_dir.join(LOCKFILE_NAME).is_file());
    fs::write(
        recovery_root.join(LOCKFILE_NAME),
        serde_json::to_vec(&curvebook_format::JournalLockLease::new("external-owner", now_epoch_ms(), 300_000)?)?,
    )?;
    let close_err = primary_rt.close_all_force().expect_err("stolen lock on w1 must report error");
    assert!(close_err.to_string().contains("external-owner") && !w2_dir.join(LOCKFILE_NAME).exists() && recovery_root.join(LOCKFILE_NAME).is_file());
    Ok(())
}

#[test]
fn r1_s11_02_install_window_error_releases_recovery_lock() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("s11-02-install-rollback")?;
    let recovery_root = dir.child("recovery-root");
    let mut bad_rt = DesktopHostRuntime::new(DesktopHostConfig {
        recovery_root: Some(recovery_root.clone()),
        theme_override: Some(String::from("nonexistent-theme")),
        ..DesktopHostConfig::default()
    });
    assert!(bad_rt.open_window(None, ViewportMetrics::new(800.0, 520.0, 2.0)).is_err());
    assert!(!recovery_root.join(LOCKFILE_NAME).exists());
    Ok(())
}

#[test]
fn r1_s11_05_and_06_binary_corrupt_prefs_config_dir_and_no_prefs() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("s11-05-06-binary")?;
    let cfg_dir = dir.child("cfg");
    fs::create_dir_all(&cfg_dir)?;
    fs::write(cfg_dir.join("shortcuts.json"), "{not json")?;
    fs::write(cfg_dir.join("preferences.json"), "{also not json")?;

    let bin = env!("CARGO_BIN_EXE_curvebook");
    assert!(Command::new(bin).env("CURVEBOOK_CONFIG_DIR", &cfg_dir).args(["--headless-once"]).output()?.status.success());

    let script = dir.child("script.jsonl");
    fs::write(&script, "{\"WindowFocused\":{\"window_id\":1}}\n")?;
    let no_prefs = Command::new(bin)
        .env("CURVEBOOK_CONFIG_DIR", &cfg_dir)
        .env("CURVEBOOK_NO_PREFS", "1")
        .args(["--event-script", &script.display().to_string()])
        .output()?;
    assert!(no_prefs.status.success() && !cfg_dir.join("recovery").exists());
    Ok(())
}

#[test]
fn audit_2_mixed_batch_undo_and_create_recovers_exact_sheet_count() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("audit2-mixed-batch")?;
    let recovery_dir = dir.child("recovery");
    let auth = ControlAuth::from_token("audit2-mixed-batch-control-token")?;
    let viewport = ViewportMetrics::new(900.0, 620.0, 1.0);

    {
        let (mut rt, win_id) = open_recovered_window(&recovery_dir, "audit2-1", viewport)?;
        let win = rt.window_mut(win_id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "t1", "title": "First", "kind": "column", "cols": 1, "rows": 2 }))?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "t2", "title": "Second", "kind": "column", "cols": 1, "rows": 2 }))?;
        let (resps, quit) = send_control_lines(
            win,
            &auth,
            &[json!({
                "id": "b1", "method": "command.batch", "token": auth.as_str(),
                "params": { "atomic": true, "commands": [
                    { "command": "edit.undo", "params": {} },
                    { "command": "sheet.createData", "params": { "sheet_id": "t3", "title": "Third", "kind": "column", "cols": 1, "rows": 2 } }
                ] }
            })],
        )?;
        assert!(!quit && resps[0]["ok"] == json!(true));
        let live_ids: Vec<&str> = win.app().session().document().data_sheets.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(live_ids, vec!["t1", "t3"]);
        drop(rt);
    }

    let mut rec_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let rec_id = rec_rt.recover_window_from_dir(recovery_dir, viewport, 5_000)?;
    let rec_ids: Vec<&str> = rec_rt.window(rec_id)?.app().session().document().data_sheets.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(rec_ids, vec!["t1", "t3"]);
    rec_rt.close_all_force()?;
    Ok(())
}

#[test]
fn audit_5_gui_edit_after_64_undo_eviction_persists_through_crash_recovery() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("audit5-64-undo")?;
    let recovery_dir = dir.child("recovery");
    let viewport = ViewportMetrics::new(1100.0, 720.0, 1.0);

    {
        let (mut rt, win_id) = open_recovered_window(&recovery_dir, "audit5-1", viewport)?;
        {
            let win = rt.window_mut(win_id)?;
            win.execute_and_journal("sheet.createData", json!({ "sheet_id": "s64", "title": "FullUndo", "kind": "column", "cols": 2, "rows": 4 }))?;
            for i in 0..64 {
                win.execute_and_journal("table.setCell", json!({ "sheet_id": "s64", "row": (i % 3) + 1, "col": 0, "value": f64::from(i + 1) }))?;
            }
            assert_eq!((win.app().session().undo_depth(), win.app().session().redo_depth(), win.app().session().is_dirty()), (64, 0, true));
        }

        let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, win_id, None));
        h.settle(2);
        let cell_pos = h.app.inspect_meta().find_by_widget_id("grid.cell.0.0.0").ok_or("missing grid.cell.0.0.0")?.clipped_rect.center();
        h.double_click_pos(cell_pos);
        let _ = h.step_events(vec![
            egui::Event::Text(String::from("777.25")),
            egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
        ]);
        let _ = h.step_events(Vec::new());

        let win = h.app.runtime().window(win_id)?;
        assert_eq!(win.app().session().undo_depth(), 64);
        assert_eq!(
            win.app()
                .session()
                .document()
                .data_sheet(&SheetId::new("s64"))
                .and_then(|d| d.cell(CellCoord::new(0, 0, 0)))
                .and_then(|c| c.active_number()),
            Some(777.25)
        );
        drop(h);
    }

    let mut rec_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let rec_id = rec_rt.recover_window_from_dir(recovery_dir, viewport, 5_000)?;
    let rec_ds = rec_rt.window(rec_id)?.app().session().document().data_sheet(&SheetId::new("s64")).ok_or("missing recovered s64")?;
    assert_eq!(rec_ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(777.25));
    rec_rt.close_all_force()?;
    Ok(())
}

#[test]
fn audit_118_mixed_batch_gui_menu_then_create_recovers_exact_sheets() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("audit118-mixed-batch")?;
    let recovery_dir = dir.child("recovery");
    let auth = ControlAuth::from_token("audit118-mixed-batch-control-token")?;
    let viewport = ViewportMetrics::new(900.0, 620.0, 1.0);

    {
        let (mut rt, win_id) = open_recovered_window(&recovery_dir, "audit118-1", viewport)?;
        let win = rt.window_mut(win_id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "t1", "title": "First", "kind": "column", "cols": 1, "rows": 2 }))?;
        let (resps, quit) = send_control_lines(
            win,
            &auth,
            &[json!({
                "id": "b118-1", "method": "command.batch", "token": auth.as_str(),
                "params": { "atomic": false, "commands": [
                    { "command": "ui.invoke_menu", "params": { "command_id": "graph.create", "params": { "sheet_id": "g1", "data_sheet_id": "t1", "kind": "column" } } },
                    { "command": "sheet.createData", "params": { "sheet_id": "t2", "title": "Second", "kind": "column", "cols": 1, "rows": 2 } }
                ] }
            })],
        )?;
        assert!(!quit && resps[0]["ok"] == json!(true));
        assert_eq!(win.app().session().document().data_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["t1", "t2"]);
        assert_eq!(win.app().session().document().graph_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["g1"]);
        drop(rt);
    }

    let mut rec_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let rec_id = rec_rt.recover_window_from_dir(recovery_dir, viewport, 5_000)?;
    let rec_doc = rec_rt.window(rec_id)?.app().session().document();
    assert_eq!(rec_doc.data_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["t1", "t2"]);
    assert_eq!(rec_doc.graph_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["g1"]);
    rec_rt.close_all_force()?;
    Ok(())
}

#[test]
fn audit_118_mixed_batch_save_then_gui_mutation_keeps_dirty_and_recovers() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("audit118-save-dirty")?;
    let recovery_dir = dir.child("recovery");
    let save_path = dir.child("saved-before-gui.curvebook");
    let auth = ControlAuth::from_token("audit118-save-dirty-control-token")?;
    let viewport = ViewportMetrics::new(900.0, 620.0, 1.0);

    {
        let (mut rt, win_id) = open_recovered_window(&recovery_dir, "audit118-save-1", viewport)?;
        let win = rt.window_mut(win_id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "t1", "title": "First", "kind": "column", "cols": 1, "rows": 2 }))?;

        let raw = format!(
            "{}\n",
            json!({
                "id": "b118-save", "method": "command.batch",
                "params": { "atomic": false, "commands": [
                    { "command": "project.save", "params": { "path": save_path.display().to_string() } },
                    { "command": "ui.invoke_menu", "params": { "command_id": "graph.create", "params": { "sheet_id": "g1", "data_sheet_id": "t1", "kind": "column" } } }
                ] }
            })
        );
        let frame_out = win.dispatch_live_control_frame_with_hook(raw.as_bytes(), &auth, true, |_, _| Ok(()))?;
        let resp: Value = serde_json::from_slice(&frame_out.response_bytes)?;
        assert_eq!(resp["ok"], json!(true));

        let saved_doc = curvebook_format::open_project_bytes(&fs::read(&save_path)?)?;
        assert_eq!(saved_doc.data_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["t1"]);
        assert!(saved_doc.graph_sheets.is_empty());
        assert_eq!(win.app().session().document().graph_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["g1"]);
        assert_eq!(win.app().session().file_path(), Some(save_path.as_path()));
        assert!(win.app().session().is_dirty() && win.has_unsaved_changes());
        drop(rt);
    }

    let mut rec_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let rec_id = rec_rt.recover_window_from_dir(recovery_dir, viewport, 5_000)?;
    let rec_doc = rec_rt.window(rec_id)?.app().session().document();
    assert_eq!(rec_doc.data_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["t1"]);
    assert_eq!(rec_doc.graph_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["g1"]);
    rec_rt.close_all_force()?;
    Ok(())
}

#[test]
fn clean_open_save_clears_dirty_and_recovery_blocks_fs_wal_preserving_stale_lease() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Clean `project.open` and `project.save` clear `has_unsaved_changes`.
    let td = TempDirGuard::new("dirty-and-wal-sec")?;
    let archive = td.child("clean.curvebook");
    save_project_file(&archive, &crate::common::build_col_doc("d1", "Table", &[("A", &[1.0])])?)?;
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let wid = rt.open_window(None, ViewportMetrics::default())?;
    rt.window_mut(wid)?.execute_and_journal("project.open", json!({ "path": archive.display().to_string() }))?;
    assert!(!rt.window(wid)?.has_unsaved_changes());
    rt.window_mut(wid)?.execute_and_journal("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 7.0 }))?;
    assert!(rt.window(wid)?.has_unsaved_changes());
    rt.window_mut(wid)?.execute_and_journal("project.save", json!({ "path": archive.display().to_string() }))?;
    assert!(!rt.window(wid)?.has_unsaved_changes());

    // 2. Crafted `project.save` WAL entry is rejected during crash recovery without writing to disk,
    //    and seeding a fresh window isolates into a new dir while preserving `dir_has_unrecovered_crash`.
    let crafted_dir = td.child("crafted");
    fs::create_dir_all(&crafted_dir)?;
    let evil_out = td.child("should_not_exist.curvebook");
    let (mut journal, _) = CrashRecoveryJournal::open_or_recover(DirectoryJournalBackend::open_dir(&crafted_dir)?, "dead-owner", 1_000, 10_000)?;
    let _ = journal.record_command(json!({ "command_id": "project.save", "params": { "path": evil_out.display().to_string() } }))?;
    drop(journal.abandon());

    assert!(open_dir_with_policy_safe_recovery(&crafted_dir, "new-owner", 60_000, 50_000, &ExternalPathPolicy::Unconstrained).is_err());
    assert!(!evil_out.exists());

    let mut seeded = Session::new();
    let _ = seeded.execute("sheet.createData", json!({ "sheet_id": "d1", "kind": "Column" }))?;
    let (final_dir, final_journal) =
        open_fresh_journal_for_seeded_session(td.path(), &crafted_dir, DesktopWindowId(1), "live-win-1", 60_000, 50_000, &seeded)?;
    assert!(final_dir != crafted_dir && !evil_out.exists() && dir_has_unrecovered_crash(&crafted_dir, 50_000));
    let _ = seeded.close_journal_cleanly(final_journal)?;
    Ok(())
}

#[test]
fn menu_commands_roll_back_state_and_bookkeeping_when_journal_write_fails() -> Result<(), Box<dyn std::error::Error>> {
    let td = TempDirGuard::new("r17-11-menu")?;
    let archive = td.child("recent-check.curvebook");
    save_project_file(&archive, &crate::common::build_col_doc("d-open", "Opened", &[("A", &[1.0])])?)?;

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let wid = rt.open_window(None, ViewportMetrics::default())?;
    let (backend, handle) = crate::common::ToggleableFailingJournalBackend::new(false);
    let (journal, _) = CrashRecoveryJournal::open_or_recover(backend, "r17-11-menu", 60_000, 1_000)?;
    {
        let win = rt.window_mut(wid)?;
        win.attach_recovery_journal(journal);
        win.checkpoint_recovery_journal()?;
    }

    // Fail journal writes: wire `execute_and_journal`, typed `execute_typed_and_journal`, and
    // `project.open` must all roll back document, undo stack, `mutation_seq`, `dirty_commands`,
    // and `recent_items`.
    handle.set_fail_writes(true);
    {
        let win = rt.window_mut(wid)?;
        let seq_before = win.app().mutation_seq();
        assert!(
            win.execute_and_journal("sheet.createData", json!({ "sheet_id": "d-wire", "kind": "column", "cols": 1, "rows": 2 })).is_err(),
            "wire menu command must fail when journal write fails"
        );
        assert!(win.app().document().data_sheets.is_empty());
        assert_eq!(win.app().session().undo_depth(), 0);
        assert_eq!(win.app().mutation_seq(), seq_before);
        assert!(win.dirty_commands().is_empty());
        assert!(!win.has_unsaved_changes());

        assert!(
            win.execute_typed_and_journal(curvebook_engine::EngineCommand::SheetCreateData(curvebook_engine::cmd::sheet::CreateDataParams {
                sheet_id: Some(String::from("d-typed")),
                title: Some(String::from("Typed")),
                kind: Some(String::from("column")),
                cols: Some(1),
                rows: Some(2),
                auto_graph: Some(false),
                ..Default::default()
            }))
            .is_err(),
            "typed menu command must fail when journal write fails"
        );
        assert!(win.app().document().data_sheets.is_empty());
        assert_eq!(win.app().session().undo_depth(), 0);
        assert_eq!(win.app().mutation_seq(), seq_before);
        assert!(win.dirty_commands().is_empty());

        assert!(
            win.execute_and_journal("project.open", json!({ "path": archive.display().to_string() })).is_err(),
            "project.open must roll back when journal checkpoint fails"
        );
        assert!(win.app().document().data_sheets.is_empty());
        assert!(win.app().recent_items().files.is_empty(), "recent_items must not advance when journal write fails");
        assert_eq!(win.app().mutation_seq(), seq_before);
    }

    // Recover journal writes: both wire and typed paths succeed and persist to the journal.
    handle.set_fail_writes(false);
    {
        let win = rt.window_mut(wid)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "d-wire", "kind": "column", "cols": 1, "rows": 2 }))?;
        win.execute_typed_and_journal(curvebook_engine::EngineCommand::TableSetCell(curvebook_engine::cmd::table::SetCellParams {
            sheet_id: String::from("d-wire"),
            coord: curvebook_engine::cmd::table::CoordInput { coord: None, row: Some(0), col: Some(0), subcol: None },
            cell: curvebook_engine::cmd::table::CellPayloadFields {
                value: json!(42.5),
                decimal_separator: None,
                parse_asterisk_exclusion: None,
                excluded: None,
            },
        }))?;
        assert_eq!(win.app().session().undo_depth(), 2);
        assert_eq!(win.dirty_commands(), &["sheet.createData", "table.setCell"]);
    }

    let (recovered, _, _) = Session::open_with_recovery(handle.snapshot_backend()?, "r17-11-menu-rec", 60_000, 200_000)?;
    let ds = recovered.document().data_sheet(&SheetId::new("d-wire")).ok_or("missing recovered d-wire")?;
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(42.5));
    Ok(())
}

#[test]
fn control_requests_roll_back_ui_and_journal_when_journal_write_fails() -> Result<(), Box<dyn std::error::Error>> {
    let auth = ControlAuth::from_token("test-r17-11-control-rollback-token")?;
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let wid = rt.open_window(None, ViewportMetrics::default())?;
    let (backend, handle) = crate::common::ToggleableFailingJournalBackend::new(false);
    let (journal, _) = CrashRecoveryJournal::open_or_recover(backend, "r17-11-ctrl", 60_000, 1_000)?;
    {
        let win = rt.window_mut(wid)?;
        win.attach_recovery_journal(journal);
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "d-ctrl", "kind": "column", "cols": 1, "rows": 3 }))?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "d-ctrl", "row": 0, "col": 0, "value": 10.0 }))?;
        win.checkpoint_recovery_journal()?;
    }

    let baseline_wal_len = handle.snapshot_backend()?.read_journal_bytes()?.len();
    handle.set_fail_writes(true);
    {
        let win = rt.window_mut(wid)?;
        let seq_before = win.app().mutation_seq();
        let undo_before = win.app().session().undo_depth();
        let dirty_before = win.dirty_commands().to_vec();

        let reqs = [
            json!({ "id": "c1", "method": "command.run", "token": auth.as_str(), "command": "table.setCell", "params": { "sheet_id": "d-ctrl", "row": 0, "col": 0, "value": 99.0 } }),
            json!({ "id": "c2", "method": "engine.execute", "token": auth.as_str(), "params": { "command_id": "table.setCell", "params": { "sheet_id": "d-ctrl", "row": 1, "col": 0, "value": 88.0 } } }),
            json!({ "id": "c3", "method": "command.batch", "token": auth.as_str(), "params": { "atomic": true, "commands": [
                { "command": "table.setCell", "params": { "sheet_id": "d-ctrl", "row": 0, "col": 0, "value": 77.0 } },
                { "command": "table.setCell", "params": { "sheet_id": "d-ctrl", "row": 1, "col": 0, "value": 66.0 } }
            ] } }),
        ];
        let (lines, quit) = send_control_lines(win, &auth, &reqs)?;
        assert!(!quit && lines.len() == 3);
        assert_eq!(lines.iter().map(|v| v["ok"].as_bool()).collect::<Vec<_>>(), vec![Some(false), Some(false), Some(false)]);

        // Also test live control frame dispatch rollback.
        let frame_req = format!(
            "{}\n",
            json!({ "id": "c4", "method": "command.run", "token": auth.as_str(), "command": "table.setCell", "params": { "sheet_id": "d-ctrl", "row": 2, "col": 0, "value": 55.0 } })
        );
        let frame_out = win.dispatch_live_control_frame_with_hook(frame_req.as_bytes(), &auth, true, |_, _| Ok(()))?;
        let frame_resp: Value = serde_json::from_slice(&frame_out.response_bytes)?;
        assert_eq!(frame_resp["ok"], json!(false));

        let ds = win.app().document().data_sheet(&SheetId::new("d-ctrl")).ok_or("missing d-ctrl")?;
        assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(10.0));
        assert_eq!(ds.cell(CellCoord::new(1, 0, 0)).and_then(|c| c.active_number()), None);
        assert_eq!(ds.cell(CellCoord::new(2, 0, 0)).and_then(|c| c.active_number()), None);
        assert_eq!(win.app().mutation_seq(), seq_before);
        assert_eq!(win.app().session().undo_depth(), undo_before);
        assert_eq!(win.dirty_commands(), dirty_before.as_slice());
        assert_eq!(handle.snapshot_backend()?.read_journal_bytes()?.len(), baseline_wal_len);
    }

    // Recover journal writes: multi-step batch succeeds and is recoverable.
    handle.set_fail_writes(false);
    {
        let win = rt.window_mut(wid)?;
        let reqs = [json!({ "id": "c5", "method": "command.batch", "token": auth.as_str(), "params": { "atomic": true, "commands": [
            { "command": "table.setCell", "params": { "sheet_id": "d-ctrl", "row": 0, "col": 0, "value": 12.5 } },
            { "command": "table.setCell", "params": { "sheet_id": "d-ctrl", "row": 1, "col": 0, "value": 34.5 } }
        ] } })];
        let (lines, quit) = send_control_lines(win, &auth, &reqs)?;
        assert!(!quit && lines.len() == 1 && lines[0]["ok"] == json!(true));
    }

    let (recovered, _, _) = Session::open_with_recovery(handle.snapshot_backend()?, "r17-11-ctrl-rec", 60_000, 200_000)?;
    let ds = recovered.document().data_sheet(&SheetId::new("d-ctrl")).ok_or("missing recovered d-ctrl")?;
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(12.5));
    assert_eq!(ds.cell(CellCoord::new(1, 0, 0)).and_then(|c| c.active_number()), Some(34.5));
    Ok(())
}

#[test]
fn desktop_post_publication_clear_journal_failure_preserves_edit_and_matches_recovery() -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct ClearFailDirBackend {
        inner: DirectoryJournalBackend,
        fail_clear: Arc<AtomicBool>,
        fail_snapshot: Arc<AtomicBool>,
    }
    impl JournalBackend for ClearFailDirBackend {
        fn acquire_lease(
            &mut self,
            lease: &curvebook_format::JournalLockLease,
            now_epoch_ms: u64,
        ) -> Result<Option<curvebook_format::JournalLockLease>, curvebook_format::FormatError> {
            self.inner.acquire_lease(lease, now_epoch_ms)
        }
        fn renew_lease(&mut self, lease: &curvebook_format::JournalLockLease, now_epoch_ms: u64) -> Result<(), curvebook_format::FormatError> {
            self.inner.renew_lease(lease, now_epoch_ms)
        }
        fn release_lease(&mut self, owner_id: &str) -> Result<(), curvebook_format::FormatError> {
            self.inner.release_lease(owner_id)
        }
        fn read_lease(&self) -> Result<Option<curvebook_format::JournalLockLease>, curvebook_format::FormatError> {
            self.inner.read_lease()
        }
        fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), curvebook_format::FormatError> {
            if self.fail_snapshot.load(Ordering::Acquire) {
                return Err(curvebook_format::FormatError::Io(String::from("injected pre-pub snapshot failure")));
            }
            self.inner.write_snapshot_atomic(bytes)
        }
        fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), curvebook_format::FormatError> {
            if self.fail_snapshot.load(Ordering::Acquire) {
                return Err(curvebook_format::FormatError::Io(String::from("injected pre-pub snapshot failure")));
            }
            self.inner.write_snapshot_with_seq(bytes, covered_seq)
        }
        fn write_snapshot_with_seq_outcome(
            &mut self,
            bytes: &[u8],
            covered_seq: u64,
        ) -> Result<curvebook_format::SnapshotPublishOutcome, curvebook_format::FormatError> {
            if self.fail_snapshot.load(Ordering::Acquire) {
                return Err(curvebook_format::FormatError::Io(String::from("injected pre-pub snapshot failure")));
            }
            self.inner.write_snapshot_with_seq_outcome(bytes, covered_seq)
        }
        fn read_snapshot(&self) -> Result<Option<Vec<u8>>, curvebook_format::FormatError> {
            self.inner.read_snapshot()
        }
        fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, curvebook_format::FormatError> {
            self.inner.read_snapshot_covered_seq()
        }
        fn read_snapshot_covered_seq_for(&self, snapshot_bytes: &[u8]) -> Result<Option<u64>, curvebook_format::FormatError> {
            self.inner.read_snapshot_covered_seq_for(snapshot_bytes)
        }
        fn clear_snapshot_covered_seq(&mut self) -> Result<(), curvebook_format::FormatError> {
            self.inner.clear_snapshot_covered_seq()
        }
        fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), curvebook_format::FormatError> {
            self.inner.append_journal_line(ndjson_line)
        }
        fn read_journal_bytes(&self) -> Result<Vec<u8>, curvebook_format::FormatError> {
            self.inner.read_journal_bytes()
        }
        fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), curvebook_format::FormatError> {
            self.inner.replace_journal_bytes_atomic(bytes)
        }
        fn clear_journal(&mut self) -> Result<(), curvebook_format::FormatError> {
            if self.fail_clear.load(Ordering::Acquire) {
                return Err(curvebook_format::FormatError::Io(String::from("injected post-pub clear_journal failure")));
            }
            self.inner.clear_journal()
        }
    }

    let dir = TempDirGuard::new("cb001-desktop-post-pub")?;
    let recovery_dir = dir.child("recovery");
    let viewport = ViewportMetrics::new(1024.0, 640.0, 1.0);
    let fail_clear = Arc::new(AtomicBool::new(false));
    let fail_snapshot = Arc::new(AtomicBool::new(false));

    let backend = ClearFailDirBackend {
        inner: DirectoryJournalBackend::open_dir(&recovery_dir)?,
        fail_clear: Arc::clone(&fail_clear),
        fail_snapshot: Arc::clone(&fail_snapshot),
    };
    let (journal, _) = CrashRecoveryJournal::open_or_recover(backend, "cb001-owner-1", 1_000, 1_000)?;
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let wid = rt.open_window(None, viewport)?;
    {
        let win = rt.window_mut(wid)?;
        win.attach_recovery_journal(journal);
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "s1", "kind": "column", "cols": 1, "rows": 2 }))?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "s1", "row": 0, "col": 0, "value": 10.0 }))?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "s1", "row": 0, "col": 0, "value": 20.0 }))?;
        // Compact the WAL into a snapshot so the subsequent `edit.undo` crosses a checkpoint
        // boundary and must publish a new snapshot (rather than WAL-replaying the undo).
        win.checkpoint_recovery_journal()?;
    }

    // 1. Pre-publication failure must roll back in-memory state (recovery won't recognize it).
    fail_snapshot.store(true, Ordering::Release);
    {
        let win = rt.window_mut(wid)?;
        assert!(win.execute_and_journal("edit.undo", json!({})).is_err());
        let ds = win.app().document().data_sheet(&SheetId::new("s1")).ok_or("missing s1")?;
        assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(20.0));
    }
    fail_snapshot.store(false, Ordering::Release);

    // 2. Post-publication clear_journal failure must preserve the matching edit (`edit.undo` -> 10.0)
    //    and a UI-intent checkpoint (`99.0`) on the desktop window AND match recovery on reopen.
    fail_clear.store(true, Ordering::Release);
    {
        let win = rt.window_mut(wid)?;
        win.execute_and_journal("edit.undo", json!({}))?;
        let ds_after_undo = win.app().document().data_sheet(&SheetId::new("s1")).ok_or("missing s1")?;
        assert_eq!(ds_after_undo.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(10.0));
    }
    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
    h.settle(2);
    let cell_pos = h.app.inspect_meta().find_by_widget_id("grid.cell.1.0.0").ok_or("missing grid.cell.1.0.0")?.clipped_rect.center();
    h.double_click_pos(cell_pos);
    let _ = h.step_events(vec![
        egui::Event::Text(String::from("99.0")),
        egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
    ]);
    let _ = h.step_events(Vec::new());
    {
        let win = h.app.runtime().window(wid)?;
        let ds = win.app().document().data_sheet(&SheetId::new("s1")).ok_or("missing s1")?;
        assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(10.0));
        assert_eq!(ds.cell(CellCoord::new(1, 0, 0)).and_then(|c| c.active_number()), Some(99.0));
        assert!(win.has_unsaved_changes());
        assert!(win.recovery_warnings().iter().any(|w| w.kind == "checkpoint_journal_cleanup_pending"));
    }
    // Simulate unexpected exit (drop without clean close), then reopen the recovery dir.
    drop(h);

    let mut rec_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let rec_wid = rec_rt.recover_window_from_dir(recovery_dir, viewport, 10_000)?;
    let rec_ds = rec_rt.window(rec_wid)?.app().document().data_sheet(&SheetId::new("s1")).ok_or("missing recovered s1")?;
    assert_eq!(rec_ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(10.0));
    assert_eq!(rec_ds.cell(CellCoord::new(1, 0, 0)).and_then(|c| c.active_number()), Some(99.0));
    rec_rt.close_all_force()?;
    Ok(())
}

#[test]
fn second_launch_falls_back_to_isolated_journal_when_primary_lease_held() -> Result<(), Box<dyn std::error::Error>> {
    let bin = env!("CARGO_BIN_EXE_curvebook");
    let dir = TempDirGuard::new("cb182-second-launch")?;
    let data_dir = dir.child("curvebook-data");
    let recovery_dir = data_dir.join("recovery");
    let proj_path = dir.child("second-launch.curvebook");
    save_project_file(&proj_path, &crate::common::build_col_doc("s-init", "Initial", &[("A", &[1.0, 2.0])])?)?;

    // Primary instance holds the primary recovery lease with an uncheckpointed edit.
    let (mut primary_session, mut primary_journal, _) =
        Session::open_dir_with_recovery(&recovery_dir, "primary-live-owner", 300_000, now_epoch_ms())?;
    primary_session.execute_and_record(
        &mut primary_journal,
        "sheet.createData",
        json!({ "sheet_id": "primary-unsaved", "title": "Primary Only", "kind": "column", "cols": 1, "rows": 2 }),
    )?;

    // Second launch WITHOUT `--new-instance` and WITHOUT a file succeeds via isolated fallback.
    let no_file_out = Command::new(bin).env("HOME", dir.path()).args(["--headless-once", "--portable-dir"]).arg(dir.path()).output()?;
    assert!(
        no_file_out.status.success(),
        "second launch without file must fall back to isolated journal, stderr: {}",
        String::from_utf8_lossy(&no_file_out.stderr)
    );

    // Second launch WITHOUT `--new-instance` and WITH a `.curvebook` file succeeds via isolated fallback.
    let with_file_out =
        Command::new(bin).env("HOME", dir.path()).args(["--headless-once", "--portable-dir"]).arg(dir.path()).arg(&proj_path).output()?;
    assert!(
        with_file_out.status.success(),
        "second launch with file must fall back to isolated journal, stderr: {}",
        String::from_utf8_lossy(&with_file_out.stderr)
    );

    // Primary lease and WAL must remain untouched by both second launches.
    let lease_after = DirectoryJournalBackend::open_dir(&recovery_dir)?.read_lease()?;
    assert_eq!(lease_after.map(|l| l.owner_id), Some(String::from("primary-live-owner")));
    assert!(!DirectoryJournalBackend::open_dir(&recovery_dir)?.read_journal_bytes()?.is_empty());

    let _ = primary_session.close_journal_cleanly(primary_journal)?;
    Ok(())
}

#[test]
fn isolated_journals_recover_without_cross_replay_and_preserve_live_sessions() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb182-no-cross-replay")?;
    let recovery_root = dir.child("recovery-root");
    let viewport = ViewportMetrics::new(960.0, 640.0, 1.0);

    // Instance A claims primary journal; Instance B (default `new_instance: false`) falls back to isolated dir.
    let mut rt_a = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let w_a = rt_a.open_window(None, viewport)?;
    assert_eq!(rt_a.window(w_a)?.recovery_dir(), Some(recovery_root.as_path()));
    rt_a.window_mut(w_a)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "a-only", "title": "Instance A" }))?;

    let mut rt_b = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let w_b = rt_b.open_window(None, viewport)?;
    let dir_b = rt_b.window(w_b)?.recovery_dir().ok_or("missing isolated dir for instance B")?.to_path_buf();
    assert_ne!(dir_b, recovery_root);
    assert!(rt_b.window(w_b)?.app().document().data_sheet(&SheetId::new("a-only")).is_none(), "instance B must never cross-replay A");
    rt_b.window_mut(w_b)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "b-only", "title": "Instance B" }))?;

    // Instance B crashes while Instance A stays alive; a third instance recovers ONLY B's crashed journal.
    drop(rt_b);
    let future_for_b = now_epoch_ms().saturating_add(400_000);
    // Keep A's lease alive at `future_for_b` by renewing A's lockfile directly.
    let mut refreshed_a = DirectoryJournalBackend::open_dir(&recovery_root)?.read_lease()?.ok_or("missing lease A")?;
    refreshed_a.acquired_epoch_ms = future_for_b;
    fs::write(recovery_root.join(LOCKFILE_NAME), serde_json::to_vec(&refreshed_a)?)?;

    let mut rt_c = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let recovered_b = rt_c.recover_stale_journals(viewport, future_for_b)?;
    assert_eq!(recovered_b.len(), 1);
    let rec_b_doc = rt_c.window(recovered_b[0])?.app().document();
    assert!(rec_b_doc.data_sheet(&SheetId::new("b-only")).is_some());
    assert!(rec_b_doc.data_sheet(&SheetId::new("a-only")).is_none());
    rt_c.close_all_force()?;

    // Now Instance A also crashes; a fresh relaunch recovers A cleanly without duplicating B.
    drop(rt_a);
    let mut rt_d = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let recovered_a = rt_d.recover_stale_journals(viewport, future_for_b.saturating_add(400_000))?;
    assert_eq!(recovered_a.len(), 1);
    let rec_a_doc = rt_d.window(recovered_a[0])?.app().document();
    assert!(rec_a_doc.data_sheet(&SheetId::new("a-only")).is_some());
    assert!(rec_a_doc.data_sheet(&SheetId::new("b-only")).is_none());
    rt_d.close_all_force()?;
    Ok(())
}

#[test]
fn concurrent_open_shows_notice_and_fingerprint_blocks_silent_clobber() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb182-concurrent-notice")?;
    let recovery_root = dir.child("recovery-root");
    let shared_path = dir.child("shared.curvebook");
    let viewport = ViewportMetrics::new(1100.0, 720.0, 1.0);
    save_project_file(&shared_path, &crate::common::build_col_doc("s-shared", "Shared", &[("A", &[10.0, 20.0])])?)?;

    // Instance A opens `shared.curvebook` on the primary recovery journal.
    let mut rt_a = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let w_a = rt_a.open_window(Some(shared_path.clone()), viewport)?;
    assert!(rt_a.window(w_a)?.concurrent_open_notice().is_none());

    // Instance B opens the SAME `shared.curvebook` without `--new-instance`: falls back to an
    // isolated journal and surfaces a clear concurrent-instance notice in both host & GUI banner.
    let mut rt_b = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let w_b = rt_b.open_window(Some(shared_path.clone()), viewport)?;
    let notice = rt_b.window(w_b)?.concurrent_open_notice().ok_or("expected concurrent-instance notice on second open")?.to_owned();
    assert!(notice.contains("shared.curvebook"), "notice should name file: {notice}");
    assert!(notice.contains("already open in another CurveBook instance"), "notice should explain concurrent open: {notice}");

    // Render one GUI frame on Instance B and verify the amber warning banner is surfaced.
    let mut h_b = NativeHarness::new(CurveBookNativeApp::new(rt_b, w_b, None));
    h_b.settle(2);
    let banner = h_b.app.status_banner().ok_or("expected GUI status banner for concurrent open")?;
    assert!(banner.contains("shared.curvebook"), "GUI status banner should display concurrent notice: {banner}");

    // Instance A edits and saves `shared.curvebook`.
    rt_a.window_mut(w_a)?.execute_and_journal("table.setCell", json!({ "sheet_id": "s-shared", "row": 0, "col": 0, "value": 111.0 }))?;
    rt_a.window_mut(w_a)?.execute_and_journal("project.save", json!({ "path": shared_path.to_string_lossy() }))?;

    // Instance B edits and attempts `project.save`: R30.1 write fingerprint blocks silent clobber
    // and opens the WriteConflict modal instead of overwriting Instance A's saved value.
    h_b.app
        .runtime_mut()
        .window_mut(w_b)?
        .execute_and_journal("table.setCell", json!({ "sheet_id": "s-shared", "row": 0, "col": 0, "value": 222.0 }))?;
    let save_outcome =
        h_b.app.runtime_mut().dispatch_native_file_command(w_b, "project.save")?.ok_or("expected write-conflict outcome from project.save")?;
    assert_eq!(save_outcome.action, "native_file_dialog.write_conflict:external_modification");
    assert!(
        h_b.app.runtime().window(w_b)?.app().egui_views.app_modals.write_conflict_prompt.is_some(),
        "R30.1 write-conflict modal must open when another instance saved first"
    );
    let on_disk = curvebook_format::open_project_file(&shared_path)?;
    assert_eq!(
        on_disk.data_sheet(&SheetId::new("s-shared")).and_then(|s| s.cell(CellCoord::new(0, 0, 0))).and_then(|c| c.active_number()),
        Some(111.0),
        "Instance A's saved value must not be silently clobbered"
    );

    h_b.app.runtime_mut().close_all_force()?;
    rt_a.close_all_force()?;
    Ok(())
}

#[test]
fn damaged_recovery_snapshot_preserves_other_window_in_both_scan_orders() -> Result<(), Box<dyn std::error::Error>> {
    // CB-257: a damaged snapshot in one expired lease must not abort startup or hide a healthy
    // checkpoint (with an empty journal) in another expired lease, in either scan order.
    let viewport = ViewportMetrics::new(1100.0, 720.0, 1.0);
    for (damaged_name, healthy_name) in [("instance-a-damaged", "instance-b-healthy"), ("instance-z-damaged", "instance-a-healthy")] {
        let dir = TempDirGuard::new(&format!("cb257-{damaged_name}"))?;
        let recovery_root = dir.child("recovery-root");
        let damaged_dir = recovery_root.join(damaged_name);
        let healthy_dir = recovery_root.join(healthy_name);
        fs::create_dir_all(&damaged_dir)?;
        fs::create_dir_all(&healthy_dir)?;

        let old_ms = now_epoch_ms().saturating_sub(600_000);
        // Seed healthy snapshot with an empty WAL journal and an expired lease.
        let healthy_doc = crate::common::build_col_doc("s-healthy", "Healthy Recovered", &[("A", &[42.0, 84.0])])?;
        let healthy_session = Session::from_document(healthy_doc);
        let (mut healthy_journal, _) = Session::open_dir_journal_lease_only(&healthy_dir, "old-healthy-owner", 30_000, old_ms)?;
        healthy_session.checkpoint_journal(&mut healthy_journal)?;
        drop(healthy_journal);

        // Seed damaged snapshot with an expired lease.
        let (damaged_journal, _) = Session::open_dir_journal_lease_only(&damaged_dir, "old-damaged-owner", 30_000, old_ms)?;
        fs::write(damaged_dir.join("snapshot.curvebook"), b"not a valid zip archive")?;
        drop(damaged_journal);

        // Startup recovery scan must succeed, recover the healthy window, preserve the damaged dir,
        // and surface the recovery failure in `failures`.
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
        let (recovered_ids, failures) = rt.recover_stale_journals_with_failures(viewport, now_epoch_ms());
        assert_eq!(recovered_ids.len(), 1, "healthy snapshot must be recovered for order ({damaged_name}, {healthy_name})");
        assert_eq!(failures.len(), 1, "damaged snapshot failure must be surfaced for order ({damaged_name}, {healthy_name})");
        assert!(damaged_dir.join("snapshot.curvebook").is_file(), "failing recovery directory must be preserved");
        let rec_doc = rt.window(recovered_ids[0])?.app().document();
        assert!(rec_doc.data_sheet(&SheetId::new("s-healthy")).is_some(), "recovered window must contain healthy data sheet");
        rt.close_all_force()?;
    }
    Ok(())
}

#[test]
fn write_conflict_modal_renders_via_shell_arbiter_and_resumes_close_after_overwrite() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook::desktop_host::{CloseDisposition, DesktopHostEvent};
    use curvebook_ui_egui::egui_shell::inspect_bridge::{HybridCoexistenceArbiter, HybridModalSurface};

    let dir = TempDirGuard::new("write-conflict-arbiter-close")?;
    let recovery_root = dir.child("recovery-root");
    let shared_path = dir.child("conflict.curvebook");
    let viewport = ViewportMetrics::new(1100.0, 720.0, 1.0);
    save_project_file(&shared_path, &crate::common::build_col_doc("s-conf", "Conflict", &[("A", &[10.0, 20.0])])?)?;

    // Session A and Session B both open `conflict.curvebook`.
    let mut rt_a = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let w_a = rt_a.open_window(Some(shared_path.clone()), viewport)?;
    let mut rt_b = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let w_b = rt_b.open_window(Some(shared_path.clone()), viewport)?;
    let mut h_b = NativeHarness::new(CurveBookNativeApp::new(rt_b, w_b, None));
    h_b.settle(2);

    // Session A saves an external edit; Session B edits locally.
    rt_a.window_mut(w_a)?.execute_and_journal("table.setCell", json!({ "sheet_id": "s-conf", "row": 0, "col": 0, "value": 111.0 }))?;
    rt_a.window_mut(w_a)?.execute_and_journal("project.save", json!({ "path": shared_path.to_string_lossy() }))?;
    h_b.app
        .runtime_mut()
        .window_mut(w_b)?
        .execute_and_journal("table.setCell", json!({ "sheet_id": "s-conf", "row": 0, "col": 0, "value": 222.0 }))?;

    // CB-244: Trigger File -> Save on Session B without any close prompt open.
    // The shell modal arbiter MUST classify the active modal as EguiAppModal and render the dialog controls.
    let save_outcome = h_b.app.runtime_mut().dispatch_native_file_command(w_b, "project.save")?.ok_or("expected write conflict")?;
    assert_eq!(save_outcome.action, "native_file_dialog.write_conflict:external_modification");
    {
        let app_b = h_b.app.runtime().window(w_b)?.app();
        let decision = HybridCoexistenceArbiter::evaluate(app_b, false);
        assert_eq!(decision.modal_surface, HybridModalSurface::EguiAppModal);
        assert!(decision.modal_backdrop_active);
    }
    h_b.settle(3);
    assert!(h_b.app.inspect_meta().find_by_widget_id("dialog.write_conflict").is_some(), "Write Conflict modal must render via shell arbiter");
    assert!(
        h_b.app.inspect_meta().find_by_widget_id("dialog.button.overwrite").is_some(),
        "Write Conflict Overwrite button must render via shell arbiter"
    );
    assert!(
        h_b.app.inspect_meta().find_by_widget_id("dialog.button.save_as").is_some(),
        "Write Conflict Save As button must render via shell arbiter"
    );
    assert!(h_b.app.inspect_meta().find_by_widget_id("dialog.button.cancel").is_some(), "Write Conflict Cancel button must render via shell arbiter");

    // Dismiss the conflict via Cancel; document stays dirty and open.
    h_b.click_widget("dialog.button.cancel")?;
    h_b.settle(2);
    assert!(h_b.app.runtime().window(w_b)?.has_unsaved_changes());
    assert!(h_b.app.runtime().window(w_b)?.app().egui_views.app_modals.write_conflict_prompt.is_none());

    // CB-245: Request close -> Unsaved Changes prompt opens -> click Save -> hits Write Conflict ->
    // click Overwrite -> file saves AND window closes automatically.
    let close_outcome = h_b.app.runtime_mut().dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w_b, force: false })?;
    assert!(matches!(close_outcome.close_disposition, Some(CloseDisposition::PromptUnsaved { .. })));
    h_b.app.runtime_mut().window_mut(w_b)?.app_mut().egui_views.app_modals.unsaved_changes_open = true;
    h_b.settle(2);
    h_b.click_widget("dialog.button.save")?;
    h_b.settle(3);
    assert!(
        h_b.app.inspect_meta().find_by_widget_id("dialog.button.overwrite").is_some(),
        "Save from Unsaved Close prompt must open visible Write Conflict dialog"
    );
    h_b.click_widget("dialog.button.overwrite")?;
    h_b.settle(3);

    assert!(h_b.app.runtime().window(w_b).is_err(), "resolving Write Conflict with Overwrite after Save & Close must close the window");
    let saved_doc = curvebook_format::open_project_file(&shared_path)?;
    assert_eq!(
        saved_doc.data_sheet(&SheetId::new("s-conf")).and_then(|s| s.cell(CellCoord::new(0, 0, 0))).and_then(|c| c.active_number()),
        Some(222.0)
    );

    rt_a.close_all_force()?;
    Ok(())
}

#[test]
fn recovered_checkpoint_without_file_path_prompts_unsaved_on_close() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb249-recovered-checkpoint-dirty")?;
    let recovery_root = dir.child("recovery-root");
    let viewport = ViewportMetrics::new(1000.0, 640.0, 1.0);

    // 1. Create an unsaved table via a checkpoint-backed edit (empty WAL journal after checkpoint).
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let wid = rt.open_window(None, viewport)?;
    rt.window_mut(wid)?.execute_and_journal("table.importCsv", json!({ "sheet_id": "imp-1", "title": "Imported", "csv": "A,B\n10,20\n30,40\n" }))?;
    assert!(rt.window(wid)?.has_unsaved_changes());
    assert!(rt.window(wid)?.app().session().file_path().is_none());
    let rec_dir = rt.window(wid)?.recovery_dir().ok_or("missing recovery dir")?.to_path_buf();
    assert!(
        DirectoryJournalBackend::open_dir(&rec_dir)?.read_journal_bytes()?.is_empty(),
        "importCsv must checkpoint snapshot and leave WAL journal empty"
    );

    // 2. Simulate crash (drop without closing) and recover after lease expiry.
    drop(rt);
    let future_ms = now_epoch_ms().saturating_add(400_000);
    let config = DesktopHostConfig { recovery_root: Some(recovery_root), ..DesktopHostConfig::default() };
    let mut rt_rec = DesktopHostRuntime::new(config.clone());
    let rec_ids = rt_rec.recover_stale_journals(viewport, future_ms)?;
    assert_eq!(rec_ids.len(), 1);
    let rec_wid = rec_ids[0];
    assert!(rt_rec.window(rec_wid)?.app().document().data_sheet(&SheetId::new("imp-1")).is_some());
    assert!(rt_rec.window(rec_wid)?.app().session().file_path().is_none());
    assert!(rt_rec.window(rec_wid)?.has_unsaved_changes(), "nonempty recovered checkpoint without a saved file path must report unsaved changes");

    // 3. Closing the recovered window must prompt to save instead of silently discarding data.
    let close_out = rt_rec.dispatch(curvebook::desktop_host::DesktopHostEvent::WindowCloseRequested { window_id: rec_wid, force: false })?;
    assert!(matches!(close_out.close_disposition, Some(curvebook::desktop_host::CloseDisposition::PromptUnsaved { .. })));

    // Graphics startup cleanup can close clean windows, but the unsaved checkpoint must be recoverable on the next launch.
    let clean_wid = rt_rec.open_window_with_session(Session::new(), viewport, false)?;
    rt_rec.close_clean_windows_force()?;
    assert!(rt_rec.window(clean_wid).is_err());
    assert!(rt_rec.window(rec_wid).is_ok());
    drop(rt_rec);

    let mut next = DesktopHostRuntime::new(config);
    let next_ids = next.recover_stale_journals(viewport, future_ms.saturating_add(400_000))?;
    let [next_id] = next_ids.as_slice() else { return Err("expected one recoverable checkpoint after cleanup".into()) };
    assert!(next.window(*next_id)?.app().document().data_sheet(&SheetId::new("imp-1")).is_some());
    next.close_all_force()?;
    Ok(())
}

#[test]
fn open_window_isolates_when_primary_recovery_snapshot_is_unreadable() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("open-window-unreadable-recovery")?;
    let recovery_root = dir.child("recovery-root");
    fs::create_dir_all(&recovery_root)?;
    let sentinel = b"unreadable-newer-schema-snapshot";
    fs::write(recovery_root.join("snapshot.curvebook"), sentinel)?;

    let viewport = ViewportMetrics::new(1000.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let wid = rt.open_window(None, viewport)?;
    let win = rt.window(wid)?;
    assert_ne!(win.recovery_dir(), Some(recovery_root.as_path()), "open_window must isolate when primary snapshot is unreadable");
    assert_eq!(fs::read(recovery_root.join("snapshot.curvebook"))?, sentinel, "unreadable primary snapshot must be preserved untouched");
    assert!(!win.app().import_warnings.warnings.is_empty(), "window must record a startup recovery warning");

    rt.close_all_force()?;
    Ok(())
}

#[test]
fn desktop_ui_incremental_wal_skips_checkpoints_recovers_rolls_back_and_compacts_on_limit() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_format::recovery::JournalLimits;
    use curvebook_format::{FormatError, JournalLockLease, MemoryJournalBackend};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    #[derive(Clone)]
    struct SharedCounts {
        snapshots: Arc<AtomicUsize>,
        appends: Arc<AtomicUsize>,
        renews: Arc<AtomicUsize>,
        fail_append: Arc<AtomicBool>,
        inner: Arc<curvebook_platform::sync::Mutex<MemoryJournalBackend>>,
    }

    struct CountingMemBackend(SharedCounts);

    impl JournalBackend for CountingMemBackend {
        fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError> {
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.acquire_lease(lease, now_epoch_ms)
        }
        fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError> {
            self.0.renews.fetch_add(1, Ordering::AcqRel);
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.renew_lease(lease, now_epoch_ms)
        }
        fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError> {
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.release_lease(owner_id)
        }
        fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.read_lease()
        }
        fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
            self.0.snapshots.fetch_add(1, Ordering::AcqRel);
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.write_snapshot_atomic(bytes)
        }
        fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), FormatError> {
            self.0.snapshots.fetch_add(1, Ordering::AcqRel);
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.write_snapshot_with_seq(bytes, covered_seq)
        }
        fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.read_snapshot()
        }
        fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.read_snapshot_covered_seq()
        }
        fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.clear_snapshot_covered_seq()
        }
        fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), FormatError> {
            if self.0.fail_append.load(Ordering::Acquire) {
                return Err(FormatError::Io(String::from("injected desktop incremental WAL failure")));
            }
            self.0.appends.fetch_add(1, Ordering::AcqRel);
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.append_journal_line(ndjson_line)
        }
        fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.read_journal_bytes()
        }
        fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.replace_journal_bytes_atomic(bytes)
        }
        fn clear_journal(&mut self) -> Result<(), FormatError> {
            self.0.inner.lock().map_err(|e| FormatError::Io(e.to_string()))?.clear_journal()
        }
    }

    let counts = SharedCounts {
        snapshots: Arc::new(AtomicUsize::new(0)),
        appends: Arc::new(AtomicUsize::new(0)),
        renews: Arc::new(AtomicUsize::new(0)),
        fail_append: Arc::new(AtomicBool::new(false)),
        inner: Arc::new(curvebook_platform::sync::Mutex::new(MemoryJournalBackend::new())),
    };
    let limits = JournalLimits { max_records: 3, ..JournalLimits::default() };
    let (journal, _) =
        CrashRecoveryJournal::open_or_recover_with_limits(CountingMemBackend(counts.clone()), "r30-15-ui", 300_000, now_epoch_ms(), limits)?;

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let wid = rt.open_window(None, ViewportMetrics::new(1100.0, 720.0, 1.0))?;
    {
        let win = rt.window_mut(wid)?;
        win.app_mut().execute_command(
            "sheet.createData",
            json!({ "sheet_id": "s-inc", "title": "Incremental", "kind": "column", "cols": 1, "rows": 6, "auto_graph": false }),
        )?;
        win.attach_recovery_journal(journal);
        win.checkpoint_recovery_journal()?;
    }
    assert_eq!(counts.snapshots.load(Ordering::Acquire), 1);
    counts.renews.store(0, Ordering::Release);

    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
    h.settle(2);

    // 1. Pure-UI cell selection clicks must not write WAL entries, checkpoints, or renew leases.
    let c0 = h.app.inspect_meta().find_by_widget_id("grid.cell.0.0.0").ok_or("missing cell 0")?.clipped_rect.center();
    let c1 = h.app.inspect_meta().find_by_widget_id("grid.cell.1.0.0").ok_or("missing cell 1")?.clipped_rect.center();
    h.click_pos(c0);
    h.click_pos(c1);
    assert_eq!(counts.snapshots.load(Ordering::Acquire), 1);
    assert_eq!(counts.appends.load(Ordering::Acquire), 0);
    assert_eq!(counts.renews.load(Ordering::Acquire), 0);

    // 2. Interactive cell edits append incremental WAL records with zero full-project checkpoints.
    for (row, text) in [(0usize, "11.5"), (1usize, "22.5")] {
        let pos = h.app.inspect_meta().find_by_widget_id(&format!("grid.cell.{row}.0.0")).ok_or("missing cell")?.clipped_rect.center();
        h.double_click_pos(pos);
        let _ = h.step_events(vec![
            egui::Event::Text(String::from(text)),
            egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
        ]);
        let _ = h.step_events(Vec::new());
    }
    assert_eq!(counts.snapshots.load(Ordering::Acquire), 1, "interactive cell edits must not checkpoint the full project (R30.15)");
    assert_eq!(counts.appends.load(Ordering::Acquire), 2, "each cell edit must append one incremental WAL entry");
    assert_eq!(counts.renews.load(Ordering::Acquire), 0);

    // 3. Injected journal write failure rolls back cell edit atomically without advancing dirty_commands (`R17.11`).
    let seq_before_fail = h.app.runtime().window(wid)?.app().mutation_seq();
    let dirty_before_fail = h.app.runtime().window(wid)?.dirty_commands().to_vec();
    counts.fail_append.store(true, Ordering::Release);
    let c2 = h.app.inspect_meta().find_by_widget_id("grid.cell.2.0.0").ok_or("missing cell 2")?.clipped_rect.center();
    h.double_click_pos(c2);
    let _ = h.step_events(vec![
        egui::Event::Text(String::from("99.0")),
        egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
    ]);
    let _ = h.step_events(Vec::new());
    {
        let win = h.app.runtime().window(wid)?;
        let ds = win.app().document().data_sheet(&SheetId::new("s-inc")).ok_or("missing s-inc")?;
        assert_eq!(ds.cell(CellCoord::new(2, 0, 0)).and_then(|c| c.active_number()), None, "failed WAL write must roll back cell");
        assert_eq!(win.app().mutation_seq(), seq_before_fail);
        assert_eq!(win.dirty_commands(), dirty_before_fail.as_slice());
        assert!(h.app.status_banner().is_some_and(|b| b.contains("injected desktop incremental WAL failure")));
    }

    // 4. Clearing the fault lets edit #3 append incrementally, and edit #4 exceeds `max_records=3` to auto-compact via checkpoint.
    counts.fail_append.store(false, Ordering::Release);
    for (row, text) in [(2usize, "33.5"), (3usize, "44.5")] {
        let pos = h.app.inspect_meta().find_by_widget_id(&format!("grid.cell.{row}.0.0")).ok_or("missing cell")?.clipped_rect.center();
        h.double_click_pos(pos);
        let _ = h.step_events(vec![
            egui::Event::Text(String::from(text)),
            egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
        ]);
        let _ = h.step_events(Vec::new());
    }
    assert_eq!(counts.appends.load(Ordering::Acquire), 3, "3rd edit appends before limit triggers compaction on 4th");
    assert_eq!(counts.snapshots.load(Ordering::Acquire), 2, "4th edit exceeding max_records=3 must auto-compact with one checkpoint");
    drop(h);

    // 5. Crash recovery reproduces all four committed cell edits cleanly.
    let backend_snap = counts.inner.lock().map_err(|e| e.to_string())?.clone();
    let (recovered, _, _) = Session::open_with_recovery(backend_snap, "r30-15-rec", 300_000, now_epoch_ms().saturating_add(400_000))?;
    let rec_ds = recovered.document().data_sheet(&SheetId::new("s-inc")).ok_or("missing recovered s-inc")?;
    for (row, expected) in [(0, 11.5), (1, 22.5), (2, 33.5), (3, 44.5)] {
        assert_eq!(rec_ds.cell(CellCoord::new(row, 0, 0)).and_then(|c| c.active_number()), Some(expected));
    }
    Ok(())
}

#[test]
fn read_only_control_and_export_all_tables_skip_lease_renewals() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook::desktop_host::{DesktopHostEvent, NativeFileDialogAdapter, NativeFileDialogRequest};
    use curvebook_format::{FormatError, JournalLockLease, MemoryJournalBackend};
    use std::path::PathBuf;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[derive(Debug)]
    struct FixedDirPicker(PathBuf);
    impl NativeFileDialogAdapter for FixedDirPicker {
        fn pick(&self, _req: &NativeFileDialogRequest) -> Result<Option<PathBuf>, String> {
            Ok(Some(self.0.clone()))
        }
    }

    struct RenewCountingBackend {
        inner: MemoryJournalBackend,
        renews: Arc<AtomicUsize>,
    }

    impl JournalBackend for RenewCountingBackend {
        fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.acquire_lease(lease, now_epoch_ms)
        }
        fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError> {
            self.renews.fetch_add(1, Ordering::AcqRel);
            self.inner.renew_lease(lease, now_epoch_ms)
        }
        fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError> {
            self.inner.release_lease(owner_id)
        }
        fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.read_lease()
        }
        fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
            self.inner.write_snapshot_atomic(bytes)
        }
        fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), FormatError> {
            self.inner.write_snapshot_with_seq(bytes, covered_seq)
        }
        fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
            self.inner.read_snapshot()
        }
        fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
            self.inner.read_snapshot_covered_seq()
        }
        fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
            self.inner.clear_snapshot_covered_seq()
        }
        fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), FormatError> {
            self.inner.append_journal_line(ndjson_line)
        }
        fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
            self.inner.read_journal_bytes()
        }
        fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
            self.inner.replace_journal_bytes_atomic(bytes)
        }
        fn clear_journal(&mut self) -> Result<(), FormatError> {
            self.inner.clear_journal()
        }
    }

    let dir = TempDirGuard::new("cb345-readonly-no-renew")?;
    let export_dir = dir.child("all-tables-out");
    let renews = Arc::new(AtomicUsize::new(0));
    let (journal, _) = CrashRecoveryJournal::open_or_recover(
        RenewCountingBackend { inner: MemoryJournalBackend::new(), renews: Arc::clone(&renews) },
        "cb345-owner",
        40,
        now_epoch_ms(),
    )?;

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
    let wid = rt.open_window(None, ViewportMetrics::default())?;
    rt.set_file_dialog_adapter(Arc::new(FixedDirPicker(export_dir.clone())));
    {
        let win = rt.window_mut(wid)?;
        win.attach_recovery_journal(journal);
        win.execute_and_journal(
            "sheet.createData",
            json!({ "sheet_id": "t1", "title": "Table One", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false }),
        )?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "t1", "row": 0, "col": 0, "value": 12.5 }))?;
        win.execute_and_journal(
            "sheet.createData",
            json!({ "sheet_id": "t2", "title": "Table Two", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false }),
        )?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "t2", "row": 0, "col": 0, "value": 34.5 }))?;
    }

    // Wait past the 10 ms short-TTL renewal interval so any unguarded renewal path WOULD fire.
    std::thread::sleep(Duration::from_millis(15));
    renews.store(0, Ordering::Release);

    // 1. Read-only control commands must not renew the recovery lease (`CB-345`).
    let auth = ControlAuth::from_token("cb345-readonly-control-token")?;
    {
        let win = rt.window_mut(wid)?;
        let reqs = [
            json!({ "id": "ro-1", "method": "ping", "token": auth.as_str() }),
            json!({ "id": "ro-2", "method": "doc.inspect", "token": auth.as_str() }),
            json!({ "id": "ro-3", "method": "ui.state", "token": auth.as_str() }),
        ];
        let (lines, quit) = send_control_lines(win, &auth, &reqs)?;
        assert!(!quit && lines.iter().all(|v| v["ok"] == json!(true)));
    }
    assert_eq!(renews.load(Ordering::Acquire), 0, "read-only control commands must not renew recovery lease");

    // 2. Read-only engine command and multi-table CSV export must not renew the recovery lease (`CB-345`).
    rt.window_mut(wid)?.execute_and_journal("table.exportCsv", json!({ "sheet_id": "t1" }))?;
    let export_out = rt
        .dispatch_native_file_command_with_params(wid, "ui.export.allTablesCsv", &json!({ "delimiter": ",", "decimal_separator": "." }))?
        .ok_or("missing export outcome")?;
    assert_eq!(export_out.action, "native_file_dialog.completed:ui.export.allTablesCsv");
    assert!(export_dir.join("Table One.csv").is_file() && export_dir.join("Table Two.csv").is_file());
    assert_eq!(renews.load(Ordering::Acquire), 0, "export_all_tables_to_dir and read-only commands must not renew recovery lease");

    // 3. Disjoint-borrow clipboard copy still copies the active data table cleanly (`CB-344`).
    let copy_out = rt.dispatch(DesktopHostEvent::ClipboardCopy { window_id: wid })?;
    assert!(copy_out.action.starts_with("clipboard.copied_tsv"), "expected clipboard TSV copy action, got `{}`", copy_out.action);
    assert!(
        rt.clipboard_text().is_some_and(|s| s.contains("34.5")),
        "expected copied TSV to contain active table cell value, got {:?}",
        rt.clipboard_text()
    );
    assert_eq!(renews.load(Ordering::Acquire), 0);

    // 4. Once a genuine mutating command runs past the 10 ms interval, the lease renews once.
    rt.window_mut(wid)?.execute_and_journal("table.setCell", json!({ "sheet_id": "t2", "row": 1, "col": 0, "value": 56.5 }))?;
    assert_eq!(renews.load(Ordering::Acquire), 1, "mutating command past interval must renew recovery lease once");
    Ok(())
}

#[test]
fn damaged_primary_recovery_startup_deduplicates_stderr_and_import_warnings() -> Result<(), Box<dyn std::error::Error>> {
    use std::process::Stdio;

    let dir = TempDirGuard::new("cb292-dedup-primary")?;
    let viewport = ViewportMetrics::new(960.0, 600.0, 1.0);

    // 1. Direct runtime API: excluding `failed_primary_dir` skips the damaged primary directory
    //    while still recovering healthy sibling crashed journals under `recovery_root`.
    let unit_root = dir.child("unit-recovery");
    fs::create_dir_all(&unit_root)?;
    let damaged_sentinel = b"not-a-valid-curvebook-snapshot";
    fs::write(unit_root.join(SNAPSHOT_FILE_NAME), damaged_sentinel)?;
    let stale_lease = curvebook_format::JournalLockLease::new("crashed-primary", 1_000, 1_000)?;
    fs::write(unit_root.join(LOCKFILE_NAME), serde_json::to_vec(&stale_lease)?)?;

    let healthy_dir = unit_root.join("instance-healthy-win-1");
    {
        let (mut s, mut j, _) = Session::open_dir_with_recovery(&healthy_dir, "crashed-sibling", 1_000, 1_000)?;
        s.execute_and_record(
            &mut j,
            "sheet.createData",
            json!({ "sheet_id": "sib-1", "title": "Sibling Recovered", "kind": "column", "cols": 1, "rows": 2 }),
        )?;
    }

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(unit_root.clone()), ..DesktopHostConfig::default() });
    let (recovered_ids, failures) = rt.recover_stale_journals_with_failures_excluding(viewport, now_epoch_ms(), std::slice::from_ref(&unit_root));
    assert!(failures.is_empty(), "excluded primary dir must not re-report failure, got: {failures:?}");
    assert_eq!(recovered_ids.len(), 1, "healthy sibling crashed journal must still recover");
    assert!(rt.window(recovered_ids[0])?.app().document().data_sheet(&SheetId::new("sib-1")).is_some());
    assert_eq!(fs::read(unit_root.join(SNAPSHOT_FILE_NAME))?, damaged_sentinel);
    rt.close_all_force()?;

    // 2. End-to-end binary startup on a damaged primary recovery directory: stderr logs the
    //    primary recovery warning ONCE and the ImportWarnings modal holds exactly ONE entry.
    let bin = env!("CARGO_BIN_EXE_curvebook");
    let portable_root = dir.child("portable-bin");
    let primary_rec = portable_root.join("curvebook-data").join("recovery");
    fs::create_dir_all(&primary_rec)?;
    fs::write(primary_rec.join(SNAPSHOT_FILE_NAME), damaged_sentinel)?;
    fs::write(primary_rec.join(LOCKFILE_NAME), serde_json::to_vec(&stale_lease)?)?;

    let Some(port) = reserve_ephemeral_port()? else {
        return Ok(());
    };
    let token_dir = dir.child("private-control-cfg");
    let child = Command::new(bin)
        .env("HOME", dir.path())
        .env("CURVEBOOK_CONFIG_DIR", &token_dir)
        .args(["--portable-dir"])
        .arg(&portable_root)
        .args(["--control", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut guard = ChildGuard(child);
    let token = wait_for_token_file(&mut guard.0, &token_dir.join(format!("control-{port}.token")), Duration::from_secs(10))?;
    let Some((mut r, mut w)) = tcp_connect_loopback(SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(2))? else {
        return Ok(());
    };

    let warn_resp = send_json_line(&mut w, &mut r, &json!({ "id": "w1", "method": "ui.import.warnings.open", "token": token, "params": {} }))?;
    assert_eq!(warn_resp["ok"], json!(true), "unexpected ui.import.warnings.open response: {warn_resp}");
    assert_eq!(
        warn_resp["result"]["count"],
        json!(1),
        "damaged primary recovery startup must emit exactly 1 ImportWarnings entry (CB-292), got: {warn_resp}"
    );
    let quit_resp = send_json_line(&mut w, &mut r, &json!({ "id": "q1", "method": "app.quit", "token": token, "params": {} }))?;
    assert_eq!(quit_resp["ok"], json!(true));
    drop((r, w));

    let mut stderr_text = String::new();
    if let Some(mut stderr) = guard.0.stderr.take() {
        use std::io::Read as _;
        let _ = stderr.read_to_string(&mut stderr_text);
    }
    let status = guard.0.wait()?;
    assert!(status.success(), "curvebook exited non-zero: {stderr_text}");
    let warning_lines = stderr_text.lines().filter(|line| line.contains("curvebook recovery warning:")).count();
    assert_eq!(
        warning_lines, 1,
        "damaged primary recovery startup must log exactly 1 stderr recovery warning (CB-292), got {warning_lines}:\n{stderr_text}"
    );
    assert_eq!(fs::read(primary_rec.join(SNAPSHOT_FILE_NAME))?, damaged_sentinel, "damaged primary snapshot must remain untouched");
    Ok(())
}

#[test]
fn cached_window_identity_matches_symlink_and_handles_direct_path_mutation() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb347-window-identity")?;
    let proj_a = dir.child("alpha.curvebook");
    let proj_b = dir.child("beta.curvebook");
    let viewport = ViewportMetrics::new(1024.0, 720.0, 1.0);
    save_project_file(&proj_a, &crate::common::build_col_doc("s-a", "Alpha", &[("X", &[1.0, 2.0])])?)?;
    save_project_file(&proj_b, &crate::common::build_col_doc("s-b", "Beta", &[("Y", &[3.0, 4.0])])?)?;

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let w_a = rt.open_window(Some(proj_a.clone()), viewport)?;
    let w_b = rt.open_window(Some(proj_b.clone()), viewport)?;

    // Exact path and unnormalized `dir/./alpha.curvebook` match without breaking window routing.
    assert_eq!(rt.find_open_window_for_path(&proj_a), Some(w_a));
    assert_eq!(rt.find_open_window_for_path(&dir.path().join(".").join("alpha.curvebook")), Some(w_a));
    assert_eq!(rt.find_open_window_for_path(&proj_b), Some(w_b));

    #[cfg(unix)]
    {
        let alias = dir.child("alpha-link.curvebook");
        std::os::unix::fs::symlink(&proj_a, &alias)?;
        assert_eq!(rt.find_open_window_for_path(&alias), Some(w_a));
        let outcome = rt.handle_os_open_file(w_b, alias, false)?;
        assert_eq!(outcome.action, "os_open_file.focused_existing");
        assert_eq!(outcome.window_id, Some(w_a));
    }

    // Saving refreshes cached FileIdentity even after atomic rename replaces inode.
    rt.window_mut(w_a)?.execute_and_journal("table.setCell", json!({ "sheet_id": "s-a", "row": 0, "col": 0, "value": 99.0 }))?;
    rt.window_mut(w_a)?.execute_and_journal("project.save", json!({ "path": proj_a.to_string_lossy() }))?;
    assert_eq!(rt.find_open_window_for_path(&proj_a), Some(w_a));

    // Direct `Session::set_file_path` bypasses host hooks; fallback must still match accurately.
    let proj_c = dir.child("gamma.curvebook");
    save_project_file(&proj_c, &crate::common::build_col_doc("s-c", "Gamma", &[("Z", &[5.0, 6.0])])?)?;
    rt.window_mut(w_b)?.app_mut().session_mut().set_file_path(Some(proj_c.clone()), true);
    assert_eq!(rt.find_open_window_for_path(&proj_c), Some(w_b));
    assert_eq!(rt.find_open_window_for_path(&proj_b), None);

    rt.close_all_force()?;
    Ok(())
}

#[test]
fn concurrent_lease_scan_cache_reuses_locally_and_detects_external_opens_immediately() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb347-lease-cache")?;
    let recovery_root = dir.child("recovery-root");
    let file_a = dir.child("a.curvebook");
    let file_b = dir.child("b.curvebook");
    let file_c = dir.child("c.curvebook");
    let file_d = dir.child("d.curvebook");
    let viewport = ViewportMetrics::new(1024.0, 720.0, 1.0);
    save_project_file(&file_a, &crate::common::build_col_doc("s-a", "A", &[("X", &[1.0])])?)?;
    save_project_file(&file_b, &crate::common::build_col_doc("s-b", "B", &[("X", &[2.0])])?)?;
    save_project_file(&file_c, &crate::common::build_col_doc("s-c", "C", &[("X", &[3.0])])?)?;
    save_project_file(&file_d, &crate::common::build_col_doc("s-d", "D", &[("X", &[4.0])])?)?;

    // 1. Single runtime opening multiple files in sequence reuses its cached lease scan on Unix.
    let mut rt_a = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let w1 = rt_a.open_window(Some(file_a.clone()), viewport)?;
    assert_eq!(rt_a.concurrent_lease_scan_count(), 1);
    assert!(rt_a.window(w1)?.concurrent_open_notice().is_none());

    let w2 = rt_a.open_window(Some(file_b.clone()), viewport)?;
    #[cfg(unix)]
    assert_eq!(rt_a.concurrent_lease_scan_count(), 1, "local multi-window open should reuse cached lease scan");
    assert!(rt_a.window(w2)?.concurrent_open_notice().is_none());

    // 2. External runtime immediately opens `c.curvebook` in a new isolated directory: `rt_a` must
    //    invalidate its cache and surface the R30.7 concurrent-open notice immediately.
    let mut rt_b = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
    let w_b = rt_b.open_window(Some(file_c.clone()), viewport)?;
    assert!(rt_b.window(w_b)?.concurrent_open_notice().is_none());

    let w3 = rt_a.open_window(Some(file_c.clone()), viewport)?;
    let notice_c = rt_a.window(w3)?.concurrent_open_notice().ok_or("rt_a must immediately detect external instance lease on c.curvebook")?.to_owned();
    assert!(notice_c.contains("c.curvebook"), "unexpected notice: {notice_c}");
    assert!(rt_a.concurrent_lease_scan_count() >= 2, "external recovery dir creation must trigger a fresh scan");

    // 3. External runtime switches its existing window in-place to `d.curvebook` (updating only its
    //    lockfile, without creating a new directory): `rt_a` must still detect it immediately.
    let _ = rt_b.handle_os_open_file(w_b, file_d.clone(), false)?;
    let w4 = rt_a.open_window(Some(file_d.clone()), viewport)?;
    let notice_d = rt_a
        .window(w4)?
        .concurrent_open_notice()
        .ok_or("rt_a must immediately detect external lockfile document_path switch to d.curvebook")?
        .to_owned();
    assert!(notice_d.contains("d.curvebook"), "unexpected notice: {notice_d}");

    rt_b.close_all_force()?;
    rt_a.close_all_force()?;
    Ok(())
}

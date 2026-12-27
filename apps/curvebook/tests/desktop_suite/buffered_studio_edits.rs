//! Native-host boundary flush and idle-repaint regression tests for buffered studio edits (`R17.10`, `#125`).
#![forbid(unsafe_code)]

use std::fs;
use std::time::Duration;

use curvebook::desktop_host::{DesktopHostConfig, DesktopHostRuntime, DesktopWindowId};
use curvebook::gui_window::CurveBookNativeApp;
use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, TableArchetype};
use curvebook_engine::Session;
use curvebook_format::{CrashRecoveryJournal, DirectoryJournalBackend, save_project_file};
use curvebook_ui_egui::interaction::ViewportMetrics;
use eframe::egui;
use serde_json::json;

use crate::common::{NativeHarness, TempDirGuard};
use crate::idle_repaint::{assert_settles_to_zero_idle_repaints, build_idle_app, step_one, wait_for_async_worker_settle};

fn graph_series_symbol_size_pt(doc: &ProjectDocument, sheet_id: &str) -> Result<f64, String> {
    doc.graph_sheet(&SheetId::from(sheet_id))
        .and_then(|gs| gs.spec.series.first())
        .and_then(|ser| match &ser.gdo {
            curvebook_doc::GraphicalDataObject::ScatterAndLine { marker, .. }
            | curvebook_doc::GraphicalDataObject::BeforeAfterLines { marker, .. } => marker.map(|m| m.size_pt),
            curvebook_doc::GraphicalDataObject::AlignedDotPlot { marker, .. } => Some(marker.size_pt),
            _ => None,
        })
        .ok_or_else(|| format!("missing series 0 marker on `{sheet_id}`"))
}

fn setup_saved_graph_harness(prefix: &str) -> Result<(TempDirGuard, std::path::PathBuf, NativeHarness, DesktopWindowId), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new(prefix)?;
    let archive = dir.child("graph.curvebook");
    let recovery_dir = dir.child("recovery");
    let viewport = ViewportMetrics::new(1280.0, 800.0, 1.0);

    let mut seed = Session::new();
    seed.execute("sheet.createData", json!({ "sheet_id": "xy-1", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false }))?;
    seed.execute("table.setXCells", json!({ "sheet_id": "xy-1", "values": [1.0, 2.0, 3.0, 4.0] }))?;
    seed.execute("table.setCells", json!({ "sheet_id": "xy-1", "rows": [[2.0], [4.0], [6.0], [8.0]] }))?;
    seed.execute("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "xy-1", "title": "Saved Graph" }))?;
    let mut doc = seed.document().clone();
    doc.select_in_navigator(&SheetId::from("g-1"))?;
    save_project_file(&archive, &doc)?;

    let mut session = Session::from_document(curvebook_format::open_project_bytes(&fs::read(&archive)?)?);
    session.set_file_path(Some(archive.clone()), true);
    let (journal, _) = CrashRecoveryJournal::open_or_recover(DirectoryJournalBackend::open_dir(&recovery_dir)?, prefix, 2_000, 1_000)?;
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_dir.clone()), ..DesktopHostConfig::default() });
    let win_id = rt.open_window_with_recovery(session, viewport, recovery_dir, journal, None)?;
    {
        let win = rt.window_mut(win_id)?;
        win.app_mut().nav.inspector_open = true;
        win.app_mut().egui_views.trailing_collapsed_rail = false;
        win.app_mut().sync_views();
        assert_eq!(win.app().session().undo_depth(), 0);
        assert_eq!(win.app().session().redo_depth(), 0);
        assert!(!win.app().session().is_dirty());
        assert!(!win.has_unsaved_changes());
    }

    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, win_id, None));
    h.settle(4);
    Ok((dir, archive, h, win_id))
}

fn start_symbol_size_spinner_burst(h: &mut NativeHarness, win_id: DesktopWindowId, steps: usize) -> Result<f64, String> {
    let key_press =
        |key: egui::Key| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    let _ = h.click_widget("inspector.graph.symbol_size_pt")?;
    let _ = h.step_events(vec![key_press(egui::Key::Escape)]);
    let _ = h.settle(2);

    let orig = {
        let win = h.app.runtime().window(win_id)?;
        graph_series_symbol_size_pt(win.app().document(), "g-1")?
    };
    for _ in 0..steps {
        let _ = h.step_events(vec![key_press(egui::Key::ArrowUp)]);
    }
    let win = h.app.runtime().window(win_id)?;
    if !win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()) {
        return Err(String::from("expected active pending studio edit after ArrowUp burst"));
    }
    Ok(orig)
}

#[test]
fn spinner_arrow_burst_pause_and_escape_settle_to_zero_idle_repaints() -> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "xy-spin", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false }))?;
    s.execute("table.setXCells", json!({ "sheet_id": "xy-spin", "values": [1.0, 2.0, 3.0, 4.0] }))?;
    s.execute("table.setCells", json!({ "sheet_id": "xy-spin", "rows": [[2.0], [4.0], [6.0], [8.0]] }))?;
    s.execute("graph.create", json!({ "sheet_id": "g-spin", "data_sheet_id": "xy-spin", "title": "Spinner Idle Test" }))?;
    let mut doc = s.document().clone();
    doc.select_in_navigator(&SheetId::from("g-spin"))?;

    let (ctx, mut app, count, win_id, mut sim) = build_idle_app(Some(doc))?;
    {
        let ui_app = app.runtime_mut().window_mut(win_id)?.app_mut();
        ui_app.nav.inspector_open = true;
        ui_app.egui_views.trailing_collapsed_rail = false;
        ui_app.sync_views();
    }
    wait_for_async_worker_settle(&ctx, &mut app, win_id, &count, &mut sim);
    assert_settles_to_zero_idle_repaints("spinner_pre_burst", &ctx, &mut app, &count, &mut sim, 10, 4);

    let key_press =
        |key: egui::Key| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };

    // Focus the symbol-size spinner value chip by clicking the spinner (enters text edit) then pressing Escape.
    let spinner_pt =
        app.inspect_meta().find_by_widget_id("inspector.graph.symbol_size_pt").ok_or("missing inspector.graph.symbol_size_pt")?.clipped_rect.center();
    let _ = step_one(
        &ctx,
        &mut app,
        &count,
        &mut sim,
        0.016,
        vec![
            egui::Event::PointerMoved(spinner_pt),
            egui::Event::PointerButton { pos: spinner_pt, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos: spinner_pt, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
    );
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![]);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![key_press(egui::Key::Escape)]);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![]);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![]);

    let initial_size_pt = graph_series_symbol_size_pt(app.runtime().window(win_id)?.app().document(), "g-spin")?;

    // 1. Arrow-key burst (3x ArrowUp) -> pending edit schedules bounded repaint, 0 commits yet.
    for _ in 0..3 {
        let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.05, vec![key_press(egui::Key::ArrowUp)]);
    }
    let t_pending = step_one(&ctx, &mut app, &count, &mut sim, 0.05, vec![]);
    {
        let win = app.runtime().window(win_id)?;
        assert!(win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()));
        assert_eq!(win.app().session().undo_depth(), 0);
    }
    assert!(
        t_pending.repaint_delay <= Duration::try_from_secs_f64(0.55).unwrap_or(Duration::ZERO),
        "pending spinner burst must schedule pause-expiry repaint, got {:?}",
        t_pending.repaint_delay
    );

    // Advance past 0.5 s pause expiry -> commits once, then settles to ZERO idle repaints.
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.6, vec![]);
    wait_for_async_worker_settle(&ctx, &mut app, win_id, &count, &mut sim);
    let after_pause_size_pt = {
        let win = app.runtime().window(win_id)?;
        assert!(!win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()));
        assert_eq!(win.app().session().undo_depth(), 1);
        graph_series_symbol_size_pt(win.app().document(), "g-spin")?
    };
    assert!((after_pause_size_pt - (initial_size_pt + 3.0)).abs() < 1e-6, "expected size_pt={}, got {after_pause_size_pt}", initial_size_pt + 3.0);
    assert_settles_to_zero_idle_repaints("spinner_burst_after_pause", &ctx, &mut app, &count, &mut sim, 10, 8);

    // 2. Second burst cancelled via Escape -> 0 extra commits, settles to ZERO idle repaints.
    for _ in 0..2 {
        let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.05, vec![key_press(egui::Key::ArrowUp)]);
    }
    {
        let win = app.runtime().window(win_id)?;
        assert!(win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()));
        assert_eq!(win.app().session().undo_depth(), 1);
    }
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.05, vec![key_press(egui::Key::Escape)]);
    {
        let win = app.runtime().window(win_id)?;
        assert!(!win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()));
        assert_eq!(win.app().session().undo_depth(), 1);
        let after_esc_size_pt = graph_series_symbol_size_pt(win.app().document(), "g-spin")?;
        assert!((after_esc_size_pt - after_pause_size_pt).abs() < 1e-6);
    }
    assert_settles_to_zero_idle_repaints("spinner_burst_after_escape", &ctx, &mut app, &count, &mut sim, 10, 8);
    Ok(())
}

#[test]
fn immediate_native_undo_from_empty_history_flushes_and_undoes_spinner_burst() -> Result<(), Box<dyn std::error::Error>> {
    let (_dir, _archive, mut h, win_id) = setup_saved_graph_harness("r17-10-undo")?;
    let orig = start_symbol_size_spinner_burst(&mut h, win_id, 3)?;
    let expected_stepped = orig + 3.0;

    {
        let win = h.app.runtime().window(win_id)?;
        assert_eq!(win.app().session().undo_depth(), 0);
        assert_eq!(win.app().session().redo_depth(), 0);
        let chrome = win.chrome_state();
        let edit_items: Vec<_> = chrome.sections.iter().flat_map(|s| s.items.iter()).collect();
        let undo_item = edit_items.iter().find(|i| i.command_id == "edit.undo").ok_or("missing edit.undo in chrome")?;
        let redo_item = edit_items.iter().find(|i| i.command_id == "edit.redo").ok_or("missing edit.redo in chrome")?;
        assert!(undo_item.enabled, "Undo must be enabled while spinner burst is pending even at undo_depth == 0");
        assert!(!redo_item.enabled, "Redo must be disabled while spinner burst is pending");
    }

    #[cfg(target_os = "macos")]
    {
        h.app.sync_macos_menu_for_window(win_id);
        let mac_items: Vec<_> = h.app.mac_menu_host().items_parity_entries().iter().flat_map(|s| s.items.iter()).collect();
        let mac_undo = mac_items.iter().find(|i| i.command_id == "edit.undo").ok_or("missing macOS edit.undo")?;
        let mac_redo = mac_items.iter().find(|i| i.command_id == "edit.redo").ok_or("missing macOS edit.redo")?;
        assert!(mac_undo.enabled, "macOS native Edit > Undo must be enabled while spinner burst is pending");
        assert!(!mac_redo.enabled, "macOS native Edit > Redo must be disabled while spinner burst is pending");
    }

    // Immediate native Undo flushes the pending burst as 1 undo step and immediately undoes it.
    h.app.trigger_menu_action(&h.ctx, "edit.undo");
    {
        let win = h.app.runtime().window(win_id)?;
        assert!(!win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()));
        assert_eq!(win.app().session().undo_depth(), 0);
        assert_eq!(win.app().session().redo_depth(), 1);
        let after_undo = graph_series_symbol_size_pt(win.app().document(), "g-1")?;
        assert!((after_undo - orig).abs() < 1e-6, "expected restored {orig}, got {after_undo}");
    }

    // Native Redo restores the final stepped value in one step.
    h.app.trigger_menu_action(&h.ctx, "edit.redo");
    {
        let win = h.app.runtime().window(win_id)?;
        assert_eq!(win.app().session().undo_depth(), 1);
        assert_eq!(win.app().session().redo_depth(), 0);
        let after_redo = graph_series_symbol_size_pt(win.app().document(), "g-1")?;
        assert!((after_redo - expected_stepped).abs() < 1e-6, "expected redone {expected_stepped}, got {after_redo}");
    }
    Ok(())
}

#[test]
fn immediate_native_save_flushes_pending_spinner_burst_to_disk() -> Result<(), Box<dyn std::error::Error>> {
    let (_dir, archive, mut h, win_id) = setup_saved_graph_harness("r17-10-save")?;
    let orig = start_symbol_size_spinner_burst(&mut h, win_id, 3)?;
    let expected_stepped = orig + 3.0;

    {
        let win = h.app.runtime().window(win_id)?;
        assert_eq!(win.app().session().undo_depth(), 0);
        assert!(!win.app().session().is_dirty());
    }

    // Immediate native Save must flush the pending burst (with recovery checkpoint) before writing.
    h.app.trigger_menu_action(&h.ctx, "project.save");
    {
        let win = h.app.runtime().window(win_id)?;
        assert!(!win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()));
        assert_eq!(win.app().session().undo_depth(), 1);
        assert!(!win.app().session().is_dirty());
        assert!(!win.has_unsaved_changes());
    }

    let reopened = curvebook_format::open_project_bytes(&fs::read(&archive)?)?;
    let saved_size = graph_series_symbol_size_pt(&reopened, "g-1")?;
    assert!((saved_size - expected_stepped).abs() < 1e-6, "reopened .curvebook must have stepped size {expected_stepped}, got {saved_size}");
    Ok(())
}

#[test]
fn immediate_os_close_request_flushes_pending_spinner_burst_and_prompts_unsaved() -> Result<(), Box<dyn std::error::Error>> {
    let (_dir, _archive, mut h, win_id) = setup_saved_graph_harness("r17-10-close")?;
    let orig = start_symbol_size_spinner_burst(&mut h, win_id, 3)?;
    let expected_stepped = orig + 3.0;

    {
        let win = h.app.runtime().window(win_id)?;
        assert!(!win.app().session().is_dirty());
        assert!(!win.has_unsaved_changes());
    }

    let mut raw = egui::RawInput::default();
    raw.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
    let out = h.step_raw(raw);
    let cmds = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.commands.clone()).unwrap_or_default();

    assert!(
        cmds.iter().any(|c| matches!(c, egui::ViewportCommand::CancelClose)),
        "OS close request with pending spinner burst must cancel close and prompt to save, cmds={cmds:?}"
    );
    let win = h.app.runtime().window(win_id)?;
    assert!(!win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()));
    assert!(win.app().session().is_dirty(), "flushed edit must mark session dirty");
    assert!(win.has_unsaved_changes(), "flushed edit must mark window as having unsaved changes");
    assert_eq!(win.app().session().undo_depth(), 1);
    let flushed_size = graph_series_symbol_size_pt(win.app().document(), "g-1")?;
    assert!((flushed_size - expected_stepped).abs() < 1e-6, "expected flushed size {expected_stepped}, got {flushed_size}");
    Ok(())
}

#[test]
fn spinner_buffered_edit_stays_pending_on_journal_failure_and_commits_on_recovery() -> Result<(), Box<dyn std::error::Error>> {
    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "xy-jfail", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false }))?;
    s.execute("table.setXCells", json!({ "sheet_id": "xy-jfail", "values": [1.0, 2.0, 3.0, 4.0] }))?;
    s.execute("table.setCells", json!({ "sheet_id": "xy-jfail", "rows": [[2.0], [4.0], [6.0], [8.0]] }))?;
    s.execute("graph.create", json!({ "sheet_id": "g-jfail", "data_sheet_id": "xy-jfail", "title": "Journal Failure Graph" }))?;
    let mut doc = s.document().clone();
    doc.select_in_navigator(&SheetId::from("g-jfail"))?;

    let (ctx, mut app, count, win_id, mut sim) = build_idle_app(Some(doc))?;
    let (backend, handle) = crate::common::ToggleableFailingJournalBackend::new(false);
    let (journal, _) = CrashRecoveryJournal::open_or_recover(backend, "r17-11-spinner", 60_000, 1_000)?;
    {
        let win = app.runtime_mut().window_mut(win_id)?;
        win.attach_recovery_journal(journal);
        let _ = win.checkpoint_recovery_journal()?;
        win.app_mut().nav.inspector_open = true;
        win.app_mut().egui_views.trailing_collapsed_rail = false;
        win.app_mut().sync_views();
    }
    wait_for_async_worker_settle(&ctx, &mut app, win_id, &count, &mut sim);

    let key_press =
        |key: egui::Key| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };

    // Focus the symbol-size spinner chip by clicking it then pressing Escape.
    let spinner_pt =
        app.inspect_meta().find_by_widget_id("inspector.graph.symbol_size_pt").ok_or("missing inspector.graph.symbol_size_pt")?.clipped_rect.center();
    let _ = step_one(
        &ctx,
        &mut app,
        &count,
        &mut sim,
        0.016,
        vec![
            egui::Event::PointerMoved(spinner_pt),
            egui::Event::PointerButton { pos: spinner_pt, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos: spinner_pt, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
    );
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![]);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![key_press(egui::Key::Escape)]);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![]);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![]);

    let initial_size_pt = graph_series_symbol_size_pt(app.runtime().window(win_id)?.app().document(), "g-jfail")?;
    let initial_seq = app.runtime().window(win_id)?.app().mutation_seq();

    // 1. Nudge spinner 3x ArrowUp, then inject journal write failure before the pause expires.
    for _ in 0..3 {
        let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.05, vec![key_press(egui::Key::ArrowUp)]);
    }
    handle.set_fail_writes(true);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.6, vec![]);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![]);

    // Document must remain unchanged, error banner must show, and the buffered edit must stay pending.
    {
        let win = app.runtime().window(win_id)?;
        let size_now = graph_series_symbol_size_pt(win.app().document(), "g-jfail")?;
        assert!((size_now - initial_size_pt).abs() < 1e-6, "document mutated despite journal failure: {size_now} vs {initial_size_pt}");
        assert_eq!(win.app().session().undo_depth(), 0, "undo stack must roll back on journal failure");
        assert!(!win.app().session().is_dirty(), "session must stay clean after rollback");
        assert_eq!(win.app().mutation_seq(), initial_seq, "mutation_seq must not advance on rollback");
        assert!(win.dirty_commands().is_empty(), "dirty_commands must not advance on rollback");
        assert!(
            win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()),
            "buffered spinner edit must stay pending after failed journal flush"
        );
    }
    assert!(
        app.status_banner().is_some_and(|b| b.contains("injected journal write failure") || b.contains("recovery journal")),
        "expected recovery-journal error banner, got {:?}",
        app.status_banner()
    );

    // 2. Recover the journal backend: the next pause retries and commits the pending edit.
    handle.set_fail_writes(false);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.6, vec![]);
    wait_for_async_worker_settle(&ctx, &mut app, win_id, &count, &mut sim);
    {
        let win = app.runtime().window(win_id)?;
        let size_now = graph_series_symbol_size_pt(win.app().document(), "g-jfail")?;
        assert!((size_now - (initial_size_pt + 3.0)).abs() < 1e-6, "expected committed size {}, got {size_now}", initial_size_pt + 3.0);
        assert_eq!(win.app().session().undo_depth(), 1);
        assert!(win.app().session().is_dirty());
        assert!(!win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()));
    }
    assert!(app.status_banner().is_none(), "stale journal error banner should clear after successful retry");

    // Verify the recovered backend actually persisted the committed symbol size.
    let (recovered_session, _, _) = Session::open_with_recovery(handle.snapshot_backend()?, "r17-11-verify-1", 60_000, 200_000)?;
    let recovered_size = graph_series_symbol_size_pt(recovered_session.document(), "g-jfail")?;
    assert!((recovered_size - (initial_size_pt + 3.0)).abs() < 1e-6);

    // 3. Second nudge fails to journal, then recovers and commits immediately on Enter.
    for _ in 0..2 {
        let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.05, vec![key_press(egui::Key::ArrowUp)]);
    }
    handle.set_fail_writes(true);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.6, vec![]);
    {
        let win = app.runtime().window(win_id)?;
        assert_eq!(win.app().session().undo_depth(), 1);
        assert!(win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()));
    }
    handle.set_fail_writes(false);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.05, vec![key_press(egui::Key::Enter)]);
    wait_for_async_worker_settle(&ctx, &mut app, win_id, &count, &mut sim);
    {
        let win = app.runtime().window(win_id)?;
        let size_now = graph_series_symbol_size_pt(win.app().document(), "g-jfail")?;
        assert!((size_now - (initial_size_pt + 5.0)).abs() < 1e-6, "expected Enter-retried size {}, got {size_now}", initial_size_pt + 5.0);
        assert_eq!(win.app().session().undo_depth(), 2);
        assert!(!win.app().egui_views.trailing_studio.has_effective_pending_edit(win.app().document()));
    }
    Ok(())
}

#[test]
fn os_open_files_are_preserved_when_studio_edit_flush_fails_and_open_after_recovery() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb1971-os-open-requeue")?;
    let p1 = dir.child("first.curvebook");
    let p2 = dir.child("second.curvebook");
    let mut doc1 = ProjectDocument::new("First")?;
    doc1.add_data_sheet(DataSheet::new("d1", "First Table", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?))?)?;
    save_project_file(&p1, &doc1)?;
    save_project_file(&p2, &ProjectDocument::new("Second")?)?;

    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "xy-requeue", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false }))?;
    s.execute("table.setXCells", json!({ "sheet_id": "xy-requeue", "values": [1.0, 2.0, 3.0, 4.0] }))?;
    s.execute("table.setCells", json!({ "sheet_id": "xy-requeue", "rows": [[2.0], [4.0], [6.0], [8.0]] }))?;
    s.execute("graph.create", json!({ "sheet_id": "g-requeue", "data_sheet_id": "xy-requeue", "title": "Requeue Graph" }))?;
    let mut doc = s.document().clone();
    doc.select_in_navigator(&SheetId::from("g-requeue"))?;

    let (ctx, mut app, count, win_id, mut sim) = build_idle_app(Some(doc))?;
    let (backend, handle) = crate::common::ToggleableFailingJournalBackend::new(false);
    let (journal, _) = CrashRecoveryJournal::open_or_recover(backend, "cb1971-owner", 60_000, 1_000)?;
    {
        let win = app.runtime_mut().window_mut(win_id)?;
        win.attach_recovery_journal(journal);
        let _ = win.checkpoint_recovery_journal()?;
        win.app_mut().nav.inspector_open = true;
        win.app_mut().egui_views.trailing_collapsed_rail = false;
        win.app_mut().sync_views();
    }
    wait_for_async_worker_settle(&ctx, &mut app, win_id, &count, &mut sim);

    let key_press =
        |key: egui::Key| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    let spinner_pt =
        app.inspect_meta().find_by_widget_id("inspector.graph.symbol_size_pt").ok_or("missing inspector.graph.symbol_size_pt")?.clipped_rect.center();
    let _ = step_one(
        &ctx,
        &mut app,
        &count,
        &mut sim,
        0.016,
        vec![
            egui::Event::PointerMoved(spinner_pt),
            egui::Event::PointerButton { pos: spinner_pt, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos: spinner_pt, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
    );
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![]);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![key_press(egui::Key::Escape)]);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.016, vec![]);
    let _ = step_one(&ctx, &mut app, &count, &mut sim, 0.05, vec![key_press(egui::Key::ArrowUp)]);
    assert!(
        app.runtime().window(win_id)?.app().egui_views.trailing_studio.has_effective_pending_edit(app.runtime().window(win_id)?.app().document())
    );

    // Fail studio edit flush, then enqueue two OS open-file paths (`CB-1971`).
    handle.set_fail_writes(true);
    assert!(app.enqueue_os_open_file(p1.clone()));
    assert!(app.enqueue_os_open_file(p2.clone()));
    assert!(!app.drain_os_open_files(None), "blocked drain must return false without dropping queued paths");
    assert!(app.runtime().find_open_window_for_path(&p1).is_none());
    assert!(app.runtime().find_open_window_for_path(&p2).is_none());

    // Once the studio edit can flush, draining opens BOTH previously queued files!
    handle.set_fail_writes(false);
    assert!(app.drain_os_open_files(None), "subsequent drain must open re-queued OS paths");
    assert!(app.runtime().find_open_window_for_path(&p1).is_some(), "first re-queued file must open");
    assert!(app.runtime().find_open_window_for_path(&p2).is_some(), "second re-queued file must open");
    Ok(())
}

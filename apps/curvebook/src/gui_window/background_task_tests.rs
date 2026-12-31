use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use curvebook_engine::Session;
use curvebook_ui_egui::egui_shell::{DonorPickerTarget, PendingUiIntents};
use curvebook_ui_egui::interaction::ViewportMetrics;
use eframe::egui;
use serde_json::json;

use super::{
    BackgroundOffloadPolicy, PendingDonorLoad, background_offload_policy, background_offload_policy_for, busy_title_for_command,
    extract_offloadable_intent, test_dummy_active_task,
};
use crate::desktop_host::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};
use crate::gui_window::CurveBookNativeApp;

fn run_frame(ctx: &egui::Context, app: &mut CurveBookNativeApp) {
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 720.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| app.step_ui(ui));
    out.textures_delta.clear();
}

#[test]
fn offload_policy_admits_rollback_safe_compute_and_rejects_fs_writes() {
    assert_eq!(background_offload_policy("analysis.run"), BackgroundOffloadPolicy::CancellableCompute);
    assert_eq!(background_offload_policy("stats.run"), BackgroundOffloadPolicy::CancellableCompute);
    assert_eq!(background_offload_policy("project.recalculate"), BackgroundOffloadPolicy::CancellableCompute);
    assert_eq!(background_offload_policy("table.importCsv"), BackgroundOffloadPolicy::CancellableCompute);
    assert_eq!(background_offload_policy("table.simulateXy"), BackgroundOffloadPolicy::CancellableCompute);
    // Pitfall #26: filesystem-writing commands must never enter rollback-only async cancellation.
    assert_eq!(background_offload_policy("project.save"), BackgroundOffloadPolicy::Synchronous);
    assert_eq!(background_offload_policy("export.png"), BackgroundOffloadPolicy::Synchronous);
    assert_eq!(background_offload_policy("export.pdf"), BackgroundOffloadPolicy::Synchronous);
    assert_eq!(background_offload_policy("sheet.select"), BackgroundOffloadPolicy::Synchronous);
    // CB-1524: external-donor applyPipeline / applyStyleFrom offload to background worker; in-project stays sync.
    assert_eq!(background_offload_policy_for("sheet.applyPipeline", &json!({})), BackgroundOffloadPolicy::Synchronous);
    assert_eq!(
        background_offload_policy_for("sheet.applyPipeline", &json!({ "donor_path": "/tmp/donor.curvebook" })),
        BackgroundOffloadPolicy::CancellableCompute
    );
    assert_eq!(background_offload_policy_for("graph.applyStyleFrom", &json!({})), BackgroundOffloadPolicy::Synchronous);
    assert_eq!(
        background_offload_policy_for("graph.applyStyleFrom", &json!({ "donor_path": "/tmp/donor.curvebook" })),
        BackgroundOffloadPolicy::CancellableCompute
    );
}

#[test]
fn busy_titles_use_plain_english_labels() {
    assert_eq!(busy_title_for_command("analysis.run", &json!({ "kind": "nonlinear_fit" })), "Fitting curves…");
    assert_eq!(busy_title_for_command("analysis.run", &json!({ "kind": "unpaired_t" })), "Running analysis…");
    assert_eq!(busy_title_for_command("project.recalculate", &json!({})), "Recalculating workbook…");
    assert_eq!(busy_title_for_command("table.importCsv", &json!({})), "Importing data…");
}

#[test]
fn background_worker_completes_analysis_and_commits_result_sheet() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "ds-bg", "title": "Assay", "kind": "column", "cols": 2, "rows": 4 }))?;
    session.execute("table.setCells", json!({ "sheet_id": "ds-bg", "rows": [[10.0, 14.0], [11.0, 15.0], [12.0, 16.0], [13.0, 17.0]] }))?;

    let viewport = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window_with_session(session, viewport, false)?;
    let ctx = egui::Context::default();
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_async_background_tasks(true).with_busy_card_delay_ms(0);

    let mut intents = PendingUiIntents::default();
    intents.push(curvebook_ui_egui::egui_shell::UiIntent::EngineCommand {
        command_id: String::from("stats.run"),
        params: json!({ "source_sheet_id": "ds-bg", "sheet_id": "res-bg", "kind": "unpaired_t" }),
    });
    let (cmd_id, params, post) = extract_offloadable_intent(&intents, None).ok_or("expected offloadable intent")?;
    assert!(app.spawn_background_command(&ctx, win_id, cmd_id, params, post));
    assert!(app.has_active_background_task());

    let deadline = Instant::now() + Duration::from_secs(5);
    while app.has_active_background_task() && Instant::now() < deadline {
        run_frame(&ctx, &mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!app.has_active_background_task(), "background task should finish within 5s");
    let win = app.runtime.window(win_id)?;
    assert!(
        win.app().document().result_sheet(&curvebook_doc::SheetId::from("res-bg")).is_some(),
        "completed background stats.run must commit result sheet `res-bg`"
    );
    Ok(())
}

#[test]
fn cancelling_background_task_leaves_live_document_unchanged() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "ds-cancel", "title": "Assay", "kind": "column", "cols": 2, "rows": 4 }))?;
    session.execute("table.setCells", json!({ "sheet_id": "ds-cancel", "rows": [[1.0, 2.0], [2.0, 3.0], [3.0, 4.0], [4.0, 5.0]] }))?;

    let viewport = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window_with_session(session, viewport, false)?;
    let ctx = egui::Context::default();
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_async_background_tasks(true).with_busy_card_delay_ms(0);

    let before_results = app.runtime.window(win_id)?.app().document().result_sheets.len();
    assert!(app.spawn_background_command(
        &ctx,
        win_id,
        String::from("stats.run"),
        json!({ "source_sheet_id": "ds-cancel", "sheet_id": "res-cancel", "kind": "unpaired_t" }),
        PendingUiIntents::default(),
    ));
    assert!(app.cancel_active_background_task());
    run_frame(&ctx, &mut app);

    let deadline = Instant::now() + Duration::from_secs(5);
    while app.has_active_background_task() && Instant::now() < deadline {
        run_frame(&ctx, &mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!app.has_active_background_task());
    let after_results = app.runtime.window(win_id)?.app().document().result_sheets.len();
    assert_eq!(before_results, after_results, "cancelled background task must not mutate live document");
    Ok(())
}

#[test]
fn cb_1288_worker_session_skips_history_cloning_and_preserves_prior_undo_stack() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "ds-hist", "title": "Assay", "kind": "column", "cols": 2, "rows": 4 }))?;
    session.execute("table.setCells", json!({ "sheet_id": "ds-hist", "rows": [[10.0, 14.0], [11.0, 15.0], [12.0, 16.0], [13.0, 17.0]] }))?;
    session.execute("sheet.rename", json!({ "sheet_id": "ds-hist", "title": "Assay Renamed" }))?;
    assert_eq!(session.undo_depth(), 3);
    session.execute("edit.undo", json!({}))?;
    assert_eq!(session.undo_depth(), 2);
    assert_eq!(session.redo_depth(), 1);

    let worker_clone = session.clone_without_history();
    assert_eq!(worker_clone.undo_depth(), 0, "CB-1288: worker clone must not copy undo_stack");
    assert_eq!(worker_clone.redo_depth(), 0, "CB-1288: worker clone must not copy redo_stack");
    assert_eq!(worker_clone.session_id(), session.session_id());
    assert_eq!(worker_clone.is_dirty(), session.is_dirty());

    let viewport = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window_with_session(session, viewport, false)?;
    let ctx = egui::Context::default();
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_async_background_tasks(true).with_busy_card_delay_ms(0);

    assert!(app.spawn_background_command(
        &ctx,
        win_id,
        String::from("stats.run"),
        json!({ "source_sheet_id": "ds-hist", "sheet_id": "res-hist", "kind": "unpaired_t" }),
        PendingUiIntents::default(),
    ));
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.has_active_background_task() && Instant::now() < deadline {
        run_frame(&ctx, &mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!app.has_active_background_task());

    {
        let win = app.runtime.window(win_id)?;
        let live = win.app().session();
        assert!(live.document().result_sheet(&curvebook_doc::SheetId::from("res-hist")).is_some());
        assert_eq!(live.undo_depth(), 3, "CB-1288: prior 2 undo entries must remain plus 1 background entry");
        assert_eq!(live.redo_depth(), 0, "committing background mutation must clear redo_stack");
    }

    // Undo the background stats.run, then undo the prior table.setCells.
    app.runtime.window_mut(win_id)?.execute_and_journal("edit.undo", json!({}))?;
    assert!(app.runtime.window(win_id)?.app().document().result_sheet(&curvebook_doc::SheetId::from("res-hist")).is_none());
    assert_eq!(app.runtime.window(win_id)?.app().session().undo_depth(), 2);
    app.runtime.window_mut(win_id)?.execute_and_journal("edit.undo", json!({}))?;
    assert_eq!(app.runtime.window(win_id)?.app().session().undo_depth(), 1);
    Ok(())
}

#[test]
fn cb_1255_concurrent_mutation_discards_stale_worker_without_journaling() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_format::{CrashRecoveryJournal, DirectoryJournalBackend, JournalBackend as _};

    let temp_dir = std::env::temp_dir().join(format!("cb_1255_stale_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir)?;

    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "ds-1255", "title": "Assay", "kind": "column", "cols": 2, "rows": 4 }))?;
    session.execute("table.setCells", json!({ "sheet_id": "ds-1255", "rows": [[10.0, 14.0], [11.0, 15.0], [12.0, 16.0], [13.0, 17.0]] }))?;

    let viewport = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window_with_session(session, viewport, false)?;
    let backend = DirectoryJournalBackend::open_dir(&temp_dir)?;
    let (journal, _) = CrashRecoveryJournal::open_or_recover(backend, "cb-1255-test", 60_000, 1_000)?;
    rt.window_mut(win_id)?.attach_recovery_journal(journal);

    let ctx = egui::Context::default();
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_async_background_tasks(true).with_busy_card_delay_ms(0);

    assert!(app.spawn_background_command(
        &ctx,
        win_id,
        String::from("stats.run"),
        json!({ "source_sheet_id": "ds-1255", "sheet_id": "res-stale", "kind": "unpaired_t" }),
        PendingUiIntents::default(),
    ));

    // Mutate the live window concurrently while the worker is running.
    app.runtime.window_mut(win_id)?.execute_and_journal(
        "sheet.createData",
        json!({ "sheet_id": "ds-concurrent", "title": "Concurrent", "kind": "column", "cols": 1, "rows": 2 }),
    )?;

    let deadline = Instant::now() + Duration::from_secs(5);
    while app.has_active_background_task() && Instant::now() < deadline {
        run_frame(&ctx, &mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!app.has_active_background_task());

    {
        let win = app.runtime.window(win_id)?;
        assert!(
            win.app().document().data_sheet(&curvebook_doc::SheetId::from("ds-concurrent")).is_some(),
            "CB-1255: concurrent live edit must not be overwritten by stale worker"
        );
        assert!(
            win.app().document().result_sheet(&curvebook_doc::SheetId::from("res-stale")).is_none(),
            "CB-1255: stale worker result must not be committed after divergence"
        );
        let notice = win.app().canvas_dialogs.active_notice().ok_or("expected stale-result warning notice")?;
        assert!(notice.message.contains("changed") || notice.message.contains("stale"), "unexpected notice: {}", notice.message);
    }

    let wal_bytes = DirectoryJournalBackend::open_dir(&temp_dir)?.read_journal_bytes()?;
    let wal_text = String::from_utf8_lossy(&wal_bytes);
    assert!(!wal_text.contains("res-stale"), "CB-1255: stale background command must not be journaled: {wal_text}");

    drop(app);
    let _ = std::fs::remove_dir_all(&temp_dir);
    Ok(())
}

#[test]
fn cb_1255_mutating_intents_and_save_are_blocked_while_background_task_active() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "ds-guard", "title": "Assay", "kind": "column", "cols": 2, "rows": 4 }))?;
    session.execute("table.setCells", json!({ "sheet_id": "ds-guard", "rows": [[1.0, 2.0], [2.0, 3.0], [3.0, 4.0], [4.0, 5.0]] }))?;

    let viewport = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window_with_session(session, viewport, false)?;
    let ctx = egui::Context::default();
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_async_background_tasks(true).with_busy_card_delay_ms(0);

    assert!(app.spawn_background_command(
        &ctx,
        win_id,
        String::from("stats.run"),
        json!({ "source_sheet_id": "ds-guard", "sheet_id": "res-guard", "kind": "unpaired_t" }),
        PendingUiIntents::default(),
    ));

    // Attempt a mutating intent and a save command while background task is active.
    app.live.pending_intents.push(curvebook_ui_egui::egui_shell::UiIntent::EngineCommand {
        command_id: String::from("sheet.createData"),
        params: json!({ "sheet_id": "ds-blocked", "title": "Blocked", "kind": "column", "cols": 1, "rows": 1 }),
    });
    app.commit_pending_intents(&ctx, win_id, false);
    assert!(app.runtime.window(win_id)?.app().document().data_sheet(&curvebook_doc::SheetId::from("ds-blocked")).is_none());
    assert!(
        app.runtime.window(win_id)?.app().canvas_dialogs.active_notice().is_some_and(|n| n.message.contains("background operation")),
        "expected busy notice when mutating intent is blocked"
    );
    assert!(!app.execute_menu_command_with_params(Some(&ctx), win_id, "project.save", &json!({})));

    let deadline = Instant::now() + Duration::from_secs(5);
    while app.has_active_background_task() && Instant::now() < deadline {
        run_frame(&ctx, &mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!app.has_active_background_task());
    assert!(app.runtime.window(win_id)?.app().document().result_sheet(&curvebook_doc::SheetId::from("res-guard")).is_some());
    Ok(())
}

#[test]
fn poll_background_task_records_import_warnings_for_offloaded_import() -> Result<(), Box<dyn std::error::Error>> {
    let viewport = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window_with_session(Session::new(), viewport, false)?;
    let ctx = egui::Context::default();
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_async_background_tasks(true).with_busy_card_delay_ms(0);

    // XY CSV with temporal X dates produces non-fatal import warnings (`collect_xy_temporal_x_warnings`).
    assert!(app.spawn_background_command(
        &ctx,
        win_id,
        String::from("table.importCsv"),
        json!({
            "sheet_id": "ds-warn",
            "title": "assay.csv",
            "archetype": "xy",
            "csv": "Date,Y\n2025-01-01,10\n2025-01-02,20\n"
        }),
        PendingUiIntents::default(),
    ));

    let deadline = Instant::now() + Duration::from_secs(5);
    while app.has_active_background_task() && Instant::now() < deadline {
        run_frame(&ctx, &mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!app.has_active_background_task());
    let win = app.runtime.window(win_id)?;
    assert!(win.app().document().data_sheet(&curvebook_doc::SheetId::from("ds-warn")).is_some());
    assert!(!win.app().import_warnings.warnings.is_empty(), "background-offloaded table.importCsv must surface non-fatal import warnings");
    Ok(())
}

#[test]
fn closing_owning_window_cancels_active_task_and_pending_donor_load_for_other_windows() -> Result<(), Box<dyn std::error::Error>> {
    let viewport = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let w1 = rt.open_window_with_session(Session::new(), viewport, false)?;
    let mut s2 = Session::new();
    s2.execute("sheet.createData", json!({ "sheet_id": "ds-w2", "title": "W2", "kind": "column", "cols": 2, "rows": 4 }))?;
    s2.execute("table.setCells", json!({ "sheet_id": "ds-w2", "rows": [[1.0, 2.0], [2.0, 3.0], [3.0, 4.0], [4.0, 5.0]] }))?;
    let w2 = rt.open_window_with_session(s2, viewport, false)?;
    let ctx = egui::Context::default();
    let mut app = CurveBookNativeApp::new(rt, w1, None).with_async_background_tasks(true).with_busy_card_delay_ms(0);

    // Attach both an active task and a pending donor load owned by w1.
    let (dummy_task, _keep_tx) = test_dummy_active_task(w1);
    let task_cancel = Arc::clone(&dummy_task.cancel_flag);
    app.background.active = Some(dummy_task);

    let (_donor_tx, donor_rx) = std::sync::mpsc::channel();
    let donor_cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    app.background.pending_donor_load = Some(PendingDonorLoad {
        window_id: w1,
        target: DonorPickerTarget::ApplyPipeline,
        path: String::from("/lab/donor.curvebook"),
        cancel_flag: Arc::clone(&donor_cancel),
        rx: donor_rx,
        join_handle: None,
    });

    // Closing w1 must cancel & clear both background slots immediately so w2 is unblocked.
    let close_out = app.runtime.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w1, force: true })?;
    app.apply_close_outcome(Some(&ctx), &close_out);

    assert!(task_cancel.load(Ordering::Relaxed), "closing w1 must set ActiveBackgroundTask cancel_flag");
    assert!(donor_cancel.load(Ordering::Relaxed), "closing w1 must set PendingDonorLoad cancel_flag");
    assert!(!app.has_active_background_task(), "closing w1 must clear self.background.active");
    assert!(app.background.pending_donor_load.is_none(), "closing w1 must clear self.background.pending_donor_load");

    // Window 2 can now spawn a background command immediately.
    assert!(app.spawn_background_command(
        &ctx,
        w2,
        String::from("stats.run"),
        json!({ "source_sheet_id": "ds-w2", "sheet_id": "res-w2", "kind": "unpaired_t" }),
        PendingUiIntents::default(),
    ));
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.has_active_background_task() && Instant::now() < deadline {
        run_frame(&ctx, &mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(app.runtime.window(w2)?.app().document().result_sheet(&curvebook_doc::SheetId::from("res-w2")).is_some());
    Ok(())
}

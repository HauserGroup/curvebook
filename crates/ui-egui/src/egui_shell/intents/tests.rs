use super::{PendingUiIntents, UiIntent};
use crate::UiApp;
use serde_json::json;

#[test]
fn pending_intents_discard_on_multi_pass_and_commit_once_when_settled() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    let mut intents = PendingUiIntents::new();
    let create_params = json!({"sheet_id": "d-1", "title": "Committed Test", "kind": "column", "auto_graph": false});
    intents.push_engine("sheet.createData", create_params.clone());
    let discarded = intents.commit_if_settled(&mut app, true)?;
    assert!(discarded.is_empty());
    // Pass-0 intents stay buffered across discarded passes until the frame settles (`R15-GUI-05`).
    assert_eq!(intents.len(), 1);
    assert_eq!(app.document().total_sheet_count(), 0);

    // Re-running on pass 1 and merging the identical intent deduplicates cleanly.
    let mut pass1 = PendingUiIntents::new();
    pass1.push_engine("sheet.createData", create_params);
    intents.merge_pass(pass1);
    assert_eq!(intents.len(), 1);

    let committed = intents.commit_if_settled(&mut app, false)?;
    assert_eq!(committed.len(), 1);
    assert!(intents.is_empty());
    assert_eq!(app.document().total_sheet_count(), 1);
    assert_eq!(app.session().undo_depth(), 1);
    Ok(())
}

#[test]
fn pending_intents_route_grid_and_dialog_actions_once_settled() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    let sid = curvebook_doc::SheetId::new("d1");
    let mut intents = PendingUiIntents::new();
    intents.push(UiIntent::SelectGridCell { sheet_id: Some(sid.clone()), coord: curvebook_tools::GridCellCoord::new(2, 1, 0) });
    intents.push(UiIntent::SetRowTitlesCollapsed { collapsed: true });
    let outcomes = intents.commit_if_settled(&mut app, false)?;
    assert_eq!(outcomes.len(), 2);
    assert_eq!(app.grid.active_cell_for_sheet(&sid), Some(curvebook_tools::GridCellCoord::new(2, 1, 0)));
    assert_eq!(app.focus_widget_id.as_deref(), Some("grid.cell.2.1.0"));
    assert_eq!(app.grid.row_titles_collapsed_override, Some(true));
    Ok(())
}

#[test]
fn place_selected_onto_new_layout_over_64_warns_user_with_placed_and_skipped_counts() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{DataSheet, GraphSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_engine::Session;

    let mut doc = ProjectDocument::new("Batch Layout Cap").unwrap();
    let ds = DataSheet::new("xy-1", "Data", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).unwrap())).unwrap();
    let mut graph_ids = Vec::with_capacity(70);
    let mut graphs = Vec::with_capacity(70);
    for i in 0..70 {
        let gid = SheetId::new(format!("g-{i}"));
        let gs = GraphSheet::new_uninitialized_for_data(gid.clone(), &ds).unwrap();
        graph_ids.push(gid);
        graphs.push(gs);
    }
    doc.add_data_sheet(ds).unwrap();
    for gs in graphs {
        doc.add_graph_sheet(gs).unwrap();
    }
    let mut app = UiApp::from_session(Session::from_document(doc));
    let mut intents = PendingUiIntents::new();
    intents.push(UiIntent::PlaceSelectedOntoNewLayout { graph_ids });
    let outcomes = intents.commit_if_settled(&mut app, false)?;
    assert_eq!(outcomes.len(), 1);

    let banner = app.canvas_dialogs.status_banner.as_deref().expect("overflow placement must warn user");
    assert!(banner.contains("64/70") && banner.contains("6 skipped"), "banner was: {banner}");
    let layout = app.document().layout_sheets.last().expect("created layout");
    assert_eq!(layout.spec.items.len(), 64);
    Ok(())
}

#[test]
fn batch_error_summary_carries_remediation_and_localized_extra_count() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    let _ = app.execute_command("sheet.createData", json!({ "sheet_id": "ds-err", "title": "Data", "kind": "column", "auto_graph": false }))?;

    // 1. Single failing command with remediation: no "more" suffix, remediation preserved.
    let mut single = PendingUiIntents::new();
    single.push_engine("sheet.rename", json!({ "sheet_id": "ds-err", "title": "   " }));
    let batch1 = single.commit_all_if_settled(&mut app, false);
    assert_eq!(batch1.error_count(), 1);
    let msg1 = app.canvas_dialogs.status_banner.as_deref().ok_or("expected single-error banner")?;
    assert!(msg1.contains("title") && !msg1.contains("more"), "unexpected single-error banner: {msg1}");
    assert_eq!(app.canvas_dialogs.status_banner_remediation.as_deref(), Some("Provide a non-empty sheet title."));

    // 2. Two failing commands in English: appends "(and 1 more)" and keeps first remediation.
    let mut pair = PendingUiIntents::new();
    pair.push_engine("sheet.rename", json!({ "sheet_id": "ds-err", "title": "   " }));
    pair.push_engine("project.open", json!({}));
    let batch2 = pair.commit_all_if_settled(&mut app, false);
    assert_eq!(batch2.error_count(), 2);
    let msg2 = app.canvas_dialogs.status_banner.as_deref().ok_or("expected 2-error banner")?;
    assert!(msg2.ends_with("(and 1 more)"), "expected '(and 1 more)' suffix, got: {msg2}");
    assert_eq!(app.canvas_dialogs.status_banner_remediation.as_deref(), Some("Provide a non-empty sheet title."));

    // 3. Three failing commands in German: uses localized "(+2 weitere)" suffix.
    app.locale = String::from("de");
    let mut triple = PendingUiIntents::new();
    triple.push_engine("sheet.rename", json!({ "sheet_id": "ds-err", "title": "   " }));
    triple.push_engine("project.open", json!({}));
    triple.push_engine("sheet.delete", json!({ "sheet_id": "missing-sheet" }));
    let batch3 = triple.commit_all_if_settled(&mut app, false);
    assert_eq!(batch3.error_count(), 3);
    let msg3 = app.canvas_dialogs.status_banner.as_deref().ok_or("expected 3-error banner")?;
    assert!(msg3.ends_with("(+2 weitere)"), "expected localized '(+2 weitere)' suffix, got: {msg3}");
    assert_eq!(app.canvas_dialogs.status_banner_remediation.as_deref(), Some("Provide a non-empty sheet title."));

    // 4. DismissStatusBanner clears both message and remediation.
    let mut dismiss = PendingUiIntents::new();
    dismiss.push(UiIntent::DismissStatusBanner);
    let _ = dismiss.commit_all_if_settled(&mut app, false);
    assert!(app.canvas_dialogs.status_banner.is_none());
    assert!(app.canvas_dialogs.status_banner_remediation.is_none());
    Ok(())
}

#[test]
fn ui_intent_exec_deduplicates_across_passes_and_commits_typed() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_engine::EngineCommand;
    use curvebook_engine::cmd::{sheet, table};

    let mut app = UiApp::new();
    let create_cmd = EngineCommand::SheetCreateData(sheet::CreateDataParams {
        sheet_id: Some(String::from("typed-1")),
        title: Some(String::from("Typed Sheet")),
        kind: Some(String::from("column")),
        rows: Some(3),
        cols: Some(1),
        auto_graph: Some(false),
        ..Default::default()
    });
    let mut pass0 = PendingUiIntents::new();
    pass0.push_exec(create_cmd.clone());
    let mut pass1 = PendingUiIntents::new();
    pass1.push_exec(create_cmd);
    pass0.merge_pass(pass1);
    assert_eq!(pass0.len(), 1, "identical UiIntent::Exec must deduplicate across layout passes");

    // Discarded pass keeps intent buffered without mutating.
    let discarded = pass0.commit_if_settled(&mut app, true)?;
    assert!(discarded.is_empty());
    assert_eq!(pass0.len(), 1);
    assert_eq!(app.document().total_sheet_count(), 0);

    // Settled pass commits via UiApp::execute_typed.
    let outcomes = pass0.commit_if_settled(&mut app, false)?;
    assert_eq!(outcomes.len(), 1);
    assert_eq!(app.document().total_sheet_count(), 1);
    assert_eq!(app.mutation_seq(), 1);

    // commit_engine_intents_on_session also executes UiIntent::Exec directly on Session.
    let mut cell_intents = PendingUiIntents::new();
    cell_intents.push_exec(EngineCommand::TableSetCell(table::SetCellParams {
        sheet_id: String::from("typed-1"),
        coord: table::CoordInput { coord: None, row: Some(0), col: Some(0), subcol: None },
        cell: table::CellPayloadFields { value: json!(42.5), decimal_separator: None, parse_asterisk_exclusion: None, excluded: None },
    }));
    let direct_outcomes = cell_intents.commit_engine_intents_on_session(app.session_mut(), false)?;
    assert_eq!(direct_outcomes.len(), 1);
    assert_eq!(
        app.document()
            .data_sheet(&curvebook_doc::SheetId::new("typed-1"))
            .and_then(|ds| ds.cell(curvebook_doc::CellCoord::new(0, 0, 0)))
            .and_then(|c| c.active_number()),
        Some(42.5)
    );
    Ok(())
}

#[test]
fn shared_shell_executors_and_modal_commits_match_control_parity() -> Result<(), Box<dyn std::error::Error>> {
    use crate::control_io::{dispatch_ui_command, host_routing::commit_active_modal_dialog};
    use crate::dialogs_canvas::ActiveDialog;
    use crate::theme::UiThemeMode;
    use curvebook_palette::CanvasPreviewFilter;

    let mut app = UiApp::new();
    let created = app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-p", "title": "Parity", "kind": "column", "cols": 2, "rows": 3, "auto_family": false }),
    )?;
    let ds_id = curvebook_doc::SheetId::new(created.payload["sheet_id"].as_str().ok_or("missing ds-p")?);

    // 1. Shared theme / locale / previewFilter / brush executors match control_io JSON parity.
    let mut intents = PendingUiIntents::new();
    intents.push(UiIntent::SetTheme(UiThemeMode::Dark));
    intents.push(UiIntent::SetLocale(String::from("de")));
    intents.push(UiIntent::SetPreviewFilter { filter: CanvasPreviewFilter::Deuteranopia });
    intents.push(UiIntent::BrushPoint { sheet_id: ds_id.clone(), coord: curvebook_tools::GridCellCoord::new(1, 0, 0) });
    let _ = intents.commit_if_settled(&mut app, false)?;
    assert_eq!(app.theme.mode, UiThemeMode::Dark);
    assert_eq!(app.locale, "de");
    assert_eq!(app.preview_filter, CanvasPreviewFilter::Deuteranopia);
    assert_eq!(app.brushed_cell.as_ref().map(|b| (b.sheet_id.as_str(), b.row)), Some(("ds-p", 1)));

    let theme_res = dispatch_ui_command(&mut app, "ui.theme.set", &json!({ "mode": "light" }))?.ok_or("theme res")?;
    assert_eq!(theme_res["mode"], json!("light"));
    let clear_res = dispatch_ui_command(&mut app, "ui.brush.point", &json!({ "clear": true }))?.ok_or("brush clear res")?;
    assert_eq!(clear_res["brushed_cell"], serde_json::Value::Null);
    assert!(app.brushed_cell.is_none());

    // 2. Modal commits route through dialog_actions with exact UiEventOutcome.action parity.
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_create_graph(&doc, Some(&ds_id)));
    let out_graph = commit_active_modal_dialog(&mut app)?;
    assert_eq!(out_graph.action, "dialog.create_graph_committed");
    assert_eq!(out_graph.command_id.as_deref(), Some("graph.create"));
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::None));

    let doc = app.document().clone();
    app.canvas_dialogs.open_checkpoints(&doc);
    app.canvas_dialogs.checkpoints.name_draft = String::from("CP-Parity");
    let out_cp = commit_active_modal_dialog(&mut app)?;
    assert_eq!(out_cp.action, "dialog.checkpoint_created");
    assert_eq!(out_cp.command_id.as_deref(), Some("project.createCheckpoint"));
    assert_eq!(app.document().checkpoints.len(), 1);

    app.canvas_dialogs.active_dialog = ActiveDialog::About;
    let out_about = commit_active_modal_dialog(&mut app)?;
    assert_eq!(out_about.action, "dialog.closed");
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::None));
    Ok(())
}

#[test]
fn incremental_wal_batch_classification_commit_and_journal_rollback() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_format::{CrashRecoveryJournal, FormatError, JournalBackend, JournalLockLease, MemoryJournalBackend};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    struct CountingBackend {
        inner: MemoryJournalBackend,
        fail_append: Arc<AtomicBool>,
        appends: Arc<AtomicUsize>,
        snapshots: Arc<AtomicUsize>,
    }

    impl JournalBackend for CountingBackend {
        fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.acquire_lease(lease, now_epoch_ms)
        }
        fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError> {
            self.inner.renew_lease(lease, now_epoch_ms)
        }
        fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError> {
            self.inner.release_lease(owner_id)
        }
        fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.read_lease()
        }
        fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
            self.snapshots.fetch_add(1, Ordering::AcqRel);
            self.inner.write_snapshot_atomic(bytes)
        }
        fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), FormatError> {
            self.snapshots.fetch_add(1, Ordering::AcqRel);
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
            if self.fail_append.load(Ordering::Acquire) {
                return Err(FormatError::Io(String::from("injected append failure")));
            }
            self.appends.fetch_add(1, Ordering::AcqRel);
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

    // 1. Classification checks.
    let mut pure_ui = PendingUiIntents::new();
    pure_ui.push(UiIntent::SelectGridCell { sheet_id: None, coord: curvebook_tools::GridCellCoord::new(0, 0, 0) });
    pure_ui.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    assert!(!pure_ui.may_mutate_session());
    assert!(!pure_ui.is_single_replayable_engine_batch());

    let mut single_edit = PendingUiIntents::new();
    single_edit.push(UiIntent::SelectGridCell { sheet_id: None, coord: curvebook_tools::GridCellCoord::new(0, 0, 0) });
    single_edit.push_engine("table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "value": 7.5 }));
    assert!(single_edit.may_mutate_session());
    assert!(single_edit.is_single_replayable_engine_batch());

    let mut undo_batch = PendingUiIntents::new();
    undo_batch.push_engine("edit.undo", json!({}));
    assert!(undo_batch.may_mutate_session());
    assert!(!undo_batch.is_single_replayable_engine_batch());

    let mut save_batch = PendingUiIntents::new();
    save_batch.push_engine("project.save", json!({ "path": "out.curvebook" }));
    assert!(!save_batch.is_single_replayable_engine_batch());

    let mut two_edits = PendingUiIntents::new();
    two_edits.push_engine("table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "value": 1.0 }));
    two_edits.push_engine("table.setCell", json!({ "sheet_id": "ds-1", "row": 1, "col": 0, "value": 2.0 }));
    assert!(!two_edits.is_single_replayable_engine_batch());

    // 2. Incremental WAL commit appends without checkpointing.
    let mut app = UiApp::new();
    let _ = app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "cols": 1, "rows": 3 }))?;
    let fail_append = Arc::new(AtomicBool::new(false));
    let appends = Arc::new(AtomicUsize::new(0));
    let snapshots = Arc::new(AtomicUsize::new(0));
    let backend = CountingBackend {
        inner: MemoryJournalBackend::new(),
        fail_append: Arc::clone(&fail_append),
        appends: Arc::clone(&appends),
        snapshots: Arc::clone(&snapshots),
    };
    let (mut journal, _) = CrashRecoveryJournal::open_or_recover(backend, "test-inc", 60_000, 1_000)?;
    app.session().checkpoint_journal(&mut journal)?;
    assert_eq!(snapshots.load(Ordering::Acquire), 1);
    let mut journal_slot = Some(journal);

    let committed = single_edit.commit_single_replayable_with_journal(&mut app, &mut journal_slot)?;
    assert_eq!(committed.mutated_command_id.as_deref(), Some("table.setCell"));
    assert_eq!(committed.batch.error_count(), 0);
    assert_eq!(appends.load(Ordering::Acquire), 1);
    assert_eq!(snapshots.load(Ordering::Acquire), 1, "incremental WAL must not trigger full checkpoint");
    assert!(journal_slot.is_some());

    // 3. Engine command failure returns Ok(batch) (not Err), leaves journal untouched, and skips CloseAllModals.
    app.canvas_dialogs.active_dialog = crate::dialogs_canvas::ActiveDialog::About;
    let mut bad_cmd = PendingUiIntents::new();
    bad_cmd.push_engine("sheet.rename", json!({ "sheet_id": "ds-1", "title": "   " }));
    bad_cmd.push(UiIntent::CloseAllModals);
    let err_commit = bad_cmd.commit_single_replayable_with_journal(&mut app, &mut journal_slot)?;
    assert!(err_commit.mutated_command_id.is_none());
    assert_eq!(err_commit.batch.error_count(), 1);
    assert_eq!(appends.load(Ordering::Acquire), 1);
    assert_eq!(app.canvas_dialogs.active_dialog, crate::dialogs_canvas::ActiveDialog::About);

    // 4. Journal append failure rolls back both the engine mutation and preceding pure-UI intent.
    fail_append.store(true, Ordering::Release);
    let seq_before = app.mutation_seq();
    let prev_focus = app.focus_widget_id.clone();
    let mut failing_edit = PendingUiIntents::new();
    failing_edit.push(UiIntent::SelectGridCell { sheet_id: None, coord: curvebook_tools::GridCellCoord::new(2, 0, 0) });
    failing_edit.push_engine("table.setCell", json!({ "sheet_id": "ds-1", "row": 2, "col": 0, "value": 99.0 }));
    let err = failing_edit.commit_single_replayable_with_journal(&mut app, &mut journal_slot).expect_err("journal failure must return Err");
    assert!(err.contains("injected append failure"));
    assert!(journal_slot.is_some(), "journal must be restored after error");
    assert_eq!(app.mutation_seq(), seq_before);
    assert_eq!(app.focus_widget_id, prev_focus);
    let ds = app.document().data_sheet(&curvebook_doc::SheetId::new("ds-1")).ok_or("missing ds-1")?;
    assert_eq!(ds.cell(curvebook_doc::CellCoord::new(2, 0, 0)).and_then(|c| c.active_number()), None);
    Ok(())
}

#[test]
fn single_pane_canvas_pan_clamps_stored_overshoot() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    app.split.enabled = false;
    app.egui_views.canvas_view.last_max_pan_pt = Some([100.0, 80.0]);
    let mut batch = PendingUiIntents::new();
    batch.push(UiIntent::CanvasPanDelta { secondary: false, delta_x: 500.0, delta_y: -400.0 });
    let _ = batch.commit_all_if_settled(&mut app, false);
    assert_eq!(app.canvas_dialogs.pan_zoom.pan_pt, [100.0, -80.0]);
    assert_eq!(app.canvas_dialogs.canvas.pan_pt.x, 100.0);
    assert_eq!(app.canvas_dialogs.canvas.pan_pt.y, -80.0);

    // Panning back immediately moves off the edge with zero dead-zone overshoot.
    let mut back = PendingUiIntents::new();
    back.push(UiIntent::CanvasPanDelta { secondary: false, delta_x: -10.0, delta_y: 15.0 });
    let _ = back.commit_all_if_settled(&mut app, false);
    assert_eq!(app.canvas_dialogs.pan_zoom.pan_pt, [90.0, -65.0]);
    Ok(())
}

#[test]
fn replace_all_preserves_excluded_cells_and_locale_decimal_separator() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    app.locale_preset = crate::i18n::LocalePreset::comma_semicolon("de");
    let _ = app.execute_command("sheet.createData", json!({ "sheet_id": "ds-fr", "title": "FR", "kind": "column", "cols": 1, "rows": 2 }))?;
    let _ = app.execute_command(
        "table.setCells",
        json!({
            "sheet_id": "ds-fr",
            "edits": [
                { "row": 0, "col": 0, "value": 10.0, "excluded": true },
                { "row": 1, "col": 0, "value": 10.0, "excluded": false }
            ]
        }),
    )?;
    let mut batch = PendingUiIntents::new();
    batch.push(UiIntent::ExecuteFindReplace {
        replace_all: true,
        find_query: String::from("10"),
        replace_with: String::from("3,5"),
        match_case: false,
        match_entire_cell: true,
    });
    let res = batch.commit_all_if_settled(&mut app, false);
    assert_eq!(res.error_count(), 0);
    let ds = app.document().data_sheet(&curvebook_doc::SheetId::new("ds-fr")).ok_or("missing ds-fr")?;
    let c0 = ds.cell(curvebook_doc::CellCoord::new(0, 0, 0)).ok_or("c0")?;
    let c1 = ds.cell(curvebook_doc::CellCoord::new(1, 0, 0)).ok_or("c1")?;
    assert!(c0.excluded, "Replace All must preserve excluded flag");
    assert_eq!(c0.value, curvebook_doc::CellValue::Number(3.5));
    assert!(!c1.excluded);
    assert_eq!(c1.value, curvebook_doc::CellValue::Number(3.5));
    Ok(())
}

#[test]
fn history_navigation_keeps_cursor_on_error_and_closes_overlays_on_success() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    let _ = app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "title": "One", "kind": "column", "cols": 1, "rows": 1 }))?;
    let _ = app.execute_command("sheet.createData", json!({ "sheet_id": "ds-2", "title": "Two", "kind": "column", "cols": 1, "rows": 1 }))?;
    app.egui_views.active_sheet_history = vec![curvebook_doc::SheetId::new("ds-1"), curvebook_doc::SheetId::new("ds-2")];
    app.egui_views.history_cursor = 1;
    app.nav.gallery.open = true;
    app.nav.welcome.open = true;
    app.egui_views.launcher_open = true;

    // Back to existing ds-1 succeeds and clears overlays.
    let mut back_ok = PendingUiIntents::new();
    back_ok.push(UiIntent::HistoryBack);
    let out_ok = back_ok.commit_all_if_settled(&mut app, false);
    assert_eq!(out_ok.error_count(), 0);
    assert_eq!(app.egui_views.history_cursor, 0);
    assert!(!app.nav.gallery.open && !app.nav.welcome.open && !app.egui_views.launcher_open);

    // Back to a missing/deleted sheet fails and keeps history cursor anchored on the current sheet (`ds-2`).
    let _ = app.execute_command("sheet.select", json!({ "sheet_id": "ds-2" }))?;
    app.egui_views.active_sheet_history =
        vec![curvebook_doc::SheetId::new("ds-1"), curvebook_doc::SheetId::new("ds-deleted"), curvebook_doc::SheetId::new("ds-2")];
    app.egui_views.history_cursor = 2;
    let mut back_err = PendingUiIntents::new();
    back_err.push(UiIntent::HistoryBack);
    let out_err = back_err.commit_all_if_settled(&mut app, false);
    assert_eq!(out_err.error_count(), 1);
    assert_eq!(app.egui_views.active_sheet_history.get(app.egui_views.history_cursor), Some(&curvebook_doc::SheetId::new("ds-2")));
    Ok(())
}

#[test]
fn atomic_batch_rolls_back_app_about_and_rejects_removed_export_figure_alias() -> Result<(), Box<dyn std::error::Error>> {
    use crate::control_io::{handle_control_line, host_routing::is_read_only_ui_command};

    assert!(!is_read_only_ui_command("ui.export.figure"));
    assert!(is_read_only_ui_command("ui.export.figure.open"));

    let mut app = UiApp::new();
    let line = serde_json::to_string(&json!({
        "id": 1,
        "method": "command.batch",
        "params": {
            "atomic": true,
            "commands": [
                { "command_id": "app.about", "params": {} },
                { "command_id": "sheet.select", "params": { "sheet_id": "nonexistent-sheet" } }
            ]
        }
    }))?;
    let resp = handle_control_line(&mut app, &line);
    assert!(resp.contains("\"rolled_back\":true"), "expected rolled_back:true in {resp}");
    assert_eq!(app.canvas_dialogs.active_dialog, crate::dialogs_canvas::ActiveDialog::None);
    Ok(())
}

#[test]
fn role_change_reads_text_in_the_active_locale() -> Result<(), Box<dyn std::error::Error>> {
    for (locale_preset, typed, expected) in [
        (crate::i18n::LocalePreset::comma_semicolon("de"), "2,5", 2.5),
        (crate::i18n::LocalePreset::comma_semicolon("de"), "1.500", 1500.0),
        (crate::i18n::LocalePreset::for_locale("en"), "1.500", 1.5),
    ] {
        let mut app = UiApp::new();
        app.locale_preset = locale_preset;
        let id = curvebook_doc::SheetId::new("mv");
        let mut intents = PendingUiIntents::new();
        intents.push_engine("sheet.createData", json!({"sheet_id": "mv", "kind": "multiple_variables", "cols": 1, "rows": 2, "auto_graph": false}));
        intents.push_variable_role(&id, 0, "categorical", app.locale_preset.decimal_separator);
        intents.push_engine("table.setCell", json!({"sheet_id": "mv", "row": 0, "col": 0, "value": typed}));
        intents.push_variable_role(&id, 0, "continuous", app.locale_preset.decimal_separator);
        intents.commit_if_settled(&mut app, false)?;
        let sheet = app.document().data_sheet(&id).ok_or("sheet")?;
        let value = sheet.cell(curvebook_doc::CellCoord::new(0, 0, 0)).and_then(curvebook_doc::Cell::active_number);
        assert_eq!(value, Some(expected), "{typed}");
    }
    Ok(())
}

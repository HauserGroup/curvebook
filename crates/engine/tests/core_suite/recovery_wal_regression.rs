use crate::prelude::*;
use std::fs;

use curvebook_format::{DirectoryJournalBackend, JOURNAL_FILE_NAME, MemoryJournalBackend};

fn col_values(session: &Session, sheet_id: &str, col_idx: usize, rows: usize) -> Result<Vec<Option<f64>>, Box<dyn std::error::Error>> {
    let ds = session.document().data_sheet(&SheetId::new(sheet_id)).ok_or_else(|| format!("missing data sheet `{sheet_id}`"))?;
    let mut out = Vec::with_capacity(rows);
    for row in 0..rows {
        let cell = ds.cell(CellCoord::new(row, col_idx, 0));
        out.push(cell.and_then(|c| c.active_number()));
    }
    Ok(out)
}

#[test]
fn r1_s07_06a_recovery_after_checkpoint_then_undo_and_redo_matches_live() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Set 10 -> Set 42 -> checkpoint -> edit.undo -> abandon -> recover must see 10 (undone state).
    let (mut live, mut journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "s07-06a-live", 5_000, 1_000)?;
    live.execute_and_record(
        &mut journal,
        "sheet.createData",
        json!({ "sheet_id": "d1", "title": "UndoTable", "kind": "column", "cols": 2, "rows": 4 }),
    )?;
    live.execute_and_record(&mut journal, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 }))?;
    live.execute_and_record(&mut journal, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 42.0 }))?;
    live.checkpoint_journal(&mut journal)?;
    live.execute_and_record(&mut journal, "edit.undo", json!({}))?;
    assert_eq!(col_values(&live, "d1", 0, 1)?, vec![Some(10.0)]);

    let crashed_backend = journal.abandon();
    let (mut recovered, mut rec_journal, report) = Session::open_with_recovery(crashed_backend, "s07-06a-rec", 5_000, 7_000)?;
    assert_eq!(col_values(&recovered, "d1", 0, 1)?, col_values(&live, "d1", 0, 1)?);
    assert!(report.recovered_commands.is_empty());

    // 2. Subsequent edit + undo WITHOUT prior checkpoint + redo + new edit must also match after second crash.
    recovered.execute_and_record(&mut rec_journal, "table.setCell", json!({ "sheet_id": "d1", "row": 1, "col": 0, "value": 55.0 }))?;
    recovered.execute_and_record(&mut rec_journal, "edit.undo", json!({}))?;
    recovered.execute_and_record(&mut rec_journal, "edit.redo", json!({}))?;
    recovered.execute_and_record(&mut rec_journal, "table.setCell", json!({ "sheet_id": "d1", "row": 2, "col": 0, "value": 77.5 }))?;
    let expected = col_values(&recovered, "d1", 0, 3)?;
    assert_eq!(expected, vec![Some(10.0), Some(55.0), Some(77.5)]);

    let crashed_again = rec_journal.abandon();
    let (recovered_two, _, _) = Session::open_with_recovery(crashed_again, "s07-06a-rec2", 5_000, 13_000)?;
    assert_eq!(col_values(&recovered_two, "d1", 0, 3)?, expected);
    Ok(())
}

#[test]
fn r1_s07_06b_recovery_never_rereads_mutated_or_deleted_external_files() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::try_new("s07-06b-csv")?;
    let csv_path = dir.path.join("plate.csv");
    fs::write(&csv_path, "1,10\n2,20\n3,30\n")?;

    // 1. table.importCsv followed by overwriting external plate.csv before recovery.
    let (mut live, mut journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "csv-1", 5_000, 1_000)?;
    live.execute_and_record(
        &mut journal,
        "sheet.createData",
        json!({ "sheet_id": "plate", "title": "Plate", "kind": "column", "cols": 2, "rows": 4 }),
    )?;
    live.execute_and_record(&mut journal, "table.importCsv", json!({ "sheet_id": "plate", "path": csv_path.to_string_lossy(), "link": true }))?;
    // Also exercise unlinked table.importCsv creating a new sheet directly from an external path.
    live.execute_and_record(
        &mut journal,
        "table.importCsv",
        json!({ "sheet_id": "plate-new", "archetype": "column", "has_header": false, "path": csv_path.to_string_lossy() }),
    )?;
    live.execute_and_record(
        &mut journal,
        "sheet.createData",
        json!({ "sheet_id": "notes", "title": "Followup", "kind": "column", "cols": 1, "rows": 2 }),
    )?;
    live.execute_and_record(&mut journal, "table.setCell", json!({ "sheet_id": "notes", "row": 0, "col": 0, "value": 88.0 }))?;

    let expected_plate = col_values(&live, "plate", 1, 3)?;
    assert_eq!(expected_plate, vec![Some(10.0), Some(20.0), Some(30.0)]);
    assert_eq!(col_values(&live, "plate-new", 1, 3)?, expected_plate);

    // Instrument mutates plate.csv on disk after live import, then process crashes.
    fs::write(&csv_path, "9,999\n9,999\n9,999\n")?;
    let crashed = journal.abandon();
    let (mut rec1, mut j1, _) = Session::open_with_recovery(crashed, "csv-2", 5_000, 7_000)?;
    assert_eq!(col_values(&rec1, "plate", 1, 3)?, expected_plate);
    assert_eq!(col_values(&rec1, "plate-new", 1, 3)?, expected_plate);
    assert_eq!(col_values(&rec1, "notes", 0, 1)?, vec![Some(88.0)]);

    // 2. project.recalculate with live external link, then deleting external plate.csv before crash recovery.
    fs::write(&csv_path, "1,111\n2,222\n3,333\n")?;
    rec1.execute_and_record(
        &mut j1,
        "project.recalculate",
        json!({ "include_external_links": true, "authorized_external_paths": [csv_path.to_string_lossy()] }),
    )?;
    let expected_recalc = col_values(&rec1, "plate", 1, 3)?;
    assert_eq!(expected_recalc, vec![Some(111.0), Some(222.0), Some(333.0)]);
    fs::remove_file(&csv_path)?;

    let crashed_deleted = j1.abandon();
    let (rec2, _, _) = Session::open_with_recovery(crashed_deleted, "csv-3", 5_000, 13_000)?;
    assert_eq!(col_values(&rec2, "plate", 1, 3)?, expected_recalc);

    // 3. table.pasteLink from external file followed by deleting source file before crash.
    let linked_csv = dir.path.join("paste-link.csv");
    fs::write(&linked_csv, "4,44\n5,55\n")?;
    let (mut paste_sess, mut paste_journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "paste-1", 5_000, 1_000)?;
    paste_sess.execute_and_record(
        &mut paste_journal,
        "sheet.createData",
        json!({ "sheet_id": "target", "title": "Target", "kind": "column", "cols": 2, "rows": 4 }),
    )?;
    paste_sess.execute_and_record(
        &mut paste_journal,
        "table.pasteLink",
        json!({ "target_sheet_id": "target", "source_path": linked_csv.to_string_lossy() }),
    )?;
    let expected_paste = col_values(&paste_sess, "target", 1, 2)?;
    assert_eq!(expected_paste, vec![Some(44.0), Some(55.0)]);
    fs::remove_file(&linked_csv)?;

    let (paste_rec, _, _) = Session::open_with_recovery(paste_journal.abandon(), "paste-2", 5_000, 7_000)?;
    assert_eq!(col_values(&paste_rec, "target", 1, 2)?, expected_paste);
    Ok(())
}

#[test]
fn engine_open_with_recovery_quarantines_interior_corrupt_wal_lines_and_reports_warnings() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::try_new("s06-03-engine")?;
    let (mut live, mut journal, _) = Session::open_dir_with_recovery(&dir.path, "eng-1", 2_000, 1_000)?;
    live.execute_and_record(
        &mut journal,
        "sheet.createData",
        json!({ "sheet_id": "d-int", "title": "Intact", "kind": "column", "cols": 1, "rows": 2 }),
    )?;
    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new().append(true).open(dir.path.join(JOURNAL_FILE_NAME))?;
        f.write_all(b"{\"format_version\":1,\"seq\":99,\"corrupt_mid")?;
        f.sync_data()?;
    }
    live.execute_and_record(&mut journal, "table.setCell", json!({ "sheet_id": "d-int", "row": 0, "col": 0, "value": 314.0 }))?;
    drop(journal.abandon());

    let (mut recovered, rec_journal, report) = Session::open_with_recovery(DirectoryJournalBackend::open_dir(&dir.path)?, "eng-2", 2_000, 4_000)?;
    assert_eq!(report.discarded_corrupt_interior_lines, 1);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.recovered_commands.len(), 2);
    let ds = recovered.document().data_sheet(&SheetId::new("d-int")).ok_or("missing d-int")?;
    let TableArchetype::Column(ref col) = ds.archetype else {
        return Err("expected Column archetype".into());
    };
    assert_eq!(col.data_sets[0].cells[0][0].active_number(), Some(314.0));
    let _ = recovered.close_journal_cleanly(rec_journal)?;
    Ok(())
}

#[test]
fn aud_02_19_and_13_01_wal_checkpoint_and_replay_filesystem_policy() -> Result<(), Box<dyn std::error::Error>> {
    // AUD-02-19: table.excludeCellsWithReason forces WAL checkpoint and preserves minted timestamp across crash recovery.
    assert!(Session::command_requires_wal_checkpoint("table.excludeCellsWithReason"));
    let tmp = TempDir::try_new("aud-wal")?;
    let wal_dir = tmp.child("wal_dir");
    let (mut s1, mut j1, _) = Session::open_dir_with_recovery(&wal_dir, "owner-1", 60_000, 1_000)?;
    s1.execute_and_record(&mut j1, "sheet.createData", json!({ "sheet_id": "col-1", "kind": "column", "cols": 1, "rows": 3 }))?;
    let out =
        s1.execute_and_record(&mut j1, "table.excludeCellsWithReason", json!({ "sheet_id": "col-1", "reason_tag": "artifact", "row": 0, "col": 0 }))?;
    let minted_ts = out.payload["timestamp_utc"].as_str().ok_or("missing timestamp_utc")?.to_owned();
    assert!(!minted_ts.is_empty());
    drop((j1, s1));
    let (reopened, _j2, rep2) = Session::open_dir_with_recovery(&wal_dir, "owner-2", 60_000, 200_000)?;
    assert!(rep2.recovered_commands.is_empty());
    let note = reopened
        .document()
        .data_sheet(&SheetId::new("col-1"))
        .ok_or("missing col-1")?
        .exclusion_note(CellCoord::new(0, 0, 0))
        .ok_or("missing note")?;
    assert_eq!(note.timestamp_utc, minted_ts);

    // AUD-13-01: crafted checksummed WAL filesystem command rejected under RejectExternal, skipped with warning under best-effort, and skipped by lease-only.
    let fs_dir = tmp.child("wal_fs");
    let secret_csv = tmp.child("host_secret.csv");
    fs::write(&secret_csv, "X,Y\n1,99\n2,199\n")?;
    let (mut seed_s, mut seed_j, _) = Session::open_dir_with_recovery(&fs_dir, "seed", 60_000, 1_000)?;
    seed_s.execute_and_record(&mut seed_j, "sheet.createData", json!({ "sheet_id": "xy-1", "kind": "xy", "cols": 1, "rows": 2 }))?;
    seed_s.checkpoint_journal(&mut seed_j)?;
    seed_s.record_to_journal(&mut seed_j, "table.importCsv", &json!({ "sheet_id": "stolen", "path": secret_csv.to_string_lossy() }))?;
    drop((seed_j, seed_s));

    let err = Session::open_dir_with_recovery_and_policy(&fs_dir, "owner-strict", 60_000, 200_000, ExternalPathPolicy::RejectExternal, false)
        .err()
        .ok_or("expected PathEscape")?;
    assert_eq!(err.code, ErrorCode::PathEscape);
    let (be, j_be, rep_be) = Session::open_dir_with_best_effort_recovery(&fs_dir, "owner-be", 60_000, 400_000)?;
    assert!(be.document().data_sheet(&SheetId::new("stolen")).is_none());
    assert!(rep_be.warnings.iter().any(|w| w.kind == "skipped_unreplayable_command" && w.message.contains("table.importCsv")));
    drop((j_be, be));
    let (_j_lease, rep_lease) = Session::open_dir_journal_lease_only(&fs_dir, "owner-lease", 60_000, 600_000)?;
    assert!(rep_lease.recovered_commands.is_empty());
    Ok(())
}

#[test]
fn s10_4_project_merge_and_merge_imports_wal_checkpoint_survive_mutated_or_deleted_sources() -> Result<(), Box<dyn std::error::Error>> {
    // Verify WAL checkpoint policy marks project.merge and path-based imports as requiring a snapshot checkpoint.
    for cmd_id in ["project.merge", "table.importPzfx", "table.importPrism", "table.importXlsx"] {
        assert!(Session::command_requires_wal_checkpoint(cmd_id), "{cmd_id} must force a WAL snapshot checkpoint");
    }

    let dir = TempDir::try_new("s10-4-merge-wal")?;
    let mut source_doc = curvebook_doc::ProjectDocument::new("Merge Source").unwrap();
    let mut col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    col.data_sets[0].cells = vec![vec![curvebook_doc::Cell::number(11.0)], vec![curvebook_doc::Cell::number(22.0)]].into();
    source_doc.add_data_sheet(curvebook_doc::DataSheet::new("d1", "Merged Study", TableArchetype::Column(col)).unwrap()).unwrap();
    let merge_proj_path = dir.path.join("incoming.curvebook");
    curvebook_format::save_project_file(&merge_proj_path, &source_doc)?;

    let pzfx_path = dir.path.join("incoming.pzfx");
    fs::write(
        &pzfx_path,
        r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile><Table ID="T1" TableType="OneWay"><Title>Merged XML</Title><YColumn><Title>Y</Title><Subcolumn><d>33</d><d>44</d></Subcolumn></YColumn></Table></PrismFile>"#,
    )?;

    let (mut live, mut journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "merge-wal-1", 5_000, 1_000)?;
    live.execute_and_record(&mut journal, "sheet.createData", json!({ "sheet_id": "d1", "title": "Base", "kind": "column", "cols": 1, "rows": 2 }))?;
    live.execute_and_record(&mut journal, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 5.0 }))?;
    live.execute_and_record(&mut journal, "project.merge", json!({ "path": merge_proj_path.to_string_lossy(), "merged_at": "unix:1700001000" }))?;
    live.execute_and_record(
        &mut journal,
        "table.importPzfx",
        json!({ "path": pzfx_path.to_string_lossy(), "merge": true, "merged_at": "unix:1700001001" }),
    )?;
    live.execute_and_record(&mut journal, "table.setCell", json!({ "sheet_id": "d1", "row": 1, "col": 0, "value": 9.5 }))?;

    let expected_doc = live.document().clone();
    assert_eq!(expected_doc.data_sheets.len(), 3);
    assert_eq!(expected_doc.data_sheets[1].origin.as_ref().map(|o| o.source_label.as_str()), Some("incoming.curvebook"));
    assert_eq!(expected_doc.data_sheets[2].origin.as_ref().map(|o| o.source_label.as_str()), Some("incoming.pzfx"));

    // Mutate the `.curvebook` source file with corrupt bytes and delete the `.pzfx` file before crash recovery.
    fs::write(&merge_proj_path, b"corrupted-after-merge")?;
    fs::remove_file(&pzfx_path)?;

    let (recovered, _, _) = Session::open_with_recovery(journal.abandon(), "merge-wal-2", 5_000, 7_000)?;
    assert_eq!(recovered.document(), &expected_doc);
    Ok(())
}

#[test]
fn ancova_manova_and_competing_risks_survive_batch_normalization_and_wal_replay() -> Result<(), Box<dyn std::error::Error>> {
    // N9-1 regression: `normalize_command_params_in_place` (invoked by `curvebook.batch.v1`
    // manifests and WAL journaling) must NOT rewrite `group_column`/`response_column` to `mv_*`
    // for `ancova`, `manova`, or `competing_risks`.
    let seed_edits = json!([
        // Row 0..5: Group (col 0), Y1 (col 1), Y2/Cov (col 2), Time (col 3), Status (col 4)
        { "row": 0, "col": 0, "value": "Ctrl" }, { "row": 0, "col": 1, "value": 10.0 }, { "row": 0, "col": 2, "value": 1.0 }, { "row": 0, "col": 3, "value": 2.0 }, { "row": 0, "col": 4, "value": 1.0 },
        { "row": 1, "col": 0, "value": "Ctrl" }, { "row": 1, "col": 1, "value": 12.0 }, { "row": 1, "col": 2, "value": 2.0 }, { "row": 1, "col": 3, "value": 4.0 }, { "row": 1, "col": 4, "value": 2.0 },
        { "row": 2, "col": 0, "value": "Ctrl" }, { "row": 2, "col": 1, "value": 13.5 }, { "row": 2, "col": 2, "value": 3.0 }, { "row": 2, "col": 3, "value": 6.0 }, { "row": 2, "col": 4, "value": 0.0 },
        { "row": 3, "col": 0, "value": "Drug" }, { "row": 3, "col": 1, "value": 18.0 }, { "row": 3, "col": 2, "value": 1.2 }, { "row": 3, "col": 3, "value": 3.0 }, { "row": 3, "col": 4, "value": 1.0 },
        { "row": 4, "col": 0, "value": "Drug" }, { "row": 4, "col": 1, "value": 21.0 }, { "row": 4, "col": 2, "value": 2.4 }, { "row": 4, "col": 3, "value": 5.0 }, { "row": 4, "col": 4, "value": 1.0 },
        { "row": 5, "col": 0, "value": "Drug" }, { "row": 5, "col": 1, "value": 22.5 }, { "row": 5, "col": 2, "value": 3.1 }, { "row": 5, "col": 3, "value": 8.0 }, { "row": 5, "col": 4, "value": 2.0 },
    ]);

    let ancova_params = json!({
        "sheet_id": "res-ancova",
        "source_sheet_id": "mv-1",
        "kind": "ancova",
        "group_column": 0,
        "response_column": 1,
        "covariate_columns": [2],
    });
    let manova_params = json!({
        "sheet_id": "res-manova",
        "source_sheet_id": "mv-1",
        "kind": "manova",
        "group_column": 0,
        "response_columns": [1, 2],
    });
    let cr_params = json!({
        "sheet_id": "res-cr",
        "source_sheet_id": "mv-1",
        "kind": "competing_risks",
        "group_column": 0,
        "time_column": 3,
        "status_column": 4,
        "primary_event_code": 1,
        "competing_event_code": 2,
        "censored_code": 0,
    });

    // 1. Batch v1 manifest normalization + execution.
    let mut manifest = json!({
        "schema": "curvebook.batch.v1",
        "commands": [
            { "cmd": "sheet.createData", "params": { "sheet_id": "mv-1", "title": "Study", "kind": "MultipleVariables", "cols": 5, "rows": 6 } },
            { "cmd": "table.setVariableRole", "params": { "sheet_id": "mv-1", "col": 0, "role": "Categorical" } },
            { "cmd": "table.setCells", "params": { "sheet_id": "mv-1", "edits": seed_edits.clone() } },
            { "cmd": "stats.run", "params": ancova_params.clone() },
            { "cmd": "stats.run", "params": manova_params.clone() },
            { "cmd": "stats.run", "params": cr_params.clone() },
        ]
    });
    let warnings = curvebook_format::normalize_batch_manifest_v1_with_warnings(&mut manifest)?;
    assert!(warnings.is_empty(), "canonical ANCOVA/MANOVA/CompetingRisks batch keys must emit zero alias warnings, got {warnings:?}");
    let mut batch_sess = Session::new();
    for step in manifest["commands"].as_array().ok_or("commands array")? {
        let cmd = step["cmd"].as_str().ok_or("cmd")?;
        batch_sess.execute(cmd, step["params"].clone())?;
    }
    for sid in ["res-ancova", "res-manova", "res-cr"] {
        let rs = batch_sess.document().result_sheet(&SheetId::new(sid)).ok_or_else(|| format!("missing `{sid}`"))?;
        assert_eq!(rs.status, curvebook_doc::ResultStatus::UpToDate, "`{sid}` must compute UpToDate in batch");
    }

    // 2. Live WAL recording + crash recovery replay.
    let (mut live, mut journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "n9-1-live", 5_000, 1_000)?;
    live.execute_and_record(
        &mut journal,
        "sheet.createData",
        json!({ "sheet_id": "mv-1", "title": "Study", "kind": "MultipleVariables", "cols": 5, "rows": 6 }),
    )?;
    live.execute_and_record(&mut journal, "table.setVariableRole", json!({ "sheet_id": "mv-1", "col": 0, "role": "Categorical" }))?;
    live.execute_and_record(&mut journal, "table.setCells", json!({ "sheet_id": "mv-1", "edits": seed_edits }))?;
    live.execute_and_record(&mut journal, "stats.run", ancova_params)?;
    live.execute_and_record(&mut journal, "stats.run", manova_params)?;
    live.execute_and_record(&mut journal, "stats.run", cr_params)?;

    let (recovered, _, report) = Session::open_with_recovery(journal.abandon(), "n9-1-rec", 5_000, 7_000)?;
    assert_eq!(report.recovered_commands.len(), 6);
    for sid in ["res-ancova", "res-manova", "res-cr"] {
        let live_rs = live.document().result_sheet(&SheetId::new(sid)).ok_or("missing live result")?;
        let rec_rs = recovered.document().result_sheet(&SheetId::new(sid)).ok_or("missing recovered result")?;
        assert_eq!(rec_rs.status, curvebook_doc::ResultStatus::UpToDate, "`{sid}` must replay UpToDate");
        assert_eq!(rec_rs.analysis.kind, live_rs.analysis.kind);
        assert_eq!(rec_rs.scalars, live_rs.scalars);
    }
    Ok(())
}

#[test]
fn r1_3_and_g1_wal_auto_checkpoint_on_capacity_and_disk_user_equation() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_engine::UserEquationLibrary;
    use curvebook_format::recovery::{CrashRecoveryJournal, JournalLimits, MemoryJournalBackend};

    // 1. R1-3: Exceeding WAL max_records or max_line_bytes triggers automatic checkpointing cleanly with zero split-brain.
    let limits = JournalLimits { max_line_bytes: 256, max_records: 2, max_bytes: 512 };
    let (mut journal, _) = CrashRecoveryJournal::open_or_recover_with_limits(MemoryJournalBackend::new(), "r1-3-owner", 5_000, 1_000, limits)?;
    let mut sess = Session::new();
    sess.execute_and_record(&mut journal, "sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "Xy", "cols": 1, "rows": 3 }))?;
    sess.execute_and_record(&mut journal, "table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 10.0 }] }))?;
    // 3rd edit crosses max_records=2 -> auto-checkpoints cleanly!
    sess.execute_and_record(&mut journal, "table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 1, "col": 0, "value": 20.0 }] }))?;
    // Large single line crosses max_line_bytes=256 -> auto-checkpoints cleanly!
    let long_title = "T".repeat(300);
    sess.execute_and_record(&mut journal, "sheet.rename", json!({ "sheet_id": "d1", "title": long_title }))?;

    let (recovered, _, _report) = Session::open_with_recovery(journal.abandon(), "r1-3-rec", 5_000, 7_000)?;
    assert_eq!(recovered.document().data_sheet(&SheetId::new("d1")).ok_or("missing d1")?.title, long_title);

    // 2. G-1: User equation resolved from disk checkpoints WAL so crash recovery stays identical even after file deletion.
    let dir = TempDir::new("g1-wal");
    let lib = UserEquationLibrary::new(&dir.path);
    lib.save(curvebook_engine::services::SaveUserEquationRequest {
        id: String::from("my_wal_eq"),
        name: String::from("My WAL Eq"),
        dsl_source: String::from("Y = a * X + b"),
        description: None,
        category: None,
        cloned_from_builtin: None,
        overwrite: true,
    })?;
    let policy = ExternalPathPolicy::Workdir(curvebook_platform::WorkdirGuard::new(&dir.path)?);
    let (mut live, mut wal, _) = Session::open_with_recovery_and_policy(MemoryJournalBackend::new(), "g1-live", 5_000, 1_000, policy.clone(), false)?;
    live.execute_and_record(
        &mut wal,
        "sheet.createData",
        json!({ "sheet_id": "d1", "title": "XY", "kind": "Xy", "cols": 1, "rows": 4, "x_mode": { "GeneratedSequence": { "start": 1.0, "step": 1.0, "progression": "Arithmetic" } } }),
    )?;
    live.execute_and_record(
        &mut wal,
        "table.setCells",
        json!({ "sheet_id": "d1", "edits": [
            { "row": 0, "col": 0, "value": 3.0 },
            { "row": 1, "col": 0, "value": 5.0 },
            { "row": 2, "col": 0, "value": 7.0 },
            { "row": 3, "col": 0, "value": 9.0 }
        ] }),
    )?;
    live.execute_and_record(&mut wal, "fit.run", json!({ "sheet_id": "res-fit", "source_sheet_id": "d1", "equation_id": "my_wal_eq" }))?;
    // Delete user_equations.json before replay!
    let _ = fs::remove_file(dir.path.join("user_equations.json"));
    let (rec_g1, _, _) = Session::open_with_recovery_and_policy(wal.abandon(), "g1-rec", 5_000, 7_000, policy, false)?;
    let rec_fit = rec_g1.document().result_sheet(&SheetId::new("res-fit")).ok_or("missing recovered res-fit")?;
    assert_eq!(rec_fit.status, curvebook_doc::ResultStatus::UpToDate);
    assert_eq!(rec_fit.scalars, live.document().result_sheet(&SheetId::new("res-fit")).ok_or("missing live")?.scalars);
    Ok(())
}

#[test]
fn fit_and_analysis_commands_declare_reads_filesystem_and_checkpoint_wal() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_engine::cmd::{Effects, registry};
    use curvebook_format::recovery::MemoryJournalBackend;

    for cmd_id in ["fit.run", "analysis.add", "analysis.run", "analysis.updateParams"] {
        let spec = registry().get(cmd_id).ok_or_else(|| format!("missing {cmd_id}"))?;
        assert!(spec.effects.contains(Effects::READS_FILESYSTEM), "{cmd_id} must declare Effects::READS_FILESYSTEM");
        assert!(Session::command_requires_wal_checkpoint(cmd_id), "{cmd_id} must force WAL checkpoint");
    }

    // Even a plain built-in analysis command executed via execute_and_record checkpoints the WAL
    // cleanly rather than writing a replayable READS_FILESYSTEM op to ops.journal.
    let (mut sess, mut journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "t1d5-owner", 5_000, 1_000)?;
    sess.execute_and_record(
        &mut journal,
        "sheet.createData",
        json!({
            "sheet_id": "d1",
            "title": "XY",
            "kind": "Xy",
            "cols": 1,
            "rows": 3,
            "x_mode": { "GeneratedSequence": { "start": 1.0, "step": 1.0, "progression": "Arithmetic" } }
        }),
    )?;
    sess.execute_and_record(
        &mut journal,
        "table.setCells",
        json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 2.0 }, { "row": 1, "col": 0, "value": 4.0 }, { "row": 2, "col": 0, "value": 6.0 }] }),
    )?;
    sess.execute_and_record(&mut journal, "analysis.add", json!({ "sheet_id": "res-lin", "source_sheet_id": "d1", "kind": "linear" }))?;
    sess.execute_and_record(&mut journal, "analysis.updateParams", json!({ "sheet_id": "res-lin", "confidence_percent": 99.0 }))?;

    let (recovered, _, rep) = Session::open_with_recovery(journal.abandon(), "t1d5-rec", 5_000, 7_000)?;
    assert!(rep.recovered_commands.is_empty(), "checkpointed analysis commands should clear WAL queue");
    assert_eq!(recovered.document().result_sheet(&SheetId::new("res-lin")).ok_or("res-lin")?.analysis.confidence_level.percent(), 99.0);
    Ok(())
}

mod journal_rollback_and_recovery {
    use crate::prelude::*;
    use curvebook_format::recovery::{JournalBackend, JournalLimits};
    use curvebook_format::{CrashRecoveryJournal, DirectoryJournalBackend, LOCKFILE_NAME, MemoryJournalBackend, SNAPSHOT_FILE_NAME};
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn rv04_execute_and_record_rolls_back_doc_and_undo_stack_on_journal_limits_and_lost_lease() -> Result<(), Box<dyn std::error::Error>> {
        // 1. Simulate `max_records` journal limit: raw `record_command` still enforces `max_records`,
        // `execute_and_record` auto-checkpoints when healthy (`R1-3`), and if that fallback checkpoint
        // cannot persist (while the lease remains valid), doc, undo, redo, and dirty stay rolled back.
        let rec_limits = JournalLimits { max_records: 1, ..JournalLimits::default() };
        let (mut journal_rec, _) =
            CrashRecoveryJournal::open_or_recover_with_limits(FaultyJournalBackend::default(), "rv04-max-rec", 30_000, 1_000, rec_limits)?;
        let mut session_rec = Session::new();
        session_rec.execute_and_record(
            &mut journal_rec,
            "sheet.createData",
            json!({ "sheet_id": "d1", "title": "Cohort", "kind": "column", "cols": 2, "rows": 3 }),
        )?;
        let raw_rec_err = journal_rec
            .record_command(json!({ "command_id": "table.setCell", "params": { "sheet_id": "d1", "row": 0, "col": 0, "value": 99.5 } }))
            .expect_err("raw record_command exceeding max_records must fail");
        assert!(raw_rec_err.to_string().contains("record count exceeds maximum limit"), "unexpected error: {raw_rec_err}");
        // Healthy `execute_and_record` auto-checkpoints across `max_records` without split-brain (`R1-3`).
        session_rec.execute_and_record(&mut journal_rec, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 42.0 }))?;
        session_rec.execute_and_record(&mut journal_rec, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 1, "value": 43.0 }))?;

        let before_doc = session_rec.document().clone();
        let before_undo = session_rec.undo_depth();
        let before_redo = session_rec.redo_depth();
        let before_dirty = session_rec.is_dirty();

        // Keep the lease active so `record_command` hits `JournalLimitExceeded` (`max_records`) and
        // invokes `checkpoint_journal`, which then fails on snapshot persistence.
        journal_rec.backend_mut().fail_snapshot = true;
        let err_max_rec = session_rec
            .execute_and_record(&mut journal_rec, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 99.5 }))
            .expect_err("exceeding max_records when checkpoint fallback fails must fail execute_and_record");
        assert!(journal_rec.backend().snapshot_fail_triggered, "JournalLimitExceeded must trigger auto-checkpoint fallback");
        assert!(
            err_max_rec.message().contains("injected snapshot write failure"),
            "expected snapshot write failure after max_records JournalLimitExceeded, got: {err_max_rec}"
        );
        assert_eq!(session_rec.document(), &before_doc, "document must roll back on max_records fallback failure");
        assert_eq!(session_rec.undo_depth(), before_undo, "undo_stack must roll back on max_records fallback failure");
        assert_eq!(session_rec.redo_depth(), before_redo, "redo_stack must remain unchanged on max_records fallback failure");
        assert_eq!(session_rec.is_dirty(), before_dirty, "dirty flag must roll back on max_records fallback failure");

        // 2. Simulate `max_bytes` journal limit: raw `record_command` rejects `max_bytes`,
        // healthy `execute_and_record` auto-checkpoints, and checkpoint failure rolls back atomically.
        let byte_limits = JournalLimits { max_bytes: 240, ..JournalLimits::default() };
        let (mut journal_bytes, _) =
            CrashRecoveryJournal::open_or_recover_with_limits(FaultyJournalBackend::default(), "rv04-max-bytes", 30_000, 1_000, byte_limits)?;
        let mut session_bytes = Session::new();
        session_bytes.execute_and_record(&mut journal_bytes, "project.new", json!({ "title": "A" }))?;
        let raw_bytes_err = journal_bytes
            .record_command(json!({
                "command_id": "sheet.createData",
                "params": { "sheet_id": "d-overflow", "title": "Overflowing Journal Budget", "kind": "xy", "cols": 2, "rows": 4 }
            }))
            .expect_err("raw record_command exceeding max_bytes must fail");
        assert!(raw_bytes_err.to_string().contains("exceeds maximum replay limit"), "unexpected error: {raw_bytes_err}");

        session_bytes.set_file_path(Some(PathBuf::from("clean-baseline.curvebook")), true);
        assert!(!session_bytes.is_dirty());
        let snap_doc = session_bytes.document().clone();
        let snap_undo = session_bytes.undo_depth();

        // Keep the lease active so `record_command` hits `JournalLimitExceeded` (`max_bytes`) and
        // invokes `checkpoint_journal`, which then fails on snapshot persistence.
        journal_bytes.backend_mut().fail_snapshot = true;
        let err_max_bytes = session_bytes
            .execute_and_record(
                &mut journal_bytes,
                "sheet.createData",
                json!({ "sheet_id": "d-overflow", "title": "Overflowing Journal Budget", "kind": "xy", "cols": 2, "rows": 4 }),
            )
            .expect_err("exceeding max_bytes when checkpoint fallback fails must fail execute_and_record");
        assert!(journal_bytes.backend().snapshot_fail_triggered, "max_bytes JournalLimitExceeded must trigger auto-checkpoint fallback");
        assert!(
            err_max_bytes.message().contains("injected snapshot write failure"),
            "expected snapshot write failure after max_bytes JournalLimitExceeded, got: {err_max_bytes}"
        );
        assert_eq!(session_bytes.document(), &snap_doc, "document must roll back on max_bytes fallback failure");
        assert_eq!(session_bytes.undo_depth(), snap_undo, "undo_stack must roll back on max_bytes fallback failure");
        assert!(!session_bytes.is_dirty(), "clean session must stay clean when journal append fails");
        assert_eq!(session_bytes.file_path(), Some(PathBuf::from("clean-baseline.curvebook").as_path()));

        // 3. Simulate lost lease across normal mutation, `project.new` (`file_path` clear), `edit.undo`, and `edit.redo`.
        let (mut session_lease, mut journal_lease, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "rv04-lease", 30_000, 1_000)?;
        session_lease.execute_and_record(
            &mut journal_lease,
            "sheet.createData",
            json!({ "sheet_id": "d1", "title": "Dose", "kind": "column", "cols": 2, "rows": 2 }),
        )?;
        session_lease.execute_and_record(&mut journal_lease, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 12.0 }))?;
        session_lease.execute_and_record(&mut journal_lease, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 24.0 }))?;
        session_lease.execute_and_record(&mut journal_lease, "edit.undo", json!({}))?;
        session_lease.set_file_path(Some(PathBuf::from("study.curvebook")), true);
        assert!(!session_lease.is_dirty());

        // At this point cell (0,0) == 12.0, undo_depth == 2, redo_depth == 1, dirty == false, file_path == Some("study.curvebook").
        assert_eq!(
            session_lease.document().data_sheet(&SheetId::new("d1")).and_then(|ds| ds.cell(CellCoord::new(0, 0, 0))).and_then(|c| c.active_number()),
            Some(12.0)
        );
        assert_eq!(session_lease.undo_depth(), 2);
        assert_eq!(session_lease.redo_depth(), 1);
        let frozen_session = session_lease.clone();

        // Drop the backend lease to force every subsequent journal append/checkpoint to fail.
        journal_lease.backend_mut().set_lock_lease(None);

        session_lease
            .execute_and_record(&mut journal_lease, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 99.0 }))
            .expect_err("normal mutation with lost lease must fail");
        assert_eq!(session_lease, frozen_session, "failed journal append must preserve doc, undo_stack, redo_stack, dirty, and file_path");

        session_lease
            .execute_and_record(&mut journal_lease, "project.new", json!({ "title": "Clobbered" }))
            .expect_err("project.new with lost lease must fail");
        assert_eq!(session_lease, frozen_session, "failed project.new journal append must roll back file_path and document");

        session_lease.execute_and_record(&mut journal_lease, "edit.undo", json!({})).expect_err("edit.undo checkpoint with lost lease must fail");
        assert_eq!(session_lease, frozen_session, "failed edit.undo checkpoint must restore popped undo entry and redo_stack");

        session_lease.execute_and_record(&mut journal_lease, "edit.redo", json!({})).expect_err("edit.redo checkpoint with lost lease must fail");
        assert_eq!(session_lease, frozen_session, "failed edit.redo checkpoint must restore popped redo entry and undo_stack");

        Ok(())
    }

    #[test]
    fn rv05_open_with_recovery_releases_lock_on_replay_or_snapshot_failure_and_supports_best_effort() -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::try_new("rv05-replay")?;

        // Seed a valid WAL command (seq 1) followed by a malformed entry missing `command_id` (seq 2), then crash after short TTL.
        {
            let backend = DirectoryJournalBackend::open_dir(&dir.path)?;
            let (mut writer, _) = CrashRecoveryJournal::open_or_recover(backend, "initial-writer", 100, 1_000)?;
            writer.record_command(json!({
                "command_id": "sheet.createData",
                "params": { "sheet_id": "d1", "title": "Salvaged Sheet", "kind": "column", "cols": 2, "rows": 3 }
            }))?;
            writer.record_command(json!({ "params": { "orphan": true } }))?;
            let _ = writer.abandon();
        }

        // Strict `open_dir_with_recovery` with a 60s TTL must fail on seq 2 AND immediately release `curvebook.lock`.
        let missing_id_err = Session::open_dir_with_recovery(&dir.path, "strict-reader-1", 60_000, 5_000)
            .err()
            .ok_or("strict recovery must reject journal record missing command_id")?;
        assert!(missing_id_err.message().contains("missing `command_id`"), "unexpected error: {missing_id_err}");
        assert_eq!(missing_id_err.details.as_ref().and_then(|d| d.get("seq")).and_then(Value::as_u64), Some(2));
        assert_eq!(missing_id_err.details.as_ref().and_then(|d| d.get("replay_index")).and_then(Value::as_u64), Some(1));
        assert!(missing_id_err.remediation.as_deref().is_some_and(|r| r.contains("open_with_best_effort_recovery")));
        let lock_after = DirectoryJournalBackend::open_dir(&dir.path)?.read_lease()?;
        assert_eq!(
            lock_after.as_ref().map(|l| l.owner_id.as_str()),
            Some("initial-writer"),
            "failed strict recovery must restore the evicted stale lock rather than leaking strict-reader-1's 60s lease or hiding the crash dir"
        );

        // Because `curvebook.lock` was released (not leaked with a 60s TTL!), another writer at t = 5_001ms can open immediately
        // and append a second failing record (an unknown command at seq 3) to test command-execution failure cleanup too.
        {
            let backend = DirectoryJournalBackend::open_dir(&dir.path)?;
            let (mut writer2, _) = CrashRecoveryJournal::open_or_recover(backend, "writer-after-fail", 100, 5_001)?;
            writer2.record_command(json!({
                "command_id": "nonexistent.command",
                "params": {}
            }))?;
            let _ = writer2.abandon();
        }

        // Strict recovery also releases `curvebook.lock` when command execution itself fails during replay.
        let dir_cmd_fail = TempDir::try_new("rv05-cmd-fail")?;
        {
            let backend = DirectoryJournalBackend::open_dir(&dir_cmd_fail.path)?;
            let (mut writer, _) = CrashRecoveryJournal::open_or_recover(backend, "cmd-writer", 100, 1_000)?;
            writer.record_command(json!({ "command_id": "nonexistent.command", "params": {} }))?;
            let _ = writer.abandon();
        }
        let cmd_err = Session::open_dir_with_recovery(&dir_cmd_fail.path, "strict-reader-2", 60_000, 5_000)
            .err()
            .ok_or("strict recovery must fail on unknown command")?;
        assert_eq!(cmd_err.code, ErrorCode::NotFound);
        assert_eq!(cmd_err.details.as_ref().and_then(|d| d.get("seq")).and_then(Value::as_u64), Some(1));
        assert_eq!(cmd_err.details.as_ref().and_then(|d| d.get("command_id")).and_then(Value::as_str), Some("nonexistent.command"));
        let cmd_lock_after = DirectoryJournalBackend::open_dir(&dir_cmd_fail.path)?.read_lease()?;
        assert_eq!(
            cmd_lock_after.as_ref().map(|l| l.owner_id.as_str()),
            Some("cmd-writer"),
            "failed command replay must restore the evicted stale lock rather than leaking strict-reader-2's 60s lease or hiding the crash dir"
        );

        // Corrupt baseline snapshot also releases `curvebook.lock`.
        let dir_bad_snap = TempDir::try_new("rv05-bad-snap")?;
        fs::write(dir_bad_snap.path.join(SNAPSHOT_FILE_NAME), b"not-a-valid-curvebook-archive")?;
        let _snap_err = Session::open_dir_with_recovery(&dir_bad_snap.path, "strict-snap-reader", 60_000, 5_000)
            .err()
            .ok_or("corrupt snapshot must fail recovery")?;
        assert!(!dir_bad_snap.path.join(LOCKFILE_NAME).exists(), "curvebook.lock must be released when snapshot open fails");

        // Opt-in `open_dir_with_best_effort_recovery` salvages `d1` (seq 1), skips seq 2 & seq 3 with warnings, and holds the lease cleanly.
        let (mut salvaged, salvaged_journal, report) = Session::open_dir_with_best_effort_recovery(&dir.path, "salvage-reader", 60_000, 6_000)?;
        assert!(salvaged.document().data_sheet(&SheetId::new("d1")).is_some(), "intact command seq 1 must be salvaged");
        let skip_warnings: Vec<_> = report.warnings.iter().filter(|w| w.kind == "skipped_unreplayable_command").collect();
        assert_eq!(skip_warnings.len(), 2, "expected warnings for both unreplayable records, got: {:?}", report.warnings);
        assert!(dir.path.join(LOCKFILE_NAME).exists(), "active salvage session must retain curvebook.lock");
        salvaged.close_journal_cleanly(salvaged_journal)?;
        assert!(!dir.path.join(LOCKFILE_NAME).exists(), "close_journal_cleanly releases curvebook.lock");

        Ok(())
    }
}

mod session_file_path_lifecycle {

    use crate::prelude::*;

    type TestResult = Result<(), String>;

    #[test]
    fn r1_s12_03_wholesale_document_replacements_clear_or_update_session_file_path() -> TestResult {
        let dir = TempDir::try_new("file-path")?;
        let path_a = dir.path().join("project_a.curvebook");
        let path_b = dir.path().join("project_b.curvebook");
        let path_tpl = dir.path().join("plate.cbtemplate");

        let mut builder = Session::new();
        builder
            .execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Plate A", "kind": "Column", "rows": 2, "cols": 1 }))
            .map_err(|e| e.to_string())?;
        builder
            .execute("table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 99.0 }] }))
            .map_err(|e| e.to_string())?;
        let save_a = builder.execute("project.save", json!({ "path": path_a.to_string_lossy(), "return_bytes": true })).map_err(|e| e.to_string())?;
        let bytes_b64 = save_a
            .payload
            .get("bytes_base64")
            .and_then(Value::as_str)
            .ok_or_else(|| String::from("missing bytes_base64 from project.save"))?
            .to_owned();
        builder.execute("project.saveTemplate", json!({ "path": path_tpl.to_string_lossy() })).map_err(|e| e.to_string())?;
        builder.execute("project.save", json!({ "path": path_b.to_string_lossy() })).map_err(|e| e.to_string())?;

        let mut session = Session::new();
        session.execute("project.open", json!({ "path": path_a.to_string_lossy() })).map_err(|e| e.to_string())?;
        if session.file_path() != Some(path_a.as_path()) {
            return Err(format!("expected file_path {:?} after project.open, got {:?}", path_a, session.file_path()));
        }

        // `project.new` clears file_path.
        session.execute("project.new", json!({ "title": "Fresh" })).map_err(|e| e.to_string())?;
        if session.file_path().is_some() {
            return Err(format!("expected file_path None after project.new, got {:?}", session.file_path()));
        }

        // `project.open` by path sets file_path to the newly opened path.
        session.execute("project.open", json!({ "path": path_b.to_string_lossy() })).map_err(|e| e.to_string())?;
        if session.file_path() != Some(path_b.as_path()) {
            return Err(format!("expected file_path {:?} after second project.open, got {:?}", path_b, session.file_path()));
        }

        // Failed `project.open` rolls back file_path cleanly.
        let nonexistent = dir.path().join("missing.curvebook");
        if session.execute("project.open", json!({ "path": nonexistent.to_string_lossy() })).is_ok() {
            return Err(String::from("expected missing project.open to fail"));
        }
        if session.file_path() != Some(path_b.as_path()) {
            return Err(format!("expected file_path preserved after failed open, got {:?}", session.file_path()));
        }

        // `file.new` clears file_path.
        session.execute("file.new", json!({ "title": "File New" })).map_err(|e| e.to_string())?;
        if session.file_path().is_some() {
            return Err(format!("expected file_path None after file.new, got {:?}", session.file_path()));
        }

        // `project.open { bytes_base64 }` clears any prior file_path.
        session.execute("project.open", json!({ "path": path_a.to_string_lossy() })).map_err(|e| e.to_string())?;
        session.execute("project.open", json!({ "bytes_base64": bytes_b64 })).map_err(|e| e.to_string())?;
        if session.file_path().is_some() {
            return Err(format!("expected file_path None after project.open bytes_base64, got {:?}", session.file_path()));
        }

        // `project.instantiateTemplate` clears any prior file_path.
        session.execute("project.open", json!({ "path": path_a.to_string_lossy() })).map_err(|e| e.to_string())?;
        session
            .execute("project.instantiateTemplate", json!({ "path": path_tpl.to_string_lossy(), "title": "From Template" }))
            .map_err(|e| e.to_string())?;
        if session.file_path().is_some() {
            return Err(format!("expected file_path None after project.instantiateTemplate, got {:?}", session.file_path()));
        }

        // `table.importPzfx` with `merge: false` replaces the document -> clears file_path.
        // With `merge: true` -> merges into current document and keeps file_path.
        let pzfx_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
    <PrismFile>
      <Table Sequence="tbl-xml" TableType="OneWay">
        <Title>Cytokine</Title>
        <YColumn Width="80" Subcolumns="1"><Title>Ctrl</Title><Subcolumn><d>11.0</d></Subcolumn></YColumn>
      </Table>
    </PrismFile>"#;

        session.execute("project.open", json!({ "path": path_a.to_string_lossy() })).map_err(|e| e.to_string())?;
        session.execute("table.importPzfx", json!({ "xml": pzfx_xml, "merge": true })).map_err(|e| e.to_string())?;
        if session.file_path() != Some(path_a.as_path()) {
            return Err(format!("expected file_path preserved on merge=true importPzfx, got {:?}", session.file_path()));
        }

        session.execute("table.importPzfx", json!({ "xml": pzfx_xml, "merge": false })).map_err(|e| e.to_string())?;
        if session.file_path().is_some() {
            return Err(format!("expected file_path None on merge=false importPzfx, got {:?}", session.file_path()));
        }

        Ok(())
    }
}

mod undo_open_file_path {
    use crate::common::{TempDir, ok_payload as ok_cmd, try_err_cmd as err_cmd};
    use crate::prelude::*;
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn audit_75_undo_open_restores_matching_file_path() -> TestResult {
        let dir = TempDir::try_new("audit-75")?;
        let (path_a, path_b) = (dir.child("study_a.curvebook"), dir.child("study_b.curvebook"));

        for (title, sid, path) in [("Project A", "sheet-a", &path_a), ("Project B", "sheet-b", &path_b)] {
            let mut s = Session::from_document(ProjectDocument::new(title)?);
            assert!(!s.is_dirty());
            ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": sid, "title": title, "kind": "Column" }))?;
            assert!(s.is_dirty());
            ok_cmd(&mut s, "project.save", json!({ "path": path.to_string_lossy() }))?;
            assert!(!s.is_dirty());
        }
        let bytes_b_before = std::fs::read(&path_b)?;

        let mut session = Session::new();
        ok_cmd(&mut session, "project.open", json!({ "path": path_a.to_string_lossy() }))?;
        assert!(!session.is_dirty() && session.file_path() == Some(path_a.as_path()));

        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "temp-dirty", "title": "Temp", "kind": "Column" }))?;
        assert!(session.is_dirty());
        assert_eq!(
            err_cmd(&mut session, "project.open", json!({ "path": dir.child("missing.curvebook").to_string_lossy() }))?.code,
            ErrorCode::IoError
        );
        assert!(session.is_dirty());

        ok_cmd(&mut session, "project.open", json!({ "path": path_b.to_string_lossy() }))?;
        assert!(!session.is_dirty() && session.document().title == "Project B" && session.file_path() == Some(path_b.as_path()));

        assert!(session.undo()? && session.is_dirty() && session.document().title == "Project A" && session.file_path() == Some(path_a.as_path()));
        let target_save = session.file_path().ok_or("restored file_path")?.to_path_buf();
        ok_cmd(&mut session, "project.save", json!({ "path": target_save.to_string_lossy() }))?;
        assert!(!session.is_dirty() && std::fs::read(&path_b)? == bytes_b_before);

        assert!(session.redo()? && session.is_dirty() && session.document().title == "Project B" && session.file_path() == Some(path_b.as_path()));
        ok_cmd(&mut session, "project.save", json!({ "path": path_b.to_string_lossy() }))?;
        assert!(!session.is_dirty());
        Ok(())
    }

    /// After Save As, undoing an older edit must not send the next save back to the original file.
    #[test]
    fn undo_after_save_as_keeps_the_new_file() -> TestResult {
        let dir = TempDir::try_new("undo-save-as")?;
        let (path_a, path_b) = (dir.child("original.curvebook"), dir.child("copy.curvebook"));
        let mut session = Session::new();
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d", "title": "One", "kind": "Column" }))?;
        ok_cmd(&mut session, "project.save", json!({ "path": path_a.to_string_lossy() }))?;
        assert!(session.undo()? && session.redo()? && session.file_path() == Some(path_a.as_path()), "undo after the first save keeps the file");
        let original = std::fs::read(&path_a)?;

        // A snapshot step, a single-cell step and a group each replay through their own branch.
        ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": "d", "title": "Two" }))?;
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d", "row": 0, "col": 0, "value": 1.5 }))?;
        session.execute_atomic_group(|s| -> Result<(), Box<dyn Error>> {
            ok_cmd(s, "sheet.rename", json!({ "sheet_id": "d", "title": "Three" }))?;
            ok_cmd(s, "project.save", json!({ "path": path_b.to_string_lossy() }))?;
            Ok(())
        })?;
        for step in 1..=4 {
            assert!(session.undo()?);
            assert_eq!(session.file_path(), Some(path_b.as_path()), "after {step} undo step(s)");
            assert!(session.is_dirty());
        }
        for _ in 1..=4 {
            assert!(session.redo()?);
            assert_eq!(session.file_path(), Some(path_b.as_path()));
        }
        assert!(session.undo()?);
        let target = session.file_path().ok_or("no file")?.to_path_buf();
        ok_cmd(&mut session, "project.save", json!({ "path": target.to_string_lossy() }))?;
        assert_eq!(std::fs::read(&path_a)?, original, "the original file must stay as it was");
        Ok(())
    }
}

mod dirty_state_and_checkpoint_parity {
    use crate::prelude::*;
    use std::error::Error;
    use std::fs;
    use std::thread;
    use std::time::Duration;

    use crate::common::{TempDir, try_cmd as ok_cmd, try_err_cmd as err_cmd};
    use curvebook_format::MemoryJournalBackend;

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn fa_sec11_04a_project_open_and_save_dirty_state_parity() -> TestResult {
        let dir = TempDir::try_new("dirty-parity")?;
        let (archive_path, unpacked_dir, future_path) = (dir.child("study.curvebook"), dir.child("study.curvebook.d"), dir.child("future.curvebook"));

        let mut w = curvebook_format::zip::ZipWriter::new();
        let fv = u64::from(CURRENT_SCHEMA_VERSION) + 1;
        w.add_file(
            "manifest.json",
            format!(r#"{{"format":"curvebook-archive","schema_version":{fv},"kind":"project","title":"Future","document_crc32":0,"sheets":[]}}"#)
                .into_bytes(),
        )?;
        w.add_file("document.json", format!(r#"{{"schema_version":{fv},"title":"Future"}}"#).into_bytes())?;
        fs::write(&future_path, w.finish()?)?;

        let mut session = Session::new();
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d1", "title": "Assay", "kind": "xy", "rows": 3, "cols": 1 }))?;
        assert!(session.is_dirty() && session.file_path().is_none());

        let mem_save = ok_cmd(&mut session, "project.save", json!({ "return_bytes": true }))?;
        assert!(!mem_save.mutated && session.is_dirty() && session.file_path().is_none());
        let b64 = mem_save.payload["bytes_base64"].as_str().ok_or("b64")?.to_owned();

        assert_eq!(err_cmd(&mut session, "project.save", json!({ "path": future_path.to_string_lossy() }))?.code, ErrorCode::UnsupportedVersion);
        assert!(session.is_dirty() && session.file_path().is_none());

        let undo_before = session.undo_depth();
        let saved = ok_cmd(&mut session, "project.save", json!({ "path": archive_path.to_string_lossy() }))?;
        assert!(!saved.mutated && !session.is_dirty() && session.file_path() == Some(archive_path.as_path()) && session.undo_depth() == undo_before);

        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 9.5 }))?;
        assert!(session.is_dirty());
        ok_cmd(&mut session, "project.save", json!({ "path": unpacked_dir.to_string_lossy(), "unpacked": true }))?;
        assert!(!session.is_dirty() && session.file_path() == Some(unpacked_dir.as_path()));

        let mut reopened = Session::new();
        ok_cmd(&mut reopened, "sheet.createData", json!({ "sheet_id": "scratch" }))?;
        let opened = ok_cmd(&mut reopened, "project.open", json!({ "path": archive_path.to_string_lossy() }))?;
        assert!(opened.mutated && !reopened.is_dirty() && reopened.file_path() == Some(archive_path.as_path()));
        ok_cmd(&mut reopened, "project.open", json!({ "path": unpacked_dir.to_string_lossy() }))?;
        assert!(!reopened.is_dirty() && reopened.file_path() == Some(unpacked_dir.as_path()));
        ok_cmd(&mut reopened, "project.open", json!({ "bytes_base64": b64 }))?;
        assert!(reopened.is_dirty() && reopened.file_path().is_none());
        Ok(())
    }

    #[test]
    fn fa_sec11_04b_project_open_error_and_wal_rollback_preserve_before_dirty() -> TestResult {
        let dir = TempDir::try_new("dirty-rollback")?;
        let (archive_path, unpacked_dir) = (dir.child("study.curvebook"), dir.child("study.curvebook.d"));
        let mut seed = Session::new();
        ok_cmd(&mut seed, "sheet.createData", json!({ "sheet_id": "d1", "title": "Assay", "kind": "xy", "rows": 2, "cols": 1 }))?;
        ok_cmd(&mut seed, "project.save", json!({ "path": archive_path.to_string_lossy() }))?;
        ok_cmd(&mut seed, "project.save", json!({ "path": unpacked_dir.to_string_lossy(), "unpacked": true }))?;

        let mut reopened = Session::new();
        ok_cmd(&mut reopened, "project.open", json!({ "path": archive_path.to_string_lossy() }))?;
        let _ = err_cmd(&mut reopened, "project.open", json!({ "path": dir.child("missing.curvebook").to_string_lossy() }))?;
        assert!(!reopened.is_dirty() && reopened.file_path() == Some(archive_path.as_path()));

        let (mut wal_sess, mut journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "dirty-wal", 30_000, 1_000)?;
        wal_sess.execute_and_record(&mut journal, "project.open", json!({ "path": archive_path.to_string_lossy() }))?;
        ok_cmd(&mut wal_sess, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 42.0 }))?;
        journal.backend_mut().set_lock_lease(None);
        assert_eq!(
            wal_sess
                .execute_and_record(&mut journal, "project.open", json!({ "path": unpacked_dir.to_string_lossy() }))
                .expect_err("lost lease")
                .code,
            ErrorCode::IoError
        );
        assert!(wal_sess.is_dirty() && wal_sess.file_path() == Some(archive_path.as_path()));
        Ok(())
    }

    #[test]
    fn fa_sec11_05_create_checkpoint_wal_checkpoint_and_replay_parity() -> TestResult {
        assert!(Session::command_requires_wal_checkpoint("project.createCheckpoint"));
        let (mut live, mut journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "cp-live", 30_000, 1_000)?;
        for (cmd_id, params) in [
            ("sheet.createData", json!({ "sheet_id": "d1", "title": "Dose", "kind": "xy", "rows": 2, "cols": 1 })),
            ("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 })),
            ("project.createCheckpoint", json!({ "name": "Baseline" })),
            ("table.setCell", json!({ "sheet_id": "d1", "row": 1, "col": 0, "value": 20.0 })),
        ] {
            live.execute_and_record(&mut journal, cmd_id, params)?;
        }
        thread::sleep(Duration::from_millis(1_150));
        let (replayed, _, _) = Session::open_with_recovery(journal.abandon(), "cp-recover", 30_000, 40_000)?;
        assert_eq!(live.document(), replayed.document());
        Ok(())
    }
}

mod checkpoint_caps_and_undo_budget {

    use crate::prelude::*;

    use curvebook_engine::ErrorCode;

    #[test]
    fn r2_s07_05_checkpoint_validation_caps_cycles_and_undo_byte_budget() {
        let mut session = session_with(
            "Checkpoints Budget",
            vec![col_sheet("col-cp", "Data", &[("A", &(0..10).map(|r| r as f64).collect::<Vec<_>>()), ("B", &[])])],
        );

        // 1. Nested checkpoints stripped & corrupt/cyclic snapshots rejected safely.
        ok_cmd(&mut session, "project.createCheckpoint", json!({ "name": "cp-valid" }));
        let snap_val: Value = serde_json::from_str(&session.document().checkpoints[0].snapshot_json).unwrap();
        assert!(snap_val.get("checkpoints").is_none_or(|c| c.as_array().is_none_or(Vec::is_empty)));

        let push_cp = |base: &ProjectDocument, id: &str, name: &str, snap: String| {
            let mut d = base.clone();
            d.checkpoints.push(curvebook_doc::NamedCheckpoint {
                id: id.to_owned(),
                name: name.to_owned(),
                note: String::new(),
                created_utc: String::from("unix:100"),
                snapshot_json: snap,
            });
            Session::from_document(d)
        };
        let mut bad_sess = push_cp(session.document(), "cp-corrupt", "Corrupt", json!({ "schema_version": 9999 }).to_string());
        let err = bad_sess.execute("project.restoreCheckpoint", json!({ "id": "cp-corrupt" })).unwrap_err();
        assert!(
            matches!(err.code, ErrorCode::UnsupportedVersion | ErrorCode::BadInput | ErrorCode::CorruptData)
                && bad_sess.document().checkpoints.len() == 2
        );

        let mut cyclic_snap = serde_json::to_value(session.document()).unwrap();
        cyclic_snap["result_sheets"] =
            json!([ResultSheet::new(AnalysisSpec::new("cyc-res", "cyc-res", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap()]);
        let mut cyc_sess = push_cp(session.document(), "cp-cyc", "Cyclic", cyclic_snap.to_string());
        assert_eq!(cyc_sess.execute("project.restoreCheckpoint", json!({ "id": "cp-cyc" })).unwrap_err().code, ErrorCode::CycleDetected);

        // 2. Enforce MAX_CHECKPOINTS_PER_PROJECT = 32 cap.
        let mut cap_sess = Session::from_document(ProjectDocument::new("CapTest").unwrap());
        for i in 0..32 {
            ok_cmd(&mut cap_sess, "project.createCheckpoint", json!({ "name": format!("cp-{i}") }));
        }
        assert_eq!(cap_sess.execute("project.createCheckpoint", json!({ "name": "cp-overflow" })).unwrap_err().code, ErrorCode::ResourceLimit);

        // 3. Undo byte budget (~16 MiB) evicts old bloated snapshots cleanly without OOM.
        let mut big_doc = ProjectDocument::new("UndoBytes").unwrap();
        big_doc.add_data_sheet(col_sheet("d-big", "Big", &[("A", &[1.0; 20])])).unwrap();
        let mut pad_doc = big_doc.clone();
        pad_doc.data_sheet_mut(&SheetId::new("d-big")).unwrap().set_cell(CellCoord::new(1, 0, 0), Cell::text("x".repeat(2 * 1024 * 1024))).unwrap();
        let big_payload = serde_json::to_string(&pad_doc).unwrap();
        for i in 0..3 {
            big_doc.checkpoints.push(curvebook_doc::NamedCheckpoint {
                id: format!("pad-{i}"),
                name: format!("Pad {i}"),
                note: String::new(),
                created_utc: String::from("unix:1"),
                snapshot_json: big_payload.clone(),
            });
        }
        let mut undo_sess = Session::from_document(big_doc);
        for r in 0..5 {
            ok_cmd(&mut undo_sess, "table.setCell", json!({ "sheet_id": "d-big", "row": 0, "col": 0, "value": r as f64 + 2.0 }));
        }
        assert!((1..=3).contains(&undo_sess.undo_depth()), "unexpected undo_depth={}", undo_sess.undo_depth());
    }

    #[test]
    fn failed_crash_recovery_restores_evicted_stale_lock() {
        use curvebook_format::recovery::{
            CrashRecoveryJournal, DirectoryJournalBackend, JournalBackend, JournalLimits, JournalLockLease, MemoryJournalBackend,
        };

        // 1. In-memory backend: stale lock + corrupt snapshot -> failed recovery restores stale lease.
        let mut mem = MemoryJournalBackend::new();
        let stale = JournalLockLease::new("crashed-owner", 1_000, 5_000).unwrap();
        mem.acquire_lease(&stale, 1_000).unwrap();
        mem.write_snapshot_atomic(b"not-a-valid-curvebook-archive").unwrap();
        let err = Session::open_with_recovery(mem.clone(), "recover-owner", 5_000, 10_000).unwrap_err();
        assert_eq!(err.code, ErrorCode::CorruptData);

        // Using DirectoryJournalBackend so we can inspect disk state after failed open_with_recovery.
        let dir = crate::common::TempDir::new("wal_stale_restore");
        let mut dir_be = DirectoryJournalBackend::open_dir(&dir.path).unwrap();
        dir_be.acquire_lease(&stale, 1_000).unwrap();
        dir_be.write_snapshot_atomic(b"not-a-valid-curvebook-archive").unwrap();
        let dir_err = Session::open_dir_with_recovery(&dir.path, "recover-owner", 5_000, 10_000).unwrap_err();
        assert_eq!(dir_err.code, ErrorCode::CorruptData);
        let restored = DirectoryJournalBackend::open_dir(&dir.path).unwrap().read_lease().unwrap().expect("stale lock must be restored");
        assert_eq!(restored.owner_id, "crashed-owner");
        assert_eq!(restored.acquired_epoch_ms, 1_000);

        // 2. Failure inside CrashRecoveryJournal::open_or_recover_with_limits (journal limit exceeded).
        let dir2 = crate::common::TempDir::new("wal_journal_limit");
        let mut dir_be2 = DirectoryJournalBackend::open_dir(&dir2.path).unwrap();
        dir_be2.acquire_lease(&stale, 1_000).unwrap();
        dir_be2.append_journal_line(&"x".repeat(256)).unwrap();
        let limits = JournalLimits { max_bytes: 32, max_line_bytes: 32, max_records: 10 };
        let open_err = CrashRecoveryJournal::open_or_recover_with_limits(dir_be2, "recover-owner", 5_000, 10_000, limits).unwrap_err();
        assert!(matches!(open_err, curvebook_format::FormatError::JournalLimitExceeded { .. }));
        let restored2 = DirectoryJournalBackend::open_dir(&dir2.path).unwrap().read_lease().unwrap().expect("stale lock must survive limit error");
        assert_eq!(restored2.owner_id, "crashed-owner");
    }

    #[test]
    fn detached_worker_commit_preserves_concurrent_save_path_and_fingerprint() {
        let dir = crate::common::TempDir::new("cb1369_worker_save");
        let save_path = dir.child("saved_during_worker.curvebook");
        let mut live = Session::new();
        ok_cmd(&mut live, "sheet.createData", json!({ "sheet_id": "d1", "title": "D", "kind": "xy" }));
        ok_cmd(&mut live, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 1.0 }));
        assert!(live.file_path().is_none());

        // Spawn detached-history worker before live session is saved.
        let mut worker = live.clone_without_history();
        let worker_out = ok_cmd(&mut worker, "table.setCell", json!({ "sheet_id": "d1", "row": 1, "col": 0, "value": 2.0 }));
        assert!(worker_out.mutated);

        // Concurrent save on live session assigns path, fingerprint, clean_epoch, and clears dirty.
        ok_cmd(&mut live, "project.save", json!({ "path": save_path.to_string_lossy() }));
        let saved_path = live.file_path().expect("live path set").to_path_buf();
        let saved_clean_epoch = live.clean_epoch();
        assert!(!live.is_dirty());

        // Committing the mutating worker must preserve live path/fingerprint/clean_epoch and mark dirty=true.
        live.commit_worker_session_with_journal::<curvebook_format::recovery::MemoryJournalBackend>(
            worker,
            None,
            "table.setCell",
            &json!({ "sheet_id": "d1", "row": 1, "col": 0, "value": 2.0 }),
            true,
        )
        .expect("worker commit succeeds");
        assert_eq!(live.file_path(), Some(saved_path.as_path()));
        assert_eq!(live.clean_epoch(), saved_clean_epoch);
        assert!(live.is_dirty());

        // Subsequent save to the same path must succeed without false external-modification conflict.
        ok_cmd(&mut live, "project.save", json!({ "path": save_path.to_string_lossy() }));
        assert!(!live.is_dirty());

        // Undo after concurrent save + worker commit must also keep the saved path rather than reverting to None.
        ok_cmd(&mut live, "edit.undo", json!({}));
        assert_eq!(live.file_path(), Some(saved_path.as_path()));
    }

    #[test]
    fn randomization_and_sample_wal_crash_recovery_and_redo_are_deterministic() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_engine::services::BatchCommandStep;
        use curvebook_format::MemoryJournalBackend;
        use std::sync::atomic::AtomicBool;

        // 1. table.randomizeGroups (no seed) + undo/redo + WAL crash recovery must replay the exact schedule.
        let (mut live, mut journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "rand-wal-1", 5_000, 1_000)?;
        live.execute_and_record(
            &mut journal,
            "sheet.createData",
            json!({ "sheet_id": "src", "title": "Source", "kind": "multiple_variables", "rows": 20, "cols": 2 }),
        )?;
        for r in 0..20 {
            live.execute_and_record(&mut journal, "table.setCell", json!({ "sheet_id": "src", "row": r, "col": 0, "value": (r + 1) as f64 }))?;
            live.execute_and_record(
                &mut journal,
                "table.setCell",
                json!({ "sheet_id": "src", "row": r, "col": 1, "value": if r % 2 == 0 { "Ctrl" } else { "Tx" } }),
            )?;
        }

        let rand_out = live.execute_and_record(
            &mut journal,
            "table.randomizeGroups",
            json!({ "sheet_id": "rand-1", "groups": ["Vehicle", "Low", "High"], "subject_count": 18, "scheme": "permuted_block", "block_sizes": [6] }),
        )?;
        let rand_seed = rand_out.payload["seed"].as_u64().ok_or("missing randomizeGroups seed")?;
        let expected_rand = live.document().data_sheet(&SheetId::new("rand-1")).ok_or("missing rand-1")?.archetype.clone();

        // Undo then redo reproduces the exact same randomization schedule.
        live.execute_and_record(&mut journal, "edit.undo", json!({}))?;
        assert!(live.document().data_sheet(&SheetId::new("rand-1")).is_none());
        live.execute_and_record(&mut journal, "edit.redo", json!({}))?;
        assert_eq!(live.document().data_sheet(&SheetId::new("rand-1")).ok_or("missing rand-1 after redo")?.archetype, expected_rand);

        // 2. table.randomSampleRows (no seed) + undo/redo.
        let sample_out = live.execute_and_record(
            &mut journal,
            "table.randomSampleRows",
            json!({ "sheet_id": "samp-1", "source_sheet_id": "src", "sample_size": 8, "stratify_column": 1 }),
        )?;
        let sample_seed = sample_out.payload["seed"].as_u64().ok_or("missing randomSampleRows seed")?;
        let expected_sample = live.document().data_sheet(&SheetId::new("samp-1")).ok_or("missing samp-1")?.archetype.clone();
        live.execute_and_record(&mut journal, "edit.undo", json!({}))?;
        live.execute_and_record(&mut journal, "edit.redo", json!({}))?;
        assert_eq!(live.document().data_sheet(&SheetId::new("samp-1")).ok_or("missing samp-1 after redo")?.archetype, expected_sample);

        // 3. transform.run random_sample (no seed) + undo/redo.
        let tr_out = live.execute_and_record(
            &mut journal,
            "transform.run",
            json!({ "sheet_id": "res-samp-1", "source_sheet_id": "src", "kind": "random_sample", "sample_size": 7 }),
        )?;
        let tr_seed = tr_out.payload["seed"].as_u64().ok_or("missing transform.run random_sample seed")?;
        let expected_tr = live
            .document()
            .result_sheet(&SheetId::new("res-samp-1"))
            .and_then(|rs| rs.analyzable_data.as_ref())
            .ok_or("missing res-samp-1 analyzable data")?
            .archetype
            .clone();
        live.execute_and_record(&mut journal, "edit.undo", json!({}))?;
        live.execute_and_record(&mut journal, "edit.redo", json!({}))?;
        assert_eq!(
            live.document()
                .result_sheet(&SheetId::new("res-samp-1"))
                .and_then(|rs| rs.analyzable_data.as_ref())
                .ok_or("missing after redo")?
                .archetype,
            expected_tr
        );

        // 4. Crash & WAL recovery must replay the exact schedules/samples from materialized seeds.
        let crashed = journal.abandon();
        let (recovered, _, report) = Session::open_with_recovery(crashed, "rand-wal-rec", 5_000, 8_000)?;
        assert!(
            report.recovered_commands.iter().any(|c| c["command_id"] == "table.randomizeGroups" && c["params"]["seed"] == json!(rand_seed)),
            "WAL must materialize seed for table.randomizeGroups"
        );
        assert!(
            report.recovered_commands.iter().any(|c| c["command_id"] == "table.randomSampleRows" && c["params"]["seed"] == json!(sample_seed)),
            "WAL must materialize seed for table.randomSampleRows"
        );
        assert!(
            report.recovered_commands.iter().any(|c| c["command_id"] == "transform.run" && c["params"]["seed"] == json!(tr_seed)),
            "WAL must materialize seed for transform.run random_sample"
        );
        assert_eq!(recovered.document().data_sheet(&SheetId::new("rand-1")).ok_or("recovered rand-1")?.archetype, expected_rand);
        assert_eq!(recovered.document().data_sheet(&SheetId::new("samp-1")).ok_or("recovered samp-1")?.archetype, expected_sample);
        assert_eq!(
            recovered
                .document()
                .result_sheet(&SheetId::new("res-samp-1"))
                .and_then(|rs| rs.analyzable_data.as_ref())
                .ok_or("recovered tr")?
                .archetype,
            expected_tr
        );

        // 5. execute_typed_and_record with seed: None also materializes seeds for crash recovery.
        let (mut typed_live, mut typed_journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "rand-typed-1", 5_000, 1_000)?;
        let typed_out = typed_live.execute_typed_and_record(
            &mut typed_journal,
            curvebook_engine::EngineCommand::TableRandomizeGroups(curvebook_engine::cmd::table::RandomizeGroupsParams {
                groups: vec![
                    curvebook_engine::cmd::table::GroupSpecInput::Name(String::from("Ctrl")),
                    curvebook_engine::cmd::table::GroupSpecInput::Name(String::from("Drug")),
                ],
                subject_ids: None,
                subject_count: Some(12),
                scheme: Some(String::from("complete_balanced")),
                block_sizes: None,
                seed: None,
                sheet_id: Some(String::from("typed-rand")),
                title: None,
                info_sheet_id: None,
            }),
        )?;
        let typed_seed = typed_out.payload["seed"].as_u64().ok_or("missing typed randomizeGroups seed")?;
        let expected_typed = typed_live.document().data_sheet(&SheetId::new("typed-rand")).ok_or("typed-rand")?.archetype.clone();
        let (typed_rec, _, typed_report) = Session::open_with_recovery(typed_journal.abandon(), "rand-typed-rec", 5_000, 8_000)?;
        assert!(
            typed_report.recovered_commands.iter().any(|c| c["command_id"] == "table.randomizeGroups" && c["params"]["seed"] == json!(typed_seed)),
            "typed WAL must materialize seed"
        );
        assert_eq!(typed_rec.document().data_sheet(&SheetId::new("typed-rand")).ok_or("recovered typed-rand")?.archetype, expected_typed);

        // 6. Atomic batch with unseeded randomizeGroups + undo/redo reproduces identical schedule.
        let mut batch_sess = Session::new();
        let cancel = AtomicBool::new(false);
        let outcomes = batch_sess
            .execute_batch_atomic(
                &[BatchCommandStep::new(
                    "table.randomizeGroups",
                    json!({ "sheet_id": "batch-rand", "groups": ["A", "B", "C"], "subject_count": 15 }),
                )],
                Caller::Ui,
                &cancel,
            )
            .map_err(|e| e.error.to_string())?;
        assert!(outcomes[0].payload["seed"].as_u64().is_some_and(|s| s >= 1));
        let expected_batch = batch_sess.document().data_sheet(&SheetId::new("batch-rand")).ok_or("batch-rand")?.archetype.clone();
        ok_cmd(&mut batch_sess, "edit.undo", json!({}));
        ok_cmd(&mut batch_sess, "edit.redo", json!({}));
        assert_eq!(batch_sess.document().data_sheet(&SheetId::new("batch-rand")).ok_or("batch-rand after redo")?.archetype, expected_batch);

        Ok(())
    }
}

use std::sync::atomic::AtomicBool;

use curvebook_doc::{DataSheet, InfoSheet, TableArchetype, XyTable};
use serde_json::json;

use crate::{Session, cmd::Caller};

use super::*;
use crate::CommandOutcome;
use curvebook_doc::ErrorCode;

fn new_session(title: &str) -> Session {
    Session::from_document(ProjectDocument::new(title).unwrap())
}

fn exec_cmd(session: &mut Session, id: &str, caller: Caller, params: Value) -> Result<CommandOutcome, EngineError> {
    let cancel = AtomicBool::new(false);
    session.execute_with_caller(id, params, caller, &cancel)
}

#[test]
fn new_inspect_save_open_template_and_recalculate_round_trip() {
    let mut session = new_session("Initial");

    let r1 = exec_cmd(&mut session, "file.new", Caller::Ui, json!({ "title": "Created Via File" })).unwrap();
    assert!(r1.mutated);
    assert_eq!(session.document().title, "Created Via File");

    let r2 = exec_cmd(&mut session, "project.new", Caller::Mcp, json!({ "title": "Study Alpha" })).unwrap();
    assert!(r2.mutated);
    assert_eq!(session.document().title, "Study Alpha");

    let info = InfoSheet::new_preseeded("info-1", "Info").unwrap();
    session.doc.add_info_sheet(info).unwrap();
    let xy = XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 3).unwrap();
    let mut ds = DataSheet::new("data-1", "Dose", TableArchetype::Xy(xy)).unwrap();
    ds.info_sheet_id = Some(SheetId::new("info-1"));
    session.doc.add_data_sheet(ds).unwrap();

    let inspect = exec_cmd(&mut session, "project.inspect", Caller::Mcp, json!({ "sheet_id": "data-1" })).unwrap();
    assert!(!inspect.mutated);
    assert_eq!(inspect.payload["total_sheet_count"], json!(2));
    assert_eq!(inspect.payload["focus"]["section"], json!("Data"));

    let recalc = exec_cmd(&mut session, "project.recalculate", Caller::Mcp, json!({ "include_external_links": false })).unwrap();
    assert!(recalc.mutated);

    let dir = std::env::temp_dir().join(format!("cb-proj-cmd-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let save_path = dir.join("study.curvebook");
    let tpl_path = dir.join("nested").join("study.cbtemplate");

    let saved =
        exec_cmd(&mut session, "project.save", Caller::Cli, json!({ "path": save_path.display().to_string(), "return_bytes": true })).unwrap();
    assert!(!saved.mutated);
    assert!(save_path.exists());
    let b64 = saved.payload["bytes_base64"].as_str().unwrap().to_owned();

    let tpl_saved = exec_cmd(&mut session, "project.saveTemplate", Caller::Cli, json!({ "path": tpl_path.display().to_string() })).unwrap();
    assert!(!tpl_saved.mutated);
    assert!(tpl_path.exists());

    let mut reopened = new_session("Other");
    let opened = exec_cmd(&mut reopened, "project.open", Caller::Mcp, json!({ "bytes_base64": b64 })).unwrap();
    assert!(opened.mutated);
    assert_eq!(reopened.document().title, "Study Alpha");
    assert_eq!(reopened.document().total_sheet_count(), 2);

    let mut from_tpl = new_session("Other");
    let inst =
        exec_cmd(&mut from_tpl, "project.instantiateTemplate", Caller::Mcp, json!({ "path": tpl_path.display().to_string(), "title": "Run Two" }))
            .unwrap();
    assert!(inst.mutated);
    assert_eq!(from_tpl.document().title, "Run Two");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn checkpoints_lifecycle_and_error_codes() {
    let mut session = new_session("Checkpoints");
    let cp1 = exec_cmd(
        &mut session,
        "project.createCheckpoint",
        Caller::Ui,
        json!({ "name": "Baseline", "note": "Before edit", "timestamp_utc": "2026-01-01T00:00:00Z" }),
    )
    .unwrap();
    let cp1_id = cp1.payload["id"].as_str().unwrap().to_owned();
    assert_eq!(cp1.payload["created_utc"], json!("2026-01-01T00:00:00Z"));

    let dup_err = exec_cmd(&mut session, "project.createCheckpoint", Caller::Mcp, json!({ "name": "Dup", "id": cp1_id })).unwrap_err();
    assert_eq!(dup_err.code, ErrorCode::AlreadyExists);

    exec_cmd(&mut session, "project.new", Caller::Ui, json!({ "title": "Modified" })).unwrap();
    session.undo().unwrap();
    let xy = XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 2).unwrap();
    session.doc.add_data_sheet(DataSheet::new("d-added", "Added", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let listed = exec_cmd(&mut session, "project.listCheckpoints", Caller::Mcp, json!({})).unwrap();
    assert!(!listed.mutated);
    assert_eq!(listed.payload["count"], json!(1));
    assert!(listed.payload["checkpoints"][0].get("snapshot_json").is_none());

    let restored = exec_cmd(&mut session, "project.restoreCheckpoint", Caller::Ui, json!({ "name": "Baseline" })).unwrap();
    assert!(restored.mutated);
    assert!(session.document().data_sheet(&SheetId::new("d-added")).is_none());
    assert_eq!(session.document().checkpoints.len(), 1);

    let deleted = exec_cmd(&mut session, "project.deleteCheckpoint", Caller::Ui, json!({ "id": cp1_id })).unwrap();
    assert!(deleted.mutated);
    assert_eq!(session.document().checkpoints.len(), 0);

    let missing_err = exec_cmd(&mut session, "project.deleteCheckpoint", Caller::Mcp, json!({ "name": "Missing" })).unwrap_err();
    assert_eq!(missing_err.code, ErrorCode::NotFound);
}

fn build_future_archive_bytes(kind: &str, schema_version: u64) -> Vec<u8> {
    let mut w = curvebook_format::zip::ZipWriter::new();
    let doc_json = format!(r#"{{"schema_version":{schema_version},"title":"Future Study"}}"#).into_bytes();
    let manifest_json = format!(
        r#"{{"format":"curvebook-archive","schema_version":{schema_version},"kind":"{kind}","title":"Future Study","document_crc32":0,"sheets":[]}}"#
    )
    .into_bytes();
    w.add_file("manifest.json", manifest_json).unwrap();
    w.add_file("document.json", doc_json).unwrap();
    w.finish().unwrap()
}

#[test]
fn forward_version_save_commands_refuse_to_overwrite_existing_targets() {
    let dir = std::env::temp_dir().join(format!("cb_proj_forward_guard_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let future_ver = u64::from(curvebook_doc::CURRENT_SCHEMA_VERSION) + 1;
    let archive_path = dir.join("future.curvebook");
    let tpl_path = dir.join("future.cbtemplate");
    let archive_bytes = build_future_archive_bytes("project", future_ver);
    let tpl_bytes = build_future_archive_bytes("template", future_ver);
    std::fs::write(&archive_path, &archive_bytes).unwrap();
    std::fs::write(&tpl_path, &tpl_bytes).unwrap();

    let overflow_path = dir.join("overflow.curvebook");
    let overflow_bytes = build_future_archive_bytes("project", 9_999_999_999);
    std::fs::write(&overflow_path, &overflow_bytes).unwrap();

    let unpacked_d = dir.join("future.curvebook.d");
    std::fs::create_dir_all(&unpacked_d).unwrap();
    let manifest_vnext =
        format!(r#"{{"format":"curvebook-archive","schema_version":{future_ver},"kind":"project","title":"Future","document_crc32":0,"sheets":[]}}"#);
    let doc_vnext = format!(r#"{{"schema_version":{future_ver},"title":"Future"}}"#);
    std::fs::write(unpacked_d.join("manifest.json"), &manifest_vnext).unwrap();
    std::fs::write(unpacked_d.join("document.json"), &doc_vnext).unwrap();

    let explicit_dir = dir.join("future_unpacked_plain");
    std::fs::create_dir_all(&explicit_dir).unwrap();
    std::fs::write(explicit_dir.join("manifest.json"), &manifest_vnext).unwrap();
    std::fs::write(explicit_dir.join("document.json"), &doc_vnext).unwrap();

    let mut session = new_session("Current Writer");

    let save_err = exec_cmd(&mut session, "project.save", Caller::Cli, json!({ "path": archive_path.to_string_lossy() })).unwrap_err();
    assert_eq!(save_err.code, ErrorCode::UnsupportedVersion);
    assert_eq!(std::fs::read(&archive_path).unwrap(), archive_bytes);

    let overflow_err = exec_cmd(&mut session, "project.save", Caller::Cli, json!({ "path": overflow_path.to_string_lossy() })).unwrap_err();
    assert_eq!(overflow_err.code, ErrorCode::UnsupportedVersion);
    assert_eq!(std::fs::read(&overflow_path).unwrap(), overflow_bytes);

    let tpl_err = exec_cmd(&mut session, "project.saveTemplate", Caller::Cli, json!({ "path": tpl_path.to_string_lossy() })).unwrap_err();
    assert_eq!(tpl_err.code, ErrorCode::UnsupportedVersion);
    assert_eq!(std::fs::read(&tpl_path).unwrap(), tpl_bytes);

    let dir_err = exec_cmd(&mut session, "project.save", Caller::Cli, json!({ "path": unpacked_d.to_string_lossy() })).unwrap_err();
    assert_eq!(dir_err.code, ErrorCode::UnsupportedVersion);
    assert_eq!(std::fs::read_to_string(unpacked_d.join("manifest.json")).unwrap(), manifest_vnext);
    assert_eq!(std::fs::read_to_string(unpacked_d.join("document.json")).unwrap(), doc_vnext);

    let explicit_err =
        exec_cmd(&mut session, "project.save", Caller::Cli, json!({ "path": explicit_dir.to_string_lossy(), "unpacked": true })).unwrap_err();
    assert_eq!(explicit_err.code, ErrorCode::UnsupportedVersion);
    assert_eq!(std::fs::read_to_string(explicit_dir.join("manifest.json")).unwrap(), manifest_vnext);

    let implicit_err = exec_cmd(&mut session, "project.save", Caller::Cli, json!({ "path": explicit_dir.to_string_lossy() })).unwrap_err();
    assert_eq!(implicit_err.code, ErrorCode::UnsupportedVersion);
    assert_eq!(std::fs::read_to_string(explicit_dir.join("manifest.json")).unwrap(), manifest_vnext);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn project_open_example_loads_complete_and_starter_and_validates_inputs() {
    let mut session = new_session("Initial");
    let complete = exec_cmd(&mut session, "project.openExample", Caller::Mcp, json!({})).unwrap();
    assert_eq!(complete.payload["example_id"], "dose-response-4pl");
    assert_eq!(complete.payload["mode"], "complete");
    assert!(!session.document().graph_sheets.is_empty());

    let starter =
        exec_cmd(&mut session, "project.openExample", Caller::Cli, json!({ "example_id": "one-way-anova-tukey", "mode": "starter" })).unwrap();
    assert_eq!(starter.payload["example_id"], "one-way-anova-tukey");
    assert_eq!(starter.payload["mode"], "starter");
    assert!(!session.document().data_sheets.is_empty());

    let bad_slug = exec_cmd(&mut session, "project.openExample", Caller::Mcp, json!({ "example_id": "no-such-example" })).unwrap_err();
    assert_eq!(bad_slug.code, ErrorCode::NotFound);

    let bad_mode = exec_cmd(&mut session, "project.openExample", Caller::Mcp, json!({ "mode": "invalid" })).unwrap_err();
    assert_eq!(bad_mode.code, ErrorCode::BadInput);
}

#[test]
fn restore_checkpoint_uses_normalize_streaming_decoder_and_save_writes_fs() {
    // `project.save` with `{}` writes to the session's existing `file_path`, while inline `{ "return_bytes": true }` does not.
    assert!(crate::services::command_step_writes_filesystem("project.save", &json!({})));
    assert!(crate::services::command_step_writes_filesystem("project.save", &json!({ "path": "out.curvebook" })));
    assert!(!crate::services::command_step_writes_filesystem("project.save", &json!({ "return_bytes": true })));
    assert!(!crate::services::command_step_writes_filesystem("export.svg", &json!({ "sheet_id": "g1" })));

    // restoring a checkpoint with a dangling `axis_link_groups` member normalizes cleanly under ValidationMode::Normalize.
    let mut session = new_session("Checkpoint Normalize");
    exec_cmd(&mut session, "sheet.createData", Caller::Ui, json!({ "sheet_id": "d1", "kind": "column", "cols": 2, "rows": 3 })).unwrap();
    exec_cmd(&mut session, "graph.create", Caller::Ui, json!({ "sheet_id": "g1", "data_sheet_id": "d1" })).unwrap();
    exec_cmd(&mut session, "project.createCheckpoint", Caller::Ui, json!({ "id": "cp-norm", "name": "Norm" })).unwrap();

    let mut snap_doc = session.document().clone();
    snap_doc.checkpoints.clear();
    snap_doc.axis_link_groups.push(curvebook_doc::AxisLinkGroup {
        id: String::from("alg-1"),
        name: String::from("Linked Y"),
        axis_slot: curvebook_doc::AxisSlot::Y,
        members: vec![SheetId::new("g1"), SheetId::new("deleted-graph")],
        manual_limits: None,
    });
    let snap_json = serde_json::to_string(&snap_doc).unwrap();
    let mut host = session.document().clone();
    host.checkpoints[0].snapshot_json = snap_json;
    let mut s2 = crate::Session::from_document(host);
    let outcome = exec_cmd(&mut s2, "project.restoreCheckpoint", Caller::Ui, json!({ "id": "cp-norm" })).unwrap();
    assert_eq!(s2.document().axis_link_groups.len(), 1);
    assert_eq!(s2.document().axis_link_groups[0].members, vec![SheetId::new("g1")]);
    assert!(!outcome.warnings.is_empty(), "expected normalization warning on dangling axis_link_groups member");

    // canonical `whole_f64_to_u64` accepts up to `MAX_EXACT_INT_F64` (2^53 - 1) and rejects 2^53, negatives, fractions, NaN/Inf.
    assert_eq!(crate::cmd::analysis::whole_f64_to_u64(0.0), Some(0));
    assert_eq!(crate::cmd::analysis::whole_f64_to_u64(crate::cmd::analysis::MAX_EXACT_INT_F64), Some(9_007_199_254_740_991));
    assert_eq!(crate::cmd::analysis::whole_f64_to_u64(9_007_199_254_740_992.0), None);
    assert_eq!(crate::cmd::analysis::whole_f64_to_u64(-1.0), None);
    assert_eq!(crate::cmd::analysis::whole_f64_to_u64(1.5), None);
    assert_eq!(crate::cmd::analysis::whole_f64_to_u64(f64::NAN), None);
    assert_eq!(crate::cmd::analysis::whole_f64_to_u64(f64::INFINITY), None);

    // fast `table.setCell` with dependents validates project-wide text-byte budget and populates `cached_cell_text_bytes`.
    let mut s_fast = new_session("Fast Budget");
    exec_cmd(&mut s_fast, "sheet.createData", Caller::Ui, json!({ "sheet_id": "d-fast", "kind": "column", "cols": 1, "rows": 2 })).unwrap();
    exec_cmd(
        &mut s_fast,
        "table.setCells",
        Caller::Ui,
        json!({ "sheet_id": "d-fast", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }] }),
    )
    .unwrap();
    exec_cmd(&mut s_fast, "stats.run", Caller::Ui, json!({ "sheet_id": "r-fast", "source_sheet_id": "d-fast", "kind": "descriptive" })).unwrap();
    exec_cmd(&mut s_fast, "table.setCell", Caller::Ui, json!({ "sheet_id": "d-fast", "row": 0, "col": 0, "value": 4.0 })).unwrap();
    let mean = s_fast.document().result_sheet(&SheetId::new("r-fast")).unwrap().lookup_scalar("mean", Some(0)).unwrap();
    assert!((mean - 3.0).abs() < 1e-9);
}

/// The old CSV of a deleted sheet is removed after the new project is in place, so failing to remove it must not
/// report the save as failed or make the next save see an external change.
#[cfg(unix)]
#[test]
fn unpacked_save_succeeds_with_warning_when_a_deleted_sheets_csv_cannot_be_removed() {
    use std::os::unix::fs::PermissionsExt;

    let temp = curvebook_testkit::harness::TempDirGuard::new("unpacked_stale_csv").unwrap();
    let project = temp.path().join("study.curvebook.d");
    let sheets = project.join("sheets");
    let save = |session: &mut Session| exec_cmd(session, "project.save", Caller::Cli, json!({ "path": project.to_string_lossy(), "unpacked": true }));
    let mut session = new_session("Stale CSV");
    for id in ["keep", "gone"] {
        exec_cmd(&mut session, "sheet.createData", Caller::Ui, json!({ "sheet_id": id, "kind": "column", "cols": 1, "rows": 2 })).unwrap();
    }
    save(&mut session).unwrap();
    exec_cmd(&mut session, "sheet.delete", Caller::Ui, json!({ "sheet_id": "gone" })).unwrap();

    // Removing a file needs write access to its folder; the unchanged CSV of `keep` is not rewritten.
    std::fs::set_permissions(&sheets, std::fs::Permissions::from_mode(0o555)).unwrap();
    let outcome = save(&mut session);
    std::fs::set_permissions(&sheets, std::fs::Permissions::from_mode(0o755)).unwrap();

    let outcome = outcome.expect("the project itself was saved");
    assert!(outcome.warnings.iter().any(|w| w.contains("sheets/gone.csv") && w.contains("could not be removed")), "{:?}", outcome.warnings);
    assert!(!session.is_dirty());
    assert!(curvebook_format::open_project_unpacked_dir(&project).unwrap().data_sheet(&SheetId::new("gone")).is_none());

    exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "keep", "row": 0, "col": 0, "value": 42.0 })).unwrap();
    let next = save(&mut session).expect("the next save must not report an external change");
    assert!(next.warnings.is_empty(), "{:?}", next.warnings);
}

#[test]
fn issue_647_unpacked_project_save_surfaces_folder_flush_warning() {
    use curvebook_platform::fs::with_dir_sync_error_for_test;

    let temp = curvebook_testkit::harness::TempDirGuard::new("issue_647_unpacked_flush_warn").unwrap();
    let unpacked_plain = temp.path().join("study_plain.curvebook.d");
    let unpacked_confined = temp.path().join("study_confined.curvebook.d");

    // 1. Unconstrained path policy: a post-commit directory fsync failure must still succeed,
    //    surface the folder-flush warning through `project.save`, clear dirty, and record fingerprint.
    let mut session = new_session("Unpacked Flush Warning");
    exec_cmd(&mut session, "sheet.createData", Caller::Ui, json!({ "sheet_id": "d1", "kind": "column", "cols": 1, "rows": 2 })).unwrap();
    assert!(session.is_dirty());

    let outcome = with_dir_sync_error_for_test(&unpacked_plain, std::io::ErrorKind::StorageFull, || {
        exec_cmd(&mut session, "project.save", Caller::Cli, json!({ "path": unpacked_plain.to_string_lossy(), "unpacked": true }))
    })
    .expect("project.save must succeed with warning when post-commit folder fsync fails");
    assert!(
        outcome.warnings.iter().any(|w| w.contains("folder could not be flushed to disk")),
        "expected folder-flush warning from project.save, got {:?}",
        outcome.warnings
    );
    assert!(!session.is_dirty(), "committed unpacked save must clear dirty flag");
    assert!(session.file_fingerprint().is_some(), "committed unpacked save must capture post-save fingerprint");
    assert!(!unpacked_plain.join(".curvebook.tx").exists(), "transaction staging dir must be cleaned up");

    // Reopening yields the committed document and a follow-up edit + save works without ModifiedExternally.
    let reopened = curvebook_format::open_project_unpacked_dir(&unpacked_plain).expect("reopen unpacked dir");
    assert_eq!(reopened.title, "Unpacked Flush Warning");
    exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 42.0 })).unwrap();
    let follow_up = exec_cmd(&mut session, "project.save", Caller::Cli, json!({ "path": unpacked_plain.to_string_lossy(), "unpacked": true }))
        .expect("subsequent save after flush warning must not fail with ModifiedExternally");
    assert!(follow_up.warnings.is_empty(), "healthy follow-up save should emit no warnings: {:?}", follow_up.warnings);

    // 2. Confined WorkdirGuard path policy: same warning propagation through `save_project_unpacked_dir_in_guarded`.
    let mut confined_session = Session::new().with_path_policy(crate::ExternalPathPolicy::workdir(temp.path()).unwrap());
    exec_cmd(&mut confined_session, "project.new", Caller::Mcp, json!({ "title": "Confined Unpacked" })).unwrap();
    let confined_outcome = with_dir_sync_error_for_test(&unpacked_confined, std::io::ErrorKind::StorageFull, || {
        exec_cmd(&mut confined_session, "project.save", Caller::Mcp, json!({ "path": "study_confined.curvebook.d", "unpacked": true }))
    })
    .expect("confined project.save must succeed with folder-flush warning");
    assert!(
        confined_outcome.warnings.iter().any(|w| w.contains("folder could not be flushed to disk")),
        "expected folder-flush warning under WorkdirGuard, got {:?}",
        confined_outcome.warnings
    );
    assert!(!confined_session.is_dirty());

    // 3. Ignorable directory fsync errors (e.g. Unsupported on virtual/network FS) must NOT warn.
    let unpacked_ignorable = temp.path().join("study_ignorable.curvebook.d");
    let mut s3 = new_session("Ignorable Sync Error");
    let ignorable_outcome = with_dir_sync_error_for_test(&unpacked_ignorable, std::io::ErrorKind::Unsupported, || {
        exec_cmd(&mut s3, "project.save", Caller::Cli, json!({ "path": unpacked_ignorable.to_string_lossy(), "unpacked": true }))
    })
    .expect("ignorable dir sync error must succeed");
    assert!(ignorable_outcome.warnings.is_empty(), "Unsupported dir fsync must not warn: {:?}", ignorable_outcome.warnings);
}

#[test]
fn f22_project_merge_preserves_and_remaps_imported_axis_link_groups() {
    use curvebook_doc::{AxisLinkGroup, AxisSlot, SheetId};
    use curvebook_format::save_project_bytes;

    use crate::cmd::helpers::encode_base64;

    let build = || {
        let mut s = Session::new();
        s.execute("sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "cols": 1, "rows": 2, "auto_graph": false })).unwrap();
        s.execute("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "xy" })).unwrap();
        s.execute("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d1", "kind": "xy" })).unwrap();
        let mut doc = s.document().clone();
        doc.axis_link_groups.push(AxisLinkGroup {
            id: String::from("ax-1"),
            name: String::from("Shared Y"),
            axis_slot: AxisSlot::Y,
            members: vec![SheetId::new("g1"), SheetId::new("g2")],
            manual_limits: Some((0.0, 100.0)),
        });
        Session::from_document(doc)
    };
    let mut host = build();
    let imp = build();
    let b64 = encode_base64(&save_project_bytes(imp.document()).unwrap());
    host.execute("project.merge", json!({ "bytes_base64": b64 })).unwrap();
    let groups = &host.document().axis_link_groups;
    assert_eq!(groups.len(), 2, "project.merge must preserve imported axis_link_groups");
    assert_ne!(groups[0].id, groups[1].id, "colliding axis_link_group IDs must be renumbered");
    assert_eq!(groups[1].members, vec![SheetId::new("g1-2"), SheetId::new("g2-2")]);
    assert_eq!(groups[1].manual_limits, Some((0.0, 100.0)));
}

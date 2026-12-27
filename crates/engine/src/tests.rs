use std::sync::atomic::AtomicBool;

use curvebook_doc::{ErrorCode, SheetId};
use serde_json::json;

use super::{Caller, EngineError, Session, cmd};

#[test]
fn engine_error_formats_message() {
    let err = EngineError::new("table not found");
    assert_eq!(err.to_string(), "table not found");
}

#[test]
fn session_execute_undo_redo_and_render_smoke() {
    assert!(cmd::registry().get("sheet.createData").is_some());

    let mut session = Session::new();
    assert!(!session.is_dirty());

    let outcome =
        session.execute("sheet.createData", json!({ "sheet_id": "data-1", "title": "Dose", "graph_sheet_id": "graph-1" })).expect("create data");
    assert!(outcome.mutated);
    assert!(session.is_dirty());
    assert!(session.document().data_sheet(&SheetId::new("data-1")).is_some());

    session.execute("table.setCell", json!({ "sheet_id": "data-1", "row": 0, "col": 0, "value": 42.5 })).expect("set cell");
    let scene = session.render_sheet_scene(&SheetId::new("graph-1")).expect("render scene");
    assert!(scene.width_pt > 0.0);

    assert!(session.undo().expect("undo cell"));
    assert!(session.redo().expect("redo cell"));
    session.recalculate_all().expect("recalculate");
}

#[test]
fn host_write_helpers_enforce_reject_external_and_workdir_containment() {
    use std::path::Path;

    use crate::ExternalPathPolicy;

    let reject = Session::new().with_path_policy(ExternalPathPolicy::RejectExternal);
    let err = reject.validate_host_write_path("/tmp/nope.png").expect_err("RejectExternal must reject validation");
    assert_eq!(err.code, ErrorCode::PathEscape);
    let write_err = reject.write_host_file_atomic("/tmp/nope.png", b"data").expect_err("RejectExternal must reject write");
    assert_eq!(write_err.code, ErrorCode::PathEscape);

    let wd = std::env::temp_dir().join(format!("cb-engine-host-write-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wd);
    std::fs::create_dir_all(&wd).expect("create temp workdir");
    let guard = curvebook_platform::WorkdirGuard::new(&wd).expect("guard");
    let confined = Session::new().with_path_policy(ExternalPathPolicy::from_guard(guard));

    let esc = confined.validate_host_write_path("../outside.pdf").expect_err("traversal must fail");
    assert_eq!(esc.code, ErrorCode::PathEscape);

    let valid = confined.validate_host_write_path("nested/out.png").expect("valid inside workdir");
    assert!(Path::new(&valid).starts_with(wd.canonicalize().expect("canon wd")));
    confined.write_host_file_atomic("nested/out.png", b"png-bytes").expect("atomic write inside workdir");
    assert_eq!(std::fs::read(wd.join("nested/out.png")).expect("read written file"), b"png-bytes");

    let _ = std::fs::remove_dir_all(&wd);
}

#[test]
fn fast_set_cell_delta_preserves_mv_role_exclusion_notes_and_rollback() {
    use curvebook_doc::{
        Cell, CellCoord, CellExclusionNote, CellValue, DataSheet, MultipleVariablesTable, PlateCellOrigin, ProjectDocument, TableArchetype,
        VariableRole,
    };

    let mut mv = MultipleVariablesTable::new(1, 3).expect("mv table");
    if let Some(var) = mv.variables.get_mut(0) {
        var.role = VariableRole::Continuous;
        var.role_inferred = true;
        if let Some(slot) = var.cells.get_mut(0) {
            *slot = Cell::excluded_number(10.0);
        }
        if let Some(slot) = var.cells.get_mut(1) {
            *slot = Cell::number(20.0);
        }
        if let Some(slot) = var.cells.get_mut(2) {
            *slot = Cell::number(30.0);
        }
    }
    let mut ds = DataSheet::new(SheetId::from("mv-1"), "MV", TableArchetype::MultipleVariables(mv)).expect("mv sheet");
    ds.exclusion_notes.push(CellExclusionNote {
        coord: CellCoord::new(0, 0, 0),
        reason_tag: String::from("outlier"),
        note: String::from("pipetting outlier"),
        timestamp_utc: String::from("unix:1"),
    });
    ds.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A01") });
    ds.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(2, 0, 0), well: String::from("G12") });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add mv");
    let mut session = Session::from_document(doc);

    // First mutation validates document cleanly and primes `baseline_verified`.
    session.execute("table.setCell", json!({ "sheet_id": "mv-1", "row": 1, "col": 0, "value": 25.0 })).expect("first edit");

    // Second mutation uses O(1) cell delta fast path: replaces excluded cell with text, updating MV role, exclusion notes, and plate origin.
    session
        .execute("table.setCell", json!({ "sheet_id": "mv-1", "row": 0, "col": 0, "value": "Control", "excluded": false }))
        .expect("fast text edit");

    let ds_after = session.document().data_sheet(&SheetId::from("mv-1")).expect("mv-1");
    assert!(ds_after.exclusion_notes.is_empty(), "clearing excluded flag must clear exclusion note");
    assert_eq!(ds_after.plate_well_origin(CellCoord::new(0, 0, 0)), None, "overwriting cell value must clear plate well origin");
    assert_eq!(ds_after.plate_well_origin(CellCoord::new(2, 0, 0)), Some("G12"), "unrelated plate well origin must remain intact");
    let mv_after = match &ds_after.archetype {
        TableArchetype::MultipleVariables(t) => t,
        other => panic!("unexpected archetype: {other:?}"),
    };
    assert_eq!(mv_after.variables.first().map(|v| v.role), Some(VariableRole::Categorical));

    // Failing post-commit hook on fast path must roll back cell, MV role, notes, plate origin, and dirty state.
    let snapshot_before_fail = session.clone();
    let cancel = AtomicBool::new(false);
    let _err = session
        .execute_with_caller_and_hook(
            "table.setCell",
            json!({ "sheet_id": "mv-1", "row": 2, "col": 0, "value": 99.0 }),
            Caller::Ui,
            &cancel,
            |_, _| Err(EngineError::new("forced commit failure")),
        )
        .expect_err("forced hook error");
    assert_eq!(session, snapshot_before_fail);
    assert_eq!(
        session.document().data_sheet(&SheetId::from("mv-1")).expect("mv-1").plate_well_origin(CellCoord::new(2, 0, 0)),
        Some("G12"),
        "failed commit hook must restore plate_well_origins"
    );

    // Undo and redo must faithfully restore excluded value, exclusion note, plate well origin, and inferred Continuous role.
    assert!(session.undo().expect("undo text edit"));
    let ds_undone = session.document().data_sheet(&SheetId::from("mv-1")).expect("mv-1 undone");
    assert_eq!(ds_undone.exclusion_notes.len(), 1);
    assert_eq!(ds_undone.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"), "undo must restore cleared plate well origin");
    assert_eq!(ds_undone.cell(CellCoord::new(0, 0, 0)), Some(&Cell::excluded_number(10.0)));
    if let TableArchetype::MultipleVariables(t) = &ds_undone.archetype {
        assert_eq!(t.variables.first().map(|v| v.role), Some(VariableRole::Continuous));
    }

    assert!(session.redo().expect("redo text edit"));
    let ds_redone = session.document().data_sheet(&SheetId::from("mv-1")).expect("mv-1 redone");
    assert!(ds_redone.exclusion_notes.is_empty());
    assert_eq!(ds_redone.plate_well_origin(CellCoord::new(0, 0, 0)), None, "redo must re-clear plate well origin");
    assert_eq!(ds_redone.cell(CellCoord::new(0, 0, 0)), Some(&Cell { value: CellValue::Text(String::from("Control")), excluded: false }));
}

#[test]
fn fast_set_cell_delta_charges_single_cell_slot_budget_and_cached_decode_validates_consistently() {
    use crate::EngineCommand;
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};

    let col = ColumnTable::new(ColumnDesignHint::default(), 10, 200).expect("column table");
    let ds = DataSheet::new(SheetId::from("col-budget"), "Budget", TableArchetype::Column(col)).expect("col sheet");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add col");
    let mut session = Session::from_document(doc);

    // First edit primes `baseline_verified` with a full Snapshot entry (2000 cell slots).
    session.execute("table.setCell", json!({ "sheet_id": "col-budget", "row": 0, "col": 0, "value": 1.0 })).expect("first edit");
    assert_eq!(session.undo_stack.len(), 1);
    assert!(session.undo_stack[0].cell_slots() >= 2000);

    // Subsequent single-cell edits use `SingleCellDelta` and charge `cell_slots == 1`.
    for row in 1..6 {
        session.execute("table.setCell", json!({ "sheet_id": "col-budget", "row": row, "col": 0, "value": row as f64 })).expect("delta edit");
    }
    assert_eq!(session.undo_stack.len(), 6);
    for entry in session.undo_stack.iter().skip(1) {
        assert_eq!(entry.cell_slots(), 1, "SingleCellDelta must charge 1 cell slot, not full document size");
    }

    // Cached schema decoding must consistently accept valid payloads and reject invalid payloads across calls.
    let valid1 = EngineCommand::decode_wire("table.setCell", json!({ "sheet_id": "col-budget", "row": 0, "col": 0, "value": 42.0 }));
    let valid2 = EngineCommand::decode_wire("table.setCell", json!({ "sheet_id": "col-budget", "row": 1, "col": 0, "value": 43.0 }));
    assert!(valid1.is_ok() && valid2.is_ok());
    let invalid1 = EngineCommand::decode_wire("table.setCell", json!({ "sheet_id": "col-budget", "unknown_field": true }));
    let invalid2 = EngineCommand::decode_wire("table.setCell", json!({ "sheet_id": "col-budget", "unknown_field": true }));
    assert_eq!(invalid1.expect_err("invalid1").code, ErrorCode::BadInput);
    assert_eq!(invalid2.expect_err("invalid2").code, ErrorCode::BadInput);
}

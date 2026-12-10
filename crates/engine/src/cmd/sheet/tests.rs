use std::sync::atomic::AtomicBool;

use serde_json::json;

use crate::{Session, cmd::Caller};

use curvebook_doc::{ErrorCode, ProjectDocument, ResultStatus, SheetFolderKind, SheetId, SubcolumnMode, TableArchetype};
use serde_json::Value;

use crate::{CommandOutcome, EngineError};

fn new_session(title: &str) -> Session {
    Session::from_document(ProjectDocument::new(title).unwrap())
}

fn exec_cmd(session: &mut Session, id: &str, caller: Caller, params: Value) -> Result<CommandOutcome, EngineError> {
    let cancel = AtomicBool::new(false);
    session.execute_with_caller(id, params, caller, &cancel)
}

#[test]
fn create_select_rename_freeze_unfreeze_duplicate_and_reorder() {
    let mut session = new_session("Sheet Ops");
    let created = exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "d1", "title": "Dose", "kind": "xy", "cols": 2, "rows": 4, "auto_family": true }),
    )
    .unwrap();
    assert!(created.mutated);
    assert_eq!(created.payload["kind"], json!("Xy"));
    let info_id = created.payload["info_sheet_id"].as_str().unwrap().to_owned();
    let graph_id = created.payload["graph_sheet_id"].as_str().unwrap().to_owned();
    assert_eq!(session.document().family_anchor_sheet_id.as_ref().map(SheetId::as_str), Some("d1"));

    exec_cmd(&mut session, "sheet.select", Caller::Ui, json!({ "sheet_id": graph_id, "mode": "family" })).unwrap();
    assert_eq!(session.document().active_sheet_id.as_ref().map(SheetId::as_str), Some(graph_id.as_str()));
    assert_eq!(session.document().family_anchor_sheet_id.as_ref().map(SheetId::as_str), Some("d1"));

    exec_cmd(&mut session, "sheet.freeze", Caller::Ui, json!({ "sheet_id": "d1" })).unwrap();
    let frozen_rename = exec_cmd(&mut session, "sheet.rename", Caller::Mcp, json!({ "sheet_id": "d1", "title": "Nope" })).unwrap_err();
    assert_eq!(frozen_rename.code, ErrorCode::FrozenSheet);
    let frozen_delete = exec_cmd(&mut session, "sheet.delete", Caller::Mcp, json!({ "sheet_id": "d1" })).unwrap_err();
    assert_eq!(frozen_delete.code, ErrorCode::FrozenSheet);

    exec_cmd(&mut session, "sheet.unfreeze", Caller::Ui, json!({ "sheet_id": "d1" })).unwrap();
    exec_cmd(&mut session, "sheet.rename", Caller::Ui, json!({ "sheet_id": "d1", "title": "Renamed Dose" })).unwrap();
    assert_eq!(session.document().data_sheet(&SheetId::new("d1")).unwrap().title, "Renamed Dose");

    let fam = exec_cmd(&mut session, "sheet.duplicateFamily", Caller::Ui, json!({ "sheet_id": "d1", "prefix": "fam" })).unwrap();
    let fam_id = fam.payload["sheet_id"].as_str().unwrap().to_owned();
    assert!(fam_id.starts_with("fam"));
    assert_eq!(fam.payload["graph_sheet_ids"].as_array().unwrap().len(), 1);

    exec_cmd(&mut session, "sheet.reorder", Caller::Ui, json!({ "folder": SheetFolderKind::Data, "from_index": 0, "to_index": 1 })).unwrap();
    assert_eq!(session.document().data_sheets[1].id, SheetId::new("d1"));

    exec_cmd(&mut session, "sheet.reorder", Caller::Mcp, json!({ "section": "data", "order": ["d1", fam_id] })).unwrap();
    assert_eq!(session.document().data_sheets[0].id, SheetId::new("d1"));

    exec_cmd(&mut session, "sheet.delete", Caller::Ui, json!({ "sheet_id": "d1", "cascade": true })).unwrap();
    assert!(session.document().data_sheet(&SheetId::new("d1")).is_none());
    assert!(session.document().info_sheet(&SheetId::new(&info_id)).is_none());
    assert!(session.document().graph_sheet(&SheetId::new(&graph_id)).is_none());
}

#[test]
fn duplicate_and_clone_pipeline_handle_multivariate_and_cascade_refusal() {
    let mut session = new_session("Pipeline Ops");
    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Mcp,
        json!({
            "sheet_id": "mv-1",
            "kind": "multiple_variables",
            "rows": 3,
            "variables": ["Score", { "title": "Group", "role": "categorical" }],
            "auto_family": true
        }),
    )
    .unwrap();
    let dup = exec_cmd(&mut session, "sheet.duplicate", Caller::Ui, json!({ "sheet_id": "mv-1", "new_sheet_id": "mv-copy" })).unwrap();
    assert_eq!(dup.payload["sheet_id"], json!("mv-copy"));

    let no_cascade_err = exec_cmd(&mut session, "sheet.delete", Caller::Mcp, json!({ "sheet_id": "mv-1", "cascade": false })).unwrap_err();
    assert_eq!(no_cascade_err.code, ErrorCode::Conflict);

    let cloned =
        exec_cmd(&mut session, "sheet.clonePipeline", Caller::Ui, json!({ "sheet_id": "mv-1", "new_sheet_id": "mv-run2", "title": "Run 2" }))
            .unwrap();
    assert_eq!(cloned.payload["sheet_id"], json!("mv-run2"));
    assert_eq!(cloned.payload["graph_sheet_ids"].as_array().unwrap().len(), 1);
}

#[test]
fn create_data_accepts_replicate_and_mean_upper_lower_subcolumn_aliases() {
    let mut session = new_session("Subcolumn Aliases");
    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Cli,
        json!({
            "sheet_id": "xy_rep",
            "kind": "xy",
            "rows": 4,
            "cols": 1,
            "replicates": 3,
            "subcolumn_mode": "replicate",
            "auto_graph": false
        }),
    )
    .unwrap();
    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Cli,
        json!({
            "sheet_id": "xy_mul",
            "kind": "xy",
            "rows": 4,
            "cols": 1,
            "subcolumn_mode": "mean_upper_lower",
            "auto_graph": false
        }),
    )
    .unwrap();
    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Cli,
        json!({
            "sheet_id": "grp_mul",
            "kind": "grouped",
            "rows": 2,
            "cols": 2,
            "subcolumn_mode": "meanupperlower",
            "auto_graph": false
        }),
    )
    .unwrap();

    match &session.document().data_sheet(&SheetId::new("xy_rep")).unwrap().archetype {
        TableArchetype::Xy(xy) => assert_eq!(xy.y_subcolumn_mode, SubcolumnMode::RawReplicates(3)),
        other => panic!("expected Xy table, got {other:?}"),
    }
    match &session.document().data_sheet(&SheetId::new("xy_mul")).unwrap().archetype {
        TableArchetype::Xy(xy) => assert_eq!(xy.y_subcolumn_mode, SubcolumnMode::UpperLowerLimits),
        other => panic!("expected Xy table, got {other:?}"),
    }
    match &session.document().data_sheet(&SheetId::new("grp_mul")).unwrap().archetype {
        TableArchetype::Grouped(grp) => assert_eq!(grp.subcolumn_mode, SubcolumnMode::UpperLowerLimits),
        other => panic!("expected Grouped table, got {other:?}"),
    }
}

#[test]
fn extract_result_tab_and_analyzable_chaining_propagate_reactively() {
    let mut session = Session::from_document(ProjectDocument::new("Chained Analysis").unwrap());
    session
        .execute(
            "sheet.createData",
            json!({
                "sheet_id": "xy-1",
                "kind": "xy",
                "cols": 1,
                "rows": 6,
                "x_title": "Dose",
                "title": "Raw Curves"
            }),
        )
        .unwrap();
    session.execute("table.setXCells", json!({ "sheet_id": "xy-1", "values": [1.0, 2.0, 3.0, 4.0, 5.0, 6.0] })).unwrap();
    for (r, y) in [10.0, 22.0, 55.0, 88.0, 96.0, 99.0].iter().enumerate() {
        session.execute("table.setCell", json!({ "sheet_id": "xy-1", "row": r, "col": 0, "value": y })).unwrap();
    }

    // Direct chaining on an analyzable Transform ResultSheet (`analyzable_data`):
    session
        .execute(
            "transform.run",
            json!({
                "sheet_id": "norm-1",
                "source_sheet_id": "xy-1",
                "kind": "normalize"
            }),
        )
        .unwrap();
    session
        .execute(
            "fit.run",
            json!({
                "sheet_id": "norm-stats",
                "source_sheet_id": "norm-1",
                "kind": "linear_regression"
            }),
        )
        .unwrap();
    session
        .execute(
            "graph.create",
            json!({
                "sheet_id": "g-norm",
                "data_sheet_id": "norm-1",
                "kind": "xy"
            }),
        )
        .unwrap();
    assert_eq!(session.document().result_sheet(&SheetId::new("norm-stats")).unwrap().status, ResultStatus::UpToDate);

    // Chaining via `sheet.extractResultTab` on a non-analyzable nonlinear fit residuals tab:
    session
        .execute(
            "fit.run",
            json!({
                "sheet_id": "fit-1",
                "source_sheet_id": "xy-1",
                "kind": "nonlinear_regression",
                "emit_residuals_tab": true
            }),
        )
        .unwrap();

    let extracted = session
        .execute(
            "sheet.extractResultTab",
            json!({
                "result_sheet_id": "fit-1",
                "tab_id": "nonlinear_residuals",
                "sheet_id": "res-data",
                "archetype": "column",
                "auto_graph": true
            }),
        )
        .unwrap();
    assert_eq!(extracted.payload["sheet_id"], json!("res-data"));
    assert_eq!(extracted.payload["tab_id"], json!("nonlinear_residuals"));

    let initial_cells = match &session.document().data_sheet(&SheetId::new("res-data")).unwrap().archetype {
        TableArchetype::Column(col) => col.data_sets.iter().map(|ds| ds.cells.clone()).collect::<Vec<_>>(),
        other => panic!("expected Column table, got {other:?}"),
    };

    session
        .execute(
            "stats.run",
            json!({
                "sheet_id": "res-desc",
                "source_sheet_id": "res-data",
                "kind": "descriptive_stats"
            }),
        )
        .unwrap();
    assert_eq!(session.document().result_sheet(&SheetId::new("res-desc")).unwrap().status, ResultStatus::UpToDate);

    let initial_desc_tabs = session.document().result_sheet(&SheetId::new("res-desc")).unwrap().tabs.clone();

    // Edit upstream input cell: reactive DAG recomputes `fit-1` -> refreshes `res-data` -> recomputes `res-desc`.
    let set_out = session.execute("table.setCell", json!({ "sheet_id": "xy-1", "row": 0, "col": 0, "value": 25.0 })).unwrap();
    assert!(set_out.payload["recalculated_sheets"].as_u64().unwrap() >= 3);

    let updated_cells = match &session.document().data_sheet(&SheetId::new("res-data")).unwrap().archetype {
        TableArchetype::Column(col) => col.data_sets.iter().map(|ds| ds.cells.clone()).collect::<Vec<_>>(),
        other => panic!("expected Column table, got {other:?}"),
    };
    assert_ne!(initial_cells, updated_cells, "upstream cell edit must refresh extracted ResultTab DataSheet");
    let updated_desc = session.document().result_sheet(&SheetId::new("res-desc")).unwrap();
    assert_eq!(updated_desc.status, ResultStatus::UpToDate);
    assert_ne!(initial_desc_tabs, updated_desc.tabs, "downstream analysis on extracted DataSheet must recompute");
}

#[test]
fn sheet_rename_cascades_auto_titles_and_preserves_custom_titles() {
    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Assay A", "kind": "column", "auto_graph": true })).unwrap();
    session.execute("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 })).unwrap();
    session.execute("table.setCell", json!({ "sheet_id": "d1", "row": 1, "col": 0, "value": 12.0 })).unwrap();
    let auto_graph_id = session.document().graph_sheets[0].id.clone();
    assert_eq!(session.document().graph_sheet(&auto_graph_id).unwrap().title, "Assay A");

    // Second graph with a user-chosen custom title (including one that embeds `: <source>` suffix)
    // must NOT be overwritten on rename (`PR118-01`).
    session
        .execute("graph.create", json!({ "data_sheet_id": "d1", "sheet_id": "g-custom", "title": "Final figure: Assay A", "kind": "column" }))
        .unwrap();

    // Two analyses: one auto-titled embedding the source title, one user-renamed with `custom_title`.
    session.execute("stats.run", json!({ "sheet_id": "r-auto", "source_sheet_id": "d1", "kind": "descriptive_stats" })).unwrap();
    session
        .execute("stats.run", json!({ "sheet_id": "r-custom", "source_sheet_id": "d1", "kind": "descriptive_stats", "title": "My Custom Stats" }))
        .unwrap();
    // Give `r-auto` a source-embedding auto_title to verify cascading into ResultSheets + downstream GraphSheets.
    session.doc.result_sheet_mut(&SheetId::new("r-auto")).unwrap().analysis.auto_title = String::from("Descriptive statistics of Assay A");
    session.execute("graph.create", json!({ "data_sheet_id": "r-auto", "sheet_id": "g-from-res", "kind": "column" })).unwrap();
    assert_eq!(session.document().graph_sheet(&SheetId::new("g-from-res")).unwrap().title, "Descriptive statistics of Assay A");

    let out = session.execute("sheet.rename", json!({ "sheet_id": "d1", "title": "Dose Response" })).unwrap();
    let cascaded = out.payload["cascaded_sheet_ids"].as_array().unwrap();
    assert!(cascaded.iter().any(|v| v.as_str() == Some(auto_graph_id.as_str())));
    assert!(cascaded.iter().any(|v| v.as_str() == Some("r-auto")));
    assert!(cascaded.iter().any(|v| v.as_str() == Some("g-from-res")));

    assert_eq!(session.document().graph_sheet(&auto_graph_id).unwrap().title, "Dose Response");
    // UnifiedV1 auto-graphs leave `spec.title` empty (journal figures use captions); renaming the
    // source table cascades the binder title while keeping an empty plot title blank.
    assert_eq!(session.document().graph_sheet(&auto_graph_id).unwrap().spec.title, "");
    assert_eq!(session.document().graph_sheet(&SheetId::new("g-custom")).unwrap().title, "Final figure: Assay A");
    assert_eq!(session.document().graph_sheet(&SheetId::new("g-custom")).unwrap().spec.title, "Final figure: Assay A");
    assert_eq!(session.document().result_sheet(&SheetId::new("r-auto")).unwrap().title(), "Descriptive statistics of Dose Response");
    assert_eq!(session.document().result_sheet(&SheetId::new("r-custom")).unwrap().title(), "My Custom Stats");
    assert_eq!(session.document().graph_sheet(&SheetId::new("g-from-res")).unwrap().title, "Descriptive statistics of Dose Response");

    // Renaming a ResultSheet directly cascades to its auto-titled GraphSheet.
    session.execute("sheet.rename", json!({ "sheet_id": "r-auto", "title": "Summary Table" })).unwrap();
    assert_eq!(session.document().result_sheet(&SheetId::new("r-auto")).unwrap().title(), "Summary Table");
    assert_eq!(session.document().graph_sheet(&SheetId::new("g-from-res")).unwrap().title, "Summary Table");

    // Undo restores previous titles atomically.
    session.undo().unwrap();
    assert_eq!(session.document().graph_sheet(&SheetId::new("g-from-res")).unwrap().title, "Descriptive statistics of Dose Response");
    session.undo().unwrap();
    assert_eq!(session.document().data_sheet(&SheetId::new("d1")).unwrap().title, "Assay A");
    assert_eq!(session.document().graph_sheet(&auto_graph_id).unwrap().title, "Assay A");
    assert_eq!(session.document().result_sheet(&SheetId::new("r-auto")).unwrap().title(), "Descriptive statistics of Assay A");
}

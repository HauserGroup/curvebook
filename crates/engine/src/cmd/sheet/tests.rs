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

#[test]
fn apply_pipeline_replays_chained_xy_fit_graph_hooks_and_undoes_atomically() {
    let mut session = new_session("Apply Pipeline XY");
    // Donor XY table with 4PL dose-response curve (LogEC50 = -6.0)
    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "donor-xy", "title": "Compound A", "kind": "xy", "cols": 1, "rows": 7, "auto_family": true }),
    )
    .unwrap();
    let xs = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0];
    let donor_ys = [5.0, 6.0, 14.0, 52.0, 90.0, 98.0, 99.0];
    exec_cmd(&mut session, "table.setXCells", Caller::Ui, json!({ "sheet_id": "donor-xy", "values": xs })).unwrap();
    for (r, &y) in donor_ys.iter().enumerate() {
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "donor-xy", "row": r, "col": 0, "value": y })).unwrap();
    }

    // Chained pipeline on donor: Transform (Normalize) -> 4PL fit -> Styled Graph with overlay, manual limits, point override, and hook title
    exec_cmd(
        &mut session,
        "transform.run",
        Caller::Ui,
        json!({ "sheet_id": "donor-norm", "source_sheet_id": "donor-xy", "kind": "normalize", "title": "Normalized" }),
    )
    .unwrap();
    exec_cmd(
        &mut session,
        "fit.run",
        Caller::Ui,
        json!({
            "sheet_id": "donor-fit",
            "source_sheet_id": "donor-norm",
            "kind": "nonlinear_regression",
            "equation_id": "log_agonist_vs_response_variable_slope",
            "title": "4PL Fit"
        }),
    )
    .unwrap();
    let donor_graph_out = exec_cmd(
        &mut session,
        "graph.create",
        Caller::Ui,
        json!({ "sheet_id": "donor-norm-graph", "data_sheet_id": "donor-norm", "title": "Normalized Curve", "kind": "xy" }),
    )
    .unwrap();
    let donor_graph_id = SheetId::new(donor_graph_out.payload["sheet_id"].as_str().unwrap());
    exec_cmd(
        &mut session,
        "graph.setSpec",
        Caller::Ui,
        json!({
            "sheet_id": donor_graph_id.as_str(),
            "title": "EC50 {{result:donor-fit:0:LogEC50}}",
            "spec": { "frame_preset": "PlainBoxed" }
        }),
    )
    .unwrap();
    exec_cmd(&mut session, "graph.setAxes", Caller::Ui, json!({ "sheet_id": donor_graph_id.as_str(), "y_axis": { "min": 0.0, "max": 120.0 } }))
        .unwrap();
    exec_cmd(
        &mut session,
        "graph.setRegressionOverlay",
        Caller::Ui,
        json!({ "sheet_id": donor_graph_id.as_str(), "all_series": true, "result_sheet_id": "donor-fit", "show_confidence_band": true }),
    )
    .unwrap();
    exec_cmd(
        &mut session,
        "graph.formatSelectedPoints",
        Caller::Ui,
        json!({ "sheet_id": donor_graph_id.as_str(), "points": [{ "series_index": 0, "point_index": 2 }], "size_pt": 9.0 }),
    )
    .unwrap();

    // Two already-populated target XY tables with shifted potencies (LogEC50 ~ -5.0 and -7.0)
    // Target 1 has an untouched uninitialized default graph; Target 2 has an initialized graph that must NOT be removed.
    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "tgt-1", "title": "Compound B", "kind": "xy", "cols": 1, "rows": 7, "auto_graph": true }),
    )
    .unwrap();
    let tgt1_ys = [5.0, 5.5, 6.5, 14.0, 52.0, 90.0, 98.0];
    exec_cmd(&mut session, "table.setXCells", Caller::Ui, json!({ "sheet_id": "tgt-1", "values": xs })).unwrap();
    for (r, &y) in tgt1_ys.iter().enumerate() {
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "tgt-1", "row": r, "col": 0, "value": y })).unwrap();
    }
    let tgt1_uninit_graph =
        session.document().graph_sheets.iter().find(|g| g.spec.primary_source_sheet_id == SheetId::new("tgt-1")).unwrap().id.clone();
    assert!(!session.document().graph_sheet(&tgt1_uninit_graph).unwrap().initialized);

    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "tgt-2", "title": "Compound C", "kind": "xy", "cols": 1, "rows": 7, "auto_graph": true }),
    )
    .unwrap();
    let tgt2_ys = [6.0, 14.0, 52.0, 90.0, 98.0, 99.0, 99.5];
    exec_cmd(&mut session, "table.setXCells", Caller::Ui, json!({ "sheet_id": "tgt-2", "values": xs })).unwrap();
    for (r, &y) in tgt2_ys.iter().enumerate() {
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "tgt-2", "row": r, "col": 0, "value": y })).unwrap();
    }
    let tgt2_init_graph =
        session.document().graph_sheets.iter().find(|g| g.spec.primary_source_sheet_id == SheetId::new("tgt-2")).unwrap().id.clone();
    exec_cmd(&mut session, "graph.initialize", Caller::Ui, json!({ "sheet_id": tgt2_init_graph.as_str(), "kind": "xy" })).unwrap();

    let sheets_before = session.document().total_sheet_count();
    let out = exec_cmd(
        &mut session,
        "sheet.applyPipeline",
        Caller::Ui,
        json!({
            "donor_sheet_id": "donor-xy",
            "target_sheet_ids": ["tgt-1", "tgt-2"],
            "replace_uninitialized_graphs": true,
            "reset_manual_axis_limits": true
        }),
    )
    .unwrap();
    assert!(out.mutated);
    assert_eq!(out.payload["result_sheet_ids"].as_array().unwrap().len(), 4);
    assert_eq!(out.payload["graph_sheet_ids"].as_array().unwrap().len(), 2);

    // Untouched uninitialized graph on tgt-1 was replaced; initialized graph on tgt-2 was preserved.
    assert!(session.document().graph_sheet(&tgt1_uninit_graph).is_none());
    assert!(session.document().graph_sheet(&tgt2_init_graph).is_some());

    // Verify tgt-1's chained fit converged to ~-5.0 and tgt-2's converged to ~-7.0, distinct from donor's ~-6.0.
    let t1_res_ids = out.payload["targets"][0]["result_sheet_ids"].as_array().unwrap();
    let t2_res_ids = out.payload["targets"][1]["result_sheet_ids"].as_array().unwrap();
    let t1_fit_id = SheetId::new(t1_res_ids[1].as_str().unwrap());
    let t2_fit_id = SheetId::new(t2_res_ids[1].as_str().unwrap());
    let donor_ec50 = session.document().result_sheet(&SheetId::new("donor-fit")).unwrap().lookup_scalar("LogEC50", Some(0)).unwrap();
    let t1_ec50 = session.document().result_sheet(&t1_fit_id).unwrap().lookup_scalar("LogEC50", Some(0)).unwrap();
    let t2_ec50 = session.document().result_sheet(&t2_fit_id).unwrap().lookup_scalar("LogEC50", Some(0)).unwrap();
    assert!((donor_ec50 - (-6.0)).abs() < 0.25, "donor LogEC50={donor_ec50}");
    assert!((t1_ec50 - (-5.0)).abs() < 0.25, "tgt-1 LogEC50={t1_ec50}");
    assert!((t2_ec50 - (-7.0)).abs() < 0.25, "tgt-2 LogEC50={t2_ec50}");

    // Verify cloned graph has remapped overlay + hook title, cleared point overrides, and auto-scaled Y limits.
    let t1_graph_id = SheetId::new(out.payload["targets"][0]["graph_sheet_ids"][0].as_str().unwrap());
    let t1_gs = session.document().graph_sheet(&t1_graph_id).unwrap();
    assert!(t1_gs.spec.point_overrides.is_empty(), "donor point overrides must not copy to target");
    assert_eq!(t1_gs.spec.y_axis.segments[0].min, None);
    assert_eq!(t1_gs.spec.y_axis.segments[0].max, None);
    assert!(t1_gs.spec.title.contains(t1_fit_id.as_str()), "title hook must remap to tgt-1 fit: {}", t1_gs.spec.title);
    assert_eq!(t1_gs.spec.series[0].regression_overlay.as_ref().map(|o| &o.result_sheet_id), Some(&t1_fit_id));

    // Single undo reverts the entire multi-target batch atomically (including restoring tgt-1's placeholder graph).
    session.undo().unwrap();
    assert_eq!(session.document().total_sheet_count(), sheets_before);
    assert!(session.document().graph_sheet(&tgt1_uninit_graph).is_some());
    assert!(session.document().result_sheet(&t1_fit_id).is_none());
}

#[test]
fn apply_pipeline_reconciles_column_growth_shrink_and_mv_header_reordering() {
    let mut session = new_session("Apply Pipeline Shapes");
    // 1. Donor Column table (2 columns) with descriptive stats + initialized graph -> Target with 4 columns (growth) & Target with 1 column (shrink)
    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "col-donor", "title": "Donor 2-Col", "kind": "column", "cols": 2, "rows": 3, "auto_graph": true }),
    )
    .unwrap();
    for (c, vals) in [[10.0, 12.0, 14.0], [20.0, 22.0, 24.0]].iter().enumerate() {
        for (r, &v) in vals.iter().enumerate() {
            exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "col-donor", "row": r, "col": c, "value": v })).unwrap();
        }
    }
    exec_cmd(&mut session, "stats.run", Caller::Ui, json!({ "sheet_id": "col-res", "source_sheet_id": "col-donor", "kind": "descriptive_stats" }))
        .unwrap();
    let donor_gid = session.document().graph_sheets[0].id.clone();
    exec_cmd(&mut session, "graph.initialize", Caller::Ui, json!({ "sheet_id": donor_gid.as_str(), "kind": "column" })).unwrap();

    // Wide 4-column target
    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "col-wide", "title": "Wide 4-Col", "kind": "column", "cols": 4, "rows": 3, "auto_graph": false }),
    )
    .unwrap();
    for c in 0..4 {
        for r in 0..3 {
            exec_cmd(
                &mut session,
                "table.setCell",
                Caller::Ui,
                json!({ "sheet_id": "col-wide", "row": r, "col": c, "value": (c as f64 + 1.0) * 10.0 + r as f64 }),
            )
            .unwrap();
        }
    }
    let wide_out = exec_cmd(
        &mut session,
        "sheet.applyPipeline",
        Caller::Ui,
        json!({ "donor_sheet_id": "col-donor", "sheet_id": "col-wide", "prefix": "Batch " }),
    )
    .unwrap();
    let wide_gid = SheetId::new(wide_out.payload["graph_sheet_ids"][0].as_str().unwrap());
    let wide_gs = session.document().graph_sheet(&wide_gid).unwrap();
    assert_eq!(wide_gs.spec.series.len(), 4, "graph series must extend to cover all 4 target datasets");
    assert!(wide_gs.title.starts_with("Batch "), "prefix should be applied to created graph title: {}", wide_gs.title);

    // Narrow 1-column target
    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "col-narrow", "title": "Narrow 1-Col", "kind": "column", "cols": 1, "rows": 3, "auto_graph": false }),
    )
    .unwrap();
    for r in 0..3 {
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "col-narrow", "row": r, "col": 0, "value": 5.0 + r as f64 }))
            .unwrap();
    }
    let narrow_out =
        exec_cmd(&mut session, "sheet.applyPipeline", Caller::Ui, json!({ "donor_sheet_id": "col-donor", "sheet_id": "col-narrow" })).unwrap();
    let narrow_gid = SheetId::new(narrow_out.payload["graph_sheet_ids"][0].as_str().unwrap());
    assert_eq!(session.document().graph_sheet(&narrow_gid).unwrap().spec.series.len(), 1);
    assert!(!narrow_out.warnings.is_empty(), "dropping excess series should emit a warning");

    // 2. MultipleVariables header-name matching under reordered columns ([Age, Group, Score] -> [Score, Age, Group])
    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Ui,
        json!({
            "sheet_id": "mv-donor",
            "title": "MV Donor",
            "kind": "multiple_variables",
            "rows": 4,
            "variables": [
                { "title": "Age", "role": "continuous" },
                { "title": "Group", "role": "categorical" },
                { "title": "Score", "role": "continuous" }
            ],
            "auto_graph": false
        }),
    )
    .unwrap();
    for (r, (age, grp, score)) in [(20.0, "Ctrl", 10.0), (25.0, "Ctrl", 12.0), (30.0, "Drug", 30.0), (35.0, "Drug", 32.0)].iter().enumerate() {
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "mv-donor", "row": r, "col": 0, "value": age })).unwrap();
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "mv-donor", "row": r, "col": 1, "value": grp })).unwrap();
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "mv-donor", "row": r, "col": 2, "value": score })).unwrap();
    }
    exec_cmd(
        &mut session,
        "stats.run",
        Caller::Ui,
        json!({ "sheet_id": "mv-ttest", "source_sheet_id": "mv-donor", "kind": "unpaired_t", "mv_group_column": 1, "mv_response_column": 2 }),
    )
    .unwrap();

    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Ui,
        json!({
            "sheet_id": "mv-target",
            "title": "MV Reordered",
            "kind": "multiple_variables",
            "rows": 4,
            "variables": [
                { "title": "Score", "role": "continuous" },
                { "title": "Age", "role": "continuous" },
                { "title": "Group", "role": "categorical" }
            ],
            "auto_graph": false
        }),
    )
    .unwrap();
    for (r, (score, age, grp)) in [(100.0, 20.0, "Ctrl"), (102.0, 25.0, "Ctrl"), (200.0, 30.0, "Drug"), (202.0, 35.0, "Drug")].iter().enumerate() {
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "mv-target", "row": r, "col": 0, "value": score })).unwrap();
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "mv-target", "row": r, "col": 1, "value": age })).unwrap();
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "mv-target", "row": r, "col": 2, "value": grp })).unwrap();
    }

    let mv_out = exec_cmd(&mut session, "sheet.applyPipeline", Caller::Ui, json!({ "donor_sheet_id": "mv-donor", "sheet_id": "mv-target" })).unwrap();
    let mv_res_id = SheetId::new(mv_out.payload["result_sheet_ids"][0].as_str().unwrap());
    let mv_rs = session.document().result_sheet(&mv_res_id).unwrap();
    assert_eq!(mv_rs.status, ResultStatus::UpToDate);
    if let curvebook_doc::AnalysisKind::TwoGroupComparison(spec) = &mv_rs.analysis.kind {
        assert_eq!(spec.mv_group_column, Some(2), "Group moved from col 1 -> col 2");
        assert_eq!(spec.mv_response_column, Some(0), "Score moved from col 2 -> col 0");
    } else {
        panic!("expected TwoGroupComparison");
    }
}

#[test]
fn apply_pipeline_rejects_incompatible_archetypes_self_and_empty_donors_atomically() {
    let mut session = new_session("Apply Pipeline Guards");
    exec_cmd(&mut session, "sheet.createData", Caller::Ui, json!({ "sheet_id": "xy-1", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": true }))
        .unwrap();
    exec_cmd(&mut session, "sheet.createData", Caller::Ui, json!({ "sheet_id": "xy-2", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false }))
        .unwrap();
    exec_cmd(
        &mut session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "col-1", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false }),
    )
    .unwrap();

    // Donor has only an uninitialized default graph and no analyses -> BadInput
    let empty_err = exec_cmd(&mut session, "sheet.applyPipeline", Caller::Ui, json!({ "donor_sheet_id": "xy-1", "sheet_id": "xy-2" })).unwrap_err();
    assert_eq!(empty_err.code, ErrorCode::BadInput);

    // Add a live analysis to xy-1
    for r in 0..3 {
        exec_cmd(&mut session, "table.setXCells", Caller::Ui, json!({ "sheet_id": "xy-1", "row": r, "value": r as f64 + 1.0 })).unwrap();
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "xy-1", "row": r, "col": 0, "value": r as f64 * 2.0 + 1.0 }))
            .unwrap();
    }
    exec_cmd(&mut session, "fit.run", Caller::Ui, json!({ "sheet_id": "lin-1", "source_sheet_id": "xy-1", "kind": "linear_regression" })).unwrap();

    // Self-only target -> BadInput
    let self_err = exec_cmd(&mut session, "sheet.applyPipeline", Caller::Ui, json!({ "donor_sheet_id": "xy-1", "sheet_id": "xy-1" })).unwrap_err();
    assert_eq!(self_err.code, ErrorCode::BadInput);

    // Mixed batch containing an incompatible archetype -> atomic BadInput (zero new sheets)
    let count_before = session.document().total_sheet_count();
    let compat_err =
        exec_cmd(&mut session, "sheet.applyPipeline", Caller::Ui, json!({ "donor_sheet_id": "xy-1", "target_sheet_ids": ["xy-2", "col-1"] }))
            .unwrap_err();
    assert_eq!(compat_err.code, ErrorCode::BadInput);
    assert_eq!(session.document().total_sheet_count(), count_before);
}

#[test]
fn sheet_set_color_tag_sets_clears_and_undoes_across_all_sections() {
    use curvebook_palette::Rgba8;

    let mut session = new_session("Color Tags");
    exec_cmd(&mut session, "sheet.createData", Caller::Ui, json!({ "sheet_id": "d1", "kind": "column", "cols": 2, "rows": 3, "auto_family": true }))
        .unwrap();
    for r in 0..3 {
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "d1", "row": r, "col": 0, "value": (r + 1) as f64 })).unwrap();
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "d1", "row": r, "col": 1, "value": (r + 5) as f64 })).unwrap();
    }
    exec_cmd(&mut session, "stats.run", Caller::Ui, json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "descriptive" })).unwrap();
    exec_cmd(&mut session, "layout.create", Caller::Ui, json!({ "sheet_id": "l1", "title": "Layout 1" })).unwrap();

    let info_id = session.document().info_sheets[0].id.clone();
    let graph_id = session.document().graph_sheets[0].id.clone();
    let targets = [SheetId::new("d1"), info_id, SheetId::new("r1"), graph_id, SheetId::new("l1")];

    for sid in &targets {
        let out = exec_cmd(&mut session, "sheet.setColorTag", Caller::Ui, json!({ "sheet_id": sid.as_str(), "color": "#FFE680" })).unwrap();
        assert_eq!(out.payload["color"], json!({ "r": 0xFF, "g": 0xE6, "b": 0x80, "a": 0xFF }));
        assert_eq!(session.document().sheet_color_tag(sid), Some(Some(Rgba8::rgb(0xFF, 0xE6, 0x80))));
    }

    // Undo restores previous None on the last tagged sheet; redo re-applies.
    exec_cmd(&mut session, "edit.undo", Caller::Ui, json!({})).unwrap();
    assert_eq!(session.document().sheet_color_tag(&SheetId::new("l1")), Some(None));
    exec_cmd(&mut session, "edit.redo", Caller::Ui, json!({})).unwrap();
    assert_eq!(session.document().sheet_color_tag(&SheetId::new("l1")), Some(Some(Rgba8::rgb(0xFF, 0xE6, 0x80))));

    // Clear tag via null and via Rgba8 object + invalid color rejection.
    exec_cmd(&mut session, "sheet.setColorTag", Caller::Ui, json!({ "sheet_id": "d1", "color": null })).unwrap();
    assert_eq!(session.document().sheet_color_tag(&SheetId::new("d1")), Some(None));
    exec_cmd(&mut session, "sheet.setColorTag", Caller::Ui, json!({ "sheet_id": "d1", "color": { "r": 168, "g": 208, "b": 255, "a": 255 } }))
        .unwrap();
    assert_eq!(session.document().sheet_color_tag(&SheetId::new("d1")), Some(Some(Rgba8::rgb(168, 208, 255))));

    let bad = exec_cmd(&mut session, "sheet.setColorTag", Caller::Ui, json!({ "sheet_id": "d1", "color": "not-a-color" })).unwrap_err();
    assert_eq!(bad.code, ErrorCode::BadInput);
    let missing = exec_cmd(&mut session, "sheet.setColorTag", Caller::Ui, json!({ "sheet_id": "missing", "color": "#FFE680" })).unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

#[test]
fn result_sheet_freeze_pauses_recalc_tracks_stale_and_unfreezes_cleanly() {
    let mut session = new_session("Result Freeze");
    exec_cmd(&mut session, "sheet.createData", Caller::Ui, json!({ "sheet_id": "d1", "kind": "column", "cols": 1, "rows": 3, "auto_graph": true }))
        .unwrap();
    for (r, v) in [10.0, 20.0, 30.0].into_iter().enumerate() {
        exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "d1", "row": r, "col": 0, "value": v })).unwrap();
    }
    exec_cmd(&mut session, "stats.run", Caller::Ui, json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "descriptive" })).unwrap();
    let initial_mean = session.document().result_sheet(&SheetId::new("r1")).unwrap().lookup_scalar("mean", Some(0)).unwrap();
    assert!((initial_mean - 20.0).abs() < 1e-9);

    // Freeze ResultSheet.
    let freeze_out = exec_cmd(&mut session, "sheet.freeze", Caller::Ui, json!({ "sheet_id": "r1" })).unwrap();
    assert_eq!(freeze_out.payload["frozen"], json!(true));
    assert!(session.document().result_sheet(&SheetId::new("r1")).unwrap().frozen);
    assert_eq!(session.document().result_sheet(&SheetId::new("r1")).unwrap().status, ResultStatus::UpToDate);

    // Mutations on frozen ResultSheet are rejected with FrozenSheet.
    assert_eq!(
        exec_cmd(&mut session, "sheet.rename", Caller::Ui, json!({ "sheet_id": "r1", "title": "Nope" })).unwrap_err().code,
        ErrorCode::FrozenSheet
    );
    assert_eq!(exec_cmd(&mut session, "sheet.delete", Caller::Ui, json!({ "sheet_id": "r1" })).unwrap_err().code, ErrorCode::FrozenSheet);
    assert_eq!(exec_cmd(&mut session, "analysis.run", Caller::Ui, json!({ "sheet_id": "r1" })).unwrap_err().code, ErrorCode::FrozenSheet);

    // Editing upstream DataSheet preserves frozen snapshot values and marks status FrozenStale.
    exec_cmd(&mut session, "table.setCell", Caller::Ui, json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 100.0 })).unwrap();
    let rs_frozen = session.document().result_sheet(&SheetId::new("r1")).unwrap();
    assert!(rs_frozen.frozen);
    assert_eq!(rs_frozen.status, ResultStatus::FrozenStale);
    assert!((rs_frozen.lookup_scalar("mean", Some(0)).unwrap() - 20.0).abs() < 1e-9, "frozen snapshot must preserve original mean");

    // Unfreezing restores live recalculation and updates the mean to (100+20+30)/3 = 50.
    let unfreeze_out = exec_cmd(&mut session, "sheet.unfreeze", Caller::Ui, json!({ "sheet_id": "r1" })).unwrap();
    assert_eq!(unfreeze_out.payload["frozen"], json!(false));
    let rs_live = session.document().result_sheet(&SheetId::new("r1")).unwrap();
    assert!(!rs_live.frozen);
    assert_eq!(rs_live.status, ResultStatus::UpToDate);
    assert!((rs_live.lookup_scalar("mean", Some(0)).unwrap() - 50.0).abs() < 1e-9);

    // GraphSheet freezing remains deferred (R24.2) and returns BadInput.
    let g_id = session.document().graph_sheets[0].id.clone();
    let g_err = exec_cmd(&mut session, "sheet.freeze", Caller::Ui, json!({ "sheet_id": g_id.as_str() })).unwrap_err();
    assert_eq!(g_err.code, ErrorCode::BadInput);
}

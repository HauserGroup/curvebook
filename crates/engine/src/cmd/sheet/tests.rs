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

#[test]
fn wave13_sheet_pipeline_prune_clone_reorder_fingerprint_and_self_cycle() {
    // `sheet.applyPipeline` preserves explicit `BlandAltmanSpec.xy_compare_x_vs_y`.
    let mut s = new_session("Wave13 Sheet");
    exec_cmd(&mut s, "sheet.createData", Caller::Ui, json!({ "sheet_id": "xy-donor", "kind": "xy", "cols": 2, "rows": 4 })).unwrap();
    exec_cmd(&mut s, "sheet.createData", Caller::Ui, json!({ "sheet_id": "xy-target", "kind": "xy", "cols": 2, "rows": 4 })).unwrap();
    for sid in ["xy-donor", "xy-target"] {
        exec_cmd(&mut s, "table.setXCells", Caller::Ui, json!({ "sheet_id": sid, "start_row": 0, "values": [1.0, 2.0, 3.0, 4.0] })).unwrap();
        exec_cmd(
            &mut s,
            "table.setCells",
            Caller::Ui,
            json!({
                "sheet_id": sid,
                "edits": [
                    { "row": 0, "col": 0, "value": 1.1 }, { "row": 1, "col": 0, "value": 2.2 },
                    { "row": 2, "col": 0, "value": 2.9 }, { "row": 3, "col": 0, "value": 4.1 },
                    { "row": 0, "col": 1, "value": 10.0 }, { "row": 1, "col": 1, "value": 20.0 },
                    { "row": 2, "col": 1, "value": 30.0 }, { "row": 3, "col": 1, "value": 40.0 }
                ]
            }),
        )
        .unwrap();
    }
    exec_cmd(
        &mut s,
        "stats.run",
        Caller::Ui,
        json!({ "sheet_id": "ba-donor", "source_sheet_id": "xy-donor", "kind": "bland_altman", "xy_compare_x_vs_y": true }),
    )
    .unwrap();
    let app =
        exec_cmd(&mut s, "sheet.applyPipeline", Caller::Ui, json!({ "donor_sheet_id": "xy-donor", "target_sheet_ids": ["xy-target"] })).unwrap();
    let cloned_res_id = app.payload["targets"][0]["result_sheet_ids"][0].as_str().unwrap();
    let cloned_rs = s.document().result_sheet(&SheetId::new(cloned_res_id)).unwrap();
    match &cloned_rs.analysis.kind {
        curvebook_doc::AnalysisKind::BlandAltman(ba) => assert_eq!(ba.xy_compare_x_vs_y, Some(true)),
        other => panic!("expected BlandAltman, got {other:?}"),
    }

    // + `sheet.delete` prunes MonteCarloSimulation refs, protrusion_grid placements, keep_own_axis_label_panel_ids, and legacy_unverified_links.
    let mut s_del = new_session("Wave13 Prune");
    exec_cmd(&mut s_del, "sheet.createData", Caller::Ui, json!({ "sheet_id": "d1", "kind": "column", "cols": 1, "rows": 3 })).unwrap();
    exec_cmd(&mut s_del, "table.setCells", Caller::Ui, json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 2, "col": 0, "value": 3.0 }] })).unwrap();
    exec_cmd(&mut s_del, "stats.run", Caller::Ui, json!({ "sheet_id": "r-target", "source_sheet_id": "d1", "kind": "descriptive" })).unwrap();
    exec_cmd(&mut s_del, "graph.create", Caller::Ui, json!({ "sheet_id": "g-del", "data_sheet_id": "d1" })).unwrap();
    exec_cmd(&mut s_del, "layout.create", Caller::Ui, json!({ "sheet_id": "l-1", "title": "L1" })).unwrap();
    exec_cmd(&mut s_del, "layout.addPanel", Caller::Ui, json!({ "sheet_id": "l-1", "kind": "graph", "graph_sheet_id": "g-del" })).unwrap();
    let panel_id = s_del.document().layout_sheet(&SheetId::new("l-1")).unwrap().spec.items[0].id().to_owned();
    {
        let mut doc = s_del.document().clone();
        let mut mc_spec = curvebook_doc::MonteCarloSpec { downstream_result_sheet_id: Some(SheetId::new("r-target")), ..Default::default() };
        mc_spec.tracked_scalars.push(curvebook_doc::MonteCarloTrackedScalar {
            label: String::from("mean"),
            parameter_key: String::from("mean"),
            data_set_index: Some(0),
            result_sheet_id: Some(SheetId::new("r-target")),
        });
        let mc_rs = curvebook_doc::ResultSheet::new(
            curvebook_doc::AnalysisSpec::new("r-mc", "d1", curvebook_doc::AnalysisKind::MonteCarloSimulation(mc_spec)).unwrap(),
        )
        .unwrap();
        doc.add_result_sheet(mc_rs).unwrap();
        let lay = doc.layout_sheet_mut(&SheetId::new("l-1")).unwrap();
        lay.spec.protrusion_grid.placements.push(curvebook_doc::GridPanelPlacement::new(panel_id.clone(), 0, 0));
        lay.spec.keep_own_axis_label_panel_ids.push(panel_id.clone());
        doc.legacy_unverified_links.push(curvebook_doc::LegacyLinkRef { sheet_id: SheetId::new("g-del"), region_id: String::from("reg-1") });
        s_del = crate::Session::from_document(doc);
    }
    {
        let mut doc = s_del.document().clone();
        let to_del: std::collections::HashSet<SheetId> = [SheetId::new("r-target")].into_iter().collect();
        super::create_delete::prune_deleted_sheets(&mut doc, &to_del);
        if let curvebook_doc::AnalysisKind::MonteCarloSimulation(mc) = &doc.result_sheet(&SheetId::new("r-mc")).unwrap().analysis.kind {
            assert_eq!(mc.downstream_result_sheet_id, None);
            assert_eq!(mc.tracked_scalars[0].result_sheet_id, None);
        } else {
            panic!("expected MonteCarloSimulation");
        }
    }
    exec_cmd(&mut s_del, "sheet.delete", Caller::Ui, json!({ "sheet_id": "g-del", "cascade": true })).unwrap();
    let lay = s_del.document().layout_sheet(&SheetId::new("l-1")).unwrap();
    assert!(lay.spec.protrusion_grid.placements.is_empty());
    assert!(lay.spec.keep_own_axis_label_panel_ids.is_empty());
    assert!(s_del.document().legacy_unverified_links.is_empty());

    // `sheet.duplicateFamily { clear_data: false }` remaps `analyzable_data.{info_sheet_id, linked_regions, floating_notes}`.
    let mut s_fam = new_session("Wave13 Family");
    exec_cmd(
        &mut s_fam,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "df1", "kind": "column", "cols": 1, "rows": 2, "auto_info": true, "info_sheet_id": "inf1" }),
    )
    .unwrap();
    exec_cmd(
        &mut s_fam,
        "table.setCells",
        Caller::Ui,
        json!({ "sheet_id": "df1", "edits": [{ "row": 0, "col": 0, "value": 2.0 }, { "row": 1, "col": 0, "value": 4.0 }] }),
    )
    .unwrap();
    exec_cmd(&mut s_fam, "transform.run", Caller::Ui, json!({ "sheet_id": "tr1", "source_sheet_id": "df1", "kind": "normalize" })).unwrap();
    {
        let mut doc = s_fam.document().clone();
        let rs = doc.result_sheet_mut(&SheetId::new("tr1")).unwrap();
        rs.frozen = true;
        let az = rs.analyzable_data.as_mut().unwrap();
        az.info_sheet_id = Some(SheetId::new("inf1"));
        az.floating_notes.push(curvebook_doc::FloatingNote::new("n1", curvebook_doc::RectPt::new(0.0, 0.0, 50.0, 20.0), "Hook {{info:inf1:K}}"));
        s_fam = crate::Session::from_document(doc);
    }
    let dup = exec_cmd(&mut s_fam, "sheet.duplicateFamily", Caller::Ui, json!({ "sheet_id": "df1", "clear_data": false })).unwrap();
    let new_info = dup.payload["info_sheet_id"].as_str().unwrap();
    let new_res = dup.payload["result_sheet_ids"][0].as_str().unwrap();
    let az_cloned = s_fam.document().result_sheet(&SheetId::new(new_res)).unwrap().analyzable_data.as_ref().unwrap();
    assert_eq!(az_cloned.info_sheet_id.as_ref().map(SheetId::as_str), Some(new_info));
    assert!(az_cloned.floating_notes[0].body_markdown.contains(new_info));

    // `sheet.reorder` on Info sheets recalculates dependent sheets when `info_sheets[0]` changes.
    let mut s_reord = new_session("Wave13 Reorder");
    exec_cmd(
        &mut s_reord,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "d-unpaired", "kind": "column", "cols": 1, "rows": 2, "auto_info": false }),
    )
    .unwrap();
    exec_cmd(
        &mut s_reord,
        "table.setCells",
        Caller::Ui,
        json!({ "sheet_id": "d-unpaired", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }] }),
    )
    .unwrap();
    {
        let mut doc = s_reord.document().clone();
        doc.add_info_sheet(curvebook_doc::InfoSheet::new_preseeded("i-a", "Info A").unwrap()).unwrap();
        doc.add_info_sheet(curvebook_doc::InfoSheet::new_preseeded("i-b", "Info B").unwrap()).unwrap();
        let spec = curvebook_doc::AnalysisSpec::new(
            "tr-hook",
            "d-unpaired",
            curvebook_doc::AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::Normalize {
                zero_anchor: curvebook_doc::NormalizeAnchor::Hooked(curvebook_doc::HookSource::InfoConstant {
                    info_sheet_id: None,
                    constant_name: String::from("K"),
                }),
                hundred_anchor: curvebook_doc::NormalizeAnchor::FixedValue(100.0),
                output_percent: true,
                per_data_set: true,
            }),
        )
        .unwrap();
        let mut rs = curvebook_doc::ResultSheet::new(spec).unwrap();
        rs.status = ResultStatus::UpToDate;
        doc.add_result_sheet(rs).unwrap();
        s_reord = crate::Session::from_document(doc);
    }
    exec_cmd(&mut s_reord, "info.setConstant", Caller::Ui, json!({ "sheet_id": "i-a", "name": "K", "value": 1.0 })).unwrap();
    exec_cmd(&mut s_reord, "info.setConstant", Caller::Ui, json!({ "sheet_id": "i-b", "name": "K", "value": 5.0 })).unwrap();
    let reord_out = exec_cmd(&mut s_reord, "sheet.reorder", Caller::Ui, json!({ "section": "info", "order": ["i-b", "i-a"] })).unwrap();
    assert_eq!(
        reord_out.payload.get("failed_count").and_then(serde_json::Value::as_u64),
        Some(1),
        "reordering info_sheets[0] must trigger recalculation of unscoped InfoConstant dependents: {:?}",
        reord_out.payload
    );
    assert!(matches!(s_reord.document().result_sheet(&SheetId::new("tr-hook")).unwrap().status, ResultStatus::Failed { .. }));

    // `ColumnTitleValue` hooks on MultipleVariables, Nested, Survival, Contingency, and PartsOfWhole invalidate early-cutoff fingerprint on rename.
    for (sid, kind) in
        [("mv-ct", "multiple_variables"), ("ne-ct", "nested"), ("su-ct", "survival"), ("co-ct", "contingency"), ("pw-ct", "parts_of_whole")]
    {
        let mut s_fp = new_session("Wave13 FP");
        exec_cmd(&mut s_fp, "sheet.createData", Caller::Ui, json!({ "sheet_id": sid, "kind": kind, "cols": 1, "rows": 2 })).unwrap();
        exec_cmd(&mut s_fp, "sheet.createData", Caller::Ui, json!({ "sheet_id": "d-src", "kind": "column", "cols": 1, "rows": 2 })).unwrap();
        exec_cmd(
            &mut s_fp,
            "table.setCells",
            Caller::Ui,
            json!({ "sheet_id": "d-src", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }] }),
        )
        .unwrap();
        exec_cmd(&mut s_fp, "table.setTitles", Caller::Ui, json!({ "sheet_id": sid, "titles": ["2"] })).unwrap();
        exec_cmd(
            &mut s_fp,
            "transform.run",
            Caller::Ui,
            json!({
                "sheet_id": "tr-ct",
                "source_sheet_id": "d-src",
                "kind": "normalize",
                "zero_anchor": { "Hooked": { "ColumnTitleValue": { "data_sheet_id": sid, "data_set_index": 0 } } },
                "hundred_anchor": { "FixedValue": 100.0 }
            }),
        )
        .unwrap();
        let before = s_fp
            .document()
            .result_sheet(&SheetId::new("tr-ct"))
            .unwrap()
            .analyzable_data
            .as_ref()
            .unwrap()
            .cell(curvebook_doc::CellCoord::new(0, 0, 0))
            .unwrap()
            .active_number()
            .unwrap();
        assert!((before - (10.0 - 2.0) / 98.0 * 100.0).abs() < 1e-6, "initial hook value failed for {kind}");
        exec_cmd(&mut s_fp, "table.setTitles", Caller::Ui, json!({ "sheet_id": sid, "titles": ["7"] })).unwrap();
        let after = s_fp
            .document()
            .result_sheet(&SheetId::new("tr-ct"))
            .unwrap()
            .analyzable_data
            .as_ref()
            .unwrap()
            .cell(curvebook_doc::CellCoord::new(0, 0, 0))
            .unwrap()
            .active_number()
            .unwrap();
        assert!((after - (10.0 - 7.0) / 93.0 * 100.0).abs() < 1e-6, "early-cutoff fingerprint missed column title rename on {kind}");
    }

    // topological_order still rejects self-cycles after removing redundant pre-pass.
    let mut cyc_doc = curvebook_doc::ProjectDocument::new("SelfCyc").unwrap();
    let mut ds = curvebook_doc::DataSheet::new(
        "d1",
        "D1",
        curvebook_doc::TableArchetype::Column(curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::default(), 1, 1).unwrap()),
    )
    .unwrap();
    ds.info_sheet_id = Some(SheetId::new("d1"));
    cyc_doc.add_data_sheet(ds).unwrap();
    assert_eq!(crate::dag::topological_order(&cyc_doc).unwrap_err().code, ErrorCode::CycleDetected);
}

struct CrossFileDonorFixture {
    base: std::path::PathBuf,
    workdir: std::path::PathBuf,
    read_root: std::path::PathBuf,
    write_root: std::path::PathBuf,
    donor_project_bytes: Vec<u8>,
    workdir_donor: std::path::PathBuf,
    workdir_donor_str: String,
    workdir_tpl_str: String,
    workdir_corrupt_str: String,
    read_donor: std::path::PathBuf,
    write_donor: std::path::PathBuf,
    outside_donor_str: String,
}

fn setup_cross_file_donor_fixture(tag: &str) -> CrossFileDonorFixture {
    // The engine reports resolved paths, and the macOS temp folder is reached through a symlink.
    let base = std::env::temp_dir().canonicalize().unwrap().join(format!("cb-cross-file-{tag}-{}", std::process::id()));
    let workdir = base.join("workdir");
    let read_root = base.join("read_root");
    let write_root = base.join("write_root");
    let outside_dir = base.join("outside");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&workdir).unwrap();
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::create_dir_all(&write_root).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let mut donor_session = new_session("External Donor Study");
    exec_cmd(
        &mut donor_session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "xy-1", "title": "Donor Dose", "kind": "xy", "cols": 2, "rows": 3, "replicates": 2, "auto_graph": false }),
    )
    .unwrap();
    exec_cmd(&mut donor_session, "table.setTitles", Caller::Ui, json!({ "sheet_id": "xy-1", "titles": ["Vehicle", "Drug"] })).unwrap();
    exec_cmd(&mut donor_session, "table.setRowTitles", Caller::Ui, json!({ "sheet_id": "xy-1", "titles": ["R1", "R2", "R3"] })).unwrap();
    exec_cmd(&mut donor_session, "table.setXCells", Caller::Ui, json!({ "sheet_id": "xy-1", "start_row": 0, "values": [1.0, 2.0, 3.0] })).unwrap();
    exec_cmd(
        &mut donor_session,
        "table.setCells",
        Caller::Ui,
        json!({
            "sheet_id": "xy-1",
            "edits": [
                { "row": 0, "col": 0, "subcol": 0, "value": 10.0 },
                { "row": 1, "col": 0, "subcol": 0, "value": 20.0 },
                { "row": 2, "col": 0, "subcol": 0, "value": 30.0 },
                { "row": 0, "col": 1, "subcol": 0, "value": 15.0 },
                { "row": 1, "col": 1, "subcol": 0, "value": 25.0 },
                { "row": 2, "col": 1, "subcol": 0, "value": 35.0 }
            ]
        }),
    )
    .unwrap();
    exec_cmd(&mut donor_session, "stats.run", Caller::Ui, json!({ "sheet_id": "res-donor", "source_sheet_id": "xy-1", "kind": "descriptive" }))
        .unwrap();
    exec_cmd(
        &mut donor_session,
        "graph.create",
        Caller::Ui,
        json!({ "sheet_id": "g-donor", "data_sheet_id": "xy-1", "title": "Donor Styled Graph" }),
    )
    .unwrap();
    exec_cmd(
        &mut donor_session,
        "graph.setSpec",
        Caller::Ui,
        json!({ "sheet_id": "g-donor", "palette": "PaulTolVibrant", "frame_preset": "PlainBoxed" }),
    )
    .unwrap();
    exec_cmd(
        &mut donor_session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "col-1", "title": "Donor Column", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false }),
    )
    .unwrap();
    exec_cmd(&mut donor_session, "table.setTitles", Caller::Ui, json!({ "sheet_id": "col-1", "titles": ["Ctrl", "Trt"] })).unwrap();
    exec_cmd(
        &mut donor_session,
        "table.setCells",
        Caller::Ui,
        json!({
            "sheet_id": "col-1",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 2, "col": 0, "value": 3.0 },
                { "row": 0, "col": 1, "value": 4.0 }, { "row": 1, "col": 1, "value": 5.0 }, { "row": 2, "col": 1, "value": 6.0 }
            ]
        }),
    )
    .unwrap();

    let donor_project_bytes = curvebook_format::save_project_bytes(donor_session.document()).unwrap();
    let donor_template_bytes = curvebook_format::save_template_bytes(donor_session.document()).unwrap();

    let workdir_donor = workdir.join("donor.curvebook");
    let workdir_tpl = workdir.join("donor.cbtemplate");
    let workdir_corrupt = workdir.join("corrupt.curvebook");
    let read_donor = read_root.join("donor.curvebook");
    let write_donor = write_root.join("donor.curvebook");
    let outside_donor = outside_dir.join("outside.curvebook");
    std::fs::write(&workdir_donor, &donor_project_bytes).unwrap();
    std::fs::write(&workdir_tpl, &donor_template_bytes).unwrap();
    std::fs::write(&workdir_corrupt, b"not a valid curvebook archive").unwrap();
    std::fs::write(&read_donor, &donor_project_bytes).unwrap();
    std::fs::write(&write_donor, &donor_project_bytes).unwrap();
    std::fs::write(&outside_donor, &donor_project_bytes).unwrap();

    CrossFileDonorFixture {
        base,
        workdir,
        read_root,
        write_root,
        donor_project_bytes,
        workdir_donor_str: workdir_donor.to_string_lossy().into_owned(),
        workdir_donor,
        workdir_tpl_str: workdir_tpl.to_string_lossy().into_owned(),
        workdir_corrupt_str: workdir_corrupt.to_string_lossy().into_owned(),
        read_donor,
        write_donor,
        outside_donor_str: outside_donor.to_string_lossy().into_owned(),
    }
}

#[test]
fn cross_file_apply_pipeline_and_style_round_trip_with_undo() {
    use curvebook_doc::FramePreset;
    use curvebook_palette::PaletteId;

    let fx = setup_cross_file_donor_fixture("apply-style");

    // 1. Confined session: applyPipeline from external .curvebook onto a populated table sharing the SAME ID (`xy-1`).
    let mut target_session = new_session("Target Study");
    target_session.set_path_policy(crate::ExternalPathPolicy::workdir(&fx.workdir).unwrap());
    exec_cmd(
        &mut target_session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "xy-1", "title": "Populated Target", "kind": "xy", "cols": 2, "rows": 3, "replicates": 2, "auto_graph": true }),
    )
    .unwrap();
    exec_cmd(&mut target_session, "table.setXCells", Caller::Ui, json!({ "sheet_id": "xy-1", "start_row": 0, "values": [10.0, 20.0, 30.0] }))
        .unwrap();
    exec_cmd(
        &mut target_session,
        "table.setCells",
        Caller::Ui,
        json!({
            "sheet_id": "xy-1",
            "edits": [
                { "row": 0, "col": 0, "subcol": 0, "value": 100.0 },
                { "row": 1, "col": 0, "subcol": 0, "value": 200.0 },
                { "row": 2, "col": 0, "subcol": 0, "value": 300.0 },
                { "row": 0, "col": 1, "subcol": 0, "value": 400.0 },
                { "row": 1, "col": 1, "subcol": 0, "value": 500.0 },
                { "row": 2, "col": 1, "subcol": 0, "value": 600.0 }
            ]
        }),
    )
    .unwrap();

    let apply_out = target_session
        .execute(
            "sheet.applyPipeline",
            json!({
                "donor_path": fx.workdir_donor_str,
                "donor_sheet_id": "xy-1",
                "sheet_id": "xy-1",
                "prefix": "Ext "
            }),
        )
        .unwrap();
    assert_eq!(apply_out.payload["donor_path"], json!(fx.workdir_donor_str));
    let created_res_id = apply_out.payload["result_sheet_ids"][0].as_str().unwrap().to_owned();
    let created_graph_id = apply_out.payload["graph_sheet_ids"][0].as_str().unwrap().to_owned();
    let target_ds = target_session.document().data_sheet(&SheetId::new("xy-1")).unwrap();
    assert_eq!(target_ds.cell(curvebook_doc::CellCoord::new(0, 0, 0)).unwrap().active_number(), Some(100.0));
    let target_rs = target_session.document().result_sheet(&SheetId::new(&created_res_id)).unwrap();
    assert!((target_rs.lookup_scalar("mean", Some(0)).unwrap() - 200.0).abs() < 1e-9);
    let target_gs = target_session.document().graph_sheet(&SheetId::new(&created_graph_id)).unwrap();
    assert_eq!(target_gs.spec.palette, PaletteId::PaulTolVibrant);
    assert_eq!(target_gs.spec.frame_preset, FramePreset::PlainBoxed);

    target_session.undo().unwrap();
    assert!(target_session.document().result_sheet(&SheetId::new(&created_res_id)).is_none());
    target_session.redo().unwrap();
    assert!(target_session.document().result_sheet(&SheetId::new(&created_res_id)).is_some());

    let tpl_out = target_session
        .execute(
            "sheet.applyPipeline",
            json!({ "donor_path": fx.workdir_tpl_str, "donor_sheet_id": "xy-1", "sheet_id": "xy-1", "apply_graphs": false }),
        )
        .unwrap();
    assert_eq!(tpl_out.payload["result_sheet_ids"].as_array().unwrap().len(), 1);

    // 2. Cross-file graph.applyStyleFrom onto a target graph sharing the SAME ID (`g-donor`).
    let mut style_session = new_session("Style Target");
    style_session.set_path_policy(crate::ExternalPathPolicy::workdir(&fx.workdir).unwrap());
    exec_cmd(
        &mut style_session,
        "sheet.createData",
        Caller::Ui,
        json!({ "sheet_id": "d-local", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false }),
    )
    .unwrap();
    exec_cmd(&mut style_session, "graph.create", Caller::Ui, json!({ "sheet_id": "g-donor", "data_sheet_id": "d-local" })).unwrap();
    let style_out = style_session
        .execute("graph.applyStyleFrom", json!({ "donor_path": fx.workdir_donor_str, "donor_sheet_id": "g-donor", "sheet_id": "g-donor" }))
        .unwrap();
    assert_eq!(style_out.payload["donor_path"], json!(fx.workdir_donor_str));
    let styled_gs = style_session.document().graph_sheet(&SheetId::new("g-donor")).unwrap();
    assert_eq!(styled_gs.spec.palette, PaletteId::PaulTolVibrant);
    assert_eq!(styled_gs.spec.frame_preset, FramePreset::PlainBoxed);
    assert_eq!(styled_gs.spec.primary_source_sheet_id, SheetId::new("d-local"));
    style_session.undo().unwrap();
    assert_ne!(style_session.document().graph_sheet(&SheetId::new("g-donor")).unwrap().spec.frame_preset, FramePreset::PlainBoxed);
    style_session.redo().unwrap();
    assert_eq!(style_session.document().graph_sheet(&SheetId::new("g-donor")).unwrap().spec.frame_preset, FramePreset::PlainBoxed);

    assert_eq!(std::fs::read(&fx.workdir_donor).unwrap(), fx.donor_project_bytes);
    let _ = std::fs::remove_dir_all(&fx.base);
}

#[test]
fn cross_file_clone_pipeline_options_and_confinement_rejections() {
    use curvebook_doc::{ColumnDesignHint, SubcolumnMode, TableArchetype};

    let fx = setup_cross_file_donor_fixture("clone-confinement");

    // 1. Cross-file clonePipeline with clear_column_titles, clear_row_titles, and override_subcolumn_mode.
    let mut clone_session = new_session("Fresh Target");
    clone_session.set_path_policy(crate::ExternalPathPolicy::workdir(&fx.workdir).unwrap());
    let clone_xy = clone_session
        .execute(
            "sheet.clonePipeline",
            json!({
                "donor_path": fx.workdir_donor_str,
                "sheet_id": "xy-1",
                "new_sheet_id": "xy-cloned",
                "title": "Run 2",
                "clear_y_values": true,
                "clear_column_titles": true,
                "clear_row_titles": true,
                "override_subcolumn_mode": "mean_sd_n"
            }),
        )
        .unwrap();
    assert_eq!(clone_xy.payload["sheet_id"], json!("xy-cloned"));
    assert_eq!(clone_xy.payload["donor_path"], json!(fx.workdir_donor_str));
    let cloned_ds = clone_session.document().data_sheet(&SheetId::new("xy-cloned")).unwrap();
    let TableArchetype::Xy(xy_t) = &cloned_ds.archetype else { panic!("expected Xy") };
    assert_eq!(xy_t.y_subcolumn_mode, SubcolumnMode::MeanSdN);
    assert_eq!(xy_t.data_sets[0].title, "A");
    assert_eq!(xy_t.data_sets[1].title, "B");
    assert!(xy_t.row_titles.iter().all(String::is_empty));
    assert_eq!(clone_xy.payload["result_sheet_ids"].as_array().unwrap().len(), 1);
    assert_eq!(clone_xy.payload["graph_sheet_ids"].as_array().unwrap().len(), 1);

    let col_err = clone_session
        .execute(
            "sheet.clonePipeline",
            json!({ "donor_path": fx.workdir_donor_str, "sheet_id": "col-1", "clear_y_values": false, "override_subcolumn_mode": "mean_sem_n" }),
        )
        .unwrap_err();
    assert_eq!(col_err.code, ErrorCode::BadInput);

    let clone_col = clone_session
        .execute(
            "sheet.clonePipeline",
            json!({
                "donor_path": fx.workdir_donor_str,
                "sheet_id": "col-1",
                "new_sheet_id": "col-summary",
                "clear_y_values": true,
                "override_subcolumn_mode": "mean_sem_n"
            }),
        )
        .unwrap();
    let TableArchetype::Column(col_t) = &clone_session.document().data_sheet(&SheetId::new("col-summary")).unwrap().archetype else {
        panic!("expected Column");
    };
    assert_eq!(col_t.subcolumn_mode, SubcolumnMode::MeanSemN);
    assert_eq!(col_t.design_hint, ColumnDesignHint::PrecomputedError);
    assert_eq!(clone_col.payload["sheet_id"], json!("col-summary"));
    clone_session.undo().unwrap();
    assert!(clone_session.document().data_sheet(&SheetId::new("col-summary")).is_none());

    // 2. Negative security & confinement tests: outside-workdir, parent traversal, RejectExternal, SplitRoots, missing & corrupt files.
    exec_cmd(&mut clone_session, "graph.create", Caller::Ui, json!({ "sheet_id": "g-local", "data_sheet_id": "xy-cloned" })).unwrap();
    for (cmd, params) in [
        ("sheet.applyPipeline", json!({ "donor_path": fx.outside_donor_str, "donor_sheet_id": "xy-1", "sheet_id": "xy-cloned" })),
        ("sheet.applyPipeline", json!({ "donor_path": "../outside/outside.curvebook", "donor_sheet_id": "xy-1", "sheet_id": "xy-cloned" })),
        ("sheet.clonePipeline", json!({ "donor_path": fx.outside_donor_str, "sheet_id": "xy-1" })),
        ("graph.applyStyleFrom", json!({ "donor_path": fx.outside_donor_str, "donor_sheet_id": "g-donor", "sheet_id": "g-local" })),
    ] {
        let err = clone_session.execute(cmd, params).unwrap_err();
        assert_eq!(err.code, ErrorCode::PathEscape, "{cmd} must reject outside path with PathEscape");
    }

    let missing_err = clone_session
        .execute(
            "sheet.applyPipeline",
            json!({ "donor_path": fx.workdir.join("missing.curvebook").to_string_lossy(), "donor_sheet_id": "xy-1", "sheet_id": "xy-cloned" }),
        )
        .unwrap_err();
    assert!(matches!(missing_err.code, ErrorCode::NotFound | ErrorCode::IoError), "got {:?}", missing_err.code);

    let corrupt_err = clone_session
        .execute("sheet.applyPipeline", json!({ "donor_path": fx.workdir_corrupt_str, "donor_sheet_id": "xy-1", "sheet_id": "xy-cloned" }))
        .unwrap_err();
    assert_eq!(corrupt_err.code, ErrorCode::CorruptData, "got {:?}", corrupt_err.code);

    let mut reject_session = new_session("Reject External");
    reject_session.set_path_policy(crate::ExternalPathPolicy::RejectExternal);
    let rej_err = reject_session.execute("sheet.clonePipeline", json!({ "donor_path": fx.workdir_donor_str, "sheet_id": "xy-1" })).unwrap_err();
    assert_eq!(rej_err.code, ErrorCode::PathEscape);

    let mut split_session = new_session("Split Roots");
    split_session.set_path_policy(crate::ExternalPathPolicy::split_roots(&[fx.read_root], &[fx.write_root]).unwrap());
    split_session.execute("sheet.clonePipeline", json!({ "donor_path": fx.read_donor.to_string_lossy(), "sheet_id": "xy-1" })).unwrap();
    let split_err =
        split_session.execute("sheet.clonePipeline", json!({ "donor_path": fx.write_donor.to_string_lossy(), "sheet_id": "xy-1" })).unwrap_err();
    assert_eq!(split_err.code, ErrorCode::PathEscape);

    assert_eq!(std::fs::read(&fx.workdir_donor).unwrap(), fx.donor_project_bytes);
    let _ = std::fs::remove_dir_all(&fx.base);
}

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_format::is_unpacked_project_dir;
use curvebook_transform::{PlateGeometry, PlateMapTemplate, PlateWellRole};

use super::common::{
    TempDir, assert_bad_inputs, cell_num, cell_val, col_sheet, ds, err_cmd, ok_cmd, rs, run_cmds, session_with, tab_metric, xy_sheet,
};

#[test]
fn g2_paste_link_missing_or_deleted_external_file_fails_loudly() {
    let dir = TempDir::new("g2-link");
    let mut session = Session::from_document(ProjectDocument::new("G2 External Link").expect("doc"));
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "col-1", "title": "Target", "kind": "Column", "rows": 4, "cols": 1 }));
    let before_undo = session.undo_depth();

    let missing_path = dir.child("missing-link.csv");
    let err =
        err_cmd(&mut session, "table.pasteLink", json!({ "target_sheet_id": "col-1", "source_path": missing_path.to_string_lossy() })).to_string();
    assert!(err.contains("failed reading external link file"), "unexpected error: {err}");
    assert_eq!(session.undo_depth(), before_undo, "failed command must not push undo state");
    assert!(ds(&session, "col-1").linked_regions.is_empty(), "target sheet must not retain broken link on error");

    let live_path = dir.child("live-link.csv");
    std::fs::write(&live_path, "10.5\n20.5\n").expect("write temp csv");
    ok_cmd(&mut session, "table.pasteLink", json!({ "target_sheet_id": "col-1", "source_path": live_path.to_string_lossy() }));
    assert_eq!(ds(&session, "col-1").linked_regions.len(), 1);
    assert_eq!(cell_num(&session, "col-1", 0, 0, 0), Some(10.5));

    std::fs::remove_file(&live_path).expect("remove live csv");
    let recalc_missing = ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
    assert!(
        recalc_missing.warnings.iter().any(|w| w.contains("failed reading linked file")),
        "expected missing-source warning, got: {:?}",
        recalc_missing.warnings
    );
    assert!(ds(&session, "col-1").linked_regions[0].provenance_summary.starts_with("[Unavailable] "));
    assert_eq!(cell_num(&session, "col-1", 0, 0, 0), Some(10.5));
}

/// A linked file reached through a symlinked folder (like macOS `/var` -> `/private/var`) that is
/// later deleted must report a missing source, not lose its session authorization.
#[cfg(unix)]
#[test]
fn g2_paste_link_through_symlinked_folder_reports_deleted_file_as_missing_not_unauthorized() {
    let dir = TempDir::new("g2-link-alias");
    let real_sub = dir.child("real");
    std::fs::create_dir(&real_sub).expect("create real dir");
    let alias_sub = dir.child("alias");
    std::os::unix::fs::symlink(&real_sub, &alias_sub).expect("symlink alias dir");
    let live_path = alias_sub.join("live-link.csv");
    std::fs::write(&live_path, "1.5\n2.5\n").expect("write temp csv");

    let mut session = Session::from_document(ProjectDocument::new("G2 Alias Link").expect("doc"));
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "col-1", "title": "Target", "kind": "Column", "rows": 4, "cols": 1 }));
    ok_cmd(&mut session, "table.pasteLink", json!({ "target_sheet_id": "col-1", "source_path": live_path.to_string_lossy() }));
    assert_eq!(cell_num(&session, "col-1", 0, 0, 0), Some(1.5));

    std::fs::remove_file(&live_path).expect("remove live csv");
    let recalc = ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
    assert!(recalc.warnings.iter().any(|w| w.contains("failed reading linked file")), "expected missing-source warning, got: {:?}", recalc.warnings);
    assert!(!recalc.warnings.iter().any(|w| w.contains("is not authorized")), "deleted file lost its authorization: {:?}", recalc.warnings);
    assert_eq!(cell_num(&session, "col-1", 0, 0, 0), Some(1.5));
}

#[test]
fn qol1_convert_archetype_preview_commit_lossy_and_undo_redo() {
    let mut session = Session::from_document(ProjectDocument::new("QOL-1 Convert").expect("doc"));
    run_cmds(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "grp-1", "title": "Assay", "kind": "Grouped", "rows": 2, "cols": 2, "replicates": 2 })),
            ("table.setGroupTitles", json!({ "sheet_id": "grp-1", "titles": ["Ctrl", "Drug"] })),
            (
                "table.setCells",
                json!({ "sheet_id": "grp-1", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 10.0 }, { "row": 0, "col": 0, "subcol": 1, "value": 12.0 }, { "row": 1, "col": 0, "subcol": 0, "value": 14.0 }, { "row": 0, "col": 1, "subcol": 0, "value": 30.0 }, { "row": 1, "col": 1, "subcol": 0, "value": 40.0 }] }),
            ),
            (
                "table.excludeCellsWithReason",
                json!({ "sheet_id": "grp-1", "coords": [{ "row": 0, "col": 0, "subcol": 1 }], "reason_tag": "Bubble", "note": "Air pocket", "timestamp_utc": "2026-11-14T08:00:00Z" }),
            ),
            ("analysis.run", json!({ "sheet_id": "res-stats", "source_sheet_id": "grp-1", "kind": "descriptive_stats" })),
        ],
    );

    let depth_before = session.undo_depth();
    let preview = ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "grp-1", "target_kind": "Column", "preview_only": true }));
    assert!(!preview.mutated);
    assert_eq!(session.undo_depth(), depth_before);
    assert_eq!(preview.payload["preview_only"], true);
    assert_eq!(preview.payload["preview"]["preserved_exclusions"], 1);
    assert_eq!(ds(&session, "grp-1").kind(), TableKind::Grouped);

    // Lossy conversion refusal and allow_lossy override.
    run_cmds(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "col-lossy", "title": "Lossy Source", "kind": "Column", "rows": 2, "cols": 2 })),
            (
                "table.setCells",
                json!({ "sheet_id": "col-lossy", "edits": [{ "row": 0, "col": 0, "value": "NotNumeric" }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 0, "col": 1, "value": 5.0 }, { "row": 1, "col": 1, "value": 6.0 }] }),
            ),
        ],
    );
    let lossy_err =
        err_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "col-lossy", "target_kind": "XY" })).to_string().to_ascii_lowercase();
    assert!(lossy_err.contains("lossy") || lossy_err.contains("allow_lossy"), "got: {lossy_err}");

    let allow = ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "col-lossy", "target_kind": "XY", "allow_lossy": true }));
    assert_eq!(allow.payload["preview"]["lossy"], true);
    assert_eq!(ds(&session, "col-lossy").kind(), TableKind::Xy);

    // Non-lossy Grouped -> Column commit preserves SheetId, exclusion notes, DAG recalculation, and undo/redo.
    let committed = ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "grp-1", "target_kind": "Column" }));
    assert!(committed.mutated);
    let conv = ds(&session, "grp-1");
    assert_eq!(conv.kind(), TableKind::Column);
    assert_eq!(conv.archetype.column_count(), 4);
    assert_eq!(conv.exclusion_notes.len(), 1);
    assert_eq!(rs(&session, "res-stats").status, ResultStatus::UpToDate);

    assert!(session.undo().expect("undo conversion"));
    assert_eq!(ds(&session, "grp-1").kind(), TableKind::Grouped);
    assert!(session.redo().expect("redo conversion"));
    assert_eq!(ds(&session, "grp-1").kind(), TableKind::Column);
}

#[test]
fn qol2_import_plate_map_96_and_384_wells_and_sheet_limit() {
    let mut session = Session::from_document(ProjectDocument::new("QOL-2 Plates").expect("doc"));

    // 1. 96-well template with Blank subtraction & Excluded well.
    let mut tpl96 = PlateMapTemplate::new("IC50 Plate", PlateGeometry::Wells96, "Dose").expect("tpl");
    tpl96.wells[0] = PlateWellRole::Blank;
    tpl96.wells[1] = PlateWellRole::Blank;
    tpl96.wells[2] = PlateWellRole::Treatment { group_name: String::from("DrugA"), dilution_x: 1.0, replicate: 1 };
    tpl96.wells[3] = PlateWellRole::Treatment { group_name: String::from("DrugA"), dilution_x: 1.0, replicate: 2 };
    tpl96.wells[4] = PlateWellRole::PositiveControl;

    let mut values96: Vec<Option<f64>> = vec![None; 96];
    for (i, v) in [(0, 8.0), (1, 12.0), (2, 25.0), (3, 35.0), (4, 100.0)] {
        values96[i] = Some(v);
    }
    let out96 = ok_cmd(
        &mut session,
        "table.importPlateMap",
        json!({ "title": "Plate 96", "template": tpl96, "values": values96, "target_kind": "Grouped", "subtract_blank_mean": true }),
    );
    let id96 = out96.payload["sheet_id"].as_str().expect("sheet_id");
    assert_eq!(ds(&session, id96).kind(), TableKind::Grouped);
    assert_eq!(cell_num(&session, id96, 0, 0, 0), Some(15.0));
    assert_eq!(cell_num(&session, id96, 0, 0, 1), Some(25.0));

    // 2. 384-well explicit roles + 2D 16x24 values matrix, imported twice for unique SheetIds + undo/redo.
    let mut roles384: Vec<Value> = vec![json!("Excluded"); 384];
    roles384[0] = json!({ "role": "treatment", "group_name": "CompoundB", "dilution_x": 0.5, "replicate": 1 });
    roles384[1] = json!({ "role": "treatment", "group_name": "CompoundB", "dilution_x": 0.5, "replicate": 2 });
    roles384[24] = json!("Blank");
    let mut matrix384: Vec<Vec<Option<f64>>> = vec![vec![None; 24]; 16];
    matrix384[0][0] = Some(42.0);
    matrix384[0][1] = Some(44.0);
    matrix384[1][0] = Some(2.0);

    let out_a = ok_cmd(
        &mut session,
        "table.importPlateMap",
        json!({ "title": "Plate 384", "geometry": "Wells384", "roles": roles384, "values": matrix384, "subtract_blank_mean": true }),
    );
    let out_b =
        ok_cmd(&mut session, "table.importPlateMap", json!({ "title": "Plate 384", "geometry": 384, "roles": roles384, "values": matrix384 }));
    assert_ne!(out_a.payload["sheet_id"], out_b.payload["sheet_id"]);
    assert_eq!(session.document().data_sheets.len(), 3);
    assert!(session.undo().expect("undo"));
    assert_eq!(session.document().data_sheets.len(), 2);
    assert!(session.redo().expect("redo"));
    assert_eq!(session.document().data_sheets.len(), 3);

    // MAX_SHEETS_PER_PROJECT check prevents exceeding cap.
    let mut full_doc = ProjectDocument::new("Full Project").expect("doc");
    for i in 0..MAX_SHEETS_PER_PROJECT {
        full_doc.add_data_sheet(col_sheet(&format!("s-{i}"), &format!("Sheet {i}"), &[("A", &[])])).expect("seed up to cap");
    }
    let mut cap_roles: Vec<Value> = vec![json!("Blank"); 96];
    cap_roles[0] = json!({ "role": "treatment", "group_name": "G", "dilution_x": 1.0, "replicate": 1 });
    let mut full_session = Session::from_document(full_doc);
    let cap_err = err_cmd(
        &mut full_session,
        "table.importPlateMap",
        json!({ "title": "Overflow Plate", "geometry": "Wells96", "roles": cap_roles, "values": vec![1.0; 96] }),
    )
    .to_string();
    assert!(cap_err.to_ascii_lowercase().contains("limit") || cap_err.to_ascii_lowercase().contains("max") || cap_err.contains("500"), "{cap_err}");
}

#[test]
fn qol2_import_tidy_long_rows_and_european_csv() {
    let mut session = Session::from_document(ProjectDocument::new("QOL-2 Tidy").expect("doc"));

    let out_rows = ok_cmd(
        &mut session,
        "table.importTidyLong",
        json!({
            "title": "Tidy Grouped",
            "headers": ["Dose", "Group", "Rep", "Signal", "Excl"],
            "rows": [["1.0", "Veh", "1", "10.0", "false"], ["1.0", "Veh", "2", "12.0", "true"], ["1.0", "Treated", "1", "25.0", ""]],
            "mapping": { "x_col": 0, "group_col": 1, "replicate_col": 2, "value_col": 3, "excluded_col": 4 },
            "target_kind": "Grouped"
        }),
    );
    let sid_rows = out_rows.payload["sheet_id"].as_str().expect("sid");
    assert_eq!(ds(&session, sid_rows).kind(), TableKind::Grouped);
    assert_eq!(cell_val(&session, sid_rows, 0, 0, 1).map(|c| c.excluded), Some(true));
    assert_eq!(cell_num(&session, sid_rows, 0, 1, 0), Some(25.0));

    let out_csv = ok_cmd(
        &mut session,
        "table.importTidyLong",
        json!({ "title": "Tidy EU XY", "csv": "Dose;Group;Signal\n0,5;Alpha;12,5\n1,5;Alpha;18,25\n", "delimiter": ";", "decimal_sep": ",", "x_col": "Dose", "group_col": "Group", "value_col": "Signal", "target_kind": "XY" }),
    );
    let sid_csv = out_csv.payload["sheet_id"].as_str().expect("sid csv");
    assert_eq!(ds(&session, sid_csv).kind(), TableKind::Xy);
    assert_eq!(cell_num(&session, sid_csv, 0, 0, 0), Some(12.5));
    assert_eq!(cell_num(&session, sid_csv, 1, 0, 0), Some(18.25));

    assert!(session.undo().expect("undo tidy csv"));
    assert!(session.document().data_sheet(&SheetId::new(sid_csv)).is_none());
    assert!(session.redo().expect("redo tidy csv"));
    assert!(session.document().data_sheet(&SheetId::new(sid_csv)).is_some());

    // AUD-02-22: importTidyLong conflicting mapping rejected, uppercase COMMA decimal_sep accepted; info.setConstant rejects contradictory value/kind.
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d-info", "kind": "column", "cols": 1, "rows": 2, "auto_info": true }));
    assert_bad_inputs(
        &mut session,
        &[
            (
                "table.importTidyLong",
                json!({ "headers": ["grp", "val"], "rows": [["A", "1,5"], ["B", "2,5"]], "mapping": { "group_col": "grp", "value_col": "val" }, "group_col": "grp" }),
            ),
            ("info.setConstant", json!({ "sheet_id": "d-info", "name": "k1", "value": null, "kind": "number" })),
            ("info.setConstant", json!({ "sheet_id": "d-info", "name": "k2", "value": 42.0, "kind": "date" })),
            ("info.setConstant", json!({ "sheet_id": "d-info", "name": "k3", "value": "abc", "kind": "empty" })),
        ],
    );
    ok_cmd(
        &mut session,
        "table.importTidyLong",
        json!({ "sheet_id": "tidy-ok", "headers": ["grp", "val"], "rows": [["A", "1,5"], ["B", "2,5"]], "decimal_sep": "COMMA", "group_col": "grp", "value_col": "val" }),
    );
}

#[test]
fn qol3_exclude_cells_with_reason_recalculates_and_audit_report() {
    let mut session = Session::from_document(ProjectDocument::new("QOL-3 Audit").expect("doc"));
    run_cmds(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "s1", "title": "Sheet One", "kind": "Column", "rows": 3, "cols": 1 })),
            ("sheet.createData", json!({ "sheet_id": "s2", "title": "Sheet Two", "kind": "Column", "rows": 3, "cols": 1 })),
            (
                "table.setCells",
                json!({ "sheet_id": "s1", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }, { "row": 2, "col": 0, "value": 90.0 }] }),
            ),
            ("analysis.run", json!({ "sheet_id": "res-1", "source_sheet_id": "s1", "kind": "descriptive_stats" })),
        ],
    );
    assert_eq!(tab_metric(&session, "res-1", "Mean"), Some(40.0));

    let excl_out = ok_cmd(
        &mut session,
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "s1", "row": 2, "col": 0, "reason_tag": "Outlier", "note": "Pipette spike" }),
    );
    assert!(excl_out.payload["timestamp_utc"].as_str().expect("ts").starts_with("unix:"));
    assert_eq!(tab_metric(&session, "res-1", "Mean"), Some(15.0));

    run_cmds(
        &mut session,
        &[
            (
                "table.excludeCellsWithReason",
                json!({ "sheet_id": "s2", "coords": [[0, 0], { "row": 1, "col": 0 }], "reason_tag": "Contaminated", "timestamp_utc": "2026-11-14T11:30:00Z" }),
            ),
            ("table.excludeCells", json!({ "sheet_id": "s2", "cells": [{ "row": 2, "col": 0 }], "excluded": true })),
        ],
    );

    let depth_before = session.undo_depth();
    let s1_audit = ok_cmd(&mut session, "table.exclusionAuditReport", json!({ "sheet_id": "s1" }));
    assert!(!s1_audit.mutated);
    assert_eq!(s1_audit.payload["total_excluded"], 1);
    assert_eq!(s1_audit.payload["annotated_count"], 1);
    assert_eq!(s1_audit.payload["exclusions"][0]["reason_tag"], "Outlier");
    assert_eq!(s1_audit.payload["exclusions"][0]["note"], "Pipette spike");
    assert_eq!(s1_audit.payload["exclusions"][0]["coord"], json!({ "row": 2, "col": 0, "subcol": 0 }));

    let all_audit = ok_cmd(&mut session, "table.exclusionAuditReport", json!({}));
    assert!(!all_audit.mutated);
    assert_eq!(all_audit.payload["total_excluded"], 4);
    assert_eq!(all_audit.payload["annotated_count"], 3);
    assert_eq!(all_audit.payload["unannotated_count"], 1);
    assert_eq!(session.undo_depth(), depth_before);

    let bad_tag_err =
        err_cmd(&mut session, "table.excludeCellsWithReason", json!({ "sheet_id": "s1", "row": 0, "col": 0, "reason_tag": "   " })).to_string();
    assert!(bad_tag_err.contains("reason_tag"));
    assert_eq!(ds(&session, "s1").exclusion_note(CellCoord::new(2, 0, 0)).map(|n| n.reason_tag.as_str()), Some("Outlier"));

    // AUD-02-08: large range excludeCellsWithReason stays sorted and deduplicated across overwrites.
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "big", "kind": "column", "cols": 10, "rows": 200 }));
    let b_out = ok_cmd(
        &mut session,
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "big", "reason_tag": "qc_batch", "note": "plate rim artifact", "timestamp_utc": "2026-11-25T00:00:00Z", "range": { "start": { "row": 0, "col": 0 }, "end": { "row": 199, "col": 9 } } }),
    );
    assert_eq!(b_out.payload["count"], 2000);
    let d_big = ds(&session, "big");
    assert!(d_big.exclusion_notes.len() == 2000 && d_big.exclusion_notes.windows(2).all(|w| w[0].coord < w[1].coord));
    ok_cmd(
        &mut session,
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "big", "reason_tag": "updated_reason", "timestamp_utc": "2026-11-25T01:00:00Z", "coords": [[5, 3], [0, 0]] }),
    );
    assert_eq!(ds(&session, "big").exclusion_notes.len(), 2000);
    assert_eq!(ds(&session, "big").exclusion_note(CellCoord::new(5, 3, 0)).unwrap().reason_tag, "updated_reason");

    // AUD-02-06: convertArchetype XY -> MultipleVariables remaps pcr_outcome_column, stratify_column, and Dunnett control_column.
    let mut doc = session_with("Remap", vec![xy_sheet("xy-1", "XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y", &[10.0, 20.0, 30.0, 40.0, 50.0])])])
        .document()
        .clone();
    for (id, kind) in [
        (
            "res-pca",
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: None,
                pcr_outcome_column: Some(0),
                retention_rule: Default::default(),
                emit_extra_matrices: false,
            }),
        ),
        (
            "res-samp",
            AnalysisKind::Transform(TransformAnalysisSpec::RandomSample {
                seed: 1,
                sample_size: 3,
                stratify_column: Some(0),
                proportional_allocation: true,
            }),
        ),
        (
            "res-mrow",
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..Default::default() },
                ..Default::default()
            }),
        ),
    ] {
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(id, "xy-1", kind).unwrap()).unwrap()).unwrap();
    }
    let mut s_rm = Session::from_document(doc);
    ok_cmd(&mut s_rm, "table.convertArchetype", json!({ "sheet_id": "xy-1", "target_kind": "MultipleVariables", "allow_lossy": true }));
    assert!(matches!(rs(&s_rm, "res-pca").analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column: Some(1), .. })));
    assert!(matches!(
        rs(&s_rm, "res-samp").analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { stratify_column: Some(1), .. })
    ));
    assert!(matches!(
        rs(&s_rm, "res-mrow").analysis.kind,
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 1 }, .. },
            ..
        })
    ));
}

#[test]
fn qol11_checkpoints_and_unpacked_dir_open_save() {
    let dir = TempDir::new("qol11-cp");
    let mut session = Session::from_document(ProjectDocument::new("QOL-11 Checkpoints").expect("doc"));
    run_cmds(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "base-1", "title": "Base", "kind": "Column", "rows": 2, "cols": 1 })),
            ("table.setCell", json!({ "sheet_id": "base-1", "row": 0, "col": 0, "value": 11.0 })),
        ],
    );

    let cp1 = ok_cmd(
        &mut session,
        "project.createCheckpoint",
        json!({ "name": "Baseline", "note": "Initial values", "timestamp_utc": "2026-11-14T09:00:00Z" }),
    );
    let cp1_id = cp1.payload["id"].as_str().expect("cp1 id").to_owned();
    assert_eq!(session.document().checkpoints.len(), 1);
    let parsed_snap: ProjectDocument = serde_json::from_str(&session.document().checkpoints[0].snapshot_json).expect("valid snapshot json");
    assert!(parsed_snap.checkpoints.is_empty());

    run_cmds(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "extra-2", "title": "Extra", "kind": "Column", "rows": 2, "cols": 1 })),
            ("table.setCell", json!({ "sheet_id": "base-1", "row": 0, "col": 0, "value": 99.0 })),
        ],
    );
    let cp2 = ok_cmd(&mut session, "project.createCheckpoint", json!({ "name": "After Edit" }));
    assert!(cp2.payload["created_utc"].as_str().expect("created_utc").starts_with("unix:"));

    let depth_before = session.undo_depth();
    let listed = ok_cmd(&mut session, "project.listCheckpoints", json!({}));
    assert!(!listed.mutated && session.undo_depth() == depth_before);
    assert_eq!(listed.payload["count"], 2);
    assert!(listed.payload["checkpoints"][0].get("snapshot_json").is_none());
    assert_eq!(listed.payload["checkpoints"][0]["name"], "Baseline");

    let (unpacked_dir, flagged_dir) = (dir.child("project.curvebook.d"), dir.child("project-flagged.dir"));
    let save_out = ok_cmd(&mut session, "project.save", json!({ "path": unpacked_dir.to_string_lossy() }));
    assert!(!save_out.mutated && save_out.payload["unpacked"] == true && is_unpacked_project_dir(&unpacked_dir));
    let save_flagged = ok_cmd(&mut session, "project.save", json!({ "path": flagged_dir.to_string_lossy(), "unpacked": true }));
    assert!(save_flagged.payload["unpacked"] == true && is_unpacked_project_dir(&flagged_dir));

    let mut reopened = Session::new();
    let open_out = ok_cmd(&mut reopened, "project.open", json!({ "path": unpacked_dir.to_string_lossy() }));
    assert!(open_out.mutated && open_out.payload["unpacked"] == true && reopened.document().checkpoints.len() == 2);

    ok_cmd(&mut reopened, "project.restoreCheckpoint", json!({ "id": cp1_id }));
    assert!(reopened.document().data_sheet(&SheetId::new("extra-2")).is_none());
    assert_eq!(cell_num(&reopened, "base-1", 0, 0, 0), Some(11.0));
    assert_eq!(reopened.document().checkpoints.len(), 2);

    ok_cmd(&mut reopened, "project.deleteCheckpoint", json!({ "name": "After Edit" }));
    assert_eq!(reopened.document().checkpoints.len(), 1);
    assert!(err_cmd(&mut reopened, "project.deleteCheckpoint", json!({ "name": "Missing" })).to_string().contains("not found"));
}

#[test]
fn w3a_engine_commands_mc_sort_and_analysis_regressions() {
    use curvebook_doc::{AnalysisKind, CorrelationMethod, LevelOrderKind, ResultCell, TableArchetype};

    // 1. N13-2: graph.setKind rejects unknown option_id (including removed `parts.waffle`).
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "p1", "title": "Parts", "kind": "PartsOfWhole", "cols": 1, "rows": 3 }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "p1", "kind": "parts_of_whole" }));
    let waffle_err = err_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "g1", "kind": "parts_of_whole", "option_id": "parts.waffle" }));
    assert_eq!(waffle_err.code, curvebook_doc::ErrorCode::BadInput);
    assert!(waffle_err.message().contains("parts.waffle"), "unexpected error: {waffle_err}");

    // 2. R1032-A3: sheet.addFloatingNote trims note_id before dedupe.
    ok_cmd(&mut s, "sheet.addFloatingNote", json!({ "sheet_id": "p1", "note_id": " note-a ", "body_markdown": "first" }));
    let dup_err = err_cmd(&mut s, "sheet.addFloatingNote", json!({ "sheet_id": "p1", "note_id": "note-a", "body_markdown": "dup" }));
    assert_eq!(dup_err.code, curvebook_doc::ErrorCode::AlreadyExists);

    // 3. R1032-A2: table.sortRows on GeneratedSequence emits materialized_generated_x + warning.
    ok_cmd(
        &mut s,
        "sheet.createData",
        json!({ "sheet_id": "xy-seq", "title": "Seq", "kind": "Xy", "cols": 1, "rows": 4, "x_mode": { "GeneratedSequence": { "start": 1.0, "step": 1.0, "progression": "Arithmetic" } } }),
    );
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "xy-seq", "edits": [
            { "row": 0, "col": 0, "value": 30.0 },
            { "row": 1, "col": 0, "value": 10.0 },
            { "row": 2, "col": 0, "value": 20.0 },
            { "row": 3, "col": 0, "value": 40.0 }
        ] }),
    );
    let sort_seq = ok_cmd(&mut s, "table.sortRows", json!({ "sheet_id": "xy-seq", "by": "column", "col": 0, "direction": "asc" }));
    assert_eq!(sort_seq.payload["materialized_generated_x"], json!(true));
    assert!(!sort_seq.warnings.is_empty());

    // 4. R1032-A1: table.sortRows on MV table pins EntryOrder categorical levels to pre-sort sequence + warning.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mv-sort", "title": "MV", "kind": "MultipleVariables", "cols": 2, "rows": 3 }));
    ok_cmd(&mut s, "table.setVariableRole", json!({ "sheet_id": "mv-sort", "col": 0, "role": "Categorical" }));
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "mv-sort", "edits": [
            { "row": 0, "col": 0, "value": "Ctrl" }, { "row": 0, "col": 1, "value": 100.0 },
            { "row": 1, "col": 0, "value": "Drug" }, { "row": 1, "col": 1, "value": 10.0 },
            { "row": 2, "col": 0, "value": "Veh" }, { "row": 2, "col": 1, "value": 50.0 }
        ] }),
    );
    let sort_mv = ok_cmd(&mut s, "table.sortRows", json!({ "sheet_id": "mv-sort", "by": "column", "col": 1, "direction": "asc" }));
    assert!(sort_mv.warnings.iter().any(|w| w.contains("EntryOrder")));
    let TableArchetype::MultipleVariables(mv) = &s.document().data_sheet(&SheetId::new("mv-sort")).unwrap().archetype else {
        panic!("expected MV");
    };
    assert_eq!(mv.variables[0].level_order.order, LevelOrderKind::Explicit(vec![String::from("Ctrl"), String::from("Drug"), String::from("Veh")]));

    // 5. DE-5: table.convertArchetype does not remap MV FactorialAnova factor-level indices as columns.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mv-fact", "title": "Fact", "kind": "MultipleVariables", "cols": 3, "rows": 8 }));
    ok_cmd(&mut s, "table.setVariableRole", json!({ "sheet_id": "mv-fact", "col": 0, "role": "Categorical" }));
    ok_cmd(&mut s, "table.setVariableRole", json!({ "sheet_id": "mv-fact", "col": 1, "role": "Categorical" }));
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "mv-fact", "edits": [
            { "row": 0, "col": 0, "value": "A" }, { "row": 0, "col": 1, "value": "X" }, { "row": 0, "col": 2, "value": 10.0 },
            { "row": 1, "col": 0, "value": "A" }, { "row": 1, "col": 1, "value": "Y" }, { "row": 1, "col": 2, "value": 12.0 },
            { "row": 2, "col": 0, "value": "B" }, { "row": 2, "col": 1, "value": "X" }, { "row": 2, "col": 2, "value": 20.0 },
            { "row": 3, "col": 0, "value": "B" }, { "row": 3, "col": 1, "value": "Y" }, { "row": 3, "col": 2, "value": 22.0 },
            { "row": 4, "col": 0, "value": "A" }, { "row": 4, "col": 1, "value": "X" }, { "row": 4, "col": 2, "value": 11.0 },
            { "row": 5, "col": 0, "value": "A" }, { "row": 5, "col": 1, "value": "Y" }, { "row": 5, "col": 2, "value": 13.0 },
            { "row": 6, "col": 0, "value": "B" }, { "row": 6, "col": 1, "value": "X" }, { "row": 6, "col": 2, "value": 21.0 },
            { "row": 7, "col": 0, "value": "B" }, { "row": 7, "col": 1, "value": "Y" }, { "row": 7, "col": 2, "value": 23.0 }
        ] }),
    );
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "res-fact",
            "source_sheet_id": "mv-fact",
            "kind": "two_way_anova",
            "multifactor_columns": [0, 1],
            "response_column": 2,
            "control_factor": 1,
            "multiplicity": "bonferroni",
            "control_column": 1
        }),
    );
    let preview = ok_cmd(
        &mut s,
        "table.convertArchetype",
        json!({ "sheet_id": "mv-fact", "target_kind": "Grouped", "allow_lossy": true, "preview_only": true }),
    );
    assert!(
        !preview.payload["broken_analysis_ids"].as_array().is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("res-fact"))),
        "FactorialAnova control_column level index must not be treated as an OOB column during conversion: {:?}",
        preview.payload
    );

    // N4-6: MultipleRowTTests rejects `control_column` and `Dunnett`.
    let mrow_err = err_cmd(
        &mut s,
        "analysis.run",
        json!({ "sheet_id": "res-mrow", "source_sheet_id": "xy-seq", "kind": "multiple_row_t_tests", "control_column": 0 }),
    );
    assert_eq!(mrow_err.code, curvebook_doc::ErrorCode::BadInput);

    // 6. N9-4: CorrelationMatrix syncs `method` when `spearman_rank` patched without `method`.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mv-anc", "title": "Corr", "kind": "MultipleVariables", "cols": 3, "rows": 4 }));
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "mv-anc", "edits": [
            { "row": 0, "col": 1, "value": 1.0 }, { "row": 0, "col": 2, "value": 10.0 },
            { "row": 1, "col": 1, "value": 2.0 }, { "row": 1, "col": 2, "value": 12.0 },
            { "row": 2, "col": 1, "value": 3.0 }, { "row": 2, "col": 2, "value": 20.0 },
            { "row": 3, "col": 1, "value": 4.0 }, { "row": 3, "col": 2, "value": 24.0 }
        ] }),
    );
    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "res-corr", "source_sheet_id": "mv-anc", "kind": "kendall", "selected_data_sets": [1, 2] }));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-corr", "spearman_rank": true }));
    let AnalysisKind::Multivariate(curvebook_doc::MultivariateSpec::CorrelationMatrix { spearman_rank, method }) =
        &s.document().result_sheet(&SheetId::new("res-corr")).unwrap().analysis.kind
    else {
        panic!("expected CorrelationMatrix");
    };
    assert!(*spearman_rank);
    assert_eq!(*method, Some(CorrelationMethod::Spearman));

    // 7. DE-4 + DE-8 + DE-10 + G-4 + DE-13: Monte Carlo on GeneratedSequence + RandomSample scratch doc
    // + Contingency O(k) + exact u64 seed + long ID + delete protection on MC tracked_scalars.
    let big_seed: u64 = (1_u64 << 53) + 123;
    let long_mc_id = "m".repeat(250);
    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "res-xy-lin", "source_sheet_id": "xy-seq", "kind": "linear" }));
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": long_mc_id,
            "source_sheet_id": "xy-seq",
            "kind": "monte_carlo",
            "downstream_result_sheet_id": "res-xy-lin",
            "iterations": 20,
            "seed": big_seed
        }),
    );
    let mc_rs = s.document().result_sheet(&SheetId::new(&long_mc_id)).unwrap();
    assert_eq!(mc_rs.status, curvebook_doc::ResultStatus::UpToDate);
    assert!(mc_rs.analyzable_data.as_ref().is_some_and(|ad| ad.id.as_str().ends_with("_mc_samples") && ad.id.as_str().len() <= 256));
    let overview = mc_rs.tabs.iter().find(|t| t.id == "mc-overview").unwrap();
    assert!(overview.rows.iter().any(|r| r == &vec![ResultCell::Text(big_seed.to_string())]));

    // DE-10 + DE-8: RandomSample -> LinearRegression -> MonteCarlo.
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({ "sheet_id": "res-rsamp", "source_sheet_id": "xy-seq", "kind": "random_sample", "sample_size": 3, "seed": 11 }),
    );
    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "res-rsamp-lin", "source_sheet_id": "res-rsamp", "kind": "linear" }));
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "mc-chain",
            "source_sheet_id": "res-rsamp",
            "kind": "monte_carlo",
            "downstream_result_sheet_id": "res-rsamp-lin",
            "iterations": 10,
            "seed": 5
        }),
    );
    assert_eq!(s.document().result_sheet(&SheetId::new("mc-chain")).unwrap().status, curvebook_doc::ResultStatus::UpToDate);
    let del_err = err_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "res-rsamp-lin", "cascade": false }));
    assert_eq!(del_err.code, curvebook_doc::ErrorCode::Conflict);

    // Contingency O(k) resampling with N = 5_000_000 completes quickly.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "cont-big", "title": "BigCont", "kind": "Contingency", "cols": 2, "rows": 2 }));
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "cont-big", "edits": [
            { "row": 0, "col": 0, "value": 2_500_000.0 },
            { "row": 0, "col": 1, "value": 1_000_000.0 },
            { "row": 1, "col": 0, "value": 1_000_000.0 },
            { "row": 1, "col": 1, "value": 500_000.0 }
        ] }),
    );
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({ "sheet_id": "mc-cont", "source_sheet_id": "cont-big", "kind": "monte_carlo", "iterations": 25, "seed": 7 }),
    );
    assert_eq!(s.document().result_sheet(&SheetId::new("mc-cont")).unwrap().status, curvebook_doc::ResultStatus::UpToDate);
}

#[test]
fn monte_carlo_xy_generated_sequence_exclusion_carrier_preserves_xy_pairing() {
    let mut s = Session::from_document(ProjectDocument::new("MC GeneratedSequence Exclusion Carrier").expect("doc"));
    ok_cmd(
        &mut s,
        "sheet.createData",
        json!({
            "sheet_id": "xy-seq-excl",
            "title": "SeqExcl",
            "kind": "Xy",
            "cols": 1,
            "rows": 5,
            "x_mode": { "GeneratedSequence": { "start": 10.0, "step": 5.0, "progression": "Arithmetic" } }
        }),
    );
    // Exact linear relationship Y = 2*X + 1 for non-excluded rows X = 10, 15, 25, 30;
    // row 2 (X = 20) is intentionally excluded with off-line Y = 9999.0.
    // Excluding X produces the valid width-1 exclusion-carrier layout in `x_cells`.
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({
            "sheet_id": "xy-seq-excl",
            "edits": [
                { "row": 0, "col": 0, "value": 21.0 },
                { "row": 1, "col": 0, "value": 31.0 },
                { "row": 2, "col": 0, "value": 9999.0 },
                { "row": 3, "col": 0, "value": 51.0 },
                { "row": 4, "col": 0, "value": 61.0 }
            ]
        }),
    );
    ok_cmd(
        &mut s,
        "table.excludeCells",
        json!({
            "sheet_id": "xy-seq-excl",
            "target": "x",
            "row": 2,
            "excluded": true
        }),
    );
    {
        let curvebook_doc::TableArchetype::Xy(ref xy) = s.document().data_sheet(&SheetId::new("xy-seq-excl")).unwrap().archetype else {
            panic!("expected Xy table");
        };
        assert_eq!(xy.x_cells.len(), 5, "expected width-1 exclusion-carrier x_cells");
        assert!(xy.x_cells.iter().all(|r| r.len() == 1), "each row must remain width-1");
        assert!(xy.x_cells.get(2).and_then(|r| r.first()).is_some_and(|c| c.excluded));
    }
    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "res-lin", "source_sheet_id": "xy-seq-excl", "kind": "linear" }));
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "mc-seq-excl",
            "source_sheet_id": "xy-seq-excl",
            "kind": "monte_carlo",
            "downstream_result_sheet_id": "res-lin",
            "iterations": 25,
            "seed": 42
        }),
    );
    let mc_rs = s.document().result_sheet(&SheetId::new("mc-seq-excl")).unwrap();
    let samples = mc_rs.analyzable_data.as_ref().expect("monte carlo samples sheet");
    let curvebook_doc::TableArchetype::MultipleVariables(ref mv) = samples.archetype else {
        panic!("expected MultipleVariables MC samples sheet");
    };
    let slope_var = mv.variables.iter().find(|v| v.title.to_ascii_lowercase().contains("slope")).expect("Slope sample variable");
    assert!(!slope_var.cells.is_empty());
    // Because every non-excluded pair lies strictly on Y = 2*X + 1 and row 2's X exclusion stays
    // aligned with Y=9999 during bootstrap resampling, every iteration with >= 2 distinct points
    // yields exact Slope == 2.0 (never scrambled pairs).
    let mut finite_slopes = 0usize;
    for cell in &slope_var.cells {
        if let curvebook_doc::CellValue::Number(slope) = cell.value {
            assert!((slope - 2.0).abs() < 1e-9, "expected Slope == 2.0 from aligned (X, Y) bootstrap pairs, got {slope} (scrambled X/Y pairs)");
            finite_slopes += 1;
        }
    }
    assert_eq!(finite_slopes, slope_var.cells.len());
    assert!(finite_slopes >= 20, "expected >= 20 valid resampled fits out of 25 iterations, got {finite_slopes}");
}

#[test]
fn set_subcolumn_mode_xy_expand_shrink_undo_and_recalc() {
    use curvebook_doc::{ErrorCode, SubcolumnMode, TableArchetype};

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy-1", "title": "Dose", "kind": "xy", "cols": 1, "rows": 3 }));
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "xy-1", "values": [1.0, 2.0, 3.0] }));
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "xy-1", "edits": [
            { "row": 0, "col": 0, "subcol": 0, "value": 10.0 },
            { "row": 1, "col": 0, "subcol": 0, "value": 20.0 },
            { "row": 2, "col": 0, "subcol": 0, "value": 30.0 }
        ] }),
    );
    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "res-lin", "source_sheet_id": "xy-1", "kind": "linear" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy-1", "kind": "xy" }));

    let undo_before_noop = s.undo_depth();
    let noop = ok_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "xy-1", "subcolumn_mode": "single" }));
    assert!(!noop.mutated && noop.payload["no_op"] == true && s.undo_depth() == undo_before_noop);

    let expand = ok_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "xy-1", "subcolumn_mode": "raw_replicates", "replicates": 3 }));
    assert!(expand.mutated && expand.payload["preview"]["lossy"] == false);
    assert_eq!(expand.payload["preview"]["preserved_cells"], 3);
    assert_eq!(expand.payload["preview"]["dropped_cells"], 0);

    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "xy-1", "edits": [
            { "row": 0, "col": 0, "subcol": 1, "value": 12.0 },
            { "row": 0, "col": 0, "subcol": 2, "value": 100.0 },
            { "row": 1, "col": 0, "subcol": 2, "value": 200.0 }
        ] }),
    );
    ok_cmd(
        &mut s,
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "xy-1", "coords": [{ "row": 1, "col": 0, "subcol": 2 }], "reason_tag": "outlier", "note": "pipette error" }),
    );
    ok_cmd(
        &mut s,
        "graph.formatSelectedPoints",
        json!({ "sheet_id": "g-xy", "overrides": [{ "series_index": 0, "point_index": 0, "subcol": 2, "color": "#ff0000" }] }),
    );
    let mut doc_with_titles = s.document().clone();
    if let TableArchetype::Xy(ref mut xy_mut) = doc_with_titles.data_sheet_mut(&SheetId::new("xy-1")).unwrap().archetype {
        xy_mut.data_sets[0].subcolumn_titles = vec![String::from("R1"), String::from("R2"), String::from("R3")];
    }
    let mut s = Session::from_document(doc_with_titles);

    let prev = ok_cmd(
        &mut s,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "xy-1", "subcolumn_mode": "raw_replicates", "replicates": 2, "preview_only": true }),
    );
    assert!(!prev.mutated && !s.is_dirty() && s.undo_depth() == 0);
    assert_eq!(prev.payload["preview"]["lossy"], true);
    assert_eq!(prev.payload["preview"]["preserved_cells"], 4);
    assert_eq!(prev.payload["preview"]["dropped_cells"], 2);
    assert_eq!(prev.payload["preview"]["dropped_exclusions"], 1);
    assert_eq!(prev.payload["preview"]["truncated_subcolumn_titles"], 1);
    assert_eq!(prev.payload["preview"]["semantic_reinterpretation"], false);
    assert_eq!(prev.payload["preview"]["affected_point_overrides"], 1);

    let err = err_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "xy-1", "subcolumn_mode": "raw_replicates", "replicates": 2 }));
    assert_eq!(err.code, ErrorCode::BadInput);

    let shrink = ok_cmd(
        &mut s,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "xy-1", "subcolumn_mode": "raw_replicates", "replicates": 2, "allow_lossy": true }),
    );
    assert!(shrink.mutated);
    assert_eq!(shrink.payload["recalculated_sheets"], 1);
    let ds = s.document().data_sheet(&SheetId::new("xy-1")).unwrap();
    assert!(ds.exclusion_notes.is_empty());
    assert!(s.document().graph_sheet(&SheetId::new("g-xy")).unwrap().spec.point_overrides.is_empty());
    let TableArchetype::Xy(ref xy) = ds.archetype else { panic!("expected XY") };
    assert_eq!(xy.y_subcolumn_mode, SubcolumnMode::RawReplicates(2));
    assert_eq!(xy.data_sets[0].subcolumn_titles, vec!["R1", "R2"]);

    ok_cmd(&mut s, "edit.undo", json!({}));
    let ds_undo = s.document().data_sheet(&SheetId::new("xy-1")).unwrap();
    let TableArchetype::Xy(ref xy_undo) = ds_undo.archetype else { panic!("expected XY") };
    assert_eq!(xy_undo.y_subcolumn_mode, SubcolumnMode::RawReplicates(3));
    assert_eq!(xy_undo.data_sets[0].subcolumn_titles, vec!["R1", "R2", "R3"]);
    assert_eq!(ds_undo.exclusion_notes.len(), 1);
    assert_eq!(s.document().graph_sheet(&SheetId::new("g-xy")).unwrap().spec.point_overrides.len(), 1);

    ok_cmd(&mut s, "edit.redo", json!({}));
    let TableArchetype::Xy(ref xy_redo) = s.document().data_sheet(&SheetId::new("xy-1")).unwrap().archetype else { panic!("expected XY") };
    assert_eq!(xy_redo.y_subcolumn_mode, SubcolumnMode::RawReplicates(2));
}

#[test]
fn set_subcolumn_mode_summary_semantics_and_mode_matrix() {
    use curvebook_doc::{ErrorCode, SubcolumnMode, TableArchetype};

    let mut s = Session::new();
    ok_cmd(
        &mut s,
        "sheet.createData",
        json!({ "sheet_id": "col-sum", "title": "Summary Col", "kind": "column", "subcolumn_mode": "mean_sd", "cols": 2, "rows": 2 }),
    );
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "col-sum", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 10.0 }, { "row": 0, "col": 0, "subcol": 1, "value": 1.5 }] }),
    );

    // MeanSd -> MeanSemN is guarded (semantic_reinterpretation == true).
    let sem_prev = ok_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "col-sum", "subcolumn_mode": "mean_sem_n", "preview_only": true }));
    assert_eq!(sem_prev.payload["preview"]["semantic_reinterpretation"], true);
    assert_eq!(err_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "col-sum", "subcolumn_mode": "mean_sem_n" })).code, ErrorCode::BadInput);

    // MeanSd -> MeanSdN is lossless (no allow_lossy needed).
    let sdn_ok = ok_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "col-sum", "subcolumn_mode": "mean_sd_n" }));
    assert!(sdn_ok.mutated && sdn_ok.payload["preview"]["semantic_reinterpretation"] == false && sdn_ok.payload["preview"]["lossy"] == false);

    // MeanSdN -> MedianIqr is guarded.
    assert_eq!(err_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "col-sum", "subcolumn_mode": "median_iqr" })).code, ErrorCode::BadInput);
    let iqr_ok = ok_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "col-sum", "subcolumn_mode": "median_iqr", "allow_lossy": true }));
    assert!(iqr_ok.mutated && iqr_ok.payload["preview"]["semantic_reinterpretation"] == true);

    // Summary <-> Raw refused; Column refuses RawReplicates; Grouped refuses Single & accepts RawReplicates(1); Contingency refused.
    assert_eq!(
        err_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "col-sum", "subcolumn_mode": "single", "allow_lossy": true })).code,
        ErrorCode::BadInput
    );
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "col-raw", "title": "Raw Col", "kind": "column", "cols": 2, "rows": 2 }));
    assert_eq!(
        err_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "col-raw", "subcolumn_mode": "raw_replicates", "replicates": 3 })).code,
        ErrorCode::BadInput
    );
    assert_eq!(
        err_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "col-raw", "subcolumn_mode": "mean_sd_n", "allow_lossy": true })).code,
        ErrorCode::BadInput
    );
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "grp-1", "title": "Grouped", "kind": "grouped", "cols": 2, "rows": 2, "replicates": 2 }));
    assert_eq!(
        err_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "grp-1", "subcolumn_mode": "single", "allow_lossy": true })).code,
        ErrorCode::BadInput
    );
    let grp_one = ok_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "grp-1", "subcolumn_mode": "raw_replicates", "replicates": 1 }));
    assert!(grp_one.mutated);
    let TableArchetype::Grouped(ref g) = s.document().data_sheet(&SheetId::new("grp-1")).unwrap().archetype else { panic!("expected Grouped") };
    assert_eq!(g.subcolumn_mode, SubcolumnMode::RawReplicates(1));

    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "cont-1", "title": "Cont", "kind": "contingency", "cols": 2, "rows": 2 }));
    assert_eq!(err_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "cont-1", "subcolumn_mode": "single" })).code, ErrorCode::BadInput);
}

#[test]
fn set_subcolumn_mode_links_frozen_and_budget_guards() {
    use curvebook_doc::ErrorCode;

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy-src", "title": "Src", "kind": "xy", "cols": 2, "rows": 3, "replicates": 2 }));
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy-dst", "title": "Dest", "kind": "xy", "cols": 2, "rows": 4, "replicates": 2 }));
    ok_cmd(
        &mut s,
        "table.pasteLink",
        json!({ "target_sheet_id": "xy-dst", "source_sheet_id": "xy-src", "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 1, "col": 0 } }, "start_row": 0, "start_col": 0 }),
    );

    let link_prev = ok_cmd(
        &mut s,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "xy-src", "subcolumn_mode": "raw_replicates", "replicates": 3, "preview_only": true }),
    );
    assert_eq!(link_prev.payload["preview"]["has_linked_regions"], true);
    assert_eq!(link_prev.payload["preview"]["lossy"], true);
    assert_eq!(
        err_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "xy-src", "subcolumn_mode": "raw_replicates", "replicates": 3 })).code,
        ErrorCode::BadInput
    );

    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "xy-dst" }));
    assert_eq!(
        err_cmd(
            &mut s,
            "table.setSubcolumnMode",
            json!({ "sheet_id": "xy-src", "subcolumn_mode": "raw_replicates", "replicates": 3, "allow_lossy": true }),
        )
        .code,
        ErrorCode::FrozenSheet
    );

    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "xy-src" }));
    assert_eq!(
        err_cmd(
            &mut s,
            "table.setSubcolumnMode",
            json!({ "sheet_id": "xy-src", "subcolumn_mode": "raw_replicates", "replicates": 3, "allow_lossy": true }),
        )
        .code,
        ErrorCode::FrozenSheet
    );
    let frozen_prev = ok_cmd(
        &mut s,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "xy-src", "subcolumn_mode": "raw_replicates", "replicates": 3, "preview_only": true }),
    );
    assert!(!frozen_prev.mutated);

    // Cell budget pre-check refuses expansion exceeding MAX_SHEET_CELLS / MAX_PROJECT_CELLS with ResourceLimit.
    let mut s_big = Session::new();
    ok_cmd(&mut s_big, "sheet.createData", json!({ "sheet_id": "big-xy", "title": "Big", "kind": "xy", "cols": 50, "rows": 2000 }));
    let budget_err =
        err_cmd(&mut s_big, "table.setSubcolumnMode", json!({ "sheet_id": "big-xy", "subcolumn_mode": "raw_replicates", "replicates": 500 }));
    assert_eq!(budget_err.code, ErrorCode::ResourceLimit);
}

#[test]
fn tidy_long_import_preserves_subject_alignment_and_isolates_duplicate_replicates() {
    let mut s = Session::new();

    // 1. Column target: misaligned subject order in second group must align by subject key.
    let col_csv = "Subject,Treatment,Value\nS1,Before,10\nS2,Before,20\nS3,Before,30\nS3,After,33\nS2,After,22\nS1,After,11\n";
    let col_out = ok_cmd(
        &mut s,
        "table.importTidyLong",
        json!({
            "sheet_id": "tidy-paired",
            "csv": col_csv,
            "group_col": "Treatment",
            "replicate_col": "Subject",
            "value_col": "Value",
            "target_kind": "Column"
        }),
    );
    assert_eq!(col_out.payload["mapping"]["replicate_col"], 0);
    let before: Vec<Option<f64>> = (0..3).map(|r| cell_num(&s, "tidy-paired", r, 0, 0)).collect();
    let after: Vec<Option<f64>> = (0..3).map(|r| cell_num(&s, "tidy-paired", r, 1, 0)).collect();
    assert_eq!(before, vec![Some(10.0), Some(20.0), Some(30.0)]);
    assert_eq!(after, vec![Some(11.0), Some(22.0), Some(33.0)]);

    // 2. Grouped target: duplicate S1 at Time 1 must overflow past S2's slot, leaving S2 aligned across times.
    let grp_csv = "Time,Group,Subject,Value\n1,A,S1,10\n1,A,S1,10.5\n1,A,S2,20\n2,A,S1,11\n2,A,S2,21\n";
    ok_cmd(
        &mut s,
        "table.importTidyLong",
        json!({
            "sheet_id": "tidy-grp-dup",
            "csv": grp_csv,
            "x_col": "Time",
            "group_col": "Group",
            "replicate_col": "Subject",
            "value_col": "Value",
            "target_kind": "Grouped"
        }),
    );
    // S1 is in subcol 0, S2 is in subcol 1 at BOTH Time 1 and Time 2; S1's duplicate is in overflow subcol 2.
    assert_eq!(cell_num(&s, "tidy-grp-dup", 0, 0, 0), Some(10.0));
    assert_eq!(cell_num(&s, "tidy-grp-dup", 0, 0, 1), Some(20.0));
    assert_eq!(cell_num(&s, "tidy-grp-dup", 0, 0, 2), Some(10.5));
    assert_eq!(cell_num(&s, "tidy-grp-dup", 1, 0, 0), Some(11.0));
    assert_eq!(cell_num(&s, "tidy-grp-dup", 1, 0, 1), Some(21.0));
    assert_eq!(cell_num(&s, "tidy-grp-dup", 1, 0, 2), None);
}

#[test]
fn tidy_long_warns_and_notes_skipped_rows_and_plate_column_splits_multi_dilution_doses() {
    // 1. CB-116: blank group and missing X rows emit command warnings and a sheet floating note.
    let mut s = Session::new();
    let tidy_csv = "Dose,Group,Value\n1,A,5\n2,A,6\n,A,7\n3,,8\nNA,A,9\n";
    let tidy_out = ok_cmd(
        &mut s,
        "table.importTidyLong",
        json!({
            "sheet_id": "tidy-skip",
            "csv": tidy_csv,
            "x_col": "Dose",
            "group_col": "Group",
            "value_col": "Value",
            "target_kind": "XY"
        }),
    );
    assert_eq!(tidy_out.payload["rows"], 2);
    assert!(
        tidy_out.warnings.iter().any(|w| w.contains("blank group")) && tidy_out.warnings.iter().any(|w| w.contains("missing X")),
        "expected blank-group and missing-X skip warnings, got {:?}",
        tidy_out.warnings
    );
    assert!(
        ds(&s, "tidy-skip").floating_notes.iter().any(|n| n.body_markdown.contains("Skipped 3 row(s)")),
        "expected floating note summarizing skipped tidy rows, got {:?}",
        ds(&s, "tidy-skip").floating_notes
    );

    // 2. CB-117: plate-map import to Column separates multi-dilution DrugA wells per dilution instead of pooling.
    let mut wells = Vec::with_capacity(96);
    let mut vals = vec![None; 96];
    for r in 0..8 {
        for c in 0..12 {
            let idx = r * 12 + c;
            let role = match (r, c) {
                (0, 0) => {
                    vals[idx] = Some(10.0);
                    json!({ "Treatment": { "group_name": "DrugA", "dilution_x": 1.0, "replicate": 1 } })
                }
                (0, 1) => {
                    vals[idx] = Some(11.0);
                    json!({ "Treatment": { "group_name": "DrugA", "dilution_x": 1.0, "replicate": 2 } })
                }
                (0, 2) => {
                    vals[idx] = Some(50.0);
                    json!({ "Treatment": { "group_name": "DrugA", "dilution_x": 10.0, "replicate": 1 } })
                }
                (0, 3) => {
                    vals[idx] = Some(51.0);
                    json!({ "Treatment": { "group_name": "DrugA", "dilution_x": 10.0, "replicate": 2 } })
                }
                (0, 4) => {
                    vals[idx] = Some(90.0);
                    json!({ "Treatment": { "group_name": "DrugA", "dilution_x": 100.0, "replicate": 1 } })
                }
                (0, 5) => {
                    vals[idx] = Some(91.0);
                    json!({ "Treatment": { "group_name": "DrugA", "dilution_x": 100.0, "replicate": 2 } })
                }
                (1, 0) => {
                    vals[idx] = Some(2.0);
                    json!("Blank")
                }
                (1, 1) => {
                    vals[idx] = Some(4.0);
                    json!("Blank")
                }
                _ => json!("Excluded"),
            };
            wells.push(role);
        }
    }
    let plate_out = ok_cmd(
        &mut s,
        "table.importPlateMap",
        json!({
            "sheet_id": "plate-col-split",
            "template": { "name": "DoseCheck", "geometry": "Wells96", "x_title": "Dose", "wells": wells },
            "values": vals,
            "target_kind": "Column",
            "subtract_blank_mean": false
        }),
    );
    assert!(
        plate_out.warnings.iter().any(|w| w.contains("split") && w.contains("DrugA")),
        "expected warning on split multi-dilution Column groups, got {:?}",
        plate_out.warnings
    );
    let TableArchetype::Column(ref col) = ds(&s, "plate-col-split").archetype else { panic!("expected Column") };
    let titles: Vec<&str> = col.data_sets.iter().map(|d| d.title.as_str()).collect();
    assert_eq!(titles, vec!["DrugA (1)", "DrugA (10)", "DrugA (100)", "Blank"]);
    assert_eq!(col.active_column_values(0), vec![10.0, 11.0]);
    assert_eq!(col.active_column_values(1), vec![50.0, 51.0]);
    assert_eq!(col.active_column_values(2), vec![90.0, 91.0]);
}

#[test]
fn batch_clear_exclude_audit_and_sparse_linked_region_guards_scale_linearly() {
    use curvebook_doc::{
        Cell, DataSheet, ErrorCode, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, MultipleVariablesTable,
        SheetCellRange, VariableRole, VariableSource,
    };

    const ROWS: usize = 2_000;
    let mut mv = MultipleVariablesTable::new(3, ROWS).unwrap();
    mv.variables[0].title = String::from("InputA");
    mv.variables[1].title = String::from("InputB");
    mv.variables[2].title = String::from("CalcSum");
    mv.variables[2].source = VariableSource::Calculated { formula: String::from("[InputA] + [InputB]") };
    for r in 0..ROWS {
        mv.variables[0].cells[r] = Cell::number(r as f64);
        mv.variables[1].cells[r] = Cell::number((r * 2) as f64);
    }
    mv.variables[0].refresh_inferred_role();
    mv.variables[1].refresh_inferred_role();

    let mut sheet = DataSheet::new("mv-large", "Large MV", TableArchetype::MultipleVariables(mv)).unwrap();
    // Attach a sparse linked region owning the last 500 rows of column 0.
    let owned_coords: Vec<CellCoord> = (1_500..ROWS).map(|r| CellCoord::new(r, 0, 0)).collect();
    sheet
        .add_linked_region(LinkedDataRegion {
            id: String::from("lnk-sparse"),
            spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: ImportFilterSpec::default(), placement: ImportPlacementSpec::default() },
            target_range: SheetCellRange::new(CellCoord::new(1_500, 0, 0), CellCoord::new(ROWS - 1, 0, 0)),
            provenance_summary: String::from("sparse linked block"),
            owned_cells: Some(owned_coords),
            source_digest: None,
            record_source_constants: false,
        })
        .unwrap();

    let mut s = session_with("Batch Scale", vec![sheet]);

    // 1. Sparse linked-region guards reject range & coord-list overlaps without mutating any cells.
    let excl_conflict = err_cmd(
        &mut s,
        "table.excludeCells",
        json!({ "sheet_id": "mv-large", "row_start": 1400, "row_end": 1600, "col_start": 0, "col_end": 0, "excluded": true }),
    );
    assert_eq!(excl_conflict.code, ErrorCode::Conflict);
    assert_eq!(ds(&s, "mv-large").excluded_cell_count(), 0);

    let clear_conflict =
        err_cmd(&mut s, "table.clearCells", json!({ "sheet_id": "mv-large", "cells": [{ "row": 10, "col": 0 }, { "row": 1999, "col": 0 }] }));
    assert_eq!(clear_conflict.code, ErrorCode::Conflict);
    assert_eq!(cell_num(&s, "mv-large", 10, 0, 0), Some(10.0));

    // 2. Batch exclusion with reason on 1,200 non-linked cells + indexed exclusion audit report.
    let excl_out = ok_cmd(
        &mut s,
        "table.excludeCellsWithReason",
        json!({
            "sheet_id": "mv-large",
            "range": { "start": { "row": 0, "col": 0 }, "end": { "row": 1199, "col": 0 } },
            "reason_tag": "qc_flag",
            "note": "batch audit",
            "timestamp_utc": "unix:500"
        }),
    );
    assert_eq!(excl_out.payload["count"], 1_200);
    assert_eq!(ds(&s, "mv-large").exclusion_notes.len(), 1_200);

    let report = ok_cmd(&mut s, "table.exclusionAuditReport", json!({ "sheet_id": "mv-large" }));
    assert_eq!(report.payload["total_excluded"], 1_200);
    assert_eq!(report.payload["annotated_count"], 1_200);
    assert_eq!(report.payload["unannotated_count"], 0);

    // 3. Batch un-exclude of rows 0..=599 prunes exactly 600 notes in one pass.
    let unexcl = ok_cmd(
        &mut s,
        "table.excludeCells",
        json!({ "sheet_id": "mv-large", "row_start": 0, "row_end": 599, "col_start": 0, "col_end": 0, "excluded": false }),
    );
    assert_eq!(unexcl.payload["updated_count"], 600);
    assert_eq!(ds(&s, "mv-large").exclusion_notes.len(), 600);
    assert_eq!(ds(&s, "mv-large").excluded_cell_count(), 600);

    // 4. Range clear on rows 600..=1199 clears values AND remaining 600 exclusion notes in one batch.
    let range_clear =
        ok_cmd(&mut s, "table.clearCells", json!({ "sheet_id": "mv-large", "row_start": 600, "row_end": 1199, "col_start": 0, "col_end": 0 }));
    assert_eq!(range_clear.payload["cleared_count"], 600);
    assert_eq!(ds(&s, "mv-large").exclusion_notes.len(), 0);
    assert_eq!(cell_num(&s, "mv-large", 600, 0, 0), None);
    assert_eq!(cell_num(&s, "mv-large", 1200, 0, 0), Some(1200.0));

    // 5. Full-sheet clear with `unlink: true, region_id: "lnk-sparse"` clears all editable MV columns
    //    (skipping calculated column 2) and refreshes MV roles cleanly.
    let clear_all = ok_cmd(&mut s, "table.clearCells", json!({ "sheet_id": "mv-large", "all": true, "unlink": true, "region_id": "lnk-sparse" }));
    assert_eq!(clear_all.payload["cleared_count"], ROWS * 2);
    assert!(ds(&s, "mv-large").linked_regions.is_empty());
    let TableArchetype::MultipleVariables(ref mv_after) = ds(&s, "mv-large").archetype else { panic!("expected MV") };
    assert!(mv_after.variables[0].cells.iter().all(|c| c.is_empty() && !c.excluded));
    assert!(mv_after.variables[1].cells.iter().all(|c| c.is_empty() && !c.excluded));
    assert_eq!(mv_after.variables[0].role, VariableRole::Continuous);
}

/// Columns A, B, C, with replicates when `replicates > 1`, normalized into `t` and plotted as `g`.
fn normalized_replicate_session(replicates: usize) -> Session {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d", "kind": "grouped", "cols": 3, "rows": 3, "replicates": replicates }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "d", "titles": ["A", "B", "C"] }));
    for col in 0..3 {
        for row in 0..3 {
            for sub in 0..replicates {
                let value = 10 * (col + 1) + row + sub;
                ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d", "row": row, "col": col, "subcol": sub, "value": value }));
            }
        }
    }
    ok_cmd(&mut s, "transform.run", json!({ "sheet_id": "t", "source_sheet_id": "d", "kind": "math", "y_transform": "log10" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "t", "kind": "grouped" }));
    s
}

/// `(series, point, subcolumn)` of one formatted point.
type FormattedPoint = (usize, usize, Option<usize>);

fn graph_columns_and_override_points(s: &Session) -> (Vec<usize>, Vec<FormattedPoint>) {
    let spec = &s.document().graph_sheet(&SheetId::new("g")).unwrap().spec;
    (spec.series.iter().map(|x| x.data_set_index).collect(), spec.point_overrides.iter().map(|o| (o.series_index, o.point_index, o.subcol)).collect())
}

#[test]
fn graphs_of_a_frozen_transform_keep_their_columns_and_rows_until_it_is_unfrozen() {
    let mut s = normalized_replicate_session(1);
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "live", "source_sheet_id": "t", "kind": "descriptive_stats", "selected_data_sets": [1] }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "stats", "source_sheet_id": "d", "kind": "descriptive_stats", "selected_data_sets": [1] }));
    ok_cmd(&mut s, "graph.formatSelectedPoints", json!({ "sheet_id": "g", "points": [{ "series_index": 1, "point_index": 0 }], "color": "#ff0000" }));
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "t" }));
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "stats" }));
    let before = graph_columns_and_override_points(&s);
    assert_eq!(before.0, vec![0, 1, 2]);
    let mean_b = rs(&s, "live").lookup_scalar("Mean", Some(1)).unwrap();

    let ins_col = ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "New" }));
    assert_eq!(graph_columns_and_override_points(&s), before, "a source column insert must not move a frozen result's graph");
    let ins_row = ok_cmd(&mut s, "table.insertRows", json!({ "sheet_id": "d", "at_row": 0, "count": 1 }));
    assert_eq!(graph_columns_and_override_points(&s), before, "a source row insert must not move a frozen result's graph");
    assert!(ins_col.warnings.is_empty() && ins_row.warnings.is_empty(), "{:?} {:?}", ins_col.warnings, ins_row.warnings);

    // A live analysis of the frozen table still reads column B of that unchanged table.
    assert_eq!(rs(&s, "live").analysis.selected_data_sets, vec![1]);
    assert_eq!(rs(&s, "live").lookup_scalar("Mean", Some(1)), Some(mean_b));
    // The frozen result's own settings point into the live source, so they follow it.
    assert_eq!(rs(&s, "stats").analysis.selected_data_sets, vec![2]);

    // Unfreezing recomputes the table with the inserted column; its dependents follow the titles.
    let unfrozen = ok_cmd(&mut s, "sheet.unfreeze", json!({ "sheet_id": "t" }));
    assert_eq!(graph_columns_and_override_points(&s).0, vec![1, 2, 3], "series must stay on A, B and C");
    assert_eq!(rs(&s, "live").analysis.selected_data_sets, vec![2]);
    assert!((rs(&s, "live").lookup_scalar("Mean", Some(2)).unwrap() - mean_b).abs() < 1e-12);
    assert!(unfrozen.warnings.iter().any(|w| w.contains("`g`") && w.contains("rows")), "{:?}", unfrozen.warnings);
}

#[test]
fn inserting_a_source_column_keeps_replicate_point_formatting_on_the_last_transform_column() {
    let mut s = normalized_replicate_session(2);
    ok_cmd(
        &mut s,
        "graph.formatSelectedPoints",
        json!({ "sheet_id": "g", "overrides": [{ "series_index": 2, "point_index": 0, "subcol": 1, "color": "#ff0000" }] }),
    );
    let out = ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "New" }));
    let (columns, overrides) = graph_columns_and_override_points(&s);
    assert_eq!(overrides.len(), 1, "override dropped: {:?}", out.warnings);
    assert_eq!((columns[overrides[0].0], overrides[0].1, overrides[0].2), (3, 0, Some(1)));
}

fn two_measure_mv_table(s: &mut Session, id: &str, titles: &[&str]) {
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": id, "kind": "multiple_variables", "cols": titles.len(), "rows": 6 }));
    ok_cmd(s, "table.setGroupTitles", json!({ "sheet_id": id, "titles": titles }));
    for row in 0..6 {
        for col in 0..titles.len() {
            let value = if col == 0 { json!(if row < 3 { "Ctl" } else { "Trt" }) } else { json!((row * row + 1) * col + (row * 7) % 5) };
            ok_cmd(s, "table.setCell", json!({ "sheet_id": id, "row": row, "col": col, "value": value }));
        }
    }
}

#[test]
fn changing_the_analyzed_table_keeps_the_chosen_group_and_response_columns() {
    let chosen = |s: &Session| match &rs(s, "r").analysis.kind {
        AnalysisKind::TwoGroupComparison(tg) => (tg.mv_group_column, tg.mv_response_column),
        other => panic!("expected a two-group comparison, got {other:?}"),
    };
    let mut s = Session::new();
    two_measure_mv_table(&mut s, "s1", &["Group", "Weight", "Height"]);
    two_measure_mv_table(&mut s, "s2", &["Group", "Weight", "Height"]);
    two_measure_mv_table(&mut s, "narrow", &["Group", "Weight"]);
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "r", "source_sheet_id": "s1", "kind": "unpaired_t", "mv_group_column": 0, "mv_response_column": 1 }),
    );

    // The dialog always sends the (here unchanged) selection along with the new table.
    for params in [json!({ "sheet_id": "r", "source_sheet_id": "s2" }), json!({ "sheet_id": "r", "source_sheet_id": "s1", "selected_data_sets": [] })]
    {
        ok_cmd(&mut s, "analysis.retargetData", params);
        assert_eq!(chosen(&s), (Some(0), Some(1)));
    }

    // Columns the new table does not have are replaced by its defaults, and the command says so.
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "mv_response_column": 2 }));
    let out = ok_cmd(&mut s, "analysis.retargetData", json!({ "sheet_id": "r", "source_sheet_id": "narrow" }));
    assert_eq!(chosen(&s), (Some(0), Some(1)));
    assert!(out.warnings.iter().any(|w| w.contains("column settings")), "{:?}", out.warnings);

    // A different explicit selection still replaces the stored columns.
    ok_cmd(&mut s, "analysis.retargetData", json!({ "sheet_id": "r", "source_sheet_id": "s1", "selected_data_sets": [0, 2] }));
    assert_eq!(chosen(&s), (Some(0), Some(2)));

    // Nonlinear fits and Kaplan-Meier curves keep their columns too.
    ok_cmd(
        &mut s,
        "fit.run",
        json!({ "sheet_id": "f", "source_sheet_id": "s1", "equation_id": "straight_line", "mv_x_columns": [2], "mv_y_column": 1, "allow_failed": true }),
    );
    ok_cmd(&mut s, "analysis.retargetData", json!({ "sheet_id": "f", "source_sheet_id": "s2", "allow_failed": true }));
    let AnalysisKind::NonlinearRegression(nl) = &rs(&s, "f").analysis.kind else { panic!("expected a nonlinear fit") };
    assert_eq!((nl.mv_x_columns.as_slice(), nl.mv_y_column), ([2].as_slice(), Some(1)));

    for id in ["k1", "k2"] {
        two_measure_mv_table(&mut s, id, &["Group", "Early", "Late", "Event"]);
        for row in 0..6 {
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": id, "row": row, "col": 3, "value": usize::from(row != 2) }));
        }
    }
    let km = json!({ "sheet_id": "km", "source_sheet_id": "k1", "kind": "kaplan_meier", "mv_time_column": 2, "mv_status_column": 3, "mv_group_column": 0 });
    ok_cmd(&mut s, "stats.run", km);
    ok_cmd(&mut s, "analysis.retargetData", json!({ "sheet_id": "km", "source_sheet_id": "k2" }));
    let AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { mv_time_column, mv_status_column, mv_group_column, .. }) =
        &rs(&s, "km").analysis.kind
    else {
        panic!("expected Kaplan-Meier")
    };
    assert_eq!((*mv_time_column, *mv_status_column, *mv_group_column), (Some(2), Some(3), Some(0)));
}

#[test]
fn reference_level_can_change_while_the_stored_order_names_a_level_no_longer_in_the_data() {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "m", "kind": "multiple_variables", "cols": 1, "rows": 3 }));
    for (row, level) in ["Vehicle", "Low", "High"].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "m", "row": row, "col": 0, "value": level }));
    }
    ok_cmd(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "m", "col": 0, "levels": ["Vehicle", "Low", "High"] }));
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "m", "edits": [{ "row": 2, "col": 0, "value": null }] }));
    let out = ok_cmd(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "m", "col": 0, "reference_level": "Low" }));
    assert_eq!(out.payload["levels"], json!(["Low", "Vehicle"]));
    // Levels typed by the caller are still checked, and so is the reference level itself.
    err_cmd(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "m", "col": 0, "levels": ["Vehicle", "Hihg"] }));
    err_cmd(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "m", "col": 0, "reference_level": "High" }));
}

#[test]
fn table_archive_with_a_plain_manifest_opens_under_an_unknown_extension() {
    let archive = |manifest: &str| {
        let mut zip = curvebook_format::zip::ZipWriter::new();
        zip.add_file("manifest.json", manifest.as_bytes().to_vec()).unwrap();
        zip.add_file("tables/dose.csv", b"X,Control\n1,10\n2,20\n".to_vec()).unwrap();
        zip.finish().unwrap()
    };
    let load = |bytes: &[u8]| curvebook_engine::services::load_project_from_bytes(std::path::Path::new("study.zip"), bytes, false);

    let plain = archive(r#"{ "title": "Study", "tables": [{ "id": "t1", "title": "Dose", "csv": "tables/dose.csv" }] }"#);
    assert_eq!(load(&plain).unwrap().doc.data_sheets.len(), 1);
    // A manifest that names a project format is CurveBook's own and keeps CurveBook's error.
    let damaged = load(&archive(r#"{ "format": "curvebook-project" }"#)).unwrap_err();
    assert!(!damaged.message().contains(".prism"), "{}", damaged.message());
}

#[test]
fn drawn_only_curve_reports_automatic_start_values_recorded_by_the_run() {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 1, "rows": 5 }));
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "xy", "values": [1.0, 2.0, 4.0, 8.0, 16.0] }));
    for (row, y) in [10.0, 18.0, 29.0, 41.0, 52.0].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "xy", "row": row, "col": 0, "value": y }));
    }
    let rules = json!([{ "name": "Vmax", "scope": "local", "initial_override": 60.0 }]);
    ok_cmd(
        &mut s,
        "fit.run",
        json!({ "sheet_id": "drawn", "source_sheet_id": "xy", "equation_id": "michaelis_menten", "plot_function_only": true, "parameter_rules": rules }),
    );
    let id = SheetId::new("drawn");
    let km = s.document().result_sheet(&id).unwrap().lookup_scalar("Km", Some(0)).expect("a drawn curve records its values");
    let text =
        curvebook_engine::methods_report::generate_methods_report(s.document(), &id, curvebook_engine::methods_report::ReportFormat::PlainText)
            .unwrap();
    assert!(text.contains("Vmax: set to 60") && text.contains("Km: automatic start value (") && km.is_finite(), "{text}");
}

#[test]
fn raw_replicates_without_a_count_is_refused_instead_of_read_as_separate_data_sets() {
    let csv = "Dose,A (Y1),A (Y2),B (Y1),B (Y2)\n1,10,11,20,21\n2,12,13,22,23\n";
    for (mode, archetype) in [("raw_replicates", "xy"), ("replicates", "xy"), ("raw", "grouped")] {
        let mut s = Session::new();
        let params = json!({ "sheet_id": "t", "archetype": archetype, "csv": csv, "subcolumn_mode": mode });
        let err = err_cmd(&mut s, "table.importCsv", params);
        assert_eq!((err.code, &err.details.as_ref().unwrap()["pointer"]), (ErrorCode::BadInput, &json!("/replicates")), "{mode}: {err}");
        assert!(err.remediation.as_deref().unwrap().contains("RawReplicates"), "{err:?}");
        assert!(s.document().data_sheets.is_empty());
    }
    let mut s = Session::new();
    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "n", "archetype": "xy", "csv": csv, "subcolumn_mode": "raw_replicates", "replicates": 2 }));
    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "o", "archetype": "xy", "csv": csv, "subcolumn_mode": { "RawReplicates": 2 } }));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "one", "archetype": "xy", "csv": csv, "subcolumn_mode": "raw_replicates", "replicates": 1 }),
    );
    let data_sets = |id: &str| s.document().data_sheet(&SheetId::new(id)).unwrap().archetype.data_set_columns().map_or(0, <[_]>::len);
    assert_eq!((data_sets("n"), data_sets("o"), data_sets("one")), (2, 2, 4));

    let mode_err = err_cmd(&mut s, "table.setSubcolumnMode", json!({ "sheet_id": "n", "subcolumn_mode": "raw_replicates", "allow_lossy": true }));
    assert_eq!(mode_err.details.as_ref().unwrap()["pointer"], "/replicates", "{mode_err}");
    let create_err = err_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "c", "title": "C", "kind": "xy", "subcolumn_mode": "raw_replicates" }));
    assert_eq!(create_err.details.as_ref().unwrap()["pointer"], "/replicates", "{create_err}");
    let clone_err = err_cmd(&mut s, "sheet.clonePipeline", json!({ "sheet_id": "n", "override_subcolumn_mode": "raw_replicates" }));
    assert_eq!(clone_err.details.as_ref().unwrap()["pointer"], "/override_replicates", "{clone_err}");
}

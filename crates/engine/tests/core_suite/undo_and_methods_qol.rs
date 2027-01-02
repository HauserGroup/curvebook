//! Integration tests for `G12` (read-only dispatch + bounded undo stack) and
//! `R10.10` (`stats.pvalueStack` undo/redo and methods-report integration).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use std::time::Instant;

use curvebook_engine::{MAX_UNDO_CELL_BUDGET, MAX_UNDO_ENTRIES};
use curvebook_testkit::{TempDirGuard, two_dataset_4pl_xy_sheet};

#[test]
fn g12_read_only_commands_preserve_redo_stack_and_undo_depth() {
    let mut session = session_with("G12 ReadOnly Check", vec![two_dataset_4pl_xy_sheet("xy-1", "Dose Assay", false).unwrap()]);
    run_cmds(
        &mut session,
        &[
            ("sheet.rename", json!({ "sheet_id": "xy-1", "title": "Dose Assay v2" })),
            ("fit.run", json!({ "sheet_id": "fit-1", "source_sheet_id": "xy-1", "kind": "four_parameter_logistic" })),
            ("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "xy-1", "kind": "xy" })),
            ("layout.create", json!({ "sheet_id": "lay-1", "title": "Figure 1" })),
            ("sheet.rename", json!({ "sheet_id": "xy-1", "title": "Dose Assay v3" })),
        ],
    );
    assert_eq!(session.undo_depth(), 5);
    assert!(session.undo().unwrap());
    assert_eq!((session.undo_depth(), session.redo_depth()), (4, 1));
    assert_eq!(ds(&session, "xy-1").title, "Dose Assay v2");

    let dir = TempDirGuard::new("g12-readonly").unwrap();
    let ro_calls: Vec<(&str, Value)> = vec![
        ("project.inspect", json!({})),
        ("project.save", json!({ "path": dir.child("ro.curvebook").to_string_lossy() })),
        ("project.saveTemplate", json!({})),
        ("project.listCheckpoints", json!({})),
        ("table.exportCsv", json!({ "sheet_id": "xy-1", "path": dir.child("ro.csv").to_string_lossy() })),
        ("table.exclusionAuditReport", json!({ "sheet_id": "xy-1" })),
        ("table.convertArchetype", json!({ "sheet_id": "xy-1", "target_kind": "Column", "allow_lossy": true, "preview_only": true })),
        ("analysis.exportJson", json!({ "sheet_id": "fit-1", "path": dir.child("ro.json").to_string_lossy() })),
        ("analysis.exportCsv", json!({ "sheet_id": "fit-1" })),
        ("result.generateReport", json!({ "result_sheet_id": "fit-1", "format": "markdown" })),
        ("graph.preflightCheck", json!({ "sheet_id": "g-1" })),
        ("export.svg", json!({ "sheet_id": "g-1" })),
        ("export.pdf", json!({ "sheet_id": "g-1" })),
        ("export.png", json!({ "sheet_id": "g-1", "dpi": 96 })),
        ("export.tiff", json!({ "sheet_id": "g-1", "dpi": 96 })),
        ("graph.exportSvg", json!({ "sheet_id": "g-1" })),
        ("graph.exportPdf", json!({ "sheet_id": "g-1" })),
        ("graph.exportPng", json!({ "sheet_id": "g-1", "dpi": 96 })),
        ("graph.exportEmf", json!({ "sheet_id": "g-1", "path": dir.child("g1.emf").to_string_lossy() })),
        ("layout.exportEmf", json!({ "sheet_id": "lay-1", "path": dir.child("lay1.emf").to_string_lossy() })),
    ];
    for (cmd, params) in ro_calls {
        let out = ok_cmd(&mut session, cmd, params);
        assert!(!out.mutated && session.undo_depth() == 4 && session.redo_depth() == 1, "`{cmd}` broke read-only invariants");
    }

    assert!(session.redo().unwrap());
    assert_eq!((ds(&session, "xy-1").title.as_str(), session.undo_depth(), session.redo_depth()), ("Dose Assay v3", 5, 0));

    assert!(session.undo().unwrap() && session.redo_depth() == 1);
    let conv = ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "xy-1", "target_kind": "Column", "allow_lossy": true }));
    assert!(conv.mutated && session.undo_depth() == 5 && session.redo_depth() == 0);
}

#[test]
fn g12_one_million_cell_read_only_execution_avoids_snapshot_clone() {
    let sheet = DataSheet::new(
        SheetId::new("mv-1m"),
        "One Million Cells",
        TableArchetype::MultipleVariables(MultipleVariablesTable::new(1, 1_000_000).unwrap()),
    )
    .unwrap();
    assert_eq!(sheet.archetype.allocated_cell_slots(), 1_000_000);
    let mut session = session_with("1M Cell Benchmark", vec![sheet]);

    run_cmds(
        &mut session,
        &[
            ("sheet.rename", json!({ "sheet_id": "mv-1m", "title": "1M Step 1" })),
            ("sheet.rename", json!({ "sheet_id": "mv-1m", "title": "1M Step 2" })),
        ],
    );
    assert!(session.undo().unwrap());
    assert_eq!((session.undo_depth(), session.redo_depth(), session.undo_cell_slots()), (1, 1, 1_000_000));

    let start = Instant::now();
    for _ in 0..25 {
        assert!(!ok_cmd(&mut session, "project.inspect", json!({})).mutated);
    }
    assert!(start.elapsed().as_secs_f64() < 2.0, "25 read-only calls on 1M-cell doc took too long");
    assert_eq!((session.undo_depth(), session.redo_depth(), session.undo_cell_slots()), (1, 1, 1_000_000));
}

#[test]
fn g12_undo_stack_bounds_entries_at_64() {
    assert_eq!(MAX_UNDO_ENTRIES, 64);
    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "col-1", "kind": "column", "cols": 1, "rows": 1 }));
    for step in 1_u32..=80 {
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "col-1", "row": 0, "col": 0, "value": f64::from(step) }));
    }
    assert_eq!(session.undo_depth(), MAX_UNDO_ENTRIES);
    for _ in 0..MAX_UNDO_ENTRIES {
        assert!(session.undo().unwrap());
    }
    assert_eq!((session.undo_depth(), session.redo_depth()), (0, MAX_UNDO_ENTRIES));
    assert!(!session.undo().unwrap());
    assert_eq!(cell_num(&session, "col-1", 0, 0, 0), Some(16.0));
}

#[test]
fn g12_undo_cell_budget_evicts_oldest_and_keeps_oversized_newest() {
    assert_eq!(MAX_UNDO_CELL_BUDGET, 25_000_000);

    // Phase 1: 10M-slot snapshots cap at 2 entries (20M <= 25M), evicting oldest on 3rd edit.
    {
        let sheet = DataSheet::new(
            SheetId::new("mv-10m"),
            "Initial 10M",
            TableArchetype::MultipleVariables(MultipleVariablesTable::new(100, 100_000).unwrap()),
        )
        .unwrap();
        assert_eq!(sheet.archetype.allocated_cell_slots(), 10_000_000);
        let mut session = session_with("Budget Eviction", vec![sheet]);

        ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": "mv-10m", "title": "Rev 1" }));
        assert_eq!((session.undo_depth(), session.undo_cell_slots()), (1, 10_000_000));
        ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": "mv-10m", "title": "Rev 2" }));
        assert_eq!((session.undo_depth(), session.undo_cell_slots()), (2, 20_000_000));
        ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": "mv-10m", "title": "Rev 3" }));
        assert_eq!((session.undo_depth(), session.undo_cell_slots()), (2, 20_000_000));

        assert!(session.undo().unwrap() && ds(&session, "mv-10m").title == "Rev 2");
        assert!(session.undo().unwrap() && ds(&session, "mv-10m").title == "Rev 1");
        assert!(!session.undo().unwrap());
    }

    // Phase 2: single snapshot > 25M slots keeps only the newest snapshot (`len == 1`).
    {
        let sheet = DataSheet::new(
            SheetId::new("mv-26m"),
            "Oversized Init",
            TableArchetype::MultipleVariables(MultipleVariablesTable::new(260, 100_000).unwrap()),
        )
        .unwrap();
        assert_eq!(sheet.archetype.allocated_cell_slots(), 26_000_000);
        let mut session = session_with("Oversized Newest Retained", vec![sheet]);

        for rev in ["Oversized Rev 1", "Oversized Rev 2"] {
            ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": "mv-26m", "title": rev }));
            assert_eq!((session.undo_depth(), session.undo_cell_slots()), (1, 26_000_000));
        }
        assert!(session.undo().unwrap() && ds(&session, "mv-26m").title == "Oversized Rev 1");
        assert!(!session.undo().unwrap());
    }
}

#[test]
fn r10_10_pvalue_stack_executes_updates_undoes_and_generates_methods_report() {
    let pvals = [0.001_f64, 0.015, 0.032, 0.045, 0.21, 0.80];
    let sec: Vec<f64> = pvals.iter().map(|&p| (p * 1.5).min(1.0)).collect();
    let mut session =
        session_with("Differential Screen P Values", vec![col_sheet("p-col", "Raw P Stack", &[("Screen_P", &pvals), ("Secondary_P", &sec)])]);

    let run_out = ok_cmd(
        &mut session,
        "stats.pvalueStack",
        json!({ "sheet_id": "res-pstack", "source_sheet_id": "p-col", "method": "benjamini_hochberg", "threshold": 0.05, "column": 0 }),
    );
    assert_eq!(run_out.payload["sheet_id"], "res-pstack");
    let rs_bh = rs(&session, "res-pstack");
    assert_eq!(rs_bh.status, ResultStatus::UpToDate);
    assert_eq!(rs_bh.scalars.iter().find(|s| s.key == "TotalInputCount").map(|s| s.value), Some(6.0));
    assert_eq!(rs_bh.scalars.iter().find(|s| s.key == "TotalDiscoveries").map(|s| s.value), Some(2.0));
    assert!(rs_bh.tabs.iter().any(|t| t.id == "pvalue-stack-summary") && rs_bh.tabs.iter().any(|t| t.id == "pvalue-stack-adjusted"));

    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "p-col", "row": 5, "col": 1, "value": 1.25 }));
    let err = err_cmd(&mut session, "stats.pvalueStack", json!({ "sheet_id": "res-bad", "source_sheet_id": "p-col", "column": 1 })).to_string();
    assert!(err.contains("Domain") || err.contains("[0, 1]") || err.contains("failed"), "got: {err}");

    ok_cmd(
        &mut session,
        "analysis.updateParams",
        json!({ "sheet_id": "res-pstack", "kind": AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::HolmBonferroni, threshold: 0.05, column: Some(0) }) }),
    );
    let discoveries = |s: &Session| rs(s, "res-pstack").scalars.iter().find(|e| e.key == "TotalDiscoveries").map(|e| e.value);
    assert_eq!(discoveries(&session), Some(1.0));
    assert!(session.undo().unwrap() && discoveries(&session) == Some(2.0));
    assert!(session.redo().unwrap() && discoveries(&session) == Some(1.0));

    for fmt in ["plain", "markdown", "latex"] {
        let rep = ok_cmd(&mut session, "result.generateReport", json!({ "result_sheet_id": "res-pstack", "format": fmt }));
        let text = rep.payload["report"].as_str().unwrap();
        assert_clean_room_prose(text);
        assert!(text.contains("Holm") || text.contains("FWER"), "expected Holm text in {fmt}:\n{text}");
        assert!(text.contains("Shaffer 1995"), "expected Shaffer 1995 review citation in {fmt}:\n{text}");
    }

    // Verify all seven short input aliases (`holm`, `hochberg`, `hommel`, `bonferroni`, `BH`, `fdr`, `BY`)
    // resolve cleanly in `stats.pvalueStack` and emit the expected methods-report citations.
    let alias_cases: [(&str, PValueStackMethod, &str); 7] = [
        ("holm", PValueStackMethod::HolmBonferroni, "Holm 1979"),
        ("hochberg", PValueStackMethod::Hochberg, "Hochberg 1988"),
        ("hommel", PValueStackMethod::Hommel, "Hommel 1988"),
        ("bonferroni", PValueStackMethod::Bonferroni, "Dunn 1961"),
        ("BH", PValueStackMethod::BenjaminiHochberg, "Benjamini & Hochberg 1995"),
        ("fdr", PValueStackMethod::BenjaminiHochberg, "Benjamini & Hochberg 1995"),
        ("BY", PValueStackMethod::BenjaminiYekutieli, "Benjamini & Yekutieli 2001"),
    ];
    for (alias, expected_method, expected_cite) in alias_cases {
        let sid = format!("res-alias-{}", alias.to_ascii_lowercase());
        ok_cmd(
            &mut session,
            "stats.pvalueStack",
            json!({ "sheet_id": sid, "source_sheet_id": "p-col", "method": alias, "threshold": 0.05, "column": 0 }),
        );
        let rsheet = rs(&session, &sid);
        assert_eq!(
            rsheet.analysis.kind,
            AnalysisKind::PValueStack(PValueStackSpec { method: expected_method, threshold: 0.05, column: Some(0) }),
            "alias {alias}"
        );
        let rep = ok_cmd(&mut session, "result.generateReport", json!({ "result_sheet_id": sid, "format": "plain" }));
        let text = rep.payload["report"].as_str().unwrap();
        assert!(text.contains(expected_cite), "expected {expected_cite} for alias {alias}:\n{text}");
        assert!(text.contains("Shaffer 1995"), "expected Shaffer 1995 for alias {alias}:\n{text}");
    }
}

#[test]
fn cb113_methods_report_for_imported_snapshot_omits_curvebook_performed_and_default_alpha() {
    use curvebook_doc::{AnalysisSpec, ImportedSnapshotSpec, ProjectDocument, ResultSheet};

    let mut doc = ProjectDocument::new("CB-113 Snapshot").unwrap();
    doc.add_data_sheet(col_sheet("d1", "Groups", &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])])).unwrap();
    let spec = AnalysisSpec::new(
        SheetId::new("res-imp"),
        SheetId::new("d1"),
        AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec { original_kind_label: String::from("T_TESTS_AND_NONPARAMETRIC") }),
    )
    .unwrap();
    let rs = ResultSheet::new_imported(spec, "pzfx", "T_TESTS_AND_NONPARAMETRIC", "Imported snapshot").unwrap();
    doc.add_result_sheet(rs).unwrap();
    let mut session = Session::from_document(doc);

    for fmt in ["plain", "markdown", "latex"] {
        let rep = ok_cmd(&mut session, "result.generateReport", json!({ "result_sheet_id": "res-imp", "scope": "methods", "format": fmt }));
        let text = rep.payload["report"].as_str().unwrap();
        assert!(!text.contains("performed in CurveBook"), "must not claim CurveBook performed imported snapshot ({fmt}):\n{text}");
        assert!(!text.contains("95%") && !text.contains("0.05"), "must not claim CurveBook default confidence/alpha ({fmt}):\n{text}");
        assert!(text.contains("imported") && text.contains("not computed by CurveBook"), "must state results were imported ({fmt}):\n{text}");
    }
}

fn minimal_png_base64(r: u8, g: u8, b: u8) -> String {
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let img = RgbaImage::from_pixel(2, 2, Rgba([r, g, b, 255]));
    let mut png = Vec::new();
    img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).unwrap();
    let mut out = String::with_capacity(png.len().div_ceil(3) * 4);
    for chunk in png.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 0x3f) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 0x3f) as usize] as char } else { '=' });
    }
    out
}

#[test]
fn undo_redo_and_rollback_preserve_checkpoints_and_image_assets_across_modified_and_unmodified_commands() {
    use std::sync::atomic::AtomicBool;

    use curvebook_doc::ErrorCode;
    use curvebook_engine::Caller;

    let mut session = session_with("Asset & Checkpoint Undo", vec![col_sheet("d1", "Groups", &[("A", &[1.0, 2.0]), ("B", &[3.0, 4.0])])]);
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "title": "Plot" }));
    ok_cmd(&mut session, "layout.create", json!({ "sheet_id": "l1", "title": "Figure 1" }));
    ok_cmd(
        &mut session,
        "graph.insertImage",
        json!({ "sheet_id": "g1", "bytes_base64": minimal_png_base64(200, 40, 20), "bounds_pt": { "x": 10.0, "y": 10.0, "width": 40.0, "height": 40.0 } }),
    );
    ok_cmd(&mut session, "project.createCheckpoint", json!({ "id": "cp-1", "name": "Milestone 1", "timestamp_utc": "unix:100" }));
    assert_eq!((session.document().checkpoints.len(), session.document().image_assets.len()), (1, 1));
    let state_0 = session.document().clone();

    // 1. Unmodified-checkpoints/assets command (`table.setCells`) omits both from snapshot yet preserves them in place.
    ok_cmd(
        &mut session,
        "table.setCells",
        json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }] }),
    );
    assert_eq!(session.document().checkpoints, state_0.checkpoints);
    assert_eq!(session.document().image_assets, state_0.image_assets);
    let state_1 = session.document().clone();

    // 2. Checkpoint-modifying command (`project.createCheckpoint`) captures checkpoints while omitting image assets.
    ok_cmd(&mut session, "project.createCheckpoint", json!({ "id": "cp-2", "name": "Milestone 2", "timestamp_utc": "unix:200" }));
    assert_eq!((session.document().checkpoints.len(), session.document().image_assets.len()), (2, 1));
    let state_2 = session.document().clone();

    // 3. Image-asset-modifying command (`layout.insertImage`) captures image assets while omitting checkpoints.
    ok_cmd(
        &mut session,
        "layout.insertImage",
        json!({ "sheet_id": "l1", "bytes_base64": minimal_png_base64(20, 180, 90), "bounds_pt": { "x": 5.0, "y": 5.0, "width": 30.0, "height": 30.0 } }),
    );
    assert_eq!((session.document().checkpoints.len(), session.document().image_assets.len()), (2, 2));
    let state_3 = session.document().clone();

    // 4. Another unmodified command (`sheet.rename`), followed by error rollback and cancellation rollback.
    ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": "d1", "title": "Groups Renamed" }));
    let state_4 = session.document().clone();

    let oob_err = err_cmd(&mut session, "table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 999, "col": 0, "value": 1.0 }] }));
    assert_eq!(oob_err.code, ErrorCode::BadInput);
    assert_eq!(session.document(), &state_4, "error rollback must retain omitted checkpoints and image_assets");

    let cancel = AtomicBool::new(true);
    let cancel_err = session
        .execute_with_caller("sheet.rename", json!({ "sheet_id": "d1", "title": "Should Cancel" }), Caller::Ui, &cancel)
        .expect_err("pre-cancelled command must fail");
    assert_eq!(cancel_err.code, ErrorCode::Cancelled);
    assert_eq!(session.document(), &state_4, "cancelled rollback must retain omitted checkpoints and image_assets");

    // 5. Full 4-step UNDO walk must reconstruct exact `state_3 -> state_2 -> state_1 -> state_0`.
    for (step, expected) in [&state_3, &state_2, &state_1, &state_0].into_iter().enumerate() {
        assert!(session.undo().unwrap(), "undo step {step} must succeed");
        assert_eq!(session.document(), expected, "undo step {step} document mismatch");
    }

    // 6. Full 4-step REDO walk must reconstruct exact `state_1 -> state_2 -> state_3 -> state_4`.
    for (step, expected) in [&state_1, &state_2, &state_3, &state_4].into_iter().enumerate() {
        assert!(session.redo().unwrap(), "redo step {step} must succeed");
        assert_eq!(session.document(), expected, "redo step {step} document mismatch");
    }

    // 7. Deleting a checkpoint then undoing/redoing restores exact checkpoint list alongside untouched image assets.
    ok_cmd(&mut session, "project.deleteCheckpoint", json!({ "id": "cp-2" }));
    assert_eq!((session.document().checkpoints.len(), session.document().image_assets.len()), (1, 2));
    assert!(session.undo().unwrap());
    assert_eq!(session.document(), &state_4);
    assert!(session.redo().unwrap());
    assert_eq!((session.document().checkpoints.len(), session.document().image_assets.len()), (1, 2));
}

#[test]
fn recalculate_scoped_marks_direct_and_chained_imported_snapshots_stale_without_touching_unrelated_branches() {
    use curvebook_doc::{AnalysisSpec, ImportedSnapshotSpec, NormalizeAnchor, ProjectDocument, ResultSheet, TransformAnalysisSpec};

    let mut doc = ProjectDocument::new("Scoped Imported Staleness").unwrap();
    doc.add_data_sheet(col_sheet("d-imp", "Imp Source", &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])])).unwrap();
    doc.add_data_sheet(col_sheet("d-live", "Live Branch", &[("X", &[10.0, 20.0, 30.0])])).unwrap();
    doc.add_data_sheet(col_sheet("d-other", "Other Imp Source", &[("Z", &[7.0, 8.0, 9.0])])).unwrap();

    let norm_spec = AnalysisSpec::new(
        SheetId::new("t-imp"),
        SheetId::new("d-imp"),
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::ColumnMin,
            hundred_anchor: NormalizeAnchor::ColumnMax,
            output_percent: true,
            per_data_set: true,
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(norm_spec).unwrap()).unwrap();

    let live_spec = AnalysisSpec::new(SheetId::new("r-live"), SheetId::new("d-live"), AnalysisKind::DescriptiveStats(Default::default())).unwrap();
    doc.add_result_sheet(ResultSheet::new(live_spec).unwrap()).unwrap();

    // Pre-compute live `t-imp` and `r-live` before attaching the imported snapshots so the initial
    // project reflects a freshly-imported baseline (`t-imp` already `UpToDate`).
    let mut session = Session::from_document(doc);
    session.recalculate_all().unwrap();
    let mut baseline_doc = session.document().clone();

    let imp_direct_spec = AnalysisSpec::new(
        SheetId::new("r-imp-direct"),
        SheetId::new("d-imp"),
        AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec { original_kind_label: String::from("TTest") }),
    )
    .unwrap();
    baseline_doc.add_result_sheet(ResultSheet::new_imported(imp_direct_spec, "pzfx", "TTest", "Imported snapshot").unwrap()).unwrap();

    let imp_chained_spec = AnalysisSpec::new(
        SheetId::new("r-imp-chained"),
        SheetId::new("t-imp"),
        AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec { original_kind_label: String::from("NestedFit") }),
    )
    .unwrap();
    baseline_doc.add_result_sheet(ResultSheet::new_imported(imp_chained_spec, "pzfx", "NestedFit", "Imported chained snapshot").unwrap()).unwrap();

    let imp_other_spec = AnalysisSpec::new(
        SheetId::new("r-imp-other"),
        SheetId::new("d-other"),
        AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec { original_kind_label: String::from("Other") }),
    )
    .unwrap();
    baseline_doc.add_result_sheet(ResultSheet::new_imported(imp_other_spec, "pzfx", "Other", "Unrelated imported snapshot").unwrap()).unwrap();

    let mut session = Session::from_document(baseline_doc);
    session.recalculate_all().unwrap();
    assert_eq!(rs(&session, "t-imp").status, ResultStatus::UpToDate);
    assert_eq!(rs(&session, "r-live").status, ResultStatus::UpToDate);
    assert_eq!(rs(&session, "r-imp-direct").status, ResultStatus::Imported);
    assert_eq!(rs(&session, "r-imp-chained").status, ResultStatus::Imported);
    assert_eq!(rs(&session, "r-imp-other").status, ResultStatus::Imported);

    // Editing unrelated `d-live` recomputes `r-live` while leaving every imported snapshot untouched.
    ok_cmd(&mut session, "table.setCells", json!({ "sheet_id": "d-live", "edits": [{ "row": 0, "col": 0, "value": 99.0 }] }));
    assert_eq!(rs(&session, "r-live").status, ResultStatus::UpToDate);
    assert_eq!(rs(&session, "r-imp-direct").status, ResultStatus::Imported);
    assert_eq!(rs(&session, "r-imp-chained").status, ResultStatus::Imported);
    assert_eq!(rs(&session, "r-imp-other").status, ResultStatus::Imported);

    // Editing `d-imp` marks both direct (`r-imp-direct`) and downstream-transform-chained (`r-imp-chained`)
    // snapshots stale while leaving unrelated `r-imp-other` intact.
    ok_cmd(&mut session, "table.setCells", json!({ "sheet_id": "d-imp", "edits": [{ "row": 0, "col": 0, "value": 42.0 }] }));
    assert_eq!(rs(&session, "t-imp").status, ResultStatus::UpToDate);
    assert_eq!(rs(&session, "r-imp-direct").status, ResultStatus::ImportedStale);
    assert_eq!(rs(&session, "r-imp-chained").status, ResultStatus::ImportedStale);
    assert_eq!(rs(&session, "r-imp-other").status, ResultStatus::Imported);
}

#[test]
fn legacy_pass_checklist_roundtrips_and_renders_as_info_in_methods_report() {
    use curvebook_doc::{
        AnalysisSpec, ChecklistItem, ChecklistStatus, FactorialAnovaSpec, ProjectDocument, RemlZeroVariancePolicy, RepeatedMeasuresDesign,
        ResidualCovariance, ResultSheet, TwoGroupMethod, TwoGroupSpec,
    };
    use curvebook_engine::methods_report::{ReportFormat, ReportScope, generate_methods_report_with_scope};

    let mut doc = ProjectDocument::new("LegacyPassChecklist").unwrap();
    doc.add_data_sheet(col_sheet("col-1", "Groups", &[("A", &[10.1, 10.4, 9.8, 10.2, 9.9, 10.3]), ("B", &[12.0, 12.4, 11.8, 12.1, 11.9, 12.3])]))
        .unwrap();

    // 1. Reopened legacy ResultSheet with saved `"Pass"` status deserializes to `ChecklistStatus::Info`
    //    via serde alias, and renders cleanly as `[INFO]` (never `[PASS]`) in FullReport outputs.
    let legacy_spec = AnalysisSpec::new(
        "res-legacy",
        "col-1",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
    )
    .unwrap();
    let mut legacy_res = ResultSheet::new(legacy_spec).unwrap();
    legacy_res.status = ResultStatus::UpToDate;
    legacy_res.checklist.push(ChecklistItem {
        assumption: String::from("One-sample Gaussian assumption"),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(String::from("n = 6")),
        explanation: String::from("Saved by an earlier CurveBook release."),
        remediation: None,
    });
    let legacy_json = serde_json::to_string(&legacy_res).unwrap().replace("\"status\":\"Info\"", "\"status\":\"Pass\"");
    let roundtripped: ResultSheet = serde_json::from_str(&legacy_json).unwrap();
    assert_eq!(roundtripped.checklist[0].status, ChecklistStatus::Info, "reopened legacy Pass status must deserialize as Info");
    doc.add_result_sheet(roundtripped).unwrap();

    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        let full = generate_methods_report_with_scope(&doc, &SheetId::new("res-legacy"), fmt, ReportScope::FullReport).unwrap();
        assert!(full.contains("[INFO]"), "{fmt:?} full report must render legacy Pass as [INFO]:\n{full}");
        assert!(!full.contains("[PASS]"), "{fmt:?} full report must not emit [PASS]:\n{full}");
    }

    // 2. Interior REML convergence now emits `ChecklistStatus::Info` without triggering
    //    the zero-boundary `DropZeroRandomTerm` fallback wording.
    let reml_spec = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        mixed_effects_reml: true,
        residual_covariance: ResidualCovariance::CompoundSymmetry,
        reml_zero_variance_policy: RemlZeroVariancePolicy::DropZeroRandomTerm,
        ..Default::default()
    };
    let mut reml_res = ResultSheet::new(AnalysisSpec::new("res-reml-info", "col-1", AnalysisKind::FactorialAnova(reml_spec)).unwrap()).unwrap();
    reml_res.status = ResultStatus::UpToDate;
    reml_res.checklist.push(ChecklistItem {
        assumption: String::from("REML convergence and variance boundaries"),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(String::from("sigma^2_random = 1.250000, sigma^2_error = 0.400000")),
        explanation: String::from("Random-intercept REML variance-component optimization converged to an interior stationary point."),
        remediation: None,
    });
    doc.add_result_sheet(reml_res).unwrap();
    let reml_rep =
        generate_methods_report_with_scope(&doc, &SheetId::new("res-reml-info"), ReportFormat::PlainText, ReportScope::FullReport).unwrap();
    assert!(!reml_rep.contains("were dropped"), "interior REML Info checklist must not falsely report DropZeroRandomTerm:\n{reml_rep}");
}

#[test]
fn uncheckable_assumptions_and_small_sample_note_surface_in_methods_report() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, MultiplicitySpec, ProjectDocument, ResultSheet, SheetId,
        SurvivalAnalysisSpec, SurvivalTable, TableArchetype, TwoGroupMethod, TwoGroupSpec,
    };
    use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};

    let mut doc = ProjectDocument::new("R33.4 Report").unwrap();

    // 1. Small-sample (n = 4) Welch t-test -> emits both Uncheckable assumptions and Small-sample note (n <= 5).
    let mut col4 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    col4.data_sets[0].title = String::from("Ctrl");
    col4.data_sets[1].title = String::from("Drug");
    for (r, (&a, &b)) in [10.0, 12.0, 14.0, 16.0].iter().zip([15.0, 18.0, 20.0, 22.0].iter()).enumerate() {
        col4.data_sets[0].cells[r][0] = Cell::number(a);
        col4.data_sets[1].cells[r][0] = Cell::number(b);
    }
    doc.add_data_sheet(DataSheet::new("d-small", "Small", TableArchetype::Column(col4)).unwrap()).unwrap();
    let spec_small = AnalysisSpec::new(
        SheetId::new("r-small"),
        SheetId::new("d-small"),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(spec_small).unwrap()).unwrap();

    // 2. Survival (Kaplan-Meier, n = 6 per arm) -> emits Uncheckable assumptions with follow-up extent + non-informative censoring, no small-n note.
    let mut st = SurvivalTable::new(2, 12).unwrap();
    st.cohorts[0].title = String::from("Ctrl");
    st.cohorts[1].title = String::from("Drug");
    for (i, t) in [2.0, 4.0, 6.0, 8.0, 10.0, 12.0].iter().enumerate() {
        st.times[i] = Cell::number(*t);
        st.cohorts[0].cells[i][0] = Cell::number(1.0);
        st.times[6 + i] = Cell::number(*t + 3.0);
        st.cohorts[1].cells[6 + i][0] = Cell::number(0.0);
    }
    doc.add_data_sheet(DataSheet::new("d-km", "KM", TableArchetype::Survival(st)).unwrap()).unwrap();
    let spec_km = AnalysisSpec::new(
        SheetId::new("r-km"),
        SheetId::new("d-km"),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: false,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(spec_km).unwrap()).unwrap();

    let mut session = Session::from_document(doc);
    session.recalculate_all().unwrap();

    let report_small = generate_methods_report(session.document(), &SheetId::new("r-small"), ReportFormat::PlainText).unwrap();
    assert!(report_small.contains("[INFO] Uncheckable assumptions"), "missing uncheckable assumptions in report:\n{report_small}");
    assert!(report_small.contains("independence of experimental units"), "missing independence clause:\n{report_small}");
    assert!(report_small.contains("[INFO] Small-sample note (n <= 5)"), "missing small-sample note in report:\n{report_small}");
    assert!(report_small.contains("overstate true effects"), "missing overstatement clause:\n{report_small}");

    let report_km = generate_methods_report(session.document(), &SheetId::new("r-km"), ReportFormat::PlainText).unwrap();
    assert!(report_km.contains("[INFO] Uncheckable assumptions"), "missing KM uncheckable assumptions:\n{report_km}");
    assert!(report_km.contains("median follow-up"), "missing follow-up extent in KM report:\n{report_km}");
    assert!(report_km.contains("non-informative censoring"), "missing non-informative censoring in KM report:\n{report_km}");
    assert!(!report_km.contains("Small-sample note (n <= 5)"), "n=6 KM cohorts must not emit small-sample note:\n{report_km}");
}

#[test]
fn equivalence_reason_flows_into_result_and_methods_report_and_new_rmst_requires_horizon() {
    use curvebook_doc::{
        Cell, ColumnDesignHint, ColumnTable, DataSheet, EquivalenceBoundsUnit, EquivalenceSpec, ProjectDocument, ResultCell, SheetId,
        SurvivalAnalysisSpec, SurvivalTable, TableArchetype, TwoGroupMethod, TwoGroupSpec,
    };
    use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};

    let mut doc = ProjectDocument::new("Equivalence and RMST").unwrap();

    // 1. Two-group TOST with user-specified reason flows into result sheet and methods report.
    let mut col_table = ColumnTable::new(ColumnDesignHint::default(), 2, 6).unwrap();
    col_table.data_sets[0].title = String::from("Control");
    col_table.data_sets[1].title = String::from("Treated");
    for (r, (&a, &b)) in [10.1, 10.2, 9.9, 10.0, 10.3, 9.8].iter().zip(&[10.0, 10.1, 10.2, 9.9, 10.0, 10.1]).enumerate() {
        col_table.data_sets[0].cells[r][0] = Cell::number(a);
        col_table.data_sets[1].cells[r][0] = Cell::number(b);
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("ds-eq"), "Groups", TableArchetype::Column(col_table)).unwrap()).unwrap();

    // 2. Survival sheet for RMST horizon requirement check.
    let mut surv_table = SurvivalTable::new(2, 4).unwrap();
    surv_table.cohorts[0].title = String::from("Arm A");
    surv_table.cohorts[1].title = String::from("Arm B");
    for (r, &(t, sa, sb)) in [(2.0, 1.0, 1.0), (5.0, 1.0, 0.0), (8.0, 0.0, 1.0), (12.0, 1.0, 1.0)].iter().enumerate() {
        surv_table.times[r] = Cell::number(t);
        surv_table.cohorts[0].cells[r][0] = Cell::number(sa);
        surv_table.cohorts[1].cells[r][0] = Cell::number(sb);
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("ds-surv"), "Survival", TableArchetype::Survival(surv_table)).unwrap()).unwrap();

    let mut session = Session::from_document(doc);
    let reason = "Smallest clinically meaningful change (1.5 units)";
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "source_sheet_id": "ds-eq",
            "sheet_id": "res-tost-reason",
            "kind": AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::UnpairedT,
                equivalence: Some(EquivalenceSpec {
                    lower: -1.5,
                    upper: 1.5,
                    unit: EquivalenceBoundsUnit::Raw,
                    reason: Some(String::from(reason)),
                }),
                ..Default::default()
            }),
        }),
    );

    let tost_rs = session.document().result_sheet(&SheetId::new("res-tost-reason")).unwrap();
    let tost_tab = tost_rs.tabs.iter().find(|t| t.id == "tost-equivalence").expect("tost tab");
    let rationale_idx = tost_tab.row_labels.iter().position(|l| l == "Bounds rationale").expect("Bounds rationale row");
    assert_eq!(tost_tab.rows[rationale_idx][0], ResultCell::Text(String::from(reason)));

    let report = generate_methods_report(session.document(), &SheetId::new("res-tost-reason"), ReportFormat::PlainText).unwrap();
    assert!(report.contains("raw equivalence bounds [-1.5, 1.5]"), "expected bounds and unit in report: {report}");
    assert!(report.contains(reason), "expected user-specified rationale in report: {report}");

    // Oversized equivalence.reason is rejected at command boundary (CB-1274).
    let oversized_err = session
        .execute(
            "analysis.run",
            json!({
                "source_sheet_id": "ds-eq",
                "sheet_id": "res-tost-oversized-reason",
                "kind": AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                    method: TwoGroupMethod::UnpairedT,
                    equivalence: Some(EquivalenceSpec {
                        lower: -1.5,
                        upper: 1.5,
                        unit: EquivalenceBoundsUnit::Raw,
                        reason: Some("x".repeat(curvebook_doc::MAX_TITLE_BYTES + 1)),
                    }),
                    ..Default::default()
                }),
            }),
        )
        .expect_err("oversized equivalence.reason must fail");
    assert_eq!(oversized_err.code, curvebook_engine::ErrorCode::ResourceLimit);

    // 3. New Kaplan-Meier analysis with compute_rmst = true and rmst_horizon = None is rejected.
    let err = session
        .execute(
            "analysis.run",
            json!({
                "source_sheet_id": "ds-surv",
                "sheet_id": "res-km-rmst-missing",
                "kind": AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                    log_rank_mantel_cox: true,
                    gehan_breslow_wilcoxon: false,
                    trend_test: false,
                    asymmetrical_greenwood_ci: true,
                    multiplicity: Default::default(),
                    mv_time_column: None,
                    mv_status_column: None,
                    mv_group_column: None,
                    event_code: None,
                    censored_code: None,
                    treat_other_as: Default::default(),
                    status_codes: None,
                    ratio_median_ci: false,
                    mv_status_columns: Vec::new(),
                    mv_group_columns: Vec::new(),
                    compute_rmst: true,
                    rmst_horizon: None,
                    reference_group: None,
                    display_metric: None,
                }),
            }),
        )
        .unwrap_err();
    assert_eq!(err.code, curvebook_doc::ErrorCode::BadInput);
    assert!(err.message().contains("rmst_horizon"), "unexpected error: {}", err.message());

    // 4. New Kaplan-Meier analysis with explicit positive rmst_horizon succeeds.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "source_sheet_id": "ds-surv",
            "sheet_id": "res-km-rmst-explicit",
            "kind": AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: Default::default(),
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
                status_codes: None,
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: true,
                rmst_horizon: Some(10.0),
                reference_group: None,
                display_metric: None,
            }),
        }),
    );
    let km_rs = session.document().result_sheet(&SheetId::new("res-km-rmst-explicit")).unwrap();
    assert!(km_rs.tabs.iter().any(|t| t.id == "km-rmst"), "expected RMST tab when explicit horizon is supplied");
}

#[test]
fn se_driven_rounding_in_methods_report_preserves_full_precision_in_storage_and_exports() {
    use curvebook_doc::{AnalysisSpec, CiBound, ImportedSnapshotSpec, ProjectDocument, ResultCell, ResultSheet, ResultTab, ResultTabKind};
    use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};

    let mut doc = ProjectDocument::new("SE Rounding Audit").unwrap();
    let raw_est = 1.234_567_89_f64;
    let raw_se = 0.034_123_45_f64;
    let raw_lo = 1.167_234_56_f64;
    let raw_hi = 1.301_901_22_f64;

    let spec = AnalysisSpec::new(
        SheetId::new("res-se-round"),
        SheetId::new("ds-1"),
        AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec { original_kind_label: String::from("LinearFit") }),
    )
    .unwrap();
    let mut rs = ResultSheet::new_imported(spec, "pzfx", "LinearFit", "SE rounding test").unwrap();
    rs.status = ResultStatus::UpToDate;
    rs.tabs.push(ResultTab {
        id: String::from("params"),
        title: String::from("Best-Fit Values"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Best-fit value"), String::from("Std. Error"), String::from("95% CI")],
        row_labels: vec![String::from("Slope")],
        rows: vec![vec![
            ResultCell::Number { value: raw_est, prefix: None, units: None },
            ResultCell::Number { value: raw_se, prefix: None, units: None },
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(raw_lo), upper: CiBound::Finite(raw_hi) },
        ]],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(rs).unwrap();

    // 1. Methods report applies SE-driven display rounding (SE = 0.034 -> 3 decimal places).
    let md = generate_methods_report(&doc, &SheetId::new("res-se-round"), ReportFormat::Markdown).unwrap();
    assert!(md.contains("1.235"), "expected estimate rounded to 3 dp matching SE: {md}");
    assert!(md.contains("0.034"), "expected SE rounded to 2 sig figs (3 dp): {md}");
    assert!(md.contains("[1.167, 1.302]"), "expected CI rounded to match estimate's 3 dp: {md}");

    // 2. Stored ResultCell retains exact full f64 precision.
    let stored = &doc.result_sheets[0].tabs[0].rows[0];
    assert_eq!(stored[0].as_f64(), Some(raw_est));
    assert_eq!(stored[1].as_f64(), Some(raw_se));

    // 3. JSON and CSV exports retain full f64 precision without SE display truncation.
    let session = Session::from_document(doc);
    let json_export = curvebook_format::export_result_sheet_json(&session.document().result_sheets[0], false).unwrap();
    assert!(json_export.contains("1.23456789"), "JSON export must preserve full f64 precision: {json_export}");
    assert!(json_export.contains("0.03412345"), "JSON export must preserve full SE precision: {json_export}");

    let (csv_export, _) = curvebook_format::try_export_result_tab_csv_with_warnings(
        &session.document().result_sheets[0],
        &session.document().result_sheets[0].tabs[0],
        &curvebook_format::CsvOptions::default(),
    )
    .unwrap();
    assert!(csv_export.contains("1.23456789"), "CSV export must preserve full f64 precision: {csv_export}");
    assert!(csv_export.contains("0.03412345"), "CSV export must preserve full SE precision: {csv_export}");
}

#[test]
fn optional_study_fields_commands_and_methods_report_honesty() {
    use curvebook_doc::StudyIntent;

    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d-pair", "title": "Paired Assay", "kind": "column", "cols": 2, "rows": 6 }));
    let mut edits = Vec::new();
    for (r, (ctrl, drug)) in [(10.0, 12.5), (11.0, 14.0), (9.5, 11.8), (12.0, 15.2), (10.5, 13.1), (11.2, 13.9)].into_iter().enumerate() {
        edits.push(json!({ "row": r, "col": 0, "value": ctrl }));
        edits.push(json!({ "row": r, "col": 1, "value": drug }));
    }
    ok_cmd(&mut session, "table.setCells", json!({ "sheet_id": "d-pair", "edits": edits }));

    // 1. Blank study fields: methods reports still state what counted toward n and mark labels unspecified.
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "r-pair", "source_sheet_id": "d-pair", "kind": "paired_t" }));
    let spec_blank = &session.document().result_sheet(&SheetId::new("r-pair")).unwrap().analysis;
    assert_eq!(spec_blank.experimental_unit, None);
    assert_eq!(spec_blank.target_estimand, None);
    assert_eq!(spec_blank.study_intent, None);

    use curvebook_engine::methods_report::{ReportFormat, ReportScope, generate_methods_report_with_scope};

    let full_blank_txt =
        generate_methods_report_with_scope(session.document(), &SheetId::new("r-pair"), ReportFormat::PlainText, ReportScope::FullReport).unwrap();
    assert!(full_blank_txt.contains("Experimental unit: Unspecified"), "full report must mark blank unit unspecified:\n{full_blank_txt}");
    assert!(full_blank_txt.contains("Target estimand: Unspecified"), "full report must mark blank estimand unspecified:\n{full_blank_txt}");
    assert!(full_blank_txt.contains("6 complete pair(s)"), "full report must state what counted toward n:\n{full_blank_txt}");

    let ms_blank_txt =
        generate_methods_report_with_scope(session.document(), &SheetId::new("r-pair"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(
        ms_blank_txt.contains("Experimental unit: unspecified; target estimand: unspecified."),
        "manuscript report must mark blank unit and estimand unspecified:\n{ms_blank_txt}"
    );
    assert!(ms_blank_txt.contains("6 complete pair(s)"), "manuscript report must state what counted toward n:\n{ms_blank_txt}");

    // 2. Populating unit, estimand, and Pre-specified intent via analysis.updateParams.
    ok_cmd(
        &mut session,
        "analysis.updateParams",
        json!({
            "sheet_id": "r-pair",
            "experimental_unit": "dish",
            "target_estimand": "mean difference vs. vehicle",
            "study_intent": "pre_specified"
        }),
    );
    let spec_pre = &session.document().result_sheet(&SheetId::new("r-pair")).unwrap().analysis;
    assert_eq!(spec_pre.experimental_unit.as_deref(), Some("dish"));
    assert_eq!(spec_pre.target_estimand.as_deref(), Some("mean difference vs. vehicle"));
    assert_eq!(spec_pre.study_intent, Some(StudyIntent::PreSpecified));

    let full_pre_txt =
        generate_methods_report_with_scope(session.document(), &SheetId::new("r-pair"), ReportFormat::PlainText, ReportScope::FullReport).unwrap();
    assert!(full_pre_txt.contains("Experimental unit: dish"));
    assert!(full_pre_txt.contains("Target estimand: mean difference vs. vehicle"));
    assert!(full_pre_txt.contains("scientist's declaration") && full_pre_txt.contains("post-selection or exploratory labels remain unchanged"));

    // 3. Exploratory intent and null clearing.
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "r-pair", "study_intent": "exploratory" }));
    let ms_exp_txt =
        generate_methods_report_with_scope(session.document(), &SheetId::new("r-pair"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(ms_exp_txt.contains("Experimental unit: dish; target estimand: mean difference vs. vehicle."));
    assert!(ms_exp_txt.contains("Exploratory (scientist's declaration; numeric P values are exploratory"));

    ok_cmd(
        &mut session,
        "analysis.updateParams",
        json!({ "sheet_id": "r-pair", "experimental_unit": null, "target_estimand": null, "study_intent": null }),
    );
    let spec_cleared = &session.document().result_sheet(&SheetId::new("r-pair")).unwrap().analysis;
    assert_eq!(spec_cleared.experimental_unit, None);
    assert_eq!(spec_cleared.target_estimand, None);
    assert_eq!(spec_cleared.study_intent, None);
}

#[test]
fn roc_prespecified_cutpoint_command_and_methods_report() {
    use curvebook_engine::methods_report::{ReportFormat, ReportScope, generate_methods_report_with_scope};

    let ds = col_sheet("col-roc", "Biomarker", &[("Controls", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), ("Cases", &[4.0, 5.5, 7.0, 8.0, 9.0, 10.0])]);
    let mut session = session_with("ROC Pre-specified Cutpoint", vec![ds]);

    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "res-roc", "source_sheet_id": "col-roc", "kind": "roc", "prespecified_cutpoint": 5.5 }));
    let res = rs(&session, "res-roc");
    assert_eq!(res.status, ResultStatus::UpToDate);
    assert!(res.tabs.iter().any(|t| t.id == "roc-prespecified-cutpoint"));

    for scope in [ReportScope::Methods, ReportScope::FullReport] {
        let rep = generate_methods_report_with_scope(session.document(), &SheetId::new("res-roc"), ReportFormat::PlainText, scope).unwrap();
        assert!(
            rep.contains("exploratory (post-selection) Youden's J cutpoint")
                && rep.contains("pre-specified cutpoint >= 5.5")
                && rep.contains("Wilson (1927) score confidence intervals")
                && rep.contains("Ewald 2006"),
            "unexpected ROC methods report ({scope:?}):\n{rep}"
        );
    }

    let _ = err_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-roc", "params": { "prespecified_cutpoint": "not-a-number" } }));
}

#[test]
fn run_blocked_and_singular_reml_surface_in_methods_report() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, GroupedTable, NestedAnalysisSpec, NestedTable, OneWayAnovaSpec, OneWayMethod, ProjectDocument,
        ResultSheet, SheetId, SubcolumnMode, TableArchetype,
    };
    use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};

    let mut doc = ProjectDocument::new("R33.18 Report").unwrap();

    // 1. Run-blocked grouped comparison (3 days x 2 conditions x 2 technical replicates).
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3).unwrap();
    gt.row_titles = vec![String::from("Day 1"), String::from("Day 2"), String::from("Day 3")];
    gt.data_sets[0].title = String::from("Control");
    gt.data_sets[1].title = String::from("Drug");
    for (r, &(c, d)) in [(10.0, 14.0), (12.0, 15.5), (11.0, 15.0)].iter().enumerate() {
        gt.data_sets[0].cells[r][0] = Cell::number(c - 0.2);
        gt.data_sets[0].cells[r][1] = Cell::number(c + 0.2);
        gt.data_sets[1].cells[r][0] = Cell::number(d - 0.2);
        gt.data_sets[1].cells[r][1] = Cell::number(d + 0.2);
    }
    doc.add_data_sheet(DataSheet::new("d-rb", "RunBlocked", TableArchetype::Grouped(gt)).unwrap()).unwrap();
    let spec_rb = AnalysisSpec::new(
        SheetId::new("r-rb"),
        SheetId::new("d-rb"),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false }, ..Default::default() }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(spec_rb).unwrap()).unwrap();

    // 2. Singular nested REML (zero between-subcluster variance).
    let mut nt = NestedTable::new(2, 3, 4).unwrap();
    nt.groups[0].title = String::from("Ctrl");
    nt.groups[1].title = String::from("Drug");
    for s in 0..3 {
        for (r, &v) in [9.0, 10.0, 11.0, 10.0].iter().enumerate() {
            nt.groups[0].cells[r][s] = Cell::number(v);
            nt.groups[1].cells[r][s] = Cell::number(v + 5.0);
        }
    }
    doc.add_data_sheet(DataSheet::new("d-nt", "Nested", TableArchetype::Nested(nt)).unwrap()).unwrap();
    let spec_nt =
        AnalysisSpec::new(SheetId::new("r-nt"), SheetId::new("d-nt"), AnalysisKind::NestedComparison(NestedAnalysisSpec::default())).unwrap();
    doc.add_result_sheet(ResultSheet::new(spec_nt).unwrap()).unwrap();

    let mut session = Session::from_document(doc);
    session.recalculate_all().unwrap();

    let rep_rb = generate_methods_report(session.document(), &SheetId::new("r-rb"), ReportFormat::PlainText).unwrap();
    assert!(rep_rb.contains("Run-blocked unit of assignment"), "missing run-blocked checklist in report:\n{rep_rb}");
    assert!(rep_rb.contains("Day 1, Day 2, Day 3"), "missing contributing runs in report:\n{rep_rb}");
    assert!(rep_rb.contains("compared each condition only with the reference condition"), "{rep_rb}");
    assert!(!rep_rb.contains("across all pairs"), "run-blocked contrasts are not all-pairs:\n{rep_rb}");

    let rep_nt = generate_methods_report(session.document(), &SheetId::new("r-nt"), ReportFormat::PlainText).unwrap();
    assert!(rep_nt.contains("[WARN] REML convergence and variance boundaries"), "missing singular REML warn in report:\n{rep_nt}");
    assert!(rep_nt.contains("Singular mixed-model fit"), "missing singular fit wording in report:\n{rep_nt}");
}

#[test]
fn sp8_3_methods_report_surfaces_stated_null_and_uncheckable_assumptions() {
    use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};
    let mut session = Session::from_document(curvebook_doc::ProjectDocument::new("SP8.3 Report").unwrap());
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "col1", "title": "Groups", "kind": "column", "cols": 2, "rows": 5 }));
    for (r, (a, b)) in [(10.0, 14.0), (10.5, 15.2), (9.8, 13.9), (10.2, 14.8), (10.1, 15.0)].iter().enumerate() {
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "col1", "col": 0, "row": r, "value": a }));
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "col1", "col": 1, "row": r, "value": b }));
    }
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "res-w", "source_sheet_id": "col1", "kind": "welch_t" }));
    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        let report = generate_methods_report(session.document(), &SheetId::new("res-w"), fmt).unwrap();
        assert!(report.contains("Null hypothesis and supporting assumptions"), "{fmt:?} missing SP8.3 heading:\n{report}");
        assert!(report.contains("H0:"), "{fmt:?} missing H0:\n{report}");
        assert!(report.contains("Uncheckable design assumptions"), "{fmt:?} missing uncheckable assumptions:\n{report}");
    }
}

#[test]
fn deleting_tracked_analysis_removes_simulation_scalar_and_hit_rule_instead_of_rebinding() {
    // CB-1556: deleting analysis B while downstream analysis A survives must remove B's tracked
    // scalar and its hit rule (remapping surviving hit rule indices) with a warning, never
    // redirecting B's scalar onto A.
    use curvebook_doc::{AnalysisKind, AnalysisSpec, MonteCarloHitOp, MonteCarloHitRule, MonteCarloSpec, MonteCarloTrackedScalar, ResultSheet};

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "cols": 1, "rows": 4 }));
    for (r, v) in [1.0, 2.0, 3.0, 4.0].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 0, "value": v }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-a", "source_sheet_id": "d1", "kind": "descriptive" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-b", "source_sheet_id": "d1", "kind": "descriptive" }));

    {
        let mut doc = s.document().clone();
        let mc_spec = MonteCarloSpec {
            downstream_result_sheet_id: Some(SheetId::new("res-a")),
            tracked_scalars: vec![
                MonteCarloTrackedScalar {
                    label: String::from("B mean"),
                    parameter_key: String::from("Mean"),
                    data_set_index: Some(0),
                    result_sheet_id: Some(SheetId::new("res-b")),
                },
                MonteCarloTrackedScalar {
                    label: String::from("A mean"),
                    parameter_key: String::from("Mean"),
                    data_set_index: Some(0),
                    result_sheet_id: Some(SheetId::new("res-a")),
                },
            ],
            hit_rules: vec![
                MonteCarloHitRule { scalar_index: 0, op: MonteCarloHitOp::GreaterThan, threshold: 1.0, upper_threshold: None },
                MonteCarloHitRule { scalar_index: 1, op: MonteCarloHitOp::GreaterThan, threshold: 2.0, upper_threshold: None },
            ],
            iterations: 10,
            ..Default::default()
        };
        let rs = ResultSheet::new(AnalysisSpec::new("res-mc", "d1", AnalysisKind::MonteCarloSimulation(mc_spec)).unwrap()).unwrap();
        doc.add_result_sheet(rs).unwrap();
        s = Session::from_document(doc);
    }

    let del = ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "res-b" }));
    assert!(
        del.warnings.iter().any(|w| w.contains("B mean") && w.contains("res-mc")),
        "deleting tracked analysis must warn about removed tracked scalar; got {:?}",
        del.warnings
    );
    let AnalysisKind::MonteCarloSimulation(mc) = &s.document().result_sheet(&SheetId::new("res-mc")).unwrap().analysis.kind else {
        panic!("expected MonteCarloSimulation");
    };
    assert_eq!(mc.downstream_result_sheet_id, Some(SheetId::new("res-a")));
    assert_eq!(mc.tracked_scalars.len(), 1, "tracked scalar from deleted sheet B must be removed, not rebound to A");
    assert_eq!(mc.tracked_scalars[0].label, "A mean");
    assert_eq!(mc.hit_rules.len(), 1, "hit rule targeting deleted scalar B must be removed");
    assert!((mc.hit_rules[0].threshold - 2.0).abs() < 1e-12);
    assert_eq!(mc.hit_rules[0].scalar_index, 0, "surviving hit rule index must shift from 1 to 0");
}

#[test]
fn undoing_cell_edit_restores_point_formatting_pruned_on_downstream_filtered_graph() {
    // CB-1645: editing a cell that shrinks a downstream filtered transform prunes point_overrides
    // on a graph of that transform; undo must restore the pruned point formatting too.
    use curvebook_doc::PointStyleOverride;

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mv1", "kind": "multiple_variables", "cols": 2, "rows": 5 }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "mv1", "titles": ["A", "B"] }));
    for r in 0..5 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "mv1", "row": r, "col": 0, "value": (r + 1) as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "mv1", "row": r, "col": 1, "value": ((r + 1) * 10) as f64 }));
    }
    ok_cmd(
        &mut s,
        "transform.run",
        json!({ "sheet_id": "tx-filt", "source_sheet_id": "mv1", "kind": "select_and_transform", "filter_formula": "[A] > 0" }),
    );
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gr-filt", "data_sheet_id": "tx-filt" }));
    {
        let mut doc = s.document().clone();
        doc.graph_sheet_mut(&SheetId::new("gr-filt")).unwrap().spec.point_overrides.push(PointStyleOverride {
            series_index: 0,
            point_index: 4,
            subcol: None,
            fill_color: Some(curvebook_palette::Rgba8::rgb(255, 0, 0)),
            ..Default::default()
        });
        s = Session::from_document(doc);
    }
    assert_eq!(s.document().graph_sheet(&SheetId::new("gr-filt")).unwrap().spec.point_overrides.len(), 1);

    // Setting row 0 col 0 to -1 shrinks filtered output to 4 rows and prunes point_index 4.
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "mv1", "row": 0, "col": 0, "value": -1.0 }));
    assert!(
        s.document().graph_sheet(&SheetId::new("gr-filt")).unwrap().spec.point_overrides.is_empty(),
        "shrinking filtered rows to 4 should prune point override at index 4"
    );

    // Undo must restore both row 0's value and the fifth point's formatting override.
    assert!(s.undo().unwrap());
    let overrides = &s.document().graph_sheet(&SheetId::new("gr-filt")).unwrap().spec.point_overrides;
    assert_eq!(overrides.len(), 1, "undo must restore point formatting pruned on downstream filtered graph");
    assert_eq!(overrides[0].point_index, 4);
}

#[test]
fn mv_variable_rename_succeeds_when_formula_uses_different_letter_case() {
    // CB-1655: column `Dose` with formula `dose * 2` can be renamed to `Conc` and rewrites cleanly.
    use curvebook_doc::{CellCoord, TableArchetype, VariableSource};

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mv-case", "kind": "multiple_variables", "cols": 2, "rows": 3 }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "mv-case", "titles": ["Dose", "Double"] }));
    for (r, v) in [1.0, 2.0, 5.0].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "mv-case", "row": r, "col": 0, "value": v }));
    }
    ok_cmd(&mut s, "table.setCalculatedVariable", json!({ "sheet_id": "mv-case", "col": 1, "formula": "dose * 2" }));
    assert_eq!(s.document().data_sheet(&SheetId::new("mv-case")).unwrap().cell(CellCoord::new(2, 1, 0)).unwrap().active_number(), Some(10.0));

    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "mv-case", "col": 0, "title": "Conc" }));
    let ds = s.document().data_sheet(&SheetId::new("mv-case")).unwrap();
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else { panic!("expected MV") };
    assert_eq!(mv.variables[0].title, "Conc");
    match &mv.variables[1].source {
        VariableSource::Calculated { formula } => assert!(formula.contains("Conc"), "expected formula to reference Conc, got `{formula}`"),
        other => panic!("expected calculated variable, got {other:?}"),
    }
    assert_eq!(ds.cell(CellCoord::new(2, 1, 0)).unwrap().active_number(), Some(10.0));
}

//! Integration tests for `G12` (read-only dispatch + bounded undo stack) and
//! `R10.10` (`stats.pvalueStack` undo/redo and methods-report integration).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::Instant;

use curvebook_doc::{AnalysisKind, DataSheet, MultipleVariablesTable, PValueStackMethod, PValueStackSpec, ResultStatus, SheetId, TableArchetype};
use curvebook_engine::{MAX_UNDO_CELL_BUDGET, MAX_UNDO_ENTRIES, Session};
use curvebook_testkit::{TempDirGuard, two_dataset_4pl_xy_sheet};
use serde_json::{Value, json};

use super::common::{assert_clean_room_prose, cell_num, col_sheet, ds, err_cmd, ok_cmd, rs, run_cmds, session_with};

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

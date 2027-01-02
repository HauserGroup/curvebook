//! Dependent failure reporting across mutating commands (`CB-1850`) and stale *P*-value bracket
//! warning coverage across every non-`UpToDate` result status (`CB-1739`).

use super::{assert_matches_fresh_recalc, failed_ids_in_outcome, link_info_to_sheet, session_with_info};
use crate::prelude::*;
use curvebook_chart::compile_graph;

#[test]
fn fresh_recalc_dependent_failures_reported_by_every_mutating_command() {
    // CB-1850 class invariant: when ANY mutating command causes a live dependent ResultSheet to
    // fail, the command reply MUST surface the failed dependent in `failed_result_sheets` (and
    // match a fresh recalculation).

    // 1. table.setTitles (column rename breaking a ColumnTitleValue hook).
    {
        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-xy", "kind": "Xy", "rows": 5, "cols": 1 }));
        ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-xy", "titles": ["10"] }));
        for r in 0..5 {
            let x = (r + 1) as f64;
            ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "ds-xy", "row": r, "value": x }));
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-xy", "row": r, "col": 0, "value": 10.0 * x }));
        }
        ok_cmd(
            &mut s,
            "transform.run",
            json!({
                "sheet_id": "res-norm",
                "source_sheet_id": "ds-xy",
                "kind": "normalize",
                "zero_anchor": { "FixedValue": 0.0 },
                "hundred_anchor": { "Hooked": { "ColumnTitleValue": { "data_sheet_id": "ds-xy", "data_set_index": 0 } } },
                "output_percent": true
            }),
        );
        assert_eq!(rs(&s, "res-norm").status, ResultStatus::UpToDate);
        let out = ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-xy", "titles": ["not-a-number"] }));
        assert!(matches!(rs(&s, "res-norm").status, ResultStatus::Failed { .. }));
        assert!(
            failed_ids_in_outcome(&out).iter().any(|id| id == "res-norm"),
            "table.setTitles omitted failed dependent `res-norm` from reply: payload={}",
            out.payload
        );
        assert_matches_fresh_recalc(&s, "table.setTitles failure");
    }

    // 2. info.setConstant (setting ScaleMax to 0.0 causes Normalize zero==hundred failure) & info.removeConstant.
    {
        let mut s = session_with_info("info-1", "Meta");
        ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "ScaleMax", "value": 100.0 }));
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "Column", "rows": 3, "cols": 1 }));
        link_info_to_sheet(&mut s, "info-1", "ds-1");
        for r in 0..3 {
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 0, "value": (r + 1) as f64 * 10.0 }));
        }
        ok_cmd(
            &mut s,
            "transform.run",
            json!({
                "sheet_id": "res-norm",
                "source_sheet_id": "ds-1",
                "kind": "normalize",
                "zero_anchor": { "FixedValue": 0.0 },
                "hundred_anchor": { "Hooked": { "InfoConstant": { "info_sheet_id": "info-1", "constant_name": "ScaleMax" } } },
                "output_percent": true
            }),
        );
        assert_eq!(rs(&s, "res-norm").status, ResultStatus::UpToDate);

        let out_set = ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "ScaleMax", "value": 0.0 }));
        assert!(matches!(rs(&s, "res-norm").status, ResultStatus::Failed { .. }));
        assert!(
            failed_ids_in_outcome(&out_set).iter().any(|id| id == "res-norm"),
            "info.setConstant omitted failed dependent `res-norm` from reply: payload={}",
            out_set.payload
        );
        assert_matches_fresh_recalc(&s, "info.setConstant failure");

        // Restore valid value, then remove constant.
        ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "ScaleMax", "value": 100.0 }));
        assert_eq!(rs(&s, "res-norm").status, ResultStatus::UpToDate);
        let out_rem = ok_cmd(&mut s, "info.removeConstant", json!({ "sheet_id": "info-1", "name": "ScaleMax" }));
        assert!(matches!(rs(&s, "res-norm").status, ResultStatus::Failed { .. }));
        assert!(
            failed_ids_in_outcome(&out_rem).iter().any(|id| id == "res-norm"),
            "info.removeConstant omitted failed dependent `res-norm` from reply: payload={}",
            out_rem.payload
        );
        assert_matches_fresh_recalc(&s, "info.removeConstant failure");
    }

    // 3. table.clearCells, table.excludeCells, table.deleteRows, table.deleteColumns, table.importCsv.
    let cases: Vec<(&str, &str, Value)> = vec![
        ("clearCells", "table.clearCells", json!({ "sheet_id": "ds-1", "row_start": 0, "row_end": 2, "col_start": 0, "col_end": 0 })),
        (
            "excludeCells",
            "table.excludeCells",
            json!({ "sheet_id": "ds-1", "cells": [{ "row": 0, "col": 0 }, { "row": 1, "col": 0 }, { "row": 2, "col": 0 }], "excluded": true }),
        ),
        ("deleteRows", "table.deleteRows", json!({ "sheet_id": "ds-1", "rows": [0, 1] })),
        ("deleteColumns", "table.deleteColumns", json!({ "sheet_id": "ds-1", "col": 1 })),
        ("importCsv", "table.importCsv", json!({ "sheet_id": "ds-1", "csv": "A,B\n,20\n,22\n,24\n", "has_header": true, "mode": "overwrite" })),
    ];
    for (label, cmd, params) in cases {
        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "Column", "rows": 3, "cols": 2 }));
        for r in 0..3 {
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 0, "value": 10.0 + r as f64 }));
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 1, "value": 20.0 + r as f64 }));
        }
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-t", "source_sheet_id": "ds-1", "kind": "unpaired_t" }));
        assert_eq!(rs(&s, "res-t").status, ResultStatus::UpToDate);
        let out = ok_cmd(&mut s, cmd, params);
        assert!(matches!(rs(&s, "res-t").status, ResultStatus::Failed { .. }), "[{label}] expected res-t to fail");
        assert!(
            failed_ids_in_outcome(&out).iter().any(|id| id == "res-t"),
            "[{label}] `{cmd}` omitted failed dependent `res-t` from reply: payload={}",
            out.payload
        );
        assert_matches_fresh_recalc(&s, label);
    }

    // 4. F10: `analysis.updateParams` on r1 (stays UpToDate) that causes downstream r2 to fail
    // must report r2 in `failed_result_sheets`.
    {
        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "Column", "rows": 4, "cols": 2 }));
        for r in 0..4 {
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 0, "value": 10.0 + r as f64 }));
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 1, "value": 20.0 + r as f64 }));
        }
        ok_cmd(&mut s, "transform.run", json!({ "sheet_id": "r-prune", "source_sheet_id": "ds-1", "kind": "prune_rows", "every_k_rows": 1 }));
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r-down", "source_sheet_id": "r-prune", "kind": "unpaired_t" }));
        assert_eq!(rs(&s, "r-down").status, ResultStatus::UpToDate);
        let out = ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r-prune", "every_k_rows": 10 }));
        assert_eq!(rs(&s, "r-prune").status, ResultStatus::UpToDate);
        assert!(matches!(rs(&s, "r-down").status, ResultStatus::Failed { .. }));
        assert!(
            failed_ids_in_outcome(&out).iter().any(|id| id == "r-down"),
            "F10: analysis.updateParams omitted downstream failed `r-down` from reply: payload={}",
            out.payload
        );
        assert_matches_fresh_recalc(&s, "F10 analysis.updateParams downstream failure");
    }

    // 5. F13: `reconcile_terminal_result_links_after_recalc` second recalc pass must merge
    // `extra_report.failed_result_sheets` into the command reply.
    {
        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "Column", "rows": 3, "cols": 2 }));
        ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-1", "titles": ["A", "B"] }));
        for (r, (a, b)) in [(10.0, 5.0), (20.0, 6.0), (30.0, 7.0)].into_iter().enumerate() {
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 0, "value": a }));
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 1, "value": b }));
        }
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "ds-1", "kind": "descriptive" }));
        // Locate column "B" and rows with values (Min..Max) in r1's first tab.
        let tab = rs(&s, "r1").tabs.first().unwrap();
        let b_col = tab.column_headers.iter().position(|h| h.trim() == "B").unwrap();
        let min_row = tab.row_labels.iter().position(|lbl| lbl.contains("Min")).unwrap();
        let max_row = tab.row_labels.iter().position(|lbl| lbl.contains("Max")).unwrap();
        let (r_start, r_end) = (min_row.min(max_row), min_row.max(max_row));

        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-2", "kind": "Column", "rows": r_end - r_start + 1, "cols": 1 }));
        ok_cmd(
            &mut s,
            "table.pasteLink",
            json!({
                "target_sheet_id": "ds-2",
                "source_sheet_id": "r1",
                "source_kind": "result",
                "source_range": {
                    "start": { "row": r_start, "col": b_col },
                    "end": { "row": r_end, "col": b_col }
                }
            }),
        );
        // Normalize succeeds initially on B ([5,6,7]), then fails once B becomes constant ([5,5,5]).
        // On `table.insertColumns` at col 0, pass 1 reads column A ([10,20,30]) so r2 succeeds;
        // `reconcile_terminal_result_links_after_recalc` then moves ds-2 to column B and pass 2 fails r2!
        ok_cmd(
            &mut s,
            "transform.run",
            json!({
                "sheet_id": "r2",
                "source_sheet_id": "ds-2",
                "kind": "normalize",
                "output_percent": true
            }),
        );
        assert_eq!(rs(&s, "r2").status, ResultStatus::UpToDate);
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": 1, "col": 1, "value": 5.0 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": 2, "col": 1, "value": 5.0 }));
        assert!(matches!(rs(&s, "r2").status, ResultStatus::Failed { .. }));
        let out = ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "ds-1", "at_col": 0, "title": "Inserted" }));
        assert!(matches!(rs(&s, "r2").status, ResultStatus::Failed { .. }));
        assert!(
            failed_ids_in_outcome(&out).iter().any(|id| id == "r2"),
            "F13: reconcile_terminal_result_links_after_recalc omitted second-pass failed `r2`: payload={}",
            out.payload
        );
        assert_matches_fresh_recalc(&s, "F13 reconcile_terminal_result_links_after_recalc");
    }
}

#[test]
fn fresh_recalc_stale_pvalue_brackets_always_warn() {
    // CB-1739 class invariant: pairwise P-value brackets pointing to a non-UpToDate ResultSheet
    // (FrozenStale, Failed, ImportedStale, Dirty) must ALWAYS emit a warning when compiling the graph.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "Column", "rows": 4, "cols": 2 }));
    for r in 0..4 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 0, "value": 10.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 1, "value": 30.0 + r as f64 }));
    }
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-anova",
            "source_sheet_id": "ds-1",
            "kind": "one_way_anova",
            "multiplicity": "tukey"
        }),
    );
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "ds-1" }));
    ok_cmd(&mut s, "graph.addComparisonBrackets", json!({ "sheet_id": "g-1", "result_sheet_id": "res-anova", "group_a": 0, "group_b": 1 }));

    // UpToDate -> zero bracket staleness warnings.
    let up_scene = compile_graph(s.document().graph_sheet(&SheetId::new("g-1")).unwrap(), s.document()).unwrap();
    assert!(
        !up_scene.warnings.iter().any(|w| w.message.to_lowercase().contains("stale")),
        "UpToDate bracket should not warn stale: {:?}",
        up_scene.warnings
    );

    // Check every non-UpToDate status.
    let statuses = [
        ("FrozenStale", ResultStatus::FrozenStale),
        ("ImportedStale", ResultStatus::ImportedStale),
        ("Dirty", ResultStatus::Dirty),
        ("Failed", ResultStatus::Failed { code: ErrorCode::InsufficientData, message: String::from("not enough data") }),
    ];
    for (name, status) in statuses {
        let mut doc = s.document().clone();
        doc.result_sheet_mut(&SheetId::new("res-anova")).unwrap().status = status;
        let scene = compile_graph(doc.graph_sheet(&SheetId::new("g-1")).unwrap(), &doc).unwrap();
        assert!(!scene.warnings.is_empty(), "[{name}] graph with P-value bracket referencing {name} result must emit a warning, got none");
    }
}

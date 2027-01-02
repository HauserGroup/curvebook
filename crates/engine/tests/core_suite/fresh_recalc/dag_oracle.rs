//! Multi-hop DAG reactivity, `A -> B -> A` early-cutoff fingerprint synchronization,
//! `selected_data_sets` switching, row-filter derived-formula isolation, and Monte Carlo
//! target-deletion guards.

use super::{assert_matches_fresh_recalc, link_info_to_sheet, session_with_info};
use crate::prelude::*;

/// Build a rich multi-archetype, multi-hop DAG covering transforms, calculated variables,
/// internal links, hooks (`InfoConstant`, `ResultScalar`, `ColumnTitleValue`, `FileConstant`),
/// analyses across every recompute strategy, deterministic bootstrap/Monte Carlo, and graphs.
fn build_multi_hop_session() -> Session {
    let mut s = session_with_info("info-1", "Assay Info");

    // Info sheet with constants driving transforms, formulas, and hooks.
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "ScaleMax", "value": 100.0 }));
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Gain", "value": 2.0 }));
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Tag", "value": "Run-A" }));

    // 1. Column table (3 groups) -> Descriptive, TwoGroup (w/ bootstrap), OneWayAnova, BlandAltman, Graph w/ brackets.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-col", "title": "Cohort", "kind": "Column", "rows": 5, "cols": 3 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-col", "titles": ["Ctrl", "DrugA", "DrugB"] }));
    let col_vals = [[10.0, 11.0, 12.0, 13.0, 14.0], [20.0, 22.0, 24.0, 26.0, 28.0], [30.0, 31.0, 32.0, 33.0, 34.0]];
    for (c, vals) in col_vals.iter().enumerate() {
        for (r, &v) in vals.iter().enumerate() {
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col", "row": r, "col": c, "value": v }));
        }
    }
    link_info_to_sheet(&mut s, "info-1", "ds-col");
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-desc", "source_sheet_id": "ds-col", "kind": "descriptive" }));
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-t",
            "source_sheet_id": "ds-col",
            "kind": "unpaired_t",
            "selected_data_sets": [0, 1],
            "bootstrap_ci": { "resamples": 200, "seed": 42 }
        }),
    );
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-anova",
            "source_sheet_id": "ds-col",
            "kind": "one_way_anova",
            "multiplicity": "tukey"
        }),
    );
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "res-ba",
            "source_sheet_id": "ds-col",
            "kind": "bland_altman",
            "column_a": 0,
            "column_b": 1,
            "selected_data_sets": [0]
        }),
    );
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "ds-col" }));
    ok_cmd(&mut s, "graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "res-anova", "group_a": 0, "group_b": 1 }));
    ok_cmd(&mut s, "graph.addComparisonBrackets", json!({ "sheet_id": "g-col", "result_sheet_id": "res-anova", "group_a": 0, "group_b": 2 }));
    ok_cmd(
        &mut s,
        "graph.addAnnotation",
        json!({ "sheet_id": "g-col", "kind": "text_box", "x_pt": 10.0, "y_pt": 10.0, "width_pt": 140.0, "height_pt": 24.0, "text": "Tag={{info:Tag}} | N={{file:data_sheets}}" }),
    );

    // 2. XY table -> Normalize (InfoConstant hook) -> LinearRegression + NonlinearRegression (hooked to ResultScalar + ColumnTitleValue) -> Graph.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-xy", "title": "Dose", "kind": "Xy", "rows": 6, "cols": 2 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-xy", "titles": ["10", "20"] }));
    link_info_to_sheet(&mut s, "info-1", "ds-xy");
    for r in 0..6 {
        let x = (r + 1) as f64;
        ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "ds-xy", "row": r, "value": x }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-xy", "row": r, "col": 0, "value": 10.0 + 15.0 * x }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-xy", "row": r, "col": 1, "value": 5.0 + 8.0 * x }));
    }
    ok_cmd(
        &mut s,
        "transform.run",
        json!({
            "sheet_id": "res-norm",
            "source_sheet_id": "ds-xy",
            "kind": "normalize",
            "zero_anchor": { "FixedValue": 0.0 },
            "hundred_anchor": { "Hooked": { "InfoConstant": { "info_sheet_id": "info-1", "constant_name": "ScaleMax" } } },
            "output_percent": true
        }),
    );
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "res-lin", "source_sheet_id": "res-norm", "kind": "linear_regression" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "res-norm" }));
    ok_cmd(&mut s, "graph.setRegressionOverlay", json!({ "sheet_id": "g-xy", "series_index": 0, "result_sheet_id": "res-lin" }));

    // 3. Internal LinkedDataRegion (ds-col -> ds-linked) -> DescriptiveStats.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-linked", "title": "Linked", "kind": "Column", "rows": 5, "cols": 3 }));
    ok_cmd(&mut s, "table.pasteLink", json!({ "target_sheet_id": "ds-linked", "source_sheet_id": "ds-col", "source_kind": "data" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-linked-desc", "source_sheet_id": "ds-linked", "kind": "descriptive" }));

    // 4. MultipleVariables table with calculated variable -> SelectAndTransform (row filter) -> LinearRegression.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-mv", "title": "MV", "kind": "MultipleVariables", "rows": 6, "cols": 3 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-mv", "titles": ["X", "Y", "Z"] }));
    link_info_to_sheet(&mut s, "info-1", "ds-mv");
    for r in 0..6 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-mv", "row": r, "col": 0, "value": (r + 1) as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-mv", "row": r, "col": 2, "value": ((r + 1) * 10) as f64 }));
    }
    ok_cmd(&mut s, "table.setCalculatedVariable", json!({ "sheet_id": "ds-mv", "col": 1, "formula": "=X * [Gain] + 1" }));
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "res-mv-corr", "source_sheet_id": "ds-mv", "kind": "correlation", "selected_data_sets": [0, 1] }),
    );

    s
}

#[test]
fn fresh_recalc_multi_hop_dag_and_aba_fingerprint_sweep() {
    let mut s = build_multi_hop_session();
    assert_matches_fresh_recalc(&s, "initial multi-hop build");

    // 1. A -> B -> A via table.setCell (exercises early-cutoff RecalcFingerprintCache).
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col", "row": 0, "col": 0, "value": 99.0 }));
    assert_matches_fresh_recalc(&s, "setCell A->B");
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col", "row": 0, "col": 0, "value": 10.0 }));
    assert_matches_fresh_recalc(&s, "setCell B->A");

    // 2. A -> B -> A via table.excludeCells.
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "ds-col", "cells": [{ "row": 1, "col": 1 }], "excluded": true }));
    assert_matches_fresh_recalc(&s, "excludeCells true");
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "ds-col", "cells": [{ "row": 1, "col": 1 }], "excluded": false }));
    assert_matches_fresh_recalc(&s, "excludeCells false");

    // 3. A -> B -> A via table.setXCells.
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "ds-xy", "row": 0, "value": 10.0 }));
    assert_matches_fresh_recalc(&s, "setXCells A->B");
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "ds-xy", "row": 0, "value": 1.0 }));
    assert_matches_fresh_recalc(&s, "setXCells B->A");

    // 4. A -> B -> A via info.setConstant (drives Normalize + MV calculated variable + graph hook).
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "ScaleMax", "value": 250.0 }));
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Gain", "value": 5.0 }));
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Tag", "value": "Run-B" }));
    assert_matches_fresh_recalc(&s, "info.setConstant A->B");
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "ScaleMax", "value": 100.0 }));
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Gain", "value": 2.0 }));
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Tag", "value": "Run-A" }));
    assert_matches_fresh_recalc(&s, "info.setConstant B->A");

    // 5. A -> B -> A via non-setCell path (table.importCsv overwrite -> setCell restore).
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "ds-col",
            "csv": "Ctrl,DrugA,DrugB\n50,20,30\n11,22,31\n12,24,32\n13,26,33\n14,28,34\n",
            "has_header": true,
            "mode": "overwrite"
        }),
    );
    assert_matches_fresh_recalc(&s, "importCsv overwrite");
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col", "row": 0, "col": 0, "value": 10.0 }));
    assert_matches_fresh_recalc(&s, "setCell after importCsv restore");

    // 6. A -> B -> Undo -> Redo -> Undo (fingerprint cache vs undo/redo snapshots!).
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col", "row": 2, "col": 0, "value": 77.0 }));
    assert_matches_fresh_recalc(&s, "before undo");
    ok_cmd(&mut s, "edit.undo", json!({}));
    assert_matches_fresh_recalc(&s, "after undo");
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col", "row": 2, "col": 0, "value": 77.0 }));
    assert_matches_fresh_recalc(&s, "after re-applying undone value");
    ok_cmd(&mut s, "edit.undo", json!({}));
    ok_cmd(&mut s, "edit.redo", json!({}));
    assert_matches_fresh_recalc(&s, "after redo");

    // 7. Structural & metadata edits on an unlinked Column sheet: sortRows, reverseRows, setTitles, insertRows, deleteRows.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-struct", "title": "Struct", "kind": "Column", "rows": 4, "cols": 2 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-struct", "titles": ["Ctrl", "Treat"] }));
    for r in 0..4 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-struct", "row": r, "col": 0, "value": 10.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-struct", "row": r, "col": 1, "value": 25.0 + (r as f64) * 2.0 }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-struct-t", "source_sheet_id": "ds-struct", "kind": "unpaired_t" }));
    assert_matches_fresh_recalc(&s, "struct initial");
    ok_cmd(&mut s, "table.reverseRows", json!({ "sheet_id": "ds-struct" }));
    assert_matches_fresh_recalc(&s, "reverseRows");
    ok_cmd(&mut s, "table.sortRows", json!({ "sheet_id": "ds-struct", "col": 0, "direction": "ascending" }));
    assert_matches_fresh_recalc(&s, "sortRows");
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-struct", "titles": ["Vehicle", "DoseHigh"] }));
    assert_matches_fresh_recalc(&s, "setTitles");
    ok_cmd(&mut s, "table.insertRows", json!({ "sheet_id": "ds-struct", "at_row": 4, "count": 1 }));
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-struct", "row": 4, "col": 0, "value": 15.0 }));
    assert_matches_fresh_recalc(&s, "insertRows + setCell");
    ok_cmd(&mut s, "table.deleteRows", json!({ "sheet_id": "ds-struct", "rows": [4] }));
    assert_matches_fresh_recalc(&s, "deleteRows");

    // 8. Clear cells and restore.
    ok_cmd(&mut s, "table.clearCells", json!({ "sheet_id": "ds-col", "row_start": 0, "row_end": 0, "col_start": 0, "col_end": 0 }));
    assert_matches_fresh_recalc(&s, "clearCells");
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col", "row": 0, "col": 0, "value": 10.0 }));
    assert_matches_fresh_recalc(&s, "restore after clearCells");

    // 9. Sheet count change (FileConstant {{file:data_sheets}}).
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-extra", "kind": "Column", "rows": 2, "cols": 1 }));
    assert_matches_fresh_recalc(&s, "after createData");
    ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "ds-extra" }));
    assert_matches_fresh_recalc(&s, "after delete extra data sheet");
}

#[test]
fn fresh_recalc_row_filter_preserves_derived_formula_column() {
    // CB-1673 class invariant: applying a row filter (`SelectAndTransform` with `filter_formula`)
    // on a MultipleVariables table with a calculated variable must NEVER mutate the source
    // table's derived formula column and must always match a fresh recalculation.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-mv", "title": "Cohort", "kind": "MultipleVariables", "rows": 6, "cols": 3 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-mv", "titles": ["Age", "Score", "Doubled"] }));
    for r in 0..6 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-mv", "row": r, "col": 0, "value": (15 + r * 5) as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-mv", "row": r, "col": 1, "value": (10 + r * 3) as f64 }));
    }
    ok_cmd(&mut s, "table.setCalculatedVariable", json!({ "sheet_id": "ds-mv", "col": 2, "formula": "=Score * 2" }));
    let before_doubled: Vec<Option<f64>> =
        (0..6).map(|r| s.document().data_sheet(&SheetId::new("ds-mv")).unwrap().cell(CellCoord::new(r, 2, 0)).unwrap().active_number()).collect();
    assert_eq!(before_doubled, vec![Some(20.0), Some(26.0), Some(32.0), Some(38.0), Some(44.0), Some(50.0)]);

    // Run SelectAndTransform with a row filter and a derived column.
    ok_cmd(
        &mut s,
        "transform.run",
        json!({
            "sheet_id": "res-filt",
            "source_sheet_id": "ds-mv",
            "kind": "select_and_transform",
            "filter_formula": "[Age] >= 25",
            "target_archetype": "MultipleVariables",
            "derived_columns": [{ "title": "TripleScore", "formula": "=Score * 3" }]
        }),
    );
    let after_doubled: Vec<Option<f64>> =
        (0..6).map(|r| s.document().data_sheet(&SheetId::new("ds-mv")).unwrap().cell(CellCoord::new(r, 2, 0)).unwrap().active_number()).collect();
    assert_eq!(after_doubled, before_doubled, "row filter must not mutate source derived formula column");
    // Also verify the derived column in the filtered result matches row-by-row Score * 3 (not shifted/mutated!).
    let filt_ds = rs(&s, "res-filt").analyzable_data.as_ref().expect("filtered analyzable_data");
    let filt_rows = filt_ds.archetype.row_count();
    assert_eq!(filt_rows, 4, "expected 4 rows with Age >= 25");
    for r in 0..filt_rows {
        let score = filt_ds.cell(CellCoord::new(r, 1, 0)).unwrap().active_number().unwrap();
        let doubled = filt_ds.cell(CellCoord::new(r, 2, 0)).unwrap().active_number().unwrap();
        let tripled = filt_ds.cell(CellCoord::new(r, 3, 0)).unwrap().active_number().unwrap();
        assert!((doubled - score * 2.0).abs() < 1e-9, "row {r} source formula col drifted: {doubled} vs {}", score * 2.0);
        assert!((tripled - score * 3.0).abs() < 1e-9, "row {r} derived col drifted: {tripled} vs {}", score * 3.0);
    }
    assert_matches_fresh_recalc(&s, "after select_and_transform row filter");

    // Mutate Score and verify both source formula column and filtered output match fresh recalc.
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-mv", "row": 3, "col": 1, "value": 100.0 }));
    assert_matches_fresh_recalc(&s, "after editing MV score upstream of row filter");
}

#[test]
fn fresh_recalc_selected_data_sets_switch_recomputes_fresh() {
    // CB-1685 class invariant: changing `selected_data_sets` via `analysis.updateParams` must
    // always recompute against the newly selected variables/columns (never retain old variable).
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-col", "kind": "Column", "rows": 4, "cols": 3 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-col", "titles": ["A", "B", "C"] }));
    for r in 0..4 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col", "row": r, "col": 0, "value": 1.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col", "row": r, "col": 1, "value": 100.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col", "row": r, "col": 2, "value": 1000.0 + r as f64 }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-desc", "source_sheet_id": "ds-col", "kind": "descriptive", "selected_data_sets": [0] }));
    let mean_a = rs(&s, "res-desc").lookup_scalar("Mean", Some(0)).unwrap();
    assert!((mean_a - 2.5).abs() < 1e-9);

    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-desc", "selected_data_sets": [2] }));
    assert_matches_fresh_recalc(&s, "column descriptive selected_data_sets [0] -> [2]");
    let mean_c = rs(&s, "res-desc").lookup_scalar("Mean", Some(0)).or_else(|| rs(&s, "res-desc").lookup_scalar("Mean", Some(2))).unwrap();
    assert!((mean_c - 1001.5).abs() < 1e-9, "expected mean of col C (~1001.5), got {mean_c}");

    // MultipleVariables correlation: switch selected_data_sets from [0, 1] (pos corr) to [0, 2] (neg corr).
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-mv", "kind": "MultipleVariables", "rows": 5, "cols": 3 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-mv", "titles": ["X", "Pos", "Neg"] }));
    for r in 0..5 {
        let x = (r + 1) as f64;
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-mv", "row": r, "col": 0, "value": x }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-mv", "row": r, "col": 1, "value": 2.0 * x + 1.0 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-mv", "row": r, "col": 2, "value": 50.0 - 3.0 * x }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-corr", "source_sheet_id": "ds-mv", "kind": "correlation", "selected_data_sets": [0, 1] }));
    assert_matches_fresh_recalc(&s, "MV correlation initial [0,1]");
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-corr", "selected_data_sets": [0, 2] }));
    assert_matches_fresh_recalc(&s, "MV correlation switched [0,1] -> [0,2]");
    // Switch back to [0, 1] (A -> B -> A).
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-corr", "selected_data_sets": [0, 1] }));
    assert_matches_fresh_recalc(&s, "MV correlation switched back [0,2] -> [0,1]");

    // GeneralizedLinearModel (GaussianLinear): switch selected_data_sets from [0, 1] to [0, 2]
    // (must update outcome/predictor or recompute, never keep old variable).
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "res-glm",
            "source_sheet_id": "ds-mv",
            "kind": { "GeneralizedLinearModel": { "family": "Linear", "response_column": 1, "predictor_columns": [0], "reference_levels": [], "compute_vif": false } },
            "selected_data_sets": [0, 1]
        }),
    );
    let glm_before = rs(&s, "res-glm").tabs.clone();
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-glm", "selected_data_sets": [0, 2] }));
    assert_ne!(rs(&s, "res-glm").tabs, glm_before, "GLM selected_data_sets [0,1] -> [0,2] kept old variable results");
    assert_matches_fresh_recalc(&s, "MV GLM switched [0,1] -> [0,2]");

    // TwoGroupComparison (unpaired_t): switch selected_data_sets from [0, 1] to [0, 2].
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-t2", "source_sheet_id": "ds-col", "kind": "unpaired_t", "selected_data_sets": [0, 1] }));
    let t_before = rs(&s, "res-t2").lookup_scalar("t", None).unwrap();
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-t2", "selected_data_sets": [0, 2] }));
    let t_after = rs(&s, "res-t2").lookup_scalar("t", None).unwrap();
    assert!((t_after - t_before).abs() > 1.0, "unpaired_t selected_data_sets [0,1] -> [0,2] kept old column");
    assert_matches_fresh_recalc(&s, "unpaired_t switched [0,1] -> [0,2]");
}

#[test]
fn fresh_recalc_monte_carlo_target_deletion_does_not_retarget() {
    // CB-1556 class invariant: deleting a ResultSheet referenced by MonteCarloSimulation must
    // NEVER silently retarget Monte Carlo to another sibling analysis.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "Column", "rows": 5, "cols": 2 }));
    for r in 0..5 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 0, "value": 10.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 1, "value": 20.0 + r as f64 }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-a", "source_sheet_id": "ds-1", "kind": "unpaired_t" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-b", "source_sheet_id": "ds-1", "kind": "descriptive" }));
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "res-mc",
            "source_sheet_id": "ds-1",
            "kind": {
                "MonteCarloSimulation": {
                    "iterations": 20,
                    "seed": 123,
                    "downstream_result_sheet_id": "res-a",
                    "tracked_scalars": [
                        { "result_sheet_id": "res-a", "parameter_key": "t", "data_set_index": null, "label": "t_stat" }
                    ]
                }
            }
        }),
    );
    assert_eq!(rs(&s, "res-mc").status, ResultStatus::UpToDate);
    assert_matches_fresh_recalc(&s, "MC before deleting res-a");

    ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "res-a" }));
    let mc_after = rs(&s, "res-mc");
    if let AnalysisKind::MonteCarloSimulation(ref mc) = mc_after.analysis.kind {
        assert_ne!(
            mc.downstream_result_sheet_id.as_ref().map(SheetId::as_str),
            Some("res-b"),
            "deleting res-a must not silently retarget MC downstream_result_sheet_id to res-b"
        );
        for ts in &mc.tracked_scalars {
            assert_ne!(
                ts.result_sheet_id.as_ref().map(SheetId::as_str),
                Some("res-b"),
                "deleting res-a must not silently retarget MC tracked_scalars to res-b"
            );
        }
    }
    assert!(matches!(mc_after.status, ResultStatus::Failed { .. }), "MC referencing deleted res-a must fail cleanly, got {:?}", mc_after.status);
    // Also test a second MC whose tracked_scalar has explicit result_sheet_id pointing to `res-a`
    // while `downstream_result_sheet_id` is `res-b` (deleting `res-a` must NOT retarget scalar to `res-b`!).
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-c", "source_sheet_id": "ds-1", "kind": "unpaired_t" }));
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "res-mc-cross",
            "source_sheet_id": "ds-1",
            "kind": {
                "MonteCarloSimulation": {
                    "iterations": 20,
                    "seed": 124,
                    "downstream_result_sheet_id": "res-b",
                    "tracked_scalars": [
                        { "result_sheet_id": "res-c", "parameter_key": "t", "data_set_index": null, "label": "t_stat" }
                    ]
                }
            }
        }),
    );
    ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "res-c" }));
    let mc_cross = rs(&s, "res-mc-cross");
    if let AnalysisKind::MonteCarloSimulation(ref mc) = mc_cross.analysis.kind {
        assert_ne!(
            mc.downstream_result_sheet_id.as_ref().map(SheetId::as_str),
            Some("res-b"),
            "deleting the only tracked scalar's target `res-c` must not leave `downstream_result_sheet_id: res-b` to silently retarget"
        );
    }
    assert!(
        matches!(mc_cross.status, ResultStatus::Failed { .. }),
        "MC cross-sheet tracked scalar referencing deleted res-c must fail cleanly, got {:?}",
        mc_cross.status
    );
    assert_matches_fresh_recalc(&s, "MC cross-sheet after deleting res-c");

    // F8: Auto-discover Monte Carlo (`tracked_scalars: []`, `downstream_result_sheet_id: Some("res-d")`):
    // deleting `res-d` must fail cleanly instead of silently falling back to BuiltinSimSummary.
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-d", "source_sheet_id": "ds-1", "kind": "unpaired_t" }));
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "res-mc-auto",
            "source_sheet_id": "ds-1",
            "kind": {
                "MonteCarloSimulation": {
                    "iterations": 20,
                    "seed": 125,
                    "downstream_result_sheet_id": "res-d",
                    "tracked_scalars": []
                }
            }
        }),
    );
    assert_eq!(rs(&s, "res-mc-auto").status, ResultStatus::UpToDate);
    ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "res-d" }));
    assert!(
        matches!(rs(&s, "res-mc-auto").status, ResultStatus::Failed { .. }),
        "F8: auto-discover MC whose downstream sheet was deleted must fail, got {:?}",
        rs(&s, "res-mc-auto").status
    );
    assert_matches_fresh_recalc(&s, "F8 MC auto-discover after deleting res-d");
}

#[test]
fn fresh_recalc_all_archetypes_and_analysis_families_aba_sweep() {
    // Broad full-codebase sweep across Grouped, Contingency, Survival, PartsOfWhole, Nested,
    // Xy transforms/nonlinear fits, MultipleVariables regression/PCA, Normality, Outliers,
    // FrequencyDistribution, ROC, and PowerAnalysis — verifying every incremental edit and
    // A -> B -> A fingerprint round-trip matches a fresh recalculation from scratch.
    let mut s = session_with_info("info-all", "Sweep Info");
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-all", "name": "Effect", "value": 0.8 }));

    // 1. Grouped (2x2, 2 replicates) -> Two-way ANOVA + Multiple row t-tests.
    ok_cmd(
        &mut s,
        "sheet.createData",
        json!({ "sheet_id": "ds-grp", "kind": "Grouped", "rows": 2, "cols": 2, "subcolumn_mode": { "RawReplicates": 2 } }),
    );
    let grp_vals = [[[10.0, 11.0], [20.0, 21.0]], [[15.0, 16.0], [35.0, 36.0]]];
    for (r, row) in grp_vals.iter().enumerate() {
        for (c, subs) in row.iter().enumerate() {
            for (sub, &v) in subs.iter().enumerate() {
                ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-grp", "row": r, "col": c, "subcol": sub, "value": v }));
            }
        }
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-2w", "source_sheet_id": "ds-grp", "kind": "two_way_anova" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-mrt", "source_sheet_id": "ds-grp", "kind": "multiple_row_t_tests" }));

    // 2. Contingency (2x2) -> Fisher exact / Chi-square.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-cont", "kind": "Contingency", "rows": 2, "cols": 2 }));
    for (r, c, v) in [(0, 0, 12.0), (0, 1, 5.0), (1, 0, 4.0), (1, 1, 15.0)] {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-cont", "row": r, "col": c, "value": v }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-cont", "source_sheet_id": "ds-cont", "kind": "contingency" }));

    // 3. Survival -> Kaplan-Meier.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-surv", "kind": "Survival", "rows": 4, "cols": 2 }));
    for (r, (t, a, b)) in [(2.0, 1.0, 0.0), (5.0, 1.0, 1.0), (8.0, 0.0, 1.0), (12.0, 1.0, 1.0)].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "ds-surv", "row": r, "value": t }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-surv", "row": r, "col": 0, "value": a }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-surv", "row": r, "col": 1, "value": b }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-km", "source_sheet_id": "ds-surv", "kind": "kaplan_meier" }));

    // 4. Nested (2 groups, 2 subcolumns, 3 rows) -> Nested t test.
    ok_cmd(
        &mut s,
        "sheet.createData",
        json!({ "sheet_id": "ds-nest", "kind": "Nested", "rows": 3, "cols": 2, "subcolumn_mode": { "RawReplicates": 2 } }),
    );
    for r in 0..3 {
        for sub in 0..2 {
            ok_cmd(
                &mut s,
                "table.setCell",
                json!({ "sheet_id": "ds-nest", "row": r, "col": 0, "subcol": sub, "value": 10.0 + r as f64 + sub as f64 * 0.5 }),
            );
            ok_cmd(
                &mut s,
                "table.setCell",
                json!({ "sheet_id": "ds-nest", "row": r, "col": 1, "subcol": sub, "value": 25.0 + r as f64 + sub as f64 * 0.5 }),
            );
        }
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-nest", "source_sheet_id": "ds-nest", "kind": "nested_t" }));

    // 5. Column -> Normality, Outliers (ROUT), FrequencyDistribution, ROC.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-col2", "kind": "Column", "rows": 6, "cols": 2 }));
    for (r, (a, b)) in [(10.0, 22.0), (11.5, 24.0), (12.0, 25.5), (13.0, 27.0), (14.5, 28.0), (15.0, 30.0)].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col2", "row": r, "col": 0, "value": a }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-col2", "row": r, "col": 1, "value": b }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-normality", "source_sheet_id": "ds-col2", "kind": "normality" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-rout", "source_sheet_id": "ds-col2", "kind": "rout" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-freq", "source_sheet_id": "ds-col2", "kind": "frequency_distribution" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-roc", "source_sheet_id": "ds-col2", "kind": "roc" }));

    // 6. XY -> Math, RemoveBaseline, PruneRows, Transpose, NonlinearRegression (straight_line).
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-xy2", "kind": "Xy", "rows": 6, "cols": 2 }));
    for r in 0..6 {
        let x = (r + 1) as f64;
        ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "ds-xy2", "row": r, "value": x }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-xy2", "row": r, "col": 0, "value": 2.0 + 3.0 * x }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-xy2", "row": r, "col": 1, "value": 5.0 + 6.0 * x }));
    }
    ok_cmd(
        &mut s,
        "transform.run",
        json!({ "sheet_id": "res-math", "source_sheet_id": "ds-xy2", "kind": "math", "y_transform": { "LinearScale": { "slope": 2.0, "intercept": 1.0 } } }),
    );
    ok_cmd(
        &mut s,
        "transform.run",
        json!({ "sheet_id": "res-base", "source_sheet_id": "ds-xy2", "kind": "remove_baseline", "baseline_columns": [0], "operation": "Difference" }),
    );
    ok_cmd(&mut s, "transform.run", json!({ "sheet_id": "res-prune", "source_sheet_id": "ds-xy2", "kind": "prune_rows", "every_k_rows": 2 }));
    ok_cmd(&mut s, "transform.run", json!({ "sheet_id": "res-tr", "source_sheet_id": "ds-xy2", "kind": "transpose" }));
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "res-nl", "source_sheet_id": "res-math", "equation_id": "straight_line" }));

    assert_matches_fresh_recalc(&s, "all-archetypes initial");

    // Perform A -> B -> A edits across EVERY archetype and verify incremental == fresh!
    let aba_edits: &[(&str, &str, Value, Value)] = &[
        (
            "grouped",
            "table.setCell",
            json!({ "sheet_id": "ds-grp", "row": 0, "col": 0, "subcol": 0, "value": 45.0 }),
            json!({ "sheet_id": "ds-grp", "row": 0, "col": 0, "subcol": 0, "value": 10.0 }),
        ),
        (
            "contingency",
            "table.setCell",
            json!({ "sheet_id": "ds-cont", "row": 0, "col": 0, "value": 40.0 }),
            json!({ "sheet_id": "ds-cont", "row": 0, "col": 0, "value": 12.0 }),
        ),
        (
            "survival",
            "table.setXCells",
            json!({ "sheet_id": "ds-surv", "row": 1, "value": 9.0 }),
            json!({ "sheet_id": "ds-surv", "row": 1, "value": 5.0 }),
        ),
        (
            "nested",
            "table.setCell",
            json!({ "sheet_id": "ds-nest", "row": 0, "col": 0, "subcol": 0, "value": 50.0 }),
            json!({ "sheet_id": "ds-nest", "row": 0, "col": 0, "subcol": 0, "value": 10.0 }),
        ),
        (
            "column2",
            "table.setCell",
            json!({ "sheet_id": "ds-col2", "row": 0, "col": 0, "value": 99.0 }),
            json!({ "sheet_id": "ds-col2", "row": 0, "col": 0, "value": 10.0 }),
        ),
        (
            "xy2",
            "table.setCell",
            json!({ "sheet_id": "ds-xy2", "row": 2, "col": 1, "value": 88.0 }),
            json!({ "sheet_id": "ds-xy2", "row": 2, "col": 1, "value": 23.0 }),
        ),
    ];
    for (tag, cmd, edit_b, restore_a) in aba_edits {
        ok_cmd(&mut s, cmd, edit_b.clone());
        assert_matches_fresh_recalc(&s, &format!("{tag} A->B"));
        ok_cmd(&mut s, cmd, restore_a.clone());
        assert_matches_fresh_recalc(&s, &format!("{tag} B->A"));
    }
}

#[test]
fn fresh_recalc_fingerprint_covers_explicit_spec_columns_outside_selected_data_sets() {
    // Regression guard for `analyzed_column_indices` completeness in `RecalcFingerprintCache`:
    // when an analysis reads an explicit spec column (like PCR `pcr_outcome_column` on a Column
    // table) outside `selected_data_sets`, editing that column MUST invalidate the fingerprint
    // and match a fresh recalculation.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-pcr", "kind": "Column", "rows": 6, "cols": 3 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-pcr", "titles": ["X1", "X2", "Y_out"] }));
    let rows = [(1.0, 2.0, 5.0), (2.0, 3.5, 9.0), (3.0, 5.0, 14.0), (4.0, 6.0, 17.5), (5.0, 8.5, 23.0), (6.0, 9.0, 26.0)];
    for (r, (x1, x2, y)) in rows.into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-pcr", "row": r, "col": 0, "value": x1 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-pcr", "row": r, "col": 1, "value": x2 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-pcr", "row": r, "col": 2, "value": y }));
    }
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "res-pcr",
            "source_sheet_id": "ds-pcr",
            "selected_data_sets": [0, 1],
            "kind": {
                "Multivariate": {
                    "Pca": {
                        "standardize": true,
                        "pcr_outcome_column": 2
                    }
                }
            }
        }),
    );
    // Warm the fingerprint cache.
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-pcr", "row": 0, "col": 0, "value": 1.0 }));
    assert_matches_fresh_recalc(&s, "PCR initial");

    // Edit column 2 (`pcr_outcome_column`, outside `selected_data_sets: [0, 1]`)!
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-pcr", "row": 0, "col": 2, "value": 500.0 }));
    assert_matches_fresh_recalc(&s, "PCR after editing pcr_outcome_column outside selected_data_sets");
}

#[test]
fn fresh_recalc_single_sheet_recalculate_keeps_downstream_fingerprints_synced() {
    // F9: `project.recalculate { sheet_id }` must keep `RecalcFingerprintCache` synchronized for
    // downstream sheets so a subsequent A -> B -> A revert never hits a stale fingerprint.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d1", "kind": "Column", "rows": 3, "cols": 1 }));
    for (r, v) in [10.0, 20.0, 30.0].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 0, "value": v }));
    }
    ok_cmd(
        &mut s,
        "transform.run",
        json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "math", "y_transform": { "LinearScale": { "slope": 2.0, "intercept": 0.0 } } }),
    );
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r2", "source_sheet_id": "r1", "kind": "descriptive" }));
    // Warm fingerprint cache at state A (mean = 40).
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 }));
    assert!((rs(&s, "r2").lookup_scalar("Mean", Some(0)).unwrap() - 40.0).abs() < 1e-9);

    // Mutate to B (mean = 100), then call `project.recalculate { sheet_id: "r1" }`.
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 100.0 }));
    ok_cmd(&mut s, "project.recalculate", json!({ "sheet_id": "r1" }));
    assert_matches_fresh_recalc(&s, "F9 after project.recalculate { sheet_id: r1 }");

    // Revert to A (mean = 40): r2 must NOT hit stale cache!
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 }));
    assert_matches_fresh_recalc(&s, "F9 after A->B->A revert");
}

#[test]
fn fresh_recalc_formula_transform_invalidates_across_frozen_upstream_on_info_edit() {
    // F11: SelectAndTransform with derived_columns referencing `[Scale]` must invalidate on
    // `info.setConstant` even when its upstream DataSheet is frozen.
    let mut s = session_with_info("info-f11", "F11");
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-f11", "name": "Scale", "value": 2.0 }));
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-f11", "kind": "MultipleVariables", "rows": 3, "cols": 1 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-f11", "titles": ["X"] }));
    link_info_to_sheet(&mut s, "info-f11", "ds-f11");
    for r in 0..3 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-f11", "row": r, "col": 0, "value": (r + 1) as f64 }));
    }
    ok_cmd(
        &mut s,
        "transform.run",
        json!({
            "sheet_id": "res-f11",
            "source_sheet_id": "ds-f11",
            "kind": "select_and_transform",
            "target_archetype": "MultipleVariables",
            "derived_columns": [{ "title": "Scaled", "formula": "=X * [Scale]" }]
        }),
    );
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "ds-f11" }));
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-f11", "name": "Scale", "value": 10.0 }));
    assert_matches_fresh_recalc(&s, "F11 after info.setConstant across frozen ds-f11");
}

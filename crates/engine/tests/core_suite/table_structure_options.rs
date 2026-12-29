//! Integration tests for retroactive table-structure setters (`R34.8` Slice 3):
//! - `table.setRowTitlesExpanded` (all 5 supported archetypes, Conflict on structural, DAG early-cutoff)
//! - `table.setColumnDesignHint` (Unpaired <-> Paired/RM, auto-expand row titles, PrecomputedError rejection, DAG recalc)
//! - `table.setXyMode` (all 5 modes, GeneratedSequence validation, materialization, 1<->2 error bars resize & warnings,
//!   live linked `GraphSheet` + nonlinear fit `ResultSheet` + undo/redo)
//! - `table.setGroupedStructure` (`three_way_grouping`, `row_numeric_spacing`, validation, `table.sortRows` lockstep)
//! - Retired `GroupedTable::replicate_stacking` v17 backward-compatible deserialization + `.curvebook` save/reopen round-trip.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;

#[test]
fn set_row_titles_expanded_persists_cuts_off_dag_and_conflicts_on_structural_tables() {
    let mut s = Session::new();
    for (id, kind) in [
        ("xy-1", "xy"),
        ("col-1", "column"),
        ("surv-1", "survival"),
        ("mv-1", "multiple_variables"),
        ("nest-1", "nested"),
        ("grp-1", "grouped"),
        ("cont-1", "contingency"),
        ("pow-1", "parts_of_whole"),
    ] {
        s.execute("sheet.createData", json!({ "sheet_id": id, "kind": kind, "cols": 2, "rows": 4, "auto_graph": false })).unwrap();
    }
    // Seed numeric data on col-1 and attach a descriptive stats result sheet to prove DAG early-cutoff.
    s.execute("table.setCells", json!({ "sheet_id": "col-1", "rows": [[10.0, 20.0], [12.0, 22.0], [14.0, 24.0], [16.0, 26.0]] })).unwrap();
    s.execute("stats.run", json!({ "sheet_id": "res-col", "source_sheet_id": "col-1", "kind": "descriptive" })).unwrap();
    assert_eq!(s.document().result_sheet(&SheetId::new("res-col")).unwrap().status, ResultStatus::UpToDate);

    // Non-computational edit on col-1: persists and triggers DAG early-cutoff (0 recalculations, stays UpToDate).
    let out = s.execute("table.setRowTitlesExpanded", json!({ "sheet_id": "col-1", "expanded": true })).unwrap();
    assert!(out.mutated);
    assert_eq!(out.payload["recalculated_sheets"], json!(0));
    assert_eq!(s.document().result_sheet(&SheetId::new("res-col")).unwrap().status, ResultStatus::UpToDate);

    // Idempotent repeat is read-only.
    let noop = s.execute("table.setRowTitlesExpanded", json!({ "sheet_id": "col-1", "expanded": true })).unwrap();
    assert!(!noop.mutated);
    assert_eq!(noop.payload["changed"], json!(false));

    // All 5 non-structural archetypes persist `row_titles_expanded`.
    for id in ["xy-1", "surv-1", "mv-1", "nest-1"] {
        let res = s.execute("table.setRowTitlesExpanded", json!({ "sheet_id": id, "expanded": true })).unwrap();
        assert!(res.mutated, "expected mutation on `{id}`");
    }
    assert!(matches!(&s.document().data_sheet(&SheetId::new("xy-1")).unwrap().archetype, TableArchetype::Xy(t) if t.row_titles_expanded));
    assert!(matches!(&s.document().data_sheet(&SheetId::new("col-1")).unwrap().archetype, TableArchetype::Column(t) if t.row_titles_expanded));
    assert!(matches!(&s.document().data_sheet(&SheetId::new("surv-1")).unwrap().archetype, TableArchetype::Survival(t) if t.row_titles_expanded));
    assert!(matches!(
        &s.document().data_sheet(&SheetId::new("mv-1")).unwrap().archetype,
        TableArchetype::MultipleVariables(t) if t.row_titles_expanded
    ));
    assert!(matches!(&s.document().data_sheet(&SheetId::new("nest-1")).unwrap().archetype, TableArchetype::Nested(t) if t.row_titles_expanded));

    // Structural row-title archetypes return typed Conflict.
    for id in ["grp-1", "cont-1", "pow-1"] {
        let err = s.execute("table.setRowTitlesExpanded", json!({ "sheet_id": id, "expanded": false })).unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict, "expected Conflict for `{id}`, got {err:?}");
    }

    // Frozen sheet guard.
    s.execute("sheet.freeze", json!({ "sheet_id": "xy-1" })).unwrap();
    let frozen_err = s.execute("table.setRowTitlesExpanded", json!({ "sheet_id": "xy-1", "expanded": false })).unwrap_err();
    assert_eq!(frozen_err.code, ErrorCode::FrozenSheet);
}

#[test]
fn set_column_design_hint_toggles_auto_expands_recalculates_and_guards_precomputed() {
    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "col-1", "kind": "column", "cols": 2, "rows": 5, "auto_graph": false })).unwrap();
    s.execute("table.setCells", json!({ "sheet_id": "col-1", "rows": [[10.0, 14.0], [12.0, 16.0], [11.0, 15.0], [13.0, 17.0], [14.0, 18.0]] }))
        .unwrap();
    s.execute("stats.run", json!({ "sheet_id": "res-t", "source_sheet_id": "col-1", "kind": "unpaired_t" })).unwrap();

    // Reject PrecomputedError on a raw (Single) Column table with remediation mentioning table.setSubcolumnMode.
    let err = s.execute("table.setColumnDesignHint", json!({ "sheet_id": "col-1", "design_hint": "PrecomputedError" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadInput);
    assert!(
        err.remediation.as_deref().is_some_and(|r| r.contains("table.setSubcolumnMode")),
        "expected remediation pointing to table.setSubcolumnMode, got {:?}",
        err.remediation
    );

    // Toggle UnpairedReplicates -> PairedRepeatedMeasures: auto-expands row_titles_expanded and triggers DAG recalc.
    let out = s.execute("table.setColumnDesignHint", json!({ "sheet_id": "col-1", "design_hint": "PairedRepeatedMeasures" })).unwrap();
    assert!(out.mutated);
    assert_eq!(out.payload["row_titles_expanded"], json!(true));
    assert_eq!(out.payload["recalculated_sheets"], json!(1));
    let TableArchetype::Column(col) = &s.document().data_sheet(&SheetId::new("col-1")).unwrap().archetype else {
        panic!("expected ColumnTable");
    };
    assert_eq!(col.design_hint, ColumnDesignHint::PairedRepeatedMeasures);
    assert!(col.row_titles_expanded);

    // Toggle back to UnpairedReplicates.
    let back = s.execute("table.setColumnDesignHint", json!({ "sheet_id": "col-1", "design_hint": "UnpairedReplicates" })).unwrap();
    assert!(back.mutated);
    assert_eq!(back.payload["recalculated_sheets"], json!(1));

    // Pre-summarized Column table rejects Unpaired/Paired hints.
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "col-sum", "kind": "column", "cols": 2, "rows": 3, "subcolumn_mode": "mean_sd_n", "auto_graph": false }),
    )
    .unwrap();
    let sum_err = s.execute("table.setColumnDesignHint", json!({ "sheet_id": "col-sum", "design_hint": "PairedRepeatedMeasures" })).unwrap_err();
    assert_eq!(sum_err.code, ErrorCode::BadInput);
}

#[test]
fn set_xy_mode_validation_materialization_error_bars_live_fit_graph_and_undo_redo() {
    let mut s = Session::new();
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "xy-fit", "title": "Michaelis Kinetics", "kind": "xy", "cols": 1, "rows": 6, "auto_graph": true, "graph_sheet_id": "gr-fit" }),
    )
    .unwrap();

    // Populate Y values along a saturating Michaelis-Menten curve y = 100 * x / (10 + x) for x = 1, 2, 4, 8, 16, 32.
    let x_geo = [1.0_f64, 2.0, 4.0, 8.0, 16.0, 32.0];
    let y_vals: Vec<Value> = x_geo.iter().map(|&x| json!([100.0 * x / (10.0 + x)])).collect();
    s.execute("table.setXCells", json!({ "sheet_id": "xy-fit", "values": x_geo })).unwrap();
    s.execute("table.setCells", json!({ "sheet_id": "xy-fit", "rows": y_vals })).unwrap();
    s.execute("fit.run", json!({ "sheet_id": "res-mm", "source_sheet_id": "xy-fit", "equation_id": "michaelis_menten" })).unwrap();

    let km_before = s
        .document()
        .result_sheet(&SheetId::new("res-mm"))
        .unwrap()
        .scalars
        .iter()
        .find(|sc| sc.key.eq_ignore_ascii_case("Km"))
        .map(|sc| sc.value)
        .expect("Km scalar");
    assert!((km_before - 10.0).abs() < 1e-4, "expected Km ~= 10.0, got {km_before}");

    // 1. Validate GeneratedSequence rejection cases.
    for bad_x_mode in [
        json!({ "GeneratedSequence": { "start": 0.0, "step": 0.0, "progression": "Arithmetic" } }),
        json!({ "GeneratedSequence": { "start": 0.0, "step": 2.0, "progression": "Geometric" } }),
        json!({ "GeneratedSequence": { "start": 1.0, "step": 0.0, "progression": "Geometric" } }),
        json!({ "GeneratedSequence": { "start": 1.0, "step": -2.0, "progression": "Geometric" } }),
        json!({ "GeneratedSequence": { "start": 1e300, "step": 1e100, "progression": "Geometric" } }),
    ] {
        let err = s.execute("table.setXyMode", json!({ "sheet_id": "xy-fit", "x_mode": bad_x_mode })).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadInput, "expected BadInput for {bad_x_mode}");
    }

    // 2. Switch manual Numbers -> GeneratedSequence (start=2, step=2, Geometric -> X = 2, 4, 8, 16, 32, 64 -> Km doubles to ~20!).
    let to_seq = s
        .execute(
            "table.setXyMode",
            json!({ "sheet_id": "xy-fit", "x_mode": { "GeneratedSequence": { "start": 2.0, "step": 2.0, "progression": "Geometric" } } }),
        )
        .unwrap();
    assert!(to_seq.mutated);
    assert!(!to_seq.warnings.is_empty(), "switching manual X to GeneratedSequence must emit warning");
    assert_eq!(to_seq.payload["superseded_manual_x_cells"], json!(6));
    assert_eq!(to_seq.payload["recalculated_sheets"], json!(1));
    let km_scaled = s
        .document()
        .result_sheet(&SheetId::new("res-mm"))
        .unwrap()
        .scalars
        .iter()
        .find(|sc| sc.key.eq_ignore_ascii_case("Km"))
        .map(|sc| sc.value)
        .expect("Km scalar after sequence");
    assert!((km_scaled - 20.0).abs() < 1e-3, "expected Km ~= 20.0 after 2x X sequence, got {km_scaled}");
    // Linked GraphSheet renders cleanly after mode switch.
    let scene_seq = s.render_sheet_scene(&SheetId::new("gr-fit")).unwrap();
    assert!(!scene_seq.plotted_points.is_empty());

    // 3. Switch FROM GeneratedSequence -> Numbers materializes generated X values by default.
    let to_num = s.execute("table.setXyMode", json!({ "sheet_id": "xy-fit", "x_mode": "numbers" })).unwrap();
    assert!(to_num.mutated);
    assert_eq!(to_num.payload["materialized_rows"], json!(6));
    let TableArchetype::Xy(xy) = &s.document().data_sheet(&SheetId::new("xy-fit")).unwrap().archetype else {
        panic!("expected XyTable");
    };
    assert_eq!(xy.x_cells[0][0].active_number(), Some(2.0));
    assert_eq!(xy.x_cells[5][0].active_number(), Some(64.0));

    // 4. Switch Numbers (1 subcol) -> ErrorBars (2 subcols), populate X error, then back to Numbers (warns & preserves X).
    let to_err = s.execute("table.setXyMode", json!({ "sheet_id": "xy-fit", "x_mode": "error_bars" })).unwrap();
    assert!(to_err.mutated);
    let TableArchetype::Xy(xy_err) = &s.document().data_sheet(&SheetId::new("xy-fit")).unwrap().archetype else {
        panic!("expected XyTable");
    };
    assert_eq!(xy_err.x_cells[0].len(), 2);
    assert_eq!(xy_err.x_cells[0][0].active_number(), Some(2.0));
    s.execute(
        "table.setXCells",
        json!({ "sheet_id": "xy-fit", "edits": [{ "row": 0, "subcol": 1, "value": 0.25 }, { "row": 1, "subcol": 1, "value": 0.5 }] }),
    )
    .unwrap();
    let back_num = s.execute("table.setXyMode", json!({ "sheet_id": "xy-fit", "x_mode": "numbers" })).unwrap();
    assert!(back_num.mutated);
    assert_eq!(back_num.payload["dropped_x_error_cells"], json!(2));
    assert!(!back_num.warnings.is_empty(), "dropping non-empty X error cells must emit warning");
    let TableArchetype::Xy(xy_back) = &s.document().data_sheet(&SheetId::new("xy-fit")).unwrap().archetype else {
        panic!("expected XyTable");
    };
    assert_eq!(xy_back.x_cells[0].len(), 1);
    assert_eq!(xy_back.x_cells[0][0].active_number(), Some(2.0));

    // 5. Undo back through Numbers <- ErrorBars <- setXCells <- ErrorBars <- Numbers <- GeneratedSequence -> restores Km ~= 10.0!
    for _ in 0..5 {
        assert!(s.undo().unwrap());
    }
    let km_undone = s
        .document()
        .result_sheet(&SheetId::new("res-mm"))
        .unwrap()
        .scalars
        .iter()
        .find(|sc| sc.key.eq_ignore_ascii_case("Km"))
        .map(|sc| sc.value)
        .expect("Km after undo");
    assert!((km_undone - 10.0).abs() < 1e-4, "expected Km ~= 10.0 after undo, got {km_undone}");

    // Redo restores GeneratedSequence and Km ~= 20.0.
    assert!(s.redo().unwrap());
    let km_redone = s
        .document()
        .result_sheet(&SheetId::new("res-mm"))
        .unwrap()
        .scalars
        .iter()
        .find(|sc| sc.key.eq_ignore_ascii_case("Km"))
        .map(|sc| sc.value)
        .expect("Km after redo");
    assert!((km_redone - 20.0).abs() < 1e-3, "expected Km ~= 20.0 after redo, got {km_redone}");
}

#[test]
fn set_grouped_structure_validation_sort_lockstep_v17_round_trip_and_retired_replicate_stacking() {
    let mut s = Session::new();
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "grp-1", "title": "Dose x Sex x Drug", "kind": "grouped", "cols": 4, "rows": 3, "replicates": 2, "auto_graph": false }),
    )
    .unwrap();
    s.execute("table.setRowTitles", json!({ "sheet_id": "grp-1", "titles": ["High", "Low", "Mid"] })).unwrap();
    s.execute(
        "table.setCells",
        json!({ "sheet_id": "grp-1", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 30.0 }, { "row": 1, "col": 0, "subcol": 0, "value": 10.0 }, { "row": 2, "col": 0, "subcol": 0, "value": 20.0 }] }),
    )
    .unwrap();

    // Validation: wrong row_numeric_spacing length rejected.
    let bad_len = s.execute("table.setGroupedStructure", json!({ "sheet_id": "grp-1", "row_numeric_spacing": [1.0, 2.0] })).unwrap_err();
    assert_eq!(bad_len.code, ErrorCode::BadInput);

    // Validation: empty factor name rejected.
    let bad_name = s
        .execute(
            "table.setGroupedStructure",
            json!({
                "sheet_id": "grp-1",
                "three_way_grouping": { "factor_1_name": "   ", "factor_1_levels": ["A", "B"], "factor_2_name": "C", "factor_2_levels": ["1", "2"] }
            }),
        )
        .unwrap_err();
    assert_eq!(bad_name.code, ErrorCode::BadInput);

    // Validation: three_way_grouping on non-4-column Grouped table rejected.
    s.execute("sheet.createData", json!({ "sheet_id": "grp-2col", "kind": "grouped", "cols": 2, "rows": 2, "replicates": 2, "auto_graph": false }))
        .unwrap();
    let bad_cols = s
        .execute(
            "table.setGroupedStructure",
            json!({
                "sheet_id": "grp-2col",
                "three_way_grouping": { "factor_1_name": "Drug", "factor_1_levels": ["A", "B"], "factor_2_name": "Sex", "factor_2_levels": ["F", "M"] }
            }),
        )
        .unwrap_err();
    assert_eq!(bad_cols.code, ErrorCode::BadInput);

    // Valid setGroupedStructure sets both three_way_grouping and row_numeric_spacing.
    let set_ok = s
        .execute(
            "table.setGroupedStructure",
            json!({
                "sheet_id": "grp-1",
                "three_way_grouping": { "factor_1_name": "Drug", "factor_1_levels": ["Vehicle", "Active"], "factor_2_name": "Sex", "factor_2_levels": ["Female", "Male"] },
                "row_numeric_spacing": [100.0, 1.0, 10.0]
            }),
        )
        .unwrap();
    assert!(set_ok.mutated);

    // Sort rows ascending by column 0: values [30, 10, 20] -> [10, 20, 30], so row_numeric_spacing MUST reorder to [1.0, 10.0, 100.0] in lockstep!
    s.execute("table.sortRows", json!({ "sheet_id": "grp-1", "by": "column", "col": 0, "direction": "asc" })).unwrap();
    let sorted_grp = match &s.document().data_sheet(&SheetId::new("grp-1")).unwrap().archetype {
        TableArchetype::Grouped(g) => g.clone(),
        _ => panic!("expected GroupedTable"),
    };
    assert_eq!(sorted_grp.row_titles, vec!["Low", "Mid", "High"]);
    assert_eq!(sorted_grp.row_numeric_spacing, Some(vec![Some(1.0), Some(10.0), Some(100.0)]));

    // Save/reopen `.curvebook` v17 round-trip preserves all retroactive table-structure fields!
    s.execute("sheet.createData", json!({ "sheet_id": "col-rt", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false })).unwrap();
    s.execute("table.setColumnDesignHint", json!({ "sheet_id": "col-rt", "design_hint": "PairedRepeatedMeasures" })).unwrap();
    s.execute("sheet.createData", json!({ "sheet_id": "xy-rt", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false })).unwrap();
    s.execute("table.setRowTitlesExpanded", json!({ "sheet_id": "xy-rt", "expanded": true })).unwrap();
    s.execute("table.setXyMode", json!({ "sheet_id": "xy-rt", "x_mode": { "DateOrElapsedTime": { "unit_label": "h" } } })).unwrap();

    let saved = s.execute("project.save", json!({ "return_bytes": true })).unwrap();
    let b64 = saved.payload["bytes_base64"].as_str().expect("bytes_base64");
    let mut s2 = Session::new();
    s2.execute("project.open", json!({ "bytes_base64": b64 })).unwrap();
    assert_eq!(
        s2.document().data_sheet(&SheetId::new("grp-1")).unwrap().archetype,
        s.document().data_sheet(&SheetId::new("grp-1")).unwrap().archetype
    );
    assert_eq!(
        s2.document().data_sheet(&SheetId::new("col-rt")).unwrap().archetype,
        s.document().data_sheet(&SheetId::new("col-rt")).unwrap().archetype
    );
    assert_eq!(
        s2.document().data_sheet(&SheetId::new("xy-rt")).unwrap().archetype,
        s.document().data_sheet(&SheetId::new("xy-rt")).unwrap().archetype
    );

    // Retired GroupedTable::replicate_stacking backward compatibility:
    // 1) Existing JSON with explicit `"replicate_stacking": "Stacked"` deserializes losslessly.
    let mut raw_grp = serde_json::to_value(sorted_grp).unwrap();
    raw_grp["replicate_stacking"] = json!("Stacked");
    let parsed_stacked: curvebook_doc::GroupedTable = serde_json::from_value(raw_grp.clone()).unwrap();
    assert_eq!(parsed_stacked.replicate_stacking, curvebook_doc::ReplicateStacking::Stacked);
    // 2) JSON omitting `"replicate_stacking"` defaults cleanly to `SideBySide` via `#[serde(default)]`.
    raw_grp.as_object_mut().unwrap().remove("replicate_stacking");
    let parsed_default: curvebook_doc::GroupedTable = serde_json::from_value(raw_grp).unwrap();
    assert_eq!(parsed_default.replicate_stacking, curvebook_doc::ReplicateStacking::SideBySide);
}

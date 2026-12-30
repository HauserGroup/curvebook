//! Comprehensive tests for `table.deleteRows`, `table.deleteColumns`, `table.reverseRows`,
//! and `table.fillSeries` across all eight archetypes, metadata, live links, and downstream remapping.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_doc::{
    AnalysisKind, Cell, CellCoord, CellExclusionNote, HookSource, MultiplicityMethod, MultiplicitySpec, NormalizeAnchor, PlateCellOrigin,
    PointStyleOverride, SequenceProgression, SubcolumnMode, TableArchetype, ThreeWayColumnGrouping, TransformAnalysisSpec, VariableSource,
    XColumnMode,
};

fn seed_all_eight_archetypes(s: &mut Session) {
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": "t-xy", "kind": "xy", "rows": 4, "cols": 3 }));
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": "t-col", "kind": "column", "rows": 4, "cols": 3 }));
    ok_cmd(
        s,
        "sheet.createData",
        json!({ "sheet_id": "t-grp", "kind": "grouped", "rows": 4, "cols": 4, "subcolumn_mode": "raw_replicates", "replicates": 2 }),
    );
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": "t-cont", "kind": "contingency", "rows": 4, "cols": 3 }));
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": "t-surv", "kind": "survival", "rows": 4, "cols": 3 }));
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": "t-pow", "kind": "parts_of_whole", "rows": 4, "cols": 1 }));
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": "t-mv", "kind": "multiple_variables", "rows": 4, "cols": 3 }));
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": "t-nest", "kind": "nested", "rows": 4, "cols": 3, "replicates": 2 }));

    for sid in ["t-xy", "t-col", "t-grp", "t-cont", "t-surv", "t-pow", "t-mv", "t-nest"] {
        ok_cmd(s, "table.setRowTitles", json!({ "sheet_id": sid, "titles": ["R0", "R1", "R2", "R3"] }));
        for r in 0..4_usize {
            ok_cmd(s, "table.setCell", json!({ "sheet_id": sid, "row": r, "col": 0, "value": (r + 1) as f64 * 10.0 }));
        }
    }
    for r in 0..4_usize {
        ok_cmd(s, "table.setXCells", json!({ "sheet_id": "t-xy", "row": r, "value": (r + 1) as f64 }));
        ok_cmd(s, "table.setXCells", json!({ "sheet_id": "t-surv", "row": r, "value": (r + 1) as f64 * 5.0 }));
    }
    // Seed Grouped row_numeric_spacing and three_way_grouping, plus exclusion_notes & plate_well_origins.
    let mut doc = s.document().clone();
    if let Some(ds) = doc.data_sheet_mut(&SheetId::new("t-grp")) {
        if let TableArchetype::Grouped(grp) = &mut ds.archetype {
            grp.row_numeric_spacing = Some(vec![Some(1.0), Some(2.0), Some(4.0), Some(8.0)]);
            grp.three_way_grouping = Some(ThreeWayColumnGrouping {
                factor_1_name: String::from("Drug"),
                factor_1_levels: [String::from("No"), String::from("Yes")],
                factor_2_name: String::from("Sex"),
                factor_2_levels: [String::from("F"), String::from("M")],
            });
        }
        if let Some(cell) = ds.archetype.data_cell_mut(CellCoord::new(3, 2, 0)) {
            cell.excluded = true;
        }
        ds.exclusion_notes.push(CellExclusionNote {
            coord: CellCoord::new(3, 2, 0),
            reason_tag: String::from("outlier"),
            note: String::from("last row"),
            timestamp_utc: String::from("unix:100"),
        });
        ds.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(3, 2, 0), well: String::from("D3") });
    }
    *s = Session::from_document(doc);
}

#[test]
fn delete_rows_all_eight_archetypes_discontiguous_undo_and_metadata_coherence() {
    let mut s = Session::new();
    seed_all_eight_archetypes(&mut s);

    // Delete discontiguous rows [2, 0, 2] (with duplicate!) across every archetype in ONE undoable step.
    for sid in ["t-xy", "t-col", "t-grp", "t-cont", "t-surv", "t-pow", "t-mv", "t-nest"] {
        let before = serde_json::to_value(s.document().data_sheet(&SheetId::new(sid)).unwrap()).unwrap();
        let out = ok_cmd(&mut s, "table.deleteRows", json!({ "sheet_id": sid, "rows": [2, 0, 2] }));
        assert_eq!(out.payload["rows_deleted"], json!(2));
        assert_eq!(out.payload["deleted_rows"], json!([2, 0]));
        assert_eq!(out.payload["row_count"], json!(2));

        let ds = s.document().data_sheet(&SheetId::new(sid)).unwrap();
        ds.validate().expect("valid after deleteRows");
        assert_eq!(ds.archetype.row_count(), 2);
        assert_eq!(ds.archetype.row_titles(), &["R1", "R3"]);
        assert_eq!(ds.archetype.data_cell(CellCoord::new(0, 0, 0)).unwrap().active_number(), Some(20.0));
        assert_eq!(ds.archetype.data_cell(CellCoord::new(1, 0, 0)).unwrap().active_number(), Some(40.0));

        if sid == "t-xy" {
            assert_eq!(ds.archetype.x_or_time_cell(0, 0).unwrap().active_number(), Some(2.0));
            assert_eq!(ds.archetype.x_or_time_cell(1, 0).unwrap().active_number(), Some(4.0));
        }
        if sid == "t-surv" {
            assert_eq!(ds.archetype.x_or_time_cell(0, 0).unwrap().active_number(), Some(10.0));
            assert_eq!(ds.archetype.x_or_time_cell(1, 0).unwrap().active_number(), Some(20.0));
        }
        if sid == "t-grp" {
            let TableArchetype::Grouped(grp) = &ds.archetype else { panic!("expected grouped") };
            assert_eq!(grp.row_numeric_spacing, Some(vec![Some(2.0), Some(8.0)]));
            assert_eq!(ds.exclusion_notes[0].coord, CellCoord::new(1, 2, 0));
            assert_eq!(ds.plate_well_origins[0].coord, CellCoord::new(1, 2, 0));
        }

        // Single undo restores the entire sheet bit-for-bit!
        ok_cmd(&mut s, "edit.undo", json!({}));
        let after_undo = serde_json::to_value(s.document().data_sheet(&SheetId::new(sid)).unwrap()).unwrap();
        assert_eq!(after_undo, before, "single undo must restore `{sid}` after deleteRows");
    }
}

#[test]
fn delete_rows_validation_generated_x_point_overrides_links_and_baseline_window() {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy-gen", "kind": "xy", "rows": 4, "cols": 1, "graph_sheet_id": "g1" }));
    for r in 0..4_usize {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "xy-gen", "row": r, "col": 0, "value": (r + 1) as f64 * 100.0 }));
    }
    // Configure GeneratedSequence X (0, 10, 20, 30) and graph point overrides on rows 1 and 3.
    let mut doc = s.document().clone();
    if let Some(ds) = doc.data_sheet_mut(&SheetId::new("xy-gen"))
        && let TableArchetype::Xy(xy) = &mut ds.archetype
    {
        xy.x_mode = XColumnMode::GeneratedSequence { start: 0.0, step: 10.0, progression: SequenceProgression::Arithmetic };
        xy.x_cells = vec![Vec::new(); 4].into();
    }
    if let Some(gs) = doc.graph_sheet_mut(&SheetId::new("g1")) {
        gs.spec.point_overrides.push(PointStyleOverride { series_index: 0, point_index: 1, ..Default::default() });
        gs.spec.point_overrides.push(PointStyleOverride { series_index: 0, point_index: 3, ..Default::default() });
    }
    s = Session::from_document(doc);

    // Validation failures: mutual exclusivity, empty rows, out-of-bounds, frozen sheet.
    assert_err_code(&mut s, "table.deleteRows", json!({ "sheet_id": "xy-gen", "start_row": 0, "rows": [0] }), ErrorCode::BadInput);
    assert_err_code(&mut s, "table.deleteRows", json!({ "sheet_id": "xy-gen", "rows": [] }), ErrorCode::BadInput);
    assert_err_code(&mut s, "table.deleteRows", json!({ "sheet_id": "xy-gen", "rows": [99] }), ErrorCode::BadInput);
    assert_err_code(&mut s, "table.deleteRows", json!({ "sheet_id": "xy-gen", "start_row": 2, "count": 5 }), ErrorCode::BadInput);

    // Delete middle row 1: materializes GeneratedSequence so row 2 (X=20,Y=300) and row 3 (X=30,Y=400) keep exact X!
    // Point override on deleted row 1 is dropped; override on row 3 shifts to row 2.
    let del_out = ok_cmd(&mut s, "table.deleteRows", json!({ "sheet_id": "xy-gen", "start_row": 1, "count": 1 }));
    assert_eq!(del_out.payload["materialized_generated_x"], json!(true));
    assert!(!del_out.warnings.is_empty());
    let ds = s.document().data_sheet(&SheetId::new("xy-gen")).unwrap();
    let TableArchetype::Xy(xy) = &ds.archetype else { panic!("expected xy") };
    assert!(matches!(xy.x_mode, XColumnMode::Numbers { .. }));
    assert_eq!(xy.x_cells[0][0].active_number(), Some(0.0));
    assert_eq!(xy.x_cells[1][0].active_number(), Some(20.0));
    assert_eq!(xy.x_cells[2][0].active_number(), Some(30.0));
    let gs = s.document().graph_sheet(&SheetId::new("g1")).unwrap();
    assert_eq!(gs.spec.point_overrides.len(), 1);
    assert_eq!(gs.spec.point_overrides[0].point_index, 2);

    // Outbound live link protection: overlapping delete rejected; above-range delete shifts link!
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "dst", "kind": "xy", "rows": 4, "cols": 1 }));
    ok_cmd(
        &mut s,
        "table.pasteLink",
        json!({
            "target_sheet_id": "dst",
            "source_sheet_id": "xy-gen",
            "source_range": { "start": { "row": 1, "col": 0 }, "end": { "row": 2, "col": 0 } },
            "start_row": 0,
            "start_col": 0
        }),
    );
    assert_err_code(&mut s, "table.deleteRows", json!({ "sheet_id": "xy-gen", "rows": [1] }), ErrorCode::BadInput);
    ok_cmd(&mut s, "table.deleteRows", json!({ "sheet_id": "xy-gen", "rows": [0] }));
    let dst = s.document().data_sheet(&SheetId::new("dst")).unwrap();
    let curvebook_doc::LinkSource::InternalSheet { range, .. } = &dst.linked_regions[0].spec.source else {
        panic!("expected internal link");
    };
    assert_eq!(range.start.row, 0);
    assert_eq!(range.end.row, 1);

    // Frozen sheet rejected.
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "xy-gen" }));
    assert_err_code(&mut s, "table.deleteRows", json!({ "sheet_id": "xy-gen", "rows": [0] }), ErrorCode::FrozenSheet);
}

#[test]
fn delete_columns_enforces_invariants_remaps_dependents_and_warns_on_mv_calc() {
    let mut s = Session::new();
    seed_all_eight_archetypes(&mut s);

    // PartsOfWhole sole column MUST be refused; deleting all columns of any archetype MUST be refused.
    assert_err_code(&mut s, "table.deleteColumns", json!({ "sheet_id": "t-pow", "col": 0 }), ErrorCode::BadInput);
    assert_err_code(&mut s, "table.deleteColumns", json!({ "sheet_id": "t-col", "cols": [0, 1, 2] }), ErrorCode::BadInput);
    assert_err_code(&mut s, "table.deleteColumns", json!({ "sheet_id": "t-col", "col": 0, "cols": [1] }), ErrorCode::BadInput);
    assert_err_code(&mut s, "table.deleteColumns", json!({ "sheet_id": "t-col", "col": 99 }), ErrorCode::BadInput);

    // Seed Column table with graph, OneWayAnova (selected_data_sets, Dunnett control_column, selected_pairs),
    // and Normalize with ColumnTitleValue hook referencing col 1 (deleted) and col 2 (shifted -> 1).
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "c-dep", "kind": "column", "rows": 3, "cols": 4, "graph_sheet_id": "g-dep" }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "c-dep", "titles": ["10", "20", "30", "40"] }));
    for col in 0..4_usize {
        for row in 0..3_usize {
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "c-dep", "row": row, "col": col, "value": (col * 10 + row + 1) as f64 }));
        }
    }
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "r-anova",
            "source_sheet_id": "c-dep",
            "kind": "one_way_anova",
            "selected_data_sets": [0, 1, 2, 3]
        }),
    );
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "r-norm",
            "source_sheet_id": "c-dep",
            "kind": "normalize"
        }),
    );
    let mut doc = s.document().clone();
    if let Some(rs) = doc.result_sheet_mut(&SheetId::new("r-anova"))
        && let AnalysisKind::OneWayAnova(spec) = &mut rs.analysis.kind
    {
        spec.multiplicity = MultiplicitySpec {
            method: MultiplicityMethod::Dunnett { control_column: 1 },
            control_column: Some(1),
            selected_pairs: Some(vec![(0, 1), (0, 3), (2, 3)]),
            ..Default::default()
        };
    }
    if let Some(rs) = doc.result_sheet_mut(&SheetId::new("r-norm"))
        && let AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) = &mut rs.analysis.kind
    {
        *zero_anchor = NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("c-dep"), data_set_index: 1 });
        *hundred_anchor = NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("c-dep"), data_set_index: 3 });
    }
    s = Session::from_document(doc);

    let before_doc = serde_json::to_value(s.document()).unwrap();
    let del_out = ok_cmd(&mut s, "table.deleteColumns", json!({ "sheet_id": "c-dep", "cols": [1] }));
    assert_eq!(del_out.payload["cols_deleted"], json!(1));
    assert_eq!(del_out.payload["column_count"], json!(3));
    assert!(
        del_out.warnings.iter().any(|w| w.contains("selected_data_sets") && w.contains("`20`")),
        "expected warning naming `20` for selected_data_sets: {:?}",
        del_out.warnings
    );
    assert!(
        del_out.warnings.iter().any(|w| w.contains("Dunnett control_column") && w.contains("`20`")),
        "expected warning naming `20` for Dunnett control_column: {:?}",
        del_out.warnings
    );
    assert!(
        del_out.warnings.iter().any(|w| w.contains("selected_pairs") && w.contains("`20`")),
        "expected warning naming `20` for selected_pairs: {:?}",
        del_out.warnings
    );
    assert!(
        del_out.warnings.iter().any(|w| w.contains("ColumnTitleValue") && w.contains("`20`")),
        "expected warning naming `20` for ColumnTitleValue hook: {:?}",
        del_out.warnings
    );

    // Deleted references poison cleanly so ANOVA and Normalize fail instead of silently rebinding (`F4b`),
    // while surviving Graph series shift downward cleanly.
    let poison = curvebook_doc::MAX_DATA_SETS + 1;
    let anova = s.document().result_sheet(&SheetId::new("r-anova")).unwrap();
    assert!(matches!(anova.status, ResultStatus::Failed { .. }), "expected r-anova Failed, got {:?}", anova.status);
    assert_eq!(anova.analysis.selected_data_sets, vec![0, poison, 1, 2]);
    let AnalysisKind::OneWayAnova(aspec) = &anova.analysis.kind else { panic!("expected anova") };
    assert_eq!(aspec.multiplicity.control_column, Some(poison));
    assert_eq!(aspec.multiplicity.method, MultiplicityMethod::Dunnett { control_column: poison });
    assert_eq!(aspec.multiplicity.selected_pairs, Some(vec![(0, poison), (0, 2), (1, 2)]));

    let norm = s.document().result_sheet(&SheetId::new("r-norm")).unwrap();
    assert!(matches!(norm.status, ResultStatus::Failed { .. }), "expected r-norm Failed, got {:?}", norm.status);
    let AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) = &norm.analysis.kind else {
        panic!("expected normalize");
    };
    assert_eq!(*zero_anchor, NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("c-dep"), data_set_index: poison }));
    assert_eq!(*hundred_anchor, NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("c-dep"), data_set_index: 2 }));

    let graph = s.document().graph_sheet(&SheetId::new("g-dep")).unwrap();
    assert_eq!(graph.spec.series.len(), 3);
    let series_cols: Vec<usize> = graph.spec.series.iter().map(|sr| sr.data_set_index).collect();
    assert_eq!(series_cols, vec![0, 1, 2]);

    // Atomic undo restores everything cleanly!
    ok_cmd(&mut s, "edit.undo", json!({}));
    assert_eq!(serde_json::to_value(s.document()).unwrap(), before_doc);

    // MultipleVariables: deleting a column referenced by a calculated variable warns cleanly!
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "t-mv", "titles": ["Mass", "Vol", "Density"] }));
    ok_cmd(&mut s, "table.setCalculatedVariable", json!({ "sheet_id": "t-mv", "col": 2, "title": "Density", "formula": "= [Mass] / 2" }));
    let mv_del = ok_cmd(&mut s, "table.deleteColumns", json!({ "sheet_id": "t-mv", "col": 0 }));
    assert!(
        mv_del.warnings.iter().any(|w| w.contains("Density") && w.contains("Mass")),
        "expected calculated-variable warning, got: {:?}",
        mv_del.warnings
    );

    // GroupedTable with three_way_grouping: deleting 1 of 4 columns clears three_way_grouping with warning.
    let grp_del = ok_cmd(&mut s, "table.deleteColumns", json!({ "sheet_id": "t-grp", "col": 1 }));
    let TableArchetype::Grouped(grp) = &s.document().data_sheet(&SheetId::new("t-grp")).unwrap().archetype else { panic!("grouped") };
    assert!(grp.three_way_grouping.is_none());
    assert!(grp_del.warnings.iter().any(|w| w.contains("three-way")));
}

#[test]
fn reverse_rows_materializes_generated_x_and_preserves_all_eight_archetypes() {
    let mut s = Session::new();
    seed_all_eight_archetypes(&mut s);

    // Put GeneratedSequence on t-xy (X = 10, 20, 30, 40 paired with Y = 10, 20, 30, 40).
    let mut doc = s.document().clone();
    if let Some(ds) = doc.data_sheet_mut(&SheetId::new("t-xy"))
        && let TableArchetype::Xy(xy) = &mut ds.archetype
    {
        xy.x_mode = XColumnMode::GeneratedSequence { start: 10.0, step: 10.0, progression: SequenceProgression::Arithmetic };
        xy.x_cells = vec![Vec::new(); 4].into();
    }
    s = Session::from_document(doc);

    for sid in ["t-xy", "t-col", "t-grp", "t-cont", "t-surv", "t-pow", "t-mv", "t-nest"] {
        let out = ok_cmd(&mut s, "table.reverseRows", json!({ "sheet_id": sid }));
        assert_eq!(out.payload["changed"], json!(true));
        let ds = s.document().data_sheet(&SheetId::new(sid)).unwrap();
        ds.validate().expect("valid after reverseRows");
        assert_eq!(ds.archetype.row_titles(), &["R3", "R2", "R1", "R0"]);
        assert_eq!(ds.archetype.data_cell(CellCoord::new(0, 0, 0)).unwrap().active_number(), Some(40.0));
        assert_eq!(ds.archetype.data_cell(CellCoord::new(3, 0, 0)).unwrap().active_number(), Some(10.0));
        if sid == "t-xy" {
            assert_eq!(out.payload["materialized_generated_x"], json!(true));
            let TableArchetype::Xy(xy) = &ds.archetype else { panic!("xy") };
            assert!(matches!(xy.x_mode, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }));
            assert_eq!(xy.x_cells[0][0].active_number(), Some(40.0));
            assert_eq!(xy.x_cells[3][0].active_number(), Some(10.0));
        }
        if sid == "t-grp" {
            let TableArchetype::Grouped(grp) = &ds.archetype else { panic!("grouped") };
            assert_eq!(grp.row_numeric_spacing, Some(vec![Some(8.0), Some(4.0), Some(2.0), Some(1.0)]));
            assert_eq!(ds.exclusion_notes[0].coord, CellCoord::new(0, 2, 0));
            assert_eq!(ds.plate_well_origins[0].coord, CellCoord::new(0, 2, 0));
        }
        if sid == "t-surv" {
            assert_eq!(ds.archetype.x_or_time_cell(0, 0).unwrap().active_number(), Some(20.0));
            assert_eq!(ds.archetype.x_or_time_cell(3, 0).unwrap().active_number(), Some(5.0));
        }
    }

    // Sub-range reverse only flips rows [1..=2].
    ok_cmd(&mut s, "table.reverseRows", json!({ "sheet_id": "t-col", "start_row": 1, "end_row": 2 }));
    assert_eq!(s.document().data_sheet(&SheetId::new("t-col")).unwrap().archetype.row_titles(), &["R3", "R1", "R2", "R0"]);
}

#[test]
fn fill_series_arithmetic_geometric_row_titles_growth_and_guards() {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy1", "kind": "xy", "rows": 2, "cols": 1 }));
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mv1", "kind": "multiple_variables", "rows": 2, "cols": 2 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "mv1", "titles": ["A", "B"] }));
    ok_cmd(&mut s, "table.setCalculatedVariable", json!({ "sheet_id": "mv1", "col": 1, "title": "B", "formula": "= [A] * 2" }));

    // Arithmetic X fill growing rows from 2 -> 6.
    let out = ok_cmd(
        &mut s,
        "table.fillSeries",
        json!({
            "sheet_id": "xy1",
            "target": { "kind": "x_column" },
            "start_row": 1,
            "count": 5,
            "start_value": 0.0,
            "step": 2.5,
            "progression": "arithmetic"
        }),
    );
    assert_eq!(out.payload["row_count"], json!(6));
    let xy = s.document().data_sheet(&SheetId::new("xy1")).unwrap();
    assert_eq!(xy.archetype.x_or_time_cell(1, 0).unwrap().active_number(), Some(0.0));
    assert_eq!(xy.archetype.x_or_time_cell(5, 0).unwrap().active_number(), Some(10.0));

    // Geometric DataColumn fill.
    ok_cmd(
        &mut s,
        "table.fillSeries",
        json!({
            "sheet_id": "xy1",
            "target": { "kind": "data_column", "col": 0 },
            "start_row": 0,
            "count": 4,
            "start_value": 1.0,
            "step": 10.0,
            "progression": "geometric"
        }),
    );
    let xy = s.document().data_sheet(&SheetId::new("xy1")).unwrap();
    assert_eq!(xy.archetype.data_cell(CellCoord::new(0, 0, 0)).unwrap().active_number(), Some(1.0));
    assert_eq!(xy.archetype.data_cell(CellCoord::new(3, 0, 0)).unwrap().active_number(), Some(1000.0));

    // RowTitles with prefix & suffix.
    ok_cmd(
        &mut s,
        "table.fillSeries",
        json!({
            "sheet_id": "xy1",
            "target": { "kind": "row_titles" },
            "start_row": 0,
            "count": 3,
            "start_value": 1.0,
            "step": 1.0,
            "prefix": "Sample ",
            "suffix": "x"
        }),
    );
    assert_eq!(&s.document().data_sheet(&SheetId::new("xy1")).unwrap().archetype.row_titles()[..3], &["Sample 1x", "Sample 2x", "Sample 3x"]);

    // Rejections: step == 0, geometric start == 0, geometric step <= 0, overflow, prefix on numeric, calculated MV col, generated X.
    assert_err_code(
        &mut s,
        "table.fillSeries",
        json!({ "sheet_id": "xy1", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 3, "start_value": 1.0, "step": 0.0 }),
        ErrorCode::BadInput,
    );
    assert_err_code(
        &mut s,
        "table.fillSeries",
        json!({ "sheet_id": "xy1", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 3, "start_value": 0.0, "step": 2.0, "progression": "geometric" }),
        ErrorCode::BadInput,
    );
    assert_err_code(
        &mut s,
        "table.fillSeries",
        json!({ "sheet_id": "xy1", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 3, "start_value": 1.0, "step": -2.0, "progression": "geometric" }),
        ErrorCode::BadInput,
    );
    assert_err_code(
        &mut s,
        "table.fillSeries",
        json!({ "sheet_id": "xy1", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 20, "start_value": 1e200, "step": 1e20, "progression": "geometric" }),
        ErrorCode::BadInput,
    );
    assert_err_code(
        &mut s,
        "table.fillSeries",
        json!({ "sheet_id": "xy1", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 3, "start_value": 1.0, "step": 1.0, "prefix": "bad" }),
        ErrorCode::BadInput,
    );
    let calc_err = assert_err_code(
        &mut s,
        "table.fillSeries",
        json!({ "sheet_id": "mv1", "target": { "kind": "data_column", "col": 1 }, "start_row": 0, "count": 2, "start_value": 1.0, "step": 1.0 }),
        ErrorCode::BadInput,
    );
    assert!(calc_err.remediation.is_some());

    // Refuse GeneratedSequence X column with clear remediation.
    let mut doc = s.document().clone();
    if let Some(ds) = doc.data_sheet_mut(&SheetId::new("xy1"))
        && let TableArchetype::Xy(xy) = &mut ds.archetype
    {
        xy.x_mode = XColumnMode::GeneratedSequence { start: 0.0, step: 1.0, progression: SequenceProgression::Arithmetic };
    }
    s = Session::from_document(doc);
    let gen_err = assert_err_code(
        &mut s,
        "table.fillSeries",
        json!({ "sheet_id": "xy1", "target": { "kind": "x_column" }, "start_row": 0, "count": 3, "start_value": 1.0, "step": 1.0 }),
        ErrorCode::BadInput,
    );
    assert!(gen_err.remediation.is_some());

    // Verify calculated MV source invariant wasn't corrupted.
    let mv_ds = s.document().data_sheet(&SheetId::new("mv1")).unwrap();
    let TableArchetype::MultipleVariables(mv) = &mv_ds.archetype else { panic!("mv") };
    assert!(matches!(mv.variables[1].source, VariableSource::Calculated { .. }));
    let _ = Cell::empty();
}

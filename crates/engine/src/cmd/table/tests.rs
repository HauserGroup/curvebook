use std::sync::atomic::AtomicBool;

use crate::ErrorCode;
use curvebook_doc::{Cell, CellCoord, SheetId, TableArchetype, VariableSource};
use serde_json::{Value, json};

use crate::Session;
use crate::cmd::{Caller, build_registry};

fn seeded_session() -> Session {
    let mut s = Session::new();
    for p in [
        json!({ "sheet_id": "xy-1", "kind": "xy", "cols": 2, "rows": 4 }),
        json!({ "sheet_id": "col-1", "kind": "column", "cols": 2, "rows": 4 }),
        json!({ "sheet_id": "nest-1", "kind": "nested", "cols": 2, "rows": 3, "replicates": 3 }),
        json!({
            "sheet_id": "mv-1", "kind": "multiple_variables", "cols": 2, "rows": 3,
            "variables": [{ "title": "Arm", "role": "Categorical" }, { "title": "Dose", "role": "Continuous" }]
        }),
    ] {
        s.execute("sheet.createData", p).expect("seed sheet");
    }
    s
}

#[test]
fn enabled_predicates_gate_empty_and_typed_sessions() {
    let (empty, rich) = (Session::new(), seeded_session());
    let reg = build_registry().expect("registry");
    for (id, empty_ok, rich_ok) in [
        ("table.setCell", false, true),
        ("table.exportCsv", false, true),
        ("table.importCsv", true, true),
        ("table.exclusionAuditReport", true, true),
        ("table.setSubcolumnTitles", false, true),
        ("table.setVariableRole", false, true),
    ] {
        let pred = reg.get(id).expect("spec").enabled;
        assert_eq!((pred(&empty), pred(&rich)), (empty_ok, rich_ok), "{id}");
    }
}

#[test]
fn schema_validation_returns_bad_input_and_pointer_on_bad_params() {
    let mut s = seeded_session();
    let cancel = AtomicBool::new(false);
    let err = s.execute_with_caller("table.setCell", json!({ "row": 0, "col": 0, "value": 1 }), Caller::Mcp, &cancel).expect_err("missing sheet_id");
    assert_eq!(err.code, ErrorCode::BadInput);
    assert_eq!(err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/sheet_id"));

    let err2 = s
        .execute_with_caller(
            "table.excludeCellsWithReason",
            json!({ "sheet_id": "xy-1", "reason_tag": "   ", "row": 0, "col": 0 }),
            Caller::Mcp,
            &cancel,
        )
        .expect_err("blank reason_tag");
    assert_eq!(err2.code, ErrorCode::BadInput);
    assert!(err2.remediation.is_some() && err2.to_string().contains("reason_tag"));
}

#[test]
fn frozen_sheet_returns_frozen_error_and_preview_convert_is_read_only() {
    let mut s = seeded_session();
    s.execute("sheet.freeze", json!({ "sheet_id": "xy-1" })).expect("freeze");
    assert_eq!(
        s.execute("table.setCell", json!({ "sheet_id": "xy-1", "row": 0, "col": 0, "value": 10.0 })).expect_err("frozen").code,
        ErrorCode::FrozenSheet
    );

    let depth_before = s.undo_depth();
    let preview = s
        .execute("table.convertArchetype", json!({ "sheet_id": "xy-1", "target_kind": "Column", "allow_lossy": true, "preview_only": true }))
        .expect("preview on frozen");
    assert!(!preview.mutated && s.undo_depth() == depth_before);
    assert_eq!(
        s.execute("table.convertArchetype", json!({ "sheet_id": "xy-1", "target_kind": "Column", "allow_lossy": true }))
            .expect_err("mutating convert on frozen")
            .code,
        ErrorCode::FrozenSheet
    );
}

#[test]
fn nested_subcolumn_titles_preserve_biological_unit_width_and_checkpoint_roundtrip() -> Result<(), String> {
    let mut s = Session::new();
    for (cmd, p) in [
        ("sheet.createData", json!({ "sheet_id": "nest-tall", "kind": "nested", "cols": 2, "rows": 4, "replicates": 2 })),
        ("table.setSubcolumnTitles", json!({ "sheet_id": "nest-tall", "col": 0, "titles": ["Unit 1", "Unit 2"] })),
        ("table.setSubcolumnTitles", json!({ "sheet_id": "nest-tall", "subcol": 1, "title": "Shared Bio 2" })),
    ] {
        s.execute(cmd, p).map_err(|e| e.to_string())?;
    }

    let oob = s.execute("table.setSubcolumnTitles", json!({ "sheet_id": "nest-tall", "col": 0, "subcol": 2, "title": "Bad" }));
    assert!(oob.as_ref().is_err_and(|e| e.code == ErrorCode::BadInput));
    let oversized = "T".repeat(curvebook_doc::MAX_TITLE_BYTES + 1);
    assert!(s.execute("table.setSubcolumnTitles", json!({ "sheet_id": "nest-tall", "col": 0, "subcol": 0, "title": oversized })).is_err());

    fn nested_of<'a>(sess: &'a Session, id: &str) -> Result<&'a curvebook_doc::NestedTable, String> {
        match &sess.document().data_sheet(&SheetId::new(id)).ok_or_else(|| format!("missing {id}"))?.archetype {
            TableArchetype::Nested(nt) => Ok(nt),
            _ => Err(String::from("expected Nested")),
        }
    }
    let nt = nested_of(&s, "nest-tall")?;
    nt.validate().map_err(|e| e.to_string())?;
    assert_eq!(nt.groups[0].subcolumn_titles, vec!["Unit 1", "Shared Bio 2"]);
    assert_eq!((nt.groups[1].subcolumn_titles.len(), nt.groups[1].subcolumn_titles[1].as_str()), (2, "Shared Bio 2"));

    for (cmd, p) in [
        ("project.createCheckpoint", json!({ "name": "cp-nested" })),
        ("table.setSubcolumnTitles", json!({ "sheet_id": "nest-tall", "col": 0, "subcol": 0, "title": "Temp" })),
        ("project.restoreCheckpoint", json!({ "name": "cp-nested" })),
    ] {
        s.execute(cmd, p).map_err(|e| e.to_string())?;
    }
    assert_eq!(nested_of(&s, "nest-tall")?.groups[0].subcolumn_titles, vec!["Unit 1", "Shared Bio 2"]);

    s.execute("sheet.createData", json!({ "sheet_id": "nest-wide", "kind": "nested", "cols": 1, "rows": 2, "replicates": 4 }))
        .map_err(|e| e.to_string())?;
    s.execute("table.setSubcolumnTitles", json!({ "sheet_id": "nest-wide", "col": 0, "subcol": 3, "title": "Unit 4" })).map_err(|e| e.to_string())?;
    let nt_wide = nested_of(&s, "nest-wide")?;
    nt_wide.validate().map_err(|e| e.to_string())?;
    assert_eq!((nt_wide.groups[0].subcolumn_titles.len(), nt_wide.groups[0].subcolumn_titles[3].as_str()), (4, "Unit 4"));
    Ok(())
}

#[test]
fn mv_set_titles_rewrites_calculated_formulas_reevaluates_and_undoes_atomically() -> Result<(), String> {
    let mut s = Session::new();
    for (cmd, p) in [
        ("sheet.createData", json!({ "sheet_id": "mv-1", "kind": "multiple_variables", "cols": 3, "rows": 3 })),
        ("table.setTitles", json!({ "sheet_id": "mv-1", "titles": ["Dose", "Weight", "Ratio"] })),
        (
            "table.setCells",
            json!({
                "sheet_id": "mv-1",
                "edits": [
                    { "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }, { "row": 2, "col": 0, "value": 30.0 },
                    { "row": 0, "col": 1, "value": 2.0 }, { "row": 1, "col": 1, "value": 4.0 }, { "row": 2, "col": 1, "value": 5.0 },
                ]
            }),
        ),
        ("table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "col": 2, "formula": "[Dose] / [Weight]" })),
    ] {
        s.execute(cmd, p).map_err(|e| e.to_string())?;
    }

    fn mv_of(sess: &Session) -> Result<&curvebook_doc::MultipleVariablesTable, String> {
        match &sess.document().data_sheet(&SheetId::new("mv-1")).ok_or("missing mv-1")?.archetype {
            TableArchetype::MultipleVariables(mv) => Ok(mv),
            _ => Err(String::from("expected MultipleVariables")),
        }
    }

    let undo_before = s.undo_depth();
    s.execute("table.setTitles", json!({ "sheet_id": "mv-1", "col": 0, "title": "Dose (mg/kg)" })).map_err(|e| e.to_string())?;
    assert_eq!(s.undo_depth(), undo_before + 1);
    let mv = mv_of(&s)?;
    assert_eq!(mv.variables[0].title, "Dose (mg/kg)");
    assert_eq!(mv.variables[2].source, VariableSource::Calculated { formula: String::from("[Dose (mg/kg)] / [Weight]") });
    let vals: Vec<Option<f64>> = mv.variables[2].cells.iter().map(Cell::active_number).collect();
    assert_eq!(vals, vec![Some(5.0), Some(5.0), Some(6.0)]);

    s.execute("table.setCell", json!({ "sheet_id": "mv-1", "row": 0, "col": 0, "value": 14.0 })).map_err(|e| e.to_string())?;
    assert_eq!(mv_of(&s)?.variables[2].cells[0].active_number(), Some(7.0));

    s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
    s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
    let mv_u = mv_of(&s)?;
    assert_eq!(mv_u.variables[0].title, "Dose");
    assert_eq!(mv_u.variables[2].source, VariableSource::Calculated { formula: String::from("[Dose] / [Weight]") });
    assert_eq!(mv_u.variables[2].cells[0].active_number(), Some(5.0));
    Ok(())
}

#[test]
fn clear_cells_unlink_region_id_detaches_only_target_and_validates_before_mutating() -> Result<(), String> {
    let mut s = Session::new();
    for (cmd, p) in [
        ("sheet.createData", json!({ "sheet_id": "src-a", "kind": "column", "cols": 1, "rows": 2 })),
        ("sheet.createData", json!({ "sheet_id": "src-b", "kind": "column", "cols": 1, "rows": 2 })),
        ("table.setCells", json!({ "sheet_id": "src-a", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 11.0 }] })),
        ("table.setCells", json!({ "sheet_id": "src-b", "edits": [{ "row": 0, "col": 0, "value": 20.0 }, { "row": 1, "col": 0, "value": 21.0 }] })),
        ("sheet.createData", json!({ "sheet_id": "dst", "kind": "column", "cols": 2, "rows": 2 })),
        ("table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": "src-a", "anchor": { "row": 0, "col": 0 } })),
        ("table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": "src-b", "anchor": { "row": 0, "col": 1 } })),
    ] {
        s.execute(cmd, p).map_err(|e| e.to_string())?;
    }

    let region_ids: Vec<String> =
        s.document().data_sheet(&SheetId::new("dst")).ok_or("missing dst")?.linked_regions.iter().map(|r| r.id.clone()).collect();
    assert_eq!(region_ids.len(), 2);

    let missing_err = s
        .execute("table.clearCells", json!({ "sheet_id": "dst", "row": 0, "col": 0, "unlink": true, "region_id": "missing-region" }))
        .expect_err("unknown region_id must fail");
    assert_eq!(missing_err.code, ErrorCode::NotFound);
    let dst = s.document().data_sheet(&SheetId::new("dst")).ok_or("missing dst")?;
    assert_eq!(dst.linked_regions.len(), 2);
    assert_eq!(dst.cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number), Some(10.0));

    s.execute("table.clearCells", json!({ "sheet_id": "dst", "cells": [], "unlink": true, "region_id": region_ids[0] }))
        .map_err(|e| e.to_string())?;
    let dst = s.document().data_sheet(&SheetId::new("dst")).ok_or("missing dst")?;
    assert_eq!((dst.linked_regions.len(), dst.linked_regions[0].id.as_str()), (1, region_ids[1].as_str()));

    s.execute("table.clearCells", json!({ "sheet_id": "dst", "cells": [], "unlink": true })).map_err(|e| e.to_string())?;
    assert!(s.document().data_sheet(&SheetId::new("dst")).ok_or("missing dst")?.linked_regions.is_empty());
    Ok(())
}

#[test]
fn set_x_cells_clear_range_and_duplicate_column_support_undo() -> Result<(), String> {
    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "xy-1", "kind": "xy", "cols": 1, "rows": 4 })).map_err(|e| e.to_string())?;
    s.execute("table.setXCells", json!({ "sheet_id": "xy-1", "start_row": 0, "values": [1.0, 2.0, 3.0, 4.0] })).map_err(|e| e.to_string())?;
    s.execute(
        "table.setCells",
        json!({
            "sheet_id": "xy-1",
            "edits": [
                { "row": 0, "col": 0, "value": 10.0 },
                { "row": 1, "col": 0, "value": 20.0, "excluded": true },
                { "row": 2, "col": 0, "value": 30.0 }
            ]
        }),
    )
    .map_err(|e| e.to_string())?;

    // CB-423: compact clear_range clears X cells [1..=2] without dense null array
    s.execute("table.setXCells", json!({ "sheet_id": "xy-1", "clear_range": { "row_start": 1, "row_end": 2, "subcol_start": 0, "subcol_end": 0 } }))
        .map_err(|e| e.to_string())?;
    {
        let ds = s.document().data_sheet(&SheetId::new("xy-1")).ok_or("missing xy-1")?;
        assert_eq!(ds.x_or_time_cell(0, 0).and_then(Cell::active_number), Some(1.0));
        assert!(ds.x_or_time_cell(1, 0).is_some_and(Cell::is_empty));
        assert!(ds.x_or_time_cell(2, 0).is_some_and(Cell::is_empty));
        assert_eq!(ds.x_or_time_cell(3, 0).and_then(Cell::active_number), Some(4.0));
    }
    s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
    assert_eq!(s.document().data_sheet(&SheetId::new("xy-1")).ok_or("missing xy-1")?.x_or_time_cell(1, 0).and_then(Cell::active_number), Some(2.0));

    // CB-423: table.duplicateColumn clones values, exclusions, and titles in one undoable command
    s.execute("table.duplicateColumn", json!({ "sheet_id": "xy-1", "col": 0, "title": "Group A (Copy)" })).map_err(|e| e.to_string())?;
    {
        let ds = s.document().data_sheet(&SheetId::new("xy-1")).ok_or("missing xy-1")?;
        assert_eq!(ds.archetype.column_count(), 2);
        assert_eq!(ds.cell(CellCoord::new(0, 1, 0)).and_then(Cell::active_number), Some(10.0));
        let c1 = ds.cell(CellCoord::new(1, 1, 0)).ok_or("missing c1")?;
        assert_eq!(c1.value, curvebook_doc::CellValue::Number(20.0));
        assert!(c1.excluded);
        assert_eq!(ds.cell(CellCoord::new(2, 1, 0)).and_then(Cell::active_number), Some(30.0));
    }
    s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
    assert_eq!(s.document().data_sheet(&SheetId::new("xy-1")).ok_or("missing xy-1")?.archetype.column_count(), 1);
    Ok(())
}

#[test]
fn wave13_table_fast_pivot_undo_csv_replace_unicode_and_calc_shadow() -> Result<(), String> {
    // `table.importCsv` with `replace: true` + `archetype: "grouped"` on an existing XY sheet uses `effective_kind`.
    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "t-csv", "kind": "xy", "cols": 1, "rows": 2 })).map_err(|e| e.to_string())?;
    s.execute(
        "table.importCsv",
        json!({
            "sheet_id": "t-csv",
            "replace": true,
            "archetype": "grouped",
            "replicates": 2,
            "csv": "Row,A1,A2,B1,B2\nR1,1,2,3,4\nR2,5,6,7,8\n"
        }),
    )
    .map_err(|e| e.to_string())?;
    assert_eq!(s.document().data_sheet(&SheetId::new("t-csv")).ok_or("missing t-csv")?.kind(), curvebook_doc::TableKind::Grouped);

    // Unicode case-insensitive column-header lookups in `table.importTidyLong` and `table.sortRows`.
    s.execute(
        "table.importTidyLong",
        json!({
            "sheet_id": "t-uni",
            "title": "Unicode Tidy",
            "target_kind": "column",
            "csv": "Änderung,Échantillon\nGruppeA,1.5\nGruppeB,2.5\n",
            "mapping": { "group_col": "änderung", "value_col": "échantillon" }
        }),
    )
    .map_err(|e| e.to_string())?;
    assert!(s.document().data_sheet(&SheetId::new("t-uni")).is_some());

    s.execute("sheet.createData", json!({ "sheet_id": "mv-u", "kind": "multiple_variables", "cols": 2, "rows": 3 })).map_err(|e| e.to_string())?;
    s.execute("table.setTitles", json!({ "sheet_id": "mv-u", "titles": ["Änderung", "Öl"] })).map_err(|e| e.to_string())?;
    s.execute(
        "table.setCells",
        json!({
            "sheet_id": "mv-u",
            "edits": [
                { "row": 0, "col": 0, "value": 30.0 },
                { "row": 1, "col": 0, "value": 10.0 },
                { "row": 2, "col": 0, "value": 20.0 }
            ]
        }),
    )
    .map_err(|e| e.to_string())?;
    assert_eq!(crate::cmd::table::titles::resolve_mv_role_title_index(&[String::from("Änderung"), String::from("Öl")], "änderung"), Some(0));
    s.execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-u", "col": 1, "formula": "[Änderung] * 2" })).map_err(|e| e.to_string())?;
    s.execute("table.sortRows", json!({ "sheet_id": "mv-u", "by": "column", "col": 1, "direction": "asc" })).map_err(|e| e.to_string())?;
    {
        let ds = s.document().data_sheet(&SheetId::new("mv-u")).ok_or("missing mv-u")?;
        assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number), Some(10.0));
        assert_eq!(ds.cell(CellCoord::new(0, 1, 0)).and_then(Cell::active_number), Some(20.0));
    }

    // creating a new calculated variable whose title shadows an existing `[A]` default-letter formula reference fails with Conflict.
    s.execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-u", "col": 1, "formula": "[A] * 2" })).map_err(|e| e.to_string())?;
    let shadow_err = s.execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-u", "title": "A", "formula": "1 + 1" })).unwrap_err();
    assert_eq!(shadow_err.code, curvebook_doc::ErrorCode::Conflict);

    // interior `table.insertColumn` shifts `spec.comparisons` and `GraphAnnotation::ModelEquation::data_set_index`.
    s.execute("sheet.createData", json!({ "sheet_id": "col-cmp", "kind": "column", "cols": 2, "rows": 3 })).map_err(|e| e.to_string())?;
    s.execute(
        "table.setCells",
        json!({
            "sheet_id": "col-cmp",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 2, "col": 0, "value": 3.0 },
                { "row": 0, "col": 1, "value": 10.0 }, { "row": 1, "col": 1, "value": 11.0 }, { "row": 2, "col": 1, "value": 12.0 }
            ]
        }),
    )
    .map_err(|e| e.to_string())?;
    s.execute("stats.run", json!({ "sheet_id": "res-cmp", "source_sheet_id": "col-cmp", "kind": "unpaired_t" })).map_err(|e| e.to_string())?;
    s.execute("graph.create", json!({ "sheet_id": "g-cmp", "data_sheet_id": "col-cmp" })).map_err(|e| e.to_string())?;
    {
        let mut doc = s.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("g-cmp")).ok_or("missing g-cmp")?;
        gs.spec.comparisons.push(curvebook_doc::PairwiseBracketSpec {
            result_sheet_id: SheetId::new("res-cmp"),
            group_a: 0,
            group_b: 1,
            style: curvebook_doc::BracketStyle::Square,
            label_mode: curvebook_doc::BracketLabelMode::SummaryStars,
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 9.0,
            bracket_step_pt: Some(12.0),
            cells: None,
        });
        gs.spec.annotations.push(curvebook_doc::GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("res-cmp"),
            data_set_index: 1,
            mode: curvebook_doc::EquationDisplayMode::Symbolic,
            bounds_pt: curvebook_doc::RectPt::new(10.0, 10.0, 80.0, 20.0),
            font_size_pt: 10.0,
            bordered: false,
        });
        s = Session::from_document(doc);
    }
    s.execute("table.insertColumn", json!({ "sheet_id": "col-cmp", "at_col": 0, "title": "Inserted" })).map_err(|e| e.to_string())?;
    let g_after = s.document().graph_sheet(&SheetId::new("g-cmp")).ok_or("missing g-cmp after")?;
    assert_eq!(g_after.spec.comparisons[0].group_a, 1);
    assert_eq!(g_after.spec.comparisons[0].group_b, 2);
    match &g_after.spec.annotations[0] {
        curvebook_doc::GraphAnnotation::ModelEquation { data_set_index, .. } => assert_eq!(*data_set_index, 2),
        other => return Err(format!("expected ModelEquation, got {other:?}")),
    }

    // fast `table.setCell` skips fast path when a downstream pivot `SelectAndTransform` can remap `doc.graph_sheets`, so undo restores graph bindings.
    let mut sp = Session::new();
    sp.execute("sheet.createData", json!({ "sheet_id": "mv-piv", "kind": "multiple_variables", "cols": 2, "rows": 4 })).map_err(|e| e.to_string())?;
    sp.execute("table.setTitles", json!({ "sheet_id": "mv-piv", "titles": ["Group", "Val"] })).map_err(|e| e.to_string())?;
    sp.execute(
        "table.setCells",
        json!({
            "sheet_id": "mv-piv",
            "edits": [
                { "row": 0, "col": 0, "value": "Beta" }, { "row": 0, "col": 1, "value": 1.0 },
                { "row": 1, "col": 0, "value": "Beta" }, { "row": 1, "col": 1, "value": 2.0 },
                { "row": 2, "col": 0, "value": "Gamma" }, { "row": 2, "col": 1, "value": 3.0 },
                { "row": 3, "col": 0, "value": "Gamma" }, { "row": 3, "col": 1, "value": 4.0 }
            ]
        }),
    )
    .map_err(|e| e.to_string())?;
    sp.execute(
        "transform.run",
        json!({
            "sheet_id": "piv-res",
            "source_sheet_id": "mv-piv",
            "kind": "select_and_transform",
            "target_archetype": "Column",
            "roles": { "group": "Group", "response": "Val" }
        }),
    )
    .map_err(|e| e.to_string())?;
    sp.execute("graph.create", json!({ "sheet_id": "g-piv", "data_sheet_id": "piv-res" })).map_err(|e| e.to_string())?;
    let series_before: Vec<usize> =
        sp.document().graph_sheet(&SheetId::new("g-piv")).ok_or("g-piv")?.spec.series.iter().map(|s| s.data_set_index).collect();
    // Single-cell edit introduces "Alpha" which sorts ahead of "Beta" & "Gamma", remapping graph series indices.
    sp.execute("table.setCell", json!({ "sheet_id": "mv-piv", "row": 0, "col": 0, "value": "Alpha" })).map_err(|e| e.to_string())?;
    sp.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
    let series_undone: Vec<usize> =
        sp.document().graph_sheet(&SheetId::new("g-piv")).ok_or("g-piv undo")?.spec.series.iter().map(|s| s.data_set_index).collect();
    assert_eq!(series_undone, series_before, "undo after pivot-reordering table.setCell must restore graph series indices");
    Ok(())
}

#[test]
fn archetype_conversion_preserves_or_fails_dependents_and_xy_bland_altman_remaps() -> Result<(), String> {
    // 1. XY -> MultipleVariables: multi-Y linear regression fails clearly instead of regressing Delta on Bravo;
    // single-Y linear regression and multi-Y nonlinear regression preserve exact slopes on X.
    let mut s_xy = Session::new();
    s_xy.execute("sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 4, "rows": 6 })).map_err(|e| e.to_string())?;
    s_xy.execute("table.setGroupTitles", json!({ "sheet_id": "xy", "titles": ["Alfa", "Bravo", "Carla", "Delta"] })).map_err(|e| e.to_string())?;
    s_xy.execute("table.setXCells", json!({ "sheet_id": "xy", "start_row": 0, "values": [1.0, 2.0, 3.0, 4.0, 5.0, 6.0] }))
        .map_err(|e| e.to_string())?;
    let mut edits = Vec::new();
    for r in 0..6 {
        let x = (r + 1) as f64;
        edits.push(json!({ "row": r, "col": 0, "value": 10.0 + 0.5 * x }));
        edits.push(json!({ "row": r, "col": 1, "value": 3.0 + 1.66 * x }));
        edits.push(json!({ "row": r, "col": 2, "value": 8.0 + 0.25 * x }));
        edits.push(json!({ "row": r, "col": 3, "value": 2.0 + 1.35 * x }));
    }
    s_xy.execute("table.setCells", json!({ "sheet_id": "xy", "edits": edits })).map_err(|e| e.to_string())?;
    s_xy.execute("fit.run", json!({ "sheet_id": "lin-two", "source_sheet_id": "xy", "kind": "linear", "selected_data_sets": [1, 3] }))
        .map_err(|e| e.to_string())?;
    s_xy.execute("fit.run", json!({ "sheet_id": "lin-one", "source_sheet_id": "xy", "kind": "linear", "selected_data_sets": [1] }))
        .map_err(|e| e.to_string())?;
    s_xy.execute("stats.run", json!({ "sheet_id": "anc", "source_sheet_id": "xy", "kind": "ancova" })).map_err(|e| e.to_string())?;
    s_xy.execute("fit.run", json!({ "sheet_id": "nl-two", "source_sheet_id": "xy", "kind": "straight_line", "selected_data_sets": [1, 3] }))
        .map_err(|e| e.to_string())?;
    s_xy.execute("table.convertArchetype", json!({ "sheet_id": "xy", "target_kind": "MultipleVariables", "allow_lossy": true }))
        .map_err(|e| e.to_string())?;

    assert!(
        matches!(s_xy.document().result_sheet(&SheetId::new("lin-two")).unwrap().status, curvebook_doc::ResultStatus::Failed { ref message, .. } if message.contains("MultipleVariables")),
        "multi-Y XY linear regression must fail cleanly on XY -> MV"
    );
    assert!(
        matches!(s_xy.document().result_sheet(&SheetId::new("anc")).unwrap().status, curvebook_doc::ResultStatus::Failed { ref message, .. } if message.contains("MultipleVariables")),
        "wide XY ANCOVA must fail cleanly on XY -> MV"
    );
    let lin_one = s_xy.document().result_sheet(&SheetId::new("lin-one")).unwrap();
    assert_eq!(lin_one.status, curvebook_doc::ResultStatus::UpToDate);
    assert!((lin_one.lookup_scalar("Slope", Some(0)).unwrap() - 1.66).abs() < 1e-6);
    let nl_two = s_xy.document().result_sheet(&SheetId::new("nl-two")).unwrap();
    assert_eq!(nl_two.status, curvebook_doc::ResultStatus::UpToDate);
    assert!((nl_two.lookup_scalar("Slope", Some(0)).unwrap() - 1.66).abs() < 1e-6);
    assert!((nl_two.lookup_scalar("Slope", Some(1)).unwrap() - 1.35).abs() < 1e-6);

    // 2. Column -> XY: ANOVA on a SelectAndTransform subset keeps Bravo as control (not Echo) even though SelectAndTransform prepends X.
    let mut s_col = Session::new();
    s_col.execute("sheet.createData", json!({ "sheet_id": "d", "kind": "column", "cols": 5, "rows": 5 })).map_err(|e| e.to_string())?;
    s_col
        .execute("table.setGroupTitles", json!({ "sheet_id": "d", "titles": ["Alfa", "Bravo", "Carla", "Delta", "Echo"] }))
        .map_err(|e| e.to_string())?;
    let mut c_edits = Vec::new();
    for r in 0..5 {
        for c in 0..5 {
            c_edits.push(json!({ "row": r, "col": c, "value": 10.0 + c as f64 * 5.0 + r as f64 * 0.4 + ((r * 7 + c * 3) % 5) as f64 * 0.1 }));
        }
    }
    s_col.execute("table.setCells", json!({ "sheet_id": "d", "edits": c_edits })).map_err(|e| e.to_string())?;
    s_col
        .execute(
            "transform.run",
            json!({ "sheet_id": "part", "source_sheet_id": "d", "kind": "select_and_transform", "target_archetype": "Column", "selected_data_sets": [4, 1, 3] }),
        )
        .map_err(|e| e.to_string())?;
    s_col
        .execute(
            "stats.run",
            json!({ "sheet_id": "part-ctrl", "source_sheet_id": "part", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
        )
        .map_err(|e| e.to_string())?;
    s_col.execute("stats.run", json!({ "sheet_id": "direct-t", "source_sheet_id": "d", "kind": "unpaired_t" })).map_err(|e| e.to_string())?;
    s_col
        .execute("stats.run", json!({ "sheet_id": "direct-anova", "source_sheet_id": "d", "kind": "one_way_anova", "multiplicity": "tukey" }))
        .map_err(|e| e.to_string())?;
    let pairs_before: Vec<(String, String, f64)> = s_col
        .document()
        .result_sheet(&SheetId::new("part-ctrl"))
        .unwrap()
        .pairwise_comparisons
        .iter()
        .map(|p| (p.label_a.clone(), p.label_b.clone(), p.raw_p_or_q))
        .collect();
    assert_eq!(pairs_before.len(), 2, "pre-convert part-ctrl must compare Echo and Delta vs Bravo: {pairs_before:?}");
    assert!(pairs_before.iter().all(|(_, b, _)| b == "Bravo"), "pre-convert control must be Bravo: {pairs_before:?}");

    s_col.execute("table.convertArchetype", json!({ "sheet_id": "d", "target_kind": "XY", "allow_lossy": true })).map_err(|e| e.to_string())?;
    let part_ctrl_after = s_col.document().result_sheet(&SheetId::new("part-ctrl")).unwrap();
    assert_eq!(part_ctrl_after.status, curvebook_doc::ResultStatus::UpToDate);
    assert_eq!(part_ctrl_after.analysis.selected_data_sets, vec![1, 2, 3], "part-ctrl must exclude prepended X column Alfa");
    let pairs_after: Vec<(String, String, f64)> =
        part_ctrl_after.pairwise_comparisons.iter().map(|p| (p.label_a.clone(), p.label_b.clone(), p.raw_p_or_q)).collect();
    assert_eq!(pairs_after.len(), 2, "post-convert part-ctrl must still compare only Echo and Delta vs Bravo: {pairs_after:?}");
    for (b, a) in pairs_before.iter().zip(pairs_after.iter()) {
        assert_eq!((&a.0, &a.1), (&b.0, &b.1), "compared groups/control must stay identical");
        assert!((a.2 - b.2).abs() < 1e-12, "adjusted P must stay identical");
    }
    assert!(
        matches!(s_col.document().result_sheet(&SheetId::new("direct-t")).unwrap().status, curvebook_doc::ResultStatus::Failed { .. }),
        "unselected t-test including col 0 (moved to X) must fail cleanly on Column -> XY"
    );
    assert!(
        matches!(s_col.document().result_sheet(&SheetId::new("direct-anova")).unwrap().status, curvebook_doc::ResultStatus::Failed { .. }),
        "unselected one-way ANOVA including col 0 (moved to X) must fail cleanly on Column -> XY"
    );
    Ok(())
}

#[test]
fn xy_to_column_excludes_injected_x_and_xy_bland_altman_remaps() -> Result<(), String> {
    // 1. XY -> Column: unselected DescriptiveStats on Y0..Y1 excludes the newly injected X column.
    let mut s_xy2 = Session::new();
    s_xy2.execute("sheet.createData", json!({ "sheet_id": "xy2", "kind": "xy", "cols": 2, "rows": 5 })).map_err(|e| e.to_string())?;
    s_xy2.execute("table.setGroupTitles", json!({ "sheet_id": "xy2", "titles": ["Alfa", "Bravo"] })).map_err(|e| e.to_string())?;
    s_xy2.execute("table.setXCells", json!({ "sheet_id": "xy2", "start_row": 0, "values": [1.0, 2.0, 3.0, 4.0, 5.0] })).map_err(|e| e.to_string())?;
    let xy2_edits: Vec<_> = (0..5)
        .flat_map(|r| [json!({ "row": r, "col": 0, "value": 10.0 + r as f64 }), json!({ "row": r, "col": 1, "value": 25.0 + r as f64 * 1.5 })])
        .collect();
    s_xy2.execute("table.setCells", json!({ "sheet_id": "xy2", "edits": xy2_edits })).map_err(|e| e.to_string())?;
    s_xy2.execute("stats.run", json!({ "sheet_id": "xy-desc", "source_sheet_id": "xy2", "kind": "descriptive_stats" })).map_err(|e| e.to_string())?;
    let mean_alfa_before = s_xy2.document().result_sheet(&SheetId::new("xy-desc")).unwrap().lookup_scalar("Mean", Some(0)).unwrap();
    let mean_bravo_before = s_xy2.document().result_sheet(&SheetId::new("xy-desc")).unwrap().lookup_scalar("Mean", Some(1)).unwrap();
    s_xy2.execute("table.convertArchetype", json!({ "sheet_id": "xy2", "target_kind": "Column", "allow_lossy": true })).map_err(|e| e.to_string())?;
    let xy_desc_after = s_xy2.document().result_sheet(&SheetId::new("xy-desc")).unwrap();
    assert_eq!(xy_desc_after.status, curvebook_doc::ResultStatus::UpToDate);
    assert_eq!(xy_desc_after.analysis.selected_data_sets, vec![1, 2]);
    assert!(xy_desc_after.lookup_scalar("Mean", Some(0)).is_none(), "injected X column must not be added to descriptive stats");
    assert!((xy_desc_after.lookup_scalar("Mean", Some(1)).unwrap() - mean_alfa_before).abs() < 1e-12);
    assert!((xy_desc_after.lookup_scalar("Mean", Some(2)).unwrap() - mean_bravo_before).abs() < 1e-12);

    // 2. F5: XY Bland-Altman X vs Y survives inserting and deleting a column before that Y column.
    let mut s_ba = Session::new();
    s_ba.execute("sheet.createData", json!({ "sheet_id": "xy1", "kind": "xy", "cols": 1, "rows": 5 })).map_err(|e| e.to_string())?;
    s_ba.execute("table.setXCells", json!({ "sheet_id": "xy1", "start_row": 0, "values": [1.0, 2.0, 3.0, 4.0, 5.0] })).map_err(|e| e.to_string())?;
    let y_edits: Vec<_> = (0..5).map(|r| json!({ "row": r, "col": 0, "value": (r + 1) as f64 + 3.0 + (r % 2) as f64 * 0.2 })).collect();
    s_ba.execute("table.setCells", json!({ "sheet_id": "xy1", "edits": y_edits })).map_err(|e| e.to_string())?;
    s_ba.execute("stats.run", json!({ "sheet_id": "ba", "source_sheet_id": "xy1", "kind": "bland_altman" })).map_err(|e| e.to_string())?;
    let bias_before = s_ba.document().result_sheet(&SheetId::new("ba")).unwrap().lookup_scalar("Bias", None).unwrap();
    s_ba.execute("table.insertColumn", json!({ "sheet_id": "xy1", "at_col": 0, "title": "Inserted" })).map_err(|e| e.to_string())?;
    let ba_after_ins = s_ba.document().result_sheet(&SheetId::new("ba")).unwrap();
    assert_eq!(ba_after_ins.status, curvebook_doc::ResultStatus::UpToDate);
    assert!((ba_after_ins.lookup_scalar("Bias", None).unwrap() - bias_before).abs() < 1e-12);
    if let curvebook_doc::AnalysisKind::BlandAltman(spec) = &ba_after_ins.analysis.kind {
        assert_eq!((spec.xy_compare_x_vs_y, spec.xy_y_column), (Some(true), Some(1)));
    } else {
        return Err(String::from("expected BlandAltman"));
    }
    s_ba.execute("table.deleteColumns", json!({ "sheet_id": "xy1", "cols": [0] })).map_err(|e| e.to_string())?;
    let ba_after_del = s_ba.document().result_sheet(&SheetId::new("ba")).unwrap();
    assert_eq!(ba_after_del.status, curvebook_doc::ResultStatus::UpToDate);
    assert!((ba_after_del.lookup_scalar("Bias", None).unwrap() - bias_before).abs() < 1e-12);
    Ok(())
}

#[test]
fn verifier_regressions_delete_ba_poison_broken_dependents_and_mv_xy_subset() -> Result<(), String> {
    // Blocking #1: deleting targeted xy_y_column when col 0 has numeric data keeps Bland-Altman Failed even after a cell edit.
    let mut s1 = Session::new();
    s1.execute("sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 3, "rows": 5 })).map_err(|e| e.to_string())?;
    s1.execute("table.setXCells", json!({ "sheet_id": "xy", "start_row": 0, "values": [1.0, 2.0, 3.0, 4.0, 5.0] })).map_err(|e| e.to_string())?;
    let e1: Vec<_> = (0..5).flat_map(|r| (0..3).map(move |c| json!({ "row": r, "col": c, "value": 10.0 * (c + 1) as f64 + r as f64 }))).collect();
    s1.execute("table.setCells", json!({ "sheet_id": "xy", "edits": e1 })).map_err(|e| e.to_string())?;
    s1.execute(
        "stats.run",
        json!({ "sheet_id": "ba-c", "source_sheet_id": "xy", "kind": "bland_altman", "xy_compare_x_vs_y": true, "xy_y_column": 2 }),
    )
    .map_err(|e| e.to_string())?;
    s1.execute("table.deleteColumns", json!({ "sheet_id": "xy", "cols": [2] })).map_err(|e| e.to_string())?;
    assert!(matches!(s1.document().result_sheet(&SheetId::new("ba-c")).unwrap().status, curvebook_doc::ResultStatus::Failed { .. }));
    s1.execute("table.setCell", json!({ "sheet_id": "xy", "row": 0, "col": 0, "value": 11.5 })).map_err(|e| e.to_string())?;
    assert!(
        matches!(s1.document().result_sheet(&SheetId::new("ba-c")).unwrap().status, curvebook_doc::ResultStatus::Failed { .. }),
        "deleted xy_y_column must not silently revive onto surviving col 0"
    );

    // Blocking #2: broken Column -> XY Bland-Altman & OneWayAnova on unmappable Transpose stay Failed after a later cell edit.
    let mut s2 = Session::new();
    s2.execute("sheet.createData", json!({ "sheet_id": "c", "kind": "column", "cols": 3, "rows": 4 })).map_err(|e| e.to_string())?;
    let e2: Vec<_> = (0..4).flat_map(|r| (0..3).map(move |c| json!({ "row": r, "col": c, "value": (c + 1) as f64 * 5.0 + r as f64 }))).collect();
    s2.execute("table.setCells", json!({ "sheet_id": "c", "edits": e2 })).map_err(|e| e.to_string())?;
    s2.execute("stats.run", json!({ "sheet_id": "ba-ref", "source_sheet_id": "c", "kind": "bland_altman", "column_a": 1, "column_b": 0 }))
        .map_err(|e| e.to_string())?;
    s2.execute("transform.run", json!({ "sheet_id": "tr", "source_sheet_id": "c", "kind": "transpose" })).map_err(|e| e.to_string())?;
    s2.execute("stats.run", json!({ "sheet_id": "tr-anova", "source_sheet_id": "tr", "kind": "one_way_anova", "multiplicity": "tukey" }))
        .map_err(|e| e.to_string())?;
    s2.execute("table.convertArchetype", json!({ "sheet_id": "c", "target_kind": "XY", "allow_lossy": true })).map_err(|e| e.to_string())?;
    assert!(matches!(s2.document().result_sheet(&SheetId::new("ba-ref")).unwrap().status, curvebook_doc::ResultStatus::Failed { .. }));
    assert!(matches!(s2.document().result_sheet(&SheetId::new("tr-anova")).unwrap().status, curvebook_doc::ResultStatus::Failed { .. }));
    s2.execute("table.setCell", json!({ "sheet_id": "c", "row": 0, "col": 0, "value": 99.0 })).map_err(|e| e.to_string())?;
    assert!(
        matches!(s2.document().result_sheet(&SheetId::new("ba-ref")).unwrap().status, curvebook_doc::ResultStatus::Failed { .. }),
        "broken Bland-Altman must stay Failed after subsequent cell edit"
    );
    assert!(
        matches!(s2.document().result_sheet(&SheetId::new("tr-anova")).unwrap().status, curvebook_doc::ResultStatus::Failed { .. }),
        "broken analysis downstream of unmappable Transpose must stay Failed after subsequent cell edit"
    );

    // M4: multi-Y MV -> XY nonlinear regression preserves curve-index subset in selected_data_sets.
    let mut s3 = Session::new();
    s3.execute(
        "table.importCsv",
        json!({ "sheet_id": "mv", "archetype": "multiple_variables", "csv": "X,Y1,Y2\n1,3,12\n2,5,22\n3,7,32\n4,9,42\n5,11,52\n" }),
    )
    .map_err(|e| e.to_string())?;
    s3.execute(
        "fit.run",
        json!({ "sheet_id": "nl", "source_sheet_id": "mv", "kind": "straight_line", "mv_x_columns": [0], "mv_y_columns": [1, 2], "selected_data_sets": [1] }),
    )
    .map_err(|e| e.to_string())?;
    let nl_before = s3.document().result_sheet(&SheetId::new("nl")).unwrap();
    let slope_before = nl_before.lookup_scalar("Slope", Some(1)).unwrap();
    assert!((slope_before - 10.0).abs() < 1e-6);
    s3.execute("table.convertArchetype", json!({ "sheet_id": "mv", "target_kind": "XY", "allow_lossy": true })).map_err(|e| e.to_string())?;
    let nl_after = s3.document().result_sheet(&SheetId::new("nl")).unwrap();
    assert_eq!(nl_after.status, curvebook_doc::ResultStatus::UpToDate);
    assert_eq!(nl_after.analysis.selected_data_sets, vec![1], "only Y2 (curve 1 -> XY col 1) must stay selected");
    assert!(nl_after.lookup_scalar("Slope", Some(0)).is_none(), "unselected Y1 must not be fitted after MV -> XY");
    assert!((nl_after.lookup_scalar("Slope", Some(1)).unwrap() - slope_before).abs() < 1e-6);
    Ok(())
}

#[test]
fn set_study_design_propagates_to_new_analyses_only_handles_rename_insert_delete_and_undo() -> Result<(), String> {
    use curvebook_doc::{AnalysisKind, StudyDeclaration, StudyNormalizationBasis, StudyRoleSlot, StudySourceRef};

    let mut s = Session::new();
    s.execute(
        "sheet.createData",
        json!({
            "sheet_id": "mv-sd",
            "kind": "multiple_variables",
            "cols": 4,
            "rows": 4,
            "variables": [
                { "title": "Group", "role": "categorical" },
                { "title": "Day", "role": "categorical" },
                { "title": "Culture", "role": "categorical" },
                { "title": "Response", "role": "continuous" }
            ]
        }),
    )
    .map_err(|e| e.to_string())?;
    for (r, (g, d, c, y)) in
        [("Ctrl", "D1", "C1", 10.0), ("Ctrl", "D2", "C2", 12.0), ("Drug", "D1", "C3", 20.0), ("Drug", "D2", "C4", 22.0)].into_iter().enumerate()
    {
        s.execute(
            "table.setCells",
            json!({
                "sheet_id": "mv-sd",
                "edits": [
                    { "row": r, "col": 0, "value": g },
                    { "row": r, "col": 1, "value": d },
                    { "row": r, "col": 2, "value": c },
                    { "row": r, "col": 3, "value": y }
                ]
            }),
        )
        .map_err(|e| e.to_string())?;
    }

    // Create an existing analysis BEFORE setting study_design.
    s.execute(
        "stats.run",
        json!({
            "sheet_id": "res-existing",
            "source_sheet_id": "mv-sd",
            "kind": "unpaired_t",
            "mv_group_column": 1,
            "mv_response_column": 3
        }),
    )
    .map_err(|e| e.to_string())?;

    // Set study_design (allocation = col 0, block = col 1, parent = col 2, units = "%", reference = level "Ctrl").
    let decl = StudyDeclaration {
        allocation: Some(StudySourceRef::Column { col: 0 }),
        block: Some(StudySourceRef::Column { col: 1 }),
        parent: Some(StudySourceRef::Column { col: 2 }),
        independent_unit: Some(StudySourceRef::Column { col: 2 }),
        quantity_label: Some(String::from("Response")),
        units: Some(String::from("%")),
        reference_group: Some(StudySourceRef::Level { col: 0, level_index: Some(0), label: Some(String::from("Ctrl")) }),
        normalization_basis: Some(StudyNormalizationBasis::Reference {
            source: StudySourceRef::Level { col: 0, level_index: Some(0), label: Some(String::from("Ctrl")) },
        }),
    };
    let out = s.execute("table.setStudyDesign", json!({ "sheet_id": "mv-sd", "study_design": decl })).map_err(|e| e.to_string())?;
    assert_eq!(out.payload["recalculated_sheets"], json!(0));
    assert_eq!(out.payload["conflicts"], json!([]));

    // Existing analysis MUST NOT be rewritten.
    let existing = s.document().result_sheet(&SheetId::new("res-existing")).ok_or("missing res-existing")?;
    assert!(matches!(&existing.analysis.kind, AnalysisKind::TwoGroupComparison(tg) if tg.mv_group_column == Some(1)));

    // New analysis without explicit `mv_group_column` copies compatible default (col 0).
    s.execute(
        "stats.run",
        json!({
            "sheet_id": "res-new",
            "source_sheet_id": "mv-sd",
            "kind": "unpaired_t",
            "mv_response_column": 3
        }),
    )
    .map_err(|e| e.to_string())?;
    let new_res = s.document().result_sheet(&SheetId::new("res-new")).ok_or("missing res-new")?;
    assert!(matches!(&new_res.analysis.kind, AnalysisKind::TwoGroupComparison(tg) if tg.mv_group_column == Some(0)));

    // Renaming column title keeps stable column-index binding unchanged; recoding level updates Level::label.
    s.execute("table.setTitles", json!({ "sheet_id": "mv-sd", "titles": ["Arm", "Day", "Culture", "Response"] })).map_err(|e| e.to_string())?;
    s.execute("table.recodeLevels", json!({ "sheet_id": "mv-sd", "col": 0, "mappings": { "Ctrl": "Vehicle" } })).map_err(|e| e.to_string())?;
    {
        let sd = s.document().data_sheet(&SheetId::new("mv-sd")).and_then(|d| d.study_design.as_ref()).ok_or("missing study_design")?;
        assert_eq!(sd.allocation, Some(StudySourceRef::Column { col: 0 }));
        assert_eq!(sd.reference_group, Some(StudySourceRef::Level { col: 0, level_index: Some(0), label: Some(String::from("Vehicle")) }));
    }

    // Inserting a column at index 0 shifts all bound column indices right by 1 without creating conflicts.
    s.execute("table.insertColumn", json!({ "sheet_id": "mv-sd", "at_col": 0, "title": "Note" })).map_err(|e| e.to_string())?;
    {
        let sd = s.document().data_sheet(&SheetId::new("mv-sd")).and_then(|d| d.study_design.as_ref()).ok_or("missing study_design")?;
        assert_eq!(sd.allocation, Some(StudySourceRef::Column { col: 1 }));
        assert_eq!(sd.block, Some(StudySourceRef::Column { col: 2 }));
        assert!(sd.conflicts(5).is_empty());
    }

    // Deleting bound block column (now col 2) flags a Broken conflict instead of rebinding silently.
    s.execute("table.deleteColumns", json!({ "sheet_id": "mv-sd", "cols": [2] })).map_err(|e| e.to_string())?;
    {
        let sd = s.document().data_sheet(&SheetId::new("mv-sd")).and_then(|d| d.study_design.as_ref()).ok_or("missing study_design")?;
        let conflicts = sd.conflicts(4);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].slot, StudyRoleSlot::Block);
        assert!(matches!(sd.block, Some(StudySourceRef::Broken { previous_col: Some(2), .. })));
    }

    // Undo of `table.setStudyDesign` restores previous declaration cleanly.
    s.execute("table.setStudyDesign", json!({ "sheet_id": "mv-sd", "study_design": null })).map_err(|e| e.to_string())?;
    assert!(s.document().data_sheet(&SheetId::new("mv-sd")).and_then(|d| d.study_design.as_ref()).is_none());
    s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
    assert!(s.document().data_sheet(&SheetId::new("mv-sd")).and_then(|d| d.study_design.as_ref()).is_some());
    Ok(())
}

#[test]
fn set_calculated_variable_guards_nonempty_entered_data_and_preserves_replay() -> Result<(), String> {
    use curvebook_doc::{CellValue, VariableSource};

    let mut s = Session::new();
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "mv-guard", "kind": "multiple_variables", "cols": 4, "rows": 3, "variables": ["Dose", "Manual", "ExclOnly", "Empty"] }),
    )
    .map_err(|e| e.to_string())?;
    s.execute(
        "table.setCells",
        json!({
            "sheet_id": "mv-guard",
            "edits": [
                { "row": 0, "col": 0, "value": 10.0 },
                { "row": 1, "col": 0, "value": 20.0 },
                { "row": 2, "col": 0, "value": 30.0 },
                { "row": 0, "col": 1, "value": 99.0 },
                { "row": 1, "col": 1, "value": "manual-note" },
                { "row": 0, "col": 2, "value": 5.0 }
            ]
        }),
    )
    .map_err(|e| e.to_string())?;
    s.execute(
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "mv-guard", "row": 0, "col": 1, "reason_tag": "outlier", "note": "outlier check" }),
    )
    .map_err(|e| e.to_string())?;
    s.execute("table.excludeCells", json!({ "sheet_id": "mv-guard", "row": 0, "col": 2, "excluded": true })).map_err(|e| e.to_string())?;

    // 1. Refuse by `col` index on nonempty Entered column (active + excluded entries counted).
    let err_idx = s
        .execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-guard", "col": 1, "formula": "[Dose] * 2" }))
        .expect_err("must refuse overwriting entered cells by index");
    assert_eq!(err_idx.code, curvebook_doc::ErrorCode::Conflict);
    assert!(err_idx.message.contains("Manual") && err_idx.message.contains("2"), "unexpected message: {}", err_idx.message);
    assert_eq!(err_idx.details.as_ref().and_then(|d| d.get("entered_cell_count")).and_then(|v| v.as_u64()), Some(2));

    // 2. Refuse by matching `title` (when `col` is omitted).
    let err_title = s
        .execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-guard", "title": "Manual", "formula": "[Dose] * 2" }))
        .expect_err("must refuse overwriting entered cells by matching title");
    assert_eq!(err_title.code, curvebook_doc::ErrorCode::Conflict);
    assert!(err_title.message.contains("Manual"));

    // 3. Refuse when the only entry is an excluded cell.
    let err_excl = s
        .execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-guard", "col": 2, "formula": "[Dose] + 1" }))
        .expect_err("must refuse overwriting excluded entered cell");
    assert_eq!(err_excl.code, curvebook_doc::ErrorCode::Conflict);
    assert_eq!(err_excl.details.as_ref().and_then(|d| d.get("entered_cell_count")).and_then(|v| v.as_u64()), Some(1));

    // 4. Empty Entered column proceeds immediately without `overwrite_entered`.
    s.execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-guard", "col": 3, "formula": "[Dose] * 2" })).map_err(|e| e.to_string())?;
    // 5. Already-Calculated column edit proceeds immediately without `overwrite_entered`.
    s.execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-guard", "col": 3, "formula": "[Dose] * 3" })).map_err(|e| e.to_string())?;

    // 6. Explicit `overwrite_entered: true` replaces values and `edit.undo` restores cells + exclusion notes verbatim.
    s.execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-guard", "col": 1, "formula": "[Dose] * 2", "overwrite_entered": true }))
        .map_err(|e| e.to_string())?;
    {
        let ds = s.document().data_sheet(&SheetId::new("mv-guard")).ok_or("missing mv-guard")?;
        let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
            return Err(String::from("expected MV"));
        };
        assert!(matches!(mv.variables[1].source, VariableSource::Calculated { .. }));
        assert_eq!(mv.variables[1].cells[0].active_number(), Some(20.0));
        assert!(ds.exclusion_note(CellCoord::new(0, 1, 0)).is_none(), "old entered-cell note must clear on overwrite");
    }
    s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
    {
        let ds = s.document().data_sheet(&SheetId::new("mv-guard")).ok_or("missing mv-guard")?;
        let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
            return Err(String::from("expected MV"));
        };
        assert_eq!(mv.variables[1].source, VariableSource::Entered);
        assert!(mv.variables[1].cells[0].excluded && mv.variables[1].cells[0].value == CellValue::Number(99.0));
        assert_eq!(mv.variables[1].cells[1].value, CellValue::Text(String::from("manual-note")));
        let note = ds.exclusion_note(CellCoord::new(0, 1, 0)).map(|n| n.note.as_str());
        assert_eq!(note, Some("outlier check"));
    }

    // 7. Replaying an older journal record (omitting `overwrite_entered`) succeeds under `Caller::Replay`.
    let cancel = std::sync::atomic::AtomicBool::new(false);
    s.execute_with_caller(
        "table.setCalculatedVariable",
        json!({ "sheet_id": "mv-guard", "col": 1, "formula": "[Dose] + 5" }),
        crate::cmd::Caller::Replay,
        &cancel,
    )
    .map_err(|e| e.to_string())?;
    let ds = s.document().data_sheet(&SheetId::new("mv-guard")).ok_or("missing mv-guard")?;
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return Err(String::from("expected MV"));
    };
    assert!(matches!(mv.variables[1].source, VariableSource::Calculated { .. }));
    assert_eq!(mv.variables[1].cells[0].active_number(), Some(15.0));
    Ok(())
}

#[test]
fn set_calculated_variable_overwrite_reports_cleared_exclusions_count() -> Result<(), String> {
    let mut s = Session::new();
    s.execute(
        "table.importCsv",
        json!({
            "sheet_id": "mv-excl",
            "archetype": "multiple_variables",
            "csv": "Dose,Resp\n1,10\n2,20\n3,30\n4,40\n"
        }),
    )
    .map_err(|e| e.to_string())?;
    s.execute(
        "table.setCells",
        json!({
            "sheet_id": "mv-excl",
            "edits": [
                { "row": 0, "col": 1, "excluded": true },
                { "row": 2, "col": 1, "excluded": true }
            ]
        }),
    )
    .map_err(|e| e.to_string())?;
    let out = s
        .execute(
            "table.setCalculatedVariable",
            json!({
                "sheet_id": "mv-excl",
                "col": 1,
                "formula": "[Dose] * 2",
                "overwrite_entered": true
            }),
        )
        .map_err(|e| e.to_string())?;
    assert_eq!(out.payload["cleared_exclusions"], json!(2));
    Ok(())
}

/// `CB-2123`: a saved study design fills in unset columns and never changes which columns a request
/// names.
#[test]
fn study_design_defaults_do_not_redirect_named_columns() {
    let mut s = Session::new();
    let csv = "Arm,Before,After\nA,1,11\nA,2,12\nA,3,14\nB,4,14\nB,5,16\nB,6,19";
    s.execute("table.importCsv", json!({ "csv": csv, "sheet_id": "d", "archetype": "multiple_variables" })).unwrap();
    let scalars = |s: &mut Session, columns: serde_json::Value, kind: &str, id: &str| {
        let params = json!({ "sheet_id": id, "source_sheet_id": "d", "kind": kind, "selected_data_sets": columns });
        s.execute("stats.run", params).unwrap().payload["scalars"].clone()
    };
    let wide = scalars(&mut s, json!([1, 2]), "unpaired_t_test", "wide-before");
    let paired = scalars(&mut s, json!([1, 2]), "paired_t_test", "paired-before");
    s.execute("table.setStudyDesign", json!({ "sheet_id": "d", "study_design": { "allocation": { "kind": "column", "col": 0 } } })).unwrap();
    assert_eq!(scalars(&mut s, json!([1, 2]), "unpaired_t_test", "wide-after"), wide);
    assert_eq!(scalars(&mut s, json!([1, 2]), "paired_t_test", "paired-after"), paired);

    // Naming the allocation column and one response still groups the response by arm.
    scalars(&mut s, json!([0, 2]), "unpaired_t_test", "by-arm");
    let by_arm = &s.document().result_sheet(&SheetId::new("by-arm")).unwrap().analysis.kind;
    assert!(
        matches!(by_arm, curvebook_doc::AnalysisKind::TwoGroupComparison(tg) if tg.mv_group_column == Some(0) && tg.mv_response_column == Some(2)),
        "{by_arm:?}"
    );
}

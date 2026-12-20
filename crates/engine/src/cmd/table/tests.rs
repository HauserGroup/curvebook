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
    // HV-176: `table.importCsv` with `replace: true` + `archetype: "grouped"` on an existing XY sheet uses `effective_kind`.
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

    // HV-205: Unicode case-insensitive column-header lookups in `table.importTidyLong` and `table.sortRows`.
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

    // HV-356: creating a new calculated variable whose title shadows an existing `[A]` default-letter formula reference fails with Conflict.
    s.execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-u", "col": 1, "formula": "[A] * 2" })).map_err(|e| e.to_string())?;
    let shadow_err = s.execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-u", "title": "A", "formula": "1 + 1" })).unwrap_err();
    assert_eq!(shadow_err.code, curvebook_doc::ErrorCode::Conflict);

    // HV-233: interior `table.insertColumn` shifts `spec.comparisons` and `GraphAnnotation::ModelEquation::data_set_index`.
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
            bracket_step_pt: 12.0,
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

    // HV-174: fast `table.setCell` skips fast path when a downstream pivot `SelectAndTransform` can remap `doc.graph_sheets`, so undo restores graph bindings.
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

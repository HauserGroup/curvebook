use curvebook_doc::{Cell, DataSheet, ErrorCode, PairwiseDisplayMode, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
use curvebook_palette::MarkerShape;
use serde_json::json;

use super::*;
use crate::Session;
use crate::cmd::CommandGroup;
use crate::cmd::export::compile_scene_for_sheet;

fn session_with_xy() -> Session {
    let mut doc = ProjectDocument::new("Graph Test").unwrap();
    let mut table = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    table.x_cells[0][0] = Cell::number(1.0);
    table.x_cells[1][0] = Cell::number(2.0);
    table.data_sets[0].cells[0][0] = Cell::number(10.0);
    table.data_sets[0].cells[1][0] = Cell::number(20.0);
    doc.add_data_sheet(DataSheet::new("xy1", "Dose Response", TableArchetype::Xy(table)).unwrap()).unwrap();
    Session::from_document(doc)
}

#[test]
fn registry_contains_all_graph_commands() {
    assert_eq!(specs().len(), 24);
    for spec in specs() {
        assert_eq!(spec.group, CommandGroup::Graph);
        assert!(!spec.summary.is_empty());
        assert!(!spec.beginner.is_empty());
    }
}

#[test]
fn set_compact_letter_display_validates_and_roundtrips_undo_redo() {
    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "col1", "kind": "column", "cols": 3, "rows": 4 })).unwrap();
    session
        .execute(
            "table.setCells",
            json!({
                "sheet_id": "col1",
                "edits": [
                    { "row": 0, "col": 0, "value": 9.0 }, { "row": 1, "col": 0, "value": 10.0 }, { "row": 2, "col": 0, "value": 11.0 }, { "row": 3, "col": 0, "value": 10.0 },
                    { "row": 0, "col": 1, "value": 13.0 }, { "row": 1, "col": 1, "value": 14.0 }, { "row": 2, "col": 1, "value": 15.0 }, { "row": 3, "col": 1, "value": 14.0 },
                    { "row": 0, "col": 2, "value": 21.0 }, { "row": 1, "col": 2, "value": 22.0 }, { "row": 2, "col": 2, "value": 23.0 }, { "row": 3, "col": 2, "value": 22.0 }
                ]
            }),
        )
        .unwrap();
    session.execute("stats.run", json!({ "sheet_id": "res1", "source_sheet_id": "col1", "kind": "one_way_anova" })).unwrap();
    session.execute("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "col1", "kind": "column" })).unwrap();

    let bad_missing = session.execute("graph.setCompactLetterDisplay", json!({ "sheet_id": "g1", "enabled": true })).unwrap_err();
    assert_eq!(bad_missing.code, ErrorCode::BadInput);

    let out = session
        .execute(
            "graph.setCompactLetterDisplay",
            json!({
                "sheet_id": "g1",
                "result_sheet_id": "res1",
                "ordering": "descending_mean",
                "uppercase": false,
                "font_size_pt": 10.0,
                "offset_pt": 7.0
            }),
        )
        .unwrap();
    assert_eq!(out.payload["enabled"], json!(true));
    let gs = session.document().graph_sheet(&SheetId::new("g1")).unwrap();
    assert_eq!(gs.spec.pairwise_display_mode, PairwiseDisplayMode::CompactLetterDisplayOnly);
    assert_eq!(gs.spec.compact_letter_display.as_ref().unwrap().font_size_pt, 10.0);

    session
        .execute(
            "graph.setCompactLetterDisplay",
            json!({
                "sheet_id": "g1",
                "pairwise_display_mode": "brackets_and_compact_letter_display",
                "uppercase": true,
                "alpha_override": 0.01
            }),
        )
        .unwrap();
    let gs2 = session.document().graph_sheet(&SheetId::new("g1")).unwrap();
    assert_eq!(gs2.spec.pairwise_display_mode, PairwiseDisplayMode::BracketsAndCompactLetterDisplay);
    assert!(gs2.spec.compact_letter_display.as_ref().unwrap().uppercase);
    assert_eq!(gs2.spec.compact_letter_display.as_ref().unwrap().alpha_override, Some(0.01));

    session.undo().unwrap();
    let gs_undone = session.document().graph_sheet(&SheetId::new("g1")).unwrap();
    assert_eq!(gs_undone.spec.pairwise_display_mode, PairwiseDisplayMode::CompactLetterDisplayOnly);
    assert!(!gs_undone.spec.compact_letter_display.as_ref().unwrap().uppercase);

    session.redo().unwrap();
    assert!(session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.compact_letter_display.as_ref().unwrap().uppercase);

    session.execute("graph.setCompactLetterDisplay", json!({ "sheet_id": "g1", "alpha_override": null })).unwrap();
    assert_eq!(session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.compact_letter_display.as_ref().unwrap().alpha_override, None);

    let bad_alpha = session.execute("graph.setCompactLetterDisplay", json!({ "sheet_id": "g1", "alpha_override": 1.2 })).unwrap_err();
    assert_eq!(bad_alpha.code, ErrorCode::BadInput);

    session.execute("graph.setCompactLetterDisplay", json!({ "sheet_id": "g1", "enabled": false })).unwrap();
    let gs_off = session.document().graph_sheet(&SheetId::new("g1")).unwrap();
    assert!(gs_off.spec.compact_letter_display.is_none());
    assert_eq!(gs_off.spec.pairwise_display_mode, PairwiseDisplayMode::BracketsOnly);
}

#[test]
fn formats_selected_points_with_undo_redo_and_clear() {
    let mut session = session_with_xy();
    session.execute("graph.create", json!({ "data_sheet_id": "xy1", "sheet_id": "g1", "kind": "xy" })).unwrap();

    let batch = session
        .execute(
            "graph.formatSelectedPoints",
            json!({
                "sheet_id": "g1",
                "points": [
                    { "series_index": 0, "point_index": 0 },
                    { "series_index": 0, "point_index": 1 }
                ],
                "color": "#FF0000",
                "symbol": "diamond",
                "size_pt": 9.0,
                "border_width_pt": 1.5
            }),
        )
        .unwrap();
    assert_eq!(batch.payload["override_count"], json!(2));

    let single = session
        .execute(
            "graph.formatSelectedPoints",
            json!({
                "sheet_id": "g1",
                "overrides": [
                    { "series_index": 0, "point_index": 1, "hidden": true, "symbol": null }
                ]
            }),
        )
        .unwrap();
    assert_eq!(single.payload["override_count"], json!(2));
    let gs = session.document().graph_sheet(&SheetId::new("g1")).unwrap();
    let ov0 = gs.spec.point_override(0, 0).unwrap();
    assert_eq!(ov0.symbol, Some(MarkerShape::Diamond));
    assert_eq!(ov0.size_pt, Some(9.0));
    let ov1 = gs.spec.point_override(0, 1).unwrap();
    assert!(ov1.hidden);
    assert_eq!(ov1.symbol, None);

    let scene = compile_scene_for_sheet(session.document(), &SheetId::new("g1")).unwrap();
    assert_eq!(scene.plotted_points.len(), 1);
    assert_eq!(scene.plotted_points[0].source_cell.row, 0);

    session.undo().unwrap();
    let ov1_undone = session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.point_override(0, 1).unwrap();
    assert!(!ov1_undone.hidden);
    assert_eq!(ov1_undone.symbol, Some(MarkerShape::Diamond));

    session.redo().unwrap();
    assert!(session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.point_override(0, 1).unwrap().hidden);

    session
        .execute("graph.formatSelectedPoints", json!({ "sheet_id": "g1", "mode": "clear", "points": [{ "series_index": 0, "point_index": 0 }] }))
        .unwrap();
    assert_eq!(session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.point_overrides.len(), 1);

    session.execute("graph.formatSelectedPoints", json!({ "sheet_id": "g1", "mode": "clear" })).unwrap();
    assert!(session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.point_overrides.is_empty());

    let bad_size = session
        .execute(
            "graph.formatSelectedPoints",
            json!({
                "sheet_id": "g1",
                "points": [{ "series_index": 0, "point_index": 0 }],
                "size_pt": 0.0
            }),
        )
        .unwrap_err();
    assert_eq!(bad_size.code, ErrorCode::BadInput);
}

#[test]
fn creates_styles_and_audits_graph_with_preflight() {
    let mut session = session_with_xy();
    session.execute("graph.create", json!({ "data_sheet_id": "xy1", "sheet_id": "g1", "kind": "xy" })).unwrap();
    session.execute("graph.setAxes", json!({ "sheet_id": "g1", "x_axis": { "title": "Log Dose" }, "y2_axis": null })).unwrap();
    session.execute("graph.setAdditionalTicks", json!({ "sheet_id": "g1", "axis": "y", "ticks": [{ "value": 50.0, "label": "EC50" }] })).unwrap();
    session.execute("graph.applyCanvasPreset", json!({ "sheet_id": "g1", "preset": "SingleColumn88mm" })).unwrap();
    let pf = session.execute("graph.preflightCheck", json!({ "sheet_id": "g1" })).unwrap();
    assert_eq!(pf.payload["sheet_id"], json!("g1"));

    let bad_hex = session.execute("graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "color": "not-a-hex-color" })).unwrap_err();
    assert_eq!(bad_hex.code, ErrorCode::BadInput);
    assert!(bad_hex.message().contains("invalid hex"));
}

#[test]
fn graph_apply_style_transfers_snapshot_with_single_undo_redo_and_preserves_data() {
    let mut session = session_with_xy();
    session.execute("graph.create", json!({ "data_sheet_id": "xy1", "sheet_id": "g1", "kind": "xy", "title": "Donor" })).unwrap();
    session.execute("graph.create", json!({ "data_sheet_id": "xy1", "sheet_id": "g2", "kind": "xy", "title": "Target" })).unwrap();
    session
        .execute(
            "graph.setAxes",
            json!({
                "sheet_id": "g2",
                "x_axis": { "title": "Target X", "min": 0.0, "max": 50.0 },
                "y_axis": { "title": "Target Y", "min": -10.0, "max": 100.0 }
            }),
        )
        .unwrap();

    // Style donor and extract snapshot.
    session
        .execute(
            "graph.setSpec",
            json!({
                "sheet_id": "g1",
                "spec": {
                    "palette": "PaulTolMuted",
                    "frame_preset": "PlainBoxed",
                    "legend": { "visible": true, "bordered": true, "reverse_order": true }
                }
            }),
        )
        .unwrap();
    let donor_snapshot = session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.extract_style();
    let style_val = serde_json::to_value(&donor_snapshot).unwrap();

    let out = session.execute("graph.applyStyle", json!({ "sheet_id": "g2", "style": style_val })).unwrap();
    assert!(out.mutated);
    assert_eq!(out.command_id, "graph.applyStyle");

    let g2 = &session.document().graph_sheet(&SheetId::new("g2")).unwrap().spec;
    assert_eq!(g2.palette, curvebook_palette::PaletteId::PaulTolMuted);
    assert_eq!(g2.frame_preset, curvebook_doc::FramePreset::PlainBoxed);
    assert!(g2.legend.bordered);
    assert!(g2.legend.reverse_order);
    // Data bindings, titles, and axis limits untouched.
    assert_eq!(g2.title, "Target");
    assert_eq!(g2.x_axis.title, "Target X");
    assert_eq!(g2.y_axis.title, "Target Y");
    assert_eq!(g2.x_axis.segments[0].min, Some(0.0));
    assert_eq!(g2.x_axis.segments[0].max, Some(50.0));

    // Single undo restores previous visual style; redo re-applies.
    session.execute("edit.undo", json!({})).unwrap();
    let g2_undone = &session.document().graph_sheet(&SheetId::new("g2")).unwrap().spec;
    assert_ne!(g2_undone.frame_preset, curvebook_doc::FramePreset::PlainBoxed);
    session.execute("edit.redo", json!({})).unwrap();
    let g2_redone = &session.document().graph_sheet(&SheetId::new("g2")).unwrap().spec;
    assert_eq!(g2_redone.frame_preset, curvebook_doc::FramePreset::PlainBoxed);

    // Invalid snapshot fails with BadInput.
    let bad = session.execute("graph.applyStyle", json!({ "sheet_id": "g2", "style": { "x_axis": { "stroke_width_pt": -2.0 } } })).unwrap_err();
    assert_eq!(bad.code, ErrorCode::BadInput);
}

#[test]
fn add_comparison_brackets_clear_existing_preserves_other_result_sheets() {
    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "col1", "title": "Groups", "kind": "column", "cols": 3, "rows": 4 })).unwrap();
    let mut edits = Vec::new();
    for (c, vals) in [[10.0, 10.5, 9.8, 10.2], [20.0, 20.4, 19.7, 20.1], [30.0, 30.6, 29.5, 30.2]].iter().enumerate() {
        for (r, &v) in vals.iter().enumerate() {
            edits.push(json!({ "row": r, "col": c, "value": v }));
        }
    }
    session.execute("table.setCells", json!({ "sheet_id": "col1", "edits": edits })).unwrap();
    session.execute("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "col1", "kind": "column" })).unwrap();
    session.execute("stats.run", json!({ "sheet_id": "res1", "source_sheet_id": "col1", "kind": "ordinary_one_way_anova" })).unwrap();
    session.execute("stats.run", json!({ "sheet_id": "res2", "source_sheet_id": "col1", "kind": "one_way_anova" })).unwrap();

    // Add one bracket from `res2` and one from `res1`.
    session.execute("graph.addComparisonBrackets", json!({ "sheet_id": "g1", "result_sheet_id": "res2", "group_a": 0, "group_b": 2 })).unwrap();
    session.execute("graph.addComparisonBrackets", json!({ "sheet_id": "g1", "result_sheet_id": "res1", "group_a": 0, "group_b": 1 })).unwrap();
    assert_eq!(session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.comparisons.len(), 2);

    // Re-running `clear_existing: true` for `res1` replaces `res1`'s bracket but preserves `res2`'s bracket (`CB-1926`).
    session
        .execute(
            "graph.addComparisonBrackets",
            json!({ "sheet_id": "g1", "result_sheet_id": "res1", "clear_existing": true, "group_a": 1, "group_b": 2 }),
        )
        .unwrap();
    let brackets = &session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.comparisons;
    assert_eq!(brackets.len(), 2, "brackets: {brackets:?}");
    assert!(brackets.iter().any(|b| b.result_sheet_id == SheetId::new("res2") && b.group_a == 0 && b.group_b == 2));
    assert!(brackets.iter().any(|b| b.result_sheet_id == SheetId::new("res1") && b.group_a == 1 && b.group_b == 2));
    assert!(!brackets.iter().any(|b| b.result_sheet_id == SheetId::new("res1") && b.group_a == 0 && b.group_b == 1));
}

#[test]
fn graph_create_auto_attaches_latest_xy_regression_overlay_and_preserves_explicit_option_id() {
    let mut doc = ProjectDocument::new("XY Auto Overlay").unwrap();
    let mut table = XyTable::new(SubcolumnMode::Single, 2, 6).unwrap();
    table.data_sets[0].title = String::from("Series 1");
    table.data_sets[1].title = String::from("Series 2");
    for (row, x) in [1.0, 2.0, 3.0, 4.0, 5.0, 6.0].iter().enumerate() {
        table.x_cells[row][0] = Cell::number(*x);
        table.data_sets[0].cells[row][0] = Cell::number(2.0 * x + 1.0);
        table.data_sets[1].cells[row][0] = Cell::number(0.5 * x + 4.0);
    }
    doc.add_data_sheet(DataSheet::new("xy-fit", "Calibration", TableArchetype::Xy(table)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    // Run two compatible XY fits so the latest UpToDate fit is selected automatically.
    let lin_kind = curvebook_doc::AnalysisKind::LinearRegression(curvebook_doc::LinearRegressionSpec::default());
    session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "fit-1",
                "source_sheet_id": "xy-fit",
                "kind": lin_kind,
            }),
        )
        .unwrap();
    session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "fit-2",
                "source_sheet_id": "xy-fit",
                "kind": lin_kind,
            }),
        )
        .unwrap();

    // 1. Default `graph.create` (no `option_id`) attaches the latest fit overlay and clears straight connecting lines.
    session.execute("graph.create", json!({ "sheet_id": "g-auto", "data_sheet_id": "xy-fit" })).unwrap();
    let g_auto = session.document().graph_sheet(&SheetId::new("g-auto")).unwrap();
    assert_eq!(g_auto.spec.series.len(), 2);
    for s in &g_auto.spec.series {
        let ov = s.regression_overlay.as_ref().expect("XY graph created after fit should auto-attach regression overlay");
        assert_eq!(ov.result_sheet_id, SheetId::new("fit-2"));
        assert!(
            matches!(s.gdo, curvebook_doc::GraphicalDataObject::ScatterAndLine { line: None, .. }),
            "auto-attached fit should clear straight connecting line: {:?}",
            s.gdo
        );
    }

    // 2. `one_per_data_set: true` with no `option_id` also attaches the latest fit to each per-series graph.
    let multi = session.execute("graph.create", json!({ "sheet_id": "g-one", "data_sheet_id": "xy-fit", "one_per_data_set": true })).unwrap();
    let ids = multi.payload["sheet_ids"].as_array().unwrap();
    assert_eq!(ids.len(), 2);
    for id_val in ids {
        let g = session.document().graph_sheet(&SheetId::new(id_val.as_str().unwrap())).unwrap();
        assert_eq!(g.spec.series.len(), 1);
        let s = &g.spec.series[0];
        assert_eq!(s.regression_overlay.as_ref().map(|ov| ov.result_sheet_id.as_str()), Some("fit-2"));
        assert!(matches!(s.gdo, curvebook_doc::GraphicalDataObject::ScatterAndLine { line: None, .. }));
    }

    // 3. Explicit `option_id: "xy.scatter_line"` preserves the requested connecting-line preset without attaching a fit.
    session.execute("graph.create", json!({ "sheet_id": "g-explicit", "data_sheet_id": "xy-fit", "option_id": "xy.scatter_line" })).unwrap();
    let g_explicit = session.document().graph_sheet(&SheetId::new("g-explicit")).unwrap();
    for s in &g_explicit.spec.series {
        assert!(s.regression_overlay.is_none(), "explicit option_id must not auto-attach fit overlay");
        assert!(matches!(s.gdo, curvebook_doc::GraphicalDataObject::ScatterAndLine { line: Some(_), .. }));
    }

    // 4. Built-in `DoseResponse4pl` example already attaches its 4PL fit with scatter-only markers and named columns.
    let example = crate::examples::build_example_session_with_mode(
        crate::examples::ExampleProjectId::DoseResponse4pl,
        crate::examples::ExampleOpenMode::CompleteProject,
    )
    .unwrap();
    let ex_data = example.document().data_sheet(&SheetId::new("data-1")).unwrap();
    let TableArchetype::Xy(ex_xy) = &ex_data.archetype else {
        panic!("expected XY table in DoseResponse4pl example");
    };
    let titles: Vec<&str> = ex_xy.data_sets.iter().map(|ds| ds.title.as_str()).collect();
    assert_eq!(titles, vec!["Compound A", "Compound B"]);
    let ex_graph = example.document().graph_sheet(&SheetId::new("graph-1")).unwrap();
    assert_eq!(ex_graph.spec.series.len(), 2);
    for s in &ex_graph.spec.series {
        assert!(s.regression_overlay.is_some(), "DoseResponse4pl example graph must attach 4PL fit overlay");
        assert!(matches!(s.gdo, curvebook_doc::GraphicalDataObject::ScatterAndLine { line: None, marker: Some(_), .. }));
    }
}

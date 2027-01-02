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

#[test]
fn live_caption_edits_preserve_prose_flag_changes_poison_lost_links_and_roundtrip() {
    use curvebook_doc::{CaptionBindingTarget, CaptionSpanKind, CaptionSpanReviewState, Cell, ColumnDesignHint, ColumnTable, DataSheet};

    // Build a 2-group column table: Group A has 3 rows, Group B has 6 rows ("six complete days").
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6).unwrap();
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Treated");
    for r in 0..3 {
        col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
    }
    for r in 0..6 {
        col.data_sets[1].cells[r][0] = Cell::number((r + 10) as f64);
    }
    let mut doc = ProjectDocument::new("Live Caption Test").unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("col-cap"), "Days", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);
    session.execute("graph.create", json!({ "data_sheet_id": "col-cap", "sheet_id": "g-cap" })).unwrap();
    // Set log Y scale so `axis_scale:Y` is a required qualification that cannot be silently removed.
    session.execute("graph.setAxes", json!({ "sheet_id": "g-cap", "axis": "y", "scale": "log10" })).unwrap();

    // 1. Initialize automatic live caption spans and insert verbatim author prose.
    session.execute("graph.editCaption", json!({ "sheet_id": "g-cap", "action": "init_auto" })).unwrap();
    session
        .execute(
            "graph.editCaption",
            json!({ "sheet_id": "g-cap", "action": "insert_prose", "span_id": "prose:note", "text": "Measured at room temperature.", "insert_index": 0 }),
        )
        .unwrap();

    // 2. Override group_count:1 ("six complete days" = 6 complete days) while leaving group_count:0 linked.
    session
        .execute(
            "graph.editCaption",
            json!({
                "sheet_id": "g-cap",
                "action": "override_fact",
                "span_id": "group_count:1",
                "text": "six complete days",
                "reviewed_value": "6",
                "unit": "complete days"
            }),
        )
        .unwrap();

    // 3. Remove optional unit_unknown:Y placeholder (permitted; retained in inspector/preflight);
    //    attempting to remove required axis_scale:Y restores it instead.
    session.execute("graph.editCaption", json!({ "sheet_id": "g-cap", "action": "remove_placeholder", "span_id": "unit_unknown:Y" })).unwrap();
    let req_out =
        session.execute("graph.editCaption", json!({ "sheet_id": "g-cap", "action": "remove_placeholder", "span_id": "axis_scale:Y" })).unwrap();
    assert_eq!(req_out.payload["restored_required_qualification"], json!(true));

    // 4. Change ONLY group 1 from 6 to 5 observations -> group 0 stays untouched; group 1 flags PendingReview (6 -> 5).
    session.execute("table.clearCells", json!({ "sheet_id": "col-cap", "row": 5, "col": 1 })).unwrap();
    session.execute("graph.editCaption", json!({ "sheet_id": "g-cap", "action": "sync" })).unwrap();

    let pf = session.execute("graph.preflightCheck", json!({ "sheet_id": "g-cap" })).unwrap();
    let issues = pf.payload["issues"].as_array().unwrap();
    assert!(
        issues
            .iter()
            .any(|i| i["code"] == "caption_review_pending" && i["message"].as_str().unwrap().contains("6 complete days \u{2192} 5 complete days")),
        "expected 6 -> 5 review pending issue, got {issues:?}"
    );
    assert!(issues.iter().any(|i| i["code"] == "caption_optional_placeholder_removed"), "expected removed optional disclosure, got {issues:?}");
    assert_eq!(pf.payload["caption_review"]["pending_review_count"], json!(1));

    let gs = session.document().graph_sheet(&SheetId::new("g-cap")).unwrap();
    let cap = gs.spec.caption.as_ref().unwrap();
    let g0 = cap.spans.iter().find(|s| s.id == "group_count:0").unwrap();
    assert!(matches!(&g0.kind, CaptionSpanKind::LinkedClause { last_value: Some(v), .. } if v.contains("Control (n = 3)")));
    let g1 = cap.spans.iter().find(|s| s.id == "group_count:1").unwrap();
    assert!(matches!(
        &g1.kind,
        CaptionSpanKind::OverriddenFact {
            literal_text,
            review_state: CaptionSpanReviewState::PendingReview { previous_value, current_value, .. },
            ..
        } if literal_text == "six complete days" && previous_value == "6 complete days" && current_value == "5 complete days"
    ));

    // 5. Dismiss reminder at 5 (NOT certified as current) -> preflight flags caption_dismissed_stale;
    //    changing again from 5 -> 4 re-flags PendingReview!
    session.execute("graph.editCaption", json!({ "sheet_id": "g-cap", "action": "dismiss_review", "span_id": "group_count:1" })).unwrap();
    let pf_dis = session.execute("graph.preflightCheck", json!({ "sheet_id": "g-cap" })).unwrap();
    assert!(pf_dis.payload["issues"].as_array().unwrap().iter().any(|i| i["code"] == "caption_dismissed_stale"));

    session.execute("table.clearCells", json!({ "sheet_id": "col-cap", "row": 4, "col": 1 })).unwrap();
    session.execute("graph.editCaption", json!({ "sheet_id": "g-cap", "action": "sync" })).unwrap();
    let g1_re = session.document().graph_sheet(&SheetId::new("g-cap")).unwrap().spec.caption.as_ref().unwrap();
    assert!(matches!(
        &g1_re.spans.iter().find(|s| s.id == "group_count:1").unwrap().kind,
        CaptionSpanKind::OverriddenFact { review_state: CaptionSpanReviewState::PendingReview { current_value, .. }, .. } if current_value == "4 complete days"
    ));

    // 6. Locale switch keeps author prose untouched while generated clauses localize cleanly.
    let localized = g1_re.render_with_resolver(&|key, _| match key {
        "group_count:0" => Some(String::from("Kontrolle (n = 3)")),
        "axis_scale:Y" => Some(String::from("Y-Achse: log10")),
        _ => None,
    });
    assert!(localized.contains("Measured at room temperature."), "author prose must stay untranslated: {localized}");
    assert!(localized.contains("Kontrolle (n = 3)"), "linked clause must localize: {localized}");
    assert!(localized.contains("six complete days"), "overridden literal text must stay verbatim: {localized}");
    assert!(!localized.contains("units are not recorded"), "removed optional placeholder must stay omitted: {localized}");

    // 7. Reopen (JSON round-trip) preserves ownership, bindings, prose, and review state identically.
    let raw_json = serde_json::to_string(session.document().graph_sheet(&SheetId::new("g-cap")).unwrap()).unwrap();
    let reopened: curvebook_doc::GraphSheet = serde_json::from_str(&raw_json).unwrap();
    assert_eq!(reopened.spec.caption, session.document().graph_sheet(&SheetId::new("g-cap")).unwrap().spec.caption);

    // 8. Losing a group via real `table.deleteColumns` + `sync` poisons BOTH the removed index AND
    //    any shifted positional binding whose `expected_label` no longer matches (never relabels Control -> Treated!).
    let mut col_shift = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    col_shift.data_sets[0].title = String::from("Control");
    col_shift.data_sets[1].title = String::from("Treated");
    for r in 0..3 {
        col_shift.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        col_shift.data_sets[1].cells[r][0] = Cell::number((r + 10) as f64);
    }
    let mut doc_shift = ProjectDocument::new("Group Shift").unwrap();
    doc_shift.add_data_sheet(DataSheet::new(SheetId::new("col-shift"), "Shift", TableArchetype::Column(col_shift)).unwrap()).unwrap();
    let mut s_shift = Session::from_document(doc_shift);
    s_shift.execute("graph.create", json!({ "data_sheet_id": "col-shift", "sheet_id": "g-shift" })).unwrap();
    s_shift.execute("graph.editCaption", json!({ "sheet_id": "g-shift", "action": "init_auto" })).unwrap();
    s_shift.execute("table.deleteColumns", json!({ "sheet_id": "col-shift", "cols": [0] })).unwrap();
    s_shift.execute("graph.editCaption", json!({ "sheet_id": "g-shift", "action": "sync" })).unwrap();
    let cap_shift = s_shift.document().graph_sheet(&SheetId::new("g-shift")).unwrap().spec.caption.as_ref().unwrap();
    let shifted_g0 = cap_shift.spans.iter().find(|s| s.id == "group_count:0").unwrap();
    let missing_g1 = cap_shift.spans.iter().find(|s| s.id == "group_count:1").unwrap();
    assert!(
        matches!(shifted_g0.binding(), Some(CaptionBindingTarget::Broken { former_group_index: Some(0), .. })),
        "deleting group 0 must poison group_count:0 instead of relabeling it to Treated: {shifted_g0:?}"
    );
    assert!(
        matches!(missing_g1.binding(), Some(CaptionBindingTarget::Broken { former_group_index: Some(1), .. })),
        "deleting group 0 must poison group_count:1: {missing_g1:?}"
    );
    // Syncing again must NEVER clear a poisoned Broken binding even though `group_count:0` exists in live facts!
    s_shift.execute("graph.editCaption", json!({ "sheet_id": "g-shift", "action": "sync" })).unwrap();
    let cap_shift_again = s_shift.document().graph_sheet(&SheetId::new("g-shift")).unwrap().spec.caption.as_ref().unwrap();
    assert!(
        matches!(cap_shift_again.spans.iter().find(|s| s.id == "group_count:0").unwrap().binding(), Some(CaptionBindingTarget::Broken { .. })),
        "re-sync must never clear a poisoned Broken binding"
    );

    // 9. Mark reviewed accepts 4 as current; undo restores previous state; deleting a bound result sheet via
    //    `sheet.delete` poisons the link and `sync` leaves it Broken + SourceMissing; reset clears back to automatic.
    session.execute("graph.editCaption", json!({ "sheet_id": "g-cap", "action": "mark_reviewed", "span_id": "group_count:1" })).unwrap();
    assert!(matches!(
        &session.document().graph_sheet(&SheetId::new("g-cap")).unwrap().spec.caption.as_ref().unwrap().spans.iter().find(|s| s.id == "group_count:1").unwrap().kind,
        CaptionSpanKind::OverriddenFact { review_state: CaptionSpanReviewState::Current, last_reviewed_value, .. } if last_reviewed_value == "4"
    ));
    session.undo().unwrap();
    assert!(matches!(
        &session
            .document()
            .graph_sheet(&SheetId::new("g-cap"))
            .unwrap()
            .spec
            .caption
            .as_ref()
            .unwrap()
            .spans
            .iter()
            .find(|s| s.id == "group_count:1")
            .unwrap()
            .kind,
        CaptionSpanKind::OverriddenFact { review_state: CaptionSpanReviewState::PendingReview { .. }, .. }
    ));

    let mut s_del = Session::from_document(session.document().clone());
    s_del.execute("analysis.run", json!({ "source_sheet_id": "col-cap", "kind": "one_way_anova", "sheet_id": "res-cap" })).unwrap();
    if let Some(gs) = s_del.doc.graph_sheet_mut(&SheetId::new("g-cap"))
        && let Some(cap) = gs.spec.caption.as_mut()
    {
        cap.spans.push(curvebook_doc::CaptionSpan {
            id: String::from("stale_notice:res-cap"),
            kind: CaptionSpanKind::OverriddenFact {
                clause_key: String::from("stale_notice:res-cap"),
                binding: CaptionBindingTarget::Result { result_sheet_id: SheetId::new("res-cap") },
                literal_text: String::from("adjusted comparison"),
                last_reviewed_value: String::from("up_to_date"),
                unit: None,
                current_value: Some(String::from("up_to_date")),
                review_state: CaptionSpanReviewState::Current,
                required_qualification: false,
            },
        });
    }
    s_del.execute("sheet.delete", json!({ "sheet_id": "res-cap", "cascade": false })).unwrap();
    let after_del = s_del.document().graph_sheet(&SheetId::new("g-cap")).unwrap().spec.caption.as_ref().unwrap();
    let del_span = after_del.spans.iter().find(|s| s.id == "stale_notice:res-cap").unwrap();
    assert!(matches!(del_span.binding(), Some(CaptionBindingTarget::Broken { .. })));
    assert!(matches!(&del_span.kind, CaptionSpanKind::OverriddenFact { review_state: CaptionSpanReviewState::SourceMissing { .. }, .. }));
    s_del.execute("graph.editCaption", json!({ "sheet_id": "g-cap", "action": "sync" })).unwrap();
    let after_del_sync = s_del.document().graph_sheet(&SheetId::new("g-cap")).unwrap().spec.caption.as_ref().unwrap();
    assert!(matches!(
        &after_del_sync.spans.iter().find(|s| s.id == "stale_notice:res-cap").unwrap().kind,
        CaptionSpanKind::OverriddenFact {
            binding: CaptionBindingTarget::Broken { .. },
            review_state: CaptionSpanReviewState::SourceMissing { .. },
            ..
        }
    ));
    let mut direct_broken = after_del_sync.clone();
    assert!(!direct_broken.reconcile_live_value("stale_notice:res-cap", "up_to_date", None));
    assert!(matches!(
        &direct_broken.spans.iter().find(|s| s.id == "stale_notice:res-cap").unwrap().kind,
        CaptionSpanKind::OverriddenFact {
            binding: CaptionBindingTarget::Broken { .. },
            review_state: CaptionSpanReviewState::SourceMissing { .. },
            ..
        }
    ));

    session.execute("graph.editCaption", json!({ "sheet_id": "g-cap", "action": "reset" })).unwrap();
    assert!(session.document().graph_sheet(&SheetId::new("g-cap")).unwrap().spec.caption.is_none());
}

#[test]
fn live_caption_withholds_lost_facts_restores_missing_required_guards_prose_and_splits_display_keys() {
    use curvebook_doc::{CaptionBindingTarget, CaptionSpanKind};
    let mut doc = ProjectDocument::new("Caption Reconciliation").unwrap();
    let mut col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Drug");
    for r in 0..3 {
        col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        col.data_sets[1].cells[r][0] = Cell::number((r + 5) as f64);
    }
    col.data_sets[1].cells[2][0] = Cell::number(9.0);
    col.data_sets[1].cells[2][0].excluded = true;
    doc.add_data_sheet(DataSheet::new(SheetId::new("col-r"), "Data", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);
    session.execute("graph.create", json!({ "data_sheet_id": "col-r", "sheet_id": "g-r" })).unwrap();
    session.execute("graph.setAxes", json!({ "sheet_id": "g-r", "axis": "y", "scale": "log10" })).unwrap();
    session.execute("graph.editCaption", json!({ "sheet_id": "g-r", "action": "init_auto" })).unwrap();

    // 1. DisplayAccounting keys distinguish active vs excluded layers.
    let entries = super::caption::extract_live_caption_entries(session.document(), session.document().graph_sheet(&SheetId::new("g-r")).unwrap());
    let has_active = entries.iter().any(|e| e.clause_key.ends_with(":active"));
    let has_excluded = entries.iter().any(|e| e.clause_key.ends_with(":excluded"));
    if has_active && entries.iter().any(|e| e.clause_key.starts_with("display_accounting:")) {
        let keys: std::collections::BTreeSet<&str> =
            entries.iter().filter(|e| e.clause_key.starts_with("display_accounting:")).map(|e| e.clause_key.as_str()).collect();
        assert_eq!(
            keys.len(),
            entries.iter().filter(|e| e.clause_key.starts_with("display_accounting:")).count(),
            "display_accounting keys must be unique across active/excluded layers: {keys:?}"
        );
        if has_excluded {
            assert!(keys.iter().any(|k| k.ends_with(":active")) && keys.iter().any(|k| k.ends_with(":excluded")));
        }
    }

    // 2. set_prose refuses to replace a required qualification clause ID.
    let err = session
        .execute("graph.editCaption", json!({ "sheet_id": "g-r", "action": "set_prose", "span_id": "axis_scale:Y", "text": "custom override" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadInput);
    assert!(err.message.contains("required qualification"), "unexpected error: {}", err.message);

    // 3. Inject a stale non-group linked fact and delete the required axis_scale:Y span;
    //    reconcile + preflight must withhold the lost fact, restore axis_scale:Y, and flag both.
    if let Some(gs) = session.doc.graph_sheet_mut(&SheetId::new("g-r"))
        && let Some(cap) = gs.spec.caption.as_mut()
    {
        cap.spans.retain(|s| s.id != "axis_scale:Y");
        cap.spans.push(curvebook_doc::CaptionSpan {
            id: String::from("unit_unknown:Y2"),
            kind: CaptionSpanKind::LinkedClause {
                clause_key: String::from("unit_unknown:Y2"),
                binding: CaptionBindingTarget::AxisUnit { axis: curvebook_doc::CaptionAxisSlot::Y2 },
                last_value: Some(String::from("Y2-axis units are not recorded.")),
                required_qualification: false,
            },
        });
    }
    let pf = session.execute("graph.preflightCheck", json!({ "sheet_id": "g-r" })).unwrap();
    let issues = pf.payload["issues"].as_array().unwrap();
    assert!(issues.iter().any(|i| i["code"] == "caption_lost_fact_withheld"), "expected lost-fact warning, got {issues:?}");
    assert!(issues.iter().any(|i| i["code"] == "caption_missing_required_qualification"), "expected missing-required warning, got {issues:?}");
    assert_eq!(pf.payload["caption_review"]["withheld_lost_fact_count"], json!(1));
    assert_eq!(pf.payload["caption_review"]["missing_required_count"], json!(1));

    session.execute("graph.editCaption", json!({ "sheet_id": "g-r", "action": "sync" })).unwrap();
    let synced = session.document().graph_sheet(&SheetId::new("g-r")).unwrap().spec.caption.as_ref().unwrap();
    let lost = synced.spans.iter().find(|s| s.id == "unit_unknown:Y2").unwrap();
    assert!(matches!(&lost.kind, CaptionSpanKind::LinkedClause { last_value: None, .. }), "lost fact must be withheld: {lost:?}");
    let restored_req = synced.spans.iter().find(|s| s.clause_key() == Some("axis_scale:Y")).unwrap();
    assert!(
        matches!(&restored_req.kind, CaptionSpanKind::LinkedClause { required_qualification: true, last_value: Some(_), .. }),
        "missing required qualification must be restored: {restored_req:?}"
    );
}

fn session_with_captioned_graph(archetype: &str, csv: &str) -> Session {
    let mut session = Session::new();
    for (cmd, params) in [
        ("table.importCsv", json!({ "sheet_id": "d", "archetype": archetype, "csv": csv })),
        ("graph.create", json!({ "data_sheet_id": "d", "sheet_id": "g" })),
        ("graph.editCaption", json!({ "sheet_id": "g", "action": "init_auto" })),
    ] {
        session.execute(cmd, params).unwrap_or_else(|e| panic!("{cmd}: {e}"));
    }
    session
}

fn caption_span_json(session: &Session, graph: &str, span_id: &str) -> String {
    let caption = session.document().graph_sheet(&SheetId::new(graph)).unwrap().spec.caption.as_ref().unwrap();
    serde_json::to_string(caption.spans.iter().find(|s| s.id == span_id).unwrap()).unwrap()
}

/// `CB-2127`: two series with the same title must not make the caption impossible to edit.
#[test]
fn live_caption_stays_editable_when_series_share_a_title() {
    let mut session = session_with_captioned_graph("xy", "X,Control,Control\n1,2,3\n4,5,6\n7,8,9");
    session.execute("graph.editCaption", json!({ "sheet_id": "g", "action": "insert_prose", "text": "Measured twice." })).unwrap();
    for id in ["display_accounting:Control:active", "display_accounting:Control:active (2)"] {
        assert!(caption_span_json(&session, "g", id).contains("3 visible"), "{id}");
    }
}

/// `CB-2128`: a copied figure owns its caption facts and loses none of them.
#[test]
fn live_caption_of_a_duplicated_figure_refers_to_the_copy() {
    let mut session = session_with_captioned_graph("column", "Control,Drug\n1,3\n4,6\n7,9");
    session.execute("sheet.duplicate", json!({ "sheet_id": "g", "new_sheet_id": "g2" })).unwrap();
    let title = caption_span_json(&session, "g2", "figure_title");
    assert!(title.contains("\"sheet_id\":\"g2\""), "{title}");
}

/// `CB-2129`: renaming a column keeps its caption entry linked when the series are in another order.
#[test]
fn live_caption_follows_a_renamed_column_when_series_are_reordered() {
    let mut session = session_with_captioned_graph("column", "Control,Low,High\n1,2,3\n4,5,6\n7,8,");
    session.doc.graph_sheet_mut(&SheetId::new("g")).unwrap().spec.series.reverse();
    session.execute("table.setTitles", json!({ "sheet_id": "d", "col": 2, "title": "Top" })).unwrap();
    session.execute("graph.editCaption", json!({ "sheet_id": "g", "action": "sync" })).unwrap();
    for (id, text) in [("group_count:0", "Control (n = 3)"), ("group_count:1", "Low (n = 3)"), ("group_count:2", "Top (n = 2)")] {
        assert!(caption_span_json(&session, "g", id).contains(text), "{id}: {}", caption_span_json(&session, "g", id));
    }
}

/// `CB-2130`: overriding or restoring the entry of a deleted group never records another group's count.
#[test]
fn live_caption_entry_of_a_lost_group_takes_no_other_groups_count() {
    let mut session = session_with_captioned_graph("column", "Control,Low,High\n1,2,3\n4,5,6\n7,8,");
    session.execute("graph.editCaption", json!({ "sheet_id": "g", "action": "remove_placeholder", "span_id": "group_count:1" })).unwrap();
    session.execute("table.deleteColumns", json!({ "sheet_id": "d", "cols": [0] })).unwrap();
    session.execute("graph.editCaption", json!({ "sheet_id": "g", "action": "sync" })).unwrap();
    session
        .execute("graph.editCaption", json!({ "sheet_id": "g", "action": "override_fact", "span_id": "group_count:0", "text": "all controls" }))
        .unwrap();
    let overridden = caption_span_json(&session, "g", "group_count:0");
    assert!(overridden.contains("Control (n = 3)"), "the last known value stays: {overridden}");
    session.execute("graph.editCaption", json!({ "sheet_id": "g", "action": "restore_placeholder", "span_id": "group_count:1" })).unwrap();
    let restored = caption_span_json(&session, "g", "group_count:1");
    assert!(restored.contains("\"last_value\":\"Low (n = 3)\""), "{restored}");
}

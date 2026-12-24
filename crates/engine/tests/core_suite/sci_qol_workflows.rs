//! Integration tests for Wave 6 scientific/graph/export QoL commands (`G11`, `QOL-6`, `QOL-8`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_palette::{LineDashStyle, Rgba8};

fn anova_col(id: &str) -> curvebook_doc::DataSheet {
    col_sheet(
        id,
        "Treatment Response",
        &[("Vehicle", &[10.2, 11.0, 9.8, 10.5, 10.1]), ("Low Dose", &[14.5, 15.2, 13.9, 14.8, 15.1]), ("High Dose", &[22.4, 23.1, 21.8, 22.9, 23.0])],
    )
}

fn seeded_sci_session() -> Session {
    let mut session = session_with("Wave 6 Sci QoL Project", vec![xy_4pl_sheet("xy-1"), anova_col("col-1")]);
    run_cmds(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy-1", "kind": "xy", "title": "Dose Curve" })),
            ("graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "col-1", "kind": "column", "title": "Group Summary" })),
            ("layout.create", json!({ "sheet_id": "lay-1", "title": "Figure 1", "preset": "double_column", "grid_template": [1, 2] })),
            ("layout.addPanel", json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-xy", "row": 0, "col": 0 })),
            ("layout.addPanel", json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-col", "row": 0, "col": 1 })),
        ],
    );
    session
}

#[test]
fn g11_rejects_oversized_or_invalid_raster_dimensions_and_zero_dpi() {
    let mut session = seeded_sci_session();
    let undo_before = session.undo_depth();

    for (cmd, params) in [
        ("export.png", json!({ "sheet_id": "g-xy", "width_px": u32::MAX, "height_px": 1 })),
        ("graph.exportPng", json!({ "sheet_id": "g-xy", "width_px": u32::MAX, "height_px": u32::MAX })),
        ("export.png", json!({ "sheet_id": "g-xy", "width_px": 16_384, "height_px": 16_384 })),
        ("export.tiff", json!({ "sheet_id": "g-xy", "width_px": 16_384, "height_px": 16_384 })),
        ("export.png", json!({ "sheet_id": "g-xy", "width_px": 8_193, "height_px": 8_192 })),
        ("export.png", json!({ "sheet_id": "g-xy", "width_px": 16_385, "height_px": 1 })),
        ("export.png", json!({ "sheet_id": "g-xy", "width_px": 20_000, "height_px": 100 })),
        ("export.png", json!({ "sheet_id": "g-xy", "width_px": 0, "height_px": 100 })),
        ("export.tiff", json!({ "sheet_id": "g-xy", "width_px": 100, "height_px": 0 })),
        ("export.png", json!({ "sheet_id": "g-xy", "dpi": 0 })),
        ("export.tiff", json!({ "sheet_id": "g-xy", "width_px": -5 })),
        ("export.png", json!({ "sheet_id": "g-xy", "dpi": "bad" })),
    ] {
        assert!(!err_cmd(&mut session, cmd, params).message().trim().is_empty());
    }

    let ok_png = ok_cmd(&mut session, "graph.exportPng", json!({ "sheet_id": "g-xy", "width_px": 120, "height_px": 90, "dpi": 150 }));
    assert_eq!((&ok_png.payload["width_px"], &ok_png.payload["height_px"], &ok_png.payload["dpi"]), (&json!(120), &json!(90), &json!(150)));
    assert_eq!(
        ok_cmd(&mut session, "export.tiff", json!({ "sheet_id": "g-xy", "width_px": 120, "height_px": 90, "dpi": 300.0 })).payload["dpi"],
        300
    );
    assert_eq!(session.undo_depth(), undo_before);
}

#[test]
fn g11_graph_and_layout_export_emf_emit_valid_header_and_are_read_only() {
    let dir = TempDir::new("g11-emf");
    let mut session = seeded_sci_session();
    let (undo_before, redo_before) = (session.undo_depth(), session.redo_depth());

    let g_in_mem = ok_cmd(&mut session, "graph.exportEmf", json!({ "sheet_id": "g-xy" }));
    assert_eq!(g_in_mem.payload["bytes_written"], 0);
    assert_eq!(g_in_mem.payload["header_magic"], "0x464D4520");
    assert!(g_in_mem.payload["byte_len"].as_u64().unwrap() > 100);

    for (cmd_id, sheet_id, fname) in [("graph.exportEmf", "g-xy", "graph_out.emf"), ("layout.exportEmf", "lay-1", "layout_out.emf")] {
        let path = dir.child(fname);
        let out = ok_cmd(&mut session, cmd_id, json!({ "sheet_id": sheet_id, "path": path.to_string_lossy(), "return_bytes": true }));
        assert_eq!(out.payload["header_magic"], "0x464D4520");
        assert_eq!(out.payload["bytes_written"], out.payload["byte_len"]);
        let disk = std::fs::read(&path).unwrap();
        assert_eq!(decode_base64(out.payload["base64"].as_str().unwrap()), disk);
        assert!(
            disk.len() >= 88
                && u32::from_le_bytes(disk[0..4].try_into().unwrap()) == 1
                && u32::from_le_bytes(disk[40..44].try_into().unwrap()) == 0x464D_4520
        );
    }

    let _ = err_cmd(&mut session, "graph.exportEmf", json!({ "sheet_id": "lay-1" }));
    let _ = err_cmd(&mut session, "layout.exportEmf", json!({ "sheet_id": "g-xy" }));
    assert_eq!((session.undo_depth(), session.redo_depth()), (undo_before, redo_before));
}

#[test]
fn qol8_graph_canvas_presets_keep_typography_vs_proportional_and_undo_redo() {
    let mut session = seeded_sci_session();
    run_cmds(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "res-anova", "source_sheet_id": "col-1", "kind": "one_way_anova", "multiplicity": "games_howell" })),
            (
                "graph.setSpec",
                json!({ "sheet_id": "g-col", "spec": { "canvas_size_pt": { "width": 864.0, "height": 648.0 }, "x_axis": { "stroke_width_pt": 0.4 }, "legend": { "visible": true, "position_pt": [680.0, 80.0], "bordered": false } } }),
            ),
            (
                "graph.setSeries",
                json!({ "sheet_id": "g-xy", "series_index": 0, "marker": { "size_pt": 8.0, "stroke_width_pt": 0.4 }, "connecting_line": { "stroke_width_pt": 0.5 } }),
            ),
            ("graph.setSpec", json!({ "sheet_id": "g-xy", "spec": { "canvas_size_pt": { "width": 864.0, "height": 648.0 } } })),
            (
                "graph.addComparisonBrackets",
                json!({ "sheet_id": "g-col", "result_sheet_id": "res-anova", "significant_only": false, "font_size_pt": 10.0, "stroke_width_pt": 0.5 }),
            ),
            (
                "graph.addAnnotation",
                json!({ "sheet_id": "g-col", "annotation": GraphAnnotation::Shape { kind: AnnotationShapeKind::Rectangle, bounds_pt: RectPt::new(100.0, 100.0, 200.0, 100.0), stroke_color: Rgba8::BLACK, stroke_width_pt: 0.4, dash: LineDashStyle::Solid, fill_color: None } }),
            ),
        ],
    );

    let single_pt = FigureCanvasPreset::SingleColumn88mm.dimensions_pt();
    let keep_out = ok_cmd(
        &mut session,
        "graph.applyCanvasPreset",
        json!({ "sheet_id": "g-col", "preset": "SingleColumn88mm", "resize_mode": "KeepTypographyPt" }),
    );
    assert!(
        (keep_out.payload["width_pt"].as_f64().unwrap() - single_pt.width).abs() < 1e-3
            && (keep_out.payload["height_pt"].as_f64().unwrap() - single_pt.height).abs() < 1e-3
    );
    let g = gs(&session, "g-col");
    assert_eq!(g.spec.comparisons[0].font_size_pt, 10.0);
    assert!(
        g.spec.x_axis.stroke_width_pt >= 0.25
            && g.spec.comparisons[0].stroke_width_pt >= 0.25
            && g.spec.legend.position_pt.unwrap().0 < single_pt.width
    );

    ok_cmd(&mut session, "edit.undo", json!({}));
    assert!((gs(&session, "g-col").spec.canvas_size_pt.width - 864.0).abs() < 1e-6);
    ok_cmd(&mut session, "edit.redo", json!({}));
    assert!((gs(&session, "g-col").spec.canvas_size_pt.width - single_pt.width).abs() < 1e-3);

    ok_cmd(&mut session, "edit.undo", json!({}));
    let prop_out = ok_cmd(
        &mut session,
        "graph.applyCanvasPreset",
        json!({ "sheet_id": "g-col", "preset": "SingleColumn88mm", "resize_mode": "ProportionalScale" }),
    );
    let issues = prop_out.payload["issues"].as_array().unwrap();
    assert!(issues.iter().any(|i| i["code"] == "min_font_size") && issues.iter().any(|i| i["code"] == "hairline_stroke"));
    assert!(gs(&session, "g-col").spec.comparisons[0].font_size_pt < 5.0 && gs(&session, "g-col").spec.x_axis.stroke_width_pt < 0.25);

    ok_cmd(&mut session, "graph.applyCanvasPreset", json!({ "sheet_id": "g-xy", "preset": "SingleColumn88mm", "resize_mode": "KeepTypographyPt" }));
    let GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } = &gs(&session, "g-xy").spec.series[0].gdo else { panic!("expected marker") };
    assert!((m.size_pt - 8.0).abs() < 1e-6);
    run_cmds(
        &mut session,
        &[
            ("edit.undo", json!({})),
            ("graph.applyCanvasPreset", json!({ "sheet_id": "g-xy", "preset": "SingleColumn88mm", "resize_mode": "ProportionalScale" })),
        ],
    );
    let GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } = &gs(&session, "g-xy").spec.series[0].gdo else { panic!("expected marker") };
    assert!(m.size_pt < 4.0);
}

#[test]
fn qol8_layout_canvas_presets_preflight_and_all_presets() {
    let mut session = seeded_sci_session();
    run_cmds(
        &mut session,
        &[
            (
                "graph.setSpec",
                json!({ "sheet_id": "g-col", "spec": { "canvas_size_pt": { "width": 864.0, "height": 648.0 }, "x_axis": { "stroke_width_pt": 0.4 } } }),
            ),
            ("graph.applyCanvasPreset", json!({ "sheet_id": "g-col", "preset": "SingleColumn88mm", "resize_mode": "ProportionalScale" })),
        ],
    );

    let single_pt = FigureCanvasPreset::SingleColumn88mm.dimensions_pt();
    let mut layout_doc = session.document().clone();
    layout_doc
        .add_layout_sheet(
            LayoutSheet::new(
                SheetId::new("lay-big"),
                "Big Layout",
                LayoutSpec {
                    width: 864.0,
                    height: 648.0,
                    unit: PhysicalUnit::Points,
                    items: vec![
                        LayoutItem::LiveGraph {
                            id: String::from("panel-a"),
                            graph_sheet_id: SheetId::new("g-col"),
                            bounds_pt: RectPt::new(40.0, 40.0, 400.0, 300.0),
                            scale_percent: 100.0,
                            badge_override: None,
                        },
                        LayoutItem::TextCallout {
                            id: String::from("callout-a"),
                            markdown: String::from("Mean +/- SD"),
                            bounds_pt: RectPt::new(480.0, 40.0, 260.0, 80.0),
                            font_size_pt: 10.0,
                        },
                    ],
                    ..LayoutSpec::default()
                },
            )
            .unwrap(),
        )
        .unwrap();
    let mut s = Session::from_document(layout_doc);

    let lay_keep =
        ok_cmd(&mut s, "layout.applyCanvasPreset", json!({ "sheet_id": "lay-big", "preset": "SingleColumn88mm", "resize_mode": "KeepTypographyPt" }));
    assert!((lay_keep.payload["width_pt"].as_f64().unwrap() - single_pt.width).abs() < 1e-3);
    let LayoutItem::TextCallout { font_size_pt, bounds_pt, .. } = &ls(&s, "lay-big").spec.items[1] else { panic!("expected TextCallout") };
    assert!(*font_size_pt == 10.0 && bounds_pt.x < single_pt.width);

    ok_cmd(&mut s, "edit.undo", json!({}));
    assert!((ls(&s, "lay-big").spec.page_size_pt().width - 864.0).abs() < 1e-6);
    ok_cmd(&mut s, "edit.redo", json!({}));
    assert!((ls(&s, "lay-big").spec.page_size_pt().width - single_pt.width).abs() < 1e-3);
    ok_cmd(&mut s, "edit.undo", json!({}));

    let lay_prop = ok_cmd(
        &mut s,
        "layout.applyCanvasPreset",
        json!({ "sheet_id": "lay-big", "preset": "SingleColumn88mm", "resize_mode": "ProportionalScale" }),
    );
    assert!(lay_prop.payload["issues"].as_array().unwrap().iter().any(|i| i["code"] == "min_font_size"));

    let (undo_before, redo_before) = (s.undo_depth(), s.redo_depth());
    let pf_graph = ok_cmd(&mut s, "graph.preflightCheck", json!({ "sheet_id": "g-col" }));
    assert_eq!(pf_graph.payload["sheet_id"], "g-col");
    assert!(pf_graph.payload["issue_count"].as_u64().unwrap() >= 1 && pf_graph.payload["passed"] == false);
    let pf_layout = ok_cmd(&mut s, "graph.preflightCheck", json!({ "sheet_id": "lay-big" }));
    assert!(pf_layout.payload["sheet_id"] == "lay-big" && pf_layout.payload["passed"] == false);
    assert_eq!((s.undo_depth(), s.redo_depth()), (undo_before, redo_before));

    for preset_name in ["SingleColumn88mm", "ColumnAndHalf130mm", "DoubleColumn180mm", "FullPagePortrait", "Slide16x9", "PosterPanel"] {
        let expected_pt = FigureCanvasPreset::from_name(preset_name).unwrap().dimensions_pt();
        for (cmd_id, sheet_id) in [("graph.applyCanvasPreset", "g-xy"), ("layout.applyCanvasPreset", "lay-big")] {
            let out = ok_cmd(&mut s, cmd_id, json!({ "sheet_id": sheet_id, "preset": preset_name, "resize_mode": "KeepTypographyPt" }));
            assert!((out.payload["width_pt"].as_f64().unwrap() - expected_pt.width).abs() < 1e-3);
            assert!((out.payload["height_pt"].as_f64().unwrap() - expected_pt.height).abs() < 1e-3);
        }
    }

    // AUD-02-09: proportional scale clamps tiny TextCallout font_size_pt >= 0.5 and keeps layout editable.
    run_cmds(
        &mut s,
        &[
            ("layout.create", json!({ "sheet_id": "lay-clamp", "width": 2000.0, "height": 2000.0, "unit": "pt" })),
            (
                "layout.addPanel",
                json!({ "sheet_id": "lay-clamp", "kind": "text", "markdown": "Small note", "font_size_pt": 1.0, "bounds_pt": [10.0, 10.0, 100.0, 20.0] }),
            ),
            ("layout.applyCanvasPreset", json!({ "sheet_id": "lay-clamp", "preset": "SingleColumn88mm", "resize_mode": "proportional_scale" })),
        ],
    );
    let LayoutItem::TextCallout { font_size_pt, .. } = &ls(&s, "lay-clamp").spec.items[0] else { panic!("expected TextCallout") };
    assert!(*font_size_pt >= 0.5);
    ok_cmd(
        &mut s,
        "layout.addPanel",
        json!({ "sheet_id": "lay-clamp", "kind": "text", "markdown": "Follow-up", "bounds_pt": [5.0, 5.0, 40.0, 15.0] }),
    );

    // AUD-02-13: layout panel IDs stay unique after deletion (auto addPanel + edit.pasteResultTable) and explicit duplicates fail.
    run_cmds(
        &mut s,
        &[
            ("stats.run", json!({ "sheet_id": "res-desc", "source_sheet_id": "col-1", "kind": "descriptive" })),
            ("layout.create", json!({ "sheet_id": "lay-id" })),
            ("layout.addPanel", json!({ "sheet_id": "lay-id", "kind": "text", "markdown": "One" })),
            ("layout.addPanel", json!({ "sheet_id": "lay-id", "kind": "text", "markdown": "Two" })),
        ],
    );
    let rem = ls(&s, "lay-id").spec.items[1].clone();
    run_cmds(
        &mut s,
        &[
            ("layout.setSpec", json!({ "sheet_id": "lay-id", "spec": { "items": [rem] } })),
            ("layout.addPanel", json!({ "sheet_id": "lay-id", "kind": "text", "markdown": "Three" })),
        ],
    );
    let items = &ls(&s, "lay-id").spec.items;
    assert!(items.len() == 2 && items[0].id() != items[1].id());
    assert_ne!(
        ok_cmd(&mut s, "edit.pasteResultTable", json!({ "source_sheet_id": "res-desc", "target_sheet_id": "lay-id" })).payload["panel_id"],
        "panel-2"
    );
    assert_bad_input(&mut s, "layout.addPanel", json!({ "sheet_id": "lay-id", "kind": "text", "markdown": "Dup", "panel_id": "panel-2" }));
}

#[test]
fn row_edits_remap_factorial_dunnett_baseline_window_and_refuse_split_baseline() {
    use curvebook_doc::{AnalysisKind, BaselineKind, CellCoord, MultiplicityMethod, ResultStatus, TransformAnalysisSpec};

    // 1. Grouped two-way ANOVA with Dunnett against row 0 ("Vehicle"): sorting by row title
    //    moves Vehicle to row 2; Dunnett must still compare against Vehicle.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "g1", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 2 }));
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "g1", "titles": ["Vehicle", "Low", "High"] }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "g1", "titles": ["C1", "C2"] }));
    let grouped_vals = [
        (0, 0, 0, 1.0),
        (0, 0, 1, 1.2),
        (0, 1, 0, 1.5),
        (0, 1, 1, 1.7),
        (1, 0, 0, 4.0),
        (1, 0, 1, 4.3),
        (1, 1, 0, 4.8),
        (1, 1, 1, 5.0),
        (2, 0, 0, 9.0),
        (2, 0, 1, 9.4),
        (2, 1, 0, 9.8),
        (2, 1, 1, 10.1),
    ];
    for (r, c, sc, v) in grouped_vals {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "g1", "row": r, "col": c, "subcol": sc, "value": v }));
    }
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-dunnett",
            "source_sheet_id": "g1",
            "kind": "two_way_anova",
            "multiplicity": "dunnett",
            "control_column": 0
        }),
    );
    let before_cmp = s.document().result_sheet(&SheetId::new("res-dunnett")).unwrap().pairwise_comparisons.clone();
    assert!(!before_cmp.is_empty());
    assert!(before_cmp.iter().all(|c| c.label_a.contains("Vehicle") || c.label_b.contains("Vehicle")));

    ok_cmd(&mut s, "table.sortRows", json!({ "sheet_id": "g1", "by": "row_title", "direction": "asc" }));
    let res_after = s.document().result_sheet(&SheetId::new("res-dunnett")).unwrap();
    assert_eq!(res_after.status, ResultStatus::UpToDate);
    if let AnalysisKind::FactorialAnova(fac) = &res_after.analysis.kind {
        assert_eq!(fac.multiplicity.method, MultiplicityMethod::Dunnett { control_column: 2 });
    } else {
        panic!("expected FactorialAnova");
    }
    assert!(
        res_after.pairwise_comparisons.iter().all(|c| c.label_a.contains("Vehicle") || c.label_b.contains("Vehicle")),
        "Dunnett must still compare against Vehicle after sorting rows; got {:?}",
        res_after.pairwise_comparisons
    );

    // 2. RemoveBaseline with RowRangeMean(0..=2) shifts on insertRows(at_row=0) and refuses split.
    let mut s_base = Session::new();
    ok_cmd(&mut s_base, "sheet.createData", json!({ "sheet_id": "c1", "kind": "column", "cols": 1, "rows": 5 }));
    for (r, v) in [1.0, 2.0, 3.0, 10.0, 20.0].into_iter().enumerate() {
        ok_cmd(&mut s_base, "table.setCell", json!({ "sheet_id": "c1", "row": r, "col": 0, "value": v }));
    }
    ok_cmd(
        &mut s_base,
        "transform.run",
        json!({
            "sheet_id": "res-base",
            "source_sheet_id": "c1",
            "kind": "remove_baseline",
            "baseline_kind": { "RowRangeMean": { "start_row": 0, "end_row": 2 } }
        }),
    );
    let base_vals = |sess: &Session, rows: &[usize]| -> Vec<f64> {
        let ad = sess.document().result_sheet(&SheetId::new("res-base")).unwrap().analyzable_data.as_ref().unwrap();
        rows.iter().map(|&r| ad.cell(CellCoord::new(r, 0, 0)).unwrap().active_number().unwrap()).collect()
    };
    assert_eq!(base_vals(&s_base, &[0, 1, 2, 3, 4]), vec![-1.0, 0.0, 1.0, 8.0, 18.0]);

    ok_cmd(&mut s_base, "table.insertRows", json!({ "sheet_id": "c1", "at_row": 0, "count": 1 }));
    let res_base = s_base.document().result_sheet(&SheetId::new("res-base")).unwrap();
    if let AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
        baseline_kind: Some(BaselineKind::RowRangeMean { start_row, end_row }),
        ..
    }) = &res_base.analysis.kind
    {
        assert_eq!((*start_row, *end_row), (1, 3));
    } else {
        panic!("expected RowRangeMean");
    }
    assert_eq!(base_vals(&s_base, &[1, 2, 3, 4, 5]), vec![-1.0, 0.0, 1.0, 8.0, 18.0]);

    // Inserting inside the middle of the shifted window (at_row=2 splits 1..=3) must fail with Conflict.
    let split_err = s_base.execute("table.insertRows", json!({ "sheet_id": "c1", "at_row": 2, "count": 1 })).expect_err("split baseline must fail");
    assert_eq!(split_err.code, ErrorCode::Conflict);
}

#[test]
fn grouped_insert_column_preserves_dunnett_row_control_preselected_pairs_and_brackets() {
    use curvebook_doc::{AnalysisKind, MultiplicityMethod, ResultStatus};

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "g1", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 2 }));
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "g1", "titles": ["Vehicle", "Low", "High"] }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "g1", "titles": ["C1", "C2"] }));
    for (r, base) in [(0, 1.0), (1, 5.0), (2, 10.0)] {
        for c in 0..2 {
            let offset = (c as f64) * 3.0;
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "g1", "row": r, "col": c, "subcol": 0, "value": base + offset }));
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "g1", "row": r, "col": c, "subcol": 1, "value": base + offset + 0.4 }));
        }
    }

    // 1. Dunnett against Low (row index 1, control_factor: None).
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-dunnett",
            "source_sheet_id": "g1",
            "kind": "two_way_anova",
            "multiplicity": "dunnett",
            "control_column": 1
        }),
    );

    // 2. Preselected pair Vehicle:C1 (0*2+0=0) vs Low:C1 (1*2+0=2).
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-pre",
            "source_sheet_id": "g1",
            "kind": "two_way_anova",
            "comparison_family_mode": "preselected_pairs",
            "preselected_pairs": [[0, 2]],
            "multiplicity": "bonferroni"
        }),
    );

    // 3. Per-slice cell comparisons with brackets on all 3 rows: (0,1), (2,3), (4,5).
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-cells",
            "source_sheet_id": "g1",
            "kind": "two_way_anova",
            "comparison_family_mode": "per_slice_families",
            "multiplicity": "tukey"
        }),
    );
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gr-1", "data_sheet_id": "g1" }));
    for (a, b) in [(0, 1), (2, 3), (4, 5)] {
        ok_cmd(&mut s, "graph.addComparisonBrackets", json!({ "sheet_id": "gr-1", "result_sheet_id": "res-cells", "group_a": a, "group_b": b }));
    }

    // Insert a blank column at 0.
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "g1", "at_col": 0, "title": "New" }));

    // CB-1641: Dunnett control stays row 1 ("Low").
    let dunnett_rs = s.document().result_sheet(&SheetId::new("res-dunnett")).unwrap();
    if let AnalysisKind::FactorialAnova(fac) = &dunnett_rs.analysis.kind {
        assert_eq!(fac.multiplicity.method, MultiplicityMethod::Dunnett { control_column: 1 });
    } else {
        panic!("expected FactorialAnova");
    }
    assert!(dunnett_rs.pairwise_comparisons.iter().all(|c| c.label_a.contains("Low") || c.label_b.contains("Low")));

    // CB-1554: All 3 brackets survive and remap from (0,1),(2,3),(4,5) -> (1,2),(4,5),(7,8).
    let brackets: Vec<(usize, usize)> =
        s.document().graph_sheet(&SheetId::new("gr-1")).unwrap().spec.comparisons.iter().map(|c| (c.group_a, c.group_b)).collect();
    assert_eq!(brackets, vec![(1, 2), (4, 5), (7, 8)]);

    // Fill the new column 0 so all 3 columns are active.
    for (r, v) in [(0, 20.0), (1, 25.0), (2, 30.0)] {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "g1", "row": r, "col": 0, "subcol": 0, "value": v }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "g1", "row": r, "col": 0, "subcol": 1, "value": v + 0.5 }));
    }

    // CB-1641: preselected pair is now (1, 4) and compares Vehicle:C1 vs Low:C1.
    let pre_rs = s.document().result_sheet(&SheetId::new("res-pre")).unwrap();
    assert_eq!(pre_rs.status, ResultStatus::UpToDate);
    if let AnalysisKind::FactorialAnova(fac) = &pre_rs.analysis.kind {
        assert_eq!(fac.preselected_pairs, vec![(1, 4)]);
    } else {
        panic!("expected FactorialAnova");
    }
    let cmp = &pre_rs.pairwise_comparisons[0];
    assert!(
        (cmp.label_a == "Vehicle:C1" && cmp.label_b == "Low:C1") || (cmp.label_b == "Vehicle:C1" && cmp.label_a == "Low:C1"),
        "expected Vehicle:C1 vs Low:C1, got {} vs {}",
        cmp.label_a,
        cmp.label_b
    );

    // CB-1554: remapped brackets match recomputed cell comparison records.
    let cell_pairs = &s.document().result_sheet(&SheetId::new("res-cells")).unwrap().pairwise_comparisons;
    for (a, b) in brackets {
        assert!(
            cell_pairs.iter().any(|p| (p.group_a == a && p.group_b == b) || (p.group_a == b && p.group_b == a)),
            "bracket ({a}, {b}) must match a recomputed comparison record"
        );
    }
}

#[test]
fn transform_chain_and_default_two_group_remap_across_column_and_row_edits() {
    use curvebook_doc::{PointStyleOverride, ResultStatus};

    // CB-1642: table (A, B, C) -> log transform -> t-test(B vs C) + graph(A, B, C) with point override.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "t1", "kind": "column", "cols": 3, "rows": 4 }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "t1", "titles": ["A", "B", "C"] }));
    for (r, (a, b, c)) in [(1.0, 10.0, 30.0), (2.0, 12.0, 35.0), (3.0, 11.0, 32.0), (4.0, 13.0, 38.0)].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "t1", "row": r, "col": 0, "value": a }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "t1", "row": r, "col": 1, "value": b }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "t1", "row": r, "col": 2, "value": c }));
    }
    ok_cmd(&mut s, "transform.run", json!({ "sheet_id": "tx-log", "source_sheet_id": "t1", "kind": "math", "y_transform": "log10" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-t", "source_sheet_id": "tx-log", "kind": "unpaired_t", "selected_data_sets": [1, 2] }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gr-tx", "data_sheet_id": "tx-log" }));
    {
        let mut doc = s.document().clone();
        doc.graph_sheet_mut(&SheetId::new("gr-tx")).unwrap().spec.point_overrides.push(PointStyleOverride {
            series_index: 1,
            point_index: 1,
            subcol: None,
            fill_color: Some(curvebook_palette::Rgba8::rgb(255, 0, 0)),
            ..Default::default()
        });
        s = Session::from_document(doc);
    }
    let p_before = s.document().result_sheet(&SheetId::new("res-t")).unwrap().scalars.iter().find(|sc| sc.key == "PValue").unwrap().value;

    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "t1", "at_col": 0, "title": "New" }));
    let res_t = s.document().result_sheet(&SheetId::new("res-t")).unwrap();
    assert_eq!(res_t.status, ResultStatus::UpToDate);
    assert_eq!(res_t.analysis.selected_data_sets, vec![2, 3], "downstream t-test must shift from [1,2] to [2,3]");
    let p_after = res_t.scalars.iter().find(|sc| sc.key == "PValue").unwrap().value;
    assert!((p_before - p_after).abs() < 1e-12, "downstream t-test P value must stay unchanged ({p_before} vs {p_after})");

    let series_cols: Vec<usize> = s.document().graph_sheet(&SheetId::new("gr-tx")).unwrap().spec.series.iter().map(|sr| sr.data_set_index).collect();
    assert_eq!(series_cols, vec![1, 2, 3], "graph built on transform must shift series indices from [0,1,2] to [1,2,3]");

    // Row edit propagates to point overrides on graph built on transform.
    ok_cmd(&mut s, "table.insertRows", json!({ "sheet_id": "t1", "at_row": 0, "count": 1 }));
    let ov_after = &s.document().graph_sheet(&SheetId::new("gr-tx")).unwrap().spec.point_overrides[0];
    assert_eq!(ov_after.point_index, 2, "point override on transform graph must shift from row 1 to row 2");

    // CB-1644: default two-group test (empty selected_data_sets) keeps comparing A vs B after insertColumn at 0.
    let mut s2 = Session::new();
    ok_cmd(&mut s2, "sheet.createData", json!({ "sheet_id": "c2", "kind": "column", "cols": 2, "rows": 4 }));
    ok_cmd(&mut s2, "table.setGroupTitles", json!({ "sheet_id": "c2", "titles": ["A", "B"] }));
    for (r, (a, b)) in [(1.0, 10.0), (2.0, 11.0), (3.0, 12.0), (4.0, 13.0)].into_iter().enumerate() {
        ok_cmd(&mut s2, "table.setCell", json!({ "sheet_id": "c2", "row": r, "col": 0, "value": a }));
        ok_cmd(&mut s2, "table.setCell", json!({ "sheet_id": "c2", "row": r, "col": 1, "value": b }));
    }
    ok_cmd(&mut s2, "stats.run", json!({ "sheet_id": "res-def", "source_sheet_id": "c2", "kind": "unpaired_t" }));
    let p_def_before = s2.document().result_sheet(&SheetId::new("res-def")).unwrap().scalars.iter().find(|sc| sc.key == "PValue").unwrap().value;

    ok_cmd(&mut s2, "table.insertColumn", json!({ "sheet_id": "c2", "at_col": 0, "title": "New" }));
    for (r, v) in [100.0, 200.0, 300.0, 400.0].into_iter().enumerate() {
        ok_cmd(&mut s2, "table.setCell", json!({ "sheet_id": "c2", "row": r, "col": 0, "value": v }));
    }
    let res_def = s2.document().result_sheet(&SheetId::new("res-def")).unwrap();
    assert_eq!(res_def.status, ResultStatus::UpToDate);
    assert_eq!(res_def.analysis.selected_data_sets, vec![1, 2]);
    let p_def_after = res_def.scalars.iter().find(|sc| sc.key == "PValue").unwrap().value;
    assert!((p_def_before - p_def_after).abs() < 1e-12, "default two-group test must still compare A vs B");
}

#[test]
fn set_categorical_order_remaps_mv_factorial_dunnett_and_preselected_pairs() {
    use curvebook_doc::{AnalysisKind, MultiplicityMethod, ResultStatus};

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mv1", "kind": "multiple_variables", "cols": 3, "rows": 12 }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "mv1", "titles": ["Dose", "Sex", "Y"] }));
    let rows = [
        ("Vehicle", "M", 1.0),
        ("Vehicle", "M", 1.2),
        ("Vehicle", "F", 1.5),
        ("Vehicle", "F", 1.7),
        ("Low", "M", 4.0),
        ("Low", "M", 4.2),
        ("Low", "F", 4.6),
        ("Low", "F", 4.8),
        ("High", "M", 9.0),
        ("High", "M", 9.3),
        ("High", "F", 9.7),
        ("High", "F", 9.9),
    ];
    for (r, (dose, sex, y)) in rows.into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "mv1", "row": r, "col": 0, "value": dose }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "mv1", "row": r, "col": 1, "value": sex }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "mv1", "row": r, "col": 2, "value": y }));
    }
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-mv-dunnett",
            "source_sheet_id": "mv1",
            "kind": "two_way_anova",
            "multifactor_columns": [0, 1],
            "response_column": 2,
            "multiplicity": "dunnett",
            "control_column": 0
        }),
    );
    // Vehicle:M = 0*2+0 = 0, Low:M = 1*2+0 = 2.
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-mv-pre",
            "source_sheet_id": "mv1",
            "kind": "two_way_anova",
            "multifactor_columns": [0, 1],
            "response_column": 2,
            "comparison_family_mode": "preselected_pairs",
            "preselected_pairs": [[0, 2]],
            "multiplicity": "bonferroni"
        }),
    );

    // Reorder Dose alphabetically: High=0, Low=1, Vehicle=2.
    ok_cmd(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "mv1", "col": 0, "order": "alphabetical" }));

    let dunnett_rs = s.document().result_sheet(&SheetId::new("res-mv-dunnett")).unwrap();
    assert_eq!(dunnett_rs.status, ResultStatus::UpToDate);
    if let AnalysisKind::FactorialAnova(fac) = &dunnett_rs.analysis.kind {
        assert_eq!(fac.multiplicity.method, MultiplicityMethod::Dunnett { control_column: 2 });
    } else {
        panic!("expected FactorialAnova");
    }
    assert!(
        dunnett_rs.pairwise_comparisons.iter().all(|c| c.label_a.contains("Vehicle") || c.label_b.contains("Vehicle")),
        "Dunnett must still compare against Vehicle after setCategoricalOrder; got {:?}",
        dunnett_rs.pairwise_comparisons
    );

    let pre_rs = s.document().result_sheet(&SheetId::new("res-mv-pre")).unwrap();
    assert_eq!(pre_rs.status, ResultStatus::UpToDate);
    // Vehicle:M is now 2*2+0 = 4, Low:M is still 1*2+0 = 2.
    if let AnalysisKind::FactorialAnova(fac) = &pre_rs.analysis.kind {
        assert_eq!(fac.preselected_pairs, vec![(4, 2)]);
    } else {
        panic!("expected FactorialAnova");
    }
    let cmp = &pre_rs.pairwise_comparisons[0];
    assert!(
        (cmp.label_a == "Vehicle:M" && cmp.label_b == "Low:M") || (cmp.label_b == "Vehicle:M" && cmp.label_a == "Low:M"),
        "expected Vehicle:M vs Low:M, got {} vs {}",
        cmp.label_a,
        cmp.label_b
    );
}

#[test]
fn grouped_append_and_duplicate_column_remap_preselected_pairs_and_brackets() {
    // CB-1554 & CB-1641: appending a column at the end of a Grouped table (`table.insertColumn`
    // without `at_col` or with `at_col == cols`, and `table.duplicateColumn`) changes the flat
    // cell stride `row * cols + col` and must still remap preselected_pairs and graph brackets
    // while extending matching graph series.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "g1", "title": "Grouped", "kind": "grouped", "cols": 2, "rows": 2, "replicates": 2 }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "g1", "titles": ["C1", "C2"] }));
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "g1", "titles": ["Vehicle", "Low"] }));
    let vals = [[(1.0, 1.2), (2.0, 2.3)], [(5.0, 5.4), (7.0, 7.3)]];
    for (r, row) in vals.iter().enumerate() {
        for (c, (v0, v1)) in row.iter().enumerate() {
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "g1", "row": r, "col": c, "subcol": 0, "value": v0 }));
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "g1", "row": r, "col": c, "subcol": 1, "value": v1 }));
        }
    }
    // 2x2 flat indices: Vehicle:C1 = 0, Vehicle:C2 = 1, Low:C1 = 2, Low:C2 = 3.
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-pre",
            "source_sheet_id": "g1",
            "kind": "two_way_anova",
            "comparison_family_mode": "preselected_pairs",
            "preselected_pairs": [[0, 2], [1, 3]],
            "multiplicity": "bonferroni"
        }),
    );
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gr1", "data_sheet_id": "g1" }));
    for (a, b) in [(0, 2), (1, 3)] {
        ok_cmd(&mut s, "graph.addComparisonBrackets", json!({ "sheet_id": "gr1", "result_sheet_id": "res-pre", "group_a": a, "group_b": b }));
    }

    // 1) Append column at the end via default `at_col: None` (cols: 2 -> 3).
    // Flat indices must shift: (0, 2) -> (0, 3), (1, 3) -> (1, 4).
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "g1", "title": "C3" }));
    for r in 0..2 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "g1", "row": r, "col": 2, "subcol": 0, "value": 9.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "g1", "row": r, "col": 2, "subcol": 1, "value": 9.5 + r as f64 }));
    }

    let pre_rs = s.document().result_sheet(&SheetId::new("res-pre")).unwrap();
    if let AnalysisKind::FactorialAnova(fac) = &pre_rs.analysis.kind {
        assert_eq!(fac.preselected_pairs, vec![(0, 3), (1, 4)], "append column must remap Grouped flat indices");
    } else {
        panic!("expected FactorialAnova");
    }
    let gr = s.document().graph_sheet(&SheetId::new("gr1")).unwrap();
    assert_eq!(gr.spec.series.len(), 3, "append column must still extend matching graph series");
    let pairs_after_append: Vec<(usize, usize)> = gr.spec.comparisons.iter().map(|c| (c.group_a, c.group_b)).collect();
    assert_eq!(pairs_after_append, vec![(0, 3), (1, 4)], "append column must remap Grouped graph brackets");

    // 2) Duplicate a column (appends at end, cols: 3 -> 4).
    // Flat indices must shift: (0, 3) -> (0, 4), (1, 4) -> (1, 5).
    ok_cmd(&mut s, "table.duplicateColumn", json!({ "sheet_id": "g1", "col": 0, "title": "C4" }));

    let pre_rs2 = s.document().result_sheet(&SheetId::new("res-pre")).unwrap();
    assert_eq!(pre_rs2.status, ResultStatus::UpToDate);
    if let AnalysisKind::FactorialAnova(fac) = &pre_rs2.analysis.kind {
        assert_eq!(fac.preselected_pairs, vec![(0, 4), (1, 5)], "duplicateColumn must remap Grouped flat indices");
    } else {
        panic!("expected FactorialAnova");
    }
    let gr2 = s.document().graph_sheet(&SheetId::new("gr1")).unwrap();
    assert_eq!(gr2.spec.series.len(), 4, "duplicateColumn must still extend matching graph series");
    let pairs_after_dup: Vec<(usize, usize)> = gr2.spec.comparisons.iter().map(|c| (c.group_a, c.group_b)).collect();
    assert_eq!(pairs_after_dup, vec![(0, 4), (1, 5)], "duplicateColumn must remap Grouped graph brackets");
}

#[test]
fn mv_update_params_retarget_custom_dsl_multiplicity_alternative_and_failure_reporting() {
    // CB-1685 (P1): updating selected_data_sets on an MV Welch t-test must clear default mv_* columns
    // and test the newly selected variable instead of the old default variable.
    let mut s = Session::new();
    ok_cmd(
        &mut s,
        "sheet.createData",
        json!({ "sheet_id": "mv1", "kind": "multiple_variables", "cols": 3, "rows": 6 }),
    );
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "mv1", "titles": ["Group", "Weight", "Height"] }));
    let rows = [
        ("A", 10.0, 49.0),
        ("A", 11.0, 50.0),
        ("A", 12.0, 51.0),
        ("B", 30.0, 49.0),
        ("B", 31.0, 50.0),
        ("B", 32.0, 51.0),
    ];
    for (r, (g, w, h)) in rows.into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "mv1", "row": r, "col": 0, "value": g }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "mv1", "row": r, "col": 1, "value": w }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "mv1", "row": r, "col": 2, "value": h }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-w", "source_sheet_id": "mv1", "kind": "welch_t" }));
    let p_initial = s.document().result_sheet(&SheetId::new("res-w")).unwrap().scalars.iter().find(|sc| sc.key == "PValue").map(|sc| sc.value).unwrap();
    assert!((p_initial - 1.0).abs() < 1e-6, "default Height has identical means (P=1), got {p_initial}");

    // Update selected_data_sets to [0, 1] (Group + Weight) -> must now test Weight (P << 0.01).
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-w", "selected_data_sets": [0, 1] }));
    let p_updated = s.document().result_sheet(&SheetId::new("res-w")).unwrap().scalars.iter().find(|sc| sc.key == "PValue").map(|sc| sc.value).unwrap();
    assert!(p_updated < 0.01, "CB-1685: updated selected_data_sets=[0, 1] must test Weight (P < 0.01), got {p_updated}");

    // CB-1686: updating 4PL nonlinear fit with custom_dsl replaces builtin equation_id.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy1", "kind": "xy", "cols": 1, "rows": 5 }));
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "xy1", "values": [1.0, 2.0, 3.0, 4.0, 5.0] }));
    for (r, y) in [3.0, 5.0, 7.0, 9.0, 11.0].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "xy1", "row": r, "col": 0, "value": y }));
    }
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "fit1", "source_sheet_id": "xy1", "equation_id": "log_inhibitor_vs_response_4pl", "allow_failed": true }));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "fit1", "custom_dsl": "Y = A*X + B" }));
    if let AnalysisKind::NonlinearRegression(nl) = &s.document().result_sheet(&SheetId::new("fit1")).unwrap().analysis.kind {
        assert_eq!(nl.equation_id, "custom_dsl");
    } else {
        panic!("expected NonlinearRegression");
    }

    // CB-1691: switching Holm <-> Dunnett by name preserves control_column = 2.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "c3", "kind": "column", "cols": 3, "rows": 3 }));
    for (c, base) in [(0, 1.0), (1, 5.0), (2, 10.0)] {
        for r in 0..3 {
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "c3", "row": r, "col": c, "value": base + r as f64 }));
        }
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "aov1", "source_sheet_id": "c3", "kind": "one_way_anova", "multiplicity": "holm", "control_column": 2 }));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "aov1", "multiplicity": "dunnett" }));
    if let AnalysisKind::OneWayAnova(spec) = &s.document().result_sheet(&SheetId::new("aov1")).unwrap().analysis.kind {
        assert_eq!(spec.multiplicity.method, MultiplicityMethod::Dunnett { control_column: 2 });
    } else {
        panic!("expected OneWayAnova");
    }
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "aov1", "multiplicity": "holm" }));
    if let AnalysisKind::OneWayAnova(spec) = &s.document().result_sheet(&SheetId::new("aov1")).unwrap().analysis.kind {
        assert_eq!(spec.multiplicity.method, MultiplicityMethod::HolmBonferroni);
        assert_eq!(spec.multiplicity.control_column, Some(2));
    } else {
        panic!("expected OneWayAnova");
    }

    // CB-1692: alternative: null resets to two-sided, and contradictory two_tailed + alternative is rejected.
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "t1", "source_sheet_id": "c3", "kind": "unpaired_t", "selected_data_sets": [0, 1] }));
    let p_two = s.document().result_sheet(&SheetId::new("t1")).unwrap().scalars.iter().find(|sc| sc.key == "PValue").unwrap().value;
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "t1", "alternative": "less" }));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "t1", "alternative": null }));
    let p_reset = s.document().result_sheet(&SheetId::new("t1")).unwrap().scalars.iter().find(|sc| sc.key == "PValue").unwrap().value;
    assert!((p_reset - p_two).abs() < 1e-12, "alternative: null must restore two-sided P ({p_two}), got {p_reset}");
    let bad_alt = s.execute("analysis.updateParams", json!({ "sheet_id": "t1", "two_tailed": true, "alternative": "less" })).expect_err("contradictory tail options must fail");
    assert_eq!(bad_alt.code, ErrorCode::BadInput);

    // CB-1693 & CB-1850: analyze.run and table.recodeLevels report failed analyses and warnings.
    let recode_out = ok_cmd(&mut s, "table.recodeLevels", json!({ "sheet_id": "mv1", "col": 0, "mappings": { "B": "A" } }));
    assert_eq!(recode_out.payload["failed_count"].as_u64(), Some(1), "CB-1850: recodeLevels must report failed Welch t-test");
    assert!(!recode_out.warnings.is_empty());
    let run_out = ok_cmd(&mut s, "analyze.run", json!({}));
    assert_eq!(run_out.payload["failed_count"].as_u64(), Some(1), "CB-1693: analyze.run must report failed_count");
    assert!(!run_out.warnings.is_empty());

    // CB-1853: damaged native ZIP with unknown extension returns native project error, not prism/xlsx error.
    let mut zw = curvebook_format::zip::ZipWriter::new();
    zw.add_file("manifest.json", b"{not valid json".to_vec()).unwrap();
    let bad_zip = zw.finish().unwrap();
    let sniff_err = curvebook_engine::services::load_project_from_bytes(std::path::Path::new("study.curvebook.bak"), &bad_zip, false)
        .expect_err("damaged native zip must fail");
    assert!(
        !sniff_err.message().to_ascii_lowercase().contains("prism"),
        "CB-1853: damaged native archive must not fall through to prism error: {}",
        sniff_err.message()
    );

    // CB-1861: publication figure example Panel B 100 nM values match Panel A (-7.0 log M) means.
    let ex_session = curvebook_engine::examples::build_example_session(curvebook_engine::examples::ExampleProjectId::PublicationFigureLayout).unwrap();
    let d2 = ex_session.document().data_sheet(&SheetId::new("data-2")).unwrap();
    let mean_col = |col: usize| -> f64 {
        let vals: Vec<f64> = (0..6).filter_map(|r| d2.cell(CellCoord::new(r, col, 0)).and_then(|c| c.active_number())).collect();
        vals.iter().sum::<f64>() / vals.len() as f64
    };
    assert!((mean_col(1) - 9.4).abs() < 0.2, "CB-1861: Panel B Compound A 100 nM mean must match Panel A (~9.4%), got {}", mean_col(1));
    assert!((mean_col(2) - 48.6).abs() < 0.2, "CB-1861: Panel B Compound B 100 nM mean must match Panel A (~48.6%), got {}", mean_col(2));
}

#[test]
fn graph_commands_presets_linked_axes_overlays_and_resize_regressions() {
    use curvebook_doc::{AxisScale, EmbeddedTableStyle, GraphAnnotation, GraphicalDataObject, RectPt, SizePt};

    let mut s = Session::new();

    // Seed column data (3 groups) + XY data (2 series) + grouped data (2x2).
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "col1", "kind": "column", "cols": 3, "rows": 5 }));
    for (c, base) in [(0, 1.0), (1, 5.0), (2, 10.0)] {
        for r in 0..5 {
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "col1", "row": r, "col": c, "value": base + r as f64 }));
        }
    }
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy1", "kind": "xy", "cols": 2, "rows": 5 }));
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "xy1", "values": [1.0, 2.0, 3.0, 4.0, 5.0] }));
    for r in 0..5 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "xy1", "row": r, "col": 0, "value": 2.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "xy1", "row": r, "col": 1, "value": 10.0 + 2.0 * r as f64 }));
    }
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "grp1", "kind": "grouped", "cols": 2, "rows": 2, "replicates": 2 }));
    for r in 0..2 {
        for c in 0..2 {
            for sub in 0..2 {
                ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "grp1", "row": r, "col": c, "subcol": sub, "value": 3.0 + (r + c + sub) as f64 }));
            }
        }
    }

    // CB-1687: histogram Y title matches cumulative preset and updates unless user customized it.
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "freq1", "source_sheet_id": "col1", "kind": "frequency_distribution" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "ghist", "data_sheet_id": "freq1", "kind": "histogram", "option_id": "hist.cumulative" }));
    assert_eq!(s.document().graph_sheet(&SheetId::new("ghist")).unwrap().spec.y_axis.title.as_str(), "Cumulative count");
    ok_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "ghist", "kind": "histogram", "option_id": "hist.bars" }));
    assert_eq!(s.document().graph_sheet(&SheetId::new("ghist")).unwrap().spec.y_axis.title.as_str(), "Number of values");
    // Custom Y title must be preserved across preset switches.
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "ghist", "axis": "y", "title": "My Custom Y" }));
    ok_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "ghist", "kind": "histogram", "option_id": "hist.cumulative" }));
    assert_eq!(s.document().graph_sheet(&SheetId::new("ghist")).unwrap().spec.y_axis.title.as_str(), "My Custom Y");

    // CB-1696: grouped stacked graph rejects error_bar_metric via graph.setKind even without repeating option_id.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "ggrp", "data_sheet_id": "grp1", "kind": "grouped", "option_id": "grouped.stacked" }));
    let stacked_err = s
        .execute("graph.setKind", json!({ "sheet_id": "ggrp", "kind": "grouped", "error_bar_metric": "Sem" }))
        .expect_err("CB-1696: error_bar_metric must be rejected on stacked grouped graph");
    assert_eq!(stacked_err.code, ErrorCode::BadInput);

    // CB-1697: invalid or mismatched kind alongside option_id is rejected on graph.create and graph.setKind.
    for cmd_name in ["graph.create", "graph.setKind"] {
        let mut base = if cmd_name == "graph.create" {
            json!({ "sheet_id": "gbad", "data_sheet_id": "col1" })
        } else {
            ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gcol1", "data_sheet_id": "col1", "kind": "column" }));
            json!({ "sheet_id": "gcol1" })
        };
        base["kind"] = json!("no_such_kind");
        base["option_id"] = json!("col.violin");
        let e1 = s.execute(cmd_name, base.clone()).expect_err("CB-1697: unknown kind must fail");
        assert_eq!(e1.code, ErrorCode::BadInput);
        base["kind"] = json!("survival");
        let e2 = s.execute(cmd_name, base).expect_err("CB-1697: mismatched kind + option_id must fail");
        assert_eq!(e2.code, ErrorCode::BadInput);
    }

    // CB-1698: reset_series_style restores palette_slot and clears style_overrides.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gcol2", "data_sheet_id": "col1", "kind": "column", "option_id": "col.aligned_dot" }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gcol2", "series_index": 0, "color": "#ff0000", "marker": { "size_pt": 9.0 } }));
    let s0_before = &s.document().graph_sheet(&SheetId::new("gcol2")).unwrap().spec.series[0];
    assert!(s0_before.palette_slot.is_none(), "custom color clears palette_slot");
    assert!(s0_before.style_overrides.marker_size_pt, "custom marker size sets style_overrides.marker_size_pt");
    ok_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "gcol2", "kind": "column", "option_id": "col.box_whisker", "reset_series_style": true }));
    let s0 = &s.document().graph_sheet(&SheetId::new("gcol2")).unwrap().spec.series[0];
    assert_eq!(s0.palette_slot, Some(0), "CB-1698: reset_series_style must restore palette_slot");
    assert!(!s0.style_overrides.marker_size_pt, "CB-1698: reset_series_style must clear style_overrides");

    // CB-1695: Raincloud accepts marker updates; markerless BarWithReplicates rejects marker updates.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "grain", "data_sheet_id": "col1", "kind": "column", "option_id": "col.raincloud" }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "grain", "series_index": 0, "marker": { "size_pt": 6.5 } }));
    if let GraphicalDataObject::Raincloud { marker, .. } = &s.document().graph_sheet(&SheetId::new("grain")).unwrap().spec.series[0].gdo {
        assert!((marker.as_ref().unwrap().size_pt - 6.5).abs() < 1e-6, "CB-1695: Raincloud marker size must update");
    } else {
        panic!("expected Raincloud GDO");
    }
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gvio", "data_sheet_id": "col1", "kind": "column", "option_id": "col.violin" }));
    let bar_marker_err = s
        .execute("graph.setSeries", json!({ "sheet_id": "gvio", "series_index": 0, "marker": { "size_pt": 6.0 } }))
        .expect_err("CB-1695: markerless violin GDO must reject marker patch");
    assert_eq!(bar_marker_err.code, ErrorCode::BadInput);

    // CB-1689 & CB-1690: linkAxes aligns differing manual limits with warning; setSpec enforces scale and syncs limits.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gl1", "data_sheet_id": "xy1", "kind": "xy" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gl2", "data_sheet_id": "xy1", "kind": "xy" }));
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "gl1", "axis": "y", "min": 0.0, "max": 10.0 }));
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "gl2", "axis": "y", "min": 0.0, "max": 100.0 }));
    let link_out = ok_cmd(&mut s, "graph.linkAxes", json!({ "sheet_ids": ["gl1", "gl2"], "axis": "y" }));
    assert!(!link_out.warnings.is_empty(), "CB-1690: differing manual limits must emit warning");
    assert_eq!(s.document().graph_sheet(&SheetId::new("gl1")).unwrap().spec.y_axis.segments[0].max, Some(100.0));
    assert_eq!(s.document().graph_sheet(&SheetId::new("gl2")).unwrap().spec.y_axis.segments[0].max, Some(100.0));

    let mut bad_spec = s.document().graph_sheet(&SheetId::new("gl1")).unwrap().spec.clone();
    bad_spec.y_axis.segments[0].scale = AxisScale::Log10;
    let scale_err = s
        .execute("graph.setSpec", json!({ "sheet_id": "gl1", "spec": bad_spec }))
        .expect_err("CB-1689: graph.setSpec must refuse incompatible scale change on linked axis");
    assert_eq!(scale_err.code, ErrorCode::BadInput);

    let mut synced_spec = s.document().graph_sheet(&SheetId::new("gl1")).unwrap().spec.clone();
    synced_spec.y_axis.segments[0].min = Some(-5.0);
    synced_spec.y_axis.segments[0].max = Some(50.0);
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "gl1", "spec": synced_spec }));
    let gl2_y = &s.document().graph_sheet(&SheetId::new("gl2")).unwrap().spec.y_axis.segments[0];
    assert_eq!((gl2_y.min, gl2_y.max), (Some(-5.0), Some(50.0)), "CB-1689: graph.setSpec must sync linked axis limits");

    // CB-1699: comparison brackets reject nonexistent group pair.
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "aov1", "source_sheet_id": "col1", "kind": "one_way_anova", "multiplicity": "tukey" }));
    let bad_br = s
        .execute("graph.addComparisonBrackets", json!({ "sheet_id": "gcol2", "result_sheet_id": "aov1", "group_a": 7, "group_b": 9 }))
        .expect_err("CB-1699: nonexistent pair (7, 9) must fail");
    assert_eq!(bad_br.code, ErrorCode::BadInput);

    // CB-1719: formatSelectedPoints merges top-level shared fields with overrides and rejects conflicting clear+mode.
    ok_cmd(&mut s, "graph.formatSelectedPoints", json!({
        "sheet_id": "gl1",
        "hidden": true,
        "overrides": [{ "series_index": 0, "point_index": 1 }]
    }));
    let pt_ov = s.document().graph_sheet(&SheetId::new("gl1")).unwrap().spec
        .point_overrides
        .iter()
        .find(|p| p.series_index == 0 && p.point_index == 1)
        .expect("CB-1719: override must exist");
    assert!(pt_ov.hidden, "CB-1719: top-level hidden=true must apply to overrides");
    let conflict_err = s
        .execute("graph.formatSelectedPoints", json!({
            "sheet_id": "gl1",
            "clear": true,
            "mode": "merge",
            "overrides": [{ "series_index": 0, "point_index": 1 }]
        }))
        .expect_err("CB-1719: conflicting clear=true + mode=merge must fail");
    assert_eq!(conflict_err.code, ErrorCode::BadInput);

    // CB-1809 & CB-1817: all_series marker/line size/width edits do not create hidden markers/lines; `{}` restores default without style_overrides.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gxy", "data_sheet_id": "xy1", "kind": "xy", "option_id": "xy.scatter" }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gxy", "series_index": 1, "marker": null, "connecting_line": { "kind": "straight" } }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gxy", "all_series": true, "marker": { "size_pt": 8.0 } }));
    let gxy_s = &s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.series;
    if let GraphicalDataObject::ScatterAndLine { marker, .. } = &gxy_s[1].gdo {
        assert!(marker.is_none(), "CB-1809: all_series marker.size_pt must not resurrect hidden markers on series 1");
    }
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gxy", "all_series": true, "connecting_line": { "stroke_width_pt": 2.5 } }));
    let gxy_s = &s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.series;
    if let GraphicalDataObject::ScatterAndLine { line, .. } = &gxy_s[0].gdo {
        assert!(line.is_none(), "CB-1809: all_series connecting_line.stroke_width_pt must not add line to scatter-only series 0");
    }
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gxy", "series_index": 1, "marker": {} }));
    let s1 = &s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.series[1];
    assert!(matches!(&s1.gdo, GraphicalDataObject::ScatterAndLine { marker: Some(_), .. }));
    assert!(!s1.style_overrides.marker_shape && !s1.style_overrides.marker_size_pt, "CB-1817: re-enabling marker with {{}} must keep style_overrides false");

    // CB-1810: clear + all_series + result_sheet_id only clears matching overlay; replacing preserves shaded_ribbon when omitted.
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "fit_a", "source_sheet_id": "xy1", "equation_id": "straight_line", "selected_data_sets": [0] }));
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "fit_b", "source_sheet_id": "xy1", "equation_id": "straight_line", "selected_data_sets": [1] }));
    ok_cmd(&mut s, "graph.setRegressionOverlay", json!({ "sheet_id": "gxy", "series_index": 0, "result_sheet_id": "fit_a", "shaded_ribbon": false }));
    ok_cmd(&mut s, "graph.setRegressionOverlay", json!({ "sheet_id": "gxy", "series_index": 1, "result_sheet_id": "fit_b", "shaded_ribbon": true }));
    ok_cmd(&mut s, "graph.setRegressionOverlay", json!({ "sheet_id": "gxy", "series_index": 0, "result_sheet_id": "fit_a", "show_confidence_band": false }));
    assert!(!s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.series[0].regression_overlay.as_ref().unwrap().shaded_ribbon, "CB-1810: shaded_ribbon must be preserved when omitted");
    ok_cmd(&mut s, "graph.setRegressionOverlay", json!({ "sheet_id": "gxy", "all_series": true, "clear": true, "result_sheet_id": "fit_a" }));
    let gxy_s = &s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.series;
    assert!(gxy_s[0].regression_overlay.is_none(), "CB-1810: fit_a overlay must be cleared");
    assert!(gxy_s[1].regression_overlay.is_some(), "CB-1810: fit_b overlay must be preserved");

    // CB-1700 & CB-1722 (graph half): ProportionalScale scales line width, result-table font, figure_style overrides, and locked-aspect image uniformly.
    let png_b64 = encode_base64(&crate::graph_and_layout::encode_quadrant_png(50, 50));
    ok_cmd(&mut s, "graph.insertImage", json!({
        "sheet_id": "gxy",
        "bytes_base64": png_b64,
        "bounds_pt": [10.0, 10.0, 50.0, 50.0],
        "lock_aspect_ratio": true,
        "crop": { "left_pt": 2.0, "right_pt": 2.0, "top_pt": 2.0, "bottom_pt": 2.0 }
    }));
    let mut rspec = s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.clone();
    rspec.canvas_size_pt = SizePt::new(200.0, 200.0);
    rspec.figure_style.stroke_roles.axis_pt = Some(1.0);
    rspec.figure_style.type_roles.title_pt = Some(10.0);
    rspec.annotations.push(GraphAnnotation::LineOrArrow {
        start_pt: (10.0, 10.0),
        end_pt: (60.0, 60.0),
        arrowhead: true,
        dash: curvebook_palette::LineDashStyle::Solid,
        color: curvebook_palette::Rgba8::rgb(0, 0, 0),
        width_pt: Some(2.0),
    });
    rspec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("fit_a"),
        tab_id: None,
        bounds_pt: RectPt::new(10.0, 80.0, 80.0, 40.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle { font_size_pt: 8.0, ..Default::default() },
    });
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "gxy", "spec": rspec }));

    // Non-uniform ProportionalScale via graph.applyCanvasPreset tests CB-1700 and CB-1722 (graph half).
    let target = curvebook_doc::FigureCanvasPreset::Slide16x9.dimensions_pt();
    let sx = target.width / 200.0;
    let sy = target.height / 200.0;
    let scale_1d = sx.min(sy);
    assert!((sx - sy).abs() > 0.5, "Slide16x9 must be non-square for CB-1722");
    ok_cmd(&mut s, "graph.applyCanvasPreset", json!({
        "sheet_id": "gxy",
        "preset": "Slide16x9",
        "resize_mode": "ProportionalScale"
    }));
    let resized = &s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec;
    assert!((resized.figure_style.stroke_roles.axis_pt.unwrap() - scale_1d).abs() < 1e-4, "CB-1700: figure_style axis_pt must scale by scale_1d");
    assert!((resized.figure_style.type_roles.title_pt.unwrap() - 10.0 * scale_1d).abs() < 1e-3, "CB-1700: figure_style title_pt must scale by scale_1d");
    if let GraphAnnotation::LineOrArrow { width_pt, .. } = &resized.annotations[1] {
        assert!((width_pt.unwrap() - 2.0 * scale_1d).abs() < 1e-3, "CB-1700: LineOrArrow.width_pt must scale, got {width_pt:?}");
    } else {
        panic!("expected LineOrArrow");
    }
    if let GraphAnnotation::EmbeddedResultTable { style, .. } = &resized.annotations[2] {
        assert!((style.font_size_pt - 8.0 * scale_1d).abs() < 1e-3, "CB-1700: EmbeddedResultTable font_size_pt must scale, got {}", style.font_size_pt);
    } else {
        panic!("expected EmbeddedResultTable");
    }
    if let GraphAnnotation::EmbeddedImage { bounds_pt, crop, .. } = &resized.annotations[0] {
        let expected_side = 50.0 * scale_1d;
        let expected_x = 10.0 * sx + (50.0 * sx - expected_side) * 0.5;
        assert!((bounds_pt.width - bounds_pt.height).abs() < 1e-4, "CB-1722: locked-aspect graph image must stay square (got {}x{})", bounds_pt.width, bounds_pt.height);
        assert!((bounds_pt.width - expected_side).abs() < 1e-3, "CB-1722: uniform scale min(sx, sy) preserves aspect ratio");
        assert!((bounds_pt.x - expected_x).abs() < 1e-3, "CB-1722: image must be centered in scaled slot");
        assert!((crop.left_pt - 2.0 * scale_1d).abs() < 1e-3 && (crop.top_pt - 2.0 * scale_1d).abs() < 1e-3, "CB-1722: crop must scale uniformly with min(sx, sy)");
    } else {
        panic!("expected EmbeddedImage");
    }
}

#[test]
fn layout_equalize_resize_spec_panel_options_and_image_crop_regressions() {
    use curvebook_doc::{LayoutItem, PageOrientation, PhysicalUnit};

    let mut s = Session::new();

    // Two datasets with very different Y tick label widths -> different left plot margins.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d_small", "kind": "xy", "cols": 1, "rows": 3 }));
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d_small", "values": [1.0, 2.0, 3.0] }));
    for (r, y) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d_small", "row": r, "col": 0, "value": y }));
    }
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d_big", "kind": "xy", "cols": 1, "rows": 3 }));
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d_big", "values": [1.0, 2.0, 3.0] }));
    for (r, y) in [1_000_000.0, 2_000_000.0, 3_000_000.0].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d_big", "row": r, "col": 0, "value": y }));
    }
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g_small", "data_sheet_id": "d_small", "kind": "xy" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g_big", "data_sheet_id": "d_big", "kind": "xy" }));

    // CB-1721 (freeform + align_plot_origins): equalized panels actually draw at reported plot width.
    ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay_eq", "width": 500.0, "height": 500.0, "unit": "pt", "align_plot_origins": true }));
    let p_a = ok_cmd(&mut s, "layout.addPanel", json!({ "sheet_id": "lay_eq", "kind": "graph", "graph_sheet_id": "g_small", "bounds_pt": [20.0, 20.0, 220.0, 180.0] }));
    let p_b = ok_cmd(&mut s, "layout.addPanel", json!({ "sheet_id": "lay_eq", "kind": "graph", "graph_sheet_id": "g_big", "bounds_pt": [20.0, 220.0, 220.0, 180.0] }));
    // CB-1729: layout.addPanel returns panel_id.
    assert_eq!(p_a.payload["panel_id"].as_str(), Some("panel-1"));
    assert_eq!(p_b.payload["panel_id"].as_str(), Some("panel-2"));

    let eq_out = ok_cmd(&mut s, "layout.equalizeScaling", json!({ "sheet_id": "lay_eq", "mode": "match_smallest" }));
    let panels_arr = eq_out.payload["panels"].as_array().unwrap();
    let rep_w0 = panels_arr[0]["rendered_plot_width_pt"].as_f64().unwrap();
    let rep_w1 = panels_arr[1]["rendered_plot_width_pt"].as_f64().unwrap();
    assert!((rep_w0 - rep_w1).abs() < 0.5, "CB-1721: equalized freeform panels must have equal drawn plot widths ({rep_w0} vs {rep_w1})");
    // Verify against compiled layout scene clip rects.
    let compiled = curvebook_chart::compile_layout(s.document().layout_sheet(&SheetId::new("lay_eq")).unwrap(), s.document()).unwrap();
    let panel_axes_w = |scene: &curvebook_chart::ChartScene, panel_group: &str| -> f64 {
        let mut depth = 0usize;
        let mut panel_depth = None;
        let mut axes_depth = None;
        let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
        for prim in &scene.primitives {
            match prim {
                curvebook_chart::ScenePrimitive::PushGroup { id } => {
                    depth += 1;
                    if panel_depth.is_none() && id == panel_group {
                        panel_depth = Some(depth);
                    } else if panel_depth.is_some() && axes_depth.is_none() && id == "axes" {
                        axes_depth = Some(depth);
                    }
                }
                curvebook_chart::ScenePrimitive::PopGroup => {
                    if axes_depth == Some(depth) {
                        axes_depth = None;
                    }
                    if panel_depth == Some(depth) {
                        break;
                    }
                    depth = depth.saturating_sub(1);
                }
                curvebook_chart::ScenePrimitive::Path { path, .. } if axes_depth.is_some() => {
                    for cmd in &path.commands {
                        if let curvebook_chart::PathCmd::MoveTo(p) | curvebook_chart::PathCmd::LineTo(p) = cmd {
                            min_x = min_x.min(p.x);
                            max_x = max_x.max(p.x);
                        }
                    }
                }
                _ => {}
            }
        }
        assert!(min_x.is_finite() && max_x > min_x, "no axes found in {panel_group}");
        max_x - min_x
    };
    let drawn_w0 = panel_axes_w(&compiled, "panel-1");
    let drawn_w1 = panel_axes_w(&compiled, "panel-2");
    assert!((drawn_w0 - rep_w0).abs() < 0.5, "CB-1721: panel-1 drawn {drawn_w0} != reported {rep_w0}");
    assert!((drawn_w1 - rep_w1).abs() < 0.5, "CB-1721: panel-2 drawn {drawn_w1} != reported {rep_w1}");
    assert!((drawn_w0 - drawn_w1).abs() < 0.5, "CB-1721: aligned panels must draw at equal plot width ({drawn_w0} vs {drawn_w1})");

    // CB-1721 (protrusion_grid enabled): reported width must match actual protrusion-grid drawn width.
    ok_cmd(&mut s, "layout.setSpec", json!({ "sheet_id": "lay_eq", "spec": { "protrusion_grid": { "enabled": true } } }));
    let eq_pg = ok_cmd(&mut s, "layout.equalizeScaling", json!({ "sheet_id": "lay_eq", "mode": "match_smallest" }));
    let pg_rep_w0 = eq_pg.payload["panels"][0]["rendered_plot_width_pt"].as_f64().unwrap();
    let compiled_pg = curvebook_chart::compile_layout(s.document().layout_sheet(&SheetId::new("lay_eq")).unwrap(), s.document()).unwrap();
    let pg_drawn_w0 = panel_axes_w(&compiled_pg, "panel-1");
    assert!((pg_drawn_w0 - pg_rep_w0).abs() < 0.5, "CB-1721 (protrusion_grid): drawn {pg_drawn_w0} != reported {pg_rep_w0}");

    // CB-1729: layout.addPanel rejects inapplicable options per panel kind.
    assert_eq!(
        s.execute("layout.addPanel", json!({ "sheet_id": "lay_eq", "kind": "table", "source_sheet_id": "d_small", "badge_override": "X" })).unwrap_err().code,
        ErrorCode::BadInput
    );
    assert_eq!(
        s.execute("layout.addPanel", json!({ "sheet_id": "lay_eq", "kind": "table", "source_sheet_id": "d_small", "scale_percent": 50.0 })).unwrap_err().code,
        ErrorCode::BadInput
    );
    assert_eq!(
        s.execute("layout.addPanel", json!({ "sheet_id": "lay_eq", "kind": "graph", "graph_sheet_id": "g_small", "markdown": "ignored" })).unwrap_err().code,
        ErrorCode::BadInput
    );

    // CB-1730: replacing items via layout.setSpec prunes dangling keep_own_axis_label_panel_ids and protrusion_grid.placements.
    ok_cmd(&mut s, "layout.setSpec", json!({
        "sheet_id": "lay_eq",
        "spec": {
            "keep_own_axis_label_panel_ids": ["panel-2"],
            "protrusion_grid": { "placements": [{ "item_id": "panel-2", "row": 0, "col": 1 }] }
        }
    }));
    assert_eq!(s.document().layout_sheet(&SheetId::new("lay_eq")).unwrap().spec.keep_own_axis_label_panel_ids, vec!["panel-2"]);
    ok_cmd(&mut s, "layout.setSpec", json!({ "sheet_id": "lay_eq", "spec": { "items": [] } }));
    let pruned_spec = &s.document().layout_sheet(&SheetId::new("lay_eq")).unwrap().spec;
    assert!(pruned_spec.keep_own_axis_label_panel_ids.is_empty(), "CB-1730: keep_own_axis_label_panel_ids must be pruned");
    assert!(pruned_spec.protrusion_grid.placements.is_empty(), "CB-1730: protrusion_grid.placements must be pruned");

    // CB-1725: partial spec with portrait width/height on a landscape layout updates orientation and does not swap.
    ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay_land", "width": 200.0, "height": 100.0, "unit": "mm", "orientation": "landscape" }));
    ok_cmd(&mut s, "layout.setSpec", json!({ "sheet_id": "lay_land", "spec": { "width": 100.0, "height": 200.0 } }));
    let land_spec = &s.document().layout_sheet(&SheetId::new("lay_land")).unwrap().spec;
    assert_eq!(land_spec.orientation, PageOrientation::Portrait, "CB-1725: orientation must update from size");
    let land_pt = land_spec.page_size_pt();
    assert!((land_pt.width - PhysicalUnit::Millimeters.to_points(100.0)).abs() < 1e-4, "CB-1725: width must be 100mm, not swapped");
    assert!((land_pt.height - PhysicalUnit::Millimeters.to_points(200.0)).abs() < 1e-4, "CB-1725: height must be 200mm, not swapped");

    // CB-1726: changing only unit converts stored width & height so physical size stays constant.
    ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay_unit", "width": 174.0, "height": 120.0, "unit": "mm" }));
    let pt_before = s.document().layout_sheet(&SheetId::new("lay_unit")).unwrap().spec.page_size_pt();
    ok_cmd(&mut s, "layout.setSpec", json!({ "sheet_id": "lay_unit", "unit": "in" }));
    let after_top = &s.document().layout_sheet(&SheetId::new("lay_unit")).unwrap().spec;
    assert_eq!(after_top.unit, PhysicalUnit::Inches);
    assert!((after_top.page_size_pt().width - pt_before.width).abs() < 1e-4, "CB-1726: top-level unit change must preserve physical width");
    ok_cmd(&mut s, "layout.setSpec", json!({ "sheet_id": "lay_unit", "spec": { "unit": "Centimeters" } }));
    let after_spec = &s.document().layout_sheet(&SheetId::new("lay_unit")).unwrap().spec;
    assert_eq!(after_spec.unit, PhysicalUnit::Centimeters);
    assert!((after_spec.page_size_pt().width - pt_before.width).abs() < 1e-4, "CB-1726: partial spec unit change must preserve physical width");

    // CB-1722 (layout half) & CB-1727: locked-aspect layout image stays square on page preset change; cropping scales on updateImage resize.
    ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay_img", "width": 300.0, "height": 300.0, "unit": "pt" }));
    let png_b64 = encode_base64(&crate::graph_and_layout::encode_quadrant_png(100, 100));
    ok_cmd(&mut s, "layout.insertImage", json!({
        "sheet_id": "lay_img",
        "panel_id": "img1",
        "bytes_base64": png_b64,
        "bounds_pt": [20.0, 20.0, 200.0, 200.0],
        "lock_aspect_ratio": true,
        "crop": { "left_pt": 50.0, "right_pt": 0.0, "top_pt": 20.0, "bottom_pt": 0.0 }
    }));
    // CB-1727: halve width to 100pt -> crop.left_pt becomes 25pt; shrink to 40pt -> succeeds with left_pt == 10pt.
    ok_cmd(&mut s, "layout.updateImage", json!({ "sheet_id": "lay_img", "panel_id": "img1", "width_pt": 100.0 }));
    if let LayoutItem::EmbeddedImage { bounds_pt, crop, .. } = &s.document().layout_sheet(&SheetId::new("lay_img")).unwrap().spec.items[0] {
        assert!((bounds_pt.width - 100.0).abs() < 1e-6 && (bounds_pt.height - 100.0).abs() < 1e-6);
        assert!((crop.left_pt - 25.0).abs() < 1e-6 && (crop.top_pt - 10.0).abs() < 1e-6, "CB-1727: crop must scale proportionally");
    }
    ok_cmd(&mut s, "layout.updateImage", json!({ "sheet_id": "lay_img", "panel_id": "img1", "width_pt": 40.0 }));
    if let LayoutItem::EmbeddedImage { bounds_pt, crop, .. } = &s.document().layout_sheet(&SheetId::new("lay_img")).unwrap().spec.items[0] {
        assert!((bounds_pt.width - 40.0).abs() < 1e-6);
        assert!((crop.left_pt - 10.0).abs() < 1e-6, "CB-1727: shrinking below original crop must scale crop and succeed");
    }
    // CB-1722 (layout half): non-square canvas preset keeps locked-aspect layout image square.
    ok_cmd(&mut s, "layout.applyCanvasPreset", json!({ "sheet_id": "lay_img", "preset": "Slide16x9", "resize_mode": "ProportionalScale" }));
    if let LayoutItem::EmbeddedImage { bounds_pt, .. } = &s.document().layout_sheet(&SheetId::new("lay_img")).unwrap().spec.items[0] {
        assert!((bounds_pt.width - bounds_pt.height).abs() < 1e-4, "CB-1722: locked-aspect layout image must stay square (got {}x{})", bounds_pt.width, bounds_pt.height);
    }
}

#[test]
fn export_docx_notes_numbers_raster_dpi_stale_csv_pdf_and_emf_transparency_regressions() {
    use curvebook_doc::{GraphAnnotation, ResultStatus};
    use curvebook_engine::services::{
        DocxExportRequest, ExportArtifactFormat, ExportArtifactRequest, ExportTarget, RasterSizingPolicy,
        export_document_artifact, export_docx_artifact, resolve_strict_raster_target,
    };
    use curvebook_format::{CsvOptions, OoxmlVectorFormat};
    use curvebook_format::zip::ZipArchive;
    use curvebook_palette::{LineDashStyle, Rgba8};
    use curvebook_pdf::PdfExportOptions;

    let mut s = Session::new();

    // Seed column data with values around 12340..12400 for CB-1771 & Welch ANOVA for CB-1688.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "c_big", "kind": "column", "cols": 3, "rows": 4 }));
    for (r, v) in [12345.6, 12340.1, 12399.2, 12377.0].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "c_big", "row": r, "col": 0, "value": v }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "c_big", "row": r, "col": 1, "value": 12344.0 + r as f64 * 10.0 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "c_big", "row": r, "col": 2, "value": 12500.0 + r as f64 * 25.0 }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "desc1", "source_sheet_id": "c_big", "kind": "descriptive" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "welch1", "source_sheet_id": "c_big", "kind": "welch_anova", "multiplicity": "games_howell" }));

    let mk_docx = |figs: Vec<SheetId>, results: Vec<SheetId>, include_methods: bool, vector_format: OoxmlVectorFormat| DocxExportRequest {
        figure_sheet_ids: figs,
        result_sheet_ids: results,
        include_methods,
        methods_scope: curvebook_engine::methods_report::ReportScope::FullReport,
        title: None,
        vector_format,
        outline_text: false,
        dpi: 300,
    };

    // CB-1771: Word export does not round 12365.475 / 12340.1 / 12399.2 before the decimal point.
    let docx_desc = export_docx_artifact(
        s.document(),
        &mk_docx(Vec::new(), vec![SheetId::new("desc1")], false, OoxmlVectorFormat::PngWithSvg),
        None,
        "test",
    ).unwrap();
    let desc_zip = ZipArchive::from_bytes(&docx_desc.bytes).unwrap();
    let desc_xml = std::str::from_utf8(desc_zip.get("word/document.xml").unwrap()).unwrap();
    assert!(desc_xml.contains("12365.475"), "CB-1771: Word export must keep exact mean 12365.475:\n{desc_xml}");
    assert!(desc_xml.contains("12340.1"), "CB-1771: Word export must keep exact min 12340.1");
    assert!(desc_xml.contains("12399.2"), "CB-1771: Word export must keep exact max 12399.2");

    // CB-1688: Word export writes result table footnotes below each table (including with FullReport).
    let welch_notes: Vec<String> = s.document().result_sheet(&SheetId::new("welch1")).unwrap().tabs.iter().flat_map(|t| t.footnotes.clone()).collect();
    assert!(!welch_notes.is_empty(), "Welch ANOVA should produce table footnotes");
    let docx_welch = export_docx_artifact(
        s.document(),
        &mk_docx(Vec::new(), vec![SheetId::new("welch1")], true, OoxmlVectorFormat::PngWithSvg),
        None,
        "test",
    ).unwrap();
    let welch_zip = ZipArchive::from_bytes(&docx_welch.bytes).unwrap();
    let welch_xml = std::str::from_utf8(welch_zip.get("word/document.xml").unwrap()).unwrap();
    assert!(
        welch_xml.contains("Note: ") && welch_notes.iter().any(|n| welch_xml.contains(n.split_whitespace().next().unwrap_or(""))),
        "CB-1688: Word export must include result table footnotes below the table"
    );

    // CB-1779 & CB-1788: resolve_strict_raster_target calculates effective DPI from width_px when dpi is None.
    let scene_3_5in = curvebook_chart::ChartScene::new("fig", "Fig", 252.0, 180.0, None);
    let strict_target = resolve_strict_raster_target(&scene_3_5in, Some(2400), None, None).unwrap();
    assert_eq!(strict_target.width_px, 2400);
    assert_eq!(strict_target.dpi, 686, "CB-1779: 2400px on 3.5in (252pt) must compute 686 DPI, got {}", strict_target.dpi);
    let explicit_dpi_target = resolve_strict_raster_target(&scene_3_5in, Some(2400), None, Some(300)).unwrap();
    assert_eq!(explicit_dpi_target.dpi, 300, "explicit DPI must still be honored");

    // CB-1694: CSV, TSV, JSON, table.exportCsv, analysis.exportCsv, and analysis.exportJson all warn on pending/dirty result sheet.
    let mut dirty_doc = s.document().clone();
    dirty_doc.result_sheet_mut(&SheetId::new("desc1")).unwrap().status = ResultStatus::Dirty;
    let mut s = Session::from_document(dirty_doc);
    assert_eq!(s.document().result_sheet(&SheetId::new("desc1")).unwrap().status, ResultStatus::Dirty);

    let csv_cmd = ok_cmd(&mut s, "table.exportCsv", json!({ "sheet_id": "desc1" }));
    assert!(csv_cmd.warnings.iter().any(|w| w.contains("pending_result_sheet")), "CB-1694: table.exportCsv must warn pending_result_sheet, got {:?}", csv_cmd.warnings);
    let acsv_cmd = ok_cmd(&mut s, "analysis.exportCsv", json!({ "sheet_id": "desc1" }));
    assert!(acsv_cmd.warnings.iter().any(|w| w.contains("pending_result_sheet")), "CB-1694: analysis.exportCsv must warn pending_result_sheet");
    let ajson_cmd = ok_cmd(&mut s, "analysis.exportJson", json!({ "sheet_id": "desc1" }));
    assert!(ajson_cmd.warnings.iter().any(|w| w.contains("pending_result_sheet")), "CB-1694: analysis.exportJson must warn pending_result_sheet");

    let tsv_art = export_document_artifact(
        s.document(),
        &ExportArtifactRequest::new(
            ExportTarget::Explicit(SheetId::new("desc1")),
            ExportArtifactFormat::Csv { options: CsvOptions::tsv(), tab_id: None, tab_index: None, tidy: false },
        ),
        None,
        "test",
    ).unwrap();
    assert!(tsv_art.warnings.iter().any(|w| w.code == "pending_result_sheet"), "CB-1694: TSV export must emit pending_result_sheet warning");
    let json_art = export_document_artifact(
        s.document(),
        &ExportArtifactRequest::new(
            ExportTarget::Explicit(SheetId::new("desc1")),
            ExportArtifactFormat::Json { pretty: false },
        ),
        None,
        "test",
    ).unwrap();
    assert!(json_art.warnings.iter().any(|w| w.code == "pending_result_sheet"), "CB-1694: JSON export must emit pending_result_sheet warning");

    // CB-1703 & CB-1781: unified PDF multi-page route + shared EMF transparency warning detects translucent lines AND text.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g_emf", "data_sheet_id": "c_big", "kind": "column" }));
    let mut gspec = s.document().graph_sheet(&SheetId::new("g_emf")).unwrap().spec.clone();
    gspec.annotations.push(GraphAnnotation::LineOrArrow {
        start_pt: (20.0, 20.0),
        end_pt: (120.0, 80.0),
        arrowhead: false,
        dash: LineDashStyle::Solid,
        color: Rgba8::rgba(200, 30, 30, 128),
        width_pt: Some(2.0),
    });
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g_emf", "spec": gspec }));

    let emf_art = export_document_artifact(
        s.document(),
        &ExportArtifactRequest::new(
            ExportTarget::Explicit(SheetId::new("g_emf")),
            ExportArtifactFormat::Emf { require_kind: None },
        ),
        None,
        "test",
    ).unwrap();
    assert!(
        emf_art.warnings.iter().any(|w| w.code == "emf_translucent_fill_flattened"),
        "CB-1781: standalone EMF export must warn on translucent stroke/line"
    );
    let docx_emf = export_docx_artifact(
        s.document(),
        &mk_docx(vec![SheetId::new("g_emf")], Vec::new(), false, OoxmlVectorFormat::Emf),
        None,
        "test",
    ).unwrap();
    assert!(
        docx_emf.warnings.iter().any(|w| w.code == "emf_translucent_fill_flattened"),
        "CB-1781 & CB-1703: OOXML EMF export must share transparency check and warn on translucent stroke/line"
    );

    // CB-1703: sheet_ids and all_graphs PDF exports both work through the unified route and fall back to project title.
    let pdf_all = export_document_artifact(
        s.document(),
        &ExportArtifactRequest::new(
            ExportTarget::AutoOrExplicit(None),
            ExportArtifactFormat::Pdf { options: PdfExportOptions::default(), all_graphs: true, sheet_ids: None },
        ),
        None,
        "test",
    ).unwrap();
    let pdf_ids = export_document_artifact(
        s.document(),
        &ExportArtifactRequest::new(
            ExportTarget::AutoOrExplicit(None),
            ExportArtifactFormat::Pdf { options: PdfExportOptions::default(), all_graphs: false, sheet_ids: Some(vec![SheetId::new("g_emf")]) },
        ),
        None,
        "test",
    ).unwrap();
    assert_eq!(pdf_all.page_count, 1);
    assert_eq!(pdf_ids.page_count, 1);
    assert_eq!(pdf_all.bytes, pdf_ids.bytes, "CB-1703: all_graphs and sheet_ids must produce identical PDF via one unified route");

    // Verify export_document_artifact PNG with width_px and dpi=None reports effective DPI in RasterMetadata.
    let png_art = export_document_artifact(
        s.document(),
        &ExportArtifactRequest::new(
            ExportTarget::Explicit(SheetId::new("g_emf")),
            ExportArtifactFormat::Png {
                width_px: Some(1200),
                height_px: None,
                dpi: None,
                sizing: RasterSizingPolicy::StrictLimits,
                transparent_bg: false,
                grayscale: false,
            },
        ),
        None,
        "test",
    ).unwrap();
    let png_meta = png_art.raster.unwrap();
    let expected_dpi = ((1200.0 / png_art.width_pt.unwrap()) * 72.0).round() as u16;
    assert_eq!(png_meta.dpi, expected_dpi, "CB-1779: PNG export with width_px only must mark effective DPI {expected_dpi}, got {}", png_meta.dpi);
}

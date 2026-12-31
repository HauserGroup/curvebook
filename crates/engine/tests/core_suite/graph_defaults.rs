#![allow(clippy::unwrap_used, clippy::panic)]
//! What a new graph looks like, and which edits count as the user's own choice of style.

use crate::prelude::*;
use curvebook_palette::MarkerShape;

fn session() -> Session {
    let mut s = Session::new();
    for (id, kind, rest) in [
        ("col", "column", json!({ "cols": 2, "rows": 5 })),
        ("grp", "grouped", json!({ "cols": 2, "rows": 2, "replicates": 3 })),
        ("nest", "nested", json!({ "cols": 2, "rows": 3 })),
    ] {
        let mut params = rest;
        params["sheet_id"] = json!(id);
        params["kind"] = json!(kind);
        ok_cmd(&mut s, "sheet.createData", params);
    }
    let paired = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 4).unwrap();
    let mut doc = s.document().clone();
    doc.data_sheets.push(DataSheet::new(SheetId::new("pair"), "Paired", TableArchetype::Column(paired)).unwrap());
    Session::from_document(doc)
}

fn spec<'a>(s: &'a Session, id: &str) -> &'a GraphSpec {
    &s.document().graph_sheet(&SheetId::new(id)).unwrap().spec
}

fn small_n(s: &Session, id: &str) -> Vec<Option<(ErrorBarMetric, SmallNErrorBars)>> {
    spec(s, id).series.iter().map(|x| x.y_error_bars.map(|eb| (eb.metric, eb.small_n))).collect()
}

fn is_bar(series: &SeriesSpec) -> bool {
    matches!(series.gdo, GraphicalDataObject::BarWithReplicates { .. })
}

#[test]
fn naming_the_default_kind_gives_the_same_graph_as_leaving_it_out() {
    for (table, kind) in [("col", "column"), ("pair", "column"), ("grp", "grouped"), ("nest", "column")] {
        let mut s = session();
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "omitted", "data_sheet_id": table, "initialized": true }));
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "named", "data_sheet_id": table, "kind": kind }));
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "started", "data_sheet_id": table, "initialized": false }));
        ok_cmd(&mut s, "graph.initialize", json!({ "sheet_id": "started", "kind": kind }));
        for id in ["named", "started"] {
            assert_eq!(spec(&s, id).series, spec(&s, "omitted").series, "{table}: `{id}` differs from the default graph");
            assert!(s.document().graph_sheet(&SheetId::new(id)).unwrap().initialized, "{table}: `{id}`");
        }
    }
}

#[test]
fn a_named_kind_is_kept_for_a_frequency_distribution() {
    let mut s = session();
    for (row, value) in [4.1, 5.2, 6.0, 5.5, 4.8].iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "col", "col": 0, "row": row, "value": value }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "freq", "source_sheet_id": "col", "kind": "frequency_distribution" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "auto", "data_sheet_id": "freq" }));
    assert_eq!(spec(&s, "auto").kind, GraphKind::Histogram);
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "named", "data_sheet_id": "freq", "kind": "column" }));
    assert_eq!(spec(&s, "named").kind, GraphKind::Column);
}

#[test]
fn set_kind_without_a_preset_restores_the_default_look() {
    for (table, kind, other) in [("col", "column", "col.violin"), ("pair", "column", "col.violin"), ("grp", "grouped", "grouped.interleaved")] {
        let mut s = session();
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": table, "initialized": true }));
        let fresh = spec(&s, "g").series.clone();
        ok_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "g", "kind": kind, "option_id": other }));
        assert_ne!(spec(&s, "g").series, fresh);
        ok_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "g", "kind": kind }));
        let gdos = |series: &[SeriesSpec]| series.iter().map(|x| std::mem::discriminant(&x.gdo)).collect::<Vec<_>>();
        assert_eq!(gdos(&spec(&s, "g").series), gdos(&fresh), "{table}");
    }
}

#[test]
fn stacking_a_grouped_graph_uses_bars_and_refuses_points() {
    let mut s = session();
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "grp", "initialized": true }));
    assert!(!spec(&s, "g").series.iter().any(is_bar));
    ok_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "g", "kind": "grouped", "grouped_arrangement": "stacked" }));
    assert_eq!(spec(&s, "g").grouped_arrangement, GroupedArrangement::Stacked);
    assert!(spec(&s, "g").series.iter().all(is_bar));

    let before = spec(&s, "g").clone();
    let err = s
        .execute("graph.setKind", json!({ "sheet_id": "g", "kind": "grouped", "option_id": "grouped.aligned_dot", "grouped_arrangement": "stacked" }))
        .expect_err("points cannot be stacked");
    assert_eq!(err.code, ErrorCode::BadInput);
    assert_eq!(err.details.as_ref().and_then(|d| d.get("pointer")), Some(&json!("/grouped_arrangement")));
    assert_eq!(*spec(&s, "g"), before);
}

#[test]
fn an_error_bar_the_caller_names_is_drawn_at_small_n() {
    use ErrorBarMetric::{ConfidenceInterval95 as Ci, Sd};
    use SmallNErrorBars::{Omit, Show};
    let mut s = session();
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "col", "initialized": true }));
    assert_eq!(small_n(&s, "g"), [Some((Ci, Omit)); 2]);

    // The stored error bar sent back is not a choice; naming the metric is.
    let echo = serde_json::to_value(spec(&s, "g").series[0].y_error_bars).unwrap();
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series_index": 0, "y_error_bars": echo }));
    assert_eq!(small_n(&s, "g"), [Some((Ci, Omit)); 2]);
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series_index": 0, "y_error_bars": { "stroke_width_pt": 2.0 } }));
    assert_eq!(small_n(&s, "g"), [Some((Ci, Omit)); 2]);
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series_index": 0, "y_error_bars": { "metric": "ConfidenceInterval95" } }));
    assert_eq!(small_n(&s, "g"), [Some((Ci, Show)), Some((Ci, Omit))]);
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series_index": 0, "y_error_bars": { "small_n": "Omit" } }));
    assert_eq!(small_n(&s, "g"), [Some((Ci, Omit)); 2]);

    ok_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "g", "kind": "column", "error_bar_metric": "ConfidenceInterval95" }));
    assert_eq!(small_n(&s, "g"), [Some((Ci, Show)); 2]);

    // A whole `series` array: only the changed error bar counts as chosen.
    ok_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "g", "kind": "column" }));
    let mut series = serde_json::to_value(&spec(&s, "g").series).unwrap();
    series[1]["y_error_bars"] = json!({ "metric": "Sd" });
    let with_defaults = serde_json::to_value(ErrorBarSpec { metric: Sd, ..ErrorBarSpec::default() }).unwrap();
    for (key, value) in with_defaults.as_object().unwrap() {
        if key != "small_n" {
            series[1]["y_error_bars"][key] = value.clone();
        }
    }
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "series": series }));
    assert_eq!(small_n(&s, "g"), [Some((Ci, Omit)), Some((Sd, Show))]);
}

#[test]
fn summary_measure_of_all_series_changes_nothing_else() {
    let mut s = session();
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "col", "initialized": true }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series_index": 1, "color": "#aa3300", "marker": { "size_pt": 9.0 } }));
    let mut want = spec(&s, "g").clone();
    for series in &mut want.series {
        if let GraphicalDataObject::AlignedDotPlot { summary, .. } = &mut series.gdo {
            *summary = SummaryMeasure::Median;
        }
    }
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "all_series": true, "summary_measure": "Median" }));
    assert_eq!(*spec(&s, "g"), want);

    ok_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "g", "kind": "column", "option_id": "col.violin" }));
    let err = s
        .execute("graph.setSeries", json!({ "sheet_id": "g", "all_series": true, "summary_measure": "Median" }))
        .expect_err("violins have no summary");
    assert_eq!(err.code, ErrorCode::BadInput);
    assert_eq!(err.details.as_ref().and_then(|d| d.get("pointer")), Some(&json!("/summary_measure")));
}

#[test]
fn added_columns_are_drawn_like_the_series_already_there() {
    for (command, params, template) in [
        ("table.insertColumn", json!({ "sheet_id": "col" }), 1),
        ("table.duplicateColumn", json!({ "sheet_id": "col", "col": 0 }), 0),
        ("table.paste", json!({ "sheet_id": "col", "text": "1\n2\n3", "mode": "append_columns" }), 1),
    ] {
        let mut s = session();
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "col", "kind": "column", "option_id": "col.bar_replicates" }));
        ok_cmd(
            &mut s,
            "graph.setSeries",
            json!({ "sheet_id": "g", "series_index": 0, "summary_measure": "Median", "y_error_bars": { "metric": "Sd" } }),
        );
        ok_cmd(&mut s, command, params);
        let series = &spec(&s, "g").series;
        assert_eq!(series.len(), 3, "{command}");
        assert_eq!(series[2].data_set_index, 2);
        assert_eq!(series[2].y_error_bars, series[template].y_error_bars, "{command}");
        let summary = |x: &SeriesSpec| match x.gdo {
            GraphicalDataObject::BarWithReplicates { summary, .. } => summary,
            ref other => panic!("{command}: expected bars like the others, got {other:?}"),
        };
        assert_eq!(summary(&series[2]), summary(&series[template]), "{command}");
        assert_eq!(series[2].palette_slot, Some(2), "{command}: next palette colour");
    }
}

#[test]
fn turning_a_graph_takes_titles_scale_and_limits_along() {
    let mut s = session();
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "col", "initialized": true, "y_axis_title": "Response" }));
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g", "x_axis": { "title": "Group" }, "y_axis": { "scale": "log10" } }));
    let upright = spec(&s, "g").clone();

    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "orientation": "horizontal" }));
    let turned = spec(&s, "g").clone();
    assert_eq!((turned.x_axis.title.as_str(), turned.y_axis.title.as_str()), ("Response", "Group"));
    assert_eq!(turned.x_axis.segments, upright.y_axis.segments, "log scale stays with the values");
    assert_eq!(turned.y_axis.tick_format, upright.x_axis.tick_format, "category labels stay with the groups");
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "orientation": "horizontal" }));
    assert_eq!(*spec(&s, "g"), turned, "already horizontal");
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "orientation": "vertical" }));
    assert_eq!(*spec(&s, "g"), upright);

    // Axis fields in the same request name the axes of the turned graph.
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "orientation": "horizontal", "x_axis": { "title": "Signal" } }));
    assert_eq!((spec(&s, "g").x_axis.title.as_str(), spec(&s, "g").y_axis.title.as_str()), ("Signal", "Group"));
}

#[test]
fn a_graph_turned_by_an_older_release_keeps_its_axes_when_turned_back() {
    let mut s = session();
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "col", "initialized": true, "y_axis_title": "Response" }));
    let mut doc = s.document().clone();
    let upright = doc.graph_sheets[0].spec.clone();
    doc.graph_sheets[0].spec.orientation = CartesianOrientation::Horizontal;
    let mut s = Session::from_document(doc);
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "orientation": "vertical" }));
    assert_eq!(*spec(&s, "g"), upright);
}

#[test]
fn turning_a_graph_with_a_linked_axis_is_refused() {
    let mut s = session();
    for id in ["g1", "g2"] {
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": id, "data_sheet_id": "col", "initialized": true }));
    }
    ok_cmd(&mut s, "graph.linkAxes", json!({ "axis": "y", "sheet_ids": ["g1", "g2"] }));
    let before = spec(&s, "g1").clone();
    let err = s.execute("graph.setSpec", json!({ "sheet_id": "g1", "orientation": "horizontal" })).expect_err("the shared axis would move");
    assert_eq!(err.code, ErrorCode::BadInput);
    assert_eq!(err.details.as_ref().and_then(|d| d.get("pointer")), Some(&json!("/orientation")));
    assert!(err.message().contains("y axis is linked"), "{}", err.message());
    assert_eq!(*spec(&s, "g1"), before);
}

fn marker_shapes(spec: &GraphSpec) -> Vec<Option<MarkerShape>> {
    spec.series.iter().map(|x| x.gdo.marker_style().map(|m| m.shape)).collect()
}

fn session_with_seven_series() -> Session {
    let mut s = Session::new();
    for kind in ["xy", "column"] {
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": kind, "kind": kind, "cols": 7, "rows": 4 }));
    }
    s
}

/// The shape cycle of `F2.5`, spelled out so this does not restate the code under test.
const SEVEN_SHAPES: [Option<MarkerShape>; 7] = [
    Some(MarkerShape::Circle),
    Some(MarkerShape::Square),
    Some(MarkerShape::TriangleUp),
    Some(MarkerShape::TriangleDown),
    Some(MarkerShape::Diamond),
    Some(MarkerShape::Hexagon),
    Some(MarkerShape::Circle),
];

#[test]
fn every_graph_type_with_markers_gives_each_series_its_own_shape() {
    for (table, option_id) in
        [("xy", "xy.scatter"), ("xy", "xy.scatter_line"), ("column", "col.aligned_dot"), ("column", "col.raincloud"), ("column", "col.before_after")]
    {
        let mut s = session_with_seven_series();
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "created", "data_sheet_id": table, "option_id": option_id }));
        assert_eq!(marker_shapes(spec(&s, "created")), SEVEN_SHAPES, "graph.create `{option_id}`");

        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "changed", "data_sheet_id": table }));
        ok_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "changed", "kind": table, "option_id": option_id }));
        assert_eq!(marker_shapes(spec(&s, "changed")), SEVEN_SHAPES, "graph.setKind `{option_id}`");
        assert!(spec(&s, "changed").series.iter().all(|x| !x.style_overrides.marker_shape), "`{option_id}` must not pin shapes as user choices");
    }
}

#[test]
fn showing_hidden_markers_again_keeps_each_series_shape() {
    for (table, option_id) in [("xy", "xy.scatter_line"), ("column", "col.raincloud"), ("column", "col.before_after")] {
        let mut s = session_with_seven_series();
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": table, "option_id": option_id }));
        for idx in 0..7 {
            ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series_index": idx, "marker": null }));
        }
        assert_eq!(marker_shapes(spec(&s, "g")), [None; 7], "`{option_id}` hidden");
        for idx in 0..7 {
            ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series_index": idx, "marker": {} }));
        }
        assert_eq!(marker_shapes(spec(&s, "g")), SEVEN_SHAPES, "`{option_id}` shown again");
    }
}

#[test]
fn graph_set_axes_wires_zero_dose_anchor_segments_shorthand_and_validation() {
    use curvebook_doc::{AxisSpec, BreakOrnament, GraphAxisScale};

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 1, "rows": 5 }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "xy", "initialized": true }));

    // 1. Set X axis to Log10, then enable zero_dose_anchor via top-level shorthand.
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g", "axis": "x", "scale": "Log10" }));
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g", "axis": "x", "zero_dose_anchor": true }));
    let x_ax = &spec(&s, "g").x_axis;
    assert_eq!(x_ax.segments.len(), 2);
    assert!(x_ax.segments[0].zero_dose_anchor);
    assert_eq!(x_ax.segments[0].scale, GraphAxisScale::Linear);
    assert_eq!(x_ax.segments[1].scale, GraphAxisScale::Log10);
    assert_eq!(x_ax.break_ornament, BreakOrnament::DoubleSlash);

    // 2. Disable via top-level shorthand collapses cleanly back to single Log10 segment.
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g", "axis": "x", "zero_dose_anchor": false }));
    let x_ax_off = &spec(&s, "g").x_axis;
    assert_eq!(x_ax_off.segments.len(), 1);
    assert!(!x_ax_off.segments[0].zero_dose_anchor);
    assert_eq!(x_ax_off.segments[0].scale, GraphAxisScale::Log10);

    // 3. Apply full serialized AxisSpec::broken_log10_with_zero and then revert via serialized 1-segment Log10 AxisSpec
    //    (where `zero_dose_anchor: false` is omitted by serde `skip_serializing_if`).
    let broken = AxisSpec::broken_log10_with_zero("Dose (M)");
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g", "x_axis": broken }));
    assert!(spec(&s, "g").x_axis.segments[0].zero_dose_anchor);

    let mut plain_log = AxisSpec::linear("Dose (M)");
    plain_log.segments[0].scale = GraphAxisScale::Log10;
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g", "x_axis": plain_log }));
    assert_eq!(spec(&s, "g").x_axis.segments.len(), 1);
    assert!(!spec(&s, "g").x_axis.segments[0].zero_dose_anchor);

    // 4. Reject invalid zero_dose_anchor placements (e.g. single linear segment or explicit min/max on anchor).
    let err_single = s
        .execute("graph.setAxes", json!({ "sheet_id": "g", "x_axis": { "segments": [{ "scale": "Linear", "zero_dose_anchor": true }] } }))
        .expect_err("single-segment zero_dose_anchor must fail");
    assert_eq!(err_single.code, ErrorCode::BadInput);

    let err_bounds = s
        .execute(
            "graph.setAxes",
            json!({
                "sheet_id": "g",
                "x_axis": {
                    "segments": [
                        { "scale": "Linear", "min": -1.0, "max": 1.0, "zero_dose_anchor": true },
                        { "scale": "Log10" }
                    ]
                }
            }),
        )
        .expect_err("explicit bounds on zero_dose_anchor must fail");
    assert_eq!(err_bounds.code, ErrorCode::BadInput);
}

#[test]
fn visibility_fixture_10_8_5_reconciles_fit_display_and_freeze_baseline() {
    use curvebook_chart::compile_graph;

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
    xy.data_sets[0].title = String::from("Response");
    for (r, (x, y)) in [(1.0, 4.0), (2.0, 6.0), (3.0, -2.0), (4.0, -1.0), (5.0, 0.0), (6.0, 2.0), (7.0, 4.0), (8.0, 6.0), (9.0, 8.0), (10.0, 10.0)]
        .into_iter()
        .enumerate()
    {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let mut doc = ProjectDocument::new("Visibility 10-8-5").unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("vis"), "Responses", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let mut s = Session::from_document(doc);

    // Exclude record IDs 1 and 2 (rows 0 and 1).
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "vis", "cells": [{ "row": 0, "col": 0 }, { "row": 1, "col": 0 }], "excluded": true }));

    // Fit straight line to the 8 active responses (IDs 3..10).
    let fit_spec = AnalysisSpec::new("fit-vis", "vis", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    ok_cmd(&mut s, "fit.run", json!({ "spec": fit_spec }));
    let res = rs(&s, "fit-vis");
    let acct = res.observation_accounting().expect("linear regression accounting");
    assert_eq!(acct.kind, ObservationAccountingKind::Regression);
    assert_eq!(acct.analyzed, 8);
    assert_eq!(acct.omitted_excluded, 2);
    assert_eq!(acct.rows_omitted(), 2);

    let slope = res.lookup_scalar("Slope", Some(0)).expect("slope scalar");
    let intercept = res.lookup_scalar("YIntercept", Some(0)).expect("intercept scalar");
    let r2 = res.lookup_scalar("R2", Some(0)).or_else(|| res.lookup_scalar("R squared", Some(0))).expect("R2 scalar");
    assert!((slope - 149.0 / 84.0).abs() < 1e-12, "slope={slope}");
    assert!((intercept - (-685.0 / 84.0)).abs() < 1e-12, "intercept={intercept}");
    assert!((r2 - (1.0 - (1.7261904761904763 / 133.875))).abs() < 1e-10, "r2={r2}");

    // Create default UnifiedV1 graph and check all four (scale, hide_excluded_points) combinations.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-vis", "data_sheet_id": "vis", "initialized": true }));
    let mut log_y = AxisSpec::linear("Response");
    log_y.segments[0].scale = GraphAxisScale::Log10;
    let lin_y = AxisSpec::linear("Response");

    // Baseline finding (`crates/chart-core/src/xy/series.rs:1210`): excluded points emit visual
    // `ScenePrimitive::Path` markers when `hide_excluded_points = false`, but do NOT push entries
    // into `scene.plotted_points` (which tracks only active points: 5 on Log10, 8 on Linear).
    for (y_axis, expected_active_pts, expect_log_warn) in [(&log_y, 5usize, true), (&lin_y, 8usize, false)] {
        ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g-vis", "y_axis": y_axis }));
        ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g-vis", "spec": { "hide_excluded_points": true } }));
        let scene_hidden = compile_graph(s.document().graph_sheet(&SheetId::new("g-vis")).unwrap(), s.document()).unwrap();
        ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g-vis", "spec": { "hide_excluded_points": false } }));
        let scene_shown = compile_graph(s.document().graph_sheet(&SheetId::new("g-vis")).unwrap(), s.document()).unwrap();

        for (label, sc) in [("hidden", &scene_hidden), ("shown", &scene_shown)] {
            assert_eq!(
                sc.plotted_points.len(),
                expected_active_pts,
                "scale={:?}, excluded={label}: plotted_points={}",
                y_axis.segments[0].scale,
                sc.plotted_points.len()
            );
            assert_eq!(
                sc.warnings.iter().any(|w| w.code == "non_positive_on_log_axis"),
                expect_log_warn,
                "scale={:?}, warnings={:?}",
                y_axis.segments[0].scale,
                sc.warnings
            );
        }
        let excluded_marker_count = |sc: &curvebook_chart::ChartScene| {
            sc.primitives
                .iter()
                .filter(|p| matches!(p, curvebook_chart::ScenePrimitive::Path { stroke: Some(st), .. } if st.color == curvebook_chart::EXCLUDED_POINT_STROKE_COLOR))
                .count()
        };
        assert_eq!(
            excluded_marker_count(&scene_hidden),
            0,
            "scale={:?}: hidden excluded points must emit 0 excluded markers",
            y_axis.segments[0].scale
        );
        assert_eq!(
            excluded_marker_count(&scene_shown),
            2,
            "scale={:?}: showing excluded points must draw 2 open grey markers without adding plotted_points metadata",
            y_axis.segments[0].scale
        );
        // Switching display scale/visibility must never alter the fitted count or parameters.
        let r_after = rs(&s, "fit-vis");
        assert_eq!(r_after.observation_accounting().map(|a| a.analyzed), Some(8));
        assert!((r_after.lookup_scalar("Slope", Some(0)).unwrap() - 149.0 / 84.0).abs() < 1e-12);
    }

    // Back to (Log10, hide_excluded=true) and probe standalone SVG export (VPD7 baseline).
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g-vis", "y_axis": log_y }));
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g-vis", "spec": { "hide_excluded_points": true } }));
    let svg_out = ok_cmd(&mut s, "graph.exportSvg", json!({ "sheet_id": "g-vis" }));
    let svg = svg_out.payload["svg"].as_str().unwrap_or_default();
    assert!(svg.contains("<svg"), "expected valid SVG output");
    // Documented VPD7 baseline gap: standalone SVG lacks `<desc>` and does not carry 10/8/5 reconciliation.
    assert!(!svg.contains("<desc>"), "record when VPD7 adds SVG <desc>");

    // F2.11 baseline: `sheet.freeze` supports DataSheet and ResultSheet, but refuses GraphSheet.
    let err_freeze_graph = s.execute("sheet.freeze", json!({ "sheet_id": "g-vis" })).expect_err("GraphSheet freeze not yet supported");
    assert_eq!(err_freeze_graph.code, ErrorCode::BadInput);
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "fit-vis" }));
    assert!(rs(&s, "fit-vis").frozen);
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "vis" }));
    assert!(s.document().data_sheet(&SheetId::new("vis")).unwrap().frozen);
}

#[test]
fn example_c_vpd2_dose_gap_export_probe() {
    use curvebook_format::ZipArchive;

    let doses = [1.0, 2.0, 4.0, 8.0, 16.0];
    let resp_a = [15.0, 30.0, 60.0, 80.0, 95.0];
    let resp_b = [5.0, 15.0, 35.0, 65.0, 85.0];
    let gaps: Vec<f64> = resp_a.iter().zip(&resp_b).map(|(a, b)| a - b).collect();
    assert_eq!(gaps, vec![10.0, 15.0, 25.0, 15.0, 10.0]);
    let (max_idx, &max_gap) = gaps.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
    assert_eq!(doses[max_idx], 4.0);
    assert_eq!(max_gap, 25.0);
    assert_eq!(resp_b[max_idx] - resp_a[max_idx], -25.0);

    let mut xy = XyTable::new(SubcolumnMode::Single, 2, doses.len()).unwrap();
    xy.data_sets[0].title = String::from("Response A");
    xy.data_sets[1].title = String::from("Response B");
    for r in 0..doses.len() {
        xy.x_cells[r][0] = Cell::number(doses[r]);
        xy.data_sets[0].cells[r][0] = Cell::number(resp_a[r]);
        xy.data_sets[1].cells[r][0] = Cell::number(resp_b[r]);
    }
    let mut doc = ProjectDocument::new("Example c").unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("ex-c"), "Dose Response", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let mut s = Session::from_document(doc);
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-c", "data_sheet_id": "ex-c", "initialized": true, "title": "Dose Response Gap" }));

    // Standalone SVG baseline: contains `<title>` only, no `<desc>` or exact difference summary.
    let svg_out = ok_cmd(&mut s, "graph.exportSvg", json!({ "sheet_id": "g-c" }));
    let svg = svg_out.payload["svg"].as_str().unwrap_or_default();
    assert!(svg.contains("<title>"), "SVG must contain title");
    assert!(!svg.contains("<desc>"), "record when VPD2 adds SVG <desc>");

    // DOCX embeds accessible figure descriptions (`R38.14`: meaningful prose + signed gaps, never bare title alone) and exact-value companion tables.
    let docx_out = ok_cmd(&mut s, "export.docx", json!({ "figure_sheet_ids": ["g-c"], "dpi": 72 }));
    let docx_bytes = decode_base64(docx_out.payload["base64"].as_str().unwrap());
    let docx_zip = ZipArchive::from_bytes(&docx_bytes).unwrap();
    let doc_xml = std::str::from_utf8(docx_zip.get("word/document.xml").unwrap()).unwrap();
    assert!(doc_xml.contains("descr=\"") && doc_xml.contains("Dose Response Gap"), "DOCX descr carries accessible figure description");
    assert!(!doc_xml.contains("descr=\"Dose Response Gap\""), "R38.14 replaced bare title descr with meaningful description");
    assert!(doc_xml.contains("Signed gaps:") && doc_xml.contains("25"), "DOCX descr must surface signed +25 gap:\n{doc_xml}");
    assert!(doc_xml.contains("Exact values — Dose Response Gap"), "DOCX includes exact-value companion table");

    // PPTX carries the accessible figure description (`R38.14`).
    let pptx_out = ok_cmd(&mut s, "export.pptx", json!({ "sheet_ids": ["g-c"], "dpi": 72 }));
    let pptx_bytes = decode_base64(pptx_out.payload["base64"].as_str().unwrap());
    let pptx_zip = ZipArchive::from_bytes(&pptx_bytes).unwrap();
    let slide_xml = std::str::from_utf8(pptx_zip.get("ppt/slides/slide1.xml").unwrap()).unwrap();
    assert!(slide_xml.contains("descr=\"") && slide_xml.contains("Dose Response Gap"), "PPTX descr carries accessible figure description");
}

#[test]
fn accessible_style_cascade_copy_groups_subset_edit_and_override_reset_preserve_data_and_undo() {
    use curvebook_doc::{FigureStyle, FigureStyleProfile};
    use curvebook_palette::{CanvasPreviewFilter, PaletteId, Rgba8, simulate_preview_filter};

    let unified_default = FigureStyle::unified_v1();
    let legacy_default = FigureStyle::legacy_v1();

    let mut xy = XyTable::new(SubcolumnMode::Single, 3, 4).expect("xy");
    xy.data_sets[0].title = String::from("Ctrl");
    xy.data_sets[1].title = String::from("Low");
    xy.data_sets[2].title = String::from("High");
    for r in 0..4 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64 * 2.0);
        xy.data_sets[1].cells[r][0] = Cell::number((r + 1) as f64 * 3.0);
        xy.data_sets[2].cells[r][0] = Cell::number((r + 1) as f64 * 4.0);
    }
    let ds = DataSheet::new("d-sty", "StyleData", TableArchetype::Xy(xy)).expect("ds");
    let orig_data = ds.clone();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    let mut session = Session::from_document(doc);

    // Donor graph (UnifiedV1, PaulTolMuted) and two target graphs (UnifiedV1 + LegacyV1).
    session.execute("graph.create", json!({ "sheet_id": "g-donor", "data_sheet_id": "d-sty", "title": "Donor" })).expect("donor");
    session.execute("graph.setSpec", json!({ "sheet_id": "g-donor", "palette": "PaulTolMuted" })).expect("donor palette");
    session.execute("graph.setSpec", json!({ "sheet_id": "g-donor", "spec": { "frame_preset": "PlainBoxed" } })).expect("donor frame");

    session.execute("graph.create", json!({ "sheet_id": "g-uni", "data_sheet_id": "d-sty", "title": "Unified" })).expect("uni");
    session.execute("graph.create", json!({ "sheet_id": "g-leg", "data_sheet_id": "d-sty", "title": "Legacy" })).expect("leg");
    session.execute("graph.setSpec", json!({ "sheet_id": "g-leg", "spec": { "figure_style": legacy_default } })).expect("set legacy");

    // Verify all 4 independent copy groups on UnifiedV1 & LegacyV1 targets.
    for (gid, expected_profile) in [("g-uni", FigureStyleProfile::UnifiedV1), ("g-leg", FigureStyleProfile::LegacyV1)] {
        let out_pal = session
            .execute(
                "graph.applyStyleFrom",
                json!({
                    "sheet_id": gid,
                    "donor_sheet_id": "g-donor",
                    "clone_palette": true,
                    "clone_frame_and_axes": false,
                    "clone_error_bars_and_legend": false,
                    "clone_marks_and_annotations": false,
                }),
            )
            .expect("copy palette");
        assert_eq!(out_pal.payload["clone_palette"], json!(true));
        let target = session.document().graph_sheet(&SheetId::new(gid)).expect("target");
        assert_eq!(target.spec.palette, PaletteId::PaulTolMuted);
        assert_eq!(target.spec.figure_style.profile, expected_profile);
        assert_ne!(target.spec.frame_preset, curvebook_doc::FramePreset::PlainBoxed, "frame group must not change");
    }

    // Preserved vs reset target overrides reported accurately.
    session
        .execute(
            "graph.formatSelectedPoints",
            json!({
                "sheet_id": "g-uni",
                "overrides": [{ "series_index": 0, "point_index": 0, "size_pt": 10.0 }]
            }),
        )
        .expect("override point");
    let keep = session
        .execute(
            "graph.applyStyleFrom",
            json!({
                "sheet_id": "g-uni",
                "donor_sheet_id": "g-donor",
                "clone_palette": false,
                "clone_frame_and_axes": true,
                "clone_error_bars_and_legend": false,
                "clone_marks_and_annotations": false,
                "reset_target_overrides": false,
            }),
        )
        .expect("apply keep");
    assert!(keep.payload["preserved_override_count"].as_u64().unwrap_or(0) >= 1, "{keep:?}");

    let reset = session
        .execute(
            "graph.applyStyleFrom",
            json!({
                "sheet_id": "g-uni",
                "donor_sheet_id": "g-donor",
                "clone_palette": false,
                "clone_frame_and_axes": true,
                "clone_error_bars_and_legend": false,
                "clone_marks_and_annotations": false,
                "reset_target_overrides": true,
            }),
        )
        .expect("apply reset");
    assert!(reset.payload["reset_override_count"].as_u64().unwrap_or(0) >= 1, "{reset:?}");
    assert!(session.document().graph_sheet(&SheetId::new("g-uni")).expect("g").spec.point_overrides.is_empty());

    // Atomic subset edit: update series {0, 2} alpha in one undoable transaction; series 1 untouched.
    let mid_before = session.document().graph_sheet(&SheetId::new("g-uni")).expect("g").spec.series[1].clone();
    session
        .execute(
            "graph.setSeries",
            json!({
                "sheet_id": "g-uni",
                "series": [
                    { "series_index": 0, "alpha": 128 },
                    { "series_index": 2, "alpha": 128 }
                ]
            }),
        )
        .expect("subset edit");
    let after_sub_0_gdo = {
        let after_sub = &session.document().graph_sheet(&SheetId::new("g-uni")).expect("g").spec.series;
        assert_eq!(after_sub[1], mid_before, "unselected series 1 must remain untouched");
        after_sub[0].gdo.clone()
    };
    session.execute("edit.undo", json!({})).expect("undo subset");
    assert_ne!(session.document().graph_sheet(&SheetId::new("g-uni")).expect("g").spec.series[0].gdo, after_sub_0_gdo);

    // Point-scope override reset clears series 0 while preserving series 2 in one undoable step.
    session
        .execute(
            "graph.formatSelectedPoints",
            json!({
                "sheet_id": "g-uni",
                "overrides": [
                    { "series_index": 0, "point_index": 1, "size_pt": 11.0 },
                    { "series_index": 2, "point_index": 0, "size_pt": 12.0 }
                ]
            }),
        )
        .expect("point overrides");
    session
        .execute(
            "graph.formatSelectedPoints",
            json!({
                "sheet_id": "g-uni",
                "mode": "clear",
                "overrides": [{ "series_index": 0, "point_index": 1 }]
            }),
        )
        .expect("clear series 0");
    let remaining = &session.document().graph_sheet(&SheetId::new("g-uni")).expect("g").spec.point_overrides;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].series_index, 2);
    session.execute("edit.undo", json!({})).expect("undo clear");
    assert_eq!(session.document().graph_sheet(&SheetId::new("g-uni")).expect("g").spec.point_overrides.len(), 2);

    // CVD / greyscale preview filters preserve neutral grays and never mutate source data or saved defaults.
    let gray = Rgba8::rgba(128, 128, 128, 255);
    assert_eq!(simulate_preview_filter(gray, CanvasPreviewFilter::GrayscalePrint), gray);
    assert_eq!(simulate_preview_filter(gray, CanvasPreviewFilter::Deuteranopia), gray);
    assert_eq!(session.document().data_sheet(&SheetId::new("d-sty")).expect("data"), &orig_data);
    assert_eq!(FigureStyle::unified_v1(), unified_default);
    assert_eq!(FigureStyle::legacy_v1(), legacy_default);
}

#[test]
fn fig_a2_box_preset_enables_all_points_and_full_violin_toggle_undoes_cleanly() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, GraphicalDataObject};

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).expect("col");
    for r in 0..5 {
        col.data_sets[0].cells[r][0] = Cell::number(r as f64 + 1.0);
        col.data_sets[1].cells[r][0] = Cell::number(r as f64 + 10.0);
    }
    let ds = DataSheet::new("col-a2", "Dist", TableArchetype::Column(col)).expect("ds");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    let mut session = Session::from_document(doc);

    session
        .execute("graph.create", json!({ "sheet_id": "g-box", "data_sheet_id": "col-a2", "option_id": "col.box_whisker", "title": "Box All Pts" }))
        .expect("create box");
    let box_gdo = &session.document().graph_sheet(&SheetId::new("g-box")).expect("g-box").spec.series[0].gdo;
    assert!(
        matches!(box_gdo, GraphicalDataObject::BoxAndWhisker { show_all_points: true, .. }),
        "new col.box_whisker preset must enable show_all_points: {box_gdo:?}"
    );

    session
        .execute("graph.create", json!({ "sheet_id": "g-vio", "data_sheet_id": "col-a2", "option_id": "col.violin", "title": "Full Violin" }))
        .expect("create violin");
    assert!(!session.document().graph_sheet(&SheetId::new("g-vio")).expect("g-vio").spec.series[0].violin_show_all_points);
    session
        .execute("graph.setSeries", json!({ "sheet_id": "g-vio", "all_series": true, "violin_show_all_points": true }))
        .expect("enable full violin points");
    assert!(session.document().graph_sheet(&SheetId::new("g-vio")).expect("g-vio").spec.series.iter().all(|s| s.violin_show_all_points));
    session.execute("edit.undo", json!({})).expect("undo violin points");
    assert!(session.document().graph_sheet(&SheetId::new("g-vio")).expect("g-vio").spec.series.iter().all(|s| !s.violin_show_all_points));
}

#[test]
fn r38_16_blocked_result_to_estimation_graph_exclude_undo_reopen_roundtrip() {
    use curvebook_chart::{FigureDescription, compile_graph};
    use curvebook_doc::{DiagnosticPlotKind, EstimationComparisonMode, GraphKind, SheetId};

    let mut s = Session::new();
    // Workflow 4 balanced 6-day blocked dish fixture (Control, Drug 1, Drug 2; diffs +2.5 and +4.5).
    ok_cmd(
        &mut s,
        "sheet.createData",
        json!({ "sheet_id": "ds-wf4", "kind": "column", "cols": 3, "rows": 6, "auto_graph": false, "design_hint": "PairedRepeatedMeasures" }),
    );
    ok_cmd(
        &mut s,
        "table.setTitles",
        json!({ "sheet_id": "ds-wf4", "titles": ["Control", "Drug 1", "Drug 2"], "row_titles": ["Day 1", "Day 2", "Day 3", "Day 4", "Day 5", "Day 6"] }),
    );
    let ctrl = [5.0, 8.0, 11.0, 14.0, 17.0, 20.0];
    let drug1 = [7.0, 11.0, 13.0, 17.0, 19.0, 23.0];
    let drug2 = [9.0, 13.0, 15.0, 19.0, 21.0, 25.0];
    for (c, vals) in [ctrl, drug1, drug2].into_iter().enumerate() {
        for (r, v) in vals.into_iter().enumerate() {
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-wf4", "col": c, "row": r, "value": v }));
        }
    }

    // 1. Running the analysis creates NO graph.
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-wf4",
            "source_sheet_id": "ds-wf4",
            "kind": "rm_one_way_anova",
            "multiplicity": "dunnett",
            "control_column": 0
        }),
    );
    assert!(s.document().graph_sheets.is_empty(), "running an analysis must never auto-create a graph");
    let res = s.document().result_sheet(&SheetId::new("res-wf4")).expect("res-wf4");
    assert!(curvebook_engine::result_is_estimation_graph_eligible(s.document(), res));

    // 2. Explicit Graph Result (`graph.create` without `kind`/`option_id`) opens EstimationPlot by default.
    let g_out = s.execute("graph.create", json!({ "sheet_id": "g-wf4", "data_sheet_id": "res-wf4" })).expect("graph.create from result");
    assert_eq!(g_out.payload["sheet_id"].as_str(), Some("g-wf4"));
    let gs = s.document().graph_sheet(&SheetId::new("g-wf4")).expect("g-wf4");
    let res = s.document().result_sheet(&SheetId::new("res-wf4")).expect("res-wf4");
    assert_eq!(gs.spec.kind, GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot));
    assert_eq!(gs.spec.estimation.comparison_mode, EstimationComparisonMode::SharedControl);
    assert_eq!(gs.spec.primary_source_sheet_id.as_str(), "res-wf4");
    assert_eq!(res.analysis.source_sheet_id.as_ref().map(SheetId::as_str), Some("ds-wf4"));

    // Conventional chart choice remains directly accessible via explicit `kind`.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-wf4-col", "data_sheet_id": "res-wf4", "kind": "column" }));
    assert_eq!(s.document().graph_sheet(&SheetId::new("g-wf4-col")).expect("g-wf4-col").spec.kind, GraphKind::Column);

    let describe = |sess: &Session| {
        let gs = sess.document().graph_sheet(&SheetId::new("g-wf4")).expect("g-wf4");
        let sc = compile_graph(gs, sess.document()).expect("compile estimation graph");
        FigureDescription::from_graph(gs, &sc, sess.document())
    };
    let d_before = describe(&s);
    assert_eq!(d_before.exact_values.len(), 18);
    let r_before = s.document().result_sheet(&SheetId::new("res-wf4")).expect("res");
    assert!((r_before.pairwise_comparisons[0].estimate_diff.expect("d1") - 2.5).abs() < 1e-12);
    assert!((r_before.pairwise_comparisons[1].estimate_diff.expect("d2") - 4.5).abs() < 1e-12);

    // 3. Exclude Day-6 Drug 2 dish -> reactive recalculation updates result (17 dishes REML),
    //    refreshed caption, and exact accessible values.
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "ds-wf4", "cells": [{ "row": 5, "col": 2, "subcol": 0 }], "excluded": true }));
    let r_excl = s.document().result_sheet(&SheetId::new("res-wf4")).expect("res excl");
    assert_eq!(r_excl.observation_accounting.as_ref().map(|a| a.analyzed), Some(17));
    let d_excl = describe(&s);
    assert_eq!(d_excl.exact_values.len(), 18, "all recorded source observations remain accessible");
    assert_eq!(d_excl.exact_values.iter().filter(|v| !v.excluded).count(), 17, "17 active observations remain after exclusion");
    assert_eq!(
        d_excl.exact_values.iter().filter(|v| v.excluded && v.row_index == 5 && v.series_index == 2 && v.y == Some(25.0)).count(),
        1,
        "Day-6 Drug 2 (25.0) must be marked excluded in accessible values"
    );
    assert_ne!(d_excl.caption, d_before.caption, "caption must refresh after excluding an observation");

    // 4. Undo restores 18 dishes, +2.5/+4.5, caption, exact values, and source/result identities.
    ok_cmd(&mut s, "edit.undo", json!({}));
    let r_undo = s.document().result_sheet(&SheetId::new("res-wf4")).expect("res undo");
    assert_eq!(r_undo.observation_accounting.as_ref().map(|a| a.analyzed), Some(6));
    assert!((r_undo.pairwise_comparisons[0].estimate_diff.expect("d1 undo") - 2.5).abs() < 1e-12);
    assert!((r_undo.pairwise_comparisons[1].estimate_diff.expect("d2 undo") - 4.5).abs() < 1e-12);
    let d_undo = describe(&s);
    assert_eq!(d_undo.exact_values.len(), 18);
    assert_eq!(d_undo.exact_values.iter().filter(|v| v.excluded).count(), 0);
    assert_eq!(d_undo.caption, d_before.caption);

    // 5. Reopen round-trip preserves source/result identities, EstimationPlot, SharedControl, and exact values.
    let encoded = serde_json::to_string(s.document()).expect("serialize doc");
    let reopened: curvebook_doc::ProjectDocument = serde_json::from_str(&encoded).expect("deserialize doc");
    let s2 = Session::from_document(reopened);
    let gs2 = s2.document().graph_sheet(&SheetId::new("g-wf4")).expect("reopened g-wf4");
    let res2 = s2.document().result_sheet(&SheetId::new("res-wf4")).expect("reopened res-wf4");
    assert_eq!(gs2.spec.kind, GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot));
    assert_eq!(gs2.spec.estimation.comparison_mode, EstimationComparisonMode::SharedControl);
    assert_eq!(gs2.spec.primary_source_sheet_id.as_str(), "res-wf4");
    assert_eq!(res2.analysis.source_sheet_id.as_ref().map(SheetId::as_str), Some("ds-wf4"));
    let d_reopen = describe(&s2);
    assert_eq!(d_reopen.exact_values.len(), 18);
    assert_eq!(d_reopen.caption, d_before.caption);
}

#[test]
fn r38_37_graph_result_eligibility_covers_paired_independent_and_rejects_one_sample() {
    use curvebook_doc::{DiagnosticPlotKind, EstimationComparisonMode, GraphKind, SheetId};

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-r3837", "kind": "column", "cols": 2, "rows": 6, "auto_graph": false }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-r3837", "titles": ["Ctrl", "Tx"] }));
    for (r, (a, b)) in [(5.0, 8.0), (6.0, 10.0), (7.0, 11.0), (8.0, 14.0), (9.0, 13.0), (10.0, 17.0)].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-r3837", "col": 0, "row": r, "value": a }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-r3837", "col": 1, "row": r, "value": b }));
    }

    for (tag, kind, expect_mode) in [
        ("welch", "welch_t", EstimationComparisonMode::Auto),
        ("pooled", "unpaired_t", EstimationComparisonMode::Auto),
        ("mw", "mann_whitney", EstimationComparisonMode::Auto),
        ("paired", "paired_t", EstimationComparisonMode::PairedRepeated),
        ("wil", "wilcoxon_signed_rank", EstimationComparisonMode::PairedRepeated),
        ("ratio", "ratio_paired_t", EstimationComparisonMode::PairedRepeated),
    ] {
        let rid = format!("res-{tag}");
        let gid = format!("g-{tag}");
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": rid, "source_sheet_id": "ds-r3837", "kind": kind }));
        let res = s.document().result_sheet(&SheetId::new(&rid)).expect("result sheet");
        assert!(curvebook_engine::result_is_estimation_graph_eligible(s.document(), res), "{kind} must be eligible");
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": rid }));
        let gs = s.document().graph_sheet(&SheetId::new(&gid)).expect("graph sheet");
        assert_eq!(gs.spec.kind, GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot), "{kind}");
        assert_eq!(gs.spec.estimation.comparison_mode, expect_mode, "{kind}");
        assert_eq!(gs.spec.primary_source_sheet_id.as_str(), rid);
    }

    // One-sample comparisons must NOT be advertised as eligible two-group estimation plots.
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-one-sample", "source_sheet_id": "ds-r3837", "kind": "one_sample_t", "hypothetical": 0.0 }));
    let res_os = s.document().result_sheet(&SheetId::new("res-one-sample")).expect("one-sample result");
    assert!(!curvebook_engine::result_is_estimation_graph_eligible(s.document(), res_os), "one_sample_t must not be eligible");
}

#[test]
fn publication_exclusion_propagates_across_table_analysis_graph_caption_and_exports() {
    use curvebook_doc::SheetId;
    use curvebook_engine::services::{
        ExportArtifactFormat, ExportArtifactRequest, ExportSceneOptions, ExportTarget, RasterSizingPolicy,
        export_document_artifact_with_scene_options,
    };
    use curvebook_pdf::PdfExportOptions;
    use curvebook_svg::SvgExportOptions;
    use curvebook_text::ExportTypography;

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 10).expect("xy");
    let rows: [(f64, f64); 10] =
        [(1.0, 4.0), (2.0, 6.0), (3.0, -2.0), (4.0, -1.0), (5.0, 0.0), (6.0, 2.0), (7.0, 4.0), (8.0, 6.0), (9.0, 8.0), (10.0, 10.0)];
    for (r, (x, y)) in rows.into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let mut doc = ProjectDocument::new("R38.17 Exclusion").expect("doc");
    doc.add_data_sheet(DataSheet::new(SheetId::new("ds-ex"), "Excl1085", TableArchetype::Xy(xy)).expect("ds")).expect("add");
    let mut s = Session::from_document(doc);
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "ds-ex", "cells": [{ "col": 0, "row": 0 }, { "col": 0, "row": 1 }], "excluded": true }));
    let fit_spec = AnalysisSpec::new("fit-ex", "ds-ex", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("fit spec");
    ok_cmd(&mut s, "fit.run", json!({ "spec": fit_spec }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-ex", "data_sheet_id": "ds-ex", "kind": "xy_scatter" }));
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "g-ex", "y_axis": { "segments": [{ "scale": "log10" }] } }));
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g-ex", "hide_excluded_points": true }));

    let check_state = |sess: &Session, expected_analyzed: usize, expected_excluded: usize, expected_visible: usize, expected_rec: &str| {
        let doc = sess.document();
        let rs = doc.result_sheet(&SheetId::new("fit-ex")).expect("fit-ex");
        let acc = rs.observation_accounting().expect("accounting");
        assert_eq!(acc.analyzed, expected_analyzed, "analyzed mismatch");
        assert_eq!(acc.omitted_excluded, expected_excluded, "omitted_excluded mismatch");
        let gs = doc.graph_sheet(&SheetId::new("g-ex")).expect("g-ex");
        let scene = curvebook_chart::compile_graph(gs, doc).expect("compile");
        assert_eq!(scene.plotted_points.len(), expected_visible, "visible points mismatch");
        let comp = curvebook_chart::FigureCompanion::build(gs, &scene, doc, 1);
        let text = comp.to_companion_text();
        assert!(text.contains(expected_rec), "missing `{expected_rec}` in:\n{text}");
        assert!(comp.caption.contains(expected_rec), "missing `{expected_rec}` in caption: {}", comp.caption);
    };

    // Baseline 10/8/5 (exact OLS slope = 149/84).
    check_state(&s, 8, 2, 5, "10 recorded rows; 8 analyzed (2 excluded, hidden from display); 5 visible");
    let slope = rs(&s, "fit-ex").scalars.iter().find(|sc| sc.key.eq_ignore_ascii_case("Slope")).expect("slope scalar").value;
    assert!((slope - (149.0 / 84.0)).abs() < 1e-9, "expected OLS slope 149/84, got {slope}");

    // Verify 89 mm SVG, PDF, PNG, and DOCX export parity on 10/8/5.
    let w_89_pt = 89.0 * (72.0 / 25.4);
    let scene_opts = ExportSceneOptions { crop_to_content: false, crop_margin_pt: None, target_width_pt: Some(w_89_pt) };
    let svg = export_document_artifact_with_scene_options(
        s.document(),
        &ExportArtifactRequest::new(ExportTarget::Explicit(SheetId::new("g-ex")), ExportArtifactFormat::Svg { options: SvgExportOptions::default() }),
        &scene_opts,
        ExportTypography::global_default(),
        None,
        "r38_17.svg",
    )
    .expect("svg");
    assert!((svg.width_pt.expect("svg w") - w_89_pt).abs() < 0.25);

    let pdf = export_document_artifact_with_scene_options(
        s.document(),
        &ExportArtifactRequest::new(
            ExportTarget::Explicit(SheetId::new("g-ex")),
            ExportArtifactFormat::Pdf { options: PdfExportOptions::default(), all_graphs: false, sheet_ids: None },
        ),
        &scene_opts,
        ExportTypography::global_default(),
        None,
        "r38_17.pdf",
    )
    .expect("pdf");
    assert!(pdf.bytes.starts_with(b"%PDF-"));
    assert!((pdf.width_pt.expect("pdf w") - w_89_pt).abs() < 0.25);

    let png = export_document_artifact_with_scene_options(
        s.document(),
        &ExportArtifactRequest::new(
            ExportTarget::Explicit(SheetId::new("g-ex")),
            ExportArtifactFormat::Png {
                width_px: None,
                height_px: None,
                dpi: Some(300),
                sizing: RasterSizingPolicy::StrictLimits,
                transparent_bg: false,
                grayscale: false,
            },
        ),
        &scene_opts,
        ExportTypography::global_default(),
        None,
        "r38_17.png",
    )
    .expect("png");
    assert!(png.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    let decoded_png = image::load_from_memory(&png.bytes).expect("decode 89 mm PNG");
    let expected_px_w = (89.0_f64 / 25.4 * 300.0).round() as u32;
    assert!(decoded_png.width().abs_diff(expected_px_w) <= 1, "PNG width {} != expected {expected_px_w} px", decoded_png.width());

    let docx_out =
        ok_cmd(&mut s, "export.docx", json!({ "figure_sheet_ids": ["g-ex"], "result_sheet_ids": [], "include_methods": false, "dpi": 72 }));
    let b64 = docx_out.payload["base64"].as_str().expect("docx base64");
    let docx_bytes = decode_base64(b64);
    let zip = curvebook_format::ZipArchive::from_bytes(&docx_bytes).expect("zip");
    let xml = std::str::from_utf8(zip.get("word/document.xml").expect("document.xml")).expect("utf8");
    let p_draw = xml.find("<w:drawing>").expect("drawing");
    let p_cap = xml.find("Figure 1.").expect("caption");
    let p_tbl = xml.find("<w:tbl>").expect("table");
    assert!(p_draw < p_cap && p_cap < p_tbl, "DOCX reading order violated");
    assert!(!xml.contains("descr=\"Excl1085\"") && !xml.contains("descr=\"g-ex\""), "DOCX descr must not be bare title/id");
    assert!(xml.contains("descr=\"Figure:"), "DOCX descr must carry meaningful figure description");
    assert!(xml.contains("10 recorded rows; 8 analyzed (2 excluded, hidden from display); 5 visible"), "DOCX missing 10/8/5");

    // Exclude one more positive observation (row 5) -> 10/7/4 across every surface.
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "ds-ex", "cells": [{ "col": 0, "row": 5 }], "excluded": true }));
    check_state(&s, 7, 3, 4, "10 recorded rows; 7 analyzed (3 excluded, hidden from display); 4 visible");

    let docx_after =
        ok_cmd(&mut s, "export.docx", json!({ "figure_sheet_ids": ["g-ex"], "result_sheet_ids": [], "include_methods": false, "dpi": 72 }));
    let docx_after_bytes = decode_base64(docx_after.payload["base64"].as_str().expect("b64"));
    let zip_after = curvebook_format::ZipArchive::from_bytes(&docx_after_bytes).expect("zip after");
    let xml_after = std::str::from_utf8(zip_after.get("word/document.xml").expect("doc xml after")).expect("utf8 after");
    assert!(xml_after.contains("10 recorded rows; 7 analyzed (3 excluded, hidden from display); 4 visible"), "re-exported DOCX missing 10/7/4");

    // Undo restores 10/8/5 cleanly.
    ok_cmd(&mut s, "edit.undo", json!({}));
    check_state(&s, 8, 2, 5, "10 recorded rows; 8 analyzed (2 excluded, hidden from display); 5 visible");
}

#[test]
fn everyday_five_tasks_89mm_mixed_sizes_greyscale_long_labels_and_empty_output() {
    use curvebook_doc::SheetId;
    use curvebook_engine::services::{
        ExportArtifactFormat, ExportArtifactRequest, ExportSceneOptions, ExportTarget, RasterSizingPolicy,
        export_document_artifact_with_scene_options,
    };
    use curvebook_text::ExportTypography;

    let mut s = Session::new();
    // 1. Mixed group sizes (n = 2, 4, 6) + long category labels at 89 mm default size.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-mix", "kind": "column", "cols": 3, "rows": 6, "auto_graph": false }));
    ok_cmd(
        &mut s,
        "table.setTitles",
        json!({
            "sheet_id": "ds-mix",
            "titles": [
                "Vehicle Control Baseline (Unbuffered)",
                "Low-Dose Compound Alpha Treatment",
                "High-Dose Compound Alpha Extended Cohort"
            ]
        }),
    );
    for (r, v) in [2.0, 2.4].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-mix", "col": 0, "row": r, "value": v }));
    }
    for (r, v) in [4.1, 4.5, 4.8, 4.3].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-mix", "col": 1, "row": r, "value": v }));
    }
    for (r, v) in [7.0, 7.2, 7.5, 7.8, 8.0, 7.3].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-mix", "col": 2, "row": r, "value": v }));
    }
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-mix", "data_sheet_id": "ds-mix" }));
    let gs = s.document().graph_sheet(&SheetId::new("g-mix")).expect("g-mix");
    assert!((gs.spec.canvas_size_pt.width - 252.0).abs() < 1e-6, "UnifiedV1 default must be 89 mm (252 pt)");
    let scene = curvebook_chart::compile_graph(gs, s.document()).expect("compile g-mix");
    assert_eq!(scene.plotted_points.len(), 12, "all 2+4+6 points must plot");
    assert!(
        scene.warnings.iter().any(|w| w.code.contains("small_n") || w.message.contains("n = 2") || w.message.contains("omitted")),
        "expected small-n error-bar omission notice on n=2 group: {:?}",
        scene.warnings
    );
    let preflight = curvebook_chart::scene::preflight_check_scene(&scene);
    assert!(
        preflight.iter().all(|i| i.severity != "error" && i.code == "legend_text_shrunk"),
        "unexpected preflight issues on 89 mm mixed-size long-label figure: {preflight:?}"
    );
    let typo = ExportTypography::global_default();
    for prim in &scene.primitives {
        if let curvebook_chart::ScenePrimitive::Text(t) = prim
            && t.rotation_deg == 0.0
        {
            let w = curvebook_text::measure_text_pt_with_typography(&t.rich, t.font_size_pt, typo, None).width_pt;
            let (left, right) = match t.anchor {
                curvebook_chart::TextAnchor::Start => (t.anchor_pt.x, t.anchor_pt.x + w),
                curvebook_chart::TextAnchor::Middle => (t.anchor_pt.x - 0.5 * w, t.anchor_pt.x + 0.5 * w),
                curvebook_chart::TextAnchor::End => (t.anchor_pt.x - w, t.anchor_pt.x),
            };
            assert!(
                left >= -1.0 && right <= scene.width_pt + 1.0,
                "text '{}' clipped outside [0, {}]: ({left}, {right})",
                t.rich.plain_text(),
                scene.width_pt
            );
        }
    }

    // 2. Greyscale PNG export produces identical R == G == B luminance channels.
    let w_89_pt = 89.0 * (72.0 / 25.4);
    let gray_png = export_document_artifact_with_scene_options(
        s.document(),
        &ExportArtifactRequest::new(
            ExportTarget::Explicit(SheetId::new("g-mix")),
            ExportArtifactFormat::Png {
                width_px: None,
                height_px: None,
                dpi: Some(150),
                sizing: RasterSizingPolicy::StrictLimits,
                transparent_bg: false,
                grayscale: true,
            },
        ),
        &ExportSceneOptions { crop_to_content: false, crop_margin_pt: None, target_width_pt: Some(w_89_pt) },
        ExportTypography::global_default(),
        None,
        "r38_17.gray.png",
    )
    .expect("gray png");
    assert!(gray_png.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    let gray_rgba = image::load_from_memory(&gray_png.bytes).expect("decode gray PNG").to_rgba8();
    let expected_gray_w = (89.0_f64 / 25.4 * 150.0).round() as u32;
    assert!(gray_rgba.width().abs_diff(expected_gray_w) <= 1, "gray PNG width {} != {expected_gray_w}", gray_rgba.width());
    assert!(gray_rgba.pixels().all(|p| p[0] == p[1] && p[1] == p[2]), "greyscale PNG must have R == G == B on every pixel");

    // 3. Empty data table compiles with zero plotted points and explicit empty-view description.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-empty", "kind": "column", "cols": 2, "rows": 2, "auto_graph": false }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-empty", "data_sheet_id": "ds-empty" }));
    let g_empty = s.document().graph_sheet(&SheetId::new("g-empty")).expect("g-empty");
    let sc_empty = curvebook_chart::compile_graph(g_empty, s.document()).expect("compile empty");
    assert!(sc_empty.plotted_points.is_empty(), "empty table must plot zero marks");
    let empty_desc = curvebook_chart::FigureDescription::from_graph(g_empty, &sc_empty, s.document());
    assert!(empty_desc.empty_view_reason.is_some(), "empty table must explain why nothing is drawn");

    // 4. Save/reopen round-trip preserves v18 UnifiedV1 89 mm defaults and source links.
    let saved = curvebook_format::save_project_bytes(s.document()).expect("save");
    let reopened = curvebook_format::open_project_bytes(&saved).expect("reopen");
    let g_re = reopened.graph_sheet(&SheetId::new("g-mix")).expect("reopened g-mix");
    assert_eq!(g_re.spec.primary_source_sheet_id, SheetId::new("ds-mix"));
    assert!((g_re.spec.canvas_size_pt.width - 252.0).abs() < 1e-6);
}

#![allow(clippy::unwrap_used, clippy::panic)]
//! What a new graph looks like, and which edits count as the user's own choice of style.

use crate::prelude::*;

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

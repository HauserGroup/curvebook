//! Engine integration tests for Wave 22c-2 command handlers:
//! - WF-30: Calculated variable manual edit rejection and pre-mutation formula cycle checks.
//! - WF-31: `table.convertArchetype` supporting `"contingency"`.
//! - `graph.setKind` honoring `option_id` while preserving full `kind` backward compatibility.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{
    Cell, CellValue, DataSheet, DiagnosticPlotKind, GraphKind, GraphicalDataObject, GroupedArrangement, MultipleVariablesTable, TableArchetype,
    VariableSource,
};
use curvebook_engine::{ErrorCode, Session};
use serde_json::json;

use super::common::{assert_bad_input, assert_err_code, ds, grouped_rep_sheet, gs, mv_sheet, ok_cmd, session_with};

fn make_mv_sheet(id: &str) -> DataSheet {
    mv_sheet(
        id,
        "MV Calc",
        &[],
        &[
            ("A", None, &[Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)]),
            ("B", None, &[Cell::number(10.0), Cell::number(20.0), Cell::number(30.0), Cell::number(40.0)]),
            ("C", None, &[]),
        ],
    )
}

fn mv_table<'a>(session: &'a Session, id: &str) -> &'a MultipleVariablesTable {
    let TableArchetype::MultipleVariables(mv) = &ds(session, id).archetype else { panic!("expected MultipleVariables") };
    mv
}

#[test]
fn calculated_column_rejects_manual_cell_edits_clear_and_paste() {
    let mut session = session_with("Calc Guards", vec![make_mv_sheet("mv-calc")]);
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-calc", "col": 2, "formula": "=A + B" }));
    assert_eq!(mv_table(&session, "mv-calc").variables[2].cells[0].active_number(), Some(11.0));

    // 1-4. Manual setCell, mixed setCells, clearCells, and paste hitting calculated col 2 -> atomic Conflict.
    for (cmd_id, params) in [
        ("table.setCell", json!({ "sheet_id": "mv-calc", "row": 0, "col": 2, "value": 999.0 })),
        (
            "table.setCells",
            json!({ "sheet_id": "mv-calc", "edits": [{ "row": 0, "col": 0, "value": 99.0 }, { "row": 0, "col": 2, "value": 777.0 }] }),
        ),
        ("table.clearCells", json!({ "sheet_id": "mv-calc", "row": 1, "col": 2 })),
        ("table.clearCells", json!({ "sheet_id": "mv-calc", "row_start": 0, "row_end": 1, "col_start": 1, "col_end": 2 })),
        ("table.paste", json!({ "sheet_id": "mv-calc", "start_row": 0, "start_col": 1, "text": "50\t60\n70\t80" })),
        ("table.paste", json!({ "sheet_id": "mv-calc", "start_row": 0, "start_col": 1, "rows": [[50.0, 60.0]] })),
    ] {
        let _ = assert_err_code(&mut session, cmd_id, params, ErrorCode::Conflict);
    }
    let mv = mv_table(&session, "mv-calc");
    assert_eq!(
        (mv.variables[0].cells[0].active_number(), mv.variables[1].cells[0].active_number(), mv.variables[2].cells[0].active_number()),
        (Some(1.0), Some(10.0), Some(11.0))
    );

    // 5-6. Editing/pasting entered cols succeeds and recalculates col 2.
    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "mv-calc", "row": 0, "col": 0, "value": 5.0 }));
    assert_eq!(mv_table(&session, "mv-calc").variables[2].cells[0].active_number(), Some(15.0));

    ok_cmd(&mut session, "table.paste", json!({ "sheet_id": "mv-calc", "start_row": 0, "start_col": 0, "text": "2\n3" }));
    assert_eq!(
        (mv_table(&session, "mv-calc").variables[2].cells[0].active_number(), mv_table(&session, "mv-calc").variables[2].cells[1].active_number()),
        (Some(12.0), Some(23.0))
    );

    ok_cmd(&mut session, "table.paste", json!({ "sheet_id": "mv-calc", "start_row": 0, "start_col": 1, "text": "100\n200" }));
    let mv = mv_table(&session, "mv-calc");
    assert_eq!((mv.variables[2].cells[0].active_number(), mv.variables[2].cells[1].active_number()), (Some(102.0), Some(203.0)));
    assert!(matches!(mv.variables[2].source, VariableSource::Calculated { .. }));

    // 7. clearCells(all: true) clears entered cells and keeps calculated variable definition.
    ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "mv-calc", "all": true }));
    let mv = mv_table(&session, "mv-calc");
    assert!(matches!(mv.variables[2].source, VariableSource::Calculated { .. }));
    assert!(matches!(mv.variables[0].cells[0].value, CellValue::Empty));
}

#[test]
fn calculated_variable_cycle_guard_runs_before_mutation() {
    let mut session = session_with("Cycle Guard", vec![make_mv_sheet("mv-cyc")]);
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-cyc", "col": 1, "formula": "=A * 2" }));

    for params in [
        json!({ "sheet_id": "mv-cyc", "col": 2, "formula": "=C + 1" }),
        json!({ "sheet_id": "mv-cyc", "title": "LoopCol", "formula": "=LoopCol + 1" }),
        json!({ "sheet_id": "mv-cyc", "col": 0, "formula": "=B + 1" }),
        json!({ "sheet_id": "mv-cyc", "col": 1, "formula": "=B + A" }),
    ] {
        let _ = assert_err_code(&mut session, "table.setCalculatedVariable", params, ErrorCode::CycleDetected);
    }

    let mv = mv_table(&session, "mv-cyc");
    assert_eq!(mv.variables.len(), 3);
    assert!(matches!(mv.variables[0].source, VariableSource::Entered));
    assert_eq!(mv.variables[0].cells[0].active_number(), Some(1.0));
    assert!(matches!(mv.variables[2].source, VariableSource::Entered));
    assert!(matches!(&mv.variables[1].source, VariableSource::Calculated { formula } if formula.trim_start_matches('=').trim() == "A * 2"));
    assert_eq!(mv.variables[1].cells[1].active_number(), Some(4.0));
}

#[test]
fn convert_archetype_supports_contingency() {
    let grp = grouped_rep_sheet("grp-1", "2x2 Counts", &["Exposed", "Unexposed"], &[("Case", &[&[18.0], &[6.0]]), ("Control", &[&[12.0], &[24.0]])]);
    let mut session = session_with("Convert Contingency", vec![grp]);
    ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "grp-1", "target_kind": "contingency" }));

    let TableArchetype::Contingency(cont) = &ds(&session, "grp-1").archetype else { panic!("expected Contingency") };
    assert_eq!(cont.row_titles, vec![String::from("Exposed"), String::from("Unexposed")]);
    assert_eq!((cont.data_sets[0].cells[0][0].active_number(), cont.data_sets[1].cells[1][0].active_number()), (Some(18.0), Some(24.0)));
}

#[test]
fn graph_set_kind_honors_option_id_and_preserves_kind_compat() {
    let mut session = session_with("Graph OptionId", vec![make_mv_sheet("mv-1")]);
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "mv-1", "kind": "xy" }));

    for (option_id, kind_arg, expected) in [
        ("diag.residual", "xy", GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot)),
        ("diag.normal_qq", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot)),
        ("diag.heatmap", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap)),
        ("diag.volcano", "xy", GraphKind::Diagnostic(DiagnosticPlotKind::Volcano)),
        ("diag.bland_altman", "column", GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman)),
        ("diag.roc", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve)),
        ("diag.forest", "diagnostic", GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot)),
    ] {
        ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "kind": kind_arg, "option_id": option_id }));
        assert_eq!(gs(&session, "g-1").spec.kind, expected, "mismatch for `{option_id}`");
    }

    ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "kind": "column", "option_id": "col.violin" }));
    assert_eq!(gs(&session, "g-1").spec.kind, GraphKind::Column);
    assert!(matches!(gs(&session, "g-1").spec.series[0].gdo, GraphicalDataObject::Violin { half_violin_with_points: false, .. }));

    ok_cmd(
        &mut session,
        "graph.setKind",
        json!({ "sheet_id": "g-1", "kind": "column", "option_id": "col.box_whisker", "reset_series_style": false }),
    );
    assert!(matches!(gs(&session, "g-1").spec.series[0].gdo, GraphicalDataObject::Violin { .. }));

    for (kind, expected) in [("grouped", GraphKind::Grouped), ("contingency", GraphKind::Contingency)] {
        for (option_id, arr) in [
            ("grouped.interleaved", GroupedArrangement::Interleaved),
            ("grouped.stacked", GroupedArrangement::Stacked),
            ("grouped.superimposed", GroupedArrangement::Superimposed),
        ] {
            ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "kind": kind, "option_id": option_id }));
            assert_eq!((gs(&session, "g-1").spec.kind, gs(&session, "g-1").spec.grouped_arrangement), (expected, arr));
        }
    }

    ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "kind": "survival" }));
    assert_eq!(gs(&session, "g-1").spec.kind, GraphKind::Survival);
    ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "kind": "xy", "option_id": "xy_points_connecting" }));
    assert_eq!(gs(&session, "g-1").spec.kind, GraphKind::Xy);
    let _ = assert_bad_input(&mut session, "graph.setKind", json!({ "sheet_id": "g-1", "option_id": "diag.residual" }));
}

fn seed_r16_20_preset_session() -> Session {
    let mut session = Session::new();
    for (id, title, arch, cols, rows, reps) in [
        ("xy-1", "XY", "xy", 2, 4, Some(2)),
        ("grp-1", "Grouped", "grouped", 2, 3, Some(3)),
        ("col-1", "Column", "column", 2, 5, None),
        ("surv-1", "Survival", "survival", 2, 4, None),
    ] {
        let mut params = json!({ "sheet_id": id, "title": title, "archetype": arch, "cols": cols, "rows": rows });
        if let Some(r) = reps {
            params["replicates"] = json!(r);
        }
        ok_cmd(&mut session, "sheet.createData", params);
    }
    session
}

#[test]
fn r16_20_graph_presets_unified_create_initialize_and_set_kind() {
    let mut session = seed_r16_20_preset_session();
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-create-violin", "data_sheet_id": "col-1", "option_id": "col.violin" }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-init-violin", "data_sheet_id": "col-1", "initialized": false }));
    ok_cmd(&mut session, "graph.initialize", json!({ "sheet_id": "g-init-violin", "option_id": "col.violin" }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-set-violin", "data_sheet_id": "col-1", "kind": "column" }));
    ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-set-violin", "kind": "column", "option_id": "col.violin" }));

    assert_eq!(gs(&session, "g-create-violin").spec, gs(&session, "g-init-violin").spec);
    assert_eq!(gs(&session, "g-create-violin").spec, gs(&session, "g-set-violin").spec);
    assert!(matches!(gs(&session, "g-create-violin").spec.series[0].gdo, GraphicalDataObject::Violin { half_violin_with_points: false, .. }));
    assert!(gs(&session, "g-create-violin").spec.series[0].y_error_bars.is_none());

    let graphs_before = session.document().graph_sheets.len();
    let undo_before = session.undo_depth();
    let _ = assert_bad_input(&mut session, "graph.create", json!({ "sheet_id": "g-bad", "data_sheet_id": "col-1", "option_id": "parts.waffle" }));
    let _ = assert_bad_input(&mut session, "graph.initialize", json!({ "sheet_id": "g-init-violin", "option_id": "parts.waffle" }));
    assert_eq!(session.document().graph_sheets.len(), graphs_before);
    assert_eq!(session.undo_depth(), undo_before);
}

#[test]
fn r16_20_graph_set_kind_atomic_undo_across_families() {
    use curvebook_doc::{ErrorBarMetric, HistogramDisplayStyle, SummaryMeasure, SurvivalDisplayMetric};

    let mut session = seed_r16_20_preset_session();
    for (gid, src, kind) in [
        ("g-xy", "xy-1", "xy"),
        ("g-grp", "grp-1", "grouped"),
        ("g-hist", "col-1", "column"),
        ("g-diag", "grp-1", "grouped"),
        ("g-surv", "surv-1", "survival"),
    ] {
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": src, "kind": kind }));
    }

    let assert_single_undo = |sess: &mut Session, gid: &str, params: serde_json::Value, verify: &dyn Fn(&curvebook_doc::GraphSpec)| {
        let orig = gs(sess, gid).spec.clone();
        let undo_before = sess.undo_depth();
        ok_cmd(sess, "graph.setKind", params);
        assert_eq!(sess.undo_depth(), undo_before + 1);
        verify(&gs(sess, gid).spec);
        ok_cmd(sess, "edit.undo", json!({}));
        assert_eq!(gs(sess, gid).spec, orig);
    };

    assert_single_undo(
        &mut session,
        "g-xy",
        json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "sem" }),
        &|spec| {
            assert!(matches!(spec.series[0].gdo, GraphicalDataObject::ScatterAndLine { marker: Some(_), line: None, .. }));
            assert_eq!(spec.series[0].y_error_bars.map(|e| e.metric), Some(ErrorBarMetric::Sem));
        },
    );
    assert_single_undo(
        &mut session,
        "g-xy",
        json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter_line", "error_bar_metric": "none" }),
        &|spec| {
            assert!(matches!(spec.series[0].gdo, GraphicalDataObject::ScatterAndLine { marker: Some(_), line: Some(_), .. }));
            assert!(spec.series[0].y_error_bars.is_none());
        },
    );
    assert_single_undo(
        &mut session,
        "g-grp",
        json!({
            "sheet_id": "g-grp",
            "kind": "grouped",
            "option_id": "grouped.interleaved",
            "summary_measure": "median",
            "error_bar_metric": "ci95"
        }),
        &|spec| {
            assert_eq!(spec.grouped_arrangement, GroupedArrangement::Interleaved);
            assert!(matches!(spec.series[0].gdo, GraphicalDataObject::BarWithReplicates { summary: SummaryMeasure::Median, .. }));
            assert_eq!(spec.series[0].y_error_bars.map(|e| e.metric), Some(ErrorBarMetric::ConfidenceInterval95));
        },
    );
    assert_single_undo(
        &mut session,
        "g-grp",
        json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked", "summary_measure": "geometric_mean" }),
        &|spec| {
            assert_eq!(spec.grouped_arrangement, GroupedArrangement::Stacked);
            assert!(matches!(spec.series[0].gdo, GraphicalDataObject::BarWithReplicates { summary: SummaryMeasure::GeometricMean, .. }));
            assert!(spec.series.iter().all(|s| s.y_error_bars.is_none()));
        },
    );
    assert_single_undo(&mut session, "g-hist", json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.cumulative" }), &|spec| {
        assert_eq!(spec.kind, GraphKind::Histogram);
        assert_eq!(spec.histogram.display_style, HistogramDisplayStyle::XyCurve);
        assert!(spec.histogram.cumulative);
        assert!(spec.series.iter().all(|s| s.y_error_bars.is_none()));
    });
    assert_single_undo(
        &mut session,
        "g-hist",
        json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.bars", "histogram_display_style": "step_outline", "histogram_cumulative": true }),
        &|spec| {
            assert_eq!(spec.histogram.display_style, HistogramDisplayStyle::StepOutline);
            assert!(spec.histogram.cumulative);
        },
    );
    assert_single_undo(&mut session, "g-diag", json!({ "sheet_id": "g-diag", "kind": "diagnostic", "option_id": "diag.forest" }), &|spec| {
        assert_eq!(spec.kind, GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot));
        assert!(spec.series.iter().all(|s| s.y_error_bars.is_none()));
    });
    assert_single_undo(
        &mut session,
        "g-surv",
        json!({
            "sheet_id": "g-surv",
            "kind": "survival",
            "option_id": "survival.km",
            "survival_metric": "percent_cumulative_event",
            "survival_staircase": false,
            "survival_error_display": "sem"
        }),
        &|spec| {
            assert!(matches!(
                spec.series[0].gdo,
                GraphicalDataObject::KaplanMeierStep {
                    display_metric: SurvivalDisplayMetric::PercentCumulativeEvent,
                    staircase: false,
                    error_display: Some(ErrorBarMetric::Sem),
                    show_greenwood_ci: false,
                    ..
                }
            ));
        },
    );
    assert_single_undo(
        &mut session,
        "g-surv",
        json!({
            "sheet_id": "g-surv",
            "kind": "survival",
            "option_id": "survival.km",
            "survival_error_display": "ci95"
        }),
        &|spec| {
            assert!(matches!(
                spec.series[0].gdo,
                GraphicalDataObject::KaplanMeierStep {
                    error_display: Some(ErrorBarMetric::ConfidenceInterval95),
                    show_greenwood_ci: true,
                    ..
                }
            ));
        },
    );

    // PR110-01: kind-only graph.setKind preserves existing histogram mode and grouped arrangement.
    ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.cumulative" }));
    ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-hist", "kind": "histogram", "reset_series_style": false }));
    assert_eq!(gs(&session, "g-hist").spec.histogram.display_style, HistogramDisplayStyle::XyCurve);
    assert!(gs(&session, "g-hist").spec.histogram.cumulative);

    ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked" }));
    ok_cmd(&mut session, "graph.setKind", json!({ "sheet_id": "g-grp", "kind": "grouped", "reset_series_style": false }));
    assert_eq!(gs(&session, "g-grp").spec.grouped_arrangement, GroupedArrangement::Stacked);
}

#[test]
fn r16_20_graph_set_kind_rejects_invalid_or_incompatible_options_without_mutation() {
    let mut session = seed_r16_20_preset_session();
    for (gid, src, kind) in [("g-xy", "xy-1", "xy"), ("g-grp", "grp-1", "grouped"), ("g-hist", "col-1", "column"), ("g-diag", "grp-1", "grouped")] {
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": src, "kind": kind }));
    }

    let snaps = [
        ("g-xy", gs(&session, "g-xy").spec.clone()),
        ("g-grp", gs(&session, "g-grp").spec.clone()),
        ("g-hist", gs(&session, "g-hist").spec.clone()),
        ("g-diag", gs(&session, "g-diag").spec.clone()),
    ];
    let undo_snap = session.undo_depth();

    for (params, expected_ptr) in [
        (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "unknown.preset" }), "/option_id"),
        (json!({ "sheet_id": "g-xy", "kind": "not_a_kind" }), "/kind"),
        (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "grouped_arrangement": "stacked" }), "/grouped_arrangement"),
        (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "histogram_display_style": "bars" }), "/histogram_display_style"),
        (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "histogram_cumulative": true }), "/histogram_cumulative"),
        (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "summary_measure": "median" }), "/summary_measure"),
        (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "survival_metric": "fraction" }), "/survival_metric"),
        (json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "bogus" }), "/error_bar_metric"),
        (json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked", "error_bar_metric": "sd" }), "/error_bar_metric"),
        (
            json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.interleaved", "grouped_arrangement": "diagonal" }),
            "/grouped_arrangement",
        ),
        (json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.bars", "error_bar_metric": "sem" }), "/error_bar_metric"),
        (json!({ "sheet_id": "g-diag", "kind": "diagnostic", "option_id": "diag.forest", "error_bar_metric": "ci95" }), "/error_bar_metric"),
        // PR110-02: reject series-level overrides when reset_series_style is false.
        (
            json!({ "sheet_id": "g-grp", "kind": "column", "option_id": "col.bar_replicates", "summary_measure": "median", "reset_series_style": false }),
            "/summary_measure",
        ),
        (
            json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "sem", "reset_series_style": false }),
            "/error_bar_metric",
        ),
        // PR110-03: reject unsupported survival_error_display metrics.
        (
            json!({ "sheet_id": "g-xy", "kind": "survival", "option_id": "survival.km", "survival_error_display": "Range" }),
            "/survival_error_display",
        ),
    ] {
        let err = assert_bad_input(&mut session, "graph.setKind", params.clone());
        assert_eq!(
            err.details.as_ref().and_then(|d| d.get("pointer")).and_then(|v| v.as_str()),
            Some(expected_ptr),
            "expected pointer `{expected_ptr}` for {params}: {err:?}"
        );
    }

    for (gid, before) in snaps {
        assert_eq!(gs(&session, gid).spec, before);
    }
    assert_eq!(session.undo_depth(), undo_snap);
}

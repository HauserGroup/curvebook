#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Reactive DAG recalculation, paste-link, external delimited links, info hooks, and result-tab extraction tests.

use std::collections::HashSet;
use std::fs;

use curvebook_chart::{ScenePrimitive, compile_graph};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AxisSpec, BaselineOperation, Cell, CellCoord, CellValue, ChecklistItem, ChecklistStatus, ColumnDesignHint,
    ColumnTable, ConstantValue, CurveSamplePoint, DataSheet, EmbeddedTableStyle, ErrorCode, FitMethod, FittedCurveOverlay, FloatingNote,
    GraphAnnotation, GraphSheet, GroupedTable, HookSource, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoSheet, InternalLinkKind,
    LinearRegressionSpec, LinkSource, LinkedDataRegion, MultipleVariablesTable, NonlinearFitSpec, NormalizeAnchor, PairwiseComparisonRecord,
    ParameterRule, ParameterScope, ProjectDocument, RectPt, RegressionOverlaySpec, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus,
    ResultTab, ResultTabKind, SheetCellRange, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, TransformAnalysisSpec, VariableRole,
    WeightingScheme, XColumnMode, XyTable,
};
use curvebook_engine::Session;
use curvebook_engine::cmd::{self, Effects};
use curvebook_engine::dag::{self, recalculate_project_with_report};
use curvebook_fit::HookContext;
use curvebook_testkit::metrics::assert_approx_eq;
use curvebook_transform::TransformContext;
use serde_json::{Value, json};

use crate::common::{
    TempDir, approx_eq, assert_bad_input, assert_err_cases, assert_err_code, cell_num, col_opt_nums, col_sheet, ds, grouped_rep_sheet, mv_sheet,
    ok_cmd, ok_typed, redo_cmd, rs, run_wire_as_typed, save_and_reopen, scalar, session_with, subcol_opt_nums, undo_cmd, xy_sheet,
};

fn assert_rows(sheet: &DataSheet, expected: &[(&[f64], bool)]) {
    for (r, (vals, excl)) in expected.iter().enumerate() {
        for (col, &exp) in vals.iter().enumerate() {
            let cell = sheet.cell(CellCoord::new(r, col, 0)).unwrap();
            assert_eq!(cell.excluded, *excl, "row {r} col {col}");
            assert!((cell.value.finite_f64().unwrap() - exp).abs() < 1e-10, "row {r} col {col}: {cell:?}");
        }
    }
}

fn import_csv(s: &mut Session, id: &str, csv: &str) {
    ok_cmd(s, "table.importCsv", json!({ "sheet_id": id, "csv": csv, "has_header": false, "archetype": "column" }));
}

fn make_linear_xy(id: &str, title: &str, slope: f64, intercept: f64) -> DataSheet {
    let ys: Vec<f64> = (1..=5).map(|i| slope * (i as f64) + intercept).collect();
    xy_sheet(id, title, "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("10.0", &ys)])
}

fn plant_sentinels(session: &Session, ids: &[&str]) -> Session {
    let mut doc = session.document().clone();
    for rid in ids {
        let r = doc.result_sheet_mut(&SheetId::new(*rid)).unwrap();
        r.scalars.retain(|s| s.key != "__untouched__");
        r.scalars.push(ResultScalarEntry { key: "__untouched__".into(), data_set_index: None, value: 98765.0, units: None });
    }
    Session::from_document(doc)
}

fn has_sentinel(session: &Session, res_id: &str) -> bool {
    rs(session, res_id).scalars.iter().any(|s| s.key == "__untouched__")
}

fn hook_rule(name: &str, h: HookSource) -> ParameterRule {
    ParameterRule { name: name.into(), scope: ParameterScope::HookedConstant(h), initial_override: None, lower_bound: None, upper_bound: None }
}

fn find_tab_metric(session: &Session, res_id: &str, metric_label: &str) -> Option<f64> {
    let tab = rs(session, res_id).tabs.first()?;
    let idx = tab.row_labels.iter().position(|lbl| lbl.eq_ignore_ascii_case(metric_label))?;
    tab.rows.get(idx)?.iter().find_map(ResultCell::as_f64)
}

fn seed_two_group_col(id: &str) -> DataSheet {
    col_sheet(id, "TwoGroup", &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.0]), ("Drug", &[15.2, 16.0, 14.8, 17.1, 15.9])])
}

fn setup_s07_12_session() -> Session {
    let mut doc = ProjectDocument::new("DAG Incremental").unwrap();
    let mut info_c = InfoSheet::new_preseeded("info-c", "Info C").unwrap();
    info_c.set_constant("Scale", ConstantValue::Number(100.0), None).unwrap();
    info_c.set_constant("Multiplier", ConstantValue::Number(2.0), None).unwrap();
    info_c.linked_data_sheets.push(SheetId::new("data-c"));
    doc.add_info_sheet(info_c).unwrap();

    doc.add_data_sheet(make_linear_xy("data-a", "Table A", 2.0, 1.0)).unwrap();
    doc.add_data_sheet(make_linear_xy("data-b", "Table B", 3.0, 0.0)).unwrap();
    let mut ds_c = make_linear_xy("data-c", "Table C", 1.5, 0.5);
    ds_c.info_sheet_id = Some(SheetId::new("info-c"));
    doc.add_data_sheet(ds_c).unwrap();
    doc.add_data_sheet(make_linear_xy("data-d", "Table D", 0.0, 0.0)).unwrap();

    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec::new("res-a", "data-a", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap()).unwrap(),
    )
    .unwrap();
    doc.add_result_sheet(
        ResultSheet::new(
            AnalysisSpec::new(
                "res-c",
                "data-c",
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::FixedValue(0.0),
                    hundred_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant { info_sheet_id: None, constant_name: "Scale".into() }),
                    output_percent: true,
                    per_data_set: false,
                }),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();

    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.parameter_rules.push(hook_rule("Slope", HookSource::InfoConstant { info_sheet_id: None, constant_name: "Multiplier".into() }));
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-c2", "res-c", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap()).unwrap())
        .unwrap();

    let mut nl_title = NonlinearFitSpec::new("straight_line");
    nl_title.parameter_rules.push(hook_rule("Slope", HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("data-c"), data_set_index: 0 }));
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec::new("res-title", "data-c", AnalysisKind::NonlinearRegression(Box::new(nl_title))).unwrap()).unwrap(),
    )
    .unwrap();

    dag::recalculate_project(&mut doc).unwrap();
    let mut session = Session::from_document(doc);
    run_wire_as_typed(
        &mut session,
        &[
            ("table.pasteLink", json!({ "source_sheet_id": "data-c", "target_sheet_id": "data-d" })),
            ("analysis.add", json!({ "sheet_id": "res-d", "source_sheet_id": "data-d", "kind": "linear_regression" })),
        ],
    );
    session
}

// ---------------------------------------------------------------------------
// Paste-link predicates, append links, external links, & info binding guards
// ---------------------------------------------------------------------------

#[test]
fn fa_x2_01_internal_paste_link_preserves_baseline_and_exclude_row_predicate_across_edit_recalc_and_roundtrip() {
    let mut s = session_with(
        "FA-X2-01 Internal Live Link",
        vec![
            col_sheet("src", "Source", &[("A", &[10.0, 10.0, 20.0, 5.0]), ("B", &[25.0, 35.0, 30.0, 22.0]), ("C", &[40.0, 50.0, 45.0, 30.0])]),
            col_sheet("dst", "Normalized Target", &[("A", &[0.0; 4]), ("B", &[0.0; 4]), ("C", &[0.0; 4])]),
        ],
    );
    run_wire_as_typed(
        &mut s,
        &[
            ("analysis.add", json!({ "source_sheet_id": "dst", "sheet_id": "res-desc", "kind": "descriptive" })),
            (
                "table.pasteLink",
                json!({ "target_sheet_id": "dst", "source_sheet_id": "src", "baseline": { "col": 0, "op": "difference" }, "exclude_row_predicate": "B > 20" }),
            ),
        ],
    );
    let dst0 = ds(&s, "dst");
    assert_eq!(
        (dst0.linked_regions.len(), dst0.linked_regions[0].spec.filter.baseline, dst0.linked_regions[0].spec.filter.exclude_row_predicate.as_deref()),
        (1, Some((0, BaselineOperation::Difference)), Some("B > 20"))
    );
    assert_rows(dst0, &[(&[0.0, 15.0, 30.0], false), (&[0.0, 25.0, 40.0], true), (&[0.0, 10.0, 25.0], false), (&[0.0, 17.0, 25.0], false)]);
    assert!((rs(&s, "res-desc").lookup_scalar("Mean", Some(1)).unwrap() - 14.0).abs() < 1e-10);

    run_wire_as_typed(
        &mut s,
        &[
            ("table.setCell", json!({ "sheet_id": "src", "row": 1, "col": 0, "value": 20.0 })),
            ("table.setCell", json!({ "sheet_id": "src", "row": 2, "col": 1, "value": 50.0 })),
        ],
    );
    let expected_after: &[(&[f64], bool)] =
        &[(&[0.0, 15.0, 30.0], false), (&[0.0, 15.0, 30.0], false), (&[0.0, 30.0, 25.0], true), (&[0.0, 17.0, 25.0], false)];
    let expected_mean = (15.0 + 15.0 + 17.0) / 3.0;
    assert_rows(ds(&s, "dst"), expected_after);
    assert!((rs(&s, "res-desc").lookup_scalar("Mean", Some(1)).unwrap() - expected_mean).abs() < 1e-10);
    assert_eq!(ok_cmd(&mut s, "project.recalculate", json!({})).payload["refreshed_links"], json!(1));
    assert_rows(ds(&s, "dst"), expected_after);

    let mut reopened = Session::from_document(serde_json::from_str::<ProjectDocument>(&serde_json::to_string(s.document()).unwrap()).unwrap());
    assert_eq!(ok_cmd(&mut reopened, "project.recalculate", json!({})).payload["refreshed_links"], json!(1));
    assert_rows(ds(&reopened, "dst"), expected_after);
    assert!((rs(&reopened, "res-desc").lookup_scalar("Mean", Some(1)).unwrap() - expected_mean).abs() < 1e-10);
}

#[test]
fn fa_x2_01_external_csv_paste_link_preserves_percent_change_and_predicate_on_recalculate() {
    let dir = TempDir::new("csv-baseline-pred");
    let csv_path = dir.child("plate.csv");
    fs::write(&csv_path, "10,20\n10,30\n10,15\n").unwrap();

    let mut s = session_with("FA-X2-01 External CSV", vec![col_sheet("dst", "CSV Target", &[("A", &[0.0; 3]), ("B", &[0.0; 3])])]);
    ok_cmd(
        &mut s,
        "table.pasteLink",
        json!({ "target_sheet_id": "dst", "source_path": csv_path.to_string_lossy(), "delimiter": ",", "baseline": { "col": 0, "op": "percent_change" }, "exclude_row_predicate": "B > 150" }),
    );
    assert_eq!(
        (ds(&s, "dst").linked_regions[0].spec.filter.baseline, ds(&s, "dst").linked_regions[0].spec.filter.exclude_row_predicate.as_deref()),
        (Some((0, BaselineOperation::PercentChange)), Some("B > 150"))
    );
    assert_rows(ds(&s, "dst"), &[(&[0.0, 100.0], false), (&[0.0, 200.0], true), (&[0.0, 50.0], false)]);

    fs::write(&csv_path, "10,20\n10,20\n10,40\n").unwrap();
    assert_eq!(ok_cmd(&mut s, "project.recalculate", json!({})).payload["refreshed_links"], json!(1));
    assert_rows(ds(&s, "dst"), &[(&[0.0, 100.0], false), (&[0.0, 100.0], false), (&[0.0, 300.0], true)]);
}

#[test]
fn fa_x2_01_link_spec_precedence_and_legacy_project_deserialization_compat() {
    let mut s = session_with(
        "FA-X2-01 LinkSpec & Legacy",
        vec![
            col_sheet("src", "Source", &[("A", &[2.0, 4.0]), ("B", &[10.0, 12.0])]),
            col_sheet("dst-keep", "Keep", &[("A", &[0.0; 2]), ("B", &[0.0; 2])]),
            col_sheet("dst-override", "Override", &[("A", &[0.0; 2]), ("B", &[0.0; 2])]),
        ],
    );
    let base_link_spec = json!({
        "source": { "InternalSheet": { "sheet_id": "src", "kind": "DataSheet", "tab_id": null, "range": { "start": { "row": 0, "col": 0, "subcol": 0 }, "end": { "row": 1, "col": 1, "subcol": 0 } } } },
        "filter": { "row_window": null, "col_window": null, "decimate_every_k": null, "unstack_group_column": null, "parse_asterisk_exclusions": true, "baseline": [0, "Ratio"], "exclude_row_predicate": "B < 4" },
        "placement": { "mode": "Overwrite", "anchor": { "row": 0, "col": 0, "subcol": 0 }, "propagate_title_header": false, "skip_contiguous_blanks": false, "transpose": false }
    });
    run_wire_as_typed(
        &mut s,
        &[
            ("table.pasteLink", json!({ "target_sheet_id": "dst-keep", "link_spec": base_link_spec })),
            (
                "table.pasteLink",
                json!({ "target_sheet_id": "dst-override", "baseline": { "col": 0, "op": "difference" }, "exclude_row_predicate": "B > 8", "link_spec": base_link_spec }),
            ),
        ],
    );
    assert_rows(ds(&s, "dst-keep"), &[(&[1.0, 5.0], false), (&[1.0, 3.0], true)]);
    assert_eq!(
        (
            ds(&s, "dst-override").linked_regions[0].spec.filter.baseline,
            ds(&s, "dst-override").linked_regions[0].spec.filter.exclude_row_predicate.as_deref()
        ),
        (Some((0, BaselineOperation::Difference)), Some("B > 8"))
    );
    assert_rows(ds(&s, "dst-override"), &[(&[0.0, 8.0], false), (&[0.0, 8.0], false)]);

    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "src", "row": 1, "col": 1, "value": 14.0 }));
    assert_rows(ds(&s, "dst-keep"), &[(&[1.0, 5.0], false), (&[1.0, 3.5], true)]);
    assert_rows(ds(&s, "dst-override"), &[(&[0.0, 8.0], false), (&[0.0, 10.0], true)]);

    let mut doc_json: Value = serde_json::to_value(s.document()).unwrap();
    for sheet in doc_json["data_sheets"].as_array_mut().unwrap() {
        for reg in sheet["linked_regions"].as_array_mut().unwrap() {
            if let Some(m) = reg["spec"]["filter"].as_object_mut() {
                m.remove("baseline");
                m.remove("exclude_row_predicate");
            }
        }
    }
    let mut legacy = Session::from_document(serde_json::from_value::<ProjectDocument>(doc_json).unwrap());
    assert_eq!(
        (
            ds(&legacy, "dst-keep").linked_regions[0].spec.filter.baseline,
            ds(&legacy, "dst-keep").linked_regions[0].spec.filter.exclude_row_predicate.as_deref()
        ),
        (None, None)
    );
    ok_cmd(&mut legacy, "project.recalculate", json!({}));
    assert_rows(ds(&legacy, "dst-keep"), &[(&[2.0, 10.0], false), (&[4.0, 14.0], false)]);
}

#[test]
fn r1_s07_01_append_rows_link_preserves_user_rows_on_create_refresh_grow_and_shrink() {
    let mut s = Session::new();
    import_csv(&mut s, "dst", "1\n2\n3\n4\n5");
    import_csv(&mut s, "src", "100\n200\n300");
    ok_cmd(&mut s, "table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": "src", "mode": "append" }));

    let exp_range = SheetCellRange::new(CellCoord::new(5, 0, 0), CellCoord::new(7, 0, 0));
    assert_eq!(col_opt_nums(&s, "dst", 0), vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0), Some(100.0), Some(200.0), Some(300.0)]);
    assert_eq!((ds(&s, "dst").linked_regions.len(), ds(&s, "dst").linked_regions[0].target_range), (1, exp_range));

    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "src", "row": 1, "col": 0, "value": 250.0 }));
    assert_eq!(col_opt_nums(&s, "dst", 0), vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0), Some(100.0), Some(250.0), Some(300.0)]);

    ok_cmd(&mut s, "table.clearCells", json!({ "sheet_id": "src", "cells": [{ "row": 2, "col": 0 }] }));
    assert_eq!(col_opt_nums(&s, "dst", 0), vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0), Some(100.0), Some(250.0), None]);
    assert_eq!(ds(&s, "dst").linked_regions[0].target_range, exp_range);

    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "src", "row": 2, "col": 0, "value": 350.0 }));
    assert_eq!(col_opt_nums(&s, "dst", 0), vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0), Some(100.0), Some(250.0), Some(350.0)]);
    assert_eq!(ds(&s, "dst").linked_regions[0].target_range, exp_range);
}

#[test]
fn r1_s07_01b_append_columns_and_grouped_subcol_shrink_refresh_in_place() {
    let mut s = session_with(
        "AppendColumns",
        vec![
            col_sheet("dst-col", "Target", &[("Baseline", &[10.0, 20.0])]),
            col_sheet("src-col", "Source", &[("TreatA", &[1.0, 2.0]), ("TreatB", &[3.0, 4.0])]),
        ],
    );
    ok_cmd(
        &mut s,
        "table.pasteLink",
        json!({ "target_sheet_id": "dst-col", "source_sheet_id": "src-col", "mode": "append_columns", "propagate_title_header": true }),
    );
    assert_eq!(
        (col_opt_nums(&s, "dst-col", 0), col_opt_nums(&s, "dst-col", 1), col_opt_nums(&s, "dst-col", 2)),
        (vec![Some(10.0), Some(20.0)], vec![Some(1.0), Some(2.0)], vec![Some(3.0), Some(4.0)])
    );
    let titles = |sess: &Session| match &ds(sess, "dst-col").archetype {
        TableArchetype::Column(t) => t.data_sets.iter().map(|d| d.title.clone()).collect::<Vec<_>>(),
        _ => panic!("expected Column"),
    };
    assert_eq!(titles(&s), vec!["Baseline", "TreatA", "TreatB"]);

    run_wire_as_typed(
        &mut s,
        &[
            ("table.setCell", json!({ "sheet_id": "src-col", "row": 0, "col": 0, "value": 11.0 })),
            ("table.setGroupTitles", json!({ "sheet_id": "src-col", "col": 0, "title": "TreatA_v2" })),
        ],
    );
    assert_eq!(
        (col_opt_nums(&s, "dst-col", 0), col_opt_nums(&s, "dst-col", 1), ds(&s, "dst-col").linked_regions.len(), titles(&s)),
        (vec![Some(10.0), Some(20.0)], vec![Some(11.0), Some(2.0)], 1, vec!["Baseline".into(), "TreatA_v2".into(), "TreatB".into()])
    );

    let g_src = grouped_rep_sheet(
        "g-src",
        "G Source",
        &["R0", "R1"],
        &[("A", &[&[1.0, 2.0, 3.0], &[11.0, 12.0, 13.0]]), ("B", &[&[4.0, 5.0, 6.0], &[14.0, 15.0, 16.0]])],
    );
    let g_dst =
        DataSheet::new("g-dst", "G Dest", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap())).unwrap();
    let mut gs = session_with("Grouped Shrink", vec![g_src, g_dst]);
    ok_cmd(
        &mut gs,
        "table.pasteLink",
        json!({ "target_sheet_id": "g-dst", "source_sheet_id": "g-src", "mode": "overwrite", "start_row": 0, "start_col": 0 }),
    );
    assert_eq!(subcol_opt_nums(&gs, "g-dst", 1, 2)[1], Some(16.0));

    let clear_cells: Vec<_> =
        [(1, 0), (0, 1), (1, 1)].into_iter().flat_map(|(r, c)| (0..3).map(move |sc| json!({ "row": r, "col": c, "subcol": sc }))).collect();
    ok_cmd(&mut gs, "table.clearCells", json!({ "sheet_id": "g-src", "cells": clear_cells }));
    assert_eq!(
        (
            subcol_opt_nums(&gs, "g-dst", 0, 0),
            subcol_opt_nums(&gs, "g-dst", 0, 2),
            subcol_opt_nums(&gs, "g-dst", 1, 0),
            subcol_opt_nums(&gs, "g-dst", 1, 2)
        ),
        (vec![Some(1.0), None], vec![Some(3.0), None], vec![None, None], vec![None, None])
    );
}

#[test]
fn r1_s07_03_external_delimited_link_clears_stale_rows_on_shrink_and_append() {
    let dir = TempDir::new("external-refresh");
    let (plate_path, append_path) = (dir.child("plate.csv"), dir.child("plate_append.csv"));
    fs::write(&plate_path, "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n").unwrap();

    let mut s = Session::new();
    import_csv(&mut s, "d", "0");
    ok_cmd(&mut s, "table.pasteLink", json!({ "target_sheet_id": "d", "source_path": plate_path.to_string_lossy(), "delimiter": "," }));
    assert_eq!(col_opt_nums(&s, "d", 0), (1..=10).map(|v| Some(f64::from(v))).collect::<Vec<_>>());

    fs::write(&plate_path, "11\n12\n13\n14\n15\n16\n17\n18\n").unwrap();
    assert_eq!(ok_cmd(&mut s, "project.recalculate", json!({})).payload["refreshed_links"], json!(1));
    let expected_8: Vec<_> = (11..=18).map(|v| Some(f64::from(v))).collect();
    let after = col_opt_nums(&s, "d", 0);
    assert_eq!((&after[0..8], &after[8..10]), (expected_8.as_slice(), [None, None].as_slice()));
    assert_eq!(
        (ds(&s, "d").linked_regions.len(), ds(&s, "d").linked_regions[0].target_range),
        (1, SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(7, 0, 0)))
    );

    fs::remove_file(&plate_path).unwrap();
    let missing_out = ok_cmd(&mut s, "project.recalculate", json!({}));
    assert!(missing_out.warnings.iter().any(|w| w.contains("failed reading linked file")), "warnings: {:?}", missing_out.warnings);
    assert!(ds(&s, "d").linked_regions[0].provenance_summary.starts_with("[Unavailable] "));
    assert!(&col_opt_nums(&s, "d", 0)[0..8] == expected_8.as_slice());

    fs::write(&append_path, "100\n200\n300\n").unwrap();
    let mut s_app = Session::new();
    import_csv(&mut s_app, "app", "1\n2");
    ok_cmd(
        &mut s_app,
        "table.importCsv",
        json!({ "sheet_id": "app", "path": append_path.to_string_lossy(), "has_header": false, "mode": "append", "link": true }),
    );
    assert_eq!(col_opt_nums(&s_app, "app", 0), vec![Some(1.0), Some(2.0), Some(100.0), Some(200.0), Some(300.0)]);

    fs::write(&append_path, "105\n205\n305\n405\n").unwrap();
    ok_cmd(&mut s_app, "project.recalculate", json!({}));
    assert_eq!(col_opt_nums(&s_app, "app", 0), vec![Some(1.0), Some(2.0), Some(105.0), Some(205.0), Some(305.0), Some(405.0)]);

    fs::write(&append_path, "110\n220\n").unwrap();
    ok_cmd(&mut s_app, "project.recalculate", json!({}));
    assert_eq!(col_opt_nums(&s_app, "app", 0), vec![Some(1.0), Some(2.0), Some(110.0), Some(220.0), None, None]);
    assert_eq!(
        (ds(&s_app, "app").linked_regions.len(), ds(&s_app, "app").linked_regions[0].target_range),
        (1, SheetCellRange::new(CellCoord::new(2, 0, 0), CellCoord::new(3, 0, 0)))
    );
}

#[test]
fn r1_s07_08a_calculated_variables_never_fall_back_to_unrelated_info_sheet() {
    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "plate2", "info_sheet_id": "plate2-info", "auto_info": true })),
            ("info.setConstant", json!({ "sheet_id": "plate2-info", "name": "K", "value": 10.0 })),
            (
                "sheet.createData",
                json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 2, "rows": 3, "info_sheet_id": "mv-info", "auto_info": true }),
            ),
            ("table.setGroupTitles", json!({ "sheet_id": "mv", "col": 0, "title": "Raw" })),
            ("info.setConstant", json!({ "sheet_id": "mv-info", "name": "K", "value": 3.0 })),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv", "title": "C", "formula": "=[Raw] * Info(\"K\")" })),
            ("table.setCell", json!({ "sheet_id": "mv", "row": 0, "col": 0, "value": 1.0 })),
        ],
    );
    assert_eq!(col_opt_nums(&s, "mv", 2)[0], Some(3.0));

    assert_err_code(&mut s, "sheet.delete", json!({ "sheet_id": "mv-info", "cascade": false }), ErrorCode::Conflict);
    let err_del = s.execute("sheet.delete", json!({ "sheet_id": "mv-info" })).unwrap_err();
    assert!(
        err_del.message().contains("failed")
            && s.document().info_sheet(&SheetId::new("mv-info")).is_some()
            && col_opt_nums(&s, "mv", 2)[0] == Some(3.0)
    );

    let mut broken_doc = s.document().clone();
    broken_doc.data_sheet_mut(&SheetId::new("mv")).unwrap().info_sheet_id = None;
    assert!(dag::recalculate_project(&mut broken_doc).unwrap_err().message().contains("failed"));

    let mut s_plain = Session::new();
    run_wire_as_typed(
        &mut s_plain,
        &[
            ("sheet.createData", json!({ "sheet_id": "other", "info_sheet_id": "other-info", "auto_info": true })),
            ("info.setConstant", json!({ "sheet_id": "other-info", "name": "K", "value": 99.0 })),
            (
                "sheet.createData",
                json!({ "sheet_id": "mv-no-info", "kind": "multiple_variables", "cols": 1, "rows": 2, "info_sheet_id": "mv-plain-info", "auto_info": true }),
            ),
            ("table.setGroupTitles", json!({ "sheet_id": "mv-no-info", "col": 0, "title": "Raw" })),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-no-info", "title": "Dbl", "formula": "=[Raw] * 2" })),
            ("table.setCell", json!({ "sheet_id": "mv-no-info", "row": 0, "col": 0, "value": 4.0 })),
            ("sheet.delete", json!({ "sheet_id": "mv-plain-info" })),
        ],
    );
    assert!(
        s_plain.document().info_sheet(&SheetId::new("mv-plain-info")).is_none()
            && ds(&s_plain, "mv-no-info").info_sheet_id.is_none()
            && col_opt_nums(&s_plain, "mv-no-info", 1)[0] == Some(8.0)
    );
}

#[test]
fn r1_s07_08b_fit_and_transform_hooks_strictly_require_bound_info_sheet() {
    let mut doc = ProjectDocument::new("Hook Binding Regression").unwrap();
    for (id, val) in [("plate2-info", 1000.0), ("curve-info", 50.0)] {
        let mut info = InfoSheet::new_preseeded(id, id).unwrap();
        info.set_constant("Scale", ConstantValue::Number(val), None).unwrap();
        info.set_constant("Top", ConstantValue::Number(val), None).unwrap();
        doc.add_info_sheet(info).unwrap();
    }
    let (doses, resp) = ([-9.0, -8.0, -7.0, -6.0, -5.0, -4.0], [2.0, 5.0, 15.0, 35.0, 46.0, 49.0]);
    let mut d1 = xy_sheet("xy-1", "Dose Response", "X", &doses, &[("Y", &resp)]);
    d1.info_sheet_id = Some(SheetId::new("curve-info"));
    doc.add_data_sheet(d1).unwrap();
    doc.add_data_sheet(xy_sheet("xy-2", "Dose Response 2", "X", &doses, &[("Y", &resp)])).unwrap();

    doc.add_result_sheet(
        ResultSheet::new(
            AnalysisSpec::new(
                "res-xform",
                "xy-1",
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::FixedValue(0.0),
                    hundred_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant { info_sheet_id: None, constant_name: "Scale".into() }),
                    output_percent: true,
                    per_data_set: false,
                }),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();

    let mk_nl = |info_id: Option<&str>| {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.method = FitMethod::LeastSquares;
        nl.weighting = WeightingScheme::None;
        nl.parameter_rules.push(hook_rule("Top", HookSource::InfoConstant { info_sheet_id: info_id.map(SheetId::new), constant_name: "Top".into() }));
        nl
    };
    for (rid, src, info_id) in [("res-fit", "xy-1", None), ("res-chain", "res-xform", None), ("res-explicit", "xy-2", Some("curve-info"))] {
        doc.add_result_sheet(
            ResultSheet::new(AnalysisSpec::new(rid, src, AnalysisKind::NonlinearRegression(Box::new(mk_nl(info_id)))).unwrap()).unwrap(),
        )
        .unwrap();
    }

    dag::recalculate_project(&mut doc).unwrap();
    let rids = ["res-xform", "res-fit", "res-chain", "res-explicit"];
    let mut s = Session::from_document(doc);
    for rid in rids {
        assert_eq!(rs(&s, rid).status, ResultStatus::UpToDate);
    }

    assert_err_code(&mut s, "sheet.delete", json!({ "sheet_id": "curve-info", "cascade": false }), ErrorCode::Conflict);
    ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "curve-info" }));
    assert!(s.document().info_sheet(&SheetId::new("curve-info")).is_none() && ds(&s, "xy-1").info_sheet_id.is_none());
    for rid in rids {
        assert!(matches!(rs(&s, rid).status, ResultStatus::Failed { .. }) && rs(&s, rid).fitted_curves.is_empty());
    }
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "xy-1", "row": 0, "col": 0, "value": 2.5 }));
    for rid in rids {
        assert!(matches!(rs(&s, rid).status, ResultStatus::Failed { .. }));
    }
}

#[test]
fn r1_s07_03_external_csv_and_tsv_shrink_grow_and_empty_refresh() {
    let dir = TempDir::new("s4a-eng");
    let (csv_path, tsv_path, offset_csv, save_path) =
        (dir.child("external.csv"), dir.child("external.tsv"), dir.child("offset.csv"), dir.child("project.curvebook"));
    fs::write(&csv_path, "1,10,100\n2,20,200\n3,30,300\n4,40,400\n").unwrap();
    fs::write(&tsv_path, "10\t1.5\t2.5\t3.5\n20\t4.5\t5.5\t6.5\n30\t7.5\t8.5\t9.5\n").unwrap();
    fs::write(&offset_csv, "1.25,2.5\n3.75,4.5\n").unwrap();

    let mut session = Session::new();
    run_wire_as_typed(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "d-csv", "kind": "column", "cols": 3, "rows": 4 })),
            ("sheet.createData", json!({ "sheet_id": "d-tsv", "kind": "column", "cols": 4, "rows": 3 })),
            ("table.pasteLink", json!({ "target_sheet_id": "d-csv", "source_path": csv_path.to_string_lossy(), "delimiter": "," })),
            ("table.pasteLink", json!({ "target_sheet_id": "d-tsv", "source_path": tsv_path.to_string_lossy(), "delimiter": "\t" })),
        ],
    );
    assert_eq!(
        (cell_num(&session, "d-csv", 3, 0, 0), cell_num(&session, "d-csv", 3, 2, 0), cell_num(&session, "d-tsv", 2, 3, 0)),
        (Some(4.0), Some(400.0), Some(9.5))
    );

    fs::write(&csv_path, "1,11,111\n2,22,222\n").unwrap();
    fs::write(&tsv_path, "99\t8.25\n").unwrap();
    ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!(
        (
            cell_num(&session, "d-csv", 0, 1, 0),
            cell_num(&session, "d-csv", 1, 2, 0),
            cell_num(&session, "d-csv", 2, 0, 0),
            cell_num(&session, "d-csv", 3, 2, 0)
        ),
        (Some(11.0), Some(222.0), None, None)
    );
    assert_eq!(
        (
            cell_num(&session, "d-tsv", 0, 0, 0),
            cell_num(&session, "d-tsv", 0, 1, 0),
            cell_num(&session, "d-tsv", 0, 2, 0),
            cell_num(&session, "d-tsv", 0, 3, 0),
            cell_num(&session, "d-tsv", 2, 3, 0)
        ),
        (Some(99.0), Some(8.25), None, None, None)
    );

    fs::write(&csv_path, "").unwrap();
    ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!((cell_num(&session, "d-csv", 0, 0, 0), cell_num(&session, "d-csv", 1, 2, 0)), (None, None));
    fs::write(&csv_path, "5,55,555\n6,66,666\n7,77,777\n").unwrap();
    ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!(cell_num(&session, "d-csv", 2, 2, 0), Some(777.0));

    run_wire_as_typed(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "d-offset", "kind": "column", "cols": 4, "rows": 5 })),
            (
                "table.importCsv",
                json!({ "sheet_id": "d-offset", "path": offset_csv.to_string_lossy(), "delimiter": ",", "replace": false, "link": true, "has_header": false, "start_row": 1, "start_col": 1 }),
            ),
        ],
    );
    assert_eq!((cell_num(&session, "d-offset", 1, 1, 0), cell_num(&session, "d-offset", 2, 2, 0)), (Some(1.25), Some(4.5)));
    fs::write(&offset_csv, "9.5,8.5\n").unwrap();
    ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!((cell_num(&session, "d-offset", 1, 1, 0), cell_num(&session, "d-offset", 2, 2, 0)), (Some(9.5), None));
    assert_eq!(save_and_reopen(&mut session, &save_path).document().data_sheets.len(), 3);
}

#[test]
fn r1_s07_07_linked_region_rejects_edits_exclusions_clears_pastes_and_recodes() {
    let dir = TempDir::new("s4a-eng");
    let csv_path = dir.child("mv.csv");
    fs::write(&csv_path, "A,10\nB,20\n").unwrap();

    let mut session = Session::new();
    run_wire_as_typed(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "src", "kind": "xy", "cols": 1, "rows": 3 })),
            ("table.setXCells", json!({ "sheet_id": "src", "values": [1.0, 2.0, 3.0] })),
            ("table.setCells", json!({ "sheet_id": "src", "rows": [[10.0], [20.0], [30.0]] })),
            ("sheet.createData", json!({ "sheet_id": "dst", "kind": "xy", "cols": 2, "replicates": 2, "rows": 4 })),
            (
                "table.pasteLink",
                json!({ "target_sheet_id": "dst", "source_sheet_id": "src", "source_range": { "start": { "row": 0, "col": 0, "subcol": 0 }, "end": { "row": 2, "col": 0, "subcol": 0 } }, "start_row": 0, "start_col": 0, "start_subcol": 0 }),
            ),
            ("sheet.createData", json!({ "sheet_id": "mv-linked", "kind": "multiple_variables", "cols": 2, "rows": 2 })),
            (
                "table.importCsv",
                json!({ "sheet_id": "mv-linked", "path": csv_path.to_string_lossy(), "delimiter": ",", "replace": false, "has_header": false, "link": true }),
            ),
        ],
    );

    assert_err_cases(
        &mut session,
        &[
            ("table.setCell", json!({ "sheet_id": "dst", "row": 1, "col": 0, "subcol": 0, "value": 999.0 }), ErrorCode::Conflict),
            (
                "table.setCells",
                json!({ "sheet_id": "dst", "edits": [{ "row": 0, "col": 0, "subcol": 1, "value": 77.0 }, { "row": 2, "col": 0, "subcol": 0, "value": 888.0 }] }),
                ErrorCode::Conflict,
            ),
            ("table.excludeCells", json!({ "sheet_id": "dst", "row": 0, "col": 0, "subcol": 0, "excluded": true }), ErrorCode::Conflict),
            (
                "table.excludeCells",
                json!({ "sheet_id": "dst", "cells": [{ "row": 0, "col": 0, "subcol": 1 }, { "row": 1, "col": 0, "subcol": 0 }], "excluded": true }),
                ErrorCode::Conflict,
            ),
            (
                "table.excludeCells",
                json!({ "sheet_id": "dst", "row_start": 0, "row_end": 1, "col_start": 0, "col_end": 0, "subcol_start": 0, "subcol_end": 1, "excluded": true }),
                ErrorCode::Conflict,
            ),
            (
                "table.excludeCellsWithReason",
                json!({ "sheet_id": "dst", "row": 1, "col": 0, "subcol": 0, "reason_tag": "outlier" }),
                ErrorCode::Conflict,
            ),
            ("table.clearCells", json!({ "sheet_id": "dst", "row": 1, "col": 0, "subcol": 0 }), ErrorCode::Conflict),
            ("table.clearCells", json!({ "sheet_id": "dst", "cells": [{ "row": 1, "col": 0, "subcol": 0 }] }), ErrorCode::Conflict),
            (
                "table.clearCells",
                json!({ "sheet_id": "dst", "row_start": 1, "row_end": 2, "col_start": 0, "col_end": 0, "subcol_start": 0, "subcol_end": 0 }),
                ErrorCode::Conflict,
            ),
            ("table.clearCells", json!({ "sheet_id": "dst", "all": true }), ErrorCode::Conflict),
            (
                "table.paste",
                json!({ "sheet_id": "dst", "text": "55\n66\n", "start_row": 1, "start_col": 0, "start_subcol": 0, "mode": "overwrite" }),
                ErrorCode::Conflict,
            ),
            (
                "table.paste",
                json!({ "sheet_id": "dst", "text": "99\n", "start_row": 0, "start_col": 0, "start_subcol": 0, "mode": "insert_rows" }),
                ErrorCode::Conflict,
            ),
            (
                "table.importCsv",
                json!({ "sheet_id": "dst", "csv": "91\n92\n", "has_header": false, "replace": false, "link": false, "start_row": 0, "start_col": 0, "start_subcol": 0 }),
                ErrorCode::Conflict,
            ),
            ("table.recodeLevels", json!({ "sheet_id": "mv-linked", "col": 0, "mappings": { "A": "Alpha" } }), ErrorCode::Conflict),
        ],
    );
    assert_eq!((cell_num(&session, "dst", 0, 0, 1), cell_num(&session, "dst", 2, 0, 0)), (None, Some(30.0)));

    run_wire_as_typed(
        &mut session,
        &[
            ("table.setCell", json!({ "sheet_id": "dst", "row": 0, "col": 0, "subcol": 1, "value": 42.0 })),
            ("table.excludeCells", json!({ "sheet_id": "dst", "row": 0, "col": 0, "subcol": 1, "excluded": true })),
            ("table.setCell", json!({ "sheet_id": "dst", "row": 3, "col": 0, "subcol": 0, "value": 99.0 })),
            ("table.setCell", json!({ "sheet_id": "dst", "row": 0, "col": 1, "subcol": 0, "value": 5.0 })),
            ("table.setXCells", json!({ "sheet_id": "dst", "row": 0, "value": 1.0 })),
            ("table.excludeCells", json!({ "sheet_id": "dst", "target": "x", "row": 0, "excluded": true })),
        ],
    );
    let reloaded = save_and_reopen(&mut session, &dir.child("linked.curvebook"));
    assert_eq!((ds(&reloaded, "dst").linked_regions.len(), cell_num(&reloaded, "dst", 1, 0, 0)), (1, Some(20.0)));

    run_wire_as_typed(
        &mut session,
        &[
            ("table.clearCells", json!({ "sheet_id": "dst", "all": true, "unlink": true })),
            ("table.setCell", json!({ "sheet_id": "dst", "row": 1, "col": 0, "subcol": 0, "value": 123.0 })),
        ],
    );
    assert!(ds(&session, "dst").linked_regions.is_empty() && cell_num(&session, "dst", 1, 0, 0) == Some(123.0));
}

// ---------------------------------------------------------------------------
// Failed recompute, dirty hooks, incremental recalc, and sheet.select
// ---------------------------------------------------------------------------

#[test]
fn r1_x2_01_failed_recompute_clears_stale_outputs_and_consumers_reject_failed() {
    let mut s = session_with("x2-01", vec![xy_sheet("d", "d", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y", &[2.0, 4.1, 5.9, 8.2, 9.9])])]);
    ok_cmd(&mut s, "analysis.add", json!({"source_sheet_id": "d", "sheet_id": "lin", "kind": "linear"}));

    let norm_spec = AnalysisSpec::new(
        "tr",
        "d",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::Hooked(HookSource::ResultScalar {
                result_sheet_id: SheetId::new("lin"),
                parameter_key: "Slope".into(),
                data_set_index: None,
            }),
            output_percent: true,
            per_data_set: true,
        }),
    )
    .unwrap();
    let nl_spec = AnalysisSpec::new("nl", "tr", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line")))).unwrap();

    let mut doc2 = s.document().clone();
    doc2.add_result_sheet(ResultSheet::new(norm_spec).unwrap()).unwrap();
    doc2.add_result_sheet(ResultSheet::new(nl_spec).unwrap()).unwrap();
    assert!(recalculate_project_with_report(&mut doc2).unwrap().failed_result_sheets.is_empty());

    {
        let lin = doc2.result_sheets.iter_mut().find(|r| r.id.as_str() == "lin").unwrap();
        assert!(
            lin.status == ResultStatus::UpToDate
                && lin.lookup_scalar("Slope", None).is_some()
                && !lin.tabs.is_empty()
                && !lin.fitted_curves.is_empty()
        );
        lin.pairwise_comparisons.push(PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: "A".into(),
            label_b: "B".into(),
            estimate_diff: Some(1.0),
            raw_p_or_q: 0.01,
            is_fdr_q: false,
            significant: true,
        });
        lin.checklist.push(ChecklistItem {
            assumption: "Stale item".into(),
            status: ChecklistStatus::Pass,
            diagnostic_metric: None,
            explanation: "Stale detail".into(),
            remediation: None,
        });
        lin.floating_notes.push(FloatingNote::new("n1", RectPt::new(0.0, 0.0, 50.0, 20.0), "stale note"));
    }

    let mut s2 = Session::from_document(doc2);
    for r in 0..3 {
        let _ = s2.execute("table.excludeCells", json!({"sheet_id": "d", "row": r, "col": 0, "subcol": 0}));
    }
    for failed_id in ["lin", "tr", "nl"] {
        let res = rs(&s2, failed_id);
        assert!(matches!(res.status, ResultStatus::Failed { .. }) && res.lookup_scalar("Slope", None).is_none());
        assert!(
            res.scalars.is_empty()
                && res.tabs.is_empty()
                && res.fitted_curves.is_empty()
                && res.pairwise_comparisons.is_empty()
                && res.analyzable_data.is_none()
                && res.checklist.is_empty()
        );
        assert_eq!(res.floating_notes.len(), usize::from(failed_id == "lin"));
    }

    let mut stale_failed = ResultSheet::new(
        AnalysisSpec::new("fake_lin", "d", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line")))).unwrap(),
    )
    .unwrap();
    stale_failed.status = ResultStatus::Failed { code: ErrorCode::SolverFailed, message: "synthetic solver error".into() };
    stale_failed.scalars.push(ResultScalarEntry { key: "Slope".into(), data_set_index: None, value: 42.0, units: None });
    stale_failed.analyzable_data = Some(xy_sheet("fake_analyzable", "fake_analyzable", "X", &[1.0, 2.0, 3.0], &[("Y", &[9.0, 9.0, 9.0])]));
    stale_failed.tabs.push(ResultTab {
        id: "t0".into(),
        title: "Stale Tab".into(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["Col".into()],
        row_labels: vec!["Row".into()],
        rows: vec![vec![ResultCell::Text("STALE_TABLE_TOKEN".into())]],
        footnotes: Vec::new(),
    });
    stale_failed.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: "straight_line".into(),
        converged: true,
        ambiguous: false,
        points: vec![CurveSamplePoint { x: 1.0, y: 2.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }],
    });
    assert!(stale_failed.lookup_scalar("Slope", None).is_none());

    let dummy_ds = s2.document().data_sheets[0].clone();
    let failed_sheets = [stale_failed.clone()];
    let hook = HookSource::ResultScalar { result_sheet_id: SheetId::new("fake_lin"), parameter_key: "Slope".into(), data_set_index: None };
    let tr_ctx = TransformContext {
        info_sheet: None,
        info_sheets: &[],
        result_sheets: &failed_sheets,
        data_sheets: std::slice::from_ref(&dummy_ds),
        selected_data_sets: Vec::new(),
        output_id: None,
        output_title: None,
    };
    assert!(tr_ctx.resolve_hook(&hook, &dummy_ds).unwrap_err().to_string().contains("failed"));
    let fit_hooks = HookContext {
        info_sheets: &[],
        result_sheets: &failed_sheets,
        data_sheets: std::slice::from_ref(&dummy_ds),
        primary_info_sheet_id: None,
        visited_sheets: HashSet::new(),
    };
    assert!(fit_hooks.resolve(&hook).unwrap_err().to_string().contains("failed"));

    let mut check_doc = ProjectDocument::new("chart-check").unwrap();
    check_doc.add_data_sheet(dummy_ds.clone()).unwrap();
    check_doc.add_result_sheet(stale_failed).unwrap();

    let mut gsheet = GraphSheet::new_uninitialized_for_data("g-fail", &dummy_ds).unwrap();
    gsheet.initialized = true;
    gsheet.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fake_lin"),
        sample_segments: 32,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    gsheet.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("fake_lin"),
        tab_id: None,
        bounds_pt: RectPt::new(10.0, 10.0, 140.0, 80.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });
    let scene = compile_graph(&gsheet, &check_doc).unwrap();
    assert!(scene.warnings.iter().any(|w| w.code == "failed_regression_result") && !format!("{:?}", scene.primitives).contains("STALE_TABLE_TOKEN"));

    let mut g_src = GraphSheet::new_uninitialized_for_data("g-fail-src", &dummy_ds).unwrap();
    g_src.initialized = true;
    g_src.spec.series[0].source_sheet_id = SheetId::new("fake_lin");
    assert!(compile_graph(&g_src, &check_doc).unwrap().plotted_points.is_empty());

    let mut linked_ds = xy_sheet("d-linked", "d-linked", "X", &[1.0, 2.0], &[("Y", &[0.0, 0.0])]);
    linked_ds.linked_regions.push(LinkedDataRegion {
        id: "link-1".into(),
        spec: ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: SheetId::new("tr"),
                kind: InternalLinkKind::AnalyzableResultSheet,
                tab_id: None,
                range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 1, 0)),
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 1, 0)),
        provenance_summary: "from tr".into(),
        owned_cells: None,
    });
    let mut dag_doc = s2.document().clone();
    dag_doc.add_data_sheet(linked_ds).unwrap();
    let linked_rep = recalculate_project_with_report(&mut dag_doc).unwrap();
    assert!(
        linked_rep.link_warnings.iter().any(|w| w.target_sheet_id == SheetId::new("d-linked") && w.message.contains("failed")),
        "expected unavailable upstream link warning in {linked_rep:?}"
    );
    let refreshed_linked = dag_doc.data_sheet(&SheetId::new("d-linked")).unwrap();
    assert!(refreshed_linked.linked_regions[0].provenance_summary.starts_with("[Unavailable]"));
    assert_eq!(refreshed_linked.cell(CellCoord::new(0, 0, 0)).unwrap().value, CellValue::Empty);
    assert_eq!(refreshed_linked.cell(CellCoord::new(1, 0, 0)).unwrap().value, CellValue::Empty);
}

#[test]
fn sec03_03_dag_transform_multi_info_sheet_and_rejects_dirty_result_scalar() {
    let mut d = xy_sheet("d", "d", "X", &[1.0, 2.0], &[("Y", &[10.0, 20.0])]);
    d.info_sheet_id = Some(SheetId::new("info-a"));
    let mut doc = ProjectDocument::new("sec03-03").unwrap();
    for (id, title, val) in [("info-a", "Info A", 10.0), ("info-b", "Info B", 100.0)] {
        let mut inf = InfoSheet::new_preseeded(id, title).unwrap();
        inf.set_constant("Scale", ConstantValue::Number(val), None).unwrap();
        doc.add_info_sheet(inf).unwrap();
    }
    doc.add_data_sheet(d.clone()).unwrap();
    for (rid, info_id) in [("tr-b", Some(SheetId::new("info-b"))), ("tr-a", None)] {
        let spec = AnalysisSpec::new(
            rid,
            "d",
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::FixedValue(0.0),
                hundred_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant { info_sheet_id: info_id, constant_name: "Scale".into() }),
                output_percent: true,
                per_data_set: true,
            }),
        )
        .unwrap();
        doc.add_result_sheet(ResultSheet::new(spec).unwrap()).unwrap();
    }
    let report = recalculate_project_with_report(&mut doc).unwrap();
    assert!(report.failed_result_sheets.is_empty());
    for (rid, expected) in [("tr-b", 10.0), ("tr-a", 100.0)] {
        let TableArchetype::Xy(xy) = &doc.result_sheet(&SheetId::new(rid)).unwrap().analyzable_data.as_ref().unwrap().archetype else {
            panic!("expected XY")
        };
        assert_approx_eq(xy.data_sets[0].cells[0][0].active_number().unwrap(), expected, 1e-12, 0.0, rid);
    }

    let mut dirty_res = ResultSheet::new(
        AnalysisSpec::new("up", "d", AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false })).unwrap(),
    )
    .unwrap();
    dirty_res.status = ResultStatus::Dirty;
    dirty_res.scalars.push(ResultScalarEntry { key: "Peak".into(), value: 42.0, units: None, data_set_index: None });
    let ctx = TransformContext { result_sheets: std::slice::from_ref(&dirty_res), ..TransformContext::default() };
    let dirty_spec = TransformAnalysisSpec::Normalize {
        zero_anchor: NormalizeAnchor::FixedValue(0.0),
        hundred_anchor: NormalizeAnchor::Hooked(HookSource::ResultScalar {
            result_sheet_id: SheetId::new("up"),
            parameter_key: "Peak".into(),
            data_set_index: None,
        }),
        output_percent: true,
        per_data_set: true,
    };
    let err = curvebook_transform::execute_transform(&d, &dirty_spec, &ctx).unwrap_err();
    assert!(matches!(err, curvebook_transform::TransformError::MissingHook { .. }) && err.to_string().contains("dirty"));
}

#[test]
fn r1_s07_12_dirty_incremental_recalc_closure_and_isolation() {
    let all = ["res-a", "res-c", "res-c2", "res-title", "res-d"];
    let mut session = plant_sentinels(&setup_s07_12_session(), &all);

    let edit_b = ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "data-b", "row": 0, "col": 0, "value": 99.0 }));
    assert_eq!((edit_b.payload["recalculated_sheets"].as_u64(), edit_b.payload["refreshed_links"].as_u64()), (Some(0), Some(0)));
    assert!(all.iter().all(|r| has_sentinel(&session, r)));

    let edit_a = ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "data-a", "row": 4, "col": 0, "value": 20.0 }));
    assert_eq!(edit_a.payload["recalculated_sheets"], json!(1));
    assert!(!has_sentinel(&session, "res-a") && all[1..].iter().all(|r| has_sentinel(&session, r)));

    let mut session = plant_sentinels(&session, &["res-a"]);
    let edit_c = ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "data-c", "row": 4, "col": 0, "value": 18.0 }));
    assert_eq!((edit_c.payload["recalculated_sheets"].as_u64(), edit_c.payload["refreshed_links"].as_u64()), (Some(5), Some(1)));
    assert!(has_sentinel(&session, "res-a") && all[1..].iter().all(|r| !has_sentinel(&session, r)));
}

#[test]
fn r1_s07_12_info_title_freeze_and_explicit_force_recalc() {
    let mut doc = setup_s07_12_session().document().clone();
    let mut info_extra = InfoSheet::new_preseeded("info-standalone", "Standalone Info").unwrap();
    info_extra.set_constant("SlopeOverride", ConstantValue::Number(4.0), None).unwrap();
    let mut nl_extra = NonlinearFitSpec::new("straight_line");
    nl_extra.parameter_rules.push(hook_rule(
        "Slope",
        HookSource::InfoConstant { info_sheet_id: Some(SheetId::new("info-standalone")), constant_name: "SlopeOverride".into() },
    ));
    doc.add_info_sheet(info_extra).unwrap();
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec::new("res-standalone", "data-b", AnalysisKind::NonlinearRegression(Box::new(nl_extra))).unwrap()).unwrap(),
    )
    .unwrap();
    dag::recalculate_project(&mut doc).unwrap();

    let base_ids = ["res-a", "res-c", "res-c2", "res-title", "res-d"];
    let mut session = plant_sentinels(&Session::from_document(doc), &base_ids);
    assert_eq!(
        ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-standalone", "name": "SlopeOverride", "value": 7.0 })).payload["recalculated_sheets"],
        json!(1)
    );
    assert!(base_ids.iter().all(|r| has_sentinel(&session, r)));

    let mut session = plant_sentinels(&session, &["res-a", "res-standalone"]);
    assert_eq!(
        ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-c", "name": "Scale", "value": 50.0 })).payload["recalculated_sheets"],
        json!(5)
    );
    assert!(has_sentinel(&session, "res-a") && has_sentinel(&session, "res-standalone"));

    assert!(
        ok_cmd(&mut session, "table.setTitles", json!({ "sheet_id": "data-c", "titles": ["25.0"] })).payload["recalculated_sheets"].as_u64().unwrap()
            >= 1
    );
    assert!(has_sentinel(&session, "res-a") && (scalar(&session, "res-title", "Slope") - 25.0).abs() < 1e-6);

    ok_cmd(&mut session, "sheet.freeze", json!({ "sheet_id": "data-d" }));
    let slope_frozen = scalar(&session, "res-d", "Slope");
    assert_eq!(
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "data-c", "row": 4, "col": 0, "value": 42.0 })).payload["refreshed_links"],
        json!(0)
    );
    assert!((scalar(&session, "res-d", "Slope") - slope_frozen).abs() < 1e-12);
    assert!(ok_cmd(&mut session, "sheet.unfreeze", json!({ "sheet_id": "data-d" })).payload["recalculated_sheets"].as_u64().unwrap() >= 1);
    assert!((scalar(&session, "res-d", "Slope") - slope_frozen).abs() > 1.0);

    let all_six = ["res-a", "res-c", "res-c2", "res-title", "res-d", "res-standalone"];
    let mut session = plant_sentinels(&session, &all_six);
    assert!(ok_cmd(&mut session, "project.recalculate", json!({})).payload["recalculated_sheets"].as_u64().unwrap() >= 6);
    assert!(all_six.iter().all(|r| !has_sentinel(&session, r)));
}

#[test]
fn r1_s07_13_sheet_select_non_mutating_preserves_dirty_undo_and_redo() {
    let spec = cmd::registry().get("sheet.select").unwrap();
    assert!(!spec.effects.contains(Effects::MUTATES_DOCUMENT) && spec.effects.contains(Effects::CHANGES_UI_STATE | Effects::IDEMPOTENT));

    let mut doc = ProjectDocument::new("Select Test").unwrap();
    doc.add_data_sheet(make_linear_xy("data-1", "D1", 1.0, 0.0)).unwrap();
    doc.add_data_sheet(make_linear_xy("data-2", "D2", 2.0, 0.0)).unwrap();
    doc.add_graph_sheet(GraphSheet::new_uninitialized_for_data("graph-1", &doc.data_sheets[0]).unwrap()).unwrap();
    doc.active_sheet_id = Some(SheetId::new("data-1"));
    doc.family_anchor_sheet_id = Some(SheetId::new("data-1"));

    let mut session = Session::from_document(doc);
    let sel_nav = ok_cmd(&mut session, "sheet.select", json!({ "sheet_id": "data-2", "mode": "navigator" }));
    assert!(!sel_nav.mutated && !session.is_dirty() && session.undo_depth() == 0);
    assert_eq!(
        (&session.document().active_sheet_id, &session.document().family_anchor_sheet_id),
        (&Some(SheetId::new("data-2")), &Some(SheetId::new("data-2")))
    );

    let sel_fam = ok_cmd(&mut session, "sheet.select", json!({ "sheet_id": "graph-1", "mode": "family" }));
    assert!(!sel_fam.mutated && !session.is_dirty() && session.undo_depth() == 0);
    assert_eq!(
        (&session.document().active_sheet_id, &session.document().family_anchor_sheet_id),
        (&Some(SheetId::new("graph-1")), &Some(SheetId::new("data-2")))
    );

    run_wire_as_typed(
        &mut session,
        &[("table.setCell", json!({ "sheet_id": "data-1", "row": 0, "col": 0, "value": 77.5 })), ("sheet.select", json!({ "sheet_id": "data-2" }))],
    );
    assert!(session.is_dirty() && session.undo_depth() == 1);
    ok_typed(&mut session, undo_cmd());
    assert!(session.undo_depth() == 0 && session.redo_depth() == 1 && cell_num(&session, "data-1", 0, 0, 0) == Some(1.0));
    assert!(!ok_cmd(&mut session, "sheet.select", json!({ "sheet_id": "data-1", "mode": "navigator" })).mutated && session.redo_depth() == 1);
    ok_typed(&mut session, redo_cmd());
    assert_eq!(cell_num(&session, "data-1", 0, 0, 0), Some(77.5));
}

// ---------------------------------------------------------------------------
// Extract result tab, paste-link guards, & info constants/hooks/cascade
// ---------------------------------------------------------------------------

#[test]
fn audit_97_extract_result_tab_refreshes_labels_and_grows_columns() {
    let mut session = session_with(
        "Audit 97",
        vec![col_sheet("src", "Source", &[("A", &[10.0, 11.0, 12.0, 13.0]), ("B", &[20.0, 21.0, 22.0, 23.0]), ("C", &[40.0, 41.0, 42.0, 43.0])])],
    );
    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "anova", "source_sheet_id": "src", "kind": "one_way_anova", "multiplicity": "tukey" })),
            ("sheet.extractResultTab", json!({ "result_sheet_id": "anova", "tab_id": "multiple-comparisons", "sheet_id": "mc-ext" })),
        ],
    );
    assert!(matches!(ds(&session, "mc-ext").linked_regions[0].spec.source, LinkSource::InternalSheet { range, .. } if range.end.col == 1_000_000));

    ok_cmd(&mut session, "table.setTitles", json!({ "sheet_id": "src", "titles": ["Vehicle", "Low", "High"] }));
    let TableArchetype::MultipleVariables(ext_mv) = &ds(&session, "mc-ext").archetype else { panic!("expected MV") };
    assert!(ext_mv.row_titles.iter().any(|l| l.contains("Vehicle") && l.contains("Low")) && !ext_mv.row_titles.iter().any(|l| l == "A vs. B"));

    ok_cmd(
        &mut session,
        "table.importCsv",
        json!({ "sheet_id": "src", "archetype": "column", "replace": true, "csv": "Vehicle,Low\n10,20\n11,21\n12,22\n" }),
    );
    let TableArchetype::MultipleVariables(shrunk_mv) = &ds(&session, "mc-ext").archetype else { panic!("expected MV") };
    assert_eq!((shrunk_mv.row_titles[0].as_str(), shrunk_mv.row_titles[1].as_str()), ("Vehicle vs. Low", ""));

    let mut s2 = session_with("Tab Width", vec![col_sheet("d2", "Data2", &[("G1", &[1.0, 2.0, 3.0]), ("G2", &[10.0, 11.0, 12.0])])]);
    run_wire_as_typed(
        &mut s2,
        &[
            ("stats.run", json!({ "sheet_id": "desc-dyn", "source_sheet_id": "d2", "kind": "descriptive_stats" })),
            ("sheet.extractResultTab", json!({ "result_sheet_id": "desc-dyn", "sheet_id": "ext-dyn", "archetype": "column" })),
            (
                "table.importCsv",
                json!({ "sheet_id": "d2", "archetype": "column", "replace": true, "csv": "New1,New2,New3\n10,20,30\n11,21,31\n12,22,32\n" }),
            ),
        ],
    );
    let TableArchetype::Column(ext2_col) = &ds(&s2, "ext-dyn").archetype else { panic!("expected Column") };
    assert_eq!((ext2_col.data_sets.len(), ext2_col.data_sets[0].title.as_str(), ext2_col.data_sets[2].title.as_str()), (3, "New1", "New3"));
    assert!(find_tab_metric(&s2, "desc-dyn", "Mean") == Some(11.0) && ext2_col.data_sets[2].cells.iter().any(|r| r[0].active_number() == Some(31.0)));
}

#[test]
fn audit_98_paste_link_rejects_overlap_and_duplicate_link_ids() {
    let mut session = session_with(
        "Audit 98",
        vec![
            col_sheet("src1", "src1", &[("A", &[10.0, 11.0])]),
            col_sheet("src2", "src2", &[("A", &[20.0, 21.0])]),
            col_sheet("dst", "Dest", &[("A", &[]), ("B", &[])]),
        ],
    );
    ok_cmd(
        &mut session,
        "table.pasteLink",
        json!({ "source_sheet_id": "src1", "target_sheet_id": "dst", "start_row": 0, "start_col": 0, "link_id": "link-1" }),
    );
    assert_err_cases(
        &mut session,
        &[
            (
                "table.pasteLink",
                json!({ "source_sheet_id": "src2", "target_sheet_id": "dst", "start_row": 0, "start_col": 0, "link_id": "link-2" }),
                ErrorCode::Conflict,
            ),
            (
                "table.pasteLink",
                json!({ "source_sheet_id": "src2", "target_sheet_id": "dst", "start_row": 0, "start_col": 1, "link_id": "link-1" }),
                ErrorCode::Conflict,
            ),
        ],
    );
    ok_cmd(&mut session, "table.pasteLink", json!({ "source_sheet_id": "src2", "target_sheet_id": "dst", "start_row": 0, "start_col": 1 }));
    assert_eq!(ds(&session, "dst").linked_regions.len(), 2);

    let mut s3 = session_with(
        "InsertShift",
        vec![
            col_sheet("s1", "S1", &[("A", &[1.0, 2.0])]),
            col_sheet("s2", "S2", &[("A", &[1.0, 2.0])]),
            col_sheet("dl", "DestLow", &[("A", &[0.0, 0.0, 0.0, 99.0, 0.0])]),
        ],
    );
    ok_cmd(&mut s3, "table.pasteLink", json!({ "source_sheet_id": "s1", "target_sheet_id": "dl", "start_row": 3, "start_col": 0 }));
    assert_err_code(
        &mut s3,
        "table.pasteLink",
        json!({ "source_sheet_id": "s2", "target_sheet_id": "dl", "start_row": 0, "start_col": 0, "mode": "insert_rows" }),
        ErrorCode::Conflict,
    );
}

#[test]
fn fa_sec12_04_set_calculated_variable_rejects_linked_region_overlap() {
    let src = mv_sheet(
        "src",
        "Source",
        &[],
        &[("X", None, &vec![Cell::empty(); 3]), ("LinkedSrc", None, &[Cell::number(10.0), Cell::number(20.0), Cell::number(30.0)])],
    );
    let dst = mv_sheet(
        "dst",
        "Dest",
        &[],
        &[("VarA", None, &[Cell::number(1.0), Cell::number(2.0), Cell::number(3.0)]), ("LinkedCol", None, &vec![Cell::empty(); 3])],
    );
    let mut session = session_with("SEC12-04", vec![src, dst]);
    ok_cmd(
        &mut session,
        "table.pasteLink",
        json!({ "source_sheet_id": "src", "target_sheet_id": "dst", "source_range": { "start": { "row": 0, "col": 1 }, "end": { "row": 2, "col": 1 } }, "start_row": 0, "start_col": 1 }),
    );
    assert_err_cases(
        &mut session,
        &[
            ("table.setCalculatedVariable", json!({ "sheet_id": "dst", "col": 1, "formula": "[VarA] * 3" }), ErrorCode::Conflict),
            ("table.setCalculatedVariable", json!({ "sheet_id": "dst", "title": "LinkedCol", "formula": "[VarA] * 3" }), ErrorCode::Conflict),
        ],
    );
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "dst", "title": "UnlinkedCalc", "formula": "[VarA] * 2" }));
    assert_eq!(ds(&session, "dst").archetype.data_cell(CellCoord::new(0, 1, 0)).map(|c| &c.value), Some(&CellValue::Number(10.0)));
}

#[test]
fn fa_sec12_08_paste_link_rejects_malformed_link_spec_instead_of_fallback() {
    let xy = DataSheet::new(
        "src",
        "Source",
        TableArchetype::Xy(
            XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::Single, 1, 3).unwrap(),
        ),
    )
    .unwrap();
    let mut session = session_with("SEC12-08", vec![xy, col_sheet("dst", "Dest", &[("A", &[])])]);
    assert_bad_input(&mut session, "table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": "src", "link_spec": { "bogus": 1 } }));
    assert!(ds(&session, "dst").linked_regions.is_empty());
}

#[test]
fn fa_x2_02_analyzable_result_sheet_initial_paste_link_matches_dag_refresh() {
    let mut doc = ProjectDocument::new("FA-X2-02 Analyzable Link Parity").unwrap();
    doc.add_data_sheet(col_sheet("src", "Source Col", &[("Ctrl", &[10.0, 20.0, 30.0]), ("Drug", &[100.0, 200.0, 300.0])])).unwrap();
    doc.add_data_sheet(
        DataSheet::new("dst", "Linked Target", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2).unwrap()))
            .unwrap(),
    )
    .unwrap();
    doc.add_result_sheet(
        ResultSheet::new(
            AnalysisSpec::new("res-tr", "src", AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false }))
                .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();

    let mut session = Session::from_document(doc);
    ok_cmd(&mut session, "project.recalculate", json!({}));
    let res_tr = rs(&session, "res-tr");
    let analyzable_snapshot = res_tr.analyzable_data.as_ref().unwrap().clone();
    let (expected_tab_id, tab_cols, tab_rows) =
        (res_tr.tabs[0].id.clone(), res_tr.tabs[0].column_headers.len().max(1), res_tr.tabs[0].rows.len().max(1));

    ok_cmd(&mut session, "table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": "res-tr", "source_kind": "AnalyzableResultSheet" }));
    let dst_initial = ds(&session, "dst");
    assert_eq!(dst_initial.linked_regions.len(), 1);
    assert!(
        matches!(&dst_initial.linked_regions[0].spec.source, LinkSource::InternalSheet { kind: InternalLinkKind::AnalyzableResultSheet, tab_id: None, range, .. } if *range == SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 2, 0)))
    );
    let (TableArchetype::Column(init_tbl), TableArchetype::Column(ana_tbl)) = (&dst_initial.archetype, &analyzable_snapshot.archetype) else {
        panic!("expected Column")
    };
    assert_eq!(init_tbl.data_sets.iter().map(|d| &d.cells).collect::<Vec<_>>(), ana_tbl.data_sets.iter().map(|d| &d.cells).collect::<Vec<_>>());
    approx_eq(init_tbl.data_sets[1].cells[0][0].active_number().unwrap(), 20.0, 1e-12, "r0c1");
    approx_eq(init_tbl.data_sets[2].cells[1][0].active_number().unwrap(), 300.0, 1e-12, "r1c2");

    let initial_source = dst_initial.linked_regions[0].spec.source.clone();
    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "src", "row": 2, "col": 1, "value": 999.0 }));
    let dst_after = ds(&session, "dst");
    assert_eq!(dst_after.linked_regions[0].spec.source, initial_source);
    let TableArchetype::Column(refreshed_tbl) = &dst_after.archetype else { panic!("expected Column") };
    approx_eq(refreshed_tbl.data_sets[2].cells[1][0].active_number().unwrap(), 999.0, 1e-12, "refreshed r1c2");

    let mut doc2 = session.document().clone();
    doc2.add_data_sheet(
        DataSheet::new("dst-tab", "Tab Target", TableArchetype::MultipleVariables(MultipleVariablesTable::new(tab_cols, tab_rows).unwrap())).unwrap(),
    )
    .unwrap();
    let mut s2 = Session::from_document(doc2);
    ok_cmd(
        &mut s2,
        "table.pasteLink",
        json!({ "target_sheet_id": "dst-tab", "source_sheet_id": "res-tr", "source_kind": "AnalyzableResultSheet", "tab_id": expected_tab_id }),
    );
    assert!(matches!(
        ds(&s2, "dst-tab").linked_regions[0].spec.source,
        LinkSource::InternalSheet { tab_id: Some(_), kind: InternalLinkKind::AnalyzableResultSheet, .. }
    ));
}

#[test]
fn r2_s07_11_extract_result_tab_control_sanitization_ci_cells_and_locked_label() {
    let mut session = session_with("ExtractTab", vec![seed_two_group_col("col-t")]);
    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "source_sheet_id": "col-t", "sheet_id": "res-t", "kind": "unpaired_t" })),
            (
                "sheet.extractResultTab",
                json!({ "result_sheet_id": "res-t", "sheet_id": "mv-ext", "title": "Clean\x07 Title", "archetype": "multiple_variables" }),
            ),
        ],
    );
    assert!(!ds(&session, "mv-ext").title.contains('\x07'));
    let check_mv = |s: &Session| {
        let TableArchetype::MultipleVariables(mv) = &ds(s, "mv-ext").archetype else { panic!("expected MV") };
        assert_eq!((mv.variables[0].role, mv.variables[0].role_inferred), (VariableRole::Label, false));
        assert!(mv.variables[0].cells.iter().any(|c| matches!(&c.value, CellValue::Text(st) if st.contains('[') && st.contains(','))));
    };
    check_mv(&session);
    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "col-t", "row": 0, "col": 0, "value": 9.5 }));
    check_mv(&session);

    let mut san_doc = session.document().clone();
    san_doc.result_sheet_mut(&SheetId::new("res-t")).unwrap().tabs.push(ResultTab {
        id: "ctrl-tab".into(),
        title: "Ctrl Tab".into(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["Val".into()],
        row_labels: vec!["Row\x07\nOne".into()],
        rows: vec![vec![ResultCell::Number { value: 4.2, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    let mut san_sess = Session::from_document(san_doc);
    ok_cmd(
        &mut san_sess,
        "sheet.extractResultTab",
        json!({ "result_sheet_id": "res-t", "tab_id": "ctrl-tab", "sheet_id": "col-san", "archetype": "column" }),
    );
    let TableArchetype::Column(col_san) = &ds(&san_sess, "col-san").archetype else { panic!("expected Column") };
    assert_eq!(col_san.row_titles[0], "Row One");
}

#[test]
fn r2_s07_14_info_remove_constant_if_exists_noop() {
    let mut doc = ProjectDocument::new("InfoNoop").unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Study Info").unwrap()).unwrap();
    let mut session = Session::from_document(doc);
    let out = ok_cmd(&mut session, "info.removeConstant", json!({ "sheet_id": "info-1", "name": "Missing", "if_exists": true }));
    assert!(!out.mutated && out.payload["recalculated_sheets"] == 0 && !session.is_dirty() && session.undo_depth() == 0);
}

#[test]
fn rv83_info_set_constant_preserves_units_when_omitted_and_clears_explicitly() {
    let mut doc = ProjectDocument::new("RV83").unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Assay Info").unwrap()).unwrap();
    let mut session = Session::from_document(doc);
    let kd = |s: &Session| s.document().info_sheet(&SheetId::new("info-1")).unwrap().get_constant("Kd").unwrap().clone();

    ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Kd", "value": 12.5, "units": "nM" }));
    assert_eq!(kd(&session).units.as_deref(), Some("nM"));
    ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Kd", "value": 13.0 }));
    assert_eq!((kd(&session).value, kd(&session).units.as_deref()), (ConstantValue::Number(13.0), Some("nM")));
    ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Kd", "value": 14.0, "units": null }));
    assert_eq!(kd(&session).units.as_deref(), None);
    run_wire_as_typed(
        &mut session,
        &[
            ("info.setConstant", json!({ "sheet_id": "info-1", "name": "Kd", "value": 15.0, "units": "uM" })),
            ("info.setConstant", json!({ "sheet_id": "info-1", "name": "Kd", "value": 16.0, "units": "  " })),
        ],
    );
    assert_eq!(kd(&session).units.as_deref(), None);
}

#[test]
fn rv86_cascade_delete_preserves_info_used_by_surviving_power_graph_or_layout() {
    let mut sess_graph = Session::new();
    run_wire_as_typed(
        &mut sess_graph,
        &[
            ("sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "auto_info": true })),
            ("sheet.createData", json!({ "sheet_id": "d2", "kind": "column" })),
            ("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d2", "kind": "column" })),
        ],
    );
    let info1_id = ds(&sess_graph, "d1").info_sheet_id.as_ref().unwrap().as_str().to_owned();
    run_wire_as_typed(
        &mut sess_graph,
        &[
            (
                "graph.addAnnotation",
                json!({ "sheet_id": "g2", "kind": "text", "text": format!("Exp {{{{info:{info1_id}:Experiment ID}}}}"), "x_pt": 20.0, "y_pt": 20.0 }),
            ),
            ("sheet.delete", json!({ "sheet_id": "d1", "cascade": true })),
        ],
    );
    assert!(sess_graph.document().data_sheet(&SheetId::new("d1")).is_none() && sess_graph.document().info_sheet(&SheetId::new(&info1_id)).is_some());

    let mut sess_layout = Session::new();
    ok_cmd(&mut sess_layout, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "auto_info": true }));
    let info_l_id = ds(&sess_layout, "d1").info_sheet_id.as_ref().unwrap().as_str().to_owned();
    run_wire_as_typed(
        &mut sess_layout,
        &[
            ("layout.create", json!({ "sheet_id": "lay-keep" })),
            ("layout.addPanel", json!({ "sheet_id": "lay-keep", "kind": "text", "markdown": format!("Proto={{{{info:{info_l_id}:Protocol}}}}") })),
            ("sheet.delete", json!({ "sheet_id": "d1", "cascade": true })),
        ],
    );
    assert!(sess_layout.document().info_sheet(&SheetId::new(&info_l_id)).is_some());

    let mut sess_power = Session::new();
    run_wire_as_typed(
        &mut sess_power,
        &[
            ("sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "auto_info": true })),
            ("sheet.createData", json!({ "sheet_id": "d2", "kind": "column" })),
        ],
    );
    let info_p_id = ds(&sess_power, "d1").info_sheet_id.as_ref().unwrap().as_str().to_owned();
    run_wire_as_typed(
        &mut sess_power,
        &[
            (
                "stats.run",
                json!({ "sheet_id": "pwr-1", "source_sheet_id": "d2", "kind": "power", "alpha": 0.05, "target_power": 0.8, "effect_size": 0.5, "info_sheet_id": info_p_id }),
            ),
            ("sheet.delete", json!({ "sheet_id": "d1", "cascade": true })),
        ],
    );
    assert!(sess_power.document().info_sheet(&SheetId::new(&info_p_id)).is_some());
}

#[test]
fn rv87_bare_info_hook_tracking_and_rendering_paired_first() {
    let mut doc = ProjectDocument::new("RV87").unwrap();
    for (id, title, tag) in [("info-1", "First Info", "FIRST"), ("info-2", "Paired Info", "SECOND")] {
        let mut inf = InfoSheet::new_preseeded(id, title).unwrap();
        inf.set_constant("Tag", ConstantValue::Text(tag.into()), None).unwrap();
        doc.add_info_sheet(inf).unwrap();
    }
    let mut d1 = col_sheet("d1", "Table 1", &[("A", &[])]);
    d1.info_sheet_id = Some(SheetId::new("info-1"));
    doc.add_data_sheet(d1).unwrap();

    let mut surv = SurvivalTable::new(1, 2).unwrap();
    surv.times[0] = Cell::number(5.0);
    surv.times[1] = Cell::number(10.0);
    surv.cohorts[0].cells[0][0] = Cell::number(1.0);
    surv.cohorts[0].cells[1][0] = Cell::number(1.0);
    let mut d2 = DataSheet::new("d2", "Survival Paired", TableArchetype::Survival(surv)).unwrap();
    d2.info_sheet_id = Some(SheetId::new("info-2"));
    doc.add_data_sheet(d2.clone()).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data("g-surv", &d2).unwrap();
    gs.initialized = true;
    gs.spec.title = "Cohort {{info:Tag}}".into();
    gs.spec.x_axis = AxisSpec::linear("Time ({{info:Tag}})");
    gs.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: RectPt::new(10.0, 10.0, 100.0, 24.0),
        markdown: "Note={{info:Tag}}".into(),
        bordered: false,
    });
    doc.add_graph_sheet(gs).unwrap();

    let deps = doc.upstream_dependencies(&SheetId::new("g-surv"));
    assert!(deps.contains(&SheetId::new("info-2")) && !deps.contains(&SheetId::new("info-1")));

    let scene = Session::from_document(doc).render_sheet_scene(&SheetId::new("g-surv")).unwrap();
    let rendered_texts: Vec<String> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    for expected in ["Cohort SECOND", "Time (SECOND)", "Note=SECOND"] {
        assert!(rendered_texts.iter().any(|t| t == expected), "missing `{expected}` in {rendered_texts:?}");
    }
}

#[test]
fn rv90_info_linked_data_sheets_maintained_across_create_duplicate_and_delete() {
    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "auto_info": true }));
    let info_id = ds(&session, "d1").info_sheet_id.clone().unwrap();
    assert_eq!(session.document().info_sheet(&info_id).map(|i| i.linked_data_sheets.as_slice()), Some([SheetId::new("d1")].as_slice()));

    run_wire_as_typed(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "d2", "kind": "column", "info_sheet_id": info_id.as_str() })),
            ("sheet.duplicate", json!({ "sheet_id": "d1", "new_sheet_id": "d1-copy" })),
            ("sheet.duplicate", json!({ "sheet_id": info_id.as_str(), "new_sheet_id": "info-standalone" })),
        ],
    );
    assert_eq!(
        session.document().info_sheet(&info_id).unwrap().linked_data_sheets,
        vec![SheetId::new("d1"), SheetId::new("d2"), SheetId::new("d1-copy")]
    );
    assert!(session.document().info_sheet(&SheetId::new("info-standalone")).unwrap().linked_data_sheets.is_empty());

    let fam_out = ok_cmd(&mut session, "sheet.duplicateFamily", json!({ "sheet_id": "d1", "prefix": "fam2" })).payload;
    let (fam_data, fam_info) = (fam_out["sheet_id"].as_str().unwrap(), fam_out["info_sheet_id"].as_str().unwrap());
    assert_eq!(
        session.document().info_sheet(&SheetId::new(fam_info)).map(|i| i.linked_data_sheets.as_slice()),
        Some([SheetId::new(fam_data)].as_slice())
    );

    ok_cmd(&mut session, "sheet.delete", json!({ "sheet_id": "d1-copy" }));
    assert_eq!(session.document().info_sheet(&info_id).unwrap().linked_data_sheets, vec![SheetId::new("d1"), SheetId::new("d2")]);
}

#[test]
fn link_expansion_blocks_overwrite_of_manual_cells_and_neighboring_links() {
    let make_col_cells = |id: &str, title: &str, vals: &[Option<f64>]| {
        let mut tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, vals.len()).unwrap();
        tbl.data_sets[0].title = String::from("A");
        tbl.data_sets[0].cells = vals.iter().map(|v| vec![v.map_or_else(Cell::empty, Cell::number)]).collect();
        DataSheet::new(id, title, TableArchetype::Column(tbl)).unwrap()
    };

    // Probe (a): growing CSV link from 2 rows to 4 rows into manual 999 cell at row 2 (1-based row 3).
    let dir = TempDir::new("cb028-expansion");
    let csv_a = dir.child("grow_a.csv");
    fs::write(&csv_a, "10\n20\n").unwrap();

    let mut s_a = session_with("CB-028 Probe A", vec![make_col_cells("dst", "Target", &[None, None, Some(999.0), None])]);
    run_wire_as_typed(
        &mut s_a,
        &[
            ("table.pasteLink", json!({ "target_sheet_id": "dst", "source_path": csv_a.to_string_lossy(), "delimiter": "," })),
            ("stats.run", json!({ "sheet_id": "desc-a", "source_sheet_id": "dst", "kind": "descriptive_stats" })),
        ],
    );
    let expected_mean_a = (10.0 + 20.0 + 999.0) / 3.0;
    approx_eq(rs(&s_a, "desc-a").lookup_scalar("Mean", Some(0)).unwrap(), expected_mean_a, 1e-10, "initial mean a");
    assert_eq!(ds(&s_a, "dst").linked_regions[0].target_range, SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)));

    fs::write(&csv_a, "100\n200\n300\n400\n").unwrap();
    let recalc_a = ok_cmd(&mut s_a, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!(recalc_a.payload["refreshed_links"], json!(0));
    assert!(recalc_a.warnings.iter().any(|w| w.contains("populated")), "expected conflict warning in {:?}", recalc_a.warnings);
    assert_eq!(col_opt_nums(&s_a, "dst", 0), vec![Some(10.0), Some(20.0), Some(999.0), None]);
    assert_eq!(ds(&s_a, "dst").linked_regions[0].target_range, SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)));
    assert!(ds(&s_a, "dst").linked_regions[0].provenance_summary.starts_with("[Conflict]"));
    assert_eq!(rs(&s_a, "desc-a").status, ResultStatus::Dirty);
    let cached_mean_a = rs(&s_a, "desc-a").scalars.iter().find(|e| e.key == "Mean" && e.data_set_index == Some(0)).unwrap().value;
    approx_eq(cached_mean_a, expected_mean_a, 1e-10, "preserved mean a");

    // Probe (b): growing link 1 (rows 0..=1) into neighboring link 2 starting at row 3 (1-based row 4).
    let csv_b1 = dir.child("b1.csv");
    let csv_b2 = dir.child("b2.csv");
    fs::write(&csv_b1, "1\n2\n").unwrap();
    fs::write(&csv_b2, "50\n60\n").unwrap();
    let mut s_b = session_with("CB-028 Probe B", vec![make_col_cells("dst-b", "Target B", &[None; 5])]);
    run_wire_as_typed(
        &mut s_b,
        &[
            (
                "table.pasteLink",
                json!({ "target_sheet_id": "dst-b", "source_path": csv_b1.to_string_lossy(), "delimiter": ",", "start_row": 0, "link_id": "lnk-1" }),
            ),
            (
                "table.pasteLink",
                json!({ "target_sheet_id": "dst-b", "source_path": csv_b2.to_string_lossy(), "delimiter": ",", "start_row": 3, "link_id": "lnk-2" }),
            ),
            ("stats.run", json!({ "sheet_id": "desc-b", "source_sheet_id": "dst-b", "kind": "descriptive_stats" })),
        ],
    );
    let expected_mean_b = (1.0 + 2.0 + 50.0 + 60.0) / 4.0;
    approx_eq(rs(&s_b, "desc-b").lookup_scalar("Mean", Some(0)).unwrap(), expected_mean_b, 1e-10, "initial mean b");

    fs::write(&csv_b1, "11\n22\n33\n44\n").unwrap();
    let recalc_b = ok_cmd(&mut s_b, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!(recalc_b.payload["refreshed_links"], json!(1), "only lnk-2 should refresh cleanly");
    assert!(recalc_b.warnings.iter().any(|w| w.contains("lnk-2")), "expected overlap warning in {:?}", recalc_b.warnings);
    assert_eq!(col_opt_nums(&s_b, "dst-b", 0), vec![Some(1.0), Some(2.0), None, Some(50.0), Some(60.0)]);
    assert_eq!(ds(&s_b, "dst-b").linked_regions[0].target_range, SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)));
    assert_eq!(ds(&s_b, "dst-b").linked_regions[1].target_range, SheetCellRange::new(CellCoord::new(3, 0, 0), CellCoord::new(4, 0, 0)));
    assert!(ds(&s_b, "dst-b").linked_regions[0].provenance_summary.starts_with("[Conflict]"));
    assert_eq!(rs(&s_b, "desc-b").status, ResultStatus::Dirty);
    let cached_mean_b = rs(&s_b, "desc-b").scalars.iter().find(|e| e.key == "Mean" && e.data_set_index == Some(0)).unwrap().value;
    approx_eq(cached_mean_b, expected_mean_b, 1e-10, "preserved mean b");

    // Probe (c): filtered internal link (`unstack_group_column: 0`) auto-growing from 2 rows to 4 rows into manual 999 cell.
    let src_ds = mv_sheet(
        "src-c",
        "Source C",
        &[],
        &[
            ("Group", None, &[Cell::text("A"), Cell::text("A"), Cell::empty(), Cell::empty()]),
            ("Val", None, &[Cell::number(10.0), Cell::number(20.0), Cell::empty(), Cell::empty()]),
        ],
    );
    let dst_c = make_col_cells("dst-c", "Target C", &[None, None, Some(999.0), None]);
    let mut s_c = session_with("CB-028 Probe C", vec![src_ds, dst_c]);
    run_wire_as_typed(
        &mut s_c,
        &[
            (
                "table.pasteLink",
                json!({
                    "target_sheet_id": "dst-c",
                    "source_sheet_id": "src-c",
                    "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 3, "col": 1 } },
                    "filter": { "unstack_group_column": 0 }
                }),
            ),
            ("stats.run", json!({ "sheet_id": "desc-c", "source_sheet_id": "dst-c", "kind": "descriptive_stats" })),
        ],
    );
    let expected_mean_c = (10.0 + 20.0 + 999.0) / 3.0;
    approx_eq(rs(&s_c, "desc-c").lookup_scalar("Mean", Some(0)).unwrap(), expected_mean_c, 1e-10, "initial mean c");
    assert_eq!(ds(&s_c, "dst-c").linked_regions[0].target_range, SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)));

    run_wire_as_typed(
        &mut s_c,
        &[
            ("table.setCell", json!({ "sheet_id": "src-c", "row": 2, "col": 0, "value": "A" })),
            ("table.setCell", json!({ "sheet_id": "src-c", "row": 2, "col": 1, "value": 30.0 })),
            ("table.setCell", json!({ "sheet_id": "src-c", "row": 3, "col": 0, "value": "A" })),
        ],
    );
    let edit_c_conflict = ok_cmd(&mut s_c, "table.setCell", json!({ "sheet_id": "src-c", "row": 3, "col": 1, "value": 40.0 }));
    assert!(edit_c_conflict.warnings.iter().any(|w| w.contains("populated")), "expected conflict warning in {:?}", edit_c_conflict.warnings);
    // Upstream edit succeeds while conflicting link growth is blocked, preserving 999, ownership range, and mean.
    assert_eq!(cell_num(&s_c, "src-c", 2, 1, 0), Some(30.0));
    assert_eq!(cell_num(&s_c, "src-c", 3, 1, 0), Some(40.0));
    assert_eq!(col_opt_nums(&s_c, "dst-c", 0), vec![Some(10.0), Some(20.0), Some(999.0), None]);
    assert_eq!(ds(&s_c, "dst-c").linked_regions[0].target_range, SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)));
    assert!(ds(&s_c, "dst-c").linked_regions[0].provenance_summary.starts_with("[Conflict]"));
    assert_eq!(rs(&s_c, "desc-c").status, ResultStatus::Dirty);
    let cached_mean_c = rs(&s_c, "desc-c").scalars.iter().find(|e| e.key == "Mean" && e.data_set_index == Some(0)).unwrap().value;
    approx_eq(cached_mean_c, expected_mean_c, 1e-10, "preserved mean c");

    // Verify `RecalcReport::link_warnings` directly on a dirty recalculation pass.
    let mut doc_warn = s_c.document().clone();
    let warn_rep = dag::recalculate_dirty_with_report(&mut doc_warn, &[SheetId::new("src-c")]).unwrap();
    assert!(
        warn_rep
            .link_warnings
            .iter()
            .any(|w| { w.target_sheet_id == SheetId::new("dst-c") && w.kind == dag::LinkRefreshWarningKind::ExpansionConflict }),
        "expected ExpansionConflict warning in {warn_rep:?}"
    );
}

#[test]
fn linked_result_tab_allows_source_edit_into_failed_state_and_recovers() {
    let mut s = session_with("CB-031 Result Tab Link", vec![col_sheet("src", "Source", &[("Values", &[1.0, 2.0, 3.0])])]);
    run_wire_as_typed(
        &mut s,
        &[
            ("stats.run", json!({ "sheet_id": "t1", "source_sheet_id": "src", "kind": "one_sample_t", "hypothetical": 0.0 })),
            ("sheet.extractResultTab", json!({ "result_sheet_id": "t1", "sheet_id": "dst-tab", "archetype": "multiple_variables" })),
        ],
    );
    // Find a numeric column in the extracted result tab (e.g. "Value" / column 1) to run downstream descriptive stats.
    let TableArchetype::MultipleVariables(init_mv) = &ds(&s, "dst-tab").archetype else { panic!("expected MV") };
    let num_col = init_mv
        .variables
        .iter()
        .position(|v| v.cells.iter().any(|c| c.active_number().is_some()))
        .expect("numeric column in extracted one_sample_t tab");
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "desc", "source_sheet_id": "dst-tab", "kind": "descriptive_stats", "selected_data_sets": [num_col] }),
    );
    assert_eq!(rs(&s, "t1").status, ResultStatus::UpToDate);
    assert_eq!(rs(&s, "desc").status, ResultStatus::UpToDate);
    let init_mean = rs(&s, "desc").lookup_scalar("Mean", Some(num_col)).unwrap();
    assert!(init_mean.is_finite());

    // Edit source from [1, 2, 3] -> [1, 1, 1] (zero variance -> t1 becomes Failed).
    // Valid source edit MUST NOT be rolled back!
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "src", "row": 1, "col": 0, "value": 1.0 }));
    let edit_to_equal = ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "src", "row": 2, "col": 0, "value": 1.0 }));
    assert!(edit_to_equal.warnings.iter().any(|w| w.contains("unavailable")), "expected unavailable-link warning in {:?}", edit_to_equal.warnings);
    assert_eq!(col_opt_nums(&s, "src", 0), vec![Some(1.0), Some(1.0), Some(1.0)]);
    assert!(matches!(rs(&s, "t1").status, ResultStatus::Failed { .. }));
    assert!(ds(&s, "dst-tab").linked_regions[0].provenance_summary.starts_with("[Unavailable]"));
    assert_eq!(ds(&s, "dst-tab").cell(CellCoord::new(0, num_col, 0)).unwrap().value, CellValue::Empty);
    assert!(matches!(rs(&s, "desc").status, ResultStatus::Failed { .. }), "downstream analysis must fail rather than consume stale values");

    // Explicit project.recalculate also succeeds cleanly without crashing.
    ok_cmd(&mut s, "project.recalculate", json!({}));
    assert!(matches!(rs(&s, "desc").status, ResultStatus::Failed { .. }));

    // Creating a new pasteLink targeting a Failed result sheet is still rejected at creation time.
    let mut target_new = col_sheet("fresh-dst", "Fresh", &[("A", &[0.0])]);
    let mut doc_with_fresh = s.document().clone();
    doc_with_fresh.add_data_sheet(std::mem::replace(&mut target_new, col_sheet("tmp", "tmp", &[]))).unwrap();
    let mut s_create = Session::from_document(doc_with_fresh);
    assert!(s_create.execute("table.pasteLink", json!({ "target_sheet_id": "fresh-dst", "source_sheet_id": "t1" })).is_err());
    assert_err_code(
        &mut s_create,
        "table.pasteLink",
        json!({
            "target_sheet_id": "fresh-dst",
            "source_sheet_id": "t1",
            "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 0, "col": 0 } }
        }),
        ErrorCode::BadInput,
    );

    // Edit source back to valid data [1, 2, 4] -> link refreshes and downstream analysis recovers cleanly.
    run_wire_as_typed(
        &mut s,
        &[
            ("table.setCell", json!({ "sheet_id": "src", "row": 1, "col": 0, "value": 2.0 })),
            ("table.setCell", json!({ "sheet_id": "src", "row": 2, "col": 0, "value": 4.0 })),
        ],
    );
    assert_eq!(rs(&s, "t1").status, ResultStatus::UpToDate);
    assert!(!ds(&s, "dst-tab").linked_regions[0].provenance_summary.starts_with("[Unavailable]"));
    assert_eq!(rs(&s, "desc").status, ResultStatus::UpToDate);
    let recovered_mean = rs(&s, "desc").lookup_scalar("Mean", Some(num_col)).unwrap();
    assert!((recovered_mean - init_mean).abs() > 1e-6, "recovered mean should reflect [1, 2, 4]");
}

#[test]
fn extract_result_tab_on_imported_snapshot_creates_static_copy_and_recalc_succeeds() {
    let mut doc = ProjectDocument::new("CB-035 Imported Extract").unwrap();
    doc.add_data_sheet(col_sheet("d1", "Cohort", &[("A", &[1.0, 2.0, 3.0])])).unwrap();
    let spec = AnalysisSpec::new_imported_snapshot("imp-1", Some(SheetId::new("d1")), "Legacy Summary").unwrap();
    let mut imp = ResultSheet::new_imported(spec, "prism", "Legacy Summary", "Imported snapshot").unwrap();
    imp.tabs.push(ResultTab {
        id: String::from("main"),
        title: String::from("Main"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Mean"), String::from("N")],
        row_labels: vec![String::from("Group A")],
        rows: vec![vec![ResultCell::Number { value: 2.0, prefix: None, units: None }, ResultCell::Integer(3)]],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(imp).unwrap();

    let mut s = Session::from_document(doc);
    let ext = ok_cmd(
        &mut s,
        "sheet.extractResultTab",
        json!({ "result_sheet_id": "imp-1", "tab_id": "main", "sheet_id": "ext-static", "auto_graph": true }),
    );
    assert_eq!(ext.payload["linked"], json!(false));
    assert_eq!(ext.payload["static_copy"], json!(true));
    assert!(!ext.warnings.is_empty(), "expected static-copy notice in warnings");
    let extracted = ds(&s, "ext-static");
    assert!(extracted.linked_regions.is_empty(), "imported snapshot extract must not create a live link");
    assert!(extracted.origin.is_some(), "imported snapshot extract must retain provenance origin");
    assert_eq!(cell_num(&s, "ext-static", 0, 0, 0), Some(2.0));
    assert_eq!(cell_num(&s, "ext-static", 0, 1, 0), Some(3.0));

    // Subsequent project.recalculate must succeed cleanly.
    ok_cmd(&mut s, "project.recalculate", json!({}));
    assert_eq!(cell_num(&s, "ext-static", 0, 0, 0), Some(2.0));
}

#[test]
fn sheet_delete_plan_exposes_info_associations_and_keeps_explicit_layouts_in_batch_roots() {
    use curvebook_engine::cmd::sheet::{preview_sheet_delete_dependents, preview_sheet_delete_plan};

    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "cols": 1, "rows": 2, "auto_family": true })),
            ("table.setCells", json!({ "sheet_id": "d1", "rows": [[1.0], [2.0]] })),
            ("analysis.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "descriptive_stats" })),
        ],
    );
    let info_id = ds(&s, "d1").info_sheet_id.clone().unwrap();
    ok_cmd(&mut s, "sheet.duplicate", json!({ "sheet_id": info_id.as_str(), "new_sheet_id": "info-unused" }));
    let graph_id = s.document().graph_sheets[0].id.clone();
    run_wire_as_typed(
        &mut s,
        &[
            ("layout.create", json!({ "sheet_id": "lay-1", "title": "Layout 1" })),
            ("layout.addPanel", json!({ "sheet_id": "lay-1", "graph_sheet_id": graph_id.as_str() })),
        ],
    );

    // CB-029: deleting paired Info sheet keeps `deleted_dependents` empty but exposes `affected_surviving`.
    let info_plan = preview_sheet_delete_plan(s.document(), std::slice::from_ref(&info_id));
    assert!(info_plan.deleted_dependents.is_empty());
    assert!(info_plan.affected_surviving.contains(&SheetId::new("d1")));
    let unused_plan = preview_sheet_delete_plan(s.document(), &[SheetId::new("info-unused")]);
    assert!(unused_plan.deleted_dependents.is_empty() && unused_plan.affected_surviving.is_empty());

    // Single d1 delete preview matches `preview_sheet_delete_dependents` and lists `lay-1` as `affected_surviving`.
    let d1_plan = preview_sheet_delete_plan(s.document(), &[SheetId::new("d1")]);
    assert_eq!(d1_plan.deleted_dependents, preview_sheet_delete_dependents(s.document(), &SheetId::new("d1")));
    assert_eq!(d1_plan.affected_surviving, vec![SheetId::new("lay-1")]);

    // CB-030: batch selecting `[d1, lay-1]` keeps `lay-1` in `plan.roots` so cascade does not leave it behind.
    let batch_plan = preview_sheet_delete_plan(s.document(), &[SheetId::new("d1"), SheetId::new("lay-1")]);
    assert_eq!(batch_plan.roots, vec![SheetId::new("d1"), SheetId::new("lay-1")]);
    assert!(batch_plan.affected_surviving.is_empty());
    assert!(batch_plan.deleted_sheets.contains(&SheetId::new("lay-1")));
    for root in &batch_plan.roots {
        ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": root.as_str(), "cascade": true }));
    }
    assert!(s.document().data_sheet(&SheetId::new("d1")).is_none());
    assert!(s.document().layout_sheet(&SheetId::new("lay-1")).is_none());
    assert!(s.document().graph_sheet(&graph_id).is_none());
    assert!(s.document().info_sheet(&info_id).is_none());
}

#[test]
fn brunner_munzel_permutation_respects_dag_cooperative_cancellation() {
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_doc::{TwoGroupMethod, TwoGroupSpec};
    use std::sync::atomic::AtomicBool;

    let mut doc = ProjectDocument::new("CB-019 BM Cancel").unwrap();
    doc.add_data_sheet(col_sheet("d-bm", "Groups", &[("Ctrl", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), ("Drug", &[7.0, 8.0, 9.0, 10.0, 11.0, 12.0])]))
        .unwrap();
    let bm_spec = TwoGroupSpec {
        method: TwoGroupMethod::BrunnerMunzel,
        two_tailed: true,
        alternative: Some(AlternativeHypothesis::TwoSided),
        compute_effect_sizes: false,
        mv_group_column: None,
        mv_response_column: None,
        permutation_p: true,
        permutation_count: Some(500),
        ..TwoGroupSpec::default()
    };
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-bm", "d-bm", AnalysisKind::TwoGroupComparison(bm_spec)).unwrap()).unwrap()).unwrap();

    let cancelled = AtomicBool::new(true);
    let err = dag::recalculate_project_with_report_cancellable(&mut doc, Some(&cancelled)).unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
    assert_eq!(doc.result_sheet(&SheetId::new("res-bm")).unwrap().status, ResultStatus::Dirty);

    let active = AtomicBool::new(false);
    let rep = dag::recalculate_project_with_report_cancellable(&mut doc, Some(&active)).unwrap();
    assert!(rep.updated_result_sheets.contains(&SheetId::new("res-bm")));
    assert_eq!(doc.result_sheet(&SheetId::new("res-bm")).unwrap().status, ResultStatus::UpToDate);
}

#[test]
fn external_link_refresh_reads_paired_info_without_duplicating_audit_notes() {
    // CB-037: Refresh evaluates `exclude_row_predicate` against paired Info constants without appending duplicate `- Import ...` notes.
    let tmp = TempDir::new("cb037-info-refresh");
    let csv_path = tmp.child("assay.csv");
    fs::write(&csv_path, "Val\n10\n20\n30\n").unwrap();

    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "dst", "kind": "column", "cols": 1, "rows": 3, "auto_family": true })),
            ("info.setConstant", json!({ "sheet_id": "dst", "name": "Limit", "value": 15.0 })),
            (
                "table.pasteLink",
                json!({
                    "target_sheet_id": "dst",
                    "link_id": "csv-info",
                    "source_path": csv_path.to_string_lossy(),
                    "delimiter": ",",
                    "propagate_title_header": true,
                    "exclude_row_predicate": "= [Val] > Info(\"Limit\")",
                }),
            ),
        ],
    );

    let info_id = ds(&s, "dst").info_sheet_id.clone().expect("paired info sheet");
    let count_import_notes = |session: &Session| -> usize {
        session.document().info_sheet(&info_id).unwrap().notes_markdown.lines().filter(|l| l.starts_with("- Import ")).count()
    };
    let excluded_flags =
        |session: &Session| -> Vec<bool> { (0..3).map(|r| ds(session, "dst").cell(CellCoord::new(r, 0, 0)).unwrap().excluded).collect() };

    assert_eq!(excluded_flags(&s), vec![false, true, true]);
    assert_eq!(count_import_notes(&s), 1);

    ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!(excluded_flags(&s), vec![false, true, true]);
    assert_eq!(count_import_notes(&s), 1, "unchanged refresh must not append duplicate Info notes");

    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": info_id.as_str(), "name": "Limit", "value": 25.0 }));
    ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!(excluded_flags(&s), vec![false, false, true], "updated Info(Limit) must re-evaluate link exclusion");
    assert_eq!(count_import_notes(&s), 1, "Info-driven refresh must not append duplicate Info notes");
}

#[test]
fn import_csv_into_existing_table_honors_has_header_and_header_rows_consistently() {
    // CB-042: `table.importCsv` into an existing table (`replace: false`) parses header rows on static, linked, and refresh passes.
    let tmp = TempDir::new("cb042-headers");
    let csv_path = tmp.child("two_headers.csv");
    fs::write(&csv_path, "Tier,Tier\nLow,High\n11,22\n33,44\n").unwrap();

    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "st", "kind": "column", "cols": 2, "rows": 2 })),
            ("table.importCsv", json!({ "sheet_id": "st", "csv": "Ctrl,Drug\n10,20\n30,40\n", "has_header": true, "replace": false })),
            ("sheet.createData", json!({ "sheet_id": "lnk", "kind": "column", "cols": 2, "rows": 2 })),
            ("table.importCsv", json!({ "sheet_id": "lnk", "path": csv_path.to_string_lossy(), "header_rows": 2, "replace": false, "link": true })),
            ("sheet.createData", json!({ "sheet_id": "skip-only", "kind": "column", "cols": 2, "rows": 1 })),
            ("table.setGroupTitles", json!({ "sheet_id": "skip-only", "titles": ["KeepA", "KeepB"] })),
            (
                "table.importCsv",
                json!({ "sheet_id": "skip-only", "csv": "DropA,DropB\n5,6\n", "has_header": true, "propagate_title_header": false, "replace": false }),
            ),
        ],
    );

    assert_eq!(col_opt_nums(&s, "st", 0), vec![Some(10.0), Some(30.0)]);
    assert_eq!(col_opt_nums(&s, "st", 1), vec![Some(20.0), Some(40.0)]);
    let TableArchetype::Column(ref st_col) = ds(&s, "st").archetype else { panic!("expected Column") };
    assert_eq!((st_col.data_sets[0].title.as_str(), st_col.data_sets[1].title.as_str()), ("Ctrl", "Drug"));

    assert_eq!(col_opt_nums(&s, "lnk", 0), vec![Some(11.0), Some(33.0)]);
    assert_eq!(col_opt_nums(&s, "lnk", 1), vec![Some(22.0), Some(44.0)]);
    ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!(col_opt_nums(&s, "lnk", 0), vec![Some(11.0), Some(33.0)]);
    assert_eq!(col_opt_nums(&s, "lnk", 1), vec![Some(22.0), Some(44.0)]);

    assert_eq!(col_opt_nums(&s, "skip-only", 0), vec![Some(5.0)]);
    let TableArchetype::Column(ref skip_col) = ds(&s, "skip-only").archetype else { panic!("expected Column") };
    assert_eq!((skip_col.data_sets[0].title.as_str(), skip_col.data_sets[1].title.as_str()), ("KeepA", "KeepB"));
}

#[test]
fn import_csv_replace_with_link_registers_live_link_and_refreshes() {
    // CB-043: `table.importCsv` with `replace: true` and `link: true` registers a live link that refreshes on file updates.
    let tmp = TempDir::new("cb043-replace-link");
    let csv_path = tmp.child("series.csv");
    fs::write(&csv_path, "Val\n10\n20\n").unwrap();

    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "rep-lnk", "kind": "column", "cols": 1, "rows": 3 })),
            ("table.setCells", json!({ "sheet_id": "rep-lnk", "rows": [[99.0], [98.0], [97.0]] })),
            (
                "table.importCsv",
                json!({ "sheet_id": "rep-lnk", "path": csv_path.to_string_lossy(), "replace": true, "link": true, "has_header": true }),
            ),
        ],
    );

    assert_eq!(ds(&s, "rep-lnk").linked_regions.len(), 1);
    assert_eq!(col_opt_nums(&s, "rep-lnk", 0), vec![Some(10.0), Some(20.0)]);

    fs::write(&csv_path, "Val\n30\n40\n").unwrap();
    ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!(col_opt_nums(&s, "rep-lnk", 0), vec![Some(30.0), Some(40.0)]);

    assert_bad_input(&mut s, "table.importCsv", json!({ "sheet_id": "rep-lnk", "csv": "Val\n1\n2\n", "replace": true, "link": true }));
}

#[test]
fn removing_linked_optional_result_tab_via_update_params_reports_dependency_and_rolls_back() {
    // CB-044: Toggling off `bootstrap_ci` when a linked table references `bootstrap-ci` fails with Conflict details and rolls back.
    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "d-src", "kind": "column", "cols": 2, "rows": 5 })),
            ("table.setCells", json!({ "sheet_id": "d-src", "rows": [[10.0, 20.0], [11.0, 22.0], [12.0, 24.0], [13.0, 26.0], [14.0, 28.0]] })),
            (
                "analysis.run",
                json!({
                    "sheet_id": "res-tg",
                    "source_sheet_id": "d-src",
                    "kind": "unpaired_t",
                    "bootstrap_ci": { "resamples": 200, "seed": 42 },
                }),
            ),
            ("sheet.extractResultTab", json!({ "result_sheet_id": "res-tg", "tab_id": "bootstrap-ci", "sheet_id": "tab-boot" })),
        ],
    );
    let region_id = ds(&s, "tab-boot").linked_regions[0].id.clone();

    let err = s.execute("analysis.updateParams", json!({ "sheet_id": "res-tg", "params": { "bootstrap_ci": null } })).unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    let msg = err.to_string();
    assert!(msg.contains("bootstrap-ci") && msg.contains("tab-boot") && msg.contains(&region_id), "unexpected error: {msg}");
    assert!(err.remediation.is_some());
    assert_eq!(err.details.as_ref().and_then(|d| d["missing_tab_id"].as_str()), Some("bootstrap-ci"));
    assert_eq!(err.details.as_ref().and_then(|d| d["dependent_sheet_id"].as_str()), Some("tab-boot"));
    assert_eq!(err.details.as_ref().and_then(|d| d["region_id"].as_str()), Some(region_id.as_str()));

    assert!(rs(&s, "res-tg").tabs.iter().any(|t| t.id == "bootstrap-ci"));
    assert_eq!(ds(&s, "tab-boot").linked_regions.len(), 1);
}

#[test]
fn empty_and_uneven_linked_footprints_never_clear_manual_cells() {
    // CB-048: Empty links and uneven rows preserve unowned manual `999` cells across creation, unchanged refresh, and manual edits.
    let tmp = TempDir::new("cb048-sparse-empty");
    let empty_csv = tmp.child("empty.csv");
    let uneven_csv = tmp.child("uneven.csv");
    fs::write(&empty_csv, "").unwrap();
    fs::write(&uneven_csv, "10,20\n30\n").unwrap();

    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "dst-empty-csv", "kind": "column", "cols": 2, "rows": 2 })),
            ("table.setCells", json!({ "sheet_id": "dst-empty-csv", "rows": [[999.0, 0.0], [0.0, 0.0]] })),
            ("table.importCsv", json!({ "sheet_id": "dst-empty-csv", "path": empty_csv.to_string_lossy(), "has_header": false, "link": true })),
            ("sheet.createData", json!({ "sheet_id": "src-filt", "kind": "column", "cols": 1, "rows": 2 })),
            ("table.setCells", json!({ "sheet_id": "src-filt", "rows": [["Ctrl"], ["Ctrl"]] })),
            ("sheet.createData", json!({ "sheet_id": "dst-empty-int", "kind": "column", "cols": 1, "rows": 2 })),
            ("table.setCells", json!({ "sheet_id": "dst-empty-int", "rows": [[999.0], [0.0]] })),
            (
                "table.pasteLink",
                json!({
                    "target_sheet_id": "dst-empty-int",
                    "source_sheet_id": "src-filt",
                    "filter": { "row_match": { "column": 0, "equals": "Treated", "drop_column": true } },
                }),
            ),
            ("sheet.createData", json!({ "sheet_id": "dst-uneven", "kind": "column", "cols": 2, "rows": 2 })),
            ("table.setCells", json!({ "sheet_id": "dst-uneven", "rows": [[0.0, 0.0], [0.0, 999.0]] })),
            ("table.importCsv", json!({ "sheet_id": "dst-uneven", "path": uneven_csv.to_string_lossy(), "has_header": false, "link": true })),
        ],
    );

    assert!(ds(&s, "dst-empty-csv").linked_regions[0].is_empty_footprint());
    assert!(ds(&s, "dst-empty-int").linked_regions[0].is_empty_footprint());
    assert_eq!(cell_num(&s, "dst-empty-csv", 0, 0, 0), Some(999.0));
    assert_eq!(cell_num(&s, "dst-empty-int", 0, 0, 0), Some(999.0));
    assert_eq!(cell_num(&s, "dst-uneven", 0, 0, 0), Some(10.0));
    assert_eq!(cell_num(&s, "dst-uneven", 0, 1, 0), Some(20.0));
    assert_eq!(cell_num(&s, "dst-uneven", 1, 0, 0), Some(30.0));
    assert_eq!(cell_num(&s, "dst-uneven", 1, 1, 0), Some(999.0));

    ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!(cell_num(&s, "dst-empty-csv", 0, 0, 0), Some(999.0));
    assert_eq!(cell_num(&s, "dst-empty-int", 0, 0, 0), Some(999.0));
    assert_eq!(cell_num(&s, "dst-uneven", 1, 1, 0), Some(999.0));

    // Manual edits into unowned slots succeed cleanly.
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "dst-empty-csv", "row": 0, "col": 0, "value": 888.0 }));
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "dst-uneven", "row": 1, "col": 1, "value": 777.0 }));
    assert_eq!(cell_num(&s, "dst-empty-csv", 0, 0, 0), Some(888.0));
    assert_eq!(cell_num(&s, "dst-uneven", 1, 1, 0), Some(777.0));
}

#[test]
fn import_csv_surfaces_downstream_link_expansion_warnings() {
    // CB-049: `table.importCsv` uses `recalculate_dirty_with_links_and_warnings` and returns downstream link warnings.
    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "src", "kind": "column", "cols": 1, "rows": 2 })),
            ("table.setCells", json!({ "sheet_id": "src", "rows": [[1.0], [2.0]] })),
            ("sheet.createData", json!({ "sheet_id": "dst", "kind": "column", "cols": 1, "rows": 4 })),
            ("table.setCells", json!({ "sheet_id": "dst", "rows": [[0.0], [0.0], [999.0], [0.0]] })),
            (
                "table.pasteLink",
                json!({
                    "target_sheet_id": "dst",
                    "source_sheet_id": "src",
                    "link_id": "down-link",
                    "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 100, "col": 0 } },
                }),
            ),
        ],
    );

    let out = ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "src", "replace": true, "archetype": "column", "csv": "A\n10\n20\n30\n40\n" }));
    assert!(
        out.warnings.iter().any(|w| w.contains("down-link") && w.contains("dst")),
        "expected downstream expansion conflict warning in Outcome.warnings, got: {:?}",
        out.warnings
    );
    assert_eq!(cell_num(&s, "dst", 2, 0, 0), Some(999.0));
}

#[test]
fn linked_header_refresh_only_updates_owned_cols_and_blocks_formula_collisions() {
    // CB-050: Header refresh leaves non-owned columns alone and blocks calculated-formula collisions / positional-alias rebinds.
    let tmp = TempDir::new("cb050-headers");
    let part_csv = tmp.child("part.csv");
    let mv_csv = tmp.child("mv.csv");
    fs::write(&part_csv, "H0,H1,Outside\n10,20\n").unwrap();
    fs::write(&mv_csv, "Dose,Ctrl\n1,10\n2,20\n").unwrap();

    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "part", "kind": "column", "cols": 3, "rows": 2 })),
            ("table.setGroupTitles", json!({ "sheet_id": "part", "titles": ["C0", "C1", "KeepMe"] })),
            ("table.importCsv", json!({ "sheet_id": "part", "path": part_csv.to_string_lossy(), "has_header": true, "link": true })),
            ("sheet.createData", json!({ "sheet_id": "mv-hdr", "kind": "multiple_variables", "cols": 4, "rows": 2 })),
            ("table.importCsv", json!({ "sheet_id": "mv-hdr", "path": mv_csv.to_string_lossy(), "has_header": true, "link": true })),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-hdr", "col": 2, "title": "Scaled", "formula": "= [Dose] * 2" })),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-hdr", "col": 3, "title": "PosB", "formula": "= [B] + 1" })),
        ],
    );

    let TableArchetype::Column(ref part_col) = ds(&s, "part").archetype else { panic!("expected Column") };
    assert_eq!(part_col.data_sets[0].title, "H0");
    assert_eq!(part_col.data_sets[1].title, "H1");
    assert_eq!(part_col.data_sets[2].title, "KeepMe");
    ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    let TableArchetype::Column(ref part_col2) = ds(&s, "part").archetype else { panic!("expected Column") };
    assert_eq!(part_col2.data_sets[2].title, "KeepMe");

    // Positional-alias shadow: renaming col 0 -> "B" would silently rebind `= [B] + 1` from col 1 to col 0.
    fs::write(&mv_csv, "B,Ctrl\n3,30\n4,40\n").unwrap();
    let rec_alias = ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    assert!(!rec_alias.warnings.is_empty(), "expected conflict warning for positional alias rebind");
    let TableArchetype::MultipleVariables(ref mv_after_alias) = ds(&s, "mv-hdr").archetype else { panic!("expected MV") };
    assert_eq!((mv_after_alias.variables[0].title.as_str(), mv_after_alias.variables[1].title.as_str()), ("Dose", "Ctrl"));
    assert_eq!(cell_num(&s, "mv-hdr", 0, 2, 0), Some(2.0));
    assert_eq!(cell_num(&s, "mv-hdr", 0, 3, 0), Some(11.0));
    assert!(ds(&s, "mv-hdr").linked_regions[0].provenance_summary.starts_with("[Conflict]"));

    // Ordinary title break: renaming Dose -> NewDose without formula rewrite must also block cleanly.
    fs::write(&mv_csv, "NewDose,Ctrl\n3,30\n4,40\n").unwrap();
    let rec_break = ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    assert!(!rec_break.warnings.is_empty(), "expected conflict warning when formula-referenced header changes");
    let TableArchetype::MultipleVariables(ref mv_after_break) = ds(&s, "mv-hdr").archetype else { panic!("expected MV") };
    assert_eq!(mv_after_break.variables[0].title, "Dose");
    assert_eq!(cell_num(&s, "mv-hdr", 0, 2, 0), Some(2.0));
}

#[test]
fn internal_link_propagates_filtered_and_transposed_source_titles() {
    // CB-059: Internal source column/row titles follow `col_window`, `row_match` (`drop_column`), and `transpose` at creation & refresh.
    let mut s = Session::new();
    run_wire_as_typed(
        &mut s,
        &[
            ("sheet.createData", json!({ "sheet_id": "src", "kind": "column", "cols": 3, "rows": 2 })),
            ("table.setGroupTitles", json!({ "sheet_id": "src", "titles": ["Dose", "Unused", "Response"] })),
            ("table.setTitles", json!({ "sheet_id": "src", "row_titles": ["RowKeep", "RowSkip"] })),
            ("table.setCells", json!({ "sheet_id": "src", "rows": [[1.0, "keep", 10.0], [2.0, "skip", 20.0]] })),
            ("sheet.createData", json!({ "sheet_id": "dst-cw", "kind": "column", "cols": 1, "rows": 2 })),
            (
                "table.pasteLink",
                json!({
                    "target_sheet_id": "dst-cw",
                    "source_sheet_id": "src",
                    "propagate_title_header": true,
                    "filter": { "col_window": [2, 2] },
                }),
            ),
            ("sheet.createData", json!({ "sheet_id": "dst-rm", "kind": "column", "cols": 2, "rows": 1 })),
            (
                "table.pasteLink",
                json!({
                    "target_sheet_id": "dst-rm",
                    "source_sheet_id": "src",
                    "propagate_title_header": true,
                    "filter": { "row_match": { "column": 1, "equals": "keep", "drop_column": true } },
                }),
            ),
            ("sheet.createData", json!({ "sheet_id": "dst-tx", "kind": "column", "cols": 1, "rows": 3 })),
            (
                "table.pasteLink",
                json!({
                    "target_sheet_id": "dst-tx",
                    "source_sheet_id": "src",
                    "propagate_title_header": true,
                    "transpose": true,
                    "filter": { "row_match": { "column": 1, "equals": "keep", "drop_column": true } },
                }),
            ),
        ],
    );

    let TableArchetype::Column(ref cw0) = ds(&s, "dst-cw").archetype else { panic!("expected Column") };
    assert_eq!(cw0.data_sets[0].title, "Response");

    let TableArchetype::Column(ref rm0) = ds(&s, "dst-rm").archetype else { panic!("expected Column") };
    assert_eq!((rm0.data_sets[0].title.as_str(), rm0.data_sets[1].title.as_str()), ("Dose", "Response"));

    let TableArchetype::Column(ref tx0) = ds(&s, "dst-tx").archetype else { panic!("expected Column") };
    assert_eq!(tx0.data_sets[0].title, "RowKeep");

    // Rename source titles and verify refresh keeps filtered/dropped/transposed titles in sync.
    run_wire_as_typed(
        &mut s,
        &[
            ("table.setGroupTitles", json!({ "sheet_id": "src", "titles": ["Conc", "Unused", "Effect"] })),
            ("table.setTitles", json!({ "sheet_id": "src", "row_titles": ["SampleKeep", "RowSkip"] })),
        ],
    );
    let TableArchetype::Column(ref cw1) = ds(&s, "dst-cw").archetype else { panic!("expected Column") };
    assert_eq!(cw1.data_sets[0].title, "Effect");
    let TableArchetype::Column(ref rm1) = ds(&s, "dst-rm").archetype else { panic!("expected Column") };
    assert_eq!((rm1.data_sets[0].title.as_str(), rm1.data_sets[1].title.as_str()), ("Conc", "Effect"));
    let TableArchetype::Column(ref tx1) = ds(&s, "dst-tx").archetype else { panic!("expected Column") };
    assert_eq!(tx1.data_sets[0].title, "SampleKeep");
}

#[test]
fn extract_result_tab_refresh_preserves_manual_labels_and_blocks_formula_rebind() {
    // 1. Column target: manual column & row labels outside linked footprint survive upstream refresh.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "src", "kind": "column", "cols": 1, "rows": 3 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "src", "titles": ["Value"] }));
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "src", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }, { "row": 2, "col": 0, "value": 30.0 }] }),
    );
    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "res-desc", "source_sheet_id": "src", "kind": "descriptive_stats" }));
    let ext = ok_cmd(
        &mut s,
        "sheet.extractResultTab",
        json!({ "result_sheet_id": "res-desc", "tab_id": "desc-summary", "sheet_id": "ext-col", "archetype": "column" }),
    );
    assert_eq!(ext.payload["sheet_id"], "ext-col");

    let ext_rows = ds(&s, "ext-col").archetype.row_count();
    ok_cmd(&mut s, "table.paste", json!({ "sheet_id": "ext-col", "text": "999\n", "start_row": ext_rows, "start_col": 1 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ext-col", "col": 1, "title": "ManualCol" }));
    let mut row_titles: Vec<String> = match &ds(&s, "ext-col").archetype {
        TableArchetype::Column(c) => c.row_titles.clone(),
        _ => panic!("expected Column"),
    };
    if let Some(last) = row_titles.last_mut() {
        *last = String::from("ManualRow");
    }
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ext-col", "row_titles": row_titles }));

    // Trigger upstream refresh and verify manual labels survive.
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "src", "row": 0, "col": 0, "value": 12.0 }));
    let TableArchetype::Column(ref col_after) = ds(&s, "ext-col").archetype else { panic!("expected Column") };
    assert_eq!(col_after.data_sets[1].title, "ManualCol");
    assert_eq!(col_after.row_titles.last().map(String::as_str), Some("ManualRow"));

    // 2. MV target: renaming source column to collide with `B * 2` must block the linked header update.
    let ext_mv = ok_cmd(
        &mut s,
        "sheet.extractResultTab",
        json!({ "result_sheet_id": "res-desc", "tab_id": "desc-summary", "sheet_id": "ext-mv", "archetype": "multiple_variables" }),
    );
    assert_eq!(ext_mv.payload["sheet_id"], "ext-mv");
    ok_cmd(&mut s, "table.paste", json!({ "sheet_id": "ext-mv", "text": "999\n", "start_row": 0, "start_col": 1 }));
    ok_cmd(&mut s, "table.setCalculatedVariable", json!({ "sheet_id": "ext-mv", "title": "TwiceManual", "formula": "B * 2" }));
    assert_eq!(cell_num(&s, "ext-mv", 0, 2, 0), Some(1998.0));

    let rename_out = ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "src", "col": 0, "title": "B" }));
    assert!(
        rename_out.warnings.iter().any(|w| w.contains("blocked") || w.contains("rebind")),
        "expected formula collision warning on linked MV header refresh, got: {:?}",
        rename_out.warnings
    );
    assert_eq!(cell_num(&s, "ext-mv", 0, 2, 0), Some(1998.0));
}

#[test]
fn quoted_and_unquoted_csv_give_identical_cells_and_ttest_and_linked_parity() {
    // 1. CB-175: fully quoted CSV and unquoted CSV produce identical cells and identical t-test results.
    let mut s = Session::new();
    let unquoted = "Control,Treated\n4.1,5.9\n3.8,6.2\n4.4,6.1\n";
    let quoted = "\"Control\",\"Treated\"\n\"4.1\",\"5.9\"\n\"3.8\",\"6.2\"\n\"4.4\",\"6.1\"\n";
    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "t-unquoted", "csv": unquoted, "archetype": "column" }));
    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "t-quoted", "csv": quoted, "archetype": "column" }));
    assert_eq!(ds(&s, "t-unquoted").archetype, ds(&s, "t-quoted").archetype);

    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "r-unquoted", "source_sheet_id": "t-unquoted", "kind": "unpaired_t" }));
    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "r-quoted", "source_sheet_id": "t-quoted", "kind": "unpaired_t" }));
    assert_eq!(rs(&s, "r-quoted").status, ResultStatus::UpToDate);
    assert!(!rs(&s, "r-quoted").scalars.is_empty());
    assert_eq!(rs(&s, "r-unquoted").scalars, rs(&s, "r-quoted").scalars);

    // 2. CB-074: linked and unlinked imports agree on `row_match` raw-text matching and mixed tokens/sentinels.
    let dir = TempDir::new("cb-074-parity");
    let filter_csv = dir.path().join("filter.csv");
    fs::write(&filter_csv, "Plate,Value\n01,5\n01,6\n02,7\n").unwrap();
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "flt-unlinked", "path": filter_csv.to_str().unwrap(), "archetype": "column", "link": false, "filter": { "row_match": { "column": 0, "equals": "01", "drop_column": true } } }),
    );
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "flt-linked", "kind": "column", "cols": 1, "rows": 1 }));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "flt-linked", "path": filter_csv.to_str().unwrap(), "archetype": "column", "link": true, "replace": true, "filter": { "row_match": { "column": 0, "equals": "01", "drop_column": true } } }),
    );
    assert_eq!(ds(&s, "flt-linked").linked_regions.len(), 1);
    let TableArchetype::Column(ref u_flt) = ds(&s, "flt-unlinked").archetype else { panic!("expected Column") };
    let TableArchetype::Column(ref l_flt) = ds(&s, "flt-linked").archetype else { panic!("expected Column") };
    assert_eq!(u_flt.data_sets, l_flt.data_sets);
    assert_eq!(u_flt.data_sets[0].cells, vec![vec![Cell::number(5.0)], vec![Cell::number(6.0)]]);

    let mixed_csv = dir.path().join("mixed.csv");
    fs::write(&mixed_csv, "Val\n\"1,234\"\n\"12\"\nNULL\n.\n*\n2.5\n").unwrap();
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "mix-unlinked", "path": mixed_csv.to_str().unwrap(), "archetype": "column", "link": false }),
    );
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mix-linked", "kind": "column", "cols": 1, "rows": 1 }));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "mix-linked", "path": mixed_csv.to_str().unwrap(), "archetype": "column", "link": true, "replace": true }),
    );
    assert_eq!(ds(&s, "mix-linked").linked_regions.len(), 1);
    let TableArchetype::Column(ref u_mix) = ds(&s, "mix-unlinked").archetype else { panic!("expected Column") };
    let TableArchetype::Column(ref l_mix) = ds(&s, "mix-linked").archetype else { panic!("expected Column") };
    assert_eq!(u_mix.data_sets, l_mix.data_sets);
    assert_eq!(
        u_mix.data_sets[0].cells,
        vec![
            vec![Cell::number(1234.0)],
            vec![Cell::number(12.0)],
            vec![Cell::empty()],
            vec![Cell::empty()],
            vec![Cell { value: CellValue::Empty, excluded: true }],
            vec![Cell::number(2.5)],
        ]
    );
}

#[test]
fn table_mutation_reports_failed_dependent_result_sheets_and_warnings() {
    let mut s = Session::new();
    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "d1", "csv": "A,B\n1,5\n2,6\n3,8\n", "archetype": "column" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "unpaired_t" }));

    let edit_out = ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": null }, { "row": 1, "col": 0, "value": null }] }),
    );
    assert_eq!(edit_out.payload["failed_count"], 1);
    assert_eq!(edit_out.payload["failed_result_sheets"][0]["sheet_id"], "r1");
    assert!(edit_out.message.contains("failed result sheet") && edit_out.message.contains("r1"), "msg: {}", edit_out.message);
    assert!(!edit_out.warnings.is_empty(), "expected warning listing failed sheet `r1`");
}

#[test]
fn analysis_info_and_unfreeze_emit_link_conflict_warnings() {
    // 1. Trigger 1: `analysis.updateParams` expands linked descriptive result into manual `999`.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "src", "kind": "column", "cols": 2, "rows": 3 }));
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({
            "sheet_id": "src",
            "edits": [
                { "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }, { "row": 2, "col": 0, "value": 30.0 },
                { "row": 0, "col": 1, "value": 40.0 }, { "row": 1, "col": 1, "value": 50.0 }, { "row": 2, "col": 1, "value": 60.0 }
            ]
        }),
    );
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({ "sheet_id": "res-desc", "source_sheet_id": "src", "kind": "descriptive_stats", "selected_data_sets": [0] }),
    );
    ok_cmd(
        &mut s,
        "sheet.extractResultTab",
        json!({ "result_sheet_id": "res-desc", "tab_id": "desc-summary", "sheet_id": "ext-1", "archetype": "column" }),
    );
    let rows = ds(&s, "ext-1").archetype.row_count();
    ok_cmd(&mut s, "table.paste", json!({ "sheet_id": "ext-1", "text": "999\n", "start_row": 0, "start_col": 1 }));
    assert_eq!(rows, ds(&s, "ext-1").archetype.row_count());

    let upd = ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-desc", "selected_data_sets": [0, 1] }));
    assert!(
        upd.warnings.iter().any(|w| w.contains("Conflict") || w.contains("blocked") || w.contains("overwrite")),
        "analysis.updateParams must surface link conflict warning, got {:?}",
        upd.warnings
    );

    // 2. Trigger 2: Freezing target sheet defers conflict; `sheet.unfreeze` emits conflict warning.
    let mut s2 = Session::new();
    ok_cmd(&mut s2, "sheet.createData", json!({ "sheet_id": "src", "kind": "column", "cols": 2, "rows": 3 }));
    ok_cmd(
        &mut s2,
        "table.setCells",
        json!({
            "sheet_id": "src",
            "edits": [
                { "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }, { "row": 2, "col": 0, "value": 30.0 },
                { "row": 0, "col": 1, "value": 40.0 }, { "row": 1, "col": 1, "value": 50.0 }, { "row": 2, "col": 1, "value": 60.0 }
            ]
        }),
    );
    ok_cmd(
        &mut s2,
        "analysis.run",
        json!({ "sheet_id": "res-desc", "source_sheet_id": "src", "kind": "descriptive_stats", "selected_data_sets": [0] }),
    );
    ok_cmd(
        &mut s2,
        "sheet.extractResultTab",
        json!({ "result_sheet_id": "res-desc", "tab_id": "desc-summary", "sheet_id": "ext-2", "archetype": "column" }),
    );
    ok_cmd(&mut s2, "table.paste", json!({ "sheet_id": "ext-2", "text": "999\n", "start_row": 0, "start_col": 1 }));
    ok_cmd(&mut s2, "sheet.freeze", json!({ "sheet_id": "ext-2" }));
    ok_cmd(&mut s2, "analysis.updateParams", json!({ "sheet_id": "res-desc", "selected_data_sets": [0, 1] }));
    let unf = ok_cmd(&mut s2, "sheet.unfreeze", json!({ "sheet_id": "ext-2" }));
    assert!(
        unf.warnings.iter().any(|w| w.contains("Conflict") || w.contains("blocked") || w.contains("overwrite")),
        "sheet.unfreeze must surface link conflict warning, got {:?}",
        unf.warnings
    );

    // 3. Trigger 3: `info.setConstant` changing a linked calculated selector emits link conflict warning.
    let mut doc3 = ProjectDocument::new("CB-149 Info").unwrap();
    doc3.add_info_sheet(InfoSheet::new_preseeded("info-1", "Params").unwrap()).unwrap();
    let mut mv_src_ds = DataSheet::new("mv-src", "MV Source", TableArchetype::MultipleVariables(MultipleVariablesTable::new(1, 3).unwrap())).unwrap();
    mv_src_ds.info_sheet_id = Some(SheetId::new("info-1"));
    if let TableArchetype::MultipleVariables(ref mut mv) = mv_src_ds.archetype {
        mv.variables[0].title = String::from("Val");
    }
    doc3.add_data_sheet(mv_src_ds).unwrap();
    let mut s3 = Session::from_document(doc3);
    ok_cmd(&mut s3, "info.setConstant", json!({ "sheet_id": "info-1", "name": "limit", "value": 20.0 }));
    ok_cmd(
        &mut s3,
        "table.setCells",
        json!({
            "sheet_id": "mv-src",
            "edits": [
                { "row": 0, "col": 0, "value": 10.0 },
                { "row": 1, "col": 0, "value": 20.0 },
                { "row": 2, "col": 0, "value": 30.0 }
            ]
        }),
    );
    ok_cmd(&mut s3, "table.setCalculatedVariable", json!({ "sheet_id": "mv-src", "title": "Keep", "formula": "= if(Val <= limit, 1, 0)" }));
    ok_cmd(&mut s3, "sheet.createData", json!({ "sheet_id": "dst-flt", "kind": "column", "cols": 1, "rows": 3 }));
    ok_cmd(
        &mut s3,
        "table.pasteLink",
        json!({
            "source_sheet_id": "mv-src",
            "target_sheet_id": "dst-flt",
            "filter": { "row_match": { "column": 1, "equals": "1", "drop_column": true } }
        }),
    );
    ok_cmd(&mut s3, "table.setCell", json!({ "sheet_id": "dst-flt", "row": 2, "col": 0, "value": 999.0 }));
    let info_out = ok_cmd(&mut s3, "info.setConstant", json!({ "sheet_id": "info-1", "name": "limit", "value": 30.0 }));
    assert!(
        info_out.warnings.iter().any(|w| w.contains("Conflict") || w.contains("blocked") || w.contains("overwrite")),
        "info.setConstant must surface link conflict warning, got {:?}",
        info_out.warnings
    );
    assert_eq!(cell_num(&s3, "dst-flt", 2, 0, 0), Some(999.0));
}

#[test]
fn missing_csv_and_blocked_refresh_isolate_independent_branches_and_propagate_staleness() {
    // 1. CB-153: one missing source CSV keeps cached values & marks [Unavailable] while independent links & analyses still refresh.
    let dir = TempDir::new("cb-153-166");
    let csv_missing = dir.child("missing.csv");
    let csv_healthy = dir.child("healthy.csv");
    let csv_blocked = dir.child("blocked.csv");
    fs::write(&csv_missing, "Val\n10\n30\n").unwrap();
    fs::write(&csv_healthy, "Val\n10\n30\n").unwrap();

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "t-miss", "kind": "column", "cols": 1, "rows": 1 }));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "t-miss", "path": csv_missing.to_str().unwrap(), "archetype": "column", "link": true, "replace": true }),
    );
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "t-ok", "kind": "column", "cols": 1, "rows": 1 }));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "t-ok", "path": csv_healthy.to_str().unwrap(), "archetype": "column", "link": true, "replace": true }),
    );
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r-miss", "source_sheet_id": "t-miss", "kind": "descriptive_stats" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r-ok", "source_sheet_id": "t-ok", "kind": "descriptive_stats" }));
    approx_eq(scalar(&s, "r-miss", "Mean"), 20.0, 1e-10, "initial missing mean");
    approx_eq(scalar(&s, "r-ok", "Mean"), 20.0, 1e-10, "initial healthy mean");

    fs::remove_file(&csv_missing).unwrap();
    fs::write(&csv_healthy, "Val\n100\n300\n").unwrap();

    let rec1 = ok_cmd(&mut s, "project.recalculate", json!({}));
    assert_eq!(rec1.payload["refreshed_links"], 1);
    assert!(rec1.warnings.iter().any(|w| w.contains("failed reading linked file")), "warnings: {:?}", rec1.warnings);
    assert!(ds(&s, "t-miss").linked_regions[0].provenance_summary.starts_with("[Unavailable] "));
    assert_eq!(rs(&s, "r-miss").status, ResultStatus::Dirty);
    let cached_miss_mean = rs(&s, "r-miss").scalars.iter().find(|e| e.key == "Mean" && e.data_set_index == Some(0)).unwrap().value;
    approx_eq(cached_miss_mean, 20.0, 1e-10, "preserved missing mean");
    assert_eq!(rs(&s, "r-ok").status, ResultStatus::UpToDate);
    approx_eq(scalar(&s, "r-ok", "Mean"), 200.0, 1e-10, "refreshed healthy mean");

    // 2. CB-166: ExpansionConflict on t1 propagates [Stale] / Dirty to internal link t2 and result r2, then recovers cleanly once cleared.
    fs::write(&csv_blocked, "X,Y\n10,1\n30,2\n").unwrap();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "t1", "kind": "column", "cols": 2, "rows": 1 }));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "t1", "path": csv_blocked.to_str().unwrap(), "archetype": "column", "link": true, "replace": true }),
    );
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "t2", "kind": "column", "cols": 1, "rows": 2 }));
    ok_cmd(
        &mut s,
        "table.pasteLink",
        json!({
            "target_sheet_id": "t2",
            "source_sheet_id": "t1",
            "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 1, "col": 0 } }
        }),
    );
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r2", "source_sheet_id": "t2", "kind": "descriptive_stats" }));
    approx_eq(scalar(&s, "r2", "Mean"), 20.0, 1e-10, "initial downstream mean");
    assert_eq!(rs(&s, "r2").status, ResultStatus::UpToDate);

    // Manual sentinel `1000` at row 2 col 1 blocks t1's 3rd row expansion.
    ok_cmd(&mut s, "table.paste", json!({ "sheet_id": "t1", "text": "1000\n", "start_row": 2, "start_col": 1 }));
    fs::write(&csv_blocked, "X,Y\n100,1\n300,2\n500,3\n").unwrap();

    let rec2 = ok_cmd(&mut s, "project.recalculate", json!({}));
    assert!(ds(&s, "t1").linked_regions[0].provenance_summary.starts_with("[Conflict] "));
    assert!(ds(&s, "t2").linked_regions[0].provenance_summary.starts_with("[Stale] "));
    assert_eq!(rs(&s, "r2").status, ResultStatus::Dirty);
    let cached_r2_mean = rs(&s, "r2").scalars.iter().find(|e| e.key == "Mean" && e.data_set_index == Some(0)).unwrap().value;
    approx_eq(cached_r2_mean, 20.0, 1e-10, "stale downstream cached mean");
    assert!(rec2.warnings.iter().any(|w| w.contains("t2") || w.contains("Conflict")), "warnings: {:?}", rec2.warnings);

    // Clear the manual blocker and verify both links & downstream result recover to UpToDate (mean = 300).
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "t1", "row": 2, "col": 1, "value": null }));
    let rec3 = ok_cmd(&mut s, "project.recalculate", json!({}));
    assert_eq!(rs(&s, "r2").status, ResultStatus::UpToDate);
    assert!(!ds(&s, "t1").linked_regions[0].provenance_summary.starts_with("[Conflict] "));
    assert!(!ds(&s, "t2").linked_regions[0].provenance_summary.starts_with("[Stale] "));
    assert!(rec3.payload["refreshed_links"].as_u64().unwrap() >= 2);
    approx_eq(scalar(&s, "r2", "Mean"), 200.0, 1e-10, "recovered downstream mean (100+300)/2");
}

#[test]
fn sparse_large_link_refresh_remains_linear_and_catches_unowned_collision() {
    // CB-167: 10,000-row sparse CSV link (last row missing trailing cell -> `owned_cells` populated) refreshes quickly and stays collision-safe.
    let dir = TempDir::new("cb-167-sparse");
    let sparse_path = dir.child("sparse.csv");
    let mut csv = String::from("A,B\n");
    for r in 0..9_999 {
        csv.push_str(&format!("{r},{r}\n"));
    }
    csv.push_str("9999\n");
    fs::write(&sparse_path, &csv).unwrap();

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "sp", "kind": "column", "cols": 2, "rows": 1 }));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "sp", "path": sparse_path.to_str().unwrap(), "archetype": "column", "link": true, "replace": true }),
    );
    assert!(ds(&s, "sp").linked_regions[0].owned_cells.is_some());

    let start = std::time::Instant::now();
    let rec = ok_cmd(&mut s, "project.recalculate", json!({}));
    assert!(start.elapsed() < std::time::Duration::from_secs(5), "sparse unchanged refresh took {:?}", start.elapsed());
    assert_eq!(rec.payload["refreshed_links"], 1);

    // Put a manual value into the unowned trailing slot (row 9999, col 1), then supply the missing value in CSV -> Conflict caught.
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "sp", "row": 9999, "col": 1, "value": 777.0 }));
    csv.pop(); // remove '\n'
    csv.push_str(",9999\n");
    fs::write(&sparse_path, &csv).unwrap();
    let rec_conflict = ok_cmd(&mut s, "project.recalculate", json!({}));
    assert!(ds(&s, "sp").linked_regions[0].provenance_summary.starts_with("[Conflict] "));
    assert!(rec_conflict.warnings.iter().any(|w| w.contains("populated")), "warnings: {:?}", rec_conflict.warnings);
    assert_eq!(cell_num(&s, "sp", 9999, 1, 0), Some(777.0));
}

/// `CB-1117`: the full sanitized recalculation honours a cancellation flag and leaves the document as it was.
#[test]
fn recalculate_all_cancellable_stops_and_leaves_document_untouched() {
    let mut session = session_with("Cancel Recalc", vec![col_sheet("d", "D", &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 7.0])])]);
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "r", "source_sheet_id": "d", "kind": "descriptive" }));
    let before = serde_json::to_value(session.document()).unwrap();
    let cancelled = std::sync::atomic::AtomicBool::new(true);
    let err = session.recalculate_all_with_report_cancellable(Some(&cancelled)).unwrap_err();
    assert_eq!(err.code, curvebook_doc::ErrorCode::Cancelled);
    assert_eq!(serde_json::to_value(session.document()).unwrap(), before);
    assert!(session.recalculate_all_with_report_cancellable(None).is_ok());
}

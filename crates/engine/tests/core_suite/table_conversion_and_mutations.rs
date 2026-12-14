#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Archetype conversion, calculated columns/variables, recoding, randomization, sampling, simulation, and table mutation tests.

use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BaselineKind, BaselineOperation, Cell, CellCoord, CellValue, CiBound, ColorChannelMapping, ConstantValue, DataSheet,
    DerivedColumnFormula, ExtractColumnRef, ExtractRoleBindings, GraphSheet, GraphSpec, HookSource, ImportFilterSpec, ImportLinkSpec,
    ImportPlacementSpec, InfoSheet, InternalLinkKind, LevelOrderKind, LevelOrderSpec, LinkSource, MultipleVariablesTable, MultivariateGraphEncoding,
    MultivariatePlotMode, NestedTable, NonlinearFitSpec, NormalizeAnchor, ParameterRule, ParameterScope, ProjectDocument, ResultCell, ResultSheet,
    ResultStatus, ResultTab, ResultTabKind, SheetCellRange, SheetId, SizeChannelMapping, SubcolumnMode, SurvivalAnalysisSpec, TableArchetype,
    TableKind, TransformAnalysisSpec, VariableColumn, VariableRole, VariableSource, XColumnMode, XyTable,
};
use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};
use curvebook_engine::{BatchCommandStep, Caller, ErrorCode, Session};
use curvebook_palette::PaletteId;
use serde_json::{Value, json};

use crate::common::{
    TempWorkspace, assert_bad_input, assert_bad_inputs, assert_err_cases, assert_err_code, col_sheet, ds, err_cmd, grouped_rep_sheet, gs, info,
    mv_sheet, ok_cmd, ok_typed, redo_cmd, rs, run_wire_as_typed, save_and_reopen, scalar, session_with, undo_cmd, xy_sheet,
};

fn mv_table<'a>(session: &'a Session, id: &str) -> &'a MultipleVariablesTable {
    let TableArchetype::MultipleVariables(mv) = &ds(session, id).archetype else { panic!("expected MultipleVariables") };
    mv
}

fn find_tab_metric(session: &Session, res_id: &str, metric_label: &str) -> Option<f64> {
    let tab = rs(session, res_id).tabs.first()?;
    let idx = tab.row_labels.iter().position(|lbl| lbl.eq_ignore_ascii_case(metric_label))?;
    tab.rows.get(idx)?.iter().find_map(ResultCell::as_f64)
}

fn seed_two_group_col(id: &str) -> DataSheet {
    col_sheet(id, "TwoGroup", &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.0]), ("Drug", &[15.2, 16.0, 14.8, 17.1, 15.9])])
}

fn seed_xy_grid(id: &str, title: &str, data_sets: usize, y_sub: SubcolumnMode, rows: usize) -> DataSheet {
    let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, y_sub, data_sets, rows).unwrap();
    let subs = y_sub.subcolumn_count();
    for r in 0..rows {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        for c in 0..data_sets {
            for s in 0..subs {
                xy.data_sets[c].cells[r][s] = Cell::number(((c + 1) * 10 + r) as f64 + s as f64 * 0.1);
            }
        }
    }
    DataSheet::new(id, title, TableArchetype::Xy(xy)).unwrap()
}

fn make_mv_calc_sheet(id: &str) -> DataSheet {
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

fn num_cells(vals: &[f64]) -> Vec<Cell> {
    vals.iter().map(|&v| Cell::number(v)).collect()
}

fn txt_cells(vals: &[&str]) -> Vec<Cell> {
    vals.iter().map(|&s| Cell::text(s)).collect()
}

// ---------------------------------------------------------------------------
// SelectAndTransform derived columns
// ---------------------------------------------------------------------------

#[test]
fn r63_engine_select_and_transform_derived_columns_update_params_and_dag() {
    let g = txt_cells(&["G1", "G1", "G1", "G2", "G2", "G2"]);
    let role = txt_cells(&["Ctrl", "Ctrl", "Trt", "Ctrl", "Trt", "Trt"]);
    let time = num_cells(&[1.0, 2.0, 3.0, 1.0, 2.0, 3.0]);
    let resp = num_cells(&[10.0, 20.0, 45.0, 100.0, 150.0, 250.0]);
    let mut session = session_with(
        "R6.3 SelectAndTransform",
        vec![mv_sheet("mv1", "Assay", &[], &[("Group", None, &g), ("Role", None, &role), ("Time", None, &time), ("Response", None, &resp)])],
    );

    ok_cmd(
        &mut session,
        "transform.run",
        json!({
            "sheet_id": "tr-sel", "source_sheet_id": "mv1", "kind": "select_and_transform",
            "target_archetype": "MultipleVariables", "filter_formula": "Time >= 2", "selected_data_sets": [0, 2, 3],
            "derived_columns": [
                { "title": "CtrlMean", "formula": "mean(Response) FILTER (WHERE Role == \"Ctrl\") OVER (PARTITION BY Group)" },
                { "title": "RollSum", "formula": "sum(Response) OVER (PARTITION BY Group ORDER BY Time ROWS BETWEEN 1 PRECEDING AND CURRENT ROW)" },
                { "title": "GroupSdTrt", "formula": "stdevif(Response, Role == \"Trt\") OVER (PARTITION BY Group)" }
            ]
        }),
    );

    let r = rs(&session, "tr-sel");
    assert_eq!(r.status, ResultStatus::UpToDate);
    assert!(matches!(
        r.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { target_archetype: TableKind::MultipleVariables, ref derived_columns, .. })
            if derived_columns.len() == 3
    ));
    let TableArchetype::MultipleVariables(out_mv) = &r.analyzable_data.as_ref().unwrap().archetype else { panic!("expected MV") };
    assert_eq!((out_mv.row_count(), out_mv.variables.len()), (4, 6));
    assert_eq!(
        (out_mv.variables[3].title.as_str(), out_mv.variables[4].title.as_str(), out_mv.variables[5].title.as_str()),
        ("CtrlMean", "RollSum", "GroupSdTrt")
    );
    // Time >= 2 retains 4 rows: (G1,Ctrl,2,20), (G1,Trt,3,45), (G2,Trt,2,150), (G2,Trt,3,250)
    // G1 has Ctrl=[20] -> CtrlMean=20.0; G2 has no Ctrl with Time>=2 -> Missing.
    assert!((out_mv.variables[3].cells[0].active_number().unwrap() - 20.0).abs() < 1e-12);
    assert!((out_mv.variables[3].cells[1].active_number().unwrap() - 20.0).abs() < 1e-12);
    assert!(out_mv.variables[3].cells[2].is_empty());
    // RollSum in G1: row 0 = 20, row 1 = 20+45=65; in G2: row 2 = 150, row 3 = 150+250=400.
    for (idx, exp) in [(0, 20.0), (1, 65.0), (2, 150.0), (3, 400.0)] {
        assert!((out_mv.variables[4].cells[idx].active_number().unwrap() - exp).abs() < 1e-12);
    }
    // GroupSdTrt in G2 (150, 250 -> sd = sqrt(5000)); G1 has only 1 Trt -> Missing.
    assert!(out_mv.variables[5].cells[0].is_empty());
    assert!((out_mv.variables[5].cells[2].active_number().unwrap() - 5000.0_f64.sqrt()).abs() < 1e-10);

    let report = generate_methods_report(session.document(), &SheetId::new("tr-sel"), ReportFormat::PlainText).unwrap();
    assert!(report.contains("CtrlMean") && report.contains("RollSum") && report.contains("GroupSdTrt"));

    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "mv1", "row": 2, "col": 3, "value": 80.0 }));
    let TableArchetype::MultipleVariables(mv_after) = &rs(&session, "tr-sel").analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected MV")
    };
    assert!((mv_after.variables[4].cells[1].active_number().unwrap() - 100.0).abs() < 1e-12);

    ok_cmd(
        &mut session,
        "analysis.updateParams",
        json!({
            "sheet_id": "tr-sel", "selected_data_sets": [2],
            "params": {
                "filter_formula": null, "target_archetype": "Xy",
                "derived_columns": [
                    "Centered = center(Response) OVER (PARTITION BY Group)",
                    "RankInGroup = rank(Response) OVER (PARTITION BY Group ORDER BY Response DESC)"
                ]
            }
        }),
    );
    let r_upd = rs(&session, "tr-sel");
    assert_eq!(r_upd.status, ResultStatus::UpToDate);
    assert_eq!(
        r_upd.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            filter_formula: None,
            target_archetype: TableKind::Xy,
            derived_columns: vec![
                DerivedColumnFormula::new("Centered", "center(Response) OVER (PARTITION BY Group)"),
                DerivedColumnFormula::new("RankInGroup", "rank(Response) OVER (PARTITION BY Group ORDER BY Response DESC)"),
            ],
            complete_rows_only: false,
            subject_column: None,
            row_title_column: None,
            contingency_count_column: None,
            include_variable_name_prefixes: false,
            roles: None,
        })
    );
    let TableArchetype::Xy(out_xy) = &r_upd.analyzable_data.as_ref().unwrap().archetype else { panic!("expected Xy") };
    assert_eq!(
        (out_xy.x_title.as_str(), out_xy.data_sets.len(), out_xy.data_sets[0].title.as_str(), out_xy.data_sets[1].title.as_str(), out_xy.row_count()),
        ("Time", 2, "Centered", "RankInGroup", 6)
    );

    assert!(
        session
            .execute("transform.run", json!({ "source_sheet_id": "mv1", "kind": "select_and_transform", "derived_columns": ["NoEqualsSign"] }))
            .is_err()
    );
}

// ---------------------------------------------------------------------------
// Recode levels regressions
// ---------------------------------------------------------------------------

#[test]
fn rv56_recode_levels_updates_variable_explicit_order_and_graph_overrides_with_dedup() {
    let mut doc = ProjectDocument::new("RV-56 Recode Order").unwrap();
    let mut d1 = mv_sheet(
        "mv-1",
        "Study",
        &[],
        &[
            ("Arm", Some(VariableRole::Categorical), &txt_cells(&["ctrl", "drugA", "veh", "drugB"])),
            ("Response", None, &num_cells(&[10.0, 25.0, 11.0, 30.0])),
            ("Cohort", Some(VariableRole::Categorical), &txt_cells(&["c1", "c2", "c1", "c2"])),
        ],
    );
    if let TableArchetype::MultipleVariables(ref mut mv) = d1.archetype {
        mv.variables[0].level_order =
            LevelOrderSpec { order: LevelOrderKind::Explicit(vec!["ctrl".into(), "drugA".into(), "veh".into(), "drugB".into()]), reversed: false };
    }
    let mut gspec = GraphSpec::default_for_data_sheet(&d1);
    gspec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Categorical {
            column: 2,
            palette: PaletteId::OkabeIto,
            level_order_override: Some(LevelOrderSpec { order: LevelOrderKind::Explicit(vec!["c2".into(), "c1".into()]), reversed: false }),
        },
        size: SizeChannelMapping::Constant { radius_pt: 5.0 },
        label_column: None,
        x_level_order_override: Some(LevelOrderSpec {
            order: LevelOrderKind::Explicit(vec!["veh".into(), "drugB".into(), "ctrl".into(), "drugA".into()]),
            reversed: false,
        }),
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    doc.add_data_sheet(d1).unwrap();
    doc.add_graph_sheet(GraphSheet {
        id: SheetId::new("g-mv"),
        title: "MV Plot".into(),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();

    let d2 = mv_sheet(
        "mv-2",
        "Other Study",
        &[],
        &[("A", Some(VariableRole::Categorical), &txt_cells(&["ctrl", "drugA"])), ("B", None, &num_cells(&[1.0, 2.0]))],
    );
    let mut gspec2 = GraphSpec::default_for_data_sheet(&d2);
    if let Some(enc2) = &mut gspec2.multivariate {
        enc2.x_level_order_override = Some(LevelOrderSpec { order: LevelOrderKind::Explicit(vec!["ctrl".into(), "drugA".into()]), reversed: false });
    }
    doc.add_data_sheet(d2).unwrap();
    doc.add_graph_sheet(GraphSheet {
        id: SheetId::new("g-other"),
        title: "Other Plot".into(),
        initialized: true,
        spec: gspec2,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();

    let mut session = Session::from_document(doc);
    ok_cmd(
        &mut session,
        "table.recodeLevels",
        json!({ "sheet_id": "mv-1", "col": 0, "mappings": [{ "from": "ctrl", "to": "control" }, { "from": "veh", "to": "control" }] }),
    );
    let mv_after = mv_table(&session, "mv-1");
    assert_eq!(mv_after.variables[0].level_order.order, LevelOrderKind::Explicit(vec!["control".into(), "drugA".into(), "drugB".into()]));
    assert_eq!(mv_after.variables[0].ordered_levels().into_iter().map(|s| s.level).collect::<Vec<_>>(), vec!["control", "drugA", "drugB"]);
    assert_eq!(
        gs(&session, "g-mv").spec.multivariate.as_ref().unwrap().x_level_order_override.as_ref().unwrap().order,
        LevelOrderKind::Explicit(vec!["control".into(), "drugB".into(), "drugA".into()])
    );

    ok_cmd(&mut session, "table.recodeLevels", json!({ "sheet_id": "mv-1", "col": 2, "mappings": [{ "from": "c2", "to": "CohortTwo" }] }));
    let ColorChannelMapping::Categorical { level_order_override: Some(color_ov), .. } =
        &gs(&session, "g-mv").spec.multivariate.as_ref().unwrap().color
    else {
        panic!("expected categorical override")
    };
    assert_eq!(color_ov.order, LevelOrderKind::Explicit(vec!["CohortTwo".into(), "c1".into()]));
    assert_eq!(
        gs(&session, "g-other").spec.multivariate.as_ref().unwrap().x_level_order_override.as_ref().unwrap().order,
        LevelOrderKind::Explicit(vec!["ctrl".into(), "drugA".into()])
    );
}

#[test]
fn rv57_recode_levels_refreshes_inferred_continuous_role_to_categorical() {
    let mut session = Session::new();
    run_wire_as_typed(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "mv-num", "kind": "multiple_variables", "cols": 2, "rows": 3, "auto_graph": false })),
            ("table.setCells", json!({ "sheet_id": "mv-num", "rows": [[1.0, 1.0], [2.0, 2.0], [3.0, 3.0]] })),
            ("table.setVariableRole", json!({ "sheet_id": "mv-num", "col": 1, "role": "label" })),
        ],
    );
    let mv_roles = |s: &Session| {
        let mv = mv_table(s, "mv-num");
        ((mv.variables[0].role, mv.variables[0].role_inferred), (mv.variables[1].role, mv.variables[1].role_inferred))
    };
    assert_eq!(mv_roles(&session), ((VariableRole::Continuous, true), (VariableRole::Label, false)));

    run_wire_as_typed(
        &mut session,
        &[
            (
                "table.recodeLevels",
                json!({ "sheet_id": "mv-num", "col": 0, "mappings": [{ "from": "1", "to": "Placebo" }, { "from": "2", "to": "LowDose" }, { "from": "3", "to": "HighDose" }] }),
            ),
            ("table.recodeLevels", json!({ "sheet_id": "mv-num", "col": 1, "mappings": [{ "from": "1", "to": "Subject-1" }] })),
        ],
    );
    assert_eq!(mv_roles(&session), ((VariableRole::Categorical, true), (VariableRole::Label, false)));
    assert_eq!(
        mv_table(&session, "mv-num").variables[0].ordered_levels().into_iter().map(|s| s.level).collect::<Vec<_>>(),
        vec!["Placebo", "LowDose", "HighDose"]
    );
}

// ---------------------------------------------------------------------------
// Randomization, sampling, and distribution simulation
// ---------------------------------------------------------------------------

#[test]
fn table_randomize_groups_arrives_constants_and_undo_redo() {
    let mut session = Session::new();
    let params = json!({ "sheet_id": "rand-cb", "title": "Preclinical Cohort", "groups": [{ "label": "HighDose", "weight": 2 }, { "label": "LowDose", "weight": 1 }, "Vehicle"], "subject_count": 12, "scheme": "complete_balanced", "seed": 4242 });
    let out1 = ok_cmd(&mut session, "table.randomizeGroups", params.clone());
    assert!(out1.mutated && out1.payload["subject_count"] == 12);
    let info1_id = out1.payload["info_sheet_id"].as_str().unwrap().to_owned();
    assert_eq!(
        (
            &out1.payload["arrive_constants"]["randomization.method"],
            &out1.payload["arrive_constants"]["randomization.allocation_ratio"],
            &out1.payload["arrive_constants"]["randomization.seed"]
        ),
        (&json!("complete_balanced"), &json!("2:1:1"), &json!("4242"))
    );

    let d1 = ds(&session, "rand-cb");
    assert_eq!(
        (d1.kind(), d1.archetype.row_count(), d1.info_sheet_id.as_ref().map(SheetId::as_str)),
        (TableKind::MultipleVariables, 12, Some(info1_id.as_str()))
    );
    assert_eq!(
        info(&session, &info1_id).get_constant("randomization.allocation_ratio").map(|c| &c.value),
        Some(&ConstantValue::Text("2:1:1".into()))
    );

    let mut session_b = Session::new();
    ok_cmd(&mut session_b, "table.randomizeGroups", params);
    assert_eq!(ds(&session, "rand-cb").archetype, ds(&session_b, "rand-cb").archetype);

    ok_typed(&mut session, undo_cmd());
    assert!(session.document().data_sheet(&SheetId::new("rand-cb")).is_none() && session.document().info_sheet(&SheetId::new(&info1_id)).is_none());
    ok_typed(&mut session, redo_cmd());
    assert_eq!(info(&session, &info1_id).get_constant("randomization.seed").map(|c| &c.value), Some(&ConstantValue::Text("4242".into())));

    let out2 = ok_cmd(
        &mut session,
        "table.randomizeGroups",
        json!({ "sheet_id": "rand-pb", "groups": ["Vehicle", "Drug"], "subject_ids": ["M-01", "M-02", "M-03", "M-04", "M-05", "M-06"], "scheme": "permuted_block", "block_sizes": [2, 4], "seed": 99, "info_sheet_id": &info1_id }),
    );
    assert_eq!(
        (&out2.payload["arrive_constants"]["randomization.method"], &out2.payload["arrive_constants"]["randomization.block_sizes"]),
        (&json!("permuted_block"), &json!("2, 4"))
    );
    assert_eq!(info(&session, &info1_id).get_constant("randomization.total_subjects").map(|c| &c.value), Some(&ConstantValue::Text("6".into())));
    ok_typed(&mut session, undo_cmd());
    assert_eq!(info(&session, &info1_id).get_constant("randomization.total_subjects").map(|c| &c.value), Some(&ConstantValue::Text("12".into())));
}

#[test]
fn table_random_sample_rows_stratified_provenance_and_undo_redo() {
    let mut doc = ProjectDocument::new("Sampling").unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-main", "Study Info").unwrap()).unwrap();
    let strata: Vec<Cell> = (0..12).map(|r| Cell::text(if r < 8 { "A" } else { "B" })).collect();
    let resps: Vec<Cell> = (1..=12).map(|r| Cell::number(r as f64)).collect();
    let mut src = mv_sheet(
        "mv-src",
        "Source Cohort",
        &[],
        &[("Stratum", Some(VariableRole::Categorical), &strata), ("Response", Some(VariableRole::Continuous), &resps)],
    );
    src.info_sheet_id = Some(SheetId::new("info-main"));
    doc.add_data_sheet(src).unwrap();

    let mut session = Session::from_document(doc);
    let out = ok_cmd(
        &mut session,
        "table.randomSampleRows",
        json!({ "source_sheet_id": "mv-src", "sample_size": 6, "seed": 777, "stratify_column": 0, "proportional_allocation": true, "sheet_id": "mv-sample" }),
    );
    assert_eq!((&out.payload["row_count"], &out.payload["info_sheet_id"]), (&json!(6), &json!("info-main")));

    let smv = mv_table(&session, "mv-sample");
    assert_eq!(
        (
            smv.variables[0].cells.iter().filter(|c| c.active_text() == Some("A")).count(),
            smv.variables[0].cells.iter().filter(|c| c.active_text() == Some("B")).count()
        ),
        (4, 2)
    );
    assert_eq!(info(&session, "info-main").get_constant("sample.seed").map(|c| &c.value), Some(&ConstantValue::Text("777".into())));
    assert_eq!(info(&session, "info-main").get_constant("sample.sample_size").map(|c| &c.value), Some(&ConstantValue::Text("6".into())));

    ok_typed(&mut session, undo_cmd());
    assert!(session.document().data_sheet(&SheetId::new("mv-sample")).is_none() && info(&session, "info-main").get_constant("sample.seed").is_none());
    ok_typed(&mut session, redo_cmd());
    assert!(session.document().data_sheet(&SheetId::new("mv-sample")).is_some());
}

#[test]
fn table_simulate_distributions_all_six_and_undo_redo() {
    let mut session = Session::new();
    let out_col = ok_cmd(
        &mut session,
        "table.simulateDistributions",
        json!({
            "sheet_id": "sim-col", "title": "Six Parametric Variates", "n_rows": 25, "seed": 123, "use_multiple_variables": false,
            "columns": [
                { "name": "Unif", "distribution": "uniform", "min": -2.0, "max": 4.0 },
                { "name": "Gauss", "distribution": "gaussian", "mean": 10.0, "sd": 2.0 },
                { "name": "LogN", "distribution": "log_normal", "mean_log": 0.0, "sd_log": 0.5 },
                { "name": "Binom", "distribution": "binomial", "trials": 10, "p": 0.4 },
                { "name": "Pois", "distribution": "poisson", "lambda": 3.5 },
                { "name": "Exp", "distribution": "exponential", "rate": 0.5 }
            ]
        }),
    );
    assert_eq!((&out_col.payload["n_rows"], &out_col.payload["n_cols"]), (&json!(25), &json!(6)));
    let TableArchetype::Column(ref col_tbl) = ds(&session, "sim-col").archetype else { panic!("expected Column") };
    assert_eq!(col_tbl.data_sets.len(), 6);
    assert!(col_tbl.active_column_values(0).iter().all(|&v| (-2.0..=4.0).contains(&v)));
    assert!(col_tbl.active_column_values(2).iter().all(|&v| v > 0.0));
    assert!(col_tbl.active_column_values(3).iter().all(|&v| (0.0..=10.0).contains(&v) && v.fract() == 0.0));
    assert!(col_tbl.active_column_values(4).iter().all(|&v| v >= 0.0 && v.fract() == 0.0));
    assert!(col_tbl.active_column_values(5).iter().all(|&v| v >= 0.0));

    let out_mv = ok_cmd(
        &mut session,
        "table.simulateDistributions",
        json!({ "sheet_id": "sim-mv", "n_rows": 10, "seed": 456, "use_multiple_variables": true, "columns": [{ "name": "X", "distribution": { "kind": "gaussian", "mean": 0.0, "sd": 1.0 } }, { "name": "Count", "distribution": { "Poisson": { "lambda": 2.0 } } }] }),
    );
    assert_eq!((&out_mv.payload["use_multiple_variables"], ds(&session, "sim-mv").kind()), (&json!(true), TableKind::MultipleVariables));
    ok_typed(&mut session, undo_cmd());
    assert!(session.document().data_sheet(&SheetId::new("sim-mv")).is_none());
    ok_typed(&mut session, redo_cmd());
    assert!(session.document().data_sheet(&SheetId::new("sim-mv")).is_some());
}

// ---------------------------------------------------------------------------
// Calculated columns, cycle guards, contingency conversion, nested & batch
// ---------------------------------------------------------------------------

#[test]
fn calculated_column_rejects_manual_cell_edits_clear_and_paste() {
    let mut session = session_with("Calc Guards", vec![make_mv_calc_sheet("mv-calc")]);
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-calc", "col": 2, "formula": "=A + B" }));
    assert_eq!(mv_table(&session, "mv-calc").variables[2].cells[0].active_number(), Some(11.0));

    assert_err_cases(
        &mut session,
        &[
            ("table.setCell", json!({ "sheet_id": "mv-calc", "row": 0, "col": 2, "value": 999.0 }), ErrorCode::Conflict),
            (
                "table.setCells",
                json!({ "sheet_id": "mv-calc", "edits": [{ "row": 0, "col": 0, "value": 99.0 }, { "row": 0, "col": 2, "value": 777.0 }] }),
                ErrorCode::Conflict,
            ),
            ("table.clearCells", json!({ "sheet_id": "mv-calc", "row": 1, "col": 2 }), ErrorCode::Conflict),
            ("table.clearCells", json!({ "sheet_id": "mv-calc", "row_start": 0, "row_end": 1, "col_start": 1, "col_end": 2 }), ErrorCode::Conflict),
            ("table.paste", json!({ "sheet_id": "mv-calc", "start_row": 0, "start_col": 1, "text": "50\t60\n70\t80" }), ErrorCode::Conflict),
            ("table.paste", json!({ "sheet_id": "mv-calc", "start_row": 0, "start_col": 1, "rows": [[50.0, 60.0]] }), ErrorCode::Conflict),
        ],
    );
    let mv = mv_table(&session, "mv-calc");
    assert_eq!(
        (mv.variables[0].cells[0].active_number(), mv.variables[1].cells[0].active_number(), mv.variables[2].cells[0].active_number()),
        (Some(1.0), Some(10.0), Some(11.0))
    );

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

    ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "mv-calc", "all": true }));
    let mv = mv_table(&session, "mv-calc");
    assert!(matches!(mv.variables[2].source, VariableSource::Calculated { .. }) && matches!(mv.variables[0].cells[0].value, CellValue::Empty));
}

#[test]
fn calculated_variable_cycle_guard_runs_before_mutation() {
    let mut session = session_with("Cycle Guard", vec![make_mv_calc_sheet("mv-cyc")]);
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-cyc", "col": 1, "formula": "=A * 2" }));
    for params in [
        json!({ "sheet_id": "mv-cyc", "col": 2, "formula": "=C + 1" }),
        json!({ "sheet_id": "mv-cyc", "title": "LoopCol", "formula": "=LoopCol + 1" }),
        json!({ "sheet_id": "mv-cyc", "col": 0, "formula": "=B + 1" }),
        json!({ "sheet_id": "mv-cyc", "col": 1, "formula": "=B + A" }),
    ] {
        assert_err_code(&mut session, "table.setCalculatedVariable", params, ErrorCode::CycleDetected);
    }
    let mv = mv_table(&session, "mv-cyc");
    assert_eq!((mv.variables.len(), mv.variables[0].cells[0].active_number(), mv.variables[1].cells[1].active_number()), (3, Some(1.0), Some(4.0)));
    assert!(matches!(mv.variables[0].source, VariableSource::Entered) && matches!(mv.variables[2].source, VariableSource::Entered));
    assert!(matches!(&mv.variables[1].source, VariableSource::Calculated { formula } if formula.trim_start_matches('=').trim() == "A * 2"));
}

#[test]
fn convert_archetype_supports_contingency() {
    let grp = grouped_rep_sheet("grp-1", "2x2 Counts", &["Exposed", "Unexposed"], &[("Case", &[&[18.0], &[6.0]]), ("Control", &[&[12.0], &[24.0]])]);
    let mut session = session_with("Convert Contingency", vec![grp]);
    ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "grp-1", "target_kind": "contingency" }));
    let TableArchetype::Contingency(cont) = &ds(&session, "grp-1").archetype else { panic!("expected Contingency") };
    assert_eq!(cont.row_titles, vec!["Exposed", "Unexposed"]);
    assert_eq!((cont.data_sets[0].cells[0][0].active_number(), cont.data_sets[1].cells[1][0].active_number()), (Some(18.0), Some(24.0)));
}

#[test]
fn da02_02_nested_subcolumn_count_uses_biological_units() {
    let make_nested = |id: &str, title: &str, bio: usize, rows: usize| {
        let mut nt = NestedTable::new(2, bio, rows).unwrap();
        for g in &mut nt.groups {
            for r in 0..rows {
                for s in 0..bio {
                    g.cells[r][s] = Cell::number((r * 100 + s) as f64);
                }
            }
        }
        DataSheet::new(id, title, TableArchetype::Nested(nt)).unwrap()
    };
    let mut session = session_with("DA-02-02 Nested", vec![make_nested("nest-tall", "Tall", 3, 12), make_nested("nest-wide", "Wide", 5, 2)]);

    ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "nest-tall", "all": true }));
    let tall_after = ds(&session, "nest-tall");
    for col in 0..2 {
        for row in 0..12 {
            for sub in 0..3 {
                assert!(tall_after.cell(CellCoord::new(row, col, sub)).unwrap().is_empty());
            }
        }
    }
    assert_bad_input(
        &mut session,
        "table.excludeCells",
        json!({ "sheet_id": "nest-tall", "range": { "start_row": 0, "end_row": 0, "start_col": 0, "end_col": 0, "start_subcol": 3, "end_subcol": 3 }, "excluded": true }),
    );

    ok_cmd(
        &mut session,
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "nest-wide", "coords": [{ "row": 1, "col": 0, "subcol": 4 }], "reason_tag": "outlier" }),
    );
    assert_eq!(
        ok_cmd(&mut session, "table.exclusionAuditReport", json!({ "sheet_id": "nest-wide" })).payload.get("total_excluded").and_then(Value::as_u64),
        Some(1)
    );

    ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "nest-wide", "all": true }));
    let wide_after = ds(&session, "nest-wide");
    for col in 0..2 {
        for row in 0..2 {
            for sub in 0..5 {
                assert!(wide_after.cell(CellCoord::new(row, col, sub)).unwrap().is_empty());
            }
        }
    }
}

#[test]
fn da02_03_atomic_batch_selection_save_open_and_undo_redo() {
    let tmp = TempWorkspace::new("da02-batch");
    let (save_path, save_path_2) = (tmp.workdir.join("project.curvebook"), tmp.workdir.join("project-2.curvebook"));
    let cancel = AtomicBool::new(false);

    let mut session = Session::new();
    run_wire_as_typed(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "s1", "title": "First", "kind": "column", "cols": 1, "rows": 2 })),
            ("sheet.createData", json!({ "sheet_id": "s2", "title": "Second", "kind": "column", "cols": 1, "rows": 2 })),
            ("sheet.rename", json!({ "sheet_id": "s2", "title": "Second v2" })),
            ("edit.undo", json!({})),
            ("project.save", json!({ "path": save_path.to_str().unwrap() })),
        ],
    );
    let (undo_before, redo_before) = (session.undo_depth(), session.redo_depth());
    assert!(!session.is_dirty() && undo_before > 0 && redo_before == 1);

    session.execute_batch_atomic(&[BatchCommandStep::new("sheet.select", json!({ "sheet_id": "s1" }))], Caller::Ui, &cancel).unwrap();
    assert_eq!(session.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("s1"));
    assert!(!session.is_dirty() && session.undo_depth() == undo_before && session.redo_depth() == redo_before);

    session
        .execute_batch_atomic(
            &[
                BatchCommandStep::new("sheet.rename", json!({ "sheet_id": "s1", "title": "First A" })),
                BatchCommandStep::new("sheet.rename", json!({ "sheet_id": "s1", "title": "First B" })),
                BatchCommandStep::new("project.save", json!({ "path": save_path.to_str().unwrap() })),
            ],
            Caller::Ui,
            &cancel,
        )
        .unwrap();
    assert!(!session.is_dirty() && session.undo_depth() == undo_before + 1 && session.redo_depth() == 0);

    ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": "s1", "title": "First Dirty" }));
    let dirty_undo = session.undo_depth();
    for path in [&save_path, &save_path_2] {
        session
            .execute_batch_atomic(&[BatchCommandStep::new("project.save", json!({ "path": path.to_str().unwrap() }))], Caller::Ui, &cancel)
            .unwrap();
        assert!(!session.is_dirty() && session.undo_depth() == dirty_undo && session.file_path().is_some());
    }
    session
        .execute_batch_atomic(
            &[
                BatchCommandStep::new("sheet.rename", json!({ "sheet_id": "s1", "title": "Unsaved Edit" })),
                BatchCommandStep::new("project.open", json!({ "path": save_path.to_str().unwrap() })),
            ],
            Caller::Ui,
            &cancel,
        )
        .unwrap();
    assert!(!session.is_dirty());

    session
        .execute_batch_atomic(
            &[
                BatchCommandStep::new("project.save", json!({ "path": save_path.to_str().unwrap() })),
                BatchCommandStep::new("sheet.rename", json!({ "sheet_id": "s1", "title": "After Save" })),
            ],
            Caller::Ui,
            &cancel,
        )
        .unwrap();
    assert!(session.is_dirty());

    let (doc_before_undo, undo_depth_pre) = (session.document().clone(), session.undo_depth());
    session.execute_batch_atomic(&[BatchCommandStep::new("edit.undo", json!({}))], Caller::Ui, &cancel).unwrap();
    assert_eq!((session.undo_depth(), session.redo_depth()), (undo_depth_pre - 1, 1));
    session.execute_batch_atomic(&[BatchCommandStep::new("edit.redo", json!({}))], Caller::Ui, &cancel).unwrap();
    assert_eq!((session.undo_depth(), session.redo_depth(), session.document()), (undo_depth_pre, 0, &doc_before_undo));
}

// ---------------------------------------------------------------------------
// MV default columns, archetype conversion remapping, and recoding
// ---------------------------------------------------------------------------

#[test]
fn audit_93_mv_default_columns_persisted_before_appending_calculated_var() {
    let doses = [-8.0, -7.0, -6.0, -5.0, -4.0, -8.0, -7.0, -6.0, -5.0, -4.0];
    let bio_g: Vec<Cell> = (0..10).map(|r| Cell::text(if r < 5 { "A" } else { "B" })).collect();
    let bio_d = num_cells(&doses);
    let bio_y: Vec<Cell> = doses
        .iter()
        .enumerate()
        .map(|(r, &d)| {
            Cell::number(if r < 5 { 10.0 + 90.0 / (1.0 + 10.0_f64.powf(-6.0 - d)) } else { 15.0 + 80.0 / (1.0 + 10.0_f64.powf(-5.5 - d)) })
        })
        .collect();
    let mv_bio =
        mv_sheet("mv-bio", "MV Bio", &[], &[("Group", Some(VariableRole::Categorical), &bio_g), ("Dose", None, &bio_d), ("Resp", None, &bio_y)]);

    let ca: Vec<Cell> = (1..=6).map(|i| Cell::number(i as f64)).collect();
    let cb: Vec<Cell> = (1..=6).map(|i| Cell::number(2.0 * (i as f64) + 1.0)).collect();
    let cc: Vec<Cell> = (0..6).map(|r| Cell::number(0.5 * ((r + 1) as f64) + (r % 2) as f64)).collect();
    let mv_cont = mv_sheet("mv-cont", "MV Cont", &[], &[("A", None, &ca), ("B", None, &cb), ("C", None, &cc)]);

    let km_a: Vec<Cell> = (0..8).map(|r| Cell::text(if r < 4 { "Placebo" } else { "Active" })).collect();
    let km_t: Vec<Cell> = (0..8).map(|r| Cell::number((r * 2 + 5) as f64)).collect();
    let km_s: Vec<Cell> = (0..8).map(|r| Cell::number(if r % 2 == 0 { 1.0 } else { 0.0 })).collect();
    let mv_km = mv_sheet(
        "mv-km",
        "MV KM",
        &[],
        &[("Arm", Some(VariableRole::Categorical), &km_a), ("FollowupTime", None, &km_t), ("EventStatus", None, &km_s)],
    );

    let all_cols: Vec<Vec<Cell>> = (0..4).map(|c| (0..6).map(|r| Cell::number(((r + 1) * (c + 1)) as f64)).collect()).collect();
    let mv_all = mv_sheet(
        "mv-all-cont",
        "MV All Cont",
        &[],
        &[("V0", None, &all_cols[0]), ("V1", None, &all_cols[1]), ("V2", None, &all_cols[2]), ("V3", None, &all_cols[3])],
    );

    let mut session = session_with("Audit #93", vec![mv_bio, mv_cont, mv_km, mv_all]);
    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "tg-mv", "source_sheet_id": "mv-bio", "kind": "unpaired_t" })),
            ("fit.run", json!({ "sheet_id": "nl-mv", "source_sheet_id": "mv-bio", "kind": "4pl" })),
            ("fit.run", json!({ "sheet_id": "lin-mv", "source_sheet_id": "mv-cont", "kind": "linear" })),
            ("stats.run", json!({ "sheet_id": "pca-mv", "source_sheet_id": "mv-cont", "kind": "pca" })),
            ("stats.run", json!({ "sheet_id": "km-mv", "source_sheet_id": "mv-km", "kind": "kaplan_meier" })),
        ],
    );
    assert!(
        matches!(rs(&session, "tg-mv").analysis.kind, AnalysisKind::TwoGroupComparison(ref tg) if tg.mv_group_column == Some(0) && tg.mv_response_column == Some(2))
    );
    assert!(
        matches!(rs(&session, "nl-mv").analysis.kind, AnalysisKind::NonlinearRegression(ref nl) if nl.mv_group_columns == vec![0] && nl.mv_x_columns == vec![1] && nl.mv_y_column == Some(2))
    );
    assert_eq!(
        (rs(&session, "lin-mv").analysis.selected_data_sets.as_slice(), rs(&session, "pca-mv").analysis.selected_data_sets.as_slice()),
        ([0, 2].as_slice(), [0, 1, 2].as_slice())
    );
    assert!(matches!(
        rs(&session, "km-mv").analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            mv_time_column: Some(1),
            mv_status_column: Some(2),
            mv_group_column: Some(0),
            ..
        })
    ));

    let (tg_before, nl_before, km_before) =
        (rs(&session, "tg-mv").scalars.clone(), rs(&session, "nl-mv").scalars.clone(), rs(&session, "km-mv").scalars.clone());
    let (lin_before, pca_before) = (scalar(&session, "lin-mv", "Slope"), rs(&session, "pca-mv").tabs[0].row_labels.len());
    assert!(!tg_before.is_empty());

    run_wire_as_typed(
        &mut session,
        &[
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-bio", "title": "Spike", "formula": "= [Resp] + 10000" })),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-cont", "title": "Spike", "formula": "= [C] + 10000" })),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-km", "title": "StatusAlt", "formula": "= 1 - [EventStatus]" })),
            (
                "analysis.run",
                json!({ "sheet_id": "pca-explicit-empty", "source_sheet_id": "mv-all-cont", "selected_data_sets": [], "kind": { "Multivariate": { "Pca": { "standardize": true, "parallel_analysis_seed": 7 } } } }),
            ),
            (
                "analysis.run",
                json!({ "sheet_id": "pca-mixed-explicit-empty", "source_sheet_id": "mv-bio", "selected_data_sets": [], "kind": { "Multivariate": { "Pca": { "standardize": true, "parallel_analysis_seed": 7 } } } }),
            ),
        ],
    );
    assert_eq!(
        (&rs(&session, "tg-mv").scalars, &rs(&session, "nl-mv").scalars, &rs(&session, "km-mv").scalars),
        (&tg_before, &nl_before, &km_before)
    );
    assert!((scalar(&session, "lin-mv", "Slope") - lin_before).abs() < 1e-12 && rs(&session, "pca-mv").tabs[0].row_labels.len() == pca_before);
    assert!(rs(&session, "pca-explicit-empty").analysis.selected_data_sets.is_empty());
    assert_eq!(rs(&session, "pca-mixed-explicit-empty").analysis.selected_data_sets, vec![1, 2]);
}

#[test]
fn audit_74_convert_archetype_remaps_dependents_and_handles_links() {
    let mut doc = ProjectDocument::new("Audit 74").unwrap();
    doc.add_data_sheet(xy_sheet("xy", "XY Source", "Conc", &[1.0, 2.0, 3.0, 4.0], &[("10", &[100.0, 110.0, 120.0, 130.0])])).unwrap();
    doc.add_data_sheet(col_sheet("up", "Upstream", &[("U", &[100.0, 110.0, 120.0, 130.0])])).unwrap();
    doc.add_data_sheet(col_sheet("copy", "Linked Copy", &[("C", &[])])).unwrap();
    doc.add_data_sheet(xy_sheet("xy2", "Downstream XY", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[20.0, 40.0, 60.0, 80.0])])).unwrap();

    let mut nl_hook = NonlinearFitSpec::new("custom");
    nl_hook.custom_dsl = Some("Y = K * A * X".into());
    nl_hook.parameter_rules = vec![
        ParameterRule { name: "K".into(), scope: ParameterScope::Local, initial_override: Some(1.0), lower_bound: None, upper_bound: None },
        ParameterRule {
            name: "A".into(),
            scope: ParameterScope::HookedConstant(HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("xy"), data_set_index: 0 }),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        },
    ];
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec::new("res-hook", "xy2", AnalysisKind::NonlinearRegression(Box::new(nl_hook))).unwrap()).unwrap(),
    )
    .unwrap();

    let mut session = Session::from_document(doc);
    run_wire_as_typed(
        &mut session,
        &[
            (
                "table.pasteLink",
                json!({ "source_sheet_id": "xy", "target_sheet_id": "copy", "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 3, "col": 0 } }, "start_row": 0, "start_col": 0 }),
            ),
            (
                "table.pasteLink",
                json!({ "source_sheet_id": "up", "target_sheet_id": "xy", "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 3, "col": 0 } }, "start_row": 0, "start_col": 0, "link_id": "in-up" }),
            ),
            ("stats.run", json!({ "sheet_id": "desc-explicit", "source_sheet_id": "xy", "kind": "descriptive_stats", "selected_data_sets": [0] })),
            ("stats.run", json!({ "sheet_id": "desc-all", "source_sheet_id": "xy", "kind": "descriptive_stats" })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy", "kind": "xy" })),
            ("table.convertArchetype", json!({ "sheet_id": "xy", "target_kind": "Column" })),
        ],
    );

    assert_eq!((ds(&session, "xy").linked_regions.len(), ds(&session, "xy").linked_regions[0].target_range.start.col), (1, 1));
    for rid in ["desc-explicit", "desc-all"] {
        assert_eq!((&rs(&session, rid).status, rs(&session, rid).analysis.selected_data_sets.as_slice()), (&ResultStatus::UpToDate, [1].as_slice()));
        assert!((find_tab_metric(&session, rid, "Median").unwrap() - 115.0).abs() < 1e-9);
    }
    assert_eq!(gs(&session, "g-xy").spec.series[0].data_set_index, 1);
    assert_eq!(rs(&session, "res-hook").status, ResultStatus::UpToDate);
    assert!((rs(&session, "res-hook").lookup_scalar("K", Some(0)).unwrap() - 2.0).abs() < 1e-6);

    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "up", "row": 0, "col": 0, "value": 500.0 }));
    assert_eq!(ds(&session, "copy").archetype.data_cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number), Some(500.0));

    let mut s2 = session_with(
        "Unmap",
        vec![
            col_sheet("up2", "Up2", &[("U", &[1.0, 2.0, 3.0])]),
            col_sheet("c2", "Two Cols", &[("A", &[1.0, 2.0, 3.0]), ("B", &[10.0, 11.0, 12.0])]),
        ],
    );
    run_wire_as_typed(
        &mut s2,
        &[
            (
                "table.pasteLink",
                json!({ "source_sheet_id": "up2", "target_sheet_id": "c2", "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 2, "col": 0 } }, "start_row": 0, "start_col": 0, "link_id": "in-col0" }),
            ),
            ("stats.run", json!({ "sheet_id": "d0", "source_sheet_id": "c2", "kind": "descriptive_stats", "selected_data_sets": [0] })),
        ],
    );
    let preview = ok_cmd(&mut s2, "table.convertArchetype", json!({ "sheet_id": "c2", "target_kind": "XY", "preview_only": true })).payload;
    assert!(preview["preview"]["lossy"] == json!(true) && preview["preview"]["warnings"].as_array().unwrap().len() >= 2);
    assert_bad_input(&mut s2, "table.convertArchetype", json!({ "sheet_id": "c2", "target_kind": "XY" }));
    ok_cmd(&mut s2, "table.convertArchetype", json!({ "sheet_id": "c2", "target_kind": "XY", "allow_lossy": true }));
    assert!(ds(&s2, "c2").linked_regions.is_empty() && matches!(rs(&s2, "d0").status, ResultStatus::Failed { .. }));
}

#[test]
fn audit_95_randomization_and_row_sample_use_dedicated_info_sheets() {
    let mut session = Session::new();
    let r1 = ok_cmd(&mut session, "table.randomizeGroups", json!({ "sheet_id": "rand-1", "subject_count": 4, "groups": [{ "label": "Ctrl", "weight": 1 }, { "label": "Trt", "weight": 1 }], "seed": 111 })).payload;
    let r2 = ok_cmd(&mut session, "table.randomizeGroups", json!({ "sheet_id": "rand-2", "subject_count": 6, "groups": [{ "label": "Ctrl", "weight": 1 }, { "label": "Trt", "weight": 2 }], "seed": 222 })).payload;
    let (i1, i2) = (r1["info_sheet_id"].as_str().unwrap(), r2["info_sheet_id"].as_str().unwrap());
    assert_ne!(i1, i2);
    assert_eq!(info(&session, i1).get_constant("randomization.seed").map(|c| &c.value), Some(&ConstantValue::Text("111".into())));
    assert_eq!(info(&session, i2).get_constant("randomization.seed").map(|c| &c.value), Some(&ConstantValue::Text("222".into())));

    for (src_id, auto_info, seed_a, seed_b) in [("src-mv", false, 10, 20), ("src-paired", true, 101, 202)] {
        ok_cmd(
            &mut session,
            "sheet.createData",
            json!({ "sheet_id": src_id, "kind": "multiple_variables", "rows": 8, "cols": 1, "auto_info": auto_info }),
        );
        for r in 0..8 {
            ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": src_id, "row": r, "col": 0, "value": (r + 1) as f64 }));
        }
        let s1 = ok_cmd(&mut session, "table.randomSampleRows", json!({ "source_sheet_id": src_id, "sample_size": 3, "seed": seed_a })).payload;
        let s2 = ok_cmd(&mut session, "table.randomSampleRows", json!({ "source_sheet_id": src_id, "sample_size": 4, "seed": seed_b })).payload;
        let (si1, si2) = (s1["info_sheet_id"].as_str().unwrap(), s2["info_sheet_id"].as_str().unwrap());
        assert!(si1 != si2 && si1 != i1);
        assert_eq!(info(&session, si1).get_constant("sample.seed").map(|c| &c.value), Some(&ConstantValue::Text(seed_a.to_string())));
        assert_eq!(info(&session, si2).get_constant("sample.seed").map(|c| &c.value), Some(&ConstantValue::Text(seed_b.to_string())));
    }
}

#[test]
fn audit_96_recode_levels_remaps_glm_and_cox_reference_levels() {
    let c0 = num_cells(&[2.0, 2.2, 1.8, 6.0, 6.1, 5.9, 10.0, 9.9, 10.1, 2.0]);
    let c1 = txt_cells(&["ctrl", "ctrl", "ctrl", "drugA", "drugA", "drugA", "drugB", "drugB", "drugB", "ctrl"]);
    let c2 = num_cells(&[5.0, 7.0, 9.0, 4.0, 6.0, 8.0, 2.0, 3.0, 5.0, 11.0]);
    let c3 = num_cells(&[1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0]);
    let mut session = session_with(
        "Audit 96",
        vec![mv_sheet(
            "mv",
            "Cohort",
            &[],
            &[("Outcome", None, &c0), ("Arm", Some(VariableRole::Categorical), &c1), ("Time", None, &c2), ("Status", None, &c3)],
        )],
    );

    run_wire_as_typed(
        &mut session,
        &[
            (
                "stats.run",
                json!({ "sheet_id": "glm-1", "source_sheet_id": "mv", "kind": "glm", "family": "linear", "response_column": 0, "predictor_columns": [1], "reference_levels": [[1, "ctrl"]] }),
            ),
            (
                "stats.run",
                json!({ "sheet_id": "cox-1", "source_sheet_id": "mv", "kind": "cox_ph", "time_column": 2, "status_column": 3, "predictor_columns": [1], "reference_levels": [[1, "ctrl"]] }),
            ),
        ],
    );
    let intercept_before = find_tab_metric(&session, "glm-1", "Intercept").unwrap();
    let recode_out =
        ok_cmd(&mut session, "table.recodeLevels", json!({ "sheet_id": "mv", "col": 1, "mappings": [{ "from": "ctrl", "to": "Control" }] })).payload;
    assert_eq!(recode_out["updated_reference_levels"], json!(2));

    let glm_rs = rs(&session, "glm-1");
    assert!(
        glm_rs.status == ResultStatus::UpToDate
            && matches!(&glm_rs.analysis.kind, AnalysisKind::GeneralizedLinearModel(g) if g.reference_levels == vec![(1, "Control".into())])
    );
    assert!((intercept_before - find_tab_metric(&session, "glm-1", "Intercept").unwrap()).abs() < 1e-12);
    let cox_rs = rs(&session, "cox-1");
    assert!(
        cox_rs.status == ResultStatus::UpToDate
            && matches!(&cox_rs.analysis.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { reference_levels, .. }) if reference_levels == &vec![(1, "Control".into())])
    );
}

#[test]
fn audit_74_identity_conversion_preserves_single_link_copy() {
    let mut s =
        session_with("Identity Link", vec![col_sheet("up", "Up", &[("U", &[1.0, 2.0, 3.0])]), col_sheet("dst", "Dst", &[("D", &[0.0, 0.0, 0.0])])]);
    ok_cmd(
        &mut s,
        "table.pasteLink",
        json!({ "source_sheet_id": "up", "target_sheet_id": "dst", "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 2, "col": 0 } }, "start_row": 0, "start_col": 0, "link_id": "id-link" }),
    );
    assert_eq!(
        ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "dst", "target_kind": "Column", "preview_only": true })).payload["preview"]["lossy"],
        json!(false)
    );
    ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "dst", "target_kind": "Column" }));
    assert_eq!((ds(&s, "dst").linked_regions.len(), ds(&s, "dst").linked_regions[0].id.as_str()), (1, "id-link"));
}

#[test]
fn audit_74_grouped_replicates_expands_by_rows_and_detaches_transposed_link() {
    let grp = grouped_rep_sheet(
        "grp",
        "Grouped",
        &["R0", "R1", "R2"],
        &[("A", &[&[1.0, 2.0], &[3.0, 4.0], &[5.0, 6.0]]), ("B", &[&[100.0, 101.0], &[102.0, 103.0], &[104.0, 105.0]])],
    );
    let mut s = session_with("Grouped Expand", vec![grp, col_sheet("grp_copy", "Copy", &[("A", &[]), ("B", &[])])]);
    run_wire_as_typed(
        &mut s,
        &[
            (
                "table.pasteLink",
                json!({ "source_sheet_id": "grp", "target_sheet_id": "grp_copy", "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 2, "col": 1 } }, "start_row": 0, "start_col": 0, "link_id": "grp-out" }),
            ),
            ("stats.run", json!({ "sheet_id": "grp_desc", "source_sheet_id": "grp", "kind": "descriptive_stats", "selected_data_sets": [1] })),
            ("table.convertArchetype", json!({ "sheet_id": "grp", "target_kind": "Column", "allow_lossy": true })),
        ],
    );
    assert_eq!(
        (ds(&s, "grp").archetype.column_count(), &rs(&s, "grp_desc").status, rs(&s, "grp_desc").analysis.selected_data_sets.as_slice()),
        (6, &ResultStatus::UpToDate, [3, 4, 5].as_slice())
    );
    assert!(ds(&s, "grp_copy").linked_regions.is_empty());
}

#[test]
fn audit_74_xy_nonmatching_parametric_keeps_y_column_indices() {
    let mut xyp = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::MeanSdN, 2, 3).unwrap();
    for r in 0..3 {
        xyp.x_cells[r][0] = Cell::number((r + 1) as f64);
        xyp.data_sets[0].cells[r] = num_cells(&[10.0 + r as f64, 1.0, 3.0]);
        xyp.data_sets[1].cells[r] = num_cells(&[50.0 + r as f64, 2.0, 3.0]);
    }
    let mut s = session_with(
        "XY Param",
        vec![DataSheet::new("xyp", "XY Param", TableArchetype::Xy(xyp)).unwrap(), col_sheet("xyp_copy", "Copy", &[("C", &[])])],
    );
    run_wire_as_typed(
        &mut s,
        &[
            (
                "table.pasteLink",
                json!({ "source_sheet_id": "xyp", "target_sheet_id": "xyp_copy", "source_range": { "start": { "row": 0, "col": 1 }, "end": { "row": 2, "col": 1 } }, "start_row": 0, "start_col": 0, "link_id": "xyp-out" }),
            ),
            ("stats.run", json!({ "sheet_id": "xyp_desc", "source_sheet_id": "xyp", "kind": "descriptive_stats", "selected_data_sets": [1] })),
            ("graph.create", json!({ "sheet_id": "g_xyp", "data_sheet_id": "xyp", "kind": "xy" })),
            ("table.convertArchetype", json!({ "sheet_id": "xyp", "target_kind": "Column", "allow_lossy": true })),
        ],
    );
    assert_eq!(
        (ds(&s, "xyp").archetype.column_count(), &rs(&s, "xyp_desc").status, rs(&s, "xyp_desc").analysis.selected_data_sets.as_slice()),
        (2, &ResultStatus::UpToDate, [1].as_slice())
    );
    assert_eq!((gs(&s, "g_xyp").spec.series[0].data_set_index, gs(&s, "g_xyp").spec.series[1].data_set_index), (0, 1));
    assert!(
        matches!(ds(&s, "xyp_copy").linked_regions[0].spec.source, LinkSource::InternalSheet { range, .. } if range.start.col == 1 && range.end.col == 1)
    );
}

#[test]
fn audit_74_mv_contingency_non_crosstab_maps_sequential_data_indices() {
    let mv1 = mv_sheet(
        "mv",
        "MV",
        &[],
        &[
            ("Strain", Some(VariableRole::Label), &txt_cells(&["WT", "KO"])),
            ("Dose", Some(VariableRole::Categorical), &num_cells(&[1.0, 2.0])),
            ("Count", Some(VariableRole::Continuous), &num_cells(&[15.0, 25.0])),
        ],
    );
    let mv2 = mv_sheet(
        "mv2",
        "MV2",
        &[],
        &[
            ("L0", Some(VariableRole::Label), &[Cell::empty(), Cell::empty()]),
            ("L1", Some(VariableRole::Label), &[Cell::empty(), Cell::empty()]),
            ("Cat", Some(VariableRole::Categorical), &num_cells(&[1.0, 2.0])),
            ("Val", Some(VariableRole::Continuous), &num_cells(&[10.0, 20.0])),
        ],
    );
    let mut doc = ProjectDocument::new("MV Contingency").unwrap();
    doc.add_data_sheet(mv1).unwrap();
    doc.add_data_sheet(mv2).unwrap();
    let norm = || {
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::FixedValue(100.0),
            output_percent: true,
            per_data_set: false,
        })
    };
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec { selected_data_sets: vec![1, 2], ..AnalysisSpec::new("mv_norm", "mv", norm()).unwrap() }).unwrap(),
    )
    .unwrap();
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec { selected_data_sets: vec![2, 3], ..AnalysisSpec::new("mv2_norm", "mv2", norm()).unwrap() }).unwrap(),
    )
    .unwrap();

    let mut s = Session::from_document(doc);
    run_wire_as_typed(
        &mut s,
        &[
            ("table.convertArchetype", json!({ "sheet_id": "mv", "target_kind": "Contingency", "allow_lossy": true })),
            ("table.convertArchetype", json!({ "sheet_id": "mv2", "target_kind": "Contingency", "allow_lossy": true })),
        ],
    );
    assert_eq!((&rs(&s, "mv_norm").status, rs(&s, "mv_norm").analysis.selected_data_sets.as_slice()), (&ResultStatus::UpToDate, [0, 1].as_slice()));
    assert_eq!((&rs(&s, "mv2_norm").status, rs(&s, "mv2_norm").analysis.selected_data_sets.as_slice()), (&ResultStatus::UpToDate, [2, 3].as_slice()));
}

#[test]
fn audit_74_broken_dependents_and_cross_sheet_hooks_stay_failed_on_recalc() {
    let mut doc = ProjectDocument::new("Stay Failed").unwrap();
    doc.add_data_sheet(col_sheet("ds_a", "A", &[("10", &[1.0, 2.0, 3.0]), ("20", &[20.0, 21.0, 22.0]), ("30", &[30.0, 31.0, 32.0])])).unwrap();
    doc.add_data_sheet(col_sheet("ds_b", "B", &[("B0", &[5.0, 6.0, 7.0]), ("B1", &[10.0, 11.0, 12.0])])).unwrap();
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec {
            selected_data_sets: vec![0, 1],
            ..AnalysisSpec::new(
                "hook_b",
                "ds_b",
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("ds_a"), data_set_index: 0 }),
                    hundred_anchor: NormalizeAnchor::ColumnMax,
                    output_percent: true,
                    per_data_set: false,
                }),
            )
            .unwrap()
        })
        .unwrap(),
    )
    .unwrap();
    doc.add_result_sheet(
        ResultSheet::new(
            AnalysisSpec::new(
                "ctrl_a",
                "ds_a",
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::ControlColumnMean { column: 0 },
                    hundred_anchor: NormalizeAnchor::ColumnMax,
                    output_percent: true,
                    per_data_set: false,
                }),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    doc.add_result_sheet(
        ResultSheet::new(
            AnalysisSpec::new(
                "base_a",
                "ds_a",
                AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                    baseline_columns: vec![0],
                    operation: BaselineOperation::Difference,
                    baseline_kind: None,
                    retain_unselected_columns: false,
                }),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();

    let mut s = Session::from_document(doc);
    run_wire_as_typed(
        &mut s,
        &[("project.recalculate", json!({})), ("table.convertArchetype", json!({ "sheet_id": "ds_a", "target_kind": "XY", "allow_lossy": true }))],
    );
    assert_eq!(rs(&s, "hook_b").analysis.selected_data_sets, vec![0, 1]);
    for rid in ["hook_b", "ctrl_a", "base_a"] {
        assert!(matches!(rs(&s, rid).status, ResultStatus::Failed { .. }));
    }
    assert_eq!(ok_cmd(&mut s, "project.recalculate", json!({})).payload["failed_count"], json!(3));
    for rid in ["hook_b", "ctrl_a", "base_a"] {
        assert!(matches!(rs(&s, rid).status, ResultStatus::Failed { .. }));
    }
}

// ---------------------------------------------------------------------------
// Conversion overrides, simulation, titles, CI cell placement, & table guards
// ---------------------------------------------------------------------------

#[test]
fn fa_sec12_01_convert_archetype_remaps_point_overrides_and_propagates_multivariate_errors() {
    let mv1 = mv_sheet(
        "mv1",
        "MV Sheet",
        &[],
        &[
            ("Group", Some(VariableRole::Categorical), &txt_cells(&["A", "B", "A"])),
            ("Dose", Some(VariableRole::Continuous), &num_cells(&[1.0, 2.0, 3.0])),
            ("Resp", Some(VariableRole::Continuous), &num_cells(&[10.0, 20.0, 30.0])),
        ],
    );
    let mut session = session_with(
        "SEC12-01",
        vec![
            seed_xy_grid("xy1", "Single Y", 1, SubcolumnMode::Single, 4),
            seed_xy_grid("xy2", "Dual Y", 2, SubcolumnMode::Single, 4),
            seed_xy_grid("xy_rep", "Rep Y", 1, SubcolumnMode::RawReplicates(2), 3),
            col_sheet("col2", "Two Cols", &[("A", &[1.0, 2.0, 3.0]), ("B", &[5.0, 10.0, 15.0])]),
            mv1,
        ],
    );
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "xy1", "kind": "xy" })),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g1", "points": [{ "series_index": 0, "point_index": 2 }], "hidden": true })),
            ("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "xy2", "kind": "xy" })),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g2", "points": [{ "series_index": 0, "point_index": 1 }], "color": "#ff0000" })),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "g2", "points": [{ "series_index": 1, "point_index": 2 }], "hidden": true })),
            ("graph.create", json!({ "sheet_id": "grep", "data_sheet_id": "xy_rep", "kind": "xy" })),
            (
                "graph.formatSelectedPoints",
                json!({ "sheet_id": "grep", "points": [{ "series_index": 0, "point_index": 1, "subcol": 1 }], "hidden": true }),
            ),
            ("graph.create", json!({ "sheet_id": "gcol", "data_sheet_id": "col2", "kind": "column" })),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "gcol", "points": [{ "series_index": 0, "point_index": 0 }], "hidden": true })),
            ("graph.formatSelectedPoints", json!({ "sheet_id": "gcol", "points": [{ "series_index": 1, "point_index": 2 }], "color": "#00ff00" })),
            ("graph.create", json!({ "sheet_id": "gmv", "data_sheet_id": "mv1", "kind": "multiple_variables" })),
            (
                "graph.setSpec",
                json!({ "sheet_id": "gmv", "spec": { "multivariate": {
                    "plot_mode": MultivariatePlotMode::BubbleScatter, "x_column": 1, "y_column": 2,
                    "color": ColorChannelMapping::Categorical { column: 0, palette: PaletteId::OkabeIto, level_order_override: None },
                    "size": SizeChannelMapping::Variable { column: 2, min_radius_pt: 3.0, max_radius_pt: 12.0 },
                    "label_column": 0, "x_level_order_override": null, "show_convex_hulls": false, "show_confidence_ellipses": false
                }}}),
            ),
            ("table.convertArchetype", json!({ "sheet_id": "xy1", "target_kind": "Column", "allow_lossy": true })),
            ("table.convertArchetype", json!({ "sheet_id": "xy2", "target_kind": "Column", "allow_lossy": true })),
            ("table.convertArchetype", json!({ "sheet_id": "xy_rep", "target_kind": "Column", "allow_lossy": true })),
            ("table.convertArchetype", json!({ "sheet_id": "col2", "target_kind": "XY", "allow_lossy": true })),
            ("table.convertArchetype", json!({ "sheet_id": "mv1", "target_kind": "Grouped", "allow_lossy": true })),
        ],
    );

    let (g1, g2, grep, gcol) = (gs(&session, "g1"), gs(&session, "g2"), gs(&session, "grep"), gs(&session, "gcol"));
    assert_eq!(
        (
            g1.spec.series.iter().map(|s| s.data_set_index).collect::<Vec<_>>(),
            g1.spec.point_overrides.len(),
            g1.spec.point_overrides[0].series_index,
            g1.spec.point_overrides[0].point_index,
            g1.spec.point_overrides[0].hidden
        ),
        (vec![1], 1, 0, 2, true)
    );
    assert_eq!(
        (
            g2.spec.series.iter().map(|s| s.data_set_index).collect::<Vec<_>>(),
            g2.spec.point_overrides.len(),
            g2.spec.point_overrides[0].series_index,
            g2.spec.point_overrides[0].point_index,
            g2.spec.point_overrides[1].series_index,
            g2.spec.point_overrides[1].point_index,
            g2.spec.point_overrides[1].hidden
        ),
        (vec![1, 2], 2, 0, 1, 1, 2, true)
    );
    assert_eq!(
        (
            grep.spec.series.iter().map(|s| s.data_set_index).collect::<Vec<_>>(),
            grep.spec.point_overrides.len(),
            grep.spec.point_overrides[0].series_index,
            grep.spec.point_overrides[0].point_index,
            grep.spec.point_overrides[0].subcol
        ),
        (vec![1, 2], 1, 1, 1, None)
    );
    assert_eq!(
        (
            gcol.spec.series.iter().map(|s| s.data_set_index).collect::<Vec<_>>(),
            gcol.spec.point_overrides.len(),
            gcol.spec.point_overrides[0].series_index,
            gcol.spec.point_overrides[0].point_index,
            gcol.spec.point_overrides[0].hidden
        ),
        (vec![0], 1, 0, 2, false)
    );
    assert!(gs(&session, "gmv").spec.multivariate.is_none());
}

#[test]
fn fa_sec12_10_simulate_transform_rejects_non_object_parameters_without_breaking_tuple_updates() {
    let mut session = session_with("SEC12-10", vec![seed_xy_grid("xy1", "XY", 1, SubcolumnMode::Single, 5)]);
    let base_kind = json!({ "Transform": { "Simulate": { "seed": 1, "row_count": 5, "replicates": 1, "x_min": 0.0, "x_max": 4.0, "equation_id": "straight_line", "parameters": [], "noise": "None" } } });
    assert_bad_inputs(
        &mut session,
        &[
            ("transform.run", json!({ "source_sheet_id": "xy1", "kind": base_kind, "parameters": [1.0, 2.0] })),
            ("transform.run", json!({ "source_sheet_id": "xy1", "kind": base_kind, "parameters": "bad" })),
        ],
    );
    let res = ok_cmd(
        &mut session,
        "transform.run",
        json!({ "sheet_id": "sim-1", "source_sheet_id": "xy1", "kind": base_kind, "parameters": { "Slope": 2.0, "Intercept": 1.0 } }),
    )
    .payload;
    assert_eq!(res["sheet_id"], json!("sim-1"));
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "sim-1", "params": { "parameters": [["Slope", 3.0], ["Intercept", 0.5]] } }));
}

#[test]
fn fa_sec12_11_set_titles_rejects_noop_and_ambiguous_title_overrides() {
    let mut session = session_with("SEC12-11", vec![col_sheet("col1", "Col", &[("A", &[]), ("B", &[])])]);
    for cmd_id in ["table.setTitles", "table.setGroupTitles"] {
        assert_bad_inputs(
            &mut session,
            &[
                (cmd_id, json!({ "sheet_id": "col1" })),
                (cmd_id, json!({ "sheet_id": "col1", "titles": [] })),
                (cmd_id, json!({ "sheet_id": "col1", "row_titles": [] })),
                (cmd_id, json!({ "sheet_id": "col1", "titles": ["A", "B"], "title": "Single", "col": 0 })),
            ],
        );
    }
    run_wire_as_typed(
        &mut session,
        &[
            ("table.setTitles", json!({ "sheet_id": "col1", "titles": ["Control", "Treated"] })),
            ("table.setGroupTitles", json!({ "sheet_id": "col1", "col": 0, "title": "Vehicle" })),
        ],
    );
}

#[test]
fn fa_x2_08_confidence_interval_cells_place_accurately_across_filter_decimate_unstack_and_transpose() {
    let mut doc = ProjectDocument::new("FA-X2-08 Native CI Placement").unwrap();
    doc.add_data_sheet(col_sheet("dummy", "Dummy", &[("A", &[1.0, 2.0])])).unwrap();
    let mut r = ResultSheet::new(AnalysisSpec::new("res-ci", "dummy", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
    r.status = ResultStatus::UpToDate;
    let num = |v: f64| ResultCell::Number { value: v, prefix: None, units: None };
    r.tabs = vec![ResultTab {
        id: "summary".into(),
        title: "Summary".into(),
        kind: ResultTabKind::MainSummary,
        row_labels: (0..6).map(|i| format!("R{i}")).collect(),
        column_headers: vec!["Mean".into(), "Group".into(), "CI".into()],
        rows: vec![
            vec![
                num(10.0),
                ResultCell::Text("A".into()),
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(8.5), upper: CiBound::Finite(11.5) },
            ],
            vec![num(20.0), ResultCell::Text("B".into()), ResultCell::ConfidenceInterval { lower: CiBound::Finite(17.0), upper: CiBound::Open }],
            vec![ResultCell::Empty; 3],
            vec![ResultCell::Empty; 3],
            vec![num(30.0), ResultCell::Text("A".into()), ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(33.25) }],
            vec![
                num(40.0),
                ResultCell::Text("B".into()),
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(38.0), upper: CiBound::Finite(42.0) },
            ],
        ],
        footnotes: Vec::new(),
    }]
    .into();
    doc.add_result_sheet(r).unwrap();
    for (id, cols, rows) in [("dst-dec", 3, 6), ("dst-tr", 6, 3), ("dst-un", 6, 4)] {
        doc.add_data_sheet(DataSheet::new(id, id, TableArchetype::MultipleVariables(MultipleVariablesTable::new(cols, rows).unwrap())).unwrap())
            .unwrap();
    }

    let mut session = Session::from_document(doc);
    let link_src = |end_row| LinkSource::InternalSheet {
        sheet_id: SheetId::new("res-ci"),
        kind: InternalLinkKind::TerminalResultSheet,
        tab_id: Some("summary".into()),
        range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(end_row, 2, 0)),
    };
    run_wire_as_typed(
        &mut session,
        &[
            (
                "table.pasteLink",
                json!({ "target_sheet_id": "dst-dec", "link_spec": ImportLinkSpec { source: link_src(5), filter: ImportFilterSpec { decimate_every_k: Some(2), ..Default::default() }, placement: ImportPlacementSpec { skip_contiguous_blanks: true, ..Default::default() } } }),
            ),
            (
                "table.pasteLink",
                json!({ "target_sheet_id": "dst-tr", "link_spec": ImportLinkSpec { source: link_src(1), filter: Default::default(), placement: ImportPlacementSpec { transpose: true, ..Default::default() } } }),
            ),
            (
                "table.pasteLink",
                json!({ "target_sheet_id": "dst-un", "link_spec": ImportLinkSpec { source: link_src(5), filter: ImportFilterSpec { col_window: Some((1, 2)), unstack_group_column: Some(0), ..Default::default() }, placement: Default::default() } }),
            ),
            ("sheet.extractResultTab", json!({ "result_sheet_id": "res-ci", "tab_id": "summary", "sheet_id": "ext-ci" })),
        ],
    );

    let dec = ds(&session, "dst-dec");
    assert_eq!(dec.cell(CellCoord::new(0, 2, 0)).unwrap().value, CellValue::Text("[8.5, 11.5]".into()));
    assert_eq!(dec.cell(CellCoord::new(1, 2, 0)).unwrap().value, CellValue::Empty);
    assert_eq!(dec.cell(CellCoord::new(2, 2, 0)).unwrap().value, CellValue::Text("[-inf, 33.25]".into()));
    assert!(
        dec.cell(CellCoord::new(4, 2, 0)).unwrap().value == CellValue::Empty && dec.cell(CellCoord::new(5, 2, 0)).unwrap().value == CellValue::Empty
    );

    let tr = ds(&session, "dst-tr");
    assert_eq!(
        (&tr.cell(CellCoord::new(2, 0, 0)).unwrap().value, &tr.cell(CellCoord::new(2, 1, 0)).unwrap().value),
        (&CellValue::Text("[8.5, 11.5]".into()), &CellValue::Text("[17, +inf]".into()))
    );

    let un = ds(&session, "dst-un");
    let texts: Vec<String> = (0..un.archetype.row_count())
        .flat_map(|r| {
            (0..un.archetype.column_count()).filter_map(move |c| match un.cell(CellCoord::new(r, c, 0)).map(|cell| &cell.value) {
                Some(CellValue::Text(s)) => Some(s.clone()),
                _ => None,
            })
        })
        .collect();
    for expected in ["[8.5, 11.5]", "[-inf, 33.25]", "[17, +inf]", "[38, 42]"] {
        assert!(texts.iter().any(|t| t == expected), "missing {expected} in {texts:?}");
    }
    let ext = ds(&session, "ext-ci");
    assert_eq!(
        (&ext.cell(CellCoord::new(0, 2, 0)).unwrap().value, &ext.cell(CellCoord::new(4, 2, 0)).unwrap().value),
        (&CellValue::Text("[8.5, 11.5]".into()), &CellValue::Text("[-inf, 33.25]".into()))
    );
}

#[test]
fn r2_s07_01_convert_archetype_preview_validation_and_undo() {
    let mut session = session_with("Convert Policy", vec![seed_two_group_col("col-1")]);
    let cancel = AtomicBool::new(false);
    assert!(
        !session
            .execute_with_caller(
                "table.convertArchetype",
                json!({ "sheet_id": "col-1", "target_kind": "Grouped", "preview_only": true }),
                Caller::Mcp,
                &cancel
            )
            .unwrap()
            .mutated
    );
    for caller in [Caller::Mcp, Caller::Ui] {
        assert_eq!(
            session
                .execute_with_caller(
                    "table.convertArchetype",
                    json!({ "sheet_id": "col-1", "target_kind": "Grouped", "preview_only": "yes" }),
                    caller,
                    &cancel
                )
                .unwrap_err()
                .code,
            ErrorCode::BadInput
        );
    }
    let committed =
        session.execute_with_caller("table.convertArchetype", json!({ "sheet_id": "col-1", "target_kind": "Grouped" }), Caller::Ui, &cancel).unwrap();
    assert!(committed.mutated && session.is_dirty() && session.undo_depth() == 1 && ds(&session, "col-1").kind() == TableKind::Grouped);
    ok_typed(&mut session, undo_cmd());
    assert_eq!(ds(&session, "col-1").kind(), TableKind::Column);
}

#[test]
fn r2_s07_06_calculated_columns_protected_across_all_mv_mutations() {
    let mv = mv_sheet(
        "mv-guard",
        "MV",
        &[],
        &[("Dose", None, &num_cells(&[1.0, 2.0, 3.0, 4.0])), ("Label", Some(VariableRole::Categorical), &txt_cells(&["Low", "Low", "High", "High"]))],
    );
    let mut session = session_with("CalcGuard", vec![mv, col_sheet("src-1", "Source", &[("S", &[99.0; 4])])]);
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-guard", "title": "Scaled", "formula": "=Dose * 2" }));
    assert_err_cases(
        &mut session,
        &[
            ("table.setVariableRole", json!({ "sheet_id": "mv-guard", "col": 2, "role": "Continuous" }), ErrorCode::Conflict),
            ("table.setVariableRole", json!({ "sheet_id": "mv-guard", "col": 0, "role": "Calculated" }), ErrorCode::BadInput),
            ("table.recodeLevels", json!({ "sheet_id": "mv-guard", "col": 2, "mappings": { "2": "Two" } }), ErrorCode::Conflict),
            (
                "table.paste",
                json!({ "sheet_id": "mv-guard", "start_row": 0, "start_col": 2, "text": "Hijacked", "propagate_title_header": true }),
                ErrorCode::Conflict,
            ),
            (
                "table.importCsv",
                json!({ "sheet_id": "mv-guard", "csv": "9\n9\n", "has_header": false, "replace": false, "anchor": { "row": 0, "col": 2, "subcol": 0 } }),
                ErrorCode::Conflict,
            ),
            ("table.pasteLink", json!({ "source_sheet_id": "src-1", "target_sheet_id": "mv-guard", "start_col": 2 }), ErrorCode::Conflict),
        ],
    );
}

#[test]
fn r2_s07_13_categorical_order_reference_level_and_randomize_groups_name_alias() {
    let mut session = session_with(
        "CatRef",
        vec![mv_sheet("mv-cat", "Cat", &[], &[("Group", Some(VariableRole::Categorical), &txt_cells(&["Low", "Med", "High"]))])],
    );
    run_wire_as_typed(
        &mut session,
        &[
            ("table.setCategoricalOrder", json!({ "sheet_id": "mv-cat", "col": 0, "reference_level": "Med" })),
            (
                "table.randomizeGroups",
                json!({ "sheet_id": "rand-alias", "title": "Randomized", "groups": [{ "label": "Vehicle", "weight": 1 }, { "label": "Drug", "weight": 2 }], "subject_count": 6, "seed": 11 }),
            ),
        ],
    );
    assert_eq!(
        mv_table(&session, "mv-cat").variables[0].level_order.order,
        LevelOrderKind::Explicit(vec!["Med".into(), "Low".into(), "High".into()])
    );
    assert_eq!(ds(&session, "rand-alias").archetype.row_count(), 6);
}

#[test]
fn r2_s07_18_random_sample_seed_validation_and_default_proportional() {
    let mut session = session_with("RandomSampleSeed", vec![seed_two_group_col("col-rs")]);
    assert_bad_inputs(
        &mut session,
        &[
            ("transform.run", json!({ "source_sheet_id": "col-rs", "sheet_id": "res-bad1", "kind": "random_sample", "seed": 1.5 })),
            ("transform.run", json!({ "source_sheet_id": "col-rs", "sheet_id": "res-bad2", "kind": "random_sample", "seed": -3 })),
        ],
    );
    ok_cmd(
        &mut session,
        "transform.run",
        json!({ "source_sheet_id": "col-rs", "sheet_id": "res-rs", "kind": "random_sample", "sample_size": 3, "seed": 7 }),
    );
    assert!(matches!(
        rs(&session, "res-rs").analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { seed: 7, proportional_allocation: true, .. })
    ));
}

#[test]
fn r2_s05_01_table_paste_and_clear_prune_exclusion_notes() {
    let mut session = session_with("PastePruneNotes", vec![seed_two_group_col("col-pr")]);
    ok_cmd(&mut session, "table.excludeCellsWithReason", json!({ "sheet_id": "col-pr", "reason_tag": "outlier", "coords": [[0, 0], [1, 0]] }));
    assert_eq!(ds(&session, "col-pr").exclusion_notes.len(), 2);
    ok_cmd(&mut session, "table.paste", json!({ "sheet_id": "col-pr", "start_row": 0, "start_col": 0, "text": "42.0" }));
    assert_eq!((ds(&session, "col-pr").exclusion_notes.len(), ds(&session, "col-pr").exclusion_notes[0].coord), (1, CellCoord::new(1, 0, 0)));
    ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "col-pr", "all": true }));
    assert!(ds(&session, "col-pr").exclusion_notes.is_empty());
}

#[test]
fn mv_rename_collision_with_formula_dependency_rejected_and_values_preserved() {
    let dir = TempWorkspace::new("mv-rename-collision");
    let mv = mv_sheet("mv-1", "Cohort", &[], &[("Control", None, &num_cells(&[100.0, 200.0])), ("Treatment", None, &num_cells(&[10.0, 20.0]))]);
    let mut session = session_with("MV Rename Collision", vec![mv]);
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "title": "Double", "formula": "=[Treatment] * 2" }));
    assert_eq!(
        (mv_table(&session, "mv-1").variables[2].cells[0].active_number(), mv_table(&session, "mv-1").variables[2].cells[1].active_number()),
        (Some(20.0), Some(40.0))
    );

    assert_err_cases(
        &mut session,
        &[
            ("table.setTitles", json!({ "sheet_id": "mv-1", "col": 1, "title": "Control" }), ErrorCode::Conflict),
            ("table.setTitles", json!({ "sheet_id": "mv-1", "col": 1, "title": "control" }), ErrorCode::Conflict),
            ("table.setTitles", json!({ "sheet_id": "mv-1", "titles": ["Control", "Control"] }), ErrorCode::Conflict),
            ("table.setTitles", json!({ "sheet_id": "mv-1", "col": 0, "title": "Treatment" }), ErrorCode::Conflict),
        ],
    );

    let mv_after = mv_table(&session, "mv-1");
    assert_eq!((mv_after.variables[0].title.as_str(), mv_after.variables[1].title.as_str()), ("Control", "Treatment"));
    assert!(
        matches!(&mv_after.variables[2].source, VariableSource::Calculated { formula } if formula.trim_start_matches('=').trim() == "[Treatment] * 2")
    );
    assert_eq!((mv_after.variables[2].cells[0].active_number(), mv_after.variables[2].cells[1].active_number()), (Some(20.0), Some(40.0)));

    let mut reopened = save_and_reopen(&mut session, &dir.workdir.join("mv-rename.curvebook"));
    ok_cmd(&mut reopened, "project.recalculate", json!({}));
    let mv_reopened = mv_table(&reopened, "mv-1");
    assert_eq!((mv_reopened.variables[2].cells[0].active_number(), mv_reopened.variables[2].cells[1].active_number()), (Some(20.0), Some(40.0)));
}

#[test]
fn convert_archetype_detaching_outgoing_live_link_requires_allow_lossy_and_warns() {
    let mut session = session_with(
        "Outgoing Link Lossy",
        vec![col_sheet("src", "Source", &[("Time", &[1.0, 2.0, 3.0]), ("Signal", &[10.0, 20.0, 30.0])]), col_sheet("dst", "Dest", &[("Copy", &[])])],
    );
    ok_cmd(
        &mut session,
        "table.pasteLink",
        json!({
            "source_sheet_id": "src",
            "target_sheet_id": "dst",
            "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 2, "col": 0 } },
            "start_row": 0,
            "start_col": 0,
            "link_id": "out-x"
        }),
    );

    let preview_out = ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "src", "target_kind": "XY", "preview_only": true }));
    assert_eq!(preview_out.payload["preview"]["lossy"], json!(true));
    let preview_warnings = preview_out.payload["preview"]["warnings"].as_array().unwrap();
    assert!(preview_warnings.iter().any(|w| w.as_str().is_some_and(|s| s.contains("out-x"))));
    assert!(preview_out.warnings.iter().any(|s| s.contains("out-x")));

    assert_bad_inputs(
        &mut session,
        &[
            ("table.convertArchetype", json!({ "sheet_id": "src", "target_kind": "XY" })),
            ("table.convertArchetype", json!({ "sheet_id": "src", "target_kind": "XY", "allow_lossy": false })),
        ],
    );
    assert_eq!(ds(&session, "src").kind(), TableKind::Column);
    assert_eq!(ds(&session, "dst").linked_regions.len(), 1);

    let converted = ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "src", "target_kind": "XY", "allow_lossy": true }));
    assert_eq!(converted.payload["preview"]["lossy"], json!(true));
    assert!(converted.warnings.iter().any(|s| s.contains("out-x")));
    assert_eq!(ds(&session, "src").kind(), TableKind::Xy);
    assert!(ds(&session, "dst").linked_regions.is_empty());
}

#[test]
fn convert_column_to_xy_remaps_baseline_columns_and_baseline_kind() {
    let mut doc = ProjectDocument::new("Baseline Convert").unwrap();
    doc.add_data_sheet(col_sheet("col-1", "Assay", &[("Time", &[0.0, 1.0, 2.0]), ("Background", &[1.0, 2.0, 3.0]), ("Signal", &[11.0, 14.0, 17.0])]))
        .unwrap();

    let add_rb = |doc: &mut ProjectDocument, id: &str, baseline_columns: Vec<usize>, baseline_kind: Option<BaselineKind>| {
        let mut spec = AnalysisSpec::new(
            id,
            "col-1",
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                baseline_columns,
                operation: BaselineOperation::Difference,
                baseline_kind,
                retain_unselected_columns: false,
            }),
        )
        .unwrap();
        spec.selected_data_sets = vec![2];
        doc.add_result_sheet(ResultSheet::new(spec).unwrap()).unwrap();
    };
    add_rb(&mut doc, "rb-cols-only", vec![1], None);
    add_rb(&mut doc, "rb-kind-rowwise", vec![1], Some(BaselineKind::ColumnsRowWise(vec![1])));
    add_rb(&mut doc, "rb-kind-only-empty-cols", vec![], Some(BaselineKind::ColumnsRowWise(vec![1])));
    add_rb(&mut doc, "rb-moved-to-x", vec![], Some(BaselineKind::ColumnsRowWise(vec![0])));

    let mut session = Session::from_document(doc);
    ok_cmd(&mut session, "project.recalculate", json!({}));
    for rid in ["rb-cols-only", "rb-kind-rowwise", "rb-kind-only-empty-cols"] {
        let derived = rs(&session, rid).analyzable_data.as_ref().unwrap();
        let vals: Vec<Option<f64>> = (0..3).map(|r| derived.archetype.data_cell(CellCoord::new(r, 0, 0)).and_then(Cell::active_number)).collect();
        assert_eq!(vals, vec![Some(10.0), Some(12.0), Some(14.0)]);
    }

    ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "col-1", "target_kind": "XY", "allow_lossy": true }));
    ok_cmd(&mut session, "project.recalculate", json!({}));

    for rid in ["rb-cols-only", "rb-kind-rowwise", "rb-kind-only-empty-cols"] {
        let rsheet = rs(&session, rid);
        assert_eq!(rsheet.status, ResultStatus::UpToDate, "expected {rid} UpToDate");
        let derived = rsheet.analyzable_data.as_ref().unwrap();
        let vals: Vec<Option<f64>> = (0..3).map(|r| derived.archetype.data_cell(CellCoord::new(r, 0, 0)).and_then(Cell::active_number)).collect();
        assert_eq!(vals, vec![Some(10.0), Some(12.0), Some(14.0)], "baseline values shifted for {rid}");
    }
    assert!(matches!(rs(&session, "rb-moved-to-x").status, ResultStatus::Failed { .. }));
}

#[test]
fn mv_variable_rename_rejects_positional_alias_shadowing_formula() {
    let mv = mv_sheet(
        "mv-alias",
        "Alias MV",
        &[],
        &[
            ("Control", None, &[Cell::number(1.0), Cell::number(2.0)]),
            ("Treatment", None, &[Cell::number(10.0), Cell::number(20.0)]),
            ("Scaled", None, &[Cell::empty(), Cell::empty()]),
        ],
    );
    let mut session = session_with("MV Positional Alias", vec![mv]);
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-alias", "col": 2, "formula": "A * 2" }));
    let vals = |s: &Session| -> Vec<Option<f64>> { mv_table(s, "mv-alias").variables[2].cells.iter().map(Cell::active_number).collect() };
    assert_eq!(vals(&session), vec![Some(2.0), Some(4.0)]);

    // Renaming col 1 ("Treatment") to "A" would make `A * 2` rebind from positional col 0 to explicit col 1.
    assert_err_code(&mut session, "table.setTitles", json!({ "sheet_id": "mv-alias", "col": 1, "title": "A" }), ErrorCode::Conflict);
    assert_err_code(&mut session, "table.setTitles", json!({ "sheet_id": "mv-alias", "titles": ["Control", "a", "Scaled"] }), ErrorCode::Conflict);
    assert_eq!(mv_table(&session, "mv-alias").variables[1].title, "Treatment");
    assert_eq!(vals(&session), vec![Some(2.0), Some(4.0)]);

    // Non-shadowing rename still succeeds cleanly and preserves calculated values across save/reopen.
    ok_cmd(&mut session, "table.setTitles", json!({ "sheet_id": "mv-alias", "col": 0, "title": "Ctrl" }));
    assert_eq!(vals(&session), vec![Some(2.0), Some(4.0)]);
    let ws = TempWorkspace::new("mv-positional-alias");
    let reopened = save_and_reopen(&mut session, &ws.workdir.join("alias.curvebook"));
    assert_eq!(vals(&reopened), vec![Some(2.0), Some(4.0)]);
}

#[test]
fn insert_rows_rejects_crossing_adjacent_linked_region_and_shifts_wholly_below_link() {
    let mut s1 = session_with(
        "Insert Cross Link",
        vec![
            col_sheet("src", "Source", &[("V", &[100.0, 200.0, 300.0])]),
            col_sheet("dst", "Dest", &[("A", &[1.0, 2.0, 3.0]), ("B", &[0.0, 0.0, 0.0])]),
        ],
    );
    ok_cmd(
        &mut s1,
        "table.pasteLink",
        json!({ "source_sheet_id": "src", "target_sheet_id": "dst", "start_row": 0, "start_col": 1, "link_id": "lnk-b" }),
    );
    let err = err_cmd(&mut s1, "table.paste", json!({ "sheet_id": "dst", "text": "99\n", "start_row": 1, "start_col": 0, "mode": "insert_rows" }));
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(err.message().contains("lnk-b"), "expected conflict naming link ID, got {}", err.message());
    assert_eq!(ds(&s1, "dst").archetype.row_count(), 3);
    assert_eq!(ds(&s1, "dst").linked_regions[0].target_range, SheetCellRange::new(CellCoord::new(0, 1, 0), CellCoord::new(2, 1, 0)));

    // Link wholly below insertion (`start.row >= anchor.row`) in adjacent column shifts down intact.
    let mut s2 = session_with(
        "Insert Below Shift",
        vec![
            col_sheet("src", "Source", &[("V", &[100.0, 200.0])]),
            col_sheet("dst2", "Dest 2", &[("A", &[1.0, 2.0, 3.0, 4.0]), ("B", &[0.0, 0.0, 0.0, 0.0])]),
        ],
    );
    ok_cmd(
        &mut s2,
        "table.pasteLink",
        json!({ "source_sheet_id": "src", "target_sheet_id": "dst2", "start_row": 2, "start_col": 1, "link_id": "lnk-below" }),
    );
    ok_cmd(&mut s2, "table.paste", json!({ "sheet_id": "dst2", "text": "99\n", "start_row": 1, "start_col": 0, "mode": "insert_rows" }));
    let dst2 = ds(&s2, "dst2");
    assert_eq!(dst2.archetype.row_count(), 5);
    assert_eq!(dst2.linked_regions[0].target_range, SheetCellRange::new(CellCoord::new(3, 1, 0), CellCoord::new(4, 1, 0)));
    assert_eq!(dst2.linked_regions[0].spec.placement.anchor.row, 3);
    let col_a: Vec<Option<f64>> = (0..5).map(|r| dst2.cell(CellCoord::new(r, 0, 0)).and_then(Cell::active_number)).collect();
    assert_eq!(col_a, vec![Some(1.0), Some(99.0), Some(2.0), Some(3.0), Some(4.0)]);
    let col_b: Vec<Option<f64>> = (3..5).map(|r| dst2.cell(CellCoord::new(r, 1, 0)).and_then(Cell::active_number)).collect();
    assert_eq!(col_b, vec![Some(100.0), Some(200.0)]);

    ok_cmd(&mut s2, "table.setCell", json!({ "sheet_id": "src", "row": 0, "col": 0, "value": 500.0 }));
    assert_eq!(ds(&s2, "dst2").cell(CellCoord::new(3, 1, 0)).and_then(Cell::active_number), Some(500.0));
}

#[test]
fn paste_over_excluded_cell_clears_previous_exclusion_note() {
    let mut session = session_with("Paste Exclusion Note", vec![col_sheet("c1", "Col", &[("A", &[10.0, 20.0]), ("B", &[30.0, 40.0])])]);
    ok_cmd(
        &mut session,
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "c1", "row": 0, "col": 0, "reason_tag": "pipetting_error", "note": "bubble" }),
    );
    assert_eq!(ds(&session, "c1").exclusion_notes.len(), 1);

    // Pasting excluded `20*` replaces the old observation and must clear the old `pipetting_error` note.
    ok_cmd(&mut session, "table.paste", json!({ "sheet_id": "c1", "text": "20*\n", "start_row": 0, "start_col": 0 }));
    let cell = ds(&session, "c1").cell(CellCoord::new(0, 0, 0)).unwrap();
    assert_eq!((cell.value.clone(), cell.excluded), (CellValue::Number(20.0), true));
    assert!(ds(&session, "c1").exclusion_notes.is_empty());

    // Re-attaching a note and pasting identical value+exclusion `{ value: 20, excluded: true }` still clears it;
    // untouched cells on a ragged paste keep their note.
    ok_cmd(
        &mut session,
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "c1", "row": 0, "col": 0, "reason_tag": "pipetting_error", "note": "repeat" }),
    );
    ok_cmd(
        &mut session,
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "c1", "row": 1, "col": 1, "reason_tag": "instrument_fault", "note": "keep" }),
    );
    ok_cmd(
        &mut session,
        "table.paste",
        json!({
            "sheet_id": "c1",
            "rows": [[{ "value": 20.0, "excluded": true }, 55.0], [77.0]],
            "start_row": 0,
            "start_col": 0
        }),
    );
    assert_eq!(ds(&session, "c1").exclusion_notes.len(), 1);
    assert_eq!(ds(&session, "c1").exclusion_notes[0].coord, CellCoord::new(1, 1, 0));
    assert_eq!(ds(&session, "c1").exclusion_notes[0].reason_tag, "instrument_fault");
}

#[test]
fn paste_structured_rows_preserves_newlines_unpaired_quotes_and_excluded_empty() {
    let mv = mv_sheet(
        "mv-grid",
        "Grid",
        &[],
        &[
            ("Notes", None, &[Cell::empty(), Cell::empty()]),
            ("Quotes", None, &[Cell::empty(), Cell::empty()]),
            ("Ex", None, &[Cell::empty(), Cell::empty()]),
        ],
    );
    let mut session = session_with("Typed Grid Paste", vec![mv, col_sheet("col-t", "Transposed", &[("A", &[0.0]), ("B", &[0.0]), ("C", &[0.0])])]);

    ok_cmd(
        &mut session,
        "table.paste",
        json!({
            "sheet_id": "mv-grid",
            "rows": [
                ["line1\nline2", "\"unpaired quote", { "value": null, "excluded": true }],
                ["alpha\nbeta", "mid\"quote", { "value": null, "excluded": true }]
            ]
        }),
    );
    let g = ds(&session, "mv-grid");
    assert_eq!(g.cell(CellCoord::new(0, 0, 0)).unwrap(), &Cell::text("line1\nline2"));
    assert_eq!(g.cell(CellCoord::new(0, 1, 0)).unwrap(), &Cell::text("\"unpaired quote"));
    assert_eq!(g.cell(CellCoord::new(0, 2, 0)).unwrap(), &Cell { value: CellValue::Empty, excluded: true });
    assert_eq!(g.cell(CellCoord::new(1, 2, 0)).unwrap(), &Cell { value: CellValue::Empty, excluded: true });

    ok_cmd(
        &mut session,
        "table.pasteTranspose",
        json!({
            "sheet_id": "col-t",
            "rows": [
                ["row1\nrow2", "\"leading"],
                [1.5, { "value": null, "excluded": true }]
            ]
        }),
    );
    let ct = ds(&session, "col-t");
    assert_eq!(ct.cell(CellCoord::new(0, 0, 0)).unwrap(), &Cell::text("row1\nrow2"));
    assert_eq!(ct.cell(CellCoord::new(1, 0, 0)).unwrap(), &Cell::text("\"leading"));
    assert_eq!(ct.cell(CellCoord::new(1, 1, 0)).unwrap(), &Cell { value: CellValue::Empty, excluded: true });
}

#[test]
fn set_subcolumn_mode_requires_allow_lossy_and_warns_for_point_overrides() {
    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "xy-ov", "title": "XY", "kind": "xy", "cols": 1, "rows": 2, "replicates": 3 }));
    ok_cmd(&mut session, "table.setXCells", json!({ "sheet_id": "xy-ov", "values": [1.0, 2.0] }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-ov", "data_sheet_id": "xy-ov" }));
    ok_cmd(
        &mut session,
        "graph.formatSelectedPoints",
        json!({
            "sheet_id": "g-ov",
            "overrides": [{ "series_index": 0, "point_index": 0, "subcol": 2, "color": "#ff0000" }]
        }),
    );

    let prev = ok_cmd(
        &mut session,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "xy-ov", "subcolumn_mode": "raw_replicates", "replicates": 2, "preview_only": true }),
    );
    assert_eq!(prev.payload["preview"]["lossy"], json!(true));
    assert_eq!(prev.payload["preview"]["affected_point_overrides"], json!(1));
    assert!(prev.warnings.iter().any(|w| w.contains("point style override")));

    assert_err_code(
        &mut session,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "xy-ov", "subcolumn_mode": "raw_replicates", "replicates": 2 }),
        ErrorCode::BadInput,
    );

    let exec = ok_cmd(
        &mut session,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "xy-ov", "subcolumn_mode": "raw_replicates", "replicates": 2, "allow_lossy": true }),
    );
    assert!(exec.warnings.iter().any(|w| w.contains("point style override")));
    assert!(gs(&session, "g-ov").spec.point_overrides.is_empty());
}

#[test]
fn set_subcolumn_mode_detaches_broken_subcolumn_links_when_confirmed() {
    let mut session = session_with(
        "Subcol Links",
        vec![
            col_sheet("up", "Up", &[("U", &[7.0, 8.0])]),
            col_sheet("dst-broken", "Broken", &[("V", &[0.0, 0.0])]),
            col_sheet("dst-safe", "Safe", &[("S", &[0.0, 0.0])]),
        ],
    );
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "src", "title": "Src", "kind": "xy", "cols": 1, "rows": 2, "replicates": 3 }));
    ok_cmd(&mut session, "table.setXCells", json!({ "sheet_id": "src", "values": [1.0, 2.0] }));
    ok_cmd(
        &mut session,
        "table.pasteLink",
        json!({ "source_sheet_id": "up", "target_sheet_id": "src", "start_row": 0, "start_col": 0, "start_subcol": 2, "link_id": "in-sub2" }),
    );
    ok_cmd(
        &mut session,
        "table.pasteLink",
        json!({
            "source_sheet_id": "src",
            "target_sheet_id": "dst-broken",
            "source_range": { "start": { "row": 0, "col": 0, "subcol": 2 }, "end": { "row": 1, "col": 0, "subcol": 2 } },
            "link_id": "out-sub2"
        }),
    );
    ok_cmd(
        &mut session,
        "table.pasteLink",
        json!({
            "source_sheet_id": "src",
            "target_sheet_id": "dst-safe",
            "source_range": { "start": { "row": 0, "col": 0, "subcol": 0 }, "end": { "row": 1, "col": 0, "subcol": 0 } },
            "link_id": "out-sub0"
        }),
    );

    let prev = ok_cmd(
        &mut session,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "src", "subcolumn_mode": "raw_replicates", "replicates": 2, "preview_only": true }),
    );
    assert_eq!(prev.payload["preview"]["lossy"], json!(true));
    assert_eq!(prev.payload["preview"]["detached_incoming_link_ids"], json!(["in-sub2"]));
    assert_eq!(prev.payload["preview"]["detached_outgoing_link_ids"], json!(["out-sub2"]));
    assert!(prev.warnings.iter().any(|w| w.contains("in-sub2")));
    assert!(prev.warnings.iter().any(|w| w.contains("out-sub2")));
    assert!(!prev.warnings.iter().any(|w| w.contains("out-sub0")));

    assert_err_code(
        &mut session,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "src", "subcolumn_mode": "raw_replicates", "replicates": 2 }),
        ErrorCode::BadInput,
    );

    let shrink = ok_cmd(
        &mut session,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "src", "subcolumn_mode": "raw_replicates", "replicates": 2, "allow_lossy": true }),
    );
    assert!(shrink.warnings.iter().any(|w| w.contains("in-sub2")));
    assert!(shrink.warnings.iter().any(|w| w.contains("out-sub2")));
    assert!(ds(&session, "src").linked_regions.is_empty());
    assert!(ds(&session, "dst-broken").linked_regions.is_empty());
    assert_eq!(ds(&session, "dst-safe").linked_regions.len(), 1);
    assert_eq!(ds(&session, "dst-safe").linked_regions[0].id, "out-sub0");

    let recalc = ok_cmd(&mut session, "project.recalculate", json!({}));
    assert_eq!(recalc.payload["failed_count"], json!(0));
}

#[test]
fn set_x_cells_rejects_generated_x_preserving_exclusion() {
    let mut session = Session::new();
    ok_cmd(
        &mut session,
        "sheet.createData",
        json!({
            "sheet_id": "xy-gen",
            "title": "Generated X",
            "kind": "xy",
            "rows": 3,
            "cols": 1,
            "x_mode": { "GeneratedSequence": { "start": 10.0, "step": 5.0, "progression": "Arithmetic" } }
        }),
    );
    ok_cmd(&mut session, "table.setCells", json!({ "sheet_id": "xy-gen", "rows": [[1.0], [2.0], [3.0]], "start_row": 0, "start_col": 0 }));

    assert_err_code(&mut session, "table.setXCells", json!({ "sheet_id": "xy-gen", "row": 0, "value": 99.0 }), ErrorCode::BadInput);

    // Excluding a generated X cell lazily materializes `x_cells`; direct edits must still fail and keep the exclusion.
    ok_cmd(&mut session, "table.excludeCells", json!({ "sheet_id": "xy-gen", "target": "x", "row": 1, "excluded": true }));
    assert_err_code(&mut session, "table.setXCells", json!({ "sheet_id": "xy-gen", "row": 1, "value": 99.0 }), ErrorCode::BadInput);
    assert_err_code(&mut session, "table.setXCells", json!({ "sheet_id": "xy-gen", "values": [100.0, 200.0], "start_row": 0 }), ErrorCode::BadInput);

    let TableArchetype::Xy(xy) = &ds(&session, "xy-gen").archetype else { panic!("expected XY") };
    assert!(xy.x_cells[1][0].excluded, "exclusion on generated X row 1 must stay preserved");
    assert_eq!(xy.raw_x_value_at(1), Some(15.0));
}

#[test]
fn insert_rows_import_csv_and_paste_link_reject_crossing_adjacent_linked_region() {
    let mut s = session_with(
        "CrossInsert",
        vec![
            col_sheet("src", "Source", &[("V", &[100.0, 200.0, 300.0])]),
            col_sheet("ins", "Insert", &[("I", &[99.0])]),
            col_sheet("dst", "Dest", &[("A", &[10.0, 20.0, 30.0, 40.0]), ("B", &[0.0, 0.0, 0.0, 0.0])]),
        ],
    );
    ok_cmd(
        &mut s,
        "table.pasteLink",
        json!({
            "source_sheet_id": "src",
            "target_sheet_id": "dst",
            "start_row": 0,
            "start_col": 1,
            "link_id": "lnk-b"
        }),
    );

    let err_csv = err_cmd(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "dst",
            "csv": "99\n",
            "has_header": false,
            "replace": false,
            "link": false,
            "mode": "insert_rows",
            "start_row": 1,
            "start_col": 0
        }),
    );
    assert_eq!(err_csv.code, ErrorCode::Conflict);
    assert!(err_csv.message().contains("lnk-b"), "got: {}", err_csv.message());

    let err_link = err_cmd(
        &mut s,
        "table.pasteLink",
        json!({
            "source_sheet_id": "ins",
            "target_sheet_id": "dst",
            "mode": "insert_rows",
            "start_row": 1,
            "start_col": 0
        }),
    );
    assert_eq!(err_link.code, ErrorCode::Conflict);
    assert!(err_link.message().contains("lnk-b"), "got: {}", err_link.message());

    let col_a: Vec<Option<f64>> = (0..4).map(|r| ds(&s, "dst").cell(CellCoord::new(r, 0, 0)).and_then(Cell::active_number)).collect();
    let col_b: Vec<Option<f64>> = (0..4).map(|r| ds(&s, "dst").cell(CellCoord::new(r, 1, 0)).and_then(Cell::active_number)).collect();
    assert_eq!(col_a, vec![Some(10.0), Some(20.0), Some(30.0), Some(40.0)]);
    assert_eq!(col_b, vec![Some(100.0), Some(200.0), Some(300.0), Some(0.0)]);
}

#[test]
fn convert_column_to_xy_remaps_ragged_owned_cells_and_preserves_manual_cells() {
    let ws = TempWorkspace::new("conv-ragged-link");
    let csv_path = ws.workdir.join("ragged.csv");
    std::fs::write(&csv_path, "10,20\n30\n").unwrap();

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "t1", "title": "T1", "kind": "column", "cols": 4, "rows": 2 }));
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({
            "sheet_id": "t1",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 },
                { "row": 1, "col": 0, "value": 2.0 },
                { "row": 1, "col": 2, "value": 999.0 },
                { "row": 0, "col": 3, "value": 1001.0 }
            ]
        }),
    );
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "t1",
            "path": csv_path.to_string_lossy(),
            "has_header": false,
            "replace": false,
            "link": true,
            "start_row": 0,
            "start_col": 1
        }),
    );

    let conv = ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "t1", "target_kind": "XY", "allow_lossy": true }));
    assert!(!conv.warnings.iter().any(|w| w.contains("not automatically remapped")), "unexpected false warning: {:?}", conv.warnings);

    // Column 0 moved to X; linked cols 1..=2 moved to 0..=1; manual 999 is now at (row=1, col=1).
    let recalc_same = ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    assert!(recalc_same.warnings.is_empty(), "unchanged CSV refresh must not conflict: {:?}", recalc_same.warnings);
    assert_eq!(ds(&s, "t1").cell(CellCoord::new(1, 1, 0)).and_then(Cell::active_number), Some(999.0));
    assert_eq!(ds(&s, "t1").cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number), Some(10.0));

    // Editing linked cell fails; editing manual cell beside ragged link succeeds.
    assert_err_code(&mut s, "table.setCell", json!({ "sheet_id": "t1", "row": 0, "col": 0, "value": 666.0 }), ErrorCode::Conflict);
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "t1", "row": 1, "col": 1, "value": 998.0 }));

    // Empty refresh clears linked cells (10, 20, 30) and preserves manual cell 998.0.
    std::fs::write(&csv_path, "").unwrap();
    let recalc_empty = ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    assert!(recalc_empty.warnings.is_empty(), "empty refresh warnings: {:?}", recalc_empty.warnings);
    assert_eq!(ds(&s, "t1").cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number), None);
    assert_eq!(ds(&s, "t1").cell(CellCoord::new(0, 1, 0)).and_then(Cell::active_number), None);
    assert_eq!(ds(&s, "t1").cell(CellCoord::new(1, 0, 0)).and_then(Cell::active_number), None);
    assert_eq!(ds(&s, "t1").cell(CellCoord::new(1, 1, 0)).and_then(Cell::active_number), Some(998.0));

    let reopened = save_and_reopen(&mut s, &ws.workdir.join("reopen.curvebook"));
    assert_eq!(ds(&reopened, "t1").cell(CellCoord::new(1, 1, 0)).and_then(Cell::active_number), Some(998.0));
}

#[test]
fn cb067_recode_levels_rewrites_formula_level_literals_and_recalculates() {
    let arms = [Cell::text("Placebo"), Cell::text("Placebo"), Cell::text("Drug"), Cell::text("Drug")];
    let resp = [Cell::number(10.0), Cell::number(12.0), Cell::number(20.0), Cell::number(24.0)];
    let mv =
        mv_sheet("mv-src", "Cohort", &[], &[("Arm", Some(VariableRole::Categorical), &arms), ("Response", Some(VariableRole::Continuous), &resp)]);
    let mut doc = ProjectDocument::new("Recode Formula").unwrap();
    doc.add_data_sheet(mv).unwrap();
    let mut session = Session::from_document(doc);

    // Add calculated column depending on literal "Placebo"
    ok_cmd(
        &mut session,
        "table.setCalculatedVariable",
        json!({
            "sheet_id": "mv-src",
            "title": "IsPlacebo",
            "formula": "IF([Arm] = \"Placebo\", 1, 0)"
        }),
    );
    assert_eq!(mv_table(&session, "mv-src").variables[2].cells[0].active_number(), Some(1.0));
    assert_eq!(mv_table(&session, "mv-src").variables[2].cells[2].active_number(), Some(0.0));

    // Also add downstream SelectAndTransform with filter_formula and derived column using "Placebo".
    ok_cmd(
        &mut session,
        "transform.run",
        json!({
            "sheet_id": "mv-filtered",
            "source_sheet_id": "mv-src",
            "kind": "select_and_transform",
            "target_archetype": "MultipleVariables",
            "filter_formula": "[Arm] != \"Placebo\"",
            "derived_columns": [
                { "title": "CountPlacebo", "formula": "countif([Arm], \"Placebo\")" }
            ]
        }),
    );
    let filt_before = rs(&session, "mv-filtered");
    let TableArchetype::MultipleVariables(filt_before_mv) = &filt_before.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected MV analyzable_data");
    };
    assert_eq!(filt_before_mv.row_count(), 2);

    // Recode "Placebo" -> "Vehicle"; formulas must be rewritten and stay valid after recalculate.
    let recode = ok_cmd(
        &mut session,
        "table.recodeLevels",
        json!({
            "sheet_id": "mv-src",
            "col": 0,
            "mappings": [{ "from": "Placebo", "to": "Vehicle" }]
        }),
    );
    assert_eq!(recode.payload["updated_formula_literals"], json!(3));

    let recalc = ok_cmd(&mut session, "project.recalculate", json!({}));
    assert_eq!(recalc.payload["failed_count"], json!(0));

    let mv = mv_table(&session, "mv-src");
    let VariableSource::Calculated { formula, .. } = &mv.variables[2].source else {
        panic!("expected calculated variable");
    };
    assert_eq!(formula, "IF([Arm] = \"Vehicle\", 1, 0)");
    assert_eq!(mv.variables[2].cells[0].active_number(), Some(1.0));
    assert_eq!(mv.variables[2].cells[2].active_number(), Some(0.0));
    let filt_after = rs(&session, "mv-filtered");
    let TableArchetype::MultipleVariables(filt_after_mv) = &filt_after.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected MV analyzable_data");
    };
    assert_eq!(filt_after_mv.row_count(), 2);
    let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, .. }) = &filt_after.analysis.kind else {
        panic!("expected SelectAndTransform");
    };
    assert_eq!(filter_formula.as_deref(), Some("[Arm] != \"Vehicle\""));
    assert_eq!(derived_columns[0].formula, "countif([Arm], \"Vehicle\")");
}

#[test]
fn cb069_uniform_random_sample_skips_blank_rows_and_reports_eligible_population() {
    let mut doc = ProjectDocument::new("Uniform Blank Rows").unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-rs", "Sample Info").unwrap()).unwrap();
    let mut col = col_sheet("col-sparse", "Sparse", &[("A", &[1.0, 2.0, 3.0, 4.0]), ("B", &[10.0, 20.0, 30.0, 40.0])]);
    col.info_sheet_id = Some(SheetId::new("info-rs"));
    // Expand to 10 rows with 6 trailing blank/empty rows.
    let TableArchetype::Column(c) = &mut col.archetype else { panic!("expected Column") };
    c.row_titles.resize(10, String::new());
    for data_col in &mut c.data_sets {
        data_col.ensure_rows(10, 1).unwrap();
    }
    doc.add_data_sheet(col).unwrap();

    let mut session = Session::from_document(doc);

    // Requesting more rows than the 4 active rows must fail cleanly instead of drawing trailing blanks.
    assert_err_code(
        &mut session,
        "table.randomSampleRows",
        json!({
            "source_sheet_id": "col-sparse",
            "sample_size": 6,
            "seed": 11,
            "sheet_id": "col-too-big"
        }),
        ErrorCode::BadInput,
    );

    // Sampling 3 rows must return 3 active non-blank rows and record population_size = 4.
    let out = ok_cmd(
        &mut session,
        "table.randomSampleRows",
        json!({
            "source_sheet_id": "col-sparse",
            "sample_size": 3,
            "seed": 11,
            "sheet_id": "col-sample"
        }),
    );
    assert_eq!(out.payload["row_count"], json!(3));
    assert_eq!(out.payload["population_size"], json!(4));
    assert_eq!(info(&session, "info-rs").get_constant("sample.population_size").map(|c| &c.value), Some(&ConstantValue::Text("4".into())));

    let TableArchetype::Column(sampled) = &ds(&session, "col-sample").archetype else { panic!("expected Column") };
    for r in 0..3 {
        assert!(sampled.data_sets[0].cells[r][0].active_number().is_some(), "sampled row {r} in col A must not be blank");
        assert!(sampled.data_sets[1].cells[r][0].active_number().is_some(), "sampled row {r} in col B must not be blank");
    }
}

fn seed_extract_roles_mv_session() -> Session {
    let time = num_cells(&[0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]);
    let group = txt_cells(&["Vehicle", "Vehicle", "Vehicle", "Vehicle", "Drug", "Drug", "Drug", "Drug"]);
    let rep = txt_cells(&["R1", "R1", "R2", "R2", "R1", "R1", "R2", "R2"]);
    let signal = num_cells(&[10.0, 20.0, 12.0, 22.0, 30.0, 60.0, 34.0, 64.0]);
    session_with(
        "R17.12 Extract Roles",
        vec![mv_sheet(
            "mv1",
            "Assay",
            &[],
            &[
                ("Time", None, &time),
                ("Arm", Some(VariableRole::Categorical), &group),
                ("Rep", Some(VariableRole::Categorical), &rep),
                ("Signal", None, &signal),
            ],
        )],
    )
}

fn bound_role_x(session: &Session, sheet_id: &str) -> Option<ExtractColumnRef> {
    let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(ref b), .. }) = rs(session, sheet_id).analysis.kind else {
        return None;
    };
    b.x.clone()
}

#[test]
fn r17_12_extract_roles_dispatch_canonicalize_insert_and_categorical_order() {
    let mut session = seed_extract_roles_mv_session();

    // 1. analysis.add with ExtractColumnRef::Index inputs -> canonicalized to ExtractColumnRef::Name
    ok_cmd(
        &mut session,
        "analysis.add",
        json!({
            "sheet_id": "tr-xy-idx",
            "source_sheet_id": "mv1",
            "kind": "select_and_transform",
            "target_archetype": "Xy",
            "roles": { "x": 0, "response": 3, "group": 1, "replicate": 2 }
        }),
    );
    let r_idx = rs(&session, "tr-xy-idx");
    assert_eq!(r_idx.status, ResultStatus::UpToDate);
    assert_eq!(
        r_idx.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            filter_formula: None,
            target_archetype: TableKind::Xy,
            derived_columns: Vec::new(),
            complete_rows_only: false,
            subject_column: None,
            row_title_column: None,
            contingency_count_column: None,
            include_variable_name_prefixes: false,
            roles: Some(ExtractRoleBindings {
                x: Some(ExtractColumnRef::Name("Time".into())),
                response: Some(ExtractColumnRef::Name("Signal".into())),
                group: Some(ExtractColumnRef::Name("Arm".into())),
                row_factor: None,
                column_factor: None,
                replicate: Some(ExtractColumnRef::Name("Rep".into())),
                subject: None,
            }),
        })
    );
    let TableArchetype::Xy(xy_out) = &r_idx.analyzable_data.as_ref().unwrap().archetype else { panic!("expected Xy") };
    assert_eq!(xy_out.x_title, "Time");
    assert_eq!((xy_out.data_sets.len(), xy_out.y_subcolumn_mode), (2, SubcolumnMode::RawReplicates(2)));
    assert_eq!((xy_out.data_sets[0].title.as_str(), xy_out.data_sets[1].title.as_str()), ("Vehicle", "Drug"));
    assert_eq!(xy_out.data_sets[0].cells[1][0].active_number(), Some(20.0));
    assert_eq!(xy_out.data_sets[1].cells[1][1].active_number(), Some(64.0));

    // Methods report describes bound roles in plain English.
    let report = generate_methods_report(session.document(), &SheetId::new("tr-xy-idx"), ReportFormat::PlainText).unwrap();
    assert!(report.contains("X: Time") && report.contains("Response: Signal"));
    assert!(report.contains("Group: Arm") && report.contains("Replicate: Rep"));

    // 2. table.setCategoricalOrder live recompute updates dataset order on extracted XY datasets.
    ok_cmd(&mut session, "table.setCategoricalOrder", json!({ "sheet_id": "mv1", "col": "Arm", "levels": ["Drug", "Vehicle"] }));
    let TableArchetype::Xy(xy_ordered) = &rs(&session, "tr-xy-idx").analyzable_data.as_ref().unwrap().archetype else { panic!("expected Xy") };
    assert_eq!((xy_ordered.data_sets[0].title.as_str(), xy_ordered.data_sets[1].title.as_str()), ("Drug", "Vehicle"));
    assert_eq!(xy_ordered.data_sets[0].cells[1][0].active_number(), Some(60.0));
    assert_eq!(xy_ordered.data_sets[1].cells[1][0].active_number(), Some(20.0));

    // 3. Inserting a new column before bound columns does not rebind ExtractRoleBindings.
    let mut shifted_doc = session.document().clone();
    let mv_ds = shifted_doc.data_sheet_mut(&SheetId::new("mv1")).unwrap();
    let TableArchetype::MultipleVariables(mv) = &mut mv_ds.archetype else { panic!("expected MV") };
    let mut inserted = VariableColumn::new("Batch", 8).unwrap();
    inserted.cells = txt_cells(&["B1"; 8]).into();
    mv.variables.insert(0, inserted);
    let mut shifted_session = Session::from_document(shifted_doc);
    ok_cmd(&mut shifted_session, "analysis.run", json!({ "sheet_id": "tr-xy-idx" }));
    let r_after_insert = rs(&shifted_session, "tr-xy-idx");
    assert_eq!(r_after_insert.status, ResultStatus::UpToDate);
    let TableArchetype::Xy(xy_after_insert) = &r_after_insert.analyzable_data.as_ref().unwrap().archetype else { panic!("expected Xy") };
    assert_eq!(xy_after_insert.x_title, "Time");
    assert_eq!(xy_after_insert.data_sets[0].cells[1][0].active_number(), Some(60.0));
    assert_eq!(xy_after_insert.data_sets[1].cells[1][0].active_number(), Some(20.0));
}

#[test]
fn r17_12_extract_roles_rename_undo_clear_and_save_reopen() {
    let mut session = seed_extract_roles_mv_session();

    ok_cmd(
        &mut session,
        "analysis.add",
        json!({
            "sheet_id": "tr-xy-idx",
            "source_sheet_id": "mv1",
            "kind": "select_and_transform",
            "target_archetype": "Xy",
            "roles": { "x": 0, "response": 3, "group": 1, "replicate": 2 }
        }),
    );

    // 1. table.setTitles rename propagation updates ExtractColumnRef::Name and recomputes, and rejects collisions/clearing.
    assert_err_code(&mut session, "table.setTitles", json!({ "sheet_id": "mv1", "col": 0, "title": "" }), ErrorCode::Conflict);
    assert_err_code(&mut session, "table.setTitles", json!({ "sheet_id": "mv1", "col": 1, "title": "Time" }), ErrorCode::Conflict);

    ok_cmd(&mut session, "table.setTitles", json!({ "sheet_id": "mv1", "col": 0, "title": "TimeHr" }));
    assert_eq!(rs(&session, "tr-xy-idx").status, ResultStatus::UpToDate);
    assert_eq!(bound_role_x(&session, "tr-xy-idx"), Some(ExtractColumnRef::Name("TimeHr".into())));
    let TableArchetype::Xy(xy_renamed) = &rs(&session, "tr-xy-idx").analyzable_data.as_ref().unwrap().archetype else { panic!("expected Xy") };
    assert_eq!(xy_renamed.x_title, "TimeHr");

    // 2. Undo/redo restores previous title & ExtractRoleBindings cleanly.
    ok_typed(&mut session, undo_cmd());
    assert_eq!(bound_role_x(&session, "tr-xy-idx"), Some(ExtractColumnRef::Name("Time".into())));
    ok_typed(&mut session, redo_cmd());
    assert_eq!(bound_role_x(&session, "tr-xy-idx"), Some(ExtractColumnRef::Name("TimeHr".into())));

    // 3. analysis.run with Name inputs + analysis.updateParams clearing roles with null.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "tr-col",
            "source_sheet_id": "mv1",
            "kind": "select_and_transform",
            "target_archetype": "Column",
            "roles": { "group": "Arm", "response": "Signal", "subject": "Rep" }
        }),
    );
    let TableArchetype::Column(col_out) = &rs(&session, "tr-col").analyzable_data.as_ref().unwrap().archetype else { panic!("expected Column") };
    assert_eq!(col_out.data_sets.len(), 2);
    assert_eq!(col_out.design_hint, curvebook_doc::ColumnDesignHint::PairedRepeatedMeasures);

    ok_cmd(
        &mut session,
        "analysis.updateParams",
        json!({
            "sheet_id": "tr-col",
            "selected_data_sets": [1, 3],
            "params": {
                "target_archetype": "Column",
                "roles": null,
                "subject_column": 2
            }
        }),
    );
    let r_cleared = rs(&session, "tr-col");
    assert_eq!(r_cleared.status, ResultStatus::UpToDate);
    if let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles, subject_column, .. }) = &r_cleared.analysis.kind {
        assert_eq!(*roles, None);
        assert_eq!(*subject_column, Some(2));
    } else {
        panic!("expected SelectAndTransform");
    }

    // 4. .curvebook save and reopen preserves ExtractRoleBindings and result output.
    let tmp = TempWorkspace::new("r17-12-roles");
    let archive_path = tmp.workdir.join("extract_roles.curvebook");
    let reopened = save_and_reopen(&mut session, &archive_path);
    let r_reopened = rs(&reopened, "tr-xy-idx");
    assert_eq!(r_reopened.status, ResultStatus::UpToDate);
    assert_eq!(r_reopened.analysis.kind, rs(&session, "tr-xy-idx").analysis.kind);
}

#[test]
fn r17_12_extract_roles_validation_rejects_invalid_bindings() {
    let mut session = session_with(
        "R17.12 Validation",
        vec![
            mv_sheet(
                "mv-dup",
                "DupTitles",
                &[],
                &[
                    ("X", None, &num_cells(&[1.0, 2.0])),
                    ("Dup", None, &num_cells(&[3.0, 4.0])),
                    ("Dup", None, &num_cells(&[5.0, 6.0])),
                    ("Subj", Some(VariableRole::Categorical), &txt_cells(&["S1", "S2"])),
                ],
            ),
            col_sheet("col-src", "NonMV", &[("A", &[1.0, 2.0])]),
        ],
    );

    // Unknown variable name
    assert_err_code(
        &mut session,
        "analysis.add",
        json!({
            "source_sheet_id": "mv-dup", "kind": "select_and_transform", "target_archetype": "Xy",
            "roles": { "x": "X", "response": "DoesNotExist" }
        }),
        ErrorCode::BadInput,
    );

    // Ambiguous duplicate variable title
    assert_err_code(
        &mut session,
        "analysis.add",
        json!({
            "source_sheet_id": "mv-dup", "kind": "select_and_transform", "target_archetype": "Xy",
            "roles": { "x": "X", "response": "Dup" }
        }),
        ErrorCode::BadInput,
    );

    // Out-of-range index
    assert_err_code(
        &mut session,
        "analysis.add",
        json!({
            "source_sheet_id": "mv-dup", "kind": "select_and_transform", "target_archetype": "Xy",
            "roles": { "x": 0, "response": 99 }
        }),
        ErrorCode::BadInput,
    );

    // Conflict when both roles.subject and legacy subject_column are set
    assert_err_code(
        &mut session,
        "analysis.add",
        json!({
            "source_sheet_id": "mv-dup", "kind": "select_and_transform", "target_archetype": "Column",
            "subject_column": 3,
            "roles": { "group": "Subj", "response": "X", "subject": "Subj" }
        }),
        ErrorCode::BadInput,
    );

    // Conflict on non-MultipleVariables source sheet
    assert_err_code(
        &mut session,
        "analysis.add",
        json!({
            "source_sheet_id": "col-src", "kind": "select_and_transform", "target_archetype": "Xy",
            "roles": { "x": 0, "response": 0 }
        }),
        ErrorCode::Conflict,
    );

    // Index on duplicate-titled column stays ExtractColumnRef::Index rather than canonicalizing to ambiguous Name
    ok_cmd(
        &mut session,
        "analysis.add",
        json!({
            "sheet_id": "tr-dup-idx",
            "source_sheet_id": "mv-dup",
            "kind": "select_and_transform",
            "target_archetype": "Xy",
            "roles": { "x": 0, "response": 1 }
        }),
    );
    if let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(ref b), .. }) = rs(&session, "tr-dup-idx").analysis.kind {
        assert_eq!(b.x, Some(ExtractColumnRef::Name("X".into())));
        assert_eq!(b.response, Some(ExtractColumnRef::Index(1)));
    } else {
        panic!("expected ExtractRoleBindings");
    }
}

#[test]
fn extract_role_pivot_reorder_preserves_downstream_dataset_selection() {
    let mut session = seed_extract_roles_mv_session();
    ok_cmd(
        &mut session,
        "analysis.add",
        json!({
            "sheet_id": "pivot", "source_sheet_id": "mv1", "kind": "select_and_transform", "target_archetype": "Xy",
            "roles": { "x": "Time", "response": "Signal", "group": "Arm", "replicate": "Rep" }
        }),
    );
    ok_cmd(
        &mut session,
        "stats.run",
        json!({
            "sheet_id": "vehicle-stats", "source_sheet_id": "pivot", "kind": "descriptive_stats", "selected_data_sets": [0]
        }),
    );
    let before = rs(&session, "vehicle-stats").tabs.clone();
    assert_eq!(before[0].column_headers, ["Vehicle"]);

    ok_cmd(&mut session, "table.setCategoricalOrder", json!({ "sheet_id": "mv1", "col": "Arm", "levels": ["Drug", "Vehicle"] }));
    let after = rs(&session, "vehicle-stats");
    assert_eq!(after.status, ResultStatus::UpToDate);
    assert_eq!(after.analysis.selected_data_sets, [1]);
    assert_eq!(after.tabs, before);
    ok_typed(&mut session, undo_cmd());
    assert_eq!(rs(&session, "vehicle-stats").analysis.selected_data_sets, [0]);
    ok_typed(&mut session, redo_cmd());
    ok_cmd(&mut session, "analysis.run", json!({ "sheet_id": "pivot" }));
    assert_eq!(rs(&session, "vehicle-stats").analysis.selected_data_sets, [1]);
    assert_eq!(rs(&session, "vehicle-stats").tabs, before);
}

#[test]
fn extract_role_stays_on_derived_response_after_source_rename() {
    let mut session = seed_extract_roles_mv_session();
    ok_cmd(
        &mut session,
        "analysis.add",
        json!({
            "sheet_id": "pivot", "source_sheet_id": "mv1", "kind": "select_and_transform", "target_archetype": "Xy",
            "derived_columns": [{ "title": "Signal", "formula": "Signal * 2" }],
            "roles": { "x": "Time", "response": "Signal", "group": "Arm", "replicate": "Rep" }
        }),
    );
    let before = rs(&session, "pivot").analyzable_data.as_ref().unwrap().archetype.clone();
    let TableArchetype::Xy(xy) = &before else { panic!("expected XY pivot") };
    assert_eq!(xy.data_sets[0].cells[0][0].active_number(), Some(20.0));

    ok_cmd(&mut session, "table.setTitles", json!({ "sheet_id": "mv1", "col": 3, "title": "RawSignal" }));
    let after = rs(&session, "pivot");
    assert_eq!(after.status, ResultStatus::UpToDate);
    assert_eq!(after.analyzable_data.as_ref().unwrap().archetype, before);
    let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(roles), .. }) = &after.analysis.kind else {
        panic!("expected explicit roles");
    };
    assert_eq!(roles.response, Some(ExtractColumnRef::Name("Signal".into())));
}

#[test]
fn insert_column_before_populated_columns_preserves_saved_descriptive_mean() {
    let mut session = session_with(
        "Insert Column Preserves Analysis",
        vec![col_sheet("c1", "Data", &[("Low", &[1.0, 2.0, 3.0]), ("High", &[100.0, 200.0, 300.0])])],
    );
    ok_cmd(
        &mut session,
        "stats.run",
        json!({
            "sheet_id": "desc",
            "source_sheet_id": "c1",
            "kind": "descriptive_stats",
            "selected_data_sets": [1]
        }),
    );
    assert_eq!(rs(&session, "desc").status, ResultStatus::UpToDate);
    assert!((scalar(&session, "desc", "Mean") - 200.0).abs() < 1e-12);

    ok_cmd(&mut session, "table.insertColumn", json!({ "sheet_id": "c1", "at_col": 0, "title": "Blank" }));
    let after = rs(&session, "desc");
    assert_eq!(after.status, ResultStatus::UpToDate);
    assert_eq!(after.analysis.selected_data_sets, vec![2]);
    assert!((scalar(&session, "desc", "Mean") - 200.0).abs() < 1e-12);

    ok_typed(&mut session, undo_cmd());
    assert_eq!(rs(&session, "desc").status, ResultStatus::UpToDate);
    assert_eq!(rs(&session, "desc").analysis.selected_data_sets, vec![1]);
    assert!((scalar(&session, "desc", "Mean") - 200.0).abs() < 1e-12);
}

#[test]
fn insert_rows_shifts_outbound_live_link_source_and_rejects_mid_range_split() {
    let mut session = session_with(
        "Insert Rows Outbound Link",
        vec![col_sheet("src", "Source", &[("V", &[11.0, 22.0, 33.0])]), col_sheet("dst", "Dest", &[("Out", &[0.0, 0.0])])],
    );
    ok_cmd(
        &mut session,
        "table.pasteLink",
        json!({
            "source_sheet_id": "src",
            "target_sheet_id": "dst",
            "source_range": {
                "start": { "row": 1, "col": 0, "subcol": 0 },
                "end": { "row": 2, "col": 0, "subcol": 0 }
            },
            "start_row": 0,
            "start_col": 0,
            "link_id": "lnk-out"
        }),
    );
    let dst_vals = |s: &Session| -> Vec<Option<f64>> {
        let d = ds(s, "dst");
        (0..d.archetype.row_count()).map(|r| d.cell(CellCoord::new(r, 0, 0)).and_then(Cell::active_number)).collect()
    };
    assert_eq!(dst_vals(&session), vec![Some(22.0), Some(33.0)]);

    // Inserting a blank row above the linked source range shifts the outbound source range down
    // and preserves the linked destination values (22 stays 22).
    ok_cmd(&mut session, "table.insertRows", json!({ "sheet_id": "src", "at_row": 0, "count": 1 }));
    assert_eq!(dst_vals(&session), vec![Some(22.0), Some(33.0)]);
    let LinkSource::InternalSheet { range, .. } = &ds(&session, "dst").linked_regions[0].spec.source else {
        panic!("expected internal sheet link source");
    };
    assert_eq!(*range, SheetCellRange::new(CellCoord::new(2, 0, 0), CellCoord::new(3, 0, 0)));

    // Reactivity tracks the shifted source coordinates.
    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "src", "row": 2, "col": 0, "value": 220.0 }));
    assert_eq!(dst_vals(&session), vec![Some(220.0), Some(33.0)]);

    // Inserting a row that splits the outbound linked source range (2..=3 at row 3) is rejected explicitly.
    let err = err_cmd(&mut session, "table.insertRows", json!({ "sheet_id": "src", "at_row": 3, "count": 1 }));
    assert_eq!(err.code, ErrorCode::BadInput);
    assert!(err.message().contains("lnk-out"), "expected error naming link ID, got {}", err.message());
    assert_eq!(ds(&session, "src").archetype.row_count(), 4);
    assert_eq!(dst_vals(&session), vec![Some(220.0), Some(33.0)]);
    let LinkSource::InternalSheet { range, .. } = &ds(&session, "dst").linked_regions[0].spec.source else {
        panic!("expected internal sheet link source");
    };
    assert_eq!(*range, SheetCellRange::new(CellCoord::new(2, 0, 0), CellCoord::new(3, 0, 0)));
}

#[test]
fn insert_column_remaps_and_guards_outbound_live_links() {
    let src = col_sheet("src", "Source", &[("A", &[10.0, 20.0]), ("B", &[100.0, 200.0])]);
    let dst = col_sheet("dst", "Dest", &[("Linked", &[0.0, 0.0])]);
    let dst_multi = col_sheet("dst-multi", "DestMulti", &[("C0", &[0.0, 0.0]), ("C1", &[0.0, 0.0])]);
    let mut session = session_with("CB-198 Outbound Column Links", vec![src, dst, dst_multi]);

    ok_cmd(
        &mut session,
        "table.pasteLink",
        json!({
            "target_sheet_id": "dst",
            "source_sheet_id": "src",
            "source_range": { "start": { "row": 0, "col": 1, "subcol": 0 }, "end": { "row": 1, "col": 1, "subcol": 0 } },
            "start_row": 0,
            "start_col": 0,
            "link_id": "lnk-col-b"
        }),
    );
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "dst", "sheet_id": "desc", "kind": "descriptive_stats" }));
    assert!((find_tab_metric(&session, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);

    // Inserting a column before A moves original B from col 1 to col 2; link must follow and keep mean = 150.
    ok_cmd(&mut session, "table.insertColumn", json!({ "sheet_id": "src", "at_col": 0, "title": "Prepended" }));
    assert_eq!(rs(&session, "desc").status, ResultStatus::UpToDate);
    assert!((find_tab_metric(&session, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);
    let LinkSource::InternalSheet { range, .. } = &ds(&session, "dst").linked_regions[0].spec.source else {
        panic!("expected internal sheet link");
    };
    assert_eq!(*range, SheetCellRange::new(CellCoord::new(0, 2, 0), CellCoord::new(1, 2, 0)));

    // Frozen destination must reject inserting a column before its linked source range.
    ok_cmd(&mut session, "sheet.freeze", json!({ "sheet_id": "dst" }));
    let err_frozen = err_cmd(&mut session, "table.insertColumn", json!({ "sheet_id": "src", "at_col": 0, "title": "Blocked" }));
    assert_eq!(err_frozen.code, ErrorCode::FrozenSheet);
    ok_cmd(&mut session, "sheet.unfreeze", json!({ "sheet_id": "dst" }));

    // Inserting a column inside the middle of a multi-column linked source range (cols 1..=2 at col 2) is rejected.
    ok_cmd(
        &mut session,
        "table.pasteLink",
        json!({
            "target_sheet_id": "dst-multi",
            "source_sheet_id": "src",
            "source_range": { "start": { "row": 0, "col": 1, "subcol": 0 }, "end": { "row": 1, "col": 2, "subcol": 0 } },
            "start_row": 0,
            "start_col": 0,
            "link_id": "lnk-multi"
        }),
    );
    let err_split = err_cmd(&mut session, "table.insertColumn", json!({ "sheet_id": "src", "at_col": 2, "title": "Split" }));
    assert_eq!(err_split.code, ErrorCode::BadInput);
    assert!(err_split.message().contains("lnk-multi"), "got {}", err_split.message());
}

#[test]
fn insert_column_remaps_multivariate_graph_channels() {
    let sheet = mv_sheet(
        "mv-g",
        "MV Graph",
        &[],
        &[
            ("V0", None, &num_cells(&[1.0, 2.0])),
            ("V1", None, &num_cells(&[10.0, 20.0])),
            ("V2", None, &num_cells(&[100.0, 200.0])),
            ("Grp", Some(VariableRole::Categorical), &txt_cells(&["A", "B"])),
            ("Sz", None, &num_cells(&[5.0, 10.0])),
            ("Lbl", Some(VariableRole::Label), &txt_cells(&["P1", "P2"])),
        ],
    );
    let mut doc = ProjectDocument::new("CB-203 MV Graph Insert Column").unwrap();
    let mut spec = GraphSpec::default_for_data_sheet(&sheet);
    spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 1,
        y_column: 2,
        color: ColorChannelMapping::Categorical { column: 3, palette: PaletteId::OkabeIto, level_order_override: None },
        size: SizeChannelMapping::Variable { column: 4, min_radius_pt: 3.0, max_radius_pt: 12.0 },
        label_column: Some(5),
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    doc.add_data_sheet(sheet).unwrap();
    doc.add_graph_sheet(GraphSheet {
        id: SheetId::new("g-mv"),
        title: String::from("MV Scatter"),
        initialized: true,
        spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();
    let mut session = Session::from_document(doc);

    ok_cmd(&mut session, "table.insertColumn", json!({ "sheet_id": "mv-g", "at_col": 0, "title": "Blank" }));
    let mv_enc = gs(&session, "g-mv").spec.multivariate.as_ref().expect("multivariate encoding must survive");
    assert_eq!(mv_enc.x_column, 2);
    assert_eq!(mv_enc.y_column, 3);
    assert_eq!(mv_enc.label_column, Some(6));
    assert!(matches!(mv_enc.color, ColorChannelMapping::Categorical { column: 4, .. }));
    assert!(matches!(mv_enc.size, SizeChannelMapping::Variable { column: 5, .. }));
    let mv = mv_table(&session, "mv-g");
    assert_eq!(mv.variables[mv_enc.x_column].title, "V1");
    assert_eq!(mv.variables[mv_enc.y_column].title, "V2");
    assert_eq!(mv.variables[mv_enc.x_column].cells[0].active_number(), Some(10.0));
    assert_eq!(mv.variables[mv_enc.y_column].cells[0].active_number(), Some(100.0));
}

#[test]
fn insert_rows_outbound_live_link_policy_shared_across_paste_link_and_csv() {
    // 1. table.paste with mode = insert_rows
    let src = col_sheet("src", "Source", &[("A", &[100.0, 200.0])]);
    let dst = col_sheet("dst", "Dest", &[("Linked", &[0.0, 0.0])]);
    let feed = col_sheet("feed", "Feed", &[("F", &[55.0])]);
    let mut session = session_with("CB-206 Paste InsertRows", vec![src, dst, feed]);
    ok_cmd(
        &mut session,
        "table.pasteLink",
        json!({
            "target_sheet_id": "dst",
            "source_sheet_id": "src",
            "source_range": { "start": { "row": 0, "col": 0, "subcol": 0 }, "end": { "row": 1, "col": 0, "subcol": 0 } },
            "start_row": 0,
            "start_col": 0,
            "link_id": "lnk-p"
        }),
    );
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "dst", "sheet_id": "desc", "kind": "descriptive_stats" }));
    assert!((find_tab_metric(&session, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);

    ok_cmd(&mut session, "table.paste", json!({ "sheet_id": "src", "rows": [[99.0]], "start_row": 0, "start_col": 0, "mode": "insert_rows" }));
    assert_eq!(rs(&session, "desc").status, ResultStatus::UpToDate);
    assert!((find_tab_metric(&session, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);

    // Mid-range paste insert_rows (row 2 splits 1..=2) must be rejected cleanly without mutating src.
    let err_mid =
        err_cmd(&mut session, "table.paste", json!({ "sheet_id": "src", "rows": [[77.0]], "start_row": 2, "start_col": 0, "mode": "insert_rows" }));
    assert_eq!(err_mid.code, ErrorCode::BadInput);
    assert_eq!(ds(&session, "src").archetype.row_count(), 3);
    assert!((find_tab_metric(&session, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);

    // 2. table.pasteLink with mode = insert_rows into src shifts outbound link to dst
    ok_cmd(
        &mut session,
        "table.pasteLink",
        json!({
            "target_sheet_id": "src",
            "source_sheet_id": "feed",
            "source_range": { "start": { "row": 0, "col": 0, "subcol": 0 }, "end": { "row": 0, "col": 0, "subcol": 0 } },
            "start_row": 0,
            "start_col": 0,
            "mode": "insert_rows",
            "link_id": "lnk-feed"
        }),
    );
    assert!((find_tab_metric(&session, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);

    // 3. table.importCsv with mode = insert_rows into a fresh src -> dst link
    let src2 = col_sheet("src2", "Source2", &[("A", &[100.0, 200.0])]);
    let dst2 = col_sheet("dst2", "Dest2", &[("Linked", &[0.0, 0.0])]);
    let mut sess_csv = session_with("CB-206 CSV InsertRows", vec![src2, dst2]);
    ok_cmd(
        &mut sess_csv,
        "table.pasteLink",
        json!({
            "target_sheet_id": "dst2",
            "source_sheet_id": "src2",
            "source_range": { "start": { "row": 0, "col": 0, "subcol": 0 }, "end": { "row": 1, "col": 0, "subcol": 0 } },
            "start_row": 0,
            "start_col": 0,
            "link_id": "lnk-csv"
        }),
    );
    ok_cmd(&mut sess_csv, "stats.run", json!({ "source_sheet_id": "dst2", "sheet_id": "desc2", "kind": "descriptive_stats" }));
    assert!((find_tab_metric(&sess_csv, "desc2", "Mean").unwrap() - 150.0).abs() < 1e-9);
    ok_cmd(
        &mut sess_csv,
        "table.importCsv",
        json!({ "sheet_id": "src2", "csv": "99\n", "has_header": false, "start_row": 0, "start_col": 0, "mode": "insert_rows" }),
    );
    assert!((find_tab_metric(&sess_csv, "desc2", "Mean").unwrap() - 150.0).abs() < 1e-9);
    let err_csv_mid = err_cmd(
        &mut sess_csv,
        "table.importCsv",
        json!({ "sheet_id": "src2", "csv": "88\n", "has_header": false, "start_row": 2, "start_col": 0, "mode": "insert_rows" }),
    );
    assert_eq!(err_csv_mid.code, ErrorCode::BadInput);
    assert_eq!(ds(&sess_csv, "src2").archetype.row_count(), 3);
}

#[test]
fn extract_and_rearrange_role_persists_canonical_title_and_resists_confusable_variable() {
    let mv = mv_sheet("mv-role", "Roles", &[], &[("Time", None, &num_cells(&[1.0, 2.0])), ("Y", None, &num_cells(&[10.0, 20.0]))]);
    let mut session = session_with("CB-208 Extract Role", vec![mv]);

    // Case-insensitive role name "time" must canonicalize to "Time" on persistence.
    ok_cmd(
        &mut session,
        "transform.run",
        json!({
            "sheet_id": "ext-xy",
            "source_sheet_id": "mv-role",
            "kind": "select_and_transform",
            "target_archetype": "Xy",
            "roles": { "x": "time", "response": "Y" }
        }),
    );
    let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(saved_roles), .. }) = &rs(&session, "ext-xy").analysis.kind
    else {
        panic!("expected saved SelectAndTransform roles");
    };
    assert_eq!(saved_roles.x, Some(ExtractColumnRef::Name(String::from("Time"))));

    let extract_x_vals = |s: &Session| -> Vec<Option<f64>> {
        let derived = rs(s, "ext-xy").analyzable_data.as_ref().expect("derived XY sheet");
        let TableArchetype::Xy(xy) = &derived.archetype else { panic!("expected Xy") };
        xy.x_cells.iter().map(|row| row[0].active_number()).collect()
    };
    assert_eq!(extract_x_vals(&session), vec![Some(1.0), Some(2.0)]);

    // Creating a distinct calculated variable named `time` = Time*60 must NOT hijack `roles.x`.
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-role", "title": "time", "formula": "Time*60" }));
    assert_eq!(rs(&session, "ext-xy").status, ResultStatus::UpToDate);
    assert_eq!(extract_x_vals(&session), vec![Some(1.0), Some(2.0)]);

    // Inserting a column with an exact colliding title `Time` must be rejected with Conflict.
    let err_dup = err_cmd(&mut session, "table.insertColumn", json!({ "sheet_id": "mv-role", "at_col": 0, "title": "Time" }));
    assert_eq!(err_dup.code, ErrorCode::Conflict);

    // Even for a legacy/uncanonicalized saved role `roles.x = "time"`, creating a confusable `time` variable is rejected.
    let mv2 = mv_sheet("mv-legacy", "LegacyRoles", &[], &[("Time", None, &num_cells(&[1.0, 2.0])), ("Y", None, &num_cells(&[10.0, 20.0]))]);
    let mut sess2 = session_with("CB-208 Legacy Uncanonicalized Role", vec![mv2]);
    ok_cmd(
        &mut sess2,
        "transform.run",
        json!({
            "sheet_id": "ext-leg",
            "source_sheet_id": "mv-legacy",
            "kind": "select_and_transform",
            "target_archetype": "Xy",
            "roles": { "x": "Time", "response": "Y" }
        }),
    );
    let mut legacy_doc = sess2.document().clone();
    if let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(r), .. }) =
        &mut legacy_doc.result_sheet_mut(&SheetId::new("ext-leg")).unwrap().analysis.kind
    {
        r.x = Some(ExtractColumnRef::Name(String::from("time")));
    }
    let mut sess2 = Session::from_document(legacy_doc);
    let err_hijack = err_cmd(&mut sess2, "table.setCalculatedVariable", json!({ "sheet_id": "mv-legacy", "title": "time", "formula": "Time*60" }));
    assert_eq!(err_hijack.code, ErrorCode::Conflict);
}

#[test]
fn insert_column_preserves_calculated_column_positional_aliases_and_guards_collisions() {
    let mv = mv_sheet(
        "mv-alias",
        "Aliases",
        &[],
        &[("Alpha", None, &num_cells(&[1.0])), ("Beta", None, &num_cells(&[10.0])), ("Gamma", None, &num_cells(&[100.0]))],
    );
    let mut session = session_with("CB-215 Calculated Alias", vec![mv]);
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-alias", "title": "DerivedAlias", "formula": "C*10" }));
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-alias", "title": "DerivedIdx", "formula": "col(2)*10" }));
    assert_eq!(mv_table(&session, "mv-alias").variables[3].cells[0].active_number(), Some(1000.0));
    assert_eq!(mv_table(&session, "mv-alias").variables[4].cells[0].active_number(), Some(1000.0));

    // Insert blank column before Beta (at_col = 1): Gamma shifts from col 2 (C) to col 3 (D).
    ok_cmd(&mut session, "table.insertColumn", json!({ "sheet_id": "mv-alias", "at_col": 1, "title": "Inserted" }));
    let mv_after = mv_table(&session, "mv-alias");
    assert_eq!(mv_after.variables[4].cells[0].active_number(), Some(1000.0));
    assert_eq!(mv_after.variables[5].cells[0].active_number(), Some(1000.0));

    // Inserting a column titled `Gamma` before col 3 would shadow title-based references — verify guard works.
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-alias", "title": "ByTitle", "formula": "Gamma*2" }));
    let err_shadow = err_cmd(&mut session, "table.insertColumn", json!({ "sheet_id": "mv-alias", "at_col": 0, "title": "Gamma" }));
    assert_eq!(err_shadow.code, ErrorCode::Conflict);
}

#[test]
fn recode_levels_rewrites_case_insensitive_and_alias_column_refs() {
    let mv = mv_sheet("mv-rec", "RecodeAlias", &[], &[("Arm", Some(VariableRole::Categorical), &txt_cells(&["Placebo", "Drug"]))]);
    let mut session = session_with("CB-226 Recode Alias", vec![mv]);
    for (title, formula) in [
        ("Exact", "IF([Arm] = \"Placebo\", 1, 0)"),
        ("ByIdx", "IF(col(0) = \"Placebo\", 1, 0)"),
        ("Lower", "IF([arm] = \"Placebo\", 1, 0)"),
        ("Alias", "IF(A = \"Placebo\", 1, 0)"),
    ] {
        ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-rec", "title": title, "formula": formula }));
    }
    ok_cmd(
        &mut session,
        "transform.run",
        json!({
            "sheet_id": "st-rec",
            "source_sheet_id": "mv-rec",
            "kind": "select_and_transform",
            "target_archetype": "MultipleVariables",
            "filter_formula": "A = \"Placebo\"",
            "derived_columns": [{ "title": "IsPbo", "formula": "IF([arm] = \"Placebo\", 1, 0)" }]
        }),
    );

    ok_cmd(&mut session, "table.recodeLevels", json!({ "sheet_id": "mv-rec", "col": 0, "mappings": { "Placebo": "PBO" } }));
    let mv_after = mv_table(&session, "mv-rec");
    for col_idx in 1..=4 {
        let vals: Vec<Option<f64>> = mv_after.variables[col_idx].cells.iter().map(Cell::active_number).collect();
        assert_eq!(vals, vec![Some(1.0), Some(0.0)], "column {} ({}) changed after recode", col_idx, mv_after.variables[col_idx].title);
    }
    let derived = rs(&session, "st-rec").analyzable_data.as_ref().expect("SelectAndTransform output");
    assert_eq!(derived.archetype.row_count(), 1, "SelectAndTransform filter using alias A must still match 1 row");
}

#[test]
fn recode_levels_preserves_unmatched_and_partial_case_variant_predicates() {
    // 1. Zero-match recode (`PLACEBO` -> `PBO` when data has `Placebo`) must leave formula untouched.
    let mv1 = mv_sheet("mv-zero", "ZeroMatch", &[], &[("Arm", Some(VariableRole::Categorical), &txt_cells(&["Placebo", "Drug"]))]);
    let mut s1 = session_with("CB-227 Zero Match", vec![mv1]);
    ok_cmd(&mut s1, "table.setCalculatedVariable", json!({ "sheet_id": "mv-zero", "title": "Flag", "formula": "IF([Arm] = \"Placebo\", 1, 0)" }));
    let out = ok_cmd(&mut s1, "table.recodeLevels", json!({ "sheet_id": "mv-zero", "col": 0, "mappings": { "PLACEBO": "PBO" } }));
    assert_eq!(out.payload["recoded_count"].as_u64(), Some(0));
    let vals1: Vec<Option<f64>> = mv_table(&s1, "mv-zero").variables[1].cells.iter().map(Cell::active_number).collect();
    assert_eq!(vals1, vec![Some(1.0), Some(0.0)]);

    // 2. Partial recode of case variants (`Placebo` and `placebo`, recoding only `Placebo` -> `PBO`).
    let mv2 = mv_sheet("mv-part", "PartialCase", &[], &[("Arm", Some(VariableRole::Categorical), &txt_cells(&["Placebo", "placebo", "Drug"]))]);
    let mut s2 = session_with("CB-227 Partial Case", vec![mv2]);
    ok_cmd(&mut s2, "table.setCalculatedVariable", json!({ "sheet_id": "mv-part", "title": "EqFlag", "formula": "IF([Arm] = \"Placebo\", 1, 0)" }));
    ok_cmd(&mut s2, "table.setCalculatedVariable", json!({ "sheet_id": "mv-part", "title": "NeFlag", "formula": "IF([Arm] != \"Placebo\", 1, 0)" }));
    ok_cmd(&mut s2, "table.setCalculatedVariable", json!({ "sheet_id": "mv-part", "title": "Cnt", "formula": "countif([Arm], \"Placebo\")" }));

    let out2 = ok_cmd(&mut s2, "table.recodeLevels", json!({ "sheet_id": "mv-part", "col": 0, "mappings": { "Placebo": "PBO" } }));
    assert_eq!(out2.payload["recoded_count"].as_u64(), Some(1));
    let mv_after = mv_table(&s2, "mv-part");
    let eq_vals: Vec<Option<f64>> = mv_after.variables[1].cells.iter().map(Cell::active_number).collect();
    let ne_vals: Vec<Option<f64>> = mv_after.variables[2].cells.iter().map(Cell::active_number).collect();
    let cnt_vals: Vec<Option<f64>> = mv_after.variables[3].cells.iter().map(Cell::active_number).collect();
    assert_eq!(eq_vals, vec![Some(1.0), Some(1.0), Some(0.0)], "partial case recode must preserve untouched lowercase variant in `=`");
    assert_eq!(ne_vals, vec![Some(0.0), Some(0.0), Some(1.0)], "partial case recode must preserve untouched lowercase variant in `!=`");
    assert_eq!(cnt_vals, vec![Some(2.0), Some(2.0), Some(2.0)], "partial case recode must preserve untouched lowercase variant in `countif`");
}

#[test]
fn structural_mutation_matrix_preserves_links_graphs_formulas_roles_and_legacy_markers() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, LegacyLinkRef, LinkedDataRegion, PlacementMode};

    // Single unified fixture containing:
    // - MultipleVariables source (`mv-main`) with categorical `Arm` (mixed case variants),
    //   continuous `Time` and `Response`, plus `[Title]` and positional `C` calculated formulas
    // - Outgoing live link from `mv-main` -> `dst-out` with a manual cell `999.0` outside the
    //   refreshed payload and a legacy unverified link marker (`LegacyLinkRef`)
    // - Downstream descriptive stats (`desc-out`) on `dst-out`
    // - Multivariate scatter graph (`g-mv`) bound to `mv-main`
    // - Saved Extract & Rearrange (`ext-xy`) using case-insensitive `roles.x = "time"`
    let mv_main = mv_sheet(
        "mv-main",
        "MatrixMV",
        &[],
        &[
            ("Arm", Some(VariableRole::Categorical), &txt_cells(&["Placebo", "placebo", "Drug"])),
            ("Time", None, &num_cells(&[1.0, 2.0, 3.0])),
            ("Response", None, &num_cells(&[100.0, 200.0, 300.0])),
        ],
    );
    let col_src = col_sheet("col-src", "MatrixColSrc", &[("A", &[50.0, 150.0])]);
    let mut dst_t = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    dst_t.data_sets[0].title = String::from("LinkedResp");
    dst_t.data_sets[0].cells = vec![vec![Cell::number(100.0)], vec![Cell::number(200.0)], vec![Cell::number(999.0)]].into();
    dst_t.data_sets[1].title = String::from("LinkedCol");
    dst_t.data_sets[1].cells = vec![vec![Cell::number(50.0)], vec![Cell::number(150.0)], vec![Cell::empty()]].into();
    let mut dst_out = DataSheet::new("dst-out", "DestOut", TableArchetype::Column(dst_t)).unwrap();
    dst_out.linked_regions.push(LinkedDataRegion {
        id: String::from("lnk-matrix"),
        spec: ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: SheetId::new("mv-main"),
                kind: InternalLinkKind::DataSheet,
                range: SheetCellRange::new(CellCoord::new(0, 2, 0), CellCoord::new(1, 2, 0)),
                tab_id: None,
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec { anchor: CellCoord::new(0, 0, 0), mode: PlacementMode::Overwrite, ..ImportPlacementSpec::default() },
        },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 0, 0)),
        owned_cells: None,
        provenance_summary: String::from("mv-main"),
    });
    dst_out.linked_regions.push(LinkedDataRegion {
        id: String::from("lnk-col-src"),
        spec: ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: SheetId::new("col-src"),
                kind: InternalLinkKind::DataSheet,
                range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
                tab_id: None,
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec { anchor: CellCoord::new(0, 1, 0), mode: PlacementMode::Overwrite, ..ImportPlacementSpec::default() },
        },
        target_range: SheetCellRange::new(CellCoord::new(0, 1, 0), CellCoord::new(1, 1, 0)),
        owned_cells: Some(vec![CellCoord::new(0, 1, 0), CellCoord::new(1, 1, 0)]),
        provenance_summary: String::from("col-src"),
    });

    let mut g_spec = GraphSpec::default_for_data_sheet(&mv_main);
    g_spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 1,
        y_column: 2,
        color: ColorChannelMapping::Categorical { column: 0, palette: PaletteId::OkabeIto, level_order_override: None },
        size: SizeChannelMapping::Variable { column: 2, min_radius_pt: 3.0, max_radius_pt: 10.0 },
        label_column: Some(0),
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });

    let mut doc = ProjectDocument::new("Structural Mutation Matrix").unwrap();
    doc.add_data_sheet(mv_main).unwrap();
    doc.add_data_sheet(col_src).unwrap();
    doc.add_data_sheet(dst_out).unwrap();
    doc.legacy_unverified_links.push(LegacyLinkRef { sheet_id: SheetId::new("dst-out"), region_id: String::from("lnk-matrix") });
    doc.add_graph_sheet(GraphSheet {
        id: SheetId::new("g-mv"),
        title: String::from("Matrix Scatter"),
        initialized: true,
        spec: g_spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();

    // Snapshot pre-mutation state (still carrying the unverified legacy link marker) for the merge branch.
    let pre_merge_bytes = curvebook_format::save_project_bytes(&doc).unwrap();

    let mut session = Session::from_document(doc);
    ok_cmd(
        &mut session,
        "table.setCalculatedVariable",
        json!({ "sheet_id": "mv-main", "title": "ByTitle", "formula": "IF([Arm] = \"Placebo\", [Response] * 2, [Response])" }),
    );
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-main", "title": "ByAlias", "formula": "C * 10" }));
    ok_cmd(
        &mut session,
        "transform.run",
        json!({
            "sheet_id": "ext-xy",
            "source_sheet_id": "mv-main",
            "kind": "select_and_transform",
            "target_archetype": "Xy",
            "roles": { "x": "time", "response": "Response" }
        }),
    );
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "dst-out", "sheet_id": "desc-out", "kind": "descriptive_stats" }));

    // Baseline invariants
    assert_eq!(mv_table(&session, "mv-main").variables[3].cells[0].active_number(), Some(200.0));
    assert_eq!(mv_table(&session, "mv-main").variables[3].cells[1].active_number(), Some(400.0));
    assert_eq!(mv_table(&session, "mv-main").variables[4].cells[0].active_number(), Some(1000.0));
    assert_eq!(ds(&session, "dst-out").cell(CellCoord::new(2, 0, 0)).unwrap().active_number(), Some(999.0));

    // 1. table.insertColumn at col 0: remaps outbound link, multivariate graph, positional alias C->D, keeps role & manual 999.
    ok_cmd(&mut session, "table.insertColumn", json!({ "sheet_id": "mv-main", "at_col": 0, "title": "Lead" }));
    assert_eq!(ds(&session, "dst-out").cell(CellCoord::new(0, 0, 0)).unwrap().active_number(), Some(100.0));
    assert_eq!(ds(&session, "dst-out").cell(CellCoord::new(1, 0, 0)).unwrap().active_number(), Some(200.0));
    assert_eq!(ds(&session, "dst-out").cell(CellCoord::new(2, 0, 0)).unwrap().active_number(), Some(999.0));
    let mv_enc = gs(&session, "g-mv").spec.multivariate.as_ref().unwrap();
    assert_eq!((mv_enc.x_column, mv_enc.y_column, mv_enc.label_column), (2, 3, Some(1)));
    assert!(matches!(mv_enc.color, ColorChannelMapping::Categorical { column: 1, .. }));
    assert!(matches!(mv_enc.size, SizeChannelMapping::Variable { column: 3, .. }));
    assert_eq!(mv_table(&session, "mv-main").variables[4].cells[0].active_number(), Some(200.0));
    assert_eq!(mv_table(&session, "mv-main").variables[5].cells[0].active_number(), Some(1000.0));
    let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(saved_roles), .. }) = &rs(&session, "ext-xy").analysis.kind
    else {
        panic!("expected saved roles");
    };
    assert_eq!(saved_roles.x, Some(ExtractColumnRef::Name(String::from("Time"))));

    // 2. table.insertRows at row 0: shifts outbound link rows 0..=1 -> 1..=2 and keeps dst-out [100, 200, 999].
    ok_cmd(&mut session, "table.insertRows", json!({ "sheet_id": "mv-main", "at_row": 0, "count": 1 }));
    assert_eq!(ds(&session, "dst-out").cell(CellCoord::new(0, 0, 0)).unwrap().active_number(), Some(100.0));
    assert_eq!(ds(&session, "dst-out").cell(CellCoord::new(1, 0, 0)).unwrap().active_number(), Some(200.0));
    assert_eq!(ds(&session, "dst-out").cell(CellCoord::new(2, 0, 0)).unwrap().active_number(), Some(999.0));

    // 3. table.paste with mode = insert_rows at row 0 on `col-src`: shares outbound link shift policy (rows 0..=1 -> 1..=2).
    ok_cmd(&mut session, "table.paste", json!({ "sheet_id": "col-src", "rows": [[42.0]], "start_row": 0, "start_col": 0, "mode": "insert_rows" }));
    assert_eq!(ds(&session, "dst-out").cell(CellCoord::new(0, 1, 0)).unwrap().active_number(), Some(50.0));
    assert_eq!(ds(&session, "dst-out").cell(CellCoord::new(1, 1, 0)).unwrap().active_number(), Some(150.0));
    assert_eq!(ds(&session, "dst-out").cell(CellCoord::new(2, 0, 0)).unwrap().active_number(), Some(999.0));

    // 4. table.recodeLevels (partial case variant `Placebo` -> `PBO`, `placebo` untouched): preserves ByTitle on rows 1..=3.
    ok_cmd(&mut session, "table.recodeLevels", json!({ "sheet_id": "mv-main", "col": 1, "mappings": { "Placebo": "PBO" } }));
    let by_title_vals: Vec<Option<f64>> = (1..4).map(|r| mv_table(&session, "mv-main").variables[4].cells[r].active_number()).collect();
    assert_eq!(by_title_vals, vec![Some(200.0), Some(400.0), Some(300.0)]);

    // 5. project.merge with colliding `dst-out` -> `dst-out-2`, save/reopen, and recalculate: legacy marker preserves 999.
    let mut host = ProjectDocument::new("Matrix Host").unwrap();
    host.add_data_sheet(col_sheet("dst-out", "Host Collision", &[("H", &[1.0])])).unwrap();
    let mut host_sess = Session::from_document(host);
    let b64 = crate::common::encode_base64(&pre_merge_bytes);
    ok_cmd(&mut host_sess, "project.merge", json!({ "bytes_base64": b64 }));
    assert!(host_sess.document().legacy_unverified_links.iter().any(|l| l.sheet_id.as_str() == "dst-out-2" && l.region_id == "lnk-matrix"));
    let reopened = curvebook_format::open_project_bytes(&curvebook_format::save_project_bytes(host_sess.document()).unwrap()).unwrap();
    let mut reopened_sess = Session::from_document(reopened);
    ok_cmd(&mut reopened_sess, "project.recalculate", json!({}));
    assert_eq!(ds(&reopened_sess, "dst-out-2").cell(CellCoord::new(2, 0, 0)).unwrap().active_number(), Some(999.0));

    // 6. table.convertArchetype on `dst-out` (Column -> MultipleVariables) succeeds cleanly and preserves manual 999.
    ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "dst-out", "target_kind": "MultipleVariables", "allow_lossy": true }));
    assert_eq!(mv_table(&session, "dst-out").variables[0].cells[2].active_number(), Some(999.0));
}

#[test]
fn insert_column_remaps_glm_cox_km_and_factorial_formulas_and_expansion_clears_subcol() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CovariateProfile, FactorialAnovaSpec, FormulaTerm, GlmSpec, GlmWeightSpec, ModelFormulaSpec,
        MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, ResultSheet, SurvivalAnalysisSpec,
    };

    // 1. CB-529: inserting a column at col 0 shifts GlmSpec::{weights, formula, nested_comparison},
    //    CoxProportionalHazards::{formula, nested_comparison, covariate_profiles},
    //    KaplanMeier::{mv_status_columns, mv_group_columns} (preserving MV multiplicity level indices),
    //    and MV FactorialAnovaSpec::formula.
    let mut doc = ProjectDocument::new("RemapP1").unwrap();
    let mv = MultipleVariablesTable::new(5, 6).unwrap();
    doc.add_data_sheet(DataSheet::new("mv1", "MV", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    let glm_spec = AnalysisSpec::new(
        "res-glm",
        "mv1",
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            response_column: 0,
            predictor_columns: vec![1, 2],
            weights: GlmWeightSpec::Column(3),
            formula: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(1), FormulaTerm::Interaction2(1, 2)] }),
            nested_comparison: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(1)] }),
            ..GlmSpec::default()
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(glm_spec).unwrap()).unwrap();

    let cox_spec = AnalysisSpec::new(
        "res-cox",
        "mv1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2, 3],
            reference_levels: vec![(3, String::from("A"))],
            tie_method: Default::default(),
            formula: Some(ModelFormulaSpec {
                include_intercept: false,
                terms: vec![FormulaTerm::Main(2), FormulaTerm::Power { column: 3, degree: 2 }],
            }),
            covariate_profiles: vec![CovariateProfile {
                label: String::from("P1"),
                numeric_values: vec![(2, 1.5)],
                categorical_values: vec![(3, String::from("B"))],
            }],
            nested_comparison: Some(ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(2)] }),
            emit_cox_snell_residuals: false,
            ci_method: Default::default(),
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(cox_spec).unwrap()).unwrap();

    let km_spec = AnalysisSpec::new(
        "res-km",
        "mv1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::HolmBonferroni,
                control_column: Some(0),
                selected_pairs: Some(vec![(0, 1)]),
                ..MultiplicitySpec::default()
            },
            mv_time_column: Some(0),
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: vec![1, 2],
            mv_group_columns: vec![3, 4],
            compute_rmst: false,
            rmst_horizon: None,
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(km_spec).unwrap()).unwrap();

    let fac_spec = AnalysisSpec::new(
        "res-fac",
        "mv1",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multifactor_columns: vec![1, 2],
            response_column: Some(0),
            formula: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(1), FormulaTerm::Interaction2(1, 2)] }),
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(fac_spec).unwrap()).unwrap();

    let mut session = Session::from_document(doc);
    ok_cmd(&mut session, "table.insertColumn", json!({ "sheet_id": "mv1", "at_col": 0, "title": "Inserted" }));

    if let AnalysisKind::GeneralizedLinearModel(g) = &session.document().result_sheet(&SheetId::new("res-glm")).unwrap().analysis.kind {
        assert_eq!(g.response_column, 1);
        assert_eq!(g.predictor_columns, vec![2, 3]);
        assert_eq!(g.weights, GlmWeightSpec::Column(4));
        assert_eq!(g.formula.as_ref().unwrap().terms, vec![FormulaTerm::Main(2), FormulaTerm::Interaction2(2, 3)]);
        assert_eq!(g.nested_comparison.as_ref().unwrap().terms, vec![FormulaTerm::Main(2)]);
    } else {
        panic!("expected GLM");
    }
    if let AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
        time_column,
        status_column,
        formula,
        covariate_profiles,
        nested_comparison,
        ..
    }) = &session.document().result_sheet(&SheetId::new("res-cox")).unwrap().analysis.kind
    {
        assert_eq!((*time_column, *status_column), (1, 2));
        assert_eq!(formula.as_ref().unwrap().terms, vec![FormulaTerm::Main(3), FormulaTerm::Power { column: 4, degree: 2 }]);
        assert_eq!(nested_comparison.as_ref().unwrap().terms, vec![FormulaTerm::Main(3)]);
        assert_eq!(covariate_profiles[0].numeric_values, vec![(3, 1.5)]);
        assert_eq!(covariate_profiles[0].categorical_values, vec![(4, String::from("B"))]);
    } else {
        panic!("expected Cox");
    }
    if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, mv_time_column, mv_status_columns, mv_group_columns, .. }) =
        &session.document().result_sheet(&SheetId::new("res-km")).unwrap().analysis.kind
    {
        assert_eq!(*mv_time_column, Some(1));
        assert_eq!(mv_status_columns, &vec![2, 3]);
        assert_eq!(mv_group_columns, &vec![4, 5]);
        // Stratified MV KM multiplicity refers to factor levels, not table columns.
        assert_eq!(multiplicity.control_column, Some(0));
        assert_eq!(multiplicity.selected_pairs, Some(vec![(0, 1)]));
    } else {
        panic!("expected KM");
    }
    if let AnalysisKind::FactorialAnova(f) = &session.document().result_sheet(&SheetId::new("res-fac")).unwrap().analysis.kind {
        assert_eq!(f.response_column, Some(1));
        assert_eq!(f.multifactor_columns, vec![2, 3]);
        assert_eq!(f.formula.as_ref().unwrap().terms, vec![FormulaTerm::Main(2), FormulaTerm::Interaction2(2, 3)]);
    } else {
        panic!("expected FactorialAnova");
    }

    // 2. CB-530: Column(RawReplicates(3)) -> MultipleVariables clears subcol to 0 on expanded ranges.
    let mut s2 = Session::new();
    ok_cmd(&mut s2, "sheet.createData", json!({ "sheet_id": "src-rep", "title": "Rep", "kind": "xy", "cols": 2, "rows": 3, "replicates": 3 }));
    ok_cmd(&mut s2, "table.setXCells", json!({ "sheet_id": "src-rep", "values": [1.0, 2.0, 3.0] }));
    ok_cmd(&mut s2, "sheet.createData", json!({ "sheet_id": "dst-lnk", "title": "Dst", "kind": "column", "cols": 4, "rows": 3 }));
    ok_cmd(
        &mut s2,
        "table.pasteLink",
        json!({
            "source_sheet_id": "src-rep",
            "target_sheet_id": "dst-lnk",
            "source_range": { "start": { "row": 0, "col": 0, "subcol": 1 }, "end": { "row": 2, "col": 0, "subcol": 2 } },
            "link_id": "lnk-sub"
        }),
    );
    ok_cmd(&mut s2, "table.convertArchetype", json!({ "sheet_id": "src-rep", "target_kind": "Column", "allow_lossy": true }));
    let lnk = &ds(&s2, "dst-lnk").linked_regions[0];
    if let curvebook_doc::LinkSource::InternalSheet { range, .. } = &lnk.spec.source {
        assert_eq!(range.start.col, 2);
        assert_eq!(range.start.subcol, 0);
        assert_eq!(range.end.col, 3);
        assert_eq!(range.end.subcol, 0);
    } else {
        panic!("expected InternalSheet link");
    }
}

#[test]
fn engine_audit_regressions_remapping_clone_mv_and_checkpoints() {
    use curvebook_doc::{
        BootstrapCiMethod, ContingencySpec, CovariateProfile, CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, FloatingNote,
        NonlinearFitSpec, RectPt, RegressionCiMethod, ResultBootstrapDistribution, SurvivalAnalysisSpec, VariableRole,
    };

    // 1. CB-700 + CB-813: NonlinearRegression VsControl & Contingency nnt_outcome_column remap on column insert.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy-1", "title": "XY", "kind": "xy", "cols": 2, "rows": 3 }));
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "xy-1", "values": [1.0, 2.0, 3.0] }));
    let mut nl_fit = NonlinearFitSpec::new("line");
    nl_fit.parameter_contrasts = Some(CurveParameterContrastSpec {
        family: CurveContrastFamily::VsControl { control_dataset_index: 0 },
        adjustment: CurveContrastAdjustment::Holm,
        prefer_profile_ci: true,
    });
    let mut nl_spec = AnalysisSpec::new("res-nl", "xy-1", AnalysisKind::NonlinearRegression(Box::new(nl_fit))).unwrap();
    nl_spec.custom_title = Some(String::from("NL Contrasts"));
    let mut doc = s.document().clone();
    doc.add_result_sheet(curvebook_doc::ResultSheet::new(nl_spec).unwrap()).unwrap();
    let mut s = Session::from_document(doc);
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "xy-1", "at_col": 0, "title": "NewFirst" }));
    if let AnalysisKind::NonlinearRegression(nl) = &rs(&s, "res-nl").analysis.kind {
        assert_eq!(
            nl.parameter_contrasts.as_ref().map(|c| c.family),
            Some(CurveContrastFamily::VsControl { control_dataset_index: 1 }),
            "CB-700: VsControl control_dataset_index must shift on insertColumn"
        );
    } else {
        panic!("expected NonlinearRegression");
    }

    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ct-1", "title": "CT", "kind": "contingency", "cols": 2, "rows": 2 }));
    let ct_spec =
        AnalysisSpec::new("res-ct", "ct-1", AnalysisKind::Contingency(ContingencySpec { nnt_outcome_column: Some(0), ..Default::default() }))
            .unwrap();
    let mut doc = s.document().clone();
    doc.add_result_sheet(curvebook_doc::ResultSheet::new(ct_spec).unwrap()).unwrap();
    let mut s = Session::from_document(doc);
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "ct-1", "at_col": 0, "title": "Prepended" }));
    if let AnalysisKind::Contingency(ct) = &rs(&s, "res-ct").analysis.kind {
        assert_eq!(ct.nnt_outcome_column, Some(1), "CB-813: nnt_outcome_column must shift on insertColumn");
    } else {
        panic!("expected Contingency");
    }

    // 2. CB-725 + CB-732: duplicateFamily clears bootstrap_distributions when clear_data=true and remaps floating_notes + cross-sheet info hooks.
    let mut fam = session_with("FamClone", vec![seed_two_group_col("fam-d")]);
    ok_cmd(&mut fam, "stats.run", json!({ "source_sheet_id": "fam-d", "sheet_id": "fam-res", "kind": "welch_t" }));
    let mut fam_doc = fam.document().clone();
    fam_doc.add_info_sheet(curvebook_doc::InfoSheet::new_preseeded("fam-info", "Fam Info").unwrap()).unwrap();
    fam_doc.data_sheet_mut(&SheetId::new("fam-d")).unwrap().info_sheet_id = Some(SheetId::new("fam-info"));
    {
        let res = fam_doc.result_sheet_mut(&SheetId::new("fam-res")).unwrap();
        res.bootstrap_distributions.push(ResultBootstrapDistribution {
            metric: String::from("Diff"),
            estimate: 1.0,
            lower: 0.5,
            upper: 1.5,
            bootstrap_se: 0.2,
            confidence_percent: 95.0,
            resamples: 500,
            seed: 42,
            method: BootstrapCiMethod::Bca,
            density_points: vec![(1.0, 1.0)],
            support_min: 0.5,
            support_max: 1.5,
        });
        res.floating_notes.push(FloatingNote::new("rn1", RectPt::new(0.0, 0.0, 100.0, 40.0), "ref={{info:fam-info:Dose}}"));
        let info = fam_doc.info_sheet_mut(&SheetId::new("fam-info")).unwrap();
        info.notes_markdown = String::from("p={{result:fam-res:PValue}}");
    }
    let mut fam = Session::from_document(fam_doc);
    let dup_out = ok_cmd(&mut fam, "sheet.duplicateFamily", json!({ "sheet_id": "fam-d", "prefix": "dup", "clear_data": true }));
    let new_res_id = dup_out.payload["result_sheet_ids"][0].as_str().unwrap().to_owned();
    let new_info_id = dup_out.payload["info_sheet_id"].as_str().unwrap().to_owned();
    assert!(rs(&fam, &new_res_id).bootstrap_distributions.is_empty(), "CB-725: clear_results must clear bootstrap_distributions");
    assert_eq!(
        rs(&fam, &new_res_id).floating_notes[0].body_markdown,
        format!("ref={{{{info:{new_info_id}:Dose}}}}"),
        "CB-732: result floating_notes hooks must remap"
    );
    assert_eq!(
        fam.document().info_sheet(&SheetId::new(&new_info_id)).unwrap().notes_markdown,
        format!("p={{{{result:{new_res_id}:PValue}}}}"),
        "CB-732: info notes_markdown result hooks must remap"
    );

    // 3. CB-726 + CB-727 + CB-728 + CB-731: MV strict info_sheet_id, locked role on insertColumn, Cox covariate_profiles recode, exclusion_notes prune.
    let mut mv_s = Session::new();
    ok_cmd(&mut mv_s, "sheet.createData", json!({ "sheet_id": "mv-1", "title": "MV", "kind": "multiple_variables", "cols": 2, "rows": 2 }));
    let mut mv_doc = mv_s.document().clone();
    mv_doc.add_info_sheet(curvebook_doc::InfoSheet::new_preseeded("info-1", "Info 1").unwrap()).unwrap();
    mv_doc.add_info_sheet(curvebook_doc::InfoSheet::new_preseeded("info-2", "Info 2").unwrap()).unwrap();
    mv_doc.data_sheet_mut(&SheetId::new("mv-1")).unwrap().info_sheet_id = Some(SheetId::new("info-2"));
    let mut mv_s = Session::from_document(mv_doc);
    ok_cmd(&mut mv_s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "K", "value": "10" }));
    ok_cmd(&mut mv_s, "info.setConstant", json!({ "sheet_id": "info-2", "name": "K2", "value": "5" }));
    ok_cmd(&mut mv_s, "table.setTitles", json!({ "sheet_id": "mv-1", "col": 0, "title": "X" }));
    ok_cmd(&mut mv_s, "table.setTitles", json!({ "sheet_id": "mv-1", "col": 1, "title": "Grp" }));
    ok_cmd(
        &mut mv_s,
        "table.setCells",
        json!({
            "sheet_id": "mv-1",
            "edits": [
                { "row": 0, "col": 0, "value": 2.0 },
                { "row": 1, "col": 0, "value": 4.0 },
                { "row": 0, "col": 1, "value": "OldA" },
                { "row": 1, "col": 1, "value": "OldB" }
            ]
        }),
    );
    ok_cmd(&mut mv_s, "table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "title": "Scaled", "formula": "=[X] * INFO(\"K2\")" }));
    // CB-726: insertRows & duplicateColumn resolve K2 from paired info-2 (not info-1).
    ok_cmd(&mut mv_s, "table.insertRows", json!({ "sheet_id": "mv-1", "count": 1 }));
    ok_cmd(&mut mv_s, "table.duplicateColumn", json!({ "sheet_id": "mv-1", "col": 2, "title": "ScaledCopy" }));
    // CB-727: insertColumn with explicit role locks role_inferred = false.
    ok_cmd(&mut mv_s, "table.insertColumn", json!({ "sheet_id": "mv-1", "title": "CatNum", "role": "categorical" }));
    let cat_col_idx = mv_table(&mv_s, "mv-1").variables.len() - 1;
    assert_eq!(mv_table(&mv_s, "mv-1").variables[cat_col_idx].role, VariableRole::Categorical);
    assert!(!mv_table(&mv_s, "mv-1").variables[cat_col_idx].role_inferred, "CB-727: explicit role must be locked");
    ok_cmd(
        &mut mv_s,
        "table.setCells",
        json!({
            "sheet_id": "mv-1",
            "edits": [
                { "row": 0, "col": cat_col_idx, "value": 1.0 },
                { "row": 1, "col": cat_col_idx, "value": 2.0 }
            ]
        }),
    );
    assert_eq!(mv_table(&mv_s, "mv-1").variables[cat_col_idx].role, VariableRole::Categorical, "CB-727: numeric edit must not overwrite locked role");

    // CB-728: recodeLevels updates CoxProportionalHazards::covariate_profiles.
    let cox_spec = AnalysisSpec::new(
        "res-cox",
        "mv-1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 0,
            predictor_columns: vec![1],
            reference_levels: vec![(1, String::from("OldA"))],
            tie_method: curvebook_doc::CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: vec![CovariateProfile {
                label: String::from("P1"),
                numeric_values: Vec::new(),
                categorical_values: vec![(1, String::from("OldA"))],
            }],
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: RegressionCiMethod::Wald,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
        }),
    )
    .unwrap();
    let mut mv_doc = mv_s.document().clone();
    mv_doc.add_result_sheet(curvebook_doc::ResultSheet::new(cox_spec).unwrap()).unwrap();
    let mut mv_s = Session::from_document(mv_doc);
    ok_cmd(&mut mv_s, "table.recodeLevels", json!({ "sheet_id": "mv-1", "col": 1, "mappings": { "OldA": "NewA" } }));
    if let AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { covariate_profiles, reference_levels, .. }) =
        &rs(&mv_s, "res-cox").analysis.kind
    {
        assert_eq!(reference_levels, &vec![(1, String::from("NewA"))]);
        assert_eq!(covariate_profiles[0].categorical_values, vec![(1, String::from("NewA"))], "CB-728: covariate_profiles must recode");
    } else {
        panic!("expected CoxProportionalHazards");
    }

    // CB-731: table.setCalculatedVariable prunes stale exclusion_notes (notes on unexcluded cells).
    let mut mv_doc_cb731 = mv_s.document().clone();
    mv_doc_cb731.data_sheet_mut(&SheetId::new("mv-1")).unwrap().exclusion_notes.push(curvebook_doc::CellExclusionNote {
        coord: CellCoord::new(0, 0, 0),
        reason_tag: String::from("outlier"),
        note: String::from("stale"),
        timestamp_utc: String::from("2026-01-01T00:00:00Z"),
    });
    let mut mv_s = Session::from_document(mv_doc_cb731);
    assert_eq!(ds(&mv_s, "mv-1").exclusion_notes.len(), 1);
    ok_cmd(&mut mv_s, "table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "col": 0, "formula": "=1 + 1" }));
    assert!(ds(&mv_s, "mv-1").exclusion_notes.is_empty(), "CB-731: setCalculatedVariable must prune stale exclusion_notes");

    // CB-777: project.createCheckpoint succeeds without losing existing checkpoints.
    let cp = ok_cmd(&mut mv_s, "project.createCheckpoint", json!({ "name": "CP1" }));
    assert_eq!(cp.payload["checkpoint_count"], json!(1));
}

/// `CB-1120`: a numeric level stored as `-0.0` is the canonical level `"0"`, so recoding `"0"` renames both
/// the cell and the formula literal `"0"` (the old private tokenizer saw `"-0"` and left the literal stale).
#[test]
fn recode_levels_treats_negative_zero_as_level_zero_in_formula_literals() {
    let arms = [Cell::number(-0.0), Cell::number(1.0), Cell::number(-0.0), Cell::number(1.0)];
    let resp = [Cell::number(10.0), Cell::number(12.0), Cell::number(20.0), Cell::number(24.0)];
    let mv =
        mv_sheet("mv-nz", "Cohort", &[], &[("Arm", Some(VariableRole::Categorical), &arms), ("Response", Some(VariableRole::Continuous), &resp)]);
    let mut doc = ProjectDocument::new("Recode Negative Zero").unwrap();
    doc.add_data_sheet(mv).unwrap();
    let mut session = Session::from_document(doc);
    ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-nz", "title": "IsZero", "formula": "IF([Arm] = \"0\", 1, 0)" }));

    let recode = ok_cmd(&mut session, "table.recodeLevels", json!({ "sheet_id": "mv-nz", "col": 0, "mappings": [{ "from": "0", "to": "ctrl" }] }));
    assert_eq!(recode.payload["updated_formula_literals"], json!(1));
    let mv = mv_table(&session, "mv-nz");
    assert_eq!(mv.variables[0].cells[0].categorical_token().as_deref(), Some("ctrl"));
    let VariableSource::Calculated { formula, .. } = &mv.variables[2].source else {
        panic!("expected calculated variable");
    };
    assert_eq!(formula, "IF([Arm] = \"ctrl\", 1, 0)");
}

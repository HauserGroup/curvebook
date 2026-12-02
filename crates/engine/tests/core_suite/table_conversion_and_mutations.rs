#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Archetype conversion, calculated columns/variables, recoding, randomization, sampling, simulation, and table mutation tests.

mod select_and_transform_derived {
    use crate::common::ok_cmd;
    use curvebook_doc::{
        AnalysisKind, Cell, DataSheet, DerivedColumnFormula, MultipleVariablesTable, ProjectDocument, ResultStatus, SheetId, TableArchetype,
        TableKind, TransformAnalysisSpec,
    };
    use curvebook_engine::{
        Session,
        methods_report::{ReportFormat, generate_methods_report},
    };
    use serde_json::json;

    fn make_mv_session() -> Session {
        let mut mv = MultipleVariablesTable::new(4, 6).unwrap();
        if let [v0, v1, v2, v3] = mv.variables.as_mut_slice() {
            v0.title = String::from("Group");
            v1.title = String::from("Role");
            v2.title = String::from("Time");
            v3.title = String::from("Response");

            let rows = [
                ("G1", "Ctrl", 1.0, 10.0),
                ("G1", "Ctrl", 2.0, 20.0),
                ("G1", "Trt", 3.0, 45.0),
                ("G2", "Ctrl", 1.0, 100.0),
                ("G2", "Trt", 2.0, 150.0),
                ("G2", "Trt", 3.0, 250.0),
            ];
            for (r, (g, role, t, resp)) in rows.iter().enumerate() {
                if let Some(c0) = v0.cells.get_mut(r) {
                    *c0 = Cell::text(*g);
                }
                if let Some(c1) = v1.cells.get_mut(r) {
                    *c1 = Cell::text(*role);
                }
                if let Some(c2) = v2.cells.get_mut(r) {
                    *c2 = Cell::number(*t);
                }
                if let Some(c3) = v3.cells.get_mut(r) {
                    *c3 = Cell::number(*resp);
                }
            }
        }

        let mut doc = ProjectDocument::new("R6.3 SelectAndTransform").unwrap();
        doc.add_data_sheet(DataSheet::new("mv1", "Assay", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
        Session::from_document(doc)
    }

    #[test]
    fn r63_engine_select_and_transform_derived_columns_update_params_and_dag() {
        let mut session = make_mv_session();

        // 1. Run `transform.run` with `select_and_transform`, `filter_formula`, and windowed/conditional `derived_columns`.
        ok_cmd(
            &mut session,
            "transform.run",
            json!({
                "sheet_id": "tr-sel",
                "source_sheet_id": "mv1",
                "kind": "select_and_transform",
                "target_archetype": "MultipleVariables",
                "filter_formula": "Time >= 2",
                "selected_data_sets": [0, 2, 3],
                "derived_columns": [
                    {
                        "title": "CtrlMean",
                        "formula": "mean(Response) FILTER (WHERE Role == \"Ctrl\") OVER (PARTITION BY Group)"
                    },
                    {
                        "title": "RollSum",
                        "formula": "sum(Response) OVER (PARTITION BY Group ORDER BY Time ROWS BETWEEN 1 PRECEDING AND CURRENT ROW)"
                    },
                    {
                        "title": "GroupSdTrt",
                        "formula": "stdevif(Response, Role == \"Trt\") OVER (PARTITION BY Group)"
                    }
                ]
            }),
        );

        let rs = session.document().result_sheet(&SheetId::new("tr-sel")).unwrap();
        assert_eq!(rs.status, ResultStatus::UpToDate);
        assert!(matches!(
            rs.analysis.kind,
            AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                target_archetype: TableKind::MultipleVariables,
                ref derived_columns,
                ..
            }) if derived_columns.len() == 3
        ));

        let analyzable = rs.analyzable_data.as_ref().unwrap();
        let TableArchetype::MultipleVariables(out_mv) = &analyzable.archetype else {
            panic!("expected MultipleVariables analyzable output");
        };
        // Time >= 2 retains 4 rows: (G1,Ctrl,2,20), (G1,Trt,3,45), (G2,Trt,2,150), (G2,Trt,3,250)
        assert_eq!(out_mv.row_count(), 4);
        assert_eq!(out_mv.variables.len(), 6); // Group, Time, Response, CtrlMean, RollSum, GroupSdTrt
        assert_eq!(out_mv.variables[3].title, "CtrlMean");
        assert_eq!(out_mv.variables[4].title, "RollSum");
        assert_eq!(out_mv.variables[5].title, "GroupSdTrt");

        // G1 has Ctrl=[20] -> CtrlMean=20.0; G2 has no Ctrl with Time>=2 -> Missing.
        assert!((out_mv.variables[3].cells[0].active_number().unwrap() - 20.0).abs() < 1e-12);
        assert!((out_mv.variables[3].cells[1].active_number().unwrap() - 20.0).abs() < 1e-12);
        assert!(out_mv.variables[3].cells[2].is_empty());

        // RollSum in G1: row 0 = 20, row 1 = 20+45=65; in G2: row 2 = 150, row 3 = 150+250=400.
        assert!((out_mv.variables[4].cells[0].active_number().unwrap() - 20.0).abs() < 1e-12);
        assert!((out_mv.variables[4].cells[1].active_number().unwrap() - 65.0).abs() < 1e-12);
        assert!((out_mv.variables[4].cells[2].active_number().unwrap() - 150.0).abs() < 1e-12);
        assert!((out_mv.variables[4].cells[3].active_number().unwrap() - 400.0).abs() < 1e-12);

        // GroupSdTrt in G2 (150, 250 -> sd = sqrt(5000)); G1 has only 1 Trt -> Missing.
        assert!(out_mv.variables[5].cells[0].is_empty());
        assert!((out_mv.variables[5].cells[2].active_number().unwrap() - 5000.0_f64.sqrt()).abs() < 1e-10);

        // Methods report mentions derived column names:
        let report = generate_methods_report(session.document(), &SheetId::new("tr-sel"), ReportFormat::PlainText).unwrap();
        assert!(report.contains("CtrlMean") && report.contains("RollSum") && report.contains("GroupSdTrt"));

        // 2. Reactive DAG recomputation when upstream source cell mutates:
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "mv1", "row": 2, "col": 3, "value": 80.0 }));
        let rs_after_edit = session.document().result_sheet(&SheetId::new("tr-sel")).unwrap();
        let TableArchetype::MultipleVariables(mv_after_edit) = &rs_after_edit.analyzable_data.as_ref().unwrap().archetype else {
            panic!("expected MV");
        };
        assert!((mv_after_edit.variables[4].cells[1].active_number().unwrap() - 100.0).abs() < 1e-12); // 20 + 80

        // 3. `analysis.updateParams` with `Title = formula` assignment string syntax & `target_archetype: Xy`:
        ok_cmd(
            &mut session,
            "analysis.updateParams",
            json!({
                "sheet_id": "tr-sel",
                "selected_data_sets": [2],
                "params": {
                    "filter_formula": null,
                    "target_archetype": "Xy",
                    "derived_columns": [
                        "Centered = center(Response) OVER (PARTITION BY Group)",
                        "RankInGroup = rank(Response) OVER (PARTITION BY Group ORDER BY Response DESC)"
                    ]
                }
            }),
        );
        let rs_updated = session.document().result_sheet(&SheetId::new("tr-sel")).unwrap();
        assert_eq!(rs_updated.status, ResultStatus::UpToDate);
        assert_eq!(
            rs_updated.analysis.kind,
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
            })
        );
        let TableArchetype::Xy(out_xy) = &rs_updated.analyzable_data.as_ref().unwrap().archetype else {
            panic!("expected Xy");
        };
        assert_eq!(out_xy.x_title, "Time");
        assert_eq!(out_xy.data_sets.len(), 2);
        assert_eq!(out_xy.data_sets[0].title, "Centered");
        assert_eq!(out_xy.data_sets[1].title, "RankInGroup");
        assert_eq!(out_xy.row_count(), 6);

        // 4. Malformed derived_columns rejects with structured error:
        let bad = session.execute(
            "transform.run",
            json!({
                "source_sheet_id": "mv1",
                "kind": "select_and_transform",
                "derived_columns": ["NoEqualsSign"]
            }),
        );
        assert!(bad.is_err());
    }
}

mod recode_levels_regressions {
    use crate::common::{ds, gs, mv_sheet, ok_cmd, run_cmds};
    use curvebook_doc::{
        Cell, ColorChannelMapping, GraphSheet, GraphSpec, LevelOrderKind, LevelOrderSpec, MultivariateGraphEncoding, MultivariatePlotMode,
        ProjectDocument, SheetId, SizeChannelMapping, TableArchetype, VariableRole,
    };
    use curvebook_engine::Session;
    use curvebook_palette::PaletteId;
    use serde_json::json;

    #[test]
    fn rv56_recode_levels_updates_variable_explicit_order_and_graph_overrides_with_dedup() {
        let mut doc = ProjectDocument::new("RV-56 Recode Order").unwrap();
        let mut d1 = mv_sheet(
            "mv-1",
            "Study",
            &[],
            &[
                ("Arm", Some(VariableRole::Categorical), &[Cell::text("ctrl"), Cell::text("drugA"), Cell::text("veh"), Cell::text("drugB")]),
                ("Response", None, &[Cell::number(10.0), Cell::number(25.0), Cell::number(11.0), Cell::number(30.0)]),
                ("Cohort", Some(VariableRole::Categorical), &[Cell::text("c1"), Cell::text("c2"), Cell::text("c1"), Cell::text("c2")]),
            ],
        );
        if let TableArchetype::MultipleVariables(ref mut mv) = d1.archetype {
            mv.variables[0].level_order = LevelOrderSpec {
                order: LevelOrderKind::Explicit(vec!["ctrl".into(), "drugA".into(), "veh".into(), "drugB".into()]),
                reversed: false,
            };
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
            &[
                ("A", Some(VariableRole::Categorical), &[Cell::text("ctrl"), Cell::text("drugA")]),
                ("B", None, &[Cell::number(1.0), Cell::number(2.0)]),
            ],
        );
        let mut gspec2 = GraphSpec::default_for_data_sheet(&d2);
        if let Some(enc2) = &mut gspec2.multivariate {
            enc2.x_level_order_override =
                Some(LevelOrderSpec { order: LevelOrderKind::Explicit(vec!["ctrl".into(), "drugA".into()]), reversed: false });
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

        let TableArchetype::MultipleVariables(mv_after) = &ds(&session, "mv-1").archetype else { panic!("expected MV") };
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
        run_cmds(
            &mut session,
            &[
                ("sheet.createData", json!({ "sheet_id": "mv-num", "kind": "multiple_variables", "cols": 2, "rows": 3, "auto_graph": false })),
                ("table.setCells", json!({ "sheet_id": "mv-num", "rows": [[1.0, 1.0], [2.0, 2.0], [3.0, 3.0]] })),
                ("table.setVariableRole", json!({ "sheet_id": "mv-num", "col": 1, "role": "label" })),
            ],
        );
        let mv_roles = |s: &Session| match &ds(s, "mv-num").archetype {
            TableArchetype::MultipleVariables(mv) => {
                ((mv.variables[0].role, mv.variables[0].role_inferred), (mv.variables[1].role, mv.variables[1].role_inferred))
            }
            _ => panic!("expected MV"),
        };
        assert_eq!(mv_roles(&session), ((VariableRole::Continuous, true), (VariableRole::Label, false)));

        run_cmds(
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
        let TableArchetype::MultipleVariables(mv_after) = &ds(&session, "mv-num").archetype else { panic!("expected MV") };
        assert_eq!(mv_after.variables[0].ordered_levels().into_iter().map(|s| s.level).collect::<Vec<_>>(), vec!["Placebo", "LowDose", "HighDose"]);
    }
}

mod randomization_sampling_simulation {

    use curvebook_doc::{Cell, ConstantValue, InfoSheet, ProjectDocument, SheetId, TableArchetype, TableKind, VariableRole};

    use curvebook_engine::Session;

    use crate::common::{ds, info, mv_sheet, ok_cmd as exec_ok};
    use serde_json::json;

    #[test]
    fn table_randomize_groups_arrives_constants_and_undo_redo() {
        let mut session = Session::new();
        let params = json!({ "sheet_id": "rand-cb", "title": "Preclinical Cohort", "groups": [{ "label": "HighDose", "weight": 2 }, { "label": "LowDose", "weight": 1 }, "Vehicle"], "subject_count": 12, "scheme": "complete_balanced", "seed": 4242 });
        let out1 = exec_ok(&mut session, "table.randomizeGroups", params.clone());
        assert!(out1.mutated && out1.payload["subject_count"] == 12);
        let info1_id = out1.payload["info_sheet_id"].as_str().expect("info_sheet_id").to_owned();
        assert_eq!(out1.payload["arrive_constants"]["randomization.method"], "complete_balanced");
        assert_eq!(out1.payload["arrive_constants"]["randomization.allocation_ratio"], "2:1:1");
        assert_eq!(out1.payload["arrive_constants"]["randomization.seed"], "4242");

        let d1 = ds(&session, "rand-cb");
        assert_eq!(
            (d1.kind(), d1.archetype.row_count(), d1.info_sheet_id.as_ref().map(SheetId::as_str)),
            (TableKind::MultipleVariables, 12, Some(info1_id.as_str()))
        );
        assert_eq!(
            info(&session, &info1_id).get_constant("randomization.allocation_ratio").map(|c| &c.value),
            Some(&ConstantValue::Text(String::from("2:1:1")))
        );

        // Determinism with same seed
        let mut session_b = Session::new();
        exec_ok(&mut session_b, "table.randomizeGroups", params);
        assert_eq!(ds(&session, "rand-cb").archetype, ds(&session_b, "rand-cb").archetype);

        assert!(session.undo().unwrap());
        assert!(
            session.document().data_sheet(&SheetId::new("rand-cb")).is_none() && session.document().info_sheet(&SheetId::new(&info1_id)).is_none()
        );
        assert!(session.redo().unwrap());
        assert_eq!(info(&session, &info1_id).get_constant("randomization.seed").map(|c| &c.value), Some(&ConstantValue::Text(String::from("4242"))));

        // Permuted-block updating existing InfoSheet
        let out2 = exec_ok(
            &mut session,
            "table.randomizeGroups",
            json!({ "sheet_id": "rand-pb", "groups": ["Vehicle", "Drug"], "subject_ids": ["M-01", "M-02", "M-03", "M-04", "M-05", "M-06"], "scheme": "permuted_block", "block_sizes": [2, 4], "seed": 99, "info_sheet_id": &info1_id }),
        );
        assert_eq!(
            (&out2.payload["arrive_constants"]["randomization.method"], &out2.payload["arrive_constants"]["randomization.block_sizes"]),
            (&json!("permuted_block"), &json!("2, 4"))
        );
        assert_eq!(
            info(&session, &info1_id).get_constant("randomization.total_subjects").map(|c| &c.value),
            Some(&ConstantValue::Text(String::from("6")))
        );
        assert!(session.undo().unwrap());
        assert_eq!(
            info(&session, &info1_id).get_constant("randomization.total_subjects").map(|c| &c.value),
            Some(&ConstantValue::Text(String::from("12")))
        );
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
        let out = exec_ok(
            &mut session,
            "table.randomSampleRows",
            json!({ "source_sheet_id": "mv-src", "sample_size": 6, "seed": 777, "stratify_column": 0, "proportional_allocation": true, "sheet_id": "mv-sample" }),
        );
        assert_eq!((&out.payload["row_count"], &out.payload["info_sheet_id"]), (&json!(6), &json!("info-main")));

        let TableArchetype::MultipleVariables(ref smv) = ds(&session, "mv-sample").archetype else { panic!("expected MV") };
        assert_eq!(smv.variables[0].cells.iter().filter(|c| c.active_text() == Some("A")).count(), 4);
        assert_eq!(smv.variables[0].cells.iter().filter(|c| c.active_text() == Some("B")).count(), 2);
        assert_eq!(info(&session, "info-main").get_constant("sample.seed").map(|c| &c.value), Some(&ConstantValue::Text(String::from("777"))));
        assert_eq!(info(&session, "info-main").get_constant("sample.sample_size").map(|c| &c.value), Some(&ConstantValue::Text(String::from("6"))));

        assert!(session.undo().unwrap());
        assert!(
            session.document().data_sheet(&SheetId::new("mv-sample")).is_none() && info(&session, "info-main").get_constant("sample.seed").is_none()
        );
        assert!(session.redo().unwrap() && session.document().data_sheet(&SheetId::new("mv-sample")).is_some());
    }

    #[test]
    fn table_simulate_distributions_all_six_and_undo_redo() {
        let mut session = Session::new();
        let out_col = exec_ok(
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

        let out_mv = exec_ok(
            &mut session,
            "table.simulateDistributions",
            json!({ "sheet_id": "sim-mv", "n_rows": 10, "seed": 456, "use_multiple_variables": true, "columns": [{ "name": "X", "distribution": { "kind": "gaussian", "mean": 0.0, "sd": 1.0 } }, { "name": "Count", "distribution": { "Poisson": { "lambda": 2.0 } } }] }),
        );
        assert_eq!((&out_mv.payload["use_multiple_variables"], ds(&session, "sim-mv").kind()), (&json!(true), TableKind::MultipleVariables));
        assert!(session.undo().unwrap() && session.document().data_sheet(&SheetId::new("sim-mv")).is_none());
        assert!(session.redo().unwrap() && session.document().data_sheet(&SheetId::new("sim-mv")).is_some());
    }
}

mod calculated_columns_and_contingency {
    use crate::common::{assert_err_code, ds, grouped_rep_sheet, mv_sheet, ok_cmd, session_with};
    use curvebook_doc::{Cell, CellValue, DataSheet, MultipleVariablesTable, TableArchetype, VariableSource};
    use curvebook_engine::{ErrorCode, Session};
    use serde_json::json;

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
            (
                mv_table(&session, "mv-calc").variables[2].cells[0].active_number(),
                mv_table(&session, "mv-calc").variables[2].cells[1].active_number()
            ),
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
        let grp =
            grouped_rep_sheet("grp-1", "2x2 Counts", &["Exposed", "Unexposed"], &[("Case", &[&[18.0], &[6.0]]), ("Control", &[&[12.0], &[24.0]])]);
        let mut session = session_with("Convert Contingency", vec![grp]);
        ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "grp-1", "target_kind": "contingency" }));

        let TableArchetype::Contingency(cont) = &ds(&session, "grp-1").archetype else { panic!("expected Contingency") };
        assert_eq!(cont.row_titles, vec![String::from("Exposed"), String::from("Unexposed")]);
        assert_eq!((cont.data_sets[0].cells[0][0].active_number(), cont.data_sets[1].cells[1][0].active_number()), (Some(18.0), Some(24.0)));
    }
}

mod nested_subcolumn_and_batch_selection {
    use curvebook_doc::{Cell, CellCoord, DataSheet, NestedTable, SheetId, TableArchetype};
    use std::sync::atomic::AtomicBool;

    use curvebook_engine::{BatchCommandStep, Caller, Session};

    use crate::common::{TempWorkspace, assert_bad_input, ds, ok_cmd, run_cmds, session_with};
    use serde_json::{Value, json};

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
            ok_cmd(&mut session, "table.exclusionAuditReport", json!({ "sheet_id": "nest-wide" }))
                .payload
                .get("total_excluded")
                .and_then(Value::as_u64),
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
        run_cmds(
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

        // (1) Read-only `sheet.select` inside batch does not push undo, clear redo, or dirty session.
        session.execute_batch_atomic(&[BatchCommandStep::new("sheet.select", json!({ "sheet_id": "s1" }))], Caller::Ui, &cancel).unwrap();
        assert_eq!(session.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("s1"));
        assert!(!session.is_dirty() && session.undo_depth() == undo_before && session.redo_depth() == redo_before);

        // (2a) Mutating batch ending with `project.save` collapses undo AND stays clean.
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

        // (2b-2e) Save-only, Save-As, edit+open, and save+edit dirty/stack semantics.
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

        // (3) `edit.undo` & `edit.redo` inside batch preserve stacks cleanly.
        let doc_before_undo = session.document().clone();
        let undo_depth_pre = session.undo_depth();
        session.execute_batch_atomic(&[BatchCommandStep::new("edit.undo", json!({}))], Caller::Ui, &cancel).unwrap();
        assert_eq!((session.undo_depth(), session.redo_depth()), (undo_depth_pre - 1, 1));
        session.execute_batch_atomic(&[BatchCommandStep::new("edit.redo", json!({}))], Caller::Ui, &cancel).unwrap();
        assert_eq!((session.undo_depth(), session.redo_depth()), (undo_depth_pre, 0));
        assert_eq!(session.document(), &doc_before_undo);
    }
}

mod mv_default_columns_persistence {
    use crate::common::{mv_sheet, rs, run_cmds, scalar, session_with};
    use curvebook_doc::{AnalysisKind, Cell, SurvivalAnalysisSpec, VariableRole};
    use serde_json::json;

    #[test]
    fn audit_93_mv_default_columns_persisted_before_appending_calculated_var() {
        let doses = [-8.0, -7.0, -6.0, -5.0, -4.0, -8.0, -7.0, -6.0, -5.0, -4.0];
        let bio_g: Vec<Cell> = (0..10).map(|r| Cell::text(if r < 5 { "A" } else { "B" })).collect();
        let bio_d: Vec<Cell> = doses.iter().map(|&d| Cell::number(d)).collect();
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
        run_cmds(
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
        assert_eq!(rs(&session, "lin-mv").analysis.selected_data_sets, vec![0, 2]);
        assert_eq!(rs(&session, "pca-mv").analysis.selected_data_sets, vec![0, 1, 2]);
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

        run_cmds(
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
}

mod archetype_conversion_and_recode {
    use crate::common::{
        assert_bad_input, col_sheet, ds, grouped_rep_sheet, gs, info, mv_sheet, ok_payload as ok_cmd, rs, run_cmds, session_with, xy_sheet,
    };
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BaselineOperation, Cell, CellCoord, ConstantValue, DataSheet, HookSource, LinkSource, NonlinearFitSpec,
        NormalizeAnchor, ParameterRule, ParameterScope, ProjectDocument, ResultCell, ResultSheet, ResultStatus, SheetId, SubcolumnMode,
        SurvivalAnalysisSpec, TableArchetype, TransformAnalysisSpec, VariableRole, XColumnMode, XyTable,
    };
    use curvebook_engine::Session;
    use serde_json::json;
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    fn find_tab_metric(session: &Session, res_id: &str, metric_label: &str) -> Option<f64> {
        let tab = rs(session, res_id).tabs.first()?;
        let idx = tab.row_labels.iter().position(|lbl| lbl.eq_ignore_ascii_case(metric_label))?;
        tab.rows.get(idx)?.iter().find_map(ResultCell::as_f64)
    }

    #[test]
    fn audit_74_convert_archetype_remaps_dependents_and_handles_links() -> TestResult {
        let mut doc = ProjectDocument::new("Audit 74")?;
        doc.add_data_sheet(xy_sheet("xy", "XY Source", "Conc", &[1.0, 2.0, 3.0, 4.0], &[("10", &[100.0, 110.0, 120.0, 130.0])]))?;
        doc.add_data_sheet(col_sheet("up", "Upstream", &[("U", &[100.0, 110.0, 120.0, 130.0])]))?;
        doc.add_data_sheet(col_sheet("copy", "Linked Copy", &[("C", &[])]))?;
        doc.add_data_sheet(xy_sheet("xy2", "Downstream XY", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[20.0, 40.0, 60.0, 80.0])]))?;

        let mut nl_hook = NonlinearFitSpec::new("custom");
        nl_hook.custom_dsl = Some(String::from("Y = K * A * X"));
        nl_hook.parameter_rules = vec![
            ParameterRule {
                name: String::from("K"),
                scope: ParameterScope::Local,
                initial_override: Some(1.0),
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: String::from("A"),
                scope: ParameterScope::HookedConstant(HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("xy"), data_set_index: 0 }),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
        ];
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-hook", "xy2", AnalysisKind::NonlinearRegression(nl_hook))?)?)?;

        let mut session = Session::from_document(doc);
        run_cmds(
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
                (
                    "stats.run",
                    json!({ "sheet_id": "desc-explicit", "source_sheet_id": "xy", "kind": "descriptive_stats", "selected_data_sets": [0] }),
                ),
                ("stats.run", json!({ "sheet_id": "desc-all", "source_sheet_id": "xy", "kind": "descriptive_stats" })),
                ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy", "kind": "xy" })),
                ("table.convertArchetype", json!({ "sheet_id": "xy", "target_kind": "Column" })),
            ],
        );

        let conv_ds = ds(&session, "xy");
        assert_eq!((conv_ds.linked_regions.len(), conv_ds.linked_regions[0].target_range.start.col), (1, 1));
        for rid in ["desc-explicit", "desc-all"] {
            assert_eq!(
                (&rs(&session, rid).status, rs(&session, rid).analysis.selected_data_sets.as_slice()),
                (&ResultStatus::UpToDate, [1].as_slice())
            );
            assert!((find_tab_metric(&session, rid, "Median").ok_or("missing Median")? - 115.0).abs() < 1e-9);
        }
        assert_eq!(gs(&session, "g-xy").spec.series[0].data_set_index, 1);
        let hook_rs = rs(&session, "res-hook");
        assert_eq!(hook_rs.status, ResultStatus::UpToDate);
        assert!((hook_rs.lookup_scalar("K", Some(0)).ok_or("missing K")? - 2.0).abs() < 1e-6);

        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "up", "row": 0, "col": 0, "value": 500.0 }))?;
        assert_eq!(ds(&session, "copy").archetype.data_cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number), Some(500.0));

        // Preview & commit lossy conversion of 2-col Column -> XY (col 0 moves to X).
        let mut s2 = session_with(
            "Unmap",
            vec![
                col_sheet("up2", "Up2", &[("U", &[1.0, 2.0, 3.0])]),
                col_sheet("c2", "Two Cols", &[("A", &[1.0, 2.0, 3.0]), ("B", &[10.0, 11.0, 12.0])]),
            ],
        );
        run_cmds(
            &mut s2,
            &[
                (
                    "table.pasteLink",
                    json!({ "source_sheet_id": "up2", "target_sheet_id": "c2", "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 2, "col": 0 } }, "start_row": 0, "start_col": 0, "link_id": "in-col0" }),
                ),
                ("stats.run", json!({ "sheet_id": "d0", "source_sheet_id": "c2", "kind": "descriptive_stats", "selected_data_sets": [0] })),
            ],
        );
        let preview = ok_cmd(&mut s2, "table.convertArchetype", json!({ "sheet_id": "c2", "target_kind": "XY", "preview_only": true }))?;
        assert_eq!(preview["preview"]["lossy"], json!(true));
        assert!(preview["preview"]["warnings"].as_array().ok_or("warnings")?.len() >= 2);
        assert_bad_input(&mut s2, "table.convertArchetype", json!({ "sheet_id": "c2", "target_kind": "XY" }));
        ok_cmd(&mut s2, "table.convertArchetype", json!({ "sheet_id": "c2", "target_kind": "XY", "allow_lossy": true }))?;
        assert!(ds(&s2, "c2").linked_regions.is_empty() && matches!(rs(&s2, "d0").status, ResultStatus::Failed { .. }));
        Ok(())
    }

    #[test]
    fn audit_95_randomization_and_row_sample_use_dedicated_info_sheets() -> TestResult {
        let mut session = Session::new();
        let r1 = ok_cmd(
            &mut session,
            "table.randomizeGroups",
            json!({ "sheet_id": "rand-1", "subject_count": 4, "groups": [{ "label": "Ctrl", "weight": 1 }, { "label": "Trt", "weight": 1 }], "seed": 111 }),
        )?;
        let r2 = ok_cmd(
            &mut session,
            "table.randomizeGroups",
            json!({ "sheet_id": "rand-2", "subject_count": 6, "groups": [{ "label": "Ctrl", "weight": 1 }, { "label": "Trt", "weight": 2 }], "seed": 222 }),
        )?;
        let (i1, i2) = (r1["info_sheet_id"].as_str().ok_or("i1")?, r2["info_sheet_id"].as_str().ok_or("i2")?);
        assert_ne!(i1, i2);
        assert_eq!(info(&session, i1).get_constant("randomization.seed").map(|c| &c.value), Some(&ConstantValue::Text(String::from("111"))));
        assert_eq!(info(&session, i2).get_constant("randomization.seed").map(|c| &c.value), Some(&ConstantValue::Text(String::from("222"))));

        for (src_id, auto_info, seed_a, seed_b) in [("src-mv", false, 10, 20), ("src-paired", true, 101, 202)] {
            ok_cmd(
                &mut session,
                "sheet.createData",
                json!({ "sheet_id": src_id, "kind": "multiple_variables", "rows": 8, "cols": 1, "auto_info": auto_info }),
            )?;
            for r in 0..8 {
                ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": src_id, "row": r, "col": 0, "value": (r + 1) as f64 }))?;
            }
            let s1 = ok_cmd(&mut session, "table.randomSampleRows", json!({ "source_sheet_id": src_id, "sample_size": 3, "seed": seed_a }))?;
            let s2 = ok_cmd(&mut session, "table.randomSampleRows", json!({ "source_sheet_id": src_id, "sample_size": 4, "seed": seed_b }))?;
            let (si1, si2) = (s1["info_sheet_id"].as_str().ok_or("si1")?, s2["info_sheet_id"].as_str().ok_or("si2")?);
            assert!(si1 != si2 && si1 != i1);
            assert_eq!(info(&session, si1).get_constant("sample.seed").map(|c| &c.value), Some(&ConstantValue::Text(seed_a.to_string())));
            assert_eq!(info(&session, si2).get_constant("sample.seed").map(|c| &c.value), Some(&ConstantValue::Text(seed_b.to_string())));
        }
        Ok(())
    }

    #[test]
    fn audit_96_recode_levels_remaps_glm_and_cox_reference_levels() -> TestResult {
        let rows = [
            (2.0, "ctrl", 5.0, 1.0),
            (2.2, "ctrl", 7.0, 0.0),
            (1.8, "ctrl", 9.0, 1.0),
            (6.0, "drugA", 4.0, 1.0),
            (6.1, "drugA", 6.0, 1.0),
            (5.9, "drugA", 8.0, 0.0),
            (10.0, "drugB", 2.0, 1.0),
            (9.9, "drugB", 3.0, 1.0),
            (10.1, "drugB", 5.0, 1.0),
            (2.0, "ctrl", 11.0, 0.0),
        ];
        let c0: Vec<Cell> = rows.iter().map(|r| Cell::number(r.0)).collect();
        let c1: Vec<Cell> = rows.iter().map(|r| Cell::text(r.1)).collect();
        let c2: Vec<Cell> = rows.iter().map(|r| Cell::number(r.2)).collect();
        let c3: Vec<Cell> = rows.iter().map(|r| Cell::number(r.3)).collect();
        let mut session = session_with(
            "Audit 96",
            vec![mv_sheet(
                "mv",
                "Cohort",
                &[],
                &[("Outcome", None, &c0), ("Arm", Some(VariableRole::Categorical), &c1), ("Time", None, &c2), ("Status", None, &c3)],
            )],
        );

        run_cmds(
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
        let intercept_before = find_tab_metric(&session, "glm-1", "Intercept").ok_or("intercept")?;
        let recode_out =
            ok_cmd(&mut session, "table.recodeLevels", json!({ "sheet_id": "mv", "col": 1, "mappings": [{ "from": "ctrl", "to": "Control" }] }))?;
        assert_eq!(recode_out["updated_reference_levels"], json!(2));

        let glm_rs = rs(&session, "glm-1");
        assert!(
            glm_rs.status == ResultStatus::UpToDate
                && matches!(&glm_rs.analysis.kind, AnalysisKind::GeneralizedLinearModel(g) if g.reference_levels == vec![(1, String::from("Control"))])
        );
        assert!((intercept_before - find_tab_metric(&session, "glm-1", "Intercept").ok_or("after")?).abs() < 1e-12);
        let cox_rs = rs(&session, "cox-1");
        assert!(
            cox_rs.status == ResultStatus::UpToDate
                && matches!(&cox_rs.analysis.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { reference_levels, .. }) if reference_levels == &vec![(1, String::from("Control"))])
        );
        Ok(())
    }

    #[test]
    fn audit_74_identity_conversion_preserves_single_link_copy() -> TestResult {
        let mut s = session_with(
            "Identity Link",
            vec![col_sheet("up", "Up", &[("U", &[1.0, 2.0, 3.0])]), col_sheet("dst", "Dst", &[("D", &[0.0, 0.0, 0.0])])],
        );
        ok_cmd(
            &mut s,
            "table.pasteLink",
            json!({ "source_sheet_id": "up", "target_sheet_id": "dst", "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 2, "col": 0 } }, "start_row": 0, "start_col": 0, "link_id": "id-link" }),
        )?;
        assert_eq!(
            ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "dst", "target_kind": "Column", "preview_only": true }))?["preview"]["lossy"],
            json!(false)
        );
        ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "dst", "target_kind": "Column" }))?;
        assert_eq!((ds(&s, "dst").linked_regions.len(), ds(&s, "dst").linked_regions[0].id.as_str()), (1, "id-link"));
        Ok(())
    }

    #[test]
    fn audit_74_grouped_replicates_expands_by_rows_and_detaches_transposed_link() -> TestResult {
        let grp = grouped_rep_sheet(
            "grp",
            "Grouped",
            &["R0", "R1", "R2"],
            &[("A", &[&[1.0, 2.0], &[3.0, 4.0], &[5.0, 6.0]]), ("B", &[&[100.0, 101.0], &[102.0, 103.0], &[104.0, 105.0]])],
        );
        let mut s = session_with("Grouped Expand", vec![grp, col_sheet("grp_copy", "Copy", &[("A", &[]), ("B", &[])])]);
        run_cmds(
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
        Ok(())
    }

    #[test]
    fn audit_74_xy_nonmatching_parametric_keeps_y_column_indices() -> TestResult {
        let mut xyp = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::MeanSdN, 2, 3)?;
        for r in 0..3 {
            xyp.x_cells[r][0] = Cell::number((r + 1) as f64);
            xyp.data_sets[0].cells[r] = vec![Cell::number(10.0 + r as f64), Cell::number(1.0), Cell::number(3.0)];
            xyp.data_sets[1].cells[r] = vec![Cell::number(50.0 + r as f64), Cell::number(2.0), Cell::number(3.0)];
        }
        let mut s =
            session_with("XY Param", vec![DataSheet::new("xyp", "XY Param", TableArchetype::Xy(xyp))?, col_sheet("xyp_copy", "Copy", &[("C", &[])])]);
        run_cmds(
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
        Ok(())
    }

    #[test]
    fn audit_74_mv_contingency_non_crosstab_maps_sequential_data_indices() -> TestResult {
        let mv1 = mv_sheet(
            "mv",
            "MV",
            &[],
            &[
                ("Strain", Some(VariableRole::Label), &[Cell::text("WT"), Cell::text("KO")]),
                ("Dose", Some(VariableRole::Categorical), &[Cell::number(1.0), Cell::number(2.0)]),
                ("Count", Some(VariableRole::Continuous), &[Cell::number(15.0), Cell::number(25.0)]),
            ],
        );
        let mv2 = mv_sheet(
            "mv2",
            "MV2",
            &[],
            &[
                ("L0", Some(VariableRole::Label), &[Cell::empty(), Cell::empty()]),
                ("L1", Some(VariableRole::Label), &[Cell::empty(), Cell::empty()]),
                ("Cat", Some(VariableRole::Categorical), &[Cell::number(1.0), Cell::number(2.0)]),
                ("Val", Some(VariableRole::Continuous), &[Cell::number(10.0), Cell::number(20.0)]),
            ],
        );
        let mut doc = ProjectDocument::new("MV Contingency")?;
        doc.add_data_sheet(mv1)?;
        doc.add_data_sheet(mv2)?;
        let norm = || {
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::FixedValue(0.0),
                hundred_anchor: NormalizeAnchor::FixedValue(100.0),
                output_percent: true,
                per_data_set: false,
            })
        };
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec { selected_data_sets: vec![1, 2], ..AnalysisSpec::new("mv_norm", "mv", norm())? })?)?;
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec { selected_data_sets: vec![2, 3], ..AnalysisSpec::new("mv2_norm", "mv2", norm())? })?)?;

        let mut s = Session::from_document(doc);
        ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "mv", "target_kind": "Contingency", "allow_lossy": true }))?;
        ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "mv2", "target_kind": "Contingency", "allow_lossy": true }))?;
        assert_eq!(
            (&rs(&s, "mv_norm").status, rs(&s, "mv_norm").analysis.selected_data_sets.as_slice()),
            (&ResultStatus::UpToDate, [0, 1].as_slice())
        );
        assert_eq!(
            (&rs(&s, "mv2_norm").status, rs(&s, "mv2_norm").analysis.selected_data_sets.as_slice()),
            (&ResultStatus::UpToDate, [2, 3].as_slice())
        );
        Ok(())
    }

    #[test]
    fn audit_74_broken_dependents_and_cross_sheet_hooks_stay_failed_on_recalc() -> TestResult {
        let mut doc = ProjectDocument::new("Stay Failed")?;
        doc.add_data_sheet(col_sheet("ds_a", "A", &[("10", &[1.0, 2.0, 3.0]), ("20", &[20.0, 21.0, 22.0]), ("30", &[30.0, 31.0, 32.0])]))?;
        doc.add_data_sheet(col_sheet("ds_b", "B", &[("B0", &[5.0, 6.0, 7.0]), ("B1", &[10.0, 11.0, 12.0])]))?;
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec {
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
            )?
        })?)?;
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
            "ctrl_a",
            "ds_a",
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::ControlColumnMean { column: 0 },
                hundred_anchor: NormalizeAnchor::ColumnMax,
                output_percent: true,
                per_data_set: false,
            }),
        )?)?)?;
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
            "base_a",
            "ds_a",
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                baseline_columns: vec![0],
                operation: BaselineOperation::Difference,
                baseline_kind: None,
                retain_unselected_columns: false,
            }),
        )?)?)?;

        let mut s = Session::from_document(doc);
        run_cmds(
            &mut s,
            &[
                ("project.recalculate", json!({})),
                ("table.convertArchetype", json!({ "sheet_id": "ds_a", "target_kind": "XY", "allow_lossy": true })),
            ],
        );
        assert_eq!(rs(&s, "hook_b").analysis.selected_data_sets, vec![0, 1]);
        for rid in ["hook_b", "ctrl_a", "base_a"] {
            assert!(matches!(rs(&s, rid).status, ResultStatus::Failed { .. }));
        }
        assert_eq!(ok_cmd(&mut s, "project.recalculate", json!({}))?["failed_count"], json!(3));
        for rid in ["hook_b", "ctrl_a", "base_a"] {
            assert!(matches!(rs(&s, rid).status, ResultStatus::Failed { .. }));
        }
        Ok(())
    }
}

mod conversion_simulation_and_titles {

    use curvebook_doc::{
        Cell, ColorChannelMapping, DataSheet, MultivariatePlotMode, SizeChannelMapping, SubcolumnMode, TableArchetype, VariableRole, XColumnMode,
        XyTable,
    };
    use std::error::Error;

    use crate::common::{assert_bad_inputs, col_sheet, gs, mv_sheet, ok_payload as ok_cmd, run_cmds, session_with};
    use serde_json::json;

    type TestResult = Result<(), Box<dyn Error>>;

    fn seed_xy_sheet(id: &str, title: &str, data_sets: usize, y_sub: SubcolumnMode, rows: usize) -> Result<DataSheet, Box<dyn Error>> {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, y_sub, data_sets, rows)?;
        let subs = y_sub.subcolumn_count();
        for r in 0..rows {
            xy.x_cells[r][0] = Cell::number((r + 1) as f64);
            for c in 0..data_sets {
                for s in 0..subs {
                    xy.data_sets[c].cells[r][s] = Cell::number(((c + 1) * 10 + r) as f64 + s as f64 * 0.1);
                }
            }
        }
        Ok(DataSheet::new(id, title, TableArchetype::Xy(xy))?)
    }

    #[test]
    fn fa_sec12_01_convert_archetype_remaps_point_overrides_and_propagates_multivariate_errors() -> TestResult {
        let mv1 = mv_sheet(
            "mv1",
            "MV Sheet",
            &[],
            &[
                ("Group", Some(VariableRole::Categorical), &[Cell::text("A"), Cell::text("B"), Cell::text("A")]),
                ("Dose", Some(VariableRole::Continuous), &[Cell::number(1.0), Cell::number(2.0), Cell::number(3.0)]),
                ("Resp", Some(VariableRole::Continuous), &[Cell::number(10.0), Cell::number(20.0), Cell::number(30.0)]),
            ],
        );
        let mut session = session_with(
            "SEC12-01",
            vec![
                seed_xy_sheet("xy1", "Single Y", 1, SubcolumnMode::Single, 4)?,
                seed_xy_sheet("xy2", "Dual Y", 2, SubcolumnMode::Single, 4)?,
                seed_xy_sheet("xy_rep", "Rep Y", 1, SubcolumnMode::RawReplicates(2), 3)?,
                col_sheet("col2", "Two Cols", &[("A", &[1.0, 2.0, 3.0]), ("B", &[5.0, 10.0, 15.0])]),
                mv1,
            ],
        );
        run_cmds(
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
                (
                    "graph.formatSelectedPoints",
                    json!({ "sheet_id": "gcol", "points": [{ "series_index": 1, "point_index": 2 }], "color": "#00ff00" }),
                ),
                ("graph.create", json!({ "sheet_id": "gmv", "data_sheet_id": "mv1", "kind": "multiple_variables" })),
                (
                    "graph.setSpec",
                    json!({
                        "sheet_id": "gmv",
                        "spec": { "multivariate": {
                            "plot_mode": MultivariatePlotMode::BubbleScatter, "x_column": 1, "y_column": 2,
                            "color": ColorChannelMapping::Categorical { column: 0, palette: curvebook_palette::PaletteId::OkabeIto, level_order_override: None },
                            "size": SizeChannelMapping::Variable { column: 2, min_radius_pt: 3.0, max_radius_pt: 12.0 },
                            "label_column": 0, "x_level_order_override": null, "show_convex_hulls": false, "show_confidence_ellipses": false
                        }}
                    }),
                ),
                ("table.convertArchetype", json!({ "sheet_id": "xy1", "target_kind": "Column", "allow_lossy": true })),
                ("table.convertArchetype", json!({ "sheet_id": "xy2", "target_kind": "Column", "allow_lossy": true })),
                ("table.convertArchetype", json!({ "sheet_id": "xy_rep", "target_kind": "Column", "allow_lossy": true })),
                ("table.convertArchetype", json!({ "sheet_id": "col2", "target_kind": "XY", "allow_lossy": true })),
                ("table.convertArchetype", json!({ "sheet_id": "mv1", "target_kind": "Grouped", "allow_lossy": true })),
            ],
        );

        let g1 = gs(&session, "g1");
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
        let g2 = gs(&session, "g2");
        assert_eq!((g2.spec.series.iter().map(|s| s.data_set_index).collect::<Vec<_>>(), g2.spec.point_overrides.len()), (vec![1, 2], 2));
        assert_eq!(
            (
                g2.spec.point_overrides[0].series_index,
                g2.spec.point_overrides[0].point_index,
                g2.spec.point_overrides[1].series_index,
                g2.spec.point_overrides[1].point_index,
                g2.spec.point_overrides[1].hidden
            ),
            (0, 1, 1, 2, true)
        );
        let grep = gs(&session, "grep");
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
        let gcol = gs(&session, "gcol");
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
        Ok(())
    }

    #[test]
    fn fa_sec12_10_simulate_transform_rejects_non_object_parameters_without_breaking_tuple_updates() -> TestResult {
        let mut session = session_with("SEC12-10", vec![seed_xy_sheet("xy1", "XY", 1, SubcolumnMode::Single, 5)?]);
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
        )?;
        assert_eq!(res["sheet_id"], json!("sim-1"));
        ok_cmd(
            &mut session,
            "analysis.updateParams",
            json!({ "sheet_id": "sim-1", "params": { "parameters": [["Slope", 3.0], ["Intercept", 0.5]] } }),
        )?;
        Ok(())
    }

    #[test]
    fn fa_sec12_11_set_titles_rejects_noop_and_ambiguous_title_overrides() -> TestResult {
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
        ok_cmd(&mut session, "table.setTitles", json!({ "sheet_id": "col1", "titles": ["Control", "Treated"] }))?;
        ok_cmd(&mut session, "table.setGroupTitles", json!({ "sheet_id": "col1", "col": 0, "title": "Vehicle" }))?;
        Ok(())
    }
}

mod ci_cell_placement_transforms {

    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CellCoord, CellValue, CiBound, DataSheet, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec,
        InternalLinkKind, LinkSource, MultipleVariablesTable, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
        SheetCellRange, SheetId, TableArchetype,
    };
    use curvebook_engine::Session;

    use crate::common::{col_sheet, ds, run_cmds};
    use serde_json::json;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn fa_x2_08_confidence_interval_cells_place_accurately_across_filter_decimate_unstack_and_transpose() -> TestResult {
        let mut doc = ProjectDocument::new("FA-X2-08 Native CI Placement")?;
        doc.add_data_sheet(col_sheet("dummy", "Dummy", &[("A", &[1.0, 2.0])]))?;
        let mut r = ResultSheet::new(AnalysisSpec::new("res-ci", "dummy", AnalysisKind::DescriptiveStats(Default::default()))?)?;
        r.status = ResultStatus::UpToDate;
        let num = |v: f64| ResultCell::Number { value: v, prefix: None, units: None };
        r.tabs = vec![ResultTab {
            id: String::from("summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            row_labels: (0..6).map(|i| format!("R{i}")).collect(),
            column_headers: vec![String::from("Mean"), String::from("Group"), String::from("CI")],
            rows: vec![
                vec![
                    num(10.0),
                    ResultCell::Text(String::from("A")),
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(8.5), upper: CiBound::Finite(11.5) },
                ],
                vec![
                    num(20.0),
                    ResultCell::Text(String::from("B")),
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(17.0), upper: CiBound::Open },
                ],
                vec![ResultCell::Empty; 3],
                vec![ResultCell::Empty; 3],
                vec![
                    num(30.0),
                    ResultCell::Text(String::from("A")),
                    ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(33.25) },
                ],
                vec![
                    num(40.0),
                    ResultCell::Text(String::from("B")),
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(38.0), upper: CiBound::Finite(42.0) },
                ],
            ],
            footnotes: Vec::new(),
        }];
        doc.add_result_sheet(r)?;
        for (id, cols, rows) in [("dst-dec", 3, 6), ("dst-tr", 6, 3), ("dst-un", 6, 4)] {
            doc.add_data_sheet(DataSheet::new(id, id, TableArchetype::MultipleVariables(MultipleVariablesTable::new(cols, rows)?))?)?;
        }

        let mut session = Session::from_document(doc);
        let link_src = |end_row| LinkSource::InternalSheet {
            sheet_id: SheetId::new("res-ci"),
            kind: InternalLinkKind::TerminalResultSheet,
            tab_id: Some(String::from("summary")),
            range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(end_row, 2, 0)),
        };
        run_cmds(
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
        assert_eq!(dec.cell(CellCoord::new(0, 2, 0)).unwrap().value, CellValue::Text(String::from("[8.5, 11.5]")));
        assert_eq!(dec.cell(CellCoord::new(1, 2, 0)).unwrap().value, CellValue::Empty);
        assert_eq!(dec.cell(CellCoord::new(2, 2, 0)).unwrap().value, CellValue::Text(String::from("[-inf, 33.25]")));
        assert!(
            dec.cell(CellCoord::new(4, 2, 0)).unwrap().value == CellValue::Empty
                && dec.cell(CellCoord::new(5, 2, 0)).unwrap().value == CellValue::Empty
        );

        let tr = ds(&session, "dst-tr");
        assert_eq!(
            (&tr.cell(CellCoord::new(2, 0, 0)).unwrap().value, &tr.cell(CellCoord::new(2, 1, 0)).unwrap().value),
            (&CellValue::Text(String::from("[8.5, 11.5]")), &CellValue::Text(String::from("[17, +inf]")))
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
            (&CellValue::Text(String::from("[8.5, 11.5]")), &CellValue::Text(String::from("[-inf, 33.25]")))
        );
        Ok(())
    }
}

mod table_ops_and_conversion_validation {

    use curvebook_doc::{AnalysisKind, Cell, CellCoord, DataSheet, LevelOrderKind, TableArchetype, TableKind, TransformAnalysisSpec, VariableRole};
    use std::sync::atomic::AtomicBool;

    use curvebook_engine::{Caller, ErrorCode};

    use crate::common::{assert_bad_inputs, assert_err_cases, col_sheet, ds, mv_sheet, ok_cmd, rs, run_cmds, session_with};
    use serde_json::json;

    fn seed_two_group_col(id: &str) -> DataSheet {
        col_sheet(id, "TwoGroup", &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.0]), ("Drug", &[15.2, 16.0, 14.8, 17.1, 15.9])])
    }

    #[test]
    fn r2_s07_01_convert_archetype_preview_validation_and_undo() {
        let mut session = session_with("Convert Policy", vec![seed_two_group_col("col-1")]);
        let cancel = AtomicBool::new(false);

        let preview = session
            .execute_with_caller(
                "table.convertArchetype",
                json!({ "sheet_id": "col-1", "target_kind": "Grouped", "preview_only": true }),
                Caller::Mcp,
                &cancel,
            )
            .unwrap();
        assert!(!preview.mutated);

        for caller in [Caller::Mcp, Caller::Ui] {
            let err = session
                .execute_with_caller(
                    "table.convertArchetype",
                    json!({ "sheet_id": "col-1", "target_kind": "Grouped", "preview_only": "yes" }),
                    caller,
                    &cancel,
                )
                .unwrap_err();
            assert_eq!(err.code, ErrorCode::BadInput);
        }

        let committed = session
            .execute_with_caller("table.convertArchetype", json!({ "sheet_id": "col-1", "target_kind": "Grouped" }), Caller::Ui, &cancel)
            .unwrap();
        assert!(committed.mutated && session.is_dirty() && session.undo_depth() == 1);
        assert_eq!(ds(&session, "col-1").kind(), TableKind::Grouped);
        assert!(session.undo().unwrap());
        assert_eq!(ds(&session, "col-1").kind(), TableKind::Column);
    }

    #[test]
    fn r2_s07_06_calculated_columns_protected_across_all_mv_mutations() {
        let mv = mv_sheet(
            "mv-guard",
            "MV",
            &[],
            &[
                ("Dose", None, &[Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)]),
                ("Label", Some(VariableRole::Categorical), &[Cell::text("Low"), Cell::text("Low"), Cell::text("High"), Cell::text("High")]),
            ],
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
            vec![mv_sheet(
                "mv-cat",
                "Cat",
                &[],
                &[("Group", Some(VariableRole::Categorical), &[Cell::text("Low"), Cell::text("Med"), Cell::text("High")])],
            )],
        );
        run_cmds(
            &mut session,
            &[
                ("table.setCategoricalOrder", json!({ "sheet_id": "mv-cat", "col": 0, "reference_level": "Med" })),
                (
                    "table.randomizeGroups",
                    json!({ "sheet_id": "rand-alias", "title": "Randomized", "groups": [{ "label": "Vehicle", "weight": 1 }, { "label": "Drug", "weight": 2 }], "subject_count": 6, "seed": 11 }),
                ),
            ],
        );
        let TableArchetype::MultipleVariables(updated) = &ds(&session, "mv-cat").archetype else { panic!("expected MV") };
        assert_eq!(
            updated.variables[0].level_order.order,
            LevelOrderKind::Explicit(vec![String::from("Med"), String::from("Low"), String::from("High")])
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
}

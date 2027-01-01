#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Archetype conversion, calculated columns/variables, recoding, randomization, sampling, simulation, and table mutation tests.

use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    BootstrapCiMethod, CellExclusionNote, ColumnDesignHint, ColumnTable, ContingencySpec, CovariateProfile, CurveContrastAdjustment,
    CurveContrastFamily, CurveParameterContrastSpec, FactorialAnovaSpec, FloatingNote, FormulaTerm, GlmSpec, GlmWeightSpec, LegacyLinkRef,
    LinkedDataRegion, ModelFormulaSpec, MultiplicityMethod, MultiplicitySpec, PlacementMode, RectPt, RegressionCiMethod, ResultBootstrapDistribution,
};
use curvebook_engine::{BatchCommandStep, ErrorCode};
use curvebook_palette::PaletteId;

use crate::common::{
    TempWorkspace, add_graph_with_spec, add_result, add_result_selected, assert_bad_input, assert_bad_inputs, assert_cmd_err_matrix, assert_err_code,
    assert_err_matrix, assert_err_named, assert_sheet_err_matrix, col_opt_nums, col_sheet, convert_arch, derived_archetype, ds, encode_base64,
    grouped_rep_sheet, gs, info, info_const, insert_col, mv_bubble_enc, mv_col_nums, mv_sheet, mv_table, num_cells, ok_cmd, paste_link_range,
    paste_link_subcol, recode, redo, rs, run_stats, run_wire_as_typed, save_and_reopen, scalar, session_with, set_calc, set_cell, tab_metric_ci,
    txt_cells, undo, xy_sheet,
};
use crate::prelude::*;

fn make_mv_calc_sheet(id: &str) -> DataSheet {
    mv_sheet(
        id,
        "MV Calc",
        &[],
        &[("A", None, &num_cells(&[1.0, 2.0, 3.0, 4.0])), ("B", None, &num_cells(&[10.0, 20.0, 30.0, 40.0])), ("C", None, &[])],
    )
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
    let TableArchetype::MultipleVariables(out_mv) = derived_archetype(&session, "tr-sel") else { panic!("expected MV") };
    assert_eq!((out_mv.row_count(), out_mv.variables.len()), (4, 6));
    assert_eq!(
        (out_mv.variables[3].title.as_str(), out_mv.variables[4].title.as_str(), out_mv.variables[5].title.as_str()),
        ("CtrlMean", "RollSum", "GroupSdTrt")
    );
    // CB-1673: derived columns evaluate over the full source table before `Time >= 2` filters rows,
    // so G1 CtrlMean is mean(10, 20) = 15.0, G2 CtrlMean is 100.0, and RollSum carries Time=1 rows.
    assert!((out_mv.variables[3].cells[0].active_number().unwrap() - 15.0).abs() < 1e-12);
    assert!((out_mv.variables[3].cells[1].active_number().unwrap() - 15.0).abs() < 1e-12);
    assert!((out_mv.variables[3].cells[2].active_number().unwrap() - 100.0).abs() < 1e-12);
    for (idx, exp) in [(0, 30.0), (1, 65.0), (2, 250.0), (3, 400.0)] {
        assert!((out_mv.variables[4].cells[idx].active_number().unwrap() - exp).abs() < 1e-12);
    }
    assert!(out_mv.variables[5].cells[0].is_empty());
    assert!((out_mv.variables[5].cells[2].active_number().unwrap() - 5000.0_f64.sqrt()).abs() < 1e-10);

    let report = generate_methods_report(session.document(), &SheetId::new("tr-sel"), ReportFormat::PlainText).unwrap();
    assert!(report.contains("CtrlMean") && report.contains("RollSum") && report.contains("GroupSdTrt"));

    set_cell(&mut session, "mv1", 2, 3, json!(80.0));
    let TableArchetype::MultipleVariables(mv_after) = derived_archetype(&session, "tr-sel") else { panic!("expected MV") };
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
    let TableArchetype::Xy(out_xy) = derived_archetype(&session, "tr-sel") else { panic!("expected Xy") };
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
// Recode levels: explicit orders, roles, GLM/Cox reference levels, & formulas
// ---------------------------------------------------------------------------

#[test]
fn recode_levels_orders_roles_and_model_reference_levels() {
    // 1. RV-56: explicit order & multivariate graph overrides with dedup.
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
    gspec.multivariate = Some(mv_bubble_enc(
        0,
        1,
        ColorChannelMapping::Categorical {
            column: 2,
            palette: PaletteId::OkabeIto,
            level_order_override: Some(LevelOrderSpec { order: LevelOrderKind::Explicit(vec!["c2".into(), "c1".into()]), reversed: false }),
        },
        SizeChannelMapping::Constant { radius_pt: 5.0 },
        None,
        Some(LevelOrderSpec { order: LevelOrderKind::Explicit(vec!["veh".into(), "drugB".into(), "ctrl".into(), "drugA".into()]), reversed: false }),
    ));
    doc.add_data_sheet(d1).unwrap();
    add_graph_with_spec(&mut doc, "g-mv", "MV Plot", gspec);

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
    add_graph_with_spec(&mut doc, "g-other", "Other Plot", gspec2);

    let mut s = Session::from_document(doc);
    recode(&mut s, "mv-1", 0, json!([{ "from": "ctrl", "to": "control" }, { "from": "veh", "to": "control" }]));
    let mv_after = mv_table(&s, "mv-1");
    assert_eq!(mv_after.variables[0].level_order.order, LevelOrderKind::Explicit(vec!["control".into(), "drugA".into(), "drugB".into()]));
    assert_eq!(mv_after.variables[0].ordered_levels().into_iter().map(|l| l.level).collect::<Vec<_>>(), vec!["control", "drugA", "drugB"]);
    assert_eq!(
        gs(&s, "g-mv").spec.multivariate.as_ref().unwrap().x_level_order_override.as_ref().unwrap().order,
        LevelOrderKind::Explicit(vec!["control".into(), "drugB".into(), "drugA".into()])
    );
    recode(&mut s, "mv-1", 2, json!([{ "from": "c2", "to": "CohortTwo" }]));
    let ColorChannelMapping::Categorical { level_order_override: Some(color_ov), .. } = &gs(&s, "g-mv").spec.multivariate.as_ref().unwrap().color
    else {
        panic!("expected categorical override")
    };
    assert_eq!(color_ov.order, LevelOrderKind::Explicit(vec!["CohortTwo".into(), "c1".into()]));
    assert_eq!(
        gs(&s, "g-other").spec.multivariate.as_ref().unwrap().x_level_order_override.as_ref().unwrap().order,
        LevelOrderKind::Explicit(vec!["ctrl".into(), "drugA".into()])
    );

    // 2. RV-57: refreshes inferred continuous role to categorical while keeping locked Label.
    let mut s_role = Session::new();
    run_wire_as_typed(
        &mut s_role,
        &[
            ("sheet.createData", json!({ "sheet_id": "mv-num", "kind": "multiple_variables", "cols": 2, "rows": 3, "auto_graph": false })),
            ("table.setCells", json!({ "sheet_id": "mv-num", "rows": [[1.0, 1.0], [2.0, 2.0], [3.0, 3.0]] })),
            ("table.setVariableRole", json!({ "sheet_id": "mv-num", "col": 1, "role": "label" })),
        ],
    );
    let mv_roles = |sess: &Session| {
        let mv = mv_table(sess, "mv-num");
        ((mv.variables[0].role, mv.variables[0].role_inferred), (mv.variables[1].role, mv.variables[1].role_inferred))
    };
    assert_eq!(mv_roles(&s_role), ((VariableRole::Continuous, true), (VariableRole::Label, false)));
    run_wire_as_typed(
        &mut s_role,
        &[
            (
                "table.recodeLevels",
                json!({ "sheet_id": "mv-num", "col": 0, "mappings": [{ "from": "1", "to": "Placebo" }, { "from": "2", "to": "LowDose" }, { "from": "3", "to": "HighDose" }] }),
            ),
            ("table.recodeLevels", json!({ "sheet_id": "mv-num", "col": 1, "mappings": [{ "from": "1", "to": "Subject-1" }] })),
        ],
    );
    assert_eq!(mv_roles(&s_role), ((VariableRole::Categorical, true), (VariableRole::Label, false)));
    assert_eq!(
        mv_table(&s_role, "mv-num").variables[0].ordered_levels().into_iter().map(|l| l.level).collect::<Vec<_>>(),
        vec!["Placebo", "LowDose", "HighDose"]
    );

    // 3. Audit-96: remaps GLM and Cox reference levels.
    let c0 = num_cells(&[2.0, 2.2, 1.8, 6.0, 6.1, 5.9, 10.0, 9.9, 10.1, 2.0]);
    let c1 = txt_cells(&["ctrl", "ctrl", "ctrl", "drugA", "drugA", "drugA", "drugB", "drugB", "drugB", "ctrl"]);
    let c2 = num_cells(&[5.0, 7.0, 9.0, 4.0, 6.0, 8.0, 2.0, 3.0, 5.0, 11.0]);
    let c3 = num_cells(&[1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0]);
    let mut s_ref = session_with(
        "Audit 96",
        vec![mv_sheet(
            "mv",
            "Cohort",
            &[],
            &[("Outcome", None, &c0), ("Arm", Some(VariableRole::Categorical), &c1), ("Time", None, &c2), ("Status", None, &c3)],
        )],
    );
    run_wire_as_typed(
        &mut s_ref,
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
    let intercept_before = tab_metric_ci(&s_ref, "glm-1", "Intercept").unwrap();
    let recode_out = recode(&mut s_ref, "mv", 1, json!([{ "from": "ctrl", "to": "Control" }])).payload;
    assert_eq!(recode_out["updated_reference_levels"], json!(2));
    let glm_rs = rs(&s_ref, "glm-1");
    assert!(
        glm_rs.status == ResultStatus::UpToDate
            && matches!(&glm_rs.analysis.kind, AnalysisKind::GeneralizedLinearModel(g) if g.reference_levels == vec![(1, "Control".into())])
    );
    assert!((intercept_before - tab_metric_ci(&s_ref, "glm-1", "Intercept").unwrap()).abs() < 1e-12);
    let cox_rs = rs(&s_ref, "cox-1");
    assert!(
        cox_rs.status == ResultStatus::UpToDate
            && matches!(&cox_rs.analysis.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { reference_levels, .. }) if reference_levels == &vec![(1, "Control".into())])
    );
}

#[test]
fn recode_levels_formula_literals_aliases_and_predicates_matrix() {
    // 1. CB-067: rewrites calculated column + downstream SelectAndTransform filter & derived column literals.
    let mut s = session_with(
        "Recode Formula",
        vec![mv_sheet(
            "mv-src",
            "Cohort",
            &[],
            &[
                ("Arm", Some(VariableRole::Categorical), &txt_cells(&["Placebo", "Placebo", "Drug", "Drug"])),
                ("Response", Some(VariableRole::Continuous), &num_cells(&[10.0, 12.0, 20.0, 24.0])),
            ],
        )],
    );
    run_wire_as_typed(
        &mut s,
        &[
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-src", "title": "IsPlacebo", "formula": "IF([Arm] = \"Placebo\", 1, 0)" })),
            (
                "transform.run",
                json!({
                    "sheet_id": "mv-filtered", "source_sheet_id": "mv-src", "kind": "select_and_transform", "target_archetype": "MultipleVariables",
                    "filter_formula": "[Arm] != \"Placebo\"", "derived_columns": [{ "title": "CountPlacebo", "formula": "countif([Arm], \"Placebo\")" }]
                }),
            ),
        ],
    );
    assert_eq!(
        (mv_table(&s, "mv-src").variables[2].cells[0].active_number(), mv_table(&s, "mv-src").variables[2].cells[2].active_number()),
        (Some(1.0), Some(0.0))
    );
    assert_eq!(derived_archetype(&s, "mv-filtered").row_count(), 2);

    let rec_out = recode(&mut s, "mv-src", 0, json!([{ "from": "Placebo", "to": "Vehicle" }]));
    assert_eq!(rec_out.payload["updated_formula_literals"], json!(3));
    assert_eq!(ok_cmd(&mut s, "project.recalculate", json!({})).payload["failed_count"], json!(0));
    let mv = mv_table(&s, "mv-src");
    let VariableSource::Calculated { formula, .. } = &mv.variables[2].source else { panic!("expected calculated variable") };
    assert_eq!(formula, "IF([Arm] = \"Vehicle\", 1, 0)");
    assert_eq!((mv.variables[2].cells[0].active_number(), mv.variables[2].cells[2].active_number()), (Some(1.0), Some(0.0)));
    assert_eq!(derived_archetype(&s, "mv-filtered").row_count(), 2);
    let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, .. }) =
        &rs(&s, "mv-filtered").analysis.kind
    else {
        panic!("expected SelectAndTransform")
    };
    assert_eq!((filter_formula.as_deref(), derived_columns[0].formula.as_str()), (Some("[Arm] != \"Vehicle\""), "countif([Arm], \"Vehicle\")"));

    // 2. CB-226: case-insensitive & alias column refs (exact, col(0), lowercase, A) + SelectAndTransform filter.
    let mut s_alias = session_with(
        "CB-226 Recode Alias",
        vec![mv_sheet("mv-rec", "RecodeAlias", &[], &[("Arm", Some(VariableRole::Categorical), &txt_cells(&["Placebo", "Drug"]))])],
    );
    for (title, f) in [
        ("Exact", "IF([Arm] = \"Placebo\", 1, 0)"),
        ("ByIdx", "IF(col(0) = \"Placebo\", 1, 0)"),
        ("Lower", "IF([arm] = \"Placebo\", 1, 0)"),
        ("Alias", "IF(A = \"Placebo\", 1, 0)"),
    ] {
        set_calc(&mut s_alias, "mv-rec", title, f);
    }
    ok_cmd(
        &mut s_alias,
        "transform.run",
        json!({ "sheet_id": "st-rec", "source_sheet_id": "mv-rec", "kind": "select_and_transform", "target_archetype": "MultipleVariables", "filter_formula": "A = \"Placebo\"", "derived_columns": [{ "title": "IsPbo", "formula": "IF([arm] = \"Placebo\", 1, 0)" }] }),
    );
    recode(&mut s_alias, "mv-rec", 0, json!({ "Placebo": "PBO" }));
    for col_idx in 1..=4 {
        assert_eq!(
            mv_col_nums(&s_alias, "mv-rec", col_idx),
            vec![Some(1.0), Some(0.0)],
            "col {col_idx} ({}) changed after recode",
            mv_table(&s_alias, "mv-rec").variables[col_idx].title
        );
    }
    assert_eq!(derived_archetype(&s_alias, "st-rec").row_count(), 1, "SelectAndTransform filter using alias A must still match 1 row");

    // 3. CB-227: zero-match and partial case-variant predicates.
    struct PredicateCase {
        name: &'static str,
        arms: &'static [&'static str],
        formulas: &'static [(&'static str, &'static str)],
        from: &'static str,
        to: &'static str,
        expected_recoded: u64,
        expected_cols: &'static [&'static [Option<f64>]],
    }
    const CASES: &[PredicateCase] = &[
        PredicateCase {
            name: "zero_match_leaves_formula_untouched",
            arms: &["Placebo", "Drug"],
            formulas: &[("Flag", "IF([Arm] = \"Placebo\", 1, 0)")],
            from: "PLACEBO",
            to: "PBO",
            expected_recoded: 0,
            expected_cols: &[&[Some(1.0), Some(0.0)]],
        },
        PredicateCase {
            name: "partial_case_variant_preserves_lowercase_predicate",
            arms: &["Placebo", "placebo", "Drug"],
            formulas: &[
                ("EqFlag", "IF([Arm] = \"Placebo\", 1, 0)"),
                ("NeFlag", "IF([Arm] != \"Placebo\", 1, 0)"),
                ("Cnt", "countif([Arm], \"Placebo\")"),
            ],
            from: "Placebo",
            to: "PBO",
            expected_recoded: 1,
            expected_cols: &[&[Some(1.0), Some(1.0), Some(0.0)], &[Some(0.0), Some(0.0), Some(1.0)], &[Some(2.0), Some(2.0), Some(2.0)]],
        },
    ];
    for case in CASES {
        let mut sc = session_with(case.name, vec![mv_sheet("mv-c", "Case", &[], &[("Arm", Some(VariableRole::Categorical), &txt_cells(case.arms))])]);
        for &(title, f) in case.formulas {
            set_calc(&mut sc, "mv-c", title, f);
        }
        let out = recode(&mut sc, "mv-c", 0, json!({ (case.from): case.to }));
        assert_eq!(out.payload["recoded_count"].as_u64(), Some(case.expected_recoded), "case `{}` recoded_count", case.name);
        for (idx, &exp) in case.expected_cols.iter().enumerate() {
            assert_eq!(mv_col_nums(&sc, "mv-c", idx + 1), exp, "case `{}` col {}", case.name, idx + 1);
        }
    }

    // 4. CB-1120: negative zero `-0.0` is canonical level `"0"`.
    let mut s_nz = session_with(
        "Recode Negative Zero",
        vec![mv_sheet(
            "mv-nz",
            "Cohort",
            &[],
            &[
                ("Arm", Some(VariableRole::Categorical), &num_cells(&[-0.0, 1.0, -0.0, 1.0])),
                ("Response", Some(VariableRole::Continuous), &num_cells(&[10.0, 12.0, 20.0, 24.0])),
            ],
        )],
    );
    ok_cmd(&mut s_nz, "table.setCalculatedVariable", json!({ "sheet_id": "mv-nz", "title": "IsZero", "formula": "IF([Arm] = \"0\", 1, 0)" }));
    let rec_nz = recode(&mut s_nz, "mv-nz", 0, json!([{ "from": "0", "to": "ctrl" }]));
    assert_eq!(rec_nz.payload["updated_formula_literals"], json!(1));
    let mv_nz = mv_table(&s_nz, "mv-nz");
    assert_eq!(mv_nz.variables[0].cells[0].categorical_token().as_deref(), Some("ctrl"));
    let VariableSource::Calculated { formula, .. } = &mv_nz.variables[2].source else { panic!("expected calculated variable") };
    assert_eq!(formula, "IF([Arm] = \"ctrl\", 1, 0)");
}

// ---------------------------------------------------------------------------
// Randomization, sampling, and distribution simulation
// ---------------------------------------------------------------------------

#[test]
fn table_randomize_groups_arrives_constants_dedicated_info_and_undo_redo() {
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
    assert_eq!(info_const(&session, &info1_id, "randomization.allocation_ratio"), Some(&ConstantValue::Text("2:1:1".into())));

    let mut session_b = Session::new();
    ok_cmd(&mut session_b, "table.randomizeGroups", params);
    assert_eq!(ds(&session, "rand-cb").archetype, ds(&session_b, "rand-cb").archetype);

    undo(&mut session);
    assert!(session.document().data_sheet(&SheetId::new("rand-cb")).is_none() && session.document().info_sheet(&SheetId::new(&info1_id)).is_none());
    redo(&mut session);
    assert_eq!(info_const(&session, &info1_id, "randomization.seed"), Some(&ConstantValue::Text("4242".into())));

    let out2 = ok_cmd(
        &mut session,
        "table.randomizeGroups",
        json!({ "sheet_id": "rand-pb", "groups": ["Vehicle", "Drug"], "subject_ids": ["M-01", "M-02", "M-03", "M-04", "M-05", "M-06"], "scheme": "permuted_block", "block_sizes": [2, 4], "seed": 99, "info_sheet_id": &info1_id }),
    );
    assert_eq!(
        (&out2.payload["arrive_constants"]["randomization.method"], &out2.payload["arrive_constants"]["randomization.block_sizes"]),
        (&json!("permuted_block"), &json!("2, 4"))
    );
    assert_eq!(info_const(&session, &info1_id, "randomization.total_subjects"), Some(&ConstantValue::Text("6".into())));
    undo(&mut session);
    assert_eq!(info_const(&session, &info1_id, "randomization.total_subjects"), Some(&ConstantValue::Text("12".into())));

    // Audit-95: dedicated info sheets for randomization and row sampling.
    let mut s_ded = Session::new();
    let r1 = ok_cmd(&mut s_ded, "table.randomizeGroups", json!({ "sheet_id": "rand-1", "subject_count": 4, "groups": [{ "label": "Ctrl", "weight": 1 }, { "label": "Trt", "weight": 1 }], "seed": 111 })).payload;
    let r2 = ok_cmd(&mut s_ded, "table.randomizeGroups", json!({ "sheet_id": "rand-2", "subject_count": 6, "groups": [{ "label": "Ctrl", "weight": 1 }, { "label": "Trt", "weight": 2 }], "seed": 222 })).payload;
    let (i1, i2) = (r1["info_sheet_id"].as_str().unwrap(), r2["info_sheet_id"].as_str().unwrap());
    assert_ne!(i1, i2);
    assert_eq!(
        (info_const(&s_ded, i1, "randomization.seed"), info_const(&s_ded, i2, "randomization.seed")),
        (Some(&ConstantValue::Text("111".into())), Some(&ConstantValue::Text("222".into())))
    );
    for (src_id, auto_info, seed_a, seed_b) in [("src-mv", false, 10, 20), ("src-paired", true, 101, 202)] {
        ok_cmd(
            &mut s_ded,
            "sheet.createData",
            json!({ "sheet_id": src_id, "kind": "multiple_variables", "rows": 8, "cols": 1, "auto_info": auto_info }),
        );
        for r in 0..8 {
            set_cell(&mut s_ded, src_id, r, 0, json!((r + 1) as f64));
        }
        let s1 = ok_cmd(&mut s_ded, "table.randomSampleRows", json!({ "source_sheet_id": src_id, "sample_size": 3, "seed": seed_a })).payload;
        let s2 = ok_cmd(&mut s_ded, "table.randomSampleRows", json!({ "source_sheet_id": src_id, "sample_size": 4, "seed": seed_b })).payload;
        let (si1, si2) = (s1["info_sheet_id"].as_str().unwrap(), s2["info_sheet_id"].as_str().unwrap());
        assert!(si1 != si2 && si1 != i1, "case `{src_id}` expected distinct info sheets");
        assert_eq!(info_const(&s_ded, si1, "sample.seed"), Some(&ConstantValue::Text(seed_a.to_string())));
        assert_eq!(info_const(&s_ded, si2, "sample.seed"), Some(&ConstantValue::Text(seed_b.to_string())));
    }

    // R2-S07-13: categorical order reference_level and randomizeGroups alias.
    let mut s_cat = session_with(
        "CatRef",
        vec![mv_sheet("mv-cat", "Cat", &[], &[("Group", Some(VariableRole::Categorical), &txt_cells(&["Low", "Med", "High"]))])],
    );
    run_wire_as_typed(
        &mut s_cat,
        &[
            ("table.setCategoricalOrder", json!({ "sheet_id": "mv-cat", "col": 0, "reference_level": "Med" })),
            (
                "table.randomizeGroups",
                json!({ "sheet_id": "rand-alias", "title": "Randomized", "groups": [{ "label": "Vehicle", "weight": 1 }, { "label": "Drug", "weight": 2 }], "subject_count": 6, "seed": 11 }),
            ),
        ],
    );
    assert_eq!(mv_table(&s_cat, "mv-cat").variables[0].level_order.order, LevelOrderKind::Explicit(vec!["Med".into(), "Low".into(), "High".into()]));
    assert_eq!(ds(&s_cat, "rand-alias").archetype.row_count(), 6);
}

#[test]
fn table_random_sample_rows_stratified_blank_skip_seed_validation_and_undo() {
    // 1. Stratified provenance & undo/redo.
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
    assert_eq!(
        (info_const(&session, "info-main", "sample.seed"), info_const(&session, "info-main", "sample.sample_size")),
        (Some(&ConstantValue::Text("777".into())), Some(&ConstantValue::Text("6".into())))
    );
    undo(&mut session);
    assert!(session.document().data_sheet(&SheetId::new("mv-sample")).is_none() && info_const(&session, "info-main", "sample.seed").is_none());
    redo(&mut session);
    assert!(session.document().data_sheet(&SheetId::new("mv-sample")).is_some());

    // 2. CB-069: uniform random sample skips blank rows and reports eligible population.
    let mut doc2 = ProjectDocument::new("Uniform Blank Rows").unwrap();
    doc2.add_info_sheet(InfoSheet::new_preseeded("info-rs", "Sample Info").unwrap()).unwrap();
    let mut col = col_sheet("col-sparse", "Sparse", &[("A", &[1.0, 2.0, 3.0, 4.0]), ("B", &[10.0, 20.0, 30.0, 40.0])]);
    col.info_sheet_id = Some(SheetId::new("info-rs"));
    let TableArchetype::Column(c) = &mut col.archetype else { panic!("expected Column") };
    c.row_titles.resize(10, String::new());
    for data_col in &mut c.data_sets {
        data_col.ensure_rows(10, 1).unwrap();
    }
    doc2.add_data_sheet(col).unwrap();
    let mut s2 = Session::from_document(doc2);
    assert_bad_input(
        &mut s2,
        "table.randomSampleRows",
        json!({ "source_sheet_id": "col-sparse", "sample_size": 6, "seed": 11, "sheet_id": "col-too-big" }),
    );
    let out2 =
        ok_cmd(&mut s2, "table.randomSampleRows", json!({ "source_sheet_id": "col-sparse", "sample_size": 3, "seed": 11, "sheet_id": "col-sample" }));
    assert_eq!((&out2.payload["row_count"], &out2.payload["population_size"]), (&json!(3), &json!(4)));
    assert_eq!(info_const(&s2, "info-rs", "sample.population_size"), Some(&ConstantValue::Text("4".into())));
    let TableArchetype::Column(sampled) = &ds(&s2, "col-sample").archetype else { panic!("expected Column") };
    for r in 0..3 {
        assert!(
            sampled.data_sets[0].cells[r][0].active_number().is_some() && sampled.data_sets[1].cells[r][0].active_number().is_some(),
            "sampled row {r} must not be blank"
        );
    }

    // 3. R2-S07-18: seed validation and default proportional_allocation.
    let mut s3 = session_with("RandomSampleSeed", vec![seed_two_group_col("col-rs")]);
    assert_bad_inputs(
        &mut s3,
        &[
            ("transform.run", json!({ "source_sheet_id": "col-rs", "sheet_id": "res-bad1", "kind": "random_sample", "seed": 1.5 })),
            ("transform.run", json!({ "source_sheet_id": "col-rs", "sheet_id": "res-bad2", "kind": "random_sample", "seed": -3 })),
        ],
    );
    ok_cmd(
        &mut s3,
        "transform.run",
        json!({ "source_sheet_id": "col-rs", "sheet_id": "res-rs", "kind": "random_sample", "sample_size": 3, "seed": 7 }),
    );
    assert!(matches!(
        rs(&s3, "res-rs").analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { seed: 7, proportional_allocation: true, .. })
    ));
}

#[test]
fn table_simulate_distributions_and_simulate_transform_validation() {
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
    undo(&mut session);
    assert!(session.document().data_sheet(&SheetId::new("sim-mv")).is_none());
    redo(&mut session);
    assert!(session.document().data_sheet(&SheetId::new("sim-mv")).is_some());

    // FA-SEC12-10: simulate transform rejects non-object parameters without breaking tuple updates.
    let mut s2 = session_with("SEC12-10", vec![seed_xy_grid("xy1", "XY", 1, SubcolumnMode::Single, 5)]);
    let base_kind = json!({ "Transform": { "Simulate": { "seed": 1, "row_count": 5, "replicates": 1, "x_min": 0.0, "x_max": 4.0, "equation_id": "straight_line", "parameters": [], "noise": "None" } } });
    assert_bad_inputs(
        &mut s2,
        &[
            ("transform.run", json!({ "source_sheet_id": "xy1", "kind": base_kind, "parameters": [1.0, 2.0] })),
            ("transform.run", json!({ "source_sheet_id": "xy1", "kind": base_kind, "parameters": "bad" })),
        ],
    );
    let res = ok_cmd(
        &mut s2,
        "transform.run",
        json!({ "sheet_id": "sim-1", "source_sheet_id": "xy1", "kind": base_kind, "parameters": { "Slope": 2.0, "Intercept": 1.0 } }),
    )
    .payload;
    assert_eq!(res["sheet_id"], json!("sim-1"));
    ok_cmd(&mut s2, "analysis.updateParams", json!({ "sheet_id": "sim-1", "params": { "parameters": [["Slope", 3.0], ["Intercept", 0.5]] } }));
}

// ---------------------------------------------------------------------------
// Calculated columns, cycle guards, & MV rename collision protection
// ---------------------------------------------------------------------------

#[test]
fn calculated_column_guards_and_cycle_detection() {
    // 1. Manual edits, clear, paste, and MV-mutation guards.
    let mut s = session_with("Calc Guards", vec![make_mv_calc_sheet("mv-calc"), col_sheet("src-1", "Source", &[("S", &[99.0; 4])])]);
    ok_cmd(&mut s, "table.setCalculatedVariable", json!({ "sheet_id": "mv-calc", "col": 2, "formula": "=A + B", "overwrite_entered": true }));
    assert_eq!(mv_table(&s, "mv-calc").variables[2].cells[0].active_number(), Some(11.0));
    assert_sheet_err_matrix(
        &mut s,
        "mv-calc",
        &[
            ("setCell_calc", "table.setCell", json!({ "row": 0, "col": 2, "value": 999.0 }), ErrorCode::Conflict),
            (
                "setCells_calc",
                "table.setCells",
                json!({ "edits": [{ "row": 0, "col": 0, "value": 99.0 }, { "row": 0, "col": 2, "value": 777.0 }] }),
                ErrorCode::Conflict,
            ),
            ("clearCell_calc", "table.clearCells", json!({ "row": 1, "col": 2 }), ErrorCode::Conflict),
            ("clearRange_calc", "table.clearCells", json!({ "row_start": 0, "row_end": 1, "col_start": 1, "col_end": 2 }), ErrorCode::Conflict),
            ("pasteText_calc", "table.paste", json!({ "start_row": 0, "start_col": 1, "text": "50\t60\n70\t80" }), ErrorCode::Conflict),
            ("pasteRows_calc", "table.paste", json!({ "start_row": 0, "start_col": 1, "rows": [[50.0, 60.0]] }), ErrorCode::Conflict),
            ("setRole_calc", "table.setVariableRole", json!({ "col": 2, "role": "Continuous" }), ErrorCode::Conflict),
            ("setRole_to_calc", "table.setVariableRole", json!({ "col": 0, "role": "Calculated" }), ErrorCode::BadInput),
            ("recode_calc", "table.recodeLevels", json!({ "col": 2, "mappings": { "11": "Eleven" } }), ErrorCode::Conflict),
            (
                "pasteHeader_calc",
                "table.paste",
                json!({ "start_row": 0, "start_col": 2, "text": "Hijacked", "propagate_title_header": true }),
                ErrorCode::Conflict,
            ),
            (
                "importCsv_calc",
                "table.importCsv",
                json!({ "csv": "9\n9\n", "has_header": false, "replace": false, "anchor": { "row": 0, "col": 2, "subcol": 0 } }),
                ErrorCode::Conflict,
            ),
        ],
    );
    assert_err_named(
        &mut s,
        "pasteLink_calc",
        "table.pasteLink",
        json!({ "source_sheet_id": "src-1", "target_sheet_id": "mv-calc", "start_col": 2 }),
        ErrorCode::Conflict,
    );
    let mv = mv_table(&s, "mv-calc");
    assert_eq!(
        (mv.variables[0].cells[0].active_number(), mv.variables[1].cells[0].active_number(), mv.variables[2].cells[0].active_number()),
        (Some(1.0), Some(10.0), Some(11.0))
    );

    set_cell(&mut s, "mv-calc", 0, 0, json!(5.0));
    assert_eq!(mv_table(&s, "mv-calc").variables[2].cells[0].active_number(), Some(15.0));
    ok_cmd(&mut s, "table.paste", json!({ "sheet_id": "mv-calc", "start_row": 0, "start_col": 0, "text": "2\n3" }));
    assert_eq!(
        (mv_table(&s, "mv-calc").variables[2].cells[0].active_number(), mv_table(&s, "mv-calc").variables[2].cells[1].active_number()),
        (Some(12.0), Some(23.0))
    );
    ok_cmd(&mut s, "table.paste", json!({ "sheet_id": "mv-calc", "start_row": 0, "start_col": 1, "text": "100\n200" }));
    let mv = mv_table(&s, "mv-calc");
    assert_eq!((mv.variables[2].cells[0].active_number(), mv.variables[2].cells[1].active_number()), (Some(102.0), Some(203.0)));
    assert!(matches!(mv.variables[2].source, VariableSource::Calculated { .. }));
    ok_cmd(&mut s, "table.clearCells", json!({ "sheet_id": "mv-calc", "all": true }));
    let mv = mv_table(&s, "mv-calc");
    assert!(matches!(mv.variables[2].source, VariableSource::Calculated { .. }) && matches!(mv.variables[0].cells[0].value, CellValue::Empty));

    // 2. Cycle guard runs before mutation.
    let mut sc = session_with("Cycle Guard", vec![make_mv_calc_sheet("mv-cyc")]);
    ok_cmd(&mut sc, "table.setCalculatedVariable", json!({ "sheet_id": "mv-cyc", "col": 1, "formula": "=A * 2", "overwrite_entered": true }));
    assert_cmd_err_matrix(
        &mut sc,
        "table.setCalculatedVariable",
        ErrorCode::CycleDetected,
        &[
            ("self_col", json!({ "sheet_id": "mv-cyc", "col": 2, "formula": "=C + 1" })),
            ("self_new_title", json!({ "sheet_id": "mv-cyc", "title": "LoopCol", "formula": "=LoopCol + 1" })),
            ("mutual_cycle", json!({ "sheet_id": "mv-cyc", "col": 0, "formula": "=B + 1", "overwrite_entered": true })),
            ("overwrite_self", json!({ "sheet_id": "mv-cyc", "col": 1, "formula": "=B + A" })),
        ],
    );
    let mvc = mv_table(&sc, "mv-cyc");
    assert_eq!(
        (mvc.variables.len(), mvc.variables[0].cells[0].active_number(), mvc.variables[1].cells[1].active_number()),
        (3, Some(1.0), Some(4.0))
    );
    assert!(matches!(mvc.variables[0].source, VariableSource::Entered) && matches!(mvc.variables[2].source, VariableSource::Entered));
    assert!(matches!(&mvc.variables[1].source, VariableSource::Calculated { formula } if formula.trim_start_matches('=').trim() == "A * 2"));
}

#[test]
fn mv_rename_collision_and_positional_alias_shadowing_rejected() {
    let ws = TempWorkspace::new("mv-rename-collision");

    // 1. Collision with formula dependency rejected & values preserved.
    let mut s1 = session_with(
        "MV Rename Collision",
        vec![mv_sheet("mv-1", "Cohort", &[], &[("Control", None, &num_cells(&[100.0, 200.0])), ("Treatment", None, &num_cells(&[10.0, 20.0]))])],
    );
    set_calc(&mut s1, "mv-1", "Double", "=[Treatment] * 2");
    assert_eq!(mv_col_nums(&s1, "mv-1", 2), vec![Some(20.0), Some(40.0)]);
    assert_err_matrix(
        &mut s1,
        &[
            ("exact_dup", "table.setTitles", json!({ "sheet_id": "mv-1", "col": 1, "title": "Control" }), ErrorCode::Conflict),
            ("case_dup", "table.setTitles", json!({ "sheet_id": "mv-1", "col": 1, "title": "control" }), ErrorCode::Conflict),
            ("batch_dup", "table.setTitles", json!({ "sheet_id": "mv-1", "titles": ["Control", "Control"] }), ErrorCode::Conflict),
            ("swap_dup", "table.setTitles", json!({ "sheet_id": "mv-1", "col": 0, "title": "Treatment" }), ErrorCode::Conflict),
        ],
    );
    let mv_after = mv_table(&s1, "mv-1");
    assert_eq!((mv_after.variables[0].title.as_str(), mv_after.variables[1].title.as_str()), ("Control", "Treatment"));
    assert!(
        matches!(&mv_after.variables[2].source, VariableSource::Calculated { formula } if formula.trim_start_matches('=').trim() == "[Treatment] * 2")
    );
    assert_eq!(mv_col_nums(&s1, "mv-1", 2), vec![Some(20.0), Some(40.0)]);
    let mut reopened = save_and_reopen(&mut s1, &ws.workdir.join("mv-rename.curvebook"));
    ok_cmd(&mut reopened, "project.recalculate", json!({}));
    assert_eq!(mv_col_nums(&reopened, "mv-1", 2), vec![Some(20.0), Some(40.0)]);

    // 2. Positional alias shadowing (`A * 2` bound to col 0) rejected; non-shadowing rename succeeds.
    let mut s2 = session_with(
        "MV Positional Alias",
        vec![mv_sheet(
            "mv-alias",
            "Alias MV",
            &[],
            &[
                ("Control", None, &num_cells(&[1.0, 2.0])),
                ("Treatment", None, &num_cells(&[10.0, 20.0])),
                ("Scaled", None, &[Cell::empty(), Cell::empty()]),
            ],
        )],
    );
    ok_cmd(&mut s2, "table.setCalculatedVariable", json!({ "sheet_id": "mv-alias", "col": 2, "formula": "A * 2", "overwrite_entered": true }));
    assert_eq!(mv_col_nums(&s2, "mv-alias", 2), vec![Some(2.0), Some(4.0)]);
    assert_err_matrix(
        &mut s2,
        &[
            ("shadow_upper_A", "table.setTitles", json!({ "sheet_id": "mv-alias", "col": 1, "title": "A" }), ErrorCode::Conflict),
            ("shadow_lower_a", "table.setTitles", json!({ "sheet_id": "mv-alias", "titles": ["Control", "a", "Scaled"] }), ErrorCode::Conflict),
        ],
    );
    assert_eq!((mv_table(&s2, "mv-alias").variables[1].title.as_str(), mv_col_nums(&s2, "mv-alias", 2)), ("Treatment", vec![Some(2.0), Some(4.0)]));
    ok_cmd(&mut s2, "table.setTitles", json!({ "sheet_id": "mv-alias", "col": 0, "title": "Ctrl" }));
    assert_eq!(mv_col_nums(&s2, "mv-alias", 2), vec![Some(2.0), Some(4.0)]);
    let reopened2 = save_and_reopen(&mut s2, &ws.workdir.join("alias.curvebook"));
    assert_eq!(mv_col_nums(&reopened2, "mv-alias", 2), vec![Some(2.0), Some(4.0)]);
}

// ---------------------------------------------------------------------------
// Nested subcolumn, atomic batch, paste/clear/titles/X guards, & CI placement
// ---------------------------------------------------------------------------

#[test]
fn da02_02_nested_subcolumn_count_uses_biological_units() {
    let make_nested = |id: &str, title: &str, bio: usize, rows: usize| {
        let mut nt = NestedTable::new(2, bio, rows).unwrap();
        for g in &mut nt.groups {
            for (r, row) in g.cells.iter_mut().enumerate() {
                for (s, cell) in row.iter_mut().enumerate() {
                    *cell = Cell::number((r * 100 + s) as f64);
                }
            }
        }
        DataSheet::new(id, title, TableArchetype::Nested(nt)).unwrap()
    };
    let mut session = session_with("DA-02-02 Nested", vec![make_nested("nest-tall", "Tall", 3, 12), make_nested("nest-wide", "Wide", 5, 2)]);

    ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "nest-tall", "all": true }));
    let tall_after = ds(&session, "nest-tall");
    assert!((0..2).all(|c| (0..12).all(|r| (0..3).all(|s| tall_after.cell(CellCoord::new(r, c, s)).unwrap().is_empty()))));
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
    assert!((0..2).all(|c| (0..2).all(|r| (0..5).all(|s| wide_after.cell(CellCoord::new(r, c, s)).unwrap().is_empty()))));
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

    let batch = |s: &mut Session, steps: &[(&str, Value)]| {
        let v: Vec<_> = steps.iter().map(|(id, p)| BatchCommandStep::new(*id, p.clone())).collect();
        s.execute_batch_atomic(&v, Caller::Ui, &cancel).unwrap();
    };
    batch(&mut session, &[("sheet.select", json!({ "sheet_id": "s1" }))]);
    assert_eq!(session.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("s1"));
    assert!(!session.is_dirty() && session.undo_depth() == undo_before && session.redo_depth() == redo_before);

    batch(
        &mut session,
        &[
            ("sheet.rename", json!({ "sheet_id": "s1", "title": "First A" })),
            ("sheet.rename", json!({ "sheet_id": "s1", "title": "First B" })),
            ("project.save", json!({ "path": save_path.to_str().unwrap() })),
        ],
    );
    assert!(!session.is_dirty() && session.undo_depth() == undo_before + 1 && session.redo_depth() == 0);

    ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": "s1", "title": "First Dirty" }));
    let dirty_undo = session.undo_depth();
    for path in [&save_path, &save_path_2] {
        batch(&mut session, &[("project.save", json!({ "path": path.to_str().unwrap() }))]);
        assert!(!session.is_dirty() && session.undo_depth() == dirty_undo && session.file_path().is_some());
    }
    batch(
        &mut session,
        &[("sheet.rename", json!({ "sheet_id": "s1", "title": "Unsaved Edit" })), ("project.open", json!({ "path": save_path.to_str().unwrap() }))],
    );
    assert!(!session.is_dirty());
    batch(
        &mut session,
        &[("project.save", json!({ "path": save_path.to_str().unwrap() })), ("sheet.rename", json!({ "sheet_id": "s1", "title": "After Save" }))],
    );
    assert!(session.is_dirty());

    let (doc_before_undo, undo_depth_pre) = (session.document().clone(), session.undo_depth());
    batch(&mut session, &[("edit.undo", json!({}))]);
    assert_eq!((session.undo_depth(), session.redo_depth()), (undo_depth_pre - 1, 1));
    batch(&mut session, &[("edit.redo", json!({}))]);
    assert_eq!((session.undo_depth(), session.redo_depth(), session.document()), (undo_depth_pre, 0, &doc_before_undo));
}

#[test]
fn table_titles_generated_x_and_paste_exclusion_contracts() {
    // 1. FA-SEC12-11: setTitles/setGroupTitles reject noop & ambiguous overrides.
    let mut s = session_with("SEC12-11", vec![col_sheet("col1", "Col", &[("A", &[]), ("B", &[])])]);
    for cmd_id in ["table.setTitles", "table.setGroupTitles"] {
        assert_bad_inputs(
            &mut s,
            &[
                (cmd_id, json!({ "sheet_id": "col1" })),
                (cmd_id, json!({ "sheet_id": "col1", "titles": [] })),
                (cmd_id, json!({ "sheet_id": "col1", "row_titles": [] })),
                (cmd_id, json!({ "sheet_id": "col1", "titles": ["A", "B"], "title": "Single", "col": 0 })),
            ],
        );
    }
    run_wire_as_typed(
        &mut s,
        &[
            ("table.setTitles", json!({ "sheet_id": "col1", "titles": ["Control", "Treated"] })),
            ("table.setGroupTitles", json!({ "sheet_id": "col1", "col": 0, "title": "Vehicle" })),
        ],
    );

    // 2. setXCells rejects generated X while preserving exclusion.
    let mut sx = Session::new();
    run_wire_as_typed(
        &mut sx,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "xy-gen", "title": "Generated X", "kind": "xy", "rows": 3, "cols": 1, "x_mode": { "GeneratedSequence": { "start": 10.0, "step": 5.0, "progression": "Arithmetic" } } }),
            ),
            ("table.setCells", json!({ "sheet_id": "xy-gen", "rows": [[1.0], [2.0], [3.0]], "start_row": 0, "start_col": 0 })),
        ],
    );
    assert_bad_input(&mut sx, "table.setXCells", json!({ "sheet_id": "xy-gen", "row": 0, "value": 99.0 }));
    ok_cmd(&mut sx, "table.excludeCells", json!({ "sheet_id": "xy-gen", "target": "x", "row": 1, "excluded": true }));
    assert_bad_inputs(
        &mut sx,
        &[
            ("table.setXCells", json!({ "sheet_id": "xy-gen", "row": 1, "value": 99.0 })),
            ("table.setXCells", json!({ "sheet_id": "xy-gen", "values": [100.0, 200.0], "start_row": 0 })),
        ],
    );
    let TableArchetype::Xy(xy) = &ds(&sx, "xy-gen").archetype else { panic!("expected XY") };
    assert!(xy.x_cells[1][0].excluded && xy.raw_x_value_at(1) == Some(15.0));

    // 3. R2-S05-01 & paste-over-excluded: paste & clear prune exclusion notes; untouched notes survive ragged paste.
    let mut sp = session_with("PastePruneNotes", vec![col_sheet("c1", "Col", &[("A", &[10.0, 20.0]), ("B", &[30.0, 40.0])])]);
    ok_cmd(&mut sp, "table.excludeCellsWithReason", json!({ "sheet_id": "c1", "reason_tag": "outlier", "coords": [[0, 0], [1, 0]] }));
    assert_eq!(ds(&sp, "c1").exclusion_notes.len(), 2);
    ok_cmd(&mut sp, "table.paste", json!({ "sheet_id": "c1", "start_row": 0, "start_col": 0, "text": "42.0" }));
    assert_eq!((ds(&sp, "c1").exclusion_notes.len(), ds(&sp, "c1").exclusion_notes[0].coord), (1, CellCoord::new(1, 0, 0)));
    ok_cmd(&mut sp, "table.clearCells", json!({ "sheet_id": "c1", "all": true }));
    assert!(ds(&sp, "c1").exclusion_notes.is_empty());

    ok_cmd(
        &mut sp,
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "c1", "row": 0, "col": 0, "reason_tag": "pipetting_error", "note": "bubble" }),
    );
    ok_cmd(&mut sp, "table.paste", json!({ "sheet_id": "c1", "text": "20*\n", "start_row": 0, "start_col": 0 }));
    let cell = ds(&sp, "c1").cell(CellCoord::new(0, 0, 0)).unwrap();
    assert_eq!((cell.value.clone(), cell.excluded), (CellValue::Number(20.0), true));
    assert!(ds(&sp, "c1").exclusion_notes.is_empty());
    run_wire_as_typed(
        &mut sp,
        &[
            ("table.excludeCellsWithReason", json!({ "sheet_id": "c1", "row": 0, "col": 0, "reason_tag": "pipetting_error", "note": "repeat" })),
            ("table.excludeCellsWithReason", json!({ "sheet_id": "c1", "row": 1, "col": 1, "reason_tag": "instrument_fault", "note": "keep" })),
            (
                "table.paste",
                json!({ "sheet_id": "c1", "rows": [[{ "value": 20.0, "excluded": true }, 55.0], [77.0]], "start_row": 0, "start_col": 0 }),
            ),
        ],
    );
    assert_eq!(
        (ds(&sp, "c1").exclusion_notes.len(), ds(&sp, "c1").exclusion_notes[0].coord, ds(&sp, "c1").exclusion_notes[0].reason_tag.as_str()),
        (1, CellCoord::new(1, 1, 0), "instrument_fault")
    );

    // 4. Structured rows paste & pasteTranspose preserve newlines, unpaired quotes, and excluded empty cells.
    let mv_g = mv_sheet(
        "mv-grid",
        "Grid",
        &[],
        &[
            ("Notes", None, &[Cell::empty(), Cell::empty()]),
            ("Quotes", None, &[Cell::empty(), Cell::empty()]),
            ("Ex", None, &[Cell::empty(), Cell::empty()]),
        ],
    );
    let mut sg = session_with("Typed Grid Paste", vec![mv_g, col_sheet("col-t", "Transposed", &[("A", &[0.0]), ("B", &[0.0]), ("C", &[0.0])])]);
    run_wire_as_typed(
        &mut sg,
        &[
            (
                "table.paste",
                json!({ "sheet_id": "mv-grid", "rows": [["line1\nline2", "\"unpaired quote", { "value": null, "excluded": true }], ["alpha\nbeta", "mid\"quote", { "value": null, "excluded": true }]] }),
            ),
            (
                "table.pasteTranspose",
                json!({ "sheet_id": "col-t", "rows": [["row1\nrow2", "\"leading"], [1.5, { "value": null, "excluded": true }]] }),
            ),
        ],
    );
    let g = ds(&sg, "mv-grid");
    assert_eq!(g.cell(CellCoord::new(0, 0, 0)).unwrap(), &Cell::text("line1\nline2"));
    assert_eq!(g.cell(CellCoord::new(0, 1, 0)).unwrap(), &Cell::text("\"unpaired quote"));
    assert_eq!(g.cell(CellCoord::new(0, 2, 0)).unwrap(), &Cell { value: CellValue::Empty, excluded: true });
    assert_eq!(g.cell(CellCoord::new(1, 2, 0)).unwrap(), &Cell { value: CellValue::Empty, excluded: true });
    let ct = ds(&sg, "col-t");
    assert_eq!(ct.cell(CellCoord::new(0, 0, 0)).unwrap(), &Cell::text("row1\nrow2"));
    assert_eq!(ct.cell(CellCoord::new(1, 0, 0)).unwrap(), &Cell::text("\"leading"));
    assert_eq!(ct.cell(CellCoord::new(1, 1, 0)).unwrap(), &Cell { value: CellValue::Empty, excluded: true });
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

// ---------------------------------------------------------------------------
// MV default columns persistence (Audit #93)
// ---------------------------------------------------------------------------

#[test]
fn audit_93_mv_default_columns_persisted_before_appending_calculated_var() {
    let doses = [-8.0, -7.0, -6.0, -5.0, -4.0, -8.0, -7.0, -6.0, -5.0, -4.0];
    let bio_g: Vec<Cell> = (0..10).map(|r| Cell::text(if r < 5 { "A" } else { "B" })).collect();
    let bio_y: Vec<Cell> = doses
        .iter()
        .enumerate()
        .map(|(r, &d)| {
            Cell::number(if r < 5 { 10.0 + 90.0 / (1.0 + 10.0_f64.powf(-6.0 - d)) } else { 15.0 + 80.0 / (1.0 + 10.0_f64.powf(-5.5 - d)) })
        })
        .collect();
    let mv_bio = mv_sheet(
        "mv-bio",
        "MV Bio",
        &[],
        &[("Group", Some(VariableRole::Categorical), &bio_g), ("Dose", None, &num_cells(&doses)), ("Resp", None, &bio_y)],
    );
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

// ---------------------------------------------------------------------------
// Archetype conversion matrix (Audit #74, R2-S07-01, FA-SEC12-01, baselines, ragged)
// ---------------------------------------------------------------------------

#[test]
fn audit_74_convert_archetype_remaps_dependents_links_and_broken_hooks() {
    // 1. XY -> Column: remaps incoming/outgoing links, descriptive stats, graph series, and cross-sheet column-title hook.
    let mut doc = ProjectDocument::new("Audit 74").unwrap();
    doc.add_data_sheet(xy_sheet("xy", "XY Source", "Conc", &[1.0, 2.0, 3.0, 4.0], &[("10", &[100.0, 110.0, 120.0, 130.0])])).unwrap();
    doc.add_data_sheet(col_sheet("up", "Upstream", &[("U", &[100.0, 110.0, 120.0, 130.0])])).unwrap();
    doc.add_data_sheet(col_sheet("copy", "Linked Copy", &[("C", &[])])).unwrap();
    doc.add_data_sheet(xy_sheet("xy2", "Downstream XY", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[20.0, 40.0, 60.0, 80.0])])).unwrap();
    let mut nl_hook = NonlinearFitSpec::new("custom");
    nl_hook.custom_dsl = Some("Y = K * A * X".into());
    nl_hook.parameter_rules = vec![
        ParameterRule { name: "K".into(), scope: ParameterScope::Local, initial_override: Some(1.0), lower_bound: None, upper_bound: None },
        hook_rule("A", HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("xy"), data_set_index: 0 }),
    ];
    add_result(&mut doc, "res-hook", "xy2", AnalysisKind::NonlinearRegression(Box::new(nl_hook)));

    let mut session = Session::from_document(doc);
    paste_link_range(&mut session, "xy", "copy", 0, 0, 3, 0, 0, 0, "out-copy");
    paste_link_range(&mut session, "up", "xy", 0, 0, 3, 0, 0, 0, "in-up");
    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "desc-explicit", "source_sheet_id": "xy", "kind": "descriptive_stats", "selected_data_sets": [0] })),
            ("stats.run", json!({ "sheet_id": "desc-all", "source_sheet_id": "xy", "kind": "descriptive_stats" })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy", "kind": "xy" })),
            ("table.convertArchetype", json!({ "sheet_id": "xy", "target_kind": "Column" })),
        ],
    );
    assert_eq!((ds(&session, "xy").linked_regions.len(), ds(&session, "xy").linked_regions[0].target_range.start.col), (1, 1));
    for rid in ["desc-explicit", "desc-all"] {
        assert_eq!((&rs(&session, rid).status, rs(&session, rid).analysis.selected_data_sets.as_slice()), (&ResultStatus::UpToDate, [1].as_slice()));
        assert!((tab_metric_ci(&session, rid, "Median").unwrap() - 115.0).abs() < 1e-9);
    }
    assert_eq!((gs(&session, "g-xy").spec.series[0].data_set_index, &rs(&session, "res-hook").status), (1, &ResultStatus::UpToDate));
    assert!((rs(&session, "res-hook").lookup_scalar("K", Some(0)).unwrap() - 2.0).abs() < 1e-6);
    set_cell(&mut session, "up", 0, 0, json!(500.0));
    assert_eq!(ds(&session, "copy").archetype.data_cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number), Some(500.0));

    // 2. Column -> XY detaches incoming & outgoing links on col 0 with lossy preview + allow_lossy gate.
    let mut s2 = session_with(
        "Unmap",
        vec![
            col_sheet("up2", "Up2", &[("U", &[1.0, 2.0, 3.0])]),
            col_sheet("c2", "Two Cols", &[("A", &[1.0, 2.0, 3.0]), ("B", &[10.0, 11.0, 12.0])]),
            col_sheet("dst2", "Dest", &[("Copy", &[])]),
        ],
    );
    paste_link_range(&mut s2, "up2", "c2", 0, 0, 2, 0, 0, 0, "in-col0");
    paste_link_range(&mut s2, "c2", "dst2", 0, 0, 2, 0, 0, 0, "out-x");
    ok_cmd(&mut s2, "stats.run", json!({ "sheet_id": "d0", "source_sheet_id": "c2", "kind": "descriptive_stats", "selected_data_sets": [0] }));
    let preview = ok_cmd(&mut s2, "table.convertArchetype", json!({ "sheet_id": "c2", "target_kind": "XY", "preview_only": true }));
    assert_eq!(preview.payload["preview"]["lossy"], json!(true));
    assert!(preview.payload["preview"]["warnings"].as_array().unwrap().len() >= 2);
    assert!(preview.payload["preview"]["warnings"].as_array().unwrap().iter().any(|w| w.as_str().is_some_and(|s| s.contains("out-x"))));
    assert!(preview.warnings.iter().any(|w| w.contains("out-x")));
    assert_bad_inputs(
        &mut s2,
        &[
            ("table.convertArchetype", json!({ "sheet_id": "c2", "target_kind": "XY" })),
            ("table.convertArchetype", json!({ "sheet_id": "c2", "target_kind": "XY", "allow_lossy": false })),
        ],
    );
    assert_eq!((ds(&s2, "c2").kind(), ds(&s2, "dst2").linked_regions.len()), (TableKind::Column, 1));
    let converted = convert_arch(&mut s2, "c2", "XY", true);
    assert!(converted.payload["preview"]["lossy"] == json!(true) && converted.warnings.iter().any(|w| w.contains("out-x")));
    assert!(ds(&s2, "c2").kind() == TableKind::Xy && ds(&s2, "c2").linked_regions.is_empty() && ds(&s2, "dst2").linked_regions.is_empty());
    assert!(matches!(rs(&s2, "d0").status, ResultStatus::Failed { .. }));

    // 3. Broken dependents & cross-sheet hooks stay failed on recalc.
    let mut doc3 = ProjectDocument::new("Stay Failed").unwrap();
    doc3.add_data_sheet(col_sheet("ds_a", "A", &[("10", &[1.0, 2.0, 3.0]), ("20", &[20.0, 21.0, 22.0]), ("30", &[30.0, 31.0, 32.0])])).unwrap();
    doc3.add_data_sheet(col_sheet("ds_b", "B", &[("B0", &[5.0, 6.0, 7.0]), ("B1", &[10.0, 11.0, 12.0])])).unwrap();
    add_result_selected(
        &mut doc3,
        "hook_b",
        "ds_b",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("ds_a"), data_set_index: 0 }),
            hundred_anchor: NormalizeAnchor::ColumnMax,
            output_percent: true,
            per_data_set: false,
        }),
        vec![0, 1],
    );
    add_result(
        &mut doc3,
        "ctrl_a",
        "ds_a",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::ControlColumnMean { column: 0 },
            hundred_anchor: NormalizeAnchor::ColumnMax,
            output_percent: true,
            per_data_set: false,
        }),
    );
    add_result(
        &mut doc3,
        "base_a",
        "ds_a",
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Difference,
            baseline_kind: None,
            retain_unselected_columns: false,
        }),
    );
    let mut s3 = Session::from_document(doc3);
    run_wire_as_typed(
        &mut s3,
        &[("project.recalculate", json!({})), ("table.convertArchetype", json!({ "sheet_id": "ds_a", "target_kind": "XY", "allow_lossy": true }))],
    );
    assert_eq!(rs(&s3, "hook_b").analysis.selected_data_sets, vec![0, 1]);
    for rid in ["hook_b", "ctrl_a", "base_a"] {
        assert!(matches!(rs(&s3, rid).status, ResultStatus::Failed { .. }));
    }
    assert_eq!(ok_cmd(&mut s3, "project.recalculate", json!({})).payload["failed_count"], json!(3));
    for rid in ["hook_b", "ctrl_a", "base_a"] {
        assert!(matches!(rs(&s3, rid).status, ResultStatus::Failed { .. }));
    }
}

#[test]
fn audit_74_and_r2_s07_01_archetype_conversion_matrix() {
    // 1. Contingency conversion.
    let grp_c =
        grouped_rep_sheet("grp-1", "2x2 Counts", &["Exposed", "Unexposed"], &[("Case", &[&[18.0], &[6.0]]), ("Control", &[&[12.0], &[24.0]])]);
    let mut sc = session_with("Convert Contingency", vec![grp_c]);
    convert_arch(&mut sc, "grp-1", "contingency", false);
    let TableArchetype::Contingency(cont) = &ds(&sc, "grp-1").archetype else { panic!("expected Contingency") };
    assert_eq!(
        (&cont.row_titles, cont.data_sets[0].cells[0][0].active_number(), cont.data_sets[1].cells[1][0].active_number()),
        (&vec!["Exposed".to_owned(), "Unexposed".to_owned()], Some(18.0), Some(24.0))
    );

    // 2. R2-S07-01: preview_only validation across callers + undo.
    let mut sp = session_with("Convert Policy", vec![seed_two_group_col("col-1")]);
    let cancel = AtomicBool::new(false);
    assert!(
        !sp.execute_with_caller(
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
            sp.execute_with_caller(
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
        sp.execute_with_caller("table.convertArchetype", json!({ "sheet_id": "col-1", "target_kind": "Grouped" }), Caller::Ui, &cancel).unwrap();
    assert!(committed.mutated && sp.is_dirty() && sp.undo_depth() == 1 && ds(&sp, "col-1").kind() == TableKind::Grouped);
    undo(&mut sp);
    assert_eq!(ds(&sp, "col-1").kind(), TableKind::Column);

    // 3. Identity conversion preserves single link copy.
    let mut s_id =
        session_with("Identity Link", vec![col_sheet("up", "Up", &[("U", &[1.0, 2.0, 3.0])]), col_sheet("dst", "Dst", &[("D", &[0.0, 0.0, 0.0])])]);
    paste_link_range(&mut s_id, "up", "dst", 0, 0, 2, 0, 0, 0, "id-link");
    assert_eq!(
        ok_cmd(&mut s_id, "table.convertArchetype", json!({ "sheet_id": "dst", "target_kind": "Column", "preview_only": true })).payload["preview"]["lossy"],
        json!(false)
    );
    convert_arch(&mut s_id, "dst", "Column", false);
    assert_eq!((ds(&s_id, "dst").linked_regions.len(), ds(&s_id, "dst").linked_regions[0].id.as_str()), (1, "id-link"));

    // 4. Grouped replicates expands by rows & detaches transposed link.
    let grp = grouped_rep_sheet(
        "grp",
        "Grouped",
        &["R0", "R1", "R2"],
        &[("A", &[&[1.0, 2.0], &[3.0, 4.0], &[5.0, 6.0]]), ("B", &[&[100.0, 101.0], &[102.0, 103.0], &[104.0, 105.0]])],
    );
    let mut s_grp = session_with("Grouped Expand", vec![grp, col_sheet("grp_copy", "Copy", &[("A", &[]), ("B", &[])])]);
    paste_link_range(&mut s_grp, "grp", "grp_copy", 0, 0, 2, 1, 0, 0, "grp-out");
    run_wire_as_typed(
        &mut s_grp,
        &[
            ("stats.run", json!({ "sheet_id": "grp_desc", "source_sheet_id": "grp", "kind": "descriptive_stats", "selected_data_sets": [1] })),
            ("table.convertArchetype", json!({ "sheet_id": "grp", "target_kind": "Column", "allow_lossy": true })),
        ],
    );
    assert_eq!(
        (ds(&s_grp, "grp").archetype.column_count(), &rs(&s_grp, "grp_desc").status, rs(&s_grp, "grp_desc").analysis.selected_data_sets.as_slice()),
        (6, &ResultStatus::UpToDate, [3, 4, 5].as_slice())
    );
    assert!(ds(&s_grp, "grp_copy").linked_regions.is_empty());

    // 5. XY non-matching parametric keeps Y column indices.
    let mut xyp = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::MeanSdN, 2, 3).unwrap();
    for r in 0..3 {
        xyp.x_cells[r][0] = Cell::number((r + 1) as f64);
        xyp.data_sets[0].cells[r] = num_cells(&[10.0 + r as f64, 1.0, 3.0]);
        xyp.data_sets[1].cells[r] = num_cells(&[50.0 + r as f64, 2.0, 3.0]);
    }
    let mut s_xyp = session_with(
        "XY Param",
        vec![DataSheet::new("xyp", "XY Param", TableArchetype::Xy(xyp)).unwrap(), col_sheet("xyp_copy", "Copy", &[("C", &[])])],
    );
    paste_link_range(&mut s_xyp, "xyp", "xyp_copy", 0, 1, 2, 1, 0, 0, "xyp-out");
    run_wire_as_typed(
        &mut s_xyp,
        &[
            ("stats.run", json!({ "sheet_id": "xyp_desc", "source_sheet_id": "xyp", "kind": "descriptive_stats", "selected_data_sets": [1] })),
            ("graph.create", json!({ "sheet_id": "g_xyp", "data_sheet_id": "xyp", "kind": "xy" })),
            ("table.convertArchetype", json!({ "sheet_id": "xyp", "target_kind": "Column", "allow_lossy": true })),
        ],
    );
    assert_eq!(
        (ds(&s_xyp, "xyp").archetype.column_count(), &rs(&s_xyp, "xyp_desc").status, rs(&s_xyp, "xyp_desc").analysis.selected_data_sets.as_slice()),
        (2, &ResultStatus::UpToDate, [1].as_slice())
    );
    assert_eq!((gs(&s_xyp, "g_xyp").spec.series[0].data_set_index, gs(&s_xyp, "g_xyp").spec.series[1].data_set_index), (0, 1));
    assert!(
        matches!(ds(&s_xyp, "xyp_copy").linked_regions[0].spec.source, LinkSource::InternalSheet { range, .. } if range.start.col == 1 && range.end.col == 1)
    );

    // 6. MV -> Contingency non-crosstab maps sequential data indices.
    let mut doc_mv = ProjectDocument::new("MV Contingency").unwrap();
    doc_mv
        .add_data_sheet(mv_sheet(
            "mv",
            "MV",
            &[],
            &[
                ("Strain", Some(VariableRole::Label), &txt_cells(&["WT", "KO"])),
                ("Dose", Some(VariableRole::Categorical), &num_cells(&[1.0, 2.0])),
                ("Count", Some(VariableRole::Continuous), &num_cells(&[15.0, 25.0])),
            ],
        ))
        .unwrap();
    doc_mv
        .add_data_sheet(mv_sheet(
            "mv2",
            "MV2",
            &[],
            &[
                ("L0", Some(VariableRole::Label), &[Cell::empty(), Cell::empty()]),
                ("L1", Some(VariableRole::Label), &[Cell::empty(), Cell::empty()]),
                ("Cat", Some(VariableRole::Categorical), &num_cells(&[1.0, 2.0])),
                ("Val", Some(VariableRole::Continuous), &num_cells(&[10.0, 20.0])),
            ],
        ))
        .unwrap();
    let norm = || {
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::FixedValue(100.0),
            output_percent: true,
            per_data_set: false,
        })
    };
    add_result_selected(&mut doc_mv, "mv_norm", "mv", norm(), vec![1, 2]);
    add_result_selected(&mut doc_mv, "mv2_norm", "mv2", norm(), vec![2, 3]);
    let mut s_mv = Session::from_document(doc_mv);
    run_wire_as_typed(
        &mut s_mv,
        &[
            ("table.convertArchetype", json!({ "sheet_id": "mv", "target_kind": "Contingency", "allow_lossy": true })),
            ("table.convertArchetype", json!({ "sheet_id": "mv2", "target_kind": "Contingency", "allow_lossy": true })),
        ],
    );
    assert_eq!(
        (&rs(&s_mv, "mv_norm").status, rs(&s_mv, "mv_norm").analysis.selected_data_sets.as_slice()),
        (&ResultStatus::UpToDate, [0, 1].as_slice())
    );
    assert_eq!(
        (&rs(&s_mv, "mv2_norm").status, rs(&s_mv, "mv2_norm").analysis.selected_data_sets.as_slice()),
        (&ResultStatus::UpToDate, [2, 3].as_slice())
    );
}

#[test]
fn convert_column_to_xy_remaps_baselines_ragged_links_and_point_overrides() {
    // 1. Baseline columns and baseline_kind remapping.
    let mut doc = ProjectDocument::new("Baseline Convert").unwrap();
    doc.add_data_sheet(col_sheet("col-1", "Assay", &[("Time", &[0.0, 1.0, 2.0]), ("Background", &[1.0, 2.0, 3.0]), ("Signal", &[11.0, 14.0, 17.0])]))
        .unwrap();
    for (id, cols, bk) in [
        ("rb-cols-only", vec![1], None),
        ("rb-kind-rowwise", vec![1], Some(BaselineKind::ColumnsRowWise(vec![1]))),
        ("rb-kind-only-empty-cols", vec![], Some(BaselineKind::ColumnsRowWise(vec![1]))),
        ("rb-moved-to-x", vec![], Some(BaselineKind::ColumnsRowWise(vec![0]))),
    ] {
        add_result_selected(
            &mut doc,
            id,
            "col-1",
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                baseline_columns: cols,
                operation: BaselineOperation::Difference,
                baseline_kind: bk,
                retain_unselected_columns: false,
            }),
            vec![2],
        );
    }
    let mut s = Session::from_document(doc);
    let derived_col0 = |sess: &Session, rid: &str| -> Vec<Option<f64>> {
        let a = derived_archetype(sess, rid);
        (0..3).map(|r| a.data_cell(CellCoord::new(r, 0, 0)).and_then(Cell::active_number)).collect()
    };
    ok_cmd(&mut s, "project.recalculate", json!({}));
    for rid in ["rb-cols-only", "rb-kind-rowwise", "rb-kind-only-empty-cols"] {
        assert_eq!(derived_col0(&s, rid), vec![Some(10.0), Some(12.0), Some(14.0)], "pre-convert `{rid}`");
    }
    run_wire_as_typed(
        &mut s,
        &[("table.convertArchetype", json!({ "sheet_id": "col-1", "target_kind": "XY", "allow_lossy": true })), ("project.recalculate", json!({}))],
    );
    for rid in ["rb-cols-only", "rb-kind-rowwise", "rb-kind-only-empty-cols"] {
        assert_eq!(
            (&rs(&s, rid).status, derived_col0(&s, rid)),
            (&ResultStatus::UpToDate, vec![Some(10.0), Some(12.0), Some(14.0)]),
            "post-convert `{rid}`"
        );
    }
    assert!(matches!(rs(&s, "rb-moved-to-x").status, ResultStatus::Failed { .. }));

    // 2. Ragged owned cells remapping & preserving manual cells.
    let ws = TempWorkspace::new("conv-ragged-link");
    let csv_path = ws.workdir.join("ragged.csv");
    std::fs::write(&csv_path, "10,20\n30\n").unwrap();
    let mut sr = Session::new();
    run_wire_as_typed(
        &mut sr,
        &[
            ("sheet.createData", json!({ "sheet_id": "t1", "title": "T1", "kind": "column", "cols": 4, "rows": 2 })),
            (
                "table.setCells",
                json!({ "sheet_id": "t1", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 1, "col": 2, "value": 999.0 }, { "row": 0, "col": 3, "value": 1001.0 }] }),
            ),
            (
                "table.importCsv",
                json!({ "sheet_id": "t1", "path": csv_path.to_string_lossy(), "has_header": false, "replace": false, "link": true, "start_row": 0, "start_col": 1 }),
            ),
        ],
    );
    let conv = convert_arch(&mut sr, "t1", "XY", true);
    assert!(!conv.warnings.iter().any(|w| w.contains("not automatically remapped")), "unexpected warning: {:?}", conv.warnings);
    assert!(ok_cmd(&mut sr, "project.recalculate", json!({ "include_external_links": true })).warnings.is_empty());
    assert_eq!(
        (
            ds(&sr, "t1").cell(CellCoord::new(1, 1, 0)).and_then(Cell::active_number),
            ds(&sr, "t1").cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number)
        ),
        (Some(999.0), Some(10.0))
    );
    assert_err_code(&mut sr, "table.setCell", json!({ "sheet_id": "t1", "row": 0, "col": 0, "value": 666.0 }), ErrorCode::Conflict);
    set_cell(&mut sr, "t1", 1, 1, json!(998.0));
    std::fs::write(&csv_path, "").unwrap();
    assert!(ok_cmd(&mut sr, "project.recalculate", json!({ "include_external_links": true })).warnings.is_empty());
    assert_eq!(
        (
            ds(&sr, "t1").cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number),
            ds(&sr, "t1").cell(CellCoord::new(0, 1, 0)).and_then(Cell::active_number),
            ds(&sr, "t1").cell(CellCoord::new(1, 0, 0)).and_then(Cell::active_number),
            ds(&sr, "t1").cell(CellCoord::new(1, 1, 0)).and_then(Cell::active_number),
        ),
        (None, None, None, Some(998.0))
    );
    let reopened = save_and_reopen(&mut sr, &ws.workdir.join("reopen.curvebook"));
    assert_eq!(ds(&reopened, "t1").cell(CellCoord::new(1, 1, 0)).and_then(Cell::active_number), Some(998.0));

    // 3. FA-SEC12-01: point overrides & multivariate graph propagation across archetype conversions.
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
    let mut so = session_with(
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
        &mut so,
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
                json!({ "sheet_id": "gmv", "spec": { "multivariate": mv_bubble_enc(1, 2, ColorChannelMapping::Categorical { column: 0, palette: PaletteId::OkabeIto, level_order_override: None }, SizeChannelMapping::Variable { column: 2, min_radius_pt: 3.0, max_radius_pt: 12.0 }, Some(0), None) } }),
            ),
            ("table.convertArchetype", json!({ "sheet_id": "xy1", "target_kind": "Column", "allow_lossy": true })),
            ("table.convertArchetype", json!({ "sheet_id": "xy2", "target_kind": "Column", "allow_lossy": true })),
            ("table.convertArchetype", json!({ "sheet_id": "xy_rep", "target_kind": "Column", "allow_lossy": true })),
            ("table.convertArchetype", json!({ "sheet_id": "col2", "target_kind": "XY", "allow_lossy": true })),
            ("table.convertArchetype", json!({ "sheet_id": "mv1", "target_kind": "Grouped", "allow_lossy": true })),
        ],
    );
    let (g1, g2, grep, gcol) = (gs(&so, "g1"), gs(&so, "g2"), gs(&so, "grep"), gs(&so, "gcol"));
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
    assert!(gs(&so, "gmv").spec.multivariate.is_none());
}

// ---------------------------------------------------------------------------
// Subcolumn mode lossy guards (point overrides & subcolumn links)
// ---------------------------------------------------------------------------

#[test]
fn set_subcolumn_mode_lossy_guards_for_point_overrides_and_subcolumn_links() {
    // 1. Point overrides warning & allow_lossy gate.
    let mut s1 = Session::new();
    run_wire_as_typed(
        &mut s1,
        &[
            ("sheet.createData", json!({ "sheet_id": "xy-ov", "title": "XY", "kind": "xy", "cols": 1, "rows": 2, "replicates": 3 })),
            ("table.setXCells", json!({ "sheet_id": "xy-ov", "values": [1.0, 2.0] })),
            ("graph.create", json!({ "sheet_id": "g-ov", "data_sheet_id": "xy-ov" })),
            (
                "graph.formatSelectedPoints",
                json!({ "sheet_id": "g-ov", "overrides": [{ "series_index": 0, "point_index": 0, "subcol": 2, "color": "#ff0000" }] }),
            ),
        ],
    );
    let prev = ok_cmd(
        &mut s1,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "xy-ov", "subcolumn_mode": "raw_replicates", "replicates": 2, "preview_only": true }),
    );
    assert_eq!((&prev.payload["preview"]["lossy"], &prev.payload["preview"]["affected_point_overrides"]), (&json!(true), &json!(1)));
    assert!(prev.warnings.iter().any(|w| w.contains("point style override")));
    assert_bad_input(&mut s1, "table.setSubcolumnMode", json!({ "sheet_id": "xy-ov", "subcolumn_mode": "raw_replicates", "replicates": 2 }));
    let exec = ok_cmd(
        &mut s1,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "xy-ov", "subcolumn_mode": "raw_replicates", "replicates": 2, "allow_lossy": true }),
    );
    assert!(exec.warnings.iter().any(|w| w.contains("point style override")) && gs(&s1, "g-ov").spec.point_overrides.is_empty());

    // 2. Broken subcolumn links detached only when confirmed.
    let mut s2 = session_with(
        "Subcol Links",
        vec![
            col_sheet("up", "Up", &[("U", &[7.0, 8.0])]),
            col_sheet("dst-broken", "Broken", &[("V", &[0.0, 0.0])]),
            col_sheet("dst-safe", "Safe", &[("S", &[0.0, 0.0])]),
        ],
    );
    run_wire_as_typed(
        &mut s2,
        &[
            ("sheet.createData", json!({ "sheet_id": "src", "title": "Src", "kind": "xy", "cols": 1, "rows": 2, "replicates": 3 })),
            ("table.setXCells", json!({ "sheet_id": "src", "values": [1.0, 2.0] })),
            (
                "table.pasteLink",
                json!({ "source_sheet_id": "up", "target_sheet_id": "src", "start_row": 0, "start_col": 0, "start_subcol": 2, "link_id": "in-sub2" }),
            ),
        ],
    );
    paste_link_subcol(&mut s2, "src", "dst-broken", 0, 0, 2, 1, 0, 2, "out-sub2");
    paste_link_subcol(&mut s2, "src", "dst-safe", 0, 0, 0, 1, 0, 0, "out-sub0");

    let prev2 = ok_cmd(
        &mut s2,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "src", "subcolumn_mode": "raw_replicates", "replicates": 2, "preview_only": true }),
    );
    assert_eq!(
        (
            &prev2.payload["preview"]["lossy"],
            &prev2.payload["preview"]["detached_incoming_link_ids"],
            &prev2.payload["preview"]["detached_outgoing_link_ids"]
        ),
        (&json!(true), &json!(["in-sub2"]), &json!(["out-sub2"]))
    );
    assert!(
        prev2.warnings.iter().any(|w| w.contains("in-sub2"))
            && prev2.warnings.iter().any(|w| w.contains("out-sub2"))
            && !prev2.warnings.iter().any(|w| w.contains("out-sub0"))
    );
    assert_bad_input(&mut s2, "table.setSubcolumnMode", json!({ "sheet_id": "src", "subcolumn_mode": "raw_replicates", "replicates": 2 }));
    let shrink = ok_cmd(
        &mut s2,
        "table.setSubcolumnMode",
        json!({ "sheet_id": "src", "subcolumn_mode": "raw_replicates", "replicates": 2, "allow_lossy": true }),
    );
    assert!(shrink.warnings.iter().any(|w| w.contains("in-sub2")) && shrink.warnings.iter().any(|w| w.contains("out-sub2")));
    assert!(ds(&s2, "src").linked_regions.is_empty() && ds(&s2, "dst-broken").linked_regions.is_empty());
    assert_eq!((ds(&s2, "dst-safe").linked_regions.len(), ds(&s2, "dst-safe").linked_regions[0].id.as_str()), (1, "out-sub0"));
    assert_eq!(ok_cmd(&mut s2, "project.recalculate", json!({})).payload["failed_count"], json!(0));
}

// ---------------------------------------------------------------------------
// R17.12 Extract & Rearrange role bindings
// ---------------------------------------------------------------------------

#[test]
fn r17_12_extract_roles_dispatch_rename_undo_clear_save_and_validation() {
    // 1. Dispatch, canonicalization, methods report, categorical order, and column insertion.
    let mut session = seed_extract_roles_mv_session();
    ok_cmd(
        &mut session,
        "analysis.add",
        json!({ "sheet_id": "tr-xy-idx", "source_sheet_id": "mv1", "kind": "select_and_transform", "target_archetype": "Xy", "roles": { "x": 0, "response": 3, "group": 1, "replicate": 2 } }),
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
    let TableArchetype::Xy(xy_out) = derived_archetype(&session, "tr-xy-idx") else { panic!("expected Xy") };
    assert_eq!((xy_out.x_title.as_str(), xy_out.data_sets.len(), xy_out.y_subcolumn_mode), ("Time", 2, SubcolumnMode::RawReplicates(2)));
    assert_eq!(
        (
            xy_out.data_sets[0].title.as_str(),
            xy_out.data_sets[1].title.as_str(),
            xy_out.data_sets[0].cells[1][0].active_number(),
            xy_out.data_sets[1].cells[1][1].active_number()
        ),
        ("Vehicle", "Drug", Some(20.0), Some(64.0))
    );
    let report = generate_methods_report(session.document(), &SheetId::new("tr-xy-idx"), ReportFormat::PlainText).unwrap();
    assert!(report.contains("X: Time") && report.contains("Response: Signal") && report.contains("Group: Arm") && report.contains("Replicate: Rep"));

    ok_cmd(&mut session, "table.setCategoricalOrder", json!({ "sheet_id": "mv1", "col": "Arm", "levels": ["Drug", "Vehicle"] }));
    let TableArchetype::Xy(xy_ord) = derived_archetype(&session, "tr-xy-idx") else { panic!("expected Xy") };
    assert_eq!(
        (
            xy_ord.data_sets[0].title.as_str(),
            xy_ord.data_sets[1].title.as_str(),
            xy_ord.data_sets[0].cells[1][0].active_number(),
            xy_ord.data_sets[1].cells[1][0].active_number()
        ),
        ("Drug", "Vehicle", Some(60.0), Some(20.0))
    );

    let mut shifted_doc = session.document().clone();
    let TableArchetype::MultipleVariables(mv) = &mut shifted_doc.data_sheet_mut(&SheetId::new("mv1")).unwrap().archetype else {
        panic!("expected MV")
    };
    let mut inserted = VariableColumn::new("Batch", 8).unwrap();
    inserted.cells = txt_cells(&["B1"; 8]).into();
    mv.variables.insert(0, inserted);
    let mut shifted_session = Session::from_document(shifted_doc);
    ok_cmd(&mut shifted_session, "analysis.run", json!({ "sheet_id": "tr-xy-idx" }));
    assert_eq!(rs(&shifted_session, "tr-xy-idx").status, ResultStatus::UpToDate);
    let TableArchetype::Xy(xy_ins) = derived_archetype(&shifted_session, "tr-xy-idx") else { panic!("expected Xy") };
    assert_eq!(
        (xy_ins.x_title.as_str(), xy_ins.data_sets[0].cells[1][0].active_number(), xy_ins.data_sets[1].cells[1][0].active_number()),
        ("Time", Some(60.0), Some(20.0))
    );

    // 2. Rename propagation, collisions, undo/redo, clearing roles with null, & save/reopen.
    assert_err_matrix(
        &mut session,
        &[
            ("clear_bound_title", "table.setTitles", json!({ "sheet_id": "mv1", "col": 0, "title": "" }), ErrorCode::Conflict),
            ("collide_bound_title", "table.setTitles", json!({ "sheet_id": "mv1", "col": 1, "title": "Time" }), ErrorCode::Conflict),
        ],
    );
    ok_cmd(&mut session, "table.setTitles", json!({ "sheet_id": "mv1", "col": 0, "title": "TimeHr" }));
    assert_eq!(
        (&rs(&session, "tr-xy-idx").status, bound_role_x(&session, "tr-xy-idx")),
        (&ResultStatus::UpToDate, Some(ExtractColumnRef::Name("TimeHr".into())))
    );
    let TableArchetype::Xy(xy_ren) = derived_archetype(&session, "tr-xy-idx") else { panic!("expected Xy") };
    assert_eq!(xy_ren.x_title, "TimeHr");
    undo(&mut session);
    assert_eq!(bound_role_x(&session, "tr-xy-idx"), Some(ExtractColumnRef::Name("Time".into())));
    redo(&mut session);
    assert_eq!(bound_role_x(&session, "tr-xy-idx"), Some(ExtractColumnRef::Name("TimeHr".into())));

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "tr-col", "source_sheet_id": "mv1", "kind": "select_and_transform", "target_archetype": "Column", "roles": { "group": "Arm", "response": "Signal", "subject": "Rep" } }),
    );
    let TableArchetype::Column(col_out) = derived_archetype(&session, "tr-col") else { panic!("expected Column") };
    assert_eq!((col_out.data_sets.len(), col_out.design_hint), (2, ColumnDesignHint::PairedRepeatedMeasures));
    ok_cmd(
        &mut session,
        "analysis.updateParams",
        json!({ "sheet_id": "tr-col", "selected_data_sets": [1, 3], "params": { "target_archetype": "Column", "roles": null, "subject_column": 2 } }),
    );
    let r_clr = rs(&session, "tr-col");
    assert_eq!(r_clr.status, ResultStatus::UpToDate);
    assert!(matches!(
        r_clr.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: None, subject_column: Some(2), .. })
    ));
    let tmp = TempWorkspace::new("r17-12-roles");
    let reopened = save_and_reopen(&mut session, &tmp.workdir.join("extract_roles.curvebook"));
    assert_eq!(
        (&rs(&reopened, "tr-xy-idx").status, &rs(&reopened, "tr-xy-idx").analysis.kind),
        (&ResultStatus::UpToDate, &rs(&session, "tr-xy-idx").analysis.kind)
    );

    // 3. Validation matrix + duplicate-title index retention.
    let mut sv = session_with(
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
    assert_err_matrix(
        &mut sv,
        &[
            (
                "unknown_name",
                "analysis.add",
                json!({ "source_sheet_id": "mv-dup", "kind": "select_and_transform", "target_archetype": "Xy", "roles": { "x": "X", "response": "DoesNotExist" } }),
                ErrorCode::BadInput,
            ),
            (
                "ambiguous_dup_title",
                "analysis.add",
                json!({ "source_sheet_id": "mv-dup", "kind": "select_and_transform", "target_archetype": "Xy", "roles": { "x": "X", "response": "Dup" } }),
                ErrorCode::BadInput,
            ),
            (
                "oob_index",
                "analysis.add",
                json!({ "source_sheet_id": "mv-dup", "kind": "select_and_transform", "target_archetype": "Xy", "roles": { "x": 0, "response": 99 } }),
                ErrorCode::BadInput,
            ),
            (
                "subject_conflict",
                "analysis.add",
                json!({ "source_sheet_id": "mv-dup", "kind": "select_and_transform", "target_archetype": "Column", "subject_column": 3, "roles": { "group": "Subj", "response": "X", "subject": "Subj" } }),
                ErrorCode::BadInput,
            ),
            (
                "non_mv_source",
                "analysis.add",
                json!({ "source_sheet_id": "col-src", "kind": "select_and_transform", "target_archetype": "Xy", "roles": { "x": 0, "response": 0 } }),
                ErrorCode::Conflict,
            ),
        ],
    );
    ok_cmd(
        &mut sv,
        "analysis.add",
        json!({ "sheet_id": "tr-dup-idx", "source_sheet_id": "mv-dup", "kind": "select_and_transform", "target_archetype": "Xy", "roles": { "x": 0, "response": 1 } }),
    );
    let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(ref b), .. }) = rs(&sv, "tr-dup-idx").analysis.kind else {
        panic!("expected ExtractRoleBindings")
    };
    assert_eq!((&b.x, &b.response), (&Some(ExtractColumnRef::Name("X".into())), &Some(ExtractColumnRef::Index(1))));
}

#[test]
fn extract_role_pivot_reorder_derived_response_and_confusable_guard() {
    // 1. Pivot reorder preserves downstream dataset selection across undo/redo/re-run.
    let mut s1 = seed_extract_roles_mv_session();
    run_wire_as_typed(
        &mut s1,
        &[
            (
                "analysis.add",
                json!({ "sheet_id": "pivot", "source_sheet_id": "mv1", "kind": "select_and_transform", "target_archetype": "Xy", "roles": { "x": "Time", "response": "Signal", "group": "Arm", "replicate": "Rep" } }),
            ),
            ("stats.run", json!({ "sheet_id": "vehicle-stats", "source_sheet_id": "pivot", "kind": "descriptive_stats", "selected_data_sets": [0] })),
        ],
    );
    let before = rs(&s1, "vehicle-stats").tabs.clone();
    assert_eq!(before[0].column_headers, ["Vehicle"]);
    ok_cmd(&mut s1, "table.setCategoricalOrder", json!({ "sheet_id": "mv1", "col": "Arm", "levels": ["Drug", "Vehicle"] }));
    assert_eq!(
        (&rs(&s1, "vehicle-stats").status, rs(&s1, "vehicle-stats").analysis.selected_data_sets.as_slice(), &rs(&s1, "vehicle-stats").tabs),
        (&ResultStatus::UpToDate, [1].as_slice(), &before)
    );
    undo(&mut s1);
    assert_eq!(rs(&s1, "vehicle-stats").analysis.selected_data_sets, [0]);
    redo(&mut s1);
    ok_cmd(&mut s1, "analysis.run", json!({ "sheet_id": "pivot" }));
    assert_eq!((rs(&s1, "vehicle-stats").analysis.selected_data_sets.as_slice(), &rs(&s1, "vehicle-stats").tabs), ([1].as_slice(), &before));

    // 2. Role stays on derived response after source column rename.
    let mut s2 = seed_extract_roles_mv_session();
    ok_cmd(
        &mut s2,
        "analysis.add",
        json!({ "sheet_id": "pivot", "source_sheet_id": "mv1", "kind": "select_and_transform", "target_archetype": "Xy", "derived_columns": [{ "title": "Signal", "formula": "Signal * 2" }], "roles": { "x": "Time", "response": "Signal", "group": "Arm", "replicate": "Rep" } }),
    );
    let before_arch = derived_archetype(&s2, "pivot").clone();
    let TableArchetype::Xy(xy) = &before_arch else { panic!("expected XY pivot") };
    assert_eq!(xy.data_sets[0].cells[0][0].active_number(), Some(20.0));
    ok_cmd(&mut s2, "table.setTitles", json!({ "sheet_id": "mv1", "col": 3, "title": "RawSignal" }));
    assert_eq!((&rs(&s2, "pivot").status, derived_archetype(&s2, "pivot")), (&ResultStatus::UpToDate, &before_arch));
    let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(roles), .. }) = &rs(&s2, "pivot").analysis.kind else {
        panic!("expected explicit roles")
    };
    assert_eq!(roles.response, Some(ExtractColumnRef::Name("Signal".into())));

    // 3. CB-208: canonical title persisted and resists confusable variables (including legacy uncanonicalized).
    let mut s3 = session_with(
        "CB-208 Extract Role",
        vec![mv_sheet("mv-role", "Roles", &[], &[("Time", None, &num_cells(&[1.0, 2.0])), ("Y", None, &num_cells(&[10.0, 20.0]))])],
    );
    ok_cmd(
        &mut s3,
        "transform.run",
        json!({ "sheet_id": "ext-xy", "source_sheet_id": "mv-role", "kind": "select_and_transform", "target_archetype": "Xy", "roles": { "x": "time", "response": "Y" } }),
    );
    assert_eq!(bound_role_x(&s3, "ext-xy"), Some(ExtractColumnRef::Name("Time".into())));
    let extract_x_vals = |sess: &Session| -> Vec<Option<f64>> {
        let TableArchetype::Xy(xy) = derived_archetype(sess, "ext-xy") else { panic!("expected Xy") };
        xy.x_cells.iter().map(|row| row[0].active_number()).collect()
    };
    assert_eq!(extract_x_vals(&s3), vec![Some(1.0), Some(2.0)]);
    set_calc(&mut s3, "mv-role", "time", "Time*60");
    assert_eq!((&rs(&s3, "ext-xy").status, extract_x_vals(&s3)), (&ResultStatus::UpToDate, vec![Some(1.0), Some(2.0)]));
    assert_err_code(&mut s3, "table.insertColumn", json!({ "sheet_id": "mv-role", "at_col": 0, "title": "Time" }), ErrorCode::Conflict);

    let mut s4 = session_with(
        "CB-208 Legacy",
        vec![mv_sheet("mv-legacy", "LegacyRoles", &[], &[("Time", None, &num_cells(&[1.0, 2.0])), ("Y", None, &num_cells(&[10.0, 20.0]))])],
    );
    ok_cmd(
        &mut s4,
        "transform.run",
        json!({ "sheet_id": "ext-leg", "source_sheet_id": "mv-legacy", "kind": "select_and_transform", "target_archetype": "Xy", "roles": { "x": "Time", "response": "Y" } }),
    );
    let mut legacy_doc = s4.document().clone();
    if let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(r), .. }) =
        &mut legacy_doc.result_sheet_mut(&SheetId::new("ext-leg")).unwrap().analysis.kind
    {
        r.x = Some(ExtractColumnRef::Name("time".into()));
    }
    let mut s4 = Session::from_document(legacy_doc);
    assert_err_code(
        &mut s4,
        "table.setCalculatedVariable",
        json!({ "sheet_id": "mv-legacy", "title": "time", "formula": "Time*60" }),
        ErrorCode::Conflict,
    );
}

// ---------------------------------------------------------------------------
// Insert rows & insert column live-link / analysis / graph remapping matrices
// ---------------------------------------------------------------------------

#[test]
fn insert_rows_adjacent_and_outbound_live_link_policy_matrix() {
    // 1. Crossing adjacent incoming linked region rejected across paste, importCsv, and pasteLink.
    let mut s1 = session_with(
        "CrossInsert",
        vec![
            col_sheet("src", "Source", &[("V", &[100.0, 200.0, 300.0])]),
            col_sheet("ins", "Insert", &[("I", &[99.0])]),
            col_sheet("dst", "Dest", &[("A", &[10.0, 20.0, 30.0, 40.0]), ("B", &[0.0, 0.0, 0.0, 0.0])]),
        ],
    );
    ok_cmd(
        &mut s1,
        "table.pasteLink",
        json!({ "source_sheet_id": "src", "target_sheet_id": "dst", "start_row": 0, "start_col": 1, "link_id": "lnk-b" }),
    );
    for (name, cmd, params) in [
        ("paste_insert_rows", "table.paste", json!({ "sheet_id": "dst", "text": "99\n", "start_row": 1, "start_col": 0, "mode": "insert_rows" })),
        (
            "csv_insert_rows",
            "table.importCsv",
            json!({ "sheet_id": "dst", "csv": "99\n", "has_header": false, "replace": false, "link": false, "mode": "insert_rows", "start_row": 1, "start_col": 0 }),
        ),
        (
            "link_insert_rows",
            "table.pasteLink",
            json!({ "source_sheet_id": "ins", "target_sheet_id": "dst", "mode": "insert_rows", "start_row": 1, "start_col": 0 }),
        ),
    ] {
        let err = assert_err_named(&mut s1, name, cmd, params, ErrorCode::Conflict);
        assert!(err.message().contains("lnk-b"), "case `{name}` expected link ID, got {}", err.message());
    }
    assert_eq!(
        (ds(&s1, "dst").archetype.row_count(), ds(&s1, "dst").linked_regions[0].target_range),
        (4, SheetCellRange::new(CellCoord::new(0, 1, 0), CellCoord::new(2, 1, 0)))
    );
    assert_eq!(
        (col_opt_nums(&s1, "dst", 0), col_opt_nums(&s1, "dst", 1)),
        (vec![Some(10.0), Some(20.0), Some(30.0), Some(40.0)], vec![Some(100.0), Some(200.0), Some(300.0), Some(0.0)])
    );

    // 2. Link wholly below insertion shifts down intact & stays reactive.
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
    assert_eq!(
        (dst2.archetype.row_count(), dst2.linked_regions[0].target_range, dst2.linked_regions[0].spec.placement.anchor.row),
        (5, SheetCellRange::new(CellCoord::new(3, 1, 0), CellCoord::new(4, 1, 0)), 3)
    );
    assert_eq!(col_opt_nums(&s2, "dst2", 0), vec![Some(1.0), Some(99.0), Some(2.0), Some(3.0), Some(4.0)]);
    assert_eq!(&col_opt_nums(&s2, "dst2", 1)[3..5], &[Some(100.0), Some(200.0)]);
    set_cell(&mut s2, "src", 0, 0, json!(500.0));
    assert_eq!(ds(&s2, "dst2").cell(CellCoord::new(3, 1, 0)).and_then(Cell::active_number), Some(500.0));

    // 3. Outbound link shifts on insertRows and rejects mid-range split.
    let mut s3 = session_with(
        "Insert Rows Outbound Link",
        vec![col_sheet("src", "Source", &[("V", &[11.0, 22.0, 33.0])]), col_sheet("dst", "Dest", &[("Out", &[0.0, 0.0])])],
    );
    paste_link_range(&mut s3, "src", "dst", 1, 0, 2, 0, 0, 0, "lnk-out");
    assert_eq!(col_opt_nums(&s3, "dst", 0), vec![Some(22.0), Some(33.0)]);
    ok_cmd(&mut s3, "table.insertRows", json!({ "sheet_id": "src", "at_row": 0, "count": 1 }));
    assert_eq!(col_opt_nums(&s3, "dst", 0), vec![Some(22.0), Some(33.0)]);
    let LinkSource::InternalSheet { range, .. } = &ds(&s3, "dst").linked_regions[0].spec.source else { panic!("expected internal sheet link") };
    assert_eq!(*range, SheetCellRange::new(CellCoord::new(2, 0, 0), CellCoord::new(3, 0, 0)));
    set_cell(&mut s3, "src", 2, 0, json!(220.0));
    assert_eq!(col_opt_nums(&s3, "dst", 0), vec![Some(220.0), Some(33.0)]);
    let err_mid = assert_err_code(&mut s3, "table.insertRows", json!({ "sheet_id": "src", "at_row": 3, "count": 1 }), ErrorCode::BadInput);
    assert!(
        err_mid.message().contains("lnk-out")
            && ds(&s3, "src").archetype.row_count() == 4
            && col_opt_nums(&s3, "dst", 0) == vec![Some(220.0), Some(33.0)]
    );
    let LinkSource::InternalSheet { range, .. } = &ds(&s3, "dst").linked_regions[0].spec.source else { panic!("expected internal sheet link") };
    assert_eq!(*range, SheetCellRange::new(CellCoord::new(2, 0, 0), CellCoord::new(3, 0, 0)));

    // 4. CB-206: outbound live-link shift/split policy shared across paste, pasteLink, and importCsv.
    let mut s4 = session_with(
        "CB-206 Paste InsertRows",
        vec![
            col_sheet("src", "Source", &[("A", &[100.0, 200.0])]),
            col_sheet("dst", "Dest", &[("Linked", &[0.0, 0.0])]),
            col_sheet("feed", "Feed", &[("F", &[55.0])]),
        ],
    );
    paste_link_range(&mut s4, "src", "dst", 0, 0, 1, 0, 0, 0, "lnk-p");
    run_stats(&mut s4, "desc", "dst", "descriptive_stats");
    assert!((tab_metric_ci(&s4, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);
    ok_cmd(&mut s4, "table.paste", json!({ "sheet_id": "src", "rows": [[99.0]], "start_row": 0, "start_col": 0, "mode": "insert_rows" }));
    assert!(rs(&s4, "desc").status == ResultStatus::UpToDate && (tab_metric_ci(&s4, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);
    assert_bad_input(&mut s4, "table.paste", json!({ "sheet_id": "src", "rows": [[77.0]], "start_row": 2, "start_col": 0, "mode": "insert_rows" }));
    assert!(ds(&s4, "src").archetype.row_count() == 3 && (tab_metric_ci(&s4, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);
    ok_cmd(
        &mut s4,
        "table.pasteLink",
        json!({ "target_sheet_id": "src", "source_sheet_id": "feed", "source_range": { "start": { "row": 0, "col": 0, "subcol": 0 }, "end": { "row": 0, "col": 0, "subcol": 0 } }, "start_row": 0, "start_col": 0, "mode": "insert_rows", "link_id": "lnk-feed" }),
    );
    assert!((tab_metric_ci(&s4, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);

    let mut s5 = session_with(
        "CB-206 CSV InsertRows",
        vec![col_sheet("src2", "Source2", &[("A", &[100.0, 200.0])]), col_sheet("dst2", "Dest2", &[("Linked", &[0.0, 0.0])])],
    );
    paste_link_range(&mut s5, "src2", "dst2", 0, 0, 1, 0, 0, 0, "lnk-csv");
    run_stats(&mut s5, "desc2", "dst2", "descriptive_stats");
    ok_cmd(
        &mut s5,
        "table.importCsv",
        json!({ "sheet_id": "src2", "csv": "99\n", "has_header": false, "start_row": 0, "start_col": 0, "mode": "insert_rows" }),
    );
    assert!((tab_metric_ci(&s5, "desc2", "Mean").unwrap() - 150.0).abs() < 1e-9);
    assert_bad_input(
        &mut s5,
        "table.importCsv",
        json!({ "sheet_id": "src2", "csv": "88\n", "has_header": false, "start_row": 2, "start_col": 0, "mode": "insert_rows" }),
    );
    assert_eq!(ds(&s5, "src2").archetype.row_count(), 3);
}

#[test]
fn insert_column_remaps_analyses_links_mv_graphs_and_aliases() {
    // 1. Preserves saved descriptive mean & undo.
    let mut s1 =
        session_with("Insert Column Analysis", vec![col_sheet("c1", "Data", &[("Low", &[1.0, 2.0, 3.0]), ("High", &[100.0, 200.0, 300.0])])]);
    ok_cmd(&mut s1, "stats.run", json!({ "sheet_id": "desc", "source_sheet_id": "c1", "kind": "descriptive_stats", "selected_data_sets": [1] }));
    assert!(rs(&s1, "desc").status == ResultStatus::UpToDate && (scalar(&s1, "desc", "Mean") - 200.0).abs() < 1e-12);
    insert_col(&mut s1, "c1", 0, "Blank");
    assert_eq!((&rs(&s1, "desc").status, rs(&s1, "desc").analysis.selected_data_sets.as_slice()), (&ResultStatus::UpToDate, [2].as_slice()));
    assert!((scalar(&s1, "desc", "Mean") - 200.0).abs() < 1e-12);
    undo(&mut s1);
    assert_eq!((&rs(&s1, "desc").status, rs(&s1, "desc").analysis.selected_data_sets.as_slice()), (&ResultStatus::UpToDate, [1].as_slice()));
    assert!((scalar(&s1, "desc", "Mean") - 200.0).abs() < 1e-12);

    // 2. CB-198: remaps & guards outbound live links (frozen destination + mid-range split).
    let mut s2 = session_with(
        "CB-198",
        vec![
            col_sheet("src", "Source", &[("A", &[10.0, 20.0]), ("B", &[100.0, 200.0])]),
            col_sheet("dst", "Dest", &[("Linked", &[0.0, 0.0])]),
            col_sheet("dst-multi", "DestMulti", &[("C0", &[0.0, 0.0]), ("C1", &[0.0, 0.0])]),
        ],
    );
    paste_link_range(&mut s2, "src", "dst", 0, 1, 1, 1, 0, 0, "lnk-col-b");
    run_stats(&mut s2, "desc", "dst", "descriptive_stats");
    assert!((tab_metric_ci(&s2, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);
    insert_col(&mut s2, "src", 0, "Prepended");
    assert!(rs(&s2, "desc").status == ResultStatus::UpToDate && (tab_metric_ci(&s2, "desc", "Mean").unwrap() - 150.0).abs() < 1e-9);
    let LinkSource::InternalSheet { range, .. } = &ds(&s2, "dst").linked_regions[0].spec.source else { panic!("expected internal sheet link") };
    assert_eq!(*range, SheetCellRange::new(CellCoord::new(0, 2, 0), CellCoord::new(1, 2, 0)));
    ok_cmd(&mut s2, "sheet.freeze", json!({ "sheet_id": "dst" }));
    assert_err_code(&mut s2, "table.insertColumn", json!({ "sheet_id": "src", "at_col": 0, "title": "Blocked" }), ErrorCode::FrozenSheet);
    ok_cmd(&mut s2, "sheet.unfreeze", json!({ "sheet_id": "dst" }));
    paste_link_range(&mut s2, "src", "dst-multi", 0, 1, 1, 2, 0, 0, "lnk-multi");
    let err_split = assert_err_code(&mut s2, "table.insertColumn", json!({ "sheet_id": "src", "at_col": 2, "title": "Split" }), ErrorCode::BadInput);
    assert!(err_split.message().contains("lnk-multi"));

    // 3. CB-203: remaps multivariate graph channels.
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
    let mut doc = ProjectDocument::new("CB-203").unwrap();
    let mut spec = GraphSpec::default_for_data_sheet(&sheet);
    spec.multivariate = Some(mv_bubble_enc(
        1,
        2,
        ColorChannelMapping::Categorical { column: 3, palette: PaletteId::OkabeIto, level_order_override: None },
        SizeChannelMapping::Variable { column: 4, min_radius_pt: 3.0, max_radius_pt: 12.0 },
        Some(5),
        None,
    ));
    doc.add_data_sheet(sheet).unwrap();
    add_graph_with_spec(&mut doc, "g-mv", "MV Scatter", spec);
    let mut s3 = Session::from_document(doc);
    insert_col(&mut s3, "mv-g", 0, "Blank");
    let enc = gs(&s3, "g-mv").spec.multivariate.as_ref().unwrap();
    assert_eq!((enc.x_column, enc.y_column, enc.label_column), (2, 3, Some(6)));
    assert!(
        matches!(enc.color, ColorChannelMapping::Categorical { column: 4, .. }) && matches!(enc.size, SizeChannelMapping::Variable { column: 5, .. })
    );
    let mv = mv_table(&s3, "mv-g");
    assert_eq!(
        (
            mv.variables[enc.x_column].title.as_str(),
            mv.variables[enc.y_column].title.as_str(),
            mv.variables[enc.x_column].cells[0].active_number(),
            mv.variables[enc.y_column].cells[0].active_number()
        ),
        ("V1", "V2", Some(10.0), Some(100.0))
    );

    // 4. CB-215: preserves calculated column positional aliases & guards title collisions.
    let mut s4 = session_with(
        "CB-215",
        vec![mv_sheet(
            "mv-alias",
            "Aliases",
            &[],
            &[("Alpha", None, &num_cells(&[1.0])), ("Beta", None, &num_cells(&[10.0])), ("Gamma", None, &num_cells(&[100.0]))],
        )],
    );
    run_wire_as_typed(
        &mut s4,
        &[
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-alias", "title": "DerivedAlias", "formula": "C*10" })),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-alias", "title": "DerivedIdx", "formula": "col(2)*10" })),
        ],
    );
    assert_eq!(
        (mv_table(&s4, "mv-alias").variables[3].cells[0].active_number(), mv_table(&s4, "mv-alias").variables[4].cells[0].active_number()),
        (Some(1000.0), Some(1000.0))
    );
    insert_col(&mut s4, "mv-alias", 1, "Inserted");
    assert_eq!(
        (mv_table(&s4, "mv-alias").variables[4].cells[0].active_number(), mv_table(&s4, "mv-alias").variables[5].cells[0].active_number()),
        (Some(1000.0), Some(1000.0))
    );
    set_calc(&mut s4, "mv-alias", "ByTitle", "Gamma*2");
    assert_err_code(&mut s4, "table.insertColumn", json!({ "sheet_id": "mv-alias", "at_col": 0, "title": "Gamma" }), ErrorCode::Conflict);
}

#[test]
fn structural_mutation_matrix_preserves_links_graphs_formulas_roles_and_legacy_markers() {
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
    let mut dst_t = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    dst_t.data_sets[0].title = "LinkedResp".into();
    dst_t.data_sets[0].cells = vec![vec![Cell::number(100.0)], vec![Cell::number(200.0)], vec![Cell::number(999.0)]].into();
    dst_t.data_sets[1].title = "LinkedCol".into();
    dst_t.data_sets[1].cells = vec![vec![Cell::number(50.0)], vec![Cell::number(150.0)], vec![Cell::empty()]].into();
    let mut dst_out = DataSheet::new("dst-out", "DestOut", TableArchetype::Column(dst_t)).unwrap();
    let mk_region = |id: &str, src: &str, sc: usize, tr_r: usize, dc: usize, owned: Option<Vec<CellCoord>>| {
        let range = SheetCellRange::new(CellCoord::new(0, sc, 0), CellCoord::new(1, sc, 0));
        let source = LinkSource::InternalSheet { sheet_id: SheetId::new(src), kind: InternalLinkKind::DataSheet, range, tab_id: None };
        let placement = ImportPlacementSpec { anchor: CellCoord::new(0, dc, 0), mode: PlacementMode::Overwrite, ..Default::default() };
        let spec = ImportLinkSpec { source, filter: Default::default(), placement };
        LinkedDataRegion::new(id, spec, SheetCellRange::new(CellCoord::new(0, dc, 0), CellCoord::new(tr_r, dc, 0)), src, owned)
    };
    dst_out.linked_regions.push(mk_region("lnk-matrix", "mv-main", 2, 2, 0, None));
    dst_out.linked_regions.push(mk_region("lnk-col-src", "col-src", 0, 1, 1, Some(vec![CellCoord::new(0, 1, 0), CellCoord::new(1, 1, 0)])));

    let mut g_spec = GraphSpec::default_for_data_sheet(&mv_main);
    g_spec.multivariate = Some(mv_bubble_enc(
        1,
        2,
        ColorChannelMapping::Categorical { column: 0, palette: PaletteId::OkabeIto, level_order_override: None },
        SizeChannelMapping::Variable { column: 2, min_radius_pt: 3.0, max_radius_pt: 10.0 },
        Some(0),
        None,
    ));

    let mut doc = ProjectDocument::new("Structural Mutation Matrix").unwrap();
    doc.add_data_sheet(mv_main).unwrap();
    doc.add_data_sheet(col_sheet("col-src", "MatrixColSrc", &[("A", &[50.0, 150.0])])).unwrap();
    doc.add_data_sheet(dst_out).unwrap();
    doc.legacy_unverified_links.push(LegacyLinkRef { sheet_id: SheetId::new("dst-out"), region_id: "lnk-matrix".into() });
    add_graph_with_spec(&mut doc, "g-mv", "Matrix Scatter", g_spec);
    let pre_merge_bytes = curvebook_format::save_project_bytes(&doc).unwrap();

    let mut session = Session::from_document(doc);
    run_wire_as_typed(
        &mut session,
        &[
            (
                "table.setCalculatedVariable",
                json!({ "sheet_id": "mv-main", "title": "ByTitle", "formula": "IF([Arm] = \"Placebo\", [Response] * 2, [Response])" }),
            ),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-main", "title": "ByAlias", "formula": "C * 10" })),
            (
                "transform.run",
                json!({ "sheet_id": "ext-xy", "source_sheet_id": "mv-main", "kind": "select_and_transform", "target_archetype": "Xy", "roles": { "x": "time", "response": "Response" } }),
            ),
            ("stats.run", json!({ "source_sheet_id": "dst-out", "sheet_id": "desc-out", "kind": "descriptive_stats" })),
        ],
    );
    assert_eq!(
        (
            mv_table(&session, "mv-main").variables[3].cells[0].active_number(),
            mv_table(&session, "mv-main").variables[3].cells[1].active_number(),
            mv_table(&session, "mv-main").variables[4].cells[0].active_number(),
            ds(&session, "dst-out").cell(CellCoord::new(2, 0, 0)).unwrap().active_number()
        ),
        (Some(200.0), Some(400.0), Some(1000.0), Some(999.0))
    );

    // 1. insertColumn at col 0.
    insert_col(&mut session, "mv-main", 0, "Lead");
    assert_eq!(col_opt_nums(&session, "dst-out", 0), vec![Some(100.0), Some(200.0), Some(999.0)]);
    let mv_enc = gs(&session, "g-mv").spec.multivariate.as_ref().unwrap();
    assert_eq!((mv_enc.x_column, mv_enc.y_column, mv_enc.label_column), (2, 3, Some(1)));
    assert!(
        matches!(mv_enc.color, ColorChannelMapping::Categorical { column: 1, .. })
            && matches!(mv_enc.size, SizeChannelMapping::Variable { column: 3, .. })
    );
    assert_eq!(
        (
            mv_table(&session, "mv-main").variables[4].cells[0].active_number(),
            mv_table(&session, "mv-main").variables[5].cells[0].active_number(),
            bound_role_x(&session, "ext-xy")
        ),
        (Some(200.0), Some(1000.0), Some(ExtractColumnRef::Name("Time".into())))
    );

    // 2. insertRows at row 0 & 3. paste insert_rows on col-src.
    ok_cmd(&mut session, "table.insertRows", json!({ "sheet_id": "mv-main", "at_row": 0, "count": 1 }));
    assert_eq!(col_opt_nums(&session, "dst-out", 0), vec![Some(100.0), Some(200.0), Some(999.0)]);
    ok_cmd(&mut session, "table.paste", json!({ "sheet_id": "col-src", "rows": [[42.0]], "start_row": 0, "start_col": 0, "mode": "insert_rows" }));
    assert_eq!(
        (
            ds(&session, "dst-out").cell(CellCoord::new(0, 1, 0)).unwrap().active_number(),
            ds(&session, "dst-out").cell(CellCoord::new(1, 1, 0)).unwrap().active_number(),
            ds(&session, "dst-out").cell(CellCoord::new(2, 0, 0)).unwrap().active_number()
        ),
        (Some(50.0), Some(150.0), Some(999.0))
    );

    // 4. recodeLevels partial case variant.
    recode(&mut session, "mv-main", 1, json!({ "Placebo": "PBO" }));
    assert_eq!(&mv_col_nums(&session, "mv-main", 4)[1..4], &[Some(200.0), Some(400.0), Some(300.0)]);

    // 5. project.merge colliding dst-out -> dst-out-2 preserves legacy marker & manual 999.
    let mut host_sess = session_with("Matrix Host", vec![col_sheet("dst-out", "Host Collision", &[("H", &[1.0])])]);
    ok_cmd(&mut host_sess, "project.merge", json!({ "bytes_base64": encode_base64(&pre_merge_bytes) }));
    assert!(host_sess.document().legacy_unverified_links.iter().any(|l| l.sheet_id.as_str() == "dst-out-2" && l.region_id == "lnk-matrix"));
    let mut reopened_sess =
        Session::from_document(curvebook_format::open_project_bytes(&curvebook_format::save_project_bytes(host_sess.document()).unwrap()).unwrap());
    ok_cmd(&mut reopened_sess, "project.recalculate", json!({}));
    assert_eq!(ds(&reopened_sess, "dst-out-2").cell(CellCoord::new(2, 0, 0)).unwrap().active_number(), Some(999.0));

    // 6. convertArchetype Column -> MultipleVariables preserves manual 999.
    convert_arch(&mut session, "dst-out", "MultipleVariables", true);
    assert_eq!(mv_table(&session, "dst-out").variables[0].cells[2].active_number(), Some(999.0));
}

#[test]
fn insert_column_remaps_glm_cox_km_and_factorial_formulas_and_expansion_clears_subcol() {
    // 1. CB-529: GLM, Cox, KM, FactorialAnova column remapping.
    let mut doc = ProjectDocument::new("RemapP1").unwrap();
    doc.add_data_sheet(DataSheet::new("mv1", "MV", TableArchetype::MultipleVariables(MultipleVariablesTable::new(5, 6).unwrap())).unwrap()).unwrap();
    add_result(
        &mut doc,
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
    );
    add_result(
        &mut doc,
        "res-cox",
        "mv1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2, 3],
            reference_levels: vec![(3, "A".into())],
            tie_method: Default::default(),
            formula: Some(ModelFormulaSpec {
                include_intercept: false,
                terms: vec![FormulaTerm::Main(2), FormulaTerm::Power { column: 3, degree: 2 }],
            }),
            covariate_profiles: vec![CovariateProfile {
                label: "P1".into(),
                numeric_values: vec![(2, 1.5)],
                categorical_values: vec![(3, "B".into())],
            }],
            nested_comparison: Some(ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(2)] }),
            emit_cox_snell_residuals: false,
            ci_method: Default::default(),
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
        }),
    );
    add_result(
        &mut doc,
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
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: vec![1, 2],
            mv_group_columns: vec![3, 4],
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    );
    add_result(
        &mut doc,
        "res-fac",
        "mv1",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multifactor_columns: vec![1, 2],
            response_column: Some(0),
            formula: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(1), FormulaTerm::Interaction2(1, 2)] }),
            ..FactorialAnovaSpec::default()
        }),
    );

    let mut session = Session::from_document(doc);
    insert_col(&mut session, "mv1", 0, "Inserted");
    let AnalysisKind::GeneralizedLinearModel(g) = &rs(&session, "res-glm").analysis.kind else { panic!("expected GLM") };
    assert_eq!((g.response_column, &g.predictor_columns, &g.weights), (1, &vec![2, 3], &GlmWeightSpec::Column(4)));
    assert_eq!(
        (&g.formula.as_ref().unwrap().terms, &g.nested_comparison.as_ref().unwrap().terms),
        (&vec![FormulaTerm::Main(2), FormulaTerm::Interaction2(2, 3)], &vec![FormulaTerm::Main(2)])
    );

    let AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
        time_column,
        status_column,
        formula,
        covariate_profiles,
        nested_comparison,
        ..
    }) = &rs(&session, "res-cox").analysis.kind
    else {
        panic!("expected Cox")
    };
    assert_eq!((*time_column, *status_column), (1, 2));
    assert_eq!(
        (&formula.as_ref().unwrap().terms, &nested_comparison.as_ref().unwrap().terms),
        (&vec![FormulaTerm::Main(3), FormulaTerm::Power { column: 4, degree: 2 }], &vec![FormulaTerm::Main(3)])
    );
    assert_eq!((&covariate_profiles[0].numeric_values, &covariate_profiles[0].categorical_values), (&vec![(3, 1.5)], &vec![(4, "B".into())]));

    let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, mv_time_column, mv_status_columns, mv_group_columns, .. }) =
        &rs(&session, "res-km").analysis.kind
    else {
        panic!("expected KM")
    };
    assert_eq!(
        (*mv_time_column, mv_status_columns, mv_group_columns, multiplicity.control_column, &multiplicity.selected_pairs),
        (Some(1), &vec![2, 3], &vec![4, 5], Some(0), &Some(vec![(0, 1)]))
    );

    let AnalysisKind::FactorialAnova(f) = &rs(&session, "res-fac").analysis.kind else { panic!("expected FactorialAnova") };
    assert_eq!(
        (f.response_column, &f.multifactor_columns, &f.formula.as_ref().unwrap().terms),
        (Some(1), &vec![2, 3], &vec![FormulaTerm::Main(2), FormulaTerm::Interaction2(2, 3)])
    );

    // 2. CB-530: XY(RawReplicates(3)) -> Column clears subcol to 0 on expanded ranges.
    let mut s2 = Session::new();
    run_wire_as_typed(
        &mut s2,
        &[
            ("sheet.createData", json!({ "sheet_id": "src-rep", "title": "Rep", "kind": "xy", "cols": 2, "rows": 3, "replicates": 3 })),
            ("table.setXCells", json!({ "sheet_id": "src-rep", "values": [1.0, 2.0, 3.0] })),
            ("sheet.createData", json!({ "sheet_id": "dst-lnk", "title": "Dst", "kind": "column", "cols": 4, "rows": 3 })),
        ],
    );
    paste_link_subcol(&mut s2, "src-rep", "dst-lnk", 0, 0, 1, 2, 0, 2, "lnk-sub");
    convert_arch(&mut s2, "src-rep", "Column", true);
    let LinkSource::InternalSheet { range, .. } = &ds(&s2, "dst-lnk").linked_regions[0].spec.source else { panic!("expected InternalSheet link") };
    assert_eq!((range.start.col, range.start.subcol, range.end.col, range.end.subcol), (2, 0, 3, 0));
}

#[test]
fn engine_audit_regressions_remapping_clone_mv_and_checkpoints() {
    // 1. CB-700 + CB-813: NonlinearRegression VsControl & Contingency nnt_outcome_column remap on column insert.
    let mut doc = ProjectDocument::new("CB-700/813").unwrap();
    doc.add_data_sheet(seed_xy_grid("xy-1", "XY", 2, SubcolumnMode::Single, 3)).unwrap();
    let mut nl_fit = NonlinearFitSpec::new("line");
    nl_fit.parameter_contrasts = Some(CurveParameterContrastSpec {
        family: CurveContrastFamily::VsControl { control_dataset_index: 0 },
        adjustment: CurveContrastAdjustment::Holm,
        prefer_profile_ci: true,
        ..CurveParameterContrastSpec::default()
    });
    let mut nl_spec = AnalysisSpec::new("res-nl", "xy-1", AnalysisKind::NonlinearRegression(Box::new(nl_fit))).unwrap();
    nl_spec.custom_title = Some("NL Contrasts".into());
    doc.add_result_sheet(ResultSheet::new(nl_spec).unwrap()).unwrap();
    let mut s = Session::from_document(doc);
    insert_col(&mut s, "xy-1", 0, "NewFirst");
    let AnalysisKind::NonlinearRegression(nl) = &rs(&s, "res-nl").analysis.kind else { panic!("expected NonlinearRegression") };
    assert_eq!(nl.parameter_contrasts.as_ref().map(|c| c.family), Some(CurveContrastFamily::VsControl { control_dataset_index: 1 }), "CB-700");
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ct-1", "title": "CT", "kind": "contingency", "cols": 2, "rows": 2 }));
    let mut doc = s.document().clone();
    add_result(&mut doc, "res-ct", "ct-1", AnalysisKind::Contingency(ContingencySpec { nnt_outcome_column: Some(0), ..Default::default() }));
    let mut s = Session::from_document(doc);
    insert_col(&mut s, "ct-1", 0, "Prepended");
    let AnalysisKind::Contingency(ct) = &rs(&s, "res-ct").analysis.kind else { panic!("expected Contingency") };
    assert_eq!(ct.nnt_outcome_column, Some(1), "CB-813");

    // 2. CB-725 + CB-732: duplicateFamily clears bootstrap_distributions when clear_data=true and remaps floating_notes + info hooks.
    let mut fam = session_with("FamClone", vec![seed_two_group_col("fam-d")]);
    run_stats(&mut fam, "fam-res", "fam-d", "welch_t");
    let mut fam_doc = fam.document().clone();
    fam_doc.add_info_sheet(InfoSheet::new_preseeded("fam-info", "Fam Info").unwrap()).unwrap();
    fam_doc.data_sheet_mut(&SheetId::new("fam-d")).unwrap().info_sheet_id = Some(SheetId::new("fam-info"));
    let res = fam_doc.result_sheet_mut(&SheetId::new("fam-res")).unwrap();
    res.bootstrap_distributions.push(ResultBootstrapDistribution {
        metric: "Diff".into(),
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
    fam_doc.info_sheet_mut(&SheetId::new("fam-info")).unwrap().notes_markdown = "p={{result:fam-res:PValue}}".into();
    let mut fam = Session::from_document(fam_doc);
    let dup_out = ok_cmd(&mut fam, "sheet.duplicateFamily", json!({ "sheet_id": "fam-d", "prefix": "dup", "clear_data": true }));
    let (new_res_id, new_info_id) = (dup_out.payload["result_sheet_ids"][0].as_str().unwrap(), dup_out.payload["info_sheet_id"].as_str().unwrap());
    assert!(rs(&fam, new_res_id).bootstrap_distributions.is_empty(), "CB-725");
    assert_eq!(rs(&fam, new_res_id).floating_notes[0].body_markdown, format!("ref={{{{info:{new_info_id}:Dose}}}}"), "CB-732");
    assert_eq!(info(&fam, new_info_id).notes_markdown, format!("p={{{{result:{new_res_id}:PValue}}}}"), "CB-732");

    // 3. CB-726 + CB-727 + CB-728 + CB-731 + CB-777.
    let mut mv_s = Session::new();
    ok_cmd(&mut mv_s, "sheet.createData", json!({ "sheet_id": "mv-1", "title": "MV", "kind": "multiple_variables", "cols": 2, "rows": 2 }));
    let mut mv_doc = mv_s.document().clone();
    mv_doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Info 1").unwrap()).unwrap();
    mv_doc.add_info_sheet(InfoSheet::new_preseeded("info-2", "Info 2").unwrap()).unwrap();
    mv_doc.data_sheet_mut(&SheetId::new("mv-1")).unwrap().info_sheet_id = Some(SheetId::new("info-2"));
    let mut mv_s = Session::from_document(mv_doc);
    run_wire_as_typed(
        &mut mv_s,
        &[
            ("info.setConstant", json!({ "sheet_id": "info-1", "name": "K", "value": "10" })),
            ("info.setConstant", json!({ "sheet_id": "info-2", "name": "K2", "value": "5" })),
            ("table.setTitles", json!({ "sheet_id": "mv-1", "col": 0, "title": "X" })),
            ("table.setTitles", json!({ "sheet_id": "mv-1", "col": 1, "title": "Grp" })),
            (
                "table.setCells",
                json!({ "sheet_id": "mv-1", "edits": [{ "row": 0, "col": 0, "value": 2.0 }, { "row": 1, "col": 0, "value": 4.0 }, { "row": 0, "col": 1, "value": "OldA" }, { "row": 1, "col": 1, "value": "OldB" }] }),
            ),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "title": "Scaled", "formula": "=[X] * INFO(\"K2\")" })),
            ("table.insertRows", json!({ "sheet_id": "mv-1", "count": 1 })),
            ("table.duplicateColumn", json!({ "sheet_id": "mv-1", "col": 2, "title": "ScaledCopy" })),
            ("table.insertColumn", json!({ "sheet_id": "mv-1", "title": "CatNum", "role": "categorical" })),
        ],
    );
    let cat_col_idx = mv_table(&mv_s, "mv-1").variables.len() - 1;
    assert_eq!(
        (mv_table(&mv_s, "mv-1").variables[cat_col_idx].role, mv_table(&mv_s, "mv-1").variables[cat_col_idx].role_inferred),
        (VariableRole::Categorical, false)
    );
    ok_cmd(
        &mut mv_s,
        "table.setCells",
        json!({ "sheet_id": "mv-1", "edits": [{ "row": 0, "col": cat_col_idx, "value": 1.0 }, { "row": 1, "col": cat_col_idx, "value": 2.0 }] }),
    );
    assert_eq!(mv_table(&mv_s, "mv-1").variables[cat_col_idx].role, VariableRole::Categorical, "CB-727");

    let mut mv_doc = mv_s.document().clone();
    add_result(
        &mut mv_doc,
        "res-cox",
        "mv-1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 0,
            predictor_columns: vec![1],
            reference_levels: vec![(1, "OldA".into())],
            tie_method: curvebook_doc::CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: vec![CovariateProfile {
                label: "P1".into(),
                numeric_values: Vec::new(),
                categorical_values: vec![(1, "OldA".into())],
            }],
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: RegressionCiMethod::Wald,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
        }),
    );
    let mut mv_s = Session::from_document(mv_doc);
    recode(&mut mv_s, "mv-1", 1, json!({ "OldA": "NewA" }));
    let AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { covariate_profiles, reference_levels, .. }) =
        &rs(&mv_s, "res-cox").analysis.kind
    else {
        panic!("expected Cox")
    };
    assert_eq!((reference_levels, &covariate_profiles[0].categorical_values), (&vec![(1, "NewA".into())], &vec![(1, "NewA".into())]), "CB-728");

    let mut mv_doc = mv_s.document().clone();
    mv_doc.data_sheet_mut(&SheetId::new("mv-1")).unwrap().exclusion_notes.push(CellExclusionNote {
        coord: CellCoord::new(0, 0, 0),
        reason_tag: "outlier".into(),
        note: "stale".into(),
        timestamp_utc: "2026-01-01T00:00:00Z".into(),
    });
    let mut mv_s = Session::from_document(mv_doc);
    assert_eq!(ds(&mv_s, "mv-1").exclusion_notes.len(), 1);
    let cb731_out =
        ok_cmd(&mut mv_s, "table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "col": 0, "formula": "=1 + 1", "overwrite_entered": true }));
    assert_eq!(cb731_out.payload["cleared_exclusions"], json!(0));
    assert!(ds(&mv_s, "mv-1").exclusion_notes.is_empty(), "CB-731");
    assert_eq!(ok_cmd(&mut mv_s, "project.createCheckpoint", json!({ "name": "CP1" })).payload["checkpoint_count"], json!(1));
}

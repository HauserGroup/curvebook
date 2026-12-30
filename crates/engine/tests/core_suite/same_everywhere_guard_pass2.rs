#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Pass 2 `same-everywhere` parity guard covering nested unknown keys, systemic analysis
//! parity, per-variant mode/method/table-kind gates, `column_roles` siblings, mode-toggle-off
//! `analysis.updateParams` transitions, and non-analysis table/graph/layout/sheet/project/edit/export
//! invariants.
//!
//! Every refusal check asserts BOTH `ErrorCode::BadInput`, zero `Session` mutation, AND an exact
//! gate-specific message/pointer substring (preventing tautological passes on unrelated schema or
//! missing-field errors). Kept in a cohesive sibling submodule alongside `same_everywhere_guard.rs`
//! so both files stay well below the 1,500 LOC test file ceiling.

use crate::prelude::*;
use curvebook_engine::services::{ExportArtifactFormat, ExportArtifactRequest, ExportTarget, export_document_artifact};
use curvebook_format::CsvOptions;

const BOGUS_KEY: &str = "__same_everywhere_pass2_bogus__";

fn seed_pass2_session() -> Session {
    let mut s = Session::new();
    for (cmd_id, params) in [
        (
            "table.importCsv",
            json!({
                "sheet_id": "col4",
                "title": "Column 4",
                "archetype": "column",
                "csv": "A,B,C,D\n10,12,20,30\n11,13,21,31\n12,14,22,32\n13,15,23,33\n14,16,24,34\n"
            }),
        ),
        (
            "table.importCsv",
            json!({
                "sheet_id": "xy2",
                "title": "XY 2",
                "archetype": "xy",
                "csv": "X,Y1,Y2\n1,2.1,10.0\n2,3.8,14.5\n3,6.3,20.2\n4,7.9,24.8\n5,10.4,30.1\n"
            }),
        ),
        (
            "table.importCsv",
            json!({
                "sheet_id": "xy_log",
                "title": "XY Powers",
                "archetype": "xy",
                "csv": "X,Y1\n1,20\n10,35\n100,50\n1000,65\n10000,80\n"
            }),
        ),
        (
            "table.importCsv",
            json!({
                "sheet_id": "surv1",
                "title": "Survival 1",
                "archetype": "survival",
                "csv": "Time,A,B\n1,1,0\n2,0,1\n4,1,1\n6,1,0\n8,1,1\n"
            }),
        ),
        (
            "table.importCsv",
            json!({
                "sheet_id": "cont1",
                "title": "Contingency 1",
                "archetype": "contingency",
                "csv": "Out1,Out2\n12,8\n5,15\n"
            }),
        ),
        (
            "table.importCsv",
            json!({
                "sheet_id": "mv6",
                "title": "Multivariate 6",
                "archetype": "multiple_variables",
                "csv": "T,S,Y1,Y2,G1,G2\n1,1,10,20,A,X\n2,0,12,24,A,X\n3,1,15,28,A,Y\n4,1,18,32,B,X\n5,0,21,36,B,Y\n6,1,24,40,B,Y\n"
            }),
        ),
        (
            "table.importCsv",
            json!({
                "sheet_id": "mv_dose",
                "title": "MV Dose",
                "archetype": "multiple_variables",
                "csv": "Dose,Resp,Grp\n0.001,10,A\n0.01,25,A\n0.1,55,B\n1.0,85,B\n10.0,98,B\n"
            }),
        ),
        ("sheet.createData", json!({ "sheet_id": "grp1", "title": "Grouped 1", "kind": "grouped", "cols": 2, "rows": 2, "replicates": 2 })),
        ("sheet.createData", json!({ "sheet_id": "nest1", "title": "Nested 1", "kind": "nested", "cols": 2, "rows": 3, "replicates": 2 })),
        ("sheet.createData", json!({ "sheet_id": "pow1", "title": "Parts of Whole", "kind": "parts_of_whole", "cols": 1, "rows": 3 })),
        (
            "table.setCells",
            json!({
                "sheet_id": "pow1",
                "edits": [
                    { "row": 0, "col": 0, "value": 30.0 },
                    { "row": 1, "col": 0, "value": 45.0 },
                    { "row": 2, "col": 0, "value": 25.0 }
                ]
            }),
        ),
        ("info.create", json!({ "sheet_id": "info1", "title": "Info 1" })),
        ("graph.create", json!({ "sheet_id": "g_col", "data_sheet_id": "col4", "initialized": true })),
        ("graph.create", json!({ "sheet_id": "g_xy", "data_sheet_id": "xy2", "initialized": true })),
        ("graph.create", json!({ "sheet_id": "g_xy_link", "data_sheet_id": "xy2", "initialized": true })),
        ("graph.create", json!({ "sheet_id": "g_surv", "data_sheet_id": "surv1", "initialized": true })),
        ("graph.create", json!({ "sheet_id": "g_pow", "data_sheet_id": "pow1", "initialized": true })),
        ("graph.create", json!({ "sheet_id": "g_mv", "data_sheet_id": "mv6", "initialized": true })),
        ("layout.create", json!({ "sheet_id": "lay1", "title": "Layout 1" })),
        ("stats.run", json!({ "sheet_id": "res_aov", "source_sheet_id": "col4", "kind": "one_way_anova" })),
        ("fit.run", json!({ "sheet_id": "res_fit", "source_sheet_id": "xy2", "kind": "linear_regression" })),
    ] {
        ok_cmd(&mut s, cmd_id, params);
    }
    s
}

/// Assert every `(label, cmd_id, params, expected_reason)` fails with `ErrorCode::BadInput`,
/// leaves `Session` completely unmutated, and mentions `expected_reason` in its message or details.
fn assert_all_refused_bad_input(s: &mut Session, cases: &[(&str, &str, Value, &str)]) {
    let mut failures = Vec::new();
    for (label, cmd_id, params, expected_reason) in cases {
        assert!(!expected_reason.is_empty(), "{label}: expected_reason must be non-empty");
        let before = s.clone();
        match s.execute(cmd_id, params.clone()) {
            Ok(outcome) => {
                failures.push(format!("{label} (`{cmd_id}`): unexpectedly succeeded (payload: {})", outcome.payload));
                *s = before;
            }
            Err(err) => {
                if s != &before {
                    failures.push(format!("{label} (`{cmd_id}`): mutated session on error"));
                    *s = before;
                }
                if err.code != ErrorCode::BadInput {
                    failures.push(format!("{label} (`{cmd_id}`): expected BadInput, got {:?}: {}", err.code, err.message()));
                    continue;
                }
                let haystack = format!("{} {}", err.message(), err.details.as_ref().map_or_else(String::new, Value::to_string)).to_ascii_lowercase();
                if !haystack.contains(&expected_reason.to_ascii_lowercase()) {
                    failures.push(format!(
                        "{label} (`{cmd_id}`): BadInput did not match expected reason `{expected_reason}`; got message=`{}`, details={:?}",
                        err.message(),
                        err.details
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "expected all cases to be refused with matching BadInput reason without mutation:\n  - {}", failures.join("\n  - "));
}

// ---------------------------------------------------------------------------
// 1. Nested unknown-key sweep (A-SYS-1, U1-U8, T1-T3)
// ---------------------------------------------------------------------------

#[test]
fn pass2_nested_unknown_keys_refused_across_engine_commands() {
    let mut s = seed_pass2_session();

    // Positive controls proving the exact valid nested payloads succeed before injecting BOGUS_KEY.
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "pos_boot",
            "source_sheet_id": "col4",
            "selected_data_sets": [0, 1],
            "kind": "unpaired_t",
            "bootstrap_ci": { "method": "Bca", "resamples": 200, "seed": 42 }
        }),
    );
    ok_cmd(
        &mut s,
        "sheet.addFloatingNote",
        json!({ "sheet_id": "col4", "body_markdown": "Valid", "bounds_pt": { "x": 10.0, "y": 10.0, "width": 80.0, "height": 40.0 } }),
    );
    ok_cmd(
        &mut s,
        "table.simulateDistributions",
        json!({
            "sheet_id": "pos_sim_dist",
            "n_rows": 5,
            "columns": [{ "name": "C1", "distribution": "normal", "params": { "mean": 0.0, "sd": 1.0 } }]
        }),
    );
    ok_cmd(
        &mut s,
        "table.setCategoricalOrder",
        json!({ "sheet_id": "mv6", "col": 4, "order_spec": { "order": { "Explicit": ["A", "B"] }, "reversed": false } }),
    );

    let mut plate_roles_bad = vec![json!("Excluded"); 96];
    plate_roles_bad[0] = json!({ "role": "treatment", "group_name": "G", "dilution_x": 1.0, "replicate": 1, BOGUS_KEY: true });
    let mut plate_roles_inapp = vec![json!("Excluded"); 96];
    plate_roles_inapp[0] = json!({ "role": "blank", "dilution_x": 5.0 });

    let cases: &[(&str, &str, Value, &str)] = &[
        // A-SYS-1: nested unknown keys on flat analysis/transform/fit commands
        (
            "A-SYS-1 visible_metrics",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "descriptive", "visible_metrics": { "sum": true, BOGUS_KEY: 1 } }),
            BOGUS_KEY,
        ),
        (
            "A-SYS-1 bootstrap_ci",
            "stats.run",
            json!({
                "source_sheet_id": "col4",
                "selected_data_sets": [0, 1],
                "kind": "unpaired_t",
                "bootstrap_ci": { "method": "Bca", "resamples": 200, "seed": 42, BOGUS_KEY: true }
            }),
            BOGUS_KEY,
        ),
        (
            "A-SYS-1 deming_error",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "linear", "deming_model_ii": true, "deming_error": { "VarianceRatio": { "lambda": 2.0, BOGUS_KEY: 1 } } }),
            BOGUS_KEY,
        ),
        (
            "A-SYS-1 simulate noise",
            "transform.run",
            json!({ "source_sheet_id": "xy2", "kind": "simulate", "noise": { "Gaussian": { "sd": 1.0, BOGUS_KEY: 1 } } }),
            BOGUS_KEY,
        ),
        (
            "A-SYS-1 derived_columns[*]",
            "transform.run",
            json!({ "source_sheet_id": "mv_dose", "kind": "select_and_transform", "derived_columns": [{ "title": "Z", "formula": "Dose * 2", BOGUS_KEY: 1 }] }),
            BOGUS_KEY,
        ),
        // U1-U8: graph & sheet nested patch/helper unknown keys
        ("U1 graph.applyStyle", "graph.applyStyle", json!({ "sheet_id": "g_col", "style": { BOGUS_KEY: true } }), BOGUS_KEY),
        (
            "U2 bounds_pt on sheet.addFloatingNote",
            "sheet.addFloatingNote",
            json!({ "sheet_id": "col4", "body_markdown": "Note", "bounds_pt": { "x": 10.0, "y": 10.0, "width": 80.0, "height": 40.0, BOGUS_KEY: 1 } }),
            BOGUS_KEY,
        ),
        (
            "U3 Rgba8 on sheet.setColorTag",
            "sheet.setColorTag",
            json!({ "sheet_id": "col4", "color": { "r": 255, "g": 0, "b": 0, "a": 255, BOGUS_KEY: 1 } }),
            BOGUS_KEY,
        ),
        (
            "U4 start_pt on graph.addAnnotation",
            "graph.addAnnotation",
            json!({ "sheet_id": "g_col", "kind": "line", "start_pt": { "x": 0.0, "y": 0.0, BOGUS_KEY: 1 }, "end_pt": [10.0, 10.0] }),
            BOGUS_KEY,
        ),
        (
            "U5 AxisScale::Symlog10 on graph.setAxes",
            "graph.setAxes",
            json!({ "sheet_id": "g_xy", "axis": "x", "scale": { "Symlog10": { "linthresh": 1.0, BOGUS_KEY: 1 } } }),
            BOGUS_KEY,
        ),
        (
            "U6 multivariate.x_level_order_override",
            "graph.setSpec",
            json!({ "sheet_id": "g_mv", "multivariate": { "x_level_order_override": { "order": { "Explicit": ["A", "B"] }, "reversed": false, BOGUS_KEY: 1 } } }),
            BOGUS_KEY,
        ),
        (
            "U7 sheet.createData x_mode",
            "sheet.createData",
            json!({ "sheet_id": "xy_u7", "kind": "xy", "x_mode": { "DateOrElapsedTime": { "unit_label": "s", BOGUS_KEY: 1 } } }),
            BOGUS_KEY,
        ),
        (
            "U8 graph.setSpec compact_letter_display disable + extra",
            "graph.setSpec",
            json!({ "sheet_id": "g_col", "compact_letter_display": { "enabled": false, "font_size_pt": 11.0 } }),
            "compact_letter_display",
        ),
        // T1-T3: table nested unknown keys & inapplicable distribution/plate params
        (
            "T1 simulateDistributions unknown param key",
            "table.simulateDistributions",
            json!({
                "sheet_id": "sim_t1a",
                "n_rows": 5,
                "columns": [{ "name": "C1", "distribution": "normal", "params": { "mean": 0.0, "sd": 1.0, BOGUS_KEY: 1 } }]
            }),
            BOGUS_KEY,
        ),
        (
            "T1 simulateDistributions inapplicable param for normal",
            "table.simulateDistributions",
            json!({
                "sheet_id": "sim_t1b",
                "n_rows": 5,
                "columns": [{ "name": "C1", "distribution": "normal", "params": { "mean": 0.0, "sd": 1.0, "lambda": 3.0 } }]
            }),
            "lambda",
        ),
        (
            "T2 setCategoricalOrder order_spec unknown key",
            "table.setCategoricalOrder",
            json!({ "sheet_id": "mv6", "col": 4, "order_spec": { "order": { "Explicit": ["A", "B"] }, "reversed": false, BOGUS_KEY: 1 } }),
            BOGUS_KEY,
        ),
        (
            "T2 setCategoricalOrder order + order_spec conflict",
            "table.setCategoricalOrder",
            json!({ "sheet_id": "mv6", "col": 4, "order": ["A", "B"], "order_spec": { "order": "Alphabetical", "reversed": false } }),
            "order_spec",
        ),
        (
            "T3 importPlateMap roles[*] unknown key",
            "table.importPlateMap",
            json!({ "sheet_id": "plate_t3a", "geometry": "Wells96", "values": vec![1.0_f64; 96], "roles": plate_roles_bad }),
            BOGUS_KEY,
        ),
        (
            "T3 importPlateMap treatment field on blank well",
            "table.importPlateMap",
            json!({ "sheet_id": "plate_t3b", "geometry": "Wells96", "values": vec![1.0_f64; 96], "roles": plate_roles_inapp }),
            "dilution_x",
        ),
    ];

    assert_all_refused_bad_input(&mut s, cases);
}

// ---------------------------------------------------------------------------
// 2. Analysis systemic, P1 Deming numerical parity, and contradictory aliases
// ---------------------------------------------------------------------------

#[test]
fn pass2_analysis_systemic_deming_aliases_and_parity() {
    let mut s = seed_pass2_session();

    // P1 (#71): `deming_model_ii: true` + `deming_error: VarianceRatio(2.0)` must match
    // `deming: true` + same `deming_error` bit-for-bit AND differ from EqualError (`lambda = 1.0`).
    ok_cmd(
        &mut s,
        "fit.run",
        json!({
            "sheet_id": "dem_canonical",
            "source_sheet_id": "xy2",
            "kind": "linear",
            "deming_model_ii": true,
            "deming_error": { "VarianceRatio": { "lambda": 2.0 } }
        }),
    );
    ok_cmd(
        &mut s,
        "fit.run",
        json!({
            "sheet_id": "dem_alias",
            "source_sheet_id": "xy2",
            "kind": "linear",
            "deming": true,
            "deming_error": { "VarianceRatio": { "lambda": 2.0 } }
        }),
    );
    ok_cmd(
        &mut s,
        "fit.run",
        json!({
            "sheet_id": "dem_equal",
            "source_sheet_id": "xy2",
            "kind": "linear",
            "deming_model_ii": true
        }),
    );
    assert_eq!(
        serde_json::to_value(&rs(&s, "dem_canonical").analysis.kind).unwrap(),
        serde_json::to_value(&rs(&s, "dem_alias").analysis.kind).unwrap(),
        "P1: `deming_model_ii: true` + `deming_error` must store the same AnalysisKind as `deming: true`"
    );
    assert_eq!(
        serde_json::to_value(&rs(&s, "dem_canonical").scalars).unwrap(),
        serde_json::to_value(&rs(&s, "dem_alias").scalars).unwrap(),
        "P1: `deming_model_ii: true` + `deming_error` must produce identical Deming scalars to `deming: true`"
    );
    assert_ne!(
        serde_json::to_value(&rs(&s, "dem_canonical").scalars).unwrap(),
        serde_json::to_value(&rs(&s, "dem_equal").scalars).unwrap(),
        "P1: `deming_error: VarianceRatio(2.0)` was silently dropped (matched default EqualError)"
    );

    // A-SYS-4: `analysis.updateParams` with `kind` shorthand + `params: {...}` leaves Y untouched
    // on `math` (CB-2083 regression) and auto-switches `one_way_anova` + `control_column` to Dunnett.
    ok_cmd(&mut s, "transform.run", json!({ "sheet_id": "u_math", "source_sheet_id": "xy_log", "kind": "normalize" }));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "u_math", "kind": "math", "params": { "x_transform": "log10" } }));
    let math_out = rs(&s, "u_math").analyzable_data.as_ref().expect("u_math analyzable_data");
    let orig_y0 = match &ds(&s, "xy_log").cell(CellCoord::new(0, 0, 0)).unwrap().value {
        CellValue::Number(v) => *v,
        other => panic!("expected numeric Y, got {other:?}"),
    };
    let got_y0 = match &math_out.cell(CellCoord::new(0, 0, 0)).unwrap().value {
        CellValue::Number(v) => *v,
        other => panic!("expected numeric output Y, got {other:?}"),
    };
    assert!(
        (got_y0 - orig_y0).abs() < 1e-9,
        "A-SYS-4: `analysis.updateParams` `kind: \"math\"` + `params.x_transform` silently altered Y ({orig_y0} -> {got_y0})"
    );

    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "u_aov", "source_sheet_id": "col4", "kind": "descriptive" }));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "u_aov", "kind": "ordinary_one_way_anova", "params": { "control_column": 0 } }));
    assert!(
        matches!(
            &rs(&s, "u_aov").analysis.kind,
            AnalysisKind::OneWayAnova(a) if a.multiplicity.method == MultiplicityMethod::Dunnett { control_column: 0 }
        ),
        "A-SYS-4: `analysis.updateParams` `ordinary_one_way_anova` + `params.control_column` must auto-switch to Dunnett"
    );

    // A-SYS-5: OneSample omitting `selected_data_sets` matches explicit `[0]` bit-for-bit on both
    // raw-replicate and pre-summarized multi-column ColumnTables (per pinned single-column default),
    // and `analysis.updateParams` switching to `one_sample_t` with multiple columns applies HolmBonferroni.
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "os_omit", "source_sheet_id": "col4", "kind": "one_sample_t" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "os_col0", "source_sheet_id": "col4", "kind": "one_sample_t", "selected_data_sets": [0] }));
    assert_eq!(rs(&s, "os_omit").analysis.kind, rs(&s, "os_col0").analysis.kind, "A-SYS-5: one_sample_t omitted vs explicit [0] spec diverged");
    assert_eq!(rs(&s, "os_omit").tabs, rs(&s, "os_col0").tabs, "A-SYS-5: one_sample_t omitted vs explicit [0] tabs diverged");

    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "os_multi", "source_sheet_id": "col4", "kind": "one_sample_t", "selected_data_sets": [0, 1, 2, 3] }),
    );
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "u_aov", "kind": "one_sample_t", "selected_data_sets": [0, 1, 2, 3] }));
    assert!(
        matches!(
            &rs(&s, "u_aov").analysis.kind,
            AnalysisKind::TwoGroupComparison(tg) if tg.multiplicity.method == MultiplicityMethod::HolmBonferroni
        ),
        "A-SYS-5: `updateParams` switching to multi-column `one_sample_t` must apply HolmBonferroni"
    );
    assert_eq!(rs(&s, "u_aov").tabs, rs(&s, "os_multi").tabs, "A-SYS-5: `updateParams` multi-column one_sample_t tabs must match fresh `stats.run`");

    let mut pre = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 3, 1).unwrap();
    for (c, (m, sd, n)) in [(10.0, 2.0, 6.0), (12.0, 2.5, 6.0), (15.0, 3.0, 6.0)].into_iter().enumerate() {
        pre.data_sets[c].cells[0] = vec![Cell::number(m), Cell::number(sd), Cell::number(n)];
    }
    let mut pre_doc = ProjectDocument::new("PreSum").unwrap();
    pre_doc.add_data_sheet(DataSheet::new("pre3", "Pre3", TableArchetype::Column(pre)).unwrap()).unwrap();
    let mut pre_s = Session::from_document(pre_doc);
    ok_cmd(&mut pre_s, "stats.run", json!({ "sheet_id": "p_omit", "source_sheet_id": "pre3", "kind": "one_sample_t" }));
    ok_cmd(&mut pre_s, "stats.run", json!({ "sheet_id": "p_col0", "source_sheet_id": "pre3", "kind": "one_sample_t", "selected_data_sets": [0] }));
    assert_eq!(
        rs(&pre_s, "p_omit").analysis.kind,
        rs(&pre_s, "p_col0").analysis.kind,
        "A-SYS-5: pre-summarized omitted vs explicit [0] spec diverged"
    );
    assert_eq!(rs(&pre_s, "p_omit").tabs, rs(&pre_s, "p_col0").tabs, "A-SYS-5: pre-summarized omitted vs explicit [0] tabs diverged");

    // A-SYS-7: `analysis.run { spec, confidence_percent: 90.0 }` syncs multiplicity threshold to 0.10.
    let raw_spec = AnalysisSpec::new("raw_aov", "col4", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    ok_cmd(&mut s, "analysis.run", json!({ "spec": serde_json::to_value(&raw_spec).unwrap(), "confidence_percent": 90.0 }));
    assert!(
        matches!(
            &rs(&s, "raw_aov").analysis.kind,
            AnalysisKind::OneWayAnova(a) if (a.multiplicity.threshold - 0.10).abs() < 1e-9
        ),
        "A-SYS-7: `try_raw_analysis_spec` must sync multiplicity threshold with `confidence_percent`"
    );

    // `kind: "smooth"` -> SmoothSavitzkyGolay (not FirstDerivative) and MV `fit.nonlinear` inspects first numeric column.
    ok_cmd(&mut s, "transform.run", json!({ "sheet_id": "tr_smooth", "source_sheet_id": "xy2", "kind": "smooth" }));
    assert!(
        matches!(
            &rs(&s, "tr_smooth").analysis.kind,
            AnalysisKind::CurveCalculus(cc) if matches!(cc.operation, CurveCalculusOp::SmoothSavitzkyGolay { .. })
        ),
        "`kind: \"smooth\"` must resolve to SmoothSavitzkyGolay"
    );
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "mv_nl", "source_sheet_id": "mv_dose", "kind": "nonlinear", "allow_failed": true }));
    assert!(
        matches!(&rs(&s, "mv_nl").analysis.kind, AnalysisKind::NonlinearRegression(nl) if nl.equation_id == "agonist_vs_response_4pl"),
        "`fit.nonlinear` on positive MV table must select `agonist_vs_response_4pl`"
    );

    // A-SYS-3 (full kind objects), A-SYS-8, A-SYS-9, and all A-SYS-10 contradictory alias pairs.
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "km_seed", "source_sheet_id": "surv1", "kind": "kaplan_meier" }));
    let mut km_bad = serde_json::to_value(&rs(&s, "km_seed").analysis.kind).unwrap();
    if let Some(km_obj) = km_bad.get_mut("Survival").and_then(|v| v.get_mut("KaplanMeier")).and_then(Value::as_object_mut) {
        km_obj.insert(String::from("compute_rmst"), json!(false));
        km_obj.insert(String::from("rmst_horizon"), json!(5.0));
    }
    let lr_bad = serde_json::to_value(AnalysisKind::LinearRegression(LinearRegressionSpec {
        deming_model_ii: false,
        deming_error_from_duplicates: true,
        ..Default::default()
    }))
    .unwrap();
    let auc_bad = serde_json::to_value(AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec {
        independent_time_points: true,
        replicate_mode: Some(AucReplicateMode::RowMeanOnly),
        ..Default::default()
    }))
    .unwrap();

    let refusals: &[(&str, &str, Value, &str)] = &[
        (
            "A-SYS-3 full KM rmst_horizon with compute_rmst=false",
            "analysis.run",
            json!({ "source_sheet_id": "surv1", "kind": km_bad }),
            "rmst_horizon",
        ),
        (
            "A-SYS-3 full LinearRegression deming_error_from_duplicates",
            "analysis.run",
            json!({ "source_sheet_id": "xy2", "kind": lr_bad }),
            "deming_error_from_duplicates",
        ),
        (
            "A-SYS-3 full AUC independent_time_points + RowMeanOnly",
            "analysis.run",
            json!({ "source_sheet_id": "xy2", "kind": auc_bad }),
            "independent_time_points",
        ),
        (
            "A-SYS-8 retargetData clear + selected",
            "analysis.retargetData",
            json!({ "sheet_id": "os_omit", "source_sheet_id": "col4", "clear_selected_data_sets": true, "selected_data_sets": [0] }),
            "clear_selected_data_sets",
        ),
        (
            "A-SYS-9 cloneBuiltinEquation save=false + overwrite",
            "fit.cloneBuiltinEquation",
            json!({ "builtin_id": "michaelis_menten", "save": false, "overwrite": true }),
            "overwrite",
        ),
        (
            "A-SYS-9 cloneBuiltinEquation save=false + dir",
            "fit.cloneBuiltinEquation",
            json!({ "builtin_id": "michaelis_menten", "save": false, "dir": "." }),
            "dir",
        ),
        // All A-SYS-10 contradictory alias / mutually-exclusive pairs:
        (
            "A-SYS-10 normalize output_percent + as_fraction",
            "transform.run",
            json!({ "source_sheet_id": "xy2", "kind": "normalize", "output_percent": true, "as_fraction": true }),
            "as_fraction",
        ),
        (
            "A-SYS-10 remove_baseline kind + columns",
            "transform.run",
            json!({ "source_sheet_id": "xy2", "kind": "remove_baseline", "baseline_kind": "first_row", "baseline_columns": [0] }),
            "baseline_columns",
        ),
        (
            "A-SYS-10 rout q_percent + fdr_q_percent",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "rout", "q_percent": 1.0, "fdr_q_percent": 2.0 }),
            "fdr_q_percent",
        ),
        (
            "A-SYS-10 correlation method + spearman",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "correlation", "method": "pearson", "spearman": true }),
            "spearman",
        ),
        (
            "A-SYS-10 clustering k_clusters + k_means_k",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "clustering", "k_clusters": 2, "k_means_k": 3 }),
            "k_means_k",
        ),
        (
            "A-SYS-10 rm_anova geisser_greenhouse + sphericity_correction",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "rm_one_way_anova", "geisser_greenhouse": true, "sphericity_correction": "huynh_feldt" }),
            "sphericity_correction",
        ),
        (
            "A-SYS-10 power two_tailed + tail_mode",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "power", "two_tailed": true, "tail_mode": "TwoSided" }),
            "tail_mode",
        ),
        (
            "A-SYS-10 frequency binning_rule + bin_width",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "frequency_distribution", "binning_rule": "sturges", "bin_width": 2.0 }),
            "bin_width",
        ),
        (
            "A-SYS-10 4pl identifiability_mode + identify_unstable_parameters",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "4pl", "identifiability_mode": "identify_unstable_parameters", "identify_unstable_parameters": false }),
            "identify_unstable_parameters",
        ),
        (
            "A-SYS-10 linear force_through_origin + fixed_point",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "linear", "force_through_origin": true, "fixed_point": [1.0, 2.0] }),
            "fixed_point",
        ),
        (
            "A-SYS-10 linear deming + deming_model_ii",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "linear", "deming": true, "deming_model_ii": true }),
            "deming_model_ii",
        ),
        (
            "A-SYS-10 km mv_group_column + mv_group_columns",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "kaplan_meier", "mv_group_column": 4, "mv_group_columns": [4] }),
            "mv_group_columns",
        ),
        (
            "A-SYS-10 spline smoothing_knots + smoothing_df",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "smoothing_spline", "smoothing_knots": 4, "smoothing_df": 3.0 }),
            "smoothing_df",
        ),
        (
            "A-SYS-10 lowess lowess_preset + lowess_fraction",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "lowess", "lowess_preset": "coarse", "lowess_fraction": 0.4 }),
            "lowess_fraction",
        ),
        (
            "A-SYS-10 contingency compute_odds=false + nnt",
            "stats.run",
            json!({ "source_sheet_id": "cont1", "kind": "fisher_exact", "compute_odds_and_risk_ratios": false, "nnt_treatment_row": 0 }),
            "nnt_",
        ),
    ];

    assert_all_refused_bad_input(&mut s, refusals);
}

// ---------------------------------------------------------------------------
// 3. Per-variant mode/method/table-kind gates (20 variants) & 7 column_roles siblings
// ---------------------------------------------------------------------------

#[test]
fn pass2_analysis_variant_gates_and_column_roles_siblings() {
    let mut s = seed_pass2_session();

    let cases: &[(&str, &str, Value, &str)] = &[
        // 20 per-AnalysisKind variant gates:
        (
            "TwoGroup BM permutation_count without permutation_p",
            "stats.run",
            json!({ "source_sheet_id": "col4", "selected_data_sets": [0, 1], "kind": "brunner_munzel", "permutation_count": 500 }),
            "permutation_count",
        ),
        (
            "TwoGroup KS two_tailed",
            "stats.run",
            json!({ "source_sheet_id": "col4", "selected_data_sets": [0, 1], "kind": "ks", "two_tailed": false }),
            "two_tailed",
        ),
        (
            "TwoGroup MW compute_effect_sizes",
            "stats.run",
            json!({ "source_sheet_id": "col4", "selected_data_sets": [0, 1], "kind": "mann_whitney", "compute_effect_sizes": true }),
            "compute_effect_sizes",
        ),
        (
            "Descriptive normality_only + visible_metrics",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "normality", "visible_metrics": { "sum": true } }),
            "visible_metrics",
        ),
        (
            "Descriptive column + include_x_column",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "descriptive", "include_x_column": true }),
            "include_x_column",
        ),
        (
            "BlandAltman column + xy_compare_x_vs_y",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "bland_altman", "xy_compare_x_vs_y": true }),
            "xy_compare_x_vs_y",
        ),
        (
            "BlandAltman column + xy_y_column",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "bland_altman", "xy_y_column": 0 }),
            "xy_y_column",
        ),
        (
            "BlandAltman xy Y-vs-Y + xy_y_column",
            "stats.run",
            json!({ "source_sheet_id": "xy2", "kind": "bland_altman", "xy_compare_x_vs_y": false, "xy_y_column": 1 }),
            "xy_y_column",
        ),
        (
            "MultipleRow paired + assume_equal_sd",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "multiple_row_t_tests", "paired": true, "assume_equal_sd": true }),
            "assume_equal_sd",
        ),
        (
            "MultipleRow report_confidence_intervals",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "multiple_row_t_tests", "report_confidence_intervals": true }),
            "report_confidence_intervals",
        ),
        (
            "OneWayAnova reml + sphericity_correction",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "rm_one_way_anova", "mixed_effects_reml": true, "sphericity_correction": "geisser_greenhouse" }),
            "sphericity_correction",
        ),
        (
            "FactorialAnova two_way + three_way_rm_factors",
            "stats.run",
            json!({ "source_sheet_id": "grp1", "kind": "two_way_anova", "three_way_rm_factors": "None" }),
            "three_way_rm_factors",
        ),
        (
            "NestedComparison nested_t + multiplicity",
            "stats.run",
            json!({ "source_sheet_id": "nest1", "kind": "nested_t", "multiplicity": "tukey" }),
            "multiplicity",
        ),
        (
            "Contingency fisher + null_proportion",
            "stats.run",
            json!({ "source_sheet_id": "cont1", "kind": "fisher_exact", "null_proportion": 0.5 }),
            "null_proportion",
        ),
        (
            "KaplanMeier survival + mv_time_column",
            "stats.run",
            json!({ "source_sheet_id": "surv1", "kind": "kaplan_meier", "mv_time_column": 0 }),
            "mv_time_column",
        ),
        (
            "GLM linear + classification_cutoff",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "linear_glm", "response_column": 2, "predictor_columns": [3], "classification_cutoff": 0.5 }),
            "classification_cutoff",
        ),
        (
            "GLM linear + profile_likelihood",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "linear_glm", "response_column": 2, "predictor_columns": [3], "ci_method": "profile_likelihood" }),
            "ci_method",
        ),
        (
            "LinearRegression deming + confidence_bands",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "deming", "confidence_bands": true }),
            "confidence_bands",
        ),
        (
            "Nonlinear unweighted + weighting_source",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "4pl", "weighting_source": "predicted_y" }),
            "weighting_source",
        ),
        (
            "Nonlinear create_summary_graph without param",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "4pl", "create_summary_graph": true }),
            "create_summary_graph",
        ),
        (
            "Power unpaired_t + num_groups",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "power", "family": "unpaired_t", "num_groups": 3 }),
            "num_groups",
        ),
        (
            "Spline cubic + smoothing_knots",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "cubic_spline", "smoothing_knots": 5 }),
            "smoothing_knots",
        ),
        (
            "RowStatistics mean_sd + upper_percentile",
            "transform.run",
            json!({ "source_sheet_id": "col4", "kind": "row_statistics", "summary": "mean_sd", "upper_percentile": 90.0 }),
            "upper_percentile",
        ),
        ("Ancova xy + response_column", "stats.run", json!({ "source_sheet_id": "xy2", "kind": "ancova", "response_column": 0 }), "response_column"),
        (
            "CompetingRisks survival + time_column",
            "stats.run",
            json!({ "source_sheet_id": "surv1", "kind": "competing_risks", "time_column": 0 }),
            "time_column",
        ),
        (
            "CMH contingency + exposure_column",
            "stats.run",
            json!({ "source_sheet_id": "cont1", "kind": "cmh", "exposure_column": 0 }),
            "exposure_column",
        ),
        (
            "Transform::Math column + x_transform",
            "transform.run",
            json!({ "source_sheet_id": "col4", "kind": "math", "x_transform": "log10" }),
            "x_transform",
        ),
        (
            "Transform::RandomSample unstratified + proportional_allocation",
            "transform.run",
            json!({ "source_sheet_id": "col4", "kind": "random_sample", "proportional_allocation": false }),
            "proportional_allocation",
        ),
        // 7 column_roles.rs CB-2111 siblings:
        (
            "column_roles PassingBablok explicit + conflicting selected",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "passing_bablok", "x_column": 0, "y_column": 1, "selected_data_sets": [2, 3] }),
            "selected_data_sets",
        ),
        (
            "column_roles GLM xy excess selected_data_sets",
            "stats.run",
            json!({ "source_sheet_id": "xy2", "kind": "linear_glm", "selected_data_sets": [0, 1] }),
            "selected_data_sets",
        ),
        (
            "column_roles Cox explicit + conflicting selected",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "cox", "time_column": 0, "status_column": 1, "predictor_columns": [2], "selected_data_sets": [0, 1, 3] }),
            "selected_data_sets",
        ),
        (
            "column_roles CompetingRisks mv >3 selected",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "competing_risks", "selected_data_sets": [0, 1, 2, 4] }),
            "selected_data_sets",
        ),
        (
            "column_roles TwoGroup mv cat + 2 num selected",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "unpaired_t", "selected_data_sets": [4, 2, 3] }),
            "selected_data_sets",
        ),
        (
            "column_roles Manova 2 categorical selected",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "manova", "selected_data_sets": [4, 5, 2, 3] }),
            "selected_data_sets",
        ),
        (
            "column_roles KM mv excess selected",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "kaplan_meier", "selected_data_sets": [0, 1, 2, 3, 4] }),
            "selected_data_sets",
        ),
    ];

    assert_all_refused_bad_input(&mut s, cases);
}

// ---------------------------------------------------------------------------
// 4. Table & Export-Service invariants (T4-T21, X1-X2, pdf.rs, tabular.rs)
// ---------------------------------------------------------------------------

#[test]
fn pass2_table_and_export_service_invariants() {
    let mut s = seed_pass2_session();

    // CSV/TSV `tidy: true` on a DataSheet via `export_document_artifact` must return BadInput.
    let tidy_req = ExportArtifactRequest {
        target: ExportTarget::Explicit(SheetId::new("col4")),
        format: ExportArtifactFormat::Csv { options: CsvOptions::csv(), tab_id: None, tab_index: None, tidy: true },
        strict: false,
    };
    let tidy_err = export_document_artifact(s.document(), &tidy_req, None, "export.csv").expect_err("tidy=true on DataSheet must fail");
    assert_eq!(tidy_err.code, ErrorCode::BadInput, "tidy=true on DataSheet expected BadInput, got: {tidy_err}");
    assert!(tidy_err.message().contains("tidy"), "expected tidy reason, got: {tidy_err}");

    // CB-2057 sibling (`T11`): `table.randomizeGroups` omitting `scheme` matches explicit `complete_balanced`.
    let mut s_omit = seed_pass2_session();
    let mut s_expl = seed_pass2_session();
    ok_cmd(&mut s_omit, "table.randomizeGroups", json!({ "sheet_id": "rand1", "subject_count": 8, "groups": ["Ctrl", "Drug"], "seed": 77 }));
    ok_cmd(
        &mut s_expl,
        "table.randomizeGroups",
        json!({ "sheet_id": "rand1", "subject_count": 8, "groups": ["Ctrl", "Drug"], "scheme": "complete_balanced", "seed": 77 }),
    );
    assert_eq!(
        serde_json::to_value(ds(&s_omit, "rand1")).unwrap(),
        serde_json::to_value(ds(&s_expl, "rand1")).unwrap(),
        "T11: `table.randomizeGroups` explicit `scheme: \"complete_balanced\"` diverged from omitted `scheme`"
    );

    let cases: &[(&str, &str, Value, &str)] = &[
        // Export commands (X1, X2, pdf.rs)
        ("export.pdf all_graphs + sheet_id", "export.pdf", json!({ "all_graphs": true, "sheet_id": "g_col" }), "all_graphs"),
        (
            "export.svg outline_text + embed_fonts",
            "export.svg",
            json!({ "sheet_id": "g_col", "outline_text": true, "embed_fonts": true }),
            "embed_fonts",
        ),
        ("export.pptx emf + dpi", "export.pptx", json!({ "sheet_ids": ["g_col"], "vector_format": "emf", "dpi": 300 }), "dpi"),
        (
            "export.pptx emf + outline_text",
            "export.pptx",
            json!({ "sheet_ids": ["g_col"], "vector_format": "emf", "outline_text": true }),
            "outline_text",
        ),
        (
            "export.pptx png + outline_text",
            "export.pptx",
            json!({ "sheet_ids": ["g_col"], "vector_format": "png", "outline_text": true }),
            "outline_text",
        ),
        (
            "export.docx include_methods=false + methods_scope",
            "export.docx",
            json!({ "figure_sheet_ids": ["g_col"], "include_methods": false, "methods_scope": "full" }),
            "methods_scope",
        ),
        (
            "export.docx empty figures + vector_format",
            "export.docx",
            json!({ "result_sheet_ids": ["res_aov"], "vector_format": "emf" }),
            "vector_format",
        ),
        ("export.docx empty figures + dpi", "export.docx", json!({ "result_sheet_ids": ["res_aov"], "dpi": 300 }), "dpi"),
        // Table commands (T4-T21)
        (
            "T4 importXlsx list_sheets + import option",
            "table.importXlsx",
            json!({ "path": "dummy.xlsx", "list_sheets": true, "has_header": true }),
            "list_sheets",
        ),
        (
            "T5 importCsv has_header=false + header_rows=2",
            "table.importCsv",
            json!({ "sheet_id": "csv_bad1", "csv": "A,B\n1,2\n", "has_header": false, "header_rows": 2 }),
            "header_rows",
        ),
        (
            "T5 importCsv has_header=true + header_rows=0",
            "table.importCsv",
            json!({ "sheet_id": "csv_bad2", "csv": "A,B\n1,2\n", "has_header": true, "header_rows": 0 }),
            "header_rows",
        ),
        ("T5 importCsv both csv and path", "table.importCsv", json!({ "sheet_id": "csv_bad3", "csv": "A,B\n1,2\n", "path": "other.csv" }), "csv"),
        (
            "T6 pasteLink source_sheet_id + source_path",
            "table.pasteLink",
            json!({ "target_sheet_id": "col4", "source_sheet_id": "xy2", "source_path": "a.csv" }),
            "source_path",
        ),
        (
            "T9 setSubcolumnMode single + replicates",
            "table.setSubcolumnMode",
            json!({ "sheet_id": "grp1", "subcolumn_mode": "single", "replicates": 3 }),
            "replicates",
        ),
        (
            "T11 randomizeGroups complete_balanced + block_sizes",
            "table.randomizeGroups",
            json!({ "subject_count": 8, "groups": ["A", "B"], "scheme": "complete_balanced", "block_sizes": [4] }),
            "block_sizes",
        ),
        (
            "T12 randomSampleRows proportional_allocation without stratify",
            "table.randomSampleRows",
            json!({ "source_sheet_id": "col4", "sample_size": 2, "proportional_allocation": false }),
            "proportional_allocation",
        ),
        ("T13 sortRows by=row_title + col", "table.sortRows", json!({ "sheet_id": "col4", "by": "row_title", "col": 0 }), "col"),
        (
            "T14 clearCells range + row_start conflict",
            "table.clearCells",
            json!({ "sheet_id": "col4", "range": { "start": { "row": 0, "col": 0 }, "end": { "row": 1, "col": 0 } }, "row_start": 0 }),
            "range",
        ),
        (
            "T15 excludeCells cells + range conflict",
            "table.excludeCells",
            json!({ "sheet_id": "col4", "cells": [{ "row": 0, "col": 0 }], "range": { "start": { "row": 0, "col": 0 }, "end": { "row": 1, "col": 0 } } }),
            "range",
        ),
        (
            "T15 excludeCells cells + row conflict",
            "table.excludeCells",
            json!({ "sheet_id": "col4", "cells": [{ "row": 0, "col": 0 }], "row": 0, "col": 0 }),
            "cells",
        ),
        (
            "T16 setDisplayDecimals x_column on non-XY",
            "table.setDisplayDecimals",
            json!({ "sheet_id": "col4", "x_column": true, "decimals": 2 }),
            "x_column",
        ),
        (
            "T17 setVariableRole col + title conflict",
            "table.setVariableRole",
            json!({ "sheet_id": "mv6", "col": 0, "title": "T", "role": "continuous" }),
            "title",
        ),
        (
            "T17 setVariableRole decimal_separator on categorical",
            "table.setVariableRole",
            json!({ "sheet_id": "mv6", "col": 4, "role": "categorical", "decimal_separator": "," }),
            "decimal_separator",
        ),
        (
            "T20 setXCells edits + values conflict",
            "table.setXCells",
            json!({ "sheet_id": "xy2", "edits": [{ "row": 0, "value": 1.0 }], "values": [1.0] }),
            "values",
        ),
        (
            "T21 setGroupTitles titles + col conflict",
            "table.setGroupTitles",
            json!({ "sheet_id": "col4", "titles": ["G1"], "col": 0, "title": "G2" }),
            "titles",
        ),
    ];

    assert_all_refused_bad_input(&mut s, cases);
}

// ---------------------------------------------------------------------------
// 5. Graph, Layout, Sheet, Project, and Edit invariants (G1-G13, L1-L5, S1-S7, P1-P2, E1)
// ---------------------------------------------------------------------------

#[test]
fn pass2_graph_layout_sheet_project_edit_invariants() {
    let mut s = seed_pass2_session();

    // G3a (CB-2057 sibling): cumulative frequency distribution graph with explicit `kind: "histogram"` matches omitted `kind`.
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "freq_cum", "source_sheet_id": "col4", "kind": "frequency_distribution", "output": "cumulative_percentages" }),
    );
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g_hist_omit", "data_sheet_id": "freq_cum", "initialized": true }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g_hist_expl", "data_sheet_id": "freq_cum", "kind": "histogram", "initialized": true }));
    assert_eq!(
        serde_json::to_value(&gs(&s, "g_hist_omit").spec).unwrap(),
        serde_json::to_value(&gs(&s, "g_hist_expl").spec).unwrap(),
        "G3a: cumulative histogram explicit `kind: \"histogram\"` diverged from omitted `kind`"
    );

    // G3b (CB-2057 sibling): `one_per_data_set: true` with explicit default `kind` matches omitted `kind`.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g_op_omit", "data_sheet_id": "xy2", "one_per_data_set": true, "initialized": true }));
    ok_cmd(
        &mut s,
        "graph.create",
        json!({ "sheet_id": "g_op_expl", "data_sheet_id": "xy2", "kind": "xy", "one_per_data_set": true, "initialized": true }),
    );
    assert_eq!(
        serde_json::to_value(&gs(&s, "g_op_omit_1").spec).unwrap(),
        serde_json::to_value(&gs(&s, "g_op_expl_1").spec).unwrap(),
        "G3b: `one_per_data_set` explicit `kind: \"xy\"` diverged from omitted `kind`"
    );

    // S7 (CB-2057 sibling): `sheet.delete` omitting `cascade` matches `cascade: true` on paired InfoSheet.
    let mut s_del_omit = Session::new();
    let mut s_del_true = Session::new();
    for sess in [&mut s_del_omit, &mut s_del_true] {
        ok_cmd(
            sess,
            "sheet.createData",
            json!({ "sheet_id": "d_del", "kind": "column", "auto_info": true, "info_sheet_id": "i_del", "auto_graph": true, "graph_sheet_id": "g_del" }),
        );
    }
    ok_cmd(&mut s_del_omit, "sheet.delete", json!({ "sheet_id": "d_del" }));
    ok_cmd(&mut s_del_true, "sheet.delete", json!({ "sheet_id": "d_del", "cascade": true }));
    assert_eq!(
        serde_json::to_value(s_del_omit.document()).unwrap(),
        serde_json::to_value(s_del_true.document()).unwrap(),
        "S7: `sheet.delete` with omitted `cascade` diverged from explicit `cascade: true`"
    );

    // Seed an uninitialized graph, a checkpoint, and layout panels for refusal probes.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g_uninit", "data_sheet_id": "col4", "initialized": false }));
    let cp_out = ok_cmd(&mut s, "project.createCheckpoint", json!({ "name": "cp-p2" }));
    let cp_id = cp_out.payload.get("id").and_then(Value::as_str).unwrap().to_owned();
    ok_cmd(&mut s, "layout.addPanel", json!({ "sheet_id": "lay1", "graph_sheet_id": "g_col" }));
    ok_cmd(&mut s, "layout.addPanel", json!({ "sheet_id": "lay1", "graph_sheet_id": "g_xy" }));

    let cases: &[(&str, &str, Value, &str)] = &[
        // Graph (G1, G4a, G5a, G6a, G7, G8, G10, G11, G12, G13)
        (
            "G1 graph.initialize incompatible kind + option_id",
            "graph.initialize",
            json!({ "sheet_id": "g_uninit", "kind": "xy", "option_id": "col.violin" }),
            "col.violin",
        ),
        (
            "G4a graph.setSpec survival_number_at_risk on Column",
            "graph.setSpec",
            json!({ "sheet_id": "g_col", "survival_number_at_risk": true }),
            "survival_number_at_risk",
        ),
        ("G4a graph.setSpec volcano on Column", "graph.setSpec", json!({ "sheet_id": "g_col", "volcano": { "p_threshold": 0.05 } }), "volcano"),
        ("G4a graph.setSpec histogram on Column", "graph.setSpec", json!({ "sheet_id": "g_col", "histogram": { "bar_alpha": 0.5 } }), "histogram"),
        (
            "G4a graph.setSpec multivariate on Column",
            "graph.setSpec",
            json!({ "sheet_id": "g_col", "multivariate": { "x_column": 0 } }),
            "multivariate",
        ),
        ("G5a graph.setSeries mode without series", "graph.setSeries", json!({ "sheet_id": "g_col", "series_index": 0, "mode": "replace" }), "mode"),
        (
            "G5a graph.setSeries mismatched series_index + data_set_index",
            "graph.setSeries",
            json!({ "sheet_id": "g_col", "series_index": 0, "data_set_index": 2 }),
            "data_set_index",
        ),
        ("G5a graph.setSeries alpha on PartsOfWhole", "graph.setSeries", json!({ "sheet_id": "g_pow", "series_index": 0, "alpha": 0.5 }), "alpha"),
        (
            "G6a graph.setRegressionOverlay clear=true + sample_segments",
            "graph.setRegressionOverlay",
            json!({ "sheet_id": "g_xy", "clear": true, "sample_segments": 128 }),
            "sample_segments",
        ),
        (
            "G6a graph.setRegressionOverlay clear=true + show_confidence_band",
            "graph.setRegressionOverlay",
            json!({ "sheet_id": "g_xy", "clear": true, "show_confidence_band": true }),
            "show_confidence_band",
        ),
        (
            "G7 graph.addComparisonBrackets explicit groups + significant_only",
            "graph.addComparisonBrackets",
            json!({ "sheet_id": "g_col", "result_sheet_id": "res_aov", "group_a": 0, "group_b": 1, "significant_only": true }),
            "significant_only",
        ),
        (
            "G8 graph.setCompactLetterDisplay enabled=false + font_size_pt",
            "graph.setCompactLetterDisplay",
            json!({ "sheet_id": "g_col", "enabled": false, "font_size_pt": 10.0 }),
            "font_size_pt",
        ),
        (
            "G10 graph.formatSelectedPoints clear=true + size_pt",
            "graph.formatSelectedPoints",
            json!({ "sheet_id": "g_col", "points": [{ "series_index": 0, "point_index": 0 }], "clear": true, "size_pt": 6.0 }),
            "size_pt",
        ),
        ("G11 graph.unlinkAxes axis without sheet_id", "graph.unlinkAxes", json!({ "group_id": "missing", "axis": "x" }), "axis"),
        (
            "G12 graph.updateFigureStyle all_graphs=true + sheet_id",
            "graph.updateFigureStyle",
            json!({ "all_graphs": true, "sheet_id": "g_col" }),
            "all_graphs",
        ),
        ("G13 graph.setAxes on PartsOfWhole", "graph.setAxes", json!({ "sheet_id": "g_pow", "axis": "y", "title": "Pct" }), "partsofwhole"),
        ("G13 graph.setAxes y2_axis on Survival", "graph.setAxes", json!({ "sheet_id": "g_surv", "y2_axis": { "title": "Right" } }), "y2_axis"),
        (
            "G13 graph.setAxes propagate_to_link_group on unlinked graph",
            "graph.setAxes",
            json!({ "sheet_id": "g_xy", "axis": "x", "propagate_to_link_group": true, "title": "Dose" }),
            "propagate_to_link_group",
        ),
        (
            "G13 graph.setAxes auto_log_minor_ticks=true on linear axis",
            "graph.setAxes",
            json!({ "sheet_id": "g_xy", "axis": "x", "auto_log_minor_ticks": true }),
            "auto_log_minor_ticks",
        ),
        // Layout (L1-L5)
        (
            "L1 layout.addPanel bounds_pt + row",
            "layout.addPanel",
            json!({ "sheet_id": "lay1", "graph_sheet_id": "g_col", "bounds_pt": [10.0, 10.0, 100.0, 80.0], "row": 0 }),
            "bounds_pt",
        ),
        (
            "L2 layout.alignOrigins align=false + normalize_bounds=true",
            "layout.alignOrigins",
            json!({ "sheet_id": "lay1", "align": false, "normalize_bounds": true }),
            "normalize_bounds",
        ),
        (
            "L3 layout.equalizeScaling match_smallest + percent",
            "layout.equalizeScaling",
            json!({ "sheet_id": "lay1", "mode": "match_smallest", "percent": 50.0 }),
            "percent",
        ),
        (
            "L4 layout.distribute even_span + gap_pt",
            "layout.distribute",
            json!({ "sheet_id": "lay1", "axis": "horizontal", "mode": "even_span", "gap_pt": 12.0 }),
            "gap_pt",
        ),
        ("L5 layout.create grid_template=[0, 0]", "layout.create", json!({ "sheet_id": "lay_bad", "grid_template": [0, 0] }), "grid_template"),
        // Sheet (S1-S6)
        ("S1 sheet.createData x_mode on Column", "sheet.createData", json!({ "sheet_id": "s1a", "kind": "column", "x_mode": "date" }), "x_mode"),
        (
            "S1 sheet.createData design_hint on XY",
            "sheet.createData",
            json!({ "sheet_id": "s1b", "kind": "xy", "design_hint": "paired" }),
            "design_hint",
        ),
        (
            "S1 sheet.createData event_code on Column",
            "sheet.createData",
            json!({ "sheet_id": "s1c", "kind": "column", "event_code": 1 }),
            "event_code",
        ),
        (
            "S1 sheet.createData auto_info=false + info_sheet_id",
            "sheet.createData",
            json!({ "sheet_id": "s1d", "kind": "column", "auto_info": false, "info_sheet_id": "i_bad" }),
            "info_sheet_id",
        ),
        (
            "S2 sheet.duplicate frozen on non-Data",
            "sheet.duplicate",
            json!({ "sheet_id": "g_col", "new_sheet_id": "g_dup_bad", "frozen": true }),
            "frozen",
        ),
        (
            "S3 sheet.clonePipeline clear_data=false + keep_x_values",
            "sheet.clonePipeline",
            json!({ "sheet_id": "xy2", "prefix": "p", "clear_data": false, "keep_x_values": true }),
            "keep_x_values",
        ),
        (
            "S4 sheet.applyPipeline apply_graphs=false + replace_uninitialized_graphs",
            "sheet.applyPipeline",
            json!({ "donor_sheet_id": "col4", "sheet_id": "xy2", "apply_graphs": false, "replace_uninitialized_graphs": true }),
            "replace_uninitialized_graphs",
        ),
        (
            "S5 sheet.reorder conflicting sheet_id + from_index",
            "sheet.reorder",
            json!({ "sheet_id": "col4", "index": 0, "from_index": 0, "to_index": 1 }),
            "from_index",
        ),
        (
            "S6 sheet.clearOrigin source_label + all_from_same_source=false",
            "sheet.clearOrigin",
            json!({ "source_label": "file.csv", "all_from_same_source": false }),
            "all_from_same_source",
        ),
        // Project & Edit (P1, P2, E1)
        ("P1 project.save overwrite without path", "project.save", json!({ "return_bytes": true, "overwrite": true }), "overwrite"),
        ("P1 project.save unpacked=false without path", "project.save", json!({ "return_bytes": true, "unpacked": false }), "unpacked"),
        ("P2 project.restoreCheckpoint id + name conflict", "project.restoreCheckpoint", json!({ "id": cp_id, "name": "cp-p2" }), "name"),
        (
            "E1 edit.pasteResultTable panel_id on GraphSheet",
            "edit.pasteResultTable",
            json!({ "source_sheet_id": "res_aov", "target_sheet_id": "g_col", "panel_id": "p0" }),
            "panel_id",
        ),
        (
            "E1 edit.pasteResultTable tab_id on DataSheet",
            "edit.pasteResultTable",
            json!({ "source_sheet_id": "col4", "target_sheet_id": "lay1", "tab_id": "summary" }),
            "tab_id",
        ),
    ];

    assert_all_refused_bad_input(&mut s, cases);
}

// ---------------------------------------------------------------------------
// 6. Mode-toggle-off `analysis.updateParams` transitions (#87) & missed siblings (#88)
// ---------------------------------------------------------------------------

#[test]
fn pass2_update_params_mode_toggle_off_and_missed_siblings() {
    let mut s = seed_pass2_session();

    // #87: Disabling a mode or switching a method via flat `analysis.updateParams` WITHOUT passing
    // the now-inapplicable dependent field must clear the stale field and succeed, whereas passing
    // the dependent field explicitly in the SAME request must still be refused with BadInput.

    // 1. KaplanMeier: compute_rmst=true + rmst_horizon=4.0 -> compute_rmst=false clears rmst_horizon.
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "t_km", "source_sheet_id": "surv1", "kind": "kaplan_meier", "compute_rmst": true, "rmst_horizon": 4.0 }),
    );
    assert_all_refused_bad_input(
        &mut s,
        &[(
            "updateParams KM compute_rmst=false + explicit rmst_horizon",
            "analysis.updateParams",
            json!({ "sheet_id": "t_km", "compute_rmst": false, "rmst_horizon": 4.0 }),
            "rmst_horizon",
        )],
    );
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "t_km", "compute_rmst": false }));
    assert!(matches!(
        &rs(&s, "t_km").analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { compute_rmst: false, rmst_horizon: None, .. })
    ));

    // 2. LinearRegression: deming_model_ii=true + deming_error -> deming_model_ii=false clears deming_error.
    ok_cmd(
        &mut s,
        "fit.run",
        json!({ "sheet_id": "t_lin", "source_sheet_id": "xy2", "kind": "linear", "deming_model_ii": true, "deming_error": { "VarianceRatio": { "lambda": 2.0 } } }),
    );
    assert_all_refused_bad_input(
        &mut s,
        &[(
            "updateParams Linear deming_model_ii=false + explicit deming_error",
            "analysis.updateParams",
            json!({ "sheet_id": "t_lin", "deming_model_ii": false, "deming_error": { "VarianceRatio": { "lambda": 2.0 } } }),
            "deming_error",
        )],
    );
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "t_lin", "deming_model_ii": false }));
    assert!(matches!(
        &rs(&s, "t_lin").analysis.kind,
        AnalysisKind::LinearRegression(lr) if !lr.deming_model_ii && lr.deming_error == DemingErrorSpec::default()
    ));

    // 3. TwoGroupComparison (Brunner-Munzel): permutation_p=true + permutation_count -> permutation_p=false clears it.
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "t_bm", "source_sheet_id": "col4", "selected_data_sets": [0, 1], "kind": "brunner_munzel", "permutation_p": true, "permutation_count": 500, "permutation_seed": 11 }),
    );
    assert_all_refused_bad_input(
        &mut s,
        &[(
            "updateParams BM permutation_p=false + explicit permutation_count",
            "analysis.updateParams",
            json!({ "sheet_id": "t_bm", "permutation_p": false, "permutation_count": 500 }),
            "permutation_count",
        )],
    );
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "t_bm", "permutation_p": false }));
    assert!(matches!(
        &rs(&s, "t_bm").analysis.kind,
        AnalysisKind::TwoGroupComparison(tg) if !tg.permutation_p && tg.permutation_count.is_none() && tg.permutation_seed.is_none()
    ));

    // 4. DescriptiveStats: significant_digits=4 -> normality_only=true clears summary-only options.
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "t_desc", "source_sheet_id": "col4", "kind": "descriptive", "significant_digits": 4 }));
    assert_all_refused_bad_input(
        &mut s,
        &[(
            "updateParams Descriptive normality_only=true + explicit significant_digits",
            "analysis.updateParams",
            json!({ "sheet_id": "t_desc", "normality_only": true, "significant_digits": 4 }),
            "significant_digits",
        )],
    );
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "t_desc", "normality_only": true }));
    assert!(matches!(
        &rs(&s, "t_desc").analysis.kind,
        AnalysisKind::DescriptiveStats(d) if d.normality_only && d.significant_digits.is_none()
    ));

    // 5. RowStatistics & FitSplineLowess method switches clear old method-specific fields.
    ok_cmd(
        &mut s,
        "transform.run",
        json!({ "sheet_id": "t_row", "source_sheet_id": "col4", "kind": "row_statistics", "summary": "median_percentiles", "upper_percentile": 90.0 }),
    );
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "t_row", "summary": "mean_sd" }));
    assert!(matches!(
        &rs(&s, "t_row").analysis.kind,
        AnalysisKind::RowStatistics(r) if r.summary == RowSummaryKind::MeanSd && r.upper_percentile.is_none()
    ));

    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "t_sp", "source_sheet_id": "xy2", "kind": "smoothing_spline", "smoothing_knots": 5 }));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "t_sp", "method": "cubic_spline" }));
    assert!(matches!(
        &rs(&s, "t_sp").analysis.kind,
        AnalysisKind::FitSplineLowess(sp) if sp.method == SplineLowessMethod::NaturalCubicSpline && sp.smoothing_knots.is_none()
    ));

    // #88: Missed sibling refusals (`graph.setSpec` PartsOfWhole/Survival axes, `graph.setAxes` Y2-only link propagation, `table.pasteLink` link_spec DataSheet + tab_id).
    ok_cmd(&mut s, "graph.linkAxes", json!({ "axis": "x", "sheet_ids": ["g_xy", "g_xy_link"] }));

    let bad_link_spec = serde_json::to_value(ImportLinkSpec {
        source: LinkSource::InternalSheet {
            kind: InternalLinkKind::DataSheet,
            sheet_id: SheetId::new("xy2"),
            tab_id: Some(String::from("summary")),
            range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        },
        filter: ImportFilterSpec::default(),
        placement: ImportPlacementSpec::default(),
    })
    .unwrap();

    let sibling_cases: &[(&str, &str, Value, &str)] = &[
        ("#88 graph.setSpec x_axis on PartsOfWhole", "graph.setSpec", json!({ "sheet_id": "g_pow", "x_axis": { "title": "Bad X" } }), "partsofwhole"),
        ("#88 graph.setSpec y_axis on PartsOfWhole", "graph.setSpec", json!({ "sheet_id": "g_pow", "y_axis": { "title": "Bad Y" } }), "partsofwhole"),
        ("#88 graph.setSpec y2_axis on Survival", "graph.setSpec", json!({ "sheet_id": "g_surv", "y2_axis": { "title": "Bad Y2" } }), "y2_axis"),
        (
            "#88 graph.setAxes propagate_to_link_group with only y2_axis on X-linked graph",
            "graph.setAxes",
            json!({ "sheet_id": "g_xy", "y2_axis": { "title": "Right" }, "propagate_to_link_group": true }),
            "propagate_to_link_group",
        ),
        (
            "#88 graph.setAxes propagate_to_link_group with only axis=y2 on X-linked graph",
            "graph.setAxes",
            json!({ "sheet_id": "g_xy", "axis": "y2", "title": "Right", "propagate_to_link_group": true }),
            "propagate_to_link_group",
        ),
        (
            "#88 table.pasteLink link_spec InternalSheet DataSheet + tab_id",
            "table.pasteLink",
            json!({ "target_sheet_id": "col4", "link_spec": bad_link_spec }),
            "tab_id",
        ),
    ];

    assert_all_refused_bad_input(&mut s, sibling_cases);

    // Approved decisions D6, D8a-2 (A-SYS-2), D8a-3 (A-SYS-6), D8a-4 (table.importXlsx):
    let mut s_info = Session::new();
    for (cmd_id, params) in [
        ("info.setNote", json!({ "text": "hello" })),
        ("info.setConstant", json!({ "name": "k", "value": 1.0 })),
        ("info.removeConstant", json!({ "name": "k" })),
    ] {
        let err = s_info.execute(cmd_id, params).expect_err("0 InfoSheets must fail");
        assert_eq!(err.code, ErrorCode::NotFound, "D6 `{cmd_id}` on 0 InfoSheets expected NotFound, got: {err}");
    }
    ok_cmd(&mut s_info, "info.create", json!({ "sheet_id": "i1", "title": "Info 1" }));
    let mut s_info_expl = s_info.clone();
    ok_cmd(&mut s_info, "info.setNote", json!({ "text": "Protocol A" }));
    ok_cmd(&mut s_info, "info.setConstant", json!({ "name": "dose", "value": 5.0 }));
    ok_cmd(&mut s_info, "info.removeConstant", json!({ "name": "dose" }));
    ok_cmd(&mut s_info_expl, "info.setNote", json!({ "sheet_id": "i1", "text": "Protocol A" }));
    ok_cmd(&mut s_info_expl, "info.setConstant", json!({ "sheet_id": "i1", "name": "dose", "value": 5.0 }));
    ok_cmd(&mut s_info_expl, "info.removeConstant", json!({ "sheet_id": "i1", "name": "dose" }));
    assert_eq!(
        serde_json::to_value(s_info.document()).unwrap(),
        serde_json::to_value(s_info_expl.document()).unwrap(),
        "D6 omitted sheet_id == explicit"
    );

    ok_cmd(&mut s_info, "info.create", json!({ "sheet_id": "i2", "title": "Info 2" }));
    assert_all_refused_bad_input(
        &mut s_info,
        &[
            ("D6 info.setNote ambiguous 2 InfoSheets", "info.setNote", json!({ "text": "x" }), "sheet_id"),
            ("D6 info.setConstant ambiguous 2 InfoSheets", "info.setConstant", json!({ "name": "k", "value": 1.0 }), "sheet_id"),
            ("D6 info.removeConstant ambiguous 2 InfoSheets", "info.removeConstant", json!({ "name": "k" }), "sheet_id"),
        ],
    );

    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res_corr", "source_sheet_id": "col4", "kind": "correlation" }));
    assert_all_refused_bad_input(
        &mut s,
        &[
            (
                "D8a-2 explicit null on non-Option bool",
                "fit.run",
                json!({ "source_sheet_id": "xy2", "kind": "4pl", "identify_unstable_parameters": null }),
                "invalid",
            ),
            (
                "D8a-2 explicit null on non-Option string",
                "fit.run",
                json!({ "source_sheet_id": "xy2", "kind": "4pl", "equation_id": null }),
                "invalid",
            ),
            (
                "D8a-3 dead parameter_rules on LinearRegression",
                "analysis.updateParams",
                json!({ "sheet_id": "res_fit", "parameter_rules": [] }),
                "parameter_rules",
            ),
            (
                "D8a-3 dead correlation_all_pairs on Correlation",
                "analysis.updateParams",
                json!({ "sheet_id": "res_corr", "correlation_all_pairs": true }),
                "correlation_all_pairs",
            ),
            (
                "D8a-3 dead correlation_heatmap on Correlation",
                "analysis.updateParams",
                json!({ "sheet_id": "res_corr", "correlation_heatmap": true }),
                "correlation_heatmap",
            ),
            (
                "D8a-4 table.importXlsx has_header=true header_rows=0",
                "table.importXlsx",
                json!({ "bytes": [0], "has_header": true, "header_rows": 0 }),
                "header_rows",
            ),
        ],
    );
}

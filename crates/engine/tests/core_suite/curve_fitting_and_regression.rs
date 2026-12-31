#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! End-to-end curve fitting, nonlinear regression, weighting, ROUT, spline/LOWESS, logistic, and model comparison tests.

use crate::prelude::*;
use curvebook_chart::{ChartScene, ScenePrimitive, compile_graph};
use curvebook_fit::{
    DataPoint, DatasetSeries, HookContext, InferenceAvailability, ModelComparisonOutcome, ModelComparisonResult, NonlinearFitResult, SolverConfig,
    compare_models_checked, execute_analysis, fit_nonlinear, get_builtin_model,
};
use curvebook_stats::run_analysis as execute_stats_analysis;
use curvebook_testkit::metrics::assert_approx_eq;
use curvebook_transform::{AucOptions, CurveSheetOp, DerivativeOrder, apply_curve_calculus_to_sheet, compute_sheet_auc, evaluate_formula_for_sheet};

use crate::common::{
    approx_eq, assert_bad_input, assert_bad_inputs, assert_report_contains, ds, err_cmd, gs, mv_sheet, ok_cmd, rs, run_wire_as_typed, scalar,
    session_with, xy_rep_sheet, xy_sheet,
};

fn build_binary_xy_session() -> Session {
    let data = [
        (0.5, Some(0.0)),
        (1.0, Some(0.0)),
        (1.5, Some(0.0)),
        (2.0, Some(1.0)),
        (2.5, Some(0.0)),
        (3.0, Some(1.0)),
        (3.5, Some(0.0)),
        (4.0, Some(1.0)),
        (4.5, Some(1.0)),
        (5.0, Some(1.0)),
        (5.5, Some(1.0)),
        (6.0, Some(1.0)),
        (2.2, None),
        (4.8, None),
    ];
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, data.len()).unwrap();
    for (r, (x, y)) in data.into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = y.map_or_else(Cell::empty, Cell::number);
    }
    session_with("R18.6 Engine Test", vec![DataSheet::new("xy-1", "Dose Response", TableArchetype::Xy(xy)).unwrap()])
}

fn build_seeded_4pl_session() -> Session {
    let mut session = Session::new();
    let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0];
    let mut x_cells: Vec<Value> = xs.iter().enumerate().map(|(r, &x)| json!({ "row": r, "value": x })).collect();
    let mut y_cells: Vec<Value> = xs
        .iter()
        .enumerate()
        .map(|(r, &x)| {
            let mut y = model.eval(&[x], &[10.0, 100.0, -6.5, 1.0], 0).unwrap() + if r % 2 == 0 { 0.25 } else { -0.25 };
            if r == 5 {
                y += 300.0;
            }
            json!({ "row": r, "col": 0, "subcol": 0, "value": y })
        })
        .collect();
    y_cells.push(json!({ "row": 12, "col": 0, "subcol": 0, "value": 55.0 }));
    x_cells.push(json!({ "row": 13, "value": -6.5 }));
    run_wire_as_typed(
        &mut session,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "xy-dose", "title": "Dose Response", "kind": "xy", "rows": 14, "cols": 1, "replicates": 1, "auto_graph": false }),
            ),
            ("table.setXCells", json!({ "sheet_id": "xy-dose", "edits": x_cells })),
            ("table.setCells", json!({ "sheet_id": "xy-dose", "edits": y_cells })),
        ],
    );
    session
}

// ---------------------------------------------------------------------------
// Weighting, ROUT, multi-response MV, identifiability, & dual interpolation
// ---------------------------------------------------------------------------

#[test]
fn r18_1_engine_commands_cleaned_data_chaining_and_methods_report() {
    let jitter = [0.1, -0.1, 0.05, -0.08, 0.12, -0.05, 0.07, -0.09, 0.06, -0.04, 0.08, -0.07, 0.03, 40.0];
    let xs: Vec<f64> = (1..=14).map(f64::from).collect();
    let ys: Vec<f64> = xs.iter().zip(jitter).map(|(&x, e)| 2.0 * x + 5.0 + e).collect();
    let mut session = session_with("R18.1 E2E", vec![xy_sheet("xy1", "ROUT Decay", "", &xs, &[("", &ys)])]);

    run_wire_as_typed(
        &mut session,
        &[
            (
                "analysis.run",
                json!({ "sheet_id": "nl1", "source_sheet_id": "xy1", "kind": "straight_line", "method": "rout", "fdr_q_percent": 1.0, "weighting": "1/y2", "weighting_source": "PredictedY", "outlier_handling": "Eliminate", "emit_cleaned_data_tab": true, "replicate_fit_mode": "RowMeansOnly", "convergence_strictness": "Medium", "profile_likelihood_ci": false }),
            ),
            (
                "analysis.run",
                json!({ "sheet_id": "nl_downstream", "source_sheet_id": "nl1", "kind": "straight_line", "profile_likelihood_ci": false }),
            ),
        ],
    );
    let rs1 = rs(&session, "nl1");
    assert_eq!(rs1.status, ResultStatus::UpToDate);
    assert!(rs1.tabs.iter().any(|t| t.id == "cleaned_data" && t.title == "Cleaned Data") && rs1.analyzable_data.is_some());
    assert!(
        matches!(&rs1.analysis.kind, AnalysisKind::NonlinearRegression(nl) if nl.weighting == WeightingScheme::RelativeSquare && nl.weighting_source == WeightingSource::PredictedY && nl.outlier_handling == OutlierHandling::Eliminate && nl.emit_cleaned_data_tab && nl.replicate_fit_mode == ReplicateFitMode::RowMeansOnly && nl.convergence_strictness == ConvergenceStrictness::Medium)
    );

    let rs_down = rs(&session, "nl_downstream");
    assert!(rs_down.status == ResultStatus::UpToDate && (rs_down.lookup_scalar("Slope", Some(0)).unwrap() - 1.998_956).abs() < 1e-3);
    assert_report_contains(session.document(), "nl1", ReportFormat::PlainText, &["1 / Y_curve^2", "Medium", "row means", "Cleaned Data"], &[]);

    ok_cmd(
        &mut session,
        "analysis.updateParams",
        json!({ "sheet_id": "nl1", "outlier_handling": "IdentifyAndCountOnly", "convergence_strictness": "Quick" }),
    );
    let rs_upd = rs(&session, "nl1");
    assert_eq!(
        (&rs_upd.status, rs_upd.eliminated_outliers.is_empty(), rs_upd.lookup_scalar("ROUT outliers", None)),
        (&ResultStatus::UpToDate, true, Some(1.0))
    );
}

#[test]
fn r18_1_engine_multivar_multi_response_mv_y_columns() {
    let groups: Vec<Cell> = (0..6).map(|_| Cell::text("A")).chain((0..6).map(|_| Cell::text("B"))).collect();
    let xs: Vec<Cell> = (1..=6).chain(1..=6).map(|i| Cell::number(f64::from(i))).collect();
    let ra: Vec<Cell> =
        (1..=6).map(|i| Cell::number(1.0 + 2.0 * f64::from(i))).chain((1..=6).map(|i| Cell::number(3.0 + 4.0 * f64::from(i)))).collect();
    let rb: Vec<Cell> =
        (1..=6).map(|i| Cell::number(10.0 - 0.5 * f64::from(i))).chain((1..=6).map(|i| Cell::number(20.0 - 1.5 * f64::from(i)))).collect();
    let mut session = session_with(
        "R18.1 MV",
        vec![mv_sheet(
            "mv1",
            "MV MultiY",
            &[],
            &[
                ("Group", Some(VariableRole::Categorical), &groups),
                ("X", Some(VariableRole::Continuous), &xs),
                ("RespA", Some(VariableRole::Continuous), &ra),
                ("RespB", Some(VariableRole::Continuous), &rb),
            ],
        )],
    );

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "nl_mv", "source_sheet_id": "mv1", "kind": "straight_line", "mv_group_columns": [0], "mv_x_columns": [1], "mv_y_columns": [2, 3], "profile_likelihood_ci": false }),
    );
    let r = rs(&session, "nl_mv");
    assert_eq!((&r.status, r.fitted_curves.len()), (&ResultStatus::UpToDate, 4));
    for (idx, exp) in [(0, 2.0), (1, 4.0), (2, -0.5), (3, -1.5)] {
        assert!((r.lookup_scalar("Slope", Some(idx)).unwrap() - exp).abs() < 1e-8);
    }
}

#[test]
fn r18_2_engine_summary_graph_flags_and_methods_report() {
    let t_kin = [0.0, 1.0, 2.0, 4.0, 8.0, 12.0, 20.0];
    let e_kin = [0.1, -0.15, 0.08, -0.12, 0.09, -0.05, 0.05];
    let mk_y =
        |conc: f64| -> Vec<f64> { t_kin.iter().zip(e_kin).map(|(&t, e)| 5.0 + 95.0 * (1.0 - (-(0.10 + 0.08 * conc) * t).exp()) + e).collect() };
    let (y1, y2, y4) = (mk_y(1.0), mk_y(2.0), mk_y(4.0));
    let mut session = session_with("R18.2 Engine Test", vec![xy_sheet("xy-kin", "Kinetics", "", &t_kin, &[("1", &y1), ("2", &y2), ("4", &y4)])]);

    let out = ok_cmd(
        &mut session,
        "fit.run",
        json!({ "sheet_id": "fit-kin", "source_sheet_id": "xy-kin", "kind": "one_phase_association", "profile_likelihood_ci": false, "identifiability_mode": "IdentifyUnstableParameters", "summary_parameter": "K", "create_summary_graph": true, "output_significant_digits": 4, "fit_flag_rules": { "min_r_squared": 0.90, "min_observations": 5 } }),
    );
    let summary_graph_id = out.payload.get("summary_graph_sheet_id").and_then(Value::as_str).unwrap();
    let graph = gs(&session, summary_graph_id);
    assert_eq!((graph.spec.kind, graph.spec.primary_source_sheet_id.as_str()), (GraphKind::Xy, "fit-kin"));

    let fit_rs = rs(&session, "fit-kin");
    assert!(fit_rs.status == ResultStatus::UpToDate && fit_rs.tabs.iter().any(|t| t.id == "nonlinear_parameter_summary"));
    let gof = fit_rs.tabs.iter().find(|t| t.id == "nonlinear_gof").unwrap();
    let flag_idx = gof.row_labels.iter().position(|l| l == "Fit quality flag").unwrap();
    assert_eq!(gof.rows[flag_idx][0], ResultCell::Text("Pass".into()));
    assert_report_contains(
        session.document(),
        "fit-kin",
        ReportFormat::Markdown,
        &["greedy Hessian", "Parameter summary table emitted for `K`", "4 significant digits"],
        &[],
    );

    let mut s_up = session_with(
        "Summary Update",
        vec![xy_sheet(
            "xy-1",
            "Assay",
            "X",
            &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0],
            &[("C1", &[2.0, 5.0, 20.0, 52.0, 82.0, 95.0, 99.0]), ("C2", &[1.0, 3.0, 10.0, 30.0, 68.0, 90.0, 98.0])],
        )],
    );
    let f0 = ok_cmd(
        &mut s_up,
        "fit.run",
        json!({ "sheet_id": "fit-1", "source_sheet_id": "xy-1", "equation_id": "log_agonist_vs_response_4pl", "create_summary_graph": false }),
    );
    assert!(f0.payload.get("summary_graph_sheet_id").is_none() && s_up.document().graph_sheets.is_empty());
    let u1 = ok_cmd(&mut s_up, "analysis.updateParams", json!({ "sheet_id": "fit-1", "summary_parameter": "LogEC50", "create_summary_graph": true }));
    let sg_id = u1.payload["summary_graph_sheet_id"].as_str().unwrap();
    assert_eq!((s_up.document().graph_sheets.len(), gs(&s_up, sg_id).spec.primary_source_sheet_id.as_str()), (1, "fit-1"));
    let u2 = ok_cmd(&mut s_up, "analysis.updateParams", json!({ "sheet_id": "fit-1", "confidence_percent": 90.0 }));
    assert!(u2.payload.get("summary_graph_sheet_id").is_none() && s_up.document().graph_sheets.len() == 1);
}

#[test]
fn r18_2_engine_dual_interpolation_chains_into_antilog_transform() {
    let mut sheet =
        DataSheet::new("xy-std", "Standard Curve", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(2), 1, 6).unwrap())).unwrap();
    for r in 0..5 {
        let x = r as f64;
        sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(3.0 + 2.0 * x - 0.25)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 1), Cell::number(3.0 + 2.0 * x + 0.25)).unwrap();
    }
    sheet.set_cell(CellCoord::new(5, 0, 0), Cell::number(6.0)).unwrap();
    sheet.set_cell(CellCoord::new(5, 0, 1), Cell::number(8.0)).unwrap();

    let mut session = session_with("R18.2 Antilog Chain", vec![sheet]);
    run_wire_as_typed(
        &mut session,
        &[
            (
                "fit.run",
                json!({ "sheet_id": "fit-std", "source_sheet_id": "xy-std", "kind": "straight_line", "profile_likelihood_ci": false, "interpolate_unknowns": true }),
            ),
            ("transform.run", json!({ "sheet_id": "antilog-std", "source_sheet_id": "fit-std", "kind": "math", "x_transform": "Exp10" })),
        ],
    );
    let transformed_rs = rs(&session, "antilog-std");
    assert_eq!(transformed_rs.status, ResultStatus::UpToDate);
    let TableArchetype::Xy(out_xy) = &transformed_rs.analyzable_data.as_ref().unwrap().archetype else { panic!("expected XyTable") };
    let (est, lo, hi) =
        (out_xy.x_cells[0][0].active_number().unwrap(), out_xy.x_cells[0][1].active_number().unwrap(), out_xy.x_cells[0][2].active_number().unwrap());
    // Row 0 = Mean X (10^2 = 100.0, exact Fieller band-inversion CI = [79.033793, 126.528155])
    assert!((est - 100.0).abs() < 1e-6 && (lo - 79.033_793_211_633).abs() < 5e-2 && (hi - 126.528_154_522_743).abs() < 5e-2);
}

// ---------------------------------------------------------------------------
// Simple logistic, spline/LOWESS, & robust/ROUT regression
// ---------------------------------------------------------------------------

#[test]
fn engine_runs_simple_logistic_updates_params_recomputes_and_emits_methods_report() {
    let mut session = build_binary_xy_session();
    ok_cmd(
        &mut session,
        "stats.run",
        json!({ "sheet_id": "res-sl", "source_sheet_id": "xy-1", "kind": "simple_logistic", "emit_row_classification": true, "confidence_bands": true, "classification_cutoff": 0.5, "plot_x_min": 0.0, "plot_x_max": 7.0, "plot_segments": 70 }),
    );
    let res = rs(&session, "res-sl");
    assert_eq!((&res.status, res.tabs.len(), res.fitted_curves.len()), (&ResultStatus::UpToDate, 4, 2));
    assert!(matches!(res.analysis.kind, AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec { emit_row_classification: true, .. })));
    assert_eq!(res.fitted_curves.iter().find(|c| c.equation_id == "simple_logistic").unwrap().points.len(), 71);
    assert!(!res.fitted_curves.iter().find(|c| c.equation_id == "ROC").unwrap().points.is_empty());

    let beta1_before = scalar(&session, "res-sl", "Beta1");
    assert!(beta1_before > 0.0);
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-sl", "emit_row_classification": false, "classification_cutoff": 0.6 }));
    assert!(
        rs(&session, "res-sl").status == ResultStatus::UpToDate
            && rs(&session, "res-sl").tabs.len() == 3
            && rs(&session, "res-sl").tabs.iter().all(|t| t.title != "Row Classification")
    );

    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "xy-1", "row": 3, "col": 0, "subcol": 0, "value": 0.0 }));
    assert!(rs(&session, "res-sl").status == ResultStatus::UpToDate && (scalar(&session, "res-sl", "Beta1") - beta1_before).abs() > 1e-4);
    assert_report_contains(session.document(), "res-sl", ReportFormat::Markdown, &["simple binary logistic regression", "Tjur's R^2"], &[]);
}

#[test]
fn engine_rejects_invalid_simple_logistic_cutoff() {
    let mut session = build_binary_xy_session();
    assert!(
        err_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "xy-1", "kind": "simple_logistic", "classification_cutoff": 1.5 }))
            .message()
            .contains("classification_cutoff")
    );
}

#[test]
fn engine_runs_all_five_spline_lowess_methods_reactively_and_renders_chart_overlay() {
    let mut table = XyTable::new(SubcolumnMode::Single, 1, 8).unwrap();
    table.data_sets[0].title = "Signal".into();
    for (r, &(x, y)) in [(0.0, 0.0), (1.0, 1.0), (2.0, 4.0), (3.0, 9.0), (4.0, 16.0), (5.0, 25.0)].iter().enumerate() {
        table.x_cells[r][0] = Cell::number(x);
        table.data_sets[0].cells[r][0] = Cell::number(y);
    }
    table.x_cells[6][0] = Cell::number(2.5);
    table.data_sets[0].cells[7][0] = Cell::number(9.0);
    let mut session = session_with("R18.7 Spline/LOWESS", vec![DataSheet::new("xy-1", "Standard Curve", TableArchetype::Xy(table)).unwrap()]);

    let out = ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "source_sheet_id": "xy-1", "sheet_id": "res-spline", "kind": "fit_spline_lowess", "segment_count": 120, "emit_curve_coordinates_tab": true, "interpolate_unknowns": true }),
    );
    assert_eq!(out.payload["fitted_curves_count"], 1);
    let res = rs(&session, "res-spline");
    assert_eq!((&res.status, res.fitted_curves[0].points.len()), (&ResultStatus::UpToDate, 120));
    assert!(
        res.tabs.iter().any(|t| t.kind == ResultTabKind::CurveCoordinates) && res.tabs.iter().any(|t| t.kind == ResultTabKind::InterpolatedUnknowns)
    );
    let y_mid_before = res.fitted_curves[0].points[60].y;

    ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "xy-1", "row": 3, "col": 0, "subcol": 0, "value": 15.0 }));
    assert!(
        rs(&session, "res-spline").status == ResultStatus::UpToDate
            && (rs(&session, "res-spline").fitted_curves[0].points[60].y - y_mid_before).abs() > 1.0
    );

    for (method, expected_eq) in
        [("AkimaSubspline", "akima_subspline"), ("SmoothingSpline", "smoothing_spline"), ("Lowess", "lowess"), ("PointToPoint", "point_to_point")]
    {
        ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-spline", "method": method }));
        assert_eq!(
            (&rs(&session, "res-spline").status, rs(&session, "res-spline").fitted_curves[0].equation_id.as_str()),
            (&ResultStatus::UpToDate, expected_eq)
        );
    }
    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        assert!(!generate_methods_report(session.document(), &"res-spline".into(), fmt).unwrap().is_empty());
    }
    run_wire_as_typed(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-spline", "data_sheet_id": "xy-1", "kind": "xy", "title": "Spline Graph" })),
            (
                "graph.setRegressionOverlay",
                json!({ "sheet_id": "g-spline", "series_index": 0, "result_sheet_id": "res-spline", "show_confidence_band": false, "show_prediction_band": false }),
            ),
        ],
    );
    let scene = compile_graph(gs(&session, "g-spline"), session.document()).unwrap();
    assert!(!scene.primitives.is_empty() && scene.warnings.iter().all(|w| w.code != "missing_fitted_curve" && w.code != "failed_regression_result"));
}

#[test]
fn r45_versioned_serde_roundtrip_and_legacy_compatibility() {
    let (model, alt_model) = (get_builtin_model("log_agonist_vs_response_4pl").unwrap(), get_builtin_model("log_agonist_vs_response_3pl").unwrap());
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0];
    let ys: Vec<f64> = xs.iter().map(|&x| model.eval(&[x], &[10.0, 100.0, -6.5, 1.0], 0).unwrap()).collect();
    let data = vec![DatasetSeries {
        data_set_index: 0,
        label: "Dose".into(),
        points: xs.iter().zip(ys.iter()).enumerate().map(|(row, (&x, &y))| DataPoint { row, ..DataPoint::xy(x, y) }).collect(),
        unknowns_y: vec![(11, 55.0).into()],
        unknowns_x: vec![(12, -6.5)],
        is_pre_summarized: false,
        column_title_value: None,
    }];

    let robust_cfg = SolverConfig {
        method: FitMethod::RobustCauchy,
        compute_bands: true,
        compute_prediction_bands: true,
        interpolate_unknowns: true,
        curve_overlay_segments: 16,
        ..Default::default()
    };
    let robust_fit = fit_nonlinear(model.as_ref(), &data, &HookContext::default(), &robust_cfg).unwrap();
    let rt: NonlinearFitResult = serde_json::from_str(&serde_json::to_string(&robust_fit).unwrap()).unwrap();
    assert_eq!(
        (rt.fit_method, rt.inference_availability, rt.rsdr),
        (FitMethod::RobustCauchy, InferenceAvailability::NotApplicableInRobustMode, robust_fit.rsdr)
    );
    assert!(rt.parameters.iter().all(|p| p.se_option().is_none() && p.ci_bounds_option().is_none() && !p.se.is_finite()));
    assert!(rt.interpolated_x[0].ci_bounds_option().is_none() && rt.interpolated_x[0].output_estimate.is_finite());

    let comp = compare_models_checked(
        &robust_fit,
        alt_model.as_ref(),
        &data,
        &HookContext::default(),
        &robust_cfg,
        &ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "log_agonist_vs_response_3pl".into() },
    )
    .unwrap();
    let comp_rt: ModelComparisonResult = serde_json::from_str(&serde_json::to_string(&comp).unwrap()).unwrap();
    assert!(
        comp_rt.inference_availability == InferenceAvailability::NotApplicableInRobustMode
            && !comp_rt.is_applicable()
            && matches!(comp_rt.outcome, ModelComparisonOutcome::NotApplicableInRobustMode { .. })
    );

    // Add tiny deterministic measurement noise for the legacy LS-with-SE serde roundtrip check
    // (noiseless exact fits intentionally omit SEs under R39.30).
    let ls_data = vec![DatasetSeries {
        data_set_index: 0,
        label: "Dose".into(),
        points: xs
            .iter()
            .zip(ys.iter())
            .enumerate()
            .map(|(row, (&x, &y))| {
                let jitter = if row % 2 == 0 { 0.15 } else { -0.15 };
                DataPoint { row, ..DataPoint::xy(x, y + jitter) }
            })
            .collect(),
        unknowns_y: vec![(11, 55.0).into()],
        unknowns_x: vec![(12, -6.5)],
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let ls_fit = fit_nonlinear(model.as_ref(), &ls_data, &HookContext::default(), &SolverConfig::default()).unwrap();
    let mut ls_val = serde_json::to_value(&ls_fit).unwrap();
    let obj = ls_val.as_object_mut().unwrap();
    for k in ["fit_method", "inference_availability", "rsdr"] {
        obj.remove(k);
    }
    for (arr_key, field) in [("parameters", "inference_availability"), ("interpolated_x", "inference_availability"), ("datasets", "rsdr")] {
        if let Some(items) = obj.get_mut(arr_key).and_then(Value::as_array_mut) {
            for item in items {
                item.as_object_mut().unwrap().remove(field);
            }
        }
    }
    let legacy: NonlinearFitResult = serde_json::from_value(ls_val).unwrap();
    assert_eq!((legacy.fit_method, legacy.inference_availability, legacy.rsdr), (FitMethod::LeastSquares, InferenceAvailability::Available, None));
    assert!(legacy.parameters.iter().all(|p| p.se_option().is_some()));
}

#[test]
fn r45_engine_session_exports_and_methods_report_for_robust_and_rout() {
    let mut session = build_seeded_4pl_session();
    let robust_out = ok_cmd(
        &mut session,
        "fit.run",
        json!({ "sheet_id": "fit-robust", "source_sheet_id": "xy-dose", "kind": "4pl", "method": "robust", "confidence_bands": true, "prediction_bands": true, "emit_covariance_tab": true, "emit_residuals_tab": true, "interpolate_unknowns": true, "replicates_lack_of_fit_test": true, "comparison": { "method": "f_test", "alternative_equation_id": "log_agonist_vs_response_3pl" } }),
    );
    assert!(
        robust_out.payload["inference_availability"] == "NotApplicableInRobustMode"
            && robust_out.payload["scalars"]["RSDR"]["value"].as_f64().is_some_and(f64::is_finite)
            && (robust_out.payload["scalars"]["LogEC50"]["value"].as_f64().unwrap() + 6.5).abs() < 0.1
    );

    let json_text = ok_cmd(&mut session, "analysis.exportJson", json!({ "sheet_id": "fit-robust" })).payload["json"].as_str().unwrap().to_owned();
    let csv_text = ok_cmd(&mut session, "analysis.exportCsv", json!({ "sheet_id": "fit-robust" })).payload["csv"].as_str().unwrap().to_owned();
    let report = ok_cmd(&mut session, "result.generateReport", json!({ "result_sheet_id": "fit-robust", "format": "markdown" })).payload["report"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        json_text.contains("\"Not applicable\"")
            && json_text.contains("NotApplicableInRobustMode")
            && csv_text.contains("Not applicable")
            && csv_text.contains("RSDR")
    );
    assert!(
        report.contains("NotApplicableInRobustMode")
            && report.contains("not applicable")
            && !report.contains("profile-likelihood confidence intervals were computed")
    );

    let rout_out = ok_cmd(
        &mut session,
        "fit.run",
        json!({ "sheet_id": "fit-rout", "source_sheet_id": "xy-dose", "kind": "4pl", "method": "rout", "confidence_bands": true, "prediction_bands": true, "emit_covariance_tab": true, "interpolate_unknowns": true, "comparison": { "method": "f_test", "alternative_equation_id": "log_agonist_vs_response_3pl" } }),
    );
    assert!(rout_out.payload.get("inference_availability").is_none() && rout_out.payload["scalars"].get("RSDR").is_none());
    let res_rout = rs(&session, "fit-rout");
    assert!(res_rout.tabs.iter().any(|t| t.id == "nonlinear_covariance"));
    let interp = res_rout.tabs.iter().find(|t| t.id == "nonlinear_interpolated").unwrap();
    assert!(interp.rows.iter().all(|row| matches!(row[2], ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) })));
}

#[test]
fn r45_chart_xy_suppresses_robust_bands_even_on_tampered_overlay_and_keeps_rout_bands() {
    let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0];
    let mut ys: Vec<f64> =
        xs.iter().enumerate().map(|(i, &x)| model.eval(&[x], &[10.0, 100.0, -6.5, 1.0], 0).unwrap() + if i % 2 == 0 { 0.2 } else { -0.2 }).collect();
    ys[2] += 250.0;
    let sheet = xy_sheet("d-chart", "Assay", "X", &xs, &[("Y", &ys)]);

    let mk_fit = |id: &str, method: FitMethod| {
        let nl = NonlinearFitSpec {
            method,
            confidence_bands: true,
            prediction_bands: true,
            weighting: WeightingScheme::None,
            ..NonlinearFitSpec::new("log_agonist_vs_response_4pl")
        };
        execute_analysis(&AnalysisSpec::new(id, "d-chart", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap(), &sheet, &HookContext::default())
            .unwrap()
    };
    let mut res_robust = mk_fit("res-robust", FitMethod::RobustCauchy);
    for pt in &mut res_robust.fitted_curves[0].points {
        (pt.ci_lower, pt.ci_upper, pt.pred_lower, pt.pred_upper) = (Some(-5_000.0), Some(5_000.0), Some(-9_000.0), Some(9_000.0));
    }

    let mut doc = ProjectDocument::new("Chart Band Suppression").unwrap();
    doc.add_data_sheet(sheet.clone()).unwrap();
    doc.add_result_sheet(res_robust).unwrap();
    doc.add_result_sheet(mk_fit("res-rout", FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 })).unwrap();

    let compile_ov = |gid: &str, rid: &str, bands: bool| {
        let mut g = GraphSheet::new_uninitialized_for_data(gid, &sheet).unwrap();
        g.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new(rid),
            sample_segments: 64,
            show_confidence_band: bands,
            show_prediction_band: bands,
            shaded_ribbon: true,
        });
        compile_graph(&g, &doc).unwrap()
    };
    let (scene_off, scene_on) = (compile_ov("g-r-off", "res-robust", false), compile_ov("g-r-on", "res-robust", true));
    assert!(
        !scene_off.warnings.iter().any(|w| w.code == "robust_bands_suppressed")
            && scene_on.warnings.iter().any(|w| w.code == "robust_bands_suppressed")
            && scene_on.primitives == scene_off.primitives
    );

    let (rout_off, rout_on) = (compile_ov("g-rout-off", "res-rout", false), compile_ov("g-rout-on", "res-rout", true));
    let count_ribbons =
        |sc: &ChartScene| sc.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(_), stroke: None, .. })).count();
    assert!(!rout_on.warnings.iter().any(|w| w.code == "robust_bands_suppressed") && count_ribbons(&rout_on) >= count_ribbons(&rout_off) + 2);
}

#[test]
fn rout_overlay_marks_the_exact_raw_replicate_and_follows_recalculation() {
    let mut session = Session::new();
    let sheet_id = SheetId::new("replicated");
    let x_cells: Vec<Value> = (0..10).map(|row| json!({"row": row, "value": f64::from(row)})).collect();
    let y_cells: Vec<Value> = (0..10)
        .flat_map(|row| {
            let base = 3.0 + 2.0 * f64::from(row);
            [
                json!({"row": row, "col": 0, "subcol": 0, "value": base - 0.2}),
                json!({"row": row, "col": 0, "subcol": 2, "value": base + if row == 5 { 50.0 } else { 0.2 }}),
            ]
        })
        .collect();
    run_wire_as_typed(
        &mut session,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": &sheet_id, "title": "Replicated calibration", "kind": "xy", "rows": 10, "cols": 1, "replicates": 3, "auto_graph": false }),
            ),
            ("table.setXCells", json!({"sheet_id": &sheet_id, "edits": x_cells})),
            ("table.setCells", json!({"sheet_id": &sheet_id, "edits": y_cells})),
            ("fit.run", json!({"sheet_id": "replicated-fit", "source_sheet_id": &sheet_id, "equation_id": "straight_line", "method": "rout"})),
        ],
    );

    let source = SourceCellId { sheet_id: sheet_id.clone(), row: 5, col: 0, subcol: 2 };
    assert_eq!(rs(&session, "replicated-fit").eliminated_outliers.as_slice(), std::slice::from_ref(&source));
    let sheet = ds(&session, "replicated");
    let TableArchetype::Xy(xy) = &sheet.archetype else { panic!("expected XY") };
    assert_eq!(xy.data_sets[0].cells[5][2].active_number(), Some(63.0));

    let mut graph = GraphSheet::new_uninitialized_for_data("rout-graph", sheet).unwrap();
    assert!(compile_graph(&graph, session.document()).unwrap().plotted_points.iter().all(|pt| !pt.value_summary.starts_with("ROUT outlier")));
    graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("replicated-fit"),
        sample_segments: 64,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let scene = compile_graph(&graph, session.document()).unwrap();
    let outliers: Vec<_> = scene.plotted_points.iter().filter(|pt| pt.value_summary.starts_with("ROUT outlier")).collect();
    assert_eq!((outliers.len(), &outliers[0].source_cell, scene.hit_test_point(outliers[0].center_pt, 0.0)), (1, &source, Some(outliers[0])));
    assert!(
        scene
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Path { fill: None, stroke: Some(st), clip: Some(_), .. } if (st.width_pt - 1.5).abs() < 1e-12))
    );

    ok_cmd(&mut session, "table.setCells", json!({"sheet_id": &sheet_id, "edits": [{"row": 5, "col": 0, "subcol": 2, "value": 13.2}]}));
    assert!(rs(&session, "replicated-fit").eliminated_outliers.is_empty());
    assert!(compile_graph(&graph, session.document()).unwrap().plotted_points.iter().all(|pt| !pt.value_summary.starts_with("ROUT outlier")));
}

// ---------------------------------------------------------------------------
// Pre-summarized parity, ROUT/GLM validation, & X summary parity
// ---------------------------------------------------------------------------

#[test]
fn r1_x2_02_mean_sd_n_regression_matches_raw_replicates() {
    let reps: [&[f64]; 5] = [&[1.0, 2.0, 3.0], &[3.0, 4.0, 6.0], &[4.0, 5.0, 7.0], &[6.0, 8.0, 9.0], &[7.0, 9.0, 10.0, 11.0, 12.0, 14.0]];
    let mut raw =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::RawReplicates(6), 1, 5).unwrap();
    let mut sum = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::MeanSdN, 1, 5).unwrap();
    for (r, v) in reps.iter().enumerate() {
        let x = (r + 1) as f64;
        raw.set_x_cell(r, Cell::number(x)).unwrap();
        sum.set_x_cell(r, Cell::number(x)).unwrap();
        for (k, &y) in v.iter().enumerate() {
            raw.data_sets[0].cells[r][k] = Cell::number(y);
        }
        let n = v.len() as f64;
        let m = v.iter().sum::<f64>() / n;
        let sd = (v.iter().map(|y| (y - m).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
        sum.data_sets[0].cells[r] = vec![Cell::number(m), Cell::number(sd), Cell::number(n)];
    }

    let mut s = session_with(
        "x2-02",
        vec![DataSheet::new("raw", "raw", TableArchetype::Xy(raw)).unwrap(), DataSheet::new("sum", "sum", TableArchetype::Xy(sum)).unwrap()],
    );
    run_wire_as_typed(
        &mut s,
        &[
            ("analysis.add", json!({"source_sheet_id": "raw", "sheet_id": "lraw", "kind": "linear"})),
            ("analysis.add", json!({"source_sheet_id": "sum", "sheet_id": "lsum", "kind": "linear"})),
        ],
    );
    for key in ["Slope", "YIntercept", "R2"] {
        assert_approx_eq(rs(&s, "lsum").lookup_scalar(key, None).unwrap(), rs(&s, "lraw").lookup_scalar(key, None).unwrap(), 1e-10, 1e-10, key);
    }
    let (raw_tab, sum_tab) = (&rs(&s, "lraw").tabs[0], &rs(&s, "lsum").tabs[0]);
    assert_eq!(sum_tab.rows.len(), raw_tab.rows.len());
    for (ri, (gr, er)) in sum_tab.rows.iter().zip(raw_tab.rows.iter()).take(9).enumerate() {
        for (ci, (g, e)) in gr.iter().zip(er.iter()).enumerate() {
            match (g, e) {
                (ResultCell::Number { value: a, .. }, ResultCell::Number { value: b, .. }) => {
                    assert_approx_eq(*a, *b, 1e-10, 1e-10, &format!("t[{ri}][{ci}]"))
                }
                (
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(a0), upper: CiBound::Finite(a1) },
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(b0), upper: CiBound::Finite(b1) },
                ) => {
                    assert_approx_eq(*a0, *b0, 1e-10, 1e-10, "lo");
                    assert_approx_eq(*a1, *b1, 1e-10, 1e-10, "hi");
                }
                _ => assert_eq!(g, e),
            }
        }
    }
}

#[test]
fn audit_80_nonlinear_rout_q_override_and_bounds() {
    let xy_dr = xy_sheet(
        "xy-dr",
        "Dose",
        "X",
        &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0, -2.0],
        &[("Y", &[10.0, 12.0, 22.0, 52.0, 84.0, 96.0, 99.0, 100.0])],
    );
    let mut session = session_with("Audit #80 ROUT Q", vec![xy_dr]);
    run_wire_as_typed(
        &mut session,
        &[
            ("fit.run", json!({ "sheet_id": "rout-5", "source_sheet_id": "xy-dr", "kind": "4pl", "method": "rout", "q_percent": 5.0 })),
            ("fit.run", json!({ "sheet_id": "rout-50", "source_sheet_id": "xy-dr", "kind": "4pl", "method": "rout", "q_percent": 50.0 })),
        ],
    );
    assert!(
        matches!(rs(&session, "rout-5").analysis.kind, AnalysisKind::NonlinearRegression(ref nl) if matches!(nl.method, FitMethod::RoutOutlierElimination { fdr_q_percent } if (fdr_q_percent - 5.0).abs() < 1e-12))
    );
    for bad_q in [0.0, -1.0, 50.1] {
        assert_bad_inputs(
            &mut session,
            &[
                ("fit.run", json!({ "source_sheet_id": "xy-dr", "kind": "4pl", "method": "rout", "q_percent": bad_q })),
                ("analysis.updateParams", json!({ "sheet_id": "rout-5", "q_percent": bad_q })),
            ],
        );
    }
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "rout-5", "q_percent": 2.5 }));
    assert!(
        matches!(rs(&session, "rout-5").analysis.kind, AnalysisKind::NonlinearRegression(ref nl) if matches!(nl.method, FitMethod::RoutOutlierElimination { fdr_q_percent } if (fdr_q_percent - 2.5).abs() < 1e-12))
    );
}

#[test]
fn audit_114_nonlinear_parameter_rules_unknown_and_duplicate_rejected() {
    let mut session =
        session_with("Audit #114", vec![xy_sheet("xy1", "Single XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y0", &[4.0, 5.0, 6.0, 7.0, 8.0])])]);
    assert_bad_inputs(
        &mut session,
        &[
            ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "4pl", "parameter_rules": [{ "name": "BogusParam", "scope": "shared" }] })),
            (
                "fit.run",
                json!({ "source_sheet_id": "xy1", "kind": "straight_line", "parameter_rules": [{ "name": "Slope", "scope": "constant", "value": 1.0 }, { "name": "slope", "scope": "local" }] }),
            ),
            (
                "fit.run",
                json!({ "source_sheet_id": "xy1", "equation_id": "custom_line", "custom_dsl": "y = a * x + b", "parameter_rules": [{ "name": "c", "scope": "constant", "value": 0.0 }] }),
            ),
        ],
    );
    ok_cmd(
        &mut session,
        "fit.run",
        json!({ "sheet_id": "fit-dsl", "source_sheet_id": "xy1", "equation_id": "custom_line", "custom_dsl": "y = a * x + b", "parameter_rules": [{ "name": "a", "scope": "constant", "value": 1.0 }] }),
    );
    assert_bad_input(
        &mut session,
        "analysis.updateParams",
        json!({ "sheet_id": "fit-dsl", "parameter_rules": [{ "name": "missing", "scope": "local" }] }),
    );
}

#[test]
fn audit_120_xy_glm_raw_replicates_uses_all_replicates_and_rejects_presummarized() {
    let xy_rep = xy_rep_sheet(
        "xy-rep",
        "XY RawReplicates",
        "X",
        &[1.0, 2.0, 3.0, 4.0, 5.0],
        &[
            ("Control", &[&[1.0, 1.2], &[2.0, 2.2], &[3.0, 3.2], &[4.0, 4.2], &[5.0, 5.2]]),
            ("Extreme", &[&[10.0, 9000.0], &[11.0, 9001.0], &[12.0, 9002.0], &[13.0, 9003.0], &[14.0, 9004.0]]),
        ],
    );
    let mut xy_sum = XyTable::new(SubcolumnMode::MeanSdN, 1, 5).unwrap();
    for r in 0..5 {
        xy_sum.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy_sum.data_sets[0].cells[r] = vec![Cell::number(10.0 + (r as f64)), Cell::number(1.0), Cell::number(3.0)];
    }
    let mut session = session_with("Audit #120", vec![xy_rep, DataSheet::new("xy-sum", "XY Summary", TableArchetype::Xy(xy_sum)).unwrap()]);

    ok_cmd(
        &mut session,
        "stats.run",
        json!({ "sheet_id": "glm-rep", "source_sheet_id": "xy-rep", "kind": "linear_glm", "predictor_columns": [0], "response_column": 1 }),
    );
    let res = rs(&session, "glm-rep");
    assert_eq!(res.status, ResultStatus::UpToDate);
    let ResultCell::Number { value: intercept, .. } = res.tabs[0].rows[0][0] else { panic!("expected numeric Intercept") };
    assert!(intercept > 4000.0 && res.tabs.iter().find(|t| t.row_labels.iter().any(|l| l.contains("rep 2"))).unwrap().row_labels.len() == 10);
    assert_bad_input(
        &mut session,
        "stats.run",
        json!({ "source_sheet_id": "xy-sum", "kind": "linear_glm", "predictor_columns": [0], "response_column": 0 }),
    );
}

#[test]
fn fa_x2_03_parametric_unknown_y_rows_interpolate_without_sd_n_or_with_zero_mean_cv() {
    let spec = AnalysisSpec::new(
        "fit-unk",
        "xy-unk",
        AnalysisKind::LinearRegression(LinearRegressionSpec { interpolate_unknowns: true, ..Default::default() }),
    )
    .unwrap();
    for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN] {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, mode, 1, 6).unwrap();
        for (r, x) in [0.0, 1.0, 2.0, 3.0].into_iter().enumerate() {
            xy.set_x_cell(r, Cell::number(x)).unwrap();
            xy.data_sets[0].cells[r] = vec![Cell::number(2.0 * x + 10.0), Cell::number(1.5), Cell::number(3.0)];
        }
        xy.data_sets[0].cells[4] = vec![Cell::number(14.0), Cell::empty(), Cell::empty()];
        xy.data_sets[0].cells[5] = vec![Cell::number(0.0), Cell::empty(), Cell::empty()];

        let res = execute_analysis(
            &spec,
            &DataSheet::new("xy-unk", "Parametric Unknowns", TableArchetype::Xy(xy.clone())).unwrap(),
            &HookContext::default(),
        )
        .unwrap();
        assert_eq!(res.status, ResultStatus::UpToDate);
        let tab = res.tabs.iter().find(|t| t.kind == ResultTabKind::InterpolatedUnknowns).unwrap();
        let xs_out: Vec<f64> = tab
            .rows
            .iter()
            .map(|r| match r[1] {
                ResultCell::Number { value, .. } => value,
                _ => panic!("expected numeric"),
            })
            .collect();
        assert_eq!(xs_out.len(), 2);
        approx_eq(xs_out[0], 2.0, 1e-6, "Y=14");
        approx_eq(xs_out[1], -5.0, 1e-6, "Y=0");

        let mut bad_cal = xy;
        bad_cal.data_sets[0].cells[3] = vec![Cell::number(16.0), Cell::empty(), Cell::empty()];
        assert!(
            execute_analysis(&spec, &DataSheet::new("xy-bad-cal", "Bad", TableArchetype::Xy(bad_cal)).unwrap(), &HookContext::default()).is_err()
        );
    }
}

#[test]
fn fa_x2_04_x_summary_at_parity_across_doc_transform_stats_and_fit() {
    let mut xy_reps =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(3) }, SubcolumnMode::Single, 1, 5).unwrap();
    xy_reps.x_cells[0] = vec![Cell::number(1.0), Cell::excluded_number(3.0), Cell::number(5.0)];
    xy_reps.x_cells[1] = vec![Cell::number(5.0), Cell::number(7.0), Cell::number(9.0)];
    xy_reps.x_cells[2] = vec![Cell::number(10.0), Cell::number(12.0), Cell::number(14.0)];
    xy_reps.x_cells[3][0] = Cell::excluded_number(2.0);
    xy_reps.x_cells[4][0] = Cell::number(f64::MAX);
    xy_reps.x_cells[4][1] = Cell::number(f64::MAX);
    assert_eq!(
        (
            xy_reps.x_summary_at(0).unwrap(),
            xy_reps.x_summary_at(1).unwrap(),
            xy_reps.x_summary_at(2).unwrap(),
            xy_reps.x_summary_at(3).unwrap(),
            xy_reps.x_summary_at(4).unwrap(),
            xy_reps.x_summary_at(99).unwrap()
        ),
        (Some(3.0), Some(7.0), Some(12.0), None, Some(f64::MAX), None)
    );

    let mut xy_cv = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanCvN }, SubcolumnMode::Single, 1, 2).unwrap();
    xy_cv.x_cells[0] = vec![Cell::number(10.0), Cell::number(5.0), Cell::number(4.0)];
    xy_cv.x_cells[1] = vec![Cell::number(0.0), Cell::number(5.0), Cell::number(4.0)];
    xy_cv.data_sets[0].cells[0][0] = Cell::number(20.0);
    xy_cv.data_sets[0].cells[1][0] = Cell::number(30.0);
    assert!(xy_cv.x_summary_at(0).unwrap() == Some(10.0) && matches!(xy_cv.x_summary_at(1), Err(SummaryPointError::MissingSpread)));

    let mut xy_rep =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(3) }, SubcolumnMode::Single, 1, 4).unwrap();
    for (r, (xs, y)) in
        [([1.0, 3.0, 5.0], 6.0), ([4.0, 6.0, 8.0], 12.0), ([7.0, 9.0, 11.0], 18.0), ([10.0, 12.0, 14.0], 24.0)].into_iter().enumerate()
    {
        xy_rep.x_cells[r] = xs.into_iter().map(Cell::number).collect();
        xy_rep.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds_rep = DataSheet::new("ds-xrep", "RepX", TableArchetype::Xy(xy_rep)).unwrap();
    let ds_sgl = xy_sheet("ds-xsingle", "SingleX", "X", &[3.0, 6.0, 9.0, 12.0], &[("A", &[6.0, 12.0, 18.0, 24.0])]);

    let fit_rep = execute_analysis(
        &AnalysisSpec::new("f-rep", "ds-xrep", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap(),
        &ds_rep,
        &HookContext::default(),
    )
    .unwrap();
    let fit_sgl = execute_analysis(
        &AnalysisSpec::new("f-sgl", "ds-xsingle", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap(),
        &ds_sgl,
        &HookContext::default(),
    )
    .unwrap();
    approx_eq(fit_rep.lookup_scalar("Slope", Some(0)).unwrap(), 2.0, 1e-12, "slope");
    approx_eq(fit_rep.lookup_scalar("YIntercept", Some(0)).unwrap(), fit_sgl.lookup_scalar("YIntercept", Some(0)).unwrap(), 1e-12, "intercept");
    approx_eq(
        compute_sheet_auc(&ds_rep, 0, &AucOptions::default()).unwrap().net_area,
        compute_sheet_auc(&ds_sgl, 0, &AucOptions::default()).unwrap().net_area,
        1e-12,
        "auc",
    );
    assert_eq!(
        apply_curve_calculus_to_sheet(&ds_rep, CurveSheetOp::Integrate { baseline: 0.0 }).unwrap().archetype,
        apply_curve_calculus_to_sheet(&ds_sgl, CurveSheetOp::Integrate { baseline: 0.0 }).unwrap().archetype
    );
    approx_eq(
        apply_curve_calculus_to_sheet(&ds_rep, CurveSheetOp::Differentiate(DerivativeOrder::First))
            .unwrap()
            .cell(CellCoord::new(0, 0, 0))
            .unwrap()
            .active_number()
            .unwrap(),
        2.0,
        1e-12,
        "deriv",
    );
    assert_eq!(
        evaluate_formula_for_sheet("= x * 2", &ds_rep, None).unwrap().iter().filter_map(|v| v.as_finite_f64()).collect::<Vec<_>>(),
        vec![6.0, 12.0, 18.0, 24.0]
    );

    let desc_rep =
        execute_stats_analysis(&ds_rep, &AnalysisSpec::new("d-rep", "ds-xrep", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap())
            .unwrap();
    let desc_sgl = execute_stats_analysis(
        &ds_sgl,
        &AnalysisSpec::new("d-sgl", "ds-xsingle", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap(),
    )
    .unwrap();
    approx_eq(
        desc_rep.lookup_scalar("Trapezoidal AUC", Some(0)).unwrap(),
        desc_sgl.lookup_scalar("Trapezoidal AUC", Some(0)).unwrap(),
        1e-12,
        "stats auc",
    );

    let ds_bad = DataSheet::new("ds-bad-cv", "BadCvX", TableArchetype::Xy(xy_cv)).unwrap();
    assert!(
        execute_analysis(
            &AnalysisSpec::new("f-bad", "ds-bad-cv", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap(),
            &ds_bad,
            &HookContext::default()
        )
        .is_err()
    );
    assert!(compute_sheet_auc(&ds_bad, 0, &AucOptions::default()).is_err() && evaluate_formula_for_sheet("= x * 2", &ds_bad, None).is_err());
    assert!(
        execute_stats_analysis(
            &ds_bad,
            &AnalysisSpec::new("d-bad", "ds-bad-cv", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()
        )
        .is_err()
    );
}

#[test]
fn nonlinear_methods_report_separates_fixed_parameters_from_bounds() {
    use curvebook_doc::{ConstantValue, HookSource, InfoSheet, ParameterRule, ParameterScope, ProjectDocument, ResultSheet, ResultStatus, SheetId};
    use curvebook_engine::methods_report::{ReportFormat, ReportScope, generate_methods_report_with_scope};

    let mut doc = ProjectDocument::new("FixedVsBounded").unwrap();
    let mut info = InfoSheet::new_preseeded("info-1", "Assay Info").unwrap();
    info.set_constant("MaxResp", ConstantValue::Number(100.0), None).unwrap();
    info.linked_data_sheets.push(SheetId::new("xy-1"));
    doc.add_info_sheet(info).unwrap();

    let mut xy = DataSheet::new("xy-1", "DoseResp", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(1), 2, 4).unwrap())).unwrap();
    xy.info_sheet_id = Some(SheetId::new("info-1"));
    doc.add_data_sheet(xy).unwrap();

    // Case 1: Fixed a priori (Constant with stray ignored bounds, HookedConstant, PerDatasetConstant with bounds on remaining datasets)
    // alongside box-constrained Local/SharedGlobal estimation.
    let mut mixed = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    mixed.parameter_rules = vec![
        ParameterRule {
            name: String::from("Bottom"),
            scope: ParameterScope::Constant(0.0),
            initial_override: Some(1.0),
            lower_bound: Some(-5.0),
            upper_bound: Some(5.0),
        },
        ParameterRule {
            name: String::from("Top"),
            scope: ParameterScope::HookedConstant(HookSource::InfoConstant {
                info_sheet_id: Some(SheetId::new("info-1")),
                constant_name: String::from("MaxResp"),
            }),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        },
        ParameterRule {
            name: String::from("LogEC50"),
            scope: ParameterScope::PerDatasetConstant(vec![(0, -6.0)]),
            initial_override: None,
            lower_bound: Some(-9.0),
            upper_bound: Some(-3.0),
        },
        ParameterRule {
            name: String::from("HillSlope"),
            scope: ParameterScope::SharedGlobal,
            initial_override: None,
            lower_bound: Some(0.2),
            upper_bound: Some(5.0),
        },
    ];
    let mut mixed_res =
        ResultSheet::new(AnalysisSpec::new("res-mixed", "xy-1", AnalysisKind::NonlinearRegression(Box::new(mixed))).unwrap()).unwrap();
    mixed_res.status = ResultStatus::UpToDate;
    doc.add_result_sheet(mixed_res).unwrap();

    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        let manuscript = generate_methods_report_with_scope(&doc, &SheetId::new("res-mixed"), fmt, ReportScope::Methods).unwrap();
        let full = generate_methods_report_with_scope(&doc, &SheetId::new("res-mixed"), fmt, ReportScope::FullReport).unwrap();
        for text in [&manuscript, &full] {
            assert!(!text.contains("Parameter constraints and"), "legacy conflated heading remained:\n{text}");
            assert!(text.contains("Fixed parameters (a priori)"), "missing fixed parameters section:\n{text}");
            assert!(text.contains("Box-constrained parameter estimation"), "missing bounded estimation section:\n{text}");
            assert!(!text.contains("-5") && !text.contains("initial estimate override = 1"), "stray bounds/init on Constant leaked:\n{text}");
        }
        // Manuscript renders two distinct sentences in order: fixed first, bounded second.
        let (_, after_fixed) =
            manuscript.split_once("Fixed parameters (a priori):").unwrap_or_else(|| panic!("missing fixed sentence:\n{manuscript}"));
        let (fixed_sentence, bounded_sentence) = after_fixed
            .split_once("Box-constrained parameter estimation:")
            .unwrap_or_else(|| panic!("expected fixed sentence before bounded sentence:\n{manuscript}"));
        assert!(
            fixed_sentence.contains("Bottom fixed at 0")
                && fixed_sentence.contains("Top fixed to info constant 'MaxResp' from 'Assay Info'")
                && fixed_sentence.contains("LogEC50 fixed per dataset (A = -6)")
                && !fixed_sentence.contains("HillSlope"),
            "fixed sentence unexpected:\n{fixed_sentence}"
        );
        assert!(
            bounded_sentence.contains("LogEC50 (remaining datasets) fitted independently")
                && bounded_sentence.contains("HillSlope shared globally across all datasets")
                && !bounded_sentence.contains("Bottom"),
            "bounded sentence unexpected:\n{bounded_sentence}"
        );
    }

    // Case 2: Fixed + unbounded SharedGlobal + bounded Local => "Fixed and shared parameters" + "Box-constrained parameter estimation".
    let mut shared_and_fixed = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    shared_and_fixed.parameter_rules = vec![
        ParameterRule {
            name: String::from("Bottom"),
            scope: ParameterScope::Constant(0.0),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        },
        ParameterRule {
            name: String::from("HillSlope"),
            scope: ParameterScope::SharedGlobal,
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        },
        ParameterRule {
            name: String::from("Top"),
            scope: ParameterScope::Local,
            initial_override: None,
            lower_bound: Some(50.0),
            upper_bound: Some(150.0),
        },
    ];
    let mut sf_res =
        ResultSheet::new(AnalysisSpec::new("res-sf", "xy-1", AnalysisKind::NonlinearRegression(Box::new(shared_and_fixed))).unwrap()).unwrap();
    sf_res.status = ResultStatus::UpToDate;
    doc.add_result_sheet(sf_res).unwrap();

    let sf_manuscript = generate_methods_report_with_scope(&doc, &SheetId::new("res-sf"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(
        sf_manuscript.contains("Fixed and shared parameters: Bottom fixed at 0; HillSlope shared globally across all datasets.")
            && sf_manuscript.contains(
                "Box-constrained parameter estimation: Top fitted independently per dataset with lower bound >= 50 and upper bound <= 150."
            ),
        "unexpected manuscript text:\n{sf_manuscript}"
    );
}

#[test]
fn parameter_summary_uses_one_unit_for_doses_in_column_titles() {
    let xs = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0];
    let rate = |km: f64| xs.map(|x| 100.0 * x / (km + x));
    let (y0, y1, y2) = (rate(5.0), rate(15.0), rate(105.0));
    let run = |titles: [&str; 3]| {
        let sheet = xy_sheet("k", "Kinetics", "S", &xs, &[(titles[0], &y0), (titles[1], &y1), (titles[2], &y2)]);
        let mut session = session_with("Summary units", vec![sheet]);
        let out = ok_cmd(
            &mut session,
            "fit.run",
            json!({ "sheet_id": "f", "source_sheet_id": "k", "equation_id": "michaelis_menten", "profile_likelihood_ci": false, "summary_parameter": "Km", "create_summary_graph": true }),
        );
        (session, out.payload["summary_graph_sheet_id"].as_str().unwrap().to_owned())
    };
    let summary_x = |s: &Session| -> Vec<f64> {
        let tab = rs(s, "f").tabs.iter().find(|t| t.id == "nonlinear_parameter_summary").unwrap();
        let value = |row: &Vec<ResultCell>| match row[0] {
            ResultCell::Number { value, .. } => value,
            ref other => panic!("expected an X value, got {other:?}"),
        };
        tab.rows.iter().map(value).collect()
    };
    let header = |s: &Session| rs(s, "f").tabs.iter().find(|t| t.id == "nonlinear_parameter_summary").unwrap().column_headers[0].clone();

    for (titles, expected, unit) in [
        (["0 nM", "100 nM", "1 uM"], [0.0, 100.0, 1000.0], "nM"),
        (["0", "0.5 uM", "2000 nM"], [0.0, 0.5, 2.0], "uM"),
        (["0", "100", "1000"], [0.0, 100.0, 1000.0], ""),
    ] {
        let (session, graph_id) = run(titles);
        let xs = summary_x(&session);
        assert!(xs.iter().zip(expected).all(|(got, want)| (got - want).abs() <= 1e-12 * want), "{titles:?}: {xs:?}");
        let data = rs(&session, "f").analyzable_data.as_ref().unwrap();
        let TableArchetype::Xy(xy) = &data.archetype else { panic!("expected XY summary data") };
        assert_eq!(xy.x_title, if unit.is_empty() { "Column Title X".to_owned() } else { format!("Column Title X ({unit})") });
        assert_eq!((0..3).map(|r| xy.x_value_at(r).unwrap()).collect::<Vec<_>>(), xs);
        assert_eq!(header(&session), if unit.is_empty() { "X (Column Title)".to_owned() } else { format!("X (Column Title, {unit})") });
        assert_eq!(gs(&session, &graph_id).spec.kind, GraphKind::Xy);
    }

    // A dose and a mass concentration share no scale: the columns are compared by name, and the table says why.
    let (session, _) = run(["1 nM", "100 nM", "1 mg"]);
    let result = rs(&session, "f");
    let tab = result.tabs.iter().find(|t| t.id == "nonlinear_parameter_summary").unwrap();
    assert_eq!(tab.column_headers[0], "Km");
    assert!(tab.footnotes.iter().any(|n| n.contains("no common X scale") && n.contains("`1 mg`")), "{:?}", tab.footnotes);
    assert!(matches!(result.analyzable_data.as_ref().unwrap().archetype, TableArchetype::Column(_)));
}

#[test]
fn interpolation_row_title_edit_updates_carried_label_and_exports_csv() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 13).unwrap();
    xy.x_title = String::from("LogConc");
    xy.data_sets[0].title = String::from("Response");
    // 7 standard-curve rows (log_agonist_vs_response_4pl, Bottom=5, Top=100, LogEC50=-6, Hill=1.15).
    let stds = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0];
    for (r, &lx) in stds.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(lx)).unwrap();
        let y = 5.0 + (100.0 - 5.0) / (1.0 + 10.0_f64.powf((-6.0 - lx) * 1.15));
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    // Row 7: unique titled unknown (X from Y)
    xy.row_titles[7] = String::from("Ctrl Unknown");
    xy.data_sets[0].cells[7][0] = Cell::number(52.5);
    // Row 8: excluded titled unknown (must be omitted without shifting later labels)
    xy.row_titles[8] = String::from("Excluded Sample");
    xy.data_sets[0].cells[8][0] = Cell::excluded_number(60.0);
    // Row 9: duplicate title #1
    xy.row_titles[9] = String::from("Patient A");
    xy.data_sets[0].cells[9][0] = Cell::number(40.0);
    // Row 10: failed inverse interpolation (above Top=100) — must stay aligned without shifting row 11!
    xy.row_titles[10] = String::from("Over Range");
    xy.data_sets[0].cells[10][0] = Cell::number(500.0);
    // Row 11: duplicate title #2 (case/whitespace variant)
    xy.row_titles[11] = String::from(" patient a ");
    xy.data_sets[0].cells[11][0] = Cell::number(70.0);
    // Row 12: untitled unknown in mixed table (deterministic fallback, never blank)
    xy.x_cells[12][0] = Cell::number(-6.0);

    let ds = DataSheet::new("xy-interp-ids", "Standards", TableArchetype::Xy(xy)).unwrap();
    let mut session = session_with("InterpIds", vec![ds]);
    session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "res-4pl-ids",
                "source_sheet_id": "xy-interp-ids",
                "kind": "log_agonist_vs_response_4pl",
                "interpolate_unknowns": true
            }),
        )
        .expect("4PL interpolation run");

    let tab = rs(&session, "res-4pl-ids").tabs.iter().find(|t| t.id == "nonlinear_interpolated").expect("nonlinear_interpolated tab");
    assert_eq!(tab.column_headers[0], "Sample / Row Title");
    assert_eq!(tab.rows.len(), 5, "excluded row 8 omitted; failed row 10 retained in place");
    assert_eq!(tab.rows[0][0], ResultCell::Text(String::from("Ctrl Unknown")));
    assert_eq!(tab.rows[1][0], ResultCell::Text(String::from("Patient A [row 10]")));
    assert_eq!(tab.rows[2][0], ResultCell::Text(String::from("Over Range")));
    assert_eq!(tab.rows[2][2], ResultCell::Empty, "failed interpolation must keep Empty numeric cell with footnote");
    assert!(tab.footnotes.iter().any(|f| f.contains("row 11")), "failed row 11 must record footnote: {:?}", tab.footnotes);
    assert_eq!(tab.rows[3][0], ResultCell::Text(String::from("patient a [row 12]")));
    assert_eq!(tab.rows[4][0], ResultCell::Text(String::from("row 13")));
    assert!(matches!(tab.rows[3][2], ResultCell::Number { .. }), "row after failure must stay finite and aligned");

    // Edit source row title on row 7 -> recalculation must update carried label & Sample / Row Title column.
    session.execute("table.setRowTitles", json!({ "sheet_id": "xy-interp-ids", "row": 7, "title": "Renamed Ctrl" })).expect("rename row 7");
    let tab_after = rs(&session, "res-4pl-ids").tabs.iter().find(|t| t.id == "nonlinear_interpolated").expect("tab after rename");
    assert_eq!(tab_after.rows[0][0], ResultCell::Text(String::from("Renamed Ctrl")));
    assert!(tab_after.row_labels[0].contains("Renamed Ctrl"));

    // CSV export carries Sample / Row Title column, disambiguated duplicates, Unavailable failure, and aligned following rows.
    let csv = curvebook_format::export_result_tab_csv(tab_after, &curvebook_format::CsvOptions::default());
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines.len(), 6, "header + 5 rows: {csv}");
    assert!(lines[0].starts_with("Row,Sample / Row Title,"), "CSV header: {}", lines[0]);
    assert!(lines[1].contains("Renamed Ctrl"));
    assert!(lines[2].contains("Patient A [row 10]"));
    assert!(lines[3].contains("Over Range") && lines[3].contains("Unavailable"));
    assert!(lines[4].contains("patient a [row 12]"));
    assert!(lines[5].contains("row 13"));
}

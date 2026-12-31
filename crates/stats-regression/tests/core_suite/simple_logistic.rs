//! Independent `D1` oracle tests for R18.6 Standalone XY Simple Logistic Regression.
//!
//! Reference values generated with R `4.6.1` (`stats::glm(..., family = binomial(link = "logit"))`,
//! `stats::confint` / `MASS::confint.glm`, `stats::predict.glm`) using
//! `crates/stats/tests/reference/glm_and_nb_oracles.R`.
//!
//! Literature references:
//! - Hosmer, D. W., Lemeshow, S., & Sturdivant, R. X. (2013). *Applied Logistic Regression* (3rd ed.). Wiley.
//! - Tjur, T. (2009). Coefficients of determination in logistic regression models. *The American Statistician*, 63(4), 366-372.
//! - Albert, A., & Anderson, J. A. (1984). On the existence of maximum likelihood estimates in logistic regression models. *Biometrika*, 71(1), 1-10.
//! - Heinze, G., & Schemper, M. (2002). A solution to the problem of separation in logistic regression. *Statistics in Medicine*, 21(16), 2409-2419.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellValue, ChecklistStatus, ColumnDesignHint, ColumnTable, DataSheet, SimpleLogisticSpec, SubcolumnMode,
    TableArchetype, TableKind, XColumnMode, XyTable,
};
use curvebook_math::ConfidenceLevel;
use curvebook_stats_regression::simple_logistic::{SimpleLogisticSeparation, run_simple_logistic_analysis, simple_logistic_regression};
use curvebook_stats_regression::{StatsError, run_regression_analysis as run_analysis};
use curvebook_testkit::oracle::CaseFile;
use curvebook_testkit::{assert_close, assert_rel_close};

use crate::common::{run_kind, xy_multi_sheet};

fn load_legacy_glm_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/stats/tests/oracles/glm_and_nb.json", include_str!("../../../stats/tests/oracles/glm_and_nb.json"))
        .expect("valid legacy R 4.5.2 GLM oracle case file")
}

#[test]
fn d1_oracle_dose_response_positive_slope_matches_r_4_5_2() {
    let oracles = load_legacy_glm_oracles();
    let case_id = "simple_logistic_dose_response_pos";
    let case = oracles.case(case_id).expect("case");
    let x = case.input_f64_vec(&oracles.file, "x").expect("x");
    let y = case.input_f64_vec(&oracles.file, "y").expect("y");
    let x_new = case.input_f64_vec(&oracles.file, "x_new").expect("x_new");
    let unknowns: Vec<(usize, f64)> = x_new.iter().enumerate().map(|(i, &xv)| (x.len() + i, xv)).collect();

    let res = simple_logistic_regression(&x, &y, &unknowns, 0.5, ConfidenceLevel::DEFAULT_95).expect("dose_response_pos should converge");

    assert!(res.converged);
    assert_eq!(res.separation, SimpleLogisticSeparation::None);
    assert_eq!(res.n, 24);
    assert_eq!(res.n_events, 13);
    assert_eq!(res.n_non_events, 11);

    let roc = res.roc.as_ref().expect("ROC result present");
    assert_eq!(roc.provenance, curvebook_stats_categorical::roc::RocEvaluationProvenance::ApparentInSample);
    assert_eq!(roc.se, None);
    assert_eq!(roc.ci, None);
    assert_eq!(roc.p_value_vs_05, None);
    assert_eq!(roc.inference_omission, Some(curvebook_stats_categorical::roc::RocInferenceOmissionReason::ApparentInSampleOptimism));

    let unk_rows: Vec<_> = res.row_predictions.iter().filter(|r| r.is_unknown_row).collect();
    assert_eq!(unk_rows.len(), 3);
    let pred_prob: Vec<f64> = unk_rows.iter().map(|r| r.predicted_prob).collect();
    let pred_ci_lower: Vec<f64> = unk_rows.iter().map(|r| r.prob_ci.0).collect();
    let pred_ci_upper: Vec<f64> = unk_rows.iter().map(|r| r.prob_ci.1).collect();

    oracles.assert_case(
        case_id,
        &[
            ("beta0", res.beta0.into()),
            ("se_beta0", res.se_beta0.into()),
            ("wald_z_beta0", res.wald_z_beta0.into()),
            ("wald_p_beta0", res.wald_p_beta0.into()),
            ("beta1", res.beta1.into()),
            ("se_beta1", res.se_beta1.into()),
            ("wald_z_beta1", res.wald_z_beta1.into()),
            ("wald_p_beta1", res.wald_p_beta1.into()),
            ("ci_beta0_lower", res.profile_ci_beta0.lower.expect("ci_b0 lo").into()),
            ("ci_beta0_upper", res.profile_ci_beta0.upper.expect("ci_b0 hi").into()),
            ("ci_beta1_lower", res.profile_ci_beta1.lower.expect("ci_b1 lo").into()),
            ("ci_beta1_upper", res.profile_ci_beta1.upper.expect("ci_b1 hi").into()),
            ("or_beta0", res.odds_ratio_beta0.into()),
            ("or_beta1", res.odds_ratio_beta1.into()),
            ("ci_or_beta0_lower", res.odds_ratio_ci_beta0.lower.expect("or0 lo").into()),
            ("ci_or_beta0_upper", res.odds_ratio_ci_beta0.upper.expect("or0 hi").into()),
            ("ci_or_beta1_lower", res.odds_ratio_ci_beta1.lower.expect("or1 lo").into()),
            ("ci_or_beta1_upper", res.odds_ratio_ci_beta1.upper.expect("or1 hi").into()),
            ("x50", res.x50.expect("x50").into()),
            ("ci_x50_lower", res.x50_profile_ci.lower.expect("x50 lo").into()),
            ("ci_x50_upper", res.x50_profile_ci.upper.expect("x50 hi").into()),
            ("deviance_null", res.deviance_null.into()),
            ("deviance_model", res.deviance_model.into()),
            ("lr_chi2", res.lr_chi2.into()),
            ("lr_p", res.lr_p.into()),
            ("aic", res.aic.into()),
            ("aicc", res.aicc.into()),
            ("tjur_r2", res.tjur_r2.into()),
            ("cox_snell_r2", res.cox_snell_r2.into()),
            ("auc", roc.auc.into()),
            ("pred_prob", pred_prob.into()),
            ("pred_ci_lower", pred_ci_lower.into()),
            ("pred_ci_upper", pred_ci_upper.into()),
        ],
    );
}

#[test]
fn d1_oracle_negative_slope_biomarker_matches_r_4_5_2() {
    let oracles = load_legacy_glm_oracles();
    let case_id = "simple_logistic_biomarker_neg";
    let case = oracles.case(case_id).expect("case");
    let x = case.input_f64_vec(&oracles.file, "x").expect("x");
    let y = case.input_f64_vec(&oracles.file, "y").expect("y");
    let x_new = case.input_f64_vec(&oracles.file, "x_new").expect("x_new");
    let unknowns: Vec<(usize, f64)> = x_new.iter().enumerate().map(|(i, &xv)| (x.len() + i, xv)).collect();
    let res = simple_logistic_regression(&x, &y, &unknowns, 0.5, ConfidenceLevel::DEFAULT_95).expect("biomarker_neg should converge");

    let pred = res.row_predictions.iter().find(|r| r.is_unknown_row).expect("unknown row");
    oracles.assert_case(
        case_id,
        &[
            ("beta0", res.beta0.into()),
            ("se_beta0", res.se_beta0.into()),
            ("beta1", res.beta1.into()),
            ("se_beta1", res.se_beta1.into()),
            ("x50", res.x50.expect("x50").into()),
            ("ci_x50_lower", res.x50_profile_ci.lower.expect("x50 lo").into()),
            ("ci_x50_upper", res.x50_profile_ci.upper.expect("x50 hi").into()),
            ("deviance_null", res.deviance_null.into()),
            ("deviance_model", res.deviance_model.into()),
            ("lr_chi2", res.lr_chi2.into()),
            ("lr_p", res.lr_p.into()),
            ("aicc", res.aicc.into()),
            ("tjur_r2", res.tjur_r2.into()),
            ("cox_snell_r2", res.cox_snell_r2.into()),
            ("auc", res.roc.as_ref().expect("roc").auc.into()),
            ("pred_prob", vec![pred.predicted_prob].into()),
            ("pred_ci_lower", vec![pred.prob_ci.0].into()),
            ("pred_ci_upper", vec![pred.prob_ci.1].into()),
        ],
    );
}

#[test]
fn d1_oracle_weak_nonsignificant_has_open_x50_profile_ci() {
    let oracles = load_legacy_glm_oracles();
    let case_id = "simple_logistic_weak_nonsig";
    let case = oracles.case(case_id).expect("case");
    let x = case.input_f64_vec(&oracles.file, "x").expect("x");
    let y = case.input_f64_vec(&oracles.file, "y").expect("y");
    let res = simple_logistic_regression(&x, &y, &[], 0.5, ConfidenceLevel::DEFAULT_95).expect("weak_nonsig should converge");

    oracles.assert_case(
        case_id,
        &[
            ("beta0", res.beta0.into()),
            ("beta1", res.beta1.into()),
            ("lr_chi2", res.lr_chi2.into()),
            ("x50", res.x50.expect("x50").into()),
            ("ci_x50_lower", res.x50_profile_ci.lower.into()),
            ("ci_x50_upper", res.x50_profile_ci.upper.into()),
            ("ci_beta0_lower", res.profile_ci_beta0.lower.expect("b0 lo").into()),
            ("ci_beta0_upper", res.profile_ci_beta0.upper.expect("b0 hi").into()),
            ("ci_beta1_lower", res.profile_ci_beta1.lower.expect("b1 lo").into()),
            ("ci_beta1_upper", res.profile_ci_beta1.upper.expect("b1 hi").into()),
        ],
    );
}

#[test]
fn detects_complete_quasi_separation_and_collinearity_without_diverging() {
    // Complete separation: Y=0 for X in {1,2,3}, Y=1 for X in {4,5,6}
    let sep = simple_logistic_regression(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0], &[], 0.5, ConfidenceLevel::DEFAULT_95)
        .expect("complete separation returns diagnostic result");
    assert!(!sep.converged);
    assert_eq!(sep.separation, SimpleLogisticSeparation::CompleteSeparation);
    assert!(sep.beta1.is_nan());

    // Quasi-complete separation: boundary tie at X = 3.0 with both Y=0 and Y=1
    let quasi = simple_logistic_regression(&[1.0, 2.0, 3.0, 3.0, 4.0, 5.0], &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0], &[], 0.5, ConfidenceLevel::DEFAULT_95)
        .expect("quasi separation returns diagnostic result");
    assert!(!quasi.converged);
    assert_eq!(quasi.separation, SimpleLogisticSeparation::QuasiCompleteSeparation);
    assert!(quasi.beta1.is_nan());

    // Collinearity: constant X
    let col = simple_logistic_regression(&[5.0, 5.0, 5.0, 5.0], &[0.0, 0.0, 1.0, 1.0], &[], 0.5, ConfidenceLevel::DEFAULT_95)
        .expect("collinear X returns diagnostic result");
    assert!(!col.converged);
    assert_eq!(col.separation, SimpleLogisticSeparation::Collinear);
    assert!(col.beta1.is_nan());
}

#[test]
fn rejects_non_binary_y_and_incompatible_tables() {
    let err = simple_logistic_regression(&[1.0, 2.0, 3.0, 4.0], &[0.0, 0.5, 1.0, 1.0], &[], 0.5, ConfidenceLevel::DEFAULT_95)
        .expect_err("non-binary Y = 0.5 must fail");
    assert!(matches!(err, StatsError::InvalidParameter { .. }));

    // Column table rejected
    let col_table = ColumnTable::new(ColumnDesignHint::default(), 2, 4).expect("col table");
    let col_sheet = DataSheet::new("col-1", "Columns", TableArchetype::Column(col_table)).expect("sheet");
    let spec = AnalysisSpec::new("res-1", "col-1", AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default())).expect("spec");
    let err = run_analysis(&col_sheet, &spec).expect_err("column table must be rejected");
    assert!(matches!(err, StatsError::IncompatibleTable { actual: TableKind::Column, .. }));

    // Multi-subcolumn XY table rejected
    let xy_rep = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 6).expect("xy rep");
    let xy_rep_sheet = DataSheet::new("xy-rep", "Replicates", TableArchetype::Xy(xy_rep)).expect("sheet");
    let spec_rep = AnalysisSpec::new("res-2", "xy-rep", AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default())).expect("spec");
    let err = run_simple_logistic_analysis(&xy_rep_sheet, &spec_rep, &SimpleLogisticSpec::default())
        .expect_err("multi-subcolumn XY table must be rejected");
    assert!(matches!(err, StatsError::InvalidParameter { .. }));
}

#[test]
fn result_sheet_includes_tabs_overlay_unknown_predictions_and_separation_checklist() {
    let x = [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 2.0, 4.0];
    let y_cells = [
        Cell::number(0.0),
        Cell::number(0.0),
        Cell::number(0.0),
        Cell::number(1.0),
        Cell::number(0.0),
        Cell::number(1.0),
        Cell::number(0.0),
        Cell::number(1.0),
        Cell::number(1.0),
        Cell::number(1.0),
        Cell::empty(),
        Cell::empty(),
    ];
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, x.len()).expect("xy");
    for (r, (&xv, yc)) in x.iter().zip(y_cells).enumerate() {
        xy.x_cells[r][0] = Cell::number(xv);
        xy.data_sets[0].cells[r][0] = yc;
    }
    let sheet = DataSheet::new("xy-1", "Dose Response", TableArchetype::Xy(xy)).expect("sheet");
    let sl_spec = SimpleLogisticSpec {
        emit_row_classification: true,
        confidence_bands: true,
        classification_cutoff: 0.5,
        plot_x_min: Some(0.0),
        plot_x_max: Some(6.0),
        plot_segments: Some(60),
    };
    let spec = AnalysisSpec::new("res-sl", "xy-1", AnalysisKind::SimpleLogisticRegression(sl_spec)).expect("spec");
    let res = run_analysis(&sheet, &spec).expect("run_analysis");

    assert_eq!(res.tabs.len(), 4);
    assert_eq!(res.tabs[0].title, "Parameter Estimates");
    assert_eq!(res.tabs[1].title, "Goodness of Fit");
    assert_eq!(res.tabs[2].title, "Apparent (in-sample) ROC Curve");
    assert_eq!(res.tabs[3].title, "Row Classification");
    assert_eq!(res.tabs[3].rows.len(), 12);
    assert_eq!(res.fitted_curves.len(), 2);
    let curve = &res.fitted_curves[0];
    assert!(curve.converged);
    assert_eq!(curve.equation_id, "simple_logistic");
    assert_eq!(curve.points.len(), 61);
    assert_close(curve.points[0].x, 0.0, 1e-12, "plot_x_min");
    assert_close(curve.points[60].x, 6.0, 1e-12, "plot_x_max");
    assert!(curve.points[30].ci_lower.is_some() && curve.points[30].ci_upper.is_some());
    assert_eq!(res.fitted_curves[1].equation_id, "ROC");
    assert!(!res.fitted_curves[1].points.is_empty());

    // Verify optional suppression of Row Classification tab
    let sl_no_class = SimpleLogisticSpec { emit_row_classification: false, ..sl_spec };
    let spec_no_class = AnalysisSpec::new("res-sl2", "xy-1", AnalysisKind::SimpleLogisticRegression(sl_no_class)).expect("spec");
    let res_no_class = run_analysis(&sheet, &spec_no_class).expect("run_analysis");
    assert_eq!(res_no_class.tabs.len(), 3);
    assert!(res_no_class.tabs.iter().all(|t| t.title != "Row Classification"));

    // Verify separation checklist emits Fail status
    let mut xy_sep = XyTable::new(SubcolumnMode::Single, 1, 6).expect("xy sep");
    for r in 0..6 {
        xy_sep.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy_sep.data_sets[0].cells[r][0] = Cell::number(if r < 3 { 0.0 } else { 1.0 });
    }
    let sep_sheet = DataSheet::new("xy-sep", "Separated", TableArchetype::Xy(xy_sep)).expect("sheet");
    let sep_spec = AnalysisSpec::new("res-sep", "xy-sep", AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default())).expect("spec");
    let sep_res = run_analysis(&sep_sheet, &sep_spec).expect("separated analysis succeeds with diagnostic");
    assert!(sep_res.checklist.iter().any(|c| c.status == ChecklistStatus::Violated));
    assert_eq!(sep_res.fitted_curves.len(), 1);
    assert!(!sep_res.fitted_curves[0].converged);
}

#[test]
fn simple_logistic_aud05_profile_ci_scales_replicates_guards_and_roc_overlays() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let y11 = [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0];
    let x_base: Vec<f64> = (0..=10).map(f64::from).collect();
    let x_age: Vec<f64> = (50..=60).map(f64::from).collect();
    let x_year: Vec<f64> = (2010..=2020).map(f64::from).collect();
    let x_steep: Vec<f64> = (0..=10).map(|i| (i as f64) * 1e-3).collect();

    // AUD-05-01 (Venzon & Moolgavkar 1988): Shift/scale invariance of profile-likelihood CIs & X50.
    let oracles = load_legacy_glm_oracles();
    let (rb, ra, ry, rs) = (
        simple_logistic_regression(&x_base, &y11, &[(11, 5.0)], 0.5, conf).unwrap(),
        simple_logistic_regression(&x_age, &y11, &[], 0.5, conf).unwrap(),
        simple_logistic_regression(&x_year, &y11, &[], 0.5, conf).unwrap(),
        simple_logistic_regression(&x_steep, &y11, &[], 0.5, conf).unwrap(),
    );
    oracles.assert_case(
        "simple_logistic_shift_scale_profile_ci",
        &[
            ("base_ci_beta1_lower", rb.profile_ci_beta1.lower.unwrap().into()),
            ("base_ci_beta1_upper", rb.profile_ci_beta1.upper.unwrap().into()),
            ("year_ci_beta0_lower", ry.profile_ci_beta0.lower.unwrap().into()),
            ("year_ci_beta0_upper", ry.profile_ci_beta0.upper.unwrap().into()),
        ],
    );
    for (r, lbl) in [(&ra, "age"), (&ry, "year")] {
        assert_close(r.profile_ci_beta1.lower.unwrap(), rb.profile_ci_beta1.lower.unwrap(), 1e-8, lbl);
        assert_close(r.profile_ci_beta1.upper.unwrap(), rb.profile_ci_beta1.upper.unwrap(), 1e-8, lbl);
    }
    assert_close(ry.odds_ratio_ci_beta1.lower.unwrap(), rb.odds_ratio_ci_beta1.lower.unwrap(), 1e-7, "year or1.lo");
    assert_close(ry.odds_ratio_ci_beta1.upper.unwrap(), rb.odds_ratio_ci_beta1.upper.unwrap(), 1e-7, "year or1.hi");
    assert_close(ry.x50.unwrap(), rb.x50.unwrap() + 2010.0, 1e-8, "year x50");
    assert_close(ry.x50_profile_ci.lower.unwrap(), rb.x50_profile_ci.lower.unwrap() + 2010.0, 1e-6, "year x50.lo");
    assert_close(ry.x50_profile_ci.upper.unwrap(), rb.x50_profile_ci.upper.unwrap() + 2010.0, 1e-6, "year x50.hi");
    assert_close(rs.x50.unwrap() * 1e3, rb.x50.unwrap(), 1e-8, "steep x50");
    assert_close(rs.x50_profile_ci.lower.unwrap() * 1e3, rb.x50_profile_ci.lower.unwrap(), 1e-6, "steep x50.lo");
    assert_close(rs.x50_profile_ci.upper.unwrap() * 1e3, rb.x50_profile_ci.upper.unwrap(), 1e-6, "steep x50.hi");

    // AUD-05-02: XY replicate-X averaging & pre-summarized negative-SD rejection.
    let xm = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let y10 = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0];
    let mut xy_rep = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
    xy_rep.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(3) };
    xy_rep.x_cells = xm.iter().map(|&v| vec![Cell::number(v - 1.0), Cell::number(v), Cell::number(v + 1.0)]).collect();
    for (r, &yv) in y10.iter().enumerate() {
        xy_rep.data_sets[0].cells[r][0] = Cell::number(yv);
    }
    let res_rep =
        run_kind(&DataSheet::new("xy-xr", "XR", TableArchetype::Xy(xy_rep)).unwrap(), AnalysisKind::SimpleLogisticRegression(Default::default()))
            .unwrap();
    let o10 = simple_logistic_regression(&xm, &y10, &[], 0.5, conf).unwrap();
    assert_close(res_rep.lookup_scalar("Beta0", Some(0)).unwrap(), o10.beta0, 1e-10, "rep X beta0");
    assert_close(res_rep.lookup_scalar("Beta1", Some(0)).unwrap(), o10.beta1, 1e-10, "rep X beta1");
    let mut xy_bad = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
    xy_bad.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN };
    xy_bad.x_cells =
        xm.iter().enumerate().map(|(r, &v)| vec![Cell::number(v), Cell::number(if r == 2 { -2.0 } else { 0.5 }), Cell::number(3.0)]).collect();
    for (r, &yv) in y10.iter().enumerate() {
        xy_bad.data_sets[0].cells[r][0] = Cell::number(yv);
    }
    assert!(
        run_kind(&DataSheet::new("xy-xb", "XB", TableArchetype::Xy(xy_bad)).unwrap(), AnalysisKind::SimpleLogisticRegression(Default::default()))
            .is_err()
    );

    // AUD-05-25: Extreme X scales (1e-13 sub-picomolar & 1e16 huge) preserve beta1 & finite X50.
    let (x7, y7) = ([1.0, 2.0, 3.0, 4.0, 5.0, 2.0, 4.0], [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0]);
    let r_u7 = simple_logistic_regression(&x7, &y7, &[], 0.5, conf).unwrap();
    let r_t7 = simple_logistic_regression(&x7.map(|v| v * 1e-13), &y7, &[], 0.5, conf).unwrap();
    assert!(r_t7.converged && r_t7.separation == SimpleLogisticSeparation::None);
    assert_rel_close(r_t7.beta1 * 1e-13, r_u7.beta1, 1e-9, "sub-picomolar beta1");
    assert_rel_close(r_t7.x50.unwrap() * 1e13, r_u7.x50.unwrap(), 1e-9, "sub-picomolar x50");
    let r_h10 = simple_logistic_regression(&xm.map(|v| v * 1e16), &y10, &[], 0.5, conf).unwrap();
    assert!(r_h10.converged);
    assert_rel_close(r_h10.x50.unwrap(), o10.x50.unwrap() * 1e16, 1e-9, "huge-X x50");

    // AUD-05-26: Centered prediction CI & sigmoid overlay bands stay cancellation-free at 1e8 / 1.7e9 offsets.
    let base_mid = rb.row_predictions.iter().find(|r| r.is_unknown_row).unwrap();
    for off in [1.0e8_f64, 1.7e9] {
        let xo: Vec<f64> = x_base.iter().map(|&v| v + off).collect();
        let ro = simple_logistic_regression(&xo, &y11, &[(11, 5.0 + off)], 0.5, conf).unwrap();
        assert!(ro.converged);
        for (pb, po) in rb.row_predictions.iter().zip(&ro.row_predictions) {
            assert_close(po.predicted_prob, pb.predicted_prob, 1e-9, "off pred p");
            assert_close(po.prob_ci.0, pb.prob_ci.0, 1e-8, "off pred lo");
            assert_close(po.prob_ci.1, pb.prob_ci.1, 1e-8, "off pred hi");
        }
        let rs_ov = run_kind(
            &xy_multi_sheet("xy-ts", &xo, &[("Y", &y11)]),
            AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec { confidence_bands: true, plot_segments: Some(10), ..Default::default() }),
        )
        .unwrap();
        let mid = &rs_ov.fitted_curves.iter().find(|c| c.equation_id == "simple_logistic").unwrap().points[5];
        assert_close(mid.y, base_mid.predicted_prob, 1e-9, "overlay mid p");
        assert_close(mid.ci_lower.unwrap(), base_mid.prob_ci.0, 1e-8, "overlay mid lo");
        assert_close(mid.ci_upper.unwrap(), base_mid.prob_ci.1, 1e-8, "overlay mid hi");
    }

    // AUD-05-27: DimensionMismatch & non-finite Y rejection.
    assert!(matches!(
        simple_logistic_regression(&[1.0, 2.0, 3.0, 4.0, 5.0], &[0.0, 1.0, 1.0], &[], 0.5, conf),
        Err(StatsError::DimensionMismatch { expected: 5, actual: 3 })
    ));
    for bad_y in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 8).unwrap();
        for (r, yv) in [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, bad_y].into_iter().enumerate() {
            xy.x_cells[r][0] = Cell::number((r + 1) as f64);
            xy.data_sets[0].cells[r][0] = Cell { value: CellValue::Number(yv), excluded: false };
        }
        assert!(matches!(
            run_kind(&DataSheet::new("xy-by", "BY", TableArchetype::Xy(xy)).unwrap(), AnalysisKind::SimpleLogisticRegression(Default::default())),
            Err(StatsError::InvalidParameter { .. })
        ));
    }

    // AUD-13-06 & AUD-13-16: Multi-dataset per-dataset scalars & simple_logistic-before-ROC overlay order & AUC parity.
    let xs_m = [-4.0, -3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
    let (y0, y1) = ([0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    let rs_m =
        run_kind(&xy_multi_sheet("xy-m", &xs_m, &[("DrugA", &y0), ("DrugB", &y1)]), AnalysisKind::SimpleLogisticRegression(Default::default()))
            .unwrap();
    assert!(rs_m.lookup_scalar("Beta1", Some(0)).unwrap() > 0.0 && rs_m.lookup_scalar("Beta1", Some(1)).unwrap() < 0.0);
    assert!(rs_m.lookup_scalar("Beta0", Some(0)).unwrap().is_finite() && rs_m.lookup_scalar("Beta0", Some(1)).unwrap().is_finite());
    assert!(
        rs_m.lookup_scalar("X50", Some(0)).is_some()
            && rs_m.lookup_scalar("X50", Some(1)).is_some()
            && rs_m.scalars.iter().all(|s| s.data_set_index.is_some())
    );
    let order: Vec<(&str, usize)> = rs_m.fitted_curves.iter().map(|c| (c.equation_id.as_str(), c.data_set_index)).collect();
    assert_eq!(order, vec![("simple_logistic", 0), ("ROC", 0), ("simple_logistic", 1), ("ROC", 1)]);
    let mut rpts: Vec<(f64, f64)> = rs_m.fitted_curves[1].points.iter().map(|p| (p.x, p.y)).collect();
    rpts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let auc: f64 = rpts.windows(2).map(|w| 0.5 * (w[1].0 - w[0].0) * (w[0].1 + w[1].1)).sum();
    assert_close(auc, rs_m.lookup_scalar("ROC_AUC", Some(0)).unwrap(), 1e-10, "SL ROC overlay AUC ds0");
}

#[test]
fn simple_logistic_scale_invariance_1e160_and_generated_seq_accounting_and_p_format() {
    use curvebook_doc::{SequenceProgression, SheetId, XColumnMode};

    // Scale invariance of simple_logistic_regression across 1e-160 and 1e160 predictor scales.
    let x_unit = [-4.0, -3.0, -2.0, -1.0, -0.5, 0.0, 0.5, 1.0, 2.0, 3.0, 4.0];
    let y = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let conf = ConfidenceLevel::DEFAULT_95;
    let base = simple_logistic_regression(&x_unit, &y, &[], 0.5, conf).unwrap();
    assert!(base.converged && base.wald_z_beta1.is_finite() && base.wald_z_beta1.abs() > 1.0);

    for scale in [1e-160_f64, 1e160_f64] {
        let xs: Vec<f64> = x_unit.iter().map(|&v| v * scale).collect();
        let res = simple_logistic_regression(&xs, &y, &[], 0.5, conf).unwrap();
        assert!(res.converged, "scale={scale:e} must converge");
        assert!(res.se_beta1.is_finite() && res.se_beta1 > 0.0, "scale={scale:e} se_beta1={}", res.se_beta1);
        assert_close(res.beta0, base.beta0, 1e-10, "beta0 scale invariance");
        assert_close(res.se_beta0, base.se_beta0, 1e-10, "se_beta0 scale invariance");
        assert_close(res.wald_z_beta0, base.wald_z_beta0, 1e-10, "wald_z_beta0 scale invariance");
        assert_close(res.wald_p_beta0, base.wald_p_beta0, 1e-10, "wald_p_beta0 scale invariance");
        assert_close(res.wald_z_beta1, base.wald_z_beta1, 1e-10, "wald_z_beta1 scale invariance");
        assert_close(res.wald_p_beta1, base.wald_p_beta1, 1e-10, "wald_p_beta1 scale invariance");
        assert_close(res.se_beta1 * scale, base.se_beta1, 1e-10, "se_beta1 * scale invariance");
    }

    // GeneratedSequence X exclusion accounting & checklist P < 0.0001 formatting.
    let n = 40_usize;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, n + 1).unwrap();
    xy.x_mode = XColumnMode::GeneratedSequence { start: 1.0, step: 1.0, progression: SequenceProgression::Arithmetic };
    for r in 0..n {
        let yv = if r < 18 {
            0.0
        } else if r == 18 || r == 20 {
            1.0
        } else if r == 19 || r == 21 {
            0.0
        } else {
            1.0
        };
        xy.data_sets[0].cells[r][0] = Cell::number(yv);
    }
    xy.x_cells[n][0].excluded = true;
    xy.data_sets[0].cells[n][0] = Cell::number(1.0);
    let ds = DataSheet::new(SheetId::new("sl-gen"), "SL Gen", TableArchetype::Xy(xy)).unwrap();
    let rs = run_kind(&ds, AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default())).unwrap();
    let acc = rs.observation_accounting.as_ref().expect("accounting");
    assert_eq!(acc.excluded_cells, 1);
    assert_eq!(acc.omitted_excluded, 1);
    assert_eq!(acc.omitted_missing, 0);
    let item = rs.checklist.iter().find(|c| c.assumption.starts_with("Simple logistic convergence")).expect("convergence checklist");
    let metric = item.diagnostic_metric.as_deref().expect("metric");
    assert!(metric.contains("P < 0.0001"), "expected 'P < 0.0001' without '=', got: {metric}");
    assert!(!metric.contains("P = <"), "must never emit 'P = <', got: {metric}");
}

#[test]
fn simple_logistic_converges_to_exact_mle_with_distant_non_separating_x_1e8_and_1e12() {
    let conf = ConfidenceLevel::DEFAULT_95;
    let x_bulk = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 4.0, 4.0, 4.0, 8.0, 8.0, 8.0, 16.0, 16.0, 16.0];
    let y_bulk = [1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    // At x_far >= 1e8 with y = 0 and negative bulk slope, p(x_far) = 0 identically in f64,
    // so the exact MLE and Fisher SEs coincide with the bulk MLE (McCullagh & Nelder 1989).
    let base = simple_logistic_regression(&x_bulk, &y_bulk, &[], 0.5, conf).expect("bulk fit");
    assert!(base.converged);

    for x_far in [1.0e8_f64, 1.0e12] {
        let mut xs = x_bulk.to_vec();
        let mut ys = y_bulk.to_vec();
        xs.push(x_far);
        ys.push(0.0);
        let fit = simple_logistic_regression(&xs, &ys, &[], 0.5, conf).expect("distant-X simple logistic must converge");
        assert!(fit.converged, "xfar={x_far:e} did not converge");
        assert_eq!(fit.separation, SimpleLogisticSeparation::None);
        assert_rel_close(fit.beta0, base.beta0, 1e-9, "distant-X beta0");
        assert_rel_close(fit.beta1, base.beta1, 1e-9, "distant-X beta1");
        assert_rel_close(fit.se_beta0, base.se_beta0, 1e-9, "distant-X se_beta0");
        assert_rel_close(fit.se_beta1, base.se_beta1, 1e-9, "distant-X se_beta1");
        assert_rel_close(fit.log_lik_model, base.log_lik_model, 1e-11, "distant-X log_lik");
    }
}

#[test]
fn simple_logistic_omits_collapsed_ratio_ci_at_x_1e17() {
    use curvebook_doc::ResultCell;

    let conf = ConfidenceLevel::DEFAULT_95;
    let x17 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0].map(|v| v * 1.0e17);
    let y10 = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0];
    let res = simple_logistic_regression(&x17, &y10, &[], 0.5, conf).expect("simple logistic at 1e17");
    assert!(res.converged);
    assert!(res.profile_ci_beta1.lower.is_some() && res.profile_ci_beta1.upper.is_some());
    assert!(res.odds_ratio_ci_beta1.lower.is_none() && res.odds_ratio_ci_beta1.upper.is_none(), "collapsed [1, 1] OR CI must be omitted");

    let rs =
        run_kind(&xy_multi_sheet("sl-1e17", &x17, &[("Y", &y10)]), AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default())).unwrap();
    let params = rs.tabs.iter().find(|t| t.id == "parameter-estimates").expect("parameter-estimates tab");
    let or1_idx = params.row_labels.iter().position(|l| l == "Odds Ratio (beta_1)").expect("OR beta_1 row");
    assert_eq!(params.rows[or1_idx][2], ResultCell::Empty, "collapsed OR CI cell must be Empty rather than [1.0, 1.0]");
    assert!(params.footnotes.iter().any(|f| f.contains("collapsed") || f.contains("omitted")));
}

#[test]
fn logistic_training_roc_labels_apparent_auc_and_omits_inferential_se_ci_p() {
    use curvebook_doc::{GlmSpec, MultipleVariablesTable};

    let x = [1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 5.5, 6.0, 6.5];
    let y = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0];

    // 1. Simple logistic ResultSheet: apparent in-sample AUC must omit DeLong SE, CI, and P-value.
    let sl_rs = run_kind(&xy_multi_sheet("sl-apparent-roc", &x, &[("Y", &y)]), AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default()))
        .unwrap();
    assert!(sl_rs.lookup_scalar("ROC_AUC", Some(0)).is_some_and(|v| v > 0.5 && v < 1.0));
    assert!(sl_rs.lookup_scalar("ROC_AUC_SE", Some(0)).is_none(), "apparent in-sample logistic fit must omit ROC_AUC_SE scalar");
    let gof = sl_rs.tabs.iter().find(|t| t.id == "goodness-of-fit").expect("goodness-of-fit tab");
    assert!(
        gof.row_labels.iter().any(|l| l == "Apparent (in-sample) ROC AUC"),
        "expected explicit Apparent (in-sample) ROC AUC row, got {:?}",
        gof.row_labels
    );
    for forbidden in ["ROC AUC SE (DeLong)", "ROC AUC CI", "ROC P (vs 0.5)"] {
        assert!(gof.row_labels.iter().all(|l| l != forbidden), "apparent in-sample logistic fit must omit {forbidden}, got {:?}", gof.row_labels);
    }
    let sl_roc_tab = sl_rs.tabs.iter().find(|t| t.id == "roc-curve").expect("roc-curve tab");
    assert!(sl_roc_tab.title.contains("Apparent (in-sample)"), "roc-curve title must say Apparent (in-sample): {}", sl_roc_tab.title);
    assert!(
        sl_roc_tab.footnotes.iter().any(|f| f.contains("Apparent (in-sample) AUC") && f.contains("Chen et al.") && f.contains("omitted")),
        "roc-curve tab must carry SC-A1.10 optimism footnote: {:?}",
        sl_roc_tab.footnotes
    );
    assert!(
        !gof.footnotes.iter().any(|f| f.contains("Apparent (in-sample) AUC")),
        "gof tab should not duplicate the apparent ROC footnote: {:?}",
        gof.footnotes
    );
    assert!(
        sl_rs.checklist.iter().any(|c| c.assumption.starts_with("Apparent (in-sample) ROC AUC") && c.status == ChecklistStatus::Info),
        "simple logistic checklist must record apparent ROC AUC as Info (not Warn): {:?}",
        sl_rs.checklist
    );

    // 2. Multiple logistic GLM ResultSheet: apparent in-sample AUC keeps key but discloses optimism.
    let mut mv = MultipleVariablesTable::new(2, x.len()).unwrap();
    mv.variables[0].title = String::from("X");
    mv.variables[1].title = String::from("Y");
    for (r, (&xv, &yv)) in x.iter().zip(y.iter()).enumerate() {
        mv.variables[0].cells[r] = Cell::number(xv);
        mv.variables[1].cells[r] = Cell::number(yv);
    }
    let mv_sheet = DataSheet::new("mv-apparent-roc", "MV Logistic", TableArchetype::MultipleVariables(mv)).unwrap();
    let glm_rs = run_kind(
        &mv_sheet,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            response_column: 1,
            predictor_columns: vec![0],
            family: curvebook_doc::GlmFamily::Logistic,
            ..GlmSpec::default()
        }),
    )
    .unwrap();
    assert!(glm_rs.lookup_scalar("ROC AUC", None).is_some_and(|v| v > 0.5 && v < 1.0));
    let glm_roc = glm_rs.tabs.iter().find(|t| t.id == "glm-logistic-roc").expect("glm-logistic-roc tab");
    assert!(glm_roc.title.contains("Apparent (in-sample)"), "glm roc tab title must say Apparent (in-sample): {}", glm_roc.title);
    assert!(
        glm_roc.footnotes.iter().any(|f| f.contains("Apparent (in-sample) AUC") && f.contains("Chen et al.")),
        "glm roc tab must carry SC-A1.10 optimism footnote: {:?}",
        glm_roc.footnotes
    );

    // 3. Constant predicted probabilities (constant X => flat p_i) emit AUC=0.5, ConstantPredictions, and omit SE/CI/P.
    let x_const = [5.0; 12];
    let sl_const = simple_logistic_regression(&x_const, &y, &[], 0.5, ConfidenceLevel::DEFAULT_95);
    if let Ok(fit) = sl_const
        && let Some(roc) = &fit.roc
    {
        assert_close(roc.auc, 0.5, 1e-12, "constant logistic ROC AUC == 0.5");
        assert_eq!((roc.se, roc.ci, roc.p_value_vs_05), (None, None, None));
        assert_eq!(roc.inference_omission, Some(curvebook_stats_categorical::roc::RocInferenceOmissionReason::ConstantPredictions));
    }
    // Same constant predictions in multiple logistic regression (intercept-only design matrix).
    let ones = curvebook_math::linalg::DenseMatrix::from_row_major(y.len(), 1, vec![1.0; y.len()]).unwrap();
    let mlog_const = curvebook_stats_regression::regression::multiple_logistic_regression(
        &ones,
        &y,
        &[String::from("Intercept")],
        false,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert_close(mlog_const.roc_auc.expect("intercept-only AUC"), 0.5, 1e-12, "intercept-only multiple logistic AUC == 0.5");
}

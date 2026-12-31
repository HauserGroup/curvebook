//! Linear regression, Deming regression, Fieller inverse calibration, and restricted-domain OLS tests.
//!
//! References: Deming (1943); Linnet (1990, 1993); Fieller (1954); Draper & Smith (1998).

use crate::common::exec_lin;
use crate::common::exec_lin_res;
use crate::common::exec_nl;
use crate::common::find_tab;
use crate::common::nl_fast;
use crate::common::xy_pts;
use crate::common::xy_sheet;
use crate::common::xy_sheet_single;
use curvebook_doc::AnalysisKind;
use curvebook_doc::AnalysisSpec;
use curvebook_doc::Cell;
use curvebook_doc::ChecklistStatus;
use curvebook_doc::CiBound;
use curvebook_doc::DataSheet;
use curvebook_doc::LinearRegressionSpec;
use curvebook_doc::NonlinearFitSpec;
use curvebook_doc::ResultCell;
use curvebook_doc::SheetId;
use curvebook_doc::SubcolumnMode;
use curvebook_doc::TableArchetype;
use curvebook_doc::XyTable;
use curvebook_fit::diagnostics::anderson_darling_test_at_alpha;
use curvebook_fit::diagnostics::compute_information_criteria;
use curvebook_fit::diagnostics::dagostino_pearson_test_at_alpha;
use curvebook_fit::diagnostics::lilliefors_ks_test_at_alpha;
use curvebook_fit::diagnostics::replicates_lack_of_fit_at_alpha;
use curvebook_fit::diagnostics::runs_test_at_alpha;
use curvebook_fit::diagnostics::shapiro_wilk_test_at_alpha;
use curvebook_fit::error::FitError;
use curvebook_fit::linear::DemingOptions;
use curvebook_fit::linear::InverseIntervalSet;
use curvebook_fit::linear::SimpleLinearOptions;
use curvebook_fit::linear::compare_linear_lines;
use curvebook_fit::linear::compare_linear_lines_at_alpha;
use curvebook_fit::linear::deming_regression;
use curvebook_fit::linear::interpolate_x_from_y;
use curvebook_fit::linear::simple_linear_regression;
use curvebook_fit::result::execute_analysis;
use curvebook_fit::types::DataPoint;
use curvebook_fit::types::HookContext;
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::student_t_two_sided_isf;
use curvebook_testkit::metrics::assert_approx_eq;
use curvebook_testkit::oracle::{ActualValue, CaseFile};

fn linear_fieller_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/linear_and_fieller.json", include_str!("../oracles/linear_and_fieller.json"))
        .expect("valid linear_and_fieller.json")
}

#[test]
fn fa_sec07_08_deming_rejects_pre_summarized_and_survives_degenerate_loo() {
    let pts_sd: Vec<DataPoint> =
        [(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)].into_iter().map(|(x, y)| DataPoint { sd: Some(0.2), n: Some(3.0), ..DataPoint::xy(x, y) }).collect();
    let err_pts = deming_regression(&pts_sd, &DemingOptions::default()).unwrap_err();
    assert_eq!(err_pts, FitError::RequiresRawReplicates { analysis: "Deming (Model II) linear regression" });
    assert!(err_pts.to_string().contains("Deming") && !err_pts.to_string().contains("robust/outlier/normality"));

    let mut xy_mlh = XyTable::new(SubcolumnMode::MeanLowHigh, 1, 3).unwrap();
    for (r, (x, y)) in [(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)].into_iter().enumerate() {
        xy_mlh.set_x_cell(r, Cell::number(x)).unwrap();
        xy_mlh.data_sets[0].cells[r] = vec![Cell::number(y), Cell::number(y - 0.5), Cell::number(y + 0.5)];
    }
    let sheet_mlh = DataSheet::new(SheetId::new("xy-mlh"), "MLH", TableArchetype::Xy(xy_mlh)).unwrap();
    let dem_lin = LinearRegressionSpec { deming_model_ii: true, ..LinearRegressionSpec::default() };
    let err_mlh = exec_lin_res(&sheet_mlh, dem_lin).unwrap_err();
    assert_eq!(err_mlh, FitError::RequiresRawReplicates { analysis: "Deming (Model II) linear regression" });
    assert!(err_mlh.to_string().contains("Deming") && !err_mlh.to_string().contains("robust/outlier/normality"));

    let mut mv_one_num = curvebook_doc::MultipleVariablesTable::new(2, 3).unwrap();
    mv_one_num.variables[0].lock_role(curvebook_doc::VariableRole::Categorical);
    mv_one_num.variables[1].lock_role(curvebook_doc::VariableRole::Continuous);
    for r in 0..3 {
        mv_one_num.variables[0].cells[r] = Cell::text("A");
        mv_one_num.variables[1].cells[r] = Cell::number((r + 1) as f64);
    }
    let sheet_mv = DataSheet::new(SheetId::new("mv-1num-lin"), "MV1", TableArchetype::MultipleVariables(mv_one_num)).unwrap();
    let err_mv = exec_lin_res(&sheet_mv, LinearRegressionSpec::default()).unwrap_err();
    assert_eq!(err_mv, FitError::InsufficientNumericColumns { required: 2, actual: 1 });
    assert!(err_mv.to_string().contains("numeric variables") && !err_mv.to_string().contains("insufficient observations"));

    let dem = deming_regression(&xy_pts(&[1.0, 1.0, 3.0], &[2.0, 2.0, 6.0]), &DemingOptions::default()).unwrap();
    assert_approx_eq(dem.slope, 2.0, 1e-12, 1e-12, "n=3 replicate Deming slope");
    assert_approx_eq(dem.intercept, 0.0, 1e-12, 1e-12, "n=3 replicate Deming intercept");
    assert!(dem.se_slope.is_nan() && dem.se_intercept.is_nan() && dem.ci_slope.0.is_nan() && dem.ci_slope.1.is_nan());

    let sheet_rep = xy_sheet_single("xy-dem3", "Dem3", "M", &[1.0, 1.0, 3.0], &[2.0, 2.0, 6.0]);
    let rs = exec_lin(&sheet_rep, dem_lin);
    assert!(rs.validate().is_ok());
    assert_eq!(
        find_tab(&rs, "deming_summary").rows[4][0],
        ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable }
    );
}

#[test]
fn fa_sec07_15_linear_and_ic_contracts_match_docstrings() {
    let orig = simple_linear_regression(
        &xy_pts(&[1.0, 2.0, 3.0, 4.0], &[2.1, 3.9, 6.1, 8.0]),
        &SimpleLinearOptions { force_through_origin: true, ..Default::default() },
    )
    .unwrap();
    assert!(orig.r.is_nan() && orig.x_intercept.is_none());

    let flat = simple_linear_regression(&xy_pts(&[1.0, 2.0, 3.0, 4.0], &[5.0; 4]), &SimpleLinearOptions::default()).unwrap();
    assert!(flat.r.is_nan());

    let line_a = xy_pts(&[1.0, 2.0, 3.0, 4.0], &[2.0, 4.0, 6.0, 8.0]);
    let line_b = xy_pts(&[1.0, 2.0, 3.0, 4.0], &[10.1, 20.0, 29.9, 40.1]);
    let cmp = compare_linear_lines(&[&line_a, &line_b], false).unwrap();
    assert!(cmp.slopes_significantly_different);
    assert!(
        cmp.f_intercepts.is_some_and(f64::is_finite)
            && cmp.df_intercepts == Some((1, 5))
            && cmp.p_intercepts.is_some_and(|p| p.is_finite() && (0.0..=1.0).contains(&p))
            && cmp.intercepts_significantly_different.is_some()
    );

    for bad_ss in [-1.0, f64::NAN, f64::INFINITY] {
        assert!(matches!(compute_information_criteria(bad_ss, 10, 2), Err(FitError::InvalidParameter { name: "ss", .. })));
    }
}

#[test]
fn audit_53_linear_slope_ci_label_uses_confidence_level() {
    let sheet = xy_sheet_single("xy-53", "Linear CI", "Y", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0], &[2.3, 4.1, 6.4, 7.7, 10.6, 11.8, 14.5, 15.6]);
    let run = |deming: bool, pct: f64| {
        let mut spec = AnalysisSpec::new(
            "res",
            sheet.id.clone(),
            AnalysisKind::LinearRegression(LinearRegressionSpec { deming_model_ii: deming, ..Default::default() }),
        )
        .unwrap();
        spec.confidence_level = ConfidenceLevel::new(pct).unwrap();
        execute_analysis(&spec, &sheet, &HookContext::default()).unwrap()
    };

    let rs_99 = run(false, 99.0);
    let tab_99 = find_tab(&rs_99, "linear_summary");
    assert!(tab_99.row_labels.contains(&"99% CI Slope".to_owned()) && !tab_99.row_labels.contains(&"95% CI Slope".to_owned()));
    let ci_idx = tab_99.row_labels.iter().position(|l| l == "99% CI Slope").unwrap();
    let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo99), upper: CiBound::Finite(hi99) } = tab_99.rows[ci_idx][0] else {
        panic!("expected finite 99% CI");
    };
    let oracles = linear_fieller_oracles();
    oracles.assert_case("ols_slope_ci_99", &[("ci_lo", ActualValue::from(lo99)), ("ci_hi", ActualValue::from(hi99))]);

    assert!(find_tab(&run(false, 90.0), "linear_summary").row_labels.contains(&"90% CI Slope".to_owned()));
    let rs_dem = run(true, 99.0);
    let tab_dem = find_tab(&rs_dem, "deming_summary");
    assert!(tab_dem.row_labels.contains(&"99% CI Slope".to_owned()) && tab_dem.row_labels.contains(&"99% CI Intercept".to_owned()));
}

fn cross_points(dx: f64, dy: f64) -> Vec<DataPoint> {
    [-3.0_f64, -1.0, 1.0, 3.0]
        .into_iter()
        .flat_map(|xk| {
            let yk = 1.0 + 2.0 * xk;
            [DataPoint::xy(xk + dx, yk), DataPoint::xy(xk - dx, yk), DataPoint::xy(xk, yk + dy), DataPoint::xy(xk, yk - dy)]
        })
        .collect()
}

#[test]
fn deming_lambda_sigma_x2_over_sigma_y2_reproducer() {
    for (dx, dy, lam, ols_cap) in [(1.0, 2.0, 0.25, 1.95), (2.0, 1.0, 4.0, 1.85)] {
        let pts = cross_points(dx, dy);
        let dem = deming_regression(&pts, &DemingOptions { variance_ratio_lambda: lam, ..Default::default() }).unwrap();
        assert_approx_eq(dem.slope, 2.0, 1e-12, 1e-12, &format!("lam={lam} slope"));
        assert_approx_eq(dem.intercept, 1.0, 1e-12, 1e-12, &format!("lam={lam} int"));
        assert_approx_eq(dem.lambda, lam, 1e-15, 1e-15, &format!("lam={lam}"));
        assert!(simple_linear_regression(&pts, &SimpleLinearOptions::default()).unwrap().slope < ols_cap);
    }
}

#[test]
fn deming_50_digit_oracles_across_lambda_and_ols_limits() {
    let xs = [1.2, 2.1, 2.9, 4.3, 5.0, 6.2, 7.1, 8.4, 9.1, 10.5];
    let ys = [2.9, 5.4, 6.1, 9.8, 10.3, 13.7, 14.2, 18.1, 18.4, 22.3];
    let pts = xy_pts(&xs, &ys);

    let oracles = linear_fieller_oracles();
    let cases = [
        ("deming_50_digit_lam_0_25", 0.25_f64),
        ("deming_50_digit_lam_0_5", 0.5),
        ("deming_50_digit_lam_1_0", 1.0),
        ("deming_50_digit_lam_2_0", 2.0),
        ("deming_50_digit_lam_4_0", 4.0),
    ];

    let mut prev_slope = 0.0_f64;
    for (case_id, lam) in cases {
        let res = deming_regression(&pts, &DemingOptions { variance_ratio_lambda: lam, ..Default::default() }).unwrap();
        oracles.assert_case(
            case_id,
            &[
                ("slope", ActualValue::from(res.slope)),
                ("intercept", ActualValue::from(res.intercept)),
                ("sy_x", ActualValue::from(res.sy_x)),
                ("se_slope", ActualValue::from(res.se_slope)),
                ("se_intercept", ActualValue::from(res.se_intercept)),
                ("ci_slope_lo", ActualValue::from(res.ci_slope.0)),
                ("ci_slope_hi", ActualValue::from(res.ci_slope.1)),
                ("ci_intercept_lo", ActualValue::from(res.ci_intercept.0)),
                ("ci_intercept_hi", ActualValue::from(res.ci_intercept.1)),
            ],
        );
        assert!(res.slope > prev_slope);
        prev_slope = res.slope;
    }

    let ols_yx = simple_linear_regression(&pts, &SimpleLinearOptions::default()).unwrap();
    let dem_low = deming_regression(&pts, &DemingOptions { variance_ratio_lambda: 1e-12, ..Default::default() }).unwrap();
    assert_approx_eq(dem_low.slope, ols_yx.slope, 1e-10, 1e-10, "low slope");
    assert_approx_eq(dem_low.intercept, ols_yx.intercept, 1e-10, 1e-10, "low int");
    assert_approx_eq(dem_low.sy_x, ols_yx.sy_x, 1e-10, 1e-10, "low sy_x");

    let ols_xy = simple_linear_regression(&xy_pts(&ys, &xs), &SimpleLinearOptions::default()).unwrap();
    let dem_high = deming_regression(&pts, &DemingOptions { variance_ratio_lambda: 1e12, ..Default::default() }).unwrap();
    assert_approx_eq(dem_high.slope, 1.0 / ols_xy.slope, 1e-10, 1e-10, "high slope");
    oracles.assert_case("deming_50_digit_high_lambda_sy_x", &[("sy_x", ActualValue::from(dem_high.sy_x))]);
}

#[test]
fn deming_xy_swap_reciprocity_and_edge_cases() {
    let xs = [1.2, 2.1, 2.9, 4.3, 5.0, 6.2, 7.1, 8.4, 9.1, 10.5];
    let ys = [2.9, 5.4, 6.1, 9.8, 10.3, 13.7, 14.2, 18.1, 18.4, 22.3];
    let (fwd, rev) = (xy_pts(&xs, &ys), xy_pts(&ys, &xs));

    for lam in [0.25_f64, 0.5, 4.0] {
        let f = deming_regression(&fwd, &DemingOptions { variance_ratio_lambda: lam, ..Default::default() }).unwrap();
        let r = deming_regression(&rev, &DemingOptions { variance_ratio_lambda: 1.0 / lam, ..Default::default() }).unwrap();
        assert_approx_eq(f.slope * r.slope, 1.0, 1e-12, 1e-12, "swap slope");
        assert_approx_eq(r.intercept, -f.intercept / f.slope, 1e-11, 1e-11, "swap int");
        assert_approx_eq(r.sy_x, lam.sqrt() * f.sy_x, 1e-12, 1e-12, "swap sy_x");
    }

    let rect = [DataPoint::xy(-2.0, 1.0), DataPoint::xy(-2.0, 3.0), DataPoint::xy(2.0, 1.0), DataPoint::xy(2.0, 3.0)];
    let h_dem = deming_regression(&rect, &DemingOptions { variance_ratio_lambda: 1.0, ..Default::default() }).unwrap();
    assert_approx_eq(h_dem.slope, 0.0, 1e-14, 1e-14, "rect slope");
    assert_approx_eq(h_dem.intercept, 2.0, 1e-14, 1e-14, "rect int");
    for bad in [4.0, 8.0] {
        assert!(matches!(
            deming_regression(&rect, &DemingOptions { variance_ratio_lambda: bad, ..Default::default() }),
            Err(FitError::InvalidParameter { .. })
        ));
    }

    let tri = xy_pts(&[1.0, 2.0, 4.0], &[2.2, 3.8, 8.1]);
    let dem3 = deming_regression(&tri, &DemingOptions { variance_ratio_lambda: 0.25, ..Default::default() }).unwrap();
    assert!(dem3.sy_x.is_finite() && dem3.se_slope.is_finite() && dem3.se_intercept.is_finite());

    assert!(matches!(deming_regression(&[], &Default::default()), Err(FitError::EmptyInput)));
    assert!(matches!(deming_regression(&tri[..2], &Default::default()), Err(FitError::InsufficientData { required: 3, actual: 2 })));
    for bad_lam in [0.0, -0.5, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            deming_regression(&tri, &DemingOptions { variance_ratio_lambda: bad_lam, ..Default::default() }),
            Err(FitError::InvalidParameter { name: "variance_ratio_lambda", .. })
        ));
    }
    assert!(matches!(
        deming_regression(&xy_pts(&[1.0, f64::NAN, 3.0], &[2.0, 4.0, 6.0]), &Default::default()),
        Err(FitError::InvalidParameter { .. })
    ));
}

#[test]
fn inverse_x_from_y_calibration_vs_mean_response_d1_oracles() {
    let cal_x = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let cal_y = [3.1, 4.8, 7.3, 8.7, 11.4, 12.6, 15.2, 16.9];
    let pts = xy_pts(&cal_x, &cal_y);

    let res = simple_linear_regression(
        &pts,
        &SimpleLinearOptions { unknown_y_values: vec![10.0, 15.0], confidence_level: ConfidenceLevel::DEFAULT_95, ..Default::default() },
    )
    .unwrap();
    assert_eq!(res.interpolated_x_from_y.len(), 2);

    let oracles = linear_fieller_oracles();
    let mut pi_pairs = Vec::new();
    for (idx, case_id) in ["fieller_cal_y10_m1", "fieller_cal_y15_m1"].into_iter().enumerate() {
        let it = &res.interpolated_x_from_y[idx];
        let (CiBound::Finite(clo), CiBound::Finite(chi)) = (it.ci_lower, it.ci_upper) else { panic!("finite CI") };
        let (plo, phi) = (it.pred_lower.unwrap(), it.pred_upper.unwrap());
        oracles.assert_case(
            case_id,
            &[
                ("est", ActualValue::from(it.estimate)),
                ("ci_lo", ActualValue::from(clo)),
                ("ci_hi", ActualValue::from(chi)),
                ("pi_lo", ActualValue::from(plo)),
                ("pi_hi", ActualValue::from(phi)),
            ],
        );
        pi_pairs.push((if idx == 0 { 10.0 } else { 15.0 }, plo, phi));
    }

    let s_xx: f64 = cal_x.iter().map(|&x| (x - 4.5).powi(2)).sum();
    let t95 = student_t_two_sided_isf(0.05, 6.0).unwrap();
    for (y0, plo, phi) in pi_pairs {
        for ep in [plo, phi] {
            let rhs = t95 * res.sy_x * (1.0 + 1.0 / 8.0 + (ep - 4.5).powi(2) / s_xx).sqrt();
            assert_approx_eq((y0 - (res.intercept + res.slope * ep)).abs(), rhs, 1e-11, 1e-11, "PI duality");
        }
    }

    let cal_m1 = interpolate_x_from_y(&pts, false, ConfidenceLevel::DEFAULT_95, &[10.0, 15.0], 1).unwrap();
    let cal_m4 = interpolate_x_from_y(&pts, false, ConfidenceLevel::DEFAULT_95, &[10.0, 15.0], 4).unwrap();
    let it0 = &res.interpolated_x_from_y[0];
    assert_eq!(cal_m1[0].mean_response_ci, (it0.ci_lower, it0.ci_upper));
    assert_eq!(cal_m1[0].calibration_pi, (CiBound::Finite(it0.pred_lower.unwrap()), CiBound::Finite(it0.pred_upper.unwrap())));
    let (m4_0_lo, m4_0_hi) = cal_m4[0].calibration_set.finite_bounds().unwrap();
    oracles.assert_case("fieller_cal_y10_m4", &[("pi_lo", ActualValue::from(m4_0_lo)), ("pi_hi", ActualValue::from(m4_0_hi))]);
    assert!(it0.pred_lower.unwrap() < m4_0_lo && m4_0_lo < 4.362_750_432_716_674);
    let (m4_1_lo, m4_1_hi) = cal_m4[1].calibration_set.finite_bounds().unwrap();
    oracles.assert_case("fieller_cal_y15_m4", &[("pi_lo", ActualValue::from(m4_1_lo)), ("pi_hi", ActualValue::from(m4_1_hi))]);

    let cal_99 = interpolate_x_from_y(&pts, false, ConfidenceLevel::PERCENT_99, &[10.0], 4).unwrap();
    assert_eq!(cal_99[0].unknown_replicates, 4);
    let (mc_lo, mc_hi) = cal_99[0].mean_response_set.finite_bounds().unwrap();
    let (pi_lo, pi_hi) = cal_99[0].calibration_set.finite_bounds().unwrap();
    oracles.assert_case(
        "fieller_cal_y10_m4_99pct",
        &[
            ("ci_lo", ActualValue::from(mc_lo)),
            ("ci_hi", ActualValue::from(mc_hi)),
            ("pi_lo", ActualValue::from(pi_lo)),
            ("pi_hi", ActualValue::from(pi_hi)),
        ],
    );

    let neg = interpolate_x_from_y(
        &xy_pts(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[17.8, 15.1, 12.4, 8.9, 6.2, 3.0]),
        false,
        ConfidenceLevel::DEFAULT_95,
        &[10.0],
        3,
    )
    .unwrap();
    let ((ncl, nch), (npl, nph)) = (neg[0].mean_response_set.finite_bounds().unwrap(), neg[0].calibration_set.finite_bounds().unwrap());
    oracles.assert_case(
        "fieller_cal_neg_slope_m3",
        &[
            ("est", ActualValue::from(neg[0].estimate)),
            ("ci_lo", ActualValue::from(ncl)),
            ("ci_hi", ActualValue::from(nch)),
            ("pi_lo", ActualValue::from(npl)),
            ("pi_hi", ActualValue::from(nph)),
        ],
    );

    let orig = interpolate_x_from_y(&pts, true, ConfidenceLevel::DEFAULT_95, &[10.0, 0.0], 4).unwrap();
    let ((ocl, och), (opl, oph)) = (orig[0].mean_response_set.finite_bounds().unwrap(), orig[0].calibration_set.finite_bounds().unwrap());
    oracles.assert_case(
        "fieller_cal_origin_y10_m4",
        &[("ci_lo", ActualValue::from(ocl)), ("ci_hi", ActualValue::from(och)), ("pi_lo", ActualValue::from(opl)), ("pi_hi", ActualValue::from(oph))],
    );
    assert_eq!(orig[1].mean_response_set.finite_bounds(), Some((0.0, 0.0)));
    let (zlo, zhi) = orig[1].calibration_set.finite_bounds().unwrap();
    assert!(zlo < 0.0 && zhi > 0.0 && (zlo + zhi).abs() < 1e-14);

    let raw_rep = xy_pts(&[1.0, 1.0, 2.0, 2.0, 3.0, 3.0], &[2.9, 3.3, 4.8, 5.2, 6.7, 7.5]);
    let sum_pts = vec![
        DataPoint { sd: Some(0.4_f64.hypot(0.0) / 2.0_f64.sqrt()), n: Some(2.0), ..DataPoint::xy(1.0, 3.1) },
        DataPoint { sd: Some(0.4_f64.hypot(0.0) / 2.0_f64.sqrt()), n: Some(2.0), ..DataPoint::xy(2.0, 5.0) },
        DataPoint { sd: Some(0.8_f64.hypot(0.0) / 2.0_f64.sqrt()), n: Some(2.0), ..DataPoint::xy(3.0, 7.1) },
    ];
    let (cal_raw, cal_sum) = (
        interpolate_x_from_y(&raw_rep, false, ConfidenceLevel::DEFAULT_95, &[5.5], 2).unwrap(),
        interpolate_x_from_y(&sum_pts, false, ConfidenceLevel::DEFAULT_95, &[5.5], 2).unwrap(),
    );
    assert_approx_eq(cal_raw[0].estimate, cal_sum[0].estimate, 1e-13, 1e-13, "raw vs sum est");
    assert_approx_eq(cal_raw[0].fieller_g, cal_sum[0].fieller_g, 1e-13, 1e-13, "raw vs sum g");
    let ((rl, ru), (sl, su)) = (cal_raw[0].calibration_set.finite_bounds().unwrap(), cal_sum[0].calibration_set.finite_bounds().unwrap());
    assert_approx_eq(rl, sl, 1e-12, 1e-12, "raw vs sum lo");
    assert_approx_eq(ru, su, 1e-12, 1e-12, "raw vs sum hi");
}

#[test]
fn inverse_x_from_y_fieller_regimes_g_eq_1_and_gt_1_and_edges() {
    let weak_pts = xy_pts(&[1.0, 2.0, 3.0, 4.0, 5.0], &[2.0, 0.0, 4.0, 1.0, 3.5]);
    let weak_cal = interpolate_x_from_y(&weak_pts, false, ConfidenceLevel::DEFAULT_95, &[2.1, 8.0, 15.0, -10.0], 1).unwrap();
    assert!(weak_cal[0].fieller_g > 20.0);
    assert_eq!(
        (&weak_cal[0].mean_response_set, &weak_cal[0].calibration_set, weak_cal[0].calibration_pi),
        (&InverseIntervalSet::AllReals, &InverseIntervalSet::AllReals, (CiBound::Open, CiBound::Open))
    );

    let oracles = linear_fieller_oracles();
    let InverseIntervalSet::TwoRays { left_upper: l8, right_lower: r8 } = weak_cal[1].mean_response_set else { panic!("expected TwoRays") };
    oracles.assert_case("fieller_weak_y8_two_rays", &[("left_upper", ActualValue::from(l8)), ("right_lower", ActualValue::from(r8))]);
    assert!(
        weak_cal[1].mean_response_set.contains(l8) && weak_cal[1].mean_response_set.contains(-10.0) && !weak_cal[1].mean_response_set.contains(3.0)
    );
    assert_eq!(weak_cal[1].calibration_set, InverseIntervalSet::AllReals);

    for (idx, case_id) in [(2, "fieller_weak_y15_two_rays"), (3, "fieller_weak_y_neg10_two_rays")] {
        let InverseIntervalSet::TwoRays { left_upper: ml, right_lower: mr } = weak_cal[idx].mean_response_set else { panic!("mean TwoRays") };
        let InverseIntervalSet::TwoRays { left_upper: cl, right_lower: cr } = weak_cal[idx].calibration_set else { panic!("cal TwoRays") };
        oracles.assert_case(
            case_id,
            &[
                ("mean_left_upper", ActualValue::from(ml)),
                ("mean_right_lower", ActualValue::from(mr)),
                ("cal_left_upper", ActualValue::from(cl)),
                ("cal_right_lower", ActualValue::from(cr)),
            ],
        );
        assert!(ml < cl && cr < mr && weak_cal[idx].calibration_set.contains(ml) && weak_cal[idx].calibration_set.contains(mr));
    }

    let weak_ols = simple_linear_regression(&weak_pts, &SimpleLinearOptions { unknown_y_values: vec![2.1, 15.0], ..Default::default() }).unwrap();
    for item in &weak_ols.interpolated_x_from_y {
        assert_eq!((item.ci_lower, item.ci_upper, item.pred_lower, item.pred_upper), (CiBound::Open, CiBound::Open, None, None));
    }

    let conf80 = ConfidenceLevel::new(80.0).unwrap();
    let half_pts = xy_pts(&[-2.0, -2.0, 2.0, 2.0], &[-3.5, -0.5, 3.5, 0.5]);
    let half_m1 = interpolate_x_from_y(&half_pts, false, conf80, &[5.0, -5.0, 0.0, 1.0], 1).unwrap();
    assert_approx_eq(half_m1[0].fieller_g, 1.0, 1e-13, 1e-13, "exact g == 1");
    let InverseIntervalSet::HalfLine { lower: Some(h0_ml), upper: None } = half_m1[0].mean_response_set else { panic!("HalfLine") };
    let InverseIntervalSet::HalfLine { lower: Some(h0_cl), upper: None } = half_m1[0].calibration_set else { panic!("HalfLine") };
    let (CiBound::Finite(ci_h0), CiBound::Open) = half_m1[0].mean_response_ci else { panic!("Finite/Open") };
    let (CiBound::Finite(pi_h0), CiBound::Open) = half_m1[0].calibration_pi else { panic!("Finite/Open") };
    assert_approx_eq(h0_ml, 2.1, 1e-12, 1e-12, "g=1 y0=5 mean lo");
    assert_approx_eq(h0_cl, 0.5, 1e-12, 1e-12, "g=1 y0=5 cal lo");
    assert_approx_eq(ci_h0, 2.1, 1e-12, 1e-12, "g=1 mean ci");
    assert_approx_eq(pi_h0, 0.5, 1e-12, 1e-12, "g=1 cal pi");

    let InverseIntervalSet::HalfLine { lower: None, upper: Some(h1_mh) } = half_m1[1].mean_response_set else { panic!("HalfLine") };
    let InverseIntervalSet::HalfLine { lower: None, upper: Some(h1_ch) } = half_m1[1].calibration_set else { panic!("HalfLine") };
    assert_approx_eq(h1_mh, -2.1, 1e-12, 1e-12, "g=1 y0=-5 mean hi");
    assert_approx_eq(h1_ch, -0.5, 1e-12, 1e-12, "g=1 y0=-5 cal hi");
    assert_eq!((&half_m1[2].mean_response_set, &half_m1[2].calibration_set), (&InverseIntervalSet::AllReals, &InverseIntervalSet::AllReals));

    let InverseIntervalSet::HalfLine { lower: Some(h3_ml), upper: None } = half_m1[3].mean_response_set else { panic!("HalfLine") };
    let InverseIntervalSet::HalfLine { lower: Some(h3_cl), upper: None } = half_m1[3].calibration_set else { panic!("HalfLine") };
    assert_approx_eq(h3_ml, -1.5, 1e-12, 1e-12, "g=1 y0=1 mean lo");
    assert_approx_eq(h3_cl, -9.5, 1e-12, 1e-12, "g=1 y0=1 cal lo");

    let half_m4 = interpolate_x_from_y(&half_pts, false, conf80, &[5.0], 4).unwrap();
    let InverseIntervalSet::HalfLine { lower: Some(hm4_lo), upper: None } = half_m4[0].calibration_set else { panic!("HalfLine") };
    assert_approx_eq(hm4_lo, 1.7, 1e-12, 1e-12, "g=1 m=4 lo");

    let exact_pts = xy_pts(&[1.0, 2.0, 3.0, 4.0], &[3.0, 5.0, 7.0, 9.0]);
    let exact_cal = interpolate_x_from_y(&exact_pts, false, ConfidenceLevel::DEFAULT_95, &[6.0], 1).unwrap();
    assert_eq!(
        (exact_cal[0].fieller_g, &exact_cal[0].mean_response_set, &exact_cal[0].calibration_set),
        (0.0, &InverseIntervalSet::Bounded { lower: 2.5, upper: 2.5 }, &InverseIntervalSet::Bounded { lower: 2.5, upper: 2.5 })
    );

    let flat_cal = interpolate_x_from_y(&xy_pts(&[1.0, 2.0, 3.0, 4.0], &[5.0; 4]), false, ConfidenceLevel::DEFAULT_95, &[5.0, 6.0], 1).unwrap();
    assert!(
        flat_cal.iter().all(|c| c.estimate.is_nan()
            && c.mean_response_set == InverseIntervalSet::Undefined
            && c.calibration_set == InverseIntervalSet::Undefined)
    );

    let edge_ys = simple_linear_regression(
        &exact_pts,
        &SimpleLinearOptions {
            unknown_y_values: vec![f64::NAN, f64::INFINITY],
            unknown_x_values: vec![f64::NAN, f64::NEG_INFINITY],
            ..Default::default()
        },
    )
    .unwrap();
    for item in edge_ys.interpolated_x_from_y.iter().chain(&edge_ys.interpolated_y_from_x) {
        assert!(
            item.estimate.is_nan()
                && (item.ci_lower, item.ci_upper) == (CiBound::Open, CiBound::Open)
                && item.pred_lower.is_none()
                && item.pred_upper.is_none()
        );
    }
    assert!(matches!(
        interpolate_x_from_y(&exact_pts, false, ConfidenceLevel::DEFAULT_95, &[5.0], 0),
        Err(FitError::InvalidParameter { name: "unknown_replicates", .. })
    ));
}

#[test]
fn restricted_linear_fit_matches_terminal_phase_ols_oracle() {
    let points = xy_pts(&[0.0, 10.0, 12.0, 14.0, 16.0, 20.0], &[90.0, 24.0, 26.0, 30.0, 36.0, -100.0]);
    let mut opts = SimpleLinearOptions { x_range_filter: Some((Some(10.0), Some(16.0))), band_grid_points: 4, ..Default::default() };
    let fit = simple_linear_regression(&points, &opts).unwrap();
    assert_eq!((fit.n, fit.n_excluded_by_range, fit.df_residual), (4, 2, 2));
    assert_approx_eq(fit.slope, 2.0, 1e-12, 0.0, "slope");
    assert_approx_eq(fit.intercept, 3.0, 1e-12, 0.0, "int");
    assert_approx_eq(fit.rss, 4.0, 1e-12, 0.0, "RSS");
    assert_approx_eq(fit.r_squared, 20.0 / 21.0, 1e-12, 0.0, "R2");
    assert_eq!(fit.residuals.iter().map(|p| (p.x, p.residual)).collect::<Vec<_>>(), [(10.0, 1.0), (12.0, -1.0), (14.0, -1.0), (16.0, 1.0)]);
    assert_eq!(fit.bands.iter().map(|p| p.x).collect::<Vec<_>>(), [10.0, 12.0, 14.0, 16.0]);

    opts.plot_x_range = Some((None, Some(19.0)));
    let ext = simple_linear_regression(&points, &opts).unwrap();
    assert_eq!(ext.bands.iter().map(|p| p.x).collect::<Vec<_>>(), [10.0, 13.0, 16.0, 19.0]);
    assert_eq!((ext.residuals, ext.r_squared), (fit.residuals, fit.r_squared));
}

#[test]
fn restricted_linear_fit_counts_replicates_and_validates_bounds() {
    let mut points = xy_pts(&[0.0, 11.0, 13.0, 15.0], &[9.0, 25.0, 29.0, 33.0]);
    (points[0].n, points[1].n) = (Some(7.0), Some(3.0));
    let mut opts = SimpleLinearOptions { x_range_filter: Some((Some(10.0), None)), ..Default::default() };

    let fit = simple_linear_regression(&points, &opts).unwrap();
    assert_eq!((fit.n, fit.n_excluded_by_range, fit.df_residual), (5, 7, 3));
    assert_eq!((fit.bands.first().map(|p| p.x), fit.bands.last().map(|p| p.x)), (Some(10.0), Some(15.0)));

    opts.x_range_filter = Some((Some(20.0), None));
    assert!(matches!(simple_linear_regression(&points, &opts), Err(FitError::EmptyInput)));
    opts.x_range_filter = Some((Some(12.0), None));
    assert!(matches!(simple_linear_regression(&points, &opts), Err(FitError::InsufficientData { required: 3, actual: 2 })));
    for range in [(Some(f64::NAN), None), (None, Some(f64::INFINITY)), (Some(15.0), Some(11.0))] {
        opts.x_range_filter = Some(range);
        assert!(matches!(simple_linear_regression(&points, &opts), Err(FitError::InvalidParameter { name: "x_range_filter", .. })));
    }
    opts.x_range_filter = None;
    for range in [(Some(99.0), None), (None, Some(f64::MAX))] {
        opts.plot_x_range = Some(range);
        assert!(matches!(simple_linear_regression(&points, &opts), Err(FitError::InvalidParameter { name: "plot_x_range", .. })));
    }
}

#[test]
fn ancova_computes_intercepts_when_slopes_differ_and_respects_alpha_and_stars() {
    // Two lines with moderate slope difference (e orthogonal to 1 and x) so F = 7.467 on (1, 8) => p_slopes ≈ 0.0257 in (0.01, 0.05).
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let e = [0.5, -1.0, 0.5, 0.5, -1.0, 0.5];
    let y_a: [f64; 6] = std::array::from_fn(|i| 2.0 * xs[i] + e[i]);
    let y_b: [f64; 6] = std::array::from_fn(|i| 2.8 * xs[i] + 2.0 + e[i]);
    let line_a = xy_pts(&xs, &y_a);
    let line_b = xy_pts(&xs, &y_b);

    let cmp_95 = compare_linear_lines_at_alpha(&[&line_a, &line_b], false, 0.05).unwrap();
    let cmp_99 = compare_linear_lines_at_alpha(&[&line_a, &line_b], false, 0.01).unwrap();
    assert!(cmp_95.p_slopes > 0.01 && cmp_95.p_slopes < 0.05, "expected 0.01 < p_slopes < 0.05, got {}", cmp_95.p_slopes);
    assert!(cmp_95.slopes_significantly_different);
    assert!(!cmp_99.slopes_significantly_different);
    // Equal-intercepts ANCOVA is always computed when !force_through_origin, even when p_slopes < 0.05.
    assert!(cmp_95.f_intercepts.is_some_and(f64::is_finite));
    assert!(cmp_95.p_intercepts.is_some_and(|p| p.is_finite() && (0.0..=1.0).contains(&p)));
    assert_eq!(cmp_95.f_intercepts, cmp_99.f_intercepts);
    assert_eq!(cmp_95.p_intercepts, cmp_99.p_intercepts);
    assert_eq!(cmp_95.intercepts_significantly_different, Some(cmp_95.p_intercepts.unwrap() < 0.05));
    assert_eq!(cmp_99.intercepts_significantly_different, Some(cmp_99.p_intercepts.unwrap() < 0.01));

    for bad_alpha in [f64::NAN, f64::INFINITY, 0.0, -0.05, 1.0, 1.5] {
        assert!(matches!(
            compare_linear_lines_at_alpha(&[&line_a, &line_b], false, bad_alpha),
            Err(FitError::InvalidParameter { name: "alpha", .. })
        ));
    }

    // Build a 2-dataset XY table and verify execute_analysis ANCOVA tab headers, rows, footnote, and stars.
    let sheet = xy_sheet("xy-ancova-opt-stars", "ANCOVA", &xs, &[("Line A", &y_a), ("Line B", &y_b)]);

    let run = |conf_pct: f64, show_stars: bool| {
        let mut spec = AnalysisSpec::new("ancova-res", sheet.id.clone(), AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
        spec.confidence_level = ConfidenceLevel::new(conf_pct).unwrap();
        spec.show_significance_stars = show_stars;
        execute_analysis(&spec, &sheet, &HookContext::default()).unwrap()
    };

    // Default: show_significance_stars == false -> no "Significantly different?" column, empty stars, caution footnote at 95% CI.
    let rs_95_default = run(95.0, false);
    assert!(!rs_95_default.analysis.show_significance_stars);
    let cmp_tab = find_tab(&rs_95_default, "linear_comparison");
    assert_eq!(cmp_tab.column_headers, vec!["F", "DFn, DFd", "P value"]);
    assert_eq!(cmp_tab.row_labels, vec!["Are slopes equal?", "Are intercepts equal?"]);
    assert!(
        cmp_tab.footnotes.iter().any(|f| f.contains("interpret the equal-intercepts comparison with caution")),
        "expected parallel-lines caution footnote when p_slopes < alpha"
    );
    for tab in [&rs_95_default.tabs[0], cmp_tab] {
        for row in &tab.rows {
            for cell in row {
                if let ResultCell::PValue { stars, .. } = cell {
                    assert!(stars.is_empty(), "stars must be empty when show_significance_stars is false, got {stars:?}");
                }
            }
        }
    }

    // Opt-in stars at 95% CI: "Significantly different?" column present and slope row gets "*" (p in (0.01, 0.05)).
    let rs_95_stars = run(95.0, true);
    let cmp_tab_95_stars = find_tab(&rs_95_stars, "linear_comparison");
    assert_eq!(cmp_tab_95_stars.column_headers, vec!["F", "DFn, DFd", "P value", "Significantly different?"]);
    assert_eq!(cmp_tab_95_stars.rows[0][3], ResultCell::Boolean(true));
    let ResultCell::PValue { stars: slope_stars_95, .. } = &cmp_tab_95_stars.rows[0][2] else {
        panic!("expected PValue cell for slopes");
    };
    assert_eq!(slope_stars_95, "*");

    // At 99% CI (alpha = 0.01): p_slopes > 0.01 -> no caution footnote, boolean is false, and opt-in stars is "ns".
    let rs_99_stars = run(99.0, true);
    let cmp_tab_99_stars = find_tab(&rs_99_stars, "linear_comparison");
    assert!(!cmp_tab_99_stars.footnotes.iter().any(|f| f.contains("interpret the equal-intercepts comparison with caution")));
    assert_eq!(cmp_tab_99_stars.rows[0][3], ResultCell::Boolean(false));
    let ResultCell::PValue { stars: slope_stars_99, .. } = &cmp_tab_99_stars.rows[0][2] else {
        panic!("expected PValue cell for slopes");
    };
    assert_eq!(slope_stars_99, "ns");
}

#[test]
fn diagnostics_and_nonlinear_pvalues_respect_alpha_and_show_significance_stars() {
    // 1. Direct *_at_alpha diagnostic helpers flip their boolean verdict across p_value without changing statistic/p_value.
    let runs_res = [1.0, 1.0, 1.0, 1.0, -1.0, -1.0, -1.0, -1.0, 1.0, -1.0];
    let r_tight = runs_test_at_alpha(&runs_res, 0.001);
    let r_loose = runs_test_at_alpha(&runs_res, 0.999);
    assert_eq!(r_tight.p_too_few_runs, r_loose.p_too_few_runs);
    assert!(!r_tight.deviates_significantly && r_loose.deviates_significantly);

    let lof_pts = vec![
        DataPoint::xy(1.0, 1.0),
        DataPoint::xy(1.0, 1.5),
        DataPoint::xy(2.0, 3.0),
        DataPoint::xy(2.0, 3.4),
        DataPoint::xy(3.0, 8.0),
        DataPoint::xy(3.0, 8.5),
    ];
    let lof_base = replicates_lack_of_fit_at_alpha(&lof_pts, 4.0, 4, 0.05).unwrap();
    let lof_tight = replicates_lack_of_fit_at_alpha(&lof_pts, 4.0, 4, lof_base.p_value * 0.5).unwrap();
    let lof_loose = replicates_lack_of_fit_at_alpha(&lof_pts, 4.0, 4, (lof_base.p_value + 1.0) * 0.5).unwrap();
    assert!(!lof_tight.significant_lack_of_fit && lof_loose.significant_lack_of_fit);

    let skewed = [-1.2, -0.9, -0.7, -0.5, -0.4, -0.2, -0.1, 0.0, 0.2, 0.6, 1.4, 3.8];
    for (name, tight, loose) in [
        ("sw", shapiro_wilk_test_at_alpha(&skewed, 1e-6).unwrap(), shapiro_wilk_test_at_alpha(&skewed, 0.999).unwrap()),
        ("dp", dagostino_pearson_test_at_alpha(&skewed, 1e-6).unwrap(), dagostino_pearson_test_at_alpha(&skewed, 0.999).unwrap()),
        ("ad", anderson_darling_test_at_alpha(&skewed, 1e-6).unwrap(), anderson_darling_test_at_alpha(&skewed, 0.999).unwrap()),
        ("ks", lilliefors_ks_test_at_alpha(&skewed, 1e-6).unwrap(), lilliefors_ks_test_at_alpha(&skewed, 0.999).unwrap()),
    ] {
        assert_eq!(tight.p_value, loose.p_value, "{name}");
        assert!(tight.passed && !loose.passed, "{name} should flip passed across p={}", tight.p_value);
    }

    // 2. End-to-end nonlinear execute_analysis respects show_significance_stars (empty by default, populated when enabled).
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0];
    let ys = [1.0, 2.1, 3.0, 3.9, 5.2, 5.8, 7.1, 7.9, 9.2, 9.8, 11.1, 12.0];
    let sheet = xy_sheet_single("xy-nl-stars", "NL Stars", "Y", &xs, &ys);
    let nl_spec = nl_fast("straight_line");

    let mut spec_default = AnalysisSpec::new("nl-default", sheet.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl_spec.clone()))).unwrap();
    spec_default.confidence_level = ConfidenceLevel::DEFAULT_95;
    let rs_default = execute_analysis(&spec_default, &sheet, &HookContext::default()).unwrap();
    let gof_default = find_tab(&rs_default, "nonlinear_gof");
    let mut saw_pvalue = false;
    for row in &gof_default.rows {
        for cell in row {
            if let ResultCell::PValue { stars, .. } = cell {
                saw_pvalue = true;
                assert!(stars.is_empty(), "default nonlinear PValue cell must have empty stars, got {stars:?}");
            }
        }
    }
    assert!(saw_pvalue, "expected at least one PValue cell in nonlinear_gof tab");

    let mut spec_stars = AnalysisSpec::new("nl-stars", sheet.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl_spec))).unwrap();
    spec_stars.confidence_level = ConfidenceLevel::DEFAULT_95;
    spec_stars.show_significance_stars = true;
    let rs_stars = execute_analysis(&spec_stars, &sheet, &HookContext::default()).unwrap();
    let gof_stars = find_tab(&rs_stars, "nonlinear_gof");
    let mut saw_nonempty_stars = false;
    for row in &gof_stars.rows {
        for cell in row {
            if let ResultCell::PValue { stars, .. } = cell
                && !stars.is_empty()
            {
                saw_nonempty_stars = true;
            }
        }
    }
    assert!(saw_nonempty_stars, "expected populated stars in nonlinear_gof when show_significance_stars is true");
}

#[test]
fn working_hotelling_simultaneous_bands_match_r_4_6_1_oracle_and_edge_cases() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, DataSheet, LinearRegressionSpec, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_fit::linear::{SimpleLinearOptions, simple_linear_regression, working_hotelling_multiplier};
    use curvebook_fit::{DataPoint, FitError, execute_linear_analysis};
    use curvebook_math::ConfidenceLevel;
    use curvebook_testkit::oracle::{ActualValue, CaseFile};

    let oracles = CaseFile::from_json_str("crates/fit/tests/oracles/linear_wh_deming.json", include_str!("../oracles/linear_wh_deming.json"))
        .expect("valid linear_wh_deming.json");

    for case_id in ["working_hotelling_95", "working_hotelling_99", "working_hotelling_fixed_point_95"] {
        let case = oracles.case(case_id).unwrap();
        let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
        let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
        let x_eval = case.input_f64_vec(&oracles.file, "x_eval").unwrap();
        let conf_pct = case.input_f64(&oracles.file, "confidence_percent").unwrap();
        let conf = ConfidenceLevel::from_percent(conf_pct).unwrap();
        let fixed_pt = if case_id.contains("fixed_point") {
            Some((case.input_f64(&oracles.file, "fixed_x0").unwrap(), case.input_f64(&oracles.file, "fixed_y0").unwrap()))
        } else {
            None
        };
        let pts: Vec<DataPoint> = xs.iter().zip(&ys).map(|(&x, &y)| DataPoint::xy(x, y)).collect();

        let wh_res = simple_linear_regression(
            &pts,
            &SimpleLinearOptions {
                fixed_point: fixed_pt,
                confidence_level: conf,
                compute_bands: true,
                working_hotelling_bands: true,
                band_grid_points: x_eval.len(),
                plot_x_range: Some((Some(x_eval[0]), Some(*x_eval.last().unwrap()))),
                ..SimpleLinearOptions::default()
            },
        )
        .unwrap();
        let pt_res = simple_linear_regression(
            &pts,
            &SimpleLinearOptions {
                fixed_point: fixed_pt,
                confidence_level: conf,
                compute_bands: true,
                working_hotelling_bands: false,
                band_grid_points: x_eval.len(),
                plot_x_range: Some((Some(x_eval[0]), Some(*x_eval.last().unwrap()))),
                ..SimpleLinearOptions::default()
            },
        )
        .unwrap();

        assert!(wh_res.working_hotelling_bands);
        assert!(!pt_res.working_hotelling_bands);
        let w_mult = wh_res.band_critical_multiplier.unwrap();
        let y_hat: Vec<f64> = wh_res.bands.iter().map(|p| p.y).collect();
        let wh_lo: Vec<f64> = wh_res.bands.iter().map(|p| p.ci_lower.unwrap()).collect();
        let wh_hi: Vec<f64> = wh_res.bands.iter().map(|p| p.ci_upper.unwrap()).collect();
        let pt_lo: Vec<f64> = pt_res.bands.iter().map(|p| p.ci_lower.unwrap()).collect();
        let pt_hi: Vec<f64> = pt_res.bands.iter().map(|p| p.ci_upper.unwrap()).collect();
        let pi_lo: Vec<f64> = wh_res.bands.iter().map(|p| p.pred_lower.unwrap()).collect();
        let pi_hi: Vec<f64> = wh_res.bands.iter().map(|p| p.pred_upper.unwrap()).collect();

        oracles.assert_case(
            case_id,
            &[
                ("w_mult", ActualValue::from(w_mult)),
                ("y_hat", ActualValue::from(y_hat)),
                ("wh_lo", ActualValue::from(wh_lo.clone())),
                ("wh_hi", ActualValue::from(wh_hi.clone())),
                ("pt_lo", ActualValue::from(pt_lo.clone())),
                ("pt_hi", ActualValue::from(pt_hi.clone())),
                ("pi_lo", ActualValue::from(pi_lo)),
                ("pi_hi", ActualValue::from(pi_hi)),
            ],
        );
        // Simultaneous band is strictly wider than pointwise when unconstrained (p = 2).
        if fixed_pt.is_none() {
            for i in 0..wh_lo.len() {
                assert!(wh_lo[i] < pt_lo[i] && wh_hi[i] > pt_hi[i], "WH band must strictly enclose pointwise band at idx {i}");
            }
        }
    }

    // End-to-end ResultSheet emits WorkingHotellingMultiplier scalar and footnote.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    for (r, (x, y)) in [(1.0, 2.2), (2.0, 4.1), (3.0, 6.3), (4.0, 8.0), (5.0, 10.4)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new("xy-wh", "WH", TableArchetype::Xy(xy)).unwrap();
    let lin_spec = LinearRegressionSpec { confidence_bands: true, working_hotelling_bands: true, ..LinearRegressionSpec::default() };
    let spec = AnalysisSpec::new("res-wh", ds.id.clone(), AnalysisKind::LinearRegression(lin_spec)).unwrap();
    let rs = execute_linear_analysis(&spec, &lin_spec, &ds).unwrap();
    let mult_scalar = rs.scalars.iter().find(|s| s.key == "WorkingHotellingMultiplier").expect("WorkingHotellingMultiplier scalar");
    let expected_mult = working_hotelling_multiplier(ConfidenceLevel::DEFAULT_95, 3, false).unwrap();
    assert!((mult_scalar.value - expected_mult).abs() < 1e-12);
    let summary = find_tab(&rs, "linear_summary");
    assert!(summary.footnotes.iter().any(|f| f.contains("Working-Hotelling")));

    // Degenerate edge cases: df = 0, n <= 2, zero variance in X, NaN, ±Inf.
    assert!(matches!(
        working_hotelling_multiplier(ConfidenceLevel::DEFAULT_95, 0, false),
        Err(FitError::InsufficientData { required: 1, actual: 0 })
    ));
    let opts_wh = SimpleLinearOptions { working_hotelling_bands: true, ..SimpleLinearOptions::default() };
    assert!(matches!(
        simple_linear_regression(&[DataPoint::xy(1.0, 2.0), DataPoint::xy(2.0, 4.0)], &opts_wh),
        Err(FitError::InsufficientData { .. })
    ));
    assert!(matches!(
        simple_linear_regression(&[DataPoint::xy(2.0, 1.0), DataPoint::xy(2.0, 2.0), DataPoint::xy(2.0, 3.0)], &opts_wh),
        Err(FitError::InvalidParameter { name: "x", .. })
    ));
    assert!(matches!(
        simple_linear_regression(&[DataPoint::xy(1.0, f64::NAN), DataPoint::xy(2.0, 2.0), DataPoint::xy(3.0, 3.0)], &opts_wh),
        Err(FitError::InvalidParameter { name: "xy", .. })
    ));
    assert!(matches!(
        simple_linear_regression(&[DataPoint::xy(1.0, f64::INFINITY), DataPoint::xy(2.0, 2.0), DataPoint::xy(3.0, 3.0)], &opts_wh),
        Err(FitError::InvalidParameter { name: "xy", .. })
    ));
}

#[test]
fn deming_duplicate_pair_repeatability_matches_r_4_6_1_oracle_and_edge_cases() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, DataSheet, LinearRegressionSpec, SubcolumnMode, TableArchetype, XColumnMode, XyTable};
    use curvebook_fit::linear::{deming_regression_from_duplicate_pairs, deming_repeatability_from_duplicate_pairs};
    use curvebook_fit::{FitError, execute_linear_analysis};
    use curvebook_math::ConfidenceLevel;
    use curvebook_testkit::oracle::{ActualValue, CaseFile};

    let oracles = CaseFile::from_json_str("crates/fit/tests/oracles/linear_wh_deming.json", include_str!("../oracles/linear_wh_deming.json"))
        .expect("valid linear_wh_deming.json");

    for case_id in ["deming_duplicate_pairs_95", "deming_duplicate_pairs_99"] {
        let case = oracles.case(case_id).unwrap();
        let x1 = case.input_f64_vec(&oracles.file, "x1").unwrap();
        let x2 = case.input_f64_vec(&oracles.file, "x2").unwrap();
        let y1 = case.input_f64_vec(&oracles.file, "y1").unwrap();
        let y2 = case.input_f64_vec(&oracles.file, "y2").unwrap();
        let conf_pct = case.input_f64(&oracles.file, "confidence_percent").unwrap();
        let conf = ConfidenceLevel::from_percent(conf_pct).unwrap();
        let x_pairs: Vec<(f64, f64)> = x1.iter().copied().zip(x2.iter().copied()).collect();
        let y_pairs: Vec<(f64, f64)> = y1.iter().copied().zip(y2.iter().copied()).collect();

        let res = deming_regression_from_duplicate_pairs(&x_pairs, &y_pairs, conf).unwrap();
        oracles.assert_case(
            case_id,
            &[
                ("sd_x", ActualValue::from(res.repeatability.sd_x)),
                ("sd_y", ActualValue::from(res.repeatability.sd_y)),
                ("lambda", ActualValue::from(res.repeatability.lambda)),
                ("slope", ActualValue::from(res.deming.slope)),
                ("intercept", ActualValue::from(res.deming.intercept)),
                ("se_slope", ActualValue::from(res.deming.se_slope)),
                ("se_intercept", ActualValue::from(res.deming.se_intercept)),
                ("ci_slope_lo", ActualValue::from(res.deming.ci_slope.0)),
                ("ci_slope_hi", ActualValue::from(res.deming.ci_slope.1)),
                ("ci_intercept_lo", ActualValue::from(res.deming.ci_intercept.0)),
                ("ci_intercept_hi", ActualValue::from(res.deming.ci_intercept.1)),
                ("sy_x", ActualValue::from(res.deming.sy_x)),
            ],
        );

        // End-to-end execute_linear_analysis on an XyTable with RawReplicates(2) on X and Y.
        let mut xy = XyTable::new_with_x_mode(
            XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) },
            SubcolumnMode::RawReplicates(2),
            1,
            x_pairs.len(),
        )
        .unwrap();
        for (r, (&(a, b), &(c, d))) in x_pairs.iter().zip(&y_pairs).enumerate() {
            xy.x_cells[r][0] = Cell::number(a);
            xy.x_cells[r][1] = Cell::number(b);
            xy.data_sets[0].cells[r][0] = Cell::number(c);
            xy.data_sets[0].cells[r][1] = Cell::number(d);
        }
        let ds = DataSheet::new("xy-dem-dup", "Deming Dups", TableArchetype::Xy(xy)).unwrap();
        let lin_spec = LinearRegressionSpec { deming_model_ii: true, deming_error_from_duplicates: true, ..LinearRegressionSpec::default() };
        let mut spec = AnalysisSpec::new("res-dem-dup", ds.id.clone(), AnalysisKind::LinearRegression(lin_spec)).unwrap();
        spec.confidence_level = conf;
        let rs = execute_linear_analysis(&spec, &lin_spec, &ds).unwrap();
        let sc = |k: &str| rs.scalars.iter().find(|s| s.key == k).unwrap_or_else(|| panic!("missing scalar {k}")).value;
        assert!((sc("DemingRepeatabilitySdX") - res.repeatability.sd_x).abs() < 1e-14);
        assert!((sc("DemingRepeatabilitySdY") - res.repeatability.sd_y).abs() < 1e-14);
        assert!((sc("DemingLambda") - res.repeatability.lambda).abs() < 1e-14);
        assert!((sc("Slope") - res.deming.slope).abs() < 1e-14);
        assert!((sc("YIntercept") - res.deming.intercept).abs() < 1e-14);
        assert!((sc("DemingDuplicatePairs") - (x_pairs.len() as f64)).abs() < 1e-14);
        let tab = find_tab(&rs, "deming_summary");
        assert!(tab.row_labels.iter().any(|l| l.contains("Repeatability SD (X")));
        assert!(tab.row_labels.iter().any(|l| l.contains("Repeatability SD (Y")));
        assert!(tab.footnotes.iter().any(|f| f.contains("Dahlberg")));
    }

    // Edge cases: empty, insufficient pairs, mismatched counts, zero variance, non-finite, non-duplicate table.
    assert!(matches!(deming_repeatability_from_duplicate_pairs(&[], &[(1.0, 2.0)]), Err(FitError::EmptyInput)));
    assert!(matches!(
        deming_repeatability_from_duplicate_pairs(&[(1.0, 1.0), (2.0, 2.0)], &[(1.0, 2.0), (2.0, 3.0)]),
        Err(FitError::InvalidParameter { name: "x_pairs", .. })
    ));
    assert!(matches!(
        deming_repeatability_from_duplicate_pairs(&[(1.0, 2.0), (2.0, 3.0)], &[(5.0, 5.0), (6.0, 6.0)]),
        Err(FitError::InvalidParameter { name: "y_pairs", .. })
    ));
    assert!(matches!(
        deming_regression_from_duplicate_pairs(&[(1.0, 1.2), (2.0, 2.3)], &[(1.0, 1.1), (2.0, 2.1)], ConfidenceLevel::DEFAULT_95),
        Err(FitError::InsufficientData { required: 3, actual: 2 })
    ));
    assert!(matches!(
        deming_regression_from_duplicate_pairs(&[(1.0, 1.2), (2.0, 2.3), (3.0, 3.1)], &[(1.0, 1.1), (2.0, 2.1)], ConfidenceLevel::DEFAULT_95),
        Err(FitError::InvalidParameter { name: "pairs", .. })
    ));
    let mut single_xy = XyTable::new(SubcolumnMode::Single, 1, 4).unwrap();
    for r in 0..4 {
        single_xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        single_xy.data_sets[0].cells[r][0] = Cell::number((2 * r + 1) as f64);
    }
    let ds_single = DataSheet::new("xy-single", "Single", TableArchetype::Xy(single_xy)).unwrap();
    let bad_spec = LinearRegressionSpec { deming_model_ii: true, deming_error_from_duplicates: true, ..LinearRegressionSpec::default() };
    let spec = AnalysisSpec::new("res-bad-dup", ds_single.id.clone(), AnalysisKind::LinearRegression(bad_spec)).unwrap();
    assert!(matches!(
        execute_linear_analysis(&spec, &bad_spec, &ds_single),
        Err(FitError::InvalidParameter { name: "deming_error_from_duplicates", .. })
    ));
}

#[test]
fn new_fits_never_report_an_assumption_as_passed() {
    let xs: Vec<f64> = (0..12).map(f64::from).collect();
    let noise = [0.3, -0.2, 0.1, -0.4, 0.2, 0.35, -0.3, 0.05, -0.1, 0.25, -0.25, 0.15];
    let line: Vec<f64> = xs.iter().zip(noise).map(|(x, e)| 2.0 + 1.5 * x + e).collect();
    let decay: Vec<f64> = xs.iter().zip(noise).map(|(x, e)| 10.0 + 90.0 * (-0.35 * x).exp() + e).collect();

    let line_sheet = xy_sheet_single("xy-line", "Line", "Obs", &xs, &line);
    let spec = AnalysisSpec::new("res-line", "xy-line", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("spec");
    let linear = execute_analysis(&spec, &line_sheet, &HookContext::default()).expect("linear fit");
    let nonlinear = exec_nl(
        &xy_sheet_single("xy-decay", "Decay", "Obs", &xs, &decay),
        NonlinearFitSpec { identify_unstable_parameters: true, ..nl_fast("one_phase_decay") },
    );
    for res in [&linear, &nonlinear] {
        assert!(res.checklist.iter().any(|c| c.status == ChecklistStatus::Info), "{:?}", res.checklist);
        assert!(res.checklist.iter().all(|c| c.status != ChecklistStatus::Pass), "{:?}", res.checklist);
    }
}

/// D1 R 4.x oracle (`SC-A4.1`, `SC-A4.2`, `SC-A4.3`; Draper & Smith 1998, Ch. 1):
/// verifies `linear_summary` unconditionally emits `F (DFn, DFd)`, `Equation`, `{pct}% CI Y-intercept`,
/// and observation counts, handles custom 99.9% confidence level, origin constraint (`DFd = N - 1`,
/// `"Fixed by constraint"`), user-excluded cells, and exact noiseless fits (`sy_x = 0`).
#[test]
fn sc_a4_linear_reporting_df_equation_intercept_ci_and_exclusions_oracle() {
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let ys = [2.1, 4.3, 5.8, 8.4, 9.9, 12.2, 99.0];
    let mut sheet = xy_sheet_single("xy-r3917", "LinR3917", "Obs", &xs, &ys);
    // Exclude row 6 (y = 99.0) via Cell::excluded so analyzed = 6, excluded_cells = 1.
    if let curvebook_doc::TableArchetype::Xy(xy) = &mut sheet.archetype {
        xy.data_sets[0].cells[6][0].excluded = true;
    }

    let get_row = |res: &curvebook_doc::ResultSheet, lbl: &str| -> curvebook_doc::ResultCell {
        let tab = find_tab(res, "linear_summary");
        let idx = tab.row_labels.iter().position(|r| r == lbl).unwrap_or_else(|| panic!("missing row `{lbl}` in {:?}", tab.row_labels));
        tab.rows[idx][0].clone()
    };

    // 1. Free intercept at 99.9% confidence level validated against R 4.x lm(y ~ x).
    let mut spec_free = AnalysisSpec::new("r-lin-free", "xy-r3917", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    spec_free.confidence_level = curvebook_math::ConfidenceLevel::new(99.9).unwrap();
    let res_free = execute_analysis(&spec_free, &sheet, &HookContext::default()).unwrap();
    // oracle: exact closed-form OLS verified against R 4.x lm(y ~ x), Draper & Smith (1998) Ch. 1
    assert!((get_row(&res_free, "Slope").as_f64().unwrap() - 1.997142857143).abs() < 1e-10);
    assert!((get_row(&res_free, "Y-intercept").as_f64().unwrap() - 0.126666666667).abs() < 1e-10);
    assert!((get_row(&res_free, "SE of Intercept").as_f64().unwrap() - 0.241055878393).abs() < 1e-10);
    // oracle: exact closed-form F-statistic verified against R 4.x summary(lm(y ~ x)), Draper & Smith (1998) Ch. 1
    assert!((get_row(&res_free, "F").as_f64().unwrap() - 1041.053267045453).abs() < 1e-8);
    assert_eq!(get_row(&res_free, "F (DFn, DFd)"), ResultCell::Text(String::from("1, 4")));
    match get_row(&res_free, "99.9% CI Y-intercept") {
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => {
            // oracle: exact closed-form Student-t CI verified against R 4.x confint(lm(y ~ x), level=0.999), Draper & Smith (1998) Ch. 1
            assert!((lo - (-1.948897144263)).abs() < 1e-9, "lo={lo}");
            assert!((hi - 2.202230477597).abs() < 1e-9, "hi={hi}");
        }
        other => panic!("expected finite 99.9% CI Y-intercept, got {other:?}"),
    }
    assert!(matches!(get_row(&res_free, "Equation"), ResultCell::Text(ref s) if s.starts_with("Y = ") && s.contains("*X + ")));
    assert_eq!(get_row(&res_free, "Observations analyzed"), ResultCell::Integer(6));
    assert_eq!(get_row(&res_free, "Excluded by X range"), ResultCell::Integer(0));
    assert_eq!(get_row(&res_free, "Residual degrees of freedom"), ResultCell::Integer(4));
    assert_eq!(res_free.observation_accounting.as_ref().unwrap().analyzed, 6);
    assert_eq!(res_free.observation_accounting.as_ref().unwrap().excluded_cells, 1);
    assert!(find_tab(&res_free, "linear_summary").footnotes.iter().any(|f| f.contains("Observations: 1 user-excluded cell(s)")));
    assert!(!find_tab(&res_free, "linear_summary").footnotes.iter().any(|f| f.contains("Observation ledger:")));

    // 2. Origin-forced model: DFd = N - 1 = 5, Equation = Y = b1*X, Y-intercept CI = "Fixed by constraint".
    let lin_orig = LinearRegressionSpec { force_through_origin: true, ..LinearRegressionSpec::default() };
    let spec_orig = AnalysisSpec::new("r-lin-orig", "xy-r3917", AnalysisKind::LinearRegression(lin_orig)).unwrap();
    let res_orig = execute_analysis(&spec_orig, &sheet, &HookContext::default()).unwrap();
    // oracle: exact closed-form origin-constrained OLS verified against R 4.x lm(y ~ 0 + x), Draper & Smith (1998) Ch. 1
    assert!((get_row(&res_orig, "Slope").as_f64().unwrap() - 2.026373626374).abs() < 1e-10);
    assert!((get_row(&res_orig, "F").as_f64().unwrap() - 6516.550402453061).abs() < 1e-7);
    assert!((get_row(&res_orig, "R squared").as_f64().unwrap() - 0.999233311147).abs() < 1e-10);
    assert_eq!(get_row(&res_orig, "F (DFn, DFd)"), ResultCell::Text(String::from("1, 5")));
    assert_eq!(get_row(&res_orig, "95% CI Y-intercept"), ResultCell::Text(String::from("Fixed by constraint")));
    assert!(matches!(get_row(&res_orig, "Equation"), ResultCell::Text(ref s) if s.starts_with("Y = ") && s.ends_with("*X")));

    // 2b. Non-origin fixed point (X0 = 2.0, Y0 = 4.0): Y-intercept varies with slope, so its CI is finite (not "Fixed by constraint").
    let lin_fp = LinearRegressionSpec { fixed_point: Some((2.0, 4.0)), ..LinearRegressionSpec::default() };
    let spec_fp = AnalysisSpec::new("r-lin-fp", "xy-r3917", AnalysisKind::LinearRegression(lin_fp)).unwrap();
    let res_fp = execute_analysis(&spec_fp, &sheet, &HookContext::default()).unwrap();
    assert!(
        matches!(get_row(&res_fp, "95% CI Y-intercept"), ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } if lo < hi),
        "non-origin fixed point must report finite Y-intercept CI, got {:?}",
        get_row(&res_fp, "95% CI Y-intercept")
    );
    assert!(!find_tab(&res_fp, "linear_summary").footnotes.iter().any(|f| f.contains("Y-intercept CI is fixed by constraint")));

    // 3. Exact noiseless fit (sy_x == 0, N >= 3): omits SE, CI, F, P with explicit footnote.
    let exact_sheet = xy_sheet_single("xy-exact", "Exact", "Obs", &[1.0, 2.0, 3.0, 4.0], &[3.0, 5.0, 7.0, 9.0]);
    let spec_exact = AnalysisSpec::new("r-lin-exact", "xy-exact", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    let res_exact = execute_analysis(&spec_exact, &exact_sheet, &HookContext::default()).unwrap();
    assert_eq!(get_row(&res_exact, "SE of Slope"), ResultCell::Empty);
    assert_eq!(get_row(&res_exact, "SE of Intercept"), ResultCell::Empty);
    assert_eq!(get_row(&res_exact, "F"), ResultCell::Empty);
    assert_eq!(get_row(&res_exact, "P value"), ResultCell::Empty);
    assert!(find_tab(&res_exact, "linear_summary").footnotes.iter().any(|f| f.contains("Exact fit (zero residual variance)")));
}

//! D1 verified reference oracles for R18.5:
//! - Arbitrary fixed-point simple linear regression (`Y - Y0 = beta1 * (X - X0)`, `df = N - 1`)
//! - Always-on Fieller (1940) *X*-intercept confidence set & Standard Addition unknown concentration (`-X_int`, `[-U, -L]`)
//! - Plot range extension down to *X*-intercept (`extend_line_to_x_intercept`)
//! - Model II Deming regression with unequal errors (`DemingErrorSpec::{EqualError, StandardDeviations, VarianceRatio}`)
//! - Duplicate-pair repeatability SD (`duplicate_pair_repeatability_sd`, Dahlberg 1940; Bland & Altman 1996)
//!
//! D1 Provenance:
//! - Independent reference values verified with `R 4.5.2 (2025-10-31)` via
//!   `crates/fit/tests/reference/linear_deming.R` (2026-11-23).
//! - Primary literature: Fieller (1940) *J. R. Stat. Soc. Suppl.* 7:1–64;
//!   Deming (1943) *Statistical Adjustment of Data*;
//!   Linnet (1990) *Stat. Med.* 9:1463–1473 & Linnet (1993) *Clin. Chem.* 39:424–432;
//!   Dahlberg (1940) & Bland & Altman (1996) *BMJ* 313:744.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::common;

use curvebook_doc::{AnalysisKind, AnalysisSpec, DemingErrorSpec, LinearRegressionSpec};
use curvebook_fit::{
    DataPoint, DemingOptions, FitError, InverseIntervalSet, SimpleLinearOptions, compare_linear_lines, deming_regression,
    duplicate_pair_repeatability_sd, execute_linear_analysis, simple_linear_regression,
};
use curvebook_math::ConfidenceLevel;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::{ActualValue, CaseFile};

use common::{assert_ci_cell, tab_row, xy_pts, xy_sheet_single};

fn load_linear_r452() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/linear_and_deming.json", include_str!("../oracles/linear_and_deming.json"))
        .expect("valid linear_and_deming.json")
}

fn load_deming_odr() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/deming_scipy_odr.json", include_str!("../oracles/deming_scipy_odr.json"))
        .expect("valid deming_scipy_odr.json")
}

#[test]
fn d1_r18_5_fixed_point_linear_regression_matches_r_4_5_2() {
    let oracles = load_linear_r452();
    let case_id = "fixed_point_linear_2_5";
    let case = oracles.case(case_id).unwrap();
    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
    let pts = xy_pts(&xs, &ys);
    let opts = SimpleLinearOptions {
        fixed_point: Some((2.0, 5.0)),
        confidence_level: ConfidenceLevel::DEFAULT_95,
        compute_bands: true,
        band_grid_points: 11,
        ..SimpleLinearOptions::default()
    };
    let res = simple_linear_regression(&pts, &opts).unwrap();
    assert_eq!((res.n, res.df_residual, res.fixed_point, res.force_through_origin), (6, 5, Some((2.0, 5.0)), false));
    assert!(res.r.is_nan());

    let (x_lo, x_hi) = res.x_intercept_ci.finite_bounds().expect("bounded Fieller CI");
    let pt45 = &res.bands[7];
    assert_approx_eq(res.intercept + res.slope * 2.0, 5.0, 1e-14, 1e-14, "passes through fixed point");
    oracles.assert_case(
        case_id,
        &[
            ("slope", ActualValue::from(res.slope)),
            ("intercept", ActualValue::from(res.intercept)),
            ("se_slope", ActualValue::from(res.se_slope)),
            ("se_intercept", ActualValue::from(res.se_intercept)),
            ("ci_slope_lo", ActualValue::from(res.ci_slope.0)),
            ("ci_slope_hi", ActualValue::from(res.ci_slope.1)),
            ("ci_intercept_lo", ActualValue::from(res.ci_intercept.0)),
            ("ci_intercept_hi", ActualValue::from(res.ci_intercept.1)),
            ("rss", ActualValue::from(res.rss)),
            ("sy_x", ActualValue::from(res.sy_x)),
            ("r_squared", ActualValue::from(res.r_squared)),
            ("f_stat", ActualValue::from(res.f_stat)),
            ("p_value", ActualValue::from(res.p_value)),
            ("x_intercept", ActualValue::from(res.x_intercept.expect("x_intercept"))),
            ("x_int_ci_lo", ActualValue::from(x_lo)),
            ("x_int_ci_hi", ActualValue::from(x_hi)),
            ("band45_x", ActualValue::from(pt45.x)),
            ("band45_y", ActualValue::from(pt45.y)),
            ("band45_ci_lo", ActualValue::from(pt45.ci_lower.unwrap())),
            ("band45_ci_hi", ActualValue::from(pt45.ci_upper.unwrap())),
            ("band45_pi_lo", ActualValue::from(pt45.pred_lower.unwrap())),
            ("band45_pi_hi", ActualValue::from(pt45.pred_upper.unwrap())),
        ],
    );

    let bad = simple_linear_regression(&pts, &SimpleLinearOptions { fixed_point: Some((f64::NAN, 1.0)), ..SimpleLinearOptions::default() });
    assert!(matches!(bad, Err(FitError::InvalidParameter { name: "fixed_point", .. })));
}

#[test]
fn d1_r18_5_standard_addition_fieller_ci_and_line_extension_matches_r_4_5_2() {
    let oracles = load_linear_r452();
    let case_id = "standard_addition_fieller";
    let case = oracles.case(case_id).unwrap();
    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
    let res = simple_linear_regression(
        &xy_pts(&xs, &ys),
        &SimpleLinearOptions {
            standard_addition: true,
            extend_line_to_x_intercept: true,
            confidence_level: ConfidenceLevel::DEFAULT_95,
            compute_bands: true,
            band_grid_points: 101,
            ..SimpleLinearOptions::default()
        },
    )
    .unwrap();

    let x_int = res.x_intercept.expect("x_intercept");
    let (xi_lo, xi_hi) = res.x_intercept_ci.finite_bounds().expect("bounded x_int CI");
    let conc = res.standard_addition_concentration.expect("std add concentration");
    let (c_lo, c_hi) = res.standard_addition_ci.expect("std add ci").finite_bounds().expect("bounded conc CI");
    let (first, last) = (res.bands.first().unwrap(), res.bands.last().unwrap());

    oracles.assert_case(
        case_id,
        &[
            ("slope", ActualValue::from(res.slope)),
            ("intercept", ActualValue::from(res.intercept)),
            ("sy_x", ActualValue::from(res.sy_x)),
            ("x_intercept", ActualValue::from(x_int)),
            ("x_int_ci_lo", ActualValue::from(xi_lo)),
            ("x_int_ci_hi", ActualValue::from(xi_hi)),
            ("unknown_conc", ActualValue::from(conc)),
            ("conc_ci_lo", ActualValue::from(c_lo)),
            ("conc_ci_hi", ActualValue::from(c_hi)),
        ],
    );
    assert_approx_eq(c_lo, -xi_hi, 1e-14, 1e-14, "negated order-swapped lower");
    assert_approx_eq(c_hi, -xi_lo, 1e-14, 1e-14, "negated order-swapped upper");
    assert_approx_eq(first.x, x_int, 1e-12, 1e-12, "extended line starts at x_intercept");
    assert_approx_eq(first.y, 0.0, 1e-12, 1e-12, "extended line y=0 at x_intercept");
    assert_approx_eq(last.x, 25.0, 1e-12, 1e-12, "extended line ends at data max");

    // End-to-end `execute_linear_analysis` emits summary rows, scalars, and extended overlay
    let sheet = xy_sheet_single("xy-sa", "Data", "Sample", &xs, &ys);
    let lin_spec = LinearRegressionSpec { standard_addition: true, extend_line_to_x_intercept: true, ..LinearRegressionSpec::default() };
    let spec = AnalysisSpec::new("res-sa", "xy-sa", AnalysisKind::LinearRegression(lin_spec)).unwrap();
    let result = execute_linear_analysis(&spec, &lin_spec, &sheet).unwrap();
    assert_approx_eq(result.fitted_curves[0].points[0].x, x_int, 1e-12, 1e-12, "overlay extended to x_int");
    assert_approx_eq(result.scalars.iter().find(|s| s.key == "StandardAdditionConcentration").unwrap().value, conc, 1e-11, 1e-11, "conc scalar");
    assert_ci_cell(&tab_row(&result, "linear_summary", "95% CI Unknown concentration")[0], (c_lo, c_hi), 1e-10, 1e-10, "tab conc CI");

    // Unbounded Fieller regime (g > 1, non-zero but non-significant slope)
    let noisy_res = simple_linear_regression(
        &xy_pts(&[0.0, 1.0, 2.0, 3.0, 4.0], &[10.0, 12.0, 8.0, 13.0, 10.5]),
        &SimpleLinearOptions { standard_addition: true, ..SimpleLinearOptions::default() },
    )
    .unwrap();
    assert!(matches!(noisy_res.x_intercept_ci, InverseIntervalSet::TwoRays { .. } | InverseIntervalSet::AllReals));
    assert_eq!(noisy_res.standard_addition_ci, Some(noisy_res.x_intercept_ci.negate()));
}

#[test]
fn d1_r18_5_deming_unequal_error_specs_match_r_4_5_2() {
    let oracles = load_deming_odr();
    let c0 = oracles.case("deming_lambda_1").unwrap();
    let xs = c0.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = c0.input_f64_vec(&oracles.file, "y").unwrap();
    let (pts, sheet) = (xy_pts(&xs, &ys), xy_sheet_single("xy-dem", "Data", "Sample", &xs, &ys));

    let specs = [
        ("deming_lambda_1", DemingErrorSpec::EqualError),
        ("deming_lambda_4", DemingErrorSpec::StandardDeviations { sd_x: 1.5, sd_y: 0.75 }),
        ("deming_lambda_0_25", DemingErrorSpec::VarianceRatio { lambda: 0.25 }),
    ];

    for (case_id, err_spec) in specs {
        let lam = err_spec.resolved_lambda().expect("valid lambda");
        let dem = deming_regression(&pts, &DemingOptions { variance_ratio_lambda: lam, confidence_level: ConfidenceLevel::DEFAULT_95 }).unwrap();
        let lin_spec = LinearRegressionSpec { deming_model_ii: true, deming_error: err_spec, ..LinearRegressionSpec::default() };
        let spec = AnalysisSpec::new("res-dem", "xy-dem", AnalysisKind::LinearRegression(lin_spec)).unwrap();
        let rs = execute_linear_analysis(&spec, &lin_spec, &sheet).unwrap();
        assert!(rs.fitted_curves.len() == 1 && rs.fitted_curves[0].points.len() >= 2, "default Deming must emit FittedCurveOverlay");

        oracles.assert_case(
            case_id,
            &[
                ("lambda", ActualValue::from(lam)),
                ("slope", ActualValue::from(dem.slope)),
                ("intercept", ActualValue::from(dem.intercept)),
                ("se_slope", ActualValue::from(dem.se_slope)),
                ("se_intercept", ActualValue::from(dem.se_intercept)),
                ("ci_slope_lo", ActualValue::from(dem.ci_slope.0)),
                ("ci_slope_hi", ActualValue::from(dem.ci_slope.1)),
                ("ci_intercept_lo", ActualValue::from(dem.ci_intercept.0)),
                ("ci_intercept_hi", ActualValue::from(dem.ci_intercept.1)),
                ("sy_x", ActualValue::from(dem.sy_x)),
                ("x_intercept", ActualValue::from(dem.x_intercept.unwrap())),
            ],
        );
        oracles.assert_assertion(case_id, "slope", rs.scalars.iter().find(|s| s.key == "Slope").unwrap().value);
    }

    // AUD-03-20: unsupported Deming option combinations fail cleanly with InvalidParameter.
    let bad_specs = [
        (
            LinearRegressionSpec {
                deming_model_ii: true,
                deming_error: DemingErrorSpec::StandardDeviations { sd_x: 0.0, sd_y: 1.0 },
                ..Default::default()
            },
            "deming_error",
        ),
        (LinearRegressionSpec { deming_model_ii: true, force_through_origin: true, ..Default::default() }, "fixed_point"),
        (LinearRegressionSpec { deming_model_ii: true, fixed_point: Some((1.0, 2.0)), ..Default::default() }, "fixed_point"),
        (LinearRegressionSpec { deming_model_ii: true, standard_addition: true, ..Default::default() }, "standard_addition"),
        (LinearRegressionSpec { deming_model_ii: true, interpolate_unknowns: true, ..Default::default() }, "interpolate_unknowns"),
    ];
    for (lin_spec, expected_name) in bad_specs {
        let spec = AnalysisSpec::new("res-bad-dem", "xy-dem", AnalysisKind::LinearRegression(lin_spec)).unwrap();
        let err = execute_linear_analysis(&spec, &lin_spec, &sheet).unwrap_err();
        assert!(matches!(err, FitError::InvalidParameter { name, .. } if name == expected_name), "expected {expected_name}, got {err:?}");
    }
}

#[test]
fn aud_03_22_and_38_linear_parallel_overflow_and_large_n_deming() {
    // AUD-03-22: exact parallel lines (large-Y & non-dyadic) avoid cancellation false positives, while tiny-Y (1e-14) distinct slopes/intercepts are detected.
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0];
    for (tag, y1, y2) in [
        (
            "large",
            [1_000_003.0, 2_000_003.0, 3_000_003.0, 4_000_003.0, 5_000_003.0],
            [1_000_007.0, 2_000_007.0, 3_000_007.0, 4_000_007.0, 5_000_007.0],
        ),
        ("non-dyadic", xs.map(|x| 0.3 * x + 1.1), xs.map(|x| 0.3 * x + 2.7)),
    ] {
        let cmp = compare_linear_lines(&[&xy_pts(&xs, &y1), &xy_pts(&xs, &y2)], false).unwrap();
        assert!(!cmp.slopes_significantly_different && cmp.intercepts_significantly_different == Some(true), "{tag}");
        assert_approx_eq(cmp.f_slopes, 0.0, 1e-12, 1e-12, &format!("{tag} f_slopes"));
        assert_approx_eq(cmp.p_slopes, 1.0, 1e-12, 1e-12, &format!("{tag} p_slopes"));
    }
    let noise = [1e-17, -1e-17, 1e-17, -1e-17, 1e-17];
    let s1 = xy_pts(&xs, &std::array::from_fn::<f64, 5, _>(|i| (i as f64 + 1.0) * 1e-14 + noise[i]));
    let s2 = xy_pts(&xs, &std::array::from_fn::<f64, 5, _>(|i| (i as f64 + 1.0) * 5e-14 + noise[i]));
    let cmp_s = compare_linear_lines(&[&s1, &s2], false).unwrap();
    assert!(cmp_s.slopes_significantly_different && cmp_s.f_slopes > 1e5, "small-Y F={}", cmp_s.f_slopes);
    let s3 = xy_pts(&xs, &std::array::from_fn::<f64, 5, _>(|i| (i as f64 + 6.0) * 1e-14 + noise[i]));
    let cmp_i = compare_linear_lines(&[&s1, &s3], false).unwrap();
    assert!(!cmp_i.slopes_significantly_different && cmp_i.intercepts_significantly_different == Some(true));

    // AUD-03-38: non-origin fixed_point clears force_through_origin, 1e200 overflow errors, 1e100 r == 1, and large-n O(n) Deming jackknife.
    let res_fp = simple_linear_regression(
        &xy_pts(&xs, &[3.0, 5.0, 7.0, 9.0, 11.0]),
        &SimpleLinearOptions { force_through_origin: true, fixed_point: Some((5.0, 10.0)), ..Default::default() },
    )
    .unwrap();
    assert!(!res_fp.force_through_origin);
    let no_bands = SimpleLinearOptions { compute_bands: false, ..Default::default() };
    assert!(matches!(
        simple_linear_regression(&xy_pts(&[1.0, 2.0, 3.0], &[1e200, 2.0001e200, 3e200]), &no_bands),
        Err(FitError::InvalidParameter { .. })
    ));
    let res_big = simple_linear_regression(&xy_pts(&[1e100, 2e100, 3e100], &[1e100, 2e100, 3e100]), &no_bands).unwrap();
    assert_approx_eq(res_big.r, 1.0, 1e-12, 1e-12, "large-scale r == 1");
    assert_approx_eq(res_big.r_squared, 1.0, 1e-12, 1e-12, "large-scale R^2 == 1");

    let dpts: Vec<DataPoint> = (0..120)
        .map(|i| {
            let x = (i as f64) * 0.5 + 1.0;
            DataPoint::xy(x, 1.2 * x + 3.5 + if i % 2 == 0 { 0.3 } else { -0.3 })
        })
        .collect();
    let dem = deming_regression(&dpts, &DemingOptions::default()).unwrap();
    assert!(dem.slope.is_finite() && dem.se_slope.is_finite() && dem.se_slope > 0.0 && dem.se_intercept.is_finite() && dem.se_intercept > 0.0);
    assert_approx_eq(dem.slope, 1.2, 1e-2, 1e-2, "large-n Deming slope");
}

#[test]
fn d1_r18_5_duplicate_pair_repeatability_sd_matches_r_4_5_2() {
    let oracles = load_linear_r452();
    let case = oracles.case("dahlberg_duplicate_pair_repeatability_sd").unwrap();
    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
    let pairs: Vec<(f64, f64)> = xs.into_iter().zip(ys).collect();
    oracles.assert_single("dahlberg_duplicate_pair_repeatability_sd", duplicate_pair_repeatability_sd(&pairs).unwrap());
    assert_eq!(duplicate_pair_repeatability_sd(&[(5.0, 5.0), (10.0, 10.0)]).unwrap(), 0.0);
    assert!(matches!(duplicate_pair_repeatability_sd(&[]), Err(FitError::EmptyInput)));
    assert!(matches!(duplicate_pair_repeatability_sd(&[(1.0, f64::NAN)]), Err(FitError::InvalidParameter { name: "pairs", .. })));
    assert!(matches!(duplicate_pair_repeatability_sd(&[(f64::INFINITY, 1.0)]), Err(FitError::InvalidParameter { name: "pairs", .. })));
    let big = duplicate_pair_repeatability_sd(&[(1e200, 1e200 + 2e190), (0.0, 2e190)]).unwrap();
    assert!(big.is_finite() && big > 0.0);
}

#[test]
fn d1_compare_linear_lines_ancova_matches_r_4_5_2_lm_anova() {
    let oracles = load_linear_r452();

    // 1. 3 groups with significantly different slopes -> elevations test is still computed when !force_through_origin.
    let c1 = oracles.case("ancova_compare_lines_diff_slopes").unwrap();
    let g1 = xy_pts(&c1.input_f64_vec(&oracles.file, "x1").unwrap(), &c1.input_f64_vec(&oracles.file, "y1").unwrap());
    let g2 = xy_pts(&c1.input_f64_vec(&oracles.file, "x2").unwrap(), &c1.input_f64_vec(&oracles.file, "y2").unwrap());
    let g3 = xy_pts(&c1.input_f64_vec(&oracles.file, "x3").unwrap(), &c1.input_f64_vec(&oracles.file, "y3").unwrap());
    let cmp_diff = compare_linear_lines(&[&g1, &g2, &g3], false).unwrap();
    assert!(cmp_diff.slopes_significantly_different);
    assert_eq!(cmp_diff.df_slopes, (2, 12));
    oracles.assert_case(
        "ancova_compare_lines_diff_slopes",
        &[("f_slopes", ActualValue::from(cmp_diff.f_slopes)), ("p_slopes", ActualValue::from(cmp_diff.p_slopes))],
    );
    assert_eq!(cmp_diff.df_intercepts, Some((2, 14)));
    assert!(cmp_diff.f_intercepts.is_some_and(f64::is_finite));
    assert!(cmp_diff.p_intercepts.is_some_and(|p| p.is_finite() && (0.0..=1.0).contains(&p)));
    assert!(cmp_diff.intercepts_significantly_different.is_some());

    // 2. 3 parallel groups with different elevations -> slopes NS, elevations highly significant.
    let c2 = oracles.case("ancova_compare_lines_parallel").unwrap();
    let p1 = xy_pts(&c2.input_f64_vec(&oracles.file, "x1").unwrap(), &c2.input_f64_vec(&oracles.file, "y1").unwrap());
    let p2 = xy_pts(&c2.input_f64_vec(&oracles.file, "x2").unwrap(), &c2.input_f64_vec(&oracles.file, "y2").unwrap());
    let p3 = xy_pts(&c2.input_f64_vec(&oracles.file, "x3").unwrap(), &c2.input_f64_vec(&oracles.file, "y3").unwrap());
    let cmp_par = compare_linear_lines(&[&p1, &p2, &p3], false).unwrap();
    assert!(!cmp_par.slopes_significantly_different);
    assert_eq!(cmp_par.df_slopes, (2, 12));
    assert_eq!(cmp_par.df_intercepts, Some((2, 14)));
    assert_eq!(cmp_par.intercepts_significantly_different, Some(true));
    oracles.assert_case(
        "ancova_compare_lines_parallel",
        &[
            ("f_slopes", ActualValue::from(cmp_par.f_slopes)),
            ("p_slopes", ActualValue::from(cmp_par.p_slopes)),
            ("f_intercepts", ActualValue::from(cmp_par.f_intercepts.unwrap())),
            ("p_intercepts", ActualValue::from(cmp_par.p_intercepts.unwrap())),
            ("pooled_slope", ActualValue::from(cmp_par.pooled_slope)),
        ],
    );

    // 3. Forced through origin (3 groups): `anova(lm(y ~ 0 + x), lm(y ~ 0 + x:g))`
    let c3 = oracles.case("ancova_compare_lines_origin").unwrap();
    let o1 = xy_pts(&c3.input_f64_vec(&oracles.file, "x1").unwrap(), &c3.input_f64_vec(&oracles.file, "y1").unwrap());
    let o2 = xy_pts(&c3.input_f64_vec(&oracles.file, "x2").unwrap(), &c3.input_f64_vec(&oracles.file, "y2").unwrap());
    let o3 = xy_pts(&c3.input_f64_vec(&oracles.file, "x3").unwrap(), &c3.input_f64_vec(&oracles.file, "y3").unwrap());
    let cmp_orig = compare_linear_lines(&[&o1, &o2, &o3], true).unwrap();
    assert!(cmp_orig.slopes_significantly_different);
    assert_eq!(cmp_orig.df_slopes, (2, 15));
    oracles.assert_case(
        "ancova_compare_lines_origin",
        &[
            ("f_slopes", ActualValue::from(cmp_orig.f_slopes)),
            ("p_slopes", ActualValue::from(cmp_orig.p_slopes)),
            ("pooled_slope", ActualValue::from(cmp_orig.pooled_slope)),
        ],
    );
    assert!(cmp_orig.f_intercepts.is_none());
}

#[test]
fn d1_linear_replicate_fit_mode_oracles() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, LinearRegressionSpec, ReplicateFitMode, SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_fit::{FitError, execute_linear_analysis};

    let oracles = load_linear_r452();
    let case_ind = oracles.case("linear_replicate_mode_individual").unwrap();
    let rows = case_ind.input_f64_vec(&oracles.file, "row").unwrap();
    let xs = case_ind.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = case_ind.input_f64_vec(&oracles.file, "y").unwrap();

    let pts: Vec<DataPoint> = rows
        .iter()
        .zip(xs.iter().zip(ys.iter()))
        .enumerate()
        .map(|(idx, (&row, (&x, &y)))| DataPoint {
            x: vec![x],
            y,
            sd: None,
            n: None,
            explicit_weight: None,
            source_subcolumn: idx,
            data_set_index: 0,
            row: row as usize,
        })
        .collect();

    for (cid, mode, exp_n, exp_df) in [
        ("linear_replicate_mode_individual", ReplicateFitMode::IndividualReplicates, 14_usize, 12_usize),
        ("linear_replicate_mode_row_means", ReplicateFitMode::RowMeansOnly, 5_usize, 3_usize),
    ] {
        let opts = SimpleLinearOptions { replicate_fit_mode: mode, ..SimpleLinearOptions::default() };
        let res = simple_linear_regression(&pts, &opts).unwrap();
        assert_eq!(res.n, exp_n);
        assert_eq!(res.df_residual, exp_df);
        oracles.assert_case(
            cid,
            &[
                ("slope", ActualValue::from(res.slope)),
                ("intercept", ActualValue::from(res.intercept)),
                ("se_slope", ActualValue::from(res.se_slope)),
                ("se_intercept", ActualValue::from(res.se_intercept)),
                ("ci_slope_lo", ActualValue::from(res.ci_slope.0)),
                ("ci_slope_hi", ActualValue::from(res.ci_slope.1)),
                ("sy_x", ActualValue::from(res.sy_x)),
                ("r_squared", ActualValue::from(res.r_squared)),
                ("f_stat", ActualValue::from(res.f_stat)),
                ("p_value", ActualValue::from(res.p_value)),
            ],
        );
    }

    // End-to-end ResultSheet verification on an XY table with unbalanced replicates + Deming guard.
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(4), 1, 5).unwrap();
    let row_data: [(f64, &[f64]); 5] =
        [(1.0, &[2.1, 2.5, 2.9]), (2.0, &[4.2, 4.6]), (3.0, &[6.8, 7.1, 7.4, 7.5]), (4.0, &[8.5, 8.9]), (5.0, &[11.0, 11.4, 11.8])];
    for (r, &(x, reps)) in row_data.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        for (s, &y) in reps.iter().enumerate() {
            *xy.data_sets[0].cell_mut(r, s).unwrap() = Cell::number(y);
        }
    }
    let ds = DataSheet::new("xy-rep", "Replicates", TableArchetype::Xy(xy)).unwrap();

    let lin_means = LinearRegressionSpec { replicate_fit_mode: ReplicateFitMode::RowMeansOnly, ..LinearRegressionSpec::default() };
    let spec_means = AnalysisSpec::new("res-means", "xy-rep", AnalysisKind::LinearRegression(lin_means)).unwrap();
    let rs_means = execute_linear_analysis(&spec_means, &lin_means, &ds).unwrap();
    assert_eq!(rs_means.observation_accounting.as_ref().unwrap().analyzed, 5);
    let slope_scalar = rs_means.scalars.iter().find(|s| s.key == "Slope").unwrap().value;
    let res_direct =
        simple_linear_regression(&pts, &SimpleLinearOptions { replicate_fit_mode: ReplicateFitMode::RowMeansOnly, ..SimpleLinearOptions::default() })
            .unwrap();
    assert!((slope_scalar - res_direct.slope).abs() < 1e-12);

    // Deming explicitly rejects RowMeansOnly.
    let lin_deming =
        LinearRegressionSpec { deming_model_ii: true, replicate_fit_mode: ReplicateFitMode::RowMeansOnly, ..LinearRegressionSpec::default() };
    let spec_deming = AnalysisSpec::new("res-dem", "xy-rep", AnalysisKind::LinearRegression(lin_deming)).unwrap();
    let err = execute_linear_analysis(&spec_deming, &lin_deming, &ds).unwrap_err();
    assert!(matches!(err, FitError::InvalidParameter { name: "replicate_fit_mode", .. }), "expected InvalidParameter, got {err:?}");
}

#[test]
fn deming_from_duplicates_accounts_for_incomplete_specimens_and_computes_auc_on_fitted_pairs() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, DataSheet, LinearRegressionSpec, SubcolumnMode, TableArchetype, XColumnMode, XyTable};
    use curvebook_fit::execute_linear_analysis;

    // 6 specimens: row 5 lacks its second Y replicate. Only rows 0..5 should be fitted,
    // accounting must report 5 analyzed and 1 omitted (missing), and AUC must match the 5 fitted means.
    let mut xy = XyTable::new_with_x_mode(
        XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) },
        SubcolumnMode::RawReplicates(2),
        1,
        6,
    )
    .unwrap();
    let specimens: [(f64, f64, f64, Option<f64>); 6] = [
        (0.9, 1.1, 1.9, Some(2.1)),
        (1.9, 2.1, 3.8, Some(4.2)),
        (2.9, 3.1, 5.9, Some(6.1)),
        (3.9, 4.1, 7.8, Some(8.2)),
        (4.9, 5.1, 9.9, Some(10.1)),
        (5.9, 6.1, 11.9, None),
    ];
    for (r, &(x0, x1, y0, y1)) in specimens.iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x0);
        xy.x_cells[r][1] = Cell::number(x1);
        *xy.data_sets[0].cell_mut(r, 0).unwrap() = Cell::number(y0);
        if let Some(yv) = y1 {
            *xy.data_sets[0].cell_mut(r, 1).unwrap() = Cell::number(yv);
        }
    }
    let sheet = DataSheet::new("xy-dem-dup", "Deming Dup", TableArchetype::Xy(xy)).unwrap();
    let lin_spec = LinearRegressionSpec { deming_model_ii: true, deming_error_from_duplicates: true, ..LinearRegressionSpec::default() };
    let spec = AnalysisSpec::new("res-dem-dup", "xy-dem-dup", AnalysisKind::LinearRegression(lin_spec)).unwrap();
    let rs = execute_linear_analysis(&spec, &lin_spec, &sheet).unwrap();

    let acc = rs.observation_accounting.as_ref().expect("observation accounting");
    assert_eq!(acc.analyzed, 5, "only 5 complete duplicate pairs analyzed");
    assert_eq!(acc.omitted_missing, 1, "incomplete 6th specimen must be counted as omitted_missing");

    // Exact trapezoidal AUC on the 5 fitted pair means (x=1..5, y=2..10): 4 * (2 + 10) / 2 = 24.0
    // (including the omitted 6th specimen at x=6, y=11.9 would yield ~35.0).
    let auc_trap = rs.scalars.iter().find(|s| s.key == "AUC (trapezoidal)").expect("AUC (trapezoidal) scalar").value;
    let auc_curve = rs.scalars.iter().find(|s| s.key == "AUC (fitted curve)").expect("AUC (fitted curve) scalar").value;
    assert!((auc_trap - 24.0).abs() < 1e-6, "expected trapezoidal AUC on 5 fitted pairs = 24.0, got {auc_trap}");
    assert!((auc_curve - 24.0).abs() < 1e-3, "expected fitted-curve AUC on 5 fitted pairs ~ 24.0, got {auc_curve}");
}

#[test]
fn row_means_mode_interpolation_intervals_and_follow_on_note() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CellCoord, CiBound, DataSheet, LinearRegressionSpec, NonlinearFitSpec, ReplicateFitMode, ResultCell,
        SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_fit::execute_linear_analysis;

    // 10 X standards with 3 replicates each, plus two unknown rows:
    // row 10 has 3 replicates (mean = 11.0, true X = 5.0), row 11 has only 1 replicate (11.0).
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 12).unwrap();
    let deltas = [-0.6, 0.0, 0.6];
    let row_noise = [0.25, -0.30, 0.20, -0.15, 0.35, -0.25, 0.15, -0.20, 0.30, -0.35];
    for r in 0..10 {
        let x = (r + 1) as f64;
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        for (s, &d) in deltas.iter().enumerate() {
            *xy.data_sets[0].cell_mut(r, s).unwrap() = Cell::number(1.0 + 2.0 * x + row_noise[r] + d);
        }
    }
    for (s, &y) in [10.4, 11.0, 11.6].iter().enumerate() {
        *xy.data_sets[0].cell_mut(10, s).unwrap() = Cell::number(y);
    }
    *xy.data_sets[0].cell_mut(11, 0).unwrap() = Cell::number(11.0);
    let sheet = DataSheet::new("xy-rm-interp", "RowMeans Interp", TableArchetype::Xy(xy)).unwrap();

    // Nonlinear RowMeansOnly:
    let mut nl_rm = NonlinearFitSpec::new("straight_line");
    nl_rm.replicate_fit_mode = ReplicateFitMode::RowMeansOnly;
    nl_rm.interpolate_unknowns = true;
    nl_rm.profile_likelihood_ci = false;
    let res_rm = crate::common::exec_nl(&sheet, nl_rm);

    let mean_tab = res_rm.tabs.iter().find(|t| t.id == "nonlinear_interpolated_mean_x").expect("mean_x tab");
    assert_eq!(mean_tab.rows.len(), 2);
    // Row 10 (mean of 3): finite calibration interval, strictly wider than mean-response CI.
    let (mean_lo, mean_hi) = match mean_tab.rows[0][2] {
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(l), upper: CiBound::Finite(u) } => (l, u),
        ref other => panic!("expected finite mean CI, got {other:?}"),
    };
    let (cal_lo, cal_hi) = match mean_tab.rows[0][3] {
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(l), upper: CiBound::Finite(u) } => (l, u),
        ref other => panic!("expected finite calibration interval for mean of 3, got {other:?}"),
    };
    assert!(cal_hi - cal_lo > (mean_hi - mean_lo) * 1.5, "calibration interval must include full row-mean variance (not divided by m again)");

    // Row 11 (mean of 1 on a 3-replicate table): calibration interval withheld as Unavailable with footnote.
    assert_eq!(mean_tab.rows[1][3], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
    assert!(mean_tab.footnotes.iter().any(|f| f.contains("RowMeansOnly")), "expected RowMeansOnly footnote: {:?}", mean_tab.footnotes);

    // Individual replicates tab in RowMeansOnly: every calibration interval withheld with footnote.
    let rep_tab = res_rm.tabs.iter().find(|t| t.id == "nonlinear_interpolated_replicates").expect("replicates tab");
    for row in &rep_tab.rows {
        assert_eq!(row[3], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
    }
    assert!(rep_tab.footnotes.iter().any(|f| f.contains("RowMeansOnly")));

    // CB-1637: follow-on analyzable_data sheet must carry a floating note naming the interval.
    let follow_on = res_rm.analyzable_data.as_ref().expect("follow-on interpolated sheet");
    assert!(
        follow_on.floating_notes.iter().any(|n| n.body_markdown.contains("mean-response") && n.body_markdown.contains("Calibration")),
        "expected floating note naming interval on follow-on table: {:?}",
        follow_on.floating_notes
    );

    // Linear RowMeansOnly: collapses 3-replicate unknown row to row mean with calibration interval,
    // and withholds calibration interval for the 1-replicate unknown row.
    let lin_rm = LinearRegressionSpec {
        replicate_fit_mode: ReplicateFitMode::RowMeansOnly,
        interpolate_unknowns: true,
        ..LinearRegressionSpec::default()
    };
    let lin_spec = AnalysisSpec::new("res-lin-rm", "xy-rm-interp", AnalysisKind::LinearRegression(lin_rm)).unwrap();
    let lin_res = execute_linear_analysis(&lin_spec, &lin_rm, &sheet).unwrap();
    let lin_tab = lin_res.tabs.iter().find(|t| t.id == "linear_interpolated").expect("linear_interpolated tab");
    assert_eq!(lin_tab.rows.len(), 2, "two unknown rows collapsed to one entry per row");
    assert!(matches!(lin_tab.rows[0][3], ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) }));
    assert_eq!(lin_tab.rows[1][3], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
    assert!(lin_tab.footnotes.iter().any(|f| f.contains("RowMeansOnly")));

    // Also verify empirical 95% calibration coverage in nonlinear RowMeansOnly across 200 deterministic
    // replicate datasets (straight line, 10 X values, 3 replicates, 3 unknown replicates at true X=5).
    let mut covered = 0_usize;
    let trials = 200_usize;
    let mut state = 0x5EED_1633_u64;
    let mut next_norm = || -> f64 {
        // Box-Muller using splitmix64.
        let mut next_u = || -> f64 {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            ((z >> 11) as f64 + 0.5) / ((1_u64 << 53) as f64)
        };
        let u1 = next_u().max(1e-12);
        let u2 = next_u();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    };
    let mut nl_sim = NonlinearFitSpec::new("straight_line");
    nl_sim.replicate_fit_mode = ReplicateFitMode::RowMeansOnly;
    nl_sim.interpolate_unknowns = true;
    nl_sim.profile_likelihood_ci = false;
    nl_sim.confidence_bands = false;
    nl_sim.prediction_bands = false;
    for _ in 0..trials {
        let mut sim_sheet =
            DataSheet::new("xy-sim", "Sim", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(3), 1, 11).unwrap())).unwrap();
        for r in 0..10 {
            let x = (r + 1) as f64;
            sim_sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
            for s in 0..3 {
                sim_sheet.set_cell(CellCoord::new(r, 0, s), Cell::number(2.0 + 3.0 * x + next_norm())).unwrap();
            }
        }
        for s in 0..3 {
            sim_sheet.set_cell(CellCoord::new(10, 0, s), Cell::number(2.0 + 3.0 * 5.0 + next_norm())).unwrap();
        }
        let rs = crate::common::exec_nl(&sim_sheet, nl_sim.clone());
        let tab = rs.tabs.iter().find(|t| t.id == "nonlinear_interpolated_mean_x").expect("mean_x");
        if let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } = tab.rows[0][3]
            && lo <= 5.0
            && 5.0 <= hi
        {
            covered += 1;
        }
    }
    let rate = (covered as f64) / (trials as f64);
    assert!(rate >= 0.90, "RowMeansOnly 95% calibration coverage too low: {covered}/{trials} ({rate:.3})");
}

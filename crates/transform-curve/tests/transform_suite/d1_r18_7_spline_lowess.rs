//! D1 reference oracle tests for R18.7 `FitSplineLowess` (`crates/transform-curve/src/spline.rs`).
//!
//! Reference oracles:
//! - R `4.5.2` (`crates/transform/tests/reference/spline_lowess.R`):
//!   - `stats::splinefun(..., method = "natural")` (de Boor 1978)
//!   - `stats::smooth.spline(..., df = ..., all.knots = TRUE)` (Reinsch 1967)
//!   - `stats::lowess(..., f = 0.5, iter = 3, delta = 0)` (Cleveland 1979)
//! - Analytical Akima (1970) 5-point secant slope and step-overshoot suppression oracle.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, ColumnDesignHint, ColumnTable, DataSheet, LowessPreset, ResultCell, ResultStatus,
    ResultTabKind, SplineLowessMethod, SplineLowessSpec, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_testkit::oracle::CaseFile;
use curvebook_transform_curve::{
    TransformError, execute_spline_lowess, fit_akima_subspline, fit_lowess_curve, fit_natural_cubic_spline, fit_point_to_point, fit_smoothing_spline,
    sample_curve,
};

const SPLINE_LOWESS_ORACLES: &str = include_str!("../../../transform/tests/oracles/spline_lowess.json");

fn load_spline_lowess_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/transform/tests/oracles/spline_lowess.json", SPLINE_LOWESS_ORACLES).unwrap()
}

#[test]
fn d1_natural_cubic_spline_matches_r_4_5_2_splinefun() {
    let cf = load_spline_lowess_oracles();
    let case = cf.case("natural_cubic_spline_r452").unwrap();
    let xs = case.input_f64_vec(&cf.file, "x").unwrap();
    let ys = case.input_f64_vec(&cf.file, "y").unwrap();
    let xq = case.input_f64_vec(&cf.file, "xq").unwrap();
    let pts: Vec<(f64, f64)> = xs.into_iter().zip(ys).collect();
    let model = fit_natural_cubic_spline(&pts).expect("natural cubic spline fit");

    let got: Vec<f64> = xq.into_iter().map(|x| model.eval(x)).collect();
    cf.assert_single("natural_cubic_spline_r452", got);
}

#[test]
fn d1_akima_subspline_analytical_slopes_and_step_overshoot_suppression() {
    let cf = load_spline_lowess_oracles();
    // Flat-to-flat step function: Akima (1970) must produce zero overshoot on the flat plateaus
    // [0, 2] and [3, 5], while passing smoothly through every knot.
    let step_pts = [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (3.0, 10.0), (4.0, 10.0), (5.0, 10.0)];
    let akima = fit_akima_subspline(&step_pts).expect("Akima fit");
    let nat = fit_natural_cubic_spline(&step_pts).expect("natural spline fit");

    for &(x, y) in &step_pts {
        assert!((akima.eval(x) - y).abs() < 1e-13, "Akima must interpolate knot ({x}, {y})");
    }
    // Flat plateaus must have zero oscillation in Akima (unlike natural cubic spline).
    assert!(akima.eval(0.5).abs() < 1e-13, "Akima left plateau overshoot: {}", akima.eval(0.5));
    assert!(akima.eval(1.5).abs() < 1e-13, "Akima pre-step plateau overshoot: {}", akima.eval(1.5));
    assert!((akima.eval(3.5) - 10.0).abs() < 1e-13, "Akima post-step plateau overshoot: {}", akima.eval(3.5));
    assert!((akima.eval(4.5) - 10.0).abs() < 1e-13, "Akima right plateau overshoot: {}", akima.eval(4.5));
    // Verify natural cubic spline genuinely overshoots on this step so the contrast is real.
    assert!(nat.eval(1.5) < -0.2, "natural spline should undershoot before step, got {}", nat.eval(1.5));

    // Analytical Akima 5-point slope check at interior knot x=2 on non-trivial secants.
    let case = cf.case("akima_subspline_5pt_slope_exact").unwrap();
    let xs = case.input_f64_vec(&cf.file, "x").unwrap();
    let ys = case.input_f64_vec(&cf.file, "y").unwrap();
    let non_trivial: Vec<(f64, f64)> = xs.into_iter().zip(ys).collect();
    let m = fit_akima_subspline(&non_trivial).expect("Akima non-trivial");
    let curvebook_transform_curve::FittedCurveModel::PiecewiseCubic { pieces, .. } = &m else {
        panic!("Akima must produce PiecewiseCubic");
    };
    cf.assert_case(
        "akima_subspline_5pt_slope_exact",
        &[("left_deriv_at_2", pieces[1].deriv(2.0).into()), ("right_deriv_at_2", pieces[2].deriv(2.0).into())],
    );
}

#[test]
fn d1_smoothing_spline_matches_r_4_5_2_smooth_spline() {
    let cf = load_spline_lowess_oracles();
    let c5 = cf.case("smoothing_spline_df5_reinsch_exact_and_r452").unwrap();
    let xs = c5.input_f64_vec(&cf.file, "x").unwrap();
    let ys = c5.input_f64_vec(&cf.file, "y").unwrap();
    let xq = c5.input_f64_vec(&cf.file, "xq").unwrap();
    let pts: Vec<(f64, f64)> = xs.into_iter().zip(ys).collect();

    let ss5 = fit_smoothing_spline(&pts, None, Some(c5.setting_f64(&cf.file, "df").unwrap())).expect("smoothing spline df=5 exact");
    let got_ss5: Vec<f64> = xq.iter().map(|&x| ss5.model.eval(x)).collect();
    cf.assert_case(
        "smoothing_spline_df5_reinsch_exact_and_r452",
        &[
            ("effective_df", ss5.effective_df.into()),
            ("reinsch_lambda", ss5.lambda.into()),
            ("reinsch_g0", ss5.model.eval(0.0).into()),
            ("smooth_spline_yq", got_ss5.into()),
        ],
    );

    let c8 = cf.case("smoothing_spline_df8_r452").unwrap();
    let ss8 = fit_smoothing_spline(&pts, None, Some(c8.setting_f64(&cf.file, "df").unwrap())).expect("smoothing spline df=8");
    let got_ss8: Vec<f64> = xq.iter().map(|&x| ss8.model.eval(x)).collect();
    cf.assert_case("smoothing_spline_df8_r452", &[("effective_df", ss8.effective_df.into()), ("smooth_spline_yq", got_ss8.into())]);

    // Boundary limits: df = 2 -> OLS line, df = m -> exact natural cubic spline.
    let ss_lin = fit_smoothing_spline(&pts, None, Some(2.0)).expect("df=2 linear limit");
    assert!((ss_lin.effective_df - 2.0).abs() < 1e-9);
    let ss_interp = fit_smoothing_spline(&pts, None, Some(pts.len() as f64)).expect("df=m interpolant");
    assert!(ss_interp.weighted_rss < 1e-14);
}

#[test]
fn d1_lowess_matches_r_4_5_2_lowess_with_bisquare_outlier_resistance() {
    let cf = load_spline_lowess_oracles();
    let case = cf.case("lowess_bisquare_outlier_r452").unwrap();
    let xs = case.input_f64_vec(&cf.file, "x").unwrap();
    let ys = case.input_f64_vec(&cf.file, "y").unwrap();
    let span = case.setting_f64(&cf.file, "span").unwrap();
    let pts: Vec<(f64, f64)> = xs.iter().copied().zip(ys).collect();

    let model = fit_lowess_curve(&pts, span, 3).expect("LOWESS fit");
    let got: Vec<f64> = xs.into_iter().map(|x| model.eval(x)).collect();
    cf.assert_single("lowess_bisquare_outlier_r452", got);
}

#[test]
fn d1_dense_point_to_point_resamples_data_space_linearly_for_log_axes() {
    let pts = [(1.0, 1.0), (100.0, 100.0)];
    let model = fit_point_to_point(&pts).expect("point-to-point fit");
    // Data-space linear interpolation at x = 10 gives y = 10.0 (not log-axis chord midpoint 50.5).
    assert!((model.eval(10.0) - 10.0).abs() < 1e-12);
    let sampled = sample_curve(&model, 1.0, 100.0, 100).expect("sample 100 vertices");
    assert_eq!(sampled.len(), 100);
    for &(x, y) in &sampled {
        assert!((y - x).abs() < 1e-12);
    }
}

#[test]
fn execute_spline_lowess_coords_tab_unknown_interpolation_and_lowess_warnings() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 8).expect("xy table");
    xy.x_title = String::from("Conc");
    xy.data_sets[0].title = String::from("Signal");

    // Monotonic standard curve Y = X^2 over X in [0, 5] (6 points) + 2 unknown rows:
    // Row 6: (X = 2.5, blank Y) -> forward Y_hat ~= 6.25
    // Row 7: (blank X, Y = 9.0) -> inverse X_hat == 3.0
    let known = [(0.0, 0.0), (1.0, 1.0), (2.0, 4.0), (3.0, 9.0), (4.0, 16.0), (5.0, 25.0)];
    for (r, &(x, y)) in known.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).expect("set x");
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    xy.set_x_cell(6, Cell::number(2.5)).expect("set unknown x");
    xy.data_sets[0].cells[7][0] = Cell::number(9.0);

    let sheet = DataSheet::new("std-curve", "Standard Curve", TableArchetype::Xy(xy)).expect("sheet");

    // 1. Natural Cubic Spline with curve coordinates tab + unknown interpolation.
    let spec = SplineLowessSpec {
        method: SplineLowessMethod::NaturalCubicSpline,
        segment_count: 101,
        emit_curve_coordinates_tab: true,
        interpolate_unknowns: true,
        ..SplineLowessSpec::default()
    };
    let analysis = AnalysisSpec::new("res-spline", "std-curve", AnalysisKind::FitSplineLowess(spec.clone())).expect("analysis");
    let res = execute_spline_lowess(&sheet, &analysis, &spec).expect("execute spline");
    assert_eq!(res.status, ResultStatus::UpToDate);
    assert_eq!(res.fitted_curves.len(), 1);
    assert_eq!(res.fitted_curves[0].points.len(), 101);
    assert_eq!(res.fitted_curves[0].equation_id, "natural_cubic_spline");

    let coords_tab = res.tabs.iter().find(|t| t.kind == ResultTabKind::CurveCoordinates).expect("CurveCoordinates tab");
    assert_eq!(coords_tab.rows.len(), 101);

    let unk_tab = res.tabs.iter().find(|t| t.kind == ResultTabKind::InterpolatedUnknowns).expect("InterpolatedUnknowns tab");
    assert_eq!(unk_tab.rows.len(), 2);
    // Forward Y from X = 2.5
    let ResultCell::Number { value: fwd_y, .. } = unk_tab.rows[0][3] else {
        panic!("expected numeric forward interpolation");
    };
    assert!((fwd_y - 6.25).abs() < 0.08, "forward spline Y(2.5) = {fwd_y}");
    // Inverse X from Y = 9.0 (exact knot at x=3.0)
    let ResultCell::Number { value: inv_x, .. } = unk_tab.rows[1][3] else {
        panic!("expected numeric inverse interpolation");
    };
    assert!((inv_x - 3.0).abs() < 1e-10, "inverse spline X(9.0) = {inv_x}");

    // 2. LOWESS on N = 6 (< 20) enforces segment_count >= 4 * N and emits assumption warning.
    let lowess_spec = SplineLowessSpec {
        method: SplineLowessMethod::Lowess,
        segment_count: 10, // smaller than 4 * 6 = 24 -> must bump to 24
        lowess_preset: LowessPreset::Medium,
        ..SplineLowessSpec::default()
    };
    let lowess_analysis = AnalysisSpec::new("res-lowess", "std-curve", AnalysisKind::FitSplineLowess(lowess_spec.clone())).expect("analysis");
    let lowess_res = execute_spline_lowess(&sheet, &lowess_analysis, &lowess_spec).expect("execute lowess");
    assert_eq!(lowess_res.fitted_curves[0].points.len(), 24, "LOWESS must enforce segment_count >= 4 * N");
    assert!(
        lowess_res.checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.assumption.contains("LOWESS")),
        "LOWESS must emit assumption warning when N < 20"
    );

    // 3. Reject non-XY table cleanly.
    let col_sheet = DataSheet::new("col-1", "Columns", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 2, 5).expect("col")))
        .expect("col sheet");
    let err = execute_spline_lowess(&col_sheet, &analysis, &spec).expect_err("must reject Column table");
    assert!(matches!(err, TransformError::IncompatibleTable { .. }));
}

#[test]
fn solve_inverse_tiny_y_underflow_finds_root() {
    // CB-707: |y| < 2.22e-162 must not underflow fa * fb < 0.0 to false.
    let pts = [(0.0_f64, 0.0_f64), (1.0, 1e-200)];
    let model = curvebook_transform_curve::spline::fit_point_to_point(&pts).expect("point-to-point fit");
    let roots = model.solve_inverse(5e-201, 0.0, 1.0);
    assert_eq!(roots.len(), 1, "expected 1 root, got {roots:?}");
    assert!((roots[0] - 0.5).abs() < 1e-12, "root={}", roots[0]);

    let pts3 = [(0.0_f64, 0.0_f64), (0.5, 5e-201), (1.0, 1e-200)];
    let spline = curvebook_transform_curve::spline::fit_natural_cubic_spline(&pts3).expect("cubic spline fit");
    let spline_roots = spline.solve_inverse(2.5e-201, 0.0, 1.0);
    assert_eq!(spline_roots.len(), 1, "expected 1 spline root, got {spline_roots:?}");
    assert!((spline_roots[0] - 0.25).abs() < 1e-10, "spline_root={}", spline_roots[0]);
}

#[test]
fn smoothing_spline_affine_x_normalization_and_scaled_rmse_and_accounting() {
    // HV-567: Reinsch smoothing spline succeeds on tiny X (h = 1e-160 < 1e-154) and huge X (h = 1e160),
    // matching affine-rescaled unit-domain smoothing spline to 1e-12.
    let unit_pts: Vec<(f64, f64)> = [(0.0, 0.2), (0.25, 1.1), (0.5, 0.7), (0.75, 2.3), (1.0, 1.8)].to_vec();
    let unit_fit = fit_smoothing_spline(&unit_pts, None, Some(3.5)).expect("unit smoothing spline");

    // Tiny X spacing h = 2.5e-161 (< 1e-154) with Y scaled so cubic coefficients stay finite in f64:
    let x_tiny = 1e-160_f64;
    let y_tiny = 1e-200_f64;
    let tiny_pts: Vec<(f64, f64)> = unit_pts.iter().map(|&(u, y)| (u * x_tiny, y * y_tiny)).collect();
    let tiny_fit = fit_smoothing_spline(&tiny_pts, None, Some(3.5)).expect("tiny X smoothing spline");
    assert!((tiny_fit.effective_df - unit_fit.effective_df).abs() < 1e-9);
    for &(u, _) in &unit_pts {
        let got = tiny_fit.model.eval(u * x_tiny);
        let exp = unit_fit.model.eval(u) * y_tiny;
        assert!(got.is_finite() && (got - exp).abs() <= 1e-11 * exp.abs(), "tiny u={u}: got={got:e} exp={exp:e}");
    }
    // Linear limit (df = 2.0) also succeeds at tiny X spacing.
    let tiny_lin = fit_smoothing_spline(&tiny_pts, None, Some(2.0)).expect("tiny X linear limit");
    assert!((tiny_lin.effective_df - 2.0).abs() < 1e-9 && tiny_lin.model.eval(0.5 * x_tiny).is_finite());

    // Huge X spacing h = 2.5e159 with Y scaled to 1e200 (so cubic d ~ y / x^3 ~ 1e-280 stays normal in f64):
    let x_huge = 1e160_f64;
    let y_huge = 1e200_f64;
    let huge_pts: Vec<(f64, f64)> = unit_pts.iter().map(|&(u, y)| (u * x_huge, y * y_huge)).collect();
    let huge_fit = fit_smoothing_spline(&huge_pts, None, Some(3.5)).expect("huge X smoothing spline");
    assert!((huge_fit.effective_df - unit_fit.effective_df).abs() < 1e-9);
    for &(u, _) in &unit_pts {
        let got = huge_fit.model.eval(u * x_huge);
        let exp = unit_fit.model.eval(u) * y_huge;
        assert!(got.is_finite() && (got - exp).abs() <= 1e-11 * exp.abs(), "huge u={u}: got={got:e} exp={exp:e}");
    }

    // HV-568 & HV-569: scaled RMSE at 1e-160 (no underflow to 0.0) and 1e160 (finite RMSE, no non-finite rss scalar/cell).
    let make_xy = |id: &str, y_scale: f64| {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
        xy.data_sets[0].title = String::from("Y");
        for (r, &(u, y)) in unit_pts.iter().enumerate() {
            xy.set_x_cell(r, Cell::number(u)).unwrap();
            xy.data_sets[0].cells[r][0] = Cell::number(y * y_scale);
        }
        DataSheet::new(id, id, TableArchetype::Xy(xy)).unwrap()
    };
    let spec = SplineLowessSpec { method: SplineLowessMethod::SmoothingSpline, smoothing_df: Some(3.0), ..SplineLowessSpec::default() };
    let res_unit =
        execute_spline_lowess(&make_xy("ss-u", 1.0), &AnalysisSpec::new("an-u", "ss-u", AnalysisKind::FitSplineLowess(spec.clone())).unwrap(), &spec)
            .unwrap();
    let base_rmse = res_unit.lookup_scalar("rmse", Some(0)).unwrap();
    assert!(base_rmse > 0.0);

    let res_lo = execute_spline_lowess(
        &make_xy("ss-lo", 1e-160),
        &AnalysisSpec::new("an-lo", "ss-lo", AnalysisKind::FitSplineLowess(spec.clone())).unwrap(),
        &spec,
    )
    .unwrap();
    let rmse_lo = res_lo.lookup_scalar("rmse", Some(0)).unwrap();
    assert!(rmse_lo > 0.0 && (rmse_lo - base_rmse * 1e-160).abs() <= 1e-11 * (base_rmse * 1e-160));

    let res_hi = execute_spline_lowess(
        &make_xy("ss-hi", 1e160),
        &AnalysisSpec::new("an-hi", "ss-hi", AnalysisKind::FitSplineLowess(spec.clone())).unwrap(),
        &spec,
    )
    .unwrap();
    let rmse_hi = res_hi.lookup_scalar("rmse", Some(0)).unwrap();
    assert!(rmse_hi.is_finite() && (rmse_hi - base_rmse * 1e160).abs() <= 1e-11 * (base_rmse * 1e160));
    assert!(res_hi.lookup_scalar("rss", Some(0)).is_none(), "overflowing rss must be omitted from scalars");
    assert!(res_hi.scalars.iter().all(|s| s.value.is_finite()));
    for tab in &res_hi.tabs {
        for row in &tab.rows {
            for cell in row {
                if let ResultCell::Number { value, .. } = cell {
                    assert!(value.is_finite(), "non-finite ResultCell::Number in spline tab {}: {value}", tab.id);
                }
            }
        }
    }

    // HV-571: execute_spline_lowess populates observation_accounting.
    let mut xy_acc = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    for r in 0..5 {
        xy_acc.set_x_cell(r, Cell::number(r as f64)).unwrap();
    }
    xy_acc.data_sets[0].cells[0][0] = Cell::number(0.0);
    xy_acc.data_sets[0].cells[1][0] = Cell { value: curvebook_doc::CellValue::Number(1.0), excluded: true };
    xy_acc.data_sets[0].cells[2][0] = Cell::number(4.0);
    xy_acc.data_sets[0].cells[3][0] = Cell::text("bad");
    xy_acc.data_sets[0].cells[4][0] = Cell::number(16.0);
    let sh_acc = DataSheet::new("ss-acc", "SS Acc", TableArchetype::Xy(xy_acc)).unwrap();
    let nat_spec = SplineLowessSpec { method: SplineLowessMethod::NaturalCubicSpline, ..SplineLowessSpec::default() };
    let res_acc = execute_spline_lowess(
        &sh_acc,
        &AnalysisSpec::new("an-ss-acc", "ss-acc", AnalysisKind::FitSplineLowess(nat_spec.clone())).unwrap(),
        &nat_spec,
    )
    .unwrap();
    let acc = res_acc.observation_accounting.expect("Spline/LOWESS must populate observation_accounting");
    assert_eq!(acc.analyzed, 3);
    assert_eq!(acc.excluded_cells, 1);
    assert_eq!(acc.ignored_non_numeric_cells, 1);
    assert_eq!(acc.omitted_excluded, 1);
    assert_eq!(acc.omitted_non_numeric, 1);
}

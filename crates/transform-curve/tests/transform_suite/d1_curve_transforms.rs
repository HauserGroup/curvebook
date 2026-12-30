//! Independent curve-transform references. AUC uses exact piecewise-linear geometry and
//! Bailer (1988) trapezoidal SE weights. Smoothing values are from R 4.5.2 using local cubic
//! least squares (Savitzky & Golay 1964, Gorry 1990) and Cleveland (1979) LOWESS.
//! Reproduce the smoothing values with `reference/curve_smoothing.R`.

use curvebook_doc::SubcolumnMode;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;
use curvebook_transform_curve::{
    AucOptions, AucResult, DerivativeOrder, SmoothMethod, TransformError, compute_auc, compute_auc_with_se, compute_sheet_auc, differentiate_xy,
    integrate_xy, smooth_xy,
};

use crate::common::{Xy3Col, xy_3sub, xy_3sub_clean, xy_single};

const CURVE_SMOOTHING_ORACLES: &str = include_str!("../../../transform/tests/oracles/curve_smoothing.json");

fn load_curve_smoothing_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/transform/tests/oracles/curve_smoothing.json", CURVE_SMOOTHING_ORACLES).unwrap()
}

// Geometry is exact for piecewise-linear curves. The allowance covers binary64 rounding of
// crossing coordinates and sums over a few short segments.
const AUC_ABS_TOL: f64 = 1e-12;

fn assert_irregular_auc(cf: &CaseFile, result: &AucResult) {
    cf.assert_assertion("irregular_auc_piecewise_linear_exact", "total_area", result.total_area);
    cf.assert_assertion("irregular_auc_piecewise_linear_exact", "positive_area", result.positive_area);
    cf.assert_assertion("irregular_auc_piecewise_linear_exact", "negative_area", result.negative_area);
    cf.assert_assertion("irregular_auc_piecewise_linear_exact", "net_area", result.net_area);
    cf.assert_assertion("irregular_auc_piecewise_linear_exact", "standard_error", result.standard_error.unwrap_or(f64::NAN));
}

#[test]
fn irregular_auc_matches_triangle_areas_crossings_and_independent_se() {
    let cf = load_curve_smoothing_oracles();
    let case = cf.case("irregular_auc_piecewise_linear_exact").unwrap();
    let xs = case.input_f64_vec(&cf.file, "x").unwrap();
    let ys = case.input_f64_vec(&cf.file, "y").unwrap();
    let ses = case.input_f64_vec(&cf.file, "se").unwrap();
    let points: Vec<(f64, f64, f64)> = xs.into_iter().zip(ys).zip(ses).map(|((x, y), s)| (x, y, s)).collect();
    let baseline = case.setting_f64(&cf.file, "baseline").unwrap();
    let result = compute_auc_with_se(&points, &AucOptions { baseline, ..AucOptions::default() }).unwrap();
    assert_irregular_auc(&cf, &result);

    let [first, second] = result.peaks.as_slice() else {
        panic!("expected two positive excursions, got {}", result.peaks.len());
    };
    cf.assert_assertion("irregular_auc_piecewise_linear_exact", "peak0_start_x", first.start_x);
    cf.assert_assertion("irregular_auc_piecewise_linear_exact", "peak0_end_x", first.end_x);
    cf.assert_assertion("irregular_auc_piecewise_linear_exact", "peak0_area", first.area);
    cf.assert_assertion("irregular_auc_piecewise_linear_exact", "peak1_start_x", second.start_x);
    cf.assert_assertion("irregular_auc_piecewise_linear_exact", "peak1_end_x", second.end_x);
    cf.assert_assertion("irregular_auc_piecewise_linear_exact", "peak1_area", second.area);
}

#[test]
fn sheet_auc_excludes_summary_row_and_converts_sd_to_se() {
    let cf = load_curve_smoothing_oracles();
    let s = xy_3sub(
        "auc-oracle",
        SubcolumnMode::MeanSdN,
        &[0.0, 2.0, 3.0, 5.0, 9.0],
        &[Xy3Col {
            title: "A",
            triples: &[
                [Some(0.0), Some(0.25), Some(4.0)],
                [Some(5.0), Some(0.75), Some(9.0)],
                [Some(100.0), Some(0.01), Some(4.0)],
                [Some(1.0), Some(2.0), Some(16.0)],
                [Some(4.0), Some(1.875), Some(25.0)],
            ],
            excl_primary: &[false, false, true, false, false],
        }],
    );
    // SD/sqrt(N) gives the four independent SEs used in the analytical reference.
    let result = compute_sheet_auc(&s, 0, &AucOptions { baseline: 2.0, ..AucOptions::default() }).unwrap();
    assert_irregular_auc(&cf, &result);
}

fn assert_smoothed_case(cf: &CaseFile, case_id: &str, method: SmoothMethod) {
    let case = cf.case(case_id).unwrap();
    let xs = case.input_f64_vec(&cf.file, "x").unwrap();
    let ys = case.input_f64_vec(&cf.file, "y").unwrap();
    let points: Vec<(f64, f64)> = xs.iter().copied().zip(ys).collect();
    let actual = smooth_xy(&points, method).unwrap();
    assert_eq!(actual.len(), points.len());
    for (&(actual_x, _), &x) in actual.iter().zip(&xs) {
        assert_eq!(actual_x.to_bits(), x.to_bits(), "{method:?} output coordinate");
    }
    let actual_ys: Vec<f64> = actual.into_iter().map(|(_, y)| y).collect();
    cf.assert_single(case_id, actual_ys);
}

#[test]
fn irregular_savitzky_golay_matches_local_cubic_regression_at_every_point() {
    let cf = load_curve_smoothing_oracles();
    for (case_id, method) in [
        ("irregular_savitzky_golay_5", SmoothMethod::SavitzkyGolay5),
        ("irregular_savitzky_golay_7", SmoothMethod::SavitzkyGolay7),
        ("irregular_savitzky_golay_9", SmoothMethod::SavitzkyGolay9),
    ] {
        assert_smoothed_case(&cf, case_id, method);
    }
}

#[test]
fn lowess_matches_local_robust_regression_with_an_outlier() {
    let cf = load_curve_smoothing_oracles();
    for (case_id, robustness_iters) in [("lowess_outlier_iter_0", 0), ("lowess_outlier_iter_2", 2)] {
        let span = cf.case(case_id).unwrap().setting_f64(&cf.file, "span").unwrap();
        assert_smoothed_case(&cf, case_id, SmoothMethod::Lowess { span, robustness_iters });
    }
}

#[test]
fn auc_central_only_meanlowhigh_order_independent_ties_and_total_area() {
    // 1. MeanLowHigh uses central subcolumn 0 only and reports total_area = positive_area + negative_area.
    let sheet_lh = xy_3sub_clean(
        "xy-lh-auc",
        SubcolumnMode::MeanLowHigh,
        &[0.0, 2.0, 4.0],
        &[("A", &[[Some(0.0), Some(99.0), Some(200.0)], [Some(4.0), Some(100.0), Some(500.0)], [Some(0.0), Some(50.0), Some(75.0)]])],
    );
    let auc_lh = compute_sheet_auc(&sheet_lh, 0, &AucOptions { baseline: 2.0, ..AucOptions::default() }).unwrap();
    assert_approx_eq(auc_lh.positive_area, 2.0, AUC_ABS_TOL, 0.0, "lh pos area");
    assert_approx_eq(auc_lh.negative_area, 2.0, AUC_ABS_TOL, 0.0, "lh neg area");
    assert_approx_eq(auc_lh.net_area, 0.0, AUC_ABS_TOL, 0.0, "lh net area");
    assert_approx_eq(auc_lh.total_area, 4.0, AUC_ABS_TOL, 0.0, "lh total unsigned area");
    assert_eq!(auc_lh.standard_error, None);

    // 2. Tied X values collapse order-independently across raw points, SE points, and XY sheets.
    let res_a = compute_auc(&[(0.0, 0.0), (1.0, 2.0), (1.0, 10.0), (3.0, 0.0)], &AucOptions::default()).unwrap();
    let res_b = compute_auc(&[(3.0, 0.0), (1.0, 10.0), (1.0, 2.0), (0.0, 0.0)], &AucOptions::default()).unwrap();
    assert_approx_eq(res_a.total_area, 9.0, AUC_ABS_TOL, 0.0, "tied auc order A");
    assert_approx_eq(res_b.total_area, 9.0, AUC_ABS_TOL, 0.0, "tied auc order B");
    assert_approx_eq(res_a.positive_area, res_b.positive_area, AUC_ABS_TOL, 0.0, "tied auc pos symmetry");

    let se_a = compute_auc_with_se(&[(0.0, 0.0, 0.2), (1.0, 2.0, 0.3), (1.0, 10.0, 0.4), (3.0, 0.0, 0.1)], &AucOptions::default()).unwrap();
    let se_b = compute_auc_with_se(&[(3.0, 0.0, 0.1), (1.0, 10.0, 0.4), (1.0, 2.0, 0.3), (0.0, 0.0, 0.2)], &AucOptions::default()).unwrap();
    assert_approx_eq(se_a.total_area, 9.0, AUC_ABS_TOL, 0.0, "tied se auc");
    assert_approx_eq(se_a.standard_error.unwrap(), se_b.standard_error.unwrap(), AUC_ABS_TOL, 0.0, "tied se symmetry");

    let tied_sheet = xy_single("xy-tied", &[3.0, 1.0, 1.0, 0.0], &[&[0.0, 10.0, 2.0, 0.0]]);
    assert_approx_eq(compute_sheet_auc(&tied_sheet, 0, &AucOptions::default()).unwrap().total_area, 9.0, AUC_ABS_TOL, 0.0, "sheet tied auc");

    // 3. Only 1 distinct finite X rejects cleanly rather than emitting 0.
    assert!(matches!(compute_auc(&[(1.0, 2.0), (1.0, 10.0)], &AucOptions::default()), Err(TransformError::InvalidInput { .. })));
}

#[test]
fn savitzky_golay_nanoscale_non_uniform_uses_relative_grid_tolerance() {
    let xs_nm = [0.0_f64, 1.0, 2.0, 10.0, 50.0, 60.0, 70.0, 80.0, 90.0];
    let pts: Vec<(f64, f64)> = xs_nm.iter().map(|&nm| (nm * 1e-9, 2.5e9 * (nm * 1e-9) + 1.5)).collect();
    for method in [SmoothMethod::SavitzkyGolay5, SmoothMethod::SavitzkyGolay7, SmoothMethod::SavitzkyGolay9] {
        for ((x, y_exp), (sx, sy)) in pts.iter().zip(smooth_xy(&pts, method).unwrap().iter()) {
            assert_approx_eq(*sx, *x, 1e-24, 0.0, "nanoscale x preserved");
            assert_approx_eq(*sy, *y_exp, 1e-9, 1e-11, &format!("{method:?} nanoscale linear exactness"));
        }
    }
}

#[test]
fn curve_transforms_reject_non_finite_inf_and_nan_inputs() {
    for bad in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        for pts in [[(0.0, 1.0), (bad, 2.0), (3.0, 4.0)], [(0.0, 1.0), (1.0, bad), (3.0, 4.0)]] {
            assert!(matches!(compute_auc(&pts, &AucOptions::default()), Err(TransformError::InvalidInput { .. })), "AUC bad={bad:?}");
            for method in
                [SmoothMethod::SavitzkyGolay5, SmoothMethod::MovingAverage { window: 3 }, SmoothMethod::Lowess { span: 0.7, robustness_iters: 1 }]
            {
                assert!(matches!(smooth_xy(&pts, method), Err(TransformError::InvalidInput { .. })), "{method:?} bad={bad:?}");
            }
            assert!(matches!(differentiate_xy(&pts, DerivativeOrder::First), Err(TransformError::InvalidInput { .. })), "diff bad={bad:?}");
            assert!(matches!(integrate_xy(&pts, 0.0), Err(TransformError::InvalidInput { .. })), "integrate bad={bad:?}");
        }
        assert!(
            matches!(
                compute_auc_with_se(&[(0.0, 1.0, 0.1), (1.0, 2.0, bad), (2.0, 3.0, 0.2)], &AucOptions::default()),
                Err(TransformError::InvalidInput { .. })
            ),
            "AUC SE bad={bad:?}"
        );
        for bad_opt in [
            AucOptions { baseline: bad, ..AucOptions::default() },
            AucOptions { min_peak_height: bad, ..AucOptions::default() },
            AucOptions { min_area_fraction: bad, ..AucOptions::default() },
        ] {
            assert!(matches!(compute_auc(&[(0.0, 1.0), (2.0, 3.0)], &bad_opt), Err(TransformError::InvalidSpec { .. })), "AUC opt bad={bad:?}");
        }
        assert!(matches!(integrate_xy(&[(0.0, 1.0), (2.0, 3.0)], bad), Err(TransformError::InvalidSpec { .. })), "integrate baseline bad={bad:?}");
    }
}

#[test]
fn savitzky_golay_caps_window_and_rejects_duplicate_x_when_short() {
    let pts: Vec<(f64, f64)> = (0..12).map(|i| (i as f64, (i as f64).powi(2))).collect();
    assert!(matches!(smooth_xy(&pts, SmoothMethod::SavitzkyGolayGeneral { window: 503, order: 3 }), Err(TransformError::InvalidSpec { .. })));
    assert!(matches!(smooth_xy(&pts, SmoothMethod::SavitzkyGolayGeneral { window: 10_001, order: 12 }), Err(TransformError::InvalidSpec { .. })));
    assert!(matches!(curvebook_transform_curve::savitzky_golay_derivative(&pts, 503, 3, 1), Err(TransformError::InvalidSpec { .. })));

    // Duplicate X across the entire short series (n < window) must return InvalidInput for deriv > 0
    // consistently with n >= window rather than silently returning zeros.
    let dup_short = [(1.0, 2.0), (1.0, 5.0), (1.0, 9.0)];
    assert!(matches!(curvebook_transform_curve::savitzky_golay_derivative(&dup_short, 5, 2, 1), Err(TransformError::InvalidInput { .. })));
    let dup_long = [(1.0, 2.0), (1.0, 5.0), (1.0, 9.0), (1.0, 4.0), (1.0, 8.0)];
    assert!(matches!(curvebook_transform_curve::savitzky_golay_derivative(&dup_long, 5, 2, 1), Err(TransformError::InvalidInput { .. })));
    // deriv == 0 on identical X still smooths cleanly to the mean.
    let smooth_dup = smooth_xy(&dup_short, SmoothMethod::SavitzkyGolayGeneral { window: 5, order: 2 }).unwrap();
    for &(_, y) in &smooth_dup {
        assert_approx_eq(y, 16.0 / 3.0, 1e-12, 0.0, "dup-X deriv=0 mean");
    }
    // Single point with deriv > 0 also returns InvalidInput consistently.
    assert!(matches!(curvebook_transform_curve::savitzky_golay_derivative(&[(2.0, 5.0)], 5, 2, 1), Err(TransformError::InvalidInput { .. })));
    // Exact boundary window == MAX_SAVITZKY_GOLAY_WINDOW is accepted; +2 is rejected.
    let max_w = curvebook_transform_curve::MAX_SAVITZKY_GOLAY_WINDOW;
    assert!(smooth_xy(&pts, SmoothMethod::SavitzkyGolayGeneral { window: max_w, order: 2 }).is_ok());
    assert!(matches!(smooth_xy(&pts, SmoothMethod::SavitzkyGolayGeneral { window: max_w + 2, order: 2 }), Err(TransformError::InvalidSpec { .. })));
}

#[test]
fn savitzky_golay_uniform_qr_reuse_is_exact_on_polynomials_and_supports_cancellation() {
    use std::sync::atomic::AtomicBool;

    use curvebook_doc::{AnalysisKind, AnalysisSpec, CurveCalculusOp, CurveCalculusSpec};
    use curvebook_transform_curve::{
        CurveSheetOp, apply_curve_calculus_to_sheet_cancellable, execute_curve_calculus_cancellable, savitzky_golay_derivative,
        savitzky_golay_derivative_cancellable, smooth_xy_cancellable,
    };

    // Exact reproduction of quartic polynomial f(x) = 0.5 x^4 - 2 x^3 + 3 x^2 - 4 x + 7
    // and its 1st/2nd/3rd derivatives across interior and Gorry boundary points.
    let n = 200;
    let pts: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let x = -5.0 + (i as f64) * 0.05;
            let y = (((0.5 * x - 2.0) * x + 3.0) * x - 4.0) * x + 7.0;
            (x, y)
        })
        .collect();
    for (window, order) in [(11, 4), (51, 4), (51, 6)] {
        let s0 = smooth_xy(&pts, SmoothMethod::SavitzkyGolayGeneral { window, order }).unwrap();
        let d1 = savitzky_golay_derivative(&pts, window, order, 1).unwrap();
        let d2 = savitzky_golay_derivative(&pts, window, order, 2).unwrap();
        let d3 = savitzky_golay_derivative(&pts, window, order, 3).unwrap();
        for i in 0..n {
            let (x, y) = pts[i];
            let exp_d1 = ((2.0 * x - 6.0) * x + 6.0) * x - 4.0;
            let exp_d2 = (6.0 * x - 12.0) * x + 6.0;
            let exp_d3 = 12.0 * x - 12.0;
            assert_approx_eq(s0[i].1, y, 1e-8, 1e-10, &format!("w={window} o={order} d0 i={i}"));
            assert_approx_eq(d1[i].1, exp_d1, 1e-7, 1e-9, &format!("w={window} o={order} d1 i={i}"));
            assert_approx_eq(d2[i].1, exp_d2, 1e-6, 1e-8, &format!("w={window} o={order} d2 i={i}"));
            assert_approx_eq(d3[i].1, exp_d3, 1e-5, 1e-7, &format!("w={window} o={order} d3 i={i}"));
        }
    }

    // Uniform-grid QR reuse handles large series + wide windows cleanly.
    let large: Vec<(f64, f64)> = (0..2_000)
        .map(|i| {
            let x = (i as f64) * 0.01;
            (x, (2.0 * x).sin() + 0.3 * x)
        })
        .collect();
    let large_smoothed = smooth_xy(&large, SmoothMethod::SavitzkyGolayGeneral { window: 51, order: 6 }).unwrap();
    assert_eq!(large_smoothed.len(), large.len());
    assert!(large_smoothed.iter().all(|&(_, y)| y.is_finite()));

    // Cooperative cancellation returns TransformError::Cancelled across curve-calculus entry points.
    let cancelled = AtomicBool::new(true);
    assert_eq!(
        smooth_xy_cancellable(&large, SmoothMethod::SavitzkyGolayGeneral { window: 51, order: 4 }, Some(&cancelled)),
        Err(TransformError::Cancelled)
    );
    assert_eq!(smooth_xy_cancellable(&large, SmoothMethod::SavitzkyGolay5, Some(&cancelled)), Err(TransformError::Cancelled));
    assert_eq!(savitzky_golay_derivative_cancellable(&large, 51, 4, 1, Some(&cancelled)), Err(TransformError::Cancelled));

    let xs: Vec<f64> = pts.iter().map(|&(x, _)| x).collect();
    let ys: Vec<f64> = pts.iter().map(|&(_, y)| y).collect();
    let sheet = xy_single("xy-sg-cancel", &xs, &[&ys]);
    assert_eq!(
        apply_curve_calculus_to_sheet_cancellable(
            &sheet,
            CurveSheetOp::Smooth(SmoothMethod::SavitzkyGolayGeneral { window: 11, order: 4 }),
            Some(&cancelled),
        ),
        Err(TransformError::Cancelled)
    );
    let spec = CurveCalculusSpec { operation: CurveCalculusOp::SmoothSavitzkyGolay { window: 11, order: 4 } };
    let analysis = AnalysisSpec::new("an-sg-cancel", "xy-sg-cancel", AnalysisKind::CurveCalculus(spec)).unwrap();
    let ctx = curvebook_transform_curve::TransformContext::default();
    assert_eq!(execute_curve_calculus_cancellable(&sheet, &analysis, &spec, &ctx, Some(&cancelled)), Err(TransformError::Cancelled));
}

#[test]
fn integrate_xy_collapses_duplicate_x_deterministically_and_rejects_overflow() {
    // FT-18: Duplicate X points must collapse to their mean Y regardless of input permutation.
    let pts_a = [(0.0, 0.0), (1.0, 2.0), (1.0, 6.0), (3.0, 4.0)];
    let pts_b = [(0.0, 0.0), (1.0, 6.0), (1.0, 2.0), (3.0, 4.0)];
    let int_a = integrate_xy(&pts_a, 0.0).unwrap();
    let int_b = integrate_xy(&pts_b, 0.0).unwrap();
    assert_eq!(int_a.len(), 3, "duplicate X=1 must collapse to a single knot");
    assert_eq!(int_a, int_b, "integrate_xy must be invariant to tied-X order");
    // Knots: (0,0) -> (1,4) -> (3,4): area = 0.5*1*4 = 2.0, then + 2*4 = 10.0.
    assert_approx_eq(int_a[1].1, 2.0, 1e-12, 0.0, "tied-X first segment");
    assert_approx_eq(int_a[2].1, 10.0, 1e-12, 0.0, "tied-X second segment");

    // FT-18: Overflowing trapezoid area must return InvalidInput instead of silent Inf.
    let huge = [(0.0, 1e308), (10.0, 1e308)];
    assert!(matches!(integrate_xy(&huge, 0.0), Err(TransformError::InvalidInput { .. })));
}

#[test]
fn curve_calculus_validates_parametric_summary_y_and_populates_observation_accounting() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, CurveCalculusOp, CurveCalculusSpec, DataSheet, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_transform_curve::execute_curve_calculus_cancellable;

    // malformed parametric pre-summarized Y (negative SD or N = 0) must return SummaryPoint error.
    let mut bad_xy = XyTable::new(SubcolumnMode::MeanSdN, 1, 3).unwrap();
    for r in 0..3 {
        bad_xy.set_x_cell(r, Cell::number(r as f64)).unwrap();
    }
    bad_xy.data_sets[0].cells[0] = vec![Cell::number(1.0), Cell::number(0.1), Cell::number(3.0)];
    bad_xy.data_sets[0].cells[1] = vec![Cell::number(2.0), Cell::number(-0.5), Cell::number(3.0)];
    bad_xy.data_sets[0].cells[2] = vec![Cell::number(3.0), Cell::number(0.1), Cell::number(3.0)];
    let bad_sheet = DataSheet::new("calc-bad-sd", "Bad SD", TableArchetype::Xy(bad_xy)).unwrap();
    let spec = CurveCalculusSpec { operation: CurveCalculusOp::FirstDerivative };
    let analysis = AnalysisSpec::new("an-calc-bad", bad_sheet.id.clone(), AnalysisKind::CurveCalculus(spec)).unwrap();
    let ctx = curvebook_transform_curve::TransformContext::default();
    assert!(matches!(execute_curve_calculus_cancellable(&bad_sheet, &analysis, &spec, &ctx, None), Err(TransformError::SummaryPoint(_))));

    // valid curve calculus execution populates observation_accounting.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    for (r, x) in [0.0_f64, 1.0, 2.0, 3.0, 4.0].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
    }
    xy.data_sets[0].cells[0][0] = Cell::number(0.0);
    xy.data_sets[0].cells[1][0] = Cell { value: curvebook_doc::CellValue::Number(1.0), excluded: true };
    xy.data_sets[0].cells[2][0] = Cell::number(4.0);
    xy.data_sets[0].cells[3][0] = Cell::text("na-val");
    xy.data_sets[0].cells[4][0] = Cell::number(16.0);
    let sheet = DataSheet::new("calc-acc", "Calc Acc", TableArchetype::Xy(xy)).unwrap();
    let an_ok = AnalysisSpec::new("an-calc-acc", sheet.id.clone(), AnalysisKind::CurveCalculus(spec)).unwrap();
    let res = execute_curve_calculus_cancellable(&sheet, &an_ok, &spec, &ctx, None).unwrap();
    let acc = res.observation_accounting.expect("Curve Calculus must populate observation_accounting");
    assert_eq!(acc.analyzed, 3);
    assert_eq!(acc.excluded_cells, 1);
    assert_eq!(acc.ignored_non_numeric_cells, 1);
    assert_eq!(acc.omitted_excluded, 1);
    assert_eq!(acc.omitted_non_numeric, 1);

    // CB-1549: 10 X values in triplicate with 1 replicate excluded -> 29 observations analyzed, 1 omitted_excluded.
    let mut xy_trip = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 10).unwrap();
    for r in 0..10 {
        xy_trip.set_x_cell(r, Cell::number(r as f64)).unwrap();
        for (s, cell) in xy_trip.data_sets[0].cells[r].iter_mut().enumerate() {
            *cell = Cell::number(((r + 1) * (r + 1)) as f64 + s as f64 * 0.1);
        }
    }
    xy_trip.data_sets[0].cells[5][2].excluded = true;
    let trip_sheet = DataSheet::new("calc-trip", "Calc Trip", TableArchetype::Xy(xy_trip)).unwrap();
    let an_trip = AnalysisSpec::new("an-calc-trip", trip_sheet.id.clone(), AnalysisKind::CurveCalculus(spec)).unwrap();
    let res_trip = execute_curve_calculus_cancellable(&trip_sheet, &an_trip, &spec, &ctx, None).unwrap();
    let acc_trip = res_trip.observation_accounting.expect("triplicate observation_accounting");
    assert_eq!(acc_trip.analyzed, 29);
    assert_eq!(acc_trip.excluded_cells, 1);
    assert_eq!(acc_trip.omitted_excluded, 1);
}

#[test]
fn differentiate_and_integrate_xy_match_exact_calculus_oracle() {
    let cf = CaseFile::from_json_str(
        "crates/transform/tests/oracles/core_gap_oracles.json",
        include_str!("../../../transform/tests/oracles/core_gap_oracles.json"),
    )
    .unwrap();
    let case = cf.case("curve_calculus_linear_exact").unwrap();
    let xs = case.input_f64_vec(&cf.file, "x").unwrap();
    let ys = case.input_f64_vec(&cf.file, "y").unwrap();
    let pts: Vec<(f64, f64)> = xs.into_iter().zip(ys).collect();

    let deriv = differentiate_xy(&pts, DerivativeOrder::First).unwrap();
    assert_eq!(deriv.len(), pts.len());
    let integral = integrate_xy(&pts, 0.0).unwrap();
    assert_eq!(integral.len(), pts.len());

    cf.assert_case("curve_calculus_linear_exact", &[("deriv_interior", deriv[2].1.into()), ("cum_int_end", integral[4].1.into())]);
}

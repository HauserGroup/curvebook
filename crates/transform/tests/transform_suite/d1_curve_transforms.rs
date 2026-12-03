//! Independent curve-transform references. AUC uses exact piecewise-linear geometry and
//! Bailer (1988) trapezoidal SE weights. Smoothing values are from R 4.5.2 using local cubic
//! least squares (Savitzky & Golay 1964, Gorry 1990) and Cleveland (1979) LOWESS.
//! Reproduce the smoothing values with `reference/curve_smoothing.R`.

use curvebook_doc::SubcolumnMode;
use curvebook_testkit::assert_approx_eq;
use curvebook_transform::{
    AucOptions, AucResult, DerivativeOrder, SmoothMethod, TransformError, compute_auc, compute_auc_with_se, compute_sheet_auc, differentiate_xy,
    integrate_xy, smooth_xy,
};

use crate::common::{Xy3Col, xy_3sub, xy_3sub_clean, xy_single};

// Geometry is exact for piecewise-linear curves. The allowance covers binary64 rounding of
// crossing coordinates and sums over a few short segments.
const AUC_ABS_TOL: f64 = 1e-12;
// The reference and production smoothers use different least-squares routines and weighting
// arithmetic. Allow 2e-11 in y units, including for predictions near zero.
const SMOOTH_ABS_TOL: f64 = 2e-11;

fn assert_irregular_auc(result: &AucResult) {
    // Baseline-relative ordinates at x = [0, 2, 5, 9] are [-2, 3, -1, 2].
    // The three crossings are 4/5, 17/4, and 19/3. Summing triangle areas gives
    // positive 9/5 + 27/8 + 8/3 and negative 4/5 + 3/8 + 2/3.
    assert_approx_eq(result.total_area, 941.0 / 120.0 + 221.0 / 120.0, AUC_ABS_TOL, 0.0, "total unsigned area");
    assert_approx_eq(result.positive_area, 941.0 / 120.0, AUC_ABS_TOL, 0.0, "positive area");
    assert_approx_eq(result.negative_area, 221.0 / 120.0, AUC_ABS_TOL, 0.0, "negative area");
    assert_approx_eq(result.net_area, 6.0, AUC_ABS_TOL, 0.0, "signed net area");
    // Independent SEs [1/8, 1/4, 1/2, 3/8] with trapezoid coefficients [1, 5/2, 7/2, 2].
    assert_approx_eq(result.standard_error.unwrap_or(f64::NAN), (129.0_f64 / 32.0).sqrt(), AUC_ABS_TOL, 0.0, "net area SE");
}

#[test]
fn irregular_auc_matches_triangle_areas_crossings_and_independent_se() {
    let points = [(0.0, 0.0, 0.125), (2.0, 5.0, 0.25), (5.0, 1.0, 0.5), (9.0, 4.0, 0.375)];
    let result = compute_auc_with_se(&points, &AucOptions { baseline: 2.0, ..AucOptions::default() }).unwrap();
    assert_irregular_auc(&result);

    let [first, second] = result.peaks.as_slice() else {
        panic!("expected two positive excursions, got {}", result.peaks.len());
    };
    assert_approx_eq(first.start_x, 4.0 / 5.0, AUC_ABS_TOL, 0.0, "first peak starts at crossing");
    assert_approx_eq(first.end_x, 17.0 / 4.0, AUC_ABS_TOL, 0.0, "first peak ends at crossing");
    assert_approx_eq(first.area, 207.0 / 40.0, AUC_ABS_TOL, 0.0, "first peak area");
    assert_approx_eq(second.start_x, 19.0 / 3.0, AUC_ABS_TOL, 0.0, "second peak starts at crossing");
    assert_approx_eq(second.end_x, 9.0, AUC_ABS_TOL, 0.0, "second peak ends at the last observation");
    assert_approx_eq(second.area, 8.0 / 3.0, AUC_ABS_TOL, 0.0, "second peak area");
}

#[test]
fn sheet_auc_excludes_summary_row_and_converts_sd_to_se() {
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
    assert_irregular_auc(&result);
}

fn assert_smoothed<const N: usize>(points: &[(f64, f64); N], method: SmoothMethod, expected: [f64; N]) {
    let actual = smooth_xy(points, method).unwrap();
    assert_eq!(actual.len(), N);
    for ((&(actual_x, actual_y), &(x, _)), expected_y) in actual.iter().zip(points).zip(expected) {
        assert_eq!(actual_x.to_bits(), x.to_bits(), "{method:?} output coordinate");
        assert_approx_eq(actual_y, expected_y, SMOOTH_ABS_TOL, 0.0, &format!("{method:?} at x={x}"));
    }
}

#[test]
fn irregular_savitzky_golay_matches_local_cubic_regression_at_every_point() {
    let points =
        [(0.0, 1.0), (1.0, 3.0), (3.0, 0.0), (4.0, 5.0), (7.0, 2.0), (9.0, 10.0), (10.0, 4.0), (14.0, 13.0), (17.0, 6.0), (18.0, 15.0), (23.0, 11.0)];
    for (method, expected) in [
        (
            SmoothMethod::SavitzkyGolay5,
            [
                1.717_241_379_310_348,
                1.326_436_781_609_197,
                2.510_344_827_586_206,
                2.123_420_796_890_186,
                5.262_846_748_522_055,
                5.638_526_521_464_284,
                7.844_393_592_677_346,
                9.375_611_832_304_745,
                11.289_328_674_637_183,
                10.834_653_668_723_215,
                11.189_873_337_038_245,
            ],
        ),
        (
            SmoothMethod::SavitzkyGolay7,
            [
                1.789_244_590_494_107,
                1.529_611_496_110_986,
                2.062_055_280_976_296,
                2.683_982_827_386_079,
                4.016_099_578_150_451,
                6.564_823_705_143_311,
                6.779_876_857_705_929,
                10.725_052_911_507_074,
                11.165_796_848_707_792,
                11.142_007_809_022_097,
                11.165_239_070_181_03,
            ],
        ),
        (
            SmoothMethod::SavitzkyGolay9,
            [
                2.410_676_882_519_137,
                1.554_319_506_773_515,
                1.317_412_270_203_779,
                1.786_594_951_863_473,
                4.643_083_451_523_416,
                6.065_846_202_698_316,
                7.170_871_859_635_028,
                9.965_221_106_049_745,
                11.343_047_809_563_542,
                11.610_429_818_523_151,
                11.042_860_747_568_37,
            ],
        ),
    ] {
        assert_smoothed(&points, method, expected);
    }
}

#[test]
fn lowess_matches_local_robust_regression_with_an_outlier() {
    let points = [
        (0.0, 2.0),
        (1.0, 4.0),
        (2.0, 3.0),
        (4.0, 6.0),
        (5.0, 5.0),
        (7.0, 8.0),
        (8.0, 42.0),
        (11.0, 10.0),
        (12.0, 9.0),
        (14.0, 13.0),
        (15.0, 12.0),
        (17.0, 13.0),
        (20.0, 17.0),
    ];
    let span = 0.65;
    for (robustness_iters, expected) in [
        (
            0,
            [
                -0.010_657_546_968_800_89,
                1.900_199_851_178_507,
                4.004_298_528_188_856,
                8.861_584_086_683_003,
                11.510_579_444_550_84,
                16.442_904_402_907_8,
                16.426_698_166_310_715,
                16.189_042_056_973_115,
                14.767_015_647_626_14,
                11.867_050_334_377_934,
                12.513_955_443_977_258,
                13.965_267_872_714_259,
                16.235_818_818_780_25,
            ],
        ),
        (
            2,
            [
                2.311_236_130_882_126,
                3.043_408_182_436_375,
                3.782_375_318_253_711,
                5.274_069_307_223_749,
                6.034_231_508_307_229,
                7.370_504_814_905_786,
                7.887_420_820_359_51,
                9.779_894_211_791_717,
                10.396_974_588_354_592,
                11.574_016_484_355_504,
                12.377_599_003_399_693,
                14.030_029_227_958_69,
                16.475_073_797_306_766,
            ],
        ),
    ] {
        assert_smoothed(&points, SmoothMethod::Lowess { span, robustness_iters }, expected);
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
    assert!(matches!(curvebook_transform::savitzky_golay_derivative(&pts, 503, 3, 1), Err(TransformError::InvalidSpec { .. })));

    // Duplicate X across the entire short series (n < window) must return InvalidInput for deriv > 0
    // consistently with n >= window rather than silently returning zeros.
    let dup_short = [(1.0, 2.0), (1.0, 5.0), (1.0, 9.0)];
    assert!(matches!(curvebook_transform::savitzky_golay_derivative(&dup_short, 5, 2, 1), Err(TransformError::InvalidInput { .. })));
    let dup_long = [(1.0, 2.0), (1.0, 5.0), (1.0, 9.0), (1.0, 4.0), (1.0, 8.0)];
    assert!(matches!(curvebook_transform::savitzky_golay_derivative(&dup_long, 5, 2, 1), Err(TransformError::InvalidInput { .. })));
    // deriv == 0 on identical X still smooths cleanly to the mean.
    let smooth_dup = smooth_xy(&dup_short, SmoothMethod::SavitzkyGolayGeneral { window: 5, order: 2 }).unwrap();
    for &(_, y) in &smooth_dup {
        assert_approx_eq(y, 16.0 / 3.0, 1e-12, 0.0, "dup-X deriv=0 mean");
    }
    // Single point with deriv > 0 also returns InvalidInput consistently.
    assert!(matches!(curvebook_transform::savitzky_golay_derivative(&[(2.0, 5.0)], 5, 2, 1), Err(TransformError::InvalidInput { .. })));
    // Exact boundary window == MAX_SAVITZKY_GOLAY_WINDOW is accepted; +2 is rejected.
    let max_w = curvebook_transform::MAX_SAVITZKY_GOLAY_WINDOW;
    assert!(smooth_xy(&pts, SmoothMethod::SavitzkyGolayGeneral { window: max_w, order: 2 }).is_ok());
    assert!(matches!(smooth_xy(&pts, SmoothMethod::SavitzkyGolayGeneral { window: max_w + 2, order: 2 }), Err(TransformError::InvalidSpec { .. })));
}

#[test]
fn savitzky_golay_uniform_qr_reuse_is_exact_on_polynomials_and_supports_cancellation() {
    use std::sync::atomic::AtomicBool;

    use curvebook_doc::{AnalysisKind, AnalysisSpec, CurveCalculusOp, CurveCalculusSpec};
    use curvebook_transform::{
        CurveSheetOp, TransformContext, apply_curve_calculus_to_sheet_cancellable, execute_analysis_transform_cancellable,
        execute_curve_calculus_cancellable, savitzky_golay_derivative, savitzky_golay_derivative_cancellable, smooth_xy_cancellable,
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
    let ctx = TransformContext::default();
    assert_eq!(execute_curve_calculus_cancellable(&sheet, &analysis, &spec, &ctx, Some(&cancelled)), Err(TransformError::Cancelled));
    assert_eq!(execute_analysis_transform_cancellable(&sheet, &analysis, &ctx, Some(&cancelled)), Err(TransformError::Cancelled));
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
fn d1_oracle_lineweaver_burk_exact_and_noisy_match_r_4_5_2() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, DataSheet, ErrorPropagationMode, PharmacologyTransformPreset, SheetId, TableArchetype,
        TransformAnalysisSpec, XyTable,
    };
    use curvebook_transform::{TransformContext, execute_analysis_transform};

    // 1. Exact Michaelis-Menten curve with S = 0 boundary row: v = 100 * S / (2 + S) -> blanked at S = 0.
    let mut xy0 = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    xy0.x_title = String::from("[S]");
    xy0.data_sets[0].title = String::from("Velocity");
    for (r, &s) in [0.0, 1.0, 2.0, 4.0, 8.0].iter().enumerate() {
        xy0.set_x_cell(r, Cell::number(s)).unwrap();
        let v = if s == 0.0 { 0.0 } else { 100.0 * s / (2.0 + s) };
        xy0.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let sheet0 = DataSheet::new(SheetId::new("xy-lb-exact"), "MM Exact", TableArchetype::Xy(xy0)).unwrap();
    let lb_kind = AnalysisKind::Transform(TransformAnalysisSpec::Math {
        x_transform: None,
        y_transform: None,
        error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
        pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk),
        interchange_xy: false,
        zero_x_substitute: None,
        asymmetric_ci_policy: Default::default(),
    });
    let rs0 = execute_analysis_transform(
        &sheet0,
        &AnalysisSpec::new(SheetId::new("res-lb0"), sheet0.id.clone(), lb_kind.clone()).unwrap(),
        &TransformContext::default(),
    )
    .unwrap();
    let TableArchetype::Xy(out0) = &rs0.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected XY");
    };
    assert_eq!(out0.x_title, "1 / [S]");
    assert!(out0.x_summary_at(0).unwrap().is_none() && out0.data_sets[0].cells[0][0].active_number().is_none());
    assert_approx_eq(rs0.lookup_scalar("Apparent Vmax", Some(0)).unwrap(), 100.0, 1e-10, 1e-10, "exact Vmax");
    assert_approx_eq(rs0.lookup_scalar("Apparent Km", Some(0)).unwrap(), 2.0, 1e-10, 1e-10, "exact Km");
    assert_approx_eq(rs0.lookup_scalar("Lineweaver-Burk R squared", Some(0)).unwrap(), 1.0, 1e-12, 0.0, "exact R2");
    assert!(rs0.checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.assumption.contains("distortion")));

    // 2. Noisy kinetics verified against R `stats::lm(I(1/v) ~ I(1/s))`
    //    (committed generator: `crates/transform/tests/reference/r23_transform_oracles.R` -> `lineweaver_burk`).
    let s_lb = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0];
    let v_lb = [18.5, 31.2, 48.0, 64.5, 78.2, 86.4];
    let xy_n = xy_single("xy-lb-noisy", &s_lb, &[&v_lb]);
    let rs_n = execute_analysis_transform(
        &xy_n,
        &AnalysisSpec::new(SheetId::new("res-lbn"), xy_n.id.clone(), lb_kind).unwrap(),
        &TransformContext::default(),
    )
    .unwrap();
    let TableArchetype::Xy(out_n) = &rs_n.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected XY");
    };
    for (r, (&s, &v)) in s_lb.iter().zip(v_lb.iter()).enumerate() {
        assert_approx_eq(out_n.x_summary_at(r).unwrap().unwrap(), 1.0 / s, 1e-14, 1e-14, "1/S cell");
        assert_approx_eq(out_n.data_sets[0].cells[r][0].active_number().unwrap(), 1.0 / v, 1e-14, 1e-14, "1/v cell");
    }
    // oracle: R 4.6.1 stats::lm(I(1/v) ~ I(1/s)) -> Vmax = 1/b0, Km = b1/b0, R^2
    assert_approx_eq(rs_n.lookup_scalar("Apparent Vmax", Some(0)).unwrap(), 99.646_205_990_126, 1e-9, 1e-9, "noisy R Apparent Vmax");
    assert_approx_eq(rs_n.lookup_scalar("Apparent Km", Some(0)).unwrap(), 2.191_364_020_170, 1e-9, 1e-9, "noisy R Apparent Km");
    assert_approx_eq(rs_n.lookup_scalar("Lineweaver-Burk R squared", Some(0)).unwrap(), 0.999_948_207_955, 1e-10, 1e-10, "noisy R LB R2");
}

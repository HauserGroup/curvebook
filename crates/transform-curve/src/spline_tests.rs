use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, DataSheet, ResultCell, ResultTabKind, SplineLowessMethod as Method, SplineLowessSpec as Spec, SubcolumnMode,
    TableArchetype, XyTable,
};

use super::{
    FittedCurveModel, execute_spline_lowess, fit_akima_subspline, fit_lowess_curve, fit_natural_cubic_spline, fit_point_to_point,
    fit_smoothing_spline,
};
use crate::test_helpers as th;
use curvebook_transform_core::TransformError;

fn run_spline(sheet: &DataSheet, spec: &Spec) -> Result<curvebook_doc::ResultSheet, TransformError> {
    let analysis = AnalysisSpec::new("res", sheet.id.as_str(), AnalysisKind::FitSplineLowess(spec.clone())).unwrap();
    execute_spline_lowess(sheet, &analysis, spec)
}

#[test]
fn aud_04_04_lowess_constant_midpoint_and_bisquare_peak_never_collapse_to_zero() {
    let model = fit_lowess_curve(&(0..6).map(|i| (i as f64, 100.0)).collect::<Vec<_>>(), 0.25, 0).unwrap();
    for xq in [0.5, 1.5, 2.5, 3.5, 4.5, 0.25, 2.75] {
        th::assert_close(model.eval(xq), 100.0, 1e-12);
    }
    let mut peak_pts: Vec<(f64, f64)> = (0..21).map(|i| (i as f64, 50.0)).collect();
    (peak_pts[10].1, peak_pts[11].1) = (200.0, 200.0);
    let peak_model = fit_lowess_curve(&peak_pts, 0.15, 3).unwrap();
    assert!((0..21).all(|i| {
        let y = peak_model.eval(i as f64);
        y.is_finite() && y >= 49.0
    }));
}

#[test]
fn aud_04_05_solve_inverse_scale_invariance_and_extrapolated_tails() {
    let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
        "crates/transform/tests/oracles/spline_lowess.json",
        include_str!("../../transform/tests/oracles/spline_lowess.json"),
    )
    .unwrap();
    let arch = fit_natural_cubic_spline(&[(0.0, 0.0), (1e8, 1.0), (2e8, 1.0), (3e8, 0.0)]).unwrap();
    cf.assert_single("natural_cubic_spline_arch_midpoint_exact", arch.eval(1.5e8));
    let arch_roots = arch.solve_inverse(1.1, 0.0, 3e8);
    assert_eq!(arch_roots.len(), 2, "{arch_roots:?}");
    for r in arch_roots {
        th::assert_close(arch.eval(r), 1.1, 1e-9);
    }

    let small = [(0.0, 0.0), (1.0, 1e-13), (2.0, 0.0), (3.0, 1e-13)];
    assert!(fit_natural_cubic_spline(&small).unwrap().solve_inverse(5e-13, 0.0, 3.0).is_empty());
    assert!(fit_lowess_curve(&small, 0.75, 0).unwrap().solve_inverse(5e-13, 0.0, 3.0).is_empty());

    for scale in [1e-9_f64, 1e-12_f64] {
        let m = fit_natural_cubic_spline(&[(0.0, 0.0), (0.5 * scale, 1.0), (scale, 0.0)]).unwrap();
        let roots = m.solve_inverse(0.5, 0.0, scale);
        assert_eq!(roots.len(), 2, "scale={scale:e}: {roots:?}");
        for r in roots {
            th::assert_close(m.eval(r), 0.5, 1e-10);
        }
    }

    let lin = [(0.0, 0.0), (1.0, 2.0), (2.0, 4.0)];
    for model in [fit_natural_cubic_spline(&lin).unwrap(), fit_point_to_point(&lin).unwrap()] {
        for (y, exp_x) in [(-4.0, -2.0), (8.0, 4.0)] {
            let r = model.solve_inverse(y, -5.0, 5.0);
            assert_eq!(r.len(), 1);
            th::assert_close(r[0], exp_x, 1e-12);
        }
    }
}

#[test]
fn aud_04_06_excluded_and_text_cells_not_fabricated_as_unknowns() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 8).unwrap();
    for (r, (x, y)) in [
        (Cell::number(0.0), Cell::number(0.0)),
        (Cell::number(1.0), Cell::number(2.0)),
        (Cell::number(2.0), Cell::number(4.0)),
        (Cell::number(3.0), Cell::number(6.0)),
        (Cell::number(1.5), Cell::excluded_number(999.0)),
        (Cell::excluded_number(2.5), Cell::number(5.0)),
        (Cell::number(2.0), Cell::text("BLQ")),
        (Cell::number(1.5), Cell::empty()),
    ]
    .into_iter()
    .enumerate()
    {
        xy.set_x_cell(r, x).unwrap();
        xy.data_sets[0].cells[r][0] = y;
    }
    let spec = Spec { method: Method::NaturalCubicSpline, interpolate_unknowns: true, ..Spec::default() };
    let res = run_spline(&DataSheet::new("excl-unk", "Excl", TableArchetype::Xy(xy)).unwrap(), &spec).unwrap();
    let unk = res.tabs.iter().find(|t| t.kind == ResultTabKind::InterpolatedUnknowns).unwrap();
    assert_eq!((unk.rows.len(), unk.row_labels[0].as_str()), (1, "Row 8"));
}

#[test]
fn aud_13_20_presummarized_y_validation_rejects_malformed_summary_rows() {
    let mut xy = XyTable::new(SubcolumnMode::MeanSdN, 1, 4).unwrap();
    for r in 0..3 {
        xy.set_x_cell(r, Cell::number(r as f64)).unwrap();
    }
    xy.data_sets[0].cells = vec![
        th::nums(&[1.0, 0.1, 3.0]),
        th::nums(&[2.0, -0.5, 3.0]),
        th::nums(&[3.0, 0.2, 3.0]),
        vec![Cell::number(1.5), Cell::empty(), Cell::empty()],
    ]
    .into();
    let spec = Spec { method: Method::NaturalCubicSpline, interpolate_unknowns: true, ..Spec::default() };
    assert!(matches!(
        run_spline(&DataSheet::new("ps-bad", "Bad", TableArchetype::Xy(xy.clone())).unwrap(), &spec),
        Err(TransformError::SummaryPoint(_))
    ));
    xy.data_sets[0].cells[1][1] = Cell::number(0.2);
    let res = run_spline(&DataSheet::new("ps-bad", "Good", TableArchetype::Xy(xy)).unwrap(), &spec).unwrap();
    let unk = res.tabs.iter().find(|t| t.kind == ResultTabKind::InterpolatedUnknowns).unwrap();
    assert_eq!((unk.rows.len(), unk.row_labels[0].as_str()), (1, "Row 4"));
}

#[test]
fn aud_04_19_large_lowess_completes_quickly_and_reuses_fitted_y() {
    let n = 4_000_usize;
    let pts: Vec<(f64, f64)> = (0..n).map(|i| (i as f64, (i as f64 * 0.01).sin())).collect();
    let model = fit_lowess_curve(&pts, 0.25, 2).unwrap();
    let FittedCurveModel::Lowess { fitted_y, .. } = &model else { panic!("expected Lowess") };
    assert!(fitted_y.len() == n && fitted_y.iter().all(|v| v.is_finite()) && model.eval(2_000.5).is_finite());
}

#[test]
fn aud_04_26_and_40_akima_overflow_guard_reinsch_clamp_and_infinite_lambda() {
    let check_cubic = |m: FittedCurveModel| {
        let FittedCurveModel::PiecewiseCubic { pieces, left_slope, right_slope, .. } = m else { panic!("expected PiecewiseCubic") };
        assert!(
            left_slope.is_finite()
                && right_slope.is_finite()
                && pieces.iter().all(|p| p.a.is_finite() && p.b.is_finite() && p.c.is_finite() && p.d.is_finite())
        );
    };
    if let Ok(m) = fit_akima_subspline(&[(0.0, 0.0), (1e-160, 1.0), (2e-160, 0.5), (3e-160, 2.0)]) {
        check_cubic(m);
    }
    check_cubic(fit_akima_subspline(&[(0.0, 0.0), (1.0, 1e160), (2.0, 0.5e160), (3.0, 2e160), (4.0, 1.5e160)]).unwrap());

    let large_x = [(0.0, 1.0), (1e6, 2.1), (2e6, 2.9), (3e6, 4.2), (4e6, 5.0)];
    assert!(fit_smoothing_spline(&large_x, None, Some(2.00001)).unwrap().model.eval(1.5e6).is_finite());
    let fit_lin = fit_smoothing_spline(&large_x, None, Some(2.0)).unwrap();
    assert!(fit_lin.lambda.is_infinite() && fit_lin.lambda.is_sign_positive());

    let ys: Vec<_> = large_x.iter().map(|&(_, y)| vec![Cell::number(y)]).collect();
    let sheet = th::xy_sheet("ss-lin", SubcolumnMode::Single, &[0.0, 1e6, 2e6, 3e6, 4e6], &[ys]);
    let res = run_spline(&sheet, &Spec { method: Method::SmoothingSpline, smoothing_df: Some(2.0), ..Spec::default() }).unwrap();
    assert!(!res.scalars.iter().any(|s| s.key == "smoothing_lambda"));
    let summary = res.tabs.iter().find(|t| t.kind == ResultTabKind::MainSummary).unwrap();
    let lam_row = summary.row_labels.iter().position(|l| l.contains("lambda")).unwrap();
    assert_eq!(summary.rows[lam_row][0], ResultCell::Text(String::from("Infinity (linear limit)")));
}

#[test]
fn lowess_and_execute_spline_lowess_respect_cooperative_cancellation() {
    // CB-421: cancellation flag aborts both execute_spline_lowess_cancellable and fit_lowess_sorted_values.
    let xs: Vec<f64> = (0..128).map(|i| i as f64).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| (x * 0.1).sin()).collect();
    let flag = std::sync::atomic::AtomicBool::new(true);
    assert!(matches!(super::fit_lowess_sorted_values(&xs, &ys, 32, 3, Some(&flag)), Err(TransformError::Cancelled)));

    let y_cells: Vec<Vec<Cell>> = ys.iter().map(|&y| vec![Cell::number(y)]).collect();
    let sheet = th::xy_sheet("lowess-cancel", SubcolumnMode::Single, &xs, &[y_cells]);
    let spec = Spec { method: Method::Lowess, ..Spec::default() };
    let analysis = AnalysisSpec::new("an-lowess-cancel", sheet.id.clone(), AnalysisKind::FitSplineLowess(spec.clone())).unwrap();
    assert!(matches!(super::execute_spline_lowess_cancellable(&sheet, &analysis, &spec, Some(&flag)), Err(TransformError::Cancelled)));
}

#[test]
fn smoothing_linear_limit_shifted_and_extreme_x_preserves_precision() {
    // shifted X (timestamp-like 1e12 + offset) must not suffer intercept cancellation.
    let base = 1e12_f64;
    let pts: Vec<(f64, f64)> = [0.0, 1.0, 2.0, 3.0, 4.0].into_iter().map(|t| (base + t, 5.0 + 2.5 * t)).collect();
    let fit = fit_smoothing_spline(&pts, None, Some(2.0)).unwrap();
    for &(x, y_exp) in &pts {
        th::assert_close(fit.model.eval(x), y_exp, 1e-10);
    }

    // Extreme-scale X where unscaled dx * dx overflows must not collapse slope to 0.0.
    let big = [(0.0, 0.0), (1e200, 1e200), (2e200, 2e200)];
    let fit_big = fit_smoothing_spline(&big, None, Some(2.0)).unwrap();
    assert!((fit_big.model.eval(1e200) - 1e200).abs() <= 1e-12 * 1e200);
    assert!((fit_big.model.eval(2e200) - 2e200).abs() <= 1e-12 * 2e200);
}

#[test]
fn reinsch_df_bracket_backs_off_instead_of_snapping_to_linear_limit() {
    // unevenly spaced knots with huge spacing ratio where exponential upper step can
    // overshoot into ill-conditioned lambda must back off and achieve the requested intermediate df.
    let pts = [(0.0, 0.0), (1e-5, 0.2), (2e-5, 0.1), (3e-5, 0.4), (1.0, 2.5), (2.0, 1.2), (3.0, 3.8), (4.0, 2.0), (5.0, 4.5)];
    let target_df = 3.5;
    let fit = fit_smoothing_spline(&pts, None, Some(target_df)).unwrap();
    assert!(fit.lambda.is_finite(), "intermediate df={target_df} must not collapse to linear limit (lambda=Inf)");
    assert!((fit.effective_df - target_df).abs() < 1e-3, "expected df ~ {target_df}, got {}", fit.effective_df);
}

#[test]
fn piecewise_linear_inverse_finds_knot_interior_and_clipped_roots() {
    // direct segment zipping finds exact knot roots, interior crossings, and clipped bounds.
    let model = fit_point_to_point(&[(0.0, 0.0), (1.0, 2.0), (2.0, 0.0), (4.0, 4.0)]).unwrap();
    let roots = model.solve_inverse(1.0, 0.0, 4.0);
    assert_eq!(roots.len(), 3, "got {roots:?}");
    th::assert_close(roots[0], 0.5, 1e-12);
    th::assert_close(roots[1], 1.5, 1e-12);
    th::assert_close(roots[2], 2.5, 1e-12);

    let knot_roots = model.solve_inverse(2.0, 0.0, 4.0);
    assert_eq!(knot_roots.len(), 2, "got {knot_roots:?}");
    th::assert_close(knot_roots[0], 1.0, 1e-12);
    th::assert_close(knot_roots[1], 3.0, 1e-12);

    let clipped = model.solve_inverse(1.0, 1.25, 2.75);
    assert_eq!(clipped.len(), 2, "got {clipped:?}");
    th::assert_close(clipped[0], 1.5, 1e-12);
    th::assert_close(clipped[1], 2.5, 1e-12);
}

#[test]
fn lowess_bisquare_weights_downweight_outliers_when_6_times_mad_overflows() {
    // when mad > f64::MAX / 6.0, 6.0 * mad overflows to +Inf; (r / mad) / 6.0 must still downweight outliers.
    let ys = [0.0, 0.3e308, 0.3e308, 0.3e308, 1.7e308];
    let fitted = [0.0; 5];
    let mut weights = [1.0; 5];
    super::update_bisquare_weights(&ys, &fitted, &mut weights);
    // u_outlier = (1.7e308 / 0.3e308) / 6.0 = 17/18 ~ 0.9444 -> w = (1 - u^2)^2 ~ 0.0117 << 1.0.
    assert!(weights[4] < 0.05 && weights[4] > 0.0, "expected strong downweight, got {}", weights[4]);
    // Residual above 6*mad (even overflowing to +Inf via y - fitted) must receive exact 0.0 weight.
    let ys_inf = [0.0, 0.3e308, 0.3e308, 0.3e308, 1.5e308];
    let fitted_inf = [0.0, 0.0, 0.0, 0.0, -1.5e308];
    super::update_bisquare_weights(&ys_inf, &fitted_inf, &mut weights);
    assert_eq!(weights[4], 0.0);
}

#[test]
fn spline_sampling_handles_extreme_x_span_without_overflow() {
    let sheet = th::xy_sheet(
        "ext-x",
        SubcolumnMode::Single,
        &[-1e308, 0.0, 1e308],
        &[vec![vec![Cell::number(-1.0)], vec![Cell::number(0.0)], vec![Cell::number(1.0)]]],
    );
    let spec = Spec { method: Method::PointToPoint, segment_count: 11, ..Spec::default() };
    let res = run_spline(&sheet, &spec).unwrap();
    let pts = &res.fitted_curves[0].points;
    assert_eq!(pts.len(), 11);
    assert!(pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()), "non-finite sampled point: {pts:?}");
    assert_eq!(pts[0].x, -1e308);
    assert_eq!(pts[5].x, 0.0);
    assert_eq!(pts[10].x, 1e308);

    // Extreme-X inverse solve on [-1e308, 1e308] must not overflow x_hi - x_lo.
    let p2p = fit_point_to_point(&[(-1e308, -1.0), (0.0, 0.0), (1e308, 1.0)]).unwrap();
    let roots = p2p.solve_inverse(0.0, -1e308, 1e308);
    assert_eq!(roots, vec![0.0]);
    let lowess = fit_lowess_curve(&[(-1e308, -1.0), (-0.5e308, -0.5), (0.0, 0.0), (0.5e308, 0.5), (1e308, 1.0)], 0.75, 0).unwrap();
    let l_roots = lowess.solve_inverse(0.0, -1e308, 1e308);
    assert_eq!(l_roots.len(), 1, "{l_roots:?}");
    assert!(l_roots[0].is_finite() && l_roots[0].abs() <= 1e296, "{l_roots:?}");
}

#[test]
fn constant_curve_inverse_interpolation_is_blank_uninvertible() {
    // F48: constant and 1-ULP-constant curves must not return arbitrary X = x_0 or "Multiple crossings (201)".
    for ys in [[5.0, 5.0, 5.0, 5.0, 5.0], [0.3, 0.1 + 0.2, 0.3, 0.1 + 0.2, 0.3]] {
        let pts: Vec<(f64, f64)> = (0..5).map(|i| (i as f64, ys[i])).collect();
        for model in [fit_point_to_point(&pts).unwrap(), fit_natural_cubic_spline(&pts).unwrap(), fit_lowess_curve(&pts, 0.75, 0).unwrap()] {
            assert!(model.solve_inverse(ys[0], 0.0, 4.0).is_empty(), "constant curve must not report roots");
        }
    }

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    for r in 0..5 {
        xy.x_cells[r] = vec![Cell::number(r as f64)];
        xy.data_sets[0].cells[r] = vec![Cell::number(5.0)];
    }
    // Row 5: blank X, Y = 5.0 -> inverse unknown query.
    xy.x_cells[5] = vec![Cell::empty()];
    xy.data_sets[0].cells[5] = vec![Cell::number(5.0)];
    let sheet = DataSheet::new("const-inv", "ConstInv", TableArchetype::Xy(xy)).unwrap();
    for method in [Method::PointToPoint, Method::NaturalCubicSpline, Method::Lowess] {
        let spec = Spec { method, interpolate_unknowns: true, ..Spec::default() };
        let res = run_spline(&sheet, &spec).unwrap();
        let unk_tab = res.tabs.iter().find(|t| t.kind == ResultTabKind::InterpolatedUnknowns).expect("unknowns tab");
        assert_eq!(unk_tab.rows[0][3], ResultCell::Empty, "{method:?}: constant curve inverse X must be blank");
        assert_eq!(unk_tab.rows[0][4], ResultCell::Text(String::from("Uninvertible (constant curve)")), "{method:?}");
    }
}

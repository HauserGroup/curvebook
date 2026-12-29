use curvebook_doc::CiBound;

use super::{
    DataPoint, InverseIntervalSet, InverseQuadraticContext, SimpleLinearOptions, fit_deming_core, simple_linear_regression, solve_inverse_quadratic,
};

#[test]
fn solve_inverse_quadratic_exact_g_eq_1_and_extreme_regimes() {
    // Exact g = 1.0 rational unit test: a = 0, b = 1, x_c = 0, S_xx = 16, k0 in {0.25, 1.25}, t*s = 4 => g = 16 / 16 = 1.0.
    let ctx = InverseQuadraticContext {
        slope: 1.0,
        intercept: 0.0,
        sy_x: 2.0,
        t_crit: 2.0,
        n_inv: 0.25,
        x_center: 0.0,
        x_scale: 1.0,
        s_xx: 16.0,
        s_xx_scaled: 16.0,
        sqrt_sxx: 4.0,
        g: 1.0,
    };
    // d = 5, k_mean = 0.25 -> [0.5*(5 - 4/5), +inf) = [2.1, +inf)
    let s_pos_mean = solve_inverse_quadratic(&ctx, 5.0, 5.0, 0.25);
    assert_eq!(s_pos_mean, InverseIntervalSet::HalfLine { lower: Some(2.1), upper: None });
    assert_eq!(s_pos_mean.to_ci_bounds(), (CiBound::Finite(2.1), CiBound::Open));
    assert!(s_pos_mean.contains(2.1) && s_pos_mean.contains(1e6) && !s_pos_mean.contains(2.0));

    // d = 5, k_cal (m=1) = 1.25 -> [0.5*(5 - 20/5), +inf) = [0.5, +inf)
    let s_pos_cal = solve_inverse_quadratic(&ctx, 5.0, 5.0, 1.25);
    assert_eq!(s_pos_cal, InverseIntervalSet::HalfLine { lower: Some(0.5), upper: None });

    // d = -5, k_cal (m=1) = 1.25 -> (-inf, -0.5]
    let s_neg_cal = solve_inverse_quadratic(&ctx, -5.0, -5.0, 1.25);
    assert_eq!(s_neg_cal, InverseIntervalSet::HalfLine { lower: None, upper: Some(-0.5) });
    assert_eq!(s_neg_cal.to_ci_bounds(), (CiBound::Open, CiBound::Finite(-0.5)));
    assert!(s_neg_cal.contains(-0.5) && s_neg_cal.contains(-1e6) && !s_neg_cal.contains(0.0));

    // d = 0 => AllReals
    assert_eq!(solve_inverse_quadratic(&ctx, 0.0, 0.0, 1.25), InverseIntervalSet::AllReals);

    // Subtle g > 1 regime where (g - 1) S_xx k0 < d^2 < g S_xx k0: both rays sit on the negative side when d > 0!
    // Choose b = 1, a = 0, x_c = 0, S_xx = 16, t*s = 8 => g = 64 / 16 = 4.0, k0 = 1.0:
    // (g - 1)*16*1 = 48, g*16*1 = 64 => pick d = 7.5 (d^2 = 56.25 in (48, 64))!
    // Quadratic: 3 x^2 + 15 x + (64 - 56.25) = 3 x^2 + 15 x + 7.75 >= 0, roots (-15 +- sqrt(225 - 93))/6 = (-15 +- sqrt(132))/6 < 0!
    let ctx_gt = InverseQuadraticContext {
        slope: 1.0,
        intercept: 0.0,
        sy_x: 4.0,
        t_crit: 2.0,
        n_inv: 0.0,
        x_center: 0.0,
        x_scale: 1.0,
        s_xx: 16.0,
        s_xx_scaled: 16.0,
        sqrt_sxx: 4.0,
        g: 4.0,
    };
    let two_neg_rays = solve_inverse_quadratic(&ctx_gt, 7.5, 7.5, 1.0);
    let InverseIntervalSet::TwoRays { left_upper, right_lower } = two_neg_rays else {
        panic!("expected TwoRays, got {two_neg_rays:?}");
    };
    let r1 = (-15.0 - 132.0_f64.sqrt()) / 6.0;
    let r2 = (-15.0 + 132.0_f64.sqrt()) / 6.0;
    assert!((left_upper - r1).abs() < 1e-13);
    assert!((right_lower - r2).abs() < 1e-13);
    assert!(left_upper < right_lower && right_lower < 0.0);
    assert!(two_neg_rays.contains(left_upper) && two_neg_rays.contains(right_lower) && !two_neg_rays.contains(-2.0));

    // Overflow-safe extreme y0 = 1e200 for g < 1 and g > 1: must remain finite without NaN/Inf.
    let ctx_lt = InverseQuadraticContext {
        slope: 1.0,
        intercept: 0.0,
        sy_x: 1.0,
        t_crit: 2.0,
        n_inv: 0.25,
        x_center: 0.0,
        x_scale: 1.0,
        s_xx: 16.0,
        s_xx_scaled: 16.0,
        sqrt_sxx: 4.0,
        g: 0.25,
    };
    assert!(
        matches!(solve_inverse_quadratic(&ctx_lt, 1e200, 1e200, 1.25), InverseIntervalSet::Bounded { lower, upper } if lower.is_finite() && upper.is_finite())
    );
    assert!(
        matches!(solve_inverse_quadratic(&ctx_gt, 1e200, 1e200, 1.0), InverseIntervalSet::TwoRays { left_upper, right_lower } if left_upper.is_finite() && right_lower.is_finite())
    );

    // Deming extreme lambda = 1e100 / 1e-100: zero overflow/NaN.
    let xs = [1.0, 2.0, 3.0, 4.0];
    let ys = [2.1, 3.9, 6.2, 7.8];
    let (b_lo, _, syx_lo) = fit_deming_core(&xs, &ys, 1e-100).unwrap();
    let (b_hi, _, syx_hi) = fit_deming_core(&xs, &ys, 1e100).unwrap();
    assert!(b_lo.is_finite() && syx_lo.is_finite() && syx_lo > 0.0);
    assert!(b_hi.is_finite() && syx_hi.is_finite() && b_hi > b_lo);
}

#[test]
fn solve_inverse_g_gt_1_overflow_fallback_returns_finite_two_rays() {
    // g = 2.0, S_xx = 1e308, k0 = 1.0 => r2 = g * S_xx * k0 overflows to +Inf,
    // while scale_gsxx = (t_crit * sy_x) / |slope| = sqrt(2) * 1e154 and d = 2e154 are finite.
    let ctx = InverseQuadraticContext {
        slope: 1.0,
        intercept: 0.0,
        sy_x: 1e154,
        t_crit: std::f64::consts::SQRT_2,
        n_inv: 0.0,
        x_center: 0.0,
        x_scale: 1.0,
        s_xx: 1e308,
        s_xx_scaled: 1e308,
        sqrt_sxx: 1e154,
        g: 2.0,
    };
    let d = 2e154;
    let res = solve_inverse_quadratic(&ctx, d, d, 1.0);
    let InverseIntervalSet::TwoRays { left_upper, right_lower } = res else {
        panic!("expected finite TwoRays on r2 overflow, got {res:?}");
    };
    assert!(left_upper.is_finite() && right_lower.is_finite() && left_upper < right_lower);
    // Exact roots of (g-1)*u^2 + 2*2*u + (2 - 4) = u^2 + 4u - 2 = 0 scaled by 1e154:
    // u = -2 +- sqrt(6).
    let expected_lo = (-2.0 - 6.0_f64.sqrt()) * 1e154;
    let expected_hi = (-2.0 + 6.0_f64.sqrt()) * 1e154;
    assert!((left_upper - expected_lo).abs() <= 1e-12 * expected_lo.abs(), "lo={left_upper:e}, exp={expected_lo:e}");
    assert!((right_lower - expected_hi).abs() <= 1e-12 * expected_hi.abs(), "hi={right_lower:e}, exp={expected_hi:e}");
}

/// Without variation in Y there is nothing to explain, so R squared is undefined (R `summary.lm`
/// divides 0 by 0 here), the slope is zero, and the test finds nothing.
#[test]
fn constant_response_has_undefined_r_squared_and_no_slope() {
    for value in [0.1, 0.7, 7.4, 98.6, -0.1, 1e-9] {
        for n in [3_usize, 6, 7, 11] {
            let points: Vec<DataPoint> = (0..n).map(|i| DataPoint::xy((i + 1) as f64, value)).collect();
            let fit = simple_linear_regression(&points, &SimpleLinearOptions::default()).unwrap();
            assert!(fit.r_squared.is_nan(), "{value} n={n}: {}", fit.r_squared);
            assert_eq!((fit.ss_total, fit.f_stat, fit.p_value), (0.0, 0.0, 1.0), "{value} n={n}");
            assert_eq!((fit.slope, fit.intercept, fit.rss), (0.0, value, 0.0), "{value} n={n}");
        }
    }
    // A line forced through (0, 0) is judged against zero, so a constant 0.1 does vary from it.
    let points: Vec<DataPoint> = (1..=6).map(|i| DataPoint::xy(f64::from(i), 0.1)).collect();
    let origin = SimpleLinearOptions { force_through_origin: true, ..Default::default() };
    // oracle: 1 - RSS / sum(y^2) = (sum x)^2 / (n * sum x^2) = 441 / 546, exact
    assert!((simple_linear_regression(&points, &origin).unwrap().r_squared - 441.0 / 546.0).abs() < 1e-12);
}

#[test]
fn compare_linear_lines_constant_non_dyadic_response_never_claims_difference() {
    use super::compare_linear_lines;

    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    for val in [0.1_f64, 7.4, 98.6] {
        let a: Vec<DataPoint> = xs.iter().map(|&x| DataPoint::xy(x, val)).collect();
        let b: Vec<DataPoint> = xs.iter().map(|&x| DataPoint::xy(x, val)).collect();
        let cmp = compare_linear_lines(&[&a, &b], false).unwrap();
        assert_eq!(cmp.f_slopes, 0.0, "val={val}");
        assert_eq!(cmp.p_slopes, 1.0, "val={val}");
        assert!(!cmp.slopes_significantly_different, "val={val}");
        assert_eq!(cmp.f_intercepts, Some(0.0), "val={val}");
        assert_eq!(cmp.p_intercepts, Some(1.0), "val={val}");
        assert_eq!(cmp.intercepts_significantly_different, Some(false), "val={val}");
    }
    // 1-ULP rounding difference across groups (0.3 vs 0.1 + 0.2) must not fabricate significance.
    let g1: Vec<DataPoint> = xs.iter().map(|&x| DataPoint::xy(x, 0.3)).collect();
    let g2: Vec<DataPoint> = xs.iter().map(|&x| DataPoint::xy(x, 0.1 + 0.2)).collect();
    let cmp_ulp = compare_linear_lines(&[&g1, &g2], false).unwrap();
    assert_eq!((cmp_ulp.f_slopes, cmp_ulp.p_slopes, cmp_ulp.slopes_significantly_different), (0.0, 1.0, false));
    assert_eq!((cmp_ulp.f_intercepts, cmp_ulp.p_intercepts, cmp_ulp.intercepts_significantly_different), (Some(0.0), Some(1.0), Some(false)));
}

#[test]
fn constant_non_dyadic_predictor_rejected_and_zero_width_cis_omitted() {
    use crate::{DemingOptions, deming_regression};
    use curvebook_fit_models::error::FitError;

    let ys = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let const_x: Vec<DataPoint> = ys.iter().map(|&y| DataPoint::xy(0.1, y)).collect();
    let ulp_x: Vec<DataPoint> = ys.iter().enumerate().map(|(i, &y)| DataPoint::xy(if i % 2 == 0 { 0.3 } else { 0.1 + 0.2 }, y)).collect();
    for pts in [&const_x, &ulp_x] {
        assert!(matches!(simple_linear_regression(pts, &SimpleLinearOptions::default()), Err(FitError::InvalidParameter { name: "x", .. })));
        assert!(matches!(deming_regression(pts, &DemingOptions::default()), Err(FitError::InvalidParameter { name: "data", .. })));
    }

    let const_y: Vec<DataPoint> = (1..=6).map(|i| DataPoint::xy(f64::from(i), 0.1)).collect();
    let ols = simple_linear_regression(&const_y, &SimpleLinearOptions::default()).unwrap();
    assert!(ols.se_slope.is_nan() && ols.se_intercept.is_nan());
    assert!(ols.ci_slope.0.is_nan() && ols.ci_slope.1.is_nan());
    assert!(ols.ci_intercept.0.is_nan() && ols.ci_intercept.1.is_nan());
    assert_eq!(
        (ols.runs_test.n_above, ols.runs_test.n_below, ols.runs_test.p_too_few_runs, ols.runs_test.deviates_significantly),
        (0, 0, 1.0, false)
    );

    let dem = deming_regression(&const_y, &DemingOptions::default()).unwrap();
    assert_eq!((dem.slope, dem.intercept, dem.sy_x), (0.0, 0.1, 0.0));
    assert!(dem.se_slope.is_nan() && dem.se_intercept.is_nan());
    assert!(dem.ci_slope.0.is_nan() && dem.ci_slope.1.is_nan());
    assert!(dem.ci_intercept.0.is_nan() && dem.ci_intercept.1.is_nan());
}

#[test]
fn fixed_point_rounding_dust_and_zero_width_bands_interp_omitted() {
    let ulp_pts: Vec<DataPoint> = (1..=6).map(|i| DataPoint::xy(f64::from(i), 0.1 + 0.2)).collect();
    let fp = simple_linear_regression(&ulp_pts, &SimpleLinearOptions { fixed_point: Some((0.0, 0.3)), ..Default::default() }).unwrap();
    assert_eq!((fp.slope, fp.rss, fp.sy_x), (0.0, 0.0, 0.0));
    assert!(fp.se_slope.is_nan() && fp.ci_slope.0.is_nan());

    let x0_pts: Vec<DataPoint> = (1..=6).map(|i| DataPoint::xy(f64::from(i), 2.0 * (f64::from(i) - 2.0) + 0.1 * f64::from(i % 2))).collect();
    let fp_x0 = simple_linear_regression(&x0_pts, &SimpleLinearOptions { fixed_point: Some((2.0, 0.0)), ..Default::default() }).unwrap();
    assert_eq!(fp_x0.x_intercept, Some(2.0));
    assert_eq!(fp_x0.x_intercept_ci, InverseIntervalSet::Undefined);

    let const_pts: Vec<DataPoint> = (1..=6).map(|i| DataPoint::xy(f64::from(i), 0.1)).collect();
    let res = simple_linear_regression(
        &const_pts,
        &SimpleLinearOptions { compute_bands: true, band_grid_points: 5, unknown_x_values: vec![2.5, 4.5], ..Default::default() },
    )
    .unwrap();
    assert!(res.bands.iter().all(|b| b.ci_lower.is_none() && b.ci_upper.is_none() && b.pred_lower.is_none() && b.pred_upper.is_none()));
    assert!(
        res.interpolated_y_from_x.iter().all(|it| (it.ci_lower, it.ci_upper) == (CiBound::Unavailable, CiBound::Unavailable)
            && it.pred_lower.is_none()
            && it.pred_upper.is_none())
    );
}

#[test]
fn linear_ancova_and_deming_are_scale_equivariant_at_extreme_tiny_y() {
    use super::compare_linear_lines;
    use crate::{DemingOptions, deming_regression};

    // Constant-Y groups with distinct elevations must omit elevation F instead of F = +Inf, P = 0.
    let g_a: Vec<DataPoint> = (1..=4).map(|i| DataPoint::xy(f64::from(i), 5.0)).collect();
    let g_b: Vec<DataPoint> = (1..=4).map(|i| DataPoint::xy(f64::from(i), 10.0)).collect();
    let cmp_const = compare_linear_lines(&[&g_a, &g_b], false).unwrap();
    assert_eq!((cmp_const.f_slopes, cmp_const.p_slopes, cmp_const.slopes_significantly_different), (0.0, 1.0, false));
    assert!(cmp_const.f_intercepts.is_none() && cmp_const.p_intercepts.is_none());

    // Noisy Y ~ 1e-162 OLS + ANCOVA must stay scale-equivariant (no RSS underflow to 0).
    let xs = [1.0_f64, 2.0, 3.0, 4.0, 5.0, 6.0];
    let noise = [0.15_f64, -0.2, 0.1, -0.15, 0.25, -0.15];
    let s_ols = 1e-162_f64;
    let pts_1: Vec<DataPoint> = xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x, 2.0 * x + 1.0 + e)).collect();
    let pts_s: Vec<DataPoint> = xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x, (2.0 * x + 1.0 + e) * s_ols)).collect();
    let f1 = simple_linear_regression(&pts_1, &SimpleLinearOptions::default()).unwrap();
    let fs = simple_linear_regression(&pts_s, &SimpleLinearOptions::default()).unwrap();
    assert!(fs.r_squared < 1.0 && (fs.r_squared - f1.r_squared).abs() < 1e-12);
    assert!(fs.f_stat.is_finite() && (fs.f_stat - f1.f_stat).abs() < 1e-9 * f1.f_stat);
    assert!(fs.p_value > 0.0 && (fs.p_value - f1.p_value).abs() < 1e-10);
    assert!((fs.sy_x / s_ols - f1.sy_x).abs() < 1e-10 * f1.sy_x);

    let pts2_1: Vec<DataPoint> = xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x, 2.0 * x + 3.0 - e)).collect();
    let pts2_s: Vec<DataPoint> = xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x, (2.0 * x + 3.0 - e) * s_ols)).collect();
    let c1 = compare_linear_lines(&[&pts_1, &pts2_1], false).unwrap();
    let cs = compare_linear_lines(&[&pts_s, &pts2_s], false).unwrap();
    assert!((cs.f_slopes - c1.f_slopes).abs() < 1e-9 * c1.f_slopes.max(1.0));
    assert!((cs.f_intercepts.unwrap() - c1.f_intercepts.unwrap()).abs() < 1e-9 * c1.f_intercepts.unwrap());

    // Noisy Y ~ 1e-165 Deming regression must not underflow s_yy / sy_x / jackknife SE.
    let s_dem = 1e-165_f64;
    let d_pts_1: Vec<DataPoint> = xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x, 2.0 * x + 1.0 + e)).collect();
    let d_pts_s: Vec<DataPoint> = xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x * s_dem, (2.0 * x + 1.0 + e) * s_dem)).collect();
    let d1 = deming_regression(&d_pts_1, &DemingOptions::default()).unwrap();
    let ds = deming_regression(&d_pts_s, &DemingOptions::default()).unwrap();
    assert!((ds.slope - d1.slope).abs() < 1e-10);
    assert!(ds.sy_x > 0.0 && (ds.sy_x / s_dem - d1.sy_x).abs() < 1e-10 * d1.sy_x);
    assert!(ds.se_slope > 0.0 && (ds.se_slope - d1.se_slope).abs() < 1e-10 * d1.se_slope);
    assert!(ds.se_intercept > 0.0 && (ds.se_intercept / s_dem - d1.se_intercept).abs() < 1e-10 * d1.se_intercept);

    // Separate-scale Deming (X ~ 1, Y ~ 1e-165) must stay finite and non-zero.
    let d_pts_sep: Vec<DataPoint> = xs.iter().zip(noise.iter()).map(|(&x, &e)| DataPoint::xy(x, (2.0 * x + 1.0 + e) * s_dem)).collect();
    let d_sep = deming_regression(&d_pts_sep, &DemingOptions::default()).unwrap();
    assert!(d_sep.slope > 0.0 && d_sep.sy_x > 0.0 && d_sep.se_slope > 0.0 && d_sep.se_intercept > 0.0);
}

#[test]
fn simple_linear_subnormal_xy_and_exact_sheet_ci_omission() {
    use super::compare_linear_lines;
    use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, DataSheet, LinearRegressionSpec, ResultCell, SubcolumnMode, TableArchetype, XyTable};

    // Pass-3 Review #6: subnormal X & Y (~1e-310) must not overflow `x_scale / sqrt(s_xx_scaled)`
    // or `(slope_s * x_scale) / y_scale`; slope and se_slope must match unit-scale OLS.
    let xs_1 = [1.0_f64, 2.0, 3.0, 4.0];
    let ys_1 = [2.0_f64, 3.9, 6.1, 8.0];
    let scale = 1e-310_f64;
    let pts_1: Vec<DataPoint> = xs_1.iter().zip(ys_1.iter()).map(|(&x, &y)| DataPoint::xy(x, y)).collect();
    let pts_sub: Vec<DataPoint> = xs_1.iter().zip(ys_1.iter()).map(|(&x, &y)| DataPoint::xy(x * scale, y * scale)).collect();

    let opts = SimpleLinearOptions { compute_bands: true, band_grid_points: 5, ..Default::default() };
    let f1 = simple_linear_regression(&pts_1, &opts).unwrap();
    let f_sub = simple_linear_regression(&pts_sub, &opts).unwrap();
    assert!((f_sub.slope - f1.slope).abs() < 1e-9, "subnormal slope {} != {}", f_sub.slope, f1.slope);
    assert!(f_sub.se_slope.is_finite() && (f_sub.se_slope - f1.se_slope).abs() < 1e-9, "subnormal se_slope {} != {}", f_sub.se_slope, f1.se_slope);
    assert!(f_sub.ci_slope.0.is_finite() && f_sub.ci_slope.1.is_finite() && f_sub.ci_slope.0 < f_sub.ci_slope.1);
    assert!((f_sub.r_squared - f1.r_squared).abs() < 1e-9);
    assert!(f_sub.f_stat.is_finite() && (f_sub.f_stat - f1.f_stat).abs() < 1e-7 * f1.f_stat);
    assert!(f_sub.p_value.is_finite() && (f_sub.p_value - f1.p_value).abs() < 1e-8);
    assert!(f_sub.sy_x.is_finite() && f_sub.sy_x > 0.0);
    assert!(f_sub.bands.iter().all(|b| b.y.is_finite() && b.ci_lower.is_some_and(f64::is_finite) && b.ci_upper.is_some_and(f64::is_finite)));

    // Fixed-point OLS and multi-line ANCOVA at 1e-310 must likewise preserve slope & SE without overflow.
    let fp_1 = simple_linear_regression(&pts_1, &SimpleLinearOptions { fixed_point: Some((1.0, 2.0)), ..Default::default() }).unwrap();
    let fp_sub = simple_linear_regression(&pts_sub, &SimpleLinearOptions { fixed_point: Some((scale, 2.0 * scale)), ..Default::default() }).unwrap();
    assert!((fp_sub.slope - fp_1.slope).abs() < 1e-9);
    assert!(fp_sub.se_slope.is_finite() && (fp_sub.se_slope - fp_1.se_slope).abs() < 1e-9);

    let pts2_sub: Vec<DataPoint> = xs_1.iter().zip([2.1_f64, 4.2, 5.8, 8.2]).map(|(&x, y)| DataPoint::xy(x * scale, y * scale)).collect();
    let cmp_sub = compare_linear_lines(&[&pts_sub, &pts2_sub], false).unwrap();
    assert!(cmp_sub.pooled_slope.is_finite() && (cmp_sub.pooled_slope - 2.0).abs() < 0.1);

    // Pass-3 Blind F57: exact zero-residual linear ResultSheet must omit zero-width CIs on summary
    // (X-intercept / standard addition) and interpolated tabs.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 7).unwrap();
    for (r, (x, y)) in [(0.0, 5.0), (0.0, 5.0), (0.0, 5.0), (0.0, 5.0), (1e12, 10.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    xy.data_sets[0].cells[5][0] = Cell::number(7.5);
    xy.x_cells[6][0] = Cell::number(5e11);
    let sheet = DataSheet::new("lin-exact-ci", "Exact2X", TableArchetype::Xy(xy)).unwrap();
    let lin_spec = LinearRegressionSpec { interpolate_unknowns: true, standard_addition: true, ..LinearRegressionSpec::default() };
    let spec = AnalysisSpec::new("a-lin-exact", "lin-exact-ci", AnalysisKind::LinearRegression(lin_spec)).unwrap();
    let rs = crate::execute_linear_analysis(&spec, &lin_spec, &sheet).unwrap();
    let unavail = ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable };
    let summary = rs.tabs.iter().find(|t| t.id == "linear_summary").expect("linear_summary tab");
    for label in ["95% CI Slope", "95% CI X-intercept", "95% CI Unknown concentration"] {
        let idx = summary.row_labels.iter().position(|l| l == label).unwrap_or_else(|| panic!("missing row {label}"));
        assert_eq!(summary.rows[idx][0], unavail, "exact fit `{label}` must be Unavailable");
    }
    let interp = rs.tabs.iter().find(|t| t.id == "linear_interpolated").expect("linear_interpolated tab");
    assert_eq!(interp.rows.len(), 2);
    for (r, row) in interp.rows.iter().enumerate() {
        assert_eq!(row[2], unavail, "linear_interpolated row {r} Mean-Response CI must be Unavailable");
        assert_eq!(row[3], unavail, "linear_interpolated row {r} Calibration/PI must be Unavailable");
    }
}

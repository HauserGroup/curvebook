use curvebook_doc::CiBound;

use super::{InverseIntervalSet, InverseQuadraticContext, fit_deming_core, solve_inverse_quadratic};

#[test]
fn solve_inverse_quadratic_exact_g_eq_1_and_extreme_regimes() {
    // Exact g = 1.0 rational unit test: a = 0, b = 1, x_c = 0, S_xx = 16, k0 in {0.25, 1.25}, t*s = 4 => g = 16 / 16 = 1.0.
    let ctx =
        InverseQuadraticContext { slope: 1.0, intercept: 0.0, sy_x: 2.0, t_crit: 2.0, n_inv: 0.25, x_center: 0.0, s_xx: 16.0, sqrt_sxx: 4.0, g: 1.0 };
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
    let ctx_gt =
        InverseQuadraticContext { slope: 1.0, intercept: 0.0, sy_x: 4.0, t_crit: 2.0, n_inv: 0.0, x_center: 0.0, s_xx: 16.0, sqrt_sxx: 4.0, g: 4.0 };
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
        s_xx: 16.0,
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
    // HV-340: g = 2.0, S_xx = 1e308, k0 = 1.0 => r2 = g * S_xx * k0 overflows to +Inf,
    // while scale_gsxx = (t_crit * sy_x) / |slope| = sqrt(2) * 1e154 and d = 2e154 are finite.
    let ctx = InverseQuadraticContext {
        slope: 1.0,
        intercept: 0.0,
        sy_x: 1e154,
        t_crit: std::f64::consts::SQRT_2,
        n_inv: 0.0,
        x_center: 0.0,
        s_xx: 1e308,
        sqrt_sxx: 1e154,
        g: 2.0,
    };
    let d = 2e154;
    let res = solve_inverse_quadratic(&ctx, d, d, 1.0);
    let InverseIntervalSet::TwoRays { left_upper, right_lower } = res else {
        panic!("HV-340: expected finite TwoRays on r2 overflow, got {res:?}");
    };
    assert!(left_upper.is_finite() && right_lower.is_finite() && left_upper < right_lower);
    // Exact roots of (g-1)*u^2 + 2*2*u + (2 - 4) = u^2 + 4u - 2 = 0 scaled by 1e154:
    // u = -2 +- sqrt(6).
    let expected_lo = (-2.0 - 6.0_f64.sqrt()) * 1e154;
    let expected_hi = (-2.0 + 6.0_f64.sqrt()) * 1e154;
    assert!((left_upper - expected_lo).abs() <= 1e-12 * expected_lo.abs(), "lo={left_upper:e}, exp={expected_lo:e}");
    assert!((right_lower - expected_hi).abs() <= 1e-12 * expected_hi.abs(), "hi={right_lower:e}, exp={expected_hi:e}");
}

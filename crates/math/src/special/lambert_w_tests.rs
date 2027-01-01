//! Unit tests for `crates/math/src/special/lambert_w.rs` covering DLMF §4.13 identities,
//! degenerate edge cases (`NaN`, `±Inf`, `-0.0`, subnormals, near `-1/e`, `1e308`/`f64::MAX`),
//! branch-offset cancellation resistance, monotonicity across seams, and work-budget metering.

use super::{lambert_w0, lambert_w0_branch_offset, lambert_wm1, lambert_wm1_branch_offset};
use crate::error::MathError;
use crate::special::work_budget::{WORK_BUDGET_ALGORITHM, with_math_work_budget};

#[test]
fn domain_errors_and_special_boundary_values() {
    let neg_inv_e_below = -1.0 / std::f64::consts::E;
    let inv_e_above = 1.0 / std::f64::consts::E;

    // W_0 special values
    assert_eq!(lambert_w0(f64::INFINITY).unwrap(), f64::INFINITY);
    let w_pos_zero = lambert_w0(0.0).unwrap();
    assert_eq!(w_pos_zero, 0.0);
    assert!(!w_pos_zero.is_sign_negative());
    let w_neg_zero = lambert_w0(-0.0).unwrap();
    assert_eq!(w_neg_zero, 0.0);
    assert!(!w_neg_zero.is_sign_negative());

    // W_0 domain errors
    for bad in [f64::NAN, f64::NEG_INFINITY, -1.0, -0.5, neg_inv_e_below] {
        let err = lambert_w0(bad).unwrap_err();
        assert!(matches!(err, MathError::DomainError { name: "x", .. }), "W_0({bad:?}) -> {err:?}");
    }

    // W_{-1} domain errors
    for bad in [f64::NAN, f64::NEG_INFINITY, f64::INFINITY, -1.0, neg_inv_e_below, -0.0, 0.0, 5e-324, 1.0] {
        let err = lambert_wm1(bad).unwrap_err();
        assert!(matches!(err, MathError::DomainError { name: "x", .. }), "W_-1({bad:?}) -> {err:?}");
    }

    // Branch-offset special values
    assert_eq!(lambert_w0_branch_offset(0.0).unwrap(), -1.0);
    assert_eq!(lambert_w0_branch_offset(-0.0).unwrap(), -1.0);
    assert_eq!(lambert_w0_branch_offset(f64::INFINITY).unwrap(), f64::INFINITY);
    assert_eq!(lambert_wm1_branch_offset(0.0).unwrap(), -1.0);
    assert_eq!(lambert_wm1_branch_offset(-0.0).unwrap(), -1.0);

    // Branch-offset domain errors
    for bad in [f64::NAN, f64::NEG_INFINITY, -1e-300, -5e-324, -1.0] {
        let err = lambert_w0_branch_offset(bad).unwrap_err();
        assert!(matches!(err, MathError::DomainError { name: "delta", .. }), "W_0_offset({bad:?}) -> {err:?}");
    }
    for bad in [f64::NAN, f64::NEG_INFINITY, f64::INFINITY, -5e-324, -0.1, inv_e_above, 0.5, 1.0] {
        let err = lambert_wm1_branch_offset(bad).unwrap_err();
        assert!(matches!(err, MathError::DomainError { name: "delta", .. }), "W_-1_offset({bad:?}) -> {err:?}");
    }
}

#[test]
fn defining_identities_and_branch_invariants() {
    // oracle: analytical DLMF §4.13.E1 (w * exp(w) = x) and §4.13.E4 (W_0(x ln x) = ln x for x >= 1/e, W_0(e) = 1).
    let w_e = lambert_w0(std::f64::consts::E).unwrap();
    assert!((w_e - 1.0).abs() <= 2.0 * f64::EPSILON, "W_0(e) = {w_e:.17e}");

    for &x in &[0.5_f64, 1.0, 2.0, std::f64::consts::E, 10.0, 100.0, 1e6] {
        let arg = x * x.ln();
        let w = lambert_w0(arg).unwrap();
        let expected = x.ln();
        assert!((w - expected).abs() <= 4.0 * f64::EPSILON * expected.abs().max(1.0), "W_0({x} ln {x}) = {w:.17e} vs {expected:.17e}");
    }

    for &x in &[1e-100_f64, 1e-10, 1e-3, 0.1, 0.2, 0.35] {
        let arg = x * x.ln();
        let w = lambert_wm1(arg).unwrap();
        let expected = x.ln();
        // Condition number of W(arg) with respect to rounding in `arg = x * ln(x)` is |1 / (1 + w)|.
        let cond = 1.0 / (expected + 1.0).abs();
        let tol = 4.0 * f64::EPSILON * expected.abs() * cond.max(1.0);
        assert!((w - expected).abs() <= tol, "W_-1({x} ln {x}) = {w:.17e} vs {expected:.17e} (tol={tol:e})");
    }

    // Defining residual w * exp(w) = x across moderate domain and w + ln|w| = ln|x| on extreme tails.
    let w0_points = [-0.367_879_441_171_442_3_f64, -0.365, -0.36, -0.3, -0.1, -1e-6, 1e-6, 0.5, 1.0, 3.0, 10.0, 1e6];
    for &x in &w0_points {
        let w = lambert_w0(x).unwrap();
        assert!(w >= -1.0, "W_0({x:e}) = {w} must be >= -1");
        let back = w * w.exp();
        assert!((back - x).abs() <= 8.0 * f64::EPSILON * x.abs().max(1e-16), "W_0({x:e}) = {w:.17e}, w*e^w = {back:.17e}");
    }

    for &x in &[1e50_f64, 1e100, 1e200, 1e308, f64::MAX] {
        let w = lambert_w0(x).unwrap();
        assert!(w.is_finite() && w > 0.0);
        let log_res = (w - x.ln()) + w.ln();
        assert!(log_res.abs() <= 8.0 * f64::EPSILON * x.ln(), "W_0({x:e}) = {w:.17e}, log_res = {log_res:e}");
    }

    for &x in &[-0.367_879_441_171_442_3_f64, -0.36, -0.3, -0.25, -0.1, -1e-10, -1e-100, -1e-300, -f64::MIN_POSITIVE, -5e-324] {
        let w = lambert_wm1(x).unwrap();
        assert!(w.is_finite() && w <= -1.0, "W_-1({x:e}) = {w} must be <= -1");
        let log_res = (w - (-x).ln()) + (-w).ln();
        assert!(log_res.abs() <= 8.0 * f64::EPSILON * (-x).ln().abs().max(1.0), "W_-1({x:e}) = {w:.17e}, log_res = {log_res:e}");
    }
}

#[test]
fn subnormals_and_branch_offset_precision_without_cancellation() {
    // oracle: analytical Maclaurin W_0(x) = x - x^2 + ... and Puiseux W_k(-1/e + delta) = -1 +/- sqrt(2*e*delta) - (2/3)*e*delta + ...
    for &x in &[5e-324_f64, -5e-324, f64::MIN_POSITIVE, -f64::MIN_POSITIVE] {
        let w = lambert_w0(x).unwrap();
        assert_eq!(w, x, "subnormal W_0({x:e}) must equal x without underflow");
    }

    // Tiny offsets where -1/e + delta would completely cancel in f64.
    let d16 = 1e-16_f64;
    let p16 = (2.0 * std::f64::consts::E * d16).sqrt();
    let w0_16 = lambert_w0_branch_offset(d16).unwrap();
    let wm1_16 = lambert_wm1_branch_offset(d16).unwrap();
    assert!((w0_16 - (-1.0 + p16 - p16 * p16 / 3.0)).abs() < 1e-15);
    assert!((wm1_16 - (-1.0 - p16 - p16 * p16 / 3.0)).abs() < 1e-15);
    assert!(w0_16 > -1.0 && wm1_16 < -1.0);

    let d30 = 1e-30_f64;
    let p30 = (2.0 * std::f64::consts::E * d30).sqrt();
    let w0_30 = lambert_w0_branch_offset(d30).unwrap();
    let wm1_30 = lambert_wm1_branch_offset(d30).unwrap();
    assert!((w0_30 - (-1.0 + p30)).abs() <= 2.0 * f64::EPSILON);
    assert!((wm1_30 - (-1.0 - p30)).abs() <= 2.0 * f64::EPSILON);
    assert!(w0_30 > -1.0 && wm1_30 < -1.0);

    // Subnormal delta rounds cleanly to -1.0 without NaN or underflow.
    assert_eq!(lambert_w0_branch_offset(5e-324).unwrap(), -1.0);
    assert_eq!(lambert_wm1_branch_offset(5e-324).unwrap(), -1.0);

    // Upper boundary of W_{-1} branch offset: 1 ULP below 1/e is still strictly in domain.
    let delta_hi = (1.0_f64 / std::f64::consts::E).next_down();
    let wm1_near_zero = lambert_wm1_branch_offset(delta_hi).unwrap();
    assert!(wm1_near_zero.is_finite() && wm1_near_zero < -40.0, "got {wm1_near_zero}");
}

#[test]
fn strict_monotonicity_across_all_internal_seams() {
    // W_0 is strictly increasing on [-1/e, +Inf).
    let w0_grid = [
        (-1.0_f64 / std::f64::consts::E).next_up(),
        -0.367_879_44,
        -0.360_53,
        -0.360_52, // Puiseux/Halley seam (p ~ 0.2)
        -0.360_51,
        -0.270_1,
        -0.27, // Puiseux-seed/rational-seed seam
        -0.269_9,
        -1.000_1e-8,
        -1e-8, // Maclaurin seam
        -9.999e-9,
        -5e-324,
        0.0,
        5e-324,
        9.999e-9,
        1e-8,
        1.000_1e-8,
        2.999_9,
        3.0, // exp-Halley / log-Halley seam
        3.000_1,
        1e100,
        1e308,
        f64::MAX,
    ];
    let mut prev = f64::NEG_INFINITY;
    for &x in &w0_grid {
        let w = lambert_w0(x).unwrap();
        assert!(w > prev, "W_0 not strictly increasing at x={x:e}: {w:.17e} <= {prev:.17e}");
        prev = w;
    }

    // W_{-1} is strictly decreasing on [-1/e, 0).
    let wm1_grid = [
        (-1.0_f64 / std::f64::consts::E).next_up(),
        -0.367_879_44,
        -0.360_53,
        -0.360_52, // Puiseux/Halley seam
        -0.360_51,
        -0.250_1,
        -0.25, // exp-Halley / log-Halley seam
        -0.249_9,
        -1e-2,
        -1e-100,
        -1e-300,
        -f64::MIN_POSITIVE,
        -5e-324,
    ];
    let mut prev = f64::INFINITY;
    for &x in &wm1_grid {
        let w = lambert_wm1(x).unwrap();
        assert!(w < prev, "W_-1 not strictly decreasing at x={x:e}: {w:.17e} >= {prev:.17e}");
        prev = w;
    }
}

#[test]
fn meters_halley_loops_aborts_on_tight_budget_and_is_bit_identical() {
    // oracle: analytical (exact bit-identity between unmetered and budgeted evaluation)
    type Case = (&'static str, fn() -> Result<f64, MathError>);
    let cases: &[Case] = &[
        ("lambert_w0(1.0) [exp-Halley]", || lambert_w0(1.0)),
        ("lambert_w0(-0.15) [exp-Halley]", || lambert_w0(-0.15)),
        ("lambert_w0(10.0) [log-Halley]", || lambert_w0(10.0)),
        ("lambert_w0(1e308) [log-Halley]", || lambert_w0(1e308)),
        ("lambert_wm1(-0.30) [exp-Halley]", || lambert_wm1(-0.30)),
        ("lambert_wm1(-0.10) [log-Halley]", || lambert_wm1(-0.10)),
        ("lambert_wm1(-5e-324) [log-Halley]", || lambert_wm1(-5e-324)),
    ];

    for &(label, f) in cases {
        let reference = f().unwrap();
        let (budgeted, work, exceeded) = with_math_work_budget(1_000, f);
        assert!(!exceeded, "{label} should fit within 1_000 steps");
        assert!(work >= 2, "expected {label} to charge >= 2 Halley steps, got {work}");
        assert_eq!(budgeted.unwrap().to_bits(), reference.to_bits(), "{label} must be bit-identical when budget is sufficient");

        let (aborted, _, hit) = with_math_work_budget(work - 1, f);
        assert!(hit, "{label} must set exceeded when budget is {} (< {work})", work - 1);
        assert!(
            matches!(aborted, Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, .. })),
            "{label} must abort with WORK_BUDGET_ALGORITHM, got {aborted:?}"
        );
    }
}

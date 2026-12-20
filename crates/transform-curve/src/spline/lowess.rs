use std::sync::atomic::AtomicBool;

use curvebook_doc::SplineLowessSpec;
use curvebook_math::{SafeClamp, sum};
use curvebook_transform_core::{TransformError, check_cancelled};

use super::akima_cubic::validate_and_sort_points;
use super::types::FittedCurveModel;

pub(super) const CANCEL_POLL_STRIDE: usize = 64;

/// Exact-evaluation threshold for LOWESS: series with `n <= LOWESS_EXACT_MAX_N` or
/// `n * q <= LOWESS_EXACT_WORK_LIMIT` evaluate every distinct knot directly (`delta = 0`);
/// larger series switch to Cleveland (1979) delta-anchor linear interpolation to prevent `O(N^2)` hangs.
pub(super) const LOWESS_EXACT_MAX_N: usize = 200;
pub(super) const LOWESS_EXACT_WORK_LIMIT: usize = 500_000;
const LOWESS_ANCHOR_TARGET: usize = 250;

/// Fit a Cleveland (1979) LOWESS local linear smoother with tricube kernel and Tukey bisquare robustness passes.
pub fn fit_lowess_curve(points: &[(f64, f64)], fraction: f64, robustness_iters: usize) -> Result<FittedCurveModel, TransformError> {
    fit_lowess_curve_cancellable(points, fraction, robustness_iters, None)
}

pub(super) fn fit_lowess_curve_cancellable(
    points: &[(f64, f64)],
    fraction: f64,
    robustness_iters: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<FittedCurveModel, TransformError> {
    check_cancelled(cancelled)?;
    if !fraction.is_finite() || fraction <= 0.0 || fraction > 1.0 {
        return Err(TransformError::InvalidSpec { message: format!("LOWESS fraction must be finite and in (0, 1], got {fraction}") });
    }
    if robustness_iters > SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS {
        return Err(TransformError::InvalidSpec {
            message: format!("LOWESS robustness_iters must be <= {}, got {robustness_iters}", SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS),
        });
    }
    let mut sorted = validate_and_sort_points(points)?;
    let n = sorted.len();
    if n < 2 {
        return Err(TransformError::InvalidInput { message: String::from("LOWESS requires at least 2 finite observations") });
    }
    let xs: Vec<f64> = sorted.iter().map(|p| p.0).collect();
    let ys: Vec<f64> = sorted.drain(..).map(|p| p.1).collect();
    let (Some(&x_first), Some(&x_last)) = (xs.first(), xs.last()) else {
        return Err(TransformError::InvalidInput { message: String::from("LOWESS requires at least 2 finite observations") });
    };
    if (x_last - x_first).abs() <= 0.0 {
        return Err(TransformError::InvalidInput { message: String::from("LOWESS requires at least 2 distinct X values") });
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let q = ((fraction * (n as f64)).round() as usize).clamp_or_lo(2, n);
    let (fitted_y, rob_weights) = fit_lowess_sorted_values(&xs, &ys, q, robustness_iters, cancelled)?;

    Ok(FittedCurveModel::Lowess { xs, ys, rob_weights, q, fitted_y })
}

pub(crate) fn fit_lowess_sorted_values(
    xs: &[f64],
    ys: &[f64],
    q: usize,
    robustness_iters: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<(Vec<f64>, Vec<f64>), TransformError> {
    check_cancelled(cancelled)?;
    let n = xs.len();
    let mut rob_weights = vec![1.0_f64; n];
    let mut fitted_y = ys.to_vec();
    if n == 0 {
        return Ok((fitted_y, rob_weights));
    }

    for iter in 0..=robustness_iters {
        check_cancelled(cancelled)?;
        lowess_pass_sorted(xs, ys, &rob_weights, q, &mut fitted_y, cancelled)?;
        if iter < robustness_iters {
            update_bisquare_weights(ys, &fitted_y, &mut rob_weights);
        }
    }
    Ok((fitted_y, rob_weights))
}

fn lowess_pass_sorted(
    xs: &[f64],
    ys: &[f64],
    rob_weights: &[f64],
    q: usize,
    fitted_y: &mut [f64],
    cancelled: Option<&AtomicBool>,
) -> Result<(), TransformError> {
    let n = xs.len();
    if n <= LOWESS_EXACT_MAX_N || n.saturating_mul(q) <= LOWESS_EXACT_WORK_LIMIT {
        let mut prev_x: Option<f64> = None;
        let mut prev_fit = f64::NAN;
        for (i, (&xi, fit_slot)) in xs.iter().zip(fitted_y.iter_mut()).enumerate() {
            if i.is_multiple_of(CANCEL_POLL_STRIDE) {
                check_cancelled(cancelled)?;
            }
            let val = if prev_x == Some(xi) { prev_fit } else { eval_lowess_sorted_at(xs, ys, rob_weights, q, xi) };
            *fit_slot = val;
            prev_x = Some(xi);
            prev_fit = val;
        }
        return Ok(());
    }

    // Cleveland (1979) delta-anchor linear interpolation for large series (`n * q > 500_000`).
    let (Some(&x_first), Some(&x_last)) = (xs.first(), xs.last()) else {
        return Ok(());
    };
    let x_span = (x_last - x_first).abs();
    let delta = if x_span.is_finite() { 0.005 * x_span } else { 0.0 };
    let max_idx_step = (n / LOWESS_ANCHOR_TARGET).max(1);

    let mut last = 0_usize;
    let mut y_last = eval_lowess_sorted_at(xs, ys, rob_weights, q, x_first);
    if let Some(f0) = fitted_y.first_mut() {
        *f0 = y_last;
    }
    while last + 1 < n {
        check_cancelled(cancelled)?;
        let limit_idx = (last + max_idx_step).min(n - 1);
        let x0 = xs.get(last).copied().unwrap_or(x_first);
        let target_x = x0 + delta;
        let mut next = last + 1;
        while next < limit_idx && xs.get(next + 1).is_some_and(|&x| x <= target_x) {
            next += 1;
        }
        let x1 = xs.get(next).copied().unwrap_or(x0);
        let y1 = if x1 == x0 { y_last } else { eval_lowess_sorted_at(xs, ys, rob_weights, q, x1) };
        if let Some(f_next) = fitted_y.get_mut(next) {
            *f_next = y1;
        }
        let y0 = y_last;
        let dx = x1 - x0;
        if let (Some(xs_mid), Some(fy_mid)) = (xs.get(last + 1..next), fitted_y.get_mut(last + 1..next)) {
            for (&xk, fk) in xs_mid.iter().zip(fy_mid.iter_mut()) {
                *fk = if dx > 0.0 && dx.is_finite() {
                    let t = ((xk - x0) / dx).clamp_or_lo(0.0, 1.0);
                    y0 + t * (y1 - y0)
                } else {
                    y0
                };
            }
        }
        last = next;
        y_last = y1;
    }
    Ok(())
}

fn lowess_window_bounds(xs: &[f64], x_target: f64, q_eff: usize) -> (usize, usize) {
    let n = xs.len();
    let mut hi = xs.partition_point(|&x| x < x_target);
    let mut lo = hi;
    while hi - lo < q_eff {
        if lo == 0 {
            hi = q_eff.min(n);
            break;
        }
        if hi == n {
            lo = n.saturating_sub(q_eff);
            break;
        }
        let dl = (x_target - xs.get(lo - 1).copied().unwrap_or(x_target)).abs();
        let dr = (xs.get(hi).copied().unwrap_or(x_target) - x_target).abs();
        if dl <= dr {
            lo -= 1;
        } else {
            hi += 1;
        }
    }
    (lo, hi)
}

/// Closed-form centered 2x2 weighted linear regression in normalized coordinates `u = (x - x_target) / max_d`.
///
/// Requires non-degenerate weighted variance (`s_uu > 1e-24 * w_sum`, rank 2) for slope estimation;
/// degrades cleanly to the weighted local mean `y_bar` at rank 1, and returns `None` when total
/// weight is zero so the caller can apply pure-tricube or unweighted fallbacks without collapsing to `0.0`.
fn lowess_local_linear_pass(xs: &[f64], ys: &[f64], rob_weights: Option<&[f64]>, lo: usize, hi: usize, x_target: f64, max_d: f64) -> Option<f64> {
    let (xs_win, ys_win) = (xs.get(lo..hi)?, ys.get(lo..hi)?);
    let rw_win = rob_weights.and_then(|r| r.get(lo..hi));
    let y0 = *ys_win.first()?;
    let y_ref = if y0.abs() < 1e300 && ys_win.iter().all(|&y| (y - y0).is_finite()) { y0 } else { 0.0 };

    let mut w_sum = sum::NeumaierSum::new();
    let mut wu_sum = sum::NeumaierSum::new();
    let mut wdy_sum = sum::NeumaierSum::new();
    for (idx, (&xj, &yj)) in xs_win.iter().zip(ys_win.iter()).enumerate() {
        let u = (xj - x_target) / max_d;
        let abs_u = u.abs().min(1.0);
        let tricube = (1.0 - abs_u * abs_u * abs_u).powi(3);
        let rw = rw_win.and_then(|r| r.get(idx).copied()).map_or(1.0, |v| v.max(0.0));
        let w = (tricube * rw).max(0.0);
        if w > 0.0 {
            w_sum.add(w);
            wu_sum.add(w * u);
            wdy_sum.add(w * (yj - y_ref));
        }
    }

    let tw = w_sum.total();
    if !tw.is_finite() || tw <= 0.0 {
        return None;
    }
    let u_bar = wu_sum.total() / tw;
    let dy_bar = wdy_sum.total() / tw;
    let y_bar = y_ref + dy_bar;
    if !u_bar.is_finite() || !y_bar.is_finite() {
        return None;
    }

    let mut s_uu = sum::NeumaierSum::new();
    let mut s_uy = sum::NeumaierSum::new();
    for (idx, (&xj, &yj)) in xs_win.iter().zip(ys_win.iter()).enumerate() {
        let u = (xj - x_target) / max_d;
        let abs_u = u.abs().min(1.0);
        let tricube = (1.0 - abs_u * abs_u * abs_u).powi(3);
        let rw = rw_win.and_then(|r| r.get(idx).copied()).map_or(1.0, |v| v.max(0.0));
        let w = (tricube * rw).max(0.0);
        if w > 0.0 {
            let du = u - u_bar;
            let ddy = (yj - y_ref) - dy_bar;
            s_uu.add(w * du * du);
            s_uy.add(w * du * ddy);
        }
    }

    let denom = s_uu.total();
    if denom.is_finite() && denom > 1e-24 * tw {
        let slope = s_uy.total() / denom;
        let y_hat = y_bar - slope * u_bar;
        if slope.is_finite() && y_hat.is_finite() {
            return Some(y_hat);
        }
    }
    Some(y_bar)
}

fn lowess_fallback_mean(ys: &[f64], rob_weights: &[f64], lo: usize, hi: usize) -> f64 {
    let (Some(ys_win), Some(rw_win)) = (ys.get(lo..hi), rob_weights.get(lo..hi)) else {
        return f64::NAN;
    };
    let mut w_sum = sum::NeumaierSum::new();
    let mut wy_sum = sum::NeumaierSum::new();
    for (&yj, &rj) in ys_win.iter().zip(rw_win.iter()) {
        let rw = rj.max(0.0);
        if rw > 0.0 {
            w_sum.add(rw);
            wy_sum.add(rw * yj);
        }
    }
    let tw = w_sum.total();
    if tw > 0.0 && tw.is_finite() {
        let weighted = wy_sum.total() / tw;
        if weighted.is_finite() {
            return weighted;
        }
    }
    sum::mean(ys_win).ok().filter(|v| v.is_finite()).unwrap_or_else(|| ys_win.first().copied().unwrap_or(f64::NAN))
}

pub(crate) fn eval_lowess_sorted_at(xs: &[f64], ys: &[f64], rob_weights: &[f64], q: usize, x_target: f64) -> f64 {
    let n = xs.len();
    if n == 0 || !x_target.is_finite() {
        return f64::NAN;
    }
    let q_eff = q.clamp_or_lo(1, n);
    let (lo, hi) = lowess_window_bounds(xs, x_target, q_eff);
    let (Some(&x_lo), Some(&x_hi)) = (xs.get(lo), hi.checked_sub(1).and_then(|i| xs.get(i))) else {
        return f64::NAN;
    };
    let max_d = (x_target - x_lo).abs().max((x_hi - x_target).abs());
    if !max_d.is_finite() {
        return lowess_fallback_mean(ys, rob_weights, lo, hi);
    }
    if max_d == 0.0 {
        return tied_weighted_mean(xs, ys, rob_weights, x_target);
    }

    if let Some(y_hat) = lowess_local_linear_pass(xs, ys, Some(rob_weights), lo, hi, x_target, max_d) {
        return y_hat;
    }
    if let Some(y_hat) = lowess_local_linear_pass(xs, ys, None, lo, hi, x_target, max_d) {
        return y_hat;
    }
    lowess_fallback_mean(ys, rob_weights, lo, hi)
}

pub(super) fn eval_sorted_linear_interp(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    let n = xs.len();
    if n == 0 {
        return f64::NAN;
    }
    let hi = xs.partition_point(|&xk| xk < x);
    if hi == 0 {
        return ys.first().copied().unwrap_or(f64::NAN);
    }
    if hi >= n {
        return ys.last().copied().unwrap_or(f64::NAN);
    }
    let (Some(&x_lo), Some(&x_hi), Some(&y_lo), Some(&y_hi)) = (xs.get(hi - 1), xs.get(hi), ys.get(hi - 1), ys.get(hi)) else {
        return f64::NAN;
    };
    if x_hi == x {
        return y_hi;
    }
    let dx = x_hi - x_lo;
    if dx > 0.0 && dx.is_finite() {
        let t = ((x - x_lo) / dx).clamp_or_lo(0.0, 1.0);
        y_lo + t * (y_hi - y_lo)
    } else {
        y_lo
    }
}

fn tied_weighted_mean(xs: &[f64], ys: &[f64], rob_weights: &[f64], x_target: f64) -> f64 {
    let eq_lo = xs.partition_point(|&xj| xj < x_target);
    let eq_hi = xs.partition_point(|&xj| xj <= x_target);
    if eq_lo >= eq_hi {
        return f64::NAN;
    }
    let (Some(ys_win), Some(rw_win)) = (ys.get(eq_lo..eq_hi), rob_weights.get(eq_lo..eq_hi)) else {
        return f64::NAN;
    };
    let mut w_sum = sum::NeumaierSum::new();
    let mut wy_sum = sum::NeumaierSum::new();
    for (&yj, &rj) in ys_win.iter().zip(rw_win.iter()) {
        let w = rj.max(0.0);
        if w > 0.0 {
            w_sum.add(w);
            wy_sum.add(w * yj);
        }
    }
    let tw = w_sum.total();
    if tw > 0.0 && tw.is_finite() {
        let weighted = wy_sum.total() / tw;
        if weighted.is_finite() {
            return weighted;
        }
    }
    sum::mean(ys_win).unwrap_or(f64::NAN)
}

pub(super) fn update_bisquare_weights(ys: &[f64], fitted: &[f64], rob_weights: &mut [f64]) {
    let abs_res: Vec<f64> = ys.iter().zip(fitted.iter()).map(|(y, f)| (y - f).abs()).collect();
    if abs_res.is_empty() {
        return;
    }
    let mut sorted = abs_res.clone();
    sorted.sort_unstable_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    let mad = if sorted.len().is_multiple_of(2) {
        0.5 * sorted.get(mid - 1).copied().unwrap_or(0.0) + 0.5 * sorted.get(mid).copied().unwrap_or(0.0)
    } else {
        sorted.get(mid).copied().unwrap_or(0.0)
    };
    if !mad.is_finite() || mad <= 0.0 {
        rob_weights.fill(1.0);
        return;
    }
    for (w, r) in rob_weights.iter_mut().zip(abs_res) {
        let u = (r / mad) / 6.0;
        *w = if u.is_finite() && u < 1.0 { (1.0 - u * u).powi(2) } else { 0.0 };
    }
}

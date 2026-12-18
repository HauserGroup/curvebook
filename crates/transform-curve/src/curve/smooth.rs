//! Curve smoothing and generalized Savitzky–Golay polynomial filtering / differentiation.
//!
//! References:
//! - Savitzky, A., & Golay, M. J. E. (1964). Smoothing and differentiation of data by simplified
//!   least squares procedures. *Analytical Chemistry*, 36(8), 1627-1639. `doi:10.1021/ac60214a047`.
//! - Gorry, P. A. (1990). General least-squares smoothing and differentiation by the convolution
//!   (Savitzky-Golay) method. *Analytical Chemistry*, 62(6), 570-573. `doi:10.1021/ac00205a007`.
//! - Cleveland, W. S. (1979). Robust locally weighted regression and smoothing scatterplots.
//!   *Journal of the American Statistical Association*, 74(368), 829-836.
//!   `doi:10.1080/01621459.1979.10481038`.

use std::sync::atomic::AtomicBool;

use curvebook_doc::SplineLowessSpec;
use curvebook_math::{DenseMatrix, PivotedQr, PivotedQrWorkspace, SafeClamp, qr_col_pivoted, qr_col_pivoted_into, sum};

use super::prepare_sorted_points;
use crate::spline::fit_lowess_sorted_values;
use curvebook_transform_core::TransformError;
use curvebook_transform_core::check_cancelled;

/// Smoothing algorithm selection.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SmoothMethod {
    /// 5-point quadratic/cubic Savitzky–Golay local polynomial filter (Savitzky & Golay 1964).
    SavitzkyGolay5,
    /// 7-point quadratic/cubic Savitzky–Golay local polynomial filter (Savitzky & Golay 1964).
    SavitzkyGolay7,
    /// 9-point quadratic/cubic Savitzky–Golay local polynomial filter (Savitzky & Golay 1964).
    SavitzkyGolay9,
    /// Generalized Savitzky–Golay local polynomial filter of odd `window` (`3..=MAX_SAVITZKY_GOLAY_WINDOW`)
    /// and polynomial `order < window` with Gorry (1990) boundary polynomial fitting.
    SavitzkyGolayGeneral {
        /// Odd smoothing neighborhood width (`3..=MAX_SAVITZKY_GOLAY_WINDOW`).
        window: usize,
        /// Polynomial degree (`< window`, `<= 12`).
        order: usize,
    },
    /// Symmetric unweighted sliding-window arithmetic mean.
    MovingAverage {
        /// Odd/positive window width (`>= 1` points).
        window: usize,
    },
    /// Locally weighted linear regression smoother with tricube kernel and optional bisquare robustness iterations (Cleveland 1979).
    Lowess {
        /// Fraction of sample points in `(0.0, 1.0]` included in each local neighborhood fit.
        span: f64,
        /// Number of Tukey bisquare outlier-downweighting iterations (`0` for standard unweighted LOESS, `2`–`3` for robust LOWESS).
        robustness_iters: usize,
    },
}

/// Maximum odd window width accepted by generalized Savitzky–Golay smoothing and differentiation.
pub const MAX_SAVITZKY_GOLAY_WINDOW: usize = 501;

/// Maximum polynomial degree accepted by generalized Savitzky–Golay smoothing/differentiation.
const MAX_SAVITZKY_GOLAY_ORDER: usize = 12;

/// Number of output points processed between cooperative cancellation polls in fast loops.
const CANCEL_POLL_STRIDE: usize = 64;

fn validate_savitzky_golay_params(window: usize, order: usize) -> Result<(), TransformError> {
    if window < 3 || window.is_multiple_of(2) {
        return Err(TransformError::InvalidSpec { message: format!("Savitzky-Golay window must be an odd integer >= 3, got {window}") });
    }
    if window > MAX_SAVITZKY_GOLAY_WINDOW {
        return Err(TransformError::InvalidSpec {
            message: format!("Savitzky-Golay window ({window}) exceeds maximum supported width ({MAX_SAVITZKY_GOLAY_WINDOW})"),
        });
    }
    if order >= window {
        return Err(TransformError::InvalidSpec {
            message: format!("Savitzky-Golay polynomial order ({order}) must be strictly less than window ({window})"),
        });
    }
    if order > MAX_SAVITZKY_GOLAY_ORDER {
        return Err(TransformError::InvalidSpec {
            message: format!("Savitzky-Golay polynomial order ({order}) exceeds maximum supported degree ({MAX_SAVITZKY_GOLAY_ORDER})"),
        });
    }
    Ok(())
}

fn validate_smooth_method(method: SmoothMethod) -> Result<(), TransformError> {
    match method {
        SmoothMethod::SavitzkyGolay5 | SmoothMethod::SavitzkyGolay7 | SmoothMethod::SavitzkyGolay9 => Ok(()),
        SmoothMethod::SavitzkyGolayGeneral { window, order } => validate_savitzky_golay_params(window, order),
        SmoothMethod::MovingAverage { window } => {
            if window == 0 {
                return Err(TransformError::InvalidSpec { message: String::from("moving average window must be >= 1") });
            }
            Ok(())
        }
        SmoothMethod::Lowess { span, robustness_iters } => {
            if !span.is_finite() || span <= 0.0 || span > 1.0 {
                return Err(TransformError::InvalidSpec { message: format!("LOWESS span must be finite and in (0, 1], got {span}") });
            }
            if robustness_iters > SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS {
                return Err(TransformError::InvalidSpec {
                    message: format!("LOWESS robustness_iters must be <= {}, got {robustness_iters}", SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS),
                });
            }
            Ok(())
        }
    }
}

/// Smooth an `(x, y)` series using Savitzky-Golay, moving average, or LOWESS.
pub fn smooth_xy(points: &[(f64, f64)], method: SmoothMethod) -> Result<Vec<(f64, f64)>, TransformError> {
    smooth_xy_cancellable(points, method, None)
}

/// Smooth an `(x, y)` series using Savitzky-Golay, moving average, or LOWESS with cooperative
/// cancellation via `cancelled`.
pub fn smooth_xy_cancellable(points: &[(f64, f64)], method: SmoothMethod, cancelled: Option<&AtomicBool>) -> Result<Vec<(f64, f64)>, TransformError> {
    validate_smooth_method(method)?;
    check_cancelled(cancelled)?;
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let sorted = prepare_sorted_points(&points.iter().map(|&(x, y)| (x, y, None)).collect::<Vec<_>>())?;
    let xs: Vec<f64> = sorted.iter().map(|p| p.x).collect();
    let ys: Vec<f64> = sorted.iter().map(|p| p.y).collect();

    let smoothed_y = match method {
        SmoothMethod::SavitzkyGolay5 => savitzky_golay(&xs, &ys, 5, cancelled)?,
        SmoothMethod::SavitzkyGolay7 => savitzky_golay(&xs, &ys, 7, cancelled)?,
        SmoothMethod::SavitzkyGolay9 => savitzky_golay(&xs, &ys, 9, cancelled)?,
        SmoothMethod::SavitzkyGolayGeneral { window, order } => savitzky_golay_general(&xs, &ys, window, order, cancelled)?,
        SmoothMethod::MovingAverage { window } => moving_average(&ys, window, cancelled)?,
        SmoothMethod::Lowess { span, robustness_iters } => lowess(&xs, &ys, span, robustness_iters, cancelled)?,
    };

    if smoothed_y.iter().any(|v| !v.is_finite()) {
        return Err(TransformError::InvalidInput { message: String::from("curve smoothing produced non-finite value") });
    }
    Ok(xs.into_iter().zip(smoothed_y).collect())
}

/// Compute a Savitzky–Golay local polynomial smoother (`deriv == 0`) or `deriv`-th derivative
/// (`deriv <= order`) of an `(x, y)` curve with Gorry (1990) boundary polynomial handling.
pub fn savitzky_golay_derivative(points: &[(f64, f64)], window: usize, order: usize, deriv: usize) -> Result<Vec<(f64, f64)>, TransformError> {
    savitzky_golay_derivative_cancellable(points, window, order, deriv, None)
}

/// Compute a Savitzky–Golay local polynomial smoother (`deriv == 0`) or `deriv`-th derivative
/// (`deriv <= order`) of an `(x, y)` curve with Gorry (1990) boundary polynomial handling and
/// cooperative cancellation via `cancelled`.
pub fn savitzky_golay_derivative_cancellable(
    points: &[(f64, f64)],
    window: usize,
    order: usize,
    deriv: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<(f64, f64)>, TransformError> {
    validate_savitzky_golay_params(window, order)?;
    if deriv > order {
        return Err(TransformError::InvalidSpec {
            message: format!("Savitzky-Golay derivative order ({deriv}) cannot exceed polynomial order ({order})"),
        });
    }
    check_cancelled(cancelled)?;
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let sorted = prepare_sorted_points(&points.iter().map(|&(x, y)| (x, y, None)).collect::<Vec<_>>())?;
    let xs: Vec<f64> = sorted.iter().map(|p| p.x).collect();
    let ys: Vec<f64> = sorted.iter().map(|p| p.y).collect();
    let vals = savitzky_golay_local_poly(&xs, &ys, window, order, deriv, cancelled)?;
    if vals.iter().any(|v| !v.is_finite()) {
        return Err(TransformError::InvalidInput { message: String::from("Savitzky-Golay derivative produced non-finite value") });
    }
    Ok(xs.into_iter().zip(vals).collect())
}

fn is_uniform_grid(xs: &[f64]) -> bool {
    let &[x0, x1, _, ..] = xs else {
        return true;
    };
    let h0 = x1 - x0;
    if !h0.is_finite() || h0 <= 0.0 {
        return false;
    }
    xs.windows(2).all(|w| {
        let &[a, b] = w else { return false };
        let h = b - a;
        h.is_finite() && (h - h0).abs() <= 1e-7 * h0.abs()
    })
}

fn uniform_grid_step(xs: &[f64]) -> Option<f64> {
    let n = xs.len();
    if n < 3 {
        return None;
    }
    let (&x0, &x_last) = (xs.first()?, xs.last()?);
    let span = x_last - x0;
    if !span.is_finite() || span <= 0.0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    let h0 = span / ((n - 1) as f64);
    if !h0.is_finite() || h0 <= 0.0 {
        return None;
    }
    let step_tol = 1e-10 * h0;
    let pos_tol = 1e-9 * h0;
    for (idx, w) in xs.windows(2).enumerate() {
        let &[prev, cur] = w else { return None };
        let i = idx + 1;
        let h = cur - prev;
        if !h.is_finite() || (h - h0).abs() > step_tol {
            return None;
        }
        #[allow(clippy::cast_precision_loss)]
        let expected_x = x0 + (i as f64) * h0;
        if (cur - expected_x).abs() > pos_tol {
            return None;
        }
    }
    Some(h0)
}

/// Polynomial order (`d = 3`, quadratic/cubic family) for Savitzky–Golay smoothing.
///
/// At the midpoint (`t = 0`) of a symmetric uniform stencil of width `2m + 1` (`5`, `7`, `9`),
/// odd monomials (`t`, `t^3`) are orthogonal to even monomials (`1`, `t^2`) because
/// `sum_{k=-m}^{m} k^{2p+1} = 0`, so quadratic (`d = 2`) and cubic (`d = 3`) least-squares fits
/// share identical central convolution weights (Savitzky & Golay, *Anal. Chem.*, 1964, 36(8),
/// 1627–1639, Table I). Evaluating local degree-3 (`SAVITZKY_GOLAY_DEGREE`) least-squares
/// polynomials at boundary offsets, short series (`n < width`), and non-uniform abscissas
/// matches the interior filter's exact cubic reproduction order across the entire domain
/// (Gorry, *Anal. Chem.*, 1990, 62(6), 570–573).
const SAVITZKY_GOLAY_DEGREE: usize = 3;

fn savitzky_golay(xs: &[f64], ys: &[f64], width: usize, cancelled: Option<&AtomicBool>) -> Result<Vec<f64>, TransformError> {
    check_cancelled(cancelled)?;
    let n = ys.len();
    if n < width {
        let deg = n.saturating_sub(1).min(SAVITZKY_GOLAY_DEGREE);
        let mut scratch = WindowPolyScratch::with_capacity(n, deg + 1);
        let fit = fit_window_poly(xs, ys, 0..n, deg, &mut scratch);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            if i.is_multiple_of(CANCEL_POLL_STRIDE) {
                check_cancelled(cancelled)?;
            }
            out.push(eval_window_fit(&fit, xs, ys, 0..n, i, 0)?);
        }
        return Ok(out);
    }

    let half = width / 2;
    let uniform = is_uniform_grid(xs);
    let weights: &[f64] = match width {
        5 => &[-3.0 / 35.0, 12.0 / 35.0, 17.0 / 35.0, 12.0 / 35.0, -3.0 / 35.0],
        7 => &[-2.0 / 21.0, 3.0 / 21.0, 6.0 / 21.0, 7.0 / 21.0, 6.0 / 21.0, 3.0 / 21.0, -2.0 / 21.0],
        9 => &[-21.0 / 231.0, 14.0 / 231.0, 39.0 / 231.0, 54.0 / 231.0, 59.0 / 231.0, 54.0 / 231.0, 39.0 / 231.0, 14.0 / 231.0, -21.0 / 231.0],
        _ => return Err(TransformError::InvalidSpec { message: format!("unsupported Savitzky-Golay width {width}") }),
    };

    let mut scratch = WindowPolyScratch::with_capacity(width, SAVITZKY_GOLAY_DEGREE + 1);
    let left_fit = fit_window_poly(xs, ys, 0..width, SAVITZKY_GOLAY_DEGREE, &mut scratch);
    let right_range = (n - width)..n;
    let right_fit = fit_window_poly(xs, ys, right_range.clone(), SAVITZKY_GOLAY_DEGREE, &mut scratch);

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i.is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        if i < half {
            out.push(eval_window_fit(&left_fit, xs, ys, 0..width, i, 0)?);
        } else if i + half >= n {
            out.push(eval_window_fit(&right_fit, xs, ys, right_range.clone(), i, 0)?);
        } else if uniform {
            let fallback = ys.get(i).copied().unwrap_or(0.0);
            let val = ys.get(i - half..=i + half).and_then(|win| weighted_dot_rescaled(weights, win)).unwrap_or(fallback);
            out.push(val);
        } else {
            let start = i - half;
            let end = start + width;
            out.push(fit_and_eval_window_poly(xs, ys, start..end, SAVITZKY_GOLAY_DEGREE, i, 0, &mut scratch)?);
        }
    }
    Ok(out)
}

fn savitzky_golay_general(xs: &[f64], ys: &[f64], window: usize, order: usize, cancelled: Option<&AtomicBool>) -> Result<Vec<f64>, TransformError> {
    validate_savitzky_golay_params(window, order)?;
    if order == SAVITZKY_GOLAY_DEGREE && matches!(window, 5 | 7 | 9) {
        return savitzky_golay(xs, ys, window, cancelled);
    }
    savitzky_golay_local_poly(xs, ys, window, order, 0, cancelled)
}

fn duplicate_x_deriv_error() -> TransformError {
    TransformError::InvalidInput { message: String::from("Savitzky-Golay derivative requires distinct x coordinates within the smoothing window") }
}

fn savitzky_golay_local_poly(
    xs: &[f64],
    ys: &[f64],
    window: usize,
    order: usize,
    deriv: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<f64>, TransformError> {
    check_cancelled(cancelled)?;
    let n = ys.len();
    if n < window {
        let deg = n.saturating_sub(1).min(order);
        let mut scratch = WindowPolyScratch::with_capacity(n, deg + 1);
        let fit = fit_window_poly(xs, ys, 0..n, deg, &mut scratch);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            if i.is_multiple_of(CANCEL_POLL_STRIDE) {
                check_cancelled(cancelled)?;
            }
            out.push(eval_window_fit(&fit, xs, ys, 0..n, i, deriv)?);
        }
        return Ok(out);
    }

    if let Some(h0) = uniform_grid_step(xs)
        && let Some(fast) = savitzky_golay_uniform_local_poly(xs, ys, window, order, deriv, h0, cancelled)?
    {
        return Ok(fast);
    }

    let half = window / 2;
    let mut scratch = WindowPolyScratch::with_capacity(window, order + 1);
    let left_fit = fit_window_poly(xs, ys, 0..window, order, &mut scratch);
    let right_range = (n - window)..n;
    let right_fit = fit_window_poly(xs, ys, right_range.clone(), order, &mut scratch);

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i < half {
            if i.is_multiple_of(CANCEL_POLL_STRIDE) {
                check_cancelled(cancelled)?;
            }
            out.push(eval_window_fit(&left_fit, xs, ys, 0..window, i, deriv)?);
        } else if i + half >= n {
            if i.is_multiple_of(CANCEL_POLL_STRIDE) {
                check_cancelled(cancelled)?;
            }
            out.push(eval_window_fit(&right_fit, xs, ys, right_range.clone(), i, deriv)?);
        } else {
            check_cancelled(cancelled)?;
            let start = i - half;
            let end = start + window;
            out.push(fit_and_eval_window_poly(xs, ys, start..end, order, i, deriv, &mut scratch)?);
        }
    }
    Ok(out)
}

/// Uniform-grid Savitzky–Golay local polynomial evaluation that factors the normalized
/// `window x (order + 1)` Vandermonde matrix once via column-pivoted QR, extracts the interior
/// convolution weights in `O(window * order)`, and reuses the same QR for both boundary windows.
fn savitzky_golay_uniform_local_poly(
    _xs: &[f64],
    ys: &[f64],
    window: usize,
    order: usize,
    deriv: usize,
    h0: f64,
    cancelled: Option<&AtomicBool>,
) -> Result<Option<Vec<f64>>, TransformError> {
    let n = ys.len();
    let half = window / 2;
    let p = order + 1;
    if deriv >= p {
        return Ok(Some(vec![0.0; n]));
    }
    #[allow(clippy::cast_precision_loss)]
    let half_f = half as f64;
    let scale = half_f * h0;
    if !scale.is_finite() || scale <= 0.0 {
        return Ok(None);
    }

    let mut ts = Vec::with_capacity(window);
    let mut v_data = Vec::with_capacity(window * p);
    for j in 0..window {
        #[allow(clippy::cast_precision_loss)]
        let t = (j as f64 - half_f) / half_f;
        ts.push(t);
        let mut pow = 1.0_f64;
        for _ in 0..p {
            v_data.push(pow);
            pow *= t;
        }
    }
    let Ok(v_mat) = DenseMatrix::from_row_major(window, p, v_data) else {
        return Ok(None);
    };
    let Ok(pqr) = qr_col_pivoted(&v_mat) else {
        return Ok(None);
    };
    if pqr.rank() < p {
        return Ok(None);
    }

    let Some(piv_idx) = pqr.permutation().iter().position(|&col| col == deriv) else {
        return Ok(None);
    };
    let (Ok(r_mat), Ok(q_thin)) = (pqr.r(), pqr.thin_q()) else {
        return Ok(None);
    };

    // Solve lower-triangular `R^T z = e_{piv_idx}` so `w_raw = Q_1 z` extracts `c_deriv = w_raw^T y`.
    let mut z = vec![0.0_f64; p];
    let Some(diag0) = r_mat.get(piv_idx, piv_idx) else {
        return Ok(None);
    };
    if !diag0.is_finite() || diag0 == 0.0 {
        return Ok(None);
    }
    let Some(z_piv) = z.get_mut(piv_idx) else {
        return Ok(None);
    };
    *z_piv = 1.0 / diag0;
    for r in (piv_idx + 1)..p {
        let mut acc = sum::NeumaierSum::new();
        for (k, &zk) in z.iter().enumerate().take(r).skip(piv_idx) {
            let Some(r_kr) = r_mat.get(k, r) else {
                return Ok(None);
            };
            acc.add(-r_kr * zk);
        }
        let Some(diag) = r_mat.get(r, r) else {
            return Ok(None);
        };
        if !diag.is_finite() || diag == 0.0 {
            return Ok(None);
        }
        let zr = acc.total() / diag;
        if !zr.is_finite() {
            return Ok(None);
        }
        if let Some(slot) = z.get_mut(r) {
            *slot = zr;
        }
    }

    let mut w_raw = Vec::with_capacity(window);
    for j in 0..window {
        let mut acc = sum::NeumaierSum::new();
        for (r, &zr) in z.iter().enumerate().skip(piv_idx) {
            let Some(q_jr) = q_thin.get(j, r) else {
                return Ok(None);
            };
            acc.add(q_jr * zr);
        }
        let wj = acc.total();
        if !wj.is_finite() {
            return Ok(None);
        }
        w_raw.push(wj);
    }

    let mut scratch = Vec::with_capacity(window);
    let Some(ys_left) = ys.get(0..window) else {
        return Ok(None);
    };
    let Some((c_left, y_scale_left)) = solve_qr_rescaled(&pqr, ys_left, &mut scratch) else {
        return Ok(None);
    };
    let Some(ys_right) = ys.get(n - window..n) else {
        return Ok(None);
    };
    let Some((c_right, y_scale_right)) = solve_qr_rescaled(&pqr, ys_right, &mut scratch) else {
        return Ok(None);
    };

    let fact = factorial_f64(deriv);
    let mut out = Vec::with_capacity(n);
    for (i, &ti) in ts.iter().enumerate().take(half) {
        if i.is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        let Some(v) = eval_poly_deriv(&c_left, ti, deriv, scale, y_scale_left) else {
            return Ok(None);
        };
        out.push(v);
    }
    for i in half..(n - half) {
        if (i - half).is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        let Some(dot) = ys.get(i - half..=i + half).and_then(|win| weighted_dot_rescaled(&w_raw, win)) else {
            return Ok(None);
        };
        let v = scale_by_inv_power(dot, scale, deriv) * fact;
        let val = if v.is_finite() {
            v
        } else {
            let alt = scale_by_inv_power(dot * fact, scale, deriv);
            if alt.is_finite() { alt } else { return Ok(None) }
        };
        out.push(val);
    }
    for i in (n - half)..n {
        if i.is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        let local_idx = i - (n - window);
        let Some(&t_local) = ts.get(local_idx) else {
            return Ok(None);
        };
        let Some(v) = eval_poly_deriv(&c_right, t_local, deriv, scale, y_scale_right) else {
            return Ok(None);
        };
        out.push(v);
    }
    Ok(Some(out))
}

struct WindowPolyScratch {
    v_data: Vec<f64>,
    qr: PivotedQrWorkspace,
    b_buf: Vec<f64>,
    coeffs: Vec<f64>,
}

impl WindowPolyScratch {
    fn with_capacity(max_window: usize, max_cols: usize) -> Self {
        Self {
            v_data: Vec::with_capacity(max_window.saturating_mul(max_cols)),
            qr: PivotedQrWorkspace::with_capacity(max_window, max_cols),
            b_buf: Vec::with_capacity(max_window),
            coeffs: Vec::with_capacity(max_cols),
        }
    }
}

enum WindowFit {
    ConstantX,
    Poly { coeffs: Vec<f64>, x_mid: f64, half_span: f64, y_scale: f64 },
    Failed,
}

enum WindowFitRef {
    ConstantX,
    Poly { x_mid: f64, half_span: f64, y_scale: f64 },
    Failed,
}

fn fit_window_poly_into_scratch(
    xs: &[f64],
    ys: &[f64],
    range: std::ops::Range<usize>,
    degree: usize,
    scratch: &mut WindowPolyScratch,
) -> WindowFitRef {
    let m = range.len();
    let (Some(xs_win), Some(ys_win)) = (xs.get(range.clone()), ys.get(range)) else {
        return WindowFitRef::Failed;
    };
    let (Some(&x_lo), Some(&x_hi)) = (xs_win.first(), xs_win.last()) else {
        return WindowFitRef::Failed;
    };
    let x_mid = 0.5 * x_lo + 0.5 * x_hi;
    let half_span = 0.5 * x_hi - 0.5 * x_lo;
    if !x_mid.is_finite() || !half_span.is_finite() {
        return WindowFitRef::Failed;
    }
    if half_span == 0.0 {
        return WindowFitRef::ConstantX;
    }
    let p = degree.min(m - 1) + 1;
    scratch.v_data.clear();
    for &x_val in xs_win {
        let diff = x_val - x_mid;
        let dt = if diff.is_finite() { diff / half_span } else { (0.5 * x_val - 0.5 * x_mid) / (0.5 * half_span) };
        if !dt.is_finite() {
            return WindowFitRef::Failed;
        }
        let mut pow = 1.0_f64;
        for _ in 0..p {
            scratch.v_data.push(pow);
            pow *= dt;
        }
    }
    if qr_col_pivoted_into(m, p, &scratch.v_data, &mut scratch.qr).is_err() || scratch.qr.rank() == 0 {
        return WindowFitRef::Failed;
    }
    let Some(y_scale) = solve_qr_rescaled_into(&mut scratch.qr, ys_win, &mut scratch.b_buf, &mut scratch.coeffs) else {
        return WindowFitRef::Failed;
    };
    WindowFitRef::Poly { x_mid, half_span, y_scale }
}

fn fit_window_poly(xs: &[f64], ys: &[f64], range: std::ops::Range<usize>, degree: usize, scratch: &mut WindowPolyScratch) -> WindowFit {
    match fit_window_poly_into_scratch(xs, ys, range, degree, scratch) {
        WindowFitRef::ConstantX => WindowFit::ConstantX,
        WindowFitRef::Poly { x_mid, half_span, y_scale } => WindowFit::Poly { coeffs: scratch.coeffs.clone(), x_mid, half_span, y_scale },
        WindowFitRef::Failed => WindowFit::Failed,
    }
}

fn fit_and_eval_window_poly(
    xs: &[f64],
    ys: &[f64],
    range: std::ops::Range<usize>,
    degree: usize,
    target_idx: usize,
    deriv: usize,
    scratch: &mut WindowPolyScratch,
) -> Result<f64, TransformError> {
    match fit_window_poly_into_scratch(xs, ys, range.clone(), degree, scratch) {
        WindowFitRef::ConstantX => eval_window_fit(&WindowFit::ConstantX, xs, ys, range, target_idx, deriv),
        WindowFitRef::Poly { x_mid, half_span, y_scale } => {
            let (Some(&x_t), Some(&y_t)) = (xs.get(target_idx), ys.get(target_idx)) else {
                return Err(TransformError::InvalidInput { message: String::from("Savitzky-Golay target index out of bounds") });
            };
            eval_poly_window_target(&scratch.coeffs, x_mid, half_span, y_scale, x_t, y_t, deriv)
        }
        WindowFitRef::Failed => eval_window_fit(&WindowFit::Failed, xs, ys, range, target_idx, deriv),
    }
}

fn eval_poly_window_target(
    coeffs: &[f64],
    x_mid: f64,
    half_span: f64,
    y_scale: f64,
    x_target: f64,
    y_target: f64,
    deriv: usize,
) -> Result<f64, TransformError> {
    let diff = x_target - x_mid;
    let u = if diff.is_finite() { diff / half_span } else { (0.5 * x_target - 0.5 * x_mid) / (0.5 * half_span) };
    if let Some(val) = u.is_finite().then(|| eval_poly_deriv(coeffs, u, deriv, half_span, y_scale)).flatten() {
        Ok(val)
    } else if deriv == 0 {
        Ok(y_target)
    } else {
        Err(TransformError::InvalidInput { message: String::from("Savitzky-Golay derivative produced non-finite value") })
    }
}

fn eval_window_fit(
    fit: &WindowFit,
    xs: &[f64],
    ys: &[f64],
    range: std::ops::Range<usize>,
    target_idx: usize,
    deriv: usize,
) -> Result<f64, TransformError> {
    let (Some(&x_t), Some(&y_t)) = (xs.get(target_idx), ys.get(target_idx)) else {
        return Err(TransformError::InvalidInput { message: String::from("Savitzky-Golay target index out of bounds") });
    };
    match fit {
        WindowFit::ConstantX => {
            if deriv == 0 {
                Ok(ys.get(range).and_then(rescaled_mean).unwrap_or(y_t))
            } else {
                Err(duplicate_x_deriv_error())
            }
        }
        WindowFit::Poly { coeffs, x_mid, half_span, y_scale } => eval_poly_window_target(coeffs, *x_mid, *half_span, *y_scale, x_t, y_t, deriv),
        WindowFit::Failed => {
            if deriv == 0 {
                Ok(y_t)
            } else {
                Err(TransformError::InvalidInput { message: String::from("Savitzky-Golay derivative fit failed on degenerate x coordinates") })
            }
        }
    }
}

fn factorial_f64(n: usize) -> f64 {
    let mut fact = 1.0_f64;
    for k in 2..=n {
        #[allow(clippy::cast_precision_loss)]
        {
            fact *= k as f64;
        }
    }
    fact
}

fn scale_by_inv_power(mut val: f64, scale: f64, deriv: usize) -> f64 {
    if deriv == 0 {
        return val;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let denom = scale.powi(deriv as i32);
    if denom.is_finite() && denom != 0.0 {
        let direct = val / denom;
        if direct.is_finite() {
            return direct;
        }
    }
    for _ in 0..deriv {
        val /= scale;
    }
    val
}

fn eval_poly_deriv(coeffs: &[f64], u: f64, deriv: usize, half_span: f64, y_scale: f64) -> Option<f64> {
    if deriv >= coeffs.len() {
        return Some(0.0);
    }
    let mut acc = 0.0_f64;
    for (r, &coeff) in coeffs.iter().enumerate().skip(deriv).rev() {
        let mut falling = 1.0_f64;
        for k in 0..deriv {
            #[allow(clippy::cast_precision_loss)]
            {
                falling *= (r - k) as f64;
            }
        }
        acc = acc * u + coeff * falling;
    }
    let scaled = scale_by_inv_power(acc, half_span, deriv);
    let val = scaled * y_scale;
    if val.is_finite() {
        Some(val)
    } else {
        let alt = scale_by_inv_power(acc * y_scale, half_span, deriv);
        alt.is_finite().then_some(alt)
    }
}

fn solve_qr_rescaled_into(pqr: &mut PivotedQrWorkspace, ys: &[f64], scratch: &mut Vec<f64>, coeffs: &mut Vec<f64>) -> Option<f64> {
    let max_abs = ys.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    if !max_abs.is_finite() {
        return None;
    }
    let y_scale = if max_abs > 1e150 || (max_abs > 0.0 && max_abs < 1e-150) { max_abs } else { 1.0 };
    if y_scale == 1.0 {
        pqr.solve_basic_into(ys, coeffs).ok()?;
    } else {
        scratch.clear();
        scratch.extend(ys.iter().map(|&v| v / y_scale));
        pqr.solve_basic_into(scratch, coeffs).ok()?;
    }
    coeffs.iter().all(|c| c.is_finite()).then_some(y_scale)
}

fn solve_qr_rescaled(pqr: &PivotedQr, ys: &[f64], scratch: &mut Vec<f64>) -> Option<(Vec<f64>, f64)> {
    let max_abs = ys.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    if !max_abs.is_finite() {
        return None;
    }
    let y_scale = if max_abs > 1e150 || (max_abs > 0.0 && max_abs < 1e-150) { max_abs } else { 1.0 };
    let coeffs = if y_scale == 1.0 {
        pqr.solve_basic(ys).ok()?
    } else {
        scratch.clear();
        scratch.extend(ys.iter().map(|&v| v / y_scale));
        pqr.solve_basic(scratch).ok()?
    };
    coeffs.iter().all(|c| c.is_finite()).then_some((coeffs, y_scale))
}

fn rescaled_mean(ys: &[f64]) -> Option<f64> {
    if let Ok(m) = sum::mean(ys)
        && m.is_finite()
    {
        return Some(m);
    }
    let scale = ys.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    if !scale.is_finite() || scale == 0.0 {
        return None;
    }
    let mut acc = sum::NeumaierSum::new();
    for &v in ys {
        acc.add(v / scale);
    }
    #[allow(clippy::cast_precision_loss)]
    let val = (acc.total() / (ys.len() as f64)) * scale;
    val.is_finite().then_some(val)
}

fn weighted_dot_rescaled(weights: &[f64], window: &[f64]) -> Option<f64> {
    let mut acc = sum::NeumaierSum::new();
    for (&w, &yv) in weights.iter().zip(window.iter()) {
        acc.add(w * yv);
    }
    let val = acc.total();
    if val.is_finite() {
        return Some(val);
    }
    let scale = window.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    if !scale.is_finite() || scale == 0.0 {
        return None;
    }
    let mut scaled = sum::NeumaierSum::new();
    for (&w, &yv) in weights.iter().zip(window.iter()) {
        scaled.add(w * (yv / scale));
    }
    let res = scaled.total() * scale;
    res.is_finite().then_some(res)
}

/// Two-stack sliding-window aggregation (SWAG) queue over [`sum::NeumaierSum`].
///
/// Computes exact compensated window sums in amortized `O(1)` per slide (strictly `O(n)` total)
/// without subtraction cancellation drift from outlier-spiked series.
struct NeumaierSwag {
    front: Vec<sum::NeumaierSum>,
    back_vals: Vec<f64>,
    back_agg: sum::NeumaierSum,
}

impl NeumaierSwag {
    fn with_capacity(cap: usize) -> Self {
        Self { front: Vec::with_capacity(cap), back_vals: Vec::with_capacity(cap), back_agg: sum::NeumaierSum::new() }
    }

    fn push(&mut self, value: f64) {
        self.back_vals.push(value);
        self.back_agg.add(value);
    }

    fn pop(&mut self, cancelled: Option<&AtomicBool>) -> Result<(), TransformError> {
        if self.front.is_empty() {
            let mut acc = sum::NeumaierSum::new();
            let mut steps = 0_usize;
            while let Some(v) = self.back_vals.pop() {
                if steps.is_multiple_of(CANCEL_POLL_STRIDE) {
                    check_cancelled(cancelled)?;
                }
                steps += 1;
                acc.add(v);
                self.front.push(acc);
            }
            self.back_agg = sum::NeumaierSum::new();
        }
        self.front.pop();
        Ok(())
    }

    fn total(&self) -> f64 {
        let mut combined = self.front.last().copied().unwrap_or_else(sum::NeumaierSum::new);
        combined.merge(self.back_agg);
        combined.total()
    }
}

fn moving_average(ys: &[f64], window: usize, cancelled: Option<&AtomicBool>) -> Result<Vec<f64>, TransformError> {
    if window == 0 {
        return Err(TransformError::InvalidSpec { message: String::from("moving average window must be >= 1") });
    }
    let n = ys.len();
    if n == 0 {
        return Ok(Vec::new());
    }
    let mut max_abs = 0.0_f64;
    for (i, &v) in ys.iter().enumerate() {
        if i.is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        if !v.is_finite() {
            return Err(curvebook_math::MathError::DomainError { name: "moving_average", value: v }.into());
        }
        max_abs = max_abs.max(v.abs());
    }
    // Only upscale globally when the entire series is subnormal/tiny (`|v| < 1e-150`);
    // global downscaling for large spikes (`max_abs > 1e150`) would flush unrelated small
    // windows to zero or subnormals. Overflowing windows fall back to `sum::mean` below.
    let scale = if max_abs > 0.0 && max_abs < 1e-150 { max_abs } else { 1.0 };
    let half_left = (window - 1) / 2;
    let half_right = window / 2;
    let mut swag = NeumaierSwag::with_capacity(window.min(n));
    let mut cur_start = 0_usize;
    let mut cur_end = 0_usize;
    let mut out = Vec::with_capacity(n);

    for i in 0..n {
        if i.is_multiple_of(CANCEL_POLL_STRIDE) {
            check_cancelled(cancelled)?;
        }
        let target_start = i.saturating_sub(half_left);
        let target_end = i.saturating_add(half_right).saturating_add(1).min(n);
        while cur_end < target_end {
            if cur_end.is_multiple_of(CANCEL_POLL_STRIDE) {
                check_cancelled(cancelled)?;
            }
            if let Some(&y_val) = ys.get(cur_end) {
                let v = if scale == 1.0 { y_val } else { y_val / scale };
                swag.push(v);
            }
            cur_end += 1;
        }
        while cur_start < target_start {
            swag.pop(cancelled)?;
            cur_start += 1;
        }
        let count = (target_end - target_start) as f64;
        let total = swag.total();
        let avg = if total.is_finite() { (total / count) * scale } else { sum::mean(ys.get(target_start..target_end).unwrap_or_default())? };
        out.push(avg);
    }
    Ok(out)
}

/// LOWESS of Cleveland (1979): tricube-weighted local linear fits over the nearest
/// `round(span * n)` points, with bisquare robustness weights from residuals scaled by `6 * MAD`.
fn lowess(xs: &[f64], ys: &[f64], span: f64, robustness_iters: usize, cancelled: Option<&AtomicBool>) -> Result<Vec<f64>, TransformError> {
    if !span.is_finite() || span <= 0.0 || span > 1.0 {
        return Err(TransformError::InvalidSpec { message: format!("LOWESS span must be in (0, 1], got {span}") });
    }
    if robustness_iters > SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS {
        return Err(TransformError::InvalidSpec {
            message: format!("LOWESS robustness_iters must be <= {}, got {robustness_iters}", SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS),
        });
    }
    check_cancelled(cancelled)?;
    let n = xs.len();
    if n <= 2 {
        return Ok(ys.to_vec());
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let q = ((span * (n as f64)).round() as usize).clamp_or_lo(2, n);
    let (fitted, _) = fit_lowess_sorted_values(xs, ys, q, robustness_iters, cancelled)?;
    check_cancelled(cancelled)?;
    Ok(fitted)
}

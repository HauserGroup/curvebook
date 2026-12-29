//! Fitted spline/LOWESS curve types, evaluation, derivatives, and inverse interpolation.
//!
//! References:
//! - de Boor, C. (1978). *A Practical Guide to Splines*. Springer-Verlag. `doi:10.1007/978-1-4612-6333-3`.
//! - Brent, R. P. (1973). *Algorithms for Minimization without Derivatives*. Prentice-Hall.

use std::sync::atomic::AtomicBool;

use curvebook_math::roots::{RootOptions, brent_root};
use curvebook_math::{SafeClamp, sum};
use curvebook_transform_core::{TransformError, check_cancelled};

use super::execute::LowessInverseGrid;
use super::lowess::{LOWESS_EXACT_MAX_N, LOWESS_EXACT_WORK_LIMIT, eval_lowess_sorted_at, eval_sorted_linear_interp};

/// Single piecewise cubic polynomial `a + b*u + c*u^2 + d*u^3` on `[x0, x1]` with `u = x - x0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicPiece {
    /// Left knot abscissa `x_i`.
    pub x0: f64,
    /// Right knot abscissa `x_{i+1}`.
    pub x1: f64,
    /// Constant coefficient `S(x_i)`.
    pub a: f64,
    /// Linear coefficient `S'(x_i)`.
    pub b: f64,
    /// Quadratic coefficient `S''(x_i) / 2`.
    pub c: f64,
    /// Cubic coefficient `S'''(x_i) / 6`.
    pub d: f64,
}

impl CubicPiece {
    /// Evaluate the cubic polynomial at `x` via Horner's scheme.
    #[must_use]
    pub fn eval(&self, x: f64) -> f64 {
        let u = x - self.x0;
        ((self.d * u + self.c) * u + self.b) * u + self.a
    }

    /// Evaluate the first derivative `S'(x)`.
    #[must_use]
    pub fn deriv(&self, x: f64) -> f64 {
        let u = x - self.x0;
        (3.0 * self.d * u + 2.0 * self.c) * u + self.b
    }
}

/// Fitted model-free XY curve supporting evaluation and inverse root-finding.
#[derive(Debug, Clone, PartialEq)]
pub enum FittedCurveModel {
    /// Piecewise cubic spline (`NaturalCubicSpline`, `AkimaSubspline`, or `SmoothingSpline`).
    PiecewiseCubic {
        /// Ordered cubic pieces covering `[x_min, x_max]`.
        pieces: Vec<CubicPiece>,
        /// Boundary slope at `x_min` used for linear extrapolation when `x < x_min`.
        left_slope: f64,
        /// Boundary slope at `x_max` used for linear extrapolation when `x > x_max`.
        right_slope: f64,
        /// Lower knot bound `x_0`.
        x_min: f64,
        /// Upper knot bound `x_{m-1}`.
        x_max: f64,
    },
    /// Fitted Cleveland (1979) LOWESS local linear smoother with finalized robustness weights.
    Lowess {
        /// Sorted abscissas of the training observations.
        xs: Vec<f64>,
        /// Corresponding ordinates of the training observations.
        ys: Vec<f64>,
        /// Finalized Tukey bisquare robustness weights at each observation.
        rob_weights: Vec<f64>,
        /// Neighborhood size `q = clamp(round(f * N), 2, N)`.
        q: usize,
        /// LOWESS fitted values at each training abscissa.
        fitted_y: Vec<f64>,
    },
    /// Piecewise linear interpolant through sorted distinct knots `(x_g, y_bar_g)`.
    PiecewiseLinear {
        /// Strictly increasing knot abscissas.
        xs: Vec<f64>,
        /// Knot ordinates.
        ys: Vec<f64>,
    },
}

/// Complete output of [`fit_smoothing_spline`](super::fit_smoothing_spline) including Reinsch smoothing diagnostics.
#[derive(Debug, Clone, PartialEq)]
pub struct SmoothingSplineFit {
    /// Fitted natural cubic smoothing spline model.
    pub model: FittedCurveModel,
    /// Achieved effective degrees of freedom `tr(S_lambda)` in `[2, G]`.
    pub effective_df: f64,
    /// Penalty weight `lambda >= 0` solving `tr(S_lambda) = target_df`.
    pub lambda: f64,
    /// Weighted residual sum of squares `sum_g w_g (y_bar_g - S(x_g))^2`.
    pub weighted_rss: f64,
}

impl FittedCurveModel {
    /// Domain `[x_min, x_max]` spanned by the fitted data knots.
    #[must_use]
    pub fn domain(&self) -> (f64, f64) {
        match self {
            Self::PiecewiseCubic { x_min, x_max, .. } => (*x_min, *x_max),
            Self::Lowess { xs, .. } | Self::PiecewiseLinear { xs, .. } => {
                let lo = xs.first().copied().unwrap_or(0.0);
                let hi = xs.last().copied().unwrap_or(lo);
                (lo, hi)
            }
        }
    }

    /// Evaluate the fitted curve `S(x)` at an arbitrary finite `x`.
    #[must_use]
    pub fn eval(&self, x: f64) -> f64 {
        match self {
            Self::PiecewiseCubic { pieces, left_slope, right_slope, x_min, x_max } => {
                let Some(first) = pieces.first() else {
                    return f64::NAN;
                };
                if x < *x_min {
                    return first.a + left_slope * (x - *x_min);
                }
                if x > *x_max {
                    let Some(last) = pieces.last() else {
                        return f64::NAN;
                    };
                    return last.eval(*x_max) + right_slope * (x - *x_max);
                }
                let idx = pieces.partition_point(|p| p.x1 < x).min(pieces.len().saturating_sub(1));
                pieces.get(idx).map_or(f64::NAN, |p| p.eval(x))
            }
            Self::Lowess { xs, ys, rob_weights, q, fitted_y } => {
                if fitted_y.len() == xs.len()
                    && xs.len() > LOWESS_EXACT_MAX_N
                    && xs.len().saturating_mul(*q) > LOWESS_EXACT_WORK_LIMIT
                    && let (Some(&x0), Some(&xn)) = (xs.first(), xs.last())
                    && x >= x0
                    && x <= xn
                {
                    eval_sorted_linear_interp(xs, fitted_y, x)
                } else {
                    eval_lowess_sorted_at(xs, ys, rob_weights, *q, x)
                }
            }
            Self::PiecewiseLinear { xs, ys } => eval_piecewise_linear(xs, ys, x),
        }
    }

    /// Solve `S(x) = y_target` for all real roots `x` inside `[x_lo, x_hi]`, sorted ascending and deduplicated.
    #[must_use]
    pub fn solve_inverse(&self, y_target: f64, x_lo: f64, x_hi: f64) -> Vec<f64> {
        self.solve_inverse_with_grid(y_target, x_lo, x_hi, None)
    }

    pub(super) fn precompute_lowess_inverse_grid(
        &self,
        x_lo: f64,
        x_hi: f64,
        cancelled: Option<&AtomicBool>,
    ) -> Result<Option<LowessInverseGrid>, TransformError> {
        let Self::Lowess { xs, ys, fitted_y, .. } = self else {
            return Ok(None);
        };
        if !x_lo.is_finite() || !x_hi.is_finite() || x_hi < x_lo {
            return Ok(None);
        }
        let mut model_y_scale = 0.0_f64;
        for &y in ys.iter().chain(fitted_y.iter()) {
            if y.is_finite() {
                model_y_scale = model_y_scale.max(y.abs());
            }
        }
        let points = if x_hi == x_lo {
            check_cancelled(cancelled)?;
            vec![(x_lo, self.eval(x_lo))]
        } else {
            let n_steps = (4 * xs.len()).clamp_or_lo(200, 2_000);
            let span = x_hi - x_lo;
            let step = span / (n_steps as f64);
            let mut pts = Vec::with_capacity(n_steps + 1);
            check_cancelled(cancelled)?;
            pts.push((x_lo, self.eval(x_lo)));
            for k in 1..=n_steps {
                if k % 32 == 0 {
                    check_cancelled(cancelled)?;
                }
                let curr_x = if k == n_steps {
                    x_hi
                } else if span.is_finite() {
                    x_lo + (k as f64) * step
                } else {
                    let frac = (k as f64) / (n_steps as f64);
                    (1.0 - frac) * x_lo + frac * x_hi
                };
                pts.push((curr_x, self.eval(curr_x)));
            }
            pts
        };
        Ok(Some(LowessInverseGrid { model_y_scale, points }))
    }

    /// Return `Some(constant_y)` when the fitted curve is flat (varies only by floating-point
    /// rounding) across `[x_lo, x_hi]`, making inverse interpolation `X from Y` uninvertible.
    #[must_use]
    pub fn is_constant_on(&self, x_lo: f64, x_hi: f64) -> Option<f64> {
        if !x_lo.is_finite() || !x_hi.is_finite() || x_hi < x_lo {
            return None;
        }
        let mut vals = Vec::new();
        match self {
            Self::PiecewiseLinear { xs, ys } => {
                for (&x, &y) in xs.iter().zip(ys.iter()) {
                    if x >= x_lo && x <= x_hi && y.is_finite() {
                        vals.push(y);
                    }
                }
                vals.push(self.eval(x_lo));
                vals.push(self.eval(x_hi));
            }
            Self::PiecewiseCubic { pieces, .. } => {
                for p in pieces {
                    let seg_lo = p.x0.max(x_lo);
                    let seg_hi = p.x1.min(x_hi);
                    if seg_hi < seg_lo {
                        continue;
                    }
                    vals.push(p.eval(seg_lo));
                    vals.push(p.eval(0.5 * seg_lo + 0.5 * seg_hi));
                    vals.push(p.eval(seg_hi));
                }
                vals.push(self.eval(x_lo));
                vals.push(self.eval(x_hi));
            }
            Self::Lowess { xs, fitted_y, .. } => {
                for (&x, &y) in xs.iter().zip(fitted_y.iter()) {
                    if x >= x_lo && x <= x_hi && y.is_finite() {
                        vals.push(y);
                    }
                }
                vals.push(self.eval(x_lo));
                vals.push(self.eval(x_hi));
                vals.push(self.eval(0.5 * x_lo + 0.5 * x_hi));
            }
        }
        vals.retain(|v| v.is_finite());
        if vals.len() >= 2 && sum::varies_only_by_rounding(&vals) { sum::mean(&vals).ok().filter(|v| v.is_finite()) } else { None }
    }

    pub(super) fn solve_inverse_with_grid(&self, y_target: f64, x_lo: f64, x_hi: f64, lowess_grid: Option<&LowessInverseGrid>) -> Vec<f64> {
        if !y_target.is_finite() || !x_lo.is_finite() || !x_hi.is_finite() || x_hi < x_lo {
            return Vec::new();
        }
        if self.is_constant_on(x_lo, x_hi).is_some() {
            return Vec::new();
        }
        let raw_span = (x_hi - x_lo).abs();
        let half_span = (0.5 * x_hi - 0.5 * x_lo).abs();
        let span_finite = if raw_span.is_finite() { raw_span } else { half_span };
        let x_scale = span_finite.max(x_lo.abs()).max(x_hi.abs());
        let dedup_tol = (1e-9 * span_finite).max(16.0 * f64::EPSILON * x_scale);
        let mut roots = Vec::new();

        match self {
            Self::PiecewiseCubic { pieces, left_slope, right_slope, x_min, x_max } => {
                if let Some(first) = pieces.first()
                    && x_lo < *x_min
                {
                    solve_linear_tail_root((*x_min, first.a), *left_slope, y_target, (x_lo, x_hi.min(*x_min)), x_scale, &mut roots);
                }
                for piece in pieces {
                    let seg_lo = piece.x0.max(x_lo);
                    let seg_hi = piece.x1.min(x_hi);
                    if seg_hi < seg_lo {
                        continue;
                    }
                    solve_cubic_piece_roots(piece, y_target, seg_lo, seg_hi, &mut roots);
                }
                if let Some(last) = pieces.last()
                    && x_hi > *x_max
                {
                    solve_linear_tail_root((*x_max, last.eval(*x_max)), *right_slope, y_target, (x_lo.max(*x_max), x_hi), x_scale, &mut roots);
                }
            }
            Self::PiecewiseLinear { xs, ys } => {
                solve_piecewise_linear_roots(xs, ys, y_target, x_lo, x_hi, x_scale, &mut roots);
            }
            Self::Lowess { xs, ys, fitted_y, .. } => {
                if let Some(grid) = lowess_grid {
                    let y_scale = y_target.abs().max(grid.model_y_scale);
                    let res_tol = 1e-12 * y_scale;
                    if let Some(&(first_x, first_y)) = grid.points.first() {
                        let mut prev_x = first_x;
                        let mut prev_f = first_y - y_target;
                        if prev_f.is_finite() && prev_f.abs() <= res_tol {
                            roots.push(prev_x);
                        }
                        for &(curr_x, curr_y) in grid.points.iter().skip(1) {
                            let curr_f = curr_y - y_target;
                            if curr_f.is_finite() && curr_f.abs() <= res_tol {
                                roots.push(curr_x);
                            } else if prev_f.is_finite()
                                && curr_f.is_finite()
                                && prev_f.abs() > res_tol
                                && (prev_f > 0.0) != (curr_f > 0.0)
                                && let Ok(r) = brent_root(
                                    |x| self.eval(x) - y_target,
                                    prev_x,
                                    curr_x,
                                    RootOptions { rel_tol: 4.0 * f64::EPSILON, abs_tol: 1e-13 * safe_x_scale(prev_x, curr_x), max_iters: 100 },
                                )
                            {
                                roots.push(r);
                            }
                            prev_x = curr_x;
                            prev_f = curr_f;
                        }
                    }
                } else {
                    let mut y_scale = y_target.abs();
                    for &y in ys.iter().chain(fitted_y.iter()) {
                        if y.is_finite() {
                            y_scale = y_scale.max(y.abs());
                        }
                    }
                    let res_tol = 1e-12 * y_scale;
                    if x_hi == x_lo {
                        let f0 = self.eval(x_lo) - y_target;
                        if f0.is_finite() && f0.abs() <= res_tol {
                            roots.push(x_lo);
                        }
                    } else {
                        let n_steps = (4 * xs.len()).clamp_or_lo(200, 2_000);
                        let raw_step = (x_hi - x_lo) / (n_steps as f64);
                        let mut prev_x = x_lo;
                        let mut prev_f = self.eval(prev_x) - y_target;
                        if prev_f.is_finite() && prev_f.abs() <= res_tol {
                            roots.push(prev_x);
                        }
                        for k in 1..=n_steps {
                            let curr_x = if k == n_steps {
                                x_hi
                            } else if raw_step.is_finite() {
                                x_lo + (k as f64) * raw_step
                            } else {
                                let frac = (k as f64) / (n_steps as f64);
                                (1.0 - frac) * x_lo + frac * x_hi
                            };
                            let curr_f = self.eval(curr_x) - y_target;
                            if curr_f.is_finite() && curr_f.abs() <= res_tol {
                                roots.push(curr_x);
                            } else if prev_f.is_finite()
                                && curr_f.is_finite()
                                && prev_f.abs() > res_tol
                                && (prev_f > 0.0) != (curr_f > 0.0)
                                && let Ok(r) = brent_root(
                                    |x| self.eval(x) - y_target,
                                    prev_x,
                                    curr_x,
                                    RootOptions { rel_tol: 4.0 * f64::EPSILON, abs_tol: 1e-13 * safe_x_scale(prev_x, curr_x), max_iters: 100 },
                                )
                            {
                                roots.push(r);
                            }
                            prev_x = curr_x;
                            prev_f = curr_f;
                        }
                    }
                }
            }
        }

        roots.retain(|r| r.is_finite() && *r >= x_lo - dedup_tol && *r <= x_hi + dedup_tol);
        roots.sort_by(f64::total_cmp);
        let mut deduped: Vec<f64> = Vec::with_capacity(roots.len());
        for r in roots {
            if deduped.last().is_none_or(|&prev| (r - prev).abs() > dedup_tol) {
                deduped.push(r.clamp_or_lo(x_lo, x_hi));
            }
        }
        deduped
    }
}

fn eval_piecewise_linear(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    let n = xs.len();
    if n < 2 {
        return ys.first().copied().unwrap_or(f64::NAN);
    }
    if let (&[x0, x1, ..], &[y0, y1, ..]) = (xs, ys)
        && x <= x0
    {
        let slope = (y1 - y0) / (x1 - x0);
        return y0 + slope * (x - x0);
    }
    if let (&[.., x_prev, x_last], &[.., y_prev, y_last]) = (xs, ys)
        && x >= x_last
    {
        let slope = (y_last - y_prev) / (x_last - x_prev);
        return y_last + slope * (x - x_last);
    }
    let idx = xs.partition_point(|&xk| xk < x).saturating_sub(1).min(n - 2);
    let (Some(&x0), Some(&x1), Some(&y0), Some(&y1)) = (xs.get(idx), xs.get(idx + 1), ys.get(idx), ys.get(idx + 1)) else {
        return f64::NAN;
    };
    let t = (x - x0) / (x1 - x0);
    y0 + t * (y1 - y0)
}

fn solve_linear_tail_root(
    (x_anchor, y_anchor): (f64, f64),
    slope: f64,
    y_target: f64,
    (seg_lo, seg_hi): (f64, f64),
    x_scale: f64,
    out: &mut Vec<f64>,
) {
    if !y_anchor.is_finite() || !slope.is_finite() || seg_hi < seg_lo {
        return;
    }
    let y_lo = y_anchor + slope * (seg_lo - x_anchor);
    let y_hi = y_anchor + slope * (seg_hi - x_anchor);
    let y_scale =
        y_anchor.abs().max(y_target.abs()).max(if y_lo.is_finite() { y_lo.abs() } else { 0.0 }).max(if y_hi.is_finite() { y_hi.abs() } else { 0.0 });
    let res_tol = 1e-12 * y_scale;
    if slope == 0.0 {
        if (y_anchor - y_target).abs() <= res_tol {
            out.push(seg_lo);
        }
        return;
    }
    let xr = x_anchor + (y_target - y_anchor) / slope;
    let tail_tol = (1e-12 * (seg_hi - seg_lo).abs()).max(16.0 * f64::EPSILON * x_scale);
    if xr.is_finite() && xr >= seg_lo - tail_tol && xr <= seg_hi + tail_tol {
        out.push(xr.clamp_or_lo(seg_lo, seg_hi));
    }
}

fn solve_piecewise_linear_roots(xs: &[f64], ys: &[f64], y_target: f64, x_lo: f64, x_hi: f64, x_scale: f64, out: &mut Vec<f64>) {
    if xs.len() < 2 {
        return;
    }
    if let (&[x0, x1, ..], &[y0, y1, ..]) = (xs, ys)
        && x_lo < x0
        && x1 > x0
    {
        let left_slope = (y1 - y0) / (x1 - x0);
        solve_linear_tail_root((x0, y0), left_slope, y_target, (x_lo, x_hi.min(x0)), x_scale, out);
    }
    for (xw, yw) in xs.windows(2).zip(ys.windows(2)) {
        let (&[xa, xb], &[y_a0, y_b0]) = (xw, yw) else { continue };
        let seg_lo = xa.max(x_lo);
        let seg_hi = xb.min(x_hi);
        if seg_hi < seg_lo || xb <= xa {
            continue;
        }
        let dx = xb - xa;
        let val_a = if seg_lo == xa { y_a0 } else { y_a0 + ((seg_lo - xa) / dx) * (y_b0 - y_a0) };
        let val_b = if seg_hi == xb { y_b0 } else { y_a0 + ((seg_hi - xa) / dx) * (y_b0 - y_a0) };
        let y_scale = val_a.abs().max(val_b.abs()).max(y_target.abs());
        let res_tol = 1e-12 * y_scale;
        let ya = val_a - y_target;
        let yb = val_b - y_target;
        if ya.abs() <= res_tol {
            out.push(seg_lo);
        }
        if yb.abs() <= res_tol {
            out.push(seg_hi);
        }
        if ya.abs() > res_tol && yb.abs() > res_tol && (ya > 0.0) != (yb > 0.0) {
            let m = ya.abs().max(yb.abs());
            let sa = ya / m;
            let sb = yb / m;
            let frac = (-sa / (sb - sa)).clamp_or_lo(0.0, 1.0);
            let xr = if (seg_hi - seg_lo).is_finite() { seg_lo + frac * (seg_hi - seg_lo) } else { (1.0 - frac) * seg_lo + frac * seg_hi };
            if xr.is_finite() {
                out.push(xr);
            }
        }
    }
    if let (&[.., x_prev, x_last], &[.., y_prev, y_last]) = (xs, ys)
        && x_hi > x_last
        && x_last > x_prev
    {
        let right_slope = (y_last - y_prev) / (x_last - x_prev);
        solve_linear_tail_root((x_last, y_last), right_slope, y_target, (x_lo.max(x_last), x_hi), x_scale, out);
    }
}

/// Find all real roots of `piece.eval(x) == y_target` in `[seg_lo, seg_hi]` by partitioning at
/// the exact roots of `piece.deriv(x) == 0` in dimensionless normalized coordinates `t = (x - x0) / h`.
fn solve_cubic_piece_roots(piece: &CubicPiece, y_target: f64, seg_lo: f64, seg_hi: f64, out: &mut Vec<f64>) {
    let h = piece.x1 - piece.x0;
    if !h.is_finite() || h <= 0.0 {
        return;
    }
    let mut breaks = Vec::with_capacity(4);
    breaks.push(seg_lo);

    // Transform P(x) = a + b*u + c*u^2 + d*u^3 to dimensionless t = u / h in [0, 1]:
    // P'(t) = 3*(d*h^3)*t^2 + 2*(c*h^2)*t + (b*h) = qa*t^2 + qb*t + qc (all in Y units).
    let qa_raw = 3.0 * piece.d * h * h * h;
    let qb_raw = 2.0 * piece.c * h * h;
    let qc_raw = piece.b * h;
    let deriv_scale = qa_raw.abs().max(qb_raw.abs()).max(qc_raw.abs());
    let x_eps = 1e-12 * h;
    if deriv_scale > 0.0 && deriv_scale.is_finite() {
        let qa = qa_raw / deriv_scale;
        let qb = qb_raw / deriv_scale;
        let qc = qc_raw / deriv_scale;
        if qa.abs() > 1e-12 {
            let disc = qb * qb - 4.0 * qa * qc;
            if disc >= 0.0 {
                let sqrt_d = disc.sqrt();
                let sign = if qb >= 0.0 { 1.0 } else { -1.0 };
                let q = -0.5 * (qb + sign * sqrt_d);
                let (t1, t2) = if q != 0.0 { (q / qa, qc / q) } else { (0.0, 0.0) };
                let x1 = piece.x0 + t1 * h;
                let x2 = piece.x0 + t2 * h;
                if x1.is_finite() && x1 > seg_lo && x1 < seg_hi {
                    breaks.push(x1);
                }
                if x2.is_finite() && x2 > seg_lo && x2 < seg_hi && (x2 - x1).abs() > x_eps {
                    breaks.push(x2);
                }
            }
        } else if qb.abs() > 1e-12 {
            let t1 = -qc / qb;
            let x1 = piece.x0 + t1 * h;
            if x1.is_finite() && x1 > seg_lo && x1 < seg_hi {
                breaks.push(x1);
            }
        }
    }
    breaks.push(seg_hi);
    breaks.sort_by(f64::total_cmp);

    let piece_y_scale = piece.a.abs().max(piece.eval(piece.x1).abs()).max(y_target.abs());
    for pair in breaks.windows(2) {
        let &[a, b] = pair else { continue };
        let ya = piece.eval(a);
        let yb = piece.eval(b);
        let local_y_scale = piece_y_scale.max(ya.abs()).max(yb.abs());
        let res_tol = 1e-12 * local_y_scale;
        let fa = ya - y_target;
        let fb = yb - y_target;
        let a_hit = fa.is_finite() && fa.abs() <= res_tol;
        let b_hit = fb.is_finite() && fb.abs() <= res_tol;
        if a_hit {
            out.push(a);
        }
        if b_hit {
            out.push(b);
        }
        if !a_hit
            && !b_hit
            && fa.is_finite()
            && fb.is_finite()
            && (fa > 0.0) != (fb > 0.0)
            && let Ok(r) = brent_root(
                |x| piece.eval(x) - y_target,
                a,
                b,
                RootOptions { rel_tol: 4.0 * f64::EPSILON, abs_tol: 1e-13 * safe_x_scale(a, b), max_iters: 100 },
            )
        {
            out.push(r);
        }
    }
}

fn safe_x_scale(a: f64, b: f64) -> f64 {
    let diff = (b - a).abs();
    let span = if diff.is_finite() { diff } else { (0.5 * b - 0.5 * a).abs() };
    span.max(a.abs()).max(b.abs())
}

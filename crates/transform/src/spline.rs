//! Model-free XY curve fitting: Natural Cubic Spline, Akima Subspline, Reinsch Smoothing Spline,
//! Cleveland LOWESS, dense data-space Point-to-Point resampling, and nonparametric standard-curve
//! unknown interpolation (`docs/implementation/curve-fitting-implementation.md` §6.1).
//!
//! References:
//! - de Boor, C. (1978). *A Practical Guide to Splines*. Applied Mathematical Sciences, Vol. 27,
//!   Springer-Verlag. `doi:10.1007/978-1-4612-6333-3`.
//! - Akima, H. (1970). A new method of interpolation and smooth curve fitting based on local
//!   procedures. *Journal of the ACM*, 17(4), 589-602. `doi:10.1145/321607.321609`.
//! - Reinsch, C. H. (1967). Smoothing by spline functions. *Numerische Mathematik*, 10(3),
//!   177-183. `doi:10.1007/bf02162161`.
//! - Hutchinson, M. F., & de Hoog, F. R. (1985). Smoothing noisy data with spline functions.
//!   *Numerische Mathematik*, 47(1), 99-106. `doi:10.1007/bf01389878`.
//! - Cleveland, W. S. (1979). Robust locally weighted regression and smoothing scatterplots.
//!   *Journal of the American Statistical Association*, 74(368), 829-836.
//!   `doi:10.1080/01621459.1979.10481038`.
//! - Brent, R. P. (1973). *Algorithms for Minimization without Derivatives*. Prentice-Hall.

use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    AnalysisSpec, Cell, ChecklistItem, ChecklistStatus, CurveSamplePoint, DataSheet, FittedCurveOverlay, ResultCell, ResultScalarEntry, ResultSheet,
    ResultStatus, ResultTab, ResultTabKind, SplineLowessMethod, SplineLowessSpec, TableArchetype, XColumnMode, XyTable,
};
use curvebook_math::SafeClamp;
use curvebook_math::roots::{RootOptions, brent_root};
use curvebook_math::sum;

use crate::error::TransformError;
use crate::sheet_helpers::check_cancelled;

const CANCEL_POLL_STRIDE: usize = 64;

/// Exact-evaluation threshold for LOWESS: series with `n <= LOWESS_EXACT_MAX_N` or
/// `n * q <= LOWESS_EXACT_WORK_LIMIT` evaluate every distinct knot directly (`delta = 0`);
/// larger series switch to Cleveland (1979) delta-anchor linear interpolation to prevent `O(N^2)` hangs.
const LOWESS_EXACT_MAX_N: usize = 200;
const LOWESS_EXACT_WORK_LIMIT: usize = 500_000;
const LOWESS_ANCHOR_TARGET: usize = 250;
/// Safe upper ceiling on `ln(lambda)` in Reinsch smoothing-spline root search (`exp(700) < f64::MAX`).
const MAX_SMOOTHING_LOG_LAMBDA: f64 = 700.0;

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

/// Complete output of [`fit_smoothing_spline`] including Reinsch smoothing diagnostics.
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

    fn precompute_lowess_inverse_grid(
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
            let step = (x_hi - x_lo) / (n_steps as f64);
            let mut pts = Vec::with_capacity(n_steps + 1);
            check_cancelled(cancelled)?;
            pts.push((x_lo, self.eval(x_lo)));
            for k in 1..=n_steps {
                if k % 32 == 0 {
                    check_cancelled(cancelled)?;
                }
                let curr_x = if k == n_steps { x_hi } else { x_lo + (k as f64) * step };
                pts.push((curr_x, self.eval(curr_x)));
            }
            pts
        };
        Ok(Some(LowessInverseGrid { model_y_scale, points }))
    }

    fn solve_inverse_with_grid(&self, y_target: f64, x_lo: f64, x_hi: f64, lowess_grid: Option<&LowessInverseGrid>) -> Vec<f64> {
        if !y_target.is_finite() || !x_lo.is_finite() || !x_hi.is_finite() || x_hi < x_lo {
            return Vec::new();
        }
        let span = (x_hi - x_lo).abs();
        let x_scale = span.max(x_lo.abs()).max(x_hi.abs());
        let dedup_tol = (1e-9 * span).max(16.0 * f64::EPSILON * x_scale);
        let mut roots = Vec::new();

        match self {
            Self::PiecewiseCubic { pieces, left_slope, right_slope, x_min, x_max } => {
                if let Some(first) = pieces.first()
                    && x_lo < *x_min
                {
                    solve_linear_tail_root(*x_min, first.a, *left_slope, y_target, x_lo, x_hi.min(*x_min), x_scale, &mut roots);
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
                    solve_linear_tail_root(*x_max, last.eval(*x_max), *right_slope, y_target, x_lo.max(*x_max), x_hi, x_scale, &mut roots);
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
                                    RootOptions {
                                        rel_tol: 4.0 * f64::EPSILON,
                                        abs_tol: 1e-13 * (curr_x - prev_x).abs().max(prev_x.abs().max(curr_x.abs())),
                                        max_iters: 100,
                                    },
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
                        let step = (x_hi - x_lo) / (n_steps as f64);
                        let mut prev_x = x_lo;
                        let mut prev_f = self.eval(prev_x) - y_target;
                        if prev_f.is_finite() && prev_f.abs() <= res_tol {
                            roots.push(prev_x);
                        }
                        for k in 1..=n_steps {
                            let curr_x = if k == n_steps { x_hi } else { x_lo + (k as f64) * step };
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
                                    RootOptions {
                                        rel_tol: 4.0 * f64::EPSILON,
                                        abs_tol: 1e-13 * (curr_x - prev_x).abs().max(prev_x.abs().max(curr_x.abs())),
                                        max_iters: 100,
                                    },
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

/// Fit a natural cubic spline (`S''(x_0) = S''(x_{m-1}) = 0`; de Boor 1978) through sorted distinct `(x_g, y_bar_g)` knots.
pub fn fit_natural_cubic_spline(points: &[(f64, f64)]) -> Result<FittedCurveModel, TransformError> {
    let knots = collapse_distinct_knots(points)?;
    if knots.len() < 2 {
        return Err(TransformError::InvalidInput { message: String::from("natural cubic spline requires at least 2 distinct finite X values") });
    }
    let xs: Vec<f64> = knots.iter().map(|k| k.0).collect();
    let ys: Vec<f64> = knots.iter().map(|k| k.1).collect();
    build_natural_cubic_from_knots(&xs, &ys)
}

/// Fit an Akima subspline (`C^1` piecewise cubic with 5-point secant slope weighting; Akima 1970) through sorted distinct `(x_g, y_bar_g)` knots.
pub fn fit_akima_subspline(points: &[(f64, f64)]) -> Result<FittedCurveModel, TransformError> {
    let knots = collapse_distinct_knots(points)?;
    let m = knots.len();
    if m < 2 {
        return Err(TransformError::InvalidInput { message: String::from("Akima subspline requires at least 2 distinct finite X values") });
    }
    let xs: Vec<f64> = knots.iter().map(|k| k.0).collect();
    let ys: Vec<f64> = knots.iter().map(|k| k.1).collect();
    if let (&[x0, x1], &[y0, y1]) = (xs.as_slice(), ys.as_slice()) {
        return build_linear_cubic_piece(x0, y0, x1, y1);
    }

    let n_seg = m - 1;
    let mut sec = vec![0.0_f64; n_seg + 4];
    for ((xw, yw), sec_slot) in xs.windows(2).zip(ys.windows(2)).zip(sec.iter_mut().skip(2)) {
        let (&[x0, x1], &[y0, y1]) = (xw, yw) else { continue };
        let h = x1 - x0;
        if !h.is_finite() || h <= 0.0 {
            return Err(TransformError::InvalidInput { message: String::from("Akima knots must be strictly increasing with finite spacing") });
        }
        let s = (y1 - y0) / h;
        if !s.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("Akima secant slope overflowed to non-finite value") });
        }
        *sec_slot = s;
    }
    // Boundary chord extensions per Akima (1970) Eq. (5)-(6).
    if let [s0, s1, s2, s3, ..] = sec.as_mut_slice() {
        *s1 = 2.0 * *s2 - *s3;
        *s0 = 2.0 * *s1 - *s2;
    }
    if let [.., sm2, sm1, sp1, sp2] = sec.as_mut_slice() {
        *sp1 = 2.0 * *sm1 - *sm2;
        *sp2 = 2.0 * *sp1 - *sm1;
    }
    if sec.iter().any(|v| !v.is_finite()) {
        return Err(TransformError::InvalidInput { message: String::from("Akima boundary secant extension overflowed to non-finite value") });
    }

    let mut slopes = Vec::with_capacity(m);
    for w in sec.windows(4) {
        let &[d_m2, d_m1, d_0, d_p1] = w else { continue };
        let w1 = (d_p1 - d_0).abs();
        let w2 = (d_m1 - d_m2).abs();
        let denom = w1 + w2;
        let slope = if denom > 0.0 && denom.is_finite() {
            (w1 / denom) * d_m1 + (w2 / denom) * d_0
        } else if !denom.is_finite() {
            let scale = w1.max(w2);
            if scale.is_finite() && scale > 0.0 {
                let s1 = w1 / scale;
                let s2 = w2 / scale;
                let s_den = s1 + s2;
                (s1 / s_den) * d_m1 + (s2 / s_den) * d_0
            } else {
                0.5 * d_m1 + 0.5 * d_0
            }
        } else {
            0.5 * d_m1 + 0.5 * d_0
        };
        slopes.push(slope);
    }

    let mut pieces = Vec::with_capacity(n_seg);
    for (((xw, &y0), &delta), sw) in xs.windows(2).zip(ys.iter()).zip(sec.iter().skip(2)).zip(slopes.windows(2)) {
        let (&[x0, x1], &[t0, t1]) = (xw, sw) else { continue };
        let h = x1 - x0;
        let c = (3.0 * delta - 2.0 * t0 - t1) / h;
        let d = ((t0 + t1 - 2.0 * delta) / h) / h;
        pieces.push(CubicPiece { x0, x1, a: y0, b: t0, c, d });
    }
    let left_slope = slopes.first().copied().unwrap_or(0.0);
    let right_slope = slopes.last().copied().unwrap_or(0.0);
    let x_min = xs.first().copied().unwrap_or(0.0);
    let x_max = xs.last().copied().unwrap_or(x_min);
    validate_piecewise_cubic(pieces, left_slope, right_slope, x_min, x_max)
}

/// Fit a Reinsch (1967) penalized cubic smoothing spline minimizing
/// `sum_g w_g (y_bar_g - S(x_g))^2 + lambda * integral [S''(x)]^2 dx`
/// parameterized by target effective degrees of freedom `df = tr(S_lambda)` in `[2, G]`
/// (using Hutchinson & de Hoog 1985 `O(G)` banded Takahashi trace recursion).
pub fn fit_smoothing_spline(points: &[(f64, f64)], weights: Option<&[f64]>, target_df: Option<f64>) -> Result<SmoothingSplineFit, TransformError> {
    let knots = collapse_weighted_knots(points, weights)?;
    let m = knots.len();
    if m < 2 {
        return Err(TransformError::InvalidInput { message: String::from("smoothing spline requires at least 2 distinct finite X values") });
    }
    let xs: Vec<f64> = knots.iter().map(|k| k.0).collect();
    let ys: Vec<f64> = knots.iter().map(|k| k.1).collect();
    let ws: Vec<f64> = knots.iter().map(|k| k.2).collect();

    if let (&[x0, x1], &[y0, y1]) = (xs.as_slice(), ys.as_slice()) {
        let model = build_linear_cubic_piece(x0, y0, x1, y1)?;
        return Ok(SmoothingSplineFit { model, effective_df: 2.0, lambda: 0.0, weighted_rss: 0.0 });
    }

    let m_f = m as f64;
    let df_goal = match target_df {
        Some(df) => {
            if !df.is_finite() || df < 2.0 {
                return Err(TransformError::InvalidSpec { message: format!("smoothing spline df must be finite and >= 2, got {df}") });
            }
            df.min(m_f)
        }
        None => (0.5 * m_f).clamp_or_lo(2.0, m_f.min(10.0)),
    };

    if df_goal >= m_f - 1e-9 {
        let model = build_natural_cubic_from_knots(&xs, &ys)?;
        return Ok(SmoothingSplineFit { model, effective_df: m_f, lambda: 0.0, weighted_rss: 0.0 });
    }
    if df_goal <= 2.0 + 1e-9 {
        return fit_smoothing_linear_limit(&xs, &ys, &ws);
    }

    let reinsch = ReinschSystem::build(&xs, &ys, &ws)?;
    let (lambda, achieved_df) = reinsch.solve_lambda_for_df(df_goal)?;
    if !lambda.is_finite() {
        return fit_smoothing_linear_limit(&xs, &ys, &ws);
    }
    let (g_vals, gammas) = reinsch.solve_for_lambda(lambda)?;
    let model = build_cubic_from_values_and_second_derivs(&xs, &g_vals, &gammas)?;
    let rss = weighted_rss(&ys, &g_vals, &ws);
    Ok(SmoothingSplineFit { model, effective_df: achieved_df, lambda, weighted_rss: rss })
}

fn fit_smoothing_linear_limit(xs: &[f64], ys: &[f64], ws: &[f64]) -> Result<SmoothingSplineFit, TransformError> {
    let (intercept, slope) = weighted_ols_line(xs, ys, ws)?;
    let fitted: Vec<f64> = xs.iter().map(|&x| intercept + slope * x).collect();
    if fitted.iter().any(|v| !v.is_finite()) {
        return Err(TransformError::InvalidInput { message: String::from("smoothing spline linear limit overflowed to non-finite values") });
    }
    let rss = weighted_rss(ys, &fitted, ws);
    let (Some(&x0), Some(&xn), Some(&f0), Some(&fn_val)) = (xs.first(), xs.last(), fitted.first(), fitted.last()) else {
        return Err(TransformError::InvalidInput { message: String::from("smoothing spline requires at least 2 distinct finite X values") });
    };
    let model = build_linear_cubic_piece(x0, f0, xn, fn_val)?;
    Ok(SmoothingSplineFit { model, effective_df: 2.0, lambda: f64::INFINITY, weighted_rss: rss })
}

/// Fit a Cleveland (1979) LOWESS local linear smoother with tricube kernel and Tukey bisquare robustness passes.
pub fn fit_lowess_curve(points: &[(f64, f64)], fraction: f64, robustness_iters: usize) -> Result<FittedCurveModel, TransformError> {
    fit_lowess_curve_cancellable(points, fraction, robustness_iters, None)
}

fn fit_lowess_curve_cancellable(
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

/// Fit a data-space piecewise-linear curve through sorted distinct `(x_g, y_bar_g)` knots.
pub fn fit_point_to_point(points: &[(f64, f64)]) -> Result<FittedCurveModel, TransformError> {
    let knots = collapse_distinct_knots(points)?;
    if knots.len() < 2 {
        return Err(TransformError::InvalidInput { message: String::from("point-to-point curve requires at least 2 distinct finite X values") });
    }
    let xs: Vec<f64> = knots.iter().map(|k| k.0).collect();
    let ys: Vec<f64> = knots.iter().map(|k| k.1).collect();
    for (xw, yw) in xs.windows(2).zip(ys.windows(2)) {
        let (&[x0, x1], &[y0, y1]) = (xw, yw) else { continue };
        let h = x1 - x0;
        if !h.is_finite() || h <= 0.0 || !((y1 - y0) / h).is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("point-to-point curve segment slope overflowed to non-finite value") });
        }
    }
    Ok(FittedCurveModel::PiecewiseLinear { xs, ys })
}

/// Sample `segment_count` polyline vertices uniformly across `[x_min, x_max]`.
pub fn sample_curve(model: &FittedCurveModel, x_min: f64, x_max: f64, segment_count: usize) -> Result<Vec<(f64, f64)>, TransformError> {
    if !x_min.is_finite() || !x_max.is_finite() || x_max <= x_min {
        return Err(TransformError::InvalidSpec { message: format!("curve evaluation domain requires x_min < x_max, got [{x_min}, {x_max}]") });
    }
    if !(SplineLowessSpec::MIN_SEGMENTS..=SplineLowessSpec::MAX_SEGMENTS).contains(&segment_count) {
        return Err(TransformError::InvalidSpec {
            message: format!("segment_count must be in {}..={}, got {segment_count}", SplineLowessSpec::MIN_SEGMENTS, SplineLowessSpec::MAX_SEGMENTS),
        });
    }
    let mut out = Vec::with_capacity(segment_count);
    let denom = (segment_count - 1) as f64;
    for i in 0..segment_count {
        let x = if i == 0 {
            x_min
        } else if i + 1 == segment_count {
            x_max
        } else {
            x_min + (x_max - x_min) * ((i as f64) / denom)
        };
        let y = model.eval(x);
        if !y.is_finite() {
            return Err(TransformError::InvalidInput { message: format!("curve evaluation produced non-finite value at X = {x}") });
        }
        out.push((x, y));
    }
    Ok(out)
}

/// Execute a [`SplineLowessSpec`] analysis against an `XY` [`DataSheet`] and return a populated [`ResultSheet`].
pub fn execute_spline_lowess(source: &DataSheet, analysis: &AnalysisSpec, spec: &SplineLowessSpec) -> Result<ResultSheet, TransformError> {
    execute_spline_lowess_cancellable(source, analysis, spec, None)
}

/// Cooperative-cancellation variant of [`execute_spline_lowess`].
///
/// Polls `cancelled` per dataset series and inside LOWESS robustness passes/anchor loops so large
/// fits abort promptly with [`TransformError::Cancelled`].
pub fn execute_spline_lowess_cancellable(
    source: &DataSheet,
    analysis: &AnalysisSpec,
    spec: &SplineLowessSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, TransformError> {
    check_cancelled(cancelled)?;
    let TableArchetype::Xy(xy) = &source.archetype else {
        return Err(TransformError::IncompatibleTable { operation: "Fit Spline / LOWESS", kind: source.kind() });
    };
    validate_spline_spec(spec)?;

    let active_cols = crate::ops::resolve_selected_columns(xy.data_sets.len(), &analysis.selected_data_sets, &[])?;
    if active_cols.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("XY table has no datasets to fit") });
    }

    let mut sheet = ResultSheet::new(analysis.clone())?;
    sheet.status = ResultStatus::UpToDate;

    let mut summary_cols = Vec::with_capacity(active_cols.len());
    let mut series_summaries: Vec<SeriesFitSummary> = Vec::with_capacity(active_cols.len());
    let mut coord_series: Vec<(String, Vec<(f64, f64)>)> = Vec::new();
    let mut interp_rows: Vec<Vec<ResultCell>> = Vec::new();
    let mut interp_row_labels: Vec<String> = Vec::new();

    for &ds_idx in &active_cols {
        check_cancelled(cancelled)?;
        let ds_title = xy.data_sets.get(ds_idx).map_or_else(String::new, |ds| ds.title.clone());
        let extracted = extract_xy_observations_and_unknowns(xy, ds_idx)?;
        let obs = extracted.obs;
        let forward_unknowns = extracted.forward_unknowns;
        let inverse_unknowns = extracted.inverse_unknowns;
        if obs.len() < 2 {
            return Err(TransformError::InvalidInput { message: format!("dataset `{ds_title}` has fewer than 2 active finite (X, Y) observations") });
        }
        let n_obs = obs.len();
        let distinct_x = count_distinct_x(&obs);
        if distinct_x < 2 {
            return Err(TransformError::InvalidInput { message: format!("dataset `{ds_title}` requires at least 2 distinct finite X values") });
        }

        let effective_segments = if spec.method == SplineLowessMethod::Lowess {
            let min_lowess = n_obs.saturating_mul(4);
            if min_lowess > SplineLowessSpec::MAX_SEGMENTS {
                sheet.checklist.push(ChecklistItem {
                    assumption: String::from("LOWESS segment ceiling"),
                    status: ChecklistStatus::Info,
                    diagnostic_metric: Some(format!("4*N = {min_lowess}, capped at {}", SplineLowessSpec::MAX_SEGMENTS)),
                    explanation: format!(
                        "Dataset `{ds_title}` requested at least 4*N LOWESS polyline vertices; output was capped at the maximum safe limit ({}).",
                        SplineLowessSpec::MAX_SEGMENTS
                    ),
                    remediation: None,
                });
            }
            spec.segment_count.max(min_lowess).clamp_or_lo(SplineLowessSpec::MIN_SEGMENTS, SplineLowessSpec::MAX_SEGMENTS)
        } else {
            spec.segment_count.clamp_or_lo(SplineLowessSpec::MIN_SEGMENTS, SplineLowessSpec::MAX_SEGMENTS)
        };

        if spec.method == SplineLowessMethod::Lowess && n_obs < SplineLowessSpec::LOWESS_MIN_RECOMMENDED_N {
            sheet.checklist.push(ChecklistItem {
                assumption: String::from("LOWESS sample size"),
                status: ChecklistStatus::Warn,
                diagnostic_metric: Some(format!("{ds_title}: N = {n_obs} (< {})", SplineLowessSpec::LOWESS_MIN_RECOMMENDED_N)),
                explanation: format!(
                    "LOWESS local linear smoothing is recommended for at least {} observations (dataset `{ds_title}` has N = {n_obs}); consider Natural Cubic Spline, Akima Subspline, or Smoothing Spline for small samples.",
                    SplineLowessSpec::LOWESS_MIN_RECOMMENDED_N
                ),
                remediation: None,
            });
        }

        let (model, smoothing_df_opt, smoothing_lambda_opt) = fit_single_series(&obs, spec, cancelled)?;
        let (data_x_min, data_x_max) = model.domain();
        let eval_x_min = spec.plot_x_min.unwrap_or(data_x_min);
        let eval_x_max = spec.plot_x_max.unwrap_or(data_x_max);
        let sampled = sample_curve(&model, eval_x_min, eval_x_max, effective_segments)?;

        let mut rss_acc = sum::NeumaierSum::new();
        if let FittedCurveModel::Lowess { ys, fitted_y, .. } = &model
            && ys.len() == fitted_y.len()
            && ys.len() == obs.len()
        {
            for (&y, &fy) in ys.iter().zip(fitted_y.iter()) {
                let r = y - fy;
                rss_acc.add(r * r);
            }
        } else {
            for &(x, y) in &obs {
                let r = y - model.eval(x);
                rss_acc.add(r * r);
            }
        }
        let rss = rss_acc.total().max(0.0);
        let rmse = (rss / (n_obs as f64)).sqrt();

        sheet.fitted_curves.push(FittedCurveOverlay {
            data_set_index: ds_idx,
            equation_id: spec.method.equation_id().to_owned(),
            converged: true,
            ambiguous: false,
            points: sampled
                .iter()
                .map(|&(x, y)| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None })
                .collect(),
        });

        sheet.scalars.push(ResultScalarEntry { key: String::from("n_points"), data_set_index: Some(ds_idx), value: n_obs as f64, units: None });
        sheet.scalars.push(ResultScalarEntry {
            key: String::from("distinct_x"),
            data_set_index: Some(ds_idx),
            value: distinct_x as f64,
            units: None,
        });
        sheet.scalars.push(ResultScalarEntry {
            key: String::from("segments"),
            data_set_index: Some(ds_idx),
            value: effective_segments as f64,
            units: None,
        });
        sheet.scalars.push(ResultScalarEntry { key: String::from("rss"), data_set_index: Some(ds_idx), value: rss, units: None });
        sheet.scalars.push(ResultScalarEntry { key: String::from("rmse"), data_set_index: Some(ds_idx), value: rmse, units: None });
        if let Some(df) = smoothing_df_opt {
            sheet.scalars.push(ResultScalarEntry { key: String::from("effective_df"), data_set_index: Some(ds_idx), value: df, units: None });
        }
        if let Some(lam) = smoothing_lambda_opt
            && lam.is_finite()
        {
            sheet.scalars.push(ResultScalarEntry { key: String::from("smoothing_lambda"), data_set_index: Some(ds_idx), value: lam, units: None });
        }
        if spec.method == SplineLowessMethod::Lowess {
            sheet.scalars.push(ResultScalarEntry {
                key: String::from("lowess_span"),
                data_set_index: Some(ds_idx),
                value: spec.effective_lowess_fraction(),
                units: None,
            });
        }

        if spec.emit_curve_coordinates_tab {
            coord_series.push((ds_title.clone(), sampled));
        }

        if spec.interpolate_unknowns {
            append_interpolated_unknown_rows(
                &ds_title,
                &model,
                eval_x_min,
                eval_x_max,
                &forward_unknowns,
                &inverse_unknowns,
                &mut interp_row_labels,
                &mut interp_rows,
                cancelled,
            )?;
        }

        summary_cols.push(ds_title);
        series_summaries.push(SeriesFitSummary {
            n_obs,
            distinct_x,
            effective_segments,
            x_min: eval_x_min,
            x_max: eval_x_max,
            rss,
            rmse,
            effective_df: smoothing_df_opt,
            smoothing_lambda: smoothing_lambda_opt,
        });
    }

    sheet.tabs.push(build_main_summary_tab(spec, summary_cols, &series_summaries));

    if spec.emit_curve_coordinates_tab && !coord_series.is_empty() {
        sheet.tabs.push(build_curve_coordinates_tab(&coord_series));
    }

    if spec.interpolate_unknowns {
        sheet.tabs.push(ResultTab {
            id: String::from("interpolated-unknowns"),
            title: String::from("Interpolated unknowns"),
            kind: ResultTabKind::InterpolatedUnknowns,
            column_headers: vec![
                String::from("Dataset"),
                String::from("Direction"),
                String::from("Known input"),
                String::from("Interpolated value"),
                String::from("Status"),
            ],
            row_labels: interp_row_labels,
            rows: interp_rows,
            footnotes: vec![String::from(
                "Forward interpolation evaluates S(X) for (X, blank Y) rows; inverse interpolation solves S(X) = Y across the fitted curve domain for (blank X, Y) rows.",
            )],
        });
    }

    Ok(sheet)
}

struct SeriesFitSummary {
    n_obs: usize,
    distinct_x: usize,
    effective_segments: usize,
    x_min: f64,
    x_max: f64,
    rss: f64,
    rmse: f64,
    effective_df: Option<f64>,
    smoothing_lambda: Option<f64>,
}

fn validate_spline_spec(spec: &SplineLowessSpec) -> Result<(), TransformError> {
    if !(SplineLowessSpec::MIN_SEGMENTS..=SplineLowessSpec::MAX_SEGMENTS).contains(&spec.segment_count) {
        return Err(TransformError::InvalidSpec {
            message: format!(
                "segment_count must be in {}..={}, got {}",
                SplineLowessSpec::MIN_SEGMENTS,
                SplineLowessSpec::MAX_SEGMENTS,
                spec.segment_count
            ),
        });
    }
    if let Some(knots) = spec.smoothing_knots
        && knots < 2
    {
        return Err(TransformError::InvalidSpec { message: format!("smoothing_knots must be >= 2, got {knots}") });
    }
    if let Some(df) = spec.smoothing_df
        && (!df.is_finite() || df < 2.0)
    {
        return Err(TransformError::InvalidSpec { message: format!("smoothing_df must be finite and >= 2, got {df}") });
    }
    if let Some(frac) = spec.lowess_fraction
        && (!frac.is_finite() || frac <= 0.0 || frac > 1.0)
    {
        return Err(TransformError::InvalidSpec { message: format!("lowess_fraction must be finite and in (0, 1], got {frac}") });
    }
    if spec.lowess_robustness_iters > SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS {
        return Err(TransformError::InvalidSpec {
            message: format!(
                "lowess_robustness_iters must be <= {}, got {}",
                SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS,
                spec.lowess_robustness_iters
            ),
        });
    }
    if let Some(lo) = spec.plot_x_min
        && !lo.is_finite()
    {
        return Err(TransformError::InvalidSpec { message: String::from("plot_x_min must be finite") });
    }
    if let Some(hi) = spec.plot_x_max
        && !hi.is_finite()
    {
        return Err(TransformError::InvalidSpec { message: String::from("plot_x_max must be finite") });
    }
    if let (Some(lo), Some(hi)) = (spec.plot_x_min, spec.plot_x_max)
        && hi <= lo
    {
        return Err(TransformError::InvalidSpec { message: format!("plot_x_min ({lo}) must be strictly less than plot_x_max ({hi})") });
    }
    Ok(())
}

struct ExtractedXySeries {
    obs: Vec<(f64, f64)>,
    forward_unknowns: Vec<(usize, f64)>,
    inverse_unknowns: Vec<(usize, f64)>,
}

fn x_row_is_blank_unknown(xy: &XyTable, row: usize) -> bool {
    match &xy.x_mode {
        XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => {
            xy.x_cells.get(row).is_some_and(|subs| !subs.is_empty() && subs.iter().all(|cell| !cell.excluded && cell.is_empty()))
        }
        XColumnMode::GeneratedSequence { .. } => false,
    }
}

fn y_cells_are_blank_unknown(subcells: &[Cell]) -> bool {
    !subcells.is_empty() && subcells.iter().all(|cell| !cell.excluded && cell.is_empty())
}

fn extract_xy_observations_and_unknowns(xy: &XyTable, ds_idx: usize) -> Result<ExtractedXySeries, TransformError> {
    let Some(ds) = xy.data_sets.get(ds_idx) else {
        return Err(TransformError::InvalidInput { message: format!("dataset index {ds_idx} out of bounds") });
    };
    let mut obs = Vec::new();
    let mut forward_unknowns = Vec::new();
    let mut inverse_unknowns = Vec::new();

    for row in 0..xy.row_count() {
        let x_opt = xy.x_summary_at(row)?.filter(|v| v.is_finite()).map(|x| if x == 0.0 { 0.0 } else { x });
        let x_blank = x_opt.is_none() && x_row_is_blank_unknown(xy, row);
        // Excluded or non-blank non-numeric X rows must be skipped outright rather than
        // masquerading as blank X cells queued for inverse interpolation (parity with `fit/src/types.rs`).
        if x_opt.is_none() && !x_blank {
            continue;
        }
        let subcells = ds.cells.get(row).map_or(&[][..], Vec::as_slice);

        if xy.y_subcolumn_mode.supports_parametric_moments() {
            if x_blank {
                if let Some(y) = subcells.first().and_then(Cell::active_number) {
                    inverse_unknowns.push((row, y));
                }
                continue;
            }
            let pt_opt = xy.summarized_y_point(row, ds_idx)?;
            match (x_opt, pt_opt) {
                (Some(x), Some(pt)) if pt.mean.is_finite() => obs.push((x, pt.mean)),
                (Some(x), None) if y_cells_are_blank_unknown(subcells) => forward_unknowns.push((row, x)),
                _ => {}
            }
        } else if xy.y_subcolumn_mode.is_pre_summarized() {
            match (x_opt, subcells.first().and_then(Cell::active_number)) {
                (Some(x), Some(y)) => obs.push((x, y)),
                (None, Some(y)) if x_blank => inverse_unknowns.push((row, y)),
                (Some(x), None) if y_cells_are_blank_unknown(subcells) => forward_unknowns.push((row, x)),
                _ => {}
            }
        } else {
            let y_vals: Vec<f64> = subcells.iter().filter_map(Cell::active_number).collect();
            match (x_opt, y_vals.is_empty()) {
                (Some(x), false) => {
                    for y in y_vals {
                        obs.push((x, y));
                    }
                }
                (Some(x), true) if y_cells_are_blank_unknown(subcells) => {
                    forward_unknowns.push((row, x));
                }
                (None, false) if x_blank => {
                    let y_mean = sum::mean(&y_vals)?;
                    inverse_unknowns.push((row, y_mean));
                }
                _ => {}
            }
        }
    }
    Ok(ExtractedXySeries { obs, forward_unknowns, inverse_unknowns })
}

fn fit_single_series(
    obs: &[(f64, f64)],
    spec: &SplineLowessSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<(FittedCurveModel, Option<f64>, Option<f64>), TransformError> {
    check_cancelled(cancelled)?;
    match spec.method {
        SplineLowessMethod::NaturalCubicSpline => Ok((fit_natural_cubic_spline(obs)?, None, None)),
        SplineLowessMethod::AkimaSubspline => Ok((fit_akima_subspline(obs)?, None, None)),
        SplineLowessMethod::SmoothingSpline => {
            let target_df = spec.smoothing_df.or_else(|| spec.smoothing_knots.map(|k| k as f64));
            let fit = fit_smoothing_spline(obs, None, target_df)?;
            Ok((fit.model, Some(fit.effective_df), Some(fit.lambda)))
        }
        SplineLowessMethod::Lowess => {
            let frac = spec.effective_lowess_fraction();
            let model = fit_lowess_curve_cancellable(obs, frac, spec.lowess_robustness_iters, cancelled)?;
            Ok((model, None, None))
        }
        SplineLowessMethod::PointToPoint => Ok((fit_point_to_point(obs)?, None, None)),
    }
}

fn build_main_summary_tab(spec: &SplineLowessSpec, col_headers: Vec<String>, summaries: &[SeriesFitSummary]) -> ResultTab {
    let mut row_labels = vec![
        String::from("Method"),
        String::from("Active observations (N)"),
        String::from("Distinct X knots (G)"),
        String::from("Polyline vertices"),
        String::from("Domain X min"),
        String::from("Domain X max"),
        String::from("Residual sum of squares (RSS)"),
        String::from("Root mean square error (RMSE)"),
    ];
    let mut rows: Vec<Vec<ResultCell>> = vec![
        summaries.iter().map(|_| ResultCell::Text(spec.method.label().to_owned())).collect(),
        summaries.iter().map(|s| num_cell(s.n_obs as f64)).collect(),
        summaries.iter().map(|s| num_cell(s.distinct_x as f64)).collect(),
        summaries.iter().map(|s| num_cell(s.effective_segments as f64)).collect(),
        summaries.iter().map(|s| num_cell(s.x_min)).collect(),
        summaries.iter().map(|s| num_cell(s.x_max)).collect(),
        summaries.iter().map(|s| num_cell(s.rss)).collect(),
        summaries.iter().map(|s| num_cell(s.rmse)).collect(),
    ];

    match spec.method {
        SplineLowessMethod::SmoothingSpline => {
            row_labels.push(String::from("Effective degrees of freedom (df)"));
            rows.push(summaries.iter().map(|s| s.effective_df.map_or(ResultCell::Empty, num_cell)).collect());
            row_labels.push(String::from("Smoothing penalty (lambda)"));
            rows.push(
                summaries
                    .iter()
                    .map(|s| match s.smoothing_lambda {
                        Some(v) if v.is_finite() => num_cell(v),
                        Some(_) => ResultCell::Text(String::from("Infinity (linear limit)")),
                        None => ResultCell::Empty,
                    })
                    .collect(),
            );
        }
        SplineLowessMethod::Lowess => {
            let span = spec.effective_lowess_fraction();
            row_labels.push(String::from("LOWESS span fraction (f)"));
            rows.push(summaries.iter().map(|_| num_cell(span)).collect());
            row_labels.push(String::from("Bisquare robustness passes"));
            rows.push(summaries.iter().map(|_| num_cell(spec.lowess_robustness_iters as f64)).collect());
        }
        SplineLowessMethod::NaturalCubicSpline | SplineLowessMethod::AkimaSubspline | SplineLowessMethod::PointToPoint => {}
    }

    let footnote = match spec.method {
        SplineLowessMethod::NaturalCubicSpline => {
            "Natural cubic spline (de Boor 1978): C^2 piecewise cubic through distinct sorted (X, mean Y) knots with S''(X_min) = S''(X_max) = 0."
        }
        SplineLowessMethod::AkimaSubspline => {
            "Akima subspline (Akima 1970): C^1 piecewise cubic using five-point secant slope weights to suppress oscillation near sharp transitions."
        }
        SplineLowessMethod::SmoothingSpline => {
            "Penalized cubic smoothing spline (Reinsch 1967; Hutchinson & de Hoog 1985): minimizes weighted RSS + lambda * integral [S''(x)]^2 dx."
        }
        SplineLowessMethod::Lowess => {
            "LOWESS (Cleveland 1979): tricube-weighted local linear regression with Tukey bisquare robustness iterations and at least 4*N sampled vertices."
        }
        SplineLowessMethod::PointToPoint => {
            "Dense data-space point-to-point curve: piecewise linear interpolation in data space resampled onto polyline vertices (curved on log axes)."
        }
    };

    ResultTab {
        id: String::from("summary"),
        title: String::from("Spline / LOWESS summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: col_headers,
        row_labels,
        rows,
        footnotes: vec![String::from(footnote)],
    }
}

fn build_curve_coordinates_tab(series: &[(String, Vec<(f64, f64)>)]) -> ResultTab {
    let max_len = series.iter().map(|(_, pts)| pts.len()).max().unwrap_or(0);
    let mut column_headers = Vec::with_capacity(series.len() * 2);
    for (title, _) in series {
        column_headers.push(format!("X ({title})"));
        column_headers.push(format!("Y ({title})"));
    }
    let mut row_labels = Vec::with_capacity(max_len);
    let mut rows = Vec::with_capacity(max_len);
    for r in 0..max_len {
        row_labels.push(format!("{}", r + 1));
        let mut row = Vec::with_capacity(series.len() * 2);
        for (_, pts) in series {
            if let Some(&(x, y)) = pts.get(r) {
                row.push(num_cell(x));
                row.push(num_cell(y));
            } else {
                row.push(ResultCell::Empty);
                row.push(ResultCell::Empty);
            }
        }
        rows.push(row);
    }
    ResultTab {
        id: String::from("curve-coordinates"),
        title: String::from("Curve coordinates"),
        kind: ResultTabKind::CurveCoordinates,
        column_headers,
        row_labels,
        rows,
        footnotes: vec![String::from("Sampled (X, Y) coordinates along the fitted model-free curve.")],
    }
}

struct LowessInverseGrid {
    model_y_scale: f64,
    points: Vec<(f64, f64)>,
}

#[allow(clippy::too_many_arguments)]
fn append_interpolated_unknown_rows(
    ds_title: &str,
    model: &FittedCurveModel,
    x_lo: f64,
    x_hi: f64,
    forward_unknowns: &[(usize, f64)],
    inverse_unknowns: &[(usize, f64)],
    row_labels: &mut Vec<String>,
    rows: &mut Vec<Vec<ResultCell>>,
    cancelled: Option<&AtomicBool>,
) -> Result<(), TransformError> {
    for &(row_idx, x_unk) in forward_unknowns {
        check_cancelled(cancelled)?;
        row_labels.push(format!("Row {}", row_idx + 1));
        let in_domain = x_unk >= x_lo && x_unk <= x_hi;
        let y_hat = model.eval(x_unk);
        let (val_cell, status) = if in_domain && y_hat.is_finite() {
            (num_cell(y_hat), String::from("Interpolated"))
        } else if y_hat.is_finite() {
            (ResultCell::Empty, format!("Out of domain [{x_lo:.4}, {x_hi:.4}]"))
        } else {
            (ResultCell::Empty, String::from("Undefined"))
        };
        rows.push(vec![
            ResultCell::Text(ds_title.to_owned()),
            ResultCell::Text(String::from("Y from X")),
            num_cell(x_unk),
            val_cell,
            ResultCell::Text(status),
        ]);
    }

    let lowess_grid = if inverse_unknowns.is_empty() {
        None
    } else {
        model.precompute_lowess_inverse_grid(x_lo, x_hi, cancelled)?
    };

    for &(row_idx, y_unk) in inverse_unknowns {
        check_cancelled(cancelled)?;
        row_labels.push(format!("Row {}", row_idx + 1));
        let roots = model.solve_inverse_with_grid(y_unk, x_lo, x_hi, lowess_grid.as_ref());
        let (val_cell, status) = match roots.as_slice() {
            [] => (ResultCell::Empty, String::from("Out of curve range")),
            [x_sol] => (num_cell(*x_sol), String::from("Interpolated")),
            [first, rest @ ..] => {
                let all_str: Vec<String> = std::iter::once(*first).chain(rest.iter().copied()).map(|v| format!("{v:.6}")).collect();
                (num_cell(*first), format!("Multiple crossings ({}): {}", roots.len(), all_str.join(", ")))
            }
        };
        rows.push(vec![
            ResultCell::Text(ds_title.to_owned()),
            ResultCell::Text(String::from("X from Y")),
            num_cell(y_unk),
            val_cell,
            ResultCell::Text(status),
        ]);
    }
    Ok(())
}

fn num_cell(value: f64) -> ResultCell {
    ResultCell::Number { value, prefix: None, units: None }
}

// ============================================================================
// Internal Numerical Solvers
// ============================================================================

fn validate_and_sort_points(points: &[(f64, f64)]) -> Result<Vec<(f64, f64)>, TransformError> {
    let mut pts = Vec::with_capacity(points.len());
    for &(x_raw, y) in points {
        if !x_raw.is_finite() || !y.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("curve points must have finite x and y") });
        }
        let x = if x_raw == 0.0 { 0.0 } else { x_raw };
        pts.push((x, y));
    }
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(pts)
}

fn collapse_distinct_knots(points: &[(f64, f64)]) -> Result<Vec<(f64, f64)>, TransformError> {
    let sorted = validate_and_sort_points(points)?;
    let mut knots = Vec::with_capacity(sorted.len());
    let mut i = 0_usize;
    while let Some(&first_pt) = sorted.get(i) {
        let x_k = first_pt.0;
        let mut j = i + 1;
        while sorted.get(j).is_some_and(|p| p.0 == x_k) {
            j += 1;
        }
        if j - i == 1 {
            knots.push(first_pt);
        } else if let Some(slice) = sorted.get(i..j) {
            let ys: Vec<f64> = slice.iter().map(|p| p.1).collect();
            knots.push((x_k, sum::mean(&ys)?));
        }
        i = j;
    }
    Ok(knots)
}

fn collapse_weighted_knots(points: &[(f64, f64)], weights: Option<&[f64]>) -> Result<Vec<(f64, f64, f64)>, TransformError> {
    if let Some(ws) = weights
        && ws.len() != points.len()
    {
        return Err(TransformError::InvalidInput { message: format!("weights length ({}) must match points length ({})", ws.len(), points.len()) });
    }
    let mut items = Vec::with_capacity(points.len());
    for (idx, &(x_raw, y)) in points.iter().enumerate() {
        if !x_raw.is_finite() || !y.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("curve points must have finite x and y") });
        }
        let w = weights.and_then(|ws| ws.get(idx).copied()).unwrap_or(1.0);
        if !w.is_finite() || w <= 0.0 {
            return Err(TransformError::InvalidInput { message: format!("smoothing spline weight must be finite and > 0, got {w}") });
        }
        let x = if x_raw == 0.0 { 0.0 } else { x_raw };
        items.push((x, y, w));
    }
    items.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut knots = Vec::with_capacity(items.len());
    let mut i = 0_usize;
    while let Some(&first_item) = items.get(i) {
        let x_k = first_item.0;
        let mut j = i + 1;
        while items.get(j).is_some_and(|it| it.0 == x_k) {
            j += 1;
        }
        if j - i == 1 {
            knots.push(first_item);
        } else if let Some(slice) = items.get(i..j) {
            let mut w_acc = sum::NeumaierSum::new();
            let mut wy_acc = sum::NeumaierSum::new();
            for &(_, y, w) in slice {
                w_acc.add(w);
                wy_acc.add(w * y);
            }
            let w_tot = w_acc.total();
            knots.push((x_k, wy_acc.total() / w_tot, w_tot));
        }
        i = j;
    }
    Ok(knots)
}

fn count_distinct_x(obs: &[(f64, f64)]) -> usize {
    let mut xs: Vec<f64> = obs.iter().map(|&(x, _)| if x == 0.0 { 0.0 } else { x }).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    xs.len()
}

fn validate_piecewise_cubic(
    pieces: Vec<CubicPiece>,
    left_slope: f64,
    right_slope: f64,
    x_min: f64,
    x_max: f64,
) -> Result<FittedCurveModel, TransformError> {
    if !left_slope.is_finite() || !right_slope.is_finite() || !x_min.is_finite() || !x_max.is_finite() {
        return Err(TransformError::InvalidInput { message: String::from("spline boundary parameters overflowed to non-finite values") });
    }
    for p in &pieces {
        if !p.x0.is_finite() || !p.x1.is_finite() || !p.a.is_finite() || !p.b.is_finite() || !p.c.is_finite() || !p.d.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("spline polynomial coefficients overflowed to non-finite values") });
        }
    }
    Ok(FittedCurveModel::PiecewiseCubic { pieces, left_slope, right_slope, x_min, x_max })
}

fn build_linear_cubic_piece(x0: f64, y0: f64, x1: f64, y1: f64) -> Result<FittedCurveModel, TransformError> {
    let dx = x1 - x0;
    if !dx.is_finite() || dx <= 0.0 {
        return Err(TransformError::InvalidInput { message: String::from("curve requires strictly increasing X endpoints") });
    }
    let slope = (y1 - y0) / dx;
    let piece = CubicPiece { x0, x1, a: y0, b: slope, c: 0.0, d: 0.0 };
    validate_piecewise_cubic(vec![piece], slope, slope, x0, x1)
}

fn build_natural_cubic_from_knots(xs: &[f64], ys: &[f64]) -> Result<FittedCurveModel, TransformError> {
    let m = xs.len();
    if m < 2 {
        return Err(TransformError::InvalidInput { message: String::from("natural cubic spline requires at least 2 distinct knots") });
    }
    if let (&[x0, x1], &[y0, y1]) = (xs, ys) {
        return build_linear_cubic_piece(x0, y0, x1, y1);
    }
    let n_seg = m - 1;
    let mut h = Vec::with_capacity(n_seg);
    let mut delta = Vec::with_capacity(n_seg);
    for (xw, yw) in xs.windows(2).zip(ys.windows(2)) {
        let (&[x0, x1], &[y0, y1]) = (xw, yw) else { continue };
        let hi = x1 - x0;
        if !hi.is_finite() || hi <= 0.0 {
            return Err(TransformError::InvalidInput { message: String::from("spline knots must be strictly increasing") });
        }
        let d = (y1 - y0) / hi;
        if !d.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("spline secant slope overflowed to non-finite value") });
        }
        h.push(hi);
        delta.push(d);
    }

    // Solve strictly diagonally dominant tridiagonal system for interior second derivatives M_1..M_{m-2}.
    let k = m - 2;
    let mut diag = Vec::with_capacity(k);
    let mut sub = Vec::with_capacity(k.saturating_sub(1));
    let mut sup = Vec::with_capacity(k.saturating_sub(1));
    let mut rhs = Vec::with_capacity(k);
    for (j, (hw, dw)) in h.windows(2).zip(delta.windows(2)).enumerate() {
        let (&[h0, h1], &[d0, d1]) = (hw, dw) else { continue };
        diag.push(2.0 * (h0 + h1));
        rhs.push(6.0 * (d1 - d0));
        if j + 1 < k {
            sup.push(h1);
            sub.push(h1);
        }
    }
    let interior_m = solve_tridiagonal(&sub, &diag, &sup, &rhs)?;
    build_cubic_from_values_and_second_derivs(xs, ys, &interior_m)
}

fn build_cubic_from_values_and_second_derivs(xs: &[f64], vals: &[f64], interior_m: &[f64]) -> Result<FittedCurveModel, TransformError> {
    let m = xs.len();
    let n_seg = m.saturating_sub(1);
    let mut full_m = Vec::with_capacity(m);
    full_m.push(0.0);
    full_m.extend_from_slice(interior_m);
    full_m.push(0.0);

    let mut pieces = Vec::with_capacity(n_seg);
    for ((xw, vw), mw) in xs.windows(2).zip(vals.windows(2)).zip(full_m.windows(2)) {
        let (&[x0, x1], &[v0, v1], &[m0, m1]) = (xw, vw, mw) else { continue };
        let hi = x1 - x0;
        if !hi.is_finite() || hi <= 0.0 {
            return Err(TransformError::InvalidInput { message: String::from("spline knots must be strictly increasing") });
        }
        let delta = (v1 - v0) / hi;
        let b = delta - (hi / 6.0) * (2.0 * m0 + m1);
        let c = 0.5 * m0;
        let d = (m1 - m0) / (6.0 * hi);
        pieces.push(CubicPiece { x0, x1, a: v0, b, c, d });
    }
    let (Some(first_piece), Some(last_piece), Some(&x_min), Some(&x_max)) = (pieces.first(), pieces.last(), xs.first(), xs.last()) else {
        return Err(TransformError::InvalidInput { message: String::from("spline requires at least 2 distinct knots") });
    };
    let left_slope = first_piece.b;
    let right_slope = last_piece.deriv(x_max);
    validate_piecewise_cubic(pieces, left_slope, right_slope, x_min, x_max)
}

fn solve_tridiagonal(sub: &[f64], diag: &[f64], sup: &[f64], rhs: &[f64]) -> Result<Vec<f64>, TransformError> {
    let n = diag.len();
    let (Some(&d0), Some(&r0)) = (diag.first(), rhs.first()) else {
        return Ok(Vec::new());
    };
    let mut c_prime = Vec::with_capacity(n);
    let mut d_prime = Vec::with_capacity(n);

    let mut denom = d0;
    if !denom.is_finite() || denom.abs() <= f64::MIN_POSITIVE {
        return Err(TransformError::InvalidInput { message: String::from("singular tridiagonal spline system") });
    }
    let mut prev_c = if let Some(&s0) = sup.first() { s0 / denom } else { 0.0 };
    let mut prev_d = r0 / denom;
    c_prime.push(prev_c);
    d_prime.push(prev_d);

    for (idx, (&a_i, (&diag_i, &rhs_i))) in sub.iter().zip(diag.iter().skip(1).zip(rhs.iter().skip(1))).enumerate() {
        let i = idx + 1;
        denom = diag_i - a_i * prev_c;
        if !denom.is_finite() || denom.abs() <= f64::MIN_POSITIVE {
            return Err(TransformError::InvalidInput { message: String::from("singular tridiagonal spline system") });
        }
        prev_c = if let Some(&sup_i) = sup.get(i) { sup_i / denom } else { 0.0 };
        prev_d = (rhs_i - a_i * prev_d) / denom;
        c_prime.push(prev_c);
        d_prime.push(prev_d);
    }

    let mut x = vec![0.0_f64; n];
    let mut next_x = d_prime.last().copied().unwrap_or(0.0);
    if let Some(last_x) = x.last_mut() {
        *last_x = next_x;
    }
    for ((x_slot, &dp), &cp) in x.iter_mut().zip(d_prime.iter()).zip(c_prime.iter()).take(n - 1).rev() {
        next_x = dp - cp * next_x;
        *x_slot = next_x;
    }
    if x.iter().any(|v| !v.is_finite()) {
        return Err(TransformError::InvalidInput { message: String::from("tridiagonal spline solve produced non-finite values") });
    }
    Ok(x)
}

/// Precomputed Reinsch (1967) tridiagonal `R` and pentadiagonal `B = Q^T W^{-1} Q` matrices.
struct ReinschSystem {
    m: usize,
    ys: Vec<f64>,
    inv_w: Vec<f64>,
    q0: Vec<f64>,
    q1: Vec<f64>,
    q2: Vec<f64>,
    r_diag: Vec<f64>,
    r_sup1: Vec<f64>,
    b_diag: Vec<f64>,
    b_sup1: Vec<f64>,
    b_sup2: Vec<f64>,
    qt_y: Vec<f64>,
}

struct BandedLdlt {
    d: Vec<f64>,
    e: Vec<f64>,
    f: Vec<f64>,
}

impl ReinschSystem {
    fn build(xs: &[f64], ys: &[f64], ws: &[f64]) -> Result<Self, TransformError> {
        let m = xs.len();
        let k = m - 2;
        let mut h = Vec::with_capacity(m - 1);
        for xw in xs.windows(2) {
            let &[x0, x1] = xw else { continue };
            let hi = x1 - x0;
            if hi <= 0.0 {
                return Err(TransformError::InvalidInput { message: String::from("smoothing spline knots must be strictly increasing") });
            }
            h.push(hi);
        }

        let inv_w: Vec<f64> = ws.iter().map(|&w| 1.0 / w).collect();
        let mut q0 = Vec::with_capacity(k);
        let mut q1 = Vec::with_capacity(k);
        let mut q2 = Vec::with_capacity(k);
        let mut r_diag = Vec::with_capacity(k);
        let mut r_sup1 = Vec::with_capacity(k.saturating_sub(1));
        let mut qt_y = Vec::with_capacity(k);

        for (j, (hw, yw)) in h.windows(2).zip(ys.windows(3)).enumerate() {
            let (&[h0, h1], &[y0, y1, y2]) = (hw, yw) else { continue };
            let inv_h0 = 1.0 / h0;
            let inv_h1 = 1.0 / h1;
            q0.push(inv_h0);
            q1.push(-(inv_h0 + inv_h1));
            q2.push(inv_h1);
            r_diag.push((h0 + h1) / 3.0);
            if j + 1 < k {
                r_sup1.push(h1 / 6.0);
            }
            qt_y.push(inv_h0 * y0 - (inv_h0 + inv_h1) * y1 + inv_h1 * y2);
        }

        let mut b_diag = Vec::with_capacity(k);
        let mut b_sup1 = Vec::with_capacity(k.saturating_sub(1));
        let mut b_sup2 = Vec::with_capacity(k.saturating_sub(2));
        for j in 0..k {
            let (Some(&q0_j), Some(&q1_j), Some(&q2_j)) = (q0.get(j), q1.get(j), q2.get(j)) else { continue };
            let (Some(&iw0), Some(&iw1), Some(&iw2)) = (inv_w.get(j), inv_w.get(j + 1), inv_w.get(j + 2)) else { continue };
            b_diag.push(q0_j * q0_j * iw0 + q1_j * q1_j * iw1 + q2_j * q2_j * iw2);
            if let (Some(&q0_j1), Some(&q1_j1)) = (q0.get(j + 1), q1.get(j + 1)) {
                b_sup1.push(q1_j * q0_j1 * iw1 + q2_j * q1_j1 * iw2);
            }
            if let Some(&q0_j2) = q0.get(j + 2) {
                b_sup2.push(q2_j * q0_j2 * iw2);
            }
        }

        if r_diag.iter().any(|v| !v.is_finite())
            || r_sup1.iter().any(|v| !v.is_finite())
            || b_diag.iter().any(|v| !v.is_finite())
            || b_sup1.iter().any(|v| !v.is_finite())
            || b_sup2.iter().any(|v| !v.is_finite())
            || qt_y.iter().any(|v| !v.is_finite())
        {
            return Err(TransformError::InvalidInput {
                message: String::from("smoothing spline system coefficients overflowed to non-finite values"),
            });
        }

        Ok(Self { m, ys: ys.to_vec(), inv_w, q0, q1, q2, r_diag, r_sup1, b_diag, b_sup1, b_sup2, qt_y })
    }

    /// Factor `A(lambda) = R + lambda * B = L D L^T` where `L` is unit lower triangular with bandwidth 2.
    fn factor_ldlt(&self, lambda: f64) -> Result<BandedLdlt, TransformError> {
        let k = self.r_diag.len();
        let mut d = vec![0.0_f64; k];
        let mut e = vec![0.0_f64; k.saturating_sub(1)];
        let mut f = vec![0.0_f64; k.saturating_sub(2)];

        for i in 0..k {
            let a_ii = self.r_diag.get(i).copied().unwrap_or(0.0) + lambda * self.b_diag.get(i).copied().unwrap_or(0.0);
            let mut val = a_ii;
            if let Some(im1) = i.checked_sub(1)
                && let (Some(&e_prev), Some(&d_prev)) = (e.get(im1), d.get(im1))
            {
                val -= e_prev * e_prev * d_prev;
            }
            if let Some(im2) = i.checked_sub(2)
                && let (Some(&f_prev), Some(&d_prev)) = (f.get(im2), d.get(im2))
            {
                val -= f_prev * f_prev * d_prev;
            }
            if !val.is_finite() || val <= 0.0 {
                return Err(TransformError::InvalidInput { message: String::from("smoothing spline normal equations are not positive definite") });
            }
            if let Some(slot) = d.get_mut(i) {
                *slot = val;
            }

            if let (Some(&r_s1), Some(&b_s1)) = (self.r_sup1.get(i), self.b_sup1.get(i)) {
                let mut a_i1 = r_s1 + lambda * b_s1;
                if let Some(im1) = i.checked_sub(1)
                    && let (Some(&f_prev), Some(&e_prev), Some(&d_prev)) = (f.get(im1), e.get(im1), d.get(im1))
                {
                    a_i1 -= f_prev * e_prev * d_prev;
                }
                if let Some(slot) = e.get_mut(i) {
                    *slot = a_i1 / val;
                }
            }
            if let Some(&b_s2) = self.b_sup2.get(i) {
                let a_i2 = lambda * b_s2;
                if let Some(slot) = f.get_mut(i) {
                    *slot = a_i2 / val;
                }
            }
        }
        Ok(BandedLdlt { d, e, f })
    }

    /// Compute `df(lambda) = m - lambda * tr(A(lambda)^{-1} B)` in `O(m)` via Takahashi recursion
    /// (Hutchinson & de Hoog 1985).
    fn effective_df(&self, lambda: f64) -> Result<f64, TransformError> {
        let k = self.r_diag.len();
        let BandedLdlt { d, e, f } = self.factor_ldlt(lambda)?;
        let mut z0 = vec![0.0_f64; k];
        let mut z1 = vec![0.0_f64; k.saturating_sub(1)];
        let mut z2 = vec![0.0_f64; k.saturating_sub(2)];

        for i in (0..k).rev() {
            let ei = e.get(i).copied().unwrap_or(0.0);
            let fi = f.get(i).copied().unwrap_or(0.0);
            let mut val2 = 0.0;
            if i + 2 < k {
                val2 = -ei * z1.get(i + 1).copied().unwrap_or(0.0) - fi * z0.get(i + 2).copied().unwrap_or(0.0);
                if let Some(slot) = z2.get_mut(i) {
                    *slot = val2;
                }
            }
            let mut val1 = 0.0;
            if i + 1 < k {
                val1 = -ei * z0.get(i + 1).copied().unwrap_or(0.0);
                if i + 2 < k {
                    val1 -= fi * z1.get(i + 1).copied().unwrap_or(0.0);
                }
                if let Some(slot) = z1.get_mut(i) {
                    *slot = val1;
                }
            }
            let mut val0 = 1.0 / d.get(i).copied().unwrap_or(1.0);
            if i + 1 < k {
                val0 -= ei * val1;
            }
            if i + 2 < k {
                val0 -= fi * val2;
            }
            if let Some(slot) = z0.get_mut(i) {
                *slot = val0;
            }
        }

        let mut tr = sum::NeumaierSum::new();
        for (&z0_i, &b0_i) in z0.iter().zip(self.b_diag.iter()) {
            tr.add(z0_i * b0_i);
        }
        for (&z1_i, &b1_i) in z1.iter().zip(self.b_sup1.iter()) {
            tr.add(2.0 * z1_i * b1_i);
        }
        for (&z2_i, &b2_i) in z2.iter().zip(self.b_sup2.iter()) {
            tr.add(2.0 * z2_i * b2_i);
        }
        let df = (self.m as f64) - lambda * tr.total();
        Ok(df.clamp_or_lo(2.0, self.m as f64))
    }

    fn solve_lambda_for_df(&self, target_df: f64) -> Result<(f64, f64), TransformError> {
        let tr_r: f64 = self.r_diag.iter().sum();
        let tr_b: f64 = self.b_diag.iter().sum();
        let max_b = self.b_diag.iter().chain(self.b_sup1.iter()).chain(self.b_sup2.iter()).fold(0.0_f64, |m, &v| m.max(v.abs()));
        let max_log_lambda = if max_b > 0.0 && max_b.is_finite() {
            (1e290_f64 / max_b).ln().clamp_or_lo(-MAX_SMOOTHING_LOG_LAMBDA, MAX_SMOOTHING_LOG_LAMBDA)
        } else {
            MAX_SMOOTHING_LOG_LAMBDA
        };
        let min_log_lambda = -MAX_SMOOTHING_LOG_LAMBDA;

        let scale = if tr_b > 0.0 && tr_r > 0.0 && tr_r.is_finite() && tr_b.is_finite() { tr_r / tr_b } else { 1.0 };
        let log_mid = if scale.is_finite() && scale > 0.0 { scale.ln().clamp_or_lo(min_log_lambda, max_log_lambda) } else { 0.0 };

        let mut lo = log_mid;
        let mut hi = log_mid;
        let mut f_lo = self.effective_df(lo.exp())? - target_df;
        let mut f_hi = f_lo;

        let mut step = 1.0_f64;
        for _ in 0..80 {
            if f_lo < 0.0 && lo > min_log_lambda {
                lo = (lo - step).max(min_log_lambda);
                f_lo = self.effective_df(lo.exp())? - target_df;
                step *= 1.5;
            } else {
                break;
            }
        }
        step = 1.0;
        for _ in 0..80 {
            if f_hi > 0.0 && hi < max_log_lambda {
                let next_hi = (hi + step).min(max_log_lambda);
                match self.effective_df(next_hi.exp()) {
                    Ok(df_next) => {
                        hi = next_hi;
                        f_hi = df_next - target_df;
                        step *= 1.5;
                    }
                    Err(_) => {
                        // Extreme penalty conditioning reached; fall back cleanly to the linear limit.
                        return Ok((f64::INFINITY, 2.0));
                    }
                }
            } else {
                break;
            }
        }

        if f_hi > 1e-10 {
            // Even at the maximum safe finite penalty, effective df remains above target_df -> linear limit.
            return Ok((f64::INFINITY, 2.0));
        }

        if f_lo.abs() <= 1e-10 {
            let lam = lo.exp();
            return Ok((lam, target_df + f_lo));
        }
        if f_hi.abs() <= 1e-10 {
            let lam = hi.exp();
            return Ok((lam, target_df + f_hi));
        }

        for _ in 0..100 {
            let mid = 0.5 * (lo + hi);
            let f_mid = self.effective_df(mid.exp())? - target_df;
            if f_mid.abs() <= 1e-10 || (hi - lo).abs() <= 1e-12 {
                let lam = mid.exp();
                return Ok((lam, target_df + f_mid));
            }
            if f_mid > 0.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let lam = (0.5 * (lo + hi)).exp();
        let df = self.effective_df(lam)?;
        Ok((lam, df))
    }

    fn solve_for_lambda(&self, lambda: f64) -> Result<(Vec<f64>, Vec<f64>), TransformError> {
        let k = self.r_diag.len();
        let BandedLdlt { d, e, f } = self.factor_ldlt(lambda)?;

        // Forward substitution: L z = Q^T y.
        let mut z = self.qt_y.clone();
        for i in 0..k {
            let zi = z.get(i).copied().unwrap_or(0.0);
            if let (Some(&ei), Some(z_next)) = (e.get(i), z.get_mut(i + 1)) {
                *z_next -= ei * zi;
            }
            if let (Some(&fi), Some(z_next2)) = (f.get(i), z.get_mut(i + 2)) {
                *z_next2 -= fi * zi;
            }
        }
        // Diagonal scaling: D y' = z.
        for (zi, &di) in z.iter_mut().zip(d.iter()) {
            *zi /= di;
        }
        // Backward substitution: L^T gamma = y'.
        for i in (0..k).rev() {
            let mut zi = z.get(i).copied().unwrap_or(0.0);
            if let (Some(&ei), Some(&z_next)) = (e.get(i), z.get(i + 1)) {
                zi -= ei * z_next;
            }
            if let (Some(&fi), Some(&z_next2)) = (f.get(i), z.get(i + 2)) {
                zi -= fi * z_next2;
            }
            if let Some(slot) = z.get_mut(i) {
                *slot = zi;
            }
        }

        // Compute g = y - lambda * W^{-1} Q gamma.
        let mut q_gamma = vec![0.0_f64; self.m];
        for (j, ((&gj, &q0_j), (&q1_j, &q2_j))) in z.iter().zip(self.q0.iter()).zip(self.q1.iter().zip(self.q2.iter())).enumerate() {
            if let Some([qg0, qg1, qg2]) = q_gamma.get_mut(j..j + 3) {
                *qg0 += q0_j * gj;
                *qg1 += q1_j * gj;
                *qg2 += q2_j * gj;
            }
        }
        let g = self.ys.iter().zip(self.inv_w.iter()).zip(q_gamma.iter()).map(|((&yi, &iwi), &qgi)| yi - lambda * iwi * qgi).collect();
        Ok((g, z))
    }
}

fn weighted_ols_line(xs: &[f64], ys: &[f64], ws: &[f64]) -> Result<(f64, f64), TransformError> {
    let mut sw = sum::NeumaierSum::new();
    let mut swx = sum::NeumaierSum::new();
    let mut swy = sum::NeumaierSum::new();
    for ((&x, &y), &w) in xs.iter().zip(ys.iter()).zip(ws.iter()) {
        sw.add(w);
        swx.add(w * x);
        swy.add(w * y);
    }
    let w_tot = sw.total();
    let x_bar = swx.total() / w_tot;
    let y_bar = swy.total() / w_tot;
    let mut sxx = sum::NeumaierSum::new();
    let mut sxy = sum::NeumaierSum::new();
    for ((&x, &y), &w) in xs.iter().zip(ys.iter()).zip(ws.iter()) {
        let dx = x - x_bar;
        sxx.add(w * dx * dx);
        sxy.add(w * dx * (y - y_bar));
    }
    let denom = sxx.total();
    if denom <= 0.0 {
        return Err(TransformError::InvalidInput { message: String::from("zero X variance in smoothing spline linear limit") });
    }
    let slope = sxy.total() / denom;
    let intercept = y_bar - slope * x_bar;
    Ok((intercept, slope))
}

fn weighted_rss(ys: &[f64], fitted: &[f64], ws: &[f64]) -> f64 {
    let mut acc = sum::NeumaierSum::new();
    for ((&y, &f), &w) in ys.iter().zip(fitted.iter()).zip(ws.iter()) {
        let r = y - f;
        acc.add(w * r * r);
    }
    acc.total().max(0.0)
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

fn eval_sorted_linear_interp(xs: &[f64], ys: &[f64], x: f64) -> f64 {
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

fn update_bisquare_weights(ys: &[f64], fitted: &[f64], rob_weights: &mut [f64]) {
    let abs_res: Vec<f64> = ys.iter().zip(fitted.iter()).map(|(y, f)| (y - f).abs()).collect();
    if abs_res.is_empty() {
        return;
    }
    let mut sorted = abs_res.clone();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    let mad = if sorted.len().is_multiple_of(2) {
        0.5 * (sorted.get(mid - 1).copied().unwrap_or(0.0) + sorted.get(mid).copied().unwrap_or(0.0))
    } else {
        sorted.get(mid).copied().unwrap_or(0.0)
    };
    let scale = 6.0 * mad;
    if scale <= 0.0 {
        rob_weights.fill(1.0);
        return;
    }
    for (w, r) in rob_weights.iter_mut().zip(abs_res) {
        let u = r / scale;
        *w = if u < 1.0 { (1.0 - u * u).powi(2) } else { 0.0 };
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

#[allow(clippy::too_many_arguments)]
fn solve_linear_tail_root(x_anchor: f64, y_anchor: f64, slope: f64, y_target: f64, seg_lo: f64, seg_hi: f64, x_scale: f64, out: &mut Vec<f64>) {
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
        solve_linear_tail_root(x0, y0, left_slope, y_target, x_lo, x_hi.min(x0), x_scale, out);
    }
    for xw in xs.windows(2) {
        let &[xa, xb] = xw else { continue };
        let seg_lo = xa.max(x_lo);
        let seg_hi = xb.min(x_hi);
        if seg_hi < seg_lo || xb <= xa {
            continue;
        }
        let val_a = eval_piecewise_linear(xs, ys, seg_lo);
        let val_b = eval_piecewise_linear(xs, ys, seg_hi);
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
            let xr = seg_lo + frac * (seg_hi - seg_lo);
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
        solve_linear_tail_root(x_last, y_last, right_slope, y_target, x_lo.max(x_last), x_hi, x_scale, out);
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
                RootOptions { rel_tol: 4.0 * f64::EPSILON, abs_tol: 1e-13 * (b - a).abs().max(a.abs().max(b.abs())), max_iters: 100 },
            )
        {
            out.push(r);
        }
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, ResultCell, ResultTabKind, SplineLowessMethod as Method, SplineLowessSpec as Spec,
        SubcolumnMode, TableArchetype, XyTable,
    };

    use super::{
        FittedCurveModel, execute_spline_lowess, fit_akima_subspline, fit_lowess_curve, fit_natural_cubic_spline, fit_point_to_point,
        fit_smoothing_spline,
    };
    use crate::error::TransformError;
    use crate::test_helpers as th;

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
            include_str!("../tests/oracles/spline_lowess.json"),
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
}

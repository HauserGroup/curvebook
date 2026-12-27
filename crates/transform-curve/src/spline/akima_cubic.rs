//! Natural cubic spline, Akima subspline, and dense point-to-point interpolation.
//!
//! References:
//! - de Boor, C. (1978). *A Practical Guide to Splines*. Applied Mathematical Sciences, Vol. 27, Springer-Verlag. `doi:10.1007/978-1-4612-6333-3`.
//! - Akima, H. (1970). A new method of interpolation and smooth curve fitting based on local procedures. *Journal of the ACM*, 17(4), 589-602. `doi:10.1145/321607.321609`.

use curvebook_math::sum;
use curvebook_transform_core::TransformError;

use super::types::{CubicPiece, FittedCurveModel};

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

pub(super) fn validate_and_sort_points(points: &[(f64, f64)]) -> Result<Vec<(f64, f64)>, TransformError> {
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

pub(super) fn collapse_weighted_knots(points: &[(f64, f64)], weights: Option<&[f64]>) -> Result<Vec<(f64, f64, f64)>, TransformError> {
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

pub(super) fn count_distinct_x(obs: &[(f64, f64)]) -> usize {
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

pub(super) fn build_linear_cubic_piece(x0: f64, y0: f64, x1: f64, y1: f64) -> Result<FittedCurveModel, TransformError> {
    let dx = x1 - x0;
    if !dx.is_finite() || dx <= 0.0 {
        return Err(TransformError::InvalidInput { message: String::from("curve requires strictly increasing X endpoints") });
    }
    let slope = (y1 - y0) / dx;
    let piece = CubicPiece { x0, x1, a: y0, b: slope, c: 0.0, d: 0.0 };
    validate_piecewise_cubic(vec![piece], slope, slope, x0, x1)
}

pub(super) fn build_natural_cubic_from_knots(xs: &[f64], ys: &[f64]) -> Result<FittedCurveModel, TransformError> {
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
    build_cubic_from_values_and_second_derivs(xs, ys, &interior_m, 1.0)
}

pub(super) fn build_cubic_from_values_and_second_derivs(
    xs: &[f64],
    vals: &[f64],
    interior_m: &[f64],
    x_span: f64,
) -> Result<FittedCurveModel, TransformError> {
    let m = xs.len();
    let n_seg = m.saturating_sub(1);
    let mut full_m = Vec::with_capacity(m);
    full_m.push(0.0);
    full_m.extend_from_slice(interior_m);
    full_m.push(0.0);

    let mut pieces = Vec::with_capacity(n_seg);
    let mut last_right_slope = 0.0_f64;
    for ((xw, vw), mw) in xs.windows(2).zip(vals.windows(2)).zip(full_m.windows(2)) {
        let (&[x0, x1], &[v0, v1], &[m0, m1]) = (xw, vw, mw) else { continue };
        let hi = x1 - x0;
        if !hi.is_finite() || hi <= 0.0 {
            return Err(TransformError::InvalidInput { message: String::from("spline knots must be strictly increasing") });
        }
        let hu = hi / x_span;
        let delta_u = (v1 - v0) / hu;
        let b_u = delta_u - (hu / 6.0) * (2.0 * m0 + m1);
        let c_u = 0.5 * m0;
        let d_u = (m1 - m0) / (6.0 * hu);
        let b = b_u / x_span;
        let c = (c_u / x_span) / x_span;
        let d = ((d_u / x_span) / x_span) / x_span;
        last_right_slope = ((3.0 * d_u * hu + 2.0 * c_u) * hu + b_u) / x_span;
        pieces.push(CubicPiece { x0, x1, a: v0, b, c, d });
    }
    let (Some(first_piece), Some(&x_min), Some(&x_max)) = (pieces.first(), xs.first(), xs.last()) else {
        return Err(TransformError::InvalidInput { message: String::from("spline requires at least 2 distinct knots") });
    };
    let left_slope = first_piece.b;
    validate_piecewise_cubic(pieces, left_slope, last_right_slope, x_min, x_max)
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

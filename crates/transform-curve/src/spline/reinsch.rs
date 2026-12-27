use curvebook_math::SafeClamp;
use curvebook_math::sum;
use curvebook_transform_core::TransformError;

use super::akima_cubic::{
    build_cubic_from_values_and_second_derivs, build_linear_cubic_piece, build_natural_cubic_from_knots, collapse_weighted_knots,
};
use super::types::SmoothingSplineFit;

/// Safe upper ceiling on `ln(lambda)` in Reinsch smoothing-spline root search (`exp(700) < f64::MAX`).
const MAX_SMOOTHING_LOG_LAMBDA: f64 = 700.0;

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
    let (lambda_u, achieved_df) = reinsch.solve_lambda_for_df(df_goal)?;
    if !lambda_u.is_finite() {
        return fit_smoothing_linear_limit(&xs, &ys, &ws);
    }
    let (g_vals, gammas_u) = reinsch.solve_for_lambda(lambda_u)?;
    let model = build_cubic_from_values_and_second_derivs(&xs, &g_vals, &gammas_u, reinsch.x_span)?;
    let lambda = ((lambda_u * reinsch.x_span) * reinsch.x_span) * reinsch.x_span;
    let rss = weighted_rss(&ys, &g_vals, &ws);
    Ok(SmoothingSplineFit { model, effective_df: achieved_df, lambda, weighted_rss: rss })
}

fn fit_smoothing_linear_limit(xs: &[f64], ys: &[f64], ws: &[f64]) -> Result<SmoothingSplineFit, TransformError> {
    let (x_bar, y_bar, slope) = weighted_ols_line(xs, ys, ws)?;
    let fitted: Vec<f64> = xs.iter().map(|&x| y_bar + slope * (x - x_bar)).collect();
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

struct ReinschSystem {
    m: usize,
    x_span: f64,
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
        let (Some(&x_min), Some(&x_max)) = (xs.first(), xs.last()) else {
            return Err(TransformError::InvalidInput { message: String::from("smoothing spline requires at least 2 distinct finite X values") });
        };
        let x_span = x_max - x_min;
        if !x_span.is_finite() || x_span <= 0.0 {
            return Err(TransformError::InvalidInput { message: String::from("smoothing spline knots must have positive finite span") });
        }
        let mut h = Vec::with_capacity(m - 1);
        for xw in xs.windows(2) {
            let &[x0, x1] = xw else { continue };
            let hi = (x1 - x0) / x_span;
            if !hi.is_finite() || hi <= 0.0 {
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

        Ok(Self { m, x_span, ys: ys.to_vec(), inv_w, q0, q1, q2, r_diag, r_sup1, b_diag, b_sup1, b_sup2, qt_y })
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
        let mut upper_fail: Option<f64> = None;
        for _ in 0..80 {
            if f_hi > 0.0 && hi < max_log_lambda {
                let limit = upper_fail.unwrap_or(max_log_lambda);
                let next_hi = (hi + step).min(limit);
                if next_hi <= hi {
                    break;
                }
                match self.effective_df(next_hi.exp()) {
                    Ok(df_next) => {
                        lo = hi;
                        f_lo = f_hi;
                        hi = next_hi;
                        f_hi = df_next - target_df;
                        if let Some(u) = upper_fail {
                            step = 0.5 * (u - hi);
                            if step <= 1e-6 {
                                break;
                            }
                        } else {
                            step *= 1.5;
                        }
                    }
                    Err(_) => {
                        upper_fail = Some(next_hi);
                        step = 0.5 * (next_hi - hi);
                        if step <= 1e-6 {
                            break;
                        }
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

fn weighted_ols_line(xs: &[f64], ys: &[f64], ws: &[f64]) -> Result<(f64, f64, f64), TransformError> {
    let max_w = ws.iter().copied().fold(0.0_f64, f64::max);
    if !max_w.is_finite() || max_w <= 0.0 {
        return Err(TransformError::InvalidInput { message: String::from("non-positive weights in smoothing spline linear limit") });
    }
    let mut sw = sum::NeumaierSum::new();
    for &w in ws {
        sw.add(w / max_w);
    }
    let w_tot_scaled = sw.total();
    let max_x = xs.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let max_y = ys.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let x_bar = if max_x == 0.0 {
        0.0
    } else {
        let mut swx = sum::NeumaierSum::new();
        for (&x, &w) in xs.iter().zip(ws.iter()) {
            swx.add(((w / max_w) / w_tot_scaled) * (x / max_x));
        }
        max_x * swx.total()
    };
    let y_bar = if max_y == 0.0 {
        0.0
    } else {
        let mut swy = sum::NeumaierSum::new();
        for (&y, &w) in ys.iter().zip(ws.iter()) {
            swy.add(((w / max_w) / w_tot_scaled) * (y / max_y));
        }
        max_y * swy.total()
    };
    let x_scale = xs.iter().map(|&x| (x - x_bar).abs()).fold(0.0_f64, f64::max);
    if !x_scale.is_finite() || x_scale <= 0.0 {
        return Err(TransformError::InvalidInput { message: String::from("zero X variance in smoothing spline linear limit") });
    }
    let y_scale = ys.iter().map(|&y| (y - y_bar).abs()).fold(0.0_f64, f64::max);
    if !y_scale.is_finite() {
        return Err(TransformError::InvalidInput { message: String::from("non-finite Y spread in smoothing spline linear limit") });
    }
    let mut sxx = sum::NeumaierSum::new();
    let mut sxy = sum::NeumaierSum::new();
    for ((&x, &y), &w) in xs.iter().zip(ys.iter()).zip(ws.iter()) {
        let wn = (w / max_w) / w_tot_scaled;
        let u = (x - x_bar) / x_scale;
        sxx.add(wn * u * u);
        if y_scale > 0.0 {
            sxy.add(wn * u * ((y - y_bar) / y_scale));
        }
    }
    let denom = sxx.total();
    if !denom.is_finite() || denom <= 0.0 {
        return Err(TransformError::InvalidInput { message: String::from("zero X variance in smoothing spline linear limit") });
    }
    let slope = if y_scale == 0.0 { 0.0 } else { (sxy.total() / denom) * (y_scale / x_scale) };
    if !slope.is_finite() {
        return Err(TransformError::InvalidInput { message: String::from("non-finite slope in smoothing spline linear limit") });
    }
    Ok((x_bar, y_bar, slope))
}

fn weighted_rss(ys: &[f64], fitted: &[f64], ws: &[f64]) -> f64 {
    let mut acc = sum::NeumaierSum::new();
    for ((&y, &f), &w) in ys.iter().zip(fitted.iter()).zip(ws.iter()) {
        let r = y - f;
        acc.add(w * r * r);
    }
    acc.total().max(0.0)
}

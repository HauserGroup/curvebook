//! Weighted-equilibrated SVD linear algebra and robust predictor centering for GLM IRLS.
//!
//! When a predictor contains a distant observation whose fitted Fisher weight vanishes (`w_i -> 0`),
//! centering and scaling by the unweighted global mean and standard deviation collapses all active
//! bulk rows into a narrow cluster around a nonzero offset, causing catastrophic cancellation in
//! normal equations `Z^T W Z` and false rank deficiency. Centering predictors on the median/robust
//! bulk scale and dynamically re-equilibrating `W^{1/2} U` around the active weighted mean before
//! thin SVD keeps the active Fisher information well conditioned without squaring condition numbers.
//!
//! References:
//! - McCullagh, P., & Nelder, J. A. (1989). *Generalized Linear Models* (2nd ed.). Chapman & Hall.
//! - Golub, G. H., & Van Loan, C. F. (2013). *Matrix Computations* (4th ed., §5.3 & §8.6).
//!   Johns Hopkins University Press.
//! - Higham, N. J. (2002). *Accuracy and Stability of Numerical Algorithms* (2nd ed., Ch. 4 & 19).
//!   SIAM.

use curvebook_math::MathError;
use curvebook_math::linalg::{DenseMatrix, svd};
use curvebook_math::sum::{NeumaierSum, SummaryMoments, scaled_norm2, varies_only_by_rounding};
use curvebook_stats_core::error::StatsError;

/// Return an exact power-of-2 exponent `e` such that `max_abs * 2^e` lies in `[1, 2)`.
pub(crate) fn pow2_scale_exp(max_abs: f64) -> i32 {
    if !max_abs.is_finite() || max_abs <= 0.0 {
        return 0;
    }
    let bits = max_abs.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let exp = if biased == 0 {
        let norm_bits = (max_abs * f64::from_bits((1023 + 54) << 52)).to_bits();
        (((norm_bits >> 52) & 0x7ff) as i32) - 1023 - 54
    } else {
        biased - 1023
    };
    -exp
}

/// Multiply `v` by `2^exp` in safe exact steps without intermediate overflow or underflow.
pub(crate) fn scale_pow2(v: f64, mut exp: i32) -> f64 {
    let mut out = v;
    while exp > 1023 {
        out *= f64::from_bits((1023 + 1023) << 52);
        exp -= 1023;
    }
    while exp < -1022 {
        out *= f64::from_bits((1023 - 1022) << 52);
        exp += 1022;
    }
    if exp != 0 {
        out *= f64::from_bits(((1023 + exp) as u64) << 52);
    }
    out
}

/// Scale-safe Huber–White sandwich covariance returning `(cov_scaled, sd_exp)` where the true
/// covariance matrix is `(2^sd_exp)^2 * cov_scaled`, preventing underflow at `1e-170` and
/// overflow at `1e160` (White 1980; MacKinnon & White 1985).
pub(crate) fn compute_glm_sandwich_cov_scaled(
    x: &DenseMatrix,
    score_residuals: &[f64],
    bread: &DenseMatrix,
    finite_sample_scale: f64,
) -> Result<(DenseMatrix, i32), StatsError> {
    let n = x.nrows();
    let p = x.ncols();
    if score_residuals.len() != n || bread.nrows() != p || bread.ncols() != p {
        return Err(StatsError::DimensionMismatch { expected: n, actual: score_residuals.len() });
    }
    let max_u = score_residuals.iter().filter(|v| v.is_finite()).map(|v| v.abs()).fold(0.0_f64, f64::max);
    if !max_u.is_finite() || max_u == 0.0 || !finite_sample_scale.is_finite() || finite_sample_scale <= 0.0 {
        return Ok((DenseMatrix::zeros(p, p)?, 0));
    }
    let exp_u = pow2_scale_exp(max_u);
    let mut left_rows = vec![0.0_f64; n * p];
    let mut right_rows = vec![0.0_f64; n * p];
    let mut max_vw = 0.0_f64;
    for (r, &u_raw) in score_residuals.iter().enumerate() {
        if !u_raw.is_finite() || u_raw == 0.0 {
            continue;
        }
        let u_s = scale_pow2(u_raw, exp_u);
        for j in 0..p {
            let mut l_acc = NeumaierSum::new();
            let mut r_acc = NeumaierSum::new();
            for k in 0..p {
                let xrk = x.get(r, k).unwrap_or(0.0);
                l_acc.add(bread.get(j, k).unwrap_or(0.0) * xrk);
                r_acc.add(bread.get(k, j).unwrap_or(0.0) * xrk);
            }
            let lv = u_s * l_acc.total();
            let rv = u_s * r_acc.total();
            if lv.is_finite() && rv.is_finite() {
                left_rows[r * p + j] = lv;
                right_rows[r * p + j] = rv;
                max_vw = max_vw.max(lv.abs()).max(rv.abs());
            }
        }
    }
    if !max_vw.is_finite() || max_vw == 0.0 {
        return Ok((DenseMatrix::zeros(p, p)?, 0));
    }
    let exp_vw = if !(max_vw * max_vw).is_normal() { pow2_scale_exp(max_vw) } else { 0 };
    if exp_vw != 0 {
        for v in &mut left_rows {
            *v = scale_pow2(*v, exp_vw);
        }
        for v in &mut right_rows {
            *v = scale_pow2(*v, exp_vw);
        }
    }
    let mut out = vec![0.0_f64; p * p];
    for j in 0..p {
        for k in j..p {
            let mut acc_jk = NeumaierSum::new();
            let mut acc_kj = NeumaierSum::new();
            for r in 0..n {
                let base = r * p;
                acc_jk.add(left_rows[base + j] * right_rows[base + k]);
                acc_kj.add(left_rows[base + k] * right_rows[base + j]);
            }
            let val = 0.5 * finite_sample_scale * (acc_jk.total() + acc_kj.total());
            out[j * p + k] = val;
            out[k * p + j] = val;
        }
    }
    let sd_exp = -(exp_u + exp_vw);
    Ok((DenseMatrix::from_row_major(p, p, out)?, sd_exp))
}

/// Center and scale a column for profile-likelihood nuisance standardization using active IRLS
/// weights when supplied, or median/Q75 fallback on distant-X columns while preserving exact
/// mean/SD standardization on regular and tiny-scale columns.
pub(crate) fn profile_nuisance_center_scale(vals: &[f64], weights: Option<&[f64]>) -> (f64, f64) {
    let n = vals.len();
    if n == 0 {
        return (0.0, 1.0);
    }
    let nf = n as f64;
    if let Some(ws) = weights
        && ws.len() == n
    {
        let w_max = ws.iter().copied().filter(|w| w.is_finite() && *w > 0.0).fold(0.0_f64, f64::max);
        if w_max > 0.0 {
            let mut wn_acc = NeumaierSum::new();
            let mut vx_acc = NeumaierSum::new();
            for (&v, &w) in vals.iter().zip(ws.iter()) {
                if w.is_finite() && w > 0.0 {
                    let wn = w / w_max;
                    wn_acc.add(wn);
                    vx_acc.add(wn * v);
                }
            }
            let wn_sum = wn_acc.total();
            if wn_sum.is_finite() && wn_sum > 0.0 {
                let w_mean = vx_acc.total() / wn_sum;
                let max_dev =
                    vals.iter().zip(ws.iter()).filter(|(_, w)| w.is_finite() && **w > 0.0).map(|(&v, _)| (v - w_mean).abs()).fold(0.0_f64, f64::max);
                let dev_floor = 64.0 * f64::EPSILON * w_mean.abs();
                if w_mean.is_finite() {
                    if !max_dev.is_finite() || max_dev <= dev_floor {
                        return (w_mean, 1.0);
                    }
                    let mut ss = NeumaierSum::new();
                    for (&v, &w) in vals.iter().zip(ws.iter()) {
                        if w.is_finite() && w > 0.0 {
                            let d = (v - w_mean) / max_dev;
                            ss.add((w / w_max) * d * d);
                        }
                    }
                    let w_sd = max_dev * (ss.total() / wn_sum).sqrt();
                    return (w_mean, if w_sd.is_finite() && w_sd > 0.0 { w_sd } else { 1.0 });
                }
            }
        }
    }
    let mean_c = SummaryMoments::from_slice(vals).map_or(0.0, |m| m.mean);
    let max_dev = vals.iter().map(|&v| (v - mean_c).abs()).fold(0.0_f64, f64::max);
    let dev_floor = 64.0 * f64::EPSILON * mean_c.abs();
    if !max_dev.is_finite() || max_dev <= dev_floor {
        return (mean_c, 1.0);
    }
    let ss_scaled: f64 = vals
        .iter()
        .map(|&v| {
            let d = (v - mean_c) / max_dev;
            d * d
        })
        .sum();
    let sd_c = max_dev * (ss_scaled / nf).sqrt();
    let mut sorted = vals.to_vec();
    sorted.sort_by(f64::total_cmp);
    let med = if n % 2 == 1 { sorted[n / 2] } else { 0.5 * sorted[n / 2 - 1] + 0.5 * sorted[n / 2] };
    let mut abs_devs: Vec<f64> = vals.iter().map(|&v| (v - med).abs()).collect();
    abs_devs.sort_by(f64::total_cmp);
    let q75 = abs_devs[(3 * n.saturating_sub(1)) / 4];
    if q75.is_finite() && q75 > 0.0 && (sd_c > 10.0 * q75 || (mean_c - med).abs() > 10.0 * q75) {
        return (med, q75);
    }
    (mean_c, if sd_c.is_finite() && sd_c > 0.0 { sd_c } else { 1.0 })
}

/// Robustly center and scale a GLM design matrix around each predictor's median and bulk spread
/// (`75th` percentile of `|x - median|`, falling back to population SD / RMS when the upper
/// quartile deviation is zero, e.g. sparse binary indicators).
pub(super) fn standardize_glm_design_robust(x: &DenseMatrix) -> Result<(DenseMatrix, Vec<f64>, Vec<f64>, bool), StatsError> {
    let n = x.nrows();
    let p = x.ncols();
    let nf = n.max(1) as f64;
    let has_const_intercept = p > 0 && (0..n).all(|r| (x.get(r, 0).unwrap_or(0.0) - 1.0).abs() <= 1.0e-14);
    let mut centers = vec![0.0_f64; p];
    let mut scales = vec![1.0_f64; p];
    let mut zero_col = vec![false; p];
    let start = usize::from(has_const_intercept);
    let q75_idx = (3 * n.saturating_sub(1)) / 4;

    for j in start..p {
        let col: Vec<f64> = (0..n).map(|r| x.get(r, j).unwrap_or(0.0)).collect();
        if has_const_intercept {
            if varies_only_by_rounding(&col) {
                zero_col[j] = true;
                centers[j] = col.first().copied().unwrap_or(0.0);
                scales[j] = 1.0;
                continue;
            }
            let mut sorted = col.clone();
            sorted.sort_by(f64::total_cmp);
            let med = if n == 0 {
                0.0
            } else if n % 2 == 1 {
                sorted[n / 2]
            } else {
                0.5 * sorted[n / 2 - 1] + 0.5 * sorted[n / 2]
            };
            let mut devs: Vec<f64> = col.iter().map(|&v| v - med).collect();
            let all_devs_finite = devs.iter().all(|v| v.is_finite());
            let robust_scale = if all_devs_finite {
                let mut abs_devs: Vec<f64> = devs.iter().map(|v| v.abs()).collect();
                abs_devs.sort_by(f64::total_cmp);
                let q75 = abs_devs.get(q75_idx).copied().unwrap_or(0.0);
                if q75.is_finite() && q75 > 0.0 {
                    q75
                } else {
                    let rms = scaled_norm2(&devs) / nf.sqrt();
                    if rms.is_finite() && rms > 0.0 { rms } else { 1.0 }
                }
            } else {
                devs.clear();
                let mom = SummaryMoments::from_slice(&col)?;
                let sd = mom.population_sd();
                if sd.is_finite() && sd > 0.0 { sd } else { 1.0 }
            };
            centers[j] = if all_devs_finite { med } else { SummaryMoments::from_slice(&col)?.mean };
            scales[j] = robust_scale;
        } else {
            let mut abs_vals: Vec<f64> = col.iter().map(|v| v.abs()).collect();
            abs_vals.sort_by(f64::total_cmp);
            let q75 = abs_vals.get(q75_idx).copied().unwrap_or(0.0);
            scales[j] = if q75.is_finite() && q75 > 0.0 {
                q75
            } else {
                let rms = scaled_norm2(&col) / nf.sqrt();
                if rms.is_finite() && rms > 0.0 { rms } else { 1.0 }
            };
        }
    }

    let mut u_flat = Vec::with_capacity(n * p);
    for r in 0..n {
        for j in 0..p {
            let raw = x.get(r, j).unwrap_or(0.0);
            let u_rj = if has_const_intercept && j == 0 {
                1.0
            } else if zero_col[j] {
                0.0
            } else {
                let diff = raw - centers[j];
                if diff.is_finite() { diff / scales[j] } else { raw / scales[j] - centers[j] / scales[j] }
            };
            u_flat.push(u_rj);
        }
    }
    let u_mat = DenseMatrix::from_row_major(n, p, u_flat)?;
    Ok((u_mat, centers, scales, has_const_intercept))
}

struct WeightedEquilibration {
    a: DenseMatrix,
    mu: Vec<f64>,
    sigma: Vec<f64>,
    w_max: f64,
    w_sum: f64,
    sigma_0: f64,
}

fn equilibrate_weighted_design(u_mat: &DenseMatrix, weights: &[f64], has_const_intercept: bool) -> Result<Option<WeightedEquilibration>, StatsError> {
    let n = u_mat.nrows();
    let p = u_mat.ncols();
    if p == 0 || weights.len() != n {
        return Ok(None);
    }

    let mut w_max = 0.0_f64;
    for &w in weights {
        if !w.is_finite() || w < 0.0 {
            return Ok(None);
        }
        if w > w_max {
            w_max = w;
        }
    }
    if w_max <= 0.0 {
        return Ok(None);
    }

    let mut wn = Vec::with_capacity(n);
    let mut sw = Vec::with_capacity(n);
    let mut wn_sum_acc = NeumaierSum::new();
    for &w in weights {
        let w_norm = w / w_max;
        wn.push(w_norm);
        sw.push(w_norm.sqrt());
        wn_sum_acc.add(w_norm);
    }
    let w_norm_sum = wn_sum_acc.total();
    if !w_norm_sum.is_finite() || w_norm_sum <= 0.0 {
        return Ok(None);
    }
    let sigma_0 = w_norm_sum.sqrt();
    let w_sum = w_max * w_norm_sum;
    if !sigma_0.is_finite() || sigma_0 <= 0.0 || !w_sum.is_finite() || w_sum <= 0.0 {
        return Ok(None);
    }

    let mut mu = vec![0.0_f64; p];
    let mut sigma = vec![1.0_f64; p];
    let start = usize::from(has_const_intercept);
    if has_const_intercept {
        sigma[0] = sigma_0;
    }

    let mut buf = Vec::with_capacity(n);
    for j in start..p {
        if has_const_intercept {
            let mut mean_acc = NeumaierSum::new();
            for (r, &w_r) in wn.iter().enumerate() {
                if w_r > 0.0 {
                    mean_acc.add(w_r * u_mat.get(r, j).unwrap_or(0.0));
                }
            }
            let mu_j = mean_acc.total() / w_norm_sum;
            if !mu_j.is_finite() {
                return Ok(None);
            }
            mu[j] = mu_j;
        }
        buf.clear();
        for (r, &sw_r) in sw.iter().enumerate() {
            if sw_r > 0.0 {
                let d = u_mat.get(r, j).unwrap_or(0.0) - mu[j];
                buf.push(sw_r * d);
            }
        }
        let s_j = scaled_norm2(&buf);
        if !s_j.is_finite() || s_j <= 0.0 {
            return Ok(None);
        }
        sigma[j] = s_j;
    }

    let mut a_flat = vec![0.0_f64; n * p];
    for (r, &sw_r) in sw.iter().enumerate() {
        if sw_r <= 0.0 {
            continue;
        }
        if has_const_intercept {
            a_flat[r * p] = sw_r / sigma_0;
        }
        for j in start..p {
            let d = (u_mat.get(r, j).unwrap_or(0.0) - mu[j]) / sigma[j];
            a_flat[r * p + j] = sw_r * d;
        }
    }
    let a = DenseMatrix::from_row_major(n, p, a_flat)?;
    Ok(Some(WeightedEquilibration { a, mu, sigma, w_max, w_sum, sigma_0 }))
}

/// Solve the IRLS Newton system `(U^T W U) delta_u = U^T r` via active-weight column equilibration
/// and thin SVD of `W^{1/2} U_tilde`, returning `(delta_u, equilibrated_step_norm)` or `None` when
/// the active weighted Fisher information is rank-deficient.
pub(crate) fn solve_weighted_newton_step(
    u_mat: &DenseMatrix,
    resids: &[f64],
    weights: &[f64],
    has_const_intercept: bool,
) -> Result<Option<(Vec<f64>, f64)>, StatsError> {
    let p = u_mat.ncols();
    let Some(eq) = equilibrate_weighted_design(u_mat, weights, has_const_intercept)? else {
        return Ok(None);
    };
    let svd_a = svd(&eq.a)?;
    if svd_a.rank() < p {
        return Ok(None);
    }

    let start = usize::from(has_const_intercept);
    let mut g_tilde = vec![0.0_f64; p];
    if has_const_intercept {
        let mut acc = NeumaierSum::new();
        for &r_i in resids {
            if r_i != 0.0 {
                acc.add(r_i);
            }
        }
        g_tilde[0] = acc.total() / eq.sigma[0];
    }
    for j in start..p {
        let mut acc = NeumaierSum::new();
        let mu_j = eq.mu[j];
        for (r, &r_i) in resids.iter().enumerate() {
            if r_i != 0.0 {
                acc.add((u_mat.get(r, j).unwrap_or(0.0) - mu_j) * r_i);
            }
        }
        g_tilde[j] = acc.total() / eq.sigma[j];
    }
    if g_tilde.iter().any(|v| !v.is_finite()) {
        return Ok(None);
    }

    let vt_g = svd_a.v.t_matvec(&g_tilde)?;
    let mut scaled_c = vec![0.0_f64; p];
    for k in 0..p {
        let s_k = svd_a.singular_values[k];
        if !s_k.is_finite() || s_k <= 0.0 {
            return Ok(None);
        }
        let val = ((vt_g[k] / eq.w_max) / s_k) / s_k;
        if !val.is_finite() {
            return Ok(None);
        }
        scaled_c[k] = val;
    }
    let delta_tilde = svd_a.v.matvec(&scaled_c)?;
    if delta_tilde.iter().any(|v| !v.is_finite()) {
        return Ok(None);
    }

    let equil_step_norm = delta_tilde.iter().map(|v| v.abs()).fold(0.0_f64, f64::max) / eq.sigma_0;
    let mut delta_u = vec![0.0_f64; p];
    for j in start..p {
        delta_u[j] = delta_tilde[j] / eq.sigma[j];
    }
    if has_const_intercept && p > 0 {
        let mut d0 = NeumaierSum::new();
        d0.add(delta_tilde[0] / eq.sigma[0]);
        for j in 1..p {
            d0.add(-delta_u[j] * eq.mu[j]);
        }
        delta_u[0] = d0.total();
    }
    if delta_u.iter().any(|v| !v.is_finite()) {
        return Ok(None);
    }
    Ok(Some((delta_u, equil_step_norm)))
}

/// Active-weight-centered Fisher covariance `(Z_w^T W Z_w)^{-1}` together with the affine map
/// `Z_w[:, j] = (X[:, j] - means_w[j]) / scales_w[j]` back to raw predictor coordinates.
pub(super) struct WeightedFisherCov {
    pub(super) cov_z_w: DenseMatrix,
    pub(super) means_w: Vec<f64>,
    pub(super) scales_w: Vec<f64>,
    pub(super) z_w_mat: Option<DenseMatrix>,
}

pub(super) struct WeightedFisherSpec<'a> {
    pub(super) u_mat: &'a DenseMatrix,
    pub(super) weights: &'a [f64],
    pub(super) centers: &'a [f64],
    pub(super) scales: &'a [f64],
    pub(super) has_const_intercept: bool,
    pub(super) w_null: f64,
    pub(super) converged: bool,
    pub(super) need_z_w_mat: bool,
}

/// Invert the GLM Fisher information `I = X^T W X` via active-weight column equilibration and thin
/// SVD, returning covariance in the active-centered frame `(means_w, scales_w)` so back-transforming
/// to raw coordinates suffers no catastrophic cancellation even with distant predictors (`1e8+`).
///
/// For non-converged fits, enforces the `1e-8` null-information floor (`CB-1585`) so zero-count /
/// boundary separation still yields [`MathError::SingularMatrix`].
pub(super) fn invert_weighted_fisher_info(spec: &WeightedFisherSpec<'_>) -> Result<WeightedFisherCov, StatsError> {
    let WeightedFisherSpec { u_mat, weights, centers, scales, has_const_intercept, w_null, converged, need_z_w_mat } = *spec;
    let n = u_mat.nrows();
    let p = u_mat.ncols();
    let singular = |rank: usize| StatsError::Math(MathError::SingularMatrix { rank: rank.min(p.saturating_sub(1)), expected_rank: p });

    let Some(eq) = equilibrate_weighted_design(u_mat, weights, has_const_intercept)? else {
        return Err(singular(0));
    };

    let start = usize::from(has_const_intercept);
    if !converged {
        if !w_null.is_finite() || w_null <= 0.0 || eq.w_sum <= 1.0e-8 * w_null * (n as f64) {
            return Err(singular(0));
        }
        for j in start..p {
            let col: Vec<f64> = (0..n).map(|r| u_mat.get(r, j).unwrap_or(0.0)).collect();
            let null_norm = if has_const_intercept {
                let mom = SummaryMoments::from_slice(&col)?;
                let (sc, css_s) = mom.scaled_m2();
                sc * css_s.sqrt()
            } else {
                scaled_norm2(&col)
            };
            if !null_norm.is_finite() || null_norm <= 0.0 {
                return Err(singular(p.saturating_sub(1)));
            }
            let ratio = (eq.w_max / w_null) * (eq.sigma[j] / null_norm).powi(2);
            if !ratio.is_finite() || ratio <= 1.0e-8 {
                return Err(singular(p.saturating_sub(1)));
            }
        }
    }

    let svd_a = svd(&eq.a)?;
    let s_max = svd_a.singular_values.first().copied().unwrap_or(0.0);
    let s_min = svd_a.singular_values.last().copied().unwrap_or(0.0);
    if svd_a.rank() < p || !s_max.is_finite() || s_max <= 0.0 || !s_min.is_finite() || s_min <= 1.0e-10 * s_max {
        return Err(singular(svd_a.rank()));
    }

    let mut cov_flat = vec![0.0_f64; p * p];
    for i in 0..p {
        for j in i..p {
            let mut acc = NeumaierSum::new();
            for k in 0..p {
                let s_k = svd_a.singular_values[k];
                let vi = svd_a.v.get(i, k).unwrap_or(0.0) / s_k;
                let vj = svd_a.v.get(j, k).unwrap_or(0.0) / s_k;
                acc.add(vi * vj);
            }
            let val = acc.total() / eq.w_sum;
            if !val.is_finite() {
                return Err(singular(p.saturating_sub(1)));
            }
            cov_flat[i * p + j] = val;
            cov_flat[j * p + i] = val;
        }
    }
    let cov_z_w = DenseMatrix::from_row_major(p, p, cov_flat)?;

    let mut means_w = vec![0.0_f64; p];
    let mut scales_w = vec![1.0_f64; p];
    for j in start..p {
        let rel_scale = eq.sigma[j] / eq.sigma_0;
        means_w[j] = if has_const_intercept { centers[j] + scales[j] * eq.mu[j] } else { 0.0 };
        scales_w[j] = scales[j] * rel_scale;
        if !means_w[j].is_finite() || !scales_w[j].is_finite() || scales_w[j] <= 0.0 {
            return Err(singular(p.saturating_sub(1)));
        }
    }

    let z_w_mat = if need_z_w_mat {
        let mut z_flat = Vec::with_capacity(n * p);
        for r in 0..n {
            for j in 0..p {
                if has_const_intercept && j == 0 {
                    z_flat.push(1.0);
                } else {
                    let rel_scale = eq.sigma[j] / eq.sigma_0;
                    z_flat.push((u_mat.get(r, j).unwrap_or(0.0) - eq.mu[j]) / rel_scale);
                }
            }
        }
        Some(DenseMatrix::from_row_major(n, p, z_flat)?)
    } else {
        None
    };

    Ok(WeightedFisherCov { cov_z_w, means_w, scales_w, z_w_mat })
}

/// Largest linear-predictor step magnitude across rows that are not already deeply saturated in the
/// direction matching their observed outcome (returns `None` if any step is non-finite).
pub(crate) fn active_max_eta_jump(u_mat: &DenseMatrix, step: &[f64], etas: &[f64], y: &[f64], is_binary: bool) -> Option<f64> {
    let n = u_mat.nrows();
    let p = step.len();
    let mut active_max = 0.0_f64;
    for r in 0..n {
        let mut d_eta = 0.0_f64;
        for (j, &sj) in step.iter().enumerate().take(p) {
            d_eta += u_mat.get(r, j).unwrap_or(0.0) * sj;
        }
        if !d_eta.is_finite() {
            return None;
        }
        let eta_r = etas[r];
        let yr = y[r];
        let saturated_match =
            (yr == 0.0 && eta_r < -40.0 && eta_r + d_eta < -40.0) || (is_binary && yr == 1.0 && eta_r > 40.0 && eta_r + d_eta > 40.0);
        if !saturated_match {
            active_max = active_max.max(d_eta.abs());
        }
    }
    Some(active_max)
}

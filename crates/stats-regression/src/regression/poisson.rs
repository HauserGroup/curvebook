//! Multiple Poisson regression (log-link IRLS with deviance/Pearson dispersion and
//! quasi-Poisson / sandwich SE support).
//!
//! References:
//! - McCullagh, P., & Nelder, J. A. (1989). *Generalized Linear Models* (2nd ed.). Chapman & Hall.
//! - Correia, S., Guimarães, P., & Zylkin, T. (2019). Verifying the existence of maximum likelihood
//!   estimates for generalized linear models. arXiv:1903.01633.
//! - Rockafellar, R. T. (1970). *Convex Analysis* (Corollary 22.3.1, Stiemke's theorem). Princeton
//!   University Press.

use curvebook_doc::{GlmDispersionMode, RegressionCiMethod};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{chi2_sf, f_sf, norm_two_sided_isf, student_t_two_sided_isf};
use curvebook_math::linalg::{DenseMatrix, cholesky, svd};
use curvebook_math::sum::NeumaierSum;

use super::eta_step::EtaStepLimit;
use super::irls_linalg::{
    WeightedFisherSpec, active_max_eta_jump, invert_weighted_fisher_info, solve_weighted_newton_step, standardize_glm_design_robust,
};
use super::logistic::{
    build_glm_term_estimates, resolve_glm_beta_cis, se_from_standardized_cov, standardize_glm_design, transform_cov_from_standardized, uncenter_beta,
};
use super::{GlmFitOpts, MultiplePoissonResult};
use crate::glm_ext::{ProfileCiFitInput, compute_glm_sandwich_cov, profile_ci_poisson_cancellable};
use curvebook_stats_core::error::{CancellableStatsError, StatsError};
use curvebook_stats_core::primitives::regression::compute_vifs;

// ============================================================================
// Multiple Poisson Regression (Log-Link IRLS)
// ============================================================================

/// Fit count-data Multiple Poisson Regression (`y >= 0`, log link) via IRLS with backtracking
/// line search, Rate Ratios (`exp(beta)`), deviance, and Pearson dispersion check.
///
/// IRLS for the Poisson log-linear GLM (McCullagh & Nelder 1989).
pub fn multiple_poisson_regression(
    x: &DenseMatrix,
    y_counts: &[f64],
    term_names: &[String],
    compute_vif: bool,
    confidence: ConfidenceLevel,
) -> Result<MultiplePoissonResult, StatsError> {
    let bundle = multiple_poisson_regression_with_options(
        x,
        y_counts,
        term_names,
        GlmFitOpts { compute_vif, dispersion_mode: GlmDispersionMode::Canonical, ci_method: RegressionCiMethod::Wald, confidence, cancelled: None },
    )?;
    Ok(bundle.result)
}

pub(super) struct PoissonFitBundle {
    pub(super) result: MultiplePoissonResult,
    pub(super) cov_canonical: DenseMatrix,
    pub(super) cov_effective: DenseMatrix,
    pub(super) beta_cis: Vec<(f64, f64)>,
    pub(super) used_profile_ci: bool,
    pub(super) crit_val: f64,
}

pub(super) struct PoissonIrlsSolution {
    pub(super) beta_z: Vec<f64>,
    pub(super) hd_curr: f64,
    pub(super) mus: Vec<f64>,
    pub(super) etas: Vec<f64>,
    pub(super) converged: bool,
}

#[derive(Clone, Copy)]
pub(super) struct CountGlmIrlsConfig {
    pub(super) eta_err_name: &'static str,
    pub(super) algo_name: &'static str,
    pub(super) step_tol: f64,
    pub(super) check_separation: bool,
    pub(super) has_const_intercept: bool,
}

/// Check whether direction `d` (or `-d`) separates the unit rows of `a_hat` into a half-space
/// (`a_hat * d <= 0` with at least one strict inequality), certifying log-link separation.
fn is_cone_separating(a_hat: &[Vec<f64>], d: &[f64]) -> bool {
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for row in a_hat {
        let mut dot = 0.0_f64;
        for (&a, &dj) in row.iter().zip(d.iter()) {
            dot += a * dj;
        }
        if !dot.is_finite() {
            return false;
        }
        min_v = min_v.min(dot);
        max_v = max_v.max(dot);
    }
    let max_abs = min_v.abs().max(max_v.abs());
    if !max_abs.is_finite() || max_abs <= 1.0e-12 {
        return false;
    }
    let tol = 1.0e-10 * max_abs;
    (max_v <= tol && min_v < -tol) || (min_v >= -tol && max_v > tol)
}

/// Exact necessary-and-sufficient log-link separation check (Correia, Guimarães & Zylkin 2019,
/// Theorem 1; Rockafellar 1970, Corollary 22.3.1).
///
/// For a full-rank design matrix `z_mat`, the Poisson log-linear MLE fails to exist iff there
/// exists a nonzero `gamma` with `X_+ gamma = 0` and `X_0 gamma <= 0` (not all zero). Projecting
/// `X_0` onto an orthonormal basis `N` of `ker(X_+)` yields `A = X_0 N`; by Stiemke's theorem, no
/// separating `c != 0` with `A c <= 0` exists iff `0` lies in the strict interior of `cone(A^T)`.
fn poisson_has_separation(z_mat: &DenseMatrix, y_counts: &[f64]) -> Result<bool, StatsError> {
    let p = z_mat.ncols();
    if p == 0 {
        return Ok(false);
    }
    let mut pos_rows = Vec::new();
    let mut zero_indices = Vec::new();
    for (r, (row, &y)) in z_mat.as_slice().chunks_exact(p).zip(y_counts).enumerate() {
        if y > 0.0 {
            pos_rows.extend_from_slice(row);
        } else {
            zero_indices.push(r);
        }
    }
    if zero_indices.is_empty() {
        return Ok(false);
    }
    let n_pos = pos_rows.len() / p;
    if n_pos == 0 {
        return Ok(true);
    }
    // Pad with zero rows when `n_pos < p` so thin SVD produces a full `p x p` orthogonal `V`.
    let padded_rows = n_pos.max(p);
    if padded_rows > n_pos {
        pos_rows.resize(padded_rows * p, 0.0);
    }
    let svd_pos = svd(&DenseMatrix::from_row_major(padded_rows, p, pos_rows)?)?;
    let r_pos = svd_pos.rank();
    if r_pos >= p {
        return Ok(false);
    }

    let k = p - r_pos;
    // Project zero-count rows onto `N = V[:, r_pos..p]` and normalize each nonzero row to unit length.
    let mut raw_a: Vec<Vec<f64>> = Vec::with_capacity(zero_indices.len());
    let mut max_norm = 0.0_f64;
    for &r in &zero_indices {
        let mut proj = vec![0.0_f64; k];
        for (j, slot) in proj.iter_mut().enumerate() {
            let mut sum = NeumaierSum::new();
            for c in 0..p {
                sum.add(z_mat.get(r, c).unwrap_or(0.0) * svd_pos.v.get(c, r_pos + j).unwrap_or(0.0));
            }
            *slot = sum.total();
        }
        let norm = proj.iter().map(|v| v * v).sum::<f64>().sqrt();
        if norm.is_finite() && norm > max_norm {
            max_norm = norm;
        }
        raw_a.push(proj);
    }
    if !max_norm.is_finite() || max_norm <= 0.0 {
        return Ok(false);
    }
    let norm_floor = 1.0e-12 * max_norm;
    let mut a_hat: Vec<Vec<f64>> = Vec::with_capacity(raw_a.len());
    for mut row in raw_a {
        let norm = row.iter().map(|v| v * v).sum::<f64>().sqrt();
        if norm > norm_floor {
            for v in &mut row {
                *v /= norm;
            }
            a_hat.push(row);
        }
    }
    if a_hat.is_empty() {
        return Ok(false);
    }

    // 1D nullspace: `A c <= 0` has a nonzero solution iff all nonzero projections share one sign.
    if k == 1 {
        let has_pos = a_hat.iter().any(|row| row[0] > 0.0);
        let has_neg = a_hat.iter().any(|row| row[0] < 0.0);
        return Ok(!(has_pos && has_neg));
    }

    // General k >= 2: minimize `g(c) = ln(sum_i exp(a_hat_i . c))` via damped Newton's method.
    // Whenever `sqrt(m) * ||grad g(c)||_2 < 0.5 * min(p_i) * sigma_min(A_hat)`, Stiemke's theorem
    // certifies that no unit vector `u` can satisfy `A_hat u <= 0`.
    let m = a_hat.len();
    let flat_a: Vec<f64> = a_hat.iter().flat_map(|row| row.iter().copied()).collect();
    let svd_a = svd(&DenseMatrix::from_row_major(m, k, flat_a)?)?;
    let sigma_min = svd_a.singular_values.last().copied().unwrap_or(0.0);
    if !sigma_min.is_finite() || sigma_min <= 1.0e-12 {
        return Ok(true);
    }

    let eval_lse = |c: &[f64]| -> Option<(f64, Vec<f64>)> {
        let mut dots = Vec::with_capacity(m);
        let mut max_dot = f64::NEG_INFINITY;
        for row in &a_hat {
            let dot: f64 = row.iter().zip(c.iter()).map(|(&a, &cj)| a * cj).sum();
            if !dot.is_finite() {
                return None;
            }
            max_dot = max_dot.max(dot);
            dots.push(dot);
        }
        let mut w_sum = 0.0_f64;
        let mut probs = Vec::with_capacity(m);
        for &d in &dots {
            let w = (d - max_dot).exp();
            w_sum += w;
            probs.push(w);
        }
        if !w_sum.is_finite() || w_sum <= 0.0 {
            return None;
        }
        for p_i in &mut probs {
            *p_i /= w_sum;
        }
        Some((max_dot + w_sum.ln(), probs))
    };

    let mut c = vec![0.0_f64; k];
    let Some((mut g_curr, mut probs)) = eval_lse(&c) else {
        return Ok(true);
    };
    let sqrt_m = (m as f64).sqrt();
    let mut step_limit = EtaStepLimit::new(10.0);
    for _ in 0..80 {
        let mut grad = vec![0.0_f64; k];
        let mut p_min = f64::INFINITY;
        for (row, &pi) in a_hat.iter().zip(probs.iter()) {
            p_min = p_min.min(pi);
            for (g, &a) in grad.iter_mut().zip(row.iter()) {
                *g += pi * a;
            }
        }
        let grad_norm = grad.iter().map(|v| v * v).sum::<f64>().sqrt();
        if grad_norm.is_finite() && p_min > 0.0 && sqrt_m * grad_norm < 0.5 * p_min * sigma_min {
            return Ok(false);
        }
        if is_cone_separating(&a_hat, &c) {
            return Ok(true);
        }

        let mut hess_flat = vec![0.0_f64; k * k];
        for (row, &pi) in a_hat.iter().zip(probs.iter()) {
            for j in 0..k {
                let pa = pi * row[j];
                for l in j..k {
                    hess_flat[j * k + l] += pa * row[l];
                }
            }
        }
        for j in 0..k {
            for l in 0..j {
                hess_flat[j * k + l] = hess_flat[l * k + j];
            }
        }
        let neg_grad: Vec<f64> = grad.iter().map(|&v| -v).collect();
        let Ok(chol) = cholesky(&DenseMatrix::from_row_major(k, k, hess_flat)?) else {
            return Ok(true);
        };
        let Ok(step) = chol.solve(&neg_grad) else {
            return Ok(true);
        };
        if is_cone_separating(&a_hat, &step) {
            return Ok(true);
        }

        let max_jump = a_hat.iter().map(|row| row.iter().zip(step.iter()).map(|(&a, &sj)| a * sj).sum::<f64>().abs()).fold(0.0_f64, f64::max);
        if !max_jump.is_finite() || max_jump == 0.0 {
            return Ok(true);
        }
        let mut scale = step_limit.initial_scale(max_jump);
        let mut accepted = false;
        for _ in 0..24 {
            let cand: Vec<f64> = c.iter().zip(step.iter()).map(|(&cj, &sj)| cj + scale * sj).collect();
            if let Some((g_cand, p_cand)) = eval_lse(&cand)
                && g_cand <= g_curr + 1.0e-12
            {
                c = cand;
                g_curr = g_cand;
                probs = p_cand;
                accepted = true;
                step_limit.accepted(max_jump, scale);
                break;
            }
            scale *= 0.5;
        }
        if !accepted {
            break;
        }
    }
    Ok(true)
}

pub(super) fn run_count_glm_irls_loop<E, S>(
    z_mat: &DenseMatrix,
    y_counts: &[f64],
    mut beta_z: Vec<f64>,
    config: CountGlmIrlsConfig,
    eval_half_dev: E,
    score_and_weight: S,
) -> Result<PoissonIrlsSolution, StatsError>
where
    E: Fn(&[f64]) -> Option<(f64, Vec<f64>, Vec<f64>)>,
    S: Fn(f64, f64) -> (f64, f64),
{
    let CountGlmIrlsConfig { eta_err_name, algo_name, step_tol, check_separation, has_const_intercept } = config;
    let n = y_counts.len();
    let p = beta_z.len();
    let (mut hd_curr, mut mus, mut etas) = eval_half_dev(&beta_z).ok_or(StatsError::InvalidParameter { name: eta_err_name, value: beta_z[0] })?;
    let mut converged = false;
    let mut step_limit = EtaStepLimit::new(10.0);
    let mut resids = Vec::with_capacity(n);
    let mut weights = Vec::with_capacity(n);

    for _iter in 0..80 {
        resids.clear();
        weights.clear();
        for (&yr, &mr) in y_counts.iter().zip(mus.iter()) {
            let (s, w) = score_and_weight(yr, mr);
            resids.push(s);
            weights.push(w);
        }
        let Some((step, equil_step_norm)) = solve_weighted_newton_step(z_mat, &resids, &weights, has_const_intercept)? else {
            break;
        };
        let Some(active_eta_jump) = active_max_eta_jump(z_mat, &step, &etas, y_counts, false) else {
            return Err(StatsError::NotConverged { algorithm: algo_name });
        };
        let max_step = step.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
        if !active_eta_jump.is_finite() || !max_step.is_finite() {
            return Err(StatsError::NotConverged { algorithm: algo_name });
        }
        let mut scale = step_limit.initial_scale(active_eta_jump);
        let mut accepted = false;
        let hd_tol = 1.0e-10 * hd_curr.abs().max(1.0);
        for _ in 0..24 {
            let cand: Vec<f64> = (0..p).map(|j| beta_z[j] + scale * step[j]).collect();
            if let Some((hd_cand, mu_cand, eta_cand)) = eval_half_dev(&cand)
                && hd_cand <= hd_curr + hd_tol
            {
                let delta = (hd_cand - hd_curr).abs();
                beta_z = cand;
                hd_curr = hd_cand;
                mus = mu_cand;
                etas = eta_cand;
                accepted = true;
                step_limit.accepted(active_eta_jump, scale);
                let beta_scale = beta_z.iter().map(|v| v.abs()).fold(1.0_f64, f64::max);
                if delta <= hd_tol
                    && active_eta_jump * scale < step_tol
                    && (max_step * scale < step_tol * beta_scale || equil_step_norm * scale < step_tol)
                {
                    converged = true;
                }
                break;
            }
            scale *= 0.5;
        }
        if converged || !accepted {
            break;
        }
    }
    // Very small fitted means are what separation looks like, but they also occur in ordinary fits.
    if check_separation
        && (etas.iter().any(|&e| !e.is_finite() || e > 50.0) || (etas.iter().any(|&e| e < -25.0) && poisson_has_separation(z_mat, y_counts)?))
    {
        converged = false;
    }
    Ok(PoissonIrlsSolution { beta_z, hd_curr, mus, etas, converged })
}

pub(super) fn run_poisson_irls_loop(
    z_mat: &DenseMatrix,
    y_counts: &[f64],
    beta_z: Vec<f64>,
    has_const_intercept: bool,
) -> Result<PoissonIrlsSolution, StatsError> {
    let n = y_counts.len();
    let eval_poisson_half_dev = |b: &[f64]| -> Option<(f64, Vec<f64>, Vec<f64>)> {
        let mut half_dev = NeumaierSum::new();
        let mut mu_vec = Vec::with_capacity(n);
        let mut eta_vec = Vec::with_capacity(n);
        for (r, &yr) in y_counts.iter().enumerate() {
            let mut eta = 0.0_f64;
            for (c, &bc) in b.iter().enumerate() {
                eta += z_mat.get(r, c).unwrap_or(0.0) * bc;
            }
            if !eta.is_finite() || eta > 700.0 {
                return None;
            }
            let mu = eta.exp();
            if !mu.is_finite() {
                return None;
            }
            let contrib = if yr > 0.0 { yr * (yr.ln() - eta) - (yr - mu) } else { mu };
            if !contrib.is_finite() {
                return None;
            }
            half_dev.add(contrib);
            mu_vec.push(mu);
            eta_vec.push(eta);
        }
        Some((half_dev.total().max(0.0), mu_vec, eta_vec))
    };
    run_count_glm_irls_loop(
        z_mat,
        y_counts,
        beta_z,
        CountGlmIrlsConfig {
            eta_err_name: "poisson_eta",
            algo_name: "Poisson GLM IRLS",
            step_tol: 1.0e-7,
            check_separation: true,
            has_const_intercept,
        },
        eval_poisson_half_dev,
        |yr, mu| (yr - mu, if mu.is_finite() && mu > 0.0 { mu } else { 0.0 }),
    )
}

pub(super) fn multiple_poisson_regression_with_options(
    x: &DenseMatrix,
    y_counts: &[f64],
    term_names: &[String],
    opts: GlmFitOpts<'_>,
) -> Result<PoissonFitBundle, StatsError> {
    let GlmFitOpts { compute_vif, dispersion_mode, ci_method, confidence, cancelled } = opts;
    let n = x.nrows();
    let p = x.ncols();
    if y_counts.len() != n {
        return Err(StatsError::DimensionMismatch { expected: n, actual: y_counts.len() });
    }
    if term_names.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: term_names.len() });
    }
    if n <= p || p == 0 {
        return Err(StatsError::InsufficientSampleSize { context: "GLM regression", required: p + 1, actual: n });
    }
    for &yc in y_counts {
        if !yc.is_finite() || yc < 0.0 || yc.fract() != 0.0 {
            return Err(StatsError::InvalidParameter { name: "poisson_y", value: yc });
        }
    }
    let (z_mat, _, _, has_const_intercept) = standardize_glm_design(x)?;
    let z_rank = svd(&z_mat)?.rank();
    if z_rank < p {
        return Err(StatsError::Math(curvebook_math::MathError::SingularMatrix { rank: z_rank, expected_rank: p }));
    }
    let (u_mat, centers_u, scales_u, _) = standardize_glm_design_robust(x)?;

    let nf = n as f64;
    let mut y_sum = NeumaierSum::new();
    for &yc in y_counts {
        y_sum.add(yc);
    }
    let y_mean_raw = y_sum.total() / nf;
    if y_mean_raw <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "poisson_events", value: 0.0 });
    }
    let y_mean = y_mean_raw.max(1e-6);
    let mut beta_init = vec![0.0_f64; p];
    if has_const_intercept {
        beta_init[0] = y_mean.ln();
    }
    let PoissonIrlsSolution { beta_z, hd_curr, mus, etas, mut converged } = run_poisson_irls_loop(&u_mat, y_counts, beta_init, has_const_intercept)?;

    let beta = uncenter_beta(&beta_z, &centers_u, &scales_u, has_const_intercept);

    let ln_fact = |y: f64| -> f64 { curvebook_math::special::ln_gamma(y + 1.0).unwrap_or(0.0) };
    let mut ll_null_acc = NeumaierSum::new();
    let mut ll_model_acc = NeumaierSum::new();
    let mut half_dev_null_acc = NeumaierSum::new();
    let mu_null = if has_const_intercept { y_mean } else { 1.0 };
    let ln_mu_null = mu_null.ln();
    for (r, &yr) in y_counts.iter().enumerate() {
        let lnf = ln_fact(yr);
        ll_null_acc.add(yr * ln_mu_null - mu_null - lnf);
        ll_model_acc.add(yr * etas[r] - mus[r] - lnf);
        if yr > 0.0 {
            half_dev_null_acc.add(yr * (yr.ln() - ln_mu_null) - (yr - mu_null));
        } else {
            half_dev_null_acc.add(mu_null);
        }
    }
    let ll_null = ll_null_acc.total();
    let ll_curr = ll_model_acc.total();
    let dev_null = (2.0 * half_dev_null_acc.total()).max(0.0);
    let dev_resid = (2.0 * hd_curr).max(0.0);

    let info_weights: Vec<f64> = mus.iter().map(|&mur| if mur.is_finite() && mur > 0.0 { mur } else { 0.0 }).collect();
    let zero_pearson_fit =
        y_counts.iter().zip(mus.iter()).all(|(&yr, &mr)| mr.is_finite() && (yr - mr).abs() <= 64.0 * f64::EPSILON * yr.abs().max(mr.abs()));
    let pearson_chi2 = if zero_pearson_fit {
        0.0
    } else {
        let mut pearson_acc = NeumaierSum::new();
        for (&yr, &mur) in y_counts.iter().zip(mus.iter()) {
            if mur.is_finite() && mur > 0.0 {
                let diff = yr - mur;
                pearson_acc.add(diff * (diff / mur));
            } else if yr != 0.0 {
                pearson_acc.add(f64::INFINITY);
            }
        }
        pearson_acc.total()
    };
    let df_resid = (n - p) as f64;
    let dispersion = pearson_chi2 / df_resid.max(1.0);
    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    let need_zw = dispersion_mode == GlmDispersionMode::RobustSandwich;
    let (cov_canonical, cov_effective, crit_val, use_student_t, se_effective) = match invert_weighted_fisher_info(&WeightedFisherSpec {
        u_mat: &u_mat,
        weights: &info_weights,
        centers: &centers_u,
        scales: &scales_u,
        has_const_intercept,
        w_null: y_mean,
        converged,
        need_z_w_mat: need_zw,
    }) {
        Ok(wcov) => {
            let cov_canonical = transform_cov_from_standardized(&wcov.cov_z_w, &wcov.means_w, &wcov.scales_w, has_const_intercept)?;
            match dispersion_mode {
                GlmDispersionMode::Canonical => {
                    let se_eff = se_from_standardized_cov(&wcov.cov_z_w, &wcov.means_w, &wcov.scales_w, has_const_intercept);
                    (cov_canonical.clone(), cov_canonical, z_crit, false, se_eff)
                }
                GlmDispersionMode::QuasiPoisson => {
                    let t_crit = student_t_two_sided_isf(confidence.alpha(), df_resid.max(1.0))?;
                    if !dispersion.is_finite() || dispersion <= 0.0 {
                        // Exact zero-residual fit: phi = 0 leaves quasi-Poisson dispersion-scaled
                        // SEs, t-tests, and CIs undefined rather than emitting SE = 0 / P = 0 / zero-width CIs.
                        let nan_cov = DenseMatrix::from_row_major(p, p, vec![f64::NAN; p * p])?;
                        (cov_canonical, nan_cov, t_crit, true, vec![f64::NAN; p])
                    } else {
                        let phi = dispersion;
                        let mut scaled_z = vec![0.0_f64; p * p];
                        let mut scaled = vec![0.0_f64; p * p];
                        for j in 0..p {
                            for k in 0..p {
                                scaled_z[j * p + k] = phi * wcov.cov_z_w.get(j, k).unwrap_or(0.0);
                                scaled[j * p + k] = phi * cov_canonical.get(j, k).unwrap_or(0.0);
                            }
                        }
                        let cov_z_eff = DenseMatrix::from_row_major(p, p, scaled_z)?;
                        let cov_eff = DenseMatrix::from_row_major(p, p, scaled)?;
                        let se_eff = se_from_standardized_cov(&cov_z_eff, &wcov.means_w, &wcov.scales_w, has_const_intercept);
                        (cov_canonical, cov_eff, t_crit, true, se_eff)
                    }
                }
                GlmDispersionMode::RobustSandwich => {
                    if zero_pearson_fit {
                        let nan_cov = DenseMatrix::from_row_major(p, p, vec![f64::NAN; p * p])?;
                        (cov_canonical, nan_cov, z_crit, false, vec![f64::NAN; p])
                    } else if let Some(zw_mat) = wcov.z_w_mat.as_ref() {
                        let score_res: Vec<f64> = y_counts.iter().zip(mus.iter()).map(|(&y, &m)| y - m).collect();
                        let hc1 = nf / df_resid.max(1.0);
                        let cov_z_sand = compute_glm_sandwich_cov(zw_mat, &score_res, &wcov.cov_z_w, hc1)?;
                        let cov_eff = transform_cov_from_standardized(&cov_z_sand, &wcov.means_w, &wcov.scales_w, has_const_intercept)?;
                        let se_eff = se_from_standardized_cov(&cov_z_sand, &wcov.means_w, &wcov.scales_w, has_const_intercept);
                        (cov_canonical, cov_eff, z_crit, false, se_eff)
                    } else {
                        let se_eff = se_from_standardized_cov(&wcov.cov_z_w, &wcov.means_w, &wcov.scales_w, has_const_intercept);
                        (cov_canonical.clone(), cov_canonical, z_crit, false, se_eff)
                    }
                }
            }
        }
        Err(StatsError::Math(curvebook_math::MathError::SingularMatrix { .. })) => {
            // CB-1585: Design matrix `X` already passed full-rank check (`z_rank == p`), so
            // Fisher-information collapse indicates zero-count boundary separation (`mu_i -> 0`).
            // Return the fit marked non-converged with unavailable (`NaN`) SEs/CIs so the sheet
            // displays the fitted means and existing zero-count separation warning cleanly.
            converged = false;
            let nan_cov = DenseMatrix::from_row_major(p, p, vec![f64::NAN; p * p])?;
            let (crit_val, use_t) = if dispersion_mode == GlmDispersionMode::QuasiPoisson {
                (student_t_two_sided_isf(confidence.alpha(), df_resid.max(1.0))?, true)
            } else {
                (z_crit, false)
            };
            (nan_cov.clone(), nan_cov, crit_val, use_t, vec![f64::NAN; p])
        }
        Err(err) => return Err(err),
    };

    let vifs = if compute_vif { compute_vifs(x, None, has_const_intercept, &vec![false; p]) } else { vec![None; p] };

    let (beta_cis, used_profile_ci) = resolve_glm_beta_cis(
        &beta,
        &se_effective,
        crit_val,
        ci_method == RegressionCiMethod::ProfileLikelihood && dispersion_mode != GlmDispersionMode::RobustSandwich && converged,
        || {
            let quasi_disp = (dispersion_mode == GlmDispersionMode::QuasiPoisson).then_some((dispersion, df_resid));
            let fit_input = ProfileCiFitInput { x, y: y_counts, beta_hat: &beta, se_hat: &se_effective, ll_max: ll_curr, confidence };
            match profile_ci_poisson_cancellable(&fit_input, quasi_disp, cancelled) {
                Ok(v) => Ok(v),
                Err(CancellableStatsError::Stats(e)) => Err(e),
                Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "glm_profile_ci_cancelled" }),
            }
        },
    )?;
    let terms = build_glm_term_estimates(term_names, &beta, &se_effective, &beta_cis, &vifs, use_student_t.then_some(df_resid.max(1.0)))?;

    let raw_dev_diff = (dev_null - dev_resid).max(0.0);
    let lr_df = if has_const_intercept { (p - 1).max(1) as f64 } else { p as f64 };
    let pf = p as f64;
    let (lr_chi2, lr_p, aic, aicc, bic) = if dispersion_mode == GlmDispersionMode::QuasiPoisson {
        // Quasi-Poisson omnibus deviance F-test (McCullagh & Nelder 1989, §9.2; R `anova(..., test="F")`)
        // and quasi-likelihood information criteria QAIC / QAICc (Burnham & Anderson 2002, §2.4,
        // with K = p + 1 including the estimated dispersion parameter phi).
        if dispersion.is_finite() && dispersion > 0.0 {
            let scaled_dev = raw_dev_diff / dispersion;
            let quasi_f = scaled_dev / lr_df;
            let p_val = if df_resid > 0.0 && quasi_f.is_finite() { f_sf(quasi_f, lr_df, df_resid)? } else { f64::NAN };
            let k_q = pf + 1.0;
            let qaic = -2.0 * ll_curr / dispersion + 2.0 * k_q;
            let qaicc = if nf - k_q - 1.0 > 0.0 { qaic + (2.0 * k_q * (k_q + 1.0)) / (nf - k_q - 1.0) } else { f64::INFINITY };
            let qbic = -2.0 * ll_curr / dispersion + k_q * nf.ln();
            (scaled_dev, p_val, qaic, qaicc, qbic)
        } else {
            (f64::NAN, f64::NAN, f64::NAN, f64::NAN, f64::NAN)
        }
    } else {
        let p_val = chi2_sf(raw_dev_diff, lr_df)?;
        let aic_v = -2.0 * ll_curr + 2.0 * pf;
        let aicc_v = if nf - pf - 1.0 > 0.0 { aic_v + (2.0 * pf * (pf + 1.0)) / (nf - pf - 1.0) } else { f64::INFINITY };
        let bic_v = -2.0 * ll_curr + pf * nf.ln();
        (raw_dev_diff, p_val, aic_v, aicc_v, bic_v)
    };

    let result = MultiplePoissonResult {
        n,
        converged,
        terms,
        log_lik_null: ll_null,
        log_lik_model: ll_curr,
        deviance_null: dev_null,
        deviance_residual: dev_resid,
        pearson_chi2,
        df_residual: df_resid,
        dispersion_pearson: dispersion,
        lr_chi2,
        lr_df,
        lr_p,
        aic,
        aicc,
        bic,
        predicted_means: mus,
    };
    Ok(PoissonFitBundle { result, cov_canonical, cov_effective, beta_cis, used_profile_ci, crit_val })
}

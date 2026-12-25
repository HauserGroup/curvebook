//! Multiple Poisson regression (log-link IRLS with deviance/Pearson dispersion and
//! quasi-Poisson / sandwich SE support).
//!
//! References:
//! - McCullagh, P., & Nelder, J. A. (1989). *Generalized Linear Models* (2nd ed.). Chapman & Hall.
//! - Correia, S., Guimarães, P., & Zylkin, T. (2019). Verifying the existence of maximum likelihood
//!   estimates for generalized linear models. arXiv:1903.01633.

use curvebook_doc::{GlmDispersionMode, RegressionCiMethod};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{chi2_sf, f_sf, norm_two_sided_isf, student_t_two_sided_isf};
use curvebook_math::linalg::{DenseMatrix, cholesky, solve_linear_least_squares, svd};
use curvebook_math::sum::NeumaierSum;

use super::logistic::{
    build_glm_term_estimates, fisher_null_diagonal, invert_glm_fisher_information, resolve_glm_beta_cis, se_from_standardized_cov,
    standardize_glm_design, transform_cov_from_standardized, uncenter_beta,
};
use super::{GlmFitOpts, MultiplePoissonResult};
use crate::glm_ext::{
    ProfileCiFitInput, accumulate_glm_grad_and_info, accumulate_weighted_xtx, compute_glm_sandwich_cov, profile_ci_poisson_cancellable,
};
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
}

/// True when the rows with a positive count alone have full column rank. Log-link separation needs a
/// direction that leaves all those rows unchanged, so the maximum then exists (Correia et al. 2019).
fn positive_counts_identify_model(z_mat: &DenseMatrix, y_counts: &[f64]) -> Result<bool, StatsError> {
    let p = z_mat.ncols();
    let rows: Vec<f64> =
        z_mat.as_slice().chunks_exact(p.max(1)).zip(y_counts).filter(|&(_, &y)| y > 0.0).flat_map(|(row, _)| row.iter().copied()).collect();
    let n_positive = rows.len() / p.max(1);
    if n_positive < p {
        return Ok(false);
    }
    Ok(svd(&DenseMatrix::from_row_major(n_positive, p, rows)?)?.rank() == p)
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
    let CountGlmIrlsConfig { eta_err_name, algo_name, step_tol, check_separation } = config;
    let n = y_counts.len();
    let p = beta_z.len();
    let (mut hd_curr, mut mus, mut etas) = eval_half_dev(&beta_z).ok_or(StatsError::InvalidParameter { name: eta_err_name, value: beta_z[0] })?;
    let mut converged = false;

    for _iter in 0..80 {
        let (grad, info_mat) = accumulate_glm_grad_and_info(z_mat, y_counts, &mus, None, &score_and_weight)?;
        let step = if let Ok(chol) = cholesky(&info_mat) {
            chol.solve(&grad)?
        } else {
            let (ls, _) = solve_linear_least_squares(&info_mat, &grad)?;
            ls.coefficients
        };
        let max_eta_jump = (0..n).map(|r| (0..p).map(|j| z_mat.get(r, j).unwrap_or(0.0) * step[j]).sum::<f64>().abs()).fold(0.0_f64, f64::max);
        let max_step = step.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
        if !max_eta_jump.is_finite() || !max_step.is_finite() {
            return Err(StatsError::NotConverged { algorithm: algo_name });
        }
        let mut scale = if max_eta_jump > 10.0 { 10.0 / max_eta_jump } else { 1.0 };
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
                if delta <= hd_tol && max_step * scale < step_tol && max_eta_jump * scale < step_tol {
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
        && (etas.iter().any(|&e| !e.is_finite() || e > 50.0)
            || (etas.iter().any(|&e| e < -25.0) && !positive_counts_identify_model(z_mat, y_counts)?))
    {
        converged = false;
    }
    Ok(PoissonIrlsSolution { beta_z, hd_curr, mus, etas, converged })
}

pub(super) fn run_poisson_irls_loop(z_mat: &DenseMatrix, y_counts: &[f64], beta_z: Vec<f64>) -> Result<PoissonIrlsSolution, StatsError> {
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
        CountGlmIrlsConfig { eta_err_name: "poisson_eta", algo_name: "Poisson GLM IRLS", step_tol: 1.0e-7, check_separation: true },
        eval_poisson_half_dev,
        |yr, mu| (yr - mu, mu.max(1e-12)),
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
    let (z_mat, means, scales, has_const_intercept) = standardize_glm_design(x)?;
    let z_rank = svd(&z_mat)?.rank();
    if z_rank < p {
        return Err(StatsError::Math(curvebook_math::MathError::SingularMatrix { rank: z_rank, expected_rank: p }));
    }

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
    let diag_null_z = fisher_null_diagonal(&z_mat, y_mean);
    let mut beta_init = vec![0.0_f64; p];
    if has_const_intercept {
        beta_init[0] = y_mean.ln();
    }
    let PoissonIrlsSolution { beta_z, hd_curr, mus, etas, mut converged } = run_poisson_irls_loop(&z_mat, y_counts, beta_init)?;

    let beta = uncenter_beta(&beta_z, &means, &scales, has_const_intercept);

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
    let mut pearson_acc = NeumaierSum::new();
    for (&yr, &mur) in y_counts.iter().zip(mus.iter()) {
        if mur.is_finite() && mur > 0.0 {
            let diff = yr - mur;
            pearson_acc.add(diff * (diff / mur));
        } else if yr != 0.0 {
            pearson_acc.add(f64::INFINITY);
        }
    }
    let pearson_chi2 = pearson_acc.total();
    let info_z_mat = accumulate_weighted_xtx(&z_mat, &info_weights)?;
    let df_resid = (n - p) as f64;
    let dispersion = pearson_chi2 / df_resid.max(1.0);
    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    let (cov_canonical, cov_effective, crit_val, use_student_t, se_effective) = match invert_glm_fisher_information(&info_z_mat, &diag_null_z, 1e-8) {
        Ok(cov_z) => {
            let cov_canonical = transform_cov_from_standardized(&cov_z, &means, &scales, has_const_intercept)?;
            let (cov_z_effective, cov_effective, crit_val, use_student_t) = match dispersion_mode {
                GlmDispersionMode::Canonical => (cov_z.clone(), cov_canonical.clone(), z_crit, false),
                GlmDispersionMode::QuasiPoisson => {
                    let phi = dispersion.max(0.0);
                    let mut scaled_z = vec![0.0_f64; p * p];
                    let mut scaled = vec![0.0_f64; p * p];
                    for j in 0..p {
                        for k in 0..p {
                            scaled_z[j * p + k] = phi * cov_z.get(j, k).unwrap_or(0.0);
                            scaled[j * p + k] = phi * cov_canonical.get(j, k).unwrap_or(0.0);
                        }
                    }
                    let t_crit = student_t_two_sided_isf(confidence.alpha(), df_resid.max(1.0))?;
                    (DenseMatrix::from_row_major(p, p, scaled_z)?, DenseMatrix::from_row_major(p, p, scaled)?, t_crit, true)
                }
                GlmDispersionMode::RobustSandwich => {
                    let score_res: Vec<f64> = y_counts.iter().zip(mus.iter()).map(|(&y, &m)| y - m).collect();
                    let hc1 = nf / df_resid.max(1.0);
                    let cov_z_sand = compute_glm_sandwich_cov(&z_mat, &score_res, &cov_z, hc1)?;
                    let cov_eff = transform_cov_from_standardized(&cov_z_sand, &means, &scales, has_const_intercept)?;
                    (cov_z_sand, cov_eff, z_crit, false)
                }
            };
            let se_eff = se_from_standardized_cov(&cov_z_effective, &means, &scales, has_const_intercept);
            (cov_canonical, cov_effective, crit_val, use_student_t, se_eff)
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

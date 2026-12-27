//! Multiple logistic regression (IRLS with Albert–Anderson separation safeguard,
//! Hosmer–Lemeshow goodness-of-fit, pseudo-R², ROC AUC) and shared GLM standardization/CI helpers.
//!
//! References:
//! - McCullagh, P., & Nelder, J. A. (1989). *Generalized Linear Models* (2nd ed.). Chapman & Hall.
//! - Albert, A., & Anderson, J. A. (1984). *Biometrika*, 71(1), 1-10. `doi:10.1093/biomet/71.1.1`.
//! - Hosmer, D. W., & Lemeshow, S. (1980). *Comm. Stat. – Theory and Methods*, 9(10), 1043-1069.

use curvebook_doc::{GlmDispersionMode, RegressionCiMethod};
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{chi2_sf, norm_two_sided_isf, norm_two_sided_p, student_t_two_sided_p};
use curvebook_math::linalg::{DenseMatrix, cholesky, solve_linear_least_squares, svd};
use curvebook_math::sum::{NeumaierSum, SummaryMoments};

use super::eta_step::EtaStepLimit;
use super::{GlmFitOpts, GlmTermEstimate, MultipleLogisticResult};
use crate::glm_ext::{
    HosmerLemeshowBin, accumulate_weighted_xtx, compute_glm_sandwich_cov, compute_hosmer_lemeshow_bins, profile_ci_logistic_cancellable,
};
use curvebook_stats_categorical::roc::{RocCiMethod, RocResult, roc_curve_analysis};
use curvebook_stats_core::error::{CancellableStatsError, StatsError};
use curvebook_stats_core::primitives::regression::compute_vifs;

// ============================================================================
// Multiple Logistic Regression (IRLS + Separation Safeguard)
// ============================================================================

fn logistic_row_terms(eta: f64, y: f64) -> (f64, f64, f64, f64) {
    // Numerically stable binomial log-likelihood, probability mu, score residual (y - mu),
    // and Fisher weight w = mu * (1 - mu) across all finite linear predictors eta
    // (McCullagh & Nelder 1989).
    if eta >= 0.0 {
        let e = (-eta).exp();
        let inv = 1.0 / (1.0 + e);
        let mu = inv;
        let one_minus_mu = e * inv;
        let ll_i = (y - 1.0) * eta - e.ln_1p();
        let resid = if y == 1.0 { one_minus_mu } else { -mu };
        (ll_i, mu, resid, mu * one_minus_mu)
    } else {
        let e = eta.exp();
        let inv = 1.0 / (1.0 + e);
        let mu = e * inv;
        let one_minus_mu = inv;
        let ll_i = y * eta - e.ln_1p();
        let resid = if y == 1.0 { one_minus_mu } else { -mu };
        (ll_i, mu, resid, mu * one_minus_mu)
    }
}

fn eval_logistic_ll(x: &DenseMatrix, y_binary: &[f64], b: &[f64], ridge: f64, penalize_from: usize) -> (f64, Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = y_binary.len();
    let mut ll = NeumaierSum::new();
    let mut probs = Vec::with_capacity(n);
    let mut resids = Vec::with_capacity(n);
    let mut weights = Vec::with_capacity(n);
    for (r, &yr) in y_binary.iter().enumerate() {
        let mut eta = 0.0_f64;
        for (c, &bc) in b.iter().enumerate() {
            eta += x.get(r, c).unwrap_or(0.0) * bc;
        }
        if !eta.is_finite() {
            return (f64::NEG_INFINITY, probs, resids, weights);
        }
        let (ll_i, mu, resid, w) = logistic_row_terms(eta, yr);
        if !ll_i.is_finite() {
            return (f64::NEG_INFINITY, probs, resids, weights);
        }
        ll.add(ll_i);
        probs.push(mu);
        resids.push(resid);
        weights.push(w);
    }
    let mut total_ll = ll.total();
    if ridge > 0.0 {
        let pen: f64 = b.iter().skip(penalize_from).map(|&v| v * v).sum();
        total_ll -= 0.5 * ridge * pen;
    }
    (total_ll, probs, resids, weights)
}

fn accumulate_logistic_grad_and_info(
    x: &DenseMatrix,
    resids: &[f64],
    weights: &[f64],
    ridge_penalty: Option<(f64, &[f64], usize)>,
) -> Result<(Vec<f64>, DenseMatrix), StatsError> {
    let n = x.nrows();
    let p = x.ncols();
    let mut grad = vec![0.0_f64; p];
    let mut info = vec![0.0_f64; p * p];
    for r in 0..n {
        let resid = resids[r];
        let w = weights[r];
        for j in 0..p {
            let xrj = x.get(r, j).unwrap_or(0.0);
            grad[j] += xrj * resid;
            let wx = w * xrj;
            for k in j..p {
                info[j * p + k] += wx * x.get(r, k).unwrap_or(0.0);
            }
        }
    }
    for j in 0..p {
        for k in 0..j {
            info[j * p + k] = info[k * p + j];
        }
    }
    if let Some((ridge, beta, penalize_from)) = ridge_penalty
        && ridge > 0.0
    {
        for j in penalize_from..p {
            grad[j] -= ridge * beta[j];
            info[j * p + j] += ridge;
        }
    }
    Ok((grad, DenseMatrix::from_row_major(p, p, info)?))
}

fn has_logistic_separation(x: &DenseMatrix, y_binary: &[f64], dir: &[f64], has_intercept: bool) -> bool {
    let p = dir.len();
    let mut eta_min = f64::INFINITY;
    let mut eta_max = f64::NEG_INFINITY;
    let mut min_1 = f64::INFINITY;
    let mut max_1 = f64::NEG_INFINITY;
    let mut min_0 = f64::INFINITY;
    let mut max_0 = f64::NEG_INFINITY;
    for (r, &yr) in y_binary.iter().enumerate() {
        let mut eta = 0.0_f64;
        for (c, &dc) in dir.iter().enumerate().take(p) {
            eta += x.get(r, c).unwrap_or(0.0) * dc;
        }
        if !eta.is_finite() {
            return false;
        }
        eta_min = eta_min.min(eta);
        eta_max = eta_max.max(eta);
        if yr == 1.0 {
            min_1 = min_1.min(eta);
            max_1 = max_1.max(eta);
        } else {
            min_0 = min_0.min(eta);
            max_0 = max_0.max(eta);
        }
    }
    if has_intercept {
        let span = eta_max - eta_min;
        if !span.is_finite() || span <= 1.0e-12 {
            return false;
        }
        let tol = 1.0e-12 * span;
        (min_1 >= max_0 - tol && max_1 > min_0 + tol) || (min_0 >= max_1 - tol && max_0 > min_1 + tol)
    } else {
        // Albert & Anderson (1984): without an intercept, separation along `dir` requires the
        // hyperplane through the origin (`eta = 0`) to separate `y = 1` and `y = 0`.
        let max_abs = eta_max.abs().max(eta_min.abs());
        if !max_abs.is_finite() || max_abs <= 1.0e-12 {
            return false;
        }
        let tol = 1.0e-12 * max_abs;
        (min_1 >= -tol && max_0 <= tol && (max_1 > tol || min_0 < -tol)) || (min_0 >= -tol && max_1 <= tol && (max_0 > tol || min_1 < -tol))
    }
}

pub(super) fn standardize_glm_design(x: &DenseMatrix) -> Result<(DenseMatrix, Vec<f64>, Vec<f64>, bool), StatsError> {
    let n = x.nrows();
    let p = x.ncols();
    let nf = n as f64;
    let has_const_intercept = p > 0 && (0..n).all(|r| (x.get(r, 0).unwrap_or(0.0) - 1.0).abs() <= 1.0e-14);
    let mut means = vec![0.0_f64; p];
    let mut scales = vec![1.0_f64; p];
    let start = usize::from(has_const_intercept);
    for j in start..p {
        let col: Vec<f64> = (0..n).map(|r| x.get(r, j).unwrap_or(0.0)).collect();
        if has_const_intercept {
            let mom = SummaryMoments::from_slice(&col)?;
            let max_dev = col.iter().map(|&v| (v - mom.mean).abs()).fold(0.0_f64, f64::max);
            let sd = if max_dev > 0.0 {
                let ss_scaled: f64 = col
                    .iter()
                    .map(|&v| {
                        let d = (v - mom.mean) / max_dev;
                        d * d
                    })
                    .sum();
                max_dev * (ss_scaled / nf).sqrt()
            } else {
                0.0
            };
            means[j] = mom.mean;
            scales[j] = if sd.is_finite() && sd > 0.0 { sd } else { 1.0 };
        } else {
            let max_abs = col.iter().map(|&v| v.abs()).fold(0.0_f64, f64::max);
            let rms = if max_abs > 0.0 {
                let ss_scaled: f64 = col
                    .iter()
                    .map(|&v| {
                        let d = v / max_abs;
                        d * d
                    })
                    .sum();
                max_abs * (ss_scaled / nf).sqrt()
            } else {
                0.0
            };
            scales[j] = if rms.is_finite() && rms > 0.0 { rms } else { 1.0 };
        }
    }
    let mut z_flat = Vec::with_capacity(n * p);
    for r in 0..n {
        for j in 0..p {
            let raw = x.get(r, j).unwrap_or(0.0);
            z_flat.push((raw - means[j]) / scales[j]);
        }
    }
    let z_mat = DenseMatrix::from_row_major(n, p, z_flat)?;
    Ok((z_mat, means, scales, has_const_intercept))
}

pub(super) fn transform_cov_from_standardized(
    cov_z: &DenseMatrix,
    means: &[f64],
    scales: &[f64],
    has_const_intercept: bool,
) -> Result<DenseMatrix, StatsError> {
    let p = cov_z.nrows();
    // Jacobian J mapping standardized beta_z to raw beta = J * beta_z:
    // J[j, j] = 1 / scales[j]; if has_const_intercept, J[0, j] = -means[j] / scales[j] (j >= 1).
    let mut tmp = vec![0.0_f64; p * p];
    for col in 0..p {
        if has_const_intercept && p > 0 {
            let mut acc = cov_z.get(0, col).unwrap_or(0.0);
            for j in 1..p {
                acc -= (means[j] / scales[j]) * cov_z.get(j, col).unwrap_or(0.0);
            }
            tmp[col] = acc;
        } else if p > 0 {
            tmp[col] = cov_z.get(0, col).unwrap_or(0.0) / scales[0];
        }
        for row in 1..p {
            tmp[row * p + col] = cov_z.get(row, col).unwrap_or(0.0) / scales[row];
        }
    }
    let mut out = vec![0.0_f64; p * p];
    for row in 0..p {
        if has_const_intercept && p > 0 {
            let mut acc = tmp[row * p];
            for k in 1..p {
                acc -= tmp[row * p + k] * (means[k] / scales[k]);
            }
            out[row * p] = acc;
        } else if p > 0 {
            out[row * p] = tmp[row * p] / scales[0];
        }
        for col in 1..p {
            out[row * p + col] = tmp[row * p + col] / scales[col];
        }
    }
    for i in 0..p {
        for j in (i + 1)..p {
            let sym = 0.5 * (out[i * p + j] + out[j * p + i]);
            out[i * p + j] = sym;
            out[j * p + i] = sym;
        }
    }
    Ok(DenseMatrix::from_row_major(p, p, out)?)
}

pub(super) fn se_from_standardized_cov(cov_z: &DenseMatrix, means: &[f64], scales: &[f64], has_const_intercept: bool) -> Vec<f64> {
    let p = cov_z.nrows();
    let mut ses = vec![0.0_f64; p];
    let start = usize::from(has_const_intercept);
    if has_const_intercept && p > 0 {
        let mut var0 = cov_z.get(0, 0).unwrap_or(0.0);
        for j in 1..p {
            let rj = means[j] / scales[j];
            var0 -= 2.0 * rj * cov_z.get(0, j).unwrap_or(0.0);
            for k in 1..p {
                let rk = means[k] / scales[k];
                var0 += rj * rk * cov_z.get(j, k).unwrap_or(0.0);
            }
        }
        ses[0] = var0.max(0.0).sqrt();
    }
    for j in start..p {
        ses[j] = cov_z.get(j, j).unwrap_or(0.0).max(0.0).sqrt() / scales[j];
    }
    ses
}

pub(super) fn uncenter_beta(beta_c: &[f64], means: &[f64], scales: &[f64], has_const_intercept: bool) -> Vec<f64> {
    let p = beta_c.len();
    let mut beta = vec![0.0_f64; p];
    let start = usize::from(has_const_intercept);
    for j in start..p {
        beta[j] = beta_c[j] / scales[j];
    }
    if has_const_intercept && p > 0 {
        let mut intercept = beta_c[0];
        for j in 1..p {
            intercept -= beta[j] * means[j];
        }
        beta[0] = intercept;
    }
    beta
}

/// Outcome of one IRLS run.
#[derive(Clone, Copy, Debug, Default)]
struct LogisticIrlsStatus {
    converged: bool,
    cholesky_failed: bool,
    /// The coefficients or the last step separate the outcomes (Albert & Anderson 1984). Under
    /// quasi-complete separation often only the step does, because the other coefficients settle
    /// at finite values.
    separated: bool,
}

fn run_logistic_irls_solver(
    x: &DenseMatrix,
    y_binary: &[f64],
    beta: &mut [f64],
    ridge: f64,
    penalize_from: usize,
    max_iters: usize,
) -> Result<LogisticIrlsStatus, StatsError> {
    let n = y_binary.len();
    let p = beta.len();
    let (mut ll_curr, _, mut resids, mut weights) = eval_logistic_ll(x, y_binary, beta, ridge, penalize_from);
    let mut converged = false;
    let mut cholesky_failed = false;
    let mut separated = false;
    let mut step_limit = EtaStepLimit::new(10.0);

    for _iter in 0..max_iters {
        let ridge_opt = (ridge > 0.0).then_some((ridge, &*beta, penalize_from));
        let (grad, info_mat) = accumulate_logistic_grad_and_info(x, &resids, &weights, ridge_opt)?;
        let step = if let Ok(chol) = cholesky(&info_mat) {
            chol.solve(&grad)?
        } else {
            cholesky_failed = true;
            if ridge <= 0.0 {
                break;
            }
            let (ls, _) = solve_linear_least_squares(&info_mat, &grad)?;
            ls.coefficients
        };

        let max_eta_jump = (0..n).map(|r| (0..p).map(|j| x.get(r, j).unwrap_or(0.0) * step[j]).sum::<f64>().abs()).fold(0.0_f64, f64::max);
        let max_step = step.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
        if !max_eta_jump.is_finite() || !max_step.is_finite() {
            cholesky_failed = true;
            break;
        }
        // Damp steps in linear-predictor (`eta`) space rather than coefficient space so correlated
        // predictors with large finite standardized slopes still take full Newton steps.
        let mut scale = step_limit.initial_scale(max_eta_jump);
        let mut accepted = false;
        let ll_tol = 1.0e-10 * ll_curr.abs().max(1.0);
        for _ in 0..20 {
            let cand: Vec<f64> = (0..p).map(|j| beta[j] + scale * step[j]).collect();
            let (ll_cand, _, r_cand, w_cand) = eval_logistic_ll(x, y_binary, &cand, ridge, penalize_from);
            if ll_cand.is_finite() && ll_cand >= ll_curr - ll_tol {
                let delta = (ll_cand - ll_curr).abs();
                beta.copy_from_slice(&cand);
                ll_curr = ll_cand;
                resids = r_cand;
                weights = w_cand;
                accepted = true;
                step_limit.accepted(max_eta_jump, scale);
                let beta_scale = beta.iter().map(|v| v.abs()).fold(1.0_f64, f64::max);
                if delta < 1.0e-9 * ll_curr.abs().max(1.0) && max_eta_jump * scale < 1.0e-7 && max_step * scale < 1.0e-7 * beta_scale {
                    converged = true;
                }
                break;
            }
            scale *= 0.5;
        }
        let has_intercept = penalize_from > 0;
        if ridge <= 0.0 {
            separated = has_logistic_separation(x, y_binary, beta, has_intercept) || has_logistic_separation(x, y_binary, &step, has_intercept);
            if separated {
                break;
            }
        }
        if converged || !accepted {
            break;
        }
    }
    Ok(LogisticIrlsStatus { converged, cholesky_failed, separated })
}

fn logistic_irls_loop(
    z_mat: &DenseMatrix,
    means: &[f64],
    scales: &[f64],
    has_const_intercept: bool,
    y_binary: &[f64],
    beta_z: &mut [f64],
) -> Result<(Vec<f64>, bool, bool), StatsError> {
    let p = beta_z.len();
    let init_b0 = if has_const_intercept && p > 0 { beta_z[0] } else { 0.0 };
    let penalize_from = usize::from(has_const_intercept);

    // Phase 1: Pure unpenalized IRLS on affine-standardized coordinates. Separation is diagnosed
    // geometrically via Albert & Anderson (1984) (`has_logistic_separation` on `beta` and `step`),
    // Fisher information collapse (`cholesky_failed`), or complete probability saturation—never by
    // an arbitrary standardized-slope cap, which falsely flags finite fits with correlated or
    // heavy-tailed predictors.
    let p1 = run_logistic_irls_solver(z_mat, y_binary, beta_z, 0.0, penalize_from, 80)?;
    let (_, p1_probs, _, _) = eval_logistic_ll(z_mat, y_binary, beta_z, 0.0, penalize_from);
    // Only treat fitted probabilities as saturated separation when every event is near 1 AND
    // every non-event is near 0 (true perfect classification, not low/high base prevalence).
    let probs_saturated = p1_probs.iter().zip(y_binary.iter()).all(|(&pr, &yv)| if yv == 1.0 { pr > 1.0 - 1.0e-4 } else { pr < 1.0e-4 });
    let separated = p1.cholesky_failed || p1.separated || probs_saturated || has_logistic_separation(z_mat, y_binary, beta_z, has_const_intercept);

    if !separated {
        let beta_p1 = uncenter_beta(beta_z, means, scales, has_const_intercept);
        return Ok((beta_p1, p1.converged, false));
    }

    // Phase 2: Separation confirmed geometrically or by Fisher collapse — solve penalized IRLS
    // directly in affine-standardized coordinates so the ridge safeguard (and resulting OR/SD
    // and Wald P values) is invariant to predictor measurement units (Albert & Anderson 1984).
    let mut beta_z_p2 = vec![0.0_f64; p];
    if has_const_intercept && p > 0 {
        beta_z_p2[0] = init_b0;
    }
    let _ = run_logistic_irls_solver(z_mat, y_binary, &mut beta_z_p2, 1.0e-2, penalize_from, 60)?;
    let beta_p2 = uncenter_beta(&beta_z_p2, means, scales, has_const_intercept);
    beta_z.copy_from_slice(&beta_z_p2);
    Ok((beta_p2, false, true))
}

/// Fit binary Multiple Logistic Regression (`y in {0, 1}`) via IRLS Newton–Raphson with
/// backtracking line search and mild ridge/Firth-like safeguard when complete or quasi-complete
/// separation occurs.
///
/// IRLS for the binomial GLM (McCullagh & Nelder 1989); separation per Albert & Anderson
/// (1984); Hosmer & Lemeshow (1980) decile goodness of fit.
pub fn multiple_logistic_regression(
    x: &DenseMatrix,
    y_binary: &[f64],
    term_names: &[String],
    compute_vif: bool,
    confidence: ConfidenceLevel,
) -> Result<MultipleLogisticResult, StatsError> {
    let bundle = multiple_logistic_regression_with_options(
        x,
        y_binary,
        term_names,
        GlmFitOpts { compute_vif, dispersion_mode: GlmDispersionMode::Canonical, ci_method: RegressionCiMethod::Wald, confidence, cancelled: None },
    )?;
    Ok(bundle.result)
}

pub(super) struct LogisticFitBundle {
    pub(super) result: MultipleLogisticResult,
    pub(super) cov_canonical: DenseMatrix,
    pub(super) cov_effective: DenseMatrix,
    pub(super) beta_cis: Vec<(f64, f64)>,
    pub(super) used_profile_ci: bool,
    pub(super) cox_snell_r2: f64,
    pub(super) roc: Option<RocResult>,
    pub(super) hl_bins: Vec<HosmerLemeshowBin>,
}

pub(super) fn multiple_logistic_regression_with_options(
    x: &DenseMatrix,
    y_binary: &[f64],
    term_names: &[String],
    opts: GlmFitOpts<'_>,
) -> Result<LogisticFitBundle, StatsError> {
    let GlmFitOpts { compute_vif, dispersion_mode, ci_method, confidence, cancelled } = opts;
    if dispersion_mode == GlmDispersionMode::QuasiPoisson {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "Poisson GLM family for QuasiPoisson dispersion mode" });
    }
    let n = x.nrows();
    let p = x.ncols();
    if y_binary.len() != n {
        return Err(StatsError::DimensionMismatch { expected: n, actual: y_binary.len() });
    }
    if term_names.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: term_names.len() });
    }
    if n <= p || p == 0 {
        return Err(StatsError::InsufficientSampleSize { context: "GLM regression", required: p + 1, actual: n });
    }
    let mut n_events = 0_usize;
    for &yv in y_binary {
        if yv != 0.0 && yv != 1.0 {
            return Err(StatsError::InvalidParameter { name: "logistic_y", value: yv });
        }
        if yv == 1.0 {
            n_events += 1;
        }
    }
    if n_events == 0 || n_events == n {
        return Err(StatsError::InvalidParameter { name: "logistic_events", value: n_events as f64 });
    }
    let (z_mat, means, scales, has_const_intercept) = standardize_glm_design(x)?;
    let z_rank = svd(&z_mat)?.rank();
    if z_rank < p {
        return Err(StatsError::Math(curvebook_math::MathError::SingularMatrix { rank: z_rank, expected_rank: p }));
    }

    let nf = n as f64;
    let p_bar = (n_events as f64) / nf;
    let (ll_null, dev_null, w_null) = if has_const_intercept {
        let ll0 = (n_events as f64) * p_bar.ln() + ((n - n_events) as f64) * (1.0 - p_bar).ln();
        (ll0, -2.0 * ll0, p_bar * (1.0 - p_bar))
    } else {
        let ll0 = -nf * std::f64::consts::LN_2;
        (ll0, -2.0 * ll0, 0.25)
    };
    let diag_null_z = fisher_null_diagonal(&z_mat, w_null);

    let mut beta_z = vec![0.0_f64; p];
    if has_const_intercept {
        beta_z[0] = (p_bar / (1.0 - p_bar)).ln();
    }
    let (beta, converged, separation_detected) = logistic_irls_loop(&z_mat, &means, &scales, has_const_intercept, y_binary, &mut beta_z)?;

    // Recompute unpenalized log-likelihood & Fisher information covariance matrix I_z(theta)^{-1}
    // in standardized coordinates (McCullagh & Nelder 1989, §2.5 & §4.3; Albert & Anderson 1984)
    // and back-transform Cov(beta) = J I_z^{-1} J^T so shifted predictors never fail conditioning.
    let (ll_unpen, probs_final, _resids_final, weights_final) = eval_logistic_ll(&z_mat, y_binary, &beta_z, 0.0, usize::from(has_const_intercept));
    let info_z_mat = accumulate_weighted_xtx(&z_mat, &weights_final)?;
    let cov_z = invert_glm_fisher_information(&info_z_mat, &diag_null_z, converged)?;
    let cov_canonical = transform_cov_from_standardized(&cov_z, &means, &scales, has_const_intercept)?;
    let (cov_z_effective, cov_effective) = if dispersion_mode == GlmDispersionMode::RobustSandwich {
        let score_res: Vec<f64> = y_binary.iter().zip(probs_final.iter()).map(|(&y, &pr)| y - pr).collect();
        let hc1 = nf / ((n - p).max(1) as f64);
        let cov_z_sand = compute_glm_sandwich_cov(&z_mat, &score_res, &cov_z, hc1)?;
        let cov_eff = transform_cov_from_standardized(&cov_z_sand, &means, &scales, has_const_intercept)?;
        (cov_z_sand, cov_eff)
    } else {
        (cov_z.clone(), cov_canonical.clone())
    };

    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    let vifs = if compute_vif { compute_vifs(x, None, has_const_intercept, &vec![false; p]) } else { vec![None; p] };
    let se_effective = se_from_standardized_cov(&cov_z_effective, &means, &scales, has_const_intercept);
    let se_canonical = se_from_standardized_cov(&cov_z, &means, &scales, has_const_intercept);

    let (beta_cis, used_profile_ci) = resolve_glm_beta_cis(
        &beta,
        &se_effective,
        z_crit,
        ci_method == RegressionCiMethod::ProfileLikelihood && dispersion_mode == GlmDispersionMode::Canonical && converged && !separation_detected,
        || match profile_ci_logistic_cancellable(x, y_binary, &beta, &se_canonical, ll_unpen, confidence, cancelled) {
            Ok(v) => Ok(v),
            Err(CancellableStatsError::Stats(e)) => Err(e),
            Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "glm_profile_ci_cancelled" }),
        },
    )?;
    let terms = build_glm_term_estimates(term_names, &beta, &se_effective, &beta_cis, &vifs, None)?;

    let dev_resid = (-2.0 * ll_unpen).max(0.0);
    let lr_chi2 = (dev_null - dev_resid).max(0.0);
    let lr_df = if has_const_intercept { (p - 1).max(1) as f64 } else { p as f64 };
    let lr_p = chi2_sf(lr_chi2, lr_df)?;

    let pf = p as f64;
    let aic = dev_resid + 2.0 * pf;
    let aicc = if nf - pf - 1.0 > 0.0 { aic + (2.0 * pf * (pf + 1.0)) / (nf - pf - 1.0) } else { f64::INFINITY };
    let bic = dev_resid + pf * nf.ln();

    let mcfadden_r2 = if dev_null > 0.0 { (1.0 - dev_resid / dev_null).clamp_or_lo(0.0, 1.0) } else { 0.0 };
    let cox_snell = (1.0 - (2.0 * (ll_null - ll_unpen) / nf).exp()).clamp_or_lo(0.0, 1.0);
    let max_r2 = 1.0 - (2.0 * ll_null / nf).exp();
    let nagelkerke_r2 = if max_r2 > 0.0 { (cox_snell / max_r2).clamp_or_lo(0.0, 1.0) } else { 0.0 };

    let mean_p1: f64 = probs_final.iter().zip(y_binary.iter()).filter(|(_, y)| **y == 1.0).map(|(pr, _)| *pr).sum::<f64>() / (n_events as f64);
    let mean_p0: f64 = probs_final.iter().zip(y_binary.iter()).filter(|(_, y)| **y == 0.0).map(|(pr, _)| *pr).sum::<f64>() / ((n - n_events) as f64);
    let tjur_r2 = (mean_p1 - mean_p0).clamp_or_lo(0.0, 1.0);

    let (hl_chi2, hl_df, hl_p, hl_bins) = hosmer_lemeshow_test(y_binary, &probs_final, 10)?;

    let ctrls: Vec<f64> = probs_final.iter().zip(y_binary.iter()).filter(|(_, y)| **y == 0.0).map(|(p, _)| *p).collect();
    let cases: Vec<f64> = probs_final.iter().zip(y_binary.iter()).filter(|(_, y)| **y == 1.0).map(|(p, _)| *p).collect();
    let roc = roc_curve_analysis(&ctrls, &cases, RocCiMethod::DeLong, confidence).ok();
    let roc_auc = roc.as_ref().map(|r| r.auc);

    let result = MultipleLogisticResult {
        n,
        n_events,
        converged,
        separation_detected,
        terms,
        log_lik_null: ll_null,
        log_lik_model: ll_unpen,
        deviance_null: dev_null,
        deviance_residual: dev_resid,
        lr_chi2,
        lr_df,
        lr_p,
        aic,
        aicc,
        bic,
        mcfadden_r2,
        nagelkerke_r2,
        tjur_r2,
        hosmer_lemeshow_chi2: hl_chi2,
        hosmer_lemeshow_df: hl_df,
        hosmer_lemeshow_p: hl_p,
        roc_auc,
        predicted_probs: probs_final,
    };
    Ok(LogisticFitBundle { result, cov_canonical, cov_effective, beta_cis, used_profile_ci, cox_snell_r2: cox_snell, roc, hl_bins })
}

pub(super) fn resolve_glm_beta_cis(
    beta: &[f64],
    se_effective: &[f64],
    crit_val: f64,
    try_profile: bool,
    compute_profile: impl FnOnce() -> Result<Vec<(f64, f64)>, StatsError>,
) -> Result<(Vec<(f64, f64)>, bool), StatsError> {
    if try_profile {
        let prof = compute_profile()?;
        if prof.iter().all(|&(lo, hi)| !lo.is_nan() && !hi.is_nan()) {
            return Ok((prof, true));
        }
    }
    let wald: Vec<(f64, f64)> = beta.iter().zip(se_effective.iter()).map(|(&b, &se)| (b - crit_val * se, b + crit_val * se)).collect();
    Ok((wald, false))
}

pub(super) fn build_glm_term_estimates(
    term_names: &[String],
    beta: &[f64],
    se_effective: &[f64],
    beta_cis: &[(f64, f64)],
    vifs: &[Option<f64>],
    student_t_df: Option<f64>,
) -> Result<Vec<GlmTermEstimate>, StatsError> {
    let mut terms = Vec::with_capacity(beta.len());
    for j in 0..beta.len() {
        let se = se_effective[j];
        let (stat, p_val) = if !se.is_finite() {
            (f64::NAN, f64::NAN)
        } else if se > 0.0 {
            let stat = beta[j] / se;
            let p_val = match student_t_df {
                Some(df) => student_t_two_sided_p(stat, df)?,
                None => norm_two_sided_p(stat),
            };
            (stat, p_val)
        } else if beta[j].abs() > 0.0 {
            (beta[j].signum() * f64::INFINITY, 0.0)
        } else {
            (0.0, 1.0)
        };
        terms.push(GlmTermEstimate {
            name: term_names[j].clone(),
            beta: beta[j],
            se,
            z_statistic: stat,
            p_value: p_val,
            exp_beta: beta[j].exp(),
            exp_beta_ci: (beta_cis[j].0.exp(), beta_cis[j].1.exp()),
            vif: vifs[j],
        });
    }
    Ok(terms)
}

fn hosmer_lemeshow_test(y: &[f64], probs: &[f64], g_groups: usize) -> Result<(f64, f64, f64, Vec<HosmerLemeshowBin>), StatsError> {
    let bins = compute_hosmer_lemeshow_bins(y, probs, g_groups);
    if bins.len() < 3 {
        return Ok((f64::NAN, f64::NAN, f64::NAN, bins));
    }
    let mut chi2 = 0.0_f64;
    let mut actual_bins = 0_usize;
    for bin in &bins {
        let nb = bin.count as f64;
        let e1 = bin.expected_events;
        let o1 = bin.observed_events;
        let pi_bar = (e1 / nb).clamp_or_lo(1e-12, 1.0 - 1e-12);
        let denom = nb * pi_bar * (1.0 - pi_bar);
        if denom > 0.0 {
            chi2 += (o1 - e1).powi(2) / denom;
            actual_bins += 1;
        }
    }
    if actual_bins < 3 {
        return Ok((f64::NAN, f64::NAN, f64::NAN, bins));
    }
    let df = (actual_bins - 2) as f64;
    let p_val = chi2_sf(chi2, df)?;
    Ok((chi2, df, p_val, bins))
}

pub(super) fn fisher_null_diagonal(x: &DenseMatrix, w_null: f64) -> Vec<f64> {
    let n = x.nrows();
    let p = x.ncols();
    let mut diag = vec![0.0_f64; p];
    for (j, slot) in diag.iter_mut().enumerate() {
        let mut ss = NeumaierSum::new();
        for r in 0..n {
            let xrj = x.get(r, j).unwrap_or(0.0);
            ss.add(xrj * xrj);
        }
        *slot = w_null * ss.total();
    }
    diag
}

/// Invert the observed/expected GLM Fisher information matrix `I(beta) = X^T W X` (McCullagh &
/// Nelder 1989, §2.5), returning [`curvebook_math::MathError::SingularMatrix`] whenever `I(beta)`
/// is rank-deficient or, for a fit that did not converge, suffers Fisher-weight collapse relative to
/// the intercept-only baseline. A converged maximum can have little information per predictor when
/// one row dominates its variance, so only its pivots are checked.
pub(super) fn invert_glm_fisher_information(info_mat: &DenseMatrix, diag_null: &[f64], converged: bool) -> Result<DenseMatrix, StatsError> {
    let diag_floor_ratio = if converged { 0.0 } else { 1e-8 };
    let p = info_mat.nrows();
    if let Ok(chol) = cholesky(info_mat) {
        let well_conditioned = (0..p).all(|j| {
            let dn = diag_null.get(j).copied().unwrap_or(0.0);
            let dc = info_mat.get(j, j).unwrap_or(0.0);
            let piv = chol.l().get(j, j).unwrap_or(0.0);
            let piv_sq = piv * piv;
            dn.is_finite() && dn > 0.0 && dc.is_finite() && dc > diag_floor_ratio * dn && piv.is_finite() && piv_sq > 1e-10 * dc
        });
        if well_conditioned && let Ok(inv) = chol.inverse() {
            return Ok(inv);
        }
    }
    let eff_rank = svd(info_mat).map(|s| s.rank().min(p.saturating_sub(1))).unwrap_or(0);
    Err(StatsError::Math(curvebook_math::MathError::SingularMatrix { rank: eff_rank, expected_rank: p }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_logistic_separation_distinguishes_complete_quasi_complete_and_overlap() {
        // Complete separation: y = 0 for x < 0, y = 1 for x > 0 (Albert & Anderson 1984).
        let x_complete = DenseMatrix::from_row_major(6, 2, vec![1.0, -3.0, 1.0, -2.0, 1.0, -1.0, 1.0, 1.0, 1.0, 2.0, 1.0, 3.0]).unwrap();
        let y_sep = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        assert!(has_logistic_separation(&x_complete, &y_sep, &[0.0, 1.0], true));
        assert!(has_logistic_separation(&x_complete, &y_sep, &[0.0, -1.0], true));

        // Quasi-complete separation: boundary tie at x = 0 shared by both classes, no strict overlap.
        let x_quasi = DenseMatrix::from_row_major(6, 2, vec![1.0, -2.0, 1.0, -1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 2.0]).unwrap();
        assert!(has_logistic_separation(&x_quasi, &y_sep, &[0.0, 1.0], true));
        assert!(has_logistic_separation(&x_quasi, &y_sep, &[0.0, -1.0], true));

        // Overlapping classes: strict interleaving of y = 0 and y = 1 along predictor.
        let y_overlap = [0.0, 1.0, 0.0, 1.0, 0.0, 1.0];
        assert!(!has_logistic_separation(&x_complete, &y_overlap, &[0.0, 1.0], true));
        assert!(!has_logistic_separation(&x_complete, &y_overlap, &[0.0, -1.0], true));

        // CB-1584: No-intercept model with all positive X = 1..6 and y = [0,0,0,1,1,1] is NOT separated at 0.
        let x_pos_noint = DenseMatrix::from_row_major(6, 1, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
        assert!(!has_logistic_separation(&x_pos_noint, &y_sep, &[1.0], false));
        // No-intercept model with opposite-sign X = [-3,-2,-1,1,2,3] IS separated at 0.
        let x_signed_noint = DenseMatrix::from_row_major(6, 1, vec![-3.0, -2.0, -1.0, 1.0, 2.0, 3.0]).unwrap();
        assert!(has_logistic_separation(&x_signed_noint, &y_sep, &[1.0], false));

        // Degenerate directions: zero span, non-finite direction, or constant-only predictor.
        assert!(!has_logistic_separation(&x_complete, &y_sep, &[0.0, 0.0], true));
        assert!(!has_logistic_separation(&x_complete, &y_sep, &[1.0, 0.0], true));
        assert!(!has_logistic_separation(&x_complete, &y_sep, &[0.0, f64::NAN], true));
        assert!(!has_logistic_separation(&x_complete, &y_sep, &[0.0, f64::INFINITY], true));
    }
}

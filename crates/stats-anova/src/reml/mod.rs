//! Mixed-effects REML for random-intercept and multiple-variance-component models, with
//! Satterthwaite and Kenward–Roger denominator degrees of freedom for fixed-effect Wald tests.
//!
//! References:
//! - Patterson, H. D., & Thompson, R. (1971). Recovery of inter-block information when block sizes
//!   are unequal. *Biometrika* 58(3):545–554. doi:10.1093/biomet/58.3.545
//! - Gilmour, A. R., Thompson, R., & Cullis, B. R. (1995). Average Information REML: an efficient
//!   algorithm for variance parameter estimation in linear mixed models. *Biometrics*
//!   51(4):1440–1450. doi:10.2307/2533274
//! - Self, S. G., & Liang, K.-Y. (1987). Asymptotic properties of maximum likelihood estimators and
//!   likelihood ratio tests under nonstandard conditions. *Journal of the American Statistical
//!   Association* 82(398):605–610. doi:10.1080/01621459.1987.10478472
//! - Satterthwaite, F. E. (1946). An approximate distribution of estimates of variance components.
//!   *Biometrics Bulletin* 2(6):110–114. doi:10.2307/3002019
//! - Giesbrecht, F. G., & Burns, J. C. (1985). Two-stage analysis based on a mixed model:
//!   large-sample asymptotic theory and small-sample simulation results. *Biometrics*
//!   41(2):477–486. doi:10.2307/2530872
//! - Kenward, M. G., & Roger, J. H. (1997). Small sample inference for fixed effects from
//!   restricted maximum likelihood. *Biometrics* 53(3):983–997. doi:10.2307/2533558
//! - Fai, A. H.-T., & Cornelius, P. L. (1996). Approximate F-tests of multiple degree of freedom
//!   hypotheses in generalized least squares analyses of unbalanced split-plot experiments.
//!   *Journal of Statistical Computation and Simulation* 54(4):363–378. doi:10.1080/00949659608811740
//! - Wolfinger, R. (1993). Covariance structure selection in general mixed models.
//!   *Communications in Statistics - Simulation and Computation* 22(4):1079–1106.
//!   doi:10.1080/03610919308813143
//! - Pinheiro, J. C., & Bates, D. M. (2000). *Mixed-Effects Models in S and S-PLUS*. Springer.
//! - Kenward, M. G., & Roger, J. H. (2009). An improved approximation to the precision of fixed
//!   effects from restricted maximum likelihood. *Computational Statistics & Data Analysis*
//!   53(7):2583–2595. doi:10.1016/j.csda.2008.12.013

use std::borrow::Cow;

use curvebook_doc::MixedModelDfMethod;
use curvebook_math::SafeClamp;
use curvebook_math::dist::f_sf;
use curvebook_math::linalg::{DenseMatrix, cholesky, solve_linear_least_squares, sym_eigen};
use curvebook_math::sum::{NeumaierSum, SummaryMoments, scaled_norm2};

use crate::effect_sizes::{clamp_ss_roundoff, constant_response};
use crate::factorial::checked_dense_vec;
use crate::results::FactorialAnovaTerm;
use curvebook_stats_core::error::StatsError;

/// Upper bound on $u = \ln(1 + \sigma_u^2 / \sigma_e^2)$ for random-intercept REML profile search
/// ($\tau \le e^{36} - 1 \approx 4.3 \times 10^{15}$, supporting nested/clustered designs down to
/// near-zero technical replicate error without truncating high ICC regimes).
pub(super) const REML_LOG1P_TAU_MAX: f64 = 36.0;

/// Bound on transformed lag-1 autocorrelation $\eta = \operatorname{atanh}(\rho)$ for AR(1) REML
/// ($|\rho| \le \tanh(5.0) \approx 0.9999092$, preserving strict positive definiteness of $R(\rho)$).
pub(super) const AR1_ETA_MAX: f64 = 5.0;

/// Default maximum golden-section iterations for AR(1) profile REML optimization.
pub(super) const AR1_DEFAULT_MAX_ITERS: usize = 80;

mod ar1;
mod multi_vc;
mod random_intercept;

pub(crate) use ar1::fit_ar1_rm_reml_with_options_and_core;
pub use ar1::{Ar1RemlSpec, fit_ar1_rm_reml, fit_ar1_rm_reml_with_df_method, fit_ar1_rm_reml_with_options};

pub(crate) struct LongitudinalRemlInput<'a> {
    pub(crate) x: &'a DenseMatrix,
    pub(crate) y: &'a [f64],
    pub(crate) cluster_ids: &'a [usize],
    pub(crate) timepoint_ids: &'a [usize],
    pub(crate) timepoint_labels: &'a [String],
    pub(crate) terms: &'a [(&'a str, usize, usize)],
    pub(crate) compact_timepoints: bool,
    pub(crate) context: &'static str,
}
pub(crate) use multi_vc::{cluster_ids_to_g_matrix, fit_multi_vc_reml_with_policy_and_core};
pub use multi_vc::{fit_multi_vc_reml, fit_multi_vc_reml_with_df_method, fit_multi_vc_reml_with_policy};
pub use random_intercept::{fit_random_intercept_reml, fit_random_intercept_reml_with_df_method, fit_random_intercept_reml_with_policy};
pub(crate) use random_intercept::{fit_random_intercept_reml_with_method_and_core, fit_random_intercept_reml_with_policy_and_core};

/// Compute REML AIC and BIC (Wolfinger 1993; Pinheiro & Bates 2000, §2.4.2) from CurveBook's
/// constant-omitted REML log-likelihood `reml_log_lik = -0.5 * (ln|V| + ln|X^T V^{-1} X| + r^T V^{-1} r)`.
/// Restores the `-0.5 * (N - p) * ln(2*pi)` Gaussian constant so that
/// `AIC = -2 * ell_REML_full + 2 * k_total` and `BIC = -2 * ell_REML_full + ln(N - p) * k_total`
/// are directly comparable across covariance structures fitted to the same fixed effects
/// (`k_total = p_eff + n_cov_params`).
/// Restore the Gaussian `-0.5 * (N - p) * ln(2*pi)` constant onto CurveBook's constant-omitted REML log-likelihood.
pub(crate) fn reml_full_log_lik(reml_log_lik: f64, n_minus_p: f64) -> f64 {
    reml_log_lik - 0.5 * n_minus_p * std::f64::consts::TAU.ln()
}

pub(crate) fn reml_aic_bic(reml_log_lik: f64, n_minus_p: f64, p_eff: usize, n_cov_params: usize) -> (f64, f64) {
    let ll_full = reml_full_log_lik(reml_log_lik, n_minus_p);
    let k_total = (p_eff + n_cov_params) as f64;
    let aic = -2.0 * ll_full + 2.0 * k_total;
    let bic = -2.0 * ll_full + n_minus_p.max(1.0).ln() * k_total;
    (aic, bic)
}

pub(crate) struct RiClusterStats {
    pub(crate) m_c: f64,
    pub(crate) y_bar: f64,
    pub(crate) x_bar: Vec<f64>,
    pub(crate) xy_within: Vec<f64>,
    pub(crate) xx_within: Vec<f64>,
    pub(crate) within_rows: Vec<(Vec<f64>, f64)>,
}

#[derive(Debug, Clone)]
pub(crate) enum RemlTermContrast {
    /// Contiguous coordinate slice `beta_red[start..start+len] = 0` (exact when `rank(X) == p`).
    Slice { name: String, start: usize, len: usize },
    /// Explicit estimable Type III contrast matrix `L` (`q x p_eff`) mapped to the reduced basis
    /// (`q == 0` marks an unestimable term emitting `df = 0, F = None, P = None`).
    Matrix { name: String, l_mat: DenseMatrix },
}

pub(crate) enum RemlFisherQ {
    Grid(Vec<Vec<DenseMatrix>>),
    Contracted(DenseMatrix),
    None,
}

pub(crate) struct OwnedRemlFisherMats {
    pub(crate) info_e: DenseMatrix,
    pub(crate) w_info_inv: Option<DenseMatrix>,
    pub(crate) m_mats: Vec<DenseMatrix>,
    pub(crate) q_term: RemlFisherQ,
}

pub(crate) struct KrTermContext<'a> {
    pub(crate) phi: &'a DenseMatrix,
    pub(crate) phi_a: &'a DenseMatrix,
    pub(crate) beta: &'a [f64],
    pub(crate) sigma2_e: f64,
    pub(crate) w_info_inv: &'a DenseMatrix,
    pub(crate) phi_m_phi: &'a [DenseMatrix],
    pub(crate) n_minus_p: f64,
}

pub(crate) struct MultiVcEvalState {
    pub(crate) ll: f64,
    pub(crate) score: Vec<f64>,
    pub(crate) ai: DenseMatrix,
    pub(crate) beta: Vec<f64>,
    pub(crate) phi: DenseMatrix,
    pub(crate) p_mat: DenseMatrix,
    pub(crate) vir: Vec<f64>,
}

pub(crate) fn symmetrize_dense(m: &DenseMatrix) -> Result<DenseMatrix, StatsError> {
    let nr = m.nrows();
    let nc = m.ncols();
    if nr != nc {
        return Err(StatsError::DimensionMismatch { expected: nr, actual: nc });
    }
    let mut data = checked_dense_vec(nr, nr)?;
    for i in 0..nr {
        data[i * nr + i] = m.get(i, i).unwrap_or(0.0);
        for j in (i + 1)..nr {
            let v = 0.5 * (m.get(i, j).unwrap_or(0.0) + m.get(j, i).unwrap_or(0.0));
            data[i * nr + j] = v;
            data[j * nr + i] = v;
        }
    }
    Ok(DenseMatrix::from_row_major(nr, nr, data)?)
}

pub(crate) fn scale_dense(m: &DenseMatrix, factor: f64) -> Result<DenseMatrix, StatsError> {
    let data: Vec<f64> = m.as_slice().iter().map(|&v| v * factor).collect();
    Ok(DenseMatrix::from_row_major(m.nrows(), m.ncols(), data)?)
}

pub(crate) fn trace_product(a: &DenseMatrix, b: &DenseMatrix) -> f64 {
    let n = a.nrows().min(b.ncols());
    let k = a.ncols().min(b.nrows());
    let mut acc = NeumaierSum::new();
    for i in 0..n {
        for j in 0..k {
            acc.add(a.get(i, j).unwrap_or(0.0) * b.get(j, i).unwrap_or(0.0));
        }
    }
    acc.total()
}

pub(crate) fn subblock_dense(m: &DenseMatrix, start: usize, len: usize) -> Result<DenseMatrix, StatsError> {
    let mut data = Vec::with_capacity(len * len);
    for r in 0..len {
        for c in 0..len {
            data.push(m.get(start + r, start + c).unwrap_or(0.0));
        }
    }
    Ok(DenseMatrix::from_row_major(len, len, data)?)
}

pub(crate) fn invert_reml_info(info: &DenseMatrix) -> Result<DenseMatrix, StatsError> {
    let sym = symmetrize_dense(info)?;
    let r = sym.nrows();
    // Diagonal equilibration prevents ill-conditioned variance-component scaling (large tau)
    // from triggering false singularity fallback or dropping small Fisher eigenvalues.
    let diag_scale: Vec<f64> = (0..r)
        .map(|i| {
            let v = sym.get(i, i).unwrap_or(0.0);
            if v > 0.0 { v.sqrt() } else { 0.0 }
        })
        .collect();
    let mut scaled_data = vec![0.0_f64; r * r];
    for i in 0..r {
        if diag_scale[i] == 0.0 {
            continue;
        }
        for j in 0..r {
            if diag_scale[j] == 0.0 {
                continue;
            }
            scaled_data[i * r + j] = sym.get(i, j).unwrap_or(0.0) / (diag_scale[i] * diag_scale[j]);
        }
    }
    let scaled = DenseMatrix::from_row_major(r, r, scaled_data)?;
    let scaled_inv = if let Ok(chol) = cholesky(&scaled)
        && let Ok(inv) = chol.inverse()
    {
        inv
    } else {
        let eig = sym_eigen(&scaled)?;
        let max_ev = eig.eigenvalues.iter().copied().fold(0.0_f64, f64::max);
        let tol = 1e-12 * max_ev.max(1e-30);
        let mut inv_data = vec![0.0_f64; r * r];
        for (k, &ev) in eig.eigenvalues.iter().enumerate() {
            if ev <= tol {
                continue;
            }
            let inv_ev = 1.0 / ev;
            for i in 0..r {
                let qi = eig.eigenvectors.get(i, k).unwrap_or(0.0);
                for j in i..r {
                    let qj = eig.eigenvectors.get(j, k).unwrap_or(0.0);
                    let delta = qi * qj * inv_ev;
                    inv_data[i * r + j] += delta;
                    if i != j {
                        inv_data[j * r + i] += delta;
                    }
                }
            }
        }
        DenseMatrix::from_row_major(r, r, inv_data)?
    };

    let mut inv_data = vec![0.0_f64; r * r];
    for i in 0..r {
        if diag_scale[i] == 0.0 {
            continue;
        }
        for j in 0..r {
            if diag_scale[j] == 0.0 {
                continue;
            }
            inv_data[i * r + j] = scaled_inv.get(i, j).unwrap_or(0.0) / (diag_scale[i] * diag_scale[j]);
        }
    }
    Ok(DenseMatrix::from_row_major(r, r, inv_data)?)
}

pub(crate) fn ri_precompute_clusters(x: &DenseMatrix, y: &[f64], cluster_ids: &[usize]) -> Vec<RiClusterStats> {
    let p = x.ncols();
    let mut grouped = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    for (row_idx, &cid) in cluster_ids.iter().enumerate() {
        grouped.entry(cid).or_default().push(row_idx);
    }
    let mut clusters = Vec::with_capacity(grouped.len());
    for rows in grouped.into_values() {
        let m_c = rows.len() as f64;
        let mut sum_y = NeumaierSum::new();
        let mut sum_x = vec![NeumaierSum::new(); p];
        for &r in &rows {
            sum_y.add(y[r]);
            for (j, sx) in sum_x.iter_mut().enumerate() {
                sx.add(x.get(r, j).unwrap_or(0.0));
            }
        }
        let y_bar = sum_y.total() / m_c;
        let x_bar: Vec<f64> = sum_x.iter().map(|s| s.total() / m_c).collect();

        let mut xy_within = vec![0.0_f64; p];
        let mut xx_within = vec![0.0_f64; p * p];
        let mut within_rows = Vec::with_capacity(rows.len());
        for r in rows {
            let dy = y[r] - y_bar;
            let dx: Vec<f64> = x_bar.iter().enumerate().map(|(j, &xb)| x.get(r, j).unwrap_or(0.0) - xb).collect();
            for j in 0..p {
                let dxj = dx[j];
                xy_within[j] += dxj * dy;
                for k in j..p {
                    xx_within[j * p + k] += dxj * dx[k];
                }
            }
            within_rows.push((dx, dy));
        }
        for j in 0..p {
            for k in 0..j {
                xx_within[j * p + k] = xx_within[k * p + j];
            }
        }
        clusters.push(RiClusterStats { m_c, y_bar, x_bar, xy_within, xx_within, within_rows });
    }
    clusters
}

pub(crate) type RiProfileEval = (f64, f64, DenseMatrix, Vec<f64>);

pub(crate) fn ri_eval_profile(
    clusters: &[RiClusterStats],
    p: usize,
    n_minus_p: f64,
    tau_raw: f64,
    allow_negative: bool,
) -> Result<RiProfileEval, StatsError> {
    let tau = if allow_negative { tau_raw } else { tau_raw.max(0.0) };
    let mut xtvx = vec![0.0_f64; p * p];
    let mut xtvy = vec![0.0_f64; p];
    let mut ln_det_v = 0.0_f64;

    // Orthogonal within/between decomposition avoids catastrophic cancellation in V_c^{-1} = I - (tau / (1 + m_c * tau)) 1 1^T
    // when cluster means dominate within-cluster spread and tau is very large.
    for cl in clusters {
        let factor = 1.0 + cl.m_c * tau;
        if !factor.is_finite() || factor <= 1e-12 {
            return Err(StatsError::InvalidParameter { name: "reml_tau", value: tau });
        }
        let a_c = 1.0 / factor;
        let w_bet = cl.m_c * a_c;
        ln_det_v += factor.ln();
        for r_row in 0..p {
            xtvy[r_row] += cl.xy_within[r_row] + w_bet * cl.x_bar[r_row] * cl.y_bar;
            for c_col in r_row..p {
                xtvx[r_row * p + c_col] += cl.xx_within[r_row * p + c_col] + w_bet * cl.x_bar[r_row] * cl.x_bar[c_col];
            }
        }
    }
    for r_row in 0..p {
        for c_col in 0..r_row {
            xtvx[r_row * p + c_col] = xtvx[c_col * p + r_row];
        }
    }
    let xtvx_mat = DenseMatrix::from_row_major(p, p, xtvx)?;
    let chol_x = cholesky(&xtvx_mat)?;
    let ln_det_xtvx = chol_x.ln_det();
    let xtvx_inv = chol_x.inverse()?;
    let beta = chol_x.solve(&xtvy)?;

    let mut rss_acc = NeumaierSum::new();
    for cl in clusters {
        let a_c = 1.0 / (1.0 + cl.m_c * tau);
        let xb: f64 = cl.x_bar.iter().zip(beta.iter()).map(|(&x, &b)| x * b).sum();
        let r_bar = cl.y_bar - xb;
        rss_acc.add(cl.m_c * a_c * r_bar * r_bar);
        for (dx, dy) in &cl.within_rows {
            let dxb: f64 = dx.iter().zip(beta.iter()).map(|(&x, &b)| x * b).sum();
            let r_in = *dy - dxb;
            rss_acc.add(r_in * r_in);
        }
    }
    let rss = rss_acc.total();
    if !rss.is_finite() || rss <= 0.0 {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "reml_rss", value: rss }));
    }
    let sigma2_e = rss / n_minus_p;
    let ll = -0.5 * (n_minus_p * sigma2_e.ln() + ln_det_v + ln_det_xtvx + n_minus_p);
    Ok((ll, sigma2_e, xtvx_inv, beta))
}

pub(crate) fn ri_build_fisher_mats(
    clusters: &[RiClusterStats],
    p: usize,
    n_obs: usize,
    tau: f64,
    sigma2_e: f64,
    phi_rel: &DenseMatrix,
) -> Result<OwnedRemlFisherMats, StatsError> {
    let mut m0 = vec![0.0_f64; p * p];
    let mut m1 = vec![0.0_f64; p * p];
    let mut q00 = vec![0.0_f64; p * p];
    let mut q01 = vec![0.0_f64; p * p];
    let mut q11 = vec![0.0_f64; p * p];
    let mut sum_a2 = 0.0_f64;
    let mut sum_ma2 = 0.0_f64;
    let mut sum_m2a2 = 0.0_f64;

    for cl in clusters {
        let a_c = 1.0 / (1.0 + cl.m_c * tau);
        let a2 = a_c * a_c;
        let a3 = a2 * a_c;
        let w_m0 = cl.m_c * a2;
        let w_m1 = cl.m_c * cl.m_c * a2;
        let w_q00 = cl.m_c * a3;
        let w_q01 = cl.m_c * cl.m_c * a3;
        let w_q11 = w_q01 * cl.m_c;
        sum_a2 += a2;
        sum_ma2 += cl.m_c * a2;
        sum_m2a2 += cl.m_c * cl.m_c * a2;
        for r in 0..p {
            for c in r..p {
                let idx = r * p + c;
                let xx_in = cl.xx_within[idx];
                let xbar_rc = cl.x_bar[r] * cl.x_bar[c];
                m0[idx] += xx_in + w_m0 * xbar_rc;
                m1[idx] += w_m1 * xbar_rc;
                q00[idx] += xx_in + w_q00 * xbar_rc;
                q01[idx] += w_q01 * xbar_rc;
                q11[idx] += w_q11 * xbar_rc;
            }
        }
    }
    for mat in [&mut m0, &mut m1, &mut q00, &mut q01, &mut q11] {
        for r in 0..p {
            for c in 0..r {
                mat[r * p + c] = mat[c * p + r];
            }
        }
    }
    let m0_mat = DenseMatrix::from_row_major(p, p, m0)?;
    let m1_mat = DenseMatrix::from_row_major(p, p, m1)?;
    let q00_mat = DenseMatrix::from_row_major(p, p, q00)?;
    let q01_mat = DenseMatrix::from_row_major(p, p, q01)?;
    let q11_mat = DenseMatrix::from_row_major(p, p, q11)?;

    let tr_v2 = ((n_obs - clusters.len()) as f64) + sum_a2;
    let m_rel = [&m0_mat, &m1_mat];
    let q_rel = [[&q00_mat, &q01_mat], [&q01_mat, &q11_mat]];
    let tr_vg_vg = [[tr_v2, sum_ma2], [sum_ma2, sum_m2a2]];
    let mut ie_data = [0.0_f64; 4];
    for r in 0..2 {
        let pm_r = phi_rel.matmul(m_rel[r])?;
        for s in r..2 {
            let pm_s = phi_rel.matmul(m_rel[s])?;
            let ie_rs = 0.5 * (tr_vg_vg[r][s] - 2.0 * trace_product(phi_rel, q_rel[r][s]) + trace_product(&pm_r, &pm_s));
            ie_data[r * 2 + s] = ie_rs;
            ie_data[s * 2 + r] = ie_rs;
        }
    }
    let inv_s2 = 1.0 / sigma2_e;
    let inv_s4 = inv_s2 * inv_s2;
    let inv_s6 = inv_s4 * inv_s2;
    let info_e = scale_dense(&DenseMatrix::from_row_major(2, 2, ie_data.to_vec())?, inv_s4)?;
    let m_mats = vec![scale_dense(&m0_mat, inv_s4)?, scale_dense(&m1_mat, inv_s4)?];
    let q01_s = scale_dense(&q01_mat, inv_s6)?;
    let q_mats = vec![vec![scale_dense(&q00_mat, inv_s6)?, q01_s.clone()], vec![q01_s, scale_dense(&q11_mat, inv_s6)?]];
    Ok(OwnedRemlFisherMats { info_e, w_info_inv: None, m_mats, q_term: RemlFisherQ::Grid(q_mats) })
}

pub(crate) fn kr_scale_and_df(qf: f64, a1: f64, a2: f64, nu_sat: f64, n_minus_p: f64) -> (f64, f64) {
    if a2 <= 1e-14 || 1.0 - a2 / qf <= 1e-6 {
        return (1.0, nu_sat);
    }
    let b_kr = (a1 + 6.0 * a2) / (2.0 * qf);
    let g_kr = ((qf + 1.0) * a1 - (qf + 4.0) * a2) / ((qf + 2.0) * a2);
    let den_c = 3.0 * qf + 2.0 * (1.0 - g_kr);
    if den_c.abs() <= 1e-14 {
        return (1.0, nu_sat);
    }
    let c1 = g_kr / den_c;
    let c2 = (qf - g_kr) / den_c;
    let c3 = (qf + 2.0 - g_kr) / den_c;
    let e_star = 1.0 / (1.0 - a2 / qf);
    let v_num = 1.0 + c1 * b_kr;
    let v_den = (1.0 - c2 * b_kr).powi(2) * (1.0 - c3 * b_kr);
    if v_num <= 0.0 || v_den <= 1e-6 {
        return (1.0, nu_sat);
    }
    let v_star = (2.0 / qf) * (v_num / v_den);
    let rho = v_star / (2.0 * e_star * e_star);
    if qf * rho - 1.0 <= 1e-12 {
        return (1.0 / e_star, n_minus_p);
    }
    let nu_kr = (4.0 + (qf + 2.0) / (qf * rho - 1.0)).clamp_or_lo(1.0, n_minus_p);
    let lambda = if nu_kr > 2.0 { nu_kr / (e_star * (nu_kr - 2.0)) } else { 1.0 / e_star };
    (lambda.max(0.0), nu_kr)
}

pub(crate) struct KrSatTermPair {
    pub(crate) kr: FactorialAnovaTerm,
    pub(crate) sat: FactorialAnovaTerm,
    pub(crate) nu_sat: f64,
    pub(crate) nu_kr: f64,
}

pub(crate) fn build_wald_term(term_name: &str, qf: f64, f_val: f64, nu: f64, sigma2_e: f64) -> Result<FactorialAnovaTerm, StatsError> {
    let f_clean = f_val.max(0.0);
    let p_val = f_sf(f_clean, qf, nu)?;
    let ms = f_clean * sigma2_e;
    let part_eta = if qf * f_clean + nu > 0.0 { Some((qf * f_clean) / (qf * f_clean + nu)) } else { Some(0.0) };
    Ok(FactorialAnovaTerm {
        name: term_name.to_owned(),
        ss: ms * qf,
        df: qf,
        ms,
        f_statistic: Some(f_clean),
        p_value: Some(p_val),
        den_df: Some(nu),
        partial_eta_squared: part_eta,
        partial_eta_squared_ci: None,
        eta_squared: None,
    })
}

pub(crate) fn kr_single_term_df1(ctx: &KrTermContext<'_>, term_name: &str, col: usize) -> Result<KrSatTermPair, StatsError> {
    let v = ctx.phi.get(col, col).unwrap_or(0.0).max(0.0);
    let v_a_raw = ctx.phi_a.get(col, col).unwrap_or(v);
    let v_a = if v_a_raw > 1e-12 * v { v_a_raw } else { v };
    let b = ctx.beta[col];
    let f_from_var = |var: f64| -> f64 {
        if var > 0.0 {
            (b * b) / var
        } else if b != 0.0 {
            f64::INFINITY
        } else {
            0.0
        }
    };
    let f_kr = f_from_var(v_a);
    let f_sat = f_from_var(v);
    let nu = if ctx.phi_m_phi.is_empty() {
        ctx.n_minus_p
    } else {
        let mut grad = Vec::with_capacity(ctx.phi_m_phi.len());
        for pmp in ctx.phi_m_phi {
            grad.push(pmp.get(col, col).unwrap_or(0.0));
        }
        let wg = ctx.w_info_inv.matvec(&grad)?;
        let denom: f64 = grad.iter().zip(wg.iter()).map(|(&a, &c)| a * c).sum();
        if denom > 1e-30 * v * v { (2.0 * v * v / denom).clamp_or_lo(1.0, ctx.n_minus_p) } else { ctx.n_minus_p }
    };
    let kr = build_wald_term(term_name, 1.0, f_kr, nu, ctx.sigma2_e)?;
    let sat = build_wald_term(term_name, 1.0, f_sat, nu, ctx.sigma2_e)?;
    Ok(KrSatTermPair { kr, sat, nu_sat: nu, nu_kr: nu })
}

pub(crate) fn kr_single_contrast_df1(ctx: &KrTermContext<'_>, term_name: &str, l_vec: &[f64]) -> Result<KrSatTermPair, StatsError> {
    let phi_l = ctx.phi.matvec(l_vec)?;
    let v: f64 = l_vec.iter().zip(phi_l.iter()).map(|(&a, &b)| a * b).sum::<f64>().max(0.0);
    let phi_a_l = ctx.phi_a.matvec(l_vec)?;
    let v_a_raw: f64 = l_vec.iter().zip(phi_a_l.iter()).map(|(&a, &b)| a * b).sum();
    let v_a = if v_a_raw > 1e-12 * v { v_a_raw } else { v };
    let b: f64 = l_vec.iter().zip(ctx.beta.iter()).map(|(&a, &c)| a * c).sum();
    let f_from_var = |var: f64| -> f64 {
        if var > 0.0 {
            (b * b) / var
        } else if b != 0.0 {
            f64::INFINITY
        } else {
            0.0
        }
    };
    let f_kr = f_from_var(v_a);
    let f_sat = f_from_var(v);
    let nu = if ctx.phi_m_phi.is_empty() {
        ctx.n_minus_p
    } else {
        let mut grad = Vec::with_capacity(ctx.phi_m_phi.len());
        for pmp in ctx.phi_m_phi {
            let pmp_l = pmp.matvec(l_vec)?;
            grad.push(l_vec.iter().zip(pmp_l.iter()).map(|(&a, &c)| a * c).sum());
        }
        let wg = ctx.w_info_inv.matvec(&grad)?;
        let denom: f64 = grad.iter().zip(wg.iter()).map(|(&a, &c)| a * c).sum();
        if denom > 1e-30 * v * v { (2.0 * v * v / denom).clamp_or_lo(1.0, ctx.n_minus_p) } else { ctx.n_minus_p }
    };
    let kr = build_wald_term(term_name, 1.0, f_kr, nu, ctx.sigma2_e)?;
    let sat = build_wald_term(term_name, 1.0, f_sat, nu, ctx.sigma2_e)?;
    Ok(KrSatTermPair { kr, sat, nu_sat: nu, nu_kr: nu })
}

fn kr_multi_from_projected(
    ctx: &KrTermContext<'_>,
    term_name: &str,
    beta_sub: &[f64],
    sigma: &DenseMatrix,
    sigma_a: &DenseMatrix,
    d_mats: &[DenseMatrix],
) -> Result<KrSatTermPair, StatsError> {
    let q = beta_sub.len();
    let qf = q as f64;
    let inv_a = match cholesky(sigma_a).and_then(|c| c.inverse()) {
        Ok(inv) => inv,
        Err(_) => invert_reml_info(sigma_a)?,
    };
    let inv_b = inv_a.matvec(beta_sub)?;
    let quad: f64 = beta_sub.iter().zip(inv_b.iter()).map(|(&b, &ib)| b * ib).sum();
    let f_raw = (quad / qf).max(0.0);

    let sigma_inv = invert_reml_info(sigma)?;
    let inv_b_sat = sigma_inv.matvec(beta_sub)?;
    let quad_sat: f64 = beta_sub.iter().zip(inv_b_sat.iter()).map(|(&b, &ib)| b * ib).sum();
    let f_sat = (quad_sat / qf).max(0.0);

    let n_vc = d_mats.len();
    if n_vc == 0 {
        let kr = build_wald_term(term_name, qf, f_raw, ctx.n_minus_p, ctx.sigma2_e)?;
        let sat = build_wald_term(term_name, qf, f_sat, ctx.n_minus_p, ctx.sigma2_e)?;
        return Ok(KrSatTermPair { kr, sat, nu_sat: ctx.n_minus_p, nu_kr: ctx.n_minus_p });
    }

    // Fai & Cornelius (1996) Satterthwaite df via spectral decomposition of L Phi L^T.
    let eig = sym_eigen(sigma)?;
    let max_ev = eig.eigenvalues.iter().copied().fold(0.0_f64, f64::max);
    let mut nu_modes = Vec::with_capacity(q);
    for m in 0..q {
        let v_m = eig.eigenvalues[m];
        if max_ev <= 0.0 || v_m <= 1e-12 * max_ev {
            nu_modes.push(ctx.n_minus_p);
            continue;
        }
        let mut u_m = Vec::with_capacity(q);
        for r in 0..q {
            u_m.push(eig.eigenvectors.get(r, m).unwrap_or(0.0));
        }
        let mut grad_m_norm = Vec::with_capacity(n_vc);
        for d_sub in d_mats {
            let sv = d_sub.matvec(&u_m)?;
            let g_r: f64 = u_m.iter().zip(sv.iter()).map(|(&a, &b)| a * b).sum();
            grad_m_norm.push(g_r / v_m);
        }
        let wg = ctx.w_info_inv.matvec(&grad_m_norm)?;
        let denom_norm: f64 = grad_m_norm.iter().zip(wg.iter()).map(|(&a, &b)| a * b).sum();
        let nu_m = if denom_norm > 1e-30 { 2.0 / denom_norm } else { ctx.n_minus_p };
        nu_modes.push(nu_m);
    }
    let nu_sat = if nu_modes.iter().all(|&nm| nm > 2.0) {
        let e_fc: f64 = nu_modes.iter().map(|&nm| nm / (nm - 2.0)).sum();
        if e_fc > qf + 1e-12 { (2.0 * e_fc / (e_fc - qf)).clamp_or_lo(1.0, ctx.n_minus_p) } else { ctx.n_minus_p }
    } else {
        nu_modes.iter().copied().fold(ctx.n_minus_p, f64::min).clamp_or_lo(1.0, ctx.n_minus_p)
    };

    // Kenward & Roger (1997, Biometrics 53:985 Eq. (6)) scaled F* and denominator df.
    let mut t_mats = Vec::with_capacity(n_vc);
    let mut tr_t = Vec::with_capacity(n_vc);
    for d_sub in d_mats {
        let ti = sigma_inv.matmul(d_sub)?;
        let mut tr = 0.0_f64;
        for k in 0..q {
            tr += ti.get(k, k).unwrap_or(0.0);
        }
        tr_t.push(tr);
        t_mats.push(ti);
    }
    let mut a1 = 0.0_f64;
    let mut a2 = 0.0_f64;
    for i in 0..n_vc {
        for j in 0..n_vc {
            let wij = ctx.w_info_inv.get(i, j).unwrap_or(0.0);
            a1 += wij * tr_t[i] * tr_t[j];
            a2 += wij * trace_product(&t_mats[i], &t_mats[j]);
        }
    }
    let (lambda_kr, nu_kr) = kr_scale_and_df(qf, a1, a2, nu_sat, ctx.n_minus_p);
    let f_kr = (lambda_kr * f_raw).max(0.0);
    let kr = build_wald_term(term_name, qf, f_kr, nu_kr, ctx.sigma2_e)?;
    let sat = build_wald_term(term_name, qf, f_sat, nu_sat, ctx.sigma2_e)?;
    Ok(KrSatTermPair { kr, sat, nu_sat, nu_kr })
}

pub(crate) fn kr_multi_term_df(ctx: &KrTermContext<'_>, term_name: &str, start: usize, q: usize) -> Result<KrSatTermPair, StatsError> {
    let sigma = symmetrize_dense(&subblock_dense(ctx.phi, start, q)?)?;
    let sigma_a = symmetrize_dense(&subblock_dense(ctx.phi_a, start, q)?)?;
    let beta_sub = &ctx.beta[start..(start + q)];
    let mut d_mats = Vec::with_capacity(ctx.phi_m_phi.len());
    for pmp in ctx.phi_m_phi {
        d_mats.push(subblock_dense(pmp, start, q)?);
    }
    kr_multi_from_projected(ctx, term_name, beta_sub, &sigma, &sigma_a, &d_mats)
}

pub(crate) fn kr_multi_contrast_df(ctx: &KrTermContext<'_>, term_name: &str, l_mat: &DenseMatrix) -> Result<KrSatTermPair, StatsError> {
    let lt = l_mat.transpose();
    let sigma = symmetrize_dense(&l_mat.matmul(ctx.phi)?.matmul(&lt)?)?;
    let sigma_a = symmetrize_dense(&l_mat.matmul(ctx.phi_a)?.matmul(&lt)?)?;
    let beta_sub = l_mat.matvec(ctx.beta)?;
    let mut d_mats = Vec::with_capacity(ctx.phi_m_phi.len());
    for pmp in ctx.phi_m_phi {
        d_mats.push(symmetrize_dense(&l_mat.matmul(pmp)?.matmul(&lt)?)?);
    }
    kr_multi_from_projected(ctx, term_name, &beta_sub, &sigma, &sigma_a, &d_mats)
}

pub(crate) type RemlWaldTermsOut = (Vec<FactorialAnovaTerm>, Vec<f64>, Vec<f64>);

pub(crate) struct RemlContrastCore {
    pub(crate) beta: Vec<f64>,
    pub(crate) phi: DenseMatrix,
    pub(crate) phi_a: DenseMatrix,
    pub(crate) w_info_inv: DenseMatrix,
    pub(crate) phi_m_phi: Vec<DenseMatrix>,
    pub(crate) n_minus_p: f64,
    pub(crate) y_scale: f64,
    pub(crate) col_map: Vec<Option<usize>>,
    pub(crate) df_method: MixedModelDfMethod,
}

impl RemlContrastCore {
    /// Move the intercept (design column 0, always kept) back by the level that [`reml_response`]
    /// took off.
    pub(crate) fn restore_intercept(&mut self, level: f64) {
        if let Some(b0) = self.beta.first_mut() {
            *b0 += level / self.y_scale;
        }
    }
}

/// Response passed to a REML fit: exactly zero when it is constant at `level`, so that no Wald *F*
/// divides one rounding error by another.
pub(crate) fn reml_response(y: &[f64], constant_level: Option<f64>) -> Cow<'_, [f64]> {
    if constant_level.is_some() { Cow::Owned(vec![0.0; y.len()]) } else { Cow::Borrowed(y) }
}

/// Centered and scaled REML response together with zero-variance / constant-response flags.
pub(crate) struct PreparedRemlY {
    pub(crate) y_scaled: Vec<f64>,
    pub(crate) y_scale: f64,
    pub(crate) y_shift: f64,
    pub(crate) is_zero_variance: bool,
    pub(crate) constant_level: Option<f64>,
}

/// True when column 0 of `x_red` is an all-ones intercept column and no tested fixed-effect term
/// loads on column 0, so shifting `y` by a constant leaves every REML residual, variance
/// component, likelihood, and tested contrast mathematically invariant.
pub(crate) fn can_center_reml_intercept(x_red: &DenseMatrix, reduced_terms: &[RemlTermContrast]) -> bool {
    if x_red.ncols() == 0 || x_red.nrows() == 0 {
        return false;
    }
    if !(0..x_red.nrows()).all(|r| x_red.get(r, 0) == Some(1.0)) {
        return false;
    }
    reduced_terms.iter().all(|term| match term {
        RemlTermContrast::Slice { start, .. } => *start >= 1,
        RemlTermContrast::Matrix { l_mat, .. } => (0..l_mat.nrows()).all(|r| l_mat.get(r, 0).unwrap_or(0.0).abs() <= 1e-12),
    })
}

/// Center (when intercept-invariant) and scale `y` for REML fitting, detecting constant responses
/// (`varies_only_by_rounding`) and exact zero-residual OLS fits before entering profile REML.
pub(crate) fn prepare_reml_y(x_red: &DenseMatrix, y: &[f64], reduced_terms: &[RemlTermContrast]) -> Result<PreparedRemlY, StatsError> {
    let can_center = can_center_reml_intercept(x_red, reduced_terms);
    if let Some(level) = constant_response(y) {
        let y_shift = if can_center { level } else { 0.0 };
        let y_scaled = if can_center { vec![0.0; y.len()] } else { vec![level; y.len()] };
        return Ok(PreparedRemlY { y_scaled, y_scale: 1.0, y_shift, is_zero_variance: true, constant_level: Some(level) });
    }
    let y_moments = SummaryMoments::from_slice(y)?;
    let (y_s, y_m2) = y_moments.scaled_m2();
    let y_scale_raw = y_s * (y_m2 / (y.len() as f64)).sqrt();
    let y_scale = if y_scale_raw.is_finite() && y_scale_raw > 0.0 { y_scale_raw } else { 1.0 };
    // Center only when the intercept offset dwarfs the response spread (e.g. 1e12 + {0, 1, 2}):
    // unconditional mean subtraction introduces scale-dependent 1-ULP rounding across decimal
    // scales that shifts flat 1D profile-REML optima by ~sqrt(eps).
    let y_shift = if can_center && y_moments.mean.abs() > 1e3 * y_scale { y_moments.mean } else { 0.0 };
    let y_scaled: Vec<f64> = y.iter().map(|&v| (v - y_shift) / y_scale).collect();
    let max_abs = y_scaled.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    let is_zero_variance =
        solve_linear_least_squares(x_red, &y_scaled).map(|(sol, _)| clamp_ss_roundoff(sol.rss, max_abs, y_scaled.len()) == 0.0).unwrap_or(false);
    Ok(PreparedRemlY { y_scaled, y_scale, y_shift, is_zero_variance, constant_level: None })
}

/// Build fixed-effect Wald terms and contrast core for a zero-residual-variance REML fit without
/// fabricating positive residual variance or finite Gaussian log-likelihood / AIC / BIC.
pub(crate) fn build_zero_variance_reml_terms(
    x_red: &DenseMatrix,
    prep_y: &PreparedRemlY,
    reduced_terms: &[RemlTermContrast],
    col_map: Vec<Option<usize>>,
    n_minus_p: f64,
    df_method: MixedModelDfMethod,
) -> Result<(RemlWaldTermsOut, RemlContrastCore), StatsError> {
    let p_eff = x_red.ncols();
    let beta_scaled = if prep_y.constant_level.is_some() && prep_y.y_scaled.iter().all(|&v| v == 0.0) {
        vec![0.0; p_eff]
    } else {
        solve_linear_least_squares(x_red, &prep_y.y_scaled)?.0.coefficients
    };
    let beta_norm = scaled_norm2(&beta_scaled);
    let zero_tol = 64.0 * f64::EPSILON * beta_norm.max(1.0);

    let mut fixed_terms = Vec::with_capacity(reduced_terms.len());
    let mut satt_dfs = Vec::with_capacity(reduced_terms.len());
    let mut kr_dfs = Vec::with_capacity(reduced_terms.len());
    for term in reduced_terms {
        let (name, q_df, contrast_norm) = match term {
            RemlTermContrast::Slice { name, start, len } => {
                if *len == 0 || start.checked_add(*len).is_none_or(|end| end > p_eff) {
                    (name.as_str(), 0_usize, 0.0)
                } else {
                    (name.as_str(), *len, scaled_norm2(&beta_scaled[*start..(*start + *len)]))
                }
            }
            RemlTermContrast::Matrix { name, l_mat } => {
                let q = l_mat.nrows();
                if q == 0 || l_mat.ncols() != p_eff {
                    (name.as_str(), 0_usize, 0.0)
                } else {
                    let lb = l_mat.matvec(&beta_scaled)?;
                    (name.as_str(), q, scaled_norm2(&lb))
                }
            }
        };
        if q_df == 0 {
            fixed_terms.push(unestimable_wald_term(name));
            satt_dfs.push(f64::NAN);
            kr_dfs.push(f64::NAN);
            continue;
        }
        let (f_val, p_val, part_eta) = if prep_y.constant_level.is_some() {
            (0.0, 1.0, None)
        } else if contrast_norm <= zero_tol {
            (0.0, 1.0, Some(0.0))
        } else {
            (f64::INFINITY, 0.0, Some(1.0))
        };
        fixed_terms.push(FactorialAnovaTerm {
            name: name.to_owned(),
            ss: 0.0,
            df: q_df as f64,
            ms: 0.0,
            f_statistic: Some(f_val),
            p_value: Some(p_val),
            den_df: Some(n_minus_p),
            partial_eta_squared: part_eta,
            partial_eta_squared_ci: None,
            eta_squared: None,
        });
        satt_dfs.push(n_minus_p);
        kr_dfs.push(n_minus_p);
    }

    let zero_phi = DenseMatrix::zeros(p_eff, p_eff)?;
    let mut core = RemlContrastCore {
        beta: beta_scaled,
        phi: zero_phi.clone(),
        phi_a: zero_phi,
        w_info_inv: DenseMatrix::zeros(0, 0)?,
        phi_m_phi: Vec::new(),
        n_minus_p,
        y_scale: prep_y.y_scale,
        col_map,
        df_method,
    };
    if prep_y.y_shift != 0.0 {
        core.restore_intercept(prep_y.y_shift);
    }
    Ok(((fixed_terms, satt_dfs, kr_dfs), core))
}

pub(crate) fn corr_matrix_from_cov(cov: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let t = cov.len();
    let mut corr = vec![vec![0.0_f64; t]; t];
    for i in 0..t {
        let sd_i = cov[i][i].max(0.0).sqrt();
        corr[i][i] = if cov[i][i] > 0.0 { 1.0 } else { 0.0 };
        for j in (i + 1)..t {
            let sd_j = cov[j][j].max(0.0).sqrt();
            let val = if sd_i > 0.0 && sd_j > 0.0 { (cov[i][j] / (sd_i * sd_j)).clamp_or_lo(-1.0, 1.0) } else { 0.0 };
            corr[i][j] = val;
            corr[j][i] = val;
        }
    }
    corr
}

fn unestimable_wald_term(name: &str) -> FactorialAnovaTerm {
    FactorialAnovaTerm {
        name: name.to_owned(),
        ss: 0.0,
        df: 0.0,
        ms: 0.0,
        f_statistic: None,
        p_value: None,
        den_df: None,
        partial_eta_squared: None,
        partial_eta_squared_ci: None,
        eta_squared: None,
    }
}

fn compute_kr_phi_a(phi: &DenseMatrix, w_info_inv: &DenseMatrix, fisher: &OwnedRemlFisherMats) -> Result<DenseMatrix, StatsError> {
    let p = phi.nrows();
    let n_vc = fisher.m_mats.len();
    if n_vc == 0 || matches!(fisher.q_term, RemlFisherQ::None) {
        return Ok(phi.clone());
    }
    let mut q_weighted_data = checked_dense_vec(p, p)?;
    match &fisher.q_term {
        RemlFisherQ::Grid(q_mats) => {
            for (r, q_row) in q_mats.iter().enumerate().take(n_vc) {
                for (s, q_mat) in q_row.iter().enumerate().take(n_vc) {
                    let wrs = w_info_inv.get(r, s).unwrap_or(0.0);
                    if wrs == 0.0 {
                        continue;
                    }
                    for (dst, &val) in q_weighted_data.iter_mut().zip(q_mat.as_slice().iter()) {
                        *dst += wrs * val;
                    }
                }
            }
        }
        RemlFisherQ::Contracted(q_w) => {
            q_weighted_data.copy_from_slice(q_w.as_slice());
        }
        RemlFisherQ::None => return Ok(phi.clone()),
    }
    // Subtract sum_{r, s} W_{rs} M_r Phi M_s = sum_r M_r Phi (sum_s W_{rs} M_s) in O(n_vc * p^3).
    let mut m_phi_m_sum = checked_dense_vec(p, p)?;
    for (r, m_r) in fisher.m_mats.iter().enumerate() {
        let mut s_r_data = checked_dense_vec(p, p)?;
        let mut any_nz = false;
        for (s, m_s) in fisher.m_mats.iter().enumerate() {
            let wrs = w_info_inv.get(r, s).unwrap_or(0.0);
            if wrs == 0.0 {
                continue;
            }
            any_nz = true;
            for (dst, &val) in s_r_data.iter_mut().zip(m_s.as_slice().iter()) {
                *dst += wrs * val;
            }
        }
        if !any_nz {
            continue;
        }
        let s_r = DenseMatrix::from_row_major(p, p, s_r_data)?;
        let prod = m_r.matmul(phi)?.matmul(&s_r)?;
        for (dst, &val) in m_phi_m_sum.iter_mut().zip(prod.as_slice().iter()) {
            *dst += val;
        }
    }
    let inner_data: Vec<f64> = q_weighted_data.iter().zip(m_phi_m_sum.iter()).map(|(&q, &m)| q - m).collect();
    let inner = DenseMatrix::from_row_major(p, p, inner_data)?;
    let lambda = phi.matmul(&inner)?.matmul(phi)?;
    let phi_a_raw: Vec<f64> = phi.as_slice().iter().zip(lambda.as_slice().iter()).map(|(&a, &l)| a + 2.0 * l).collect();
    let phi_a_sym = symmetrize_dense(&DenseMatrix::from_row_major(p, p, phi_a_raw)?)?;
    Ok(if cholesky(&phi_a_sym).is_ok() { phi_a_sym } else { phi.clone() })
}

pub(crate) fn eval_reml_wald_terms_for_df(
    phi: &DenseMatrix,
    beta: &[f64],
    sigma2_e: f64,
    fisher: &OwnedRemlFisherMats,
    terms: &[RemlTermContrast],
    n_minus_p: f64,
    df_method: MixedModelDfMethod,
) -> Result<(RemlWaldTermsOut, RemlContrastCore), StatsError> {
    let n_vc = fisher.m_mats.len();
    let p = phi.nrows();
    let w_info_inv = if n_vc == 0 {
        DenseMatrix::zeros(0, 0)?
    } else if let Some(ref pre_inv) = fisher.w_info_inv {
        pre_inv.clone()
    } else {
        invert_reml_info(&fisher.info_e)?
    };
    let mut phi_m_phi = Vec::with_capacity(n_vc);
    for m_mat in &fisher.m_mats {
        phi_m_phi.push(symmetrize_dense(&phi.matmul(m_mat)?.matmul(phi)?)?);
    }
    let phi_a = compute_kr_phi_a(phi, &w_info_inv, fisher)?;
    let ctx = KrTermContext { phi, phi_a: &phi_a, beta, sigma2_e, w_info_inv: &w_info_inv, phi_m_phi: &phi_m_phi, n_minus_p };

    let mut fixed_terms = Vec::with_capacity(terms.len());
    let mut satt_dfs = Vec::with_capacity(terms.len());
    let mut kr_dfs = Vec::with_capacity(terms.len());
    for term in terms {
        let pair_opt = match term {
            RemlTermContrast::Slice { name, start, len } => {
                if *len == 0 || start.checked_add(*len).is_none_or(|end| end > p) {
                    None
                } else if *len == 1 {
                    Some(kr_single_term_df1(&ctx, name, *start)?)
                } else {
                    Some(kr_multi_term_df(&ctx, name, *start, *len)?)
                }
            }
            RemlTermContrast::Matrix { name, l_mat } => {
                let q = l_mat.nrows();
                if q == 0 || l_mat.ncols() != p {
                    None
                } else if q == 1 {
                    let row: Vec<f64> = (0..p).map(|c| l_mat.get(0, c).unwrap_or(0.0)).collect();
                    Some(kr_single_contrast_df1(&ctx, name, &row)?)
                } else {
                    Some(kr_multi_contrast_df(&ctx, name, l_mat)?)
                }
            }
        };
        if let Some(pair) = pair_opt {
            fixed_terms.push(match df_method {
                MixedModelDfMethod::KenwardRoger => pair.kr,
                MixedModelDfMethod::Satterthwaite => pair.sat,
            });
            satt_dfs.push(pair.nu_sat);
            kr_dfs.push(pair.nu_kr);
        } else {
            let name = match term {
                RemlTermContrast::Slice { name, .. } | RemlTermContrast::Matrix { name, .. } => name.as_str(),
            };
            fixed_terms.push(unestimable_wald_term(name));
            satt_dfs.push(f64::NAN);
            kr_dfs.push(f64::NAN);
        }
    }
    let core = RemlContrastCore {
        beta: beta.to_vec(),
        phi: phi.clone(),
        phi_a,
        w_info_inv,
        phi_m_phi,
        n_minus_p,
        y_scale: 1.0,
        col_map: (0..p).map(Some).collect(),
        df_method,
    };
    Ok(((fixed_terms, satt_dfs, kr_dfs), core))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::{KrTermContext, kr_multi_from_projected};
    use curvebook_math::linalg::DenseMatrix;

    #[test]
    fn kr_multi_from_projected_uses_scale_relative_eigenvalue_floor() {
        let beta = [1.5, -0.8];
        let sigma_unit = DenseMatrix::from_row_major(2, 2, vec![1.0, 0.2, 0.2, 0.8]).unwrap();
        let d1_unit = DenseMatrix::from_row_major(2, 2, vec![0.4, 0.05, 0.05, 0.3]).unwrap();
        let d2_unit = DenseMatrix::from_row_major(2, 2, vec![0.2, 0.02, 0.02, 0.25]).unwrap();
        let w_info_inv = DenseMatrix::from_row_major(2, 2, vec![2.0, -0.3, -0.3, 2.4]).unwrap();

        let ctx = KrTermContext {
            phi: &sigma_unit,
            phi_a: &sigma_unit,
            beta: &beta,
            sigma2_e: 1.0,
            w_info_inv: &w_info_inv,
            phi_m_phi: &[],
            n_minus_p: 20.0,
        };
        let base = kr_multi_from_projected(&ctx, "T", &beta, &sigma_unit, &sigma_unit, &[d1_unit.clone(), d2_unit.clone()]).unwrap();
        assert!(base.nu_sat < 19.5, "base nu_sat should be well below n_minus_p: {}", base.nu_sat);

        let s = 1e-40_f64;
        let scale_mat = |m: &DenseMatrix| {
            let mut out = Vec::with_capacity(4);
            for r in 0..2 {
                for c in 0..2 {
                    out.push(m.get(r, c).unwrap() * s);
                }
            }
            DenseMatrix::from_row_major(2, 2, out).unwrap()
        };
        let beta_s = [beta[0] * s.sqrt(), beta[1] * s.sqrt()];
        let sigma_s = scale_mat(&sigma_unit);
        let d1_s = scale_mat(&d1_unit);
        let d2_s = scale_mat(&d2_unit);
        let scaled = kr_multi_from_projected(&ctx, "T", &beta_s, &sigma_s, &sigma_s, &[d1_s, d2_s]).unwrap();
        assert!(
            (scaled.nu_sat - base.nu_sat).abs() <= 1e-10 * base.nu_sat,
            "nu_sat collapsed on 1e-40 eigenvalues: base={}, scaled={}",
            base.nu_sat,
            scaled.nu_sat
        );
        assert!(
            (scaled.nu_kr - base.nu_kr).abs() <= 1e-10 * base.nu_kr,
            "nu_kr diverged on 1e-40 eigenvalues: base={}, scaled={}",
            base.nu_kr,
            scaled.nu_kr
        );
    }
}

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

use curvebook_doc::{MixedModelDfMethod, RemlZeroVariancePolicy};
use curvebook_math::SafeClamp;
use curvebook_math::dist::{chi2_sf, f_sf};
use curvebook_math::linalg::{DenseMatrix, cholesky, solve_linear_least_squares, sym_eigen};
use curvebook_math::sum::{NeumaierSum, SummaryMoments};

use crate::anova::factorial::checked_dense_vec;
use crate::anova::reml_unstructured::unstructured_reduce_design;
use crate::anova::results::{Ar1RemlResult, FactorialAnovaTerm, MixedRemlResult, MultiVcRemlResult};
use crate::common::validate_finite_slice;
use crate::error::StatsError;

/// Upper bound on $u = \ln(1 + \sigma_u^2 / \sigma_e^2)$ for random-intercept REML profile search
/// ($\tau \le e^{36} - 1 \approx 4.3 \times 10^{15}$, supporting nested/clustered designs down to
/// near-zero technical replicate error without truncating high ICC regimes).
const REML_LOG1P_TAU_MAX: f64 = 36.0;

/// Bound on transformed lag-1 autocorrelation $\eta = \operatorname{atanh}(\rho)$ for AR(1) REML
/// ($|\rho| \le \tanh(5.0) \approx 0.9999092$, preserving strict positive definiteness of $R(\rho)$).
const AR1_ETA_MAX: f64 = 5.0;

/// Default maximum golden-section iterations for AR(1) profile REML optimization.
const AR1_DEFAULT_MAX_ITERS: usize = 80;

/// Compute REML AIC and BIC (Wolfinger 1993; Pinheiro & Bates 2000, §2.4.2) from CurveBook's
/// constant-omitted REML log-likelihood `reml_log_lik = -0.5 * (ln|V| + ln|X^T V^{-1} X| + r^T V^{-1} r)`.
/// Restores the `-0.5 * (N - p) * ln(2*pi)` Gaussian constant so that
/// `AIC = -2 * ell_REML_full + 2 * k_total` and `BIC = -2 * ell_REML_full + ln(N - p) * k_total`
/// are directly comparable across covariance structures fitted to the same fixed effects
/// (`k_total = p_eff + n_cov_params`).
/// Restore the Gaussian `-0.5 * (N - p) * ln(2*pi)` constant onto CurveBook's constant-omitted REML log-likelihood.
pub(in crate::anova) fn reml_full_log_lik(reml_log_lik: f64, n_minus_p: f64) -> f64 {
    reml_log_lik - 0.5 * n_minus_p * std::f64::consts::TAU.ln()
}

pub(in crate::anova) fn reml_aic_bic(reml_log_lik: f64, n_minus_p: f64, p_eff: usize, n_cov_params: usize) -> (f64, f64) {
    let ll_full = reml_full_log_lik(reml_log_lik, n_minus_p);
    let k_total = (p_eff + n_cov_params) as f64;
    let aic = -2.0 * ll_full + 2.0 * k_total;
    let bic = -2.0 * ll_full + n_minus_p.max(1.0).ln() * k_total;
    (aic, bic)
}

pub(in crate::anova) struct RiClusterStats {
    pub(in crate::anova) m_c: f64,
    pub(in crate::anova) y_bar: f64,
    pub(in crate::anova) x_bar: Vec<f64>,
    pub(in crate::anova) xy_within: Vec<f64>,
    pub(in crate::anova) xx_within: Vec<f64>,
    pub(in crate::anova) within_rows: Vec<(Vec<f64>, f64)>,
}

#[derive(Debug, Clone)]
pub(in crate::anova) enum RemlTermContrast {
    /// Contiguous coordinate slice `beta_red[start..start+len] = 0` (exact when `rank(X) == p`).
    Slice { name: String, start: usize, len: usize },
    /// Explicit estimable Type III contrast matrix `L` (`q x p_eff`) mapped to the reduced basis
    /// (`q == 0` marks an unestimable term emitting `df = 0, F = None, P = None`).
    Matrix { name: String, l_mat: DenseMatrix },
}

pub(in crate::anova) enum RemlFisherQ {
    Grid(Vec<Vec<DenseMatrix>>),
    Contracted(DenseMatrix),
    None,
}

pub(in crate::anova) struct OwnedRemlFisherMats {
    pub(in crate::anova) info_e: DenseMatrix,
    pub(in crate::anova) w_info_inv: Option<DenseMatrix>,
    pub(in crate::anova) m_mats: Vec<DenseMatrix>,
    pub(in crate::anova) q_term: RemlFisherQ,
}

pub(in crate::anova) struct KrTermContext<'a> {
    pub(in crate::anova) phi: &'a DenseMatrix,
    pub(in crate::anova) phi_a: &'a DenseMatrix,
    pub(in crate::anova) beta: &'a [f64],
    pub(in crate::anova) sigma2_e: f64,
    pub(in crate::anova) w_info_inv: &'a DenseMatrix,
    pub(in crate::anova) phi_m_phi: &'a [DenseMatrix],
    pub(in crate::anova) n_minus_p: f64,
}

pub(in crate::anova) struct MultiVcEvalState {
    pub(in crate::anova) ll: f64,
    pub(in crate::anova) score: Vec<f64>,
    pub(in crate::anova) ai: DenseMatrix,
    pub(in crate::anova) beta: Vec<f64>,
    pub(in crate::anova) phi: DenseMatrix,
    pub(in crate::anova) vi: DenseMatrix,
    pub(in crate::anova) p_mat: DenseMatrix,
    pub(in crate::anova) vir: Vec<f64>,
}

pub(in crate::anova) fn symmetrize_dense(m: &DenseMatrix) -> Result<DenseMatrix, StatsError> {
    let nr = m.nrows();
    let nc = m.ncols();
    if nr != nc {
        return Err(StatsError::Math(curvebook_math::MathError::DimensionMismatch { expected: nr, actual: nc }));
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

pub(in crate::anova) fn scale_dense(m: &DenseMatrix, factor: f64) -> Result<DenseMatrix, StatsError> {
    let data: Vec<f64> = m.as_slice().iter().map(|&v| v * factor).collect();
    Ok(DenseMatrix::from_row_major(m.nrows(), m.ncols(), data)?)
}

pub(in crate::anova) fn dense_sub(a: &DenseMatrix, b: &DenseMatrix) -> Result<DenseMatrix, StatsError> {
    if a.nrows() != b.nrows() || a.ncols() != b.ncols() {
        return Err(StatsError::Math(curvebook_math::MathError::DimensionMismatch { expected: a.nrows(), actual: b.nrows() }));
    }
    let data: Vec<f64> = a.as_slice().iter().zip(b.as_slice().iter()).map(|(&x, &y)| x - y).collect();
    Ok(DenseMatrix::from_row_major(a.nrows(), a.ncols(), data)?)
}

pub(in crate::anova) fn trace_product(a: &DenseMatrix, b: &DenseMatrix) -> f64 {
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

pub(in crate::anova) fn subblock_dense(m: &DenseMatrix, start: usize, len: usize) -> Result<DenseMatrix, StatsError> {
    let mut data = Vec::with_capacity(len * len);
    for r in 0..len {
        for c in 0..len {
            data.push(m.get(start + r, start + c).unwrap_or(0.0));
        }
    }
    Ok(DenseMatrix::from_row_major(len, len, data)?)
}

pub(in crate::anova) fn invert_reml_info(info: &DenseMatrix) -> Result<DenseMatrix, StatsError> {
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

pub(in crate::anova) fn ri_precompute_clusters(x: &DenseMatrix, y: &[f64], cluster_ids: &[usize]) -> Vec<RiClusterStats> {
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
            for j in 0..p {
                sum_x[j].add(x.get(r, j).unwrap_or(0.0));
            }
        }
        let y_bar = sum_y.total() / m_c;
        let x_bar: Vec<f64> = sum_x.iter().map(|s| s.total() / m_c).collect();

        let mut xy_within = vec![0.0_f64; p];
        let mut xx_within = vec![0.0_f64; p * p];
        let mut within_rows = Vec::with_capacity(rows.len());
        for r in rows {
            let dy = y[r] - y_bar;
            let mut dx = Vec::with_capacity(p);
            for j in 0..p {
                dx.push(x.get(r, j).unwrap_or(0.0) - x_bar[j]);
            }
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

pub(in crate::anova) type RiProfileEval = (f64, f64, DenseMatrix, Vec<f64>);

pub(in crate::anova) fn ri_eval_profile(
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
    let rss = rss_acc.total().max(1e-30);
    let sigma2_e = rss / n_minus_p;
    let ll = -0.5 * (n_minus_p * sigma2_e.ln() + ln_det_v + ln_det_xtvx + n_minus_p);
    Ok((ll, sigma2_e, xtvx_inv, beta))
}

pub(in crate::anova) fn ri_build_fisher_mats(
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

pub(in crate::anova) fn kr_scale_and_df(qf: f64, a1: f64, a2: f64, nu_sat: f64, n_minus_p: f64) -> (f64, f64) {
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

pub(in crate::anova) struct KrSatTermPair {
    pub(in crate::anova) kr: FactorialAnovaTerm,
    pub(in crate::anova) sat: FactorialAnovaTerm,
    pub(in crate::anova) nu_sat: f64,
    pub(in crate::anova) nu_kr: f64,
}

pub(in crate::anova) fn build_wald_term(term_name: &str, qf: f64, f_val: f64, nu: f64, sigma2_e: f64) -> Result<FactorialAnovaTerm, StatsError> {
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
        eta_squared: None,
    })
}

pub(in crate::anova) fn kr_single_term_df1(ctx: &KrTermContext<'_>, term_name: &str, col: usize) -> Result<KrSatTermPair, StatsError> {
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

pub(in crate::anova) fn kr_single_contrast_df1(ctx: &KrTermContext<'_>, term_name: &str, l_vec: &[f64]) -> Result<KrSatTermPair, StatsError> {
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
    let mut nu_modes = Vec::with_capacity(q);
    for m in 0..q {
        let v_m = eig.eigenvalues[m];
        if v_m <= 1e-30 {
            nu_modes.push(ctx.n_minus_p);
            continue;
        }
        let mut u_m = Vec::with_capacity(q);
        for r in 0..q {
            u_m.push(eig.eigenvectors.get(r, m).unwrap_or(0.0));
        }
        let mut grad_m = Vec::with_capacity(n_vc);
        for d_sub in d_mats {
            let sv = d_sub.matvec(&u_m)?;
            grad_m.push(u_m.iter().zip(sv.iter()).map(|(&a, &b)| a * b).sum());
        }
        let wg = ctx.w_info_inv.matvec(&grad_m)?;
        let denom_m: f64 = grad_m.iter().zip(wg.iter()).map(|(&a, &b)| a * b).sum();
        let nu_m = if denom_m > 1e-30 * v_m * v_m { 2.0 * v_m * v_m / denom_m } else { ctx.n_minus_p };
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

pub(in crate::anova) fn kr_multi_term_df(ctx: &KrTermContext<'_>, term_name: &str, start: usize, q: usize) -> Result<KrSatTermPair, StatsError> {
    let sigma = symmetrize_dense(&subblock_dense(ctx.phi, start, q)?)?;
    let sigma_a = symmetrize_dense(&subblock_dense(ctx.phi_a, start, q)?)?;
    let beta_sub = &ctx.beta[start..(start + q)];
    let mut d_mats = Vec::with_capacity(ctx.phi_m_phi.len());
    for pmp in ctx.phi_m_phi {
        d_mats.push(subblock_dense(pmp, start, q)?);
    }
    kr_multi_from_projected(ctx, term_name, beta_sub, &sigma, &sigma_a, &d_mats)
}

pub(in crate::anova) fn kr_multi_contrast_df(ctx: &KrTermContext<'_>, term_name: &str, l_mat: &DenseMatrix) -> Result<KrSatTermPair, StatsError> {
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

pub(in crate::anova) type RemlWaldTermsOut = (Vec<FactorialAnovaTerm>, Vec<f64>, Vec<f64>);

pub(in crate::anova) struct RemlContrastCore {
    pub(in crate::anova) beta: Vec<f64>,
    pub(in crate::anova) phi: DenseMatrix,
    pub(in crate::anova) phi_a: DenseMatrix,
    pub(in crate::anova) w_info_inv: DenseMatrix,
    pub(in crate::anova) phi_m_phi: Vec<DenseMatrix>,
    pub(in crate::anova) n_minus_p: f64,
    pub(in crate::anova) y_scale: f64,
    pub(in crate::anova) col_map: Vec<Option<usize>>,
    pub(in crate::anova) df_method: MixedModelDfMethod,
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
            for r in 0..n_vc {
                for s in 0..n_vc {
                    let wrs = w_info_inv.get(r, s).unwrap_or(0.0);
                    if wrs == 0.0 {
                        continue;
                    }
                    for (dst, &val) in q_weighted_data.iter_mut().zip(q_mats[r][s].as_slice().iter()) {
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
    for r in 0..n_vc {
        let mut s_r_data = checked_dense_vec(p, p)?;
        let mut any_nz = false;
        for s in 0..n_vc {
            let wrs = w_info_inv.get(r, s).unwrap_or(0.0);
            if wrs == 0.0 {
                continue;
            }
            any_nz = true;
            for (dst, &val) in s_r_data.iter_mut().zip(fisher.m_mats[s].as_slice().iter()) {
                *dst += wrs * val;
            }
        }
        if !any_nz {
            continue;
        }
        let s_r = DenseMatrix::from_row_major(p, p, s_r_data)?;
        let prod = fisher.m_mats[r].matmul(phi)?.matmul(&s_r)?;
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

pub(in crate::anova) fn eval_reml_wald_terms_for_df(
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

/// Fit a linear mixed-effects random-intercept model via Restricted Maximum Likelihood (REML)
/// (Patterson & Thompson, 1971) with genuine Fai & Cornelius (1996) / Satterthwaite (1946)
/// and Kenward & Roger (1997) denominator degrees of freedom, adjusted covariance, and scaled *F*.
pub fn fit_random_intercept_reml(
    x: &DenseMatrix,
    y: &[f64],
    cluster_ids: &[usize],
    terms: &[(&str, usize, usize)],
) -> Result<MixedRemlResult, StatsError> {
    fit_random_intercept_reml_with_method_and_core(x, y, cluster_ids, terms, MixedModelDfMethod::KenwardRoger).map(|(res, _)| res)
}

/// Variant of [`fit_random_intercept_reml`] selecting Kenward–Roger (`Phi_A`, scaled `F*`) vs
/// Fai–Cornelius Satterthwaite (`Phi`, unscaled `F`) denominator *df* inference for fixed effects.
pub fn fit_random_intercept_reml_with_df_method(
    x: &DenseMatrix,
    y: &[f64],
    cluster_ids: &[usize],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
) -> Result<MixedRemlResult, StatsError> {
    fit_random_intercept_reml_with_method_and_core(x, y, cluster_ids, terms, df_method).map(|(res, _)| res)
}

/// Variant of [`fit_random_intercept_reml`] selecting both denominator *df* method and
/// zero/negative variance-component boundary policy.
pub fn fit_random_intercept_reml_with_policy(
    x: &DenseMatrix,
    y: &[f64],
    cluster_ids: &[usize],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    policy: RemlZeroVariancePolicy,
) -> Result<MixedRemlResult, StatsError> {
    fit_random_intercept_reml_with_policy_and_core(x, y, cluster_ids, terms, df_method, policy).map(|(res, _)| res)
}

pub(in crate::anova) fn fit_random_intercept_reml_with_method_and_core(
    x: &DenseMatrix,
    y: &[f64],
    cluster_ids: &[usize],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
) -> Result<(MixedRemlResult, RemlContrastCore), StatsError> {
    fit_random_intercept_reml_with_policy_and_core(x, y, cluster_ids, terms, df_method, RemlZeroVariancePolicy::BoundAtZero)
}

pub(in crate::anova) fn fit_random_intercept_reml_with_policy_and_core(
    x: &DenseMatrix,
    y: &[f64],
    cluster_ids: &[usize],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    policy: RemlZeroVariancePolicy,
) -> Result<(MixedRemlResult, RemlContrastCore), StatsError> {
    let n = x.nrows();
    let p = x.ncols();
    if y.len() != n {
        return Err(StatsError::Math(curvebook_math::MathError::DimensionMismatch { expected: n, actual: y.len() }));
    }
    if cluster_ids.len() != n {
        return Err(StatsError::Math(curvebook_math::MathError::DimensionMismatch { expected: n, actual: cluster_ids.len() }));
    }
    if !x.all_finite() {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "x", value: f64::NAN }));
    }
    validate_finite_slice(y)?;
    for &(_, start, len) in terms {
        if start > p || start.checked_add(len).is_none_or(|end| end > p) {
            return Err(StatsError::InvalidParameter { name: "terms", value: start as f64 });
        }
    }
    let (x_red, reduced_terms, col_map, p_eff) = unstructured_reduce_design(x, terms)?;
    if n <= p_eff {
        return Err(StatsError::InsufficientSampleSize { context: "REML mixed model", required: p_eff + 1, actual: n });
    }
    let n_minus_p = (n - p_eff) as f64;
    let y_moments = SummaryMoments::from_slice(y)?;
    let y_scale_raw = (y_moments.css / (n as f64)).sqrt();
    let y_scale = if y_scale_raw.is_finite() && y_scale_raw > 0.0 { y_scale_raw } else { 1.0 };
    let y_scaled: Vec<f64> = y.iter().map(|&v| v / y_scale).collect();

    let clusters = ri_precompute_clusters(&x_red, &y_scaled, cluster_ids);
    let eval_u = |u: f64| -> Result<(f64, RiProfileEval), StatsError> {
        let tau = u.exp_m1().max(0.0);
        let ev = ri_eval_profile(&clusters, p_eff, n_minus_p, tau, false)?;
        Ok((tau, ev))
    };

    let (_, zero_eval) = eval_u(0.0)?;
    let ll_zero = zero_eval.0;

    // Coarse search on u = ln(1 + tau) in [0, REML_LOG1P_TAU_MAX] + fine search in [0, 0.25].
    let n_coarse = 144_usize;
    let coarse_step = REML_LOG1P_TAU_MAX / (n_coarse as f64);
    let mut best_u = 0.0_f64;
    let mut best_ll = ll_zero;
    let mut best_step = coarse_step;
    for i in 1..=n_coarse {
        let u = (i as f64) * coarse_step;
        if let Ok((_, (ll, _, _, _))) = eval_u(u)
            && ll > best_ll
        {
            best_ll = ll;
            best_u = u;
        }
    }
    for i in 1..=25 {
        let u = (i as f64) * (0.25 / 25.0);
        if let Ok((_, (ll, _, _, _))) = eval_u(u)
            && ll > best_ll
        {
            best_ll = ll;
            best_u = u;
            best_step = 0.25 / 25.0;
        }
    }

    let mut a_u = (best_u - best_step).max(0.0);
    let mut b_u = (best_u + best_step).min(REML_LOG1P_TAU_MAX);
    let phi_gold = 0.5 * (5.0_f64.sqrt() - 1.0);
    let mut c_u = b_u - phi_gold * (b_u - a_u);
    let mut d_u = a_u + phi_gold * (b_u - a_u);
    let mut f_c = eval_u(c_u).map_or(f64::NEG_INFINITY, |(_, ev)| ev.0);
    let mut f_d = eval_u(d_u).map_or(f64::NEG_INFINITY, |(_, ev)| ev.0);
    for _ in 0..80 {
        if f_c < f_d {
            a_u = c_u;
            c_u = d_u;
            f_c = f_d;
            d_u = a_u + phi_gold * (b_u - a_u);
            f_d = eval_u(d_u).map_or(f64::NEG_INFINITY, |(_, ev)| ev.0);
        } else {
            b_u = d_u;
            d_u = c_u;
            f_d = f_c;
            c_u = b_u - phi_gold * (b_u - a_u);
            f_c = eval_u(c_u).map_or(f64::NEG_INFINITY, |(_, ev)| ev.0);
        }
    }
    let cand_u = 0.5 * (a_u + b_u);
    let (cand_tau, cand_eval) = eval_u(cand_u)?;
    let (mut u_hat, mut tau_hat, (mut opt_ll, mut sigma2_e_scaled, mut xtvx_rel_inv, mut beta_scaled)) =
        if cand_eval.0 > best_ll && cand_eval.0 > ll_zero + 1e-12 {
            (cand_u, cand_tau, cand_eval)
        } else if best_ll > ll_zero + 1e-12 {
            (best_u, best_u.exp_m1().max(0.0), eval_u(best_u)?.1)
        } else {
            (0.0, 0.0, zero_eval)
        };

    // Unbounded policy: search negative variance ratio tau in (-1 / max_c m_c, 0] while keeping V SPD.
    let mut neg_converged = true;
    if policy == RemlZeroVariancePolicy::Unbounded && tau_hat <= 1e-12 {
        let m_max = clusters.iter().map(|c| c.m_c).fold(1.0_f64, f64::max);
        if m_max > 1.0 {
            let tau_lo_lim = -(1.0 - 1e-5) / m_max;
            let n_neg = 48_usize;
            let neg_step = (0.0 - tau_lo_lim) / (n_neg as f64);
            let mut best_neg_tau = 0.0_f64;
            let mut best_neg_ll = opt_ll;
            for i in 1..=n_neg {
                let t_try = -(i as f64) * neg_step;
                if t_try <= tau_lo_lim {
                    continue;
                }
                if let Ok((ll_n, _, _, _)) = ri_eval_profile(&clusters, p_eff, n_minus_p, t_try, true)
                    && ll_n > best_neg_ll
                {
                    best_neg_ll = ll_n;
                    best_neg_tau = t_try;
                }
            }
            if best_neg_tau < 0.0 {
                let mut lo_t = (best_neg_tau - neg_step).max(tau_lo_lim);
                let mut hi_t = (best_neg_tau + neg_step).min(0.0);
                let mut ct = hi_t - phi_gold * (hi_t - lo_t);
                let mut dt = lo_t + phi_gold * (hi_t - lo_t);
                let mut fc = ri_eval_profile(&clusters, p_eff, n_minus_p, ct, true).map_or(f64::NEG_INFINITY, |e| e.0);
                let mut fd = ri_eval_profile(&clusters, p_eff, n_minus_p, dt, true).map_or(f64::NEG_INFINITY, |e| e.0);
                for _ in 0..80 {
                    if fc < fd {
                        lo_t = ct;
                        ct = dt;
                        fc = fd;
                        dt = lo_t + phi_gold * (hi_t - lo_t);
                        fd = ri_eval_profile(&clusters, p_eff, n_minus_p, dt, true).map_or(f64::NEG_INFINITY, |e| e.0);
                    } else {
                        hi_t = dt;
                        dt = ct;
                        fd = fc;
                        ct = hi_t - phi_gold * (hi_t - lo_t);
                        fc = ri_eval_profile(&clusters, p_eff, n_minus_p, ct, true).map_or(f64::NEG_INFINITY, |e| e.0);
                    }
                }
                let mid_t = 0.5 * (lo_t + hi_t);
                if let Ok(neg_ev) = ri_eval_profile(&clusters, p_eff, n_minus_p, mid_t, true)
                    && neg_ev.0 > opt_ll + 1e-12
                {
                    tau_hat = mid_t;
                    u_hat = (1.0 + tau_hat).max(1e-12).ln();
                    opt_ll = neg_ev.0;
                    sigma2_e_scaled = neg_ev.1;
                    xtvx_rel_inv = neg_ev.2;
                    beta_scaled = neg_ev.3;
                    neg_converged = (hi_t - lo_t).abs() <= 1e-7;
                }
            }
        }
    }

    let hit_upper_bound = u_hat >= REML_LOG1P_TAU_MAX - 1e-4;
    let at_boundary = (tau_hat == 0.0 && policy != RemlZeroVariancePolicy::Unbounded) || hit_upper_bound;
    let converged = !hit_upper_bound && (b_u - a_u).abs() <= 1e-8 && neg_converged && opt_ll.is_finite();

    let lrt_chi2 = (2.0 * (opt_ll - ll_zero)).max(0.0);
    let lrt_p = if lrt_chi2 > 0.0 {
        if policy == RemlZeroVariancePolicy::Unbounded {
            chi2_sf(lrt_chi2, 1.0)?
        } else if tau_hat > 0.0 {
            0.5 * chi2_sf(lrt_chi2, 1.0)?
        } else {
            1.0
        }
    } else {
        1.0
    };

    let sigma2_e = sigma2_e_scaled * y_scale * y_scale;
    let sigma2_u = tau_hat * sigma2_e;
    let icc = if sigma2_u + sigma2_e > 0.0 { sigma2_u / (sigma2_u + sigma2_e) } else { 0.0 };
    let reml_log_lik = opt_ll - n_minus_p * y_scale.ln();
    let beta: Vec<f64> = beta_scaled.into_iter().map(|b| b * y_scale).collect();
    let phi = scale_dense(&xtvx_rel_inv, sigma2_e)?;

    let drop_to_ols = tau_hat == 0.0 && matches!(policy, RemlZeroVariancePolicy::DropZeroRandomTerm | RemlZeroVariancePolicy::LegacyFallback);
    let fisher = if drop_to_ols {
        OwnedRemlFisherMats { info_e: DenseMatrix::zeros(0, 0)?, w_info_inv: None, m_mats: Vec::new(), q_term: RemlFisherQ::None }
    } else {
        ri_build_fisher_mats(&clusters, p_eff, n, tau_hat, sigma2_e, &xtvx_rel_inv)?
    };
    let ((fixed_terms, satterthwaite_df, kenward_roger_df), mut core) =
        eval_reml_wald_terms_for_df(&phi, &beta, sigma2_e, &fisher, &reduced_terms, n_minus_p, df_method)?;
    core.col_map = col_map;

    let (aic, bic) = reml_aic_bic(reml_log_lik, n_minus_p, p_eff, if drop_to_ols { 1 } else { 2 });
    let res = MixedRemlResult {
        sigma2_random: sigma2_u,
        sigma2_error: sigma2_e,
        icc,
        reml_log_lik,
        aic,
        bic,
        lrt_random_chi2: lrt_chi2,
        lrt_random_p: lrt_p,
        fixed_terms,
        satterthwaite_df,
        kenward_roger_df,
        converged,
        at_boundary,
    };
    Ok((res, core))
}

pub(in crate::anova) fn cluster_ids_to_g_matrix(cluster_ids: &[usize]) -> Result<(DenseMatrix, usize), StatsError> {
    let n = cluster_ids.len();
    let mut remap = std::collections::BTreeMap::<usize, usize>::new();
    let mut mapped = Vec::with_capacity(n);
    for &cid in cluster_ids {
        let next = remap.len();
        let idx = *remap.entry(cid).or_insert(next);
        mapped.push(idx);
    }
    let c_count = remap.len();
    let mut g = checked_dense_vec(n, n)?;
    for i in 0..n {
        g[i * n + i] = 1.0;
        for j in (i + 1)..n {
            if mapped[i] == mapped[j] {
                g[i * n + j] = 1.0;
                g[j * n + i] = 1.0;
            }
        }
    }
    Ok((DenseMatrix::from_row_major(n, n, g)?, c_count))
}

/// Evaluate only the REML log-likelihood and quadratic form `(ll, quad)` without forming
/// `V^{-1}`, `P`, score, or average information (used during AI-REML line-search backtracking).
fn multi_vc_eval_ll_only(x: &DenseMatrix, y: &[f64], gs: &[DenseMatrix], theta: &[f64]) -> Result<(f64, f64), StatsError> {
    let n = x.nrows();
    let p = x.ncols();
    let mut v_data = checked_dense_vec(n, n)?;
    for (&th, g) in theta.iter().zip(gs.iter()) {
        for (dst, &gv) in v_data.iter_mut().zip(g.as_slice().iter()) {
            *dst += th * gv;
        }
    }
    let v_mat = symmetrize_dense(&DenseMatrix::from_row_major(n, n, v_data)?)?;
    let chol_v = cholesky(&v_mat)?;
    let ld_v = chol_v.ln_det();

    // Solve V^{-1} X (p columns) and V^{-1} y (1 vector) directly via Cholesky factors.
    let mut vi_x_cols: Vec<Vec<f64>> = Vec::with_capacity(p);
    let mut x_col = vec![0.0_f64; n];
    for c in 0..p {
        for (r, dst) in x_col.iter_mut().enumerate() {
            *dst = x.get(r, c).unwrap_or(0.0);
        }
        vi_x_cols.push(chol_v.solve(&x_col)?);
    }
    let vi_y = chol_v.solve(y)?;

    let mut xtvix_data = vec![0.0_f64; p * p];
    let mut xtvi_y = vec![0.0_f64; p];
    for c1 in 0..p {
        let mut sy = 0.0_f64;
        for (r, &viy_r) in vi_y.iter().enumerate() {
            sy += x.get(r, c1).unwrap_or(0.0) * viy_r;
        }
        xtvi_y[c1] = sy;
        for c2 in c1..p {
            let mut s = 0.0_f64;
            for (r, &vix_r) in vi_x_cols[c2].iter().enumerate() {
                s += x.get(r, c1).unwrap_or(0.0) * vix_r;
            }
            xtvix_data[c1 * p + c2] = s;
            xtvix_data[c2 * p + c1] = s;
        }
    }
    let xtvix = symmetrize_dense(&DenseMatrix::from_row_major(p, p, xtvix_data)?)?;
    let chol_m = cholesky(&xtvix)?;
    let ld_m = chol_m.ln_det();
    let beta = chol_m.solve(&xtvi_y)?;

    let mut quad = 0.0_f64;
    for r in 0..n {
        let mut xb_r = 0.0_f64;
        let mut vixb_r = 0.0_f64;
        for c in 0..p {
            let bc = beta[c];
            xb_r += x.get(r, c).unwrap_or(0.0) * bc;
            vixb_r += vi_x_cols[c][r] * bc;
        }
        let resid_r = y[r] - xb_r;
        let vir_r = vi_y[r] - vixb_r;
        quad += resid_r * vir_r;
    }
    let ll = -0.5 * (ld_v + ld_m + quad);
    Ok((ll, quad))
}

pub(in crate::anova) fn multi_vc_eval_state(x: &DenseMatrix, y: &[f64], gs: &[DenseMatrix], theta: &[f64]) -> Result<MultiVcEvalState, StatsError> {
    let n = x.nrows();
    let n_vc = gs.len();
    let mut v_data = checked_dense_vec(n, n)?;
    for (&th, g) in theta.iter().zip(gs.iter()) {
        for (dst, &gv) in v_data.iter_mut().zip(g.as_slice().iter()) {
            *dst += th * gv;
        }
    }
    let v_mat = symmetrize_dense(&DenseMatrix::from_row_major(n, n, v_data)?)?;
    let chol_v = cholesky(&v_mat)?;
    let ld_v = chol_v.ln_det();
    let vi = chol_v.inverse()?;

    let xt_vi = x.transpose().matmul(&vi)?;
    let xtvix = symmetrize_dense(&xt_vi.matmul(x)?)?;
    let chol_m = cholesky(&xtvix)?;
    let ld_m = chol_m.ln_det();
    let phi = chol_m.inverse()?;
    let xtvi_y = xt_vi.matvec(y)?;
    let beta = chol_m.solve(&xtvi_y)?;
    let x_beta = x.matvec(&beta)?;
    let resid: Vec<f64> = y.iter().zip(x_beta.iter()).map(|(&yv, &xb)| yv - xb).collect();
    let vir = vi.matvec(&resid)?;
    let quad: f64 = resid.iter().zip(vir.iter()).map(|(&r, &vr)| r * vr).sum();
    let ll = -0.5 * (ld_v + ld_m + quad);

    let proj = xt_vi.transpose().matmul(&phi)?.matmul(&xt_vi)?;
    let p_mat = symmetrize_dense(&dense_sub(&vi, &proj)?)?;

    let mut g_vir = Vec::with_capacity(n_vc);
    let mut score = Vec::with_capacity(n_vc);
    for g in gs {
        let gv = g.matvec(&vir)?;
        let tr_pg = trace_product(&p_mat, g);
        let q_g: f64 = vir.iter().zip(gv.iter()).map(|(&a, &b)| a * b).sum();
        score.push(-0.5 * (tr_pg - q_g));
        g_vir.push(gv);
    }
    let mut ai_data = vec![0.0_f64; n_vc * n_vc];
    for i in 0..n_vc {
        let p_g_vir_i = p_mat.matvec(&g_vir[i])?;
        for j in i..n_vc {
            let val: f64 = g_vir[j].iter().zip(p_g_vir_i.iter()).map(|(&a, &b)| a * b).sum();
            let ai_ij = 0.5 * val;
            ai_data[i * n_vc + j] = ai_ij;
            ai_data[j * n_vc + i] = ai_ij;
        }
    }
    let ai = DenseMatrix::from_row_major(n_vc, n_vc, ai_data)?;
    Ok(MultiVcEvalState { ll, score, ai, beta, phi, vi, p_mat, vir })
}

pub(in crate::anova) fn multi_vc_em_step(st: &MultiVcEvalState, gs: &[DenseMatrix], dofs: &[f64], theta: &[f64], floor_positive: bool) -> Vec<f64> {
    let mut next = Vec::with_capacity(theta.len());
    for k in 0..theta.len() {
        let th = theta[k];
        let g_vir = gs[k].matvec(&st.vir).unwrap_or_default();
        let uhat_sq = th * th * st.vir.iter().zip(g_vir.iter()).map(|(&a, &b)| a * b).sum::<f64>();
        let cov_trace = dofs[k] * th - th * th * trace_product(&st.p_mat, &gs[k]);
        let floor = if k == 0 || floor_positive { 1e-12 } else { 0.0 };
        next.push(((uhat_sq + cov_trace) / dofs[k]).max(floor));
    }
    next
}

fn v_is_well_conditioned_spd(gs: &[DenseMatrix], theta: &[f64], min_eig_ratio: f64) -> bool {
    if theta.is_empty() || !theta[0].is_finite() || theta[0] <= 1e-12 {
        return false;
    }
    let n = gs[0].nrows();
    let Ok(mut v_data) = checked_dense_vec(n, n) else {
        return false;
    };
    for (&th, g) in theta.iter().zip(gs.iter()) {
        for (dst, &gv) in v_data.iter_mut().zip(g.as_slice().iter()) {
            *dst += th * gv;
        }
    }
    let shift = min_eig_ratio * theta[0];
    for i in 0..n {
        v_data[i * n + i] -= shift;
    }
    let Ok(v_raw) = DenseMatrix::from_row_major(n, n, v_data) else {
        return false;
    };
    let Ok(v_sym) = symmetrize_dense(&v_raw) else {
        return false;
    };
    cholesky(&v_sym).is_ok()
}

fn solve_info_step(info: &DenseMatrix, grad: &[f64]) -> Result<Vec<f64>, StatsError> {
    if let Ok(chol) = cholesky(info)
        && let Ok(sol) = chol.solve(grad)
    {
        return Ok(sol);
    }
    let eig = sym_eigen(info)?;
    let max_ev = eig.eigenvalues.iter().map(|&v| v.abs()).fold(0.0_f64, f64::max).max(1e-12);
    let qtg = eig.eigenvectors.t_matvec(grad)?;
    let scaled: Vec<f64> = qtg.iter().zip(eig.eigenvalues.iter()).map(|(&c, &ev)| c / ev.max(1e-6 * max_ev)).collect();
    Ok(eig.eigenvectors.matvec(&scaled)?)
}

fn expected_info_submatrix(p_mat: &DenseMatrix, gs: &[DenseMatrix], free: &[usize]) -> Result<DenseMatrix, StatsError> {
    let nf = free.len();
    let mut pg_free = Vec::with_capacity(nf);
    for &k in free {
        pg_free.push(p_mat.matmul(&gs[k])?);
    }
    let mut ie_data = vec![0.0_f64; nf * nf];
    for i in 0..nf {
        for j in i..nf {
            let val = 0.5 * trace_product(&pg_free[i], &pg_free[j]);
            ie_data[i * nf + j] = val;
            ie_data[j * nf + i] = val;
        }
    }
    symmetrize_dense(&DenseMatrix::from_row_major(nf, nf, ie_data)?)
}

#[allow(clippy::too_many_arguments)]
pub(in crate::anova) fn multi_vc_ai_step(
    x: &DenseMatrix,
    y: &[f64],
    gs: &[DenseMatrix],
    dofs: &[f64],
    theta: &mut [f64],
    n_minus_p: f64,
    allow_negative: bool,
    cached_state: &mut Option<MultiVcEvalState>,
) -> Result<(bool, bool), StatsError> {
    let st = match cached_state.take() {
        Some(s) => s,
        None => multi_vc_eval_state(x, y, gs, theta)?,
    };
    let n_vc = theta.len();
    let free: Vec<usize> = if allow_negative { (0..n_vc).collect() } else { (0..n_vc).filter(|&k| theta[k] > 1e-11 || st.score[k] > 1e-9).collect() };
    if free.is_empty() {
        *cached_state = Some(st);
        return Ok((true, true));
    }
    let max_active_grad = free.iter().map(|&k| st.score[k].abs()).fold(0.0_f64, f64::max);
    if max_active_grad < 1e-9 {
        *cached_state = Some(st);
        return Ok((true, true));
    }

    let nf = free.len();
    let g_f: Vec<f64> = free.iter().map(|&k| st.score[k]).collect();
    let mut ai_f_data = Vec::with_capacity(nf * nf);
    for &i in &free {
        for &j in &free {
            ai_f_data.push(st.ai.get(i, j).unwrap_or(0.0));
        }
    }
    let ai_f = symmetrize_dense(&DenseMatrix::from_row_major(nf, nf, ai_f_data)?)?;

    // Check whether Average Information is well-conditioned SPD; when a random effect has zero
    // empirical BLUP (G_k P y = 0), AI loses rank whereas Expected Fisher Information stays SPD.
    let ai_well_conditioned = !allow_negative
        && sym_eigen(&ai_f).is_ok_and(|eig| {
            let max_ev = eig.eigenvalues.iter().copied().fold(0.0_f64, f64::max);
            let min_ev = eig.eigenvalues.iter().copied().fold(f64::INFINITY, f64::min);
            max_ev > 1e-12 && min_ev > 1e-6 * max_ev
        });
    let mut step_f = if ai_well_conditioned {
        solve_info_step(&ai_f, &g_f)?
    } else {
        let ie_f = expected_info_submatrix(&st.p_mat, gs, &free)?;
        solve_info_step(&ie_f, &g_f)?
    };
    let directional: f64 = step_f.iter().zip(g_f.iter()).map(|(&d, &g)| d * g).sum();
    if directional <= 0.0 || !directional.is_finite() {
        step_f = g_f;
    }

    let mut step = vec![0.0_f64; n_vc];
    for (&k, &df) in free.iter().zip(step_f.iter()) {
        step[k] = df;
    }

    let max_halvings = if allow_negative { 45 } else { 25 };
    let mut alpha = 1.0_f64;
    for _ in 0..max_halvings {
        let mut cand: Vec<f64> = theta
            .iter()
            .zip(step.iter())
            .enumerate()
            .map(|(idx, (&t, &d))| {
                let v = t + alpha * d;
                if allow_negative && idx > 0 { v } else { v.max(0.0) }
            })
            .collect();
        cand[0] = cand[0].max(1e-12);
        if allow_negative && !v_is_well_conditioned_spd(gs, &cand, 1e-4) {
            alpha *= 0.5;
            continue;
        }
        if let Ok((cand_ll, cand_quad)) = multi_vc_eval_ll_only(x, y, gs, &cand)
            && cand_ll >= st.ll - 1e-13
        {
            let c_scale = cand_quad / n_minus_p;
            let mut chosen = cand.clone();
            let mut chosen_ll = cand_ll;
            if c_scale.is_finite() && c_scale > 1e-12 {
                let mut cand_r: Vec<f64> = cand.iter().map(|&v| v * c_scale).collect();
                cand_r[0] = cand_r[0].max(1e-12);
                if (!allow_negative || v_is_well_conditioned_spd(gs, &cand_r, 1e-4))
                    && let Ok((rescaled_ll, _)) = multi_vc_eval_ll_only(x, y, gs, &cand_r)
                    && rescaled_ll > chosen_ll
                {
                    chosen = cand_r;
                    chosen_ll = rescaled_ll;
                }
            }
            let max_delta = theta.iter().zip(chosen.iter()).map(|(&a, &b)| (a - b).abs()).fold(0.0_f64, f64::max);
            let improved = chosen_ll > st.ll + 1e-13;
            theta.copy_from_slice(&chosen);
            return Ok((max_delta < 1e-11 && !improved, true));
        }
        alpha *= 0.5;
    }

    if allow_negative {
        *cached_state = Some(st);
        return Ok((true, true));
    }

    // Backtracking failed: take one guaranteed-monotone EM step.
    let em_next = multi_vc_em_step(&st, gs, dofs, theta, false);
    let max_delta = theta.iter().zip(em_next.iter()).map(|(&a, &b)| (a - b).abs()).fold(0.0_f64, f64::max);
    theta.copy_from_slice(&em_next);
    Ok((max_delta < 1e-11, false))
}

/// Fit a multi-variance-component linear mixed model `V = sigma_e^2 I + sum_k sigma_k^2 G_k`
/// via EM warm-start followed by projected Average-Information REML (Gilmour, Thompson & Cullis,
/// 1995), with genuine Fai & Cornelius (1996) Satterthwaite and Kenward & Roger (1997) fixed-effect
/// inference across all `(r + 1)` variance components.
pub fn fit_multi_vc_reml(
    x: &DenseMatrix,
    y: &[f64],
    random_effects: &[(&str, DenseMatrix, usize)],
    terms: &[(&str, usize, usize)],
) -> Result<MultiVcRemlResult, StatsError> {
    fit_multi_vc_reml_with_policy_and_core(x, y, random_effects, terms, MixedModelDfMethod::KenwardRoger, RemlZeroVariancePolicy::BoundAtZero)
        .map(|(res, _)| res)
}

/// Variant of [`fit_multi_vc_reml`] selecting Kenward–Roger vs Fai–Cornelius Satterthwaite fixed-effect inference.
pub fn fit_multi_vc_reml_with_df_method(
    x: &DenseMatrix,
    y: &[f64],
    random_effects: &[(&str, DenseMatrix, usize)],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
) -> Result<MultiVcRemlResult, StatsError> {
    fit_multi_vc_reml_with_policy_and_core(x, y, random_effects, terms, df_method, RemlZeroVariancePolicy::BoundAtZero).map(|(res, _)| res)
}

/// Variant of [`fit_multi_vc_reml`] selecting both denominator *df* method and zero/negative
/// variance-component boundary policy.
pub fn fit_multi_vc_reml_with_policy(
    x: &DenseMatrix,
    y: &[f64],
    random_effects: &[(&str, DenseMatrix, usize)],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    policy: RemlZeroVariancePolicy,
) -> Result<MultiVcRemlResult, StatsError> {
    fit_multi_vc_reml_with_policy_and_core(x, y, random_effects, terms, df_method, policy).map(|(res, _)| res)
}

pub(in crate::anova) fn fit_multi_vc_reml_with_policy_and_core(
    x: &DenseMatrix,
    y: &[f64],
    random_effects: &[(&str, DenseMatrix, usize)],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    policy: RemlZeroVariancePolicy,
) -> Result<(MultiVcRemlResult, RemlContrastCore), StatsError> {
    let n = x.nrows();
    let p = x.ncols();
    if y.len() != n {
        return Err(StatsError::Math(curvebook_math::MathError::DimensionMismatch { expected: n, actual: y.len() }));
    }
    if !x.all_finite() {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "x", value: f64::NAN }));
    }
    validate_finite_slice(y)?;
    for &(_, start, len) in terms {
        if start > p || start.checked_add(len).is_none_or(|end| end > p) {
            return Err(StatsError::InvalidParameter { name: "terms", value: start as f64 });
        }
    }
    let (x_red, reduced_terms, col_map, p_eff) = unstructured_reduce_design(x, terms)?;
    if n <= p_eff {
        return Err(StatsError::InsufficientSampleSize { context: "multi-VC REML model", required: p_eff + 1, actual: n });
    }
    let n_minus_p = (n - p_eff) as f64;
    let y_moments = SummaryMoments::from_slice(y)?;
    let y_scale_raw = (y_moments.css / (n as f64)).sqrt();
    let y_scale = if y_scale_raw.is_finite() && y_scale_raw > 0.0 { y_scale_raw } else { 1.0 };
    let y_scaled: Vec<f64> = y.iter().map(|&v| v / y_scale).collect();

    let n_vc = 1 + random_effects.len();
    let mut gs = Vec::with_capacity(n_vc);
    let mut dofs = Vec::with_capacity(n_vc);
    let mut names = Vec::with_capacity(random_effects.len());
    gs.push(DenseMatrix::identity(n)?);
    dofs.push(n as f64);
    for (name, g_mat, rank_c) in random_effects {
        if g_mat.nrows() != n || g_mat.ncols() != n {
            return Err(StatsError::Math(curvebook_math::MathError::DimensionMismatch { expected: n, actual: g_mat.nrows().min(g_mat.ncols()) }));
        }
        if !g_mat.all_finite() {
            return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "random_effects", value: f64::NAN }));
        }
        gs.push(g_mat.clone());
        dofs.push((*rank_c).max(1) as f64);
        names.push((*name).to_owned());
    }

    let allow_negative = policy == RemlZeroVariancePolicy::Unbounded;
    let var0 = solve_linear_least_squares(&x_red, &y_scaled).map_or(1.0, |(sol, _)| (sol.rss / n_minus_p).max(1e-6));
    let mut theta = if allow_negative {
        let mut t = vec![0.0_f64; n_vc];
        t[0] = var0.max(1e-8);
        t
    } else {
        vec![(var0 / (n_vc as f64)).max(1e-8); n_vc]
    };
    if !allow_negative {
        for _ in 0..25 {
            if let Ok(st) = multi_vc_eval_state(&x_red, &y_scaled, &gs, &theta) {
                theta = multi_vc_em_step(&st, &gs, &dofs, &theta, true);
            } else {
                break;
            }
        }
    }
    let mut loop_converged = false;
    let mut cached_state: Option<MultiVcEvalState> = None;
    for _ in 0..80 {
        let (step_conv, used_ai) = multi_vc_ai_step(&x_red, &y_scaled, &gs, &dofs, &mut theta, n_minus_p, allow_negative, &mut cached_state)?;
        if step_conv {
            let st_chk = match cached_state.take() {
                Some(s) => s,
                None => multi_vc_eval_state(&x_red, &y_scaled, &gs, &theta)?,
            };
            let max_g = (0..n_vc)
                .filter(|&k| allow_negative || theta[k] > 1e-11 || st_chk.score[k] > 1e-9)
                .map(|k| st_chk.score[k].abs())
                .fold(0.0_f64, f64::max);
            if max_g.is_finite() && max_g < 1e-5 {
                cached_state = Some(st_chk);
                loop_converged = true;
                break;
            }
            if used_ai && !allow_negative {
                // Stalled AI backtrack away from stationarity: advance with a monotone EM step.
                let em_next = multi_vc_em_step(&st_chk, &gs, &dofs, &theta, false);
                theta.copy_from_slice(&em_next);
            } else if allow_negative {
                cached_state = Some(st_chk);
                break;
            } else {
                cached_state = Some(st_chk);
            }
        }
    }

    // DropZeroRandomTerm: if any random VC converged at zero, drop those random terms and refit.
    if policy == RemlZeroVariancePolicy::DropZeroRandomTerm && !random_effects.is_empty() {
        let kept_indices: Vec<usize> = (0..random_effects.len()).filter(|&idx| theta[1 + idx] > 1e-11).collect();
        if kept_indices.len() < random_effects.len() {
            if kept_indices.is_empty() {
                return fit_multi_vc_ols_fallback(&x_red, &y_scaled, y_scale, &names, &reduced_terms, col_map, n_minus_p, df_method);
            }
            let reduced_re: Vec<(&str, DenseMatrix, usize)> = kept_indices.iter().map(|&i| random_effects[i].clone()).collect();
            let (mut sub_res, sub_core) =
                fit_multi_vc_reml_with_policy_and_core(x, y, &reduced_re, terms, df_method, RemlZeroVariancePolicy::DropZeroRandomTerm)?;
            let mut full_vcs = vec![0.0_f64; random_effects.len()];
            for (pos, &orig_idx) in kept_indices.iter().enumerate() {
                if let Some(&(_, v)) = sub_res.variance_components.get(pos) {
                    full_vcs[orig_idx] = v;
                }
            }
            sub_res.variance_components = names.into_iter().zip(full_vcs).collect();
            sub_res.at_boundary = true;
            return Ok((sub_res, sub_core));
        }
    }

    // LegacyFallback: if any random VC hit zero boundary, fall back to ordinary OLS fixed-effects ANOVA.
    if policy == RemlZeroVariancePolicy::LegacyFallback && theta.iter().skip(1).any(|&v| v <= 1e-11) {
        return fit_multi_vc_ols_fallback(&x_red, &y_scaled, y_scale, &names, &reduced_terms, col_map, n_minus_p, df_method);
    }

    let st = match cached_state {
        Some(s) => s,
        None => multi_vc_eval_state(&x_red, &y_scaled, &gs, &theta)?,
    };
    let max_active_grad =
        (0..n_vc).filter(|&k| allow_negative || theta[k] > 1e-11 || st.score[k] > 1e-9).map(|k| st.score[k].abs()).fold(0.0_f64, f64::max);
    let converged = st.ll.is_finite() && max_active_grad.is_finite() && (loop_converged || max_active_grad < 1e-9);
    let at_boundary = !allow_negative && theta.iter().any(|&v| v <= 1e-11);

    let mut ie_data = vec![0.0_f64; n_vc * n_vc];
    let mut m_mats = Vec::with_capacity(n_vc);
    let xt_vi = x_red.transpose().matmul(&st.vi)?;
    let vi_x = st.vi.matmul(&x_red)?;
    for g in &gs {
        m_mats.push(symmetrize_dense(&xt_vi.matmul(g)?.matmul(&vi_x)?)?);
    }
    let mut q_mats = vec![Vec::with_capacity(n_vc); n_vc];
    let mut pg_mats = Vec::with_capacity(n_vc);
    for (r, gr) in gs.iter().enumerate() {
        pg_mats.push(st.p_mat.matmul(gr)?);
        let xt_vi_gr = xt_vi.matmul(gr)?;
        for gs_mat in &gs {
            q_mats[r].push(xt_vi_gr.matmul(&st.vi)?.matmul(gs_mat)?.matmul(&vi_x)?);
        }
    }
    for r in 0..n_vc {
        for s in r..n_vc {
            let ie_rs = 0.5 * trace_product(&pg_mats[r], &pg_mats[s]);
            ie_data[r * n_vc + s] = ie_rs;
            ie_data[s * n_vc + r] = ie_rs;
        }
    }
    let fisher = OwnedRemlFisherMats {
        info_e: DenseMatrix::from_row_major(n_vc, n_vc, ie_data)?,
        w_info_inv: None,
        m_mats,
        q_term: RemlFisherQ::Grid(q_mats),
    };
    let sigma2_error = theta[0] * y_scale * y_scale;
    let ((mut fixed_terms, satterthwaite_df, kenward_roger_df), mut core) =
        eval_reml_wald_terms_for_df(&st.phi, &st.beta, theta[0], &fisher, &reduced_terms, n_minus_p, df_method)?;
    core.y_scale = y_scale;
    core.col_map = col_map;
    for term in &mut fixed_terms {
        if let Some(f_val) = term.f_statistic {
            let ms = f_val * sigma2_error;
            term.ms = ms;
            term.ss = ms * term.df;
        }
    }
    let variance_components = names.into_iter().zip(theta.iter().skip(1).map(|&v| v * y_scale * y_scale)).collect();
    let reml_log_lik = st.ll - n_minus_p * y_scale.ln();
    let (aic, bic) = reml_aic_bic(reml_log_lik, n_minus_p, p_eff, n_vc);

    let res = MultiVcRemlResult {
        variance_components,
        sigma2_error,
        reml_log_lik,
        aic,
        bic,
        fixed_terms,
        satterthwaite_df,
        kenward_roger_df,
        converged,
        at_boundary,
    };
    Ok((res, core))
}

#[allow(clippy::too_many_arguments)]
fn fit_multi_vc_ols_fallback(
    x_red: &DenseMatrix,
    y_scaled: &[f64],
    y_scale: f64,
    names: &[String],
    reduced_terms: &[RemlTermContrast],
    col_map: Vec<Option<usize>>,
    n_minus_p: f64,
    df_method: MixedModelDfMethod,
) -> Result<(MultiVcRemlResult, RemlContrastCore), StatsError> {
    let n = x_red.nrows();
    let id_n = DenseMatrix::identity(n)?;
    let (sol, _) = solve_linear_least_squares(x_red, y_scaled)?;
    let sigma2_e_scaled = (sol.rss / n_minus_p).max(1e-30);
    let st = multi_vc_eval_state(x_red, y_scaled, &[id_n], &[sigma2_e_scaled])?;
    let fisher = OwnedRemlFisherMats { info_e: DenseMatrix::zeros(0, 0)?, w_info_inv: None, m_mats: Vec::new(), q_term: RemlFisherQ::None };
    let sigma2_error = sigma2_e_scaled * y_scale * y_scale;
    let ((mut fixed_terms, satterthwaite_df, kenward_roger_df), mut core) =
        eval_reml_wald_terms_for_df(&st.phi, &st.beta, sigma2_e_scaled, &fisher, reduced_terms, n_minus_p, df_method)?;
    core.y_scale = y_scale;
    core.col_map = col_map;
    for term in &mut fixed_terms {
        if let Some(f_val) = term.f_statistic {
            let ms = f_val * sigma2_error;
            term.ms = ms;
            term.ss = ms * term.df;
        }
    }
    let variance_components = names.iter().map(|nm| (nm.clone(), 0.0_f64)).collect();
    let reml_log_lik = st.ll - n_minus_p * y_scale.ln();
    let (aic, bic) = reml_aic_bic(reml_log_lik, n_minus_p, x_red.ncols(), 1);
    let res = MultiVcRemlResult {
        variance_components,
        sigma2_error,
        reml_log_lik,
        aic,
        bic,
        fixed_terms,
        satterthwaite_df,
        kenward_roger_df,
        converged: true,
        at_boundary: true,
    };
    Ok((res, core))
}

struct Ar1ClusterBlock {
    x_c: DenseMatrix,
    y_c: Vec<f64>,
    /// Original 0-based equally spaced grid indices for each observation in this cluster.
    grid_tps: Vec<usize>,
}

struct Ar1Prepared {
    blocks: Vec<Ar1ClusterBlock>,
    reduced_terms: Vec<RemlTermContrast>,
    col_map: Vec<Option<usize>>,
    active_tp_indices: Vec<usize>,
    active_labels: Vec<String>,
    p_eff: usize,
    n_obs: usize,
    y_scale: f64,
}

fn check_equal_spacing(positions: &[f64]) -> Result<(), StatsError> {
    for &v in positions {
        if !v.is_finite() {
            return Err(StatsError::InvalidParameter { name: "ar1_timepoint_spacing", value: v });
        }
    }
    if positions.len() < 2 {
        return Ok(());
    }
    let d0 = positions[1] - positions[0];
    if !d0.is_finite() || d0 <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "ar1_timepoint_spacing", value: d0 });
    }
    let tol = 1e-6 * d0.abs().max(1.0);
    for w in positions.windows(2).skip(1) {
        let di = w[1] - w[0];
        if !di.is_finite() || di <= 0.0 {
            return Err(StatsError::InvalidParameter { name: "ar1_timepoint_spacing", value: di });
        }
        if (di - d0).abs() > tol {
            return Err(StatsError::InvalidParameter { name: "ar1_timepoint_spacing", value: (di - d0).abs() / d0 });
        }
    }
    Ok(())
}

fn validate_ar1_spacing(timepoint_positions: Option<&[f64]>, timepoint_labels: &[String]) -> Result<(), StatsError> {
    if let Some(pos) = timepoint_positions {
        if pos.len() != timepoint_labels.len() {
            return Err(StatsError::DimensionMismatch { expected: timepoint_labels.len(), actual: pos.len() });
        }
        return check_equal_spacing(pos);
    }
    if timepoint_labels.len() >= 2 {
        let mut parsed = Vec::with_capacity(timepoint_labels.len());
        let mut all_numeric = true;
        for lbl in timepoint_labels {
            if let Ok(v) = lbl.trim().parse::<f64>()
                && v.is_finite()
            {
                parsed.push(v);
            } else {
                all_numeric = false;
                break;
            }
        }
        if all_numeric {
            check_equal_spacing(&parsed)?;
        }
    }
    Ok(())
}

fn ar1_prepare_clusters(
    x: &DenseMatrix,
    y: &[f64],
    cluster_ids: &[usize],
    timepoint_ids: &[usize],
    timepoint_labels: &[String],
    timepoint_positions: Option<&[f64]>,
    terms: &[(&str, usize, usize)],
) -> Result<Ar1Prepared, StatsError> {
    let n = x.nrows();
    if y.len() != n {
        return Err(StatsError::Math(curvebook_math::MathError::DimensionMismatch { expected: n, actual: y.len() }));
    }
    if cluster_ids.len() != n {
        return Err(StatsError::Math(curvebook_math::MathError::DimensionMismatch { expected: n, actual: cluster_ids.len() }));
    }
    if timepoint_ids.len() != n {
        return Err(StatsError::Math(curvebook_math::MathError::DimensionMismatch { expected: n, actual: timepoint_ids.len() }));
    }
    if !x.all_finite() {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "x", value: f64::NAN }));
    }
    validate_finite_slice(y)?;
    let n_declared = timepoint_labels.len();
    if n_declared == 0 {
        return Err(StatsError::EmptyInput);
    }
    validate_ar1_spacing(timepoint_positions, timepoint_labels)?;

    let mut tp_seen = vec![false; n_declared];
    for &tp in timepoint_ids {
        if tp >= n_declared {
            return Err(StatsError::InvalidParameter { name: "timepoint_id", value: tp as f64 });
        }
        tp_seen[tp] = true;
    }
    let mut active_tp_indices = Vec::new();
    let mut active_labels = Vec::new();
    for (orig_tp, &seen) in tp_seen.iter().enumerate() {
        if seen {
            active_tp_indices.push(orig_tp);
            active_labels.push(timepoint_labels[orig_tp].clone());
        }
    }
    if active_tp_indices.is_empty() {
        return Err(StatsError::EmptyInput);
    }

    let (x_red, reduced_terms, col_map, p_eff) = unstructured_reduce_design(x, terms)?;
    if n <= p_eff {
        return Err(StatsError::InsufficientSampleSize { context: "AR(1) RM REML", required: p_eff + 1, actual: n });
    }

    let y_moments = SummaryMoments::from_slice(y)?;
    let y_scale_raw = (y_moments.css / (n as f64)).sqrt();
    let y_scale = if y_scale_raw.is_finite() && y_scale_raw > 0.0 { y_scale_raw } else { 1.0 };
    let y_scaled: Vec<f64> = y.iter().map(|&v| v / y_scale).collect();

    let mut grouped = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    for (row_idx, &cid) in cluster_ids.iter().enumerate() {
        grouped.entry(cid).or_default().push(row_idx);
    }
    let mut blocks = Vec::with_capacity(grouped.len());
    for mut rows in grouped.into_values() {
        rows.sort_by_key(|&r| timepoint_ids[r]);
        let m = rows.len();
        let mut grid_tps = Vec::with_capacity(m);
        let mut x_c_data = Vec::with_capacity(m * p_eff);
        let mut y_c = Vec::with_capacity(m);
        for &r in &rows {
            let orig_tp = timepoint_ids[r];
            if grid_tps.last() == Some(&orig_tp) {
                return Err(StatsError::InvalidParameter { name: "timepoint_id", value: orig_tp as f64 });
            }
            grid_tps.push(orig_tp);
            y_c.push(y_scaled[r]);
            for c in 0..p_eff {
                x_c_data.push(x_red.get(r, c).unwrap_or(0.0));
            }
        }
        let x_c = DenseMatrix::from_row_major(m, p_eff, x_c_data)?;
        blocks.push(Ar1ClusterBlock { x_c, y_c, grid_tps });
    }
    Ok(Ar1Prepared { blocks, reduced_terms, col_map, active_tp_indices, active_labels, p_eff, n_obs: n, y_scale })
}

fn ar1_corr_block(grid_tps: &[usize], rho: f64) -> Result<DenseMatrix, StatsError> {
    let m = grid_tps.len();
    let mut data = checked_dense_vec(m, m)?;
    for a in 0..m {
        data[a * m + a] = 1.0;
        for b in (a + 1)..m {
            let lag = grid_tps[a].abs_diff(grid_tps[b]);
            let val = if lag == 0 { 1.0 } else { rho.powi(i32::try_from(lag).unwrap_or(i32::MAX)) };
            data[a * m + b] = val;
            data[b * m + a] = val;
        }
    }
    DenseMatrix::from_row_major(m, m, data).map_err(StatsError::from)
}

fn ar1_d1_block(grid_tps: &[usize], rho: f64, wrt_rho_sq: bool) -> Result<DenseMatrix, StatsError> {
    let m = grid_tps.len();
    let mut d1 = checked_dense_vec(m, m)?;
    for a in 0..m {
        for b in (a + 1)..m {
            let lag = grid_tps[a].abs_diff(grid_tps[b]);
            let v1 = if lag == 0 {
                0.0
            } else if wrt_rho_sq {
                let k = lag / 2;
                if k == 0 {
                    0.0
                } else if k == 1 {
                    1.0
                } else {
                    let rho_sq = rho * rho;
                    (k as f64) * rho_sq.powi(i32::try_from(k - 1).unwrap_or(i32::MAX))
                }
            } else if lag == 1 {
                1.0
            } else {
                (lag as f64) * rho.powi(i32::try_from(lag - 1).unwrap_or(i32::MAX))
            };
            d1[a * m + b] = v1;
            d1[b * m + a] = v1;
        }
    }
    DenseMatrix::from_row_major(m, m, d1).map_err(StatsError::from)
}

fn ar1_eval_profile(blocks: &[Ar1ClusterBlock], p_eff: usize, n_minus_p: f64, rho: f64) -> Result<RiProfileEval, StatsError> {
    let mut sum_ln_det_r = 0.0_f64;
    let mut xtvx_data = vec![0.0_f64; p_eff * p_eff];
    let mut xtvy = vec![0.0_f64; p_eff];
    let mut inv_blocks = Vec::with_capacity(blocks.len());

    for block in blocks {
        let m = block.grid_tps.len();
        let r_mat = ar1_corr_block(&block.grid_tps, rho)?;
        let chol_r = cholesky(&r_mat)?;
        sum_ln_det_r += chol_r.ln_det();
        let w_c = chol_r.inverse()?;
        let w_c_x_c = w_c.matmul(&block.x_c)?;
        let w_c_y_c = w_c.matvec(&block.y_c)?;
        for a in 0..m {
            for c1 in 0..p_eff {
                let x_a1 = block.x_c.get(a, c1).unwrap_or(0.0);
                xtvy[c1] += x_a1 * w_c_y_c[a];
                for c2 in c1..p_eff {
                    xtvx_data[c1 * p_eff + c2] += x_a1 * w_c_x_c.get(a, c2).unwrap_or(0.0);
                }
            }
        }
        inv_blocks.push(w_c);
    }
    for c1 in 0..p_eff {
        for c2 in 0..c1 {
            xtvx_data[c1 * p_eff + c2] = xtvx_data[c2 * p_eff + c1];
        }
    }
    let chol_x = cholesky(&symmetrize_dense(&DenseMatrix::from_row_major(p_eff, p_eff, xtvx_data)?)?)?;
    let ln_det_xtvx = chol_x.ln_det();
    let phi_rel = chol_x.inverse()?;
    let beta = chol_x.solve(&xtvy)?;

    let mut rss_acc = NeumaierSum::new();
    for (block, w_c) in blocks.iter().zip(inv_blocks.iter()) {
        let xb = block.x_c.matvec(&beta)?;
        let r_c: Vec<f64> = block.y_c.iter().zip(xb.iter()).map(|(&yv, &bv)| yv - bv).collect();
        let w_r_c = w_c.matvec(&r_c)?;
        let q_c: f64 = r_c.iter().zip(w_r_c.iter()).map(|(&r, &wr)| r * wr).sum();
        rss_acc.add(q_c);
    }
    let rss = rss_acc.total().max(1e-30);
    let sigma2 = rss / n_minus_p;
    let ll = -0.5 * (n_minus_p * sigma2.ln() + sum_ln_det_r + ln_det_xtvx + n_minus_p);
    Ok((ll, sigma2, phi_rel, beta))
}

#[allow(clippy::too_many_arguments)]
fn ar1_build_fisher_mats(
    blocks: &[Ar1ClusterBlock],
    p_eff: usize,
    n_obs: usize,
    rho: f64,
    sigma2: f64,
    phi: &DenseMatrix,
    rho_identifiable: bool,
    rho_sign_unidentifiable: bool,
) -> Result<OwnedRemlFisherMats, StatsError> {
    if !rho_identifiable {
        let mut m0_data = checked_dense_vec(p_eff, p_eff)?;
        for block in blocks {
            let r_mat = ar1_corr_block(&block.grid_tps, rho)?;
            let w_c = cholesky(&r_mat)?.inverse()?;
            let xtwx = block.x_c.transpose().matmul(&w_c)?.matmul(&block.x_c)?;
            for (dst, &v) in m0_data.iter_mut().zip(xtwx.as_slice().iter()) {
                *dst += v;
            }
        }
        let inv_s2 = 1.0 / sigma2;
        let inv_s4 = inv_s2 * inv_s2;
        let inv_s6 = inv_s4 * inv_s2;
        let m0_base = symmetrize_dense(&DenseMatrix::from_row_major(p_eff, p_eff, m0_data)?)?;
        let m0 = scale_dense(&m0_base, inv_s4)?;
        let q00 = scale_dense(&m0_base, inv_s6)?;
        let pm0 = phi.matmul(&m0)?;
        let ie00 = 0.5 * ((n_obs as f64) * inv_s4 - 2.0 * trace_product(phi, &q00) + trace_product(&pm0, &pm0));
        let info_e = DenseMatrix::from_row_major(1, 1, vec![ie00])?;
        let w_info_inv = invert_reml_info(&info_e)?;
        let q_w = scale_dense(&q00, w_info_inv.get(0, 0).unwrap_or(0.0))?;
        return Ok(OwnedRemlFisherMats { info_e, w_info_inv: Some(w_info_inv), m_mats: vec![m0], q_term: RemlFisherQ::Contracted(q_w) });
    }

    let mut m0_raw = checked_dense_vec(p_eff, p_eff)?;
    let mut m1_raw = checked_dense_vec(p_eff, p_eff)?;
    let mut q11_raw = checked_dense_vec(p_eff, p_eff)?;
    let mut tr_wr1 = 0.0_f64;
    let mut tr_wr1_wr1 = 0.0_f64;

    for block in blocks {
        let r_mat = ar1_corr_block(&block.grid_tps, rho)?;
        let w_c = cholesky(&r_mat)?.inverse()?;
        let d1 = ar1_d1_block(&block.grid_tps, rho, rho_sign_unidentifiable)?;
        let wr1 = w_c.matmul(&d1)?;
        let m_c = block.grid_tps.len();
        for i in 0..m_c {
            tr_wr1 += wr1.get(i, i).unwrap_or(0.0);
        }
        tr_wr1_wr1 += trace_product(&wr1, &wr1);

        let xt_w = block.x_c.transpose().matmul(&w_c)?;
        let w_x = w_c.matmul(&block.x_c)?;
        let m0_c = xt_w.matmul(&block.x_c)?;
        let m1_c = xt_w.matmul(&d1)?.matmul(&w_x)?;
        let q11_c = xt_w.matmul(&d1)?.matmul(&wr1)?.matmul(&w_x)?;

        for (dst, &v) in m0_raw.iter_mut().zip(m0_c.as_slice().iter()) {
            *dst += v;
        }
        for (dst, &v) in m1_raw.iter_mut().zip(m1_c.as_slice().iter()) {
            *dst += v;
        }
        for (dst, &v) in q11_raw.iter_mut().zip(q11_c.as_slice().iter()) {
            *dst += v;
        }
    }

    let inv_s2 = 1.0 / sigma2;
    let inv_s4 = inv_s2 * inv_s2;
    let inv_s6 = inv_s4 * inv_s2;

    let m0_base = symmetrize_dense(&DenseMatrix::from_row_major(p_eff, p_eff, m0_raw)?)?;
    let m1_base = symmetrize_dense(&DenseMatrix::from_row_major(p_eff, p_eff, m1_raw)?)?;
    let q11_base = symmetrize_dense(&DenseMatrix::from_row_major(p_eff, p_eff, q11_raw)?)?;

    let m0 = scale_dense(&m0_base, inv_s4)?;
    let m1 = scale_dense(&m1_base, inv_s2)?;
    let q00 = scale_dense(&m0_base, inv_s6)?;
    let q01 = scale_dense(&m1_base, inv_s4)?;
    let q11 = scale_dense(&q11_base, inv_s2)?;

    let m_mats = vec![m0, m1];
    let q_grid = [[&q00, &q01], [&q01, &q11]];
    let tr_vg_vg = [[(n_obs as f64) * inv_s4, tr_wr1 * inv_s2], [tr_wr1 * inv_s2, tr_wr1_wr1]];

    let mut ie_data = [0.0_f64; 4];
    for r in 0..2 {
        let pm_r = phi.matmul(&m_mats[r])?;
        for s in r..2 {
            let pm_s = phi.matmul(&m_mats[s])?;
            let ie_rs = 0.5 * (tr_vg_vg[r][s] - 2.0 * trace_product(phi, q_grid[r][s]) + trace_product(&pm_r, &pm_s));
            ie_data[r * 2 + s] = ie_rs;
            ie_data[s * 2 + r] = ie_rs;
        }
    }
    let info_e = symmetrize_dense(&DenseMatrix::from_row_major(2, 2, ie_data.to_vec())?)?;
    let w_info_inv = invert_reml_info(&info_e)?;
    let q_mats = vec![vec![q00, q01.clone()], vec![q01, q11]];
    Ok(OwnedRemlFisherMats { info_e, w_info_inv: Some(w_info_inv), m_mats, q_term: RemlFisherQ::Grid(q_mats) })
}

/// Fit a first-order autoregressive AR(1) repeated-measures residual covariance model
/// (`Cov(e_i, e_j) = sigma^2 * rho^|i - j|`) via profile REML on the bounded transformed scale
/// `rho = tanh(eta)` (Wolfinger 1993; Pinheiro & Bates 2000), with Fai & Cornelius (1996)
/// Satterthwaite and Kenward & Roger (1997, 2009) fixed-effect inference.
///
/// Requires equally spaced timepoints; unequally spaced timepoints are rejected with a typed
/// [`StatsError::InvalidParameter`] error.
pub fn fit_ar1_rm_reml(
    x: &DenseMatrix,
    y: &[f64],
    cluster_ids: &[usize],
    timepoint_ids: &[usize],
    timepoint_labels: &[String],
    terms: &[(&str, usize, usize)],
) -> Result<Ar1RemlResult, StatsError> {
    fit_ar1_rm_reml_with_options_and_core(
        x,
        y,
        cluster_ids,
        timepoint_ids,
        timepoint_labels,
        None,
        terms,
        MixedModelDfMethod::KenwardRoger,
        AR1_DEFAULT_MAX_ITERS,
    )
    .map(|(res, _)| res)
}

/// Variant of [`fit_ar1_rm_reml`] selecting Kenward–Roger vs Fai–Cornelius Satterthwaite fixed-effect inference.
pub fn fit_ar1_rm_reml_with_df_method(
    x: &DenseMatrix,
    y: &[f64],
    cluster_ids: &[usize],
    timepoint_ids: &[usize],
    timepoint_labels: &[String],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
) -> Result<Ar1RemlResult, StatsError> {
    fit_ar1_rm_reml_with_options_and_core(x, y, cluster_ids, timepoint_ids, timepoint_labels, None, terms, df_method, AR1_DEFAULT_MAX_ITERS)
        .map(|(res, _)| res)
}

/// Variant of [`fit_ar1_rm_reml`] accepting explicit numeric `timepoint_positions` (for equal-spacing
/// validation), denominator *df* method, and bounded optimization iteration limit.
#[allow(clippy::too_many_arguments)]
pub fn fit_ar1_rm_reml_with_options(
    x: &DenseMatrix,
    y: &[f64],
    cluster_ids: &[usize],
    timepoint_ids: &[usize],
    timepoint_labels: &[String],
    timepoint_positions: Option<&[f64]>,
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    max_iters: usize,
) -> Result<Ar1RemlResult, StatsError> {
    fit_ar1_rm_reml_with_options_and_core(x, y, cluster_ids, timepoint_ids, timepoint_labels, timepoint_positions, terms, df_method, max_iters)
        .map(|(res, _)| res)
}

#[allow(clippy::too_many_arguments)]
pub(in crate::anova) fn fit_ar1_rm_reml_with_options_and_core(
    x: &DenseMatrix,
    y: &[f64],
    cluster_ids: &[usize],
    timepoint_ids: &[usize],
    timepoint_labels: &[String],
    timepoint_positions: Option<&[f64]>,
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    max_iters: usize,
) -> Result<(Ar1RemlResult, RemlContrastCore), StatsError> {
    let prep = ar1_prepare_clusters(x, y, cluster_ids, timepoint_ids, timepoint_labels, timepoint_positions, terms)?;
    let n_minus_p = (prep.n_obs - prep.p_eff) as f64;
    let mut has_any_lag = false;
    let mut has_odd_lag = false;
    for block in &prep.blocks {
        let m = block.grid_tps.len();
        if m >= 2 {
            has_any_lag = true;
            for a in 0..m {
                for b in (a + 1)..m {
                    if block.grid_tps[a].abs_diff(block.grid_tps[b]) % 2 == 1 {
                        has_odd_lag = true;
                    }
                }
            }
        }
    }
    let rho_identifiable = has_any_lag;
    let rho_sign_unidentifiable = has_any_lag && !has_odd_lag;

    let (eta_hat, rho_hat, (opt_ll, sigma2_scaled, phi_rel, beta_scaled), iterations, at_boundary) = if !rho_identifiable {
        let ev = ar1_eval_profile(&prep.blocks, prep.p_eff, n_minus_p, 0.0)?;
        (0.0, 0.0, ev, 0, false)
    } else {
        if max_iters == 0 {
            return Err(StatsError::NotConverged { algorithm: "ar1_reml" });
        }
        let eval_eta = |eta: f64| -> Result<(f64, RiProfileEval), StatsError> {
            let rho = eta.tanh();
            let ev = ar1_eval_profile(&prep.blocks, prep.p_eff, n_minus_p, rho)?;
            Ok((rho, ev))
        };

        // When only even within-subject lags are observed, L_REML(rho) == L_REML(-rho);
        // search the canonical non-negative domain [0, AR1_ETA_MAX] so `rho` is >= 0.
        let eta_min = if rho_sign_unidentifiable { 0.0 } else { -AR1_ETA_MAX };
        let n_grid = if rho_sign_unidentifiable { 50_usize } else { 100_usize };
        let step = (AR1_ETA_MAX - eta_min) / (n_grid as f64);
        let mut best_eta = 0.0_f64;
        let mut best_ll = f64::NEG_INFINITY;
        for i in 0..=n_grid {
            let eta = eta_min + (i as f64) * step;
            if let Ok((_, (ll, _, _, _))) = eval_eta(eta)
                && ll.is_finite()
                && ll > best_ll
            {
                best_ll = ll;
                best_eta = eta;
            }
        }
        if !best_ll.is_finite() {
            return Err(StatsError::NotConverged { algorithm: "ar1_reml" });
        }

        let mut a = (best_eta - step).max(eta_min);
        let mut b = (best_eta + step).min(AR1_ETA_MAX);
        let phi_gold = 0.5 * (5.0_f64.sqrt() - 1.0);
        let mut c = b - phi_gold * (b - a);
        let mut d = a + phi_gold * (b - a);
        let mut fc = eval_eta(c).map_or(f64::NEG_INFINITY, |(_, ev)| ev.0);
        let mut fd = eval_eta(d).map_or(f64::NEG_INFINITY, |(_, ev)| ev.0);
        let mut iters_used = 0_usize;
        for iter in 0..max_iters {
            iters_used = iter + 1;
            if (b - a).abs() <= 1e-10 {
                break;
            }
            if fc < fd {
                a = c;
                c = d;
                fc = fd;
                d = a + phi_gold * (b - a);
                fd = eval_eta(d).map_or(f64::NEG_INFINITY, |(_, ev)| ev.0);
            } else {
                b = d;
                d = c;
                fd = fc;
                c = b - phi_gold * (b - a);
                fc = eval_eta(c).map_or(f64::NEG_INFINITY, |(_, ev)| ev.0);
            }
        }
        if (b - a).abs() > 1e-6 {
            return Err(StatsError::NotConverged { algorithm: "ar1_reml" });
        }
        let mid = 0.5 * (a + b);
        let (mid_rho, mid_ev) = eval_eta(mid)?;
        let (chosen_eta, chosen_rho, chosen_ev) = if mid_ev.0 >= best_ll {
            (mid, mid_rho, mid_ev)
        } else {
            let (br, bev) = eval_eta(best_eta)?;
            (best_eta, br, bev)
        };
        if !chosen_ev.0.is_finite() {
            return Err(StatsError::NotConverged { algorithm: "ar1_reml" });
        }
        let boundary = if rho_sign_unidentifiable { chosen_eta >= AR1_ETA_MAX - 1e-3 } else { chosen_eta.abs() >= AR1_ETA_MAX - 1e-3 };
        (chosen_eta, chosen_rho, chosen_ev, iters_used, boundary)
    };
    let _ = eta_hat;

    let var_scale = prep.y_scale * prep.y_scale;
    let sigma2 = sigma2_scaled * var_scale;
    let reml_log_lik = opt_ll - n_minus_p * prep.y_scale.ln();
    let n_cov_params = if rho_identifiable { 2 } else { 1 };
    let (aic, bic) = reml_aic_bic(reml_log_lik, n_minus_p, prep.p_eff, n_cov_params);
    let beta: Vec<f64> = beta_scaled.into_iter().map(|b| b * prep.y_scale).collect();
    let phi = scale_dense(&phi_rel, sigma2)?;
    let phi_scaled = scale_dense(&phi_rel, sigma2_scaled)?;

    let fisher_scaled =
        ar1_build_fisher_mats(&prep.blocks, prep.p_eff, prep.n_obs, rho_hat, sigma2_scaled, &phi_scaled, rho_identifiable, rho_sign_unidentifiable)?;
    let inv_scale2 = 1.0 / var_scale;
    let inv_scale4 = inv_scale2 * inv_scale2;
    let beta_scaled_for_wald: Vec<f64> = beta.iter().map(|&b| b / prep.y_scale).collect();
    let ((mut fixed_terms, satterthwaite_df, kenward_roger_df), mut core) =
        eval_reml_wald_terms_for_df(&phi_scaled, &beta_scaled_for_wald, sigma2_scaled, &fisher_scaled, &prep.reduced_terms, n_minus_p, df_method)?;
    core.y_scale = prep.y_scale;
    core.col_map = prep.col_map;
    let _ = (phi, inv_scale4);
    for term in &mut fixed_terms {
        if let Some(f_val) = term.f_statistic {
            let ms = f_val * sigma2;
            term.ms = ms;
            term.ss = ms * term.df;
        }
    }

    let t_obs = prep.active_tp_indices.len();
    let mut correlation_matrix = vec![vec![0.0_f64; t_obs]; t_obs];
    let mut covariance_matrix = vec![vec![0.0_f64; t_obs]; t_obs];
    for (i, &ti) in prep.active_tp_indices.iter().enumerate() {
        correlation_matrix[i][i] = 1.0;
        covariance_matrix[i][i] = sigma2;
        for (j, &tj) in prep.active_tp_indices.iter().enumerate().skip(i + 1) {
            let lag = ti.abs_diff(tj);
            let (c_ij, v_ij) = if rho_sign_unidentifiable && lag % 2 == 1 {
                (f64::NAN, f64::NAN)
            } else {
                let c = rho_hat.powi(i32::try_from(lag).unwrap_or(i32::MAX));
                (c, sigma2 * c)
            };
            correlation_matrix[i][j] = c_ij;
            correlation_matrix[j][i] = c_ij;
            covariance_matrix[i][j] = v_ij;
            covariance_matrix[j][i] = v_ij;
        }
    }

    let two_timepoint_cs_equivalent = t_obs == 2 && rho_hat >= 0.0;
    let res = Ar1RemlResult {
        timepoint_labels: prep.active_labels,
        active_timepoint_indices: prep.active_tp_indices,
        sigma2,
        rho: rho_hat,
        rho_sign_unidentifiable,
        covariance_matrix,
        correlation_matrix,
        reml_log_lik,
        aic,
        bic,
        fixed_terms,
        satterthwaite_df,
        kenward_roger_df,
        converged: true,
        at_boundary,
        two_timepoint_cs_equivalent,
        iterations,
    };
    Ok((res, core))
}

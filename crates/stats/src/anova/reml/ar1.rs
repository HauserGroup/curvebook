//! AR(1) repeated-measures REML mixed-effects solver with profile-likelihood autocorrelation
//! estimation and Satterthwaite / Kenward–Roger fixed-effect Wald tests.
//!
//! References:
//! - Patterson, H. D., & Thompson, R. (1971). *Biometrika* 58(3):545–554.
//! - Wolfinger, R. (1993). *Comm. Stat. – Sim. & Comp.* 22(4):1079–1106.
//! - Kenward, M. G., & Roger, J. H. (1997, 2009). *Biometrics* 53(3):983–997; *CSDA* 53(7):2583–2595.

use curvebook_doc::MixedModelDfMethod;
use curvebook_math::linalg::{DenseMatrix, cholesky};
use curvebook_math::sum::{NeumaierSum, SummaryMoments};

use super::{
    AR1_DEFAULT_MAX_ITERS, AR1_ETA_MAX, OwnedRemlFisherMats, RemlContrastCore, RemlFisherQ, RemlTermContrast, RiProfileEval,
    eval_reml_wald_terms_for_df, invert_reml_info, reml_aic_bic, scale_dense, symmetrize_dense, trace_product,
};
use crate::anova::factorial::checked_dense_vec;
use crate::anova::reml_unstructured::unstructured_reduce_design;
use crate::anova::results::Ar1RemlResult;
use crate::common::validate_finite_slice;
use crate::error::StatsError;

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

pub(in crate::anova) struct Ar1RemlSpec<'a> {
    pub(in crate::anova) x: &'a DenseMatrix,
    pub(in crate::anova) y: &'a [f64],
    pub(in crate::anova) cluster_ids: &'a [usize],
    pub(in crate::anova) timepoint_ids: &'a [usize],
    pub(in crate::anova) timepoint_labels: &'a [String],
    pub(in crate::anova) timepoint_positions: Option<&'a [f64]>,
    pub(in crate::anova) terms: &'a [(&'a str, usize, usize)],
    pub(in crate::anova) df_method: MixedModelDfMethod,
    pub(in crate::anova) max_iters: usize,
}

fn ar1_build_fisher_mats(
    prep: &Ar1Prepared,
    rho: f64,
    sigma2: f64,
    phi: &DenseMatrix,
    rho_identifiable: bool,
    rho_sign_unidentifiable: bool,
) -> Result<OwnedRemlFisherMats, StatsError> {
    let blocks = &prep.blocks;
    let p_eff = prep.p_eff;
    let n_obs = prep.n_obs;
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
    fit_ar1_rm_reml_with_options_and_core(&Ar1RemlSpec {
        x,
        y,
        cluster_ids,
        timepoint_ids,
        timepoint_labels,
        timepoint_positions: None,
        terms,
        df_method: MixedModelDfMethod::KenwardRoger,
        max_iters: AR1_DEFAULT_MAX_ITERS,
    })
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
    fit_ar1_rm_reml_with_options_and_core(&Ar1RemlSpec {
        x,
        y,
        cluster_ids,
        timepoint_ids,
        timepoint_labels,
        timepoint_positions: None,
        terms,
        df_method,
        max_iters: AR1_DEFAULT_MAX_ITERS,
    })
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
    fit_ar1_rm_reml_with_options_and_core(&Ar1RemlSpec {
        x,
        y,
        cluster_ids,
        timepoint_ids,
        timepoint_labels,
        timepoint_positions,
        terms,
        df_method,
        max_iters,
    })
    .map(|(res, _)| res)
}

pub(in crate::anova) fn fit_ar1_rm_reml_with_options_and_core(spec: &Ar1RemlSpec<'_>) -> Result<(Ar1RemlResult, RemlContrastCore), StatsError> {
    let Ar1RemlSpec { x, y, cluster_ids, timepoint_ids, timepoint_labels, timepoint_positions, terms, df_method, max_iters } = *spec;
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

    let fisher_scaled = ar1_build_fisher_mats(&prep, rho_hat, sigma2_scaled, &phi_scaled, rho_identifiable, rho_sign_unidentifiable)?;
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

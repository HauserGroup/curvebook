//! Multi-variance-component REML mixed-effects solver using EM + Average Information (AI-REML)
//! updates with Satterthwaite / Kenward–Roger fixed-effect Wald tests.
//!
//! References:
//! - Gilmour, A. R., Thompson, R., & Cullis, B. R. (1995). *Biometrics* 51(4):1440–1450.
//! - Patterson, H. D., & Thompson, R. (1971). *Biometrika* 58(3):545–554.
//! - Kenward, M. G., & Roger, J. H. (1997). *Biometrics* 53(3):983–997.

use curvebook_doc::{MixedModelDfMethod, RemlZeroVariancePolicy};
use curvebook_math::linalg::{DenseMatrix, cholesky, solve_linear_least_squares, sym_eigen};
use curvebook_math::sum::SummaryMoments;

use super::{
    MultiVcEvalState, OwnedRemlFisherMats, RemlContrastCore, RemlFisherQ, RemlTermContrast, dense_sub, eval_reml_wald_terms_for_df, reml_aic_bic,
    symmetrize_dense, trace_product,
};
use crate::anova::factorial::checked_dense_vec;
use crate::anova::reml_unstructured::unstructured_reduce_design;
use crate::anova::results::MultiVcRemlResult;
use crate::common::validate_finite_slice;
use crate::error::StatsError;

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

pub(in crate::anova) struct MultiVcModelRef<'a> {
    pub(in crate::anova) x: &'a DenseMatrix,
    pub(in crate::anova) y: &'a [f64],
    pub(in crate::anova) gs: &'a [DenseMatrix],
    pub(in crate::anova) dofs: &'a [f64],
}

pub(in crate::anova) fn multi_vc_ai_step(
    model: &MultiVcModelRef<'_>,
    theta: &mut [f64],
    n_minus_p: f64,
    allow_negative: bool,
    cached_state: &mut Option<MultiVcEvalState>,
) -> Result<(bool, bool), StatsError> {
    let MultiVcModelRef { x, y, gs, dofs } = *model;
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
        let (step_conv, used_ai) = multi_vc_ai_step(
            &MultiVcModelRef { x: &x_red, y: &y_scaled, gs: &gs, dofs: &dofs },
            &mut theta,
            n_minus_p,
            allow_negative,
            &mut cached_state,
        )?;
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
                return fit_multi_vc_ols_fallback(MultiVcOlsFallbackCtx {
                    x_red: &x_red,
                    y_scaled: &y_scaled,
                    y_scale,
                    names: &names,
                    reduced_terms: &reduced_terms,
                    col_map,
                    n_minus_p,
                    df_method,
                });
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
        return fit_multi_vc_ols_fallback(MultiVcOlsFallbackCtx {
            x_red: &x_red,
            y_scaled: &y_scaled,
            y_scale,
            names: &names,
            reduced_terms: &reduced_terms,
            col_map,
            n_minus_p,
            df_method,
        });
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

struct MultiVcOlsFallbackCtx<'a> {
    x_red: &'a DenseMatrix,
    y_scaled: &'a [f64],
    y_scale: f64,
    names: &'a [String],
    reduced_terms: &'a [RemlTermContrast],
    col_map: Vec<Option<usize>>,
    n_minus_p: f64,
    df_method: MixedModelDfMethod,
}

fn fit_multi_vc_ols_fallback(ctx: MultiVcOlsFallbackCtx<'_>) -> Result<(MultiVcRemlResult, RemlContrastCore), StatsError> {
    let MultiVcOlsFallbackCtx { x_red, y_scaled, y_scale, names, reduced_terms, col_map, n_minus_p, df_method } = ctx;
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

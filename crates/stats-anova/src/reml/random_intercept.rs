//! Random-intercept REML mixed-effects solver with profile-likelihood variance-ratio
//! optimization and Satterthwaite / Kenward–Roger fixed-effect Wald tests.
//!
//! References:
//! - Patterson, H. D., & Thompson, R. (1971). *Biometrika* 58(3):545–554.
//! - Kenward, M. G., & Roger, J. H. (1997). *Biometrics* 53(3):983–997.
//! - Self, S. G., & Liang, K.-Y. (1987). *JASA* 82(398):605–610.

use curvebook_doc::{MixedModelDfMethod, RemlZeroVariancePolicy};
use curvebook_math::dist::chi2_sf;
use curvebook_math::linalg::DenseMatrix;

use super::{
    OwnedRemlFisherMats, REML_LOG1P_TAU_MAX, RemlContrastCore, RemlFisherQ, RiProfileEval, build_zero_variance_reml_terms,
    eval_reml_wald_terms_for_df, prepare_reml_y, reml_aic_bic, ri_build_fisher_mats, ri_eval_profile, ri_precompute_clusters, scale_dense,
};
use crate::reml_unstructured::unstructured_reduce_design;
use crate::results::MixedRemlResult;
use curvebook_stats_core::common::validate_finite_slice;
use curvebook_stats_core::error::StatsError;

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

pub(crate) fn fit_random_intercept_reml_with_method_and_core(
    x: &DenseMatrix,
    y: &[f64],
    cluster_ids: &[usize],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
) -> Result<(MixedRemlResult, RemlContrastCore), StatsError> {
    fit_random_intercept_reml_with_policy_and_core(x, y, cluster_ids, terms, df_method, RemlZeroVariancePolicy::BoundAtZero)
}

pub(crate) fn fit_random_intercept_reml_with_policy_and_core(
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
        return Err(StatsError::DimensionMismatch { expected: n, actual: y.len() });
    }
    if cluster_ids.len() != n {
        return Err(StatsError::DimensionMismatch { expected: n, actual: cluster_ids.len() });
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
    let prep_y = prepare_reml_y(&x_red, y, &reduced_terms)?;
    if prep_y.is_zero_variance {
        let ((fixed_terms, satterthwaite_df, kenward_roger_df), core) =
            build_zero_variance_reml_terms(&x_red, &prep_y, &reduced_terms, col_map, n_minus_p, df_method)?;
        return Ok((
            MixedRemlResult {
                sigma2_random: 0.0,
                sigma2_error: 0.0,
                icc: 0.0,
                reml_log_lik: f64::NAN,
                aic: f64::NAN,
                bic: f64::NAN,
                lrt_random_chi2: 0.0,
                lrt_random_p: 1.0,
                fixed_terms,
                satterthwaite_df,
                kenward_roger_df,
                converged: true,
                at_boundary: true,
            },
            core,
        ));
    }
    let y_scale = prep_y.y_scale;
    let clusters = ri_precompute_clusters(&x_red, &prep_y.y_scaled, cluster_ids);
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

    let sigma2_u_scaled = tau_hat * sigma2_e_scaled;
    let icc = if sigma2_u_scaled + sigma2_e_scaled > 0.0 { sigma2_u_scaled / (sigma2_u_scaled + sigma2_e_scaled) } else { 0.0 };
    let reml_log_lik = opt_ll - n_minus_p * y_scale.ln();
    let phi_scaled = scale_dense(&xtvx_rel_inv, sigma2_e_scaled)?;

    let drop_to_ols = tau_hat == 0.0 && matches!(policy, RemlZeroVariancePolicy::DropZeroRandomTerm | RemlZeroVariancePolicy::LegacyFallback);
    let fisher = if drop_to_ols {
        OwnedRemlFisherMats { info_e: DenseMatrix::zeros(0, 0)?, w_info_inv: None, m_mats: Vec::new(), q_term: RemlFisherQ::None }
    } else {
        ri_build_fisher_mats(&clusters, p_eff, n, tau_hat, sigma2_e_scaled, &xtvx_rel_inv)?
    };
    let ((mut fixed_terms, satterthwaite_df, kenward_roger_df), mut core) =
        eval_reml_wald_terms_for_df(&phi_scaled, &beta_scaled, sigma2_e_scaled, &fisher, &reduced_terms, n_minus_p, df_method)?;
    core.y_scale = y_scale;
    core.col_map = col_map;
    if prep_y.y_shift != 0.0 {
        core.restore_intercept(prep_y.y_shift);
    }

    let sigma2_e = (sigma2_e_scaled * y_scale) * y_scale;
    let sigma2_u = tau_hat * sigma2_e;
    for term in &mut fixed_terms {
        if let Some(f_val) = term.f_statistic {
            let ms = f_val * sigma2_e;
            term.ms = ms;
            term.ss = ms * term.df;
        }
    }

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

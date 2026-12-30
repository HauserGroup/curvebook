//! Cox Proportional Hazards regression (Breslow, Efron, and Exact ties) with
//! Schoenfeld residual proportional-hazards diagnostics, Breslow baseline survival,
//! martingale/deviance residuals, and Harrell's C-index.
//!
//! References:
//! - Cox, D. R. (1972). *JRSS-B*, 34(2), 187-220. `doi:10.1111/j.2517-6161.1972.tb00899.x`.
//! - Breslow, N. (1974). *Biometrics*, 30(1), 89-99. `doi:10.2307/2529620`.
//! - Efron, B. (1977). *JASA*, 72(359), 557-565. `doi:10.1080/01621459.1977.10480613`.
//! - Gail, M. H., Lubin, J. H., & Rubinstein, L. V. (1981). *Biometrika*, 68(3), 703-707.
//! - Schoenfeld, D. (1982). *Biometrika*, 69(1), 239-241. `doi:10.1093/biomet/69.1.239`.
//! - Therneau, T. M., Grambsch, P. M., & Fleming, T. R. (1990). *Biometrika*, 77(1), 147-160.
//! - Grambsch, P. M., & Therneau, T. M. (1994). *Biometrika*, 81(3), 515-526.
//! - Harrell, F. E., et al. (1982). *JAMA*, 247(18), 2543-2546. `doi:10.1001/jama.247.18.2543`.
//! - Therneau, T. M., & Grambsch, P. M. (2000). *Modeling Survival Data: Extending the Cox Model*. Springer.

use curvebook_doc::CoxTieMethod;
use curvebook_math::dist::{chi2_sf, norm_two_sided_isf, norm_two_sided_p};
use curvebook_math::linalg::{DenseMatrix, cholesky, solve_linear_least_squares};
use curvebook_math::sum::SummaryMoments;
use curvebook_math::{ConfidenceLevel, SafeClamp, normalize_zero};
use serde::{Deserialize, Serialize};

use super::{CoxBaselinePoint, CoxCovariateResult, CoxPhResult};
use curvebook_stats_core::common::values_equal_within_rounding;
use curvebook_stats_core::error::StatsError;

// ============================================================================
// Cox Proportional Hazards Regression (Breslow & Efron Ties + Schoenfeld PH)
// ============================================================================

/// Input observation record for Cox Proportional Hazards regression.
#[derive(Debug, Clone, PartialEq)]
pub struct CoxSubject {
    /// Non-negative follow-up time (`>= 0.0`; non-finite or `< 0.0` subjects are rejected).
    pub time: f64,
    /// Event indicator (`true` = failure event observed at `time`, `false` = right-censored).
    pub event: bool,
    /// Covariate design vector `X_i` of fixed length `p >= 1` across all subjects.
    pub x: Vec<f64>,
}

const COX_EXACT_MAX_DP_ELEMS: usize = 4_000_000;
const COX_EXACT_MAX_OPS_PER_EVAL: usize = 50_000_000;

#[derive(Debug, Clone)]
pub(crate) struct OrderedCoxSubject {
    pub(crate) time: f64,
    pub(crate) event: bool,
    pub(crate) x: Vec<f64>,
    pub(crate) orig_idx: usize,
}

pub(crate) struct PreparedCoxOrder {
    pub(crate) ordered: Vec<OrderedCoxSubject>,
    pub(crate) clusters: Vec<CoxTimeCluster>,
    pub(crate) x_sds: Vec<f64>,
}

fn standardize_cox_subjects(subjects: &[CoxSubject], p: usize) -> Result<(Vec<OrderedCoxSubject>, Vec<f64>), StatsError> {
    let nf = subjects.len() as f64;
    let (mut x_means, mut x_sds, mut is_const) = (vec![0.0_f64; p], vec![1.0_f64; p], vec![false; p]);
    for j in 0..p {
        let col: Vec<f64> = subjects.iter().map(|s| s.x[j]).collect();
        let mom = SummaryMoments::from_slice(&col)?;
        x_means[j] = mom.mean;
        if curvebook_math::varies_only_by_rounding(&col) {
            is_const[j] = true;
            continue;
        }
        let max_dev = col.iter().map(|&v| (v - mom.mean).abs()).fold(0.0_f64, f64::max);
        if max_dev > 0.0 {
            let ss_scaled: f64 = col.iter().map(|&v| ((v - mom.mean) / max_dev).powi(2)).sum();
            let sd = max_dev * (ss_scaled / nf).sqrt();
            if sd.is_finite() && sd > 0.0 {
                x_sds[j] = sd;
            }
        }
    }
    let mut ordered: Vec<OrderedCoxSubject> = subjects
        .iter()
        .enumerate()
        .map(|(orig_idx, s)| {
            let xs: Vec<f64> = (0..p).map(|j| if is_const[j] { 0.0 } else { (s.x[j] - x_means[j]) / x_sds[j] }).collect();
            OrderedCoxSubject { time: normalize_zero(s.time), event: s.event, x: xs, orig_idx }
        })
        .collect();
    ordered.sort_by(|a, b| a.time.total_cmp(&b.time).then_with(|| b.event.cmp(&a.event)));
    if ordered.len() >= 2 && values_equal_within_rounding(ordered[0].time, ordered[ordered.len() - 1].time) {
        let t0 = ordered[0].time;
        for s in &mut ordered {
            s.time = t0;
        }
    }
    Ok((ordered, x_sds))
}

pub(crate) fn prepare_cox_ordered(subjects: &[CoxSubject], p: usize) -> Result<PreparedCoxOrder, StatsError> {
    let (ordered, x_sds) = standardize_cox_subjects(subjects, p)?;
    let clusters = build_cox_clusters(&ordered);
    Ok(PreparedCoxOrder { ordered, clusters, x_sds })
}

fn validate_cox_exact_ties_budget(n: usize, clusters: &[CoxTimeCluster], p: usize) -> Result<(), StatsError> {
    let budget_err = |v: f64| StatsError::InvalidParameter { name: "cox_exact_ties_budget", value: v };
    let p_sq = p.checked_mul(p).ok_or_else(|| budget_err(f64::INFINITY))?;
    let p_tri = p.checked_mul(p.saturating_add(1)).map(|v| v / 2).ok_or_else(|| budget_err(f64::INFINITY))?;
    let mut total_ops = 0_usize;
    for cl in clusters {
        let (d, m) = (cl.event_end - cl.risk_start, n - cl.risk_start);
        if d < 2 || d >= m {
            continue;
        }
        let k_target = d.min(m - d);
        if k_target.checked_add(1).and_then(|kp1| kp1.checked_mul(p_sq)).is_none_or(|e| e > COX_EXACT_MAX_DP_ELEMS) {
            return Err(budget_err(((k_target as f64) + 1.0) * (p as f64) * (p as f64)));
        }
        let Some(next_ops) = m.checked_mul(k_target).and_then(|mk| mk.checked_mul(p_tri)).and_then(|ops| total_ops.checked_add(ops)) else {
            return Err(budget_err((m as f64) * (k_target as f64) * (p_tri as f64)));
        };
        if next_ops > COX_EXACT_MAX_OPS_PER_EVAL {
            return Err(budget_err(next_ops as f64));
        }
        total_ops = next_ops;
    }
    Ok(())
}

/// Time transformation applied to observed failure times in the Cox proportional-hazards
/// Schoenfeld residual score test (`Therneau & Grambsch 2000`, Ch. 6; `survival::cox.zph` 3.x).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SchoenfeldTimeTransform {
    /// Left-continuous Kaplan–Meier failure-probability scale `1 - S_KM(t^-)` (default in `survival >= 3.0`).
    #[default]
    Km,
    /// Average rank among observed failure times (ties share mid-ranks).
    Rank,
}

/// Fit a Cox (1972) Proportional Hazards regression model using Newton–Raphson with backtracking
/// line search and Breslow (1974), Efron (1977), or Exact discrete (Gail, Lubin & Rubinstein
/// 1981) tie handling, using the default [`SchoenfeldTimeTransform::Km`] Kaplan–Meier time
/// transform for Schoenfeld diagnostics.
///
/// Covariates are centered and standardized internally so orthogonal multi-scale covariates do
/// not fail Cholesky conditioning; coefficients and covariance matrices are back-transformed to
/// the original predictor units.
///
/// - Proportional hazards: Schoenfeld (1982) residuals and the Therneau & Grambsch (2000) score test.
///
/// Full references are listed in the module header.
pub fn cox_ph_regression(
    subjects: &[CoxSubject],
    covariate_names: &[String],
    tie_method: CoxTieMethod,
    confidence: ConfidenceLevel,
) -> Result<CoxPhResult, StatsError> {
    cox_ph_regression_with_schoenfeld_transform(subjects, covariate_names, tie_method, confidence, SchoenfeldTimeTransform::Km)
}

/// Fit a Cox (1972) Proportional Hazards regression model with an explicit [`SchoenfeldTimeTransform`]
/// (`Km` default or `Rank`) for the `survival >= 3.0` Schoenfeld score test (Therneau & Grambsch 2000).
pub fn cox_ph_regression_with_schoenfeld_transform(
    subjects: &[CoxSubject],
    covariate_names: &[String],
    tie_method: CoxTieMethod,
    confidence: ConfidenceLevel,
    schoenfeld_transform: SchoenfeldTimeTransform,
) -> Result<CoxPhResult, StatsError> {
    let n = subjects.len();
    let p = covariate_names.len();
    if n < p + 2 || p == 0 {
        return Err(StatsError::InsufficientSampleSize { context: "Cox PH regression", required: p + 2, actual: n });
    }
    let n_events = subjects.iter().filter(|s| s.event).count();
    if n_events == 0 {
        return Err(StatsError::InsufficientSampleSize { context: "Cox PH events", required: 1, actual: 0 });
    }
    for s in subjects {
        if !s.time.is_finite() || s.time < 0.0 || s.x.len() != p || s.x.iter().any(|v| !v.is_finite()) {
            return Err(StatsError::InvalidParameter { name: "cox_subject", value: s.time });
        }
    }

    // Center and standardize covariates internally so multi-scale predictors never trigger
    // spurious Cholesky failure or Levenberg damping imbalance.
    let (ordered, x_sds) = standardize_cox_subjects(subjects, p)?;
    let clusters = build_cox_clusters(&ordered);
    if tie_method == CoxTieMethod::Exact {
        validate_cox_exact_ties_budget(n, &clusters, p)?;
    }

    let zero_beta = vec![0.0_f64; p];
    let trivial_partial_lik = clusters.iter().all(|cl| cl.event_end == cl.risk_start || cl.event_end == n);
    let (ll_null, grad_null, info_null) = cox_eval(&ordered, &clusters, &zero_beta, tie_method, p)?;
    let (score_chi2, score_p) = if trivial_partial_lik { (f64::NAN, f64::NAN) } else { cox_score_stat_and_p(&info_null, &grad_null, p)? };

    let mut beta_std = vec![0.0_f64; p];
    let mut ll_curr = ll_null;
    let mut grad = grad_null;
    let mut info = info_null.clone();
    let mut last_step = vec![0.0_f64; p];
    let mut converged = false;
    let mut iterations = 0_usize;

    for iter in 1..=if trivial_partial_lik { 0 } else { 80 } {
        iterations = iter;
        let info_mat = DenseMatrix::from_row_major(p, p, info.clone())?;
        let step = if let Ok(chol) = cholesky(&info_mat) {
            chol.solve(&grad)?
        } else {
            // Mild Levenberg damping on near-singular standardized information matrix.
            let mut damped = info.clone();
            for j in 0..p {
                damped[j * p + j] += 1e-4;
            }
            let dm = DenseMatrix::from_row_major(p, p, damped)?;
            let (ls, _) = solve_linear_least_squares(&dm, &grad)?;
            ls.coefficients
        };
        let max_lp_step = max_abs_linear_predictor(&ordered, &step);
        let mut scale = if max_lp_step > 1e6 { 1e6 / max_lp_step } else { 1.0 };

        let mut accepted = false;
        for _ in 0..32 {
            let cand: Vec<f64> = (0..p).map(|j| beta_std[j] + scale * step[j]).collect();
            if let Ok((ll_cand, g_cand, i_cand)) = cox_eval(&ordered, &clusters, &cand, tie_method, p)
                && ll_cand.is_finite()
                && ll_cand >= ll_curr - 1e-12
            {
                let delta = (ll_cand - ll_curr).abs();
                beta_std = cand;
                ll_curr = ll_cand;
                grad = g_cand;
                info = i_cand;
                last_step = step;
                accepted = true;
                if delta < 1e-10 && max_lp_step * scale < 1e-8 {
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

    let info_null_mat = DenseMatrix::from_row_major(p, p, info_null.clone())?;
    let null_well_conditioned = cholesky(&info_null_mat).ok().is_some_and(|chol| matrix_pivots_well_conditioned(&chol, &info_null, p));
    let info_mat = DenseMatrix::from_row_major(p, p, info.clone())?;
    let chol_opt = cholesky(&info_mat).ok();
    let curr_well_conditioned = chol_opt.as_ref().is_some_and(|chol| matrix_pivots_well_conditioned(chol, &info, p));

    let separated = detect_cox_separation(&ordered, &clusters, &beta_std, &last_step, &info_null, &info, tie_method);
    let diverged = !converged || !ll_curr.is_finite() || beta_std.iter().any(|b| !b.is_finite());

    // Never regularize (info + 1e-6*I) or substitute I when covariance is singular/separated or
    // when all uncensored events exhaust the final risk set (zero comparable pairs; trivial L = 1).
    if diverged || separated || trivial_partial_lik || !null_well_conditioned || !curr_well_conditioned {
        converged = false;
    }
    let cov_std = if converged { chol_opt.and_then(|chol| chol.inverse().ok()) } else { None };
    if cov_std.is_none() {
        converged = false;
    }

    let lr_chi2 = (2.0 * (ll_curr - ll_null)).max(0.0);
    let df = p as f64;
    let lr_p = chi2_sf(lr_chi2, df)?;
    let (wald_chi2, wald_p) = if cov_std.is_some() {
        let w = (0..p).map(|j| beta_std[j] * (0..p).map(|k| info[j * p + k] * beta_std[k]).sum::<f64>()).sum::<f64>().max(0.0);
        (w, chi2_sf(w, df)?)
    } else {
        (f64::NAN, f64::NAN)
    };

    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    let (schoenfeld_rhos, schoenfeld_ps, global_sch_chi2) =
        schoenfeld_diagnostics_with_transform(&ordered, &clusters, &beta_std, cov_std.as_ref(), tie_method, p, schoenfeld_transform)?;
    let global_sch_p = if global_sch_chi2.is_finite() { chi2_sf(global_sch_chi2, df)? } else { f64::NAN };

    let mut covariates = Vec::with_capacity(p);
    for j in 0..p {
        let beta_j = beta_std[j] / x_sds[j];
        let hr_raw = beta_j.exp();
        let hr = if hr_raw.is_finite() && hr_raw > 0.0 { hr_raw } else { f64::NAN };
        let var_std_j = cov_std.as_ref().and_then(|cov| cov.get(j, j)).filter(|v| v.is_finite() && *v > 0.0);
        let (se, z_stat, p_val, hr_lo, hr_hi) = if let Some(vj) = var_std_j {
            let s_std = vj.sqrt();
            let s = s_std / x_sds[j];
            let z = beta_std[j] / s_std;
            let (lo, hi) = ((beta_j - z_crit * s).exp(), (beta_j + z_crit * s).exp());
            let (hl, hh) =
                if lo.is_finite() && hi.is_finite() && lo > 0.0 && !values_equal_within_rounding(lo, hi) { (lo, hi) } else { (f64::NAN, f64::NAN) };
            (s, z, norm_two_sided_p(z), hl, hh)
        } else {
            (f64::NAN, f64::NAN, f64::NAN, f64::NAN, f64::NAN)
        };
        covariates.push(CoxCovariateResult {
            name: covariate_names[j].clone(),
            beta: beta_j,
            se,
            z_statistic: z_stat,
            p_value: p_val,
            hazard_ratio: hr,
            hr_ci: (hr_lo, hr_hi),
            schoenfeld_rho: schoenfeld_rhos[j],
            schoenfeld_p: schoenfeld_ps[j],
        });
    }

    let (martingale_residuals, deviance_residuals, baseline_survival) = cox_residuals_and_baseline(&ordered, &clusters, &beta_std, tie_method, n);
    let (concordance, comparable_pairs) = harrell_c_index(&ordered, &beta_std);
    let (cov_beta_rows, correlation_matrix) = cox_cov_and_corr_matrices(cov_std.as_ref(), &x_sds, p);

    Ok(CoxPhResult {
        n_subjects: n,
        n_events,
        tie_method,
        converged,
        iterations,
        log_lik_null: ll_null,
        log_lik_model: ll_curr,
        concordance,
        comparable_pairs,
        likelihood_ratio_chi2: lr_chi2,
        likelihood_ratio_p: lr_p,
        wald_chi2,
        wald_p,
        score_chi2,
        score_p,
        global_schoenfeld_chi2: global_sch_chi2,
        global_schoenfeld_df: df,
        global_schoenfeld_p: global_sch_p,
        covariates,
        martingale_residuals,
        deviance_residuals,
        baseline_survival,
        cov_beta: cov_beta_rows,
        correlation_matrix,
    })
}

fn cox_cov_and_corr_matrices(cov_std: Option<&DenseMatrix>, x_sds: &[f64], p: usize) -> (Vec<Vec<f64>>, Vec<Vec<f64>>) {
    let Some(cov) = cov_std else {
        return (vec![vec![f64::NAN; p]; p], vec![vec![f64::NAN; p]; p]);
    };
    let mut cov_rows = vec![vec![0.0_f64; p]; p];
    let mut corr_rows = vec![vec![0.0_f64; p]; p];
    let inv_sds: Vec<f64> = (0..p)
        .map(|j| {
            let var = cov.get(j, j).unwrap_or(0.0).max(0.0);
            if var > 0.0 { 1.0 / var.sqrt() } else { 0.0 }
        })
        .collect();
    for j in 0..p {
        for k in 0..p {
            let c_std = cov.get(j, k).unwrap_or(0.0);
            cov_rows[j][k] = c_std / (x_sds[j] * x_sds[k]);
            corr_rows[j][k] =
                if j == k { if inv_sds[j] > 0.0 { 1.0 } else { f64::NAN } } else { (c_std * inv_sds[j] * inv_sds[k]).clamp_or_lo(-1.0, 1.0) };
        }
    }
    (cov_rows, corr_rows)
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CoxTimeCluster {
    pub(crate) time: f64,
    pub(crate) risk_start: usize,
    pub(crate) event_end: usize,
    pub(crate) cluster_end: usize,
}

fn build_cox_clusters(ordered: &[OrderedCoxSubject]) -> Vec<CoxTimeCluster> {
    let n = ordered.len();
    let mut clusters = Vec::new();
    let mut idx = 0_usize;
    while idx < n {
        let t = ordered[idx].time;
        let risk_start = idx;
        while idx < n && ordered[idx].time == t && ordered[idx].event {
            idx += 1;
        }
        let event_end = idx;
        while idx < n && ordered[idx].time == t {
            idx += 1;
        }
        clusters.push(CoxTimeCluster { time: t, risk_start, event_end, cluster_end: idx });
    }
    clusters
}

#[inline]
pub(super) fn log_add_exp(a: f64, b: f64) -> f64 {
    if !a.is_finite() {
        return b;
    }
    if !b.is_finite() {
        return a;
    }
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    let diff = lo - hi;
    if diff < -750.0 { hi } else { hi + diff.exp().ln_1p() }
}

fn compute_linear_predictors(ordered: &[OrderedCoxSubject], beta: &[f64], offset: Option<&[f64]>) -> Result<Vec<f64>, StatsError> {
    let mut lps = Vec::with_capacity(ordered.len());
    for (i, s) in ordered.iter().enumerate() {
        let mut lp: f64 = s.x.iter().zip(beta.iter()).map(|(x, b)| x * b).sum();
        if let Some(off) = offset {
            lp += off.get(i).copied().unwrap_or(0.0);
        }
        if !lp.is_finite() {
            return Err(StatsError::NotConverged { algorithm: "cox_eval_non_finite_lp" });
        }
        lps.push(lp);
    }
    Ok(lps)
}

fn max_abs_linear_predictor(ordered: &[OrderedCoxSubject], vec: &[f64]) -> f64 {
    ordered.iter().map(|s| s.x.iter().zip(vec.iter()).map(|(x, b)| x * b).sum::<f64>().abs()).fold(0.0_f64, f64::max)
}

fn matrix_pivots_well_conditioned(chol: &curvebook_math::linalg::Cholesky, mat: &[f64], p: usize) -> bool {
    (0..p).all(|j| {
        let diag = mat[j * p + j];
        let piv = chol.l().get(j, j).unwrap_or(0.0);
        let piv_sq = piv * piv;
        diag.is_finite() && diag > 0.0 && piv.is_finite() && piv_sq > 1e-10 * diag
    })
}

fn has_monotone_separation(ordered: &[OrderedCoxSubject], clusters: &[CoxTimeCluster], dir: &[f64], tie_method: CoxTieMethod) -> bool {
    let dir_norm = dir.iter().map(|v| v * v).sum::<f64>().sqrt();
    if !dir_norm.is_finite() || dir_norm <= 0.0 {
        return false;
    }
    let lps: Vec<f64> = ordered.iter().map(|s| s.x.iter().zip(dir.iter()).map(|(x, d)| x * d).sum::<f64>()).collect();
    let max_abs = lps.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    if !max_abs.is_finite() || max_abs == 0.0 {
        return false;
    }
    let tol = 1e-12 * max_abs;
    let n = ordered.len();
    let mut has_strict = false;
    for cl in clusters {
        if cl.event_end == cl.risk_start {
            continue;
        }
        let mut min_evt = f64::INFINITY;
        let mut max_evt = f64::NEG_INFINITY;
        for &lp in &lps[cl.risk_start..cl.event_end] {
            min_evt = min_evt.min(lp);
            max_evt = max_evt.max(lp);
        }
        if cl.event_end == n {
            // Under Breslow/Efron, tied events appear in the risk-set denominator alongside each
            // other, so min_evt < max_evt forces partial log-likelihood -> -inf along `dir`.
            if tie_method != CoxTieMethod::Exact && min_evt < max_evt - tol {
                return false;
            }
            continue;
        }
        let mut max_surv = f64::NEG_INFINITY;
        let mut min_surv = f64::INFINITY;
        for &lp in &lps[cl.event_end..n] {
            max_surv = max_surv.max(lp);
            min_surv = min_surv.min(lp);
        }
        match tie_method {
            CoxTieMethod::Breslow | CoxTieMethod::Efron => {
                // Every tied event must attain the maximum across both tied events and survivors.
                if min_evt < max_evt.max(max_surv) - tol {
                    return false;
                }
                if min_evt > min_surv + tol {
                    has_strict = true;
                }
            }
            CoxTieMethod::Exact => {
                // Exact discrete partial likelihood sums over d-subsets of the risk set; the
                // observed event subset attains the max subset sum iff min_evt >= max_surv and
                // strictly beats another d-subset iff max_evt > min_surv.
                if min_evt < max_surv - tol {
                    return false;
                }
                if max_evt > min_surv + tol {
                    has_strict = true;
                }
            }
        }
    }
    has_strict
}

fn detect_cox_separation(
    ordered: &[OrderedCoxSubject],
    clusters: &[CoxTimeCluster],
    beta: &[f64],
    last_step: &[f64],
    info_null: &[f64],
    info_curr: &[f64],
    tie_method: CoxTieMethod,
) -> bool {
    let p = beta.len();
    let neg_beta: Vec<f64> = beta.iter().map(|b| -b).collect();
    if has_monotone_separation(ordered, clusters, beta, tie_method) || has_monotone_separation(ordered, clusters, &neg_beta, tie_method) {
        return true;
    }
    let neg_step: Vec<f64> = last_step.iter().map(|v| -v).collect();
    if has_monotone_separation(ordered, clusters, last_step, tie_method) || has_monotone_separation(ordered, clusters, &neg_step, tie_method) {
        return true;
    }
    for j in 0..p {
        let dn = info_null[j * p + j];
        let dc = info_curr[j * p + j];
        if dn.is_finite() && dn > 0.0 && (!dc.is_finite() || dc <= 1e-8 * dn) {
            let mut pos_e = vec![0.0_f64; p];
            let mut neg_e = vec![0.0_f64; p];
            pos_e[j] = 1.0;
            neg_e[j] = -1.0;
            if has_monotone_separation(ordered, clusters, &pos_e, tie_method) || has_monotone_separation(ordered, clusters, &neg_e, tie_method) {
                return true;
            }
        }
    }
    false
}

struct WeightedRiskMoments {
    p: usize,
    shift: f64,
    weight_sum: f64,
    mean: Vec<f64>,
    m2: Vec<f64>,
    delta: Vec<f64>,
}

impl WeightedRiskMoments {
    fn new(p: usize) -> Self {
        Self { p, shift: f64::NEG_INFINITY, weight_sum: 0.0, mean: vec![0.0_f64; p], m2: vec![0.0_f64; p * p], delta: vec![0.0_f64; p] }
    }

    fn reset(&mut self, shift: f64) {
        self.shift = shift;
        self.weight_sum = 0.0;
        self.mean.fill(0.0);
        self.m2.fill(0.0);
    }

    fn rescale_to(&mut self, new_shift: f64, need_info: bool) {
        if !self.shift.is_finite() {
            self.shift = new_shift;
            return;
        }
        if new_shift > self.shift {
            let scale = (self.shift - new_shift).exp();
            if scale == 0.0 {
                self.weight_sum = 0.0;
                if need_info {
                    self.m2.fill(0.0);
                }
            } else {
                self.weight_sum *= scale;
                if need_info {
                    for j in 0..self.p {
                        for k in j..self.p {
                            self.m2[j * self.p + k] *= scale;
                        }
                    }
                }
            }
            self.shift = new_shift;
        }
    }

    fn add_subject(&mut self, lp: f64, x: &[f64], need_info: bool) {
        let w = (lp - self.shift).exp();
        if w == 0.0 || !w.is_finite() {
            return;
        }
        if self.weight_sum == 0.0 {
            self.weight_sum = w;
            self.mean.copy_from_slice(x);
            return;
        }
        let w_new = self.weight_sum + w;
        let inv_w_new = 1.0 / w_new;
        for j in 0..self.p {
            let d = x[j] - self.mean[j];
            self.delta[j] = d;
            self.mean[j] += (w * inv_w_new) * d;
        }
        if need_info {
            let factor = w * (self.weight_sum * inv_w_new);
            for j in 0..self.p {
                for k in j..self.p {
                    self.m2[j * self.p + k] += factor * self.delta[j] * self.delta[k];
                }
            }
        }
        self.weight_sum = w_new;
    }

    fn merge_same_shift(&mut self, other: &Self, need_info: bool) {
        if other.weight_sum == 0.0 {
            return;
        }
        if self.weight_sum == 0.0 {
            self.weight_sum = other.weight_sum;
            self.mean.copy_from_slice(&other.mean);
            if need_info {
                self.m2.copy_from_slice(&other.m2);
            }
            return;
        }
        let ws = self.weight_sum;
        let we = other.weight_sum;
        let w_tot = ws + we;
        for j in 0..self.p {
            let d = other.mean[j] - self.mean[j];
            self.delta[j] = d;
            if ws >= we {
                self.mean[j] += (we / w_tot) * d;
            } else {
                self.mean[j] = other.mean[j] - (ws / w_tot) * d;
            }
        }
        if need_info {
            let bridge = (ws * we) / w_tot;
            for j in 0..self.p {
                for k in j..self.p {
                    self.m2[j * self.p + k] += other.m2[j * self.p + k] + bridge * self.delta[j] * self.delta[k];
                }
            }
        }
        self.weight_sum = w_tot;
    }

    fn combine_mean_and_cov(&self, other: &Self, other_scale: f64, mean_out: &mut [f64], mut info_acc: Option<&mut [f64]>) -> f64 {
        let ws = self.weight_sum;
        let we = other_scale * other.weight_sum;
        let denom = ws + we;
        if denom <= 0.0 {
            return 0.0;
        }
        if ws == 0.0 {
            mean_out.copy_from_slice(&other.mean);
            if let Some(info) = info_acc {
                let scale = other_scale / denom;
                for j in 0..self.p {
                    for k in j..self.p {
                        let v = scale * other.m2[j * self.p + k];
                        info[j * self.p + k] += v;
                        if j != k {
                            info[k * self.p + j] += v;
                        }
                    }
                }
            }
            return denom;
        }
        if we == 0.0 {
            mean_out.copy_from_slice(&self.mean);
            if let Some(info) = info_acc {
                let scale = 1.0 / denom;
                for j in 0..self.p {
                    for k in j..self.p {
                        let v = scale * self.m2[j * self.p + k];
                        info[j * self.p + k] += v;
                        if j != k {
                            info[k * self.p + j] += v;
                        }
                    }
                }
            }
            return denom;
        }
        let bridge = (ws * we) / denom;
        for j in 0..self.p {
            let d = other.mean[j] - self.mean[j];
            mean_out[j] = if ws >= we { self.mean[j] + (we / denom) * d } else { other.mean[j] - (ws / denom) * d };
        }
        if let Some(ref mut info) = info_acc {
            for j in 0..self.p {
                let dj = other.mean[j] - self.mean[j];
                for k in j..self.p {
                    let dk = other.mean[k] - self.mean[k];
                    let v = (self.m2[j * self.p + k] + other_scale * other.m2[j * self.p + k] + bridge * dj * dk) / denom;
                    info[j * self.p + k] += v;
                    if j != k {
                        info[k * self.p + j] += v;
                    }
                }
            }
        }
        denom
    }
}

/// Log-space Gail–Lubin–Rubinstein (1981) symmetric-polynomial dynamic programming for a tied
/// event cluster `(risk_start, event_end)` with `d >= 2` events out of `m = n - risk_start` at-risk
/// subjects.
///
/// Returns `(ll_contrib, mu_d, cov_d_upper)` where `mu_d = E[sum_{S} x]` and
/// `cov_d = Cov(sum_{S} x)` over all `d`-subsets `S` of the risk set with probability proportional
/// to `exp(sum_{i in S} lp[i])`. Uses complement symmetry `d_eff = d.min(m - d)` when `d > m / 2`.
pub(super) fn glr_exact_cluster_dp(
    ordered: &[OrderedCoxSubject],
    raw_lp: &[f64],
    risk_start: usize,
    event_end: usize,
    p: usize,
    need_info: bool,
) -> (f64, Vec<f64>, Vec<f64>) {
    let n = ordered.len();
    let d = event_end - risk_start;
    let m = n - risk_start;
    let p2 = p * p;
    if d == m {
        let mut mu_tot = vec![0.0_f64; p];
        for row in &ordered[risk_start..n] {
            for j in 0..p {
                mu_tot[j] += row.x[j];
            }
        }
        return (0.0, mu_tot, vec![0.0_f64; p2]);
    }

    let complement = d > m / 2;
    let k_target = if complement { m - d } else { d };
    let sign = if complement { -1.0_f64 } else { 1.0_f64 };
    let lp_ref = if complement {
        raw_lp[risk_start..n].iter().copied().fold(f64::INFINITY, f64::min)
    } else {
        raw_lp[risk_start..n].iter().copied().fold(f64::NEG_INFINITY, f64::max)
    };

    let mut dp_l = vec![f64::NEG_INFINITY; k_target + 1];
    dp_l[0] = 0.0;
    let mut dp_mu = vec![0.0_f64; (k_target + 1) * p];
    let mut dp_c = if need_info { vec![0.0_f64; (k_target + 1) * p2] } else { Vec::new() };
    let mut delta = vec![0.0_f64; p];

    for (step_idx, i) in (risk_start..n).enumerate() {
        let eta_item = sign * (raw_lp[i] - lp_ref);
        let x_item = &ordered[i].x;
        let k_max = (step_idx + 1).min(k_target);
        for k in (1..=k_max).rev() {
            let l_prev = dp_l[k - 1];
            if !l_prev.is_finite() {
                continue;
            }
            let l_term = eta_item + l_prev;
            let l_old = dp_l[k];
            if !l_old.is_finite() {
                dp_l[k] = l_term;
                for j in 0..p {
                    dp_mu[k * p + j] = dp_mu[(k - 1) * p + j] + x_item[j];
                }
                if need_info {
                    let src = (k - 1) * p2;
                    let dst = k * p2;
                    dp_c.copy_within(src..src + p2, dst);
                }
            } else {
                let l_new = log_add_exp(l_old, l_term);
                let alpha = (l_old - l_new).exp();
                let gamma = (l_term - l_new).exp();
                dp_l[k] = l_new;
                for j in 0..p {
                    delta[j] = (dp_mu[(k - 1) * p + j] + x_item[j]) - dp_mu[k * p + j];
                }
                if need_info {
                    let bridge = alpha * gamma;
                    let cur_off = k * p2;
                    let prv_off = (k - 1) * p2;
                    for j in 0..p {
                        for col in j..p {
                            let idx_mat = j * p + col;
                            dp_c[cur_off + idx_mat] =
                                alpha * dp_c[cur_off + idx_mat] + gamma * dp_c[prv_off + idx_mat] + bridge * delta[j] * delta[col];
                        }
                    }
                }
                for j in 0..p {
                    if alpha >= gamma {
                        dp_mu[k * p + j] += gamma * delta[j];
                    } else {
                        dp_mu[k * p + j] = (dp_mu[(k - 1) * p + j] + x_item[j]) - alpha * delta[j];
                    }
                }
            }
        }
    }

    let c_out = if need_info { dp_c[k_target * p2..(k_target + 1) * p2].to_vec() } else { Vec::new() };
    let mu_res = &dp_mu[k_target * p..(k_target + 1) * p];
    if complement {
        let mut surv_eta = 0.0_f64;
        for &lp in &raw_lp[event_end..n] {
            surv_eta += -(lp - lp_ref);
        }
        let ll_contrib = surv_eta - dp_l[k_target];
        let mut mu_d = vec![0.0_f64; p];
        for row in &ordered[risk_start..n] {
            for j in 0..p {
                mu_d[j] += row.x[j];
            }
        }
        for j in 0..p {
            mu_d[j] -= mu_res[j];
        }
        (ll_contrib, mu_d, c_out)
    } else {
        let mut evt_eta = 0.0_f64;
        for &lp in &raw_lp[risk_start..event_end] {
            evt_eta += lp - lp_ref;
        }
        let ll_contrib = evt_eta - dp_l[k_target];
        (ll_contrib, mu_res.to_vec(), c_out)
    }
}

/// Log partial likelihood, score vector, and observed information of the Cox (1972) model at
/// `beta` with optional per-subject linear-predictor `offset`, Breslow (1974), Efron (1977), or
/// Exact discrete (Kalbfleisch & Prentice 2002; Gail, Lubin & Rubinstein 1981) tie handling,
/// stabilized via per-risk-set log-sum-exp. Supports `p == 0` for offset-only partial likelihoods.
pub(crate) fn cox_eval_ordered_with_offset(
    ordered: &[OrderedCoxSubject],
    clusters: &[CoxTimeCluster],
    beta: &[f64],
    offset: Option<&[f64]>,
    tie_method: CoxTieMethod,
    p: usize,
) -> Result<(f64, Vec<f64>, Vec<f64>), StatsError> {
    let raw_lp = compute_linear_predictors(ordered, beta, offset)?;
    let need_info = p > 0;
    let mut ll = 0.0_f64;
    let mut grad = vec![0.0_f64; p];
    let mut info = vec![0.0_f64; p * p];

    let mut after = WeightedRiskMoments::new(p);
    let mut evt_moments = WeightedRiskMoments::new(p);
    let mut mean_buf = vec![0.0_f64; p];

    for cl in clusters.iter().rev() {
        let lp_cluster_max = raw_lp[cl.risk_start..cl.cluster_end].iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let lp_risk_max = if after.shift.is_finite() { after.shift.max(lp_cluster_max) } else { lp_cluster_max };
        after.rescale_to(lp_risk_max, need_info);
        for i in cl.event_end..cl.cluster_end {
            after.add_subject(raw_lp[i], &ordered[i].x, need_info);
        }

        evt_moments.reset(lp_risk_max);
        for i in cl.risk_start..cl.event_end {
            evt_moments.add_subject(raw_lp[i], &ordered[i].x, need_info);
        }

        let d = cl.event_end - cl.risk_start;
        if d > 0 {
            if tie_method == CoxTieMethod::Exact && d >= 2 {
                let (ll_cl, mu_d, c_d) = glr_exact_cluster_dp(ordered, &raw_lp, cl.risk_start, cl.event_end, p, need_info);
                ll += ll_cl;
                for subj in &ordered[cl.risk_start..cl.event_end] {
                    for j in 0..p {
                        grad[j] += subj.x[j];
                    }
                }
                for j in 0..p {
                    grad[j] -= mu_d[j];
                    for k in j..p {
                        let v = c_d[j * p + k];
                        info[j * p + k] += v;
                        if j != k {
                            info[k * p + j] += v;
                        }
                    }
                }
            } else {
                for i in cl.risk_start..cl.event_end {
                    ll += raw_lp[i] - lp_risk_max;
                    for j in 0..p {
                        grad[j] += ordered[i].x[j];
                    }
                }
                let df_f = d as f64;
                for m in 0..d {
                    let frac = if tie_method == CoxTieMethod::Efron { (m as f64) / df_f } else { 0.0 };
                    let info_opt = if need_info { Some(info.as_mut_slice()) } else { None };
                    let denom = after.combine_mean_and_cov(&evt_moments, 1.0 - frac, &mut mean_buf, info_opt);
                    if !denom.is_finite() || denom <= 0.0 {
                        return Err(StatsError::NotConverged { algorithm: "cox_eval_risk_underflow" });
                    }
                    ll -= denom.ln();
                    for j in 0..p {
                        grad[j] -= mean_buf[j];
                    }
                }
            }
        }

        after.merge_same_shift(&evt_moments, need_info);
    }

    Ok((ll, grad, info))
}

fn cox_eval(
    ordered: &[OrderedCoxSubject],
    clusters: &[CoxTimeCluster],
    beta: &[f64],
    tie_method: CoxTieMethod,
    p: usize,
) -> Result<(f64, Vec<f64>, Vec<f64>), StatsError> {
    cox_eval_ordered_with_offset(ordered, clusters, beta, None, tie_method, p)
}

/// Compute the Cox null score chi-square statistic and upper-tail *P* value (`CB-1545`).
pub(super) fn cox_score_stat_and_p(info: &[f64], grad: &[f64], p: usize) -> Result<(f64, f64), StatsError> {
    let score_chi2 = solve_quad_form(info, grad, p).unwrap_or(f64::NAN);
    let score_p = if score_chi2.is_finite() { chi2_sf(score_chi2, p as f64)? } else { f64::NAN };
    Ok((score_chi2, score_p))
}

fn solve_quad_form(mat_data: &[f64], vec: &[f64], p: usize) -> Result<f64, StatsError> {
    let m = DenseMatrix::from_row_major(p, p, mat_data.to_vec())?;
    let sol = if let Ok(chol) = cholesky(&m) {
        chol.solve(vec)?
    } else {
        let (ls, _) = solve_linear_least_squares(&m, vec)?;
        ls.coefficients
    };
    Ok(vec.iter().zip(sol.iter()).map(|(a, b)| a * b).sum::<f64>().max(0.0))
}

/// Schoenfeld (1982) residuals `r_k = x_k - xbar(beta, t_k)` at each event (Breslow risk-set mean,
/// Efron-weighted mean, or Exact conditional mean `mu_d / d`) and Grambsch & Therneau (1994)
/// proportional-hazards tests based on scaled residuals `r*_k = d * Cov(beta) * r_k`, stabilized
/// per risk set without linear-predictor clamping.
/// Exact Grambsch–Therneau (1994) / Therneau & Grambsch (2000, Ch. 6) score test for proportional hazards,
/// matching `survival::cox.zph` (>= 3.0) with configurable event-time transform (`Km` default or `Rank`):
/// `U = sum_k (g_k - gbar) r_sum_k`, `I_score = I_{theta,theta} - I_{theta,beta} I_{beta,beta}^{-1} I_{beta,theta}`.
fn schoenfeld_diagnostics_with_transform(
    ordered: &[OrderedCoxSubject],
    clusters: &[CoxTimeCluster],
    beta: &[f64],
    cov_beta: Option<&DenseMatrix>,
    tie_method: CoxTieMethod,
    p: usize,
    transform: SchoenfeldTimeTransform,
) -> Result<(Vec<f64>, Vec<f64>, f64), StatsError> {
    let Some(cov_beta) = cov_beta else {
        return Ok((vec![f64::NAN; p], vec![f64::NAN; p], f64::NAN));
    };
    let raw_lp = compute_linear_predictors(ordered, beta, None)?;

    let mut cluster_data: Vec<Option<(Vec<f64>, Vec<f64>)>> = vec![None; clusters.len()];
    let mut after = WeightedRiskMoments::new(p);
    let mut evt_moments = WeightedRiskMoments::new(p);
    let mut mean_buf = vec![0.0_f64; p];

    for (c_idx, cl) in clusters.iter().enumerate().rev() {
        let lp_cluster_max = raw_lp[cl.risk_start..cl.cluster_end].iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let lp_risk_max = if after.shift.is_finite() { after.shift.max(lp_cluster_max) } else { lp_cluster_max };
        after.rescale_to(lp_risk_max, true);
        for i in cl.event_end..cl.cluster_end {
            after.add_subject(raw_lp[i], &ordered[i].x, true);
        }
        evt_moments.reset(lp_risk_max);
        for i in cl.risk_start..cl.event_end {
            evt_moments.add_subject(raw_lp[i], &ordered[i].x, true);
        }

        let d = cl.event_end - cl.risk_start;
        if d > 0 {
            let mut e_bar = vec![0.0_f64; p];
            let mut info_k = vec![0.0_f64; p * p];
            let df_f = d as f64;
            if tie_method == CoxTieMethod::Exact && d >= 2 {
                let (_, mu_d, c_d) = glr_exact_cluster_dp(ordered, &raw_lp, cl.risk_start, cl.event_end, p, true);
                for j in 0..p {
                    e_bar[j] = mu_d[j] / df_f;
                    for k in j..p {
                        let v = c_d[j * p + k];
                        info_k[j * p + k] = v;
                        info_k[k * p + j] = v;
                    }
                }
            } else if tie_method == CoxTieMethod::Efron {
                for m in 0..d {
                    let frac = (m as f64) / df_f;
                    let _ = after.combine_mean_and_cov(&evt_moments, 1.0 - frac, &mut mean_buf, Some(&mut info_k));
                    for j in 0..p {
                        e_bar[j] += mean_buf[j] / df_f;
                    }
                }
            } else {
                let _ = after.combine_mean_and_cov(&evt_moments, 1.0, &mut e_bar, Some(&mut info_k));
                for v in &mut info_k {
                    *v *= df_f;
                }
            }
            cluster_data[c_idx] = Some((e_bar, info_k));
        }

        after.merge_same_shift(&evt_moments, true);
    }

    let n_total = ordered.len();
    let n_evt: usize = clusters.iter().map(|cl| cl.event_end - cl.risk_start).sum();
    if n_evt < 3 {
        return Ok((vec![f64::NAN; p], vec![f64::NAN; p], f64::NAN));
    }

    let mut cluster_terms: Vec<ClusterEventTerms> = Vec::new();
    let mut resid_rows: Vec<(f64, Vec<f64>)> = Vec::with_capacity(n_evt);
    let mut s_km = 1.0_f64;
    let denom_rank = (n_total + 1) as f64;

    for (c_idx, cl) in clusters.iter().enumerate() {
        let Some((e_bar, info_k)) = cluster_data[c_idx].take() else {
            continue;
        };
        let d = cl.event_end - cl.risk_start;
        let g = match transform {
            SchoenfeldTimeTransform::Km => {
                let g_left = 1.0 - s_km;
                let n_at_risk = n_total - cl.risk_start;
                if n_at_risk > 0 {
                    s_km *= ((n_at_risk - d) as f64) / (n_at_risk as f64);
                }
                g_left
            }
            SchoenfeldTimeTransform::Rank => 0.5 * ((cl.risk_start + 1 + cl.cluster_end) as f64) / denom_rank,
        };
        let mut r_sum = vec![0.0_f64; p];
        for subj in &ordered[cl.risk_start..cl.event_end] {
            let mut r_vec = vec![0.0_f64; p];
            for j in 0..p {
                let rj = subj.x[j] - e_bar[j];
                r_vec[j] = rj;
                r_sum[j] += rj;
            }
            resid_rows.push((g, r_vec));
        }
        cluster_terms.push(ClusterEventTerms { d, g, r_sum, info_k });
    }

    let n_ef = n_evt as f64;
    let g_mean: f64 = cluster_terms.iter().map(|ct| (ct.d as f64) * ct.g).sum::<f64>() / n_ef;
    let g_ss: f64 = cluster_terms.iter().map(|ct| (ct.d as f64) * (ct.g - g_mean).powi(2)).sum();
    if !g_ss.is_finite() || g_ss <= 0.0 {
        return Ok((vec![f64::NAN; p], vec![f64::NAN; p], f64::NAN));
    }

    let mut scaled_cols = vec![vec![0.0_f64; n_evt]; p];
    for (i, (_, r)) in resid_rows.iter().enumerate() {
        for (j, col) in scaled_cols.iter_mut().enumerate() {
            let mut sum_jr = 0.0_f64;
            for (k, &rk) in r.iter().enumerate() {
                sum_jr += n_ef * cov_beta.get(j, k).unwrap_or(0.0) * rk;
            }
            col[i] = sum_jr;
        }
    }

    let mut rhos = vec![0.0_f64; p];
    for j in 0..p {
        let m_s = scaled_cols[j].iter().sum::<f64>() / n_ef;
        let ss_s: f64 = scaled_cols[j].iter().map(|&s| (s - m_s).powi(2)).sum();
        let mut cross = 0.0_f64;
        for i in 0..n_evt {
            let gt = resid_rows[i].0 - g_mean;
            cross += gt * (scaled_cols[j][i] - m_s);
        }
        rhos[j] = if ss_s > 0.0 { (cross / (g_ss * ss_s).sqrt()).clamp_or_lo(-1.0, 1.0) } else { 0.0 };
    }

    let (ps, global_chi2) = schoenfeld_schur_score_tests(&cluster_terms, cov_beta, g_mean, p)?;
    Ok((rhos, ps, global_chi2))
}

struct ClusterEventTerms {
    d: usize,
    g: f64,
    r_sum: Vec<f64>,
    info_k: Vec<f64>,
}

fn schoenfeld_schur_score_tests(
    cluster_terms: &[ClusterEventTerms],
    cov_beta: &DenseMatrix,
    g_mean: f64,
    p: usize,
) -> Result<(Vec<f64>, f64), StatsError> {
    let mut u_score = vec![0.0_f64; p];
    let mut i_tt = vec![0.0_f64; p * p];
    let mut i_tb = vec![0.0_f64; p * p];
    let mut i_bb = vec![0.0_f64; p * p];
    for ct in cluster_terms {
        let gc = ct.g - g_mean;
        let gc2 = gc * gc;
        for j in 0..p {
            u_score[j] += gc * ct.r_sum[j];
            for k in 0..p {
                let v = ct.info_k[j * p + k];
                i_tt[j * p + k] += gc2 * v;
                i_tb[j * p + k] += gc * v;
                i_bb[j * p + k] += v;
            }
        }
    }

    let mut i_score = i_tt.clone();
    let i_bb_mat = DenseMatrix::from_row_major(p, p, i_bb)?;
    if let Ok(chol_bb) = cholesky(&i_bb_mat) {
        for col_idx in 0..p {
            let rhs: Vec<f64> = (0..p).map(|r| i_tb[r * p + col_idx]).collect();
            if let Ok(sol) = chol_bb.solve(&rhs) {
                for row_idx in 0..p {
                    i_score[row_idx * p + col_idx] -= (0..p).map(|m| i_tb[row_idx * p + m] * sol[m]).sum::<f64>();
                }
            }
        }
    } else {
        let i_tb_mat = DenseMatrix::from_row_major(p, p, i_tb)?;
        let quad = i_tb_mat.matmul(cov_beta)?.matmul(&i_tb_mat)?;
        i_score.iter_mut().zip(quad.as_slice()).for_each(|(dst, &q)| *dst -= q);
    }
    for j in 0..p {
        for k in (j + 1)..p {
            let sym = 0.5 * (i_score[j * p + k] + i_score[k * p + j]);
            (i_score[j * p + k], i_score[k * p + j]) = (sym, sym);
        }
    }

    let mut ps = vec![f64::NAN; p];
    let (mut max_init, mut max_score) = (0.0_f64, f64::NEG_INFINITY);
    for j in 0..p {
        let (v_init, v_jj) = (i_tt[j * p + j], i_score[j * p + j]);
        max_init = max_init.max(v_init.abs());
        max_score = max_score.max(v_jj);
        if v_init.is_finite() && v_init > 0.0 && v_jj.is_finite() && v_jj > 1e-12 * v_init {
            ps[j] = chi2_sf(((u_score[j] * u_score[j]) / v_jj).max(0.0), 1.0)?;
        }
    }
    let global_chi2 = if max_init.is_finite() && max_init > 0.0 && max_score.is_finite() && max_score > 1e-12 * max_init {
        solve_quad_form(&i_score, &u_score, p).ok().filter(|q| q.is_finite()).map_or(f64::NAN, |q| q.max(0.0))
    } else {
        f64::NAN
    };
    Ok((ps, global_chi2))
}

/// Martingale residuals `M_i = delta_i - exp(x_i' beta) H0(t_i)` and deviance residuals
/// `sign(M_i) sqrt(-2 (M_i + delta_i ln(delta_i - M_i)))` (Therneau, Grambsch & Fleming 1990), and
/// the cumulative baseline hazard at the mean covariates, stabilized in log-space per risk set.
fn cox_residuals_and_baseline(
    ordered: &[OrderedCoxSubject],
    clusters: &[CoxTimeCluster],
    beta: &[f64],
    tie_method: CoxTieMethod,
    n: usize,
) -> (Vec<f64>, Vec<f64>, Vec<CoxBaselinePoint>) {
    let raw_lp: Vec<f64> = ordered.iter().map(|s| s.x.iter().zip(beta.iter()).map(|(x, b)| x * b).sum()).collect();
    let mut cluster_risk: Vec<(f64, f64, f64)> = vec![(0.0, 0.0, 0.0); clusters.len()];
    let mut shift = f64::NEG_INFINITY;
    let mut w_after = 0.0_f64;

    for (c_idx, cl) in clusters.iter().enumerate().rev() {
        let lp_cluster_max = raw_lp[cl.risk_start..cl.cluster_end].iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let lp_risk_max = if shift.is_finite() { shift.max(lp_cluster_max) } else { lp_cluster_max };
        if shift.is_finite() && lp_risk_max > shift {
            w_after *= (shift - lp_risk_max).exp();
        }
        shift = lp_risk_max;
        for &lp in &raw_lp[cl.event_end..cl.cluster_end] {
            w_after += (lp - shift).exp();
        }
        let mut w_evt = 0.0_f64;
        for &lp in &raw_lp[cl.risk_start..cl.event_end] {
            w_evt += (lp - shift).exp();
        }
        cluster_risk[c_idx] = (lp_risk_max, w_after, w_evt);
        w_after += w_evt;
    }

    let mut log_h0 = f64::NEG_INFINITY;
    let mut mart = vec![0.0_f64; n];
    let mut dev = vec![0.0_f64; n];
    let mut baseline = Vec::new();

    for (c_idx, cl) in clusters.iter().enumerate() {
        let d = cl.event_end - cl.risk_start;
        let mut log_h0_evt = log_h0;
        if d > 0 {
            let (lp_risk_max, ws, we) = cluster_risk[c_idx];
            let df_f = d as f64;
            let mut dh_shifted = 0.0_f64;
            let mut dh_evt_shifted = 0.0_f64;
            for m in 0..d {
                let frac = if tie_method == CoxTieMethod::Efron { (m as f64) / df_f } else { 0.0 };
                let step = 1.0 / (ws + (1.0 - frac) * we).max(1e-300);
                dh_shifted += step;
                dh_evt_shifted += (1.0 - frac) * step;
            }
            let log_dh = -lp_risk_max + dh_shifted.ln();
            let log_dh_evt = if dh_evt_shifted > 0.0 { -lp_risk_max + dh_evt_shifted.ln() } else { f64::NEG_INFINITY };
            log_h0_evt = log_add_exp(log_h0, log_dh_evt);
            log_h0 = log_add_exp(log_h0, log_dh);
            let cum_h0 = log_h0.exp();
            let survival = if cum_h0.is_finite() { (-cum_h0).exp().clamp_or_lo(0.0, 1.0) } else { 0.0 };
            baseline.push(CoxBaselinePoint { time: cl.time, cum_hazard: cum_h0, survival });
        }
        for i in cl.risk_start..cl.cluster_end {
            let delta = if ordered[i].event { 1.0 } else { 0.0 };
            let log_h_subj = if ordered[i].event { log_h0_evt } else { log_h0 };
            let expected = if log_h_subj.is_finite() { (raw_lp[i] + log_h_subj).exp() } else { 0.0 };
            let m = delta - expected;
            let orig = ordered[i].orig_idx;
            mart[orig] = m;
            let sign = if m >= 0.0 { 1.0 } else { -1.0 };
            let d_sq = (-2.0 * (m + delta * (delta - m).max(1e-18).ln())).max(0.0);
            dev[orig] = sign * d_sq.sqrt();
        }
    }
    (mart, dev, baseline)
}

/// Harrell et al. (1982) concordance index for the fitted linear predictor. A pair is usable when
/// the subject with the shorter time had an event (an event tied in time with a censored subject
/// counts as shorter); tied linear predictors score 1/2. Pairs of tied event times are excluded.
/// Returns `(None, 0)` when zero comparable pairs exist.
///
/// Computed in `O(N log N)` via a descending-time sweep over a coordinate-compressed Fenwick tree
/// (binary indexed tree; Fenwick, 1994, *Software: Practice and Experience* 24(3):327–336) with
/// exact relative tie-tolerance (`1e-12 * max(|lp_i|, |lp_j|, 1.0)`) range queries.
pub(super) fn harrell_c_index(ordered: &[OrderedCoxSubject], beta: &[f64]) -> (Option<f64>, usize) {
    let n = ordered.len();
    if n < 2 {
        return (None, 0);
    }
    let lp: Vec<f64> = ordered.iter().map(|s| s.x.iter().zip(beta.iter()).map(|(x, b)| x * b).sum()).collect();
    if !lp.iter().all(|v| v.is_finite()) {
        return (None, 0);
    }

    let mut sorted_lp: Vec<f64> = lp.iter().map(|&v| if v == 0.0 { 0.0 } else { v }).collect();
    sorted_lp.sort_by(f64::total_cmp);
    sorted_lp.dedup();
    let m = sorted_lp.len();

    let mut bit = vec![0_usize; m + 1];
    let bit_add = |tree: &mut [usize], idx0: usize| {
        let mut idx = idx0 + 1;
        while idx < tree.len() {
            tree[idx] += 1;
            idx += idx.isolate_lowest_one();
        }
    };
    let bit_prefix = |tree: &[usize], count: usize| -> usize {
        let mut idx = count;
        let mut sum = 0_usize;
        while idx > 0 {
            sum += tree[idx];
            idx &= idx - 1;
        }
        sum
    };

    let mut time_order: Vec<usize> = (0..n).collect();
    time_order.sort_by(|&a, &b| ordered[b].time.total_cmp(&ordered[a].time));

    let mut conc = 0.0_f64;
    let mut pairs = 0_usize;
    let mut active_count = 0_usize;
    let mut pos = 0_usize;

    while pos < n {
        let t = ordered[time_order[pos]].time;
        let group_start = pos;
        while pos < n && ordered[time_order[pos]].time == t {
            pos += 1;
        }
        let group = &time_order[group_start..pos];
        // 1. Insert censored subjects at time `t` (comparable to events at time `t`).
        for &idx in group {
            if !ordered[idx].event {
                let v = if lp[idx] == 0.0 { 0.0 } else { lp[idx] };
                let rank = sorted_lp.partition_point(|&u| u < v);
                bit_add(&mut bit, rank);
                active_count += 1;
            }
        }
        // 2. Query events at time `t` against all subjects with time > t and censored at time == t.
        if active_count > 0 {
            for &idx in group {
                if ordered[idx].event {
                    let x = lp[idx];
                    let lo = sorted_lp.partition_point(|&y| y < x && (x - y) > 1e-12 * x.abs().max(y.abs()).max(1.0));
                    let hi = sorted_lp.partition_point(|&y| y <= x || (y - x) <= 1e-12 * x.abs().max(y.abs()).max(1.0));
                    let strictly_less = bit_prefix(&bit, lo);
                    let tied = bit_prefix(&bit, hi) - strictly_less;
                    pairs += active_count;
                    conc += (strictly_less as f64) + 0.5 * (tied as f64);
                }
            }
        }
        // 3. Insert events at time `t` for strictly smaller times.
        for &idx in group {
            if ordered[idx].event {
                let v = if lp[idx] == 0.0 { 0.0 } else { lp[idx] };
                let rank = sorted_lp.partition_point(|&u| u < v);
                bit_add(&mut bit, rank);
                active_count += 1;
            }
        }
    }
    let c_index = if pairs > 0 { Some(conc / (pairs as f64)) } else { None };
    (c_index, pairs)
}

#[cfg(test)]
#[path = "cox_tests.rs"]
mod cox_tests;

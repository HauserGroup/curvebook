//! Multiple Imputation by Chained Equations (MICE) using Type-1 Predictive Mean Matching (PMM)
//! with Rubin's (1987) combination rules and Barnard–Rubin (1999) small-sample degrees of freedom.
//!
//! References:
//! - Rubin, D. B. (1987). *Multiple Imputation for Nonresponse in Surveys*. Wiley.
//! - Barnard, J., & Rubin, D. B. (1999). Small-sample degrees of freedom with multiple imputation.
//!   *Biometrika*, 86(4), 948-955.
//! - Rubin, D. B., & Schenker, N. (1986). Multiple imputation for interval estimation from simple
//!   random samples with ignorable nonresponse. *Journal of the American Statistical Association*,
//!   81(394), 366-374.
//! - van Buuren, S. (2018). *Flexible Imputation of Missing Data* (2nd ed.). Chapman & Hall/CRC.
//! - Marsaglia, G., & Tsang, W. W. (2000). A simple method for generating gamma variables. *ACM
//!   Transactions on Mathematical Software*, 26(3), 363-372.

use std::sync::atomic::AtomicBool;

use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::student_t_two_sided_p;
use curvebook_math::linalg::{DenseMatrix, cholesky, solve_linear_least_squares, sym_eigen};
use curvebook_math::rng::DeterministicRng;
use curvebook_math::sum::{NeumaierSum, SummaryMoments, pearson_r};
use curvebook_math::varies_only_by_rounding;

use super::types::{MultipleImputationConfig, MultipleImputationResult, RubinPooledEstimate};
use curvebook_stats_core::common::{t_crit_two_sided, validate_finite_slice};
use curvebook_stats_core::error::{CancellableStatsError, StatsError, is_cancelled};
use curvebook_stats_regression::regression::multiple_linear_regression;

/// Maximum total retained imputed cells (`m * n_rows * p`) allowed in MICE PMM (CB-789).
const MAX_MICE_RETAINED_CELLS: usize = 5_000_000;

/// Exact IEEE-754 power-of-2 `(scale, inv_scale)` keeping magnitudes in `O(1)` without mantissa
/// rounding so extreme-scale (`1e-170` / `1e170`) Rubin pooling and PMM fits neither underflow nor
/// overflow.
fn pow2_scale_for_max(max_abs: f64) -> (f64, f64) {
    if !max_abs.is_finite() || max_abs <= 0.0 || (1.0e-120..=1.0e120).contains(&max_abs) {
        return (1.0, 1.0);
    }
    let exp_bits = ((max_abs.to_bits() >> 52) & 0x7ff) as i32;
    let unbiased = (exp_bits - 1023).clamp_or_lo(-950, 950);
    let scale = f64::from_bits(((unbiased + 1023) as u64) << 52);
    let inv_scale = f64::from_bits(((-unbiased + 1023) as u64) << 52);
    (scale, inv_scale)
}

#[inline]
fn pow2_exp(scale: f64) -> i32 {
    (((scale.to_bits() >> 52) & 0x7ff) as i32) - 1023
}

/// Multiply `v` by `2^exp` in balanced power-of-2 steps so extreme combined exponents
/// (e.g. `Y ~ 1e160, X ~ 1e-150` -> `exp = 1030`) never overflow or underflow an
/// intermediate scale factor when the true result fits in `f64`.
fn scale_by_pow2_exp(mut v: f64, mut exp: i32) -> f64 {
    if !v.is_finite() || v == 0.0 || exp == 0 {
        return v;
    }
    while exp != 0 {
        let step = if !(-1000..=1000).contains(&exp) { (exp / 2).clamp_or_lo(-1000, 1000) } else { exp };
        let factor = f64::from_bits(((step + 1023) as u64) << 52);
        v *= factor;
        if !v.is_finite() || v == 0.0 {
            break;
        }
        exp -= step;
    }
    v
}

/// Combine `m` scalar parameter estimates `estimates` (`Q_1..Q_m`) and corresponding
/// within-imputation variances `variances` (`U_1..U_m`, i.e., `SE_k^2`) via Rubin's (1987)
/// combination rules with optional Barnard–Rubin (1999) small-sample df adjustment.
pub fn rubin_pool_estimates(
    term: impl Into<String>,
    estimates: &[f64],
    variances: &[f64],
    complete_data_df: Option<f64>,
    confidence: ConfidenceLevel,
) -> Result<RubinPooledEstimate, StatsError> {
    let m = estimates.len();
    if variances.len() != m {
        return Err(StatsError::DimensionMismatch { expected: m, actual: variances.len() });
    }
    if m < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Rubin pooling imputations (m)", required: 2, actual: m });
    }
    validate_finite_slice(estimates)?;
    validate_finite_slice(variances)?;
    for &u in variances {
        if u < 0.0 {
            return Err(StatsError::InvalidParameter { name: "within_variance", value: u });
        }
    }
    if let Some(vc) = complete_data_df
        && (!vc.is_finite() || vc <= 0.0)
    {
        return Err(StatsError::InvalidParameter { name: "complete_data_df", value: vc });
    }
    let ses: Vec<f64> = variances.iter().map(|&u| u.sqrt()).collect();
    rubin_pool_from_ses(term, estimates, &ses, complete_data_df, confidence)
}

/// Scale-safe Rubin (1987) + Barnard–Rubin (1999) pooling directly from unsquared within-imputation
/// standard errors `ses` (`SE_1..SE_m`), avoiding `SE^2` and `(Q_k - Q_bar)^2` underflow/overflow
/// at extreme scales (`1e±170`).
fn rubin_pool_from_ses(
    term: impl Into<String>,
    estimates: &[f64],
    ses: &[f64],
    complete_data_df: Option<f64>,
    confidence: ConfidenceLevel,
) -> Result<RubinPooledEstimate, StatsError> {
    let m = estimates.len();
    if ses.len() != m {
        return Err(StatsError::DimensionMismatch { expected: m, actual: ses.len() });
    }
    if m < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Rubin pooling imputations (m)", required: 2, actual: m });
    }
    validate_finite_slice(estimates)?;
    validate_finite_slice(ses)?;
    for &s in ses {
        if s < 0.0 {
            return Err(StatsError::InvalidParameter { name: "within_se", value: s });
        }
    }
    if let Some(vc) = complete_data_df
        && (!vc.is_finite() || vc <= 0.0)
    {
        return Err(StatsError::InvalidParameter { name: "complete_data_df", value: vc });
    }

    let m_f = m as f64;
    let max_abs_q = estimates.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let (q_scale, inv_q_scale) = pow2_scale_for_max(max_abs_q);
    let mut sum_q = NeumaierSum::new();
    for &q in estimates {
        sum_q.add(q * inv_q_scale);
    }
    let q_bar = (sum_q.total() / m_f) * q_scale;

    let const_estimates = varies_only_by_rounding(estimates);
    let max_se = ses.iter().copied().fold(0.0_f64, f64::max);
    let max_dev = if const_estimates { 0.0 } else { estimates.iter().map(|&q| (q - q_bar).abs()).fold(0.0_f64, f64::max) };
    let spread_max = max_se.max(max_dev);

    let term = term.into();
    if spread_max <= 0.0 || !spread_max.is_finite() {
        let df = complete_data_df.unwrap_or(1.0e6);
        return Ok(RubinPooledEstimate {
            term,
            m,
            estimate: q_bar,
            within_variance: 0.0,
            between_variance: 0.0,
            total_variance: 0.0,
            pooled_se: 0.0,
            t_statistic: f64::NAN,
            df,
            p_value: f64::NAN,
            ci: (f64::NAN, f64::NAN),
            riv: 0.0,
            lambda: 0.0,
            fmi: 0.0,
        });
    }

    let (scale, inv_scale) = pow2_scale_for_max(spread_max);
    let mut sum_u_scaled = NeumaierSum::new();
    for &se in ses {
        let su = se * inv_scale;
        sum_u_scaled.add(su * su);
    }
    let u_bar_u = sum_u_scaled.total() / m_f;
    let b_u = if const_estimates {
        0.0
    } else {
        let mut sum_sq = NeumaierSum::new();
        for &q in estimates {
            let diff = (q - q_bar) * inv_scale;
            sum_sq.add(diff * diff);
        }
        sum_sq.total() / (m_f - 1.0)
    };
    let b_inf_u = (1.0 + 1.0 / m_f) * b_u;
    let t_u = u_bar_u + b_inf_u;
    if t_u <= 0.0 {
        let df = complete_data_df.unwrap_or(1.0e6);
        return Ok(RubinPooledEstimate {
            term,
            m,
            estimate: q_bar,
            within_variance: 0.0,
            between_variance: 0.0,
            total_variance: 0.0,
            pooled_se: 0.0,
            t_statistic: f64::NAN,
            df,
            p_value: f64::NAN,
            ci: (f64::NAN, f64::NAN),
            riv: 0.0,
            lambda: 0.0,
            fmi: 0.0,
        });
    }

    let pooled_se = scale * t_u.sqrt();
    let u_bar = (u_bar_u * scale) * scale;
    let b = (b_u * scale) * scale;
    let t_total = (t_u * scale) * scale;
    let lambda = (b_inf_u / t_u).clamp_or_lo(0.0, 1.0);
    let one_minus_lambda = (u_bar_u / t_u).clamp_or_lo(0.0, 1.0);
    let riv = if u_bar_u > 0.0 { b_inf_u / u_bar_u } else { f64::INFINITY };

    let (df, fmi) = if b_u <= 0.0 || lambda <= 1.0e-15 {
        (complete_data_df.unwrap_or(1.0e6), 0.0)
    } else if u_bar_u <= 0.0 || one_minus_lambda <= 1.0e-12 {
        // When within-imputation variance is zero (or negligible relative to between-imputation
        // variance so 1 - lambda <= 1e-12), avoid collapsing Barnard-Rubin nu_obs to ~0 and use
        // Rubin's large-sample df nu_old = (m - 1) / lambda^2 capped at complete_data_df (Rubin 1987).
        let nu_old = (m_f - 1.0) / (lambda * lambda);
        let df_val = complete_data_df.map_or(nu_old, |vc| nu_old.min(vc));
        let fmi_val = (lambda + one_minus_lambda * (2.0 / (df_val + 3.0))).clamp_or_lo(0.0, 1.0);
        (df_val, fmi_val)
    } else {
        let nu_old = (m_f - 1.0) / (lambda * lambda);
        let df_val = if let Some(vc) = complete_data_df {
            let nu_obs = ((vc + 1.0) / (vc + 3.0)) * vc * one_minus_lambda;
            (nu_old * nu_obs) / (nu_old + nu_obs)
        } else {
            nu_old
        };
        let fmi_val = (lambda + one_minus_lambda * (2.0 / (df_val + 3.0))).clamp_or_lo(0.0, 1.0);
        (df_val, fmi_val)
    };

    let t_stat = if pooled_se > 0.0 { q_bar / pooled_se } else { (q_bar * inv_scale) / t_u.sqrt() };
    let p_val = student_t_two_sided_p(t_stat, df)?;
    let t_crit = match t_crit_two_sided(confidence, df) {
        Ok(tc) => tc,
        Err(StatsError::Math(curvebook_math::MathError::NotConverged { .. })) => f64::INFINITY,
        Err(e) => return Err(e),
    };

    Ok(RubinPooledEstimate {
        term,
        m,
        estimate: q_bar,
        within_variance: u_bar,
        between_variance: b,
        total_variance: t_total,
        pooled_se,
        t_statistic: t_stat,
        df,
        p_value: p_val,
        ci: (q_bar - t_crit * pooled_se, q_bar + t_crit * pooled_se),
        riv,
        lambda,
        fmi,
    })
}

/// Run seeded MICE with Bayesian posterior linear parameter draws and Type-1 Predictive Mean
/// Matching (PMM) across `cols`, pooling variable means and optional complete-data OLS estimates
/// with Rubin's rules.
pub fn mice_predictive_mean_matching(
    labels: &[String],
    cols: &[Vec<Option<f64>>],
    config: &MultipleImputationConfig,
) -> Result<MultipleImputationResult, StatsError> {
    match mice_predictive_mean_matching_cancellable(labels, cols, config, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(e)) => Err(e),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "mice_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`mice_predictive_mean_matching`].
pub fn mice_predictive_mean_matching_cancellable(
    labels: &[String],
    cols: &[Vec<Option<f64>>],
    config: &MultipleImputationConfig,
    cancelled: Option<&AtomicBool>,
) -> Result<MultipleImputationResult, CancellableStatsError> {
    if is_cancelled(cancelled) {
        return Err(CancellableStatsError::Cancelled);
    }
    let p = cols.len();
    if p == 0 {
        return Err(StatsError::EmptyInput.into());
    }
    if labels.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: labels.len() }.into());
    }
    let n_rows = cols[0].len();
    if n_rows < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "multiple imputation rows", required: 3, actual: n_rows }.into());
    }
    for col in cols {
        if col.len() != n_rows {
            return Err(StatsError::DimensionMismatch { expected: n_rows, actual: col.len() }.into());
        }
    }

    validate_mi_model_indices(config.response_col, &config.predictor_cols, p)?;

    let mut obs_indices = Vec::with_capacity(p);
    let mut mis_indices = Vec::with_capacity(p);
    let mut missing_counts = Vec::with_capacity(p);
    let mut total_missing = 0_usize;

    for col in cols {
        let mut obs = Vec::new();
        let mut mis = Vec::new();
        for (r, &cell) in col.iter().enumerate() {
            match cell {
                Some(v) if v.is_finite() => obs.push(r),
                _ => mis.push(r),
            }
        }
        if obs.len() < 2 {
            return Err(StatsError::InsufficientSampleSize { context: "multiple imputation observed cells", required: 2, actual: obs.len() }.into());
        }
        total_missing += mis.len();
        missing_counts.push(mis.len());
        obs_indices.push(obs);
        mis_indices.push(mis);
    }

    if !(2..=50).contains(&config.imputations_m) {
        return Err(StatsError::InvalidParameter { name: "imputations_m", value: config.imputations_m as f64 }.into());
    }
    if !(1..=100).contains(&config.max_iters) {
        return Err(StatsError::InvalidParameter { name: "max_iters", value: config.max_iters as f64 }.into());
    }
    let m = config.imputations_m;
    let max_iters = config.max_iters;
    if m.checked_mul(n_rows).and_then(|v| v.checked_mul(p)).is_none_or(|cells| cells > MAX_MICE_RETAINED_CELLS) {
        return Err(StatsError::InvalidParameter { name: "mice_retained_cells", value: (m as f64) * (n_rows as f64) * (p as f64) }.into());
    }
    let mut rng = DeterministicRng::from_seed(config.seed);

    let mut base_rows = vec![vec![0.0_f64; p]; n_rows];
    for (j, col) in cols.iter().enumerate() {
        for (r, &cell) in col.iter().enumerate() {
            base_rows[r][j] = match cell {
                Some(v) if v.is_finite() => v,
                _ => 0.0,
            };
        }
    }

    let mut imputed_datasets = Vec::with_capacity(m);
    if total_missing == 0 {
        for _ in 0..m {
            if is_cancelled(cancelled) {
                return Err(CancellableStatsError::Cancelled);
            }
            imputed_datasets.push(base_rows.clone());
        }
    } else {
        for _imp_idx in 0..m {
            if is_cancelled(cancelled) {
                return Err(CancellableStatsError::Cancelled);
            }
            let mut work = base_rows.clone();
            initialize_missing_cells(&mut work, &obs_indices, &mis_indices, &mut rng);
            for _iter in 0..max_iters {
                if is_cancelled(cancelled) {
                    return Err(CancellableStatsError::Cancelled);
                }
                for j in 0..p {
                    if is_cancelled(cancelled) {
                        return Err(CancellableStatsError::Cancelled);
                    }
                    if mis_indices[j].is_empty() {
                        continue;
                    }
                    if p == 1 {
                        impute_single_variable(&mut work, &obs_indices[0], &mis_indices[0], &mut rng);
                    } else {
                        impute_column_pmm(&mut work, j, &obs_indices[j], &mis_indices[j], &mut rng)?;
                    }
                }
            }
            imputed_datasets.push(work);
        }
    }

    let pooled_means = pool_imputed_means(labels, &imputed_datasets, n_rows, config.confidence)?;
    let pooled_regression = pool_imputed_regression(labels, &imputed_datasets, n_rows, config)?;

    Ok(MultipleImputationResult {
        m,
        max_iters,
        seed: config.seed,
        n_rows,
        variable_labels: labels.to_vec(),
        missing_counts,
        total_missing,
        pooled_means,
        pooled_regression,
        imputed_datasets,
    })
}

fn validate_mi_model_indices(response_col: Option<usize>, predictor_cols: &[usize], p: usize) -> Result<(), StatsError> {
    if let Some(resp) = response_col
        && resp >= p
    {
        return Err(StatsError::MissingColumn { index: resp });
    }
    for &pred in predictor_cols {
        if pred >= p {
            return Err(StatsError::MissingColumn { index: pred });
        }
    }
    Ok(())
}

fn initialize_missing_cells(rows: &mut [Vec<f64>], obs_indices: &[Vec<usize>], mis_indices: &[Vec<usize>], rng: &mut DeterministicRng) {
    for (j, (obs, mis)) in obs_indices.iter().zip(mis_indices.iter()).enumerate() {
        for &r_mis in mis {
            let pick = rng.gen_index(obs.len()).unwrap_or(0);
            rows[r_mis][j] = rows[obs[pick]][j];
        }
    }
}

fn impute_single_variable(rows: &mut [Vec<f64>], obs_rows: &[usize], mis_rows: &[usize], rng: &mut DeterministicRng) {
    let n_obs = obs_rows.len();
    if n_obs == 0 {
        return;
    }
    // Approximate Bayesian Bootstrap / intercept-only full-donor PMM (Rubin & Schenker 1986;
    // van Buuren 2018 §3.2 & §3.4): sample n_obs donors with replacement from y_obs, then draw
    // each missing cell uniformly from that bootstrap donor pool.
    let mut donor_pool = Vec::with_capacity(n_obs);
    for _ in 0..n_obs {
        let pick = rng.gen_index(n_obs).unwrap_or(0);
        donor_pool.push(rows[obs_rows[pick]][0]);
    }
    for &r_mis in mis_rows {
        let pick = rng.gen_index(n_obs).unwrap_or(0);
        rows[r_mis][0] = donor_pool[pick];
    }
}

fn impute_column_pmm(
    rows: &mut [Vec<f64>],
    target_col: usize,
    obs_rows: &[usize],
    mis_rows: &[usize],
    rng: &mut DeterministicRng,
) -> Result<(), StatsError> {
    let n_obs = obs_rows.len();
    let y_obs: Vec<f64> = obs_rows.iter().map(|&r| rows[r][target_col]).collect();
    if varies_only_by_rounding(&y_obs) {
        for &r_mis in mis_rows {
            let pick = rng.gen_index(n_obs).unwrap_or(0);
            rows[r_mis][target_col] = y_obs[pick];
        }
        return Ok(());
    }
    let predictors = select_pmm_predictors(rows, obs_rows, target_col, rows[0].len());

    let y_max = y_obs.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let (_, inv_y_scale) = pow2_scale_for_max(y_max);
    let y_work: Vec<f64> = if inv_y_scale != 1.0 { y_obs.iter().map(|&v| v * inv_y_scale).collect() } else { y_obs.clone() };
    let pred_inv_scales: Vec<f64> = predictors
        .iter()
        .map(|&c| {
            let max_c = obs_rows.iter().chain(mis_rows.iter()).map(|&r| rows[r][c].abs()).fold(0.0_f64, f64::max);
            pow2_scale_for_max(max_c).1
        })
        .collect();
    let build_scaled_design = |row_idxs: &[usize]| -> Result<DenseMatrix, StatsError> {
        let ncols = 1 + predictors.len();
        let mut flat = Vec::with_capacity(row_idxs.len() * ncols);
        for &r in row_idxs {
            flat.push(1.0);
            for (&c, &inv_s) in predictors.iter().zip(pred_inv_scales.iter()) {
                flat.push(rows[r][c] * inv_s);
            }
        }
        Ok(DenseMatrix::from_row_major(row_idxs.len(), ncols, flat)?)
    };
    let x_obs = build_scaled_design(obs_rows)?;
    let (sol, cov_unscaled) = solve_linear_least_squares(&x_obs, &y_work)?;
    let beta_hat = &sol.coefficients;
    let df_res = n_obs.saturating_sub(sol.rank).max(1);
    let g = chi2_draw(df_res, rng);
    let sigma_star = if sol.rss > 0.0 { (sol.rss / g).sqrt() } else { 0.0 };
    let beta_star = posterior_beta_draw(beta_hat, &cov_unscaled, sigma_star, rng);

    let y_hat_obs = predict_rows(&x_obs, beta_hat);
    let x_mis = build_scaled_design(mis_rows)?;
    let y_hat_mis = predict_rows(&x_mis, &beta_star);

    let donors_k = if n_obs <= 3 { n_obs } else { (n_obs / 2).clamp_or_lo(2, 5) };
    // Sort observed predictions once before the missing-row loop, then locate the k nearest
    // donors (plus boundary ties) in O(log n_obs + k) via partition_point + two-pointer expansion.
    let mut obs_sorted: Vec<(f64, usize)> = y_hat_obs.iter().enumerate().map(|(o, &v)| (v, o)).collect();
    obs_sorted.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut pool: Vec<(usize, f64)> = Vec::with_capacity(donors_k + 8);

    for (m_pos, &r_mis) in mis_rows.iter().enumerate() {
        let target_pred = y_hat_mis[m_pos];
        let pos = obs_sorted.partition_point(|&(v, _)| v < target_pred);
        let mut left = pos;
        let mut right = pos;
        pool.clear();

        while pool.len() < donors_k && (left > 0 || right < n_obs) {
            let take_left = match (left > 0, right < n_obs) {
                (true, true) => {
                    let dl = (obs_sorted[left - 1].0 - target_pred).abs();
                    let dr = (obs_sorted[right].0 - target_pred).abs();
                    dl.total_cmp(&dr).is_le()
                }
                (true, false) => true,
                (false, true) => false,
                (false, false) => break,
            };
            if take_left {
                left -= 1;
                let (v, o) = obs_sorted[left];
                pool.push((o, (v - target_pred).abs()));
            } else {
                let (v, o) = obs_sorted[right];
                right += 1;
                pool.push((o, (v - target_pred).abs()));
            }
        }

        // Break boundary ties fairly so discrete predictors draw across the tied donor pool.
        let cutoff = pool[donors_k - 1].1 + 1.0e-12 * target_pred.abs().max(pool[donors_k - 1].1);
        while left > 0 {
            let (v, o) = obs_sorted[left - 1];
            let d = (v - target_pred).abs();
            if d <= cutoff {
                left -= 1;
                pool.push((o, d));
            } else {
                break;
            }
        }
        while right < n_obs {
            let (v, o) = obs_sorted[right];
            let d = (v - target_pred).abs();
            if d <= cutoff {
                right += 1;
                pool.push((o, d));
            } else {
                break;
            }
        }
        pool.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

        let pick = rng.gen_index(pool.len()).unwrap_or(0);
        rows[r_mis][target_col] = y_obs[pool[pick].0];
    }
    Ok(())
}

fn select_pmm_predictors(rows: &[Vec<f64>], obs_rows: &[usize], target_col: usize, n_cols: usize) -> Vec<usize> {
    let n_obs = obs_rows.len();
    let max_preds = n_obs.saturating_sub(2);
    if max_preds == 0 {
        return Vec::new();
    }
    let y_obs: Vec<f64> = obs_rows.iter().map(|&r| rows[r][target_col]).collect();
    let mut candidates: Vec<(usize, f64)> = Vec::new();
    for k in (0..n_cols).filter(|&col_idx| col_idx != target_col) {
        let x_k: Vec<f64> = obs_rows.iter().map(|&r| rows[r].get(k).copied().unwrap_or(0.0)).collect();
        if !varies_only_by_rounding(&x_k)
            && let Ok(mx) = SummaryMoments::from_slice(&x_k)
            && mx.scaled_m2().1 > 0.0
        {
            let score = pearson_r(&x_k, &y_obs).map_or(0.0, f64::abs);
            candidates.push((k, score));
        }
    }
    if candidates.len() > max_preds {
        candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        candidates.truncate(max_preds);
    }
    candidates.into_iter().map(|(k, _)| k).collect()
}

fn predict_rows(x: &DenseMatrix, beta: &[f64]) -> Vec<f64> {
    let mut out = Vec::with_capacity(x.nrows());
    for i in 0..x.nrows() {
        let mut s = NeumaierSum::new();
        for (j, &bj) in beta.iter().enumerate().take(x.ncols()) {
            s.add(x.get(i, j).unwrap_or(0.0) * bj);
        }
        out.push(s.total());
    }
    out
}

fn posterior_beta_draw(beta_hat: &[f64], cov_unscaled: &DenseMatrix, sigma_star: f64, rng: &mut DeterministicRng) -> Vec<f64> {
    let q = beta_hat.len();
    if q == 0 || sigma_star <= 0.0 || !sigma_star.is_finite() {
        return beta_hat.to_vec();
    }
    let z: Vec<f64> = (0..q).map(|_| rng.standard_normal()).collect();
    let delta = draw_cov_vector(cov_unscaled, &z);
    beta_hat.iter().zip(delta.iter()).map(|(&b, &d)| b + sigma_star * d).collect()
}

fn draw_cov_vector(cov: &DenseMatrix, z: &[f64]) -> Vec<f64> {
    let q = z.len();
    if let Ok(chol) = cholesky(cov) {
        let l = chol.l();
        let mut out = vec![0.0_f64; q];
        for (i, slot) in out.iter_mut().enumerate() {
            let mut s = NeumaierSum::new();
            for (j, &zj) in z.iter().enumerate().take(i + 1) {
                s.add(l.get(i, j).unwrap_or(0.0) * zj);
            }
            *slot = s.total();
        }
        return out;
    }
    if let Ok(eig) = sym_eigen(cov) {
        let mut out = vec![0.0_f64; q];
        for (k, &lam) in eig.eigenvalues.iter().enumerate() {
            if lam > 0.0 && lam.is_finite() {
                let scale = lam.sqrt() * z[k];
                for (i, slot) in out.iter_mut().enumerate() {
                    *slot += eig.eigenvectors.get(i, k).unwrap_or(0.0) * scale;
                }
            }
        }
        return out;
    }
    vec![0.0_f64; q]
}

fn chi2_draw(df: usize, rng: &mut DeterministicRng) -> f64 {
    let df_safe = df.max(1);
    if df_safe <= 30 {
        let mut sum = 0.0_f64;
        for _ in 0..df_safe {
            let z = rng.standard_normal();
            sum += z * z;
        }
        return sum.max(1.0e-12);
    }
    // Marsaglia & Tsang (2000) transformation for Gamma(alpha = df / 2 >= 15.5, 1), scaled by 2.
    let alpha = 0.5 * (df_safe as f64);
    let d = alpha - 1.0 / 3.0;
    let c = 1.0 / (9.0 * d).sqrt();
    for _ in 0..1024 {
        let x = rng.standard_normal();
        let v_root = 1.0 + c * x;
        if v_root <= 0.0 {
            continue;
        }
        let v = v_root * v_root * v_root;
        let u = rng.next_open_f64();
        let x2 = x * x;
        if u < 1.0 - 0.0331 * x2 * x2 || u.ln() < 0.5 * x2 + d * (1.0 - v + v.ln()) {
            return (2.0 * d * v).max(1.0e-12);
        }
    }
    df_safe as f64
}

fn pool_imputed_means(
    labels: &[String],
    imputed_datasets: &[Vec<Vec<f64>>],
    n_rows: usize,
    confidence: ConfidenceLevel,
) -> Result<Vec<RubinPooledEstimate>, StatsError> {
    let p = labels.len();
    let m = imputed_datasets.len();
    let complete_df = (n_rows.saturating_sub(1).max(1)) as f64;
    let denom_df = complete_df;
    let n_f = n_rows as f64;

    let mut out = Vec::with_capacity(p);
    for (j, label) in labels.iter().enumerate() {
        let mut qs = Vec::with_capacity(m);
        let mut ses = Vec::with_capacity(m);
        for ds in imputed_datasets {
            let col: Vec<f64> = ds.iter().map(|row| row[j]).collect();
            let mom = SummaryMoments::from_slice(&col)?;
            let se_mean = if varies_only_by_rounding(&col) {
                0.0
            } else {
                let (m_scale, m2_scaled) = mom.scaled_m2();
                m_scale * (m2_scaled / (denom_df * n_f)).max(0.0).sqrt()
            };
            qs.push(mom.mean);
            ses.push(se_mean);
        }
        out.push(rubin_pool_from_ses(label.clone(), &qs, &ses, Some(complete_df), confidence)?);
    }
    Ok(out)
}

fn pool_imputed_regression(
    labels: &[String],
    imputed_datasets: &[Vec<Vec<f64>>],
    n_rows: usize,
    config: &MultipleImputationConfig,
) -> Result<Option<Vec<RubinPooledEstimate>>, StatsError> {
    let Some(resp) = config.response_col else {
        return Ok(None);
    };
    let preds: Vec<usize> = config.predictor_cols.iter().copied().filter(|&c| c != resp).collect();
    if preds.is_empty() {
        return Ok(None);
    }

    let mut term_names = vec![String::from("Intercept")];
    for &c in &preds {
        term_names.push(labels[c].clone());
    }
    let m = imputed_datasets.len();
    let n_terms = term_names.len();
    if n_rows <= n_terms {
        return Err(StatsError::InsufficientSampleSize { context: "multiple imputation regression df", required: n_terms + 1, actual: n_rows });
    }

    let all_const_resp = imputed_datasets.iter().all(|ds| {
        let y_vec: Vec<f64> = ds.iter().map(|row| row[resp]).collect();
        varies_only_by_rounding(&y_vec)
    });
    if all_const_resp {
        let complete_df = ((n_rows.saturating_sub(n_terms)).max(1)) as f64;
        let mut y_means = Vec::with_capacity(m);
        for ds in imputed_datasets {
            let y_vec: Vec<f64> = ds.iter().map(|row| row[resp]).collect();
            y_means.push(SummaryMoments::from_slice(&y_vec)?.mean);
        }
        let zeros = vec![0.0_f64; m];
        let mut pooled = Vec::with_capacity(n_terms);
        pooled.push(rubin_pool_estimates(term_names[0].clone(), &y_means, &zeros, Some(complete_df), config.confidence)?);
        for name in term_names.iter().skip(1) {
            pooled.push(rubin_pool_estimates(name.clone(), &zeros, &zeros, Some(complete_df), config.confidence)?);
        }
        return Ok(Some(pooled));
    }

    let mut fits = Vec::with_capacity(m);
    let mut const_pred_mask = vec![false; n_terms];
    let y_max = imputed_datasets.iter().flat_map(|ds| ds.iter().map(|row| row[resp].abs())).fold(0.0_f64, f64::max);
    let (y_scale, inv_y_scale) = pow2_scale_for_max(y_max);
    let pred_scales: Vec<(f64, f64)> = preds
        .iter()
        .map(|&c| {
            let max_c = imputed_datasets.iter().flat_map(|ds| ds.iter().map(|row| row[c].abs())).fold(0.0_f64, f64::max);
            pow2_scale_for_max(max_c)
        })
        .collect();
    for ds in imputed_datasets {
        for (p_pos, &c) in preds.iter().enumerate() {
            let p_col: Vec<f64> = ds.iter().map(|row| row[c]).collect();
            if varies_only_by_rounding(&p_col) {
                const_pred_mask[1 + p_pos] = true;
            }
        }
        let mut x_flat = Vec::with_capacity(n_rows * n_terms);
        let mut y_vec = Vec::with_capacity(n_rows);
        for row in ds {
            x_flat.push(1.0);
            for (&c, &(_, inv_ps)) in preds.iter().zip(pred_scales.iter()) {
                x_flat.push(row[c] * inv_ps);
            }
            y_vec.push(row[resp] * inv_y_scale);
        }
        let x_mat = DenseMatrix::from_row_major(n_rows, n_terms, x_flat)?;
        fits.push(multiple_linear_regression(&x_mat, &y_vec, &term_names, true, false, config.confidence)?);
    }

    let complete_df = fits[0].df_residual.max(1.0);
    let mut pooled = Vec::with_capacity(n_terms);
    for (t_idx, name) in term_names.iter().enumerate() {
        let any_aliased = const_pred_mask[t_idx]
            || fits.iter().any(|fit| {
                fit.aliased_columns.get(t_idx).copied().unwrap_or(false) || !fit.terms[t_idx].estimate.is_finite() || !fit.terms[t_idx].se.is_finite()
            });
        if any_aliased {
            pooled.push(RubinPooledEstimate {
                term: name.clone(),
                m,
                estimate: f64::NAN,
                within_variance: f64::NAN,
                between_variance: f64::NAN,
                total_variance: f64::NAN,
                pooled_se: f64::NAN,
                t_statistic: f64::NAN,
                df: complete_df,
                p_value: f64::NAN,
                ci: (f64::NAN, f64::NAN),
                riv: f64::NAN,
                lambda: f64::NAN,
                fmi: f64::NAN,
            });
            continue;
        }
        let term_exp = if t_idx == 0 { pow2_exp(y_scale) } else { pow2_exp(y_scale) + pow2_exp(pred_scales[t_idx - 1].1) };
        let mut qs = Vec::with_capacity(m);
        let mut ses = Vec::with_capacity(m);
        for fit in &fits {
            let term = &fit.terms[t_idx];
            qs.push(term.estimate);
            ses.push(term.se);
        }
        let mut est = rubin_pool_from_ses(name.clone(), &qs, &ses, Some(complete_df), config.confidence)?;
        if term_exp != 0 {
            let var_exp = term_exp.saturating_mul(2);
            est.estimate = scale_by_pow2_exp(est.estimate, term_exp);
            est.pooled_se = scale_by_pow2_exp(est.pooled_se, term_exp);
            est.ci = (scale_by_pow2_exp(est.ci.0, term_exp), scale_by_pow2_exp(est.ci.1, term_exp));
            est.within_variance = scale_by_pow2_exp(est.within_variance, var_exp);
            est.between_variance = scale_by_pow2_exp(est.between_variance, var_exp);
            est.total_variance = scale_by_pow2_exp(est.total_variance, var_exp);
        }
        pooled.push(est);
    }
    Ok(Some(pooled))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_mi_model_indices_accepts_in_bounds_and_rejects_out_of_bounds() {
        assert!(validate_mi_model_indices(Some(0), &[1, 2], 3).is_ok());
        assert!(validate_mi_model_indices(None, &[0, 2], 3).is_ok());
        assert!(validate_mi_model_indices(None, &[], 0).is_ok());

        assert!(matches!(validate_mi_model_indices(Some(3), &[0, 1], 3), Err(StatsError::MissingColumn { index: 3 })));
        assert!(matches!(validate_mi_model_indices(Some(0), &[1, 4], 3), Err(StatsError::MissingColumn { index: 4 })));
        assert!(matches!(validate_mi_model_indices(Some(0), &[], 0), Err(StatsError::MissingColumn { index: 0 })));
    }

    #[test]
    fn initialize_missing_cells_fills_missing_from_observed_donors_and_preserves_observed() {
        let mut rows = vec![vec![10.0, 100.0], vec![f64::NAN, 200.0], vec![30.0, f64::NAN], vec![50.0, 300.0], vec![f64::NAN, f64::NAN]];
        let obs_indices = vec![vec![0, 2, 3], vec![0, 1, 3]];
        let mis_indices = vec![vec![1, 4], vec![2, 4]];
        let mut rng = DeterministicRng::from_seed(42);

        initialize_missing_cells(&mut rows, &obs_indices, &mis_indices, &mut rng);

        // Observed entries must be untouched.
        assert_eq!(rows[0], vec![10.0, 100.0]);
        assert_eq!(rows[1][1], 200.0);
        assert_eq!(rows[2][0], 30.0);
        assert_eq!(rows[3], vec![50.0, 300.0]);

        // Missing entries must be replaced with finite donor values from the same column.
        let col0_donors = [10.0, 30.0, 50.0];
        let col1_donors = [100.0, 200.0, 300.0];
        for &r in &[1, 4] {
            assert!(rows[r][0].is_finite());
            assert!(col0_donors.contains(&rows[r][0]), "col 0 row {r} got unexpected {}", rows[r][0]);
        }
        for &r in &[2, 4] {
            assert!(rows[r][1].is_finite());
            assert!(col1_donors.contains(&rows[r][1]), "col 1 row {r} got unexpected {}", rows[r][1]);
        }
    }

    #[test]
    fn chi2_draw_produces_positive_finite_draws_with_expected_mean_and_variance() {
        let mut rng = DeterministicRng::from_seed(12345);
        // Test both small-df (sum of squared normals) and large-df (Marsaglia-Tsang) branches.
        for df in [5_usize, 50_usize] {
            let n = 2_000_usize;
            let mut sum = 0.0_f64;
            let mut sum_sq = 0.0_f64;
            for _ in 0..n {
                let x = chi2_draw(df, &mut rng);
                assert!(x.is_finite() && x > 0.0, "chi2_draw({df}) must be finite and > 0, got {x}");
                sum += x;
                sum_sq += x * x;
            }
            let mean = sum / (n as f64);
            let var = (sum_sq / (n as f64)) - mean * mean;
            let expected_mean = df as f64;
            let expected_var = 2.0 * expected_mean;
            let se_mean = (expected_var / (n as f64)).sqrt();
            assert!((mean - expected_mean).abs() < 4.5 * se_mean, "df={df}: sample mean {mean} too far from {expected_mean} (SE={se_mean})");
            assert!((var - expected_var).abs() < 0.25 * expected_var, "df={df}: sample variance {var} too far from {expected_var}");
        }

        // Degenerate df = 0 is clamped internally to df = 1 and stays strictly positive.
        let d0 = chi2_draw(0, &mut rng);
        assert!(d0.is_finite() && d0 > 0.0);
    }

    #[test]
    fn mice_predictive_mean_matching_cancellable_honors_cancel_flag() {
        let labels = vec![String::from("X"), String::from("Y")];
        let cols = vec![
            vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0), Some(6.0)],
            vec![Some(2.0), None, Some(6.0), Some(8.0), None, Some(12.0)],
        ];
        let cfg = MultipleImputationConfig {
            imputations_m: 3,
            max_iters: 5,
            seed: 42,
            response_col: None,
            predictor_cols: Vec::new(),
            confidence: ConfidenceLevel::DEFAULT_95,
        };
        let flag = AtomicBool::new(true);
        let err = mice_predictive_mean_matching_cancellable(&labels, &cols, &cfg, Some(&flag)).expect_err("pre-set cancel flag must abort MICE");
        assert!(matches!(err, CancellableStatsError::Cancelled));
    }
}

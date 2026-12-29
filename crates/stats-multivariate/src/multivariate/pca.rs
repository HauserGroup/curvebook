//! Principal Component Analysis (SVD decomposition, Kaiser–Guttman retention, and Horn's
//! parallel analysis with Glorfeld 95th-percentile thresholds).
//!
//! References:
//! - Jolliffe, I. T. (2002). *Principal Component Analysis* (2nd ed.). New York: Springer.
//! - Horn, J. L. (1965). A rationale and test for the number of factors in factor analysis.
//!   *Psychometrika*, 30(2), 179-185.
//! - Glorfeld, L. W. (1995). An improvement on Horn's parallel analysis methodology for selecting
//!   the correct number of factors to retain. *Educational and Psychological Measurement*, 55(3),
//!   377-393.

use curvebook_doc::PcaRetentionRule;
use curvebook_math::SafeClamp;
use curvebook_math::linalg::{DenseMatrix, svd, sym_eigen};
use curvebook_math::rng::DeterministicRng;
use curvebook_math::sum::{SummaryMoments, covariance};
use curvebook_math::{scale_div, varies_only_by_rounding};

use super::types::PcaResult;
use curvebook_stats_core::common::quantile_sorted;
use curvebook_stats_core::error::{CancellableStatsError, StatsError, is_cancelled};

#[inline]
fn pow2_scale_for_max(max_abs: f64) -> (f64, f64) {
    if !max_abs.is_finite() || max_abs == 0.0 || (max_abs > 1e-130 && max_abs < 1e130) {
        return (1.0, 1.0);
    }
    let exp2 = (max_abs.log2().floor() as i32).clamp_or_lo(-1000, 1000);
    (2.0_f64.powi(exp2), 2.0_f64.powi(-exp2))
}

/// Determine the number of retained principal components according to [`PcaRetentionRule`]
/// (Jolliffe 2002; Horn 1965).
pub fn select_pca_retained_components(pca: &PcaResult, rule: PcaRetentionRule) -> Result<usize, StatsError> {
    let k_avail = pca.eigenvalues.len();
    if k_avail == 0 {
        return Ok(0);
    }
    match rule {
        PcaRetentionRule::KaiserOrParallel => Ok(pca.parallel_analysis_components.unwrap_or(pca.kaiser_components)),
        PcaRetentionRule::EigenvalueCutoff(cutoff) => {
            if !cutoff.is_finite() || cutoff < 0.0 {
                return Err(StatsError::InvalidParameter { name: "eigenvalue_cutoff", value: cutoff });
            }
            Ok(pca.eigenvalues.iter().filter(|&&ev| ev > cutoff).count())
        }
        PcaRetentionRule::FixedCount(count) => {
            if count == 0 {
                return Err(StatsError::InvalidParameter { name: "fixed_component_count", value: 0.0 });
            }
            Ok(count.min(k_avail))
        }
        PcaRetentionRule::CumulativeVariancePercent(pct) => {
            if !pct.is_finite() || pct <= 0.0 || pct > 100.0 {
                return Err(StatsError::InvalidParameter { name: "cumulative_variance_percent", value: pct });
            }
            let target = pct / 100.0;
            for (idx, &cum) in pca.cumulative_proportion.iter().enumerate() {
                if cum + 1e-12 >= target {
                    return Ok(idx + 1);
                }
            }
            Ok(k_avail)
        }
        PcaRetentionRule::SelectAll => Ok(k_avail),
    }
}

/// Compute additional PCA diagnostic matrices (centered/standardized data, empirical covariance
/// or correlation matrix, and variable squared cosines `cos^2` across components; Jolliffe 2002).
pub struct PcaExtraMatrices {
    /// Centered (or standardized when `pca.standardized == true`) `n x p` data matrix.
    pub scaled_data: Vec<Vec<f64>>,
    /// Empirical `p x p` correlation matrix (`standardized == true`) or covariance matrix (`false`).
    pub cov_or_corr: Vec<Vec<f64>>,
    /// Variable squared cosines `cos^2` (`p x k_comp`), summing to `1.0` across all retained PCs.
    pub variable_cos2: Vec<Vec<f64>>,
}

/// Compute centered/standardized input data, `p x p` covariance/correlation matrix, and variable
/// squared cosines (`cos^2`) for a fitted [`PcaResult`] (Jolliffe 2002).
pub fn compute_pca_extra_matrices(data: &DenseMatrix, pca: &PcaResult) -> Result<PcaExtraMatrices, StatsError> {
    let n = data.nrows();
    let p = data.ncols();
    if n != pca.n {
        return Err(StatsError::DimensionMismatch { expected: pca.n, actual: n });
    }
    if p != pca.p {
        return Err(StatsError::DimensionMismatch { expected: pca.p, actual: p });
    }
    if n == 0 || p == 0 {
        return Err(StatsError::EmptyInput);
    }
    let k_comp = pca.eigenvalues.len();
    if pca.loadings.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: pca.loadings.len() });
    }
    for load_row in &pca.loadings {
        if load_row.len() != k_comp {
            return Err(StatsError::DimensionMismatch { expected: k_comp, actual: load_row.len() });
        }
    }
    let mut raw_cols = Vec::with_capacity(p);
    let mut scaled_cols = Vec::with_capacity(p);
    let mut col_sds = Vec::with_capacity(p);
    for c in 0..p {
        let mut col = Vec::with_capacity(n);
        for r in 0..n {
            col.push(data.get(r, c).unwrap_or(0.0));
        }
        let m = SummaryMoments::from_slice(&col)?;
        let sd = m.sample_sd().unwrap_or(0.0);
        let is_const = varies_only_by_rounding(&col) || !sd.is_finite() || sd <= 0.0;
        let scaled_col = if is_const {
            vec![0.0; n]
        } else if pca.standardized {
            let inv_sd = 1.0 / sd;
            col.iter().map(|&v| scale_div(v - m.mean, sd, inv_sd)).collect()
        } else {
            col.iter().map(|&v| v - m.mean).collect()
        };
        col_sds.push(if is_const {
            0.0
        } else if pca.standardized {
            1.0
        } else {
            sd
        });
        scaled_cols.push(scaled_col);
        raw_cols.push(col);
    }
    let mut scaled_data = vec![vec![0.0_f64; p]; n];
    for r in 0..n {
        for c in 0..p {
            scaled_data[r][c] = scaled_cols[c][r];
        }
    }
    let inv_nm1 = 1.0 / (n.saturating_sub(1).max(1) as f64);
    let mut cov_or_corr = vec![vec![0.0_f64; p]; p];
    for i in 0..p {
        for j in i..p {
            let val = if pca.standardized {
                let dot: f64 = scaled_cols[i].iter().zip(scaled_cols[j].iter()).map(|(&a, &b)| a * b).sum();
                dot * inv_nm1
            } else if col_sds[i] <= 0.0 || col_sds[j] <= 0.0 {
                0.0
            } else {
                covariance(&raw_cols[i], &raw_cols[j]).unwrap_or(f64::NAN)
            };
            cov_or_corr[i][j] = val;
            cov_or_corr[j][i] = val;
        }
    }
    let mut score_sds = vec![0.0_f64; k_comp];
    for (j, slot) in score_sds.iter_mut().enumerate() {
        let s_col: Vec<f64> = pca.scores.iter().map(|row| row.get(j).copied().unwrap_or(0.0)).collect();
        *slot = if s_col.len() >= 2 && !varies_only_by_rounding(&s_col) {
            SummaryMoments::from_slice(&s_col).ok().and_then(|m| m.sample_sd().ok()).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0)
        } else {
            0.0
        };
    }
    let mut variable_cos2 = vec![vec![0.0_f64; k_comp]; p];
    for i in 0..p {
        let sd_i = col_sds[i];
        for j in 0..k_comp {
            let load = pca.loadings[i][j];
            let s_j = score_sds[j];
            variable_cos2[i][j] = if sd_i > 0.0 && s_j > 0.0 {
                let ratio = s_j / sd_i;
                (load * load * ratio * ratio).clamp_or_lo(0.0, 1.0)
            } else {
                0.0
            };
        }
    }
    Ok(PcaExtraMatrices { scaled_data, cov_or_corr, variable_cos2 })
}

/// Principal Component Analysis via SVD of centered (and optionally standardized) `n x p` matrix
/// (Jolliffe 2002).
///
/// Guarantees `sum_k eigenvalue_k == trace(Cov)` (or `trace(Corr) = p` when `standardize = true`).
pub fn pca_analysis(
    data: &DenseMatrix,
    variable_labels: &[String],
    standardize: bool,
    parallel_analysis_seed: Option<u64>,
) -> Result<PcaResult, StatsError> {
    match pca_analysis_cancellable(data, variable_labels, standardize, parallel_analysis_seed, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(e)) => Err(e),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "pca_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`pca_analysis`].
pub fn pca_analysis_cancellable(
    data: &DenseMatrix,
    variable_labels: &[String],
    standardize: bool,
    parallel_analysis_seed: Option<u64>,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<PcaResult, CancellableStatsError> {
    if is_cancelled(cancelled) {
        return Err(CancellableStatsError::Cancelled);
    }
    let n = data.nrows();
    let p = data.ncols();
    if n < 3 || p < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "PCA", required: 3, actual: n }.into());
    }
    if variable_labels.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: variable_labels.len() }.into());
    }

    let mut col_sds = Vec::with_capacity(p);
    let mut scaled_cols = Vec::with_capacity(p);
    let mut max_centered = 0.0_f64;
    for c in 0..p {
        let mut col = Vec::with_capacity(n);
        for r in 0..n {
            let v = data.get(r, c).unwrap_or(f64::NAN);
            if !v.is_finite() {
                return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "pca_x", value: v }).into());
            }
            col.push(v);
        }
        let m = SummaryMoments::from_slice(&col)?;
        let sd = m.sample_sd().unwrap_or(0.0);
        let is_const = varies_only_by_rounding(&col) || !sd.is_finite() || sd <= 0.0;
        if standardize && is_const {
            return Err(StatsError::ZeroVariance { context: "standardized PCA constant column" }.into());
        }
        col_sds.push(if is_const { 0.0 } else { sd });
        let col_out: Vec<f64> = if is_const {
            vec![0.0; n]
        } else if standardize {
            let inv_sd = 1.0 / sd;
            col.into_iter().map(|v| scale_div(v - m.mean, sd, inv_sd)).collect()
        } else {
            col.into_iter().map(|v| v - m.mean).collect()
        };
        for &v in &col_out {
            max_centered = max_centered.max(v.abs());
        }
        scaled_cols.push(col_out);
    }
    if !standardize && col_sds.iter().all(|&sd| sd <= 0.0) {
        return Err(StatsError::ZeroVariance { context: "PCA covariance matrix" }.into());
    }

    // Build X_norm = (X_centered / data_scale) / sqrt(n - 1) using an exact power-of-two scale
    // so SVD never overflows at 1e160 or underflows at 1e-160.
    let (data_scale, inv_data_scale) = if standardize { (1.0, 1.0) } else { pow2_scale_for_max(max_centered) };
    let scale_n = ((n - 1) as f64).sqrt();
    let mut x_scaled_data = vec![0.0_f64; n * p];
    let mut x_norm_data = vec![0.0_f64; n * p];
    for r in 0..n {
        for c in 0..p {
            let v = scaled_cols[c][r];
            x_scaled_data[r * p + c] = v;
            x_norm_data[r * p + c] = scale_div(v, data_scale, inv_data_scale) / scale_n;
        }
    }
    let x_scaled = DenseMatrix::from_row_major(n, p, x_scaled_data)?;
    let x_norm = DenseMatrix::from_row_major(n, p, x_norm_data)?;
    let dec = svd(&x_norm)?;

    let k_comp = n.min(p);
    let s_max = dec.singular_values.iter().take(k_comp).copied().fold(0.0_f64, f64::max);
    if !s_max.is_finite() || s_max <= 0.0 {
        return Err(StatsError::ZeroVariance { context: "PCA covariance matrix" }.into());
    }
    let null_sv_tol = (n.max(p) as f64).max(16.0) * f64::EPSILON * s_max;
    let mut eigenvalues = vec![0.0_f64; k_comp];
    let mut norm_sq = vec![0.0_f64; k_comp];
    let mut is_null_comp = vec![false; k_comp];
    let sv_scaled: Vec<f64> = dec.singular_values.iter().take(k_comp).copied().collect();
    for (i, &s) in sv_scaled.iter().enumerate() {
        if !s.is_finite() || s <= null_sv_tol {
            is_null_comp[i] = true;
            continue;
        }
        let s_raw = s * data_scale;
        eigenvalues[i] = s_raw * s_raw;
        let ratio = s / s_max;
        norm_sq[i] = ratio * ratio;
    }
    let norm_total: f64 = norm_sq.iter().sum();
    if !norm_total.is_finite() || norm_total <= 0.0 {
        return Err(StatsError::ZeroVariance { context: "PCA covariance matrix" }.into());
    }
    let variance_proportion: Vec<f64> = norm_sq.iter().map(|&nsq| nsq / norm_total).collect();
    let mut cumulative_proportion = Vec::with_capacity(k_comp);
    let mut run = 0.0_f64;
    for &vp in &variance_proportion {
        run += vp;
        cumulative_proportion.push(run.min(1.0));
    }

    let kaiser_components = if standardize {
        eigenvalues.iter().filter(|&&ev| ev > 1.0).count()
    } else {
        let norm_kaiser_thresh = norm_total / (p as f64);
        norm_sq.iter().filter(|&&nsq| nsq > norm_kaiser_thresh).count()
    };

    // Loadings V (p x k_comp) with deterministic sign convention (Jolliffe 2002): orient each
    // component j so its largest-magnitude loading (breaking near-ties within relative 1e-12 by
    // smallest variable index) is non-negative, then compute Scores = X_scaled * V.
    let mut loadings = vec![vec![0.0_f64; k_comp]; p];
    let mut contributions = vec![vec![0.0_f64; k_comp]; p];
    for j in 0..k_comp {
        let mut max_abs = 0.0_f64;
        for i in 0..p {
            max_abs = max_abs.max(dec.v.get(i, j).unwrap_or(0.0).abs());
        }
        let mut sign = 1.0_f64;
        if max_abs > 0.0 {
            let tie_thresh = max_abs * (1.0 - 1e-12);
            for i in 0..p {
                let vij = dec.v.get(i, j).unwrap_or(0.0);
                if vij.abs() >= tie_thresh {
                    if vij < 0.0 {
                        sign = -1.0;
                    }
                    break;
                }
            }
        }
        for i in 0..p {
            let v_ij = sign * dec.v.get(i, j).unwrap_or(0.0);
            loadings[i][j] = v_ij;
            contributions[i][j] = 100.0 * v_ij * v_ij;
        }
    }
    let mut scores = vec![vec![0.0_f64; k_comp]; n];
    for (r, row_scores) in scores.iter_mut().enumerate() {
        for (j, slot) in row_scores.iter_mut().enumerate() {
            if is_null_comp[j] {
                continue;
            }
            let mut acc = 0.0_f64;
            for (c, load_row) in loadings.iter().enumerate() {
                acc += x_scaled.get(r, c).unwrap_or(0.0) * load_row[j];
            }
            *slot = acc;
        }
    }

    let (pa_thresholds, pa_count) = if let Some(seed) = parallel_analysis_seed {
        let (thresh, thresh_scaled, pa_sd_scale) = horn_parallel_analysis(n, p, k_comp, standardize, &col_sds, seed, cancelled)?;
        let scale_ratio = if pa_sd_scale > 0.0 { data_scale / pa_sd_scale } else { 1.0 };
        let cnt = sv_scaled
            .iter()
            .zip(thresh_scaled.iter())
            .take_while(|&(&s, &th_s)| {
                let s_rel = s * scale_ratio;
                s_rel * s_rel > th_s
            })
            .count();
        (Some(thresh), Some(cnt))
    } else {
        (None, None)
    };

    Ok(PcaResult {
        n,
        p,
        standardized: standardize,
        variable_labels: variable_labels.to_vec(),
        eigenvalues,
        variance_proportion,
        cumulative_proportion,
        kaiser_components,
        parallel_analysis_thresholds: pa_thresholds,
        parallel_analysis_components: pa_count,
        loadings,
        scores,
        variable_contributions_pct: contributions,
    })
}

fn gram_eigenvalues_desc(cols_flat: &[f64], n: usize, p: usize, k_comp: usize, gram_buf: &mut [f64]) -> Result<Vec<f64>, StatsError> {
    if n >= p {
        for a in 0..p {
            let ca = &cols_flat[a * n..(a + 1) * n];
            for b in a..p {
                let cb = &cols_flat[b * n..(b + 1) * n];
                let dot: f64 = ca.iter().zip(cb.iter()).map(|(&x, &y)| x * y).sum();
                gram_buf[a * p + b] = dot;
                gram_buf[b * p + a] = dot;
            }
        }
    } else {
        gram_buf.fill(0.0);
        for c in 0..p {
            let col_c = &cols_flat[c * n..(c + 1) * n];
            for r1 in 0..n {
                let v1 = col_c[r1];
                for r2 in r1..n {
                    gram_buf[r1 * n + r2] += v1 * col_c[r2];
                }
            }
        }
        for r1 in 0..n {
            for r2 in 0..r1 {
                gram_buf[r1 * n + r2] = gram_buf[r2 * n + r1];
            }
        }
    }
    let g_mat = DenseMatrix::from_fn(k_comp, k_comp, |r, c| gram_buf[r * k_comp + c])?;
    let eig = sym_eigen(&g_mat)?;
    let mut vals: Vec<f64> = eig.eigenvalues.iter().map(|&v| v.max(0.0)).collect();
    vals.sort_unstable_by(|a, b| b.total_cmp(a));
    Ok(vals)
}

/// Horn (1965, *Psychometrika* 30:179-185) parallel analysis with Glorfeld (1995) 95th-percentile
/// threshold: simulate independent Gaussian columns matched to the empirical variance scale
/// (standardized to unit variance when `standardize = true`; centered and scaled by each observed
/// variable's sample SD `col_sds[c]` when `standardize = false`).
fn horn_parallel_analysis(
    n: usize,
    p: usize,
    k_comp: usize,
    standardize: bool,
    col_sds: &[f64],
    seed: u64,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(Vec<f64>, Vec<f64>, f64), CancellableStatsError> {
    let n_iter = 40_usize;
    let mut rng = DeterministicRng::from_seed(seed);
    let mut sim_eigs_scaled = vec![Vec::with_capacity(n_iter); k_comp];
    let scale_n = ((n - 1) as f64).sqrt();

    let (sd_scale, use_gram) = if standardize {
        (1.0_f64, true)
    } else {
        let mut max_sd = 0.0_f64;
        let mut min_pos_sd = f64::INFINITY;
        for &sd in col_sds.iter().take(p) {
            if sd.is_finite() && sd > 0.0 {
                max_sd = max_sd.max(sd);
                min_pos_sd = min_pos_sd.min(sd);
            }
        }
        if max_sd <= 0.0 {
            return Ok((vec![0.0; k_comp], vec![0.0; k_comp], 1.0));
        }
        (max_sd, min_pos_sd / max_sd >= 1e-4)
    };

    let mut col = vec![0.0_f64; n];
    let mut cols_flat = vec![0.0_f64; if use_gram { p * n } else { 0 }];
    let mut gram_buf = vec![0.0_f64; if use_gram { k_comp * k_comp } else { 0 }];
    let mut mat_data = vec![0.0_f64; if use_gram { 0 } else { n * p }];

    for _ in 0..n_iter {
        if is_cancelled(cancelled) {
            return Err(CancellableStatsError::Cancelled);
        }
        for c in 0..p {
            for slot in &mut col {
                *slot = rng.standard_normal();
            }
            if let Ok(m) = SummaryMoments::from_slice(&col) {
                if standardize {
                    let sd = m.sample_sd().unwrap_or(1.0).max(1e-12);
                    for v in &mut col {
                        *v = (*v - m.mean) / sd;
                    }
                } else {
                    let target_sd = col_sds.get(c).copied().unwrap_or(0.0).max(0.0);
                    let factor = target_sd / sd_scale;
                    for v in &mut col {
                        *v = (*v - m.mean) * factor;
                    }
                }
            }
            if use_gram {
                let dst = &mut cols_flat[c * n..(c + 1) * n];
                for (d, &val) in dst.iter_mut().zip(col.iter()) {
                    *d = val / scale_n;
                }
            } else {
                for (r, &val) in col.iter().enumerate() {
                    mat_data[r * p + c] = val / scale_n;
                }
            }
        }
        if use_gram {
            let vals = gram_eigenvalues_desc(&cols_flat, n, p, k_comp, &mut gram_buf)?;
            for (j, &ev) in vals.iter().take(k_comp).enumerate() {
                sim_eigs_scaled[j].push(ev);
            }
        } else {
            let m = DenseMatrix::from_fn(n, p, |r, c| mat_data[r * p + c])?;
            let dec = svd(&m)?;
            for (j, &s) in dec.singular_values.iter().take(k_comp).enumerate() {
                sim_eigs_scaled[j].push(s * s);
            }
        }
    }
    let fallback = if standardize { 1.0 } else { 0.0 };
    let mut out_raw = Vec::with_capacity(k_comp);
    let mut out_scaled = Vec::with_capacity(k_comp);
    for mut v in sim_eigs_scaled {
        v.sort_unstable_by(f64::total_cmp);
        let q_s = quantile_sorted(&v, 0.95).unwrap_or(fallback);
        out_scaled.push(q_s);
        out_raw.push((q_s * sd_scale) * sd_scale);
    }
    Ok((out_raw, out_scaled, sd_scale))
}

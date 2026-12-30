//! General factorial (two-way, three-way, and *N*-way) fixed-effects ANOVA engine with Type I and
//! Type III sums of squares.
//!
//! References:
//! - Searle, S. R. (1987). *Linear Models for Unbalanced Data*. Wiley.
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall.

use curvebook_doc::SumOfSquaresType;
use curvebook_math::SafeClamp;
use curvebook_math::dist::f_sf;
use curvebook_math::linalg::matrix::MAX_MATRIX_ELEMENTS;
use curvebook_math::linalg::{DenseMatrix, solve_linear_least_squares, sym_eigen};
use curvebook_math::sum::SummaryMoments;

use crate::effect_sizes::{clamp_ss_roundoff, constant_response, partial_eta_squared};
use crate::reml::symmetrize_dense;
use crate::results::{FactorialAnovaResult, FactorialAnovaTerm};
use curvebook_stats_core::common::validate_finite_slice;
use curvebook_stats_core::error::StatsError;

/// Maximum number of design-matrix columns permitted in a factorial / REML effect-coded design.
pub(crate) const MAX_FACTORIAL_DESIGN_COLS: usize = 4_096;
/// Maximum number of model terms (main effects + interactions) permitted in a factorial design.
pub(crate) const MAX_FACTORIAL_TERMS: usize = 4_096;

/// Allocate a zero-initialized dense row-major buffer after checking `rows * cols <= MAX_MATRIX_ELEMENTS`.
pub(crate) fn checked_dense_vec(rows: usize, cols: usize) -> Result<Vec<f64>, StatsError> {
    let Some(len) = rows.checked_mul(cols) else {
        return Err(StatsError::Math(curvebook_math::MathError::InvalidParameter { name: "matrix_elements", value: f64::INFINITY }));
    };
    if len > MAX_MATRIX_ELEMENTS {
        return Err(StatsError::Math(curvebook_math::MathError::InvalidParameter { name: "matrix_elements", value: len as f64 }));
    }
    Ok(vec![0.0_f64; len])
}

/// Pre-flight check on factorial interaction subset count, total design column count, and total
/// matrix element count (`n_obs * total_cols <= MAX_MATRIX_ELEMENTS`) using elementary symmetric
/// polynomial DP with checked arithmetic before enumerating any factor combinations.
pub(crate) fn plan_factorial_design_subsets(
    n_obs: usize,
    factor_level_counts: &[usize],
    max_interaction_order: usize,
) -> Result<(Vec<Vec<usize>>, usize), StatsError> {
    let n_factors = factor_level_counts.len();
    if n_factors == 0 {
        return Ok((Vec::new(), 1));
    }
    let order_cap = max_interaction_order.clamp_or_lo(1, n_factors);
    // DP over elementary symmetric polynomials:
    // term_dp[k] = C(seen, k), col_dp[k] = sum_{|S|=k} prod_{f in S} (levels_f - 1).
    let mut term_dp = vec![0_usize; order_cap + 1];
    let mut col_dp = vec![0_usize; order_cap + 1];
    term_dp[0] = 1;
    col_dp[0] = 1;
    for &n_lvl in factor_level_counts {
        let df_f = n_lvl.saturating_sub(1);
        for k in (1..=order_cap).rev() {
            let next_terms =
                term_dp[k].checked_add(term_dp[k - 1]).ok_or(StatsError::InvalidParameter { name: "factorial_terms", value: f64::INFINITY })?;
            if next_terms > MAX_FACTORIAL_TERMS {
                return Err(StatsError::InvalidParameter { name: "factorial_terms", value: next_terms as f64 });
            }
            term_dp[k] = next_terms;
            let add_cols =
                col_dp[k - 1].checked_mul(df_f).ok_or(StatsError::InvalidParameter { name: "factorial_design_columns", value: f64::INFINITY })?;
            let next_cols =
                col_dp[k].checked_add(add_cols).ok_or(StatsError::InvalidParameter { name: "factorial_design_columns", value: f64::INFINITY })?;
            if next_cols > MAX_FACTORIAL_DESIGN_COLS {
                return Err(StatsError::InvalidParameter { name: "factorial_design_columns", value: next_cols as f64 });
            }
            col_dp[k] = next_cols;
        }
    }
    let mut total_terms = 0_usize;
    let mut total_cols = 1_usize; // intercept column
    for k in 1..=order_cap {
        total_terms = total_terms.checked_add(term_dp[k]).ok_or(StatsError::InvalidParameter { name: "factorial_terms", value: f64::INFINITY })?;
        total_cols =
            total_cols.checked_add(col_dp[k]).ok_or(StatsError::InvalidParameter { name: "factorial_design_columns", value: f64::INFINITY })?;
    }
    if total_terms > MAX_FACTORIAL_TERMS {
        return Err(StatsError::InvalidParameter { name: "factorial_terms", value: total_terms as f64 });
    }
    if total_cols > MAX_FACTORIAL_DESIGN_COLS {
        return Err(StatsError::InvalidParameter { name: "factorial_design_columns", value: total_cols as f64 });
    }
    let total_elems = n_obs
        .checked_mul(total_cols)
        .ok_or(StatsError::Math(curvebook_math::MathError::InvalidParameter { name: "matrix_elements", value: f64::INFINITY }))?;
    if total_elems > MAX_MATRIX_ELEMENTS {
        return Err(StatsError::Math(curvebook_math::MathError::InvalidParameter { name: "matrix_elements", value: total_elems as f64 }));
    }
    let mut subsets: Vec<Vec<usize>> = Vec::with_capacity(total_terms);
    for ord in 1..=order_cap {
        collect_index_combinations(n_factors, ord, 0, &mut Vec::new(), &mut subsets);
    }
    Ok((subsets, total_cols))
}

/// Check the size of a design holding exactly `subsets`, before its columns are built.
///
/// Returns the terms and the column count including the intercept.
pub(crate) fn plan_explicit_design_subsets(
    n_obs: usize,
    level_counts: &[usize],
    subsets: Vec<Vec<usize>>,
) -> Result<(Vec<Vec<usize>>, usize), StatsError> {
    if subsets.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let mut total_cols = 1_usize;
    for sub in &subsets {
        let mut sub_cols = 1_usize;
        for &f in sub {
            let n_lvl = *level_counts.get(f).ok_or(StatsError::MissingColumn { index: f })?;
            sub_cols = sub_cols
                .checked_mul(n_lvl.saturating_sub(1))
                .ok_or(StatsError::InvalidParameter { name: "factorial_design_columns", value: f64::INFINITY })?;
        }
        total_cols =
            total_cols.checked_add(sub_cols).ok_or(StatsError::InvalidParameter { name: "factorial_design_columns", value: f64::INFINITY })?;
        if total_cols > MAX_FACTORIAL_DESIGN_COLS {
            return Err(StatsError::InvalidParameter { name: "factorial_design_columns", value: total_cols as f64 });
        }
    }
    let total_elems = n_obs
        .checked_mul(total_cols)
        .ok_or(StatsError::Math(curvebook_math::MathError::InvalidParameter { name: "matrix_elements", value: f64::INFINITY }))?;
    if total_elems > MAX_MATRIX_ELEMENTS {
        return Err(StatsError::Math(curvebook_math::MathError::InvalidParameter { name: "matrix_elements", value: total_elems as f64 }));
    }
    Ok((subsets, total_cols))
}

/// Factor definition and active observations for general factorial ANOVA (`N >= 1` factors).
#[derive(Debug, Clone)]
pub struct FactorialObservations {
    /// Ordered names of the `N` experimental factors (`len == N`).
    pub factor_names: Vec<String>,
    /// Ordered distinct level labels per factor (`factor_levels[f][level_idx]`).
    pub factor_levels: Vec<Vec<String>>,
    /// Per observation: `(level_indices_per_factor, y)`.
    pub rows: Vec<(Vec<usize>, f64)>,
}

#[derive(Debug, Clone)]
pub(crate) struct TermSpec {
    pub(crate) name: String,
    pub(crate) col_start: usize,
    pub(crate) col_count: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct CellSampleStats {
    pub(crate) count: usize,
    pub(crate) sd_unbiased: f64,
}

#[derive(Debug, Clone)]
pub(crate) struct OlsPostHocModel {
    pub(crate) factor_levels: Vec<Vec<String>>,
    pub(crate) factor_basis: Vec<Vec<Vec<f64>>>,
    pub(crate) subsets: Vec<Vec<usize>>,
    pub(crate) total_cols: usize,
    pub(crate) beta: Vec<f64>,
    pub(crate) cov_unscaled: DenseMatrix,
    pub(crate) row_proj: DenseMatrix,
    pub(crate) sd_resid: f64,
    pub(crate) df_resid: f64,
    pub(crate) cell_stats: std::collections::BTreeMap<Vec<usize>, CellSampleStats>,
}

pub(crate) fn build_xtx_pinv_and_proj(x: &DenseMatrix) -> Result<(DenseMatrix, DenseMatrix), StatsError> {
    let p = x.ncols();
    let xtx = symmetrize_dense(&x.transpose().matmul(x)?)?;
    let eig = sym_eigen(&xtx)?;
    let max_ev = eig.eigenvalues.iter().copied().fold(0.0_f64, f64::max);
    let tol = max_ev.max(1.0) * (p.max(1) as f64) * 1e-11;
    let mut pinv = checked_dense_vec(p, p)?;
    let mut proj = checked_dense_vec(p, p)?;
    for (k, &ev) in eig.eigenvalues.iter().enumerate() {
        if ev <= tol {
            continue;
        }
        let inv_ev = 1.0 / ev;
        for i in 0..p {
            let qi = eig.eigenvectors.get(i, k).unwrap_or(0.0);
            for j in i..p {
                let qj = eig.eigenvectors.get(j, k).unwrap_or(0.0);
                let dp = qi * qj;
                let di = dp * inv_ev;
                proj[i * p + j] += dp;
                pinv[i * p + j] += di;
                if i != j {
                    proj[j * p + i] += dp;
                    pinv[j * p + i] += di;
                }
            }
        }
    }
    Ok((DenseMatrix::from_row_major(p, p, pinv)?, DenseMatrix::from_row_major(p, p, proj)?))
}

pub(crate) fn build_cell_stats_map(rows: &[(Vec<usize>, f64)]) -> Result<std::collections::BTreeMap<Vec<usize>, CellSampleStats>, StatsError> {
    let mut grouped: std::collections::BTreeMap<Vec<usize>, Vec<f64>> = std::collections::BTreeMap::new();
    for (lvls, y) in rows {
        grouped.entry(lvls.clone()).or_default().push(*y);
    }
    let mut out = std::collections::BTreeMap::new();
    for (cell, vals) in grouped {
        let count = vals.len();
        let m = SummaryMoments::from_slice(&vals)?;
        let sd_unbiased = if count >= 2 { m.sample_sd()? } else { 0.0 };
        out.insert(cell, CellSampleStats { count, sd_unbiased });
    }
    Ok(out)
}

/// Fit Type I (sequential) or Type III (partial, sum/effect-coded) general `N`-way factorial ANOVA
/// via `curvebook_math::linalg::solve_linear_least_squares`.
///
/// Sums of squares come from full-vs-reduced model comparisons (Maxwell & Delaney, 2004, ch. 7;
/// Searle, 1987). Type I: sequential RSS reductions in term order. Type III: RSS increase from
/// dropping each term's sum-to-zero-coded columns from the full model. With no empty cells this
/// matches the usual Type III hypotheses on unweighted marginal means. With empty cells it tests
/// whatever estimable function remains, which is not the Type IV construction.
pub fn fit_factorial_anova(
    data: &FactorialObservations,
    max_interaction_order: usize,
    ss_type: SumOfSquaresType,
) -> Result<FactorialAnovaResult, StatsError> {
    let (res, _) = fit_factorial_anova_with_model(data, max_interaction_order, ss_type)?;
    Ok(res)
}

pub(crate) fn fit_factorial_anova_with_model(
    data: &FactorialObservations,
    max_interaction_order: usize,
    ss_type: SumOfSquaresType,
) -> Result<(FactorialAnovaResult, OlsPostHocModel), StatsError> {
    fit_factorial_anova_with_model_and_subsets(data, max_interaction_order, None, ss_type)
}

pub(crate) fn fit_factorial_anova_with_model_and_subsets(
    data: &FactorialObservations,
    max_interaction_order: usize,
    explicit_subsets: Option<Vec<Vec<usize>>>,
    ss_type: SumOfSquaresType,
) -> Result<(FactorialAnovaResult, OlsPostHocModel), StatsError> {
    let n_obs = data.rows.len();
    let n_factors = data.factor_names.len();
    if n_obs < 3 || n_factors == 0 {
        return Err(StatsError::InsufficientSampleSize { context: "factorial ANOVA observations", required: 3, actual: n_obs });
    }
    if data.factor_levels.len() != n_factors {
        return Err(StatsError::DimensionMismatch { expected: n_factors, actual: data.factor_levels.len() });
    }
    for (lvls, _) in &data.rows {
        if lvls.len() != n_factors {
            return Err(StatsError::DimensionMismatch { expected: n_factors, actual: lvls.len() });
        }
        for (f_idx, &lvl) in lvls.iter().enumerate() {
            if lvl >= data.factor_levels[f_idx].len() {
                return Err(StatsError::InvalidParameter { name: "factor_level_index", value: lvl as f64 });
            }
        }
    }
    let y: Vec<f64> = data.rows.iter().map(|(_, yv)| *yv).collect();
    validate_finite_slice(&y)?;
    let y_moments = SummaryMoments::from_slice(&y)?;

    // Pre-check interaction term/column/element bounds before expanding factor combinations.
    let level_counts: Vec<usize> = data.factor_levels.iter().map(Vec::len).collect();
    let (subsets, expected_cols) = match explicit_subsets {
        Some(custom_subsets) => plan_explicit_design_subsets(n_obs, &level_counts, custom_subsets)?,
        None => plan_factorial_design_subsets(n_obs, &level_counts, max_interaction_order)?,
    };

    // Build sum-to-zero effect coding (+1 / -1) for each factor (needed for valid Type III partial SS!).
    let factor_basis: Vec<Vec<Vec<f64>>> = data.factor_levels.iter().map(|levels| sum_contrast_vectors(levels.len())).collect();

    let mut cols: Vec<Vec<f64>> = Vec::with_capacity(expected_cols);
    cols.push(vec![1.0_f64; n_obs]); // column 0 = intercept
    let mut terms = Vec::with_capacity(subsets.len());

    for sub in &subsets {
        let col_start = cols.len();
        let prod_cols = kronecker_term_columns(&data.rows, &factor_basis, sub);
        let col_count = prod_cols.len();
        cols.extend(prod_cols);
        let name = sub.iter().map(|&idx| data.factor_names[idx].as_str()).collect::<Vec<_>>().join(" × ");
        terms.push(TermSpec { name, col_start, col_count });
    }

    let total_cols = cols.len();
    let full_x = columns_to_matrix(&cols, n_obs)?;
    // A response that varies only by rounding is fitted as exactly zero around its value, so every
    // sum of squares is 0 and every F is 0 instead of a ratio of rounding errors.
    let constant = constant_response(&y);
    let (y_scale, y_m2) = if constant.is_some() { (1.0, 0.0) } else { y_moments.scaled_m2() };
    let y_mean = constant.unwrap_or(y_moments.mean);
    let rescale_y = y_scale != 1.0 || y_m2 == 0.0 || y_mean.abs() > 1e3 * y_scale;
    let y_work: Vec<f64> = if constant.is_some() {
        vec![0.0; n_obs]
    } else if rescale_y {
        y.iter().map(|&v| (v - y_mean) / y_scale).collect()
    } else {
        y
    };
    let scaled_max_abs = y_work.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    let (full_sol, _) = solve_linear_least_squares(&full_x, &y_work)?;
    let ss_resid_s = clamp_ss_roundoff(full_sol.rss, scaled_max_abs, n_obs);
    let df_resid = full_sol.df_residual as f64;
    if df_resid <= 0.0 {
        return Err(StatsError::InsufficientSampleSize { context: "factorial ANOVA design df", required: total_cols + 1, actual: n_obs });
    }
    let ms_resid_s = ss_resid_s / df_resid;
    let ss_total_s = y_m2.max(ss_resid_s);

    let unbalanced = is_design_unbalanced(&data.rows, &data.factor_levels);
    let mut out_terms = Vec::with_capacity(terms.len());

    match ss_type {
        SumOfSquaresType::TypeIII => {
            for t in &terms {
                let mut dropped_cols = Vec::with_capacity(total_cols - t.col_count);
                for (c_idx, col) in cols.iter().enumerate() {
                    if c_idx < t.col_start || c_idx >= t.col_start + t.col_count {
                        dropped_cols.push(col.clone());
                    }
                }
                let red_x = columns_to_matrix(&dropped_cols, n_obs)?;
                let (red_sol, _) = solve_linear_least_squares(&red_x, &y_work)?;
                let ss_t_s = clamp_ss_roundoff((red_sol.rss - ss_resid_s).max(0.0), scaled_max_abs, n_obs);
                let df_t = full_sol.rank.saturating_sub(red_sol.rank) as f64;
                out_terms.push(build_factorial_term_scaled(&t.name, ss_t_s, df_t, ms_resid_s, ss_resid_s, ss_total_s, y_scale)?);
            }
        }
        SumOfSquaresType::TypeI => {
            let mut prev_cols = vec![cols[0].clone()];
            let mut prev_rss = y_m2;
            let mut prev_rank = 1_usize;
            for t in &terms {
                prev_cols.extend_from_slice(&cols[t.col_start..(t.col_start + t.col_count)]);
                let seq_x = columns_to_matrix(&prev_cols, n_obs)?;
                let (seq_sol, _) = solve_linear_least_squares(&seq_x, &y_work)?;
                let ss_t_s = clamp_ss_roundoff((prev_rss - seq_sol.rss).max(0.0), scaled_max_abs, n_obs);
                let df_t = seq_sol.rank.saturating_sub(prev_rank) as f64;
                prev_rss = seq_sol.rss;
                prev_rank = seq_sol.rank;
                out_terms.push(build_factorial_term_scaled(&t.name, ss_t_s, df_t, ms_resid_s, ss_resid_s, ss_total_s, y_scale)?);
            }
        }
    }

    let ss_resid = (ss_resid_s * y_scale) * y_scale;
    let ms_resid = (ms_resid_s * y_scale) * y_scale;
    let ss_total = (ss_total_s * y_scale) * y_scale;
    let sd_resid = y_scale * ms_resid_s.sqrt();
    let mut beta = full_sol.coefficients;
    if rescale_y {
        for b in &mut beta {
            *b *= y_scale;
        }
        if let Some(b0) = beta.first_mut() {
            *b0 += y_mean;
        }
    }

    let mut res = FactorialAnovaResult {
        terms: out_terms,
        ss_residual: ss_resid,
        df_residual: df_resid,
        ms_residual: ms_resid,
        error_strata: Vec::new(),
        ss_total,
        df_total: (n_obs - 1) as f64,
        total_n: n_obs,
        unbalanced,
        ss_type,
    };
    finalize_term_p_values(&mut res)?;
    let (cov_unscaled, row_proj) = build_xtx_pinv_and_proj(&full_x)?;
    let mut cell_stats = build_cell_stats_map(&data.rows)?;
    if constant.is_some() {
        cell_stats.values_mut().for_each(|cell| cell.sd_unbiased = 0.0);
    }
    let model = OlsPostHocModel {
        factor_levels: data.factor_levels.clone(),
        factor_basis,
        subsets,
        total_cols,
        beta,
        cov_unscaled,
        row_proj,
        sd_resid,
        df_resid,
        cell_stats,
    };
    Ok((res, model))
}

fn build_factorial_term_scaled(
    name: &str,
    ss_s: f64,
    df: f64,
    ms_resid_s: f64,
    ss_resid_s: f64,
    ss_total_s: f64,
    scale: f64,
) -> Result<FactorialAnovaTerm, StatsError> {
    if df <= 0.0 {
        return Ok(FactorialAnovaTerm {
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
        });
    }
    let ms_s = ss_s / df;
    let f_val = if ms_resid_s > 0.0 {
        ms_s / ms_resid_s
    } else if ms_s > 0.0 {
        f64::INFINITY
    } else {
        0.0
    };
    Ok(FactorialAnovaTerm {
        name: name.to_owned(),
        ss: (ss_s * scale) * scale,
        df,
        ms: (ms_s * scale) * scale,
        f_statistic: Some(f_val),
        p_value: None,
        den_df: None,
        partial_eta_squared: partial_eta_squared(ss_s, ss_resid_s, ss_total_s),
        partial_eta_squared_ci: None,
        eta_squared: (ss_total_s > 0.0).then_some(ss_s / ss_total_s),
    })
}

pub(crate) fn finalize_term_p_values(res: &mut FactorialAnovaResult) -> Result<(), StatsError> {
    for t in &mut res.terms {
        if t.df > 0.0
            && let Some(f_val) = t.f_statistic
        {
            t.p_value = Some(f_sf(f_val, t.df, res.df_residual.max(1.0))?);
        }
    }
    Ok(())
}

pub(crate) fn collect_index_combinations(n: usize, k: usize, start: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    if cur.len() == k {
        out.push(cur.clone());
        return;
    }
    for i in start..n {
        cur.push(i);
        collect_index_combinations(n, k, i + 1, cur, out);
        cur.pop();
    }
}

pub(crate) fn sum_contrast_vectors(n_levels: usize) -> Vec<Vec<f64>> {
    if n_levels <= 1 {
        return Vec::new();
    }
    let m = n_levels - 1;
    let mut basis = vec![vec![0.0_f64; m]; n_levels];
    for (lvl, row) in basis.iter_mut().enumerate().take(m) {
        row[lvl] = 1.0;
    }
    basis[n_levels - 1].fill(-1.0);
    basis
}

pub(crate) fn kronecker_term_columns(rows: &[(Vec<usize>, f64)], factor_basis: &[Vec<Vec<f64>>], sub_factors: &[usize]) -> Vec<Vec<f64>> {
    let mut prod = vec![vec![1.0_f64; rows.len()]];
    for &f_idx in sub_factors {
        let Some(f_rows) = factor_basis.get(f_idx) else {
            return Vec::new();
        };
        let n_cols_f = f_rows.first().map_or(0, Vec::len);
        if n_cols_f == 0 {
            return Vec::new();
        }
        let mut next = Vec::with_capacity(prod.len() * n_cols_f);
        for prev in &prod {
            next.extend((0..n_cols_f).map(|c_f| {
                rows.iter()
                    .enumerate()
                    .map(|(r_idx, (lvls, _))| {
                        let coeff = lvls.get(f_idx).and_then(|&lvl| f_rows.get(lvl)).and_then(|row| row.get(c_f)).copied().unwrap_or(0.0);
                        prev[r_idx] * coeff
                    })
                    .collect()
            }));
        }
        prod = next;
    }
    prod
}

pub(crate) fn columns_to_matrix(cols: &[Vec<f64>], n_rows: usize) -> Result<DenseMatrix, StatsError> {
    let n_cols = cols.len();
    let mut data = checked_dense_vec(n_rows, n_cols)?;
    for (c, col) in cols.iter().enumerate() {
        for (r, &v) in col.iter().enumerate() {
            data[r * n_cols + c] = v;
        }
    }
    Ok(DenseMatrix::from_row_major(n_rows, n_cols, data)?)
}

pub(crate) fn is_design_unbalanced(rows: &[(Vec<usize>, f64)], levels: &[Vec<String>]) -> bool {
    if levels.is_empty() {
        return false;
    }
    let mut counts: std::collections::BTreeMap<Vec<usize>, usize> = std::collections::BTreeMap::new();
    for (lvls, _) in rows {
        *counts.entry(lvls.clone()).or_insert(0) += 1;
    }
    let Some(expected_cells) = levels.iter().try_fold(1_usize, |acc, v| acc.checked_mul(v.len().max(1))) else {
        return true;
    };
    if counts.len() < expected_cells {
        return true;
    }
    let first = counts.values().next().copied().unwrap_or(0);
    counts.values().any(|&c| c != first)
}

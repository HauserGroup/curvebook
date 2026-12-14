//! Multiple linear regression (OLS with QR/SVD least squares, VIF, leverage, Cook's distance,
//! and Durbin–Watson autocorrelation).
//!
//! References:
//! - Golub, G. (1965). *Numerische Mathematik*, 7(3), 206-216. `doi:10.1007/bf01436075`.
//! - Björck, Å. (1967). *BIT*, 7(4), 257-278. `doi:10.1007/bf01939321`.

use curvebook_math::dist::{f_sf, student_t_two_sided_isf};
use curvebook_math::linalg::{DenseMatrix, solve_linear_least_squares};
use curvebook_math::sum::{NeumaierSum, SummaryMoments};
use curvebook_math::{ConfidenceLevel, SafeClamp};

use super::MultipleLinearResult;
use crate::common::validate_finite_slice;
use crate::error::StatsError;
use crate::glm_ext::{LinearTermsContext, LinearTermsData, build_linear_terms, compute_vifs};

// ============================================================================
// Multiple Linear Regression (OLS via QR/SVD)
// ============================================================================

fn compute_ols_residuals_and_dw(x: &DenseMatrix, y: &[f64], coefficients: &[f64]) -> (Vec<f64>, Vec<f64>, f64, f64) {
    let n = y.len();
    let mut fitted = Vec::with_capacity(n);
    let mut residuals = Vec::with_capacity(n);
    let mut dw_den_acc = NeumaierSum::new();
    let mut max_term_scale = 0.0_f64;
    for (r, &yr) in y.iter().enumerate() {
        max_term_scale = max_term_scale.max(yr.abs());
        let mut main = NeumaierSum::new();
        let mut err = NeumaierSum::new();
        main.add(yr);
        for (c, &b) in coefficients.iter().enumerate() {
            let xrc = x.get(r, c).unwrap_or(0.0);
            let neg_x = -xrc;
            let prod = neg_x * b;
            max_term_scale = max_term_scale.max(prod.abs());
            main.add(prod);
            err.add(neg_x.mul_add(b, -prod));
        }
        let res_r = main.total() + err.total();
        fitted.push(yr - res_r);
        residuals.push(res_r);
        dw_den_acc.add(res_r * res_r);
    }

    // Durbin & Watson (1950, Biometrika 37:409-428) autocorrelation statistic evaluated on the
    // self-consistent Dot2 residual vector, returning 2.0 on exact fits at the machine noise floor.
    let mut dw_num_acc = NeumaierSum::new();
    for i in 1..n {
        let d = residuals[i] - residuals[i - 1];
        dw_num_acc.add(d * d);
    }
    let dw_num = dw_num_acc.total().max(0.0);
    let dw_den = dw_den_acc.total().max(0.0);
    let exact_fit_floor = (n as f64) * (64.0 * f64::EPSILON * max_term_scale).powi(2);
    let durbin_watson = if dw_den > exact_fit_floor { (dw_num / dw_den).clamp_or_lo(0.0, 4.0) } else { 2.0 };
    (fitted, residuals, durbin_watson, exact_fit_floor)
}

/// Fit Ordinary Least Squares multiple linear regression on design matrix `x` (`n x p`,
/// where column `0` is `1.0` if `has_intercept == true`) and response vector `y`.
///
/// Uses `curvebook_math::linalg::solve_linear_least_squares` (column-equilibrated pivoted QR with
/// Bjorck mixed-precision refinement and SVD fallback) for full precision on stiff/collinear
/// benchmarks (`Wampler1..5`, `Filip`, `Longley`, `NoInt1`, `NoInt2`). Householder QR least squares
/// follows Golub (1965); the refinement is Björck (1967).
pub fn multiple_linear_regression(
    x: &DenseMatrix,
    y: &[f64],
    term_names: &[String],
    has_intercept: bool,
    compute_vif: bool,
    confidence: ConfidenceLevel,
) -> Result<MultipleLinearResult, StatsError> {
    let n = x.nrows();
    let p = x.ncols();
    if y.len() != n || term_names.len() != p {
        return Err(StatsError::Math(curvebook_math::MathError::DimensionMismatch { expected: n, actual: y.len() }));
    }
    if p == 0 || n <= p {
        return Err(StatsError::InsufficientSampleSize { context: "multiple linear regression", required: p + 1, actual: n });
    }
    validate_finite_slice(y)?;

    let (sol, cov_unscaled) = solve_linear_least_squares(x, y)?;
    let rank = sol.rank;
    let df_resid = n.saturating_sub(rank);
    if df_resid == 0 {
        return Err(StatsError::InsufficientSampleSize { context: "linear regression residual df", required: rank + 1, actual: n });
    }
    let df_resid_f = df_resid as f64;
    let rss = sol.rss.max(0.0);
    let mse = rss / df_resid_f;
    let residual_sd = mse.sqrt();

    let ym = SummaryMoments::from_slice(y)?;
    let ss_total = if has_intercept {
        ym.css
    } else {
        let mut s2 = NeumaierSum::new();
        for &yi in y {
            s2.add(yi * yi);
        }
        s2.total()
    };
    let ss_reg = (ss_total - rss).max(0.0);
    let df_model_f = if has_intercept { rank.saturating_sub(1) as f64 } else { rank as f64 };
    let r_squared = if ss_total > 0.0 { (1.0 - rss / ss_total).clamp_or_lo(0.0, 1.0) } else { 0.0 };
    let adj_r2 = if ss_total > 0.0 && n > rank {
        let denom_df = if has_intercept { (n - 1) as f64 } else { n as f64 };
        let ms_tot = if denom_df > 0.0 { ss_total / denom_df } else { 0.0 };
        if ms_tot > 0.0 { 1.0 - (rss / df_resid_f) / ms_tot } else { r_squared }
    } else {
        r_squared
    };

    let (f_stat, f_p_val) = if df_model_f > 0.0 && mse > 0.0 {
        let f = (ss_reg / df_model_f) / mse;
        (f, f_sf(f, df_model_f, df_resid_f)?)
    } else if df_model_f > 0.0 && ss_reg > 0.0 {
        (f64::INFINITY, 0.0)
    } else {
        (0.0, 1.0)
    };

    // Fitted values, residuals (FMA-compensated Dot2; Ogita, Rump & Oishi 2005), and Durbin–Watson (1950).
    let (fitted, residuals, durbin_watson, exact_fit_floor) = compute_ols_residuals_and_dw(x, y, &sol.coefficients);

    // Leverage h_i = x_i^T (X^T X)^+ x_i and Cook's distance D_i.
    let mut leverage = Vec::with_capacity(n);
    let mut cooks_distance = Vec::with_capacity(n);
    let p_eff = (rank as f64).max(1.0);
    for (r, &res) in residuals.iter().enumerate() {
        let mut h = 0.0_f64;
        for j in 0..p {
            let xrj = x.get(r, j).unwrap_or(0.0);
            for k in 0..p {
                h += xrj * cov_unscaled.get(j, k).unwrap_or(0.0) * x.get(r, k).unwrap_or(0.0);
            }
        }
        let hc = h.clamp_or_lo(0.0, 0.999_999);
        leverage.push(hc);
        let denom = p_eff * mse * (1.0 - hc).powi(2);
        let cook = if denom > 0.0 { (res * res * hc) / denom } else { 0.0 };
        cooks_distance.push(cook);
    }

    let mut aliased_flags = vec![false; p];
    for &idx in &sol.aliased_columns {
        if idx < p {
            aliased_flags[idx] = true;
        }
    }

    let vifs = if compute_vif { compute_vifs(x, None, has_intercept, &aliased_flags) } else { vec![None; p] };
    let t_crit = student_t_two_sided_isf(confidence.alpha(), df_resid_f)?;
    let exact_fit = mse <= 0.0 || rss <= exact_fit_floor;
    let raw_ses: Vec<f64> = (0..p).map(|j| (mse * cov_unscaled.get(j, j).unwrap_or(0.0).max(0.0)).sqrt()).collect();
    let terms = build_linear_terms(
        &LinearTermsData {
            x_eval: x,
            y_eval: y,
            coefficients: &sol.coefficients,
            raw_ses: &raw_ses,
            term_names,
            aliased_flags: &aliased_flags,
            vifs: &vifs,
        },
        LinearTermsContext { has_intercept, rank, rss, mse, df_resid_f, t_crit, exact_fit },
    )?;

    // Information criteria (AIC / AICc / BIC) with k_params = rank + 1 (including sigma^2).
    let nf = n as f64;
    let k_ic = (rank + 1) as f64;
    let n_ln_rss = nf * (rss / nf).max(1e-300).ln() + nf + nf * (2.0 * std::f64::consts::PI).ln();
    let aic = n_ln_rss + 2.0 * k_ic;
    let aicc = if nf - k_ic - 1.0 > 0.0 { aic + (2.0 * k_ic * (k_ic + 1.0)) / (nf - k_ic - 1.0) } else { f64::INFINITY };
    let bic = n_ln_rss + k_ic * nf.ln();

    let cov_beta: Vec<Vec<f64>> = (0..p)
        .map(|j| (0..p).map(|k| if aliased_flags[j] || aliased_flags[k] { 0.0 } else { mse * cov_unscaled.get(j, k).unwrap_or(0.0) }).collect())
        .collect();

    Ok(MultipleLinearResult {
        n,
        p,
        rank,
        has_intercept,
        aliased_columns: aliased_flags,
        terms,
        r_squared,
        adjusted_r_squared: adj_r2,
        rss,
        ss_regression: ss_reg,
        ss_total,
        residual_sd,
        df_model: df_model_f,
        df_residual: df_resid_f,
        f_statistic: f_stat,
        f_p_value: f_p_val,
        aic,
        aicc,
        bic,
        durbin_watson,
        fitted,
        residuals,
        leverage,
        cooks_distance,
        cov_beta,
    })
}

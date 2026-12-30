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
use super::irls_linalg::{compute_glm_sandwich_cov_scaled, pow2_scale_exp, scale_pow2};
use crate::glm_ext::{LinearTermsContext, LinearTermsData, build_linear_terms};
use curvebook_stats_core::common::validate_finite_slice;
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::primitives::regression::compute_vifs;

// ============================================================================
// Multiple Linear Regression (OLS via QR/SVD)
// ============================================================================

fn compute_scaled_dw(weighted_residuals: &[f64], max_w_term_scale: f64) -> f64 {
    let n = weighted_residuals.len();
    let max_rw = weighted_residuals.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    if !max_rw.is_finite() {
        return f64::NAN;
    }
    if max_rw == 0.0 {
        return 2.0;
    }
    let mut dw_num_acc = NeumaierSum::new();
    let mut dw_den_acc = NeumaierSum::new();
    for (i, &ri) in weighted_residuals.iter().enumerate() {
        let s = ri / max_rw;
        dw_den_acc.add(s * s);
        if i > 0 {
            let d = s - weighted_residuals[i - 1] / max_rw;
            dw_num_acc.add(d * d);
        }
    }
    let dw_den = dw_den_acc.total().max(0.0);
    let dw_num = dw_num_acc.total().max(0.0);
    let floor_s = (n as f64) * (64.0 * f64::EPSILON * (max_w_term_scale / max_rw)).powi(2);
    if dw_den > floor_s { (dw_num / dw_den).clamp_or_lo(0.0, 4.0) } else { 2.0 }
}

fn compute_ols_residuals_and_dw(x: &DenseMatrix, y: &[f64], coefficients: &[f64]) -> (Vec<f64>, Vec<f64>, f64, f64) {
    let n = y.len();
    let mut fitted = Vec::with_capacity(n);
    let mut residuals = Vec::with_capacity(n);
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
    }

    // Durbin & Watson (1950, Biometrika 37:409-428) autocorrelation statistic evaluated on the
    // self-consistent Dot2 residual vector, returning 2.0 on exact fits at the machine noise floor.
    let durbin_watson = compute_scaled_dw(&residuals, max_term_scale);
    (fitted, residuals, durbin_watson, max_term_scale)
}

fn compute_wls_residuals_dw_and_tss(
    x: &DenseMatrix,
    y: &[f64],
    w_vec: &[f64],
    coeffs: &[f64],
    has_intercept: bool,
) -> (Vec<f64>, Vec<f64>, f64, f64, f64, f64, f64) {
    let n = y.len();
    let mut fitted = Vec::with_capacity(n);
    let mut residuals = Vec::with_capacity(n);
    let mut weighted_residuals = Vec::with_capacity(n);
    let mut wrss_acc = NeumaierSum::new();
    let mut max_w_term_scale = 0.0_f64;
    for (r, (&yr, &wr)) in y.iter().zip(w_vec.iter()).enumerate() {
        let sw = wr.sqrt();
        let mut row_scale = yr.abs();
        let mut main = NeumaierSum::new();
        let mut err = NeumaierSum::new();
        main.add(yr);
        for (c, &b) in coeffs.iter().enumerate() {
            let xrc = x.get(r, c).unwrap_or(0.0);
            let neg_x = -xrc;
            let prod = neg_x * b;
            row_scale = row_scale.max(prod.abs());
            main.add(prod);
            err.add(neg_x.mul_add(b, -prod));
        }
        max_w_term_scale = max_w_term_scale.max(sw * row_scale);
        let res_r = main.total() + err.total();
        fitted.push(yr - res_r);
        residuals.push(res_r);
        let ri_w = sw * res_r;
        weighted_residuals.push(ri_w);
        wrss_acc.add(ri_w * ri_w);
    }
    let rss = wrss_acc.total().max(0.0);
    let durbin_watson = compute_scaled_dw(&weighted_residuals, max_w_term_scale);
    let (ybar_w, ss_total) = if has_intercept {
        let max_w = w_vec.iter().copied().fold(0.0_f64, f64::max);
        let mut wy_sum = NeumaierSum::new();
        let mut w_norm_sum = NeumaierSum::new();
        for (&yr, &wr) in y.iter().zip(w_vec.iter()) {
            let wn = wr / max_w;
            wy_sum.add(wn * yr);
            w_norm_sum.add(wn);
        }
        let ybar_w = wy_sum.total() / w_norm_sum.total();
        let mut tss = NeumaierSum::new();
        for (&yr, &wr) in y.iter().zip(w_vec.iter()) {
            let d = wr.sqrt() * (yr - ybar_w);
            tss.add(d * d);
        }
        (ybar_w, tss.total())
    } else {
        let mut s2 = NeumaierSum::new();
        for (&yr, &wr) in y.iter().zip(w_vec.iter()) {
            let sy = wr.sqrt() * yr;
            s2.add(sy * sy);
        }
        (0.0, s2.total())
    };
    (fitted, residuals, rss, durbin_watson, max_w_term_scale, ss_total, ybar_w)
}

struct LinearFitSummary {
    ratio_scale: Option<f64>,
    rss_r: f64,
    mse_r: f64,
    ss_total: f64,
    ss_reg: f64,
    residual_sd: f64,
    exact_fit: bool,
    constant_response: bool,
    df_model_f: f64,
    r_squared: f64,
    adj_r2: f64,
    f_stat: f64,
    f_p_val: f64,
}

struct LinearFitSummaryInput<'a> {
    y: &'a [f64],
    residuals: &'a [f64],
    w_vec: &'a [f64],
    ybar_w: f64,
    rss: f64,
    ss_total: f64,
    max_w_term_scale: f64,
    rank: usize,
    df_resid_f: f64,
    has_intercept: bool,
}

fn compute_linear_fit_summary(input: &LinearFitSummaryInput<'_>) -> Result<LinearFitSummary, StatsError> {
    let LinearFitSummaryInput { y, residuals, w_vec, ybar_w, rss, ss_total, max_w_term_scale, rank, df_resid_f, has_intercept } = *input;
    let n = y.len();
    let mse = rss / df_resid_f;
    let max_w_y = y.iter().zip(w_vec.iter()).map(|(&yr, &wr)| (wr.sqrt() * yr).abs()).fold(0.0_f64, f64::max);
    let max_w_dev = y.iter().zip(w_vec.iter()).map(|(&yr, &wr)| (wr.sqrt() * (yr - ybar_w)).abs()).fold(0.0_f64, f64::max);
    let max_w_res = residuals.iter().zip(w_vec.iter()).map(|(&rr, &wr)| (wr.sqrt() * rr).abs()).fold(0.0_f64, f64::max);
    // CB-1544: Treat constant responses (exact equality or deviations strictly within a few ULPs
    // of the weighted response magnitude) as zero total variation rather than rescaling ULP noise
    // in `y - ybar_w` into spurious R^2 = 1, F = Inf, P = 0.
    let constant_response =
        has_intercept && (y.first().is_some_and(|&y0| y.iter().all(|&yi| yi == y0)) || (max_w_y > 0.0 && max_w_dev <= 16.0 * f64::EPSILON * max_w_y));
    let (max_w_dev_eff, ss_total_eff) = if constant_response { (0.0, 0.0) } else { (max_w_dev, ss_total) };
    let need_scaled_ss = !ss_total_eff.is_finite()
        || !rss.is_finite()
        || (max_w_dev_eff > 0.0 && !(max_w_dev_eff * max_w_dev_eff).is_normal())
        || (max_w_res > 0.0 && !(max_w_res * max_w_res).is_normal());

    let (ratio_scale, rss_r, ss_total_r, ss_reg_r, ss_reg, residual_sd, exact_fit) = if need_scaled_ss {
        let scale = max_w_dev_eff.max(max_w_res);
        if scale > 0.0 && scale.is_finite() {
            let mut rss_acc = NeumaierSum::new();
            let mut sst_acc = NeumaierSum::new();
            for ((&yr, &rr), &wr) in y.iter().zip(residuals.iter()).zip(w_vec.iter()) {
                let sw = wr.sqrt();
                let rs = (sw * rr) / scale;
                rss_acc.add(rs * rs);
                if !constant_response {
                    let ds = (sw * (yr - ybar_w)) / scale;
                    sst_acc.add(ds * ds);
                }
            }
            let rss_s = rss_acc.total().max(0.0);
            let ss_tot_s = if constant_response { 0.0 } else { sst_acc.total().max(0.0) };
            let ss_reg_s = (ss_tot_s - rss_s).max(0.0);
            let ss_reg_raw = if ss_reg_s > 0.0 { scale * scale * ss_reg_s } else { 0.0 };
            let rsd = scale * (rss_s / df_resid_f).sqrt();
            let floor_s = (n as f64) * (64.0 * f64::EPSILON * (max_w_term_scale / scale)).powi(2);
            (Some(scale), rss_s, ss_tot_s, ss_reg_s, ss_reg_raw, rsd, rss_s <= floor_s)
        } else {
            (None, f64::NAN, f64::NAN, f64::NAN, f64::NAN, f64::NAN, false)
        }
    } else {
        let ss_reg_raw = (ss_total_eff - rss).max(0.0);
        let exact_fit_floor = (n as f64) * (64.0 * f64::EPSILON * max_w_term_scale).powi(2);
        (None, rss, ss_total_eff, ss_reg_raw, ss_reg_raw, mse.sqrt(), mse <= 0.0 || rss <= exact_fit_floor)
    };

    let df_model_f = if has_intercept { rank.saturating_sub(1) as f64 } else { rank as f64 };
    let r_squared = if !rss_r.is_finite() || !ss_total_r.is_finite() {
        f64::NAN
    } else if ss_total_r > 0.0 {
        (1.0 - rss_r / ss_total_r).clamp_or_lo(0.0, 1.0)
    } else {
        0.0
    };
    let adj_r2 = if !r_squared.is_finite() {
        f64::NAN
    } else if ss_total_r > 0.0 && n > rank {
        let denom_df = if has_intercept { (n - 1) as f64 } else { n as f64 };
        let ms_tot = if denom_df > 0.0 { ss_total_r / denom_df } else { 0.0 };
        if ms_tot > 0.0 { 1.0 - (rss_r / df_resid_f) / ms_tot } else { r_squared }
    } else {
        r_squared
    };

    let mse_r = rss_r / df_resid_f;
    let (f_stat, f_p_val) = if !rss_r.is_finite() || !ss_total_r.is_finite() {
        (f64::NAN, f64::NAN)
    } else if constant_response || ss_reg_r <= 0.0 || df_model_f <= 0.0 {
        (0.0, 1.0)
    } else if mse_r > 0.0 {
        let f = (ss_reg_r / df_model_f) / mse_r;
        (f, f_sf(f, df_model_f, df_resid_f)?)
    } else {
        // Genuine non-constant exact noiseless fit (e.g. NIST StRD Wampler1/Wampler2):
        // certified omnibus F = MS_reg / 0 = +Inf.
        (f64::INFINITY, 0.0)
    };

    Ok(LinearFitSummary {
        ratio_scale,
        rss_r,
        mse_r,
        ss_total: ss_total_eff,
        ss_reg,
        residual_sd,
        exact_fit,
        constant_response,
        df_model_f,
        r_squared,
        adj_r2,
        f_stat,
        f_p_val,
    })
}

pub(crate) struct LinearRegressionCore {
    pub(crate) result: MultipleLinearResult,
    pub(crate) cov_unscaled: DenseMatrix,
    pub(crate) cov_scaled: DenseMatrix,
    pub(crate) cov_sd_exp: i32,
    pub(crate) weights: Vec<f64>,
    pub(crate) ratio_scale: Option<f64>,
    pub(crate) rss_r: f64,
    pub(crate) mse_r: f64,
    pub(crate) exact_fit: bool,
    pub(crate) constant_response: bool,
}

pub(crate) struct LinearRegressionCoreSpec<'a> {
    pub(crate) x: &'a DenseMatrix,
    pub(crate) y: &'a [f64],
    pub(crate) weights: Option<&'a [f64]>,
    pub(crate) term_names: &'a [String],
    pub(crate) has_intercept: bool,
    pub(crate) compute_vif: bool,
    pub(crate) use_sandwich: bool,
    pub(crate) confidence: ConfidenceLevel,
}

struct LinearCovInput<'a> {
    x: &'a DenseMatrix,
    residuals: &'a [f64],
    w_vec: &'a [f64],
    cov_unscaled: &'a DenseMatrix,
    aliased_flags: &'a [bool],
    residual_sd: f64,
    df_resid_f: f64,
    use_sandwich: bool,
}

fn build_scaled_linear_cov(input: &LinearCovInput<'_>) -> Result<(DenseMatrix, i32, DenseMatrix), StatsError> {
    let LinearCovInput { x, residuals, w_vec, cov_unscaled, aliased_flags, residual_sd, df_resid_f, use_sandwich } = *input;
    let n = x.nrows();
    let p = x.ncols();
    let (cov_scaled, cov_sd_exp) = if use_sandwich {
        let score_res: Vec<f64> = residuals.iter().zip(w_vec.iter()).map(|(&r, &w)| w * r).collect();
        let hc1 = (n as f64) / df_resid_f.max(1.0);
        compute_glm_sandwich_cov_scaled(x, &score_res, cov_unscaled, hc1)?
    } else if residual_sd.is_finite() && residual_sd > 0.0 {
        let exp = pow2_scale_exp(residual_sd);
        let s_norm = scale_pow2(residual_sd, exp);
        let s2 = s_norm * s_norm;
        let mut data = vec![0.0_f64; p * p];
        for j in 0..p {
            for k in 0..p {
                if !aliased_flags[j] && !aliased_flags[k] {
                    data[j * p + k] = s2 * cov_unscaled.get(j, k).unwrap_or(0.0);
                }
            }
        }
        (DenseMatrix::from_row_major(p, p, data)?, -exp)
    } else {
        (DenseMatrix::zeros(p, p)?, 0)
    };
    let mut raw_data = vec![0.0_f64; p * p];
    for j in 0..p {
        for k in 0..p {
            if !aliased_flags[j] && !aliased_flags[k] {
                let v = cov_scaled.get(j, k).unwrap_or(0.0);
                raw_data[j * p + k] = scale_pow2(scale_pow2(v, cov_sd_exp), cov_sd_exp);
            }
        }
    }
    Ok((cov_scaled, cov_sd_exp, DenseMatrix::from_row_major(p, p, raw_data)?))
}

pub(crate) fn solve_linear_regression_core(spec: &LinearRegressionCoreSpec<'_>) -> Result<LinearRegressionCore, StatsError> {
    let LinearRegressionCoreSpec { x, y, weights, term_names, has_intercept, compute_vif, use_sandwich, confidence } = *spec;
    let n = x.nrows();
    let p = x.ncols();
    if y.len() != n {
        return Err(StatsError::DimensionMismatch { expected: n, actual: y.len() });
    }
    if term_names.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: term_names.len() });
    }
    if p == 0 || n <= p {
        return Err(StatsError::InsufficientSampleSize { context: "multiple linear regression", required: p + 1, actual: n });
    }
    validate_finite_slice(y)?;

    let (w_vec, x_fit_owned, y_fit_owned, sum_ln_w) = match weights {
        Some(w) => {
            if w.len() != n {
                return Err(StatsError::DimensionMismatch { expected: n, actual: w.len() });
            }
            for &wi in w {
                if !wi.is_finite() || wi <= 0.0 {
                    return Err(StatsError::InvalidParameter { name: "glm_weight", value: wi });
                }
            }
            let mut xw_data = Vec::with_capacity(n * p);
            let mut yw = Vec::with_capacity(n);
            let mut sum_ln_w = NeumaierSum::new();
            for (r, (&yr, &wr)) in y.iter().zip(w.iter()).enumerate() {
                let sw = wr.sqrt();
                yw.push(sw * yr);
                sum_ln_w.add(wr.ln());
                for c in 0..p {
                    xw_data.push(sw * x.get(r, c).unwrap_or(0.0));
                }
            }
            let xw = DenseMatrix::from_row_major(n, p, xw_data)?;
            (w.to_vec(), Some(xw), Some(yw), sum_ln_w.total())
        }
        None => (vec![1.0_f64; n], None, None, 0.0),
    };
    let x_fit = x_fit_owned.as_ref().unwrap_or(x);
    let y_fit = y_fit_owned.as_deref().unwrap_or(y);

    let (sol, cov_unscaled) = solve_linear_least_squares(x_fit, y_fit)?;
    let rank = sol.rank;
    let df_resid = n.saturating_sub(rank);
    if df_resid == 0 {
        return Err(StatsError::InsufficientSampleSize { context: "linear regression residual df", required: rank + 1, actual: n });
    }
    let df_resid_f = df_resid as f64;

    let (fitted, residuals, rss, durbin_watson, max_w_term_scale, ss_total, ybar_w) = if weights.is_some() {
        compute_wls_residuals_dw_and_tss(x, y, &w_vec, &sol.coefficients, has_intercept)
    } else {
        let rss = if sol.rss.is_nan() { f64::NAN } else { sol.rss.max(0.0) };
        let ym = SummaryMoments::from_slice(y)?;
        let (ybar_w, ss_total) = if has_intercept {
            (ym.mean, ym.css)
        } else {
            let mut s2 = NeumaierSum::new();
            for &yi in y {
                s2.add(yi * yi);
            }
            (0.0, s2.total())
        };
        let (fitted, residuals, durbin_watson, max_term_scale) = compute_ols_residuals_and_dw(x, y, &sol.coefficients);
        (fitted, residuals, rss, durbin_watson, max_term_scale, ss_total, ybar_w)
    };

    let mse = rss / df_resid_f;
    let LinearFitSummary {
        ratio_scale,
        rss_r,
        mse_r,
        ss_total,
        ss_reg,
        residual_sd,
        exact_fit,
        constant_response,
        df_model_f,
        r_squared,
        adj_r2,
        f_stat,
        f_p_val,
    } = compute_linear_fit_summary(&LinearFitSummaryInput {
        y,
        residuals: &residuals,
        w_vec: &w_vec,
        ybar_w,
        rss,
        ss_total,
        max_w_term_scale,
        rank,
        df_resid_f,
        has_intercept,
    })?;

    let mut aliased_flags = vec![false; p];
    for &idx in &sol.aliased_columns {
        if idx < p {
            aliased_flags[idx] = true;
        }
    }

    let (cov_scaled, cov_sd_exp, cov_beta_mat) = build_scaled_linear_cov(&LinearCovInput {
        x,
        residuals: &residuals,
        w_vec: &w_vec,
        cov_unscaled: &cov_unscaled,
        aliased_flags: &aliased_flags,
        residual_sd,
        df_resid_f,
        use_sandwich,
    })?;

    // Leverage h_i = w_i * x_i^T (X^T W X)^+ x_i and Cook's distance D_i.
    let mut leverage = Vec::with_capacity(n);
    let mut cooks_distance = Vec::with_capacity(n);
    let p_eff = (rank as f64).max(1.0);
    for (r, (&res, &wr)) in residuals.iter().zip(w_vec.iter()).enumerate() {
        let mut h = 0.0_f64;
        for j in 0..p {
            let xrj = x.get(r, j).unwrap_or(0.0);
            for k in 0..p {
                h += xrj * cov_unscaled.get(j, k).unwrap_or(0.0) * x.get(r, k).unwrap_or(0.0);
            }
        }
        let hc = (wr * h).clamp_or_lo(0.0, 0.999_999);
        leverage.push(hc);
        let cook = if let Some(scale) = ratio_scale {
            let rs = (wr.sqrt() * res) / scale;
            let denom = p_eff * mse_r * (1.0 - hc).powi(2);
            if denom > 0.0 { (rs * rs * hc) / denom } else { 0.0 }
        } else {
            let denom = p_eff * mse * (1.0 - hc).powi(2);
            if denom > 0.0 { (wr * res * res * hc) / denom } else { 0.0 }
        };
        cooks_distance.push(cook);
    }

    let vifs = if compute_vif { compute_vifs(x, weights, has_intercept, &aliased_flags) } else { vec![None; p] };
    let t_crit = student_t_two_sided_isf(confidence.alpha(), df_resid_f)?;
    let raw_ses: Vec<f64> =
        (0..p).map(|j| if aliased_flags[j] { 0.0 } else { scale_pow2(cov_scaled.get(j, j).unwrap_or(0.0).max(0.0).sqrt(), cov_sd_exp) }).collect();
    let terms = build_linear_terms(
        &LinearTermsData {
            x_eval: x_fit,
            y_eval: y_fit,
            coefficients: &sol.coefficients,
            raw_ses: &raw_ses,
            term_names,
            aliased_flags: &aliased_flags,
            vifs: &vifs,
        },
        LinearTermsContext { has_intercept, rank, rss, mse, ratio_scale, rss_r, mse_r, df_resid_f, t_crit, exact_fit },
    )?;

    // Exact Gaussian log-likelihood AIC / AICc / BIC with k_params = rank + 1 (including sigma^2)
    // and -sum ln(w_i) when weighted (matching R stats::AIC(lm)). On exact zero-residual /
    // constant-response fits the Gaussian profile likelihood diverges (`sigma^2 -> 0`), so emit
    // `NaN` (omitted on sheets with footnote) rather than clamping at an arbitrary `1e-300` floor.
    let nf = n as f64;
    let k_ic = (rank + 1) as f64;
    let (aic, aicc, bic) = if exact_fit || !rss_r.is_finite() || rss_r <= 0.0 {
        (f64::NAN, f64::NAN, f64::NAN)
    } else {
        let ln_sigma2 = match ratio_scale {
            Some(scale) if scale.is_finite() && scale > 0.0 => 2.0 * scale.ln() + (rss_r / nf).ln(),
            _ => (rss / nf).ln(),
        };
        if !ln_sigma2.is_finite() {
            (f64::NAN, f64::NAN, f64::NAN)
        } else {
            let neg2_ll = nf * ln_sigma2 + nf + nf * (2.0 * std::f64::consts::PI).ln() - sum_ln_w;
            let aic_v = neg2_ll + 2.0 * k_ic;
            let aicc_v = if nf - k_ic - 1.0 > 0.0 { aic_v + (2.0 * k_ic * (k_ic + 1.0)) / (nf - k_ic - 1.0) } else { f64::INFINITY };
            let bic_v = neg2_ll + k_ic * nf.ln();
            (aic_v, aicc_v, bic_v)
        }
    };

    let cov_beta: Vec<Vec<f64>> = (0..p)
        .map(|j| (0..p).map(|k| if aliased_flags[j] || aliased_flags[k] { 0.0 } else { cov_beta_mat.get(j, k).unwrap_or(0.0) }).collect())
        .collect();

    Ok(LinearRegressionCore {
        result: MultipleLinearResult {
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
        },
        cov_unscaled,
        cov_scaled,
        cov_sd_exp,
        weights: w_vec,
        ratio_scale,
        rss_r,
        mse_r,
        exact_fit,
        constant_response,
    })
}

/// Fit Ordinary Multiple Linear Regression (`OLS`).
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
    Ok(solve_linear_regression_core(&LinearRegressionCoreSpec {
        x,
        y,
        weights: None,
        term_names,
        has_intercept,
        compute_vif,
        use_sandwich: false,
        confidence,
    })?
    .result)
}

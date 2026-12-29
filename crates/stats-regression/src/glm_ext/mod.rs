//! Generalized Linear Model extensions: Weighted Least Squares (WLS), row-level influence
//! diagnostics (hat-matrix leverage, standardized/studentized/Pearson/deviance residuals, Cook's
//! distance, DFBETAs), quasi-Poisson dispersion and Huber–White HC sandwich covariance,
//! Venzon–Moolgavkar profile-likelihood confidence intervals, Hosmer–Lemeshow calibration bins,
//! and out-of-sample prediction intervals.
//!
//! # References
//!
//! - Golub, G. (1965). Numerical methods for solving linear least squares problems. *Numerische
//!   Mathematik*, 7(3), 206–216. `doi:10.1007/bf01436075`.
//! - Björck, Å. (1967). Iterative refinement of linear least squares solutions I. *BIT*, 7(4),
//!   257–278. `doi:10.1007/bf01939321`.
//! - Cook, R. D. (1977). Detection of influential observation in linear regression.
//!   *Technometrics*, 19(1), 15–18. `doi:10.1080/00401706.1977.10489493`.
//! - Belsley, D. A., Kuh, E., & Welsch, R. E. (1980). *Regression Diagnostics: Identifying
//!   Influential Data and Sources of Collinearity*. Wiley.
//! - White, H. (1980). A heteroskedasticity-consistent covariance matrix estimator and a direct
//!   test for heteroskedasticity. *Econometrica*, 48(4), 817–838. `doi:10.2307/1912934`.
//! - Pregibon, D. (1981). Logistic regression diagnostics. *The Annals of Statistics*, 9(4),
//!   705–724. `doi:10.1214/aos/1176345513`.
//! - Williams, D. A. (1987). Generalized linear model diagnostics using the deviance and single
//!   case deletions. *Journal of the Royal Statistical Society, Series C (Applied Statistics)*,
//!   36(2), 181–191. `doi:10.2307/2347550`.
//! - MacKinnon, J. G., & White, H. (1985). Some heteroskedasticity-consistent covariance matrix
//!   estimators with improved finite sample properties. *Journal of Econometrics*, 29(3), 305–325.
//!   `doi:10.1016/0304-4076(85)90158-7`.
//! - Venzon, D. J., & Moolgavkar, S. H. (1988). A method for computing profile-likelihood-based
//!   confidence intervals. *Journal of the Royal Statistical Society, Series C (Applied
//!   Statistics)*, 37(1), 87–94. `doi:10.2307/2347496`.
//! - McCullagh, P., & Nelder, J. A. (1989). *Generalized Linear Models* (2nd ed.). Chapman & Hall.
//! - Hurvich, C. M., & Tsai, C.-L. (1989). Regression and time series model selection in small
//!   samples. *Biometrika*, 76(2), 297–307. `doi:10.1093/biomet/76.2.297`.
//! - Hosmer, D. W., & Lemeshow, S. (2000). *Applied Logistic Regression* (2nd ed.). Wiley.
//! - Burnham, K. P., & Anderson, D. R. (2002). *Model Selection and Multimodel Inference* (2nd
//!   ed.). Springer.

use curvebook_doc::{GlmDispersionMode, GlmWeightSpec, WeightingScheme};
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{f_isf, f_sf, norm_two_sided_isf, student_t_two_sided_p};
use curvebook_math::linalg::{DenseMatrix, solve_linear_least_squares};
use curvebook_math::sum::NeumaierSum;
use serde::{Deserialize, Serialize};

pub mod diagnostics_oos;

use crate::regression::eta_step::EtaStepLimit;
use crate::regression::irls_linalg::{compute_glm_sandwich_cov_scaled, profile_nuisance_center_scale, scale_pow2, solve_weighted_newton_step};
use crate::regression::{LinearRegressionCoreSpec, LinearTermEstimate, MultipleLinearResult, solve_linear_regression_core};
use curvebook_stats_core::error::{CancellableStatsError, StatsError};
use curvebook_stats_core::primitives::regression::solve_profile_ci_bound;
pub use diagnostics_oos::*;

/// Full row-level linear regression (OLS / WLS) influence and residual diagnostics
/// parameter correlation matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearGlmExtendedResult {
    /// Core multiple linear regression estimates, goodness-of-fit, and covariance matrix.
    pub core: MultipleLinearResult,
    /// Full row-level diagnostics including standardized/studentized residuals and DFBETAs.
    pub diagnostics: LinearRowDiagnostics,
    /// Parameter correlation matrix (`p x p`) derived from `core.cov_beta`.
    pub correlation_matrix: Vec<Vec<f64>>,
    /// Observation weights applied (`vec![1.0; n]` when unweighted).
    pub weights: Vec<f64>,
    /// Dispersion / covariance mode used (`Canonical` or `RobustSandwich`).
    pub dispersion_mode: GlmDispersionMode,
}

/// Row-level GLM influence diagnostics for Logistic and Poisson models (Pregibon 1981).
/// Derive a symmetric `p x p` parameter correlation matrix from a covariance matrix (`Vec<Vec<f64>>`).
#[must_use]
pub fn cov_to_correlation_rows(cov_beta: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let p = cov_beta.len();
    let mut corr = vec![vec![f64::NAN; p]; p];
    let inv_sds: Vec<f64> = (0..p)
        .map(|j| {
            let v = cov_beta[j].get(j).copied().unwrap_or(0.0);
            if v.is_finite() && v > 0.0 { 1.0 / v.sqrt() } else { 0.0 }
        })
        .collect();
    for j in 0..p {
        for k in 0..p {
            if j == k {
                corr[j][k] = if inv_sds[j] > 0.0 { 1.0 } else { f64::NAN };
            } else if inv_sds[j] > 0.0 && inv_sds[k] > 0.0 {
                let c = cov_beta[j].get(k).copied().unwrap_or(0.0);
                corr[j][k] = (c * inv_sds[j] * inv_sds[k]).clamp_or_lo(-1.0, 1.0);
            }
        }
    }
    corr
}

/// Derive a symmetric `p x p` parameter correlation matrix from a [`DenseMatrix`] covariance.
#[must_use]
pub fn dense_cov_to_correlation_rows(cov: &DenseMatrix) -> Vec<Vec<f64>> {
    let p = cov.nrows();
    let rows: Vec<Vec<f64>> = (0..p).map(|i| (0..p).map(|j| cov.get(i, j).unwrap_or(0.0)).collect()).collect();
    cov_to_correlation_rows(&rows)
}

/// Compute analytical or explicit positive observation weights for a linear GLM.
pub fn resolve_glm_weights(
    weight_spec: GlmWeightSpec,
    y_vec: &[f64],
    first_continuous_x: Option<&[f64]>,
    explicit_weights: Option<&[f64]>,
) -> Result<Option<Vec<f64>>, StatsError> {
    let n = y_vec.len();
    match weight_spec {
        GlmWeightSpec::None | GlmWeightSpec::Scheme(WeightingScheme::None) => Ok(None),
        GlmWeightSpec::Column(_) => {
            let w = explicit_weights.ok_or(StatsError::EmptyInput)?;
            if w.len() != n {
                return Err(StatsError::DimensionMismatch { expected: n, actual: w.len() });
            }
            for &wi in w {
                if !wi.is_finite() || wi <= 0.0 {
                    return Err(StatsError::InvalidParameter { name: "glm_weight", value: wi });
                }
            }
            Ok(Some(w.to_vec()))
        }
        GlmWeightSpec::Scheme(scheme) => {
            let mut out = Vec::with_capacity(n);
            match scheme {
                WeightingScheme::None => return Ok(None),
                WeightingScheme::RelativeSquare => {
                    for &yi in y_vec {
                        if !yi.is_finite() || yi == 0.0 {
                            return Err(StatsError::InvalidParameter { name: "weight_1_over_y2", value: yi });
                        }
                        let w = 1.0 / (yi * yi);
                        if !w.is_finite() || w <= 0.0 {
                            return Err(StatsError::InvalidParameter { name: "weight_1_over_y2", value: w });
                        }
                        out.push(w);
                    }
                }
                WeightingScheme::Relative => {
                    for &yi in y_vec {
                        if !yi.is_finite() || yi == 0.0 {
                            return Err(StatsError::InvalidParameter { name: "weight_1_over_abs_y", value: yi });
                        }
                        let w = 1.0 / yi.abs();
                        if !w.is_finite() || w <= 0.0 {
                            return Err(StatsError::InvalidParameter { name: "weight_1_over_abs_y", value: w });
                        }
                        out.push(w);
                    }
                }
                WeightingScheme::GeneralPowerY(k) => {
                    if !k.is_finite() {
                        return Err(StatsError::InvalidParameter { name: "weight_power_k", value: k });
                    }
                    for &yi in y_vec {
                        if !yi.is_finite() || (yi == 0.0 && k > 0.0) {
                            return Err(StatsError::InvalidParameter { name: "weight_1_over_abs_y_k", value: yi });
                        }
                        let w = if k == 0.0 { 1.0 } else { yi.abs().powf(-k) };
                        if !w.is_finite() || w <= 0.0 {
                            return Err(StatsError::InvalidParameter { name: "weight_1_over_abs_y_k", value: w });
                        }
                        out.push(w);
                    }
                }
                WeightingScheme::InverseX | WeightingScheme::InverseX2 => {
                    let x0 = first_continuous_x.ok_or(StatsError::IncompatibleAnalysisSpec {
                        expected: "at least one continuous predictor column for 1/X or 1/X^2 GLM weighting",
                    })?;
                    if x0.len() != n {
                        return Err(StatsError::DimensionMismatch { expected: n, actual: x0.len() });
                    }
                    let sq = matches!(scheme, WeightingScheme::InverseX2);
                    for &xi in x0 {
                        if !xi.is_finite() || xi == 0.0 {
                            return Err(StatsError::InvalidParameter { name: "weight_inverse_x", value: xi });
                        }
                        let w = if sq { 1.0 / (xi * xi) } else { 1.0 / xi.abs() };
                        if !w.is_finite() || w <= 0.0 {
                            return Err(StatsError::InvalidParameter { name: "weight_inverse_x", value: w });
                        }
                        out.push(w);
                    }
                }
                WeightingScheme::ObservedSd => {
                    return Err(StatsError::IncompatibleAnalysisSpec {
                        expected: "explicit weight column or analytical 1/Y^2, 1/|Y|, 1/|Y|^k, 1/|X|, 1/X^2 weighting for multivariable GLM",
                    });
                }
            }
            Ok(Some(out))
        }
    }
}

/// Compute Huber–White heteroscedasticity-consistent sandwich covariance `scale * B * M * B`
/// where `B = (X^T W X)^{-1}` and `M = sum_i u_i^2 x_i x_i^T` (White 1980; MacKinnon & White 1985).
pub fn compute_glm_sandwich_cov(
    x: &DenseMatrix,
    score_residuals: &[f64],
    bread: &DenseMatrix,
    finite_sample_scale: f64,
) -> Result<DenseMatrix, StatsError> {
    let (cov_scaled, sd_exp) = compute_glm_sandwich_cov_scaled(x, score_residuals, bread, finite_sample_scale)?;
    let p = cov_scaled.nrows();
    let mut out = vec![0.0_f64; p * p];
    for j in 0..p {
        for k in j..p {
            let v = scale_pow2(scale_pow2(cov_scaled.get(j, k).unwrap_or(0.0), sd_exp), sd_exp);
            out[j * p + k] = v;
            out[k * p + j] = v;
        }
    }
    Ok(DenseMatrix::from_row_major(p, p, out)?)
}

pub(crate) fn drop_matrix_columns(x: &DenseMatrix, drop_start: usize, drop_end: usize) -> Result<DenseMatrix, StatsError> {
    let nr = x.nrows();
    let nc = x.ncols();
    let drop_end = drop_end.min(nc);
    let drop_start = drop_start.min(drop_end);
    let kept = nc - (drop_end - drop_start);
    let mut data = Vec::with_capacity(nr * kept);
    for r in 0..nr {
        for c in 0..nc {
            if c < drop_start || c >= drop_end {
                data.push(x.get(r, c).unwrap_or(0.0));
            }
        }
    }
    Ok(DenseMatrix::from_row_major(nr, kept, data)?)
}

pub(crate) fn drop_matrix_column(x: &DenseMatrix, drop_col: usize) -> Result<DenseMatrix, StatsError> {
    drop_matrix_columns(x, drop_col, drop_col.saturating_add(1))
}

/// Assemble symmetric weighted Fisher information matrix `X^T diag(weights) X`.
pub(crate) fn accumulate_weighted_xtx(x: &DenseMatrix, weights: &[f64]) -> Result<DenseMatrix, StatsError> {
    let p = x.ncols();
    let mut info = vec![0.0_f64; p * p];
    for (r, &wr) in weights.iter().enumerate() {
        for j in 0..p {
            let xrj = x.get(r, j).unwrap_or(0.0);
            for k in j..p {
                info[j * p + k] += wr * xrj * x.get(r, k).unwrap_or(0.0);
            }
        }
    }
    for j in 0..p {
        for k in 0..j {
            info[j * p + k] = info[k * p + j];
        }
    }
    Ok(DenseMatrix::from_row_major(p, p, info)?)
}

/// Assemble GLM score gradient `X^T s` and symmetric Fisher information `X^T diag(w) X` using
/// a per-row `(y_r, mu_r) -> (score, weight)` closure, optionally applying an L2 ridge penalty
/// `(lambda, beta, penalize_from)` on coordinates `penalize_from..p`.
pub(crate) fn accumulate_glm_grad_and_info<F>(
    x: &DenseMatrix,
    y: &[f64],
    mean: &[f64],
    ridge: Option<(f64, &[f64], usize)>,
    score_and_weight: F,
) -> Result<(Vec<f64>, DenseMatrix), StatsError>
where
    F: Fn(f64, f64) -> (f64, f64),
{
    let p = x.ncols();
    let mut grad = vec![0.0_f64; p];
    let mut info = vec![0.0_f64; p * p];
    for (r, (&yr, &mr)) in y.iter().zip(mean.iter()).enumerate() {
        let (score, wr) = score_and_weight(yr, mr);
        for j in 0..p {
            let xrj = x.get(r, j).unwrap_or(0.0);
            grad[j] += xrj * score;
            let wxj = wr * xrj;
            for k in j..p {
                info[j * p + k] += wxj * x.get(r, k).unwrap_or(0.0);
            }
        }
    }
    if let Some((lambda, beta, penalize_from)) = ridge
        && lambda > 0.0
    {
        for j in penalize_from..p {
            grad[j] -= lambda * beta[j];
            info[j * p + j] += lambda;
        }
    }
    for j in 0..p {
        for k in 0..j {
            info[j * p + k] = info[k * p + j];
        }
    }
    Ok((grad, DenseMatrix::from_row_major(p, p, info)?))
}

struct LinearDiagScalars {
    ratio_scale: Option<f64>,
    rss_r: f64,
    mse_r: f64,
    rank: usize,
    df_resid_f: f64,
}

fn compute_linear_row_diagnostics(
    x: &DenseMatrix,
    residuals: &[f64],
    weights: &[f64],
    cov_unscaled: &DenseMatrix,
    aliased_flags: &[bool],
    scalars: LinearDiagScalars,
) -> LinearRowDiagnostics {
    let LinearDiagScalars { ratio_scale, rss_r, mse_r, rank, df_resid_f } = scalars;
    let n = x.nrows();
    let p = x.ncols();
    let sigma_s = if mse_r.is_finite() && mse_r > 0.0 { mse_r.sqrt() } else { 0.0 };
    let p_eff = (rank as f64).max(1.0);
    let mut leverage = Vec::with_capacity(n);
    let mut std_res = Vec::with_capacity(n);
    let mut stud_res = Vec::with_capacity(n);
    let mut cooks = Vec::with_capacity(n);
    let mut dfbetas = Vec::with_capacity(n);
    let cov_diag_sqrt: Vec<f64> = (0..p)
        .map(|j| {
            let v = cov_unscaled.get(j, j).unwrap_or(0.0);
            if !aliased_flags[j] && v > 0.0 { v.sqrt() } else { 0.0 }
        })
        .collect();

    for (r, (&res, &wr)) in residuals.iter().zip(weights.iter()).enumerate() {
        let mut cx = vec![0.0_f64; p];
        for j in 0..p {
            let mut acc = 0.0_f64;
            for k in 0..p {
                acc += cov_unscaled.get(j, k).unwrap_or(0.0) * x.get(r, k).unwrap_or(0.0);
            }
            cx[j] = acc;
        }
        let mut quad = 0.0_f64;
        for (j, &cxj) in cx.iter().enumerate() {
            quad += x.get(r, j).unwrap_or(0.0) * cxj;
        }
        let h_raw = wr * quad;
        let hc = h_raw.clamp_or_lo(0.0, 0.999_999);
        let one_minus_h = (1.0 - hc).max(1e-12);
        leverage.push(hc);

        let sw = wr.sqrt();
        let r_wt = sw * res;
        let r_s = match ratio_scale {
            Some(sc) if sc.is_finite() && sc > 0.0 => r_wt / sc,
            _ => r_wt,
        };
        let r_std = if sigma_s > 0.0 { r_s / (sigma_s * one_minus_h.sqrt()) } else { 0.0 };
        std_res.push(r_std);

        let sigma_del_s = if df_resid_f > 1.0 && rss_r.is_finite() {
            let rss_del = (rss_r - (r_s * r_s) / one_minus_h).max(0.0);
            (rss_del / (df_resid_f - 1.0)).sqrt()
        } else {
            f64::NAN
        };
        let r_stud = if sigma_del_s.is_finite() && sigma_del_s > 0.0 { r_s / (sigma_del_s * one_minus_h.sqrt()) } else { f64::NAN };
        stud_res.push(r_stud);

        let cook_denom = p_eff * mse_r * one_minus_h * one_minus_h;
        cooks.push(if cook_denom.is_finite() && cook_denom > 0.0 { (r_s * r_s * hc) / cook_denom } else { 0.0 });

        let mut dfb_row = vec![f64::NAN; p];
        if sigma_del_s.is_finite() && sigma_del_s > 0.0 {
            let factor = (sw * r_s) / (one_minus_h * sigma_del_s);
            for j in 0..p {
                if cov_diag_sqrt[j] > 0.0 {
                    dfb_row[j] = (factor * cx[j]) / cov_diag_sqrt[j];
                }
            }
        }
        dfbetas.push(dfb_row);
    }

    LinearRowDiagnostics {
        leverage,
        raw_residuals: residuals.to_vec(),
        standardized_residuals: std_res,
        studentized_residuals: stud_res,
        cooks_distance: cooks,
        dfbetas,
    }
}

pub(crate) struct LinearTermsContext {
    pub(crate) has_intercept: bool,
    pub(crate) rank: usize,
    pub(crate) rss: f64,
    pub(crate) mse: f64,
    pub(crate) ratio_scale: Option<f64>,
    pub(crate) rss_r: f64,
    pub(crate) mse_r: f64,
    pub(crate) df_resid_f: f64,
    pub(crate) t_crit: f64,
    pub(crate) exact_fit: bool,
}

pub(crate) struct LinearTermsData<'a> {
    pub(crate) x_eval: &'a DenseMatrix,
    pub(crate) y_eval: &'a [f64],
    pub(crate) coefficients: &'a [f64],
    pub(crate) raw_ses: &'a [f64],
    pub(crate) term_names: &'a [String],
    pub(crate) aliased_flags: &'a [bool],
    pub(crate) vifs: &'a [Option<f64>],
}

pub(crate) fn build_linear_terms(data: &LinearTermsData<'_>, ctx: LinearTermsContext) -> Result<Vec<LinearTermEstimate>, StatsError> {
    let LinearTermsData { x_eval, y_eval, coefficients, raw_ses, term_names, aliased_flags, vifs } = *data;
    let p = term_names.len();
    let mut terms = Vec::with_capacity(p);
    for j in 0..p {
        if aliased_flags[j] {
            terms.push(LinearTermEstimate {
                name: term_names[j].clone(),
                estimate: f64::NAN,
                se: f64::NAN,
                t_statistic: f64::NAN,
                p_value: f64::NAN,
                ci: (f64::NAN, f64::NAN),
                vif: None,
                type_iii_ss: None,
                type_iii_f: None,
                type_iii_p: None,
            });
            continue;
        }
        let est = coefficients[j];
        let raw_se = raw_ses[j];
        let se = if ctx.exact_fit && ctx.rss == 0.0 { 0.0 } else { raw_se };
        let (t_stat, p_val, ci) = if se > 0.0 && !ctx.exact_fit {
            let t_v = est / se;
            let p_v = student_t_two_sided_p(t_v, ctx.df_resid_f)?;
            (t_v, p_v, (est - ctx.t_crit * se, est + ctx.t_crit * se))
        } else {
            (f64::NAN, f64::NAN, (f64::NAN, f64::NAN))
        };

        let (ss_iii, f_iii, p_iii) = if p > 1 && !(ctx.has_intercept && j == 0) {
            let x_red = drop_matrix_column(x_eval, j)?;
            let y_type3_owned: Option<Vec<f64>> =
                ctx.ratio_scale.filter(|&sc| sc.is_finite() && sc > 0.0).map(|sc| y_eval.iter().map(|&v| v / sc).collect());
            let y_type3 = y_type3_owned.as_deref().unwrap_or(y_eval);
            if let Ok((red_sol, _)) = solve_linear_least_squares(&x_red, y_type3) {
                if red_sol.rank >= ctx.rank {
                    (None, None, None)
                } else {
                    let (ss_drop_s, mse_s, ss_drop_raw) = if let Some(sc) = ctx.ratio_scale.filter(|&s| s.is_finite() && s > 0.0) {
                        let d_s = (red_sol.rss - ctx.rss_r).max(0.0);
                        (d_s, ctx.mse_r, (d_s * sc) * sc)
                    } else {
                        let d = (red_sol.rss - ctx.rss).max(0.0);
                        (d, ctx.mse, d)
                    };
                    if mse_s.is_finite() && mse_s > 0.0 && !ctx.exact_fit {
                        let f_drop = ss_drop_s / mse_s;
                        let p_drop = f_sf(f_drop, 1.0, ctx.df_resid_f).unwrap_or(1.0);
                        (Some(ss_drop_raw), Some(f_drop), Some(p_drop))
                    } else {
                        (Some(ss_drop_raw), None, None)
                    }
                }
            } else {
                (None, None, None)
            }
        } else {
            (None, None, None)
        };

        terms.push(LinearTermEstimate {
            name: term_names[j].clone(),
            estimate: est,
            se,
            t_statistic: t_stat,
            p_value: p_val,
            ci,
            vif: vifs[j],
            type_iii_ss: ss_iii,
            type_iii_f: f_iii,
            type_iii_p: p_iii,
        });
    }
    Ok(terms)
}

/// Configuration options for [`multiple_linear_regression_weighted`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearRegressionOptions {
    /// Whether the design matrix `x` contains an intercept column.
    pub has_intercept: bool,
    /// Whether to compute variance inflation factors (`VIF`) for each predictor.
    pub compute_vif: bool,
    /// Covariance dispersion mode (`Canonical` OLS/WLS or `RobustSandwich` HC1).
    pub dispersion_mode: GlmDispersionMode,
    /// Confidence level for parameter confidence intervals.
    pub confidence: ConfidenceLevel,
}

pub(crate) struct LinearOosCovInfo {
    pub(crate) cov_scaled: DenseMatrix,
    pub(crate) cov_sd_exp: i32,
    pub(crate) exact_fit: bool,
    pub(crate) constant_response: bool,
}

pub(crate) fn multiple_linear_regression_weighted_with_cov_info(
    x: &DenseMatrix,
    y: &[f64],
    weights: Option<&[f64]>,
    term_names: &[String],
    options: LinearRegressionOptions,
) -> Result<(LinearGlmExtendedResult, LinearOosCovInfo), StatsError> {
    let LinearRegressionOptions { has_intercept, compute_vif, dispersion_mode, confidence } = options;
    if dispersion_mode == GlmDispersionMode::QuasiPoisson {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "Poisson GLM family for QuasiPoisson dispersion mode" });
    }
    let solved = solve_linear_regression_core(&LinearRegressionCoreSpec {
        x,
        y,
        weights,
        term_names,
        has_intercept,
        compute_vif,
        use_sandwich: dispersion_mode == GlmDispersionMode::RobustSandwich,
        confidence,
    })?;
    let diagnostics = compute_linear_row_diagnostics(
        x,
        &solved.result.residuals,
        &solved.weights,
        &solved.cov_unscaled,
        &solved.result.aliased_columns,
        LinearDiagScalars {
            ratio_scale: solved.ratio_scale,
            rss_r: solved.rss_r,
            mse_r: solved.mse_r,
            rank: solved.result.rank,
            df_resid_f: solved.result.df_residual,
        },
    );
    let correlation_matrix = dense_cov_to_correlation_rows(&solved.cov_scaled);
    let mut core = solved.result;
    core.leverage.clone_from(&diagnostics.leverage);
    core.cooks_distance.clone_from(&diagnostics.cooks_distance);
    let oos_cov = LinearOosCovInfo {
        cov_scaled: solved.cov_scaled,
        cov_sd_exp: solved.cov_sd_exp,
        exact_fit: solved.exact_fit,
        constant_response: solved.constant_response,
    };
    Ok((LinearGlmExtendedResult { core, diagnostics, correlation_matrix, weights: solved.weights, dispersion_mode }, oos_cov))
}

/// Fit Ordinary or Weighted Multiple Linear Regression (`WLS`) with full row diagnostics
/// (standardized/studentized residuals, Cook's D, DFBETAs), optional Huber–White HC1 sandwich
/// covariance, exact Gaussian log-likelihood AIC/AICc/BIC (including `-sum ln(w_i)`), and
/// parameter correlation matrix (Golub 1965; Cook 1977; Belsley, Kuh & Welsch 1980; White 1980).
pub fn multiple_linear_regression_weighted(
    x: &DenseMatrix,
    y: &[f64],
    weights: Option<&[f64]>,
    term_names: &[String],
    options: LinearRegressionOptions,
) -> Result<LinearGlmExtendedResult, StatsError> {
    let (ext, _) = multiple_linear_regression_weighted_with_cov_info(x, y, weights, term_names, options)?;
    Ok(ext)
}

fn eval_logistic_offset_ll(x_rest: &DenseMatrix, offset: &[f64], y: &[f64], b_rest: &[f64]) -> Option<(f64, Vec<f64>)> {
    let n = y.len();
    let q = b_rest.len();
    let mut ll = NeumaierSum::new();
    let mut probs = Vec::with_capacity(n);
    for (r, (&yr, &off)) in y.iter().zip(offset.iter()).enumerate() {
        let mut eta = off;
        for (c, &bc) in b_rest.iter().enumerate().take(q) {
            eta += x_rest.get(r, c).unwrap_or(0.0) * bc;
        }
        if !eta.is_finite() {
            return None;
        }
        let (ll_i, p) = if eta >= 0.0 {
            let e = (-eta).exp();
            let inv = 1.0 / (1.0 + e);
            let li = if yr == 1.0 { 0.0 } else { (yr - 1.0) * eta } - e.ln_1p();
            (li, inv)
        } else {
            let e = eta.exp();
            let inv = 1.0 / (1.0 + e);
            let li = if yr == 0.0 { 0.0 } else { yr * eta } - e.ln_1p();
            (li, e * inv)
        };
        if !ll_i.is_finite() {
            return None;
        }
        ll.add(ll_i);
        probs.push(p);
    }
    let val = ll.total();
    val.is_finite().then_some((val, probs))
}

fn eval_poisson_offset_ll(x_rest: &DenseMatrix, offset: &[f64], y: &[f64], ln_fact: &[f64], b_rest: &[f64]) -> Option<(f64, Vec<f64>)> {
    let n = y.len();
    let q = b_rest.len();
    let mut ll = NeumaierSum::new();
    let mut mus = Vec::with_capacity(n);
    for (r, ((&yr, &off), &lnf)) in y.iter().zip(offset.iter()).zip(ln_fact.iter()).enumerate() {
        let mut eta = off;
        for (c, &bc) in b_rest.iter().enumerate().take(q) {
            eta += x_rest.get(r, c).unwrap_or(0.0) * bc;
        }
        if !eta.is_finite() || eta > 500.0 {
            return None;
        }
        let mu = eta.exp();
        if !mu.is_finite() {
            return None;
        }
        ll.add(yr * eta - mu - lnf);
        mus.push(mu);
    }
    let val = ll.total();
    val.is_finite().then_some((val, mus))
}

struct StandardizedProfileNuisance {
    z_rest: DenseMatrix,
    col_j_adj: Vec<f64>,
    b_warm_std_init: Vec<f64>,
}

#[cfg_attr(not(test), allow(dead_code))]
fn standardize_profile_nuisance(x_rest: &DenseMatrix, col_j: &[f64], b0: f64, b_rest_mle: &[f64]) -> Result<StandardizedProfileNuisance, StatsError> {
    standardize_profile_nuisance_weighted(x_rest, col_j, b0, b_rest_mle, None)
}

fn standardize_profile_nuisance_weighted(
    x_rest: &DenseMatrix,
    col_j: &[f64],
    b0: f64,
    b_rest_mle: &[f64],
    mle_weights: Option<&[f64]>,
) -> Result<StandardizedProfileNuisance, StatsError> {
    let n = x_rest.nrows();
    let q = x_rest.ncols();
    if q == 0 {
        return Ok(StandardizedProfileNuisance { z_rest: DenseMatrix::zeros(n, 0)?, col_j_adj: col_j.to_vec(), b_warm_std_init: Vec::new() });
    }
    let nf = n.max(1) as f64;
    let intercept_col = (0..q).find(|&c| (0..n).all(|r| (x_rest.get(r, c).unwrap_or(0.0) - 1.0).abs() <= 1e-12));

    let mut means = vec![0.0_f64; q];
    let mut scales = vec![1.0_f64; q];
    let mut col_j_center = 0.0_f64;
    if let Some(ic) = intercept_col {
        col_j_center = profile_nuisance_center_scale(col_j, mle_weights).0;
        for c in 0..q {
            if c == ic {
                continue;
            }
            let col_vals: Vec<f64> = (0..n).map(|r| x_rest.get(r, c).unwrap_or(0.0)).collect();
            let (ctr, sc) = profile_nuisance_center_scale(&col_vals, mle_weights);
            means[c] = ctr;
            scales[c] = sc;
        }
    } else {
        for c in 0..q {
            let col_vals: Vec<f64> = (0..n).map(|r| x_rest.get(r, c).unwrap_or(0.0)).collect();
            let rms_c = curvebook_math::scaled_norm2(&col_vals) / nf.sqrt();
            scales[c] = if rms_c.is_finite() && rms_c > 0.0 { rms_c } else { 1.0 };
        }
    }

    let mut z_data = Vec::with_capacity(n * q);
    for r in 0..n {
        for c in 0..q {
            let v = x_rest.get(r, c).unwrap_or(0.0);
            z_data.push(if Some(c) == intercept_col { 1.0 } else { (v - means[c]) / scales[c] });
        }
    }
    let z_rest = DenseMatrix::from_row_major(n, q, z_data)?;
    let col_j_adj: Vec<f64> = if intercept_col.is_some() { col_j.iter().map(|&v| v - col_j_center).collect() } else { col_j.to_vec() };
    let mut b_warm_std_init = vec![0.0_f64; q];
    if let Some(ic) = intercept_col {
        let mut ic_val = b_rest_mle[ic] + b0 * col_j_center;
        for c in 0..q {
            if c == ic {
                continue;
            }
            ic_val += b_rest_mle[c] * means[c];
            b_warm_std_init[c] = b_rest_mle[c] * scales[c];
        }
        b_warm_std_init[ic] = ic_val;
    } else {
        for c in 0..q {
            b_warm_std_init[c] = b_rest_mle[c] * scales[c];
        }
    }
    Ok(StandardizedProfileNuisance { z_rest, col_j_adj, b_warm_std_init })
}

/// Maximize a GLM offset log-likelihood over standardized nuisance parameters via warm-started
/// damped IRLS with backtracking line search and final-gradient convergence verification.
fn solve_glm_offset_nuisance<E, S>(
    x_rest: &DenseMatrix,
    y: &[f64],
    y_scale: f64,
    b_warm: &mut [f64],
    cancelled: Option<&std::sync::atomic::AtomicBool>,
    mut eval_ll_and_mean: E,
    score_and_weight: S,
) -> Option<f64>
where
    E: FnMut(&[f64]) -> Option<(f64, Vec<f64>)>,
    S: Fn(f64, f64) -> (f64, f64),
{
    if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
        return None;
    }
    let n = y.len();
    let q = b_warm.len();
    let (mut ll_curr, mut means) = eval_ll_and_mean(b_warm)?;
    if q == 0 {
        return Some(ll_curr);
    }
    let grad_tol = 1e-7 * (n as f64).max(1.0) * y_scale;
    let conv_grad_tol = 1e-10 * y_scale;
    let has_const_intercept = q > 0 && (0..n).all(|r| (x_rest.get(r, 0).unwrap_or(0.0) - 1.0).abs() <= 1e-12);
    let mut step_limit = EtaStepLimit::new(8.0);
    let mut resids = Vec::with_capacity(n);
    let mut weights = Vec::with_capacity(n);
    for _ in 0..80 {
        if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
            return None;
        }
        resids.clear();
        weights.clear();
        let mut grad = vec![0.0_f64; q];
        for r in 0..n {
            let (s, w) = score_and_weight(y[r], means[r]);
            resids.push(s);
            weights.push(w);
            if s != 0.0 {
                for (j, g) in grad.iter_mut().enumerate().take(q) {
                    *g += x_rest.get(r, j).unwrap_or(0.0) * s;
                }
            }
        }
        let max_grad = grad.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
        if !max_grad.is_finite() {
            return None;
        }
        if max_grad < conv_grad_tol {
            return Some(ll_curr);
        }
        let step = if let Some((s, _)) = solve_weighted_newton_step(x_rest, &resids, &weights, has_const_intercept).ok()? {
            s
        } else {
            let (_, info_mat) = accumulate_glm_grad_and_info(x_rest, y, &means, None, &score_and_weight).ok()?;
            let (ls, _) = solve_linear_least_squares(&info_mat, &grad).ok()?;
            ls.coefficients
        };
        let max_step = step.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
        if !max_step.is_finite() {
            return None;
        }
        let w_max = weights.iter().copied().fold(0.0_f64, f64::max);
        let mut max_eta = 0.0_f64;
        for r in 0..n {
            let d_eta = (0..q).map(|j| x_rest.get(r, j).unwrap_or(0.0) * step[j]).sum::<f64>().abs();
            if !d_eta.is_finite() {
                return None;
            }
            if weights[r] > 1e-16 * w_max || resids[r].abs() > 1e-16 * y_scale {
                max_eta = max_eta.max(d_eta);
            }
        }
        if !max_eta.is_finite() {
            return None;
        }
        if max_eta < 1e-11 && max_step < 1e-11 {
            return Some(ll_curr);
        }
        let mut scale = step_limit.initial_scale(max_eta);
        let mut accepted = false;
        for _ in 0..24 {
            let cand: Vec<f64> = b_warm.iter().zip(step.iter()).map(|(&b, &s)| b + scale * s).collect();
            if let Some((ll_c, m_c)) = eval_ll_and_mean(&cand)
                && ll_c >= ll_curr - 1e-12
            {
                let delta = (ll_c - ll_curr).abs();
                b_warm.copy_from_slice(&cand);
                ll_curr = ll_c;
                means = m_c;
                accepted = true;
                step_limit.accepted(max_eta, scale);
                if delta < 1e-12 && max_eta * scale < 1e-9 {
                    return Some(ll_curr);
                }
                break;
            }
            scale *= 0.5;
        }
        if !accepted {
            return (max_grad <= grad_tol).then_some(ll_curr);
        }
    }
    // Check final gradient before giving up: never return an unconverged profile log-likelihood.
    let mut final_grad = vec![0.0_f64; q];
    for r in 0..n {
        let (score, _) = score_and_weight(y[r], means[r]);
        for j in 0..q {
            final_grad[j] += x_rest.get(r, j).unwrap_or(0.0) * score;
        }
    }
    let final_max_grad = final_grad.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    (final_max_grad.is_finite() && final_max_grad <= grad_tol).then_some(ll_curr)
}

struct ProfileCiGlmCtx<'a> {
    x: &'a DenseMatrix,
    y: &'a [f64],
    beta_hat: &'a [f64],
    se_hat: &'a [f64],
    mle_weights: Option<&'a [f64]>,
    ll_max: f64,
    thresh: f64,
    step_mult: f64,
    cancelled: Option<&'a std::sync::atomic::AtomicBool>,
}

fn profile_ci_glm_cancellable(
    ctx: &ProfileCiGlmCtx<'_>,
    solve_nuisance: impl Fn(&DenseMatrix, &[f64], &mut [f64]) -> Option<f64>,
) -> Result<Vec<(f64, f64)>, CancellableStatsError> {
    let ProfileCiGlmCtx { x, y, beta_hat, se_hat, mle_weights, ll_max, thresh, step_mult, cancelled } = *ctx;
    if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
        return Err(CancellableStatsError::Cancelled);
    }
    let n = x.nrows();
    let p = x.ncols();
    if y.len() != n {
        return Err(StatsError::DimensionMismatch { expected: n, actual: y.len() }.into());
    }
    if beta_hat.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: beta_hat.len() }.into());
    }
    if se_hat.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: se_hat.len() }.into());
    }
    let mut out = Vec::with_capacity(p);
    for j in 0..p {
        if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(CancellableStatsError::Cancelled);
        }
        let b0 = beta_hat[j];
        let se = se_hat[j];
        if !b0.is_finite() || !se.is_finite() || se <= 0.0 {
            out.push((f64::NAN, f64::NAN));
            continue;
        }
        let col_j: Vec<f64> = (0..n).map(|r| x.get(r, j).unwrap_or(0.0)).collect();
        let x_rest = if p > 1 { drop_matrix_column(x, j)? } else { DenseMatrix::zeros(n, 0)? };
        let b_rest_mle: Vec<f64> = beta_hat.iter().enumerate().filter(|&(k, _)| k != j).map(|(_, &v)| v).collect();
        let std_nuis = standardize_profile_nuisance_weighted(&x_rest, &col_j, b0, &b_rest_mle, mle_weights)?;

        let solve_side = |dir: f64| -> f64 {
            if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
                return f64::NAN;
            }
            let mut b_warm = std_nuis.b_warm_std_init.clone();
            solve_profile_ci_bound(b0, se, step_mult, ll_max, thresh, dir, |bj| {
                if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
                    return None;
                }
                let offset: Vec<f64> = std_nuis.col_j_adj.iter().map(|&xj| bj * xj).collect();
                let ll = solve_nuisance(&std_nuis.z_rest, &offset, &mut b_warm)?;
                Some(ll - thresh)
            })
        };
        let lo = solve_side(-1.0);
        if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(CancellableStatsError::Cancelled);
        }
        let hi = solve_side(1.0);
        if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(CancellableStatsError::Cancelled);
        }
        out.push((lo, hi));
    }
    Ok(out)
}

/// Compute Venzon–Moolgavkar (1988) profile-likelihood confidence intervals for every parameter
/// in a Logistic GLM via standardized warm-started offset IRLS and bounded Brent root-finding.
pub fn profile_ci_logistic(
    x: &DenseMatrix,
    y: &[f64],
    beta_hat: &[f64],
    se_hat: &[f64],
    ll_max: f64,
    confidence: ConfidenceLevel,
) -> Result<Vec<(f64, f64)>, StatsError> {
    match profile_ci_logistic_cancellable(x, y, beta_hat, se_hat, ll_max, confidence, None) {
        Ok(v) => Ok(v),
        Err(CancellableStatsError::Stats(e)) => Err(e),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "profile_ci_logistic_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`profile_ci_logistic`].
pub fn profile_ci_logistic_cancellable(
    x: &DenseMatrix,
    y: &[f64],
    beta_hat: &[f64],
    se_hat: &[f64],
    ll_max: f64,
    confidence: ConfidenceLevel,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Vec<(f64, f64)>, CancellableStatsError> {
    let z = norm_two_sided_isf(confidence.alpha())?;
    let thresh = ll_max - 0.5 * z * z;
    let mle_w: Vec<f64> = (0..x.nrows())
        .map(|r| {
            let eta: f64 = (0..x.ncols()).map(|c| x.get(r, c).unwrap_or(0.0) * beta_hat.get(c).copied().unwrap_or(0.0)).sum();
            let p = if eta >= 0.0 {
                1.0 / (1.0 + (-eta).exp())
            } else {
                let e = eta.exp();
                e / (1.0 + e)
            };
            (p * (1.0 - p)).max(0.0)
        })
        .collect();
    profile_ci_glm_cancellable(
        &ProfileCiGlmCtx { x, y, beta_hat, se_hat, mle_weights: Some(&mle_w), ll_max, thresh, step_mult: z, cancelled },
        |z_rest, offset, b_warm| {
            solve_glm_offset_nuisance(
                z_rest,
                y,
                1.0,
                b_warm,
                cancelled,
                |b| eval_logistic_offset_ll(z_rest, offset, y, b),
                |yr, p| (yr - p, (p * (1.0 - p)).max(0.0)),
            )
        },
    )
}

/// Fitted GLM inputs for Venzon–Moolgavkar profile-likelihood confidence intervals.
#[derive(Debug, Clone, Copy)]
pub struct ProfileCiFitInput<'a> {
    /// Design matrix `X` (`n x p`).
    pub x: &'a DenseMatrix,
    /// Observed response vector `y` (length `n`).
    pub y: &'a [f64],
    /// Maximum-likelihood parameter estimates $\hat{\beta}$ (length `p`).
    pub beta_hat: &'a [f64],
    /// Effective parameter standard errors (length `p`).
    pub se_hat: &'a [f64],
    /// Maximized log-likelihood $\ell(\hat{\beta})$.
    pub ll_max: f64,
    /// Target confidence level for two-sided profile intervals.
    pub confidence: ConfidenceLevel,
}

/// Compute Venzon–Moolgavkar (1988) profile-likelihood confidence intervals for every parameter
/// in a Poisson (or quasi-Poisson) GLM via standardized warm-started offset IRLS and bounded Brent
/// root-finding.
pub fn profile_ci_poisson(
    x: &DenseMatrix,
    y: &[f64],
    beta_hat: &[f64],
    se_hat: &[f64],
    ll_max: f64,
    quasi_dispersion: Option<(f64, f64)>,
    confidence: ConfidenceLevel,
) -> Result<Vec<(f64, f64)>, StatsError> {
    match profile_ci_poisson_cancellable(&ProfileCiFitInput { x, y, beta_hat, se_hat, ll_max, confidence }, quasi_dispersion, None) {
        Ok(v) => Ok(v),
        Err(CancellableStatsError::Stats(e)) => Err(e),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "profile_ci_poisson_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`profile_ci_poisson`].
pub fn profile_ci_poisson_cancellable(
    fit: &ProfileCiFitInput<'_>,
    quasi_dispersion: Option<(f64, f64)>,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Vec<(f64, f64)>, CancellableStatsError> {
    let ProfileCiFitInput { x, y, beta_hat, se_hat, ll_max, confidence } = *fit;
    let (drop_ll, step_mult) = match quasi_dispersion {
        Some((phi, df_resid)) if phi.is_finite() && phi > 0.0 && df_resid >= 1.0 => {
            let f_crit = f_isf(confidence.alpha(), 1.0, df_resid)?;
            (0.5 * phi * f_crit, f_crit.sqrt().max(1.0))
        }
        _ => {
            let z = norm_two_sided_isf(confidence.alpha())?;
            (0.5 * z * z, z.max(1.0))
        }
    };
    let thresh = ll_max - drop_ll;
    let ln_fact: Vec<f64> = y.iter().map(|&yr| curvebook_math::special::ln_gamma(yr + 1.0).unwrap_or(0.0)).collect();
    let y_scale = y.iter().copied().fold(0.0_f64, f64::max).max(1.0);
    let mle_w: Vec<f64> = (0..x.nrows())
        .map(|r| {
            let eta: f64 = (0..x.ncols()).map(|c| x.get(r, c).unwrap_or(0.0) * beta_hat.get(c).copied().unwrap_or(0.0)).sum();
            if eta.is_finite() && eta <= 500.0 { eta.exp() } else { 0.0 }
        })
        .collect();
    profile_ci_glm_cancellable(
        &ProfileCiGlmCtx { x, y, beta_hat, se_hat, mle_weights: Some(&mle_w), ll_max, thresh, step_mult, cancelled },
        |z_rest, offset, b_warm| {
            solve_glm_offset_nuisance(
                z_rest,
                y,
                y_scale,
                b_warm,
                cancelled,
                |b| eval_poisson_offset_ll(z_rest, offset, y, &ln_fact, b),
                |yr, mu| (yr - mu, if mu.is_finite() && mu > 0.0 { mu } else { 0.0 }),
            )
        },
    )
}

fn eval_negbin_offset_ll_into(
    x_rest: &DenseMatrix,
    offset: &[f64],
    y: &[f64],
    ln_gamma_const: &[f64],
    theta: f64,
    b_rest: &[f64],
    mus: &mut Vec<f64>,
) -> Option<f64> {
    let n = y.len();
    let q = b_rest.len();
    let mut ll = NeumaierSum::new();
    mus.clear();
    for r in 0..n {
        let mut eta = offset[r];
        for (j, &bj) in b_rest.iter().enumerate().take(q) {
            eta += x_rest.get(r, j).unwrap_or(0.0) * bj;
        }
        if !eta.is_finite() || eta > 700.0 {
            return None;
        }
        let mu = eta.exp();
        if !mu.is_finite() {
            return None;
        }
        let yr = y[r];
        let term = ln_gamma_const[r] + yr * (eta - (mu + theta).ln()) - theta * (mu / theta).ln_1p();
        if !term.is_finite() {
            return None;
        }
        ll.add(term);
        mus.push(mu);
    }
    Some(ll.total())
}

/// Compute Venzon–Moolgavkar (1988) profile-likelihood confidence intervals for every regression
/// parameter in a Negative Binomial (NB2) GLM at fixed dispersion `theta` (matching `MASS::confint`
/// on `glm.nb`). When `theta` is non-finite (Poisson limit), delegates to [`profile_ci_poisson`].
pub fn profile_ci_negbin(
    x: &DenseMatrix,
    y: &[f64],
    beta_hat: &[f64],
    se_hat: &[f64],
    theta: f64,
    ll_max: f64,
    confidence: ConfidenceLevel,
) -> Result<Vec<(f64, f64)>, StatsError> {
    match profile_ci_negbin_cancellable(&ProfileCiFitInput { x, y, beta_hat, se_hat, ll_max, confidence }, theta, None) {
        Ok(v) => Ok(v),
        Err(CancellableStatsError::Stats(e)) => Err(e),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "profile_ci_negbin_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`profile_ci_negbin`].
pub fn profile_ci_negbin_cancellable(
    fit: &ProfileCiFitInput<'_>,
    theta: f64,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Vec<(f64, f64)>, CancellableStatsError> {
    if !theta.is_finite() {
        return profile_ci_poisson_cancellable(fit, None, cancelled);
    }
    let ProfileCiFitInput { x, y, beta_hat, se_hat, ll_max, confidence } = *fit;
    let z = norm_two_sided_isf(confidence.alpha())?;
    let thresh = ll_max - 0.5 * z * z;
    let th = theta.max(1e-12);
    let ln_gamma_th = curvebook_math::special::ln_gamma(th)?;
    let mut ln_gamma_const = Vec::with_capacity(y.len());
    for &yr in y {
        let lg_yt = curvebook_math::special::ln_gamma(yr + th)?;
        let lg_y1 = curvebook_math::special::ln_gamma(yr + 1.0)?;
        ln_gamma_const.push(lg_yt - ln_gamma_th - lg_y1);
    }
    let y_scale = y.iter().copied().fold(0.0_f64, f64::max).max(1.0);
    let mle_w: Vec<f64> = (0..x.nrows())
        .map(|r| {
            let eta: f64 = (0..x.ncols()).map(|c| x.get(r, c).unwrap_or(0.0) * beta_hat.get(c).copied().unwrap_or(0.0)).sum();
            if eta.is_finite() && eta <= 700.0 {
                let mu = eta.exp();
                mu / (1.0 + mu / th)
            } else {
                0.0
            }
        })
        .collect();
    profile_ci_glm_cancellable(
        &ProfileCiGlmCtx { x, y, beta_hat, se_hat, mle_weights: Some(&mle_w), ll_max, thresh, step_mult: z.max(1.0), cancelled },
        |z_rest, offset, b_warm| {
            solve_glm_offset_nuisance(
                z_rest,
                y,
                y_scale,
                b_warm,
                cancelled,
                |b| {
                    let mut mus = Vec::with_capacity(y.len());
                    eval_negbin_offset_ll_into(z_rest, offset, y, &ln_gamma_const, th, b, &mut mus).map(|ll| (ll, mus))
                },
                |yr, mu| {
                    if mu.is_finite() && mu > 0.0 {
                        let inv = 1.0 / (1.0 + mu / th);
                        (inv * (yr - mu), mu * inv)
                    } else {
                        (yr, 0.0)
                    }
                },
            )
        },
    )
}

#[cfg(test)]
mod standardize_profile_nuisance_tests {
    use super::standardize_profile_nuisance;
    use curvebook_math::DenseMatrix;

    #[test]
    fn scale_relative_floor_ignores_shifted_ulp_dust_and_keeps_tiny_signal() {
        // Shifted near-constant nuisance (`1e8 +/- 1e-8`): ULP dust relative to `mean_c` must stay unscaled.
        let x_const = DenseMatrix::from_row_major(4, 2, vec![1.0, 1e8, 1.0, 1e8 + 1e-8, 1.0, 1e8 - 1e-8, 1.0, 1e8]).expect("matrix");
        let col_j = [0.0, 1.0, 2.0, 3.0];
        let res_const = standardize_profile_nuisance(&x_const, &col_j, 0.0, &[0.0, 2.5]).expect("standardize const");
        for r in 0..4 {
            let z = res_const.z_rest.get(r, 1).expect("z_rest entry");
            assert!(z.abs() < 1e-6, "shifted ULP dust must not be amplified to unit scale, got {z}");
        }
        assert!(
            (res_const.b_warm_std_init[1] - 2.5).abs() < 1e-12,
            "scales[1] must stay 1.0 for shifted ULP dust, got {}",
            res_const.b_warm_std_init[1]
        );

        // Genuine tiny signal (`1e-200`): `max_dev > 64 * EPS * |mean|` still standardizes to unit population SD.
        let x_tiny = DenseMatrix::from_row_major(4, 2, vec![1.0, 1e-200, 1.0, 2e-200, 1.0, 3e-200, 1.0, 4e-200]).expect("matrix");
        let res_tiny = standardize_profile_nuisance(&x_tiny, &col_j, 0.0, &[0.0, 0.0]).expect("standardize tiny");
        let z_col: Vec<f64> = (0..4).map(|r| res_tiny.z_rest.get(r, 1).unwrap_or(f64::NAN)).collect();
        let mean_z = z_col.iter().sum::<f64>() / 4.0;
        let sd_z = (z_col.iter().map(|v| (v - mean_z) * (v - mean_z)).sum::<f64>() / 4.0).sqrt();
        assert!(mean_z.abs() < 1e-12, "standardized tiny signal mean should be ~0, got {mean_z}");
        assert!((sd_z - 1.0).abs() < 1e-12, "standardized tiny signal SD should be ~1, got {sd_z}");
    }
}

//! GLM row-level influence diagnostics, Hosmer–Lemeshow calibration bins, and out-of-sample
//! prediction intervals.
//!
//! # References
//!
//! - Cook, R. D. (1977). Detection of influential observation in linear regression.
//!   *Technometrics*, 19(1), 15–18. `doi:10.1080/00401706.1977.10489493`.
//! - Belsley, D. A., Kuh, E., & Welsch, R. E. (1980). *Regression Diagnostics: Identifying
//!   Influential Data and Sources of Collinearity*. Wiley.
//! - Pregibon, D. (1981). Logistic regression diagnostics. *The Annals of Statistics*, 9(4),
//!   705–724. `doi:10.1214/aos/1176345513`.
//! - Williams, D. A. (1987). Generalized linear model diagnostics using the deviance and single
//!   case deletions. *Journal of the Royal Statistical Society, Series C (Applied Statistics)*,
//!   36(2), 181–191. `doi:10.2307/2347550`.
//! - Davison, A. C., & Snell, E. J. (1991). Residuals and diagnostics. In *Statistical Theory
//!   and Modelling*. Chapman & Hall.
//! - Hosmer, D. W., & Lemeshow, S. (2000). *Applied Logistic Regression* (2nd ed.). Wiley.

use crate::regression::irls_linalg::{pow2_scale_exp, scale_pow2};
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{norm_two_sided_isf, student_t_two_sided_isf};
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::sum::NeumaierSum;
use curvebook_stats_core::common::values_equal_within_rounding;
use curvebook_stats_core::error::StatsError;
use serde::{Deserialize, Serialize};

/// (Cook 1977; Belsley, Kuh & Welsch 1980).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearRowDiagnostics {
    /// Hat-matrix diagonal leverage `h_ii = w_i x_i^T (X^T W X)^{-1} x_i in [0, 1]`.
    pub leverage: Vec<f64>,
    /// Raw residuals `y_i - yhat_i`.
    pub raw_residuals: Vec<f64>,
    /// Internally standardized residuals `sqrt(w_i) r_i / (sigma * sqrt(1 - h_ii))`.
    pub standardized_residuals: Vec<f64>,
    /// Externally studentized (deleted) residuals `sqrt(w_i) r_i / (sigma_{(-i)} * sqrt(1 - h_ii))`.
    pub studentized_residuals: Vec<f64>,
    /// Cook's distance `D_i`.
    pub cooks_distance: Vec<f64>,
    /// Per-observation DFBETAs (`n x p`), measuring standardized leave-one-out coefficient change.
    pub dfbetas: Vec<Vec<f64>>,
}

/// Complete Weighted / Ordinary Multiple Linear Regression result with full diagnostics and

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlmRowDiagnostics {
    /// Hat-matrix diagonal leverage `h_ii = w_i x_i^T (X^T W X)^{-1} x_i`.
    pub leverage: Vec<f64>,
    /// Pearson residuals `(y_i - mu_i) / sqrt(V(mu_i))`.
    pub pearson_residuals: Vec<f64>,
    /// Signed deviance residuals.
    pub deviance_residuals: Vec<f64>,
    /// Standardized Pearson residuals `r_P / sqrt(1 - h_ii)`.
    pub standardized_pearson: Vec<f64>,
    /// Standardized deviance residuals `r_D / sqrt(1 - h_ii)`.
    pub standardized_deviance: Vec<f64>,
    /// Cook's distance `D_i = (r_P^2 / (phi * p)) * h_ii / (1 - h_ii)^2`.
    pub cooks_distance: Vec<f64>,
    /// One-step Pregibon / `lm.influence` DFBETAs (`n x p`).
    pub dfbetas: Vec<Vec<f64>>,
}

/// Out-of-sample prediction row for Linear GLM (with CI and PI).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LinearOosPrediction {
    /// Point prediction `x_0^T beta`.
    pub fit: f64,
    /// Standard error of the fitted mean `sqrt(x_0^T Cov x_0)`.
    pub se_fit: f64,
    /// Confidence interval for the mean response `E[Y | x_0]`.
    pub ci: (f64, f64),
    /// Prediction interval for a new observation `Y_new | x_0` (at unit observation weight).
    pub pi: (f64, f64),
}

/// Out-of-sample prediction row for Logistic GLM.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LogisticOosPrediction {
    /// Linear predictor `eta = x_0^T beta`.
    pub eta: f64,
    /// Standard error of the linear predictor `sqrt(x_0^T Cov x_0)`.
    pub se_eta: f64,
    /// Predicted event probability `logistic(eta) in (0, 1)`.
    pub probability: f64,
    /// Confidence interval for the predicted probability mapped through `logistic`.
    pub prob_ci: (f64, f64),
    /// Predicted binary class (`1.0` if `probability >= cutoff`, else `0.0`).
    pub predicted_class: f64,
}

/// Out-of-sample prediction row for Poisson GLM.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PoissonOosPrediction {
    /// Log-link linear predictor `eta = x_0^T beta`.
    pub eta: f64,
    /// Standard error of the linear predictor `sqrt(x_0^T Cov x_0)`.
    pub se_eta: f64,
    /// Predicted expected count / rate `exp(eta)`.
    pub rate: f64,
    /// Confidence interval for the expected count `exp(eta +/- crit * se_eta)`.
    pub rate_ci: (f64, f64),
}

/// Single Hosmer–Lemeshow calibration bin summarizing observed vs expected events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HosmerLemeshowBin {
    /// Bin label (e.g. `"Decile 1"`).
    pub label: String,
    /// Number of observations in this bin.
    pub count: usize,
    /// Observed count of events (`sum y_i`).
    pub observed_events: f64,
    /// Expected count of events (`sum p_hat_i`).
    pub expected_events: f64,
    /// Observed event proportion `observed_events / count`.
    pub observed_rate: f64,
    /// Expected event proportion `expected_events / count`.
    pub expected_rate: f64,
}

/// Scale that standardizes GLM DFBETAs, chosen by whether the family's dispersion is fixed.
#[derive(Clone, Copy)]
enum DfbetaScale {
    /// Fixed dispersion (binomial, Poisson): unit scale, no leave-one-out estimate.
    Unit,
    /// Estimated dispersion (quasi-Poisson, negative binomial): leave-one-out Pearson dispersion
    /// `s_(i) = sqrt((X^2 - r_P,i^2 / (1 - h_ii)) / (n - p - 1))`.
    LeaveOneOutPearson,
}

/// Shared Pregibon (1981) / Williams (1987) row-level GLM diagnostics kernel.
///
/// Computes hat-matrix leverage `h_ii = w_i x_i^T Cov x_i`, Pearson and deviance residuals,
/// dispersion-standardized residuals, Cook's distance, and DFBETAs from the one-step
/// approximation `beta - beta_(i) ~= Cov x_i sqrt(w_i) r_P,i / (1 - h_ii)` with Pearson residuals
/// `r_P`, standardized by `s_(i) sqrt(Cov_jj)` where `s_(i)` follows [`DfbetaScale`]. This matches
/// R >= 4.6.0 `stats::dfbetas(glm)`; earlier R releases used deviance residuals instead.
fn compute_glm_row_diagnostics(
    x: &DenseMatrix,
    y: &[f64],
    fitted: &[f64],
    cov_canonical: &DenseMatrix,
    phi: f64,
    dfbeta_scale: DfbetaScale,
    row_stats: impl Fn(f64, f64) -> (f64, f64, f64, f64),
) -> Result<GlmRowDiagnostics, StatsError> {
    let n = x.nrows();
    let p = x.ncols();
    if y.len() != n {
        return Err(StatsError::DimensionMismatch { expected: n, actual: y.len() });
    }
    if fitted.len() != n {
        return Err(StatsError::DimensionMismatch { expected: n, actual: fitted.len() });
    }
    if cov_canonical.nrows() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: cov_canonical.nrows() });
    }
    if cov_canonical.ncols() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: cov_canonical.ncols() });
    }
    let phi_sqrt = phi.sqrt();
    let mut leverage = Vec::with_capacity(n);
    let mut pearson = Vec::with_capacity(n);
    let mut deviance = Vec::with_capacity(n);
    let mut std_p = Vec::with_capacity(n);
    let mut std_d = Vec::with_capacity(n);
    let mut cooks = Vec::with_capacity(n);
    let mut cx_rows = Vec::with_capacity(n);
    let mut w_vec = Vec::with_capacity(n);
    let mut pearson_chi2 = 0.0_f64;

    for (r, (&yi, &fi)) in y.iter().zip(fitted.iter()).enumerate() {
        let (wi, rp, _dev_i, rd) = row_stats(yi, fi);
        w_vec.push(wi);
        let mut cx = vec![0.0_f64; p];
        for (j, cx_j) in cx.iter_mut().enumerate() {
            let mut acc = 0.0_f64;
            for k in 0..p {
                acc += cov_canonical.get(j, k).unwrap_or(0.0) * x.get(r, k).unwrap_or(0.0);
            }
            *cx_j = acc;
        }
        let quad: f64 = (0..p).map(|j| x.get(r, j).unwrap_or(0.0) * cx[j]).sum();
        let hi = (wi * quad).clamp_or_lo(0.0, 0.999_999);
        let omh = (1.0 - hi).max(1e-12);
        leverage.push(hi);
        cx_rows.push(cx);

        if rp.is_finite() {
            pearson_chi2 += rp * rp;
        }
        pearson.push(rp);
        deviance.push(rd);
        let std_denom = phi_sqrt * omh.sqrt();
        std_p.push(rp / std_denom);
        std_d.push(rd / std_denom);
        cooks.push((rp * rp / (phi * (p as f64))) * hi / (omh * omh));
    }

    let se_diag: Vec<f64> = (0..p).map(|j| cov_canonical.get(j, j).unwrap_or(0.0).max(0.0).sqrt()).collect();
    let df_m1 = (n as f64) - (p as f64) - 1.0;
    // One-step DFBETAs with Pearson residuals; `sqrt(w_i) r_P,i = w_i e_i` for working residual `e_i`.
    let mut dfbetas = Vec::with_capacity(n);
    for r in 0..n {
        let hi = leverage[r];
        let omh = (1.0 - hi).max(1e-12);
        let rp = pearson[r];
        let s_del = match dfbeta_scale {
            DfbetaScale::Unit => 1.0,
            DfbetaScale::LeaveOneOutPearson if df_m1 > 0.0 => ((pearson_chi2 - rp * rp / omh).max(0.0) / df_m1).sqrt(),
            DfbetaScale::LeaveOneOutPearson => f64::NAN,
        };
        let mut row = vec![f64::NAN; p];
        if s_del.is_finite() && s_del > 0.0 {
            let scale = w_vec[r].sqrt() * rp / (omh * s_del);
            for j in 0..p {
                if se_diag[j] > 0.0 {
                    row[j] = (cx_rows[r][j] * scale) / se_diag[j];
                }
            }
        }
        dfbetas.push(row);
    }

    Ok(GlmRowDiagnostics {
        leverage,
        pearson_residuals: pearson,
        deviance_residuals: deviance,
        standardized_pearson: std_p,
        standardized_deviance: std_d,
        cooks_distance: cooks,
        dfbetas,
    })
}

/// Compute Pregibon (1981) row-level diagnostics for a fitted Logistic GLM (fixed dispersion, so
/// DFBETAs use unit scale).
pub fn compute_logistic_diagnostics(x: &DenseMatrix, y: &[f64], probs: &[f64], cov_canonical: &DenseMatrix) -> Result<GlmRowDiagnostics, StatsError> {
    compute_glm_row_diagnostics(x, y, probs, cov_canonical, 1.0, DfbetaScale::Unit, |yi, pi| {
        let pc = pi.clamp_or_lo(1e-12, 1.0 - 1e-12);
        let wi = (pc * (1.0 - pc)).max(1e-12);
        let rp = (yi - pi) / wi.sqrt();
        let dev_i = (-2.0 * (yi * pc.ln() + (1.0 - yi) * (1.0 - pc).ln())).max(0.0);
        let rd = if yi >= pi { dev_i.sqrt() } else { -dev_i.sqrt() };
        (wi, rp, dev_i, rd)
    })
}

/// Compute row-level diagnostics for a fitted Poisson or quasi-Poisson GLM (Pregibon 1981;
/// Williams 1987; Davison & Snell 1991).
///
/// `quasi_dispersion` is `None` for a Poisson fit (fixed `phi = 1`) and `Some(phi_hat)` for a
/// quasi-Poisson fit with estimated Pearson dispersion. Standardized Pearson and deviance residuals
/// divide by `sqrt(phi * (1 - h_ii))` matching R's `rstandard(glm_fit, type = "pearson" | "deviance")`,
/// Cook's distance scales by `1 / (phi * p)`, and DFBETAs use the Pearson one-step form with unit
/// scale (Poisson) or leave-one-out Pearson dispersion (quasi-Poisson).
pub fn compute_poisson_diagnostics(
    x: &DenseMatrix,
    y: &[f64],
    mus: &[f64],
    cov_canonical: &DenseMatrix,
    quasi_dispersion: Option<f64>,
) -> Result<GlmRowDiagnostics, StatsError> {
    let (phi, dfbeta_scale) = match quasi_dispersion {
        Some(phi) if phi.is_finite() && phi > 0.0 => (phi, DfbetaScale::LeaveOneOutPearson),
        Some(_) => (1.0, DfbetaScale::LeaveOneOutPearson),
        None => (1.0, DfbetaScale::Unit),
    };
    compute_glm_row_diagnostics(x, y, mus, cov_canonical, phi, dfbeta_scale, poisson_row_stats)
}

/// Poisson (log link) working weight, Pearson residual, unit deviance, and deviance residual (`CB-1590`).
///
/// Uses one consistent vanishing-mean rule across residual and diagnostic tables: when `mui` is
/// non-finite or `<= 0`, returns `(0.0, NaN, NaN, NaN)` without clamping positive rare-event means.
pub(crate) fn poisson_row_stats(yi: f64, mui: f64) -> (f64, f64, f64, f64) {
    if !mui.is_finite() || mui <= 0.0 || !yi.is_finite() {
        return (0.0, f64::NAN, f64::NAN, f64::NAN);
    }
    let rp = (yi - mui) / mui.sqrt();
    let dev_sq = if yi > 0.0 { 2.0 * (yi * (yi / mui).ln() - (yi - mui)) } else { 2.0 * mui };
    let (dev_i, rd) = if dev_sq.is_finite() {
        let d = dev_sq.max(0.0);
        let mag = d.sqrt();
        (d, if yi >= mui { mag } else { -mag })
    } else {
        (f64::NAN, f64::NAN)
    };
    (mui, rp, dev_i, rd)
}

/// Negative Binomial (NB2, log link) working weight, Pearson residual, unit deviance, and deviance
/// residual (`CB-1590`), matching `poisson_row_stats` at the Poisson limit (`theta == +Inf`).
pub(crate) fn negbin_row_stats(yi: f64, mui: f64, theta: f64) -> (f64, f64, f64, f64) {
    if theta.is_infinite() && theta.is_sign_positive() {
        return poisson_row_stats(yi, mui);
    }
    if !mui.is_finite() || mui <= 0.0 || !yi.is_finite() || !theta.is_finite() || theta <= 0.0 {
        return (0.0, f64::NAN, f64::NAN, f64::NAN);
    }
    let var_y = mui * (1.0 + mui / theta);
    let w = (theta * mui) / (theta + mui);
    let rp = if var_y.is_finite() && var_y > 0.0 { (yi - mui) / var_y.sqrt() } else { f64::NAN };
    let dev_sq = if yi > 0.0 {
        2.0 * (yi * (yi / mui).ln() - (yi + theta) * ((yi - mui) / (mui + theta)).ln_1p())
    } else {
        2.0 * theta * (mui / theta).ln_1p()
    };
    let (dev_i, rd) = if dev_sq.is_finite() {
        let d = dev_sq.max(0.0);
        let mag = d.sqrt();
        (d, if yi >= mui { mag } else { -mag })
    } else {
        (f64::NAN, f64::NAN)
    };
    (if w.is_finite() && w > 0.0 { w } else { 0.0 }, rp, dev_i, rd)
}

/// Compute Negative Binomial (NB2, log link) row-level influence diagnostics (leverage, Pearson
/// and deviance residuals, standardized residuals, Cook's distance, and DFBETAs) at dispersion
/// parameter `theta` (`Var(Y) = mu + mu^2 / theta`). The dispersion is treated as estimated, so
/// DFBETAs use the leave-one-out Pearson dispersion. When `theta == +Inf` (Poisson limit),
/// the Poisson row statistics are used with the same DFBETA scale; `NaN`, `-Inf`, or `theta <= 0`
/// returns [`StatsError::InvalidParameter`].
pub fn compute_negbin_diagnostics(
    x: &DenseMatrix,
    y: &[f64],
    mus: &[f64],
    cov_canonical: &DenseMatrix,
    theta: f64,
) -> Result<GlmRowDiagnostics, StatsError> {
    if theta.is_infinite() && theta.is_sign_positive() {
        return compute_glm_row_diagnostics(x, y, mus, cov_canonical, 1.0, DfbetaScale::LeaveOneOutPearson, poisson_row_stats);
    }
    if !theta.is_finite() || theta <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "negbin_theta", value: theta });
    }
    compute_glm_row_diagnostics(x, y, mus, cov_canonical, 1.0, DfbetaScale::LeaveOneOutPearson, |yi, mui| negbin_row_stats(yi, mui, theta))
}

/// Partition fitted logistic probabilities into Hosmer–Lemeshow quantile bins for observed-vs-expected
/// calibration diagnostics (Hosmer & Lemeshow 2000).
#[must_use]
pub fn compute_hosmer_lemeshow_bins(y: &[f64], probs: &[f64], g_groups: usize) -> Vec<HosmerLemeshowBin> {
    let n = y.len();
    if n < 3 || probs.len() != n {
        return Vec::new();
    }
    let mut pairs: Vec<(f64, f64)> = probs.iter().copied().zip(y.iter().copied()).collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));

    struct ProbBlock {
        rep_p: f64,
        sum_p: f64,
        sum_y: f64,
        count: usize,
    }
    let mut blocks: Vec<ProbBlock> = Vec::new();
    for (p, yv) in pairs {
        if let Some(last) = blocks.last_mut()
            && (p - last.rep_p).abs() <= 1.0e-12 * (1.0 + last.rep_p.abs())
        {
            last.sum_p += p;
            last.sum_y += yv;
            last.count += 1;
            continue;
        }
        blocks.push(ProbBlock { rep_p: p, sum_p: p, sum_y: yv, count: 1 });
    }
    if blocks.is_empty() {
        return Vec::new();
    }
    let g = g_groups.min(blocks.len()).max(2);
    let mut out = Vec::with_capacity(g);
    let mut block_idx = 0_usize;
    let mut cum_count = 0_usize;
    for bin_idx in 0..g {
        if block_idx >= blocks.len() {
            break;
        }
        let target = ((bin_idx + 1) * n) as f64 / (g as f64);
        let remaining_bins = g - bin_idx - 1;
        let mut obs1 = NeumaierSum::new();
        let mut exp1 = NeumaierSum::new();
        let mut nb = 0_usize;
        while block_idx < blocks.len() {
            let blk = &blocks[block_idx];
            if nb > 0 {
                let remaining_after = blocks.len() - block_idx;
                if remaining_after <= remaining_bins {
                    break;
                }
                let curr_dist = ((cum_count as f64) - target).abs();
                let next_dist = (((cum_count + blk.count) as f64) - target).abs();
                if next_dist > curr_dist {
                    break;
                }
            }
            exp1.add(blk.sum_p);
            obs1.add(blk.sum_y);
            nb += blk.count;
            cum_count += blk.count;
            block_idx += 1;
        }
        if nb > 0 {
            let o = obs1.total();
            let e = exp1.total();
            let nbf = nb as f64;
            out.push(HosmerLemeshowBin {
                label: format!("Bin {}", out.len() + 1),
                count: nb,
                observed_events: o,
                expected_events: e,
                observed_rate: o / nbf,
                expected_rate: e / nbf,
            });
        }
    }
    out
}

/// Observation variance weighting rule for out-of-sample Linear GLM prediction intervals.
///
/// Under weighted least squares (`Var(Y_i) = sigma^2 / w_i`), the prediction variance for a new
/// observation with weight `w_new` is `MSE / w_new + x_new^T Cov(beta) x_new` (Weisberg 2014).
#[derive(Debug, Clone, Copy)]
pub enum OosPredictionWeight<'a> {
    /// Unweighted OLS (`w_new = 1`).
    Unit,
    /// Explicit per-row positive weights supplied for each out-of-sample row (`None` omits the PI).
    Explicit(&'a [Option<f64>]),
    /// Analytical variance weighting scheme implied by the fitted mean or first continuous predictor.
    Scheme {
        /// Configured GLM analytical weighting scheme.
        scheme: curvebook_doc::WeightingScheme,
        /// First continuous predictor values per out-of-sample row (required for `InverseX` / `InverseX2`).
        x_first: Option<&'a [f64]>,
    },
}

fn resolve_oos_new_weight(rule: OosPredictionWeight<'_>, row: usize, fit: f64) -> Option<f64> {
    match rule {
        OosPredictionWeight::Unit => Some(1.0),
        OosPredictionWeight::Explicit(ws) => ws.get(row).copied().flatten().filter(|w| w.is_finite() && *w > 0.0),
        OosPredictionWeight::Scheme { scheme, x_first } => match scheme {
            curvebook_doc::WeightingScheme::None => Some(1.0),
            curvebook_doc::WeightingScheme::RelativeSquare => {
                (fit.is_finite() && fit != 0.0).then_some(1.0 / (fit * fit)).filter(|w| w.is_finite() && *w > 0.0)
            }
            curvebook_doc::WeightingScheme::Relative => {
                (fit.is_finite() && fit != 0.0).then(|| 1.0 / fit.abs()).filter(|w| w.is_finite() && *w > 0.0)
            }
            curvebook_doc::WeightingScheme::GeneralPowerY(k) => {
                if !k.is_finite() {
                    None
                } else if k == 0.0 {
                    Some(1.0)
                } else if fit.is_finite() && fit != 0.0 {
                    let w = fit.abs().powf(-k);
                    (w.is_finite() && w > 0.0).then_some(w)
                } else {
                    None
                }
            }
            curvebook_doc::WeightingScheme::InverseX => x_first
                .and_then(|xs| xs.get(row).copied())
                .filter(|x| x.is_finite() && *x != 0.0)
                .map(|x| 1.0 / x.abs())
                .filter(|w| w.is_finite() && *w > 0.0),
            curvebook_doc::WeightingScheme::InverseX2 => x_first
                .and_then(|xs| xs.get(row).copied())
                .filter(|x| x.is_finite() && *x != 0.0)
                .map(|x| 1.0 / (x * x))
                .filter(|w| w.is_finite() && *w > 0.0),
            curvebook_doc::WeightingScheme::ObservedSd => None,
        },
    }
}

/// Compute out-of-sample Linear GLM predictions, confidence intervals (for mean response), and
/// prediction intervals (for a new observation at unit weight).
///
/// Rows with non-zero weight on an aliased/non-estimable (`!beta[j].is_finite()`) coefficient
/// yield `NaN` predictions and intervals rather than silently dropping the aliased term.
pub fn predict_linear_oos(
    x_new: &DenseMatrix,
    beta: &[f64],
    cov_beta: &[Vec<f64>],
    mse: f64,
    df_resid: f64,
    confidence: ConfidenceLevel,
) -> Result<Vec<LinearOosPrediction>, StatsError> {
    predict_linear_oos_weighted(x_new, beta, cov_beta, mse, df_resid, confidence, OosPredictionWeight::Unit)
}

fn non_degenerate_interval(fit: f64, half_width: f64) -> (f64, f64) {
    if !fit.is_finite() || !half_width.is_finite() || half_width <= 0.0 {
        return (f64::NAN, f64::NAN);
    }
    let lo = fit - half_width;
    let hi = fit + half_width;
    if lo.is_finite() && hi.is_finite() && lo < hi { (lo, hi) } else { (f64::NAN, f64::NAN) }
}

pub(crate) struct ScaledLinearOosSpec<'a> {
    pub(crate) x_new: &'a DenseMatrix,
    pub(crate) beta: &'a [f64],
    pub(crate) cov_scaled: &'a DenseMatrix,
    pub(crate) cov_sd_exp: i32,
    pub(crate) residual_sd: f64,
    pub(crate) df_resid: f64,
    pub(crate) exact_fit: bool,
    pub(crate) confidence: ConfidenceLevel,
    pub(crate) weight_rule: OosPredictionWeight<'a>,
}

/// Scale-safe out-of-sample Linear GLM prediction using factored covariance `(2^cov_sd_exp)^2 * cov_scaled`
/// and `residual_sd`, preventing `SE (fit) = 0` / `[fit, fit]` underflow at `1e-170` or overflow at
/// `1e160` and omitting degenerate zero-width CIs/PIs on exact zero-residual fits.
pub(crate) fn predict_linear_oos_scaled(spec: &ScaledLinearOosSpec<'_>) -> Result<Vec<LinearOosPrediction>, StatsError> {
    let ScaledLinearOosSpec { x_new, beta, cov_scaled, cov_sd_exp, residual_sd, df_resid, exact_fit, confidence, weight_rule } = *spec;
    let p = x_new.ncols();
    if beta.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: beta.len() });
    }
    if cov_scaled.nrows() != p || cov_scaled.ncols() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: cov_scaled.nrows() });
    }
    let t_crit = student_t_two_sided_isf(confidence.alpha(), df_resid.max(1.0))?;
    let mut out = Vec::with_capacity(x_new.nrows());
    for r in 0..x_new.nrows() {
        let mut non_estimable = false;
        let mut fit = 0.0_f64;
        let mut var_fit_s = 0.0_f64;
        for (j, &beta_j) in beta.iter().enumerate() {
            let xj = x_new.get(r, j).unwrap_or(0.0);
            if !xj.is_finite() || (!beta_j.is_finite() && xj != 0.0) {
                non_estimable = true;
                break;
            }
            if beta_j.is_finite() {
                fit += xj * beta_j;
            }
            for (k, &beta_k) in beta.iter().enumerate() {
                let xk = x_new.get(r, k).unwrap_or(0.0);
                if !xk.is_finite() || (!beta_k.is_finite() && xk != 0.0) {
                    non_estimable = true;
                    break;
                }
                let cjk = cov_scaled.get(j, k).unwrap_or(0.0);
                if !cjk.is_finite() {
                    if xj != 0.0 && xk != 0.0 {
                        non_estimable = true;
                        break;
                    }
                    continue;
                }
                var_fit_s += xj * cjk * xk;
            }
            if non_estimable {
                break;
            }
        }
        if non_estimable || !fit.is_finite() || !var_fit_s.is_finite() {
            out.push(LinearOosPrediction { fit: f64::NAN, se_fit: f64::NAN, ci: (f64::NAN, f64::NAN), pi: (f64::NAN, f64::NAN) });
            continue;
        }
        let se_fit = if exact_fit { 0.0 } else { scale_pow2(var_fit_s.max(0.0).sqrt(), cov_sd_exp) };
        let ci = if exact_fit { (f64::NAN, f64::NAN) } else { non_degenerate_interval(fit, t_crit * se_fit) };
        let pi = if !exact_fit && let Some(w_new) = resolve_oos_new_weight(weight_rule, r, fit) {
            let sd_new = if residual_sd.is_finite() && residual_sd >= 0.0 { residual_sd / w_new.sqrt() } else { f64::NAN };
            if sd_new.is_finite() && se_fit.is_finite() { non_degenerate_interval(fit, t_crit * sd_new.hypot(se_fit)) } else { (f64::NAN, f64::NAN) }
        } else {
            (f64::NAN, f64::NAN)
        };
        out.push(LinearOosPrediction { fit, se_fit, ci, pi });
    }
    Ok(out)
}

/// Compute out-of-sample Linear GLM predictions, confidence intervals (for mean response), and
/// prediction intervals accounting for WLS observation weighting (`Var(Y_new) = MSE / w_new`).
///
/// Rows whose new-observation weight is unknown or non-positive retain valid `fit`, `se_fit`, and
/// `ci` while leaving `pi` as `(NaN, NaN)` rather than silently assuming unit weight (CB-1581).
pub fn predict_linear_oos_weighted(
    x_new: &DenseMatrix,
    beta: &[f64],
    cov_beta: &[Vec<f64>],
    mse: f64,
    df_resid: f64,
    confidence: ConfidenceLevel,
    weight_rule: OosPredictionWeight<'_>,
) -> Result<Vec<LinearOosPrediction>, StatsError> {
    let p = x_new.ncols();
    if beta.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: beta.len() });
    }
    if cov_beta.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: cov_beta.len() });
    }
    if let Some(bad_row) = cov_beta.iter().find(|row| row.len() != p) {
        return Err(StatsError::DimensionMismatch { expected: p, actual: bad_row.len() });
    }
    let max_cov = cov_beta.iter().flat_map(|row| row.iter()).filter(|v| v.is_finite()).map(|v| v.abs()).fold(0.0_f64, f64::max);
    let half_exp = if max_cov > 0.0 && !max_cov.is_normal() { pow2_scale_exp(max_cov) / 2 } else { 0 };
    let mut cov_s = Vec::with_capacity(p * p);
    for row in cov_beta {
        for &v in row {
            cov_s.push(if v.is_finite() { scale_pow2(scale_pow2(v, half_exp), half_exp) } else { v });
        }
    }
    let cov_scaled = DenseMatrix::from_row_major(p, p, cov_s)?;
    let residual_sd = if mse.is_finite() && mse > 0.0 { mse.sqrt() } else { 0.0 };
    let exact_fit = mse <= 0.0 && max_cov <= 0.0;
    predict_linear_oos_scaled(&ScaledLinearOosSpec {
        x_new,
        beta,
        cov_scaled: &cov_scaled,
        cov_sd_exp: -half_exp,
        residual_sd,
        df_resid,
        exact_fit,
        confidence,
        weight_rule,
    })
}

fn predict_glm_eta_se(x_new: &DenseMatrix, beta: &[f64], cov_beta: &DenseMatrix) -> Result<Vec<(f64, f64)>, StatsError> {
    let p = x_new.ncols();
    if beta.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: beta.len() });
    }
    if cov_beta.nrows() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: cov_beta.nrows() });
    }
    if cov_beta.ncols() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: cov_beta.ncols() });
    }
    let mut out = Vec::with_capacity(x_new.nrows());
    for r in 0..x_new.nrows() {
        let mut eta = 0.0_f64;
        let mut var_eta = 0.0_f64;
        let mut abs_sum = 0.0_f64;
        let mut var_valid = true;
        for (j, &beta_j) in beta.iter().enumerate() {
            let xj = x_new.get(r, j).unwrap_or(0.0);
            eta += xj * beta_j;
            for k in 0..p {
                let xk = x_new.get(r, k).unwrap_or(0.0);
                let cjk = cov_beta.get(j, k).unwrap_or(0.0);
                let term = xj * cjk * xk;
                if !term.is_finite() {
                    var_valid = false;
                } else {
                    var_eta += term;
                    abs_sum += term.abs();
                }
            }
        }
        let se_eta = if !var_valid || !var_eta.is_finite() {
            f64::NAN
        } else if var_eta < 0.0 {
            if var_eta.abs() <= 64.0 * f64::EPSILON * abs_sum { 0.0 } else { f64::NAN }
        } else {
            var_eta.sqrt()
        };
        out.push((eta, se_eta));
    }
    Ok(out)
}

/// Compute out-of-sample Logistic GLM predicted probabilities and link-scale back-transformed CIs.
pub fn predict_logistic_oos(
    x_new: &DenseMatrix,
    beta: &[f64],
    cov_beta: &DenseMatrix,
    cutoff: f64,
    confidence: ConfidenceLevel,
) -> Result<Vec<LogisticOosPrediction>, StatsError> {
    let eta_se = predict_glm_eta_se(x_new, beta, cov_beta)?;
    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    let logistic = |eta: f64| -> f64 { 1.0 / (1.0 + (-eta.clamp_or_lo(-50.0, 50.0)).exp()) };
    Ok(eta_se
        .into_iter()
        .map(|(eta, se_eta)| {
            let prob = if eta.is_finite() { logistic(eta) } else { f64::NAN };
            let prob_ci = if eta.is_finite() && se_eta.is_finite() && se_eta > 0.0 {
                let lo = logistic(eta - z_crit * se_eta);
                let hi = logistic(eta + z_crit * se_eta);
                if lo.is_finite() && hi.is_finite() && lo < hi && !values_equal_within_rounding(lo, hi) { (lo, hi) } else { (f64::NAN, f64::NAN) }
            } else {
                (f64::NAN, f64::NAN)
            };
            LogisticOosPrediction {
                eta,
                se_eta,
                probability: prob,
                prob_ci,
                predicted_class: if !prob.is_finite() {
                    f64::NAN
                } else if prob >= cutoff {
                    1.0
                } else {
                    0.0
                },
            }
        })
        .collect())
}

/// Compute out-of-sample Poisson GLM expected counts / rates and log-link back-transformed CIs.
pub fn predict_poisson_oos(
    x_new: &DenseMatrix,
    beta: &[f64],
    cov_beta: &DenseMatrix,
    crit_val: f64,
) -> Result<Vec<PoissonOosPrediction>, StatsError> {
    let eta_se = predict_glm_eta_se(x_new, beta, cov_beta)?;
    Ok(eta_se
        .into_iter()
        .map(|(eta, se_eta)| {
            let rate = if eta.is_finite() { eta.clamp_or_lo(-500.0, 500.0).exp() } else { f64::NAN };
            let rate_ci = if eta.is_finite() && se_eta.is_finite() && se_eta > 0.0 && crit_val.is_finite() && crit_val > 0.0 {
                let lo = (eta - crit_val * se_eta).clamp_or_lo(-500.0, 500.0).exp();
                let hi = (eta + crit_val * se_eta).clamp_or_lo(-500.0, 500.0).exp();
                if lo.is_finite() && hi.is_finite() && lo < hi && !values_equal_within_rounding(lo, hi) { (lo, hi) } else { (f64::NAN, f64::NAN) }
            } else {
                (f64::NAN, f64::NAN)
            };
            PoissonOosPrediction { eta, se_eta, rate, rate_ci }
        })
        .collect())
}

//! Standalone simple logistic regression on single-subcolumn `XY` tables with binary outcomes
//! $Y_i \in \{0, 1\}$.
//!
//! Fits the single-predictor binomial logit model
//! $\ln\!\left(\frac{P(Y=1 \mid X)}{1 - P(Y=1 \mid X)}\right) = \beta_0 + \beta_1 X$
//! via Newton–Raphson / Fisher scoring IRLS, computes asymptotic standard errors, Wald $Z$-tests,
//! likelihood-ratio $G^2$ test, exact profile-likelihood confidence intervals for $\beta_0$,
//! $\beta_1$, odds ratios $e^{\beta_0}, e^{\beta_1}$, and $X_{50} = -\beta_0 / \beta_1$,
//! goodness-of-fit metrics (deviance, $\text{AIC}_c$, Tjur's $R^2$, Cox–Snell $R^2$), empirical
//! ROC/AUC with DeLong SE/CI, row-level classification and out-of-sample `(X_new, blank Y)`
//! predictions, sigmoid probability curve overlays, and explicit collinearity / separation
//! diagnostics.
//!
//! References:
//! - Hosmer, D. W., Lemeshow, S., & Sturdivant, R. X. (2013). *Applied Logistic Regression*
//!   (3rd ed.). Hoboken, NJ: Wiley. `doi:10.1002/9781118548387`.
//! - McCullagh, P., & Nelder, J. A. (1989). *Generalized Linear Models* (2nd ed.). London:
//!   Chapman & Hall.
//! - Tjur, T. (2009). Coefficients of determination in logistic regression models—A new proposal:
//!   The coefficient of discrimination. *The American Statistician*, 63(4), 366-372.
//!   `doi:10.1198/tast.2009.08210`.
//! - Albert, A., & Anderson, J. A. (1984). On the existence of maximum likelihood estimates in
//!   logistic regression models. *Biometrika*, 71(1), 1-10. `doi:10.1093/biomet/71.1.1`.
//! - Heinze, G., & Schemper, M. (2002). A solution to the problem of separation in logistic
//!   regression. *Statistics in Medicine*, 21(16), 2409-2419. `doi:10.1002/sim.1047`.
//! - Venzon, D. J., & Moolgavkar, S. H. (1988). A method for computing profile-likelihood-based
//!   confidence intervals. *Journal of the Royal Statistical Society: Series C*, 37(1), 87-94.
//!   `doi:10.2307/2347496`.
//! - DeLong, E. R., DeLong, D. M., & Clarke-Pearson, D. L. (1988). Comparing the areas under two
//!   or more correlated receiver operating characteristic curves: A nonparametric approach.
//!   *Biometrics*, 44(3), 837-845. `doi:10.2307/2531595`.
//! - Chen, W., Samuelson, F. W., Gallas, B. D., Kang, L., Sahiner, B., & Petrick, N. (2013).
//!   On the assessment of the added value of new predictive biomarkers. *BMC Medical Research
//!   Methodology*, 13, 98. `doi:10.1186/1471-2288-13-98`.

mod sheet;

pub use sheet::run_simple_logistic_analysis;

use curvebook_doc::{CiBound, ResultCell};
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{chi2_sf, norm_two_sided_isf, norm_two_sided_p};
use curvebook_math::sum::{NeumaierSum, SummaryMoments, scaled_norm2, scaled_sum_squares, varies_only_by_rounding};
use serde::{Deserialize, Serialize};

use crate::regression::eta_step::EtaStepLimit;
use curvebook_stats_categorical::roc::{RocCiMethod, RocCurveReport, RocEvaluationProvenance, roc_curve_analysis_with_provenance};
use curvebook_stats_core::common::values_equal_within_rounding;
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::primitives::regression::solve_profile_ci_bound;

// ============================================================================
// Typed Outputs
// ============================================================================

/// Exact geometric separation and collinearity classification for 1D binary logistic regression
/// (Albert & Anderson 1984; Heinze & Schemper 2002).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SimpleLogisticSeparation {
    /// Predictor ranges for $Y=0$ and $Y=1$ strictly overlap; a unique finite MLE exists.
    None,
    /// Predictor $X$ is constant across all observations (collinear with the intercept).
    Collinear,
    /// All $Y=1$ observations lie strictly on one side of all $Y=0$ observations ($\hat{\beta}_1 \to \pm\infty$).
    CompleteSeparation,
    /// $Y=0$ and $Y=1$ ranges meet only at a single boundary $X$ value without strictly overlapping ($\hat{\beta}_1 \to \pm\infty$).
    QuasiCompleteSeparation,
}

impl SimpleLogisticSeparation {
    /// Short human-readable status label for tables and summaries.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None (overlap; finite MLE exists)",
            Self::Collinear => "Collinearity (constant X)",
            Self::CompleteSeparation => "Perfect (complete) separation",
            Self::QuasiCompleteSeparation => "Quasi-perfect separation",
        }
    }

    /// Plain-language diagnostic explanation citing Albert & Anderson (1984) and Heinze & Schemper (2002).
    #[must_use]
    pub const fn explanation(self) -> &'static str {
        match self {
            Self::None => "Predictor ranges for Y=0 and Y=1 overlap; Newton-Raphson IRLS converged to a unique finite MLE.",
            Self::Collinear => {
                "All observed X values are identical, making X collinear with the intercept; slope beta_1 is unidentifiable (Heinze & Schemper 2002)."
            }
            Self::CompleteSeparation => {
                "Perfect (complete) separation detected: a single X threshold separates Y=0 and Y=1 with zero overlap, so the unpenalized MLE diverges to infinity (Albert & Anderson 1984; Heinze & Schemper 2002). Parameter estimates are suppressed rather than reporting diverging values."
            }
            Self::QuasiCompleteSeparation => {
                "Quasi-perfect separation detected: Y=0 and Y=1 meet only at a single boundary X value without strictly overlapping, so the unpenalized MLE diverges to infinity (Albert & Anderson 1984; Heinze & Schemper 2002). Parameter estimates are suppressed rather than reporting diverging values."
            }
        }
    }
}

/// Asymmetrical profile-likelihood confidence interval whose lower or upper bound may be open
/// (unbounded) when the profile log-likelihood does not cross the critical threshold.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProfileCi {
    /// Finite lower confidence limit, or `None` when unbounded below.
    pub lower: Option<f64>,
    /// Finite upper confidence limit, or `None` when unbounded above.
    pub upper: Option<f64>,
}

impl ProfileCi {
    /// Unbounded interval `(-Inf, +Inf)`.
    pub const OPEN: Self = Self { lower: None, upper: None };

    /// Convert to a [`ResultCell::ConfidenceInterval`] preserving open bounds cleanly.
    #[must_use]
    pub fn to_result_cell(self) -> ResultCell {
        let lower = match self.lower {
            Some(v) if v.is_finite() => CiBound::Finite(v),
            _ => CiBound::Open,
        };
        let upper = match self.upper {
            Some(v) if v.is_finite() => CiBound::Finite(v),
            _ => CiBound::Open,
        };
        ResultCell::ConfidenceInterval { lower, upper }
    }
}

/// Row-level classification and predicted-probability record for observed `(X_i, Y_i)` and
/// appended out-of-sample `(X_new, blank Y)` rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimpleLogisticRowPrediction {
    /// Zero-based row index in the source `DataSheet`.
    pub row_index: usize,
    /// Predictor value $X_i$ (or $X_{\text{new}}$).
    pub x: f64,
    /// Observed binary outcome $Y_i \in \{0, 1\}$, or `None` for appended `(X_new, blank Y)` rows.
    pub observed_y: Option<f64>,
    /// Predicted event probability $\hat{P}(Y=1 \mid X) = \sigma(\hat{\beta}_0 + \hat{\beta}_1 X)$.
    pub predicted_prob: f64,
    /// Inverse-logit two-sided confidence interval `(lower, upper)` in `(0, 1)` for $P(Y=1 \mid X)$.
    pub prob_ci: (f64, f64),
    /// Predicted binary class (`1` if `predicted_prob >= cutoff`, else `0`).
    pub predicted_class: u8,
    /// `true` when this row had a blank `Y` cell and was automatically predicted out-of-sample.
    pub is_unknown_row: bool,
}

/// Complete standalone simple logistic regression output for one `XY` dataset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimpleLogisticResult {
    /// Number of complete `(X, Y)` observations entering the fit.
    pub n: usize,
    /// Number of positive events (`Y == 1`).
    pub n_events: usize,
    /// Number of non-events (`Y == 0`).
    pub n_non_events: usize,
    /// `true` when IRLS converged to a unique finite MLE without separation or collinearity.
    pub converged: bool,
    /// Exact collinearity / separation diagnostic.
    pub separation: SimpleLogisticSeparation,
    /// Estimated intercept $\hat{\beta}_0$ (`NaN` under separation/collinearity).
    pub beta0: f64,
    /// Estimated slope $\hat{\beta}_1$ (`NaN` under separation/collinearity).
    pub beta1: f64,
    /// Asymptotic Fisher-information standard error of $\hat{\beta}_0$.
    pub se_beta0: f64,
    /// Asymptotic Fisher-information standard error of $\hat{\beta}_1$.
    pub se_beta1: f64,
    /// Asymptotic covariance $\widehat{\mathrm{Cov}}(\hat{\beta}_0, \hat{\beta}_1)$.
    pub cov_01: f64,
    /// Wald $Z$-statistic $\hat{\beta}_0 / \mathrm{SE}(\hat{\beta}_0)$.
    pub wald_z_beta0: f64,
    /// Two-sided Wald $P$-value for $H_0: \beta_0 = 0$.
    pub wald_p_beta0: f64,
    /// Wald $Z$-statistic $\hat{\beta}_1 / \mathrm{SE}(\hat{\beta}_1)$.
    pub wald_z_beta1: f64,
    /// Two-sided Wald $P$-value for $H_0: \beta_1 = 0$.
    pub wald_p_beta1: f64,
    /// Asymmetrical profile-likelihood CI for $\beta_0$.
    pub profile_ci_beta0: ProfileCi,
    /// Asymmetrical profile-likelihood CI for $\beta_1$.
    pub profile_ci_beta1: ProfileCi,
    /// Baseline odds $e^{\hat{\beta}_0}$ at $X = 0$.
    pub odds_ratio_beta0: f64,
    /// Per-unit odds ratio $e^{\hat{\beta}_1}$.
    pub odds_ratio_beta1: f64,
    /// Propagated profile-likelihood CI for $e^{\beta_0}$.
    pub odds_ratio_ci_beta0: ProfileCi,
    /// Propagated profile-likelihood CI for $e^{\beta_1}$.
    pub odds_ratio_ci_beta1: ProfileCi,
    /// Predictor value $X_{50} = -\hat{\beta}_0 / \hat{\beta}_1$ where $\hat{P}(Y=1 \mid X_{50}) = 0.5$ (`None` when $\hat{\beta}_1 = 0$ or separated).
    pub x50: Option<f64>,
    /// Asymmetrical profile-likelihood CI for $X_{50}$ (open/unbounded when $G^2 \le \chi^2_{1, 1-\alpha}$).
    pub x50_profile_ci: ProfileCi,
    /// Null (intercept-only) log-likelihood $\ell_0$.
    pub log_lik_null: f64,
    /// Fitted model log-likelihood $\ell(\hat{\beta}_0, \hat{\beta}_1)$.
    pub log_lik_model: f64,
    /// Null deviance $D_0 = -2 \ell_0$.
    pub deviance_null: f64,
    /// Model residual deviance $D_1 = -2 \ell(\hat{\beta})$.
    pub deviance_model: f64,
    /// Likelihood-ratio test statistic $G^2 = D_0 - D_1 \sim \chi^2_1$.
    pub lr_chi2: f64,
    /// Likelihood-ratio degrees of freedom (`1.0`).
    pub lr_df: f64,
    /// Upper-tail $\chi^2_1$ likelihood-ratio $P$-value for $H_0: \beta_1 = 0$.
    pub lr_p: f64,
    /// Akaike Information Criterion $D_1 + 2k$ ($k = 2$).
    pub aic: f64,
    /// Small-sample corrected $\text{AIC}_c = \text{AIC} + \frac{2k(k+1)}{N - k - 1}$ (`+Inf` when $N \le 3$).
    pub aicc: f64,
    /// Bayesian Information Criterion $D_1 + k \ln N$.
    pub bic: f64,
    /// Tjur's (2009) coefficient of discrimination $\bar{\hat{p}}_{Y=1} - \bar{\hat{p}}_{Y=0}$.
    pub tjur_r2: f64,
    /// Cox–Snell generalized $R^2 = 1 - \exp(-G^2 / N)$.
    pub cox_snell_r2: f64,
    /// Nagelkerke normalized $R^2$.
    pub nagelkerke_r2: f64,
    /// McFadden pseudo-$R^2 = 1 - D_1 / D_0$.
    pub mcfadden_r2: f64,
    /// Empirical ROC curve over apparent (in-sample) fitted probabilities; inferential DeLong SE,
    /// CI, and `AUC = 0.5` *P*-value are omitted (`SC-A1.10`, Chen et al. 2013).
    pub roc: Option<RocCurveReport>,
    /// Classification cutoff probability in `(0, 1)`.
    pub classification_cutoff: f64,
    /// True positives at `classification_cutoff`.
    pub tp: usize,
    /// True negatives at `classification_cutoff`.
    pub tn: usize,
    /// False positives at `classification_cutoff`.
    pub fp: usize,
    /// False negatives at `classification_cutoff`.
    pub fn_count: usize,
    /// Overall classification accuracy `(TP + TN) / N`.
    pub accuracy: f64,
    /// Sensitivity `TP / (TP + FN)`.
    pub sensitivity: f64,
    /// Specificity `TN / (TN + FP)`.
    pub specificity: f64,
    /// Per-row predicted probabilities and CIs for observed rows plus appended `(X_new, blank Y)` rows.
    pub row_predictions: Vec<SimpleLogisticRowPrediction>,
}

// ============================================================================
// Core Numerics
// ============================================================================

#[inline]
fn logistic_sigmoid(eta: f64) -> f64 {
    if eta >= 0.0 {
        let z = (-eta).exp();
        1.0 / (1.0 + z)
    } else {
        let z = eta.exp();
        z / (1.0 + z)
    }
}

#[inline]
fn logistic_row_terms_1d(eta: f64, yi: f64) -> (f64, f64, f64) {
    if eta >= 0.0 {
        let e = (-eta).exp();
        let inv = 1.0 / (1.0 + e);
        let mu = inv;
        let one_minus_mu = e * inv;
        let ll_i = if yi == 1.0 { 0.0 } else { (yi - 1.0) * eta } - e.ln_1p();
        let resid = if yi == 1.0 { one_minus_mu } else { -mu };
        (ll_i, resid, mu * one_minus_mu)
    } else {
        let e = eta.exp();
        let inv = 1.0 / (1.0 + e);
        let mu = e * inv;
        let one_minus_mu = inv;
        let ll_i = if yi == 0.0 { 0.0 } else { yi * eta } - e.ln_1p();
        let resid = if yi == 1.0 { one_minus_mu } else { -mu };
        (ll_i, resid, mu * one_minus_mu)
    }
}

/// Numerically stable Bernoulli log-likelihood $\sum [y_i \eta_i - \ln(1 + e^{\eta_i})]$.
fn log_likelihood(x: &[f64], y: &[f64], beta0: f64, beta1: f64) -> f64 {
    let mut ll = NeumaierSum::new();
    for (&xi, &yi) in x.iter().zip(y.iter()) {
        let eta = beta0 + beta1 * xi;
        if !eta.is_finite() {
            return f64::NEG_INFINITY;
        }
        let (ll_i, _, _) = logistic_row_terms_1d(eta, yi);
        if !ll_i.is_finite() {
            return f64::NEG_INFINITY;
        }
        ll.add(ll_i);
    }
    ll.total()
}

/// Detect exact collinearity, complete separation, or quasi-complete separation in 1D logistic regression.
fn detect_separation(x: &[f64], y: &[f64]) -> SimpleLogisticSeparation {
    if varies_only_by_rounding(x) {
        return SimpleLogisticSeparation::Collinear;
    }
    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut min_x0 = f64::INFINITY;
    let mut max_x0 = f64::NEG_INFINITY;
    let mut min_x1 = f64::INFINITY;
    let mut max_x1 = f64::NEG_INFINITY;
    for (&xi, &yi) in x.iter().zip(y.iter()) {
        x_min = x_min.min(xi);
        x_max = x_max.max(xi);
        if yi == 0.0 {
            min_x0 = min_x0.min(xi);
            max_x0 = max_x0.max(xi);
        } else {
            min_x1 = min_x1.min(xi);
            max_x1 = max_x1.max(xi);
        }
    }
    let scale = x_min.abs().max(x_max.abs());
    let half_span = 0.5 * x_max - 0.5 * x_min;
    if !half_span.is_finite() || half_span <= 0.5e-12 * scale {
        return SimpleLogisticSeparation::Collinear;
    }
    // Use local boundary tolerances rather than `1e-12 * (x_max - x_min)` so a single distant
    // non-separating observation (e.g. `x_far = 1e14`) never inflates the tie tolerance into a
    // false quasi-complete separation verdict.
    let tol_01 = 16.0 * f64::EPSILON * max_x0.abs().max(min_x1.abs());
    let tol_10 = 16.0 * f64::EPSILON * max_x1.abs().max(min_x0.abs());
    if max_x0 + tol_01 < min_x1 || max_x1 + tol_10 < min_x0 {
        return SimpleLogisticSeparation::CompleteSeparation;
    }
    if max_x0 <= min_x1 + tol_01 || max_x1 <= min_x0 + tol_10 {
        return SimpleLogisticSeparation::QuasiCompleteSeparation;
    }
    SimpleLogisticSeparation::None
}

/// Standardized IRLS fit parameters retained for shift- and scale-invariant predictions,
/// log-likelihood evaluation, and profile-likelihood confidence intervals.
pub(super) struct StandardizedLogisticFit {
    center0: f64,
    shift_w: f64,
    mean_x: f64,
    sd_x: f64,
    z: Vec<f64>,
    pub(super) t0: f64,
    pub(super) t1: f64,
    s00: f64,
    s01: f64,
    s11: f64,
    beta0: f64,
    beta1: f64,
    se_beta0: f64,
    se_beta1: f64,
    cov01: f64,
    converged: bool,
}

impl StandardizedLogisticFit {
    fn failed() -> Self {
        Self {
            center0: f64::NAN,
            shift_w: f64::NAN,
            mean_x: f64::NAN,
            sd_x: f64::NAN,
            z: Vec::new(),
            t0: f64::NAN,
            t1: f64::NAN,
            s00: f64::NAN,
            s01: f64::NAN,
            s11: f64::NAN,
            beta0: f64::NAN,
            beta1: f64::NAN,
            se_beta0: f64::NAN,
            se_beta1: f64::NAN,
            cov01: f64::NAN,
            converged: false,
        }
    }
}

struct WeightedMoments1d {
    w_norm_sum: f64,
    w_sum: f64,
    u_bar: f64,
    sc_sq: f64,
    ssq: f64,
}

fn robust_center_scale_1d(x: &[f64]) -> Option<(f64, f64, Vec<f64>)> {
    let n = x.len();
    let nf = n as f64;
    let mut sorted = x.to_vec();
    sorted.sort_by(f64::total_cmp);
    let med = if n % 2 == 1 { sorted[n / 2] } else { 0.5 * sorted[n / 2 - 1] + 0.5 * sorted[n / 2] };
    let devs: Vec<f64> = x.iter().map(|&xi| xi - med).collect();
    let (center0, scale0) = if devs.iter().all(|d| d.is_finite()) {
        let mut abs_devs: Vec<f64> = devs.iter().map(|d| d.abs()).collect();
        abs_devs.sort_by(f64::total_cmp);
        let q75 = abs_devs[(3 * (n - 1)) / 4];
        let s = if q75.is_finite() && q75 > 0.0 { q75 } else { scaled_norm2(&devs) / nf.sqrt() };
        (med, s)
    } else {
        let mom = SummaryMoments::from_slice(x).ok()?;
        (mom.mean, mom.population_sd())
    };
    if !center0.is_finite() || !scale0.is_finite() || scale0 <= 0.0 {
        return None;
    }
    let u = x
        .iter()
        .map(|&xi| {
            let d = xi - center0;
            if d.is_finite() { d / scale0 } else { xi / scale0 - center0 / scale0 }
        })
        .collect();
    Some((center0, scale0, u))
}

fn active_weighted_moments_1d(u: &[f64], weights: &[f64], w_max: f64, weighted_devs: &mut Vec<f64>) -> Option<WeightedMoments1d> {
    let mut wn_sum_acc = NeumaierSum::new();
    let mut u_w_acc = NeumaierSum::new();
    for (&ui, &w_i) in u.iter().zip(weights.iter()) {
        if w_i > 0.0 {
            let wn = w_i / w_max;
            wn_sum_acc.add(wn);
            u_w_acc.add(wn * ui);
        }
    }
    let w_norm_sum = wn_sum_acc.total();
    let w_sum = w_max * w_norm_sum;
    if !w_norm_sum.is_finite() || w_norm_sum <= 0.0 || !w_sum.is_finite() || w_sum <= 0.0 {
        return None;
    }
    let u_bar = u_w_acc.total() / w_norm_sum;
    if !u_bar.is_finite() {
        return None;
    }
    weighted_devs.clear();
    for (&ui, &w_i) in u.iter().zip(weights.iter()) {
        if w_i > 0.0 {
            weighted_devs.push((w_i / w_max).sqrt() * (ui - u_bar));
        }
    }
    let (sc_sq, ssq) = scaled_sum_squares(weighted_devs.iter().copied());
    if !sc_sq.is_finite() || sc_sq <= 0.0 || !ssq.is_finite() || ssq <= 0.0 {
        return None;
    }
    Some(WeightedMoments1d { w_norm_sum, w_sum, u_bar, sc_sq, ssq })
}

fn active_eta_jump_1d(u: &[f64], y: &[f64], etas: &[f64], step: (f64, f64)) -> Option<f64> {
    let mut jump = 0.0_f64;
    for i in 0..u.len() {
        let d_eta = step.0 + step.1 * u[i];
        if !d_eta.is_finite() {
            return None;
        }
        let eta_i = etas[i];
        let saturated_match = (y[i] == 0.0 && eta_i < -40.0 && eta_i + d_eta < -40.0) || (y[i] == 1.0 && eta_i > 40.0 && eta_i + d_eta > 40.0);
        if !saturated_match {
            jump = jump.max(d_eta.abs());
        }
    }
    Some(jump)
}

fn recenter_standardized_fit(base_scale: (f64, f64), u: &[f64], y: &[f64], theta: (f64, f64), converged: bool) -> StandardizedLogisticFit {
    let (center0, scale0) = base_scale;
    let (t0, t1) = theta;
    let mut weights = vec![0.0_f64; u.len()];
    let mut w_max = 0.0_f64;
    for i in 0..u.len() {
        let eta = t0 + t1 * u[i];
        if !eta.is_finite() {
            return StandardizedLogisticFit::failed();
        }
        let (_, _, w) = logistic_row_terms_1d(eta, y[i]);
        weights[i] = w;
        if w > w_max {
            w_max = w;
        }
    }
    if !w_max.is_finite() || w_max <= 0.0 {
        return StandardizedLogisticFit::failed();
    }
    let mut weighted_devs = Vec::with_capacity(u.len());
    let Some(wm) = active_weighted_moments_1d(u, &weights, w_max, &mut weighted_devs) else {
        return StandardizedLogisticFit::failed();
    };
    let u_sd_w = wm.sc_sq * (wm.ssq / wm.w_norm_sum).sqrt();
    let shift_w = scale0 * wm.u_bar;
    let mean_x = center0 + shift_w;
    let sd_x = scale0 * u_sd_w;
    if !shift_w.is_finite() || !mean_x.is_finite() || !sd_x.is_finite() || sd_x <= 0.0 {
        return StandardizedLogisticFit::failed();
    }
    let z: Vec<f64> = u.iter().map(|&ui| (ui - wm.u_bar) / u_sd_w).collect();
    let t0_w = t0 + t1 * wm.u_bar;
    let t1_w = t1 * u_sd_w;
    let s00 = 1.0 / wm.w_sum;
    let s01 = 0.0_f64;
    let s11 = 1.0 / wm.w_sum;

    // Back-transform: beta1 = t1_w / sd_x, beta0 = t0_w - mean_x * beta1.
    // Normalize the intercept Jacobian row `[1, a]` by `hypot(1, a)` and divide `sqrt(s11)` by
    // `sd_x` directly so extreme predictor scales (`sd_x ~ 1e±160`, `|mean_x/sd_x| > 1e154`)
    // never overflow or underflow `se_beta0`, `se_beta1`, or Wald statistics.
    let a = -mean_x / sd_x;
    let beta1 = t1_w / sd_x;
    let beta0 = t0_w + a * t1_w;
    let norm_a = 1.0_f64.hypot(a);
    let c0 = 1.0 / norm_a;
    let c1 = a / norm_a;
    let quad0 = c0 * c0 * s00 + c1 * c1 * s11;
    let se_beta0 = if quad0.is_finite() { norm_a * quad0.max(0.0).sqrt() } else { f64::NAN };
    let se_beta1 = if s11.is_finite() { s11.max(0.0).sqrt() / sd_x } else { f64::NAN };
    let cov01 = (a * s11) / sd_x;
    StandardizedLogisticFit {
        center0,
        shift_w,
        mean_x,
        sd_x,
        z,
        t0: t0_w,
        t1: t1_w,
        s00,
        s01,
        s11,
        beta0,
        beta1,
        se_beta0,
        se_beta1,
        cov01,
        converged,
    }
}

/// Exact 2-parameter Newton-Raphson / Fisher scoring IRLS using robust bulk centering, exact
/// active-weight diagonalized 2x2 Fisher steps (eliminating `I_00 * I_11 - I_01^2` cancellation on
/// distant-X predictors), adaptive [`EtaStepLimit`], and final re-centering on the active weighted
/// mean and SD so downstream SEs, predictions, and profile CIs remain cancellation-free.
fn fit_irls_standardized(x: &[f64], y: &[f64], n_events: usize) -> StandardizedLogisticFit {
    let n = x.len();
    let nf = n as f64;
    let Some((center0, scale0, u)) = robust_center_scale_1d(x) else {
        return StandardizedLogisticFit::failed();
    };

    let p_bar = (n_events as f64) / nf;
    let mut t0 = (p_bar / (1.0 - p_bar)).ln();
    let mut t1 = 0.0_f64;
    let mut ll_curr = log_likelihood(&u, y, t0, t1);
    let mut converged = false;
    let mut step_limit = EtaStepLimit::new(10.0);
    let mut etas = vec![0.0_f64; n];
    let mut resids = vec![0.0_f64; n];
    let mut weights = vec![0.0_f64; n];
    let mut weighted_devs = Vec::with_capacity(n);

    for _ in 0..100 {
        let mut w_max = 0.0_f64;
        for i in 0..n {
            let eta = t0 + t1 * u[i];
            if !eta.is_finite() {
                return StandardizedLogisticFit::failed();
            }
            let (_, r, w) = logistic_row_terms_1d(eta, y[i]);
            etas[i] = eta;
            resids[i] = r;
            weights[i] = w;
            if w > w_max {
                w_max = w;
            }
        }
        if !w_max.is_finite() || w_max <= 0.0 {
            break;
        }
        let Some(wm) = active_weighted_moments_1d(&u, &weights, w_max, &mut weighted_devs) else {
            break;
        };

        let mut g0_acc = NeumaierSum::new();
        let mut g1_acc = NeumaierSum::new();
        for (&ui, &r_i) in u.iter().zip(resids.iter()) {
            if r_i != 0.0 {
                g0_acc.add(r_i);
                g1_acc.add(r_i * (ui - wm.u_bar));
            }
        }
        let g0 = g0_acc.total();
        let g1_c = g1_acc.total();

        // Exact diagonalized Newton step around the active weighted mean `u_bar` (`I_01 = 0`).
        let step0_c = g0 / wm.w_sum;
        let step1 = ((g1_c / w_max) / wm.sc_sq) / (wm.sc_sq * wm.ssq);
        let step0 = step0_c - wm.u_bar * step1;
        if !step0.is_finite() || !step1.is_finite() {
            break;
        }
        let Some(active_eta_jump) = active_eta_jump_1d(&u, y, &etas, (step0, step1)) else {
            return StandardizedLogisticFit::failed();
        };

        let ll_tol = 1e-12 * (1.0 + ll_curr.abs());
        let mut alpha = step_limit.initial_scale(active_eta_jump);
        let mut accepted = false;
        for _ in 0..30 {
            let cand0 = t0 + alpha * step0;
            let cand1 = t1 + alpha * step1;
            let ll_cand = log_likelihood(&u, y, cand0, cand1);
            if ll_cand.is_finite() && ll_cand >= ll_curr - ll_tol {
                t0 = cand0;
                t1 = cand1;
                ll_curr = ll_cand;
                accepted = true;
                step_limit.accepted(active_eta_jump, alpha);
                break;
            }
            alpha *= 0.5;
        }
        if !accepted {
            break;
        }

        let u_sd_w = wm.sc_sq * (wm.ssq / wm.w_norm_sum).sqrt();
        let step_eff = (step0_c * alpha).abs().max((step1 * alpha * u_sd_w).abs());
        let sqrt_i11_c = w_max.sqrt() * wm.sc_sq * wm.ssq.sqrt();
        let score_eff = (g0.abs() / wm.w_sum.sqrt()).max(if sqrt_i11_c > 0.0 { g1_c.abs() / sqrt_i11_c } else { f64::INFINITY });
        if active_eta_jump * alpha < 1e-10 && step_eff < 1e-11 && score_eff < 1e-9 * (1.0 + nf * 1e-3) {
            converged = true;
            break;
        }
    }

    recenter_standardized_fit((center0, scale0), &u, y, (t0, t1), converged)
}

/// Evaluate log-likelihood, score, and observed Fisher information for a 1D affine linear
/// predictor `eta_i(u) = base_i + u * coeff_i` (McCullagh & Nelder 1989).
fn eval_affine_1d(y: &[f64], eval_eta_coeff: impl Fn(usize) -> (f64, f64)) -> (f64, f64, f64) {
    let mut ll = NeumaierSum::new();
    let mut g = NeumaierSum::new();
    let mut h = NeumaierSum::new();
    for (i, &yi) in y.iter().enumerate() {
        let (eta, c) = eval_eta_coeff(i);
        if !eta.is_finite() || !c.is_finite() {
            return (f64::NEG_INFINITY, f64::NAN, f64::NAN);
        }
        let (ll_i, resid, w) = logistic_row_terms_1d(eta, yi);
        ll.add(ll_i);
        if resid != 0.0 {
            g.add(resid * c);
        }
        if w > 0.0 {
            h.add(w * c * c);
        }
    }
    (ll.total(), g.total(), h.total())
}

/// Bracket the unique root of a strictly decreasing score `g(u) = d(ll)/du = 0` from `init`.
fn bracket_concave_1d(eval: &impl Fn(f64) -> (f64, f64, f64), init: f64, g_init: f64, h_init: f64, step_base: f64) -> (f64, f64, f64, f64, f64) {
    let dir = if g_init > 0.0 { 1.0 } else { -1.0 };
    let newton_mag = if h_init > 1e-18 { (g_init.abs() / h_init).clamp_or_lo(step_base, 1e4 * step_base) } else { step_base };
    let mut step = if newton_mag.is_finite() { newton_mag } else { step_base };
    let mut prev_u = init;
    let mut prev_g = g_init;
    let mut best_ll = f64::NEG_INFINITY;
    let mut curr_u = init + dir * step;
    let (mut curr_ll, mut curr_g, _) = eval(curr_u);
    if curr_ll.is_finite() {
        best_ll = best_ll.max(curr_ll);
    }
    let step_cap = 1e12 * step_base.max(1.0);
    for _ in 0..80 {
        if !curr_g.is_finite() || curr_g * dir <= 0.0 {
            break;
        }
        prev_u = curr_u;
        prev_g = curr_g;
        step *= 2.0;
        if step > step_cap {
            break;
        }
        curr_u = prev_u + dir * step;
        let (ll_next, g_next, _) = eval(curr_u);
        curr_ll = ll_next;
        curr_g = g_next;
        if curr_ll.is_finite() {
            best_ll = best_ll.max(curr_ll);
        }
    }
    if dir > 0.0 { (prev_u, curr_u, prev_g, curr_g, best_ll) } else { (curr_u, prev_u, curr_g, prev_g, best_ll) }
}

/// Maximize a strictly concave 1D log-likelihood given `eval(u) -> (ll, g, h)` via exponential
/// score bracketing and safeguarded Newton-bisection (Press et al. 2007, §9.4), preventing early
/// termination in saturated tails where `h <= 1e-24`.
fn maximize_concave_1d(eval: impl Fn(f64) -> (f64, f64, f64), init: f64, init_step: f64) -> f64 {
    let u0 = if init.is_finite() { init } else { 0.0 };
    let (mut best_ll, g0, h0) = eval(u0);
    if !best_ll.is_finite() || !g0.is_finite() || g0.abs() <= 1e-12 {
        return best_ll;
    }
    let step_base = if init_step.is_finite() && init_step > 0.0 { init_step } else { 1.0 };
    let (mut lo, mut hi, g_lo, g_hi, b_ll) = bracket_concave_1d(&eval, u0, g0, h0, step_base);
    if b_ll.is_finite() && b_ll > best_ll {
        best_ll = b_ll;
    }
    if !g_lo.is_finite() || !g_hi.is_finite() || g_lo < 0.0 || g_hi > 0.0 {
        return best_ll;
    }

    let mut u = 0.5 * (lo + hi);
    for _ in 0..100 {
        let (ll_u, g_u, h_u) = eval(u);
        if ll_u.is_finite() && ll_u > best_ll {
            best_ll = ll_u;
        }
        if !g_u.is_finite() {
            u = 0.5 * (lo + hi);
            continue;
        }
        if g_u > 0.0 {
            lo = u;
        } else if g_u < 0.0 {
            hi = u;
        } else {
            return best_ll;
        }
        if g_u.abs() <= 1e-12 || (hi - lo) <= 1e-12 * (1.0 + lo.abs() + hi.abs()) {
            break;
        }
        let mid = 0.5 * (lo + hi);
        let margin = 1e-6 * (hi - lo);
        u = if h_u.is_finite() && h_u > 1e-24 {
            let cand = u + g_u / h_u;
            if cand > lo + margin && cand < hi - margin { cand } else { mid }
        } else {
            mid
        };
    }
    let (ll_mid, _, _) = eval(0.5 * (lo + hi));
    if ll_mid.is_finite() && ll_mid > best_ll { ll_mid } else { best_ll }
}

/// Maximize $\ell(\theta_0, \theta_1)$ over standardized intercept $\theta_0$ for fixed
/// standardized slope $\theta_1 = \beta_1 s_x$.
fn profile_ll_t1(z: &[f64], y: &[f64], t1: f64, init_t0: f64) -> f64 {
    maximize_concave_1d(|t0| eval_affine_1d(y, |i| (t0 + t1 * z[i], 1.0)), init_t0, 1.0)
}

/// Maximize $\ell(\beta_0, \beta_1)$ over $\beta_1$ for fixed raw intercept $\beta_0$,
/// reparameterized through $v = \beta_0 + \beta_1 \bar{x}$ when $|\bar{x}| > s_x$ to avoid
/// catastrophic shift cancellation and Hessian saturation.
fn profile_ll_beta0_std(fit: &StandardizedLogisticFit, y: &[f64], beta0: f64, logit_p_bar: f64) -> f64 {
    if fit.mean_x.abs() > fit.sd_x {
        let ratio = fit.sd_x / fit.mean_x;
        maximize_concave_1d(
            |v| {
                eval_affine_1d(y, |i| {
                    let r_i = fit.z[i] * ratio;
                    let eta = v + (v * r_i - beta0 * r_i);
                    (eta, 1.0 + r_i)
                })
            },
            logit_p_bar,
            1.0,
        )
    } else {
        let c = fit.mean_x / fit.sd_x;
        maximize_concave_1d(
            |t1| {
                eval_affine_1d(y, |i| {
                    let coeff = c + fit.z[i];
                    (beta0 + t1 * coeff, coeff)
                })
            },
            fit.t1,
            1.0,
        )
    }
}

/// Maximize $\ell(-\theta_1 z_{50}, \theta_1)$ over standardized slope $\theta_1$ for fixed
/// standardized midpoint $z_{50} = (x_{50} - \bar{x}) / s_x$, warm-started at $\theta_1 = 0$.
fn profile_ll_z50(z: &[f64], y: &[f64], z50: f64) -> f64 {
    let max_d = z.iter().map(|&zi| (zi - z50).abs()).fold(0.0_f64, f64::max);
    let init_step = 1.0 / max_d.max(1.0);
    maximize_concave_1d(
        |t1| {
            eval_affine_1d(y, |i| {
                let d = z[i] - z50;
                (t1 * d, d)
            })
        },
        0.0,
        init_step,
    )
}

/// Bracket and solve $f(t) = \text{target\_ll}$ on one side (`dir = -1.0` or `+1.0`) of `t_mle`.
/// Returns `None` if the profile likelihood never drops below `target_ll` (unbounded CI side).
fn solve_profile_bound(f: impl Fn(f64) -> f64, t_mle: f64, dir: f64, init_step: f64, target_ll: f64) -> Option<f64> {
    if !t_mle.is_finite() || !init_step.is_finite() || init_step <= 0.0 {
        return None;
    }
    let ll_max = f(t_mle);
    if !ll_max.is_finite() || ll_max - target_ll <= 0.0 {
        return Some(t_mle);
    }
    let bound = solve_profile_ci_bound(t_mle, init_step, 1.0, ll_max, target_ll, dir, |x| {
        let diff = f(x) - target_ll;
        diff.is_finite().then_some(diff)
    });
    bound.is_finite().then_some(bound)
}

fn compute_profile_ci_beta1_std(fit: &StandardizedLogisticFit, y: &[f64], logit_p_bar: f64, z_crit: f64, target_ll: f64) -> ProfileCi {
    let se_t1 = fit.s11.max(0.0).sqrt();
    let step = (z_crit * se_t1).max(1e-4);
    let lo_t1 = solve_profile_bound(|t1| profile_ll_t1(&fit.z, y, t1, logit_p_bar), fit.t1, -1.0, step, target_ll);
    let hi_t1 = solve_profile_bound(|t1| profile_ll_t1(&fit.z, y, t1, logit_p_bar), fit.t1, 1.0, step, target_ll);
    ProfileCi { lower: lo_t1.map(|v| v / fit.sd_x).filter(|v| v.is_finite()), upper: hi_t1.map(|v| v / fit.sd_x).filter(|v| v.is_finite()) }
}

fn compute_profile_ci_beta0_std(fit: &StandardizedLogisticFit, y: &[f64], se0: f64, logit_p_bar: f64, z_crit: f64, target_ll: f64) -> ProfileCi {
    let step = (z_crit * se0).max(1e-4);
    let lower = solve_profile_bound(|b0| profile_ll_beta0_std(fit, y, b0, logit_p_bar), fit.beta0, -1.0, step, target_ll);
    let upper = solve_profile_bound(|b0| profile_ll_beta0_std(fit, y, b0, logit_p_bar), fit.beta0, 1.0, step, target_ll);
    ProfileCi { lower, upper }
}

fn compute_profile_ci_x50_std(fit: &StandardizedLogisticFit, y: &[f64], z50: f64, z_crit: f64, target_ll: f64, ll_null: f64) -> ProfileCi {
    // Profile likelihood for X50 approaches ll_null as |X50| -> Inf.
    // Bounded CI exists iff ll_null < target_ll (equivalently G^2 > chi^2_{1, 1-alpha}).
    if ll_null >= target_ll - 1e-12 {
        return ProfileCi::OPEN;
    }
    let var_z50 = (fit.s00 + 2.0 * z50 * fit.s01 + z50 * z50 * fit.s11) / (fit.t1 * fit.t1);
    let se_z50 = if var_z50.is_finite() && var_z50 > 0.0 { var_z50.sqrt() } else { 1.0 };
    let step = (z_crit * se_z50).max(1e-3);
    let lo_z = solve_profile_bound(|z0| profile_ll_z50(&fit.z, y, z0), z50, -1.0, step, target_ll);
    let hi_z = solve_profile_bound(|z0| profile_ll_z50(&fit.z, y, z0), z50, 1.0, step, target_ll);
    ProfileCi {
        lower: lo_z.map(|z0| fit.center0 + (fit.shift_w + fit.sd_x * z0)).filter(|v| v.is_finite()),
        upper: hi_z.map(|z0| fit.center0 + (fit.shift_w + fit.sd_x * z0)).filter(|v| v.is_finite()),
    }
}

fn exp_profile_ci(ci: ProfileCi) -> ProfileCi {
    let lower = ci.lower.map(f64::exp).filter(|v| v.is_finite());
    let upper = ci.upper.map(f64::exp).filter(|v| v.is_finite());
    if let (Some(lo), Some(hi)) = (lower, upper)
        && (lo >= hi || values_equal_within_rounding(lo, hi))
    {
        return ProfileCi::OPEN;
    }
    ProfileCi { lower, upper }
}

pub(super) fn predict_prob_with_ci_std(x_val: f64, fit: &StandardizedLogisticFit, z_crit: f64) -> (f64, (f64, f64)) {
    let diff = x_val - fit.center0;
    let z = if diff.is_finite() { (diff - fit.shift_w) / fit.sd_x } else { (x_val - fit.mean_x) / fit.sd_x };
    let eta = fit.t0 + fit.t1 * z;
    let p = logistic_sigmoid(eta);
    let var_eta = (fit.s00 + 2.0 * z * fit.s01 + z * z * fit.s11).max(0.0);
    let se_eta = var_eta.sqrt();
    let lo = logistic_sigmoid(eta - z_crit * se_eta);
    let hi = logistic_sigmoid(eta + z_crit * se_eta);
    (p, (lo, hi))
}

fn build_separated_result(n: usize, n_events: usize, separation: SimpleLogisticSeparation, ll_null: f64, cutoff: f64) -> SimpleLogisticResult {
    SimpleLogisticResult {
        n,
        n_events,
        n_non_events: n - n_events,
        converged: false,
        separation,
        beta0: f64::NAN,
        beta1: f64::NAN,
        se_beta0: f64::NAN,
        se_beta1: f64::NAN,
        cov_01: f64::NAN,
        wald_z_beta0: f64::NAN,
        wald_p_beta0: f64::NAN,
        wald_z_beta1: f64::NAN,
        wald_p_beta1: f64::NAN,
        profile_ci_beta0: ProfileCi::OPEN,
        profile_ci_beta1: ProfileCi::OPEN,
        odds_ratio_beta0: f64::NAN,
        odds_ratio_beta1: f64::NAN,
        odds_ratio_ci_beta0: ProfileCi::OPEN,
        odds_ratio_ci_beta1: ProfileCi::OPEN,
        x50: None,
        x50_profile_ci: ProfileCi::OPEN,
        log_lik_null: ll_null,
        log_lik_model: f64::NAN,
        deviance_null: (-2.0 * ll_null).max(0.0),
        deviance_model: f64::NAN,
        lr_chi2: f64::NAN,
        lr_df: 1.0,
        lr_p: f64::NAN,
        aic: f64::NAN,
        aicc: f64::NAN,
        bic: f64::NAN,
        tjur_r2: f64::NAN,
        cox_snell_r2: f64::NAN,
        nagelkerke_r2: f64::NAN,
        mcfadden_r2: f64::NAN,
        roc: None,
        classification_cutoff: cutoff,
        tp: 0,
        tn: 0,
        fp: 0,
        fn_count: 0,
        accuracy: f64::NAN,
        sensitivity: f64::NAN,
        specificity: f64::NAN,
        row_predictions: Vec::new(),
    }
}

/// Fit standalone simple logistic regression on paired `(x, y)` observations with `y in {0, 1}`
/// and optional out-of-sample `unknown_x` (`(row_index, x_new)` pairs).
///
/// Rejects non-binary `Y`, non-finite inputs, invalid `cutoff` outside `(0, 1)`, or degenerate
/// all-0 / all-1 outcomes with a structured [`StatsError`]. Explicitly detects and reports
/// collinearity, complete separation, and quasi-complete separation without diverging.
pub fn simple_logistic_regression(
    x: &[f64],
    y: &[f64],
    unknown_x: &[(usize, f64)],
    cutoff: f64,
    confidence: ConfidenceLevel,
) -> Result<SimpleLogisticResult, StatsError> {
    if x.len() != y.len() {
        return Err(StatsError::DimensionMismatch { expected: x.len(), actual: y.len() });
    }
    let observed_rows: Vec<(usize, f64, f64)> = x.iter().zip(y.iter()).enumerate().map(|(i, (&xi, &yi))| (i, xi, yi)).collect();
    let (res, _) = simple_logistic_regression_rows(&observed_rows, unknown_x, cutoff, confidence)?;
    Ok(res)
}

/// Internal row-index-preserving entry point used by both [`simple_logistic_regression`] and
/// [`run_simple_logistic_analysis`].
pub(super) fn simple_logistic_regression_rows(
    observed_rows: &[(usize, f64, f64)],
    unknown_x: &[(usize, f64)],
    cutoff: f64,
    confidence: ConfidenceLevel,
) -> Result<(SimpleLogisticResult, Option<StandardizedLogisticFit>), StatsError> {
    if !cutoff.is_finite() || cutoff <= 0.0 || cutoff >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "classification_cutoff", value: cutoff });
    }
    let n = observed_rows.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "simple logistic regression", required: 3, actual: n });
    }
    let mut x = Vec::with_capacity(n);
    let mut y = Vec::with_capacity(n);
    let mut n_events = 0_usize;
    for &(_, xi, yi) in observed_rows {
        if !xi.is_finite() {
            return Err(StatsError::InvalidParameter { name: "X", value: xi });
        }
        if !yi.is_finite() || (yi != 0.0 && yi != 1.0) {
            return Err(StatsError::InvalidParameter { name: "Y (must be binary 0 or 1)", value: yi });
        }
        if yi == 1.0 {
            n_events += 1;
        }
        x.push(xi);
        y.push(yi);
    }
    if n_events == 0 || n_events == n {
        return Err(StatsError::InvalidParameter { name: "Y (requires both 0 and 1 outcomes)", value: n_events as f64 });
    }

    let nf = n as f64;
    let p_bar = (n_events as f64) / nf;
    let logit_p_bar = (p_bar / (1.0 - p_bar)).ln();
    let ll_null = (n_events as f64) * p_bar.ln() + ((n - n_events) as f64) * (1.0 - p_bar).ln();

    let separation = detect_separation(&x, &y);
    if separation != SimpleLogisticSeparation::None {
        return Ok((build_separated_result(n, n_events, separation, ll_null, cutoff), None));
    }

    let fit = fit_irls_standardized(&x, &y, n_events);
    if !fit.converged || !fit.beta0.is_finite() || !fit.beta1.is_finite() {
        return Err(StatsError::NotConverged { algorithm: "simple logistic IRLS" });
    }
    let beta0 = fit.beta0;
    let beta1 = fit.beta1;
    let cov01 = fit.cov01;

    let se_beta0 = fit.se_beta0;
    let se_beta1 = fit.se_beta1;
    let se_t1 = if fit.s11.is_finite() { fit.s11.max(0.0).sqrt() } else { f64::NAN };
    let wald_z_beta0 = if se_beta0.is_finite() && se_beta0 > 0.0 { beta0 / se_beta0 } else { 0.0 };
    let wald_p_beta0 = norm_two_sided_p(wald_z_beta0);
    let wald_z_beta1 = if se_t1.is_finite() && se_t1 > 0.0 { fit.t1 / se_t1 } else { 0.0 };
    let wald_p_beta1 = norm_two_sided_p(wald_z_beta1);

    let ll_model = log_likelihood(&fit.z, &y, fit.t0, fit.t1);
    let deviance_null = (-2.0 * ll_null).max(0.0);
    let deviance_model = (-2.0 * ll_model).max(0.0);
    let lr_chi2 = (deviance_null - deviance_model).max(0.0);
    let lr_df = 1.0_f64;
    let lr_p = chi2_sf(lr_chi2, lr_df)?;

    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    let target_ll = ll_model - 0.5 * z_crit * z_crit;

    let profile_ci_beta0 = compute_profile_ci_beta0_std(&fit, &y, se_beta0, logit_p_bar, z_crit, target_ll);
    let profile_ci_beta1 = compute_profile_ci_beta1_std(&fit, &y, logit_p_bar, z_crit, target_ll);
    let odds_ratio_beta0 = beta0.exp();
    let odds_ratio_beta1 = beta1.exp();
    let odds_ratio_ci_beta0 = exp_profile_ci(profile_ci_beta0);
    let odds_ratio_ci_beta1 = exp_profile_ci(profile_ci_beta1);

    let (x50, x50_profile_ci) = if fit.t1.abs() > 1e-12 {
        let z50 = -fit.t0 / fit.t1;
        let est = fit.center0 + (fit.shift_w + fit.sd_x * z50);
        if est.is_finite() {
            let ci = compute_profile_ci_x50_std(&fit, &y, z50, z_crit, target_ll, ll_null);
            (Some(est), ci)
        } else {
            (None, ProfileCi::OPEN)
        }
    } else {
        (None, ProfileCi::OPEN)
    };

    let k = 2.0_f64;
    let aic = deviance_model + 2.0 * k;
    let aicc = if nf - k - 1.0 > 0.0 { aic + (2.0 * k * (k + 1.0)) / (nf - k - 1.0) } else { f64::INFINITY };
    let bic = deviance_model + k * nf.ln();

    let mcfadden_r2 = if deviance_null > 0.0 { (1.0 - deviance_model / deviance_null).clamp_or_lo(0.0, 1.0) } else { 0.0 };
    let cox_snell_r2 = (1.0 - (-lr_chi2 / nf).exp()).clamp_or_lo(0.0, 1.0);
    let max_cs = 1.0 - (2.0 * ll_null / nf).exp();
    let nagelkerke_r2 = if max_cs > 0.0 { (cox_snell_r2 / max_cs).clamp_or_lo(0.0, 1.0) } else { 0.0 };

    let mut sum_p1 = 0.0_f64;
    let mut sum_p0 = 0.0_f64;
    let mut ctrl_probs = Vec::with_capacity(n - n_events);
    let mut case_probs = Vec::with_capacity(n_events);
    let mut tp = 0_usize;
    let mut tn = 0_usize;
    let mut fp = 0_usize;
    let mut fn_count = 0_usize;
    let mut row_predictions = Vec::with_capacity(n + unknown_x.len());

    for &(row_index, xi, yi) in observed_rows {
        let (p, prob_ci) = predict_prob_with_ci_std(xi, &fit, z_crit);
        let pred_class = u8::from(p >= cutoff);
        if yi == 1.0 {
            sum_p1 += p;
            case_probs.push(p);
            if pred_class == 1 {
                tp += 1;
            } else {
                fn_count += 1;
            }
        } else {
            sum_p0 += p;
            ctrl_probs.push(p);
            if pred_class == 0 {
                tn += 1;
            } else {
                fp += 1;
            }
        }
        row_predictions.push(SimpleLogisticRowPrediction {
            row_index,
            x: xi,
            observed_y: Some(yi),
            predicted_prob: p,
            prob_ci,
            predicted_class: pred_class,
            is_unknown_row: false,
        });
    }
    for &(row_index, x_new) in unknown_x {
        if !x_new.is_finite() {
            continue;
        }
        let (p, prob_ci) = predict_prob_with_ci_std(x_new, &fit, z_crit);
        row_predictions.push(SimpleLogisticRowPrediction {
            row_index,
            x: x_new,
            observed_y: None,
            predicted_prob: p,
            prob_ci,
            predicted_class: u8::from(p >= cutoff),
            is_unknown_row: true,
        });
    }
    row_predictions.sort_by_key(|r| r.row_index);

    let tjur_r2 = (sum_p1 / (n_events as f64) - sum_p0 / ((n - n_events) as f64)).clamp_or_lo(0.0, 1.0);
    let roc =
        roc_curve_analysis_with_provenance(&ctrl_probs, &case_probs, RocCiMethod::DeLong, confidence, RocEvaluationProvenance::ApparentInSample).ok();
    let accuracy = ((tp + tn) as f64) / nf;
    let sensitivity = (tp as f64) / (n_events as f64);
    let specificity = (tn as f64) / ((n - n_events) as f64);

    let result = SimpleLogisticResult {
        n,
        n_events,
        n_non_events: n - n_events,
        converged: fit.converged,
        separation,
        beta0,
        beta1,
        se_beta0,
        se_beta1,
        cov_01: cov01,
        wald_z_beta0,
        wald_p_beta0,
        wald_z_beta1,
        wald_p_beta1,
        profile_ci_beta0,
        profile_ci_beta1,
        odds_ratio_beta0,
        odds_ratio_beta1,
        odds_ratio_ci_beta0,
        odds_ratio_ci_beta1,
        x50,
        x50_profile_ci,
        log_lik_null: ll_null,
        log_lik_model: ll_model,
        deviance_null,
        deviance_model,
        lr_chi2,
        lr_df,
        lr_p,
        aic,
        aicc,
        bic,
        tjur_r2,
        cox_snell_r2,
        nagelkerke_r2,
        mcfadden_r2,
        roc,
        classification_cutoff: cutoff,
        tp,
        tn,
        fp,
        fn_count,
        accuracy,
        sensitivity,
        specificity,
        row_predictions,
    };
    Ok((result, Some(fit)))
}

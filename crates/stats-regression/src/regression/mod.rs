//! Generalized linear and multiple regression models: Multiple Linear Regression (OLS with
//! Type I/III partial *F*, VIF multicollinearity, Cook's distance, leverage, Durbin–Watson),
//! Multiple Logistic Regression (IRLS with separation safeguard, Hosmer–Lemeshow, pseudo-*R*^2,
//! ROC AUC), Multiple Poisson Regression (log-link IRLS, deviance & Pearson dispersion), and
//! Multiple Negative Binomial (NB2) Regression (alternating log-link IRLS and profile-likelihood
//! dispersion MLE with Self–Liang boundary LRT).
//!
//! References (D1 citation pass 2026-11-18; diagnostics cite their sources inline):
//! - Golub, G. (1965). Numerical methods for solving linear least squares problems. *Numerische
//!   Mathematik*, 7(3), 206-216. `doi:10.1007/bf01436075`.
//! - Björck, Å. (1967). Iterative refinement of linear least squares solutions I. *BIT*, 7(4),
//!   257-278. `doi:10.1007/bf01939321`.
//! - Schneider, B. E. (1978). Algorithm AS 121: Trigamma function. *Journal of the Royal
//!   Statistical Society, Series C (Applied Statistics)*, 27(1), 97-99. `doi:10.2307/2346234`.
//! - McCullagh, P., & Nelder, J. A. (1989). *Generalized Linear Models* (2nd ed.). London: Chapman &
//!   Hall.
//! - Albert, A., & Anderson, J. A. (1984). On the existence of maximum likelihood estimates in
//!   logistic regression models. *Biometrika*, 71(1), 1-10. `doi:10.1093/biomet/71.1.1`.
//! - Hosmer, D. W., & Lemeshow, S. (1980). Goodness of fit tests for the multiple logistic
//!   regression model. *Communications in Statistics – Theory and Methods*, 9(10), 1043-1069.
//!   `doi:10.1080/03610928008827941`.
//! - Lawless, J. F. (1987). Negative binomial and mixed Poisson regression. *Canadian Journal of
//!   Statistics*, 15(3), 209-225. `doi:10.2307/3315017`.
//! - Self, S. G., & Liang, K.-Y. (1987). Asymptotic properties of maximum likelihood estimators
//!   and likelihood ratio tests under nonstandard conditions. *Journal of the American Statistical
//!   Association*, 82(398), 605-610. `doi:10.1080/01621459.1987.10478472`.
//! - Venables, W. N., & Ripley, B. D. (2002). *Modern Applied Statistics with S* (4th ed., §7.4).
//!   New York: Springer. `doi:10.1007/978-0-387-21706-2`.
//! - Hilbe, J. M. (2011). *Negative Binomial Regression* (2nd ed.). Cambridge University Press.
//!   `doi:10.1017/CBO9780511973420`.

mod design;
pub(crate) mod eta_step;
pub(crate) mod irls_linalg;
mod linear;
mod logistic;
mod negbin;
mod passing_bablok;
mod poisson;
mod sheet;

pub use linear::multiple_linear_regression;
pub(crate) use linear::{LinearRegressionCoreSpec, solve_linear_regression_core};
pub use logistic::multiple_logistic_regression;
pub use negbin::multiple_negbin_regression;
pub use passing_bablok::{
    PASSING_BABLOK_CANCEL_CHECK_INTERVAL, PASSING_BABLOK_MAX_N, PASSING_BABLOK_MAX_PAIRS, PASSING_BABLOK_MAX_SLOPE_BYTES, PassingBablokResult,
    passing_bablok_regression, passing_bablok_regression_cancellable, run_passing_bablok_analysis, run_passing_bablok_analysis_cancellable,
};
pub use poisson::multiple_poisson_regression;
pub use sheet::{run_glm_analysis, run_glm_analysis_cancellable};

use std::sync::atomic::AtomicBool;

use curvebook_doc::{GlmDispersionMode, RegressionCiMethod};
use curvebook_math::ConfidenceLevel;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy)]
pub(super) struct GlmFitOpts<'a> {
    pub(super) compute_vif: bool,
    pub(super) dispersion_mode: GlmDispersionMode,
    pub(super) ci_method: RegressionCiMethod,
    pub(super) confidence: ConfidenceLevel,
    pub(super) cancelled: Option<&'a AtomicBool>,
}

// ============================================================================
// Typed Outputs
// ============================================================================

/// Parameter row for Multiple Linear Regression.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearTermEstimate {
    /// Parameter or encoded factor-level term name (e.g. `"Intercept"` or `"Arm [B]"`).
    pub name: String,
    /// Ordinary least-squares regression coefficient $\hat{\beta}_j$ (`f64::NAN` on aliased/collinear terms).
    pub estimate: f64,
    /// Standard error $\sqrt{\hat{\sigma}^2 (X^\top X)^+_{jj}}$ (`f64::NAN` on aliased/collinear terms, `0.0` on exact non-aliased fits).
    pub se: f64,
    /// Two-sided Student *t* statistic $\hat{\beta}_j / \mathrm{SE}(\hat{\beta}_j)$ on `df_residual` df (`f64::NAN` when SE is zero or aliased).
    pub t_statistic: f64,
    /// Two-sided *P* value $P(|T_{\text{df}}| \ge |t|)$ testing $H_0: \beta_j = 0$ (`f64::NAN` when SE is zero or aliased).
    pub p_value: f64,
    /// Two-sided `t(df_residual)` confidence interval `(lower, upper)` at configured `ConfidenceLevel` (`(f64::NAN, f64::NAN)` when SE is zero or aliased).
    pub ci: (f64, f64),
    /// Variance Inflation Factor $1 / (1 - R_j^2)$ measuring predictor collinearity (`None` for the intercept, when `compute_vif == false`, or single-predictor models).
    pub vif: Option<f64>,
    /// Type III partial sum of squares measuring the effect of dropping this term while retaining all others (`None` when intercept or unidentifiable).
    pub type_iii_ss: Option<f64>,
    /// Type III partial *F*-statistic on `(1, df_residual)` df (`None` when `type_iii_ss` is unavailable).
    pub type_iii_f: Option<f64>,
    /// Upper-tail Type III partial *F* *P* value (`None` when `type_iii_f` is unavailable).
    pub type_iii_p: Option<f64>,
}

/// Complete Multiple Linear Regression output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultipleLinearResult {
    /// Number of complete rows (observations) included in the regression fit.
    pub n: usize,
    /// Total number of columns in the design matrix `X` (including intercept when `has_intercept == true`).
    pub p: usize,
    /// Numerical column rank of `X` from SVD (`rank < p` when predictors are linearly dependent).
    pub rank: usize,
    /// True when column `0` represents the model intercept.
    pub has_intercept: bool,
    /// Per-column boolean mask (`len == p`) marking aliased/rank-deficient predictors dropped from estimation.
    pub aliased_columns: Vec<bool>,
    /// Ordered coefficient, SE, *t*, *P*, CI, VIF, and Type III SS/F/P records of length `p`.
    pub terms: Vec<LinearTermEstimate>,
    /// Coefficient of determination $R^2 = 1 - \text{rss} / \text{ss\_total}$ in `[0, 1]`.
    pub r_squared: f64,
    /// Adjusted coefficient of determination $1 - (1 - R^2) (n - \mathbb{I}[\text{intercept}]) / \text{df\_residual}$ (`R^2` adjusted for degrees of freedom).
    pub adjusted_r_squared: f64,
    /// Residual sum of squares $\sum (y_i - \hat{y}_i)^2$ in squared response units.
    pub rss: f64,
    /// Model regression sum of squares (`ss_total - rss`).
    pub ss_regression: f64,
    /// Total sum of squares ($\sum (y_i - \bar{y})^2$ when `has_intercept == true`, else uncentered $\sum y_i^2$).
    pub ss_total: f64,
    /// Residual standard deviation $\hat{\sigma} = \sqrt{\text{rss} / \text{df\_residual}}$ in response units (`Sy.x`).
    pub residual_sd: f64,
    /// Regression model numerator degrees of freedom (`rank - 1` with intercept, else `rank`).
    pub df_model: f64,
    /// Residual denominator degrees of freedom `n - rank`.
    pub df_residual: f64,
    /// Omnibus ANOVA *F*-statistic $(\text{ss\_regression} / \text{df\_model}) / (\text{rss} / \text{df\_residual})$.
    pub f_statistic: f64,
    /// Upper-tail $F(\text{df\_model}, \text{df\_residual})$ *P* value testing zero slope for all non-intercept terms.
    pub f_p_value: f64,
    /// Gaussian maximum-likelihood Akaike Information Criterion `n * ln(rss / n) + n * (1 + ln(2 * pi)) + 2 * (rank + 1)` (includes constant/noise variance parameter; relative comparisons unaffected).
    pub aic: f64,
    /// Small-sample corrected $\text{AIC}_c$ (`f64::INFINITY` when `n - (rank + 1) - 1 <= 0`).
    pub aicc: f64,
    /// Schwarz Bayesian Information Criterion `BIC` under the Gaussian likelihood.
    pub bic: f64,
    /// Durbin–Watson first-order residual autocorrelation statistic in `[0, 4]` (`~2.0` indicates uncorrelated residuals).
    pub durbin_watson: f64,
    /// Fitted mean responses $\hat{y}_i = X_i \hat{\beta}$ in complete-case input order (`len == n`).
    pub fitted: Vec<f64>,
    /// Unweighted OLS residuals $y_i - \hat{y}_i$ (`len == n`).
    pub residuals: Vec<f64>,
    /// Diagonal hat-matrix leverage values $h_{ii} = x_i^\top (X^\top X)^+ x_i \in [0, 1]$ (`len == n`).
    pub leverage: Vec<f64>,
    /// Cook's distance $D_i = \frac{r_i^2}{k \hat{\sigma}^2} \frac{h_{ii}}{(1 - h_{ii})^2}$ measuring case influence (`0.0` or large at $h_{ii} = 1$; `len == n`).
    pub cooks_distance: Vec<f64>,
    /// Parameter covariance matrix `sigma^2 * (X'X)^-1` (`p x p`).
    #[serde(default)]
    pub cov_beta: Vec<Vec<f64>>,
}

/// Parameter row for Logistic or Poisson GLM.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlmTermEstimate {
    /// Coefficient term name (`"Intercept"` or predictor / encoded dummy level).
    pub name: String,
    /// Log-link or logit-link regression coefficient $\hat{\beta}_j$.
    pub beta: f64,
    /// Asymptotic standard error $\sqrt{I(\hat{\beta})^{-1}_{jj}}$ from Fisher information (`McCullagh & Nelder 1989`), scaled by $\sqrt{\hat{\phi}}$ under `quasi_poisson` or replaced by HC1 sandwich SE under `robust_sandwich`.
    pub se: f64,
    /// Term test statistic $\hat{\beta}_j / \mathrm{SE}(\hat{\beta}_j)$ (standard normal *z* for standard/sandwich GLMs, or Student-*t* on `df = n - p` under `quasi_poisson`).
    pub z_statistic: f64,
    /// Two-sided term *P* value testing $H_0: \beta_j = 0$ (normal $2 \Phi(-|z|)$ for standard/sandwich GLMs, or Student-*t* on `df = n - p` under `quasi_poisson`).
    pub p_value: f64,
    /// Exponentiated effect ratio $\exp(\hat{\beta}_j)$ (Odds Ratio for logistic regression; Incidence Rate Ratio for Poisson regression).
    pub exp_beta: f64,
    /// Two-sided confidence interval for `exp_beta` at configured `ConfidenceLevel` (Wald using normal $z_{\alpha/2}$ or Student-$t_{\alpha/2, n-p}$ under `quasi_poisson`, or profile-likelihood when requested; `robust_sandwich` falls back to Wald).
    pub exp_beta_ci: (f64, f64),
    /// Variance Inflation Factor $1 / (1 - R_j^2)$ (`None` for the intercept, when `compute_vif == false`, or single-predictor fits).
    pub vif: Option<f64>,
}

/// Complete Multiple Logistic Regression output (Bernoulli/binomial logit GLM via IRLS).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultipleLogisticResult {
    /// Number of complete binary observations included (`n`).
    pub n: usize,
    /// Number of observed positive events (`y == 1`) across the `n` cases (`0 < n_events < n`).
    pub n_events: usize,
    /// True when IRLS log-likelihood and coefficient steps satisfied convergence tolerance.
    pub converged: bool,
    /// True when Albert–Anderson (1984) quasi-complete or complete linear separation was detected during IRLS.
    pub separation_detected: bool,
    /// Ordered coefficient, OR, Wald *z*/*P*/CI, and VIF records (`len == p`).
    pub terms: Vec<GlmTermEstimate>,
    /// Null intercept-only Bernoulli log-likelihood $\ell_0$.
    pub log_lik_null: f64,
    /// Fitted model unpenalized Bernoulli log-likelihood $\ell(\hat{\beta})$.
    pub log_lik_model: f64,
    /// Null model deviance `-2 * log_lik_null`.
    pub deviance_null: f64,
    /// Residual deviance `-2 * log_lik_model >= 0`.
    pub deviance_residual: f64,
    /// Omnibus Likelihood Ratio $\chi^2 = \text{deviance\_null} - \text{deviance\_residual} \ge 0$.
    pub lr_chi2: f64,
    /// Degrees of freedom for the omnibus Likelihood Ratio test (`max(p - 1, 1)`).
    pub lr_df: f64,
    /// Upper-tail $\chi^2(\text{lr\_df})$ *P* value testing all non-intercept coefficients equal to zero.
    pub lr_p: f64,
    /// Akaike Information Criterion `deviance_residual + 2 * p`.
    pub aic: f64,
    /// Small-sample corrected $\text{AIC}_c$ (`f64::INFINITY` when `n - p - 1 <= 0`).
    pub aicc: f64,
    /// Schwarz Bayesian Information Criterion `deviance_residual + p * ln(n)`.
    pub bic: f64,
    /// McFadden's pseudo-$R^2 = 1 - \text{deviance\_residual} / \text{deviance\_null} \in [0, 1]$.
    pub mcfadden_r2: f64,
    /// Nagelkerke (1991) Cragg–Uhler rescaled pseudo-$R^2 \in [0, 1]$.
    pub nagelkerke_r2: f64,
    /// Tjur (2009) coefficient of discrimination $\bar{\hat{p}}_{y=1} - \bar{\hat{p}}_{y=0} \in [0, 1]$.
    pub tjur_r2: f64,
    /// Hosmer–Lemeshow decile calibration chi-square goodness-of-fit statistic (`Hosmer & Lemeshow 2000`).
    pub hosmer_lemeshow_chi2: f64,
    /// Hosmer–Lemeshow degrees of freedom (`groups - 2`, typically `8.0`).
    pub hosmer_lemeshow_df: f64,
    /// Upper-tail $\chi^2(\text{hosmer\_lemeshow\_df})$ calibration *P* value (`< 0.05` signals miscalibration).
    pub hosmer_lemeshow_p: f64,
    /// Area under the fitted ROC curve discriminating `y == 1` vs `y == 0` (`None` if single-class after filtering).
    pub roc_auc: Option<f64>,
    /// Fitted event probabilities $\hat{p}_i = \mathrm{logistic}(X_i \hat{\beta}) \in (0, 1)$ aligned with complete-case rows (`len == n`).
    pub predicted_probs: Vec<f64>,
}

/// Complete Multiple Poisson Regression output (log-link count GLM via IRLS).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultiplePoissonResult {
    /// Number of complete non-negative count/rate observations included (`n`).
    pub n: usize,
    /// True when IRLS deviance steps satisfied convergence tolerance.
    pub converged: bool,
    /// Ordered coefficient, IRR ($\exp(\beta)$), Wald *z*/*P*/CI, and VIF records (`len == p`).
    pub terms: Vec<GlmTermEstimate>,
    /// Null intercept-only Poisson log-likelihood $\ell_0$.
    pub log_lik_null: f64,
    /// Fitted model Poisson log-likelihood $\ell(\hat{\beta})$.
    pub log_lik_model: f64,
    /// Null Poisson deviance $2 \sum (y \ln(y / \bar{y}) - (y - \bar{y}))$.
    pub deviance_null: f64,
    /// Residual Poisson deviance $2 \sum (y \ln(y / \hat{\mu}) - (y - \hat{\mu})) \ge 0$.
    pub deviance_residual: f64,
    /// Pearson chi-square goodness-of-fit statistic $\sum (y_i - \hat{\mu}_i)^2 / \hat{\mu}_i$.
    pub pearson_chi2: f64,
    /// Residual denominator degrees of freedom `n - p`.
    pub df_residual: f64,
    /// Pearson dispersion parameter $\hat{\phi} = \text{pearson\_chi2} / \text{df\_residual}$ (`> 1` indicates overdispersion relative to Poisson variance).
    pub dispersion_pearson: f64,
    /// Omnibus Likelihood Ratio $\chi^2 = 2(\ell(\hat{\beta}) - \ell_0) \ge 0$ (or dispersion-scaled deviance *F* statistic under `quasi_poisson`).
    pub lr_chi2: f64,
    /// Numerator degrees of freedom for the omnibus test (`max(p - 1, 1)`).
    pub lr_df: f64,
    /// Upper-tail omnibus *P* value testing all non-intercept coefficients equal to zero ($\chi^2(\text{lr\_df})$ for standard/sandwich Poisson, or $F(\text{lr\_df}, \text{df\_residual})$ under `quasi_poisson`).
    pub lr_p: f64,
    /// Akaike Information Criterion `-2 * log_lik_model + 2 * p` (or quasi-likelihood `QAIC` with `K = p + 1` under `quasi_poisson`).
    pub aic: f64,
    /// Small-sample corrected $\text{AIC}_c$ (or `QAICc` with `K = p + 1` under `quasi_poisson`; `f64::INFINITY` when denominator `<= 0`).
    pub aicc: f64,
    /// Schwarz Bayesian Information Criterion `-2 * log_lik_model + p * ln(n)` (or `QBIC` with `K = p + 1` under `quasi_poisson`).
    pub bic: f64,
    /// Fitted Poisson conditional means $\hat{\mu}_i = \exp(X_i \hat{\beta}) > 0$ aligned with complete-case rows (`len == n`).
    pub predicted_means: Vec<f64>,
}

/// Complete Multiple Negative Binomial (NB2) Regression output (log-link count GLM with
/// quadratic variance $\text{Var}(Y) = \mu + \mu^2 / \theta$; Lawless 1987; Venables & Ripley 2002
/// §7.4; Hilbe 2011).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultipleNegBinResult {
    /// Number of complete non-negative integer count observations included (`n`).
    pub n: usize,
    /// True when the alternating IRLS / profile-likelihood $\theta$ optimization converged.
    pub converged: bool,
    /// True when the profile-likelihood MLE diverged to the Poisson boundary ($\hat{\theta} \to \infty$,
    /// no overdispersion relative to Poisson). In this case `theta == f64::INFINITY`, `se_theta` is
    /// `f64::NAN`, and coefficients match the Poisson MLE.
    pub poisson_limit_reached: bool,
    /// Estimated NB2 dispersion (size) parameter $\hat{\theta} > 0$ (`f64::INFINITY` at the Poisson limit).
    pub theta: f64,
    /// Asymptotic standard error $\text{SE}(\hat{\theta}) = I_{\text{obs}}(\hat{\theta})^{-1/2}$ (`f64::NAN` at the Poisson limit).
    pub se_theta: f64,
    /// Freely estimated intercept-only null-model dispersion $\hat{\theta}_0 > 0$ (`f64::INFINITY` at the Poisson limit).
    pub theta_null: f64,
    /// Ordered coefficient, IRR ($\exp(\beta)$), Wald *z*/*P*/CI, and VIF records (`len == p`).
    pub terms: Vec<GlmTermEstimate>,
    /// Freely maximized null NB2 log-likelihood $\ell_0(\hat{\beta}_0, \hat{\theta}_0)$ used for the omnibus LR test.
    pub log_lik_null: f64,
    /// Fitted NB2 model log-likelihood $\ell(\hat{\beta}, \hat{\theta})$.
    pub log_lik_model: f64,
    /// Nested Poisson GLM log-likelihood $\ell_{\text{Poisson}}(\hat{\beta}_{\text{Pois}})$ on the same design.
    pub log_lik_poisson: f64,
    /// Conditional null NB2 deviance evaluated at the full-model dispersion $\hat{\theta}$ (matching `MASS::glm.nb$null.deviance`).
    pub deviance_null: f64,
    /// Residual NB2 deviance $2 \sum [y_i \ln(y_i / \hat{\mu}_i) - (y_i + \hat{\theta}) \ln((y_i + \hat{\theta})/(\hat{\mu}_i + \hat{\theta}))] \ge 0$.
    pub deviance_residual: f64,
    /// NB2 Pearson chi-square goodness-of-fit statistic $\sum (y_i - \hat{\mu}_i)^2 / (\hat{\mu}_i + \hat{\mu}_i^2 / \hat{\theta})$.
    pub pearson_chi2: f64,
    /// Residual denominator degrees of freedom `n - p`.
    pub df_residual: f64,
    /// NB2 Pearson dispersion $\hat{\phi}_{\text{NB}} = \text{pearson\_chi2} / \text{df\_residual}$ (ideally near `1.0`).
    pub dispersion_pearson: f64,
    /// Omnibus Likelihood Ratio $\chi^2 = 2 (\ell_{\text{NB}} - \ell_0(\hat{\beta}_0, \hat{\theta}_0)) \ge 0$ against the freely fitted null NB2 model.
    pub lr_chi2: f64,
    /// Numerator degrees of freedom for the omnibus test (`max(p - 1, 1)`).
    pub lr_df: f64,
    /// Upper-tail omnibus $\chi^2(\text{lr\_df})$ *P* value testing all non-intercept coefficients equal to zero.
    pub lr_p: f64,
    /// Likelihood ratio test statistic $2(\ell_{\text{NB}} - \ell_{\text{Poisson}}) \ge 0$ testing $H_0: 1/\theta = 0$ (Poisson) vs $H_1: 1/\theta > 0$ (NB2).
    pub lrt_vs_poisson_chi2: f64,
    /// Boundary-mixture *P* value for `lrt_vs_poisson_chi2` under $0.5 \chi^2_0 + 0.5 \chi^2_1$ (Self & Liang 1987): `0.5 * chi2_sf(lrt, 1)` for `lrt > 0`, `1.0` at `lrt == 0`.
    pub lrt_vs_poisson_p: f64,
    /// Akaike Information Criterion `-2 * log_lik_model + 2 * (p + 1)` (includes $\theta$).
    pub aic: f64,
    /// Small-sample corrected $\text{AIC}_c$ with `k = p + 1` (`f64::INFINITY` when `n - k - 1 <= 0`).
    pub aicc: f64,
    /// Schwarz Bayesian Information Criterion `-2 * log_lik_model + (p + 1) * ln(n)`.
    pub bic: f64,
    /// Fitted NB2 conditional means $\hat{\mu}_i = \exp(X_i \hat{\beta}) > 0$ aligned with complete-case rows (`len == n`).
    pub predicted_means: Vec<f64>,
}

//! Survival analysis: Kaplan–Meier curves, Greenwood / log-log confidence bands,
//! Brookmeyer–Crowley median survival CI, Log-rank (Mantel–Cox), Gehan–Breslow–Wilcoxon,
//! log-rank trend, Hazard Ratios, and Cox Proportional Hazards regression (Breslow, Efron, & Exact
//! ties) with Schoenfeld residual proportional-hazards diagnostics.
//!
//! Methods follow Kaplan & Meier (1958), Greenwood (1926), Kalbfleisch & Prentice (2002),
//! Brookmeyer & Crowley (1982), Mantel (1966), Peto & Peto (1972), Gehan (1965), Breslow (1970),
//! Tarone (1975), Berry, Kitchin & Mock (1991), Cox (1972), Breslow (1974), Efron (1977),
//! Gail, Lubin & Rubinstein (1981), Schoenfeld (1982), Therneau, Grambsch & Fleming (1990),
//! Grambsch & Therneau (1994), Harrell et al. (1982), with textbook treatments in Klein &
//! Moeschberger (2003) and Therneau & Grambsch (2000).
//!
//! References:
//! - Kaplan, E. L., & Meier, P. (1958). Nonparametric estimation from incomplete observations.
//!   *Journal of the American Statistical Association*, 53(282), 457-481.
//!   `doi:10.1080/01621459.1958.10501452`.
//! - Greenwood, M. (1926). The natural duration of cancer. *Reports on Public Health and Medical
//!   Subjects*, No. 33. London: HMSO.
//! - Kalbfleisch, J. D., & Prentice, R. L. (2002). *The Statistical Analysis of Failure Time Data*
//!   (2nd ed.). New York: Wiley.
//! - Brookmeyer, R., & Crowley, J. (1982). A confidence interval for the median survival time.
//!   *Biometrics*, 38(1), 29-41. `doi:10.2307/2530286`.
//! - Mantel, N., & Haenszel, W. (1959). Statistical aspects of the analysis of data from
//!   retrospective studies of disease. *Journal of the National Cancer Institute*, 22(4), 719-748.
//! - Mantel, N. (1966). Evaluation of survival data and two new rank order statistics arising in
//!   its consideration. *Cancer Chemotherapy Reports*, 50(3), 163-170.
//! - Greenland, S., & Robins, J. M. (1985). Estimation of a common effect parameter from sparse
//!   follow-up data. *Biometrics*, 41(1), 55-68. `doi:10.2307/2530643`.
//! - Peto, R., & Peto, J. (1972). Asymptotically efficient rank invariant test procedures.
//!   *Journal of the Royal Statistical Society, Series A*, 135(2), 185-207. `doi:10.2307/2344317`.
//! - Gehan, E. A. (1965). A generalized Wilcoxon test for comparing arbitrarily singly-censored
//!   samples. *Biometrika*, 52(1/2). `doi:10.1093/biomet/52.1-2.203`.
//! - Breslow, N. (1970). A generalized Kruskal-Wallis test for comparing K samples subject to
//!   unequal patterns of censorship. *Biometrika*, 57(3), 579-594. `doi:10.1093/biomet/57.3.579`.
//! - Tarone, R. E. (1975). Tests for trend in life table analysis. *Biometrika*, 62(3), 679-682.
//!   `doi:10.1093/biomet/62.3.679`.
//! - Berry, G., Kitchin, R. M., & Mock, P. A. (1991). A comparison of two simple hazard ratio
//!   estimators based on the logrank test. *Statistics in Medicine*, 10(5), 749-755.
//!   `doi:10.1002/sim.4780100510`.
//! - Machin, D., Cheung, Y. B., & Parmar, M. K. B. (2006). *Survival Analysis: A Practical
//!   Approach* (2nd ed.). Chichester: Wiley.
//! - Cox, D. R. (1972). Regression models and life-tables. *Journal of the Royal Statistical
//!   Society, Series B*, 34(2), 187-220. `doi:10.1111/j.2517-6161.1972.tb00899.x`.
//! - Breslow, N. (1974). Covariance analysis of censored survival data. *Biometrics*, 30(1).
//!   `doi:10.2307/2529620`.
//! - Efron, B. (1977). The efficiency of Cox's likelihood function for censored data. *Journal of
//!   the American Statistical Association*, 72(359), 557-565. `doi:10.1080/01621459.1977.10480613`.
//! - Schoenfeld, D. (1982). Partial residuals for the proportional hazards regression model.
//!   *Biometrika*, 69(1), 239-241. `doi:10.1093/biomet/69.1.239`.
//! - Therneau, T. M., Grambsch, P. M., & Fleming, T. R. (1990). Martingale-based residuals for
//!   survival models. *Biometrika*, 77(1), 147-160. `doi:10.1093/biomet/77.1.147`.
//! - Grambsch, P. M., & Therneau, T. M. (1994). Proportional hazards tests and diagnostics based on
//!   weighted residuals. *Biometrika*, 81(3), 515-526. `doi:10.1093/biomet/81.3.515`.
//! - Harrell, F. E., Califf, R. M., Pryor, D. B., Lee, K. L., & Rosati, R. A. (1982). Evaluating
//!   the yield of medical tests. *JAMA*, 247(18), 2543-2546. `doi:10.1001/jama.247.18.2543`.
//! - Klein, J. P., & Moeschberger, M. L. (2003). *Survival Analysis: Techniques for Censored and
//!   Truncated Data* (2nd ed.). New York: Springer.
//! - Royston, P., & Parmar, M. K. B. (2013). Restricted mean survival time: an alternative to the
//!   hazard ratio for the design and analysis of randomized trials with a time-to-event outcome.
//!   *BMC Medical Research Methodology*, 13, 152. `doi:10.1186/1471-2288-13-152`.
//! - Uno, H., Claggett, B., Tian, L., Inoue, E., Gallo, P., Miyata, T., Schrag, D., Takeuchi, M.,
//!   Uyama, Y., Zhao, L., Skali, H., Solomon, S., Jacobus, S., Hughes, M., Packer, M., & Wei, L.-J.
//!   (2014). Moving beyond the hazard ratio in quantifying the between-group difference in survival
//!   analysis. *Journal of Clinical Oncology*, 32(22), 2380-2385.
//!   `doi:10.1200/JCO.2014.55.2208`.
//! - Therneau, T. M., & Grambsch, P. M. (2000). *Modeling Survival Data: Extending the Cox Model*.
//!   New York: Springer. `doi:10.1007/978-1-4757-3294-8`.

mod cox;
mod km;
mod sheet;
#[cfg(test)]
mod tests;

pub use cox::{CoxSubject, SchoenfeldTimeTransform, cox_ph_regression, cox_ph_regression_with_schoenfeld_transform};
pub(crate) use cox::{CoxTimeCluster, OrderedCoxSubject, PreparedCoxOrder, cox_eval_ordered_with_offset, prepare_cox_ordered};
pub use km::{
    compare_rmst_groups, compare_survival_curves, kaplan_meier_curve, kaplan_meier_rmst, kaplan_meier_rmst_group, log_rank_trend_test,
    resolve_rmst_horizon, two_cohort_hazard_ratio,
};
pub use sheet::{executed_survival_multiplicity_method, kaplan_meier_level_numbering, run_survival_analysis};
pub(crate) use sheet::{non_degenerate_ci_cell, non_degenerate_overlay_ci};

use curvebook_doc::CoxTieMethod;
use curvebook_math::ConfidenceLevel;
use serde::{Deserialize, Serialize};

// ============================================================================
// Typed Outputs
// ============================================================================

/// Single time step on a Kaplan–Meier survival curve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KaplanMeierStep {
    /// Distinct observed follow-up time `t >= 0` (`t = 0.0` sentinel step emitted only if present or implied).
    pub time: f64,
    /// Number of subjects still at risk immediately before `time` (`n_i`).
    pub n_at_risk: usize,
    /// Number of uncensored events observed exactly at `time` (`d_i`).
    pub n_events: usize,
    /// Number of subjects right-censored at `time` (removed from risk set after events at `time`).
    pub n_censored: usize,
    /// Kaplan–Meier product-limit survival probability $S(t)$ in `[0, 1]`.
    pub survival: f64,
    /// Greenwood (1926) asymptotic standard error $\mathrm{SE}[S(t)]$ (`0.0` before any event at
    /// $S(t) = 1$; also `0.0` at $S(t) = 0$ where the $n_i = d_i$ Greenwood term is indeterminate
    /// $0 \times \infty$ and omitted from the cumulative sum, so pointwise CIs are `None`).
    pub greenwood_se: f64,
    /// Lower endpoint of pointwise confidence interval in `[0, 1]` at configured `ConfidenceLevel`
    /// (log-log Kalbfleisch–Prentice or linear plain); `None` when undefined or degenerate at
    /// survival boundaries ($S(t) = 1$ before any event, $S(t) = 0$ after the risk set drops to
    /// zero, or when bounds collapse within rounding).
    pub ci_lower: Option<f64>,
    /// Upper endpoint of pointwise confidence interval in `[0, 1]` at configured `ConfidenceLevel`;
    /// `None` when undefined or degenerate at survival boundaries.
    pub ci_upper: Option<f64>,
}

const fn default_km_confidence() -> ConfidenceLevel {
    ConfidenceLevel::DEFAULT_95
}

/// Complete Kaplan–Meier summary for a single cohort.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KaplanMeierCohortResult {
    /// Cohort / group display label.
    pub label: String,
    /// Total number of subjects in the cohort (`n_events + n_censored + still at risk`).
    pub n_total: usize,
    /// Total number of uncensored failure events observed in this cohort.
    pub n_events: usize,
    /// Total number of right-censored observations in this cohort.
    pub n_censored: usize,
    /// Estimated median survival time where $S(t)$ reaches/crosses `0.5` (`None` if survival never drops to `<= 0.5`).
    pub median_survival: Option<f64>,
    /// Two-sided Brookmeyer–Crowley (1982) confidence interval `(lower, upper)` for median survival (`None` endpoints when median or upper/lower crossing is not reached).
    pub median_ci: (Option<f64>, Option<f64>),
    /// Confidence level at which pointwise survival CIs and `median_ci` were constructed.
    #[serde(default = "default_km_confidence")]
    pub confidence_level: ConfidenceLevel,
    /// Chronologically ordered event/censoring steps across distinct follow-up times.
    pub steps: Vec<KaplanMeierStep>,
}

/// Per-cohort Restricted Mean Survival Time (RMST) up to horizon `tau` (Klein & Moeschberger 2003).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RmstGroupResult {
    /// Cohort / group display label.
    pub label: String,
    /// Restriction time horizon `tau > 0`.
    pub tau: f64,
    /// Step-function integral $\int_0^\tau \hat{S}(t)\,dt$ of the Kaplan–Meier curve.
    pub rmst: f64,
    /// Greenwood-type asymptotic standard error $\mathrm{SE}[\widehat{\mathrm{RMST}}(\tau)]$.
    pub se: f64,
    /// Two-sided normal confidence interval `(lower, upper)` at `confidence_level`.
    pub ci: (f64, f64),
    /// Confidence level at which `ci` was constructed.
    pub confidence_level: ConfidenceLevel,
}

/// Between-group RMST contrast (difference and ratio) for two independent cohorts at horizon `tau`
/// (Royston & Parmar 2013; Uno et al. 2014).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RmstComparisonResult {
    /// First cohort label (`A`).
    pub label_a: String,
    /// Second cohort label (`B`).
    pub label_b: String,
    /// Common restriction time horizon `tau > 0`.
    pub tau: f64,
    /// RMST difference $\widehat{\mathrm{RMST}}_A(\tau) - \widehat{\mathrm{RMST}}_B(\tau)$.
    pub diff: f64,
    /// Standard error $\sqrt{\widehat{\mathrm{Var}}(\widehat{\mathrm{RMST}}_A) + \widehat{\mathrm{Var}}(\widehat{\mathrm{RMST}}_B)}$.
    pub diff_se: f64,
    /// Two-sided normal confidence interval for `diff`.
    pub diff_ci: (f64, f64),
    /// Two-sided Wald *p*-value testing $H_0: \mathrm{RMST}_A(\tau) = \mathrm{RMST}_B(\tau)$.
    pub diff_p_value: f64,
    /// RMST ratio $\widehat{\mathrm{RMST}}_A(\tau) / \widehat{\mathrm{RMST}}_B(\tau)$ (`None` if $\widehat{\mathrm{RMST}}_B \le 0$).
    pub ratio: Option<f64>,
    /// Two-sided log-scale delta-method CI for `ratio` (`None` if either RMST is $\le 0$).
    pub ratio_ci: Option<(f64, f64)>,
    /// Two-sided Wald *p*-value on $\ln(\widehat{\mathrm{RMST}}_A / \widehat{\mathrm{RMST}}_B)$ (`None` if either RMST is $\le 0$).
    pub ratio_p_value: Option<f64>,
    /// Confidence level at which `diff_ci` and `ratio_ci` were constructed.
    pub confidence_level: ConfidenceLevel,
}

/// Complete Restricted Mean Survival Time (RMST) analysis across one or more cohorts at a common
/// horizon `tau`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RmstAnalysisResult {
    /// Common restriction time horizon `tau > 0` actually used.
    pub tau: f64,
    /// `true` when `tau` was automatically set to the minimum of the cohorts' largest follow-up times.
    pub tau_is_default: bool,
    /// Per-cohort RMST estimates.
    pub groups: Vec<RmstGroupResult>,
    /// Pairwise between-group RMST differences and ratios (empty for a single cohort).
    pub comparisons: Vec<RmstComparisonResult>,
}

/// Two-group hazard ratio summary from observed/expected (log-rank/Pike), Mantel–Haenszel
/// common hazard ratio (Berry, Kitchin & Mock 1991; Greenland & Robins 1985), and Peto's
/// one-step estimator (Berry, Kitchin & Mock 1991).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HazardRatioResult {
    /// Ratio of observed-to-expected rates `(O_A / E_A) / (O_B / E_B)` (`f64::NAN` if `E_A <= 0`,
    /// `E_B <= 0`, or `O_B <= 0`).
    pub log_rank_hr: f64,
    /// Confidence interval for `log_rank_hr` via `SE(ln HR_OE) = sqrt(1 / E_A + 1 / E_B)`; `None`
    /// when `log_rank_hr` is non-estimable or `O_A <= 0`.
    pub log_rank_ci: Option<(f64, f64)>,
    /// Genuine Mantel–Haenszel common hazard/rate ratio `sum(d_Aj * n_Bj / n_j) /
    /// sum(d_Bj * n_Aj / n_j)` (`f64::NAN` if the denominator sum `S <= 0`).
    pub mantel_haenszel_hr: f64,
    /// Confidence interval for `mantel_haenszel_hr` via Greenland & Robins (1985) variance
    /// `sum(d_j * n_Aj * n_Bj / n_j^2) / (R * S)`; `None` when non-estimable (`R <= 0` or `S <= 0`).
    pub mantel_haenszel_ci: Option<(f64, f64)>,
    /// Peto one-step log-rank hazard ratio `exp((O_A - E_A) / V)` (`f64::NAN` when `V <= 0`).
    pub peto_one_step_hr: f64,
    /// Confidence interval for `peto_one_step_hr` with `SE(ln HR) = 1 / sqrt(V)`; `None` when `V <= 0`.
    pub peto_one_step_ci: Option<(f64, f64)>,
}

impl HazardRatioResult {
    /// Returns `Some(hr)` when `log_rank_hr` is finite and estimable, else `None`.
    pub fn log_rank_hr_opt(&self) -> Option<f64> {
        self.log_rank_hr.is_finite().then_some(self.log_rank_hr)
    }

    /// Returns `Some(hr)` when `mantel_haenszel_hr` is finite and estimable, else `None`.
    pub fn mantel_haenszel_hr_opt(&self) -> Option<f64> {
        self.mantel_haenszel_hr.is_finite().then_some(self.mantel_haenszel_hr)
    }

    /// Returns `Some(hr)` when `peto_one_step_hr` is finite and estimable, else `None`.
    pub fn peto_one_step_hr_opt(&self) -> Option<f64> {
        self.peto_one_step_hr.is_finite().then_some(self.peto_one_step_hr)
    }
}

/// Omnibus multi-cohort survival curve comparison test result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurvivalComparisonResult {
    /// Comparison test name (e.g. `"Log-rank (Mantel-Cox)"`, `"Gehan-Breslow-Wilcoxon"`, `"Log-rank test for trend"`).
    pub test_name: String,
    /// Chi-square test statistic ($\ge 0$, or `f64::NAN` when non-estimable due to zero events or zero covariance rank).
    pub chi_square: f64,
    /// Asymptotic chi-square degrees of freedom from covariance matrix rank (`<= k - 1` for homogeneity, `1` for log-rank trend; `f64::NAN` when non-estimable).
    pub df: f64,
    /// Upper-tail $\chi^2(\text{df})$ *P* value testing identical survival curves across cohorts (`f64::NAN` when non-estimable).
    pub p_value: f64,
}

/// Single covariate estimate from Cox Proportional Hazards regression (Cox 1972).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoxCovariateResult {
    /// Predictor column or encoded dummy-level term label.
    pub name: String,
    /// Maximum partial-likelihood log-hazard regression coefficient $\hat{\beta}$.
    pub beta: f64,
    /// Asymptotic standard error $\sqrt{I(\hat{\beta})^{-1}_{jj}}$ from the observed partial-likelihood information matrix.
    pub se: f64,
    /// Wald test statistic $\hat{\beta} / \mathrm{SE}(\hat{\beta})$.
    pub z_statistic: f64,
    /// Two-sided Wald *P* value $2 \Phi(-|z|)$ testing $H_0: \beta_j = 0$.
    pub p_value: f64,
    /// Estimated hazard ratio $\exp(\hat{\beta}) > 0$ per 1-unit increase in the covariate.
    pub hazard_ratio: f64,
    /// Two-sided confidence interval for `hazard_ratio` at configured `ConfidenceLevel` (Wald $\exp(\hat{\beta} \pm z_{\alpha/2}\mathrm{SE})$, or profile-likelihood bounds when requested and converged; `NaN` under separation).
    pub hr_ci: (f64, f64),
    /// Grambsch–Therneau (1994) Pearson correlation `rho` between scaled Schoenfeld residuals and left-continuous Kaplan–Meier (or rank) transformed event time (`f64::NAN` when `< 3` events, `< 2` distinct event times, or covariance is unavailable).
    pub schoenfeld_rho: f64,
    /// Two-sided proportional-hazards diagnostic *P* value testing $H_0: \rho = 0$ (`f64::NAN` when `< 3` events, `< 2` distinct event times, or covariance is unavailable).
    pub schoenfeld_p: f64,
}

/// Single time-indexed baseline cumulative hazard and survival point from a Cox PH fit
/// (evaluated at the sample mean covariates). `cum_hazard` is the Breslow (1974) estimator
/// (Efron-adjusted under Efron ties) and `survival = exp(-cum_hazard)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CoxBaselinePoint {
    /// Event follow-up time `t >= 0` (`t = 0.0` initial anchor plus distinct observed event times).
    pub time: f64,
    /// Baseline cumulative hazard $H_0(t)$ evaluated at sample-mean covariates.
    pub cum_hazard: f64,
    /// Baseline survival probability $S_0(t) = \exp(-H_0(t)) \in [0, 1]$ at sample-mean covariates.
    pub survival: f64,
}

/// Complete Cox Proportional Hazards regression output (Cox 1972; Therneau & Grambsch 2000).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoxPhResult {
    /// Number of complete subjects included in the partial likelihood fit.
    pub n_subjects: usize,
    /// Total count of uncensored failure events across `n_subjects`.
    pub n_events: usize,
    /// Partial-likelihood tied-event-time handling method (`Breslow`, `Efron`, or `Exact`).
    pub tie_method: CoxTieMethod,
    /// True if Newton–Raphson step-halving converged within gradient/step tolerances.
    pub converged: bool,
    /// Number of Newton–Raphson iterations executed.
    pub iterations: usize,
    /// Null partial log-likelihood $\ell(0)$ at zero coefficients.
    pub log_lik_null: f64,
    /// Fitted partial log-likelihood $\ell(\hat{\beta})$ at convergence.
    pub log_lik_model: f64,
    /// Harrell's *C*-index concordance probability in `[0, 1]` over comparable subject pairs (Harrell et al. 1982);
    /// `None` when `comparable_pairs == 0` (for example when all events occur at identical times).
    pub concordance: Option<f64>,
    /// Total number of non-tied comparable pairs contributing to Harrell's *C*-index denominator (`0` makes `concordance` `None`).
    #[serde(default)]
    pub comparable_pairs: usize,
    /// Omnibus Likelihood Ratio $\chi^2 = 2(\ell(\hat{\beta}) - \ell(0))$ on `covariates.len()` degrees of freedom.
    pub likelihood_ratio_chi2: f64,
    /// Upper-tail $\chi^2(p)$ *P* value for the omnibus likelihood-ratio test.
    pub likelihood_ratio_p: f64,
    /// Omnibus Wald $\chi^2 = \hat{\beta}^\top I(\hat{\beta}) \hat{\beta}$ on `p` degrees of freedom.
    pub wald_chi2: f64,
    /// Upper-tail $\chi^2(p)$ *P* value for the omnibus Wald test.
    pub wald_p: f64,
    /// Omnibus Score (log-rank multivariate) $\chi^2 = U(0)^\top I(0)^{-1} U(0)$ on `p` degrees of freedom.
    pub score_chi2: f64,
    /// Upper-tail $\chi^2(p)$ *P* value for the omnibus Score test.
    pub score_p: f64,
    /// Global Grambsch–Therneau (1994) scaled Schoenfeld proportional-hazards $\chi^2$ test statistic.
    pub global_schoenfeld_chi2: f64,
    /// Degrees of freedom for the global proportional-hazards Schoenfeld test (`p`).
    pub global_schoenfeld_df: f64,
    /// Upper-tail $\chi^2(p)$ *P* value testing global proportional hazards (`p < 0.05` warns of non-proportionality).
    pub global_schoenfeld_p: f64,
    /// Ordered per-covariate coefficient, hazard ratio, confidence interval, and Schoenfeld check results.
    pub covariates: Vec<CoxCovariateResult>,
    /// Per-subject Martingale residuals $M_i = \delta_i - \hat{H}(t_i | X_i)$ in input subject order.
    pub martingale_residuals: Vec<f64>,
    /// Per-subject symmetric deviance residuals derived from `martingale_residuals` (Therneau & Grambsch 2000).
    pub deviance_residuals: Vec<f64>,
    /// Estimated baseline cumulative hazard and survival trajectory evaluated at sample-mean covariates.
    pub baseline_survival: Vec<CoxBaselinePoint>,
    /// Inverse Fisher information covariance matrix `Cov(beta_hat)` (`p x p`).
    #[serde(default)]
    pub cov_beta: Vec<Vec<f64>>,
    /// Parameter correlation matrix `Corr(beta_hat)` derived from `cov_beta` (`p x p`).
    #[serde(default)]
    pub correlation_matrix: Vec<Vec<f64>>,
}

//! Generalized Linear Model (GLM) analysis specification types.

use super::{ModelFormulaSpec, RegressionCiMethod, WeightingScheme, is_default};

/// Exponential-dispersion family and canonical link for Generalized Linear Models (`crates/stats::regression`; McCullagh & Nelder 1989).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum GlmFamily {
    /// Gaussian error with identity link `E[Y | X] = X beta` (ordinary multivariable linear regression via QR/SVD).
    #[default]
    #[serde(alias = "linear")]
    Linear,
    /// Binomial Bernoulli error (`Y in {0, 1}`) with canonical logit link `ln(p / (1 - p)) = X beta` fitted by IRLS, reporting odds ratios `exp(beta_j)` and Hosmer–Lemeshow / Tjur `R^2` diagnostics.
    #[serde(alias = "logistic")]
    Logistic,
    /// Poisson count error (`Y in {0, 1, 2, ...}`) with canonical log link `ln(E[Y | X]) = X beta` fitted by IRLS, reporting rate ratios `exp(beta_j)` and Pearson/deviance dispersion diagnostics.
    #[serde(alias = "poisson")]
    Poisson,
    /// Negative Binomial NB2 count error (`Var(Y) = mu + mu^2 / theta`, `Y in {0, 1, 2, ...}`) with log link `ln(E[Y | X]) = X beta`, alternating IRLS for `beta` with profile-likelihood MLE for dispersion `theta` (Lawless 1987; Venables & Ripley 2002; Hilbe 2011).
    #[serde(alias = "negative_binomial", alias = "negbin", alias = "nb")]
    NegativeBinomial,
}

/// Observation weighting specification for [`GlmSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum GlmWeightSpec {
    /// Unweighted estimation (default).
    #[default]
    None,
    /// Analytical response/predictor weighting scheme (`1/Y^2`, `1/|Y|`, `1/|Y|^k`, `1/|X|`, `1/X^2`).
    Scheme(WeightingScheme),
    /// Explicit zero-based non-negative weight column index on the source sheet.
    Column(usize),
}

/// Dispersion / covariance estimation mode for [`GlmSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum GlmDispersionMode {
    /// Canonical model dispersion (`phi = 1` for Logistic/Poisson, residual MSE for Linear; default).
    #[default]
    #[serde(alias = "canonical")]
    Canonical,
    /// Quasi-Poisson Pearson chi-square dispersion scaling (`phi_hat = X^2 / df`).
    #[serde(alias = "quasi_poisson", alias = "quasipoisson")]
    QuasiPoisson,
    /// Heteroscedasticity-consistent sandwich covariance estimator (Huber–White HC).
    #[serde(alias = "robust_sandwich", alias = "sandwich", alias = "hc")]
    RobustSandwich,
}

/// Multivariable Generalized Linear Model specification (`MultipleVariables`, `Xy`, or `Column` sheets).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GlmSpec {
    /// Error distribution and link function (`Linear`, `Logistic`, or `Poisson`).
    pub family: GlmFamily,
    /// Zero-based variable column index of the dependent outcome variable *Y*.
    pub response_column: usize,
    /// Ordered zero-based predictor column indices (continuous covariates and categorical factors).
    pub predictor_columns: Vec<usize>,
    /// Optional `(categorical_col_idx, reference_level_label)` overrides selecting the reference dummy-coding level; columns absent here use the first level of [`crate::VariableColumn::ordered_levels`].
    pub reference_levels: Vec<(usize, String)>,
    /// When `true`, computes Variance Inflation Factors (`VIF_j = 1 / (1 - R_j^2)`) across predictors to diagnose multicollinearity.
    pub compute_vif: bool,
    /// Optional explicit [`ModelFormulaSpec`] supporting intercept toggle, 2-/3-way interactions, powers, and square roots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<ModelFormulaSpec>,
    /// Optional reduced nested [`ModelFormulaSpec`] compared against the primary model via Extra-SS *F* (Linear) or deviance LRT (Logistic/Poisson) and `Delta AICc`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nested_comparison: Option<ModelFormulaSpec>,
    /// Observation weighting specification (`None`, analytical `WeightingScheme`, or explicit weight column).
    #[serde(default, skip_serializing_if = "is_default")]
    pub weights: GlmWeightSpec,
    /// Dispersion / covariance estimation mode (`Canonical`, `QuasiPoisson`, or `RobustSandwich`).
    #[serde(default, skip_serializing_if = "is_default")]
    pub dispersion_mode: GlmDispersionMode,
    /// Optional classification probability cutoff in `(0, 1)` for Logistic GLMs (`None` defaults to `0.5`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classification_cutoff: Option<f64>,
    /// Confidence-interval method (`Wald` or `ProfileLikelihood`) for regression parameters and odds/rate ratios.
    #[serde(default, skip_serializing_if = "is_default")]
    pub ci_method: RegressionCiMethod,
    /// When `true`, emits row-level leverage `h_ii`, Cook's `D`, DFBETAs, and standardized/studentized/deviance residuals.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub emit_influence_diagnostics: bool,
}

impl Default for GlmSpec {
    fn default() -> Self {
        Self {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: Vec::new(),
            reference_levels: Vec::new(),
            compute_vif: true,
            formula: None,
            nested_comparison: None,
            weights: GlmWeightSpec::None,
            dispersion_mode: GlmDispersionMode::Canonical,
            classification_cutoff: None,
            ci_method: RegressionCiMethod::Wald,
            emit_influence_diagnostics: false,
        }
    }
}

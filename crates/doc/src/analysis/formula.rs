//! Shared model formula specifications (`GlmSpec`, `CoxProportionalHazards`, `FactorialAnovaSpec`).

use super::default_true;
#[cfg(doc)]
use super::{FactorialAnovaSpec, GlmSpec, SurvivalAnalysisSpec};

/// Single term in a linear predictor formula shared by [`GlmSpec`],
/// [`SurvivalAnalysisSpec::CoxProportionalHazards`], and [`FactorialAnovaSpec`].
///
/// For [`GlmSpec`] and [`SurvivalAnalysisSpec::CoxProportionalHazards`], all column indices are
/// **zero-based sheet column indices** on the source table (for example, in a 3-column sheet
/// `(Y, X, Z)` with `response_column: 0` and `predictor_columns: [1]`, predictor `X` is `1`, not `0`)
/// and every referenced column must appear in `predictor_columns`. JSON shapes:
/// `{"Main": 1}`, `{"Interaction2": [1, 2]}`, `{"Interaction3": [1, 2, 3]}`,
/// `{"Power": {"column": 1, "degree": 2}}`, `{"Sqrt": 1}`, `{"Ln": 1}`, `{"Log10": 1}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum FormulaTerm {
    /// Main effect of zero-based sheet column index (must be listed in `predictor_columns`).
    Main(usize),
    /// Two-way interaction between zero-based sheet column indices `(a, b)`.
    Interaction2(usize, usize),
    /// Three-way interaction among zero-based sheet column indices `(a, b, c)`.
    Interaction3(usize, usize, usize),
    /// Polynomial power transform `X_column^degree` (for example `degree = 2` or `3`).
    Power {
        /// Zero-based continuous sheet column index (must be listed in `predictor_columns`).
        column: usize,
        /// Positive integer exponent (`>= 2`).
        degree: u8,
    },
    /// Square-root transform `sqrt(X_col)` of a non-negative continuous sheet column (`X >= 0`).
    Sqrt(usize),
    /// Natural-logarithm transform `ln(X_col)` of a strictly positive continuous sheet column (`X > 0`).
    Ln(usize),
    /// Base-10 logarithm transform `log10(X_col)` of a strictly positive continuous sheet column (`X > 0`).
    Log10(usize),
}

/// Explicit linear-predictor formula specification shared across generalized linear models,
/// Cox proportional hazards models, and selective-term factorial ANOVA.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ModelFormulaSpec {
    /// When `true` (default), includes an intercept column in the design matrix (ignored by Cox PH baseline hazard).
    #[serde(default = "default_true")]
    pub include_intercept: bool,
    /// Ordered model terms compiled into the design matrix.
    #[serde(default)]
    pub terms: Vec<FormulaTerm>,
}

impl Default for ModelFormulaSpec {
    fn default() -> Self {
        Self { include_intercept: true, terms: Vec::new() }
    }
}

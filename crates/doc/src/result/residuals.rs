//! Model-specific residual definitions, scales, and normality-calibration metadata (`SC-A5.1`).

/// Statistical definition of model residuals returned for diagnostics and assumption checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ResidualKind {
    /// Pooled raw response residual `e_i = y_i - y_hat_i` (equal-variance Student t, ordinary ANOVA, ANCOVA, OLS).
    PooledRaw,
    /// Log-scale pooled residual `e_i = ln(y_i) - ln(y_hat_i)` (lognormal t-test / lognormal ANOVA).
    PooledLog,
    /// Within-group standardized residual `e_gj = (y_gj - y_bar_g) / s_g` (Welch unequal-variance t / ANOVA).
    GroupStandardized,
    /// Log-scale within-group standardized residual `e_gj = (ln(y_gj) - mean(ln y_g)) / s_g` (lognormal Welch t-test).
    LogGroupStandardized,
    /// Within-pair centered difference `e_i = d_i - d_bar` (paired t-test).
    PairedCenteredDifference,
    /// Within-pair centered log-difference `e_i = ln(a_i / b_i) - mean(ln(a / b))` (ratio paired t-test).
    PairedCenteredLogDifference,
    /// Conditional subject-centered residual `e_ij = y_ij - y_hat_ij_cond` (RM ANOVA / REML mixed models).
    Conditional,
    /// Marginal residual `e_ij = y_ij - X_ij * beta_hat` (retains within-subject correlation).
    Marginal,
    /// Weighted regression residual `sqrt(w_i) * (y_i - y_hat_i)` (WLS / weighted nonlinear regression).
    Weighted,
    /// GLM Pearson residual `(y_i - mu_i) / sqrt(V(mu_i))` (non-Gaussian; never Shapiro-Wilk tested).
    GlmPearson,
    /// GLM signed deviance residual `sign(y_i - mu_i) * sqrt(d_i)` (non-Gaussian; never Shapiro-Wilk tested).
    GlmDeviance,
}

/// Numeric scale on which model residuals are expressed (`SC-A5.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ResidualScale {
    /// Original response units (`y - y_hat`).
    Response,
    /// Natural-logarithm response units (`ln(y) - ln(y_hat)`).
    LogResponse,
    /// Dimensionless standardized units (divided by group SD or `sqrt(V(mu))`).
    Standardized,
    /// Square-root weighted response units (`sqrt(w) * (y - y_hat)`).
    WeightedResponse,
    /// Signed deviance square-root units (`sign(y - mu) * sqrt(d_i)`).
    Deviance,
}

/// Calibration regime governing Shapiro-Wilk normality diagnostics on a residual vector (`SC-A5.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ResidualNormalityCalibration {
    /// Independent homoscedastic Gaussian-error residuals (non-rejection still does not confirm normality).
    StandardGaussian,
    /// Heteroscedastic / group-standardized residuals (e.g. Welch): variance estimation distorts null W.
    HeteroscedasticCaveat,
    /// Dependent repeated-measures / mixed-model conditional residuals: correlation distorts null W.
    DependentCaveat,
    /// Non-Gaussian error family (logistic, Poisson, NB2): Shapiro-Wilk normality testing is inapplicable.
    InapplicableNonGaussian,
}

impl ResidualKind {
    /// Default numeric scale associated with this residual definition.
    #[must_use]
    pub const fn default_scale(self) -> ResidualScale {
        match self {
            Self::PooledRaw | Self::PairedCenteredDifference | Self::Conditional | Self::Marginal => ResidualScale::Response,
            Self::PooledLog | Self::PairedCenteredLogDifference => ResidualScale::LogResponse,
            Self::GroupStandardized | Self::LogGroupStandardized | Self::GlmPearson => ResidualScale::Standardized,
            Self::Weighted => ResidualScale::WeightedResponse,
            Self::GlmDeviance => ResidualScale::Deviance,
        }
    }

    /// Calibration caveat regime governing Gaussian normality diagnostics for this residual kind.
    #[must_use]
    pub const fn normality_calibration(self) -> ResidualNormalityCalibration {
        match self {
            Self::PooledRaw | Self::PooledLog | Self::PairedCenteredDifference | Self::PairedCenteredLogDifference | Self::Weighted => {
                ResidualNormalityCalibration::StandardGaussian
            }
            Self::GroupStandardized | Self::LogGroupStandardized => ResidualNormalityCalibration::HeteroscedasticCaveat,
            Self::Conditional | Self::Marginal => ResidualNormalityCalibration::DependentCaveat,
            Self::GlmPearson | Self::GlmDeviance => ResidualNormalityCalibration::InapplicableNonGaussian,
        }
    }

    /// Default Residual Normal Q-Q reference line for `n` residuals (`None` when `n < 3`; `SC-A5.3`).
    #[must_use]
    pub const fn default_qq_reference_line(self, n: usize) -> Option<QqReferenceLineMode> {
        if n < 3 {
            return None;
        }
        Some(match self.default_scale() {
            ResidualScale::Standardized => QqReferenceLineMode::IdentityLine,
            ResidualScale::Response | ResidualScale::LogResponse | ResidualScale::WeightedResponse | ResidualScale::Deviance => {
                QqReferenceLineMode::QuartileLine
            }
        })
    }

    /// Short plain-language label describing this residual definition.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PooledRaw => "Pooled raw residuals",
            Self::PooledLog => "Pooled log-scale residuals",
            Self::GroupStandardized => "Group-standardized residuals",
            Self::LogGroupStandardized => "Log-scale group-standardized residuals",
            Self::PairedCenteredDifference => "Paired centered differences",
            Self::PairedCenteredLogDifference => "Paired centered log-differences",
            Self::Conditional => "Conditional subject-centered residuals",
            Self::Marginal => "Marginal residuals",
            Self::Weighted => "Weighted residuals",
            Self::GlmPearson => "GLM Pearson residuals",
            Self::GlmDeviance => "GLM signed deviance residuals",
        }
    }

    /// Plain-language Shapiro-Wilk calibration note matching `SC-A5.1` (diagnostics-only; never prescribes switching tests).
    #[must_use]
    pub const fn calibration_caveat(self) -> &'static str {
        match self.normality_calibration() {
            ResidualNormalityCalibration::StandardGaussian => {
                "Diagnostics-only Shapiro-Wilk W (Royston 1992, 1995): non-rejection does not confirm normality (small samples have low power and large samples can flag trivial departures); inspect the Normal Q-Q plot alongside this statistic."
            }
            ResidualNormalityCalibration::HeteroscedasticCaveat => {
                "Diagnostics-only Shapiro-Wilk W (Royston 1992, 1995) on heteroscedastic group-standardized residuals: non-rejection does not confirm normality, and estimating separate group variances distorts the null distribution of W, so treat W strictly as an informal check alongside the Normal Q-Q plot."
            }
            ResidualNormalityCalibration::DependentCaveat => {
                "Diagnostics-only Shapiro-Wilk W (Royston 1992, 1995) on dependent repeated-measures / mixed-model residuals: non-rejection does not confirm normality, and within-subject correlation distorts the null distribution of W (Pinheiro & Bates 2000), so treat W strictly as an informal check alongside the Normal Q-Q plot."
            }
            ResidualNormalityCalibration::InapplicableNonGaussian => {
                "Gaussian Shapiro-Wilk normality testing is not applicable to binary or count GLM deviance/Pearson residuals (McCullagh & Nelder 1989)."
            }
        }
    }
}

/// Default reference-line semantics for a Residual Normal Q-Q plot (`SC-A5.3`, `F5.4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum QqReferenceLineMode {
    /// Line passing through the sample quartiles `(z_Q1, Q1)` and `(z_Q3, Q3)` (default for unstandardized residuals).
    QuartileLine,
    /// Unit-slope identity line `y = x` (default for standardized residuals).
    IdentityLine,
}

impl QqReferenceLineMode {
    /// Short plain-language label describing this Q-Q reference line.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::QuartileLine => "Quartile line through (Q1, Q3)",
            Self::IdentityLine => "Identity line (y = x)",
        }
    }
}

/// Single structured observation row in a canonical `Residuals` diagnostic tab (`SC-A5.2`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResidualDiagnosticRow {
    /// Observed response value in analysis units.
    pub observed: f64,
    /// Model-predicted / fitted value in analysis units.
    pub predicted: f64,
    /// Model-appropriate residual (see [`ResidualDefinition::kind`]).
    pub residual: f64,
    /// Absolute residual magnitude `|residual|`.
    pub abs_residual: f64,
    /// One-based deterministic observation order within the analyzed sample.
    pub row_order: usize,
    /// Blom (1958) expected standard normal quantile `Phi^-1((i - 0.375) / (n + 0.25))`.
    pub expected_normal_quantile: f64,
}

/// Model-linked residual metadata descriptor attached to a [`crate::ResultSheet`] (`SC-A5.1`, `SC-A5.3`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResidualDefinition {
    /// Statistical residual definition.
    pub kind: ResidualKind,
    /// Numeric scale of the residual values.
    pub scale: ResidualScale,
    /// Human-readable formula or model label tying these residuals to the fitted model.
    pub model_label: String,
    /// Calibration regime governing Gaussian normality diagnostics.
    pub calibration: ResidualNormalityCalibration,
    /// Default Residual Normal Q-Q reference-line mode (`None` when `n < 3` or Q-Q line is omitted; `SC-A5.3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qq_reference_line: Option<QqReferenceLineMode>,
}

impl ResidualDefinition {
    /// Construct a [`ResidualDefinition`] deriving the canonical scale and calibration regime from `kind`.
    #[must_use]
    pub fn new(kind: ResidualKind, model_label: impl Into<String>) -> Self {
        Self {
            kind,
            scale: kind.default_scale(),
            model_label: model_label.into(),
            calibration: kind.normality_calibration(),
            qq_reference_line: None,
        }
    }

    /// Populate the default Q-Q reference-line mode for `n` analyzed residuals (`None` when `n < 3`; `SC-A5.3`).
    #[must_use]
    pub const fn with_qq_reference_line_for_n(mut self, n: usize) -> Self {
        self.qq_reference_line = self.kind.default_qq_reference_line(n);
        self
    }
}

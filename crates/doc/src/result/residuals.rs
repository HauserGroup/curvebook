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

/// Single observation row of result-bound diagnostic coordinates (`SC-A5.4`, `SC-A5.5`).
///
/// References:
/// - Anscombe, F. J. (1973). Graphs in statistical analysis. *The American Statistician*, 27(1), 17-21.
/// - Cook, R. D., & Weisberg, S. (1982). *Residuals and Influence in Regression*. Chapman & Hall.
/// - Hullman, J., & Gelman, A. (2021). Designing for interactive exploratory data analysis requires
///   theories of graphical inference. *Harvard Data Science Review*, 3(3).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DiagnosticCoordinateRow {
    /// Row label from the bound residual tab.
    pub row_label: String,
    /// Observed response value `y` when reported by the result tab (never substituted from raw data).
    pub actual: Option<f64>,
    /// Model-predicted / fitted value `y_hat` when finite.
    pub predicted: Option<f64>,
    /// Signed model residual when reported and finite.
    pub residual: Option<f64>,
    /// Absolute residual magnitude `|residual|` (`>= 0.0`) when reported or derived from finite `residual`.
    pub abs_residual: Option<f64>,
    /// Blom (1958) expected standard normal quantile when reported and finite.
    pub expected_normal_quantile: Option<f64>,
    /// One-based observation order (`RowOrder` column when present, else 1-based tab row index).
    pub row_order: usize,
    /// Optional dataset label for multi-dataset fits (`"Data Set"` column).
    pub data_set_label: Option<String>,
}

/// Result-identity-bound diagnostic coordinate bundle for `ActualVsPredictedPlot`,
/// `HomoscedasticityPlot`, signed residual plots, and Normal Q-Q plots (`SC-A5.4`, `SC-A5.5`).
///
/// Bound strictly to one [`crate::ResultSheet`] and its emitted `Residuals` tab with zero
/// raw-data substitution.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DiagnosticCoordinateSet {
    /// Identity of the owning [`crate::ResultSheet`].
    pub result_sheet_id: crate::SheetId,
    /// Upstream source sheet identity recorded on [`crate::AnalysisSpec::source_sheet_id`].
    pub source_sheet_id: Option<crate::SheetId>,
    /// Bound diagnostic tab identifier within the result sheet.
    pub tab_id: String,
    /// Kind of the bound tab.
    pub tab_kind: crate::ResultTabKind,
    /// Model-specific residual definition when attached to the owning result sheet.
    pub residual_definition: Option<ResidualDefinition>,
    /// Default Residual Normal Q-Q reference line (`None` when `< 3` finite residuals or undefined).
    pub qq_reference_line: Option<QqReferenceLineMode>,
    /// `true` when actual-vs-predicted coordinates are available and the `y = x` identity line applies.
    pub actual_vs_predicted_identity_line: bool,
    /// `true` when all finite predicted values are identical (e.g., intercept-only model).
    pub constant_predicted: bool,
    /// `true` when finite residuals exist and have zero spread (all identical, e.g., exact zero fit).
    pub zero_residual_variance: bool,
    /// Count of tab rows missing at least one expected finite coordinate (blank, text, or non-finite).
    pub omitted_row_count: usize,
    /// Diagnostic coordinate rows in tab order.
    pub rows: Vec<DiagnosticCoordinateRow>,
}

impl DiagnosticCoordinateSet {
    /// `(predicted, actual)` pairs with both values finite (`ActualVsPredictedPlot`, `SC-A5.4`).
    #[must_use]
    pub fn actual_vs_predicted_points(&self) -> Vec<(f64, f64)> {
        self.rows.iter().filter_map(|r| Some((r.predicted?, r.actual?))).collect()
    }

    /// `(predicted, abs_residual)` pairs with both values finite and `abs_residual >= 0.0` (`HomoscedasticityPlot`, `SC-A5.5`).
    #[must_use]
    pub fn homoscedasticity_points(&self) -> Vec<(f64, f64)> {
        self.rows.iter().filter_map(|r| Some((r.predicted?, r.abs_residual?)).filter(|&(_, m)| m >= 0.0)).collect()
    }

    /// `(predicted, residual)` pairs with both values finite (signed residual plot).
    #[must_use]
    pub fn signed_residual_points(&self) -> Vec<(f64, f64)> {
        self.rows.iter().filter_map(|r| Some((r.predicted?, r.residual?))).collect()
    }

    /// `(expected_normal_quantile, residual)` pairs with both values finite (Normal Q-Q plot).
    ///
    /// Recomputes Blom (1958) plotting positions `p_i = (i - 0.375) / (n + 0.25)` over the active
    /// finite residual values whenever the table omits precomputed quantiles or contains missing rows.
    #[must_use]
    pub fn normal_qq_points(&self) -> Vec<(f64, f64)> {
        self.normal_qq_points_for_dataset(None)
    }

    /// `(expected_normal_quantile, residual)` pairs filtered to an optional `data_set` label with
    /// per-subset Blom (1958) normal quantiles matching the filtered finite residual scale (`SP*`).
    #[must_use]
    pub fn normal_qq_points_for_dataset(&self, data_set: Option<&str>) -> Vec<(f64, f64)> {
        let mut res_vals: Vec<f64> = self
            .rows
            .iter()
            .filter(|r| match data_set {
                Some(ds) => r.data_set_label.as_deref() == Some(ds),
                None => true,
            })
            .filter_map(|r| r.residual.filter(|v| v.is_finite()))
            .collect();
        res_vals.sort_by(f64::total_cmp);
        let n = res_vals.len();
        if n == 0 {
            return Vec::new();
        }
        let denom = (n as f64) + 0.25;
        res_vals
            .into_iter()
            .enumerate()
            .filter_map(|(rank, r)| {
                let p = ((rank as f64) + 0.625) / denom;
                curvebook_math::dist::norm_ppf(p).ok().filter(|q| q.is_finite()).map(|q| (q, r))
            })
            .collect()
    }
}

const EXCLUDED_DIAGNOSTIC_TAB_IDS: &[&str] = &[
    "glm-logistic-calibration",
    "glm-logistic-classification",
    "pca-scores",
    "pca-standardized-data",
    "cox-snell-residuals",
    "cox-covariate-residuals",
];

fn diag_cell_finite(cell: Option<&crate::ResultCell>) -> Option<f64> {
    match cell {
        Some(crate::ResultCell::Number { value, .. }) if value.is_finite() => Some(*value),
        Some(crate::ResultCell::Integer(i)) => Some(*i as f64),
        _ => None,
    }
}

fn diag_cell_usize(cell: Option<&crate::ResultCell>) -> Option<usize> {
    match cell {
        Some(crate::ResultCell::Integer(i)) if *i >= 0 => usize::try_from(*i).ok(),
        Some(crate::ResultCell::Number { value, .. })
            if value.is_finite() && *value >= 1.0 && value.fract() == 0.0 && *value <= (usize::MAX as f64) =>
        {
            Some(*value as usize)
        }
        _ => None,
    }
}

struct DiagnosticColumns {
    actual: Option<usize>,
    predicted: Option<usize>,
    residual: Option<usize>,
    abs_residual: Option<usize>,
    expected_qq: Option<usize>,
    row_order: Option<usize>,
    data_set: Option<usize>,
    /// `true` only when `residual` is the exact unweighted `Residual` header on `nonlinear_residuals`.
    allow_unweighted_actual_reconstruction: bool,
}

fn locate_diagnostic_columns(tab: &crate::ResultTab) -> DiagnosticColumns {
    let find_exact = |candidates: &[&str]| {
        tab.column_headers.iter().position(|h| {
            let trimmed = h.trim();
            candidates.iter().any(|c| trimmed.eq_ignore_ascii_case(c))
        })
    };
    let actual = find_exact(&["Observed", "Observed Y", "Actual"]).or_else(|| {
        tab.column_headers.iter().position(|h| {
            let low = h.trim().to_ascii_lowercase();
            low.starts_with("observed (")
        })
    });
    let predicted = find_exact(&["Predicted", "Predicted Y", "Predicted probability", "Predicted count", "Fitted", "Fitted Y"]);
    let exact_unweighted_res = find_exact(&["Residual", "Raw residual"]);
    let residual = exact_unweighted_res.or_else(|| find_exact(&["Deviance residual", "Weighted Residual", "Pearson residual"])).or_else(|| {
        tab.column_headers.iter().position(|h| {
            let low = h.trim().to_ascii_lowercase();
            low.starts_with("residual (")
        })
    });
    let abs_residual = find_exact(&["Absolute residual", "AbsResidual", "|Residual|"]);
    let expected_qq = find_exact(&["Expected normal quantile", "ExpectedNormalQuantile", "Q-Q Normal Quantile"]);
    let row_order = find_exact(&["Row", "RowOrder"]);
    let data_set = find_exact(&["Data Set"]);
    let allow_unweighted_actual_reconstruction = tab.id == "nonlinear_residuals" && actual.is_none() && exact_unweighted_res.is_some();
    DiagnosticColumns { actual, predicted, residual, abs_residual, expected_qq, row_order, data_set, allow_unweighted_actual_reconstruction }
}

impl crate::ResultSheet {
    /// Extract typed diagnostic coordinates bound strictly to this [`crate::ResultSheet`]'s
    /// emitted `Residuals` tab (`SC-A5.4`, `SC-A5.5`).
    ///
    /// Returns `None` when the result failed, is a Bland-Altman comparison, or has no eligible
    /// `Residuals` tab with predicted/actual/residual columns. Never substitutes raw table data.
    #[must_use]
    pub fn diagnostic_coordinates(&self) -> Option<DiagnosticCoordinateSet> {
        if matches!(self.status, crate::ResultStatus::Failed { .. }) || matches!(self.analysis.kind, crate::AnalysisKind::BlandAltman(_)) {
            return None;
        }
        let tab = self.tabs.iter().find(|t| {
            t.kind == crate::ResultTabKind::Residuals && !EXCLUDED_DIAGNOSTIC_TAB_IDS.contains(&t.id.as_str()) && !t.id.contains("bland-altman") && {
                let cols = locate_diagnostic_columns(t);
                cols.predicted.is_some() || cols.residual.is_some() || cols.actual.is_some()
            }
        })?;
        let cols = locate_diagnostic_columns(tab);
        let mut rows = Vec::with_capacity(tab.rows.len());
        let mut omitted_row_count = 0_usize;
        let mut finite_res_count = 0_usize;
        let mut first_pred: Option<f64> = None;
        let mut constant_predicted = true;
        let mut first_res: Option<f64> = None;
        let mut zero_residual_variance = true;

        for (idx, cells) in tab.rows.iter().enumerate() {
            let predicted = cols.predicted.and_then(|c| diag_cell_finite(cells.get(c)));
            let residual = cols.residual.and_then(|c| diag_cell_finite(cells.get(c)));
            let actual = match cols.actual {
                Some(c) => diag_cell_finite(cells.get(c)),
                None if cols.allow_unweighted_actual_reconstruction => match (predicted, residual) {
                    (Some(p), Some(r)) => {
                        let y = p + r;
                        y.is_finite().then_some(y)
                    }
                    _ => None,
                },
                None => None,
            };
            let abs_residual = match cols.abs_residual {
                Some(c) => diag_cell_finite(cells.get(c)).filter(|&v| v >= 0.0),
                None => residual.map(f64::abs),
            };
            let expected_normal_quantile = cols.expected_qq.and_then(|c| diag_cell_finite(cells.get(c)));
            let row_order = cols.row_order.and_then(|c| diag_cell_usize(cells.get(c))).unwrap_or(idx + 1);
            let data_set_label = cols.data_set.and_then(|c| match cells.get(c) {
                Some(crate::ResultCell::Text(s)) if !s.trim().is_empty() => Some(s.clone()),
                _ => None,
            });

            let missing_expected = (cols.actual.is_some() && actual.is_none())
                || (cols.predicted.is_some() && predicted.is_none())
                || (cols.residual.is_some() && residual.is_none())
                || (cols.abs_residual.is_some() && abs_residual.is_none());
            if missing_expected {
                omitted_row_count += 1;
            }
            if let Some(p) = predicted {
                match first_pred {
                    None => first_pred = Some(p),
                    Some(f) if p != f => constant_predicted = false,
                    Some(_) => {}
                }
            }
            if let Some(r) = residual {
                finite_res_count += 1;
                match first_res {
                    None => first_res = Some(r),
                    Some(f) if r != f => zero_residual_variance = false,
                    Some(_) => {}
                }
            }
            let row_label = tab.row_labels.get(idx).cloned().unwrap_or_else(|| format!("Obs {row_order}"));
            rows.push(DiagnosticCoordinateRow {
                row_label,
                actual,
                predicted,
                residual,
                abs_residual,
                expected_normal_quantile,
                row_order,
                data_set_label,
            });
        }

        let constant_predicted = first_pred.is_some() && constant_predicted;
        let zero_residual_variance = first_res.is_some() && zero_residual_variance;
        let actual_vs_predicted_identity_line = rows.iter().any(|r| r.actual.is_some() && r.predicted.is_some());
        let qq_reference_line = if finite_res_count < 3 {
            None
        } else {
            self.residual_definition.as_ref().and_then(|d| d.qq_reference_line.or_else(|| d.kind.default_qq_reference_line(finite_res_count)))
        };

        Some(DiagnosticCoordinateSet {
            result_sheet_id: self.id.clone(),
            source_sheet_id: self.analysis.source_sheet_id.clone(),
            tab_id: tab.id.clone(),
            tab_kind: tab.kind,
            residual_definition: self.residual_definition.clone(),
            qq_reference_line,
            actual_vs_predicted_identity_line,
            constant_predicted,
            zero_residual_variance,
            omitted_row_count,
            rows,
        })
    }
}

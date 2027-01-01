//! Linear, nonlinear, spline, and LOWESS regression specifications (`docs/implementation/curve-fitting-implementation.md`).

use curvebook_math::SafeClamp;

#[cfg(doc)]
use crate::TableKind;
use crate::ids::HookSource;

#[cfg(doc)]
use super::AnalysisSpec;
use super::is_default;

/// Measurement-error variance specification for Model II Deming regression
/// (Deming 1943; Linnet 1990, 1993).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum DemingErrorSpec {
    /// Equal measurement-error variances in *X* and *Y* (`lambda = sigma_x^2 / sigma_y^2 = 1.0`, orthogonal / major-axis Deming regression).
    #[default]
    #[serde(alias = "equal_error", alias = "equal")]
    EqualError,
    /// Explicit measurement-error standard deviations for *X* and *Y*, yielding `lambda = (sd_x / sd_y)^2`.
    StandardDeviations {
        /// Measurement-error standard deviation of *X* (`sd_x > 0`).
        sd_x: f64,
        /// Measurement-error standard deviation of *Y* (`sd_y > 0`).
        sd_y: f64,
    },
    /// Explicit error variance ratio `lambda = sigma_x^2 / sigma_y^2` (`lambda > 0`).
    VarianceRatio {
        /// Ratio of *X* error variance to *Y* error variance (`sigma_x^2 / sigma_y^2 > 0`).
        lambda: f64,
    },
}

impl DemingErrorSpec {
    /// Returns `true` when this error model is the default [`Self::EqualError`].
    #[must_use]
    pub const fn is_equal_error(&self) -> bool {
        matches!(self, Self::EqualError)
    }

    /// Resolve the positive finite error variance ratio `lambda = sigma_x^2 / sigma_y^2`.
    ///
    /// Returns `None` when any supplied standard deviation or variance ratio is non-finite or `<= 0.0`,
    /// or when `(sd_x / sd_y)^2` overflows or underflows to `0.0`.
    #[must_use]
    pub fn resolved_lambda(self) -> Option<f64> {
        match self {
            Self::EqualError => Some(1.0),
            Self::StandardDeviations { sd_x, sd_y } => {
                if !sd_x.is_finite() || !sd_y.is_finite() || sd_x <= 0.0 || sd_y <= 0.0 {
                    return None;
                }
                let ratio = sd_x / sd_y;
                let lambda = ratio * ratio;
                (lambda.is_finite() && lambda > 0.0).then_some(lambda)
            }
            Self::VarianceRatio { lambda } => (lambda.is_finite() && lambda > 0.0).then_some(lambda),
        }
    }
}

/// Simple ordinary least-squares (Model I) or Deming orthogonal/errors-in-variables (Model II) linear regression specification (`crates/fit::linear`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LinearRegressionSpec {
    /// When `true`, fits Deming (1943) Model II regression accounting for measurement error in both *X* and *Y* (configured via [`Self::deming_error`], defaulting to equal-variance ratio `lambda = 1`) with jackknife SEs; when `false`, fits ordinary least-squares `Y = intercept + slope * X` (plus ANCOVA slope/intercept comparison across `>= 2` datasets).
    pub deming_model_ii: bool,
    /// When `true`, constrains `intercept = 0.0` (`Y = slope * X`, `df = n - 1`). Retained for backward compatibility; superseded by [`Self::fixed_point`] when `Some((x0, y0))`.
    pub force_through_origin: bool,
    /// Optional arbitrary fixed-point constraint `(X0, Y0)` forcing `Y - Y0 = slope * (X - X0)` (`df = n - 1`). Takes precedence over [`Self::force_through_origin`] when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_point: Option<(f64, f64)>,
    /// When `true`, reports standard-addition unknown concentration `-X_intercept` with negated, order-swapped Fieller (1940) confidence limits `[-U, -L]`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub standard_addition: bool,
    /// When `true`, extends the fitted regression line plot range to include the estimated *X*-intercept (`Y = 0`) when finite.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub extend_line_to_x_intercept: bool,
    /// Measurement-error variance specification for Model II Deming regression (`EqualError` by default).
    #[serde(default, skip_serializing_if = "DemingErrorSpec::is_equal_error")]
    pub deming_error: DemingErrorSpec,
    /// When `true` alongside [`Self::deming_model_ii`], estimates measurement-error standard
    /// deviations `SD_X` and `SD_Y` directly from duplicate `(X1, X2)` and `(Y1, Y2)` replicate
    /// pairs via Dahlberg's repeatability formula (Dahlberg 1940; Linnet 1990; Bland & Altman 1996),
    /// deriving `lambda = (SD_X / SD_Y)^2` and fitting specimen duplicate means `(mean_X, mean_Y)`.
    /// Takes precedence over [`Self::deming_error`] when `true`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deming_error_from_duplicates: bool,
    /// When `true`, samples two-sided pointwise Student-*t* confidence bands (or Working–Hotelling simultaneous bands when [`Self::working_hotelling_bands`] is `true`) around the fitted line at [`AnalysisSpec::confidence_level`].
    pub confidence_bands: bool,
    /// When `true` alongside [`Self::confidence_bands`], computes Working–Hotelling (1929) simultaneous
    /// confidence bands (`sqrt(2 * F_{1-alpha; 2, n-2}) * SE(y_hat(x))` for unconstrained regression;
    /// `sqrt(F_{1-alpha; 1, n-1}) = t_{1-alpha/2; n-1}` when constrained through a fixed point)
    /// instead of pointwise Student-*t* confidence bands.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub working_hotelling_bands: bool,
    /// When `true`, samples two-sided single-observation prediction bands around the fitted line at [`AnalysisSpec::confidence_level`].
    pub prediction_bands: bool,
    /// When `true`, interpolates unpaired `(X, empty)` rows (`Y` from `X`) and `(empty, Y)` rows (`X` from `Y` via Fieller/inverse calibration) on the source sheet.
    pub interpolate_unknowns: bool,
    /// Inclusive X bounds for observations entering the fit. A missing bound leaves that side unrestricted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_range_filter: Option<(Option<f64>, Option<f64>)>,
    /// Fitted-curve starting X, overriding the filter bound or fitted data minimum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot_x_min: Option<f64>,
    /// Fitted-curve ending X, overriding the filter bound or fitted data maximum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot_x_max: Option<f64>,
    /// Number of curve segments, or the default when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot_segments: Option<usize>,
    /// Whether replicate subcolumns enter individually (`IndividualReplicates`) or collapse to unweighted row means (`RowMeansOnly`).
    #[serde(default, skip_serializing_if = "ReplicateFitMode::is_default")]
    pub replicate_fit_mode: ReplicateFitMode,
}

/// Default number of sampled curve segments for fitted regression curves
/// ([`LinearRegressionSpec`], [`SimpleLogisticSpec`]).
pub const DEFAULT_PLOT_SEGMENTS: usize = 100;

/// Maximum number of sampled curve segments permitted for fitted regression curves
/// ([`LinearRegressionSpec`], [`SimpleLogisticSpec`]).
pub const MAX_PLOT_SEGMENTS: usize = 10_000;

impl LinearRegressionSpec {
    /// Number of segments when no count is specified.
    pub const DEFAULT_PLOT_SEGMENTS: usize = DEFAULT_PLOT_SEGMENTS;
    /// Maximum number of segments for a fitted line.
    pub const MAX_PLOT_SEGMENTS: usize = MAX_PLOT_SEGMENTS;

    /// Effective fixed-point constraint `(X0, Y0)`, resolving [`Self::fixed_point`] first and falling back to `(0.0, 0.0)` when [`Self::force_through_origin`] is `true`.
    #[must_use]
    pub const fn effective_fixed_point(&self) -> Option<(f64, f64)> {
        if let Some(pt) = self.fixed_point {
            Some(pt)
        } else if self.force_through_origin {
            Some((0.0, 0.0))
        } else {
            None
        }
    }
}

impl Default for LinearRegressionSpec {
    fn default() -> Self {
        Self {
            deming_model_ii: false,
            force_through_origin: false,
            fixed_point: None,
            standard_addition: false,
            extend_line_to_x_intercept: false,
            deming_error: DemingErrorSpec::EqualError,
            deming_error_from_duplicates: false,
            confidence_bands: true,
            working_hotelling_bands: false,
            prediction_bands: false,
            interpolate_unknowns: false,
            x_range_filter: None,
            plot_x_min: None,
            plot_x_max: None,
            plot_segments: None,
            replicate_fit_mode: ReplicateFitMode::IndividualReplicates,
        }
    }
}

/// Standalone simple logistic regression specification on single-subcolumn `XY` tables with
/// binary outcomes `Y in {0, 1}` (`crates/stats::simple_logistic`; Hosmer, Lemeshow & Sturdivant 2013;
/// Tjur 2009; Heinze & Schemper 2002).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SimpleLogisticSpec {
    /// When `true` (default), includes a `Row Classification` output tab listing observed `(X_i, Y_i)`,
    /// predicted probabilities `P_hat(X_i)` with confidence intervals, and automatic predictions for
    /// appended `(X_new, blank Y)` rows.
    pub emit_row_classification: bool,
    /// When `true` (default), samples two-sided confidence bands around the fitted sigmoid probability
    /// curve at [`AnalysisSpec::confidence_level`].
    pub confidence_bands: bool,
    /// Classification probability threshold in `(0, 1)` used to classify predicted probabilities into
    /// `0`/`1` in the `Row Classification` tab and confusion summary (default `0.5`).
    pub classification_cutoff: f64,
    /// Optional fitted-curve starting *X*, overriding the automatic data-driven minimum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot_x_min: Option<f64>,
    /// Optional fitted-curve ending *X*, overriding the automatic data-driven maximum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot_x_max: Option<f64>,
    /// Optional number of sigmoid curve segments (`1..=10_000`; default `100`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot_segments: Option<usize>,
}

impl SimpleLogisticSpec {
    /// Default number of segments for the fitted sigmoid probability curve.
    pub const DEFAULT_PLOT_SEGMENTS: usize = DEFAULT_PLOT_SEGMENTS;
    /// Maximum allowed number of segments for the fitted sigmoid probability curve.
    pub const MAX_PLOT_SEGMENTS: usize = MAX_PLOT_SEGMENTS;
    /// Default classification probability threshold (`0.5`).
    pub const DEFAULT_CLASSIFICATION_CUTOFF: f64 = 0.5;
}

impl Default for SimpleLogisticSpec {
    fn default() -> Self {
        Self {
            emit_row_classification: true,
            confidence_bands: true,
            classification_cutoff: Self::DEFAULT_CLASSIFICATION_CUTOFF,
            plot_x_min: None,
            plot_x_max: None,
            plot_segments: None,
        }
    }
}

/// Differential weighting scheme for nonlinear regression (`docs/implementation/curve-fitting-implementation.md` §1.1).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum WeightingScheme {
    /// Uniform weights `w_i = 1` (homoscedastic constant-SD error assumption).
    #[default]
    #[serde(alias = "none", alias = "unweighted")]
    None,
    /// `1 / Y^2` (constant `%CV` proportional scatter).
    #[serde(alias = "relative_square", alias = "inverse_y2", alias = "1/y2", alias = "relative_1_y2")]
    RelativeSquare,
    /// `1 / |Y|` (Poisson-like variance proportional to mean response).
    #[serde(alias = "relative", alias = "inverse_y", alias = "1/y")]
    Relative,
    /// General power-of-*Y* weight `1 / |Y|^k` with caller-supplied exponent `k`.
    GeneralPowerY(f64),
    /// `1 / |X|` weighting inversely proportional to independent variable magnitude.
    #[serde(alias = "inverse_x", alias = "1/x")]
    InverseX,
    /// `1 / X^2` weighting inversely proportional to squared *X*.
    #[serde(alias = "inverse_x2", alias = "1/x2")]
    InverseX2,
    /// Row-mean inverse-variance weighting `1 / SD_i^2` applied to each row's entered/mean
    /// response as a single observation (`n` equals the number of rows; replicate count `N` is not
    /// applied as an additional multiplier—unlike unweighted replicate-moment fitting, where
    /// [`WeightingScheme::None`] weights each row mean by `N` with `n = sum(N)`).
    #[serde(alias = "observed_sd")]
    ObservedSd,
}

/// Basis used to evaluate response-dependent weights (`RelativeSquare`, `Relative`, `GeneralPowerY`).
///
/// Reference: Carroll, R. J. & Ruppert, D. (1988). *Transformation and Weighting in Regression*. Chapman & Hall.
/// Reference: Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum WeightingSource {
    /// Static weights computed from observed responses `y_i` (legacy/default for backward compatibility).
    #[default]
    #[serde(alias = "observed_y", alias = "observed", alias = "data")]
    ObservedY,
    /// Iteratively reweighted least squares (IRLS) weights computed from fitted curve heights `y_hat_i = f(x_i; theta)`.
    #[serde(alias = "predicted_y", alias = "predicted", alias = "curve", alias = "y_curve", alias = "irls")]
    PredictedY,
}

/// Outlier detection and elimination policy for nonlinear regression (Motulsky & Brown 2006).
///
/// Reference: Motulsky, H. J. & Brown, R. E. (2006). Detecting outliers when fitting data with nonlinear regression – a new method based on robust nonlinear regression and the false discovery rate. *BMC Bioinformatics* 7, 123. doi:10.1186/1471-2105-7-123
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum OutlierHandling {
    /// No separate ROUT outlier handling override (uses [`FitMethod`] directly).
    #[default]
    #[serde(alias = "none", alias = "off", alias = "disabled")]
    None,
    /// Identify and count ROUT outliers (emitting the outlier audit table and counts) while retaining all observations in the least-squares fit.
    #[serde(alias = "identify_and_count_only", alias = "count_only", alias = "identify_only", alias = "count")]
    IdentifyAndCountOnly,
    /// Identify and exclude ROUT outliers before refitting least squares on the retained inliers.
    #[serde(alias = "eliminate", alias = "remove", alias = "exclude")]
    Eliminate,
}

/// How replicate observations within each table row enter the linear or nonlinear regression objective.
///
/// Reference: Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ReplicateFitMode {
    /// Treat each replicate subcell as an individual observation (or expand `(Mean, SD, n)` sufficient statistics with `n` degrees of freedom).
    #[default]
    #[serde(alias = "individual_replicates", alias = "individual", alias = "replicates", alias = "all")]
    IndividualReplicates,
    /// Collapse each row's active replicates to its unweighted sample mean with `1` observation per row (for technical replicates sharing one biological unit).
    #[serde(alias = "row_means_only", alias = "row_means", alias = "means_only", alias = "means")]
    RowMeansOnly,
}

impl ReplicateFitMode {
    /// Returns `true` when this mode is the default [`Self::IndividualReplicates`].
    #[must_use]
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::IndividualReplicates)
    }
}

/// Convergence strictness preset controlling the Levenberg–Marquardt stopping criterion.
///
/// Reference: Moré, J. J. (1978). The Levenberg–Marquardt algorithm: implementation and theory. *Lecture Notes in Mathematics* 630, 105–116. doi:10.1007/BFb0067700
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ConvergenceStrictness {
    /// Machine-precision MINPACK-1 `ftol`/`xtol`/`gtol` stopping criteria (default).
    #[default]
    #[serde(alias = "default", alias = "minpack", alias = "machine")]
    Default,
    /// Fast stopping: `2` consecutive accepted iterations changing objective SS by `< 0.01%` (`1e-4`).
    #[serde(alias = "quick", alias = "fast")]
    Quick,
    /// Balanced stopping: `5` consecutive accepted iterations changing objective SS by `< 0.0001%` (`1e-6`).
    #[serde(alias = "medium", alias = "standard")]
    Medium,
    /// Tight stopping: `5` consecutive accepted iterations changing objective SS by `< 1e-8%` (`1e-10`).
    #[serde(alias = "strict", alias = "tight")]
    Strict,
}

/// Regression objective function (`docs/implementation/curve-fitting-implementation.md` §1.1).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum FitMethod {
    /// Ordinary or weighted sum-of-squares minimization via trust-region Levenberg–Marquardt (Moré 1978).
    #[default]
    #[serde(alias = "ordinary", alias = "ols", alias = "least_squares")]
    LeastSquares,
    /// Exact Poisson log-likelihood deviance minimization `2 * sum (y_i ln(y_i / mu_i) - (y_i - mu_i))` for non-negative count responses `y_i >= 0` and `mu_i > 0` (McCullagh & Nelder 1989).
    #[serde(alias = "poisson", alias = "poisson_deviance")]
    PoissonDeviance,
    /// Outlier-resistant Lorentzian/Cauchy M-estimator minimizing `sum ln(1 + (r_i / RSDR)^2)` without deleting points (Motulsky & Brown 2006; asymptotic SEs/CIs are intentionally omitted under robust loss).
    #[serde(alias = "robust", alias = "cauchy")]
    RobustCauchy,
    /// Two-stage ROUT outlier detection (Cauchy robust fit -> RSDR + Benjamini–Hochberg FDR over the furthest 30% of residuals) followed by refitting ordinary/weighted least squares on retained inliers (Motulsky & Brown 2006).
    RoutOutlierElimination {
        /// Target false discovery rate `Q` expressed in **percentage points** in `(0.0, 100.0]` (default `1.0` for `Q = 1%`).
        fdr_q_percent: f64,
    },
}

/// Dataset parameter sharing or constant constraint (`docs/implementation/curve-fitting-implementation.md` §1.3).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ParameterScope {
    /// Estimate an independent parameter value separately for each fitted dataset.
    Local,
    /// Share and jointly optimize a single global parameter across all fitted datasets simultaneously.
    SharedGlobal,
    /// Fix the parameter to an explicit constant value across all datasets (`0` free *df*).
    Constant(f64),
    /// Fix the parameter dynamically to an upstream [`HookSource`] constant (`InfoSheet` or `ResultSheet` scalar).
    HookedConstant(HookSource),
    /// Fix the parameter to dataset-specific `(data_set_index, value)` constants (datasets absent from the list remain free `Local` parameters).
    PerDatasetConstant(Vec<(usize, f64)>),
    /// Fix the parameter for each dataset to the numeric value parsed from that dataset's column header title (for example Schild `[B]` or competitive inhibitor `[I]`).
    ColumnTitleConstant,
}

/// Constraint and sharing rule for a single named equation parameter.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ParameterRule {
    /// Exact equation parameter name matched against `ParametricModel::param_names` (for example `"Bottom"`, `"Top"`, `"LogEC50"`, or `"Km"`).
    pub name: String,
    /// Dataset sharing or constant-fixing scope for `name`.
    pub scope: ParameterScope,
    /// Optional explicit starting guess overriding the model's automatic initial-value heuristic; `None` uses the model's heuristic initializer.
    pub initial_override: Option<f64>,
    /// Optional inclusive box-constraint lower bound (`theta >= lower_bound`); `None` leaves the parameter unbounded below (unless the model defines intrinsic domain bounds).
    pub lower_bound: Option<f64>,
    /// Optional inclusive box-constraint upper bound (`theta <= upper_bound`); `None` leaves the parameter unbounded above.
    pub upper_bound: Option<f64>,
}

/// Parameter identifiability and ambiguity reporting mode for nonlinear regression
/// (`docs/implementation/curve-fitting-implementation.md` §2.5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum IdentifiabilityMode {
    /// Assemble the converged objective Hessian `H` (`2 J^T W J` under WLS, Fisher information
    /// under Poisson deviance) and greedily delete rows/columns until `kappa(H) <= 10 / sqrt(eps_mach)`,
    /// marking dropped parameters `"Unstable"` while preserving well-conditioned parameters' SE/CIs.
    #[default]
    #[serde(alias = "identify_unstable_parameters", alias = "unstable")]
    IdentifyUnstableParameters,
    /// Legacy dependency criterion (`max_k Dependency_k > 0.9999` or rank-deficient Jacobian),
    /// labeling the fit `"Ambiguous"`, prefixing tangled estimates with `~`, and omitting CIs.
    #[serde(alias = "identify_ambiguous_fits", alias = "ambiguous")]
    IdentifyAmbiguousFits,
    /// Report raw converged parameter values unconditionally without unstable/ambiguous tagging.
    #[serde(alias = "report_all", alias = "neither", alias = "none")]
    ReportAll,
}

/// Statistical test criterion used to compare two candidate nonlinear models (§2.4, §2.5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ModelComparisonMethod {
    /// Nested extra-sum-of-squares *F*-test (Motulsky & Christopoulos 2004).
    #[default]
    #[serde(alias = "extra_sum_of_squares_f", alias = "f_test", alias = "f")]
    ExtraSumOfSquaresF,
    /// Small-sample corrected Akaike Information Criterion (`AICc`, Burnham & Anderson 2002).
    #[serde(alias = "aicc", alias = "aic")]
    Aicc,
    /// Nested deviance / Gaussian likelihood-ratio chi-square test (Wilks 1938).
    #[serde(alias = "likelihood_ratio_test", alias = "lrt", alias = "likelihood_ratio")]
    LikelihoodRatioTest,
}

/// Scientific hypothesis question evaluated by nonlinear model comparison (§2.5.2).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ModelComparisonQuestion {
    /// Compare the primary equation against a different candidate built-in equation.
    AlternativeEquation {
        /// Built-in equation ID of the competing/null model.
        alternative_equation_id: String,
    },
    /// Test whether selected parameters share a single global value across datasets (`H_0`)
    /// versus differing per dataset (`H_1`, e.g., parallel Hill slopes or shared plateaus).
    ParameterInvarianceAcrossDatasets {
        /// Equation parameter names constrained to [`ParameterScope::SharedGlobal`] under `H_0`
        /// and freed to [`ParameterScope::Local`] under `H_1`.
        shared_params: Vec<String>,
    },
    /// Test whether one global curve (all non-constant parameters [`ParameterScope::SharedGlobal`], `H_0`)
    /// fits all datasets as well as separate per-dataset curves (all non-constant parameters [`ParameterScope::Local`], `H_1`).
    SingleGlobalCurveVsSeparate,
    /// Test whether constraining a single parameter to a theoretical constant (`theta_p = c`, `H_0`,
    /// e.g., `HillSlope = 1.0`) degrades fit relative to leaving `param` free (`H_1`).
    ParameterEqualsTheoretical {
        /// Exact equation parameter name constrained under `H_0`.
        param: String,
        /// Theoretical null value `c` imposed under `H_0`.
        theoretical_value: f64,
    },
}

/// Automated 6-rule fit-quality flag criteria labeling dubious nonlinear fits `"Flagged"` (§2.5.4).
///
/// Each rule threshold is optional; a fit is labeled `"Flagged"` whenever any configured rule is violated.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct FitFlagRules {
    /// Flag when unweighted `R^2` is strictly below this threshold (in `[0, 1]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_r_squared: Option<f64>,
    /// Flag when the analyzed observation count `N` is strictly below this threshold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_observations: Option<usize>,
    /// Flag when `max_k Dependency_k` strictly exceeds this threshold (in `[0, 1]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_dependency: Option<f64>,
    /// Flag when any computed residual normality test *p*-value is strictly below this alpha (in `(0, 1)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_normality_p: Option<f64>,
    /// Flag when the runs test or replicates lack-of-fit *p*-value is strictly below this alpha (in `(0, 1)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_runs_or_lof_p: Option<f64>,
    /// Flag when the ROUT outlier count strictly exceeds this maximum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rout_outliers: Option<usize>,
    /// When `true`, exclude flagged replicates from batch/Monte Carlo parameter summary tabulations.
    #[serde(default)]
    pub exclude_flagged_from_summary: bool,
}

impl FitFlagRules {
    /// Return `true` when at least one of the 6 automated flag rules is configured.
    #[must_use]
    pub const fn has_any_rule(&self) -> bool {
        self.min_r_squared.is_some()
            || self.min_observations.is_some()
            || self.max_dependency.is_some()
            || self.min_normality_p.is_some()
            || self.min_runs_or_lof_p.is_some()
            || self.max_rout_outliers.is_some()
    }
}

/// Model-comparison configuration (`Extra-sum-of-squares F` vs `AICc` vs `LikelihoodRatioTest`; §2.4).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ModelComparisonSpec {
    /// Nested extra-sum-of-squares *F*-test comparing the simpler null model (`alternative_equation_id`) against the fuller model (`F = ((SS_1 - SS_2)/(df_1 - df_2)) / (SS_2 / df_2)`; Motulsky & Christopoulos 2004).
    ExtraSumOfSquaresF {
        /// Built-in equation ID of the competing/null model.
        alternative_equation_id: String,
    },
    /// Small-sample corrected Akaike Information Criterion (`AICc`) evidence ratio and Akaike weights valid for nested or non-nested models (Burnham & Anderson 2002).
    Aicc {
        /// Built-in equation ID of the competing model.
        alternative_equation_id: String,
    },
    /// Nested deviance likelihood-ratio chi-square test (`Delta D ~ chi^2_{df_1 - df_2}`, used with [`FitMethod::PoissonDeviance`]).
    LikelihoodRatioTest {
        /// Built-in equation ID of the competing nested model.
        alternative_equation_id: String,
    },
}

impl ModelComparisonSpec {
    /// Statistical criterion represented by this legacy model-comparison specification.
    #[must_use]
    pub const fn method(&self) -> ModelComparisonMethod {
        match self {
            Self::ExtraSumOfSquaresF { .. } => ModelComparisonMethod::ExtraSumOfSquaresF,
            Self::Aicc { .. } => ModelComparisonMethod::Aicc,
            Self::LikelihoodRatioTest { .. } => ModelComparisonMethod::LikelihoodRatioTest,
        }
    }

    /// Alternative built-in equation ID stored in this legacy model-comparison specification.
    #[must_use]
    pub fn alternative_equation_id(&self) -> &str {
        match self {
            Self::ExtraSumOfSquaresF { alternative_equation_id }
            | Self::Aicc { alternative_equation_id }
            | Self::LikelihoodRatioTest { alternative_equation_id } => alternative_equation_id.as_str(),
        }
    }
}

/// Inequality relation enforced between two fitted parameters by [`RelationalConstraint`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum RelationalConstraintOp {
    /// Strict ordering `lhs > rhs + margin`.
    #[default]
    #[serde(alias = "gt", alias = "greater_than")]
    GreaterThan,
    /// Non-strict ordering `lhs >= rhs + margin`.
    #[serde(alias = "ge", alias = "greater_or_equal")]
    GreaterOrEqual,
    /// Strict ordering `lhs < rhs - margin`.
    #[serde(alias = "lt", alias = "less_than")]
    LessThan,
    /// Non-strict ordering `lhs <= rhs - margin`.
    #[serde(alias = "le", alias = "less_or_equal")]
    LessOrEqual,
}

/// Relational inequality constraint between two named equation parameters (for example `KFast > KSlow`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RelationalConstraint {
    /// Left-hand parameter name matched against `ParametricModel::param_names`.
    pub lhs_param: String,
    /// Ordering relation between `lhs_param` and `rhs_param`.
    pub op: RelationalConstraintOp,
    /// Right-hand parameter name matched against `ParametricModel::param_names`.
    pub rhs_param: String,
    /// Non-negative separation margin `epsilon >= 0.0` (default `0.0`).
    #[serde(default)]
    pub margin: f64,
}

/// Theoretical probability distribution family evaluated by [`TheoreticalDistributionSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum TheoreticalDistributionFamily {
    /// Continuous Gaussian/normal distribution `N(mean, sd^2)`.
    #[default]
    #[serde(alias = "normal", alias = "gaussian")]
    Normal,
    /// Continuous Student's *t* distribution with `df` degrees of freedom.
    #[serde(alias = "student_t", alias = "t")]
    StudentT,
    /// Continuous Fisher–Snedecor *F* distribution with `(df1, df2)` degrees of freedom.
    #[serde(alias = "f", alias = "fisher_f")]
    FisherF,
    /// Continuous chi-square distribution with `df` degrees of freedom.
    #[serde(alias = "chi_square", alias = "chi2")]
    ChiSquare,
    /// Discrete binomial probability mass function `Binomial(n, p)`.
    #[serde(alias = "binomial")]
    Binomial,
    /// Discrete Poisson probability mass function `Poisson(lambda)`.
    #[serde(alias = "poisson")]
    Poisson,
}

/// Tail- or interval-shading region applied to continuous [`TheoreticalDistributionSpec`] curves.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum DistributionTailShade {
    /// No shaded tail region (default).
    #[default]
    None,
    /// Shade lower tail `X <= cutoff`.
    LowerTail {
        /// Upper boundary of the lower shaded region.
        cutoff: f64,
    },
    /// Shade upper tail `X >= cutoff`.
    UpperTail {
        /// Lower boundary of the upper shaded region.
        cutoff: f64,
    },
    /// Shade both outer tails `X <= lower` and `X >= upper`.
    TwoTailed {
        /// Upper boundary of the lower tail.
        lower: f64,
        /// Lower boundary of the upper tail.
        upper: f64,
    },
    /// Shade central interval `lower <= X <= upper`.
    Between {
        /// Inclusive lower endpoint.
        lower: f64,
        /// Inclusive upper endpoint.
        upper: f64,
    },
}

/// Theoretical continuous PDF/CDF or discrete PMF function-plotting specification (§6.2).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct TheoreticalDistributionSpec {
    /// Probability distribution family (`Normal`, `StudentT`, `FisherF`, `ChiSquare`, `Binomial`, or `Poisson`).
    #[serde(default)]
    pub family: TheoreticalDistributionFamily,
    /// Ordered distribution parameters (`[mean, sd]`, `[df]`, `[df1, df2]`, `[n, p]`, or `[lambda]`).
    #[serde(default)]
    pub parameters: Vec<f64>,
    /// Optional dynamic [`HookSource`] overrides aligned with `parameters`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameter_hooks: Vec<Option<HookSource>>,
    /// Optional tail- or central-interval shading for continuous distributions.
    #[serde(default, skip_serializing_if = "is_default")]
    pub tail_shade: DistributionTailShade,
    /// When `true`, evaluates the cumulative distribution function (CDF) instead of the PDF/PMF.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cumulative: bool,
}

/// Comparison family for direct nonlinear parameter contrasts across fitted curves (R26.16).
///
/// Reference: Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
/// Reference: Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum CurveContrastFamily {
    /// Compare all unordered curve pairs `(A, B)` with `A < B` (`m = G(G - 1) / 2` pairs per contrasted parameter).
    #[default]
    #[serde(alias = "all_pairs", alias = "all", alias = "pairwise")]
    AllPairs,
    /// Compare every other curve `B` against a designated control curve `A` (`m = G - 1` pairs per contrasted parameter).
    #[serde(alias = "vs_control", alias = "control")]
    VsControl {
        /// Zero-based dataset index of the reference control curve `A` in `Delta_theta = theta_B - theta_A`.
        control_dataset_index: usize,
    },
}

/// Multiplicity adjustment applied to pairwise curve parameter contrast *p*-values (R26.16).
///
/// Reference: Holm, S. (1979). A simple sequentially rejective multiple test procedure. *Scandinavian Journal of Statistics* 6(2), 65–70.
/// Reference: Benjamini, Y. & Hochberg, Y. (1995). Controlling the false discovery rate: a practical and powerful approach to multiple testing. *Journal of the Royal Statistical Society, Series B* 57(1), 289–300.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum CurveContrastAdjustment {
    /// Holm–Bonferroni step-down family-wise error rate (FWER) control (Holm 1979; default).
    #[default]
    #[serde(alias = "holm", alias = "holm_bonferroni", alias = "fwer")]
    Holm,
    /// No multiplicity adjustment (nominal per-comparison error rate).
    #[serde(alias = "unadjusted", alias = "none")]
    Unadjusted,
    /// Benjamini–Hochberg step-up false discovery rate (FDR) control (Benjamini & Hochberg 1995).
    #[serde(alias = "benjamini_hochberg_fdr", alias = "bh_fdr", alias = "bh", alias = "fdr")]
    BenjaminiHochbergFdr,
}

/// Reporting direction for potency ratios derived from curve parameter contrasts
/// (`Delta_theta = theta_B - theta_A`; Finney 1978; USP `<1034>`).
///
/// Reference: Finney, D. J. (1978). *Statistical Method in Biological Assay*, 3rd ed. Charles Griffin.
/// Reference: United States Pharmacopeia (USP) `<1034>` *Analysis of Biological Assays*.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum PotencyRatioDirection {
    /// Pharmacological relative potency `RP_{B vs A} = EC50_A / EC50_B` (default).
    /// Values `> 1` indicate curve B is more potent (lower EC50 / higher pEC50) than reference curve A.
    #[default]
    #[serde(alias = "relative_potency_a_over_b", alias = "relative_potency", alias = "a_over_b", alias = "rp")]
    RelativePotencyAOverB,
    /// Concentration fold-change `EC50_B / EC50_A`.
    /// Values `> 1` indicate curve B has a higher EC50 (less potent) than reference curve A.
    #[serde(alias = "fold_change_b_over_a", alias = "fold_change", alias = "b_over_a", alias = "ec50_ratio")]
    FoldChangeBOverA,
}

impl PotencyRatioDirection {
    /// Both potency ratio directions in canonical UI order.
    pub const ALL: [Self; 2] = [Self::RelativePotencyAOverB, Self::FoldChangeBOverA];

    /// Returns `true` when this direction is the default [`Self::RelativePotencyAOverB`].
    #[must_use]
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::RelativePotencyAOverB)
    }

    /// Concise human-readable label for tables, UI controls, and methods reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::RelativePotencyAOverB => "Relative potency (EC50_A / EC50_B)",
            Self::FoldChangeBOverA => "Fold-change (EC50_B / EC50_A)",
        }
    }
}

/// Specification for direct parameter contrasts (`Delta_theta = theta_B - theta_A`) and pairwise
/// comparisons across jointly fitted nonlinear curves (R26.16).
///
/// Contrasts are computed from the joint global fit (never a naive separate-fit Wald *t* test),
/// preferring reparameterized profile-likelihood CIs (Bates & Watts 1988; Venzon & Moolgavkar 1988)
/// and falling back to joint-covariance Wald / Fieller (1954) exact ratio CIs when profiling is
/// unavailable or unbounded.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CurveParameterContrastSpec {
    /// Pairwise contrast family (`AllPairs` or `VsControl { control_dataset_index }`).
    pub family: CurveContrastFamily,
    /// Multiplicity adjustment applied across pairs (`Holm` by default).
    pub adjustment: CurveContrastAdjustment,
    /// Prefer reparameterized profile-likelihood CIs over joint-covariance Wald / Fieller CIs (default `true`).
    #[serde(default = "crate::default_true")]
    pub prefer_profile_ci: bool,
    /// Reporting direction for potency ratios (`RelativePotencyAOverB` default, or `FoldChangeBOverA`).
    #[serde(default, skip_serializing_if = "PotencyRatioDirection::is_default")]
    pub potency_ratio_direction: PotencyRatioDirection,
    /// Run a joint extra-sum-of-squares *F*-test of common `HillSlope` when contrasting potency
    /// parameters across unshared curves (default `true`; Finney 1978; USP `<1034>`).
    #[serde(default = "crate::default_true")]
    pub include_parallelism_test: bool,
}

impl Default for CurveParameterContrastSpec {
    fn default() -> Self {
        Self {
            family: CurveContrastFamily::AllPairs,
            adjustment: CurveContrastAdjustment::Holm,
            prefer_profile_ci: true,
            potency_ratio_direction: PotencyRatioDirection::RelativePotencyAOverB,
            include_parallelism_test: true,
        }
    }
}

/// Complete nonlinear regression specification (`crates/fit`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NonlinearFitSpec {
    /// Canonical built-in equation identifier (for example `"log_agonist_vs_response_4pl"` or `"michaelis_menten"`), or user label when `custom_dsl` is `Some(_)`.
    pub equation_id: String,
    /// Optional custom algebraic, piecewise `<A>`/`<B>`, implicit, or first-order RK45 ODE equation source compiled by `curvebook-fit::dsl`; `None` resolves `equation_id` from the built-in equation library.
    pub custom_dsl: Option<String>,
    /// Estimation objective (`LeastSquares`, `PoissonDeviance`, `RobustCauchy`, or `RoutOutlierElimination`).
    pub method: FitMethod,
    /// Observation weighting scheme applied to residuals (`None` for unweighted; ignored by `PoissonDeviance`).
    pub weighting: WeightingScheme,
    /// Per-parameter sharing (`SharedGlobal`), constant fixing, initial guesses, and box bounds.
    pub parameter_rules: Vec<ParameterRule>,
    /// When `true`, computes Venzon–Moolgavkar (1988) / Bates–Watts (1988) asymmetrical profile-likelihood confidence intervals (falling back to [`crate::CiBound::Open`] on flat plateaus) at [`AnalysisSpec::confidence_level`]; when `false`, reports symmetric Wald-*t* intervals.
    pub profile_likelihood_ci: bool,
    /// Opt-in greedy Hessian condition-number identifiability reduction (`kappa(H_eq) > 10 / sqrt(eps_mach)`)
    /// plus open-profile-limit and sparse-dataset checks (`IdentifiabilityMode::IdentifyUnstableParameters`).
    ///
    /// Intentionally defaults to `false` (paired with `identifiability_mode: None`) to preserve
    /// backwards compatibility with persisted specs and interactive opt-in workflows; even when
    /// `false`, covariance-level rank deficiency and extreme collinearity (`Dependency > 0.9999`)
    /// are still detected and formatted safely (`~` prefix, `"Very wide"` / open CIs, and
    /// `"Unstable"` masking for non-finite SEs) unless `identifiability_mode` is explicitly set to
    /// [`IdentifiabilityMode::ReportAll`].
    #[serde(default)]
    pub identify_unstable_parameters: bool,
    /// Warn when the reported unweighted R squared is below this threshold in [0, 1].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag_r_squared_below: Option<f64>,
    /// Optional competing model comparison (`ExtraSumOfSquaresF`, `Aicc`, or `LikelihoodRatioTest`); `None` fits a single model.
    pub comparison: Option<ModelComparisonSpec>,
    /// When `true`, evaluates two-sided delta-method confidence bands along each [`crate::FittedCurveOverlay`] at [`AnalysisSpec::confidence_level`].
    pub confidence_bands: bool,
    /// When `true`, evaluates two-sided single-observation prediction bands along each [`crate::FittedCurveOverlay`] at [`AnalysisSpec::confidence_level`].
    pub prediction_bands: bool,
    /// When `true`, solves unpaired unknown rows (`X` from `Y` via root-finding or `Y` from `X` via forward evaluation) with confidence intervals.
    pub interpolate_unknowns: bool,
    /// When `true` and replicate subcolumns exist, runs the pure-error vs lack-of-fit *F*-test (Draper & Smith 1998).
    pub replicates_lack_of_fit_test: bool,
    /// When `true`, runs Shapiro–Wilk, D'Agostino–Pearson, Anderson–Darling, and Lilliefors KS normality tests plus Wald–Wolfowitz runs test on residuals.
    pub normality_of_residuals: bool,
    /// Maximum Levenberg–Marquardt iterations (clamped into `1..=Self::HARD_MAX_ITERS` via [`Self::clamped_max_iters`]).
    pub max_iters: usize,
    /// Optional inclusive `(min_x, max_x)` domain window restricting which observations enter the fit; `None` (or `None` bound) leaves that side unrestricted.
    #[serde(default)]
    pub x_range_filter: Option<(Option<f64>, Option<f64>)>,
    /// Optional inclusive `(min_y, max_y)` response window restricting which observations enter the fit; `None` leaves *Y* unrestricted.
    #[serde(default)]
    pub y_range_filter: Option<(Option<f64>, Option<f64>)>,
    /// When `true`, evaluates and plots the theoretical curve over `[plot_x_min, plot_x_max]` using fixed/initial parameter values without fitting data.
    #[serde(default)]
    pub plot_function_only: bool,
    /// Explicit lower *X* coordinate for curve grid sampling; `None` uses the observed data minimum.
    #[serde(default)]
    pub plot_x_min: Option<f64>,
    /// Explicit upper *X* coordinate for curve grid sampling; `None` uses the observed data maximum.
    #[serde(default)]
    pub plot_x_max: Option<f64>,
    /// When `true`, runs Spearman rank correlation between `|residual|` and predicted `|Y_hat|` to test homoscedasticity.
    #[serde(default)]
    pub homoscedasticity_test: bool,
    /// Emit the `ResultTabKind::Residuals` tab (`true` by default for new specs; missing legacy JSON
    /// fields deserialize as `false` via `#[serde(default)]`).
    #[serde(default)]
    pub emit_residuals_tab: bool,
    /// When `true`, emits the [`crate::ResultTabKind::CovarianceMatrix`] parameter correlation/covariance tab and parameter dependency indices.
    #[serde(default)]
    pub emit_covariance_tab: bool,
    /// Zero-based categorical grouping column indices partitioning rows into separate fitted datasets on [`TableKind::MultipleVariables`] sources.
    #[serde(default)]
    pub mv_group_columns: Vec<usize>,
    /// Zero-based independent predictor column indices (`X`, or multiple predictors `(X, Z, ...)` for multivariable custom DSL equations) on [`TableKind::MultipleVariables`] sources.
    #[serde(default)]
    pub mv_x_columns: Vec<usize>,
    /// Zero-based continuous dependent response column index on [`TableKind::MultipleVariables`] sources; `None` on `Xy` / `Grouped` tables.
    #[serde(default)]
    pub mv_y_column: Option<usize>,
    /// Zero-based continuous dependent response column indices on [`TableKind::MultipleVariables`] sources (backward-compatible extension of `mv_y_column`; fits `M` responses x `G` groups).
    #[serde(default)]
    pub mv_y_columns: Vec<usize>,
    /// Basis for response-dependent weighting (`ObservedY` static weights vs `PredictedY` curve-height IRLS).
    #[serde(default)]
    pub weighting_source: WeightingSource,
    /// ROUT outlier handling mode (`None`, `IdentifyAndCountOnly`, or `Eliminate`).
    #[serde(default)]
    pub outlier_handling: OutlierHandling,
    /// When `true` and ROUT outlier detection runs, emits an analyzable `"Cleaned data"` tab (and `ResultSheet::analyzable_data`) with ROUT outliers excluded.
    #[serde(default)]
    pub emit_cleaned_data_tab: bool,
    /// Whether replicate subcolumns enter individually (`IndividualReplicates`) or collapse to unweighted row means (`RowMeansOnly`).
    #[serde(default)]
    pub replicate_fit_mode: ReplicateFitMode,
    /// Convergence strictness preset (`Default` MINPACK machine precision, `Quick`, `Medium`, or `Strict`).
    #[serde(default)]
    pub convergence_strictness: ConvergenceStrictness,
    /// Three-way identifiability reporting mode (`IdentifyUnstableParameters`, `IdentifyAmbiguousFits`,
    /// or `ReportAll`; §2.5.1). `None` preserves legacy solver configuration while result formatting
    /// still safely masks ambiguous/collinear parameters as `"Unstable"` by default (`R19.7`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identifiability_mode: Option<IdentifiabilityMode>,
    /// Explicit override for `Std. Error` column visibility on the nonlinear parameter table (§2.5.1).
    /// `None` omits asymptotic SEs by default under asymmetrical profile-likelihood CIs (`profile_likelihood_ci == true`)
    /// and includes them under symmetrical Wald CIs (`profile_likelihood_ci == false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_standard_errors: Option<bool>,
    /// Extended 4-question model-comparison hypothesis (§2.5.2). When `Some(_)`, specifies the
    /// scientific comparison question (`AlternativeEquation`, `ParameterInvarianceAcrossDatasets`,
    /// `SingleGlobalCurveVsSeparate`, or `ParameterEqualsTheoretical`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison_question: Option<ModelComparisonQuestion>,
    /// Statistical test criterion (`ExtraSumOfSquaresF`, `Aicc`, or `LikelihoodRatioTest`) used
    /// with `comparison_question` when `comparison` is `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison_method: Option<ModelComparisonMethod>,
    /// Pre-check before Extra-SS *F*, LRT, or `AICc`: if one candidate fit is `Ambiguous`,
    /// `Unstable`, or `Flagged` while the other converges cleanly, select the clean model
    /// immediately without running a statistical test (§2.5.2).
    #[serde(default)]
    pub prefer_well_defined_fit: bool,
    /// Optional parameter (or derived scalar) name summarized across fitted datasets into a
    /// dedicated analyzable parameter summary `ResultTab` (§2.5.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_parameter: Option<String>,
    /// When `true` and `summary_parameter` is `Some(_)`, automatically create a linked secondary
    /// bar or XY `GraphSheet` plotting the summarized parameter across datasets (§2.5.3).
    #[serde(default)]
    pub create_summary_graph: bool,
    /// Optional significant-digit precision (`1..=15`) controlling displayed formatting on
    /// parameter tables and Embedded Result tables (§2.5.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_significant_digits: Option<u8>,
    /// Automated 6-rule fit-quality flag criteria labeling dubious fits `"Flagged"` (§2.5.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit_flag_rules: Option<FitFlagRules>,
    /// Relational parameter inequality constraints enforced via smooth gap reparameterization (`theta_a > theta_b + margin`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relational_constraints: Vec<RelationalConstraint>,
    /// Optional theoretical probability distribution plotting configuration (`Plot a function` §6.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot_distribution: Option<TheoreticalDistributionSpec>,
    /// When `true`, emits extended goodness-of-fit metrics (Adjusted `R^2`, Weighted `R^2`, RMSE, and Poisson pseudo-`R^2` / NLL / dispersion).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub emit_extra_gof: bool,
    /// Optional direct parameter contrast and pairwise comparison specification across fitted curves (R26.16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameter_contrasts: Option<CurveParameterContrastSpec>,
}

impl NonlinearFitSpec {
    /// Default Levenberg–Marquardt iteration budget (`1_000`) assigned by [`Self::new`].
    pub const DEFAULT_MAX_ITERS: usize = 1_000;
    /// Hard safety ceiling (`50_000`) enforced by [`Self::clamped_max_iters`].
    pub const HARD_MAX_ITERS: usize = 50_000;

    /// Construct a default nonlinear regression specification for `equation_id`.
    ///
    /// Defaults `emit_residuals_tab` to `true` so [`crate::ResultTabKind::Residuals`] diagnostics are
    /// generated out of the box for newly created fits.
    #[must_use]
    pub fn new(equation_id: impl Into<String>) -> Self {
        Self {
            equation_id: equation_id.into(),
            custom_dsl: None,
            method: FitMethod::LeastSquares,
            weighting: WeightingScheme::None,
            parameter_rules: Vec::new(),
            profile_likelihood_ci: true,
            identify_unstable_parameters: false,
            flag_r_squared_below: None,
            comparison: None,
            confidence_bands: true,
            prediction_bands: false,
            interpolate_unknowns: false,
            replicates_lack_of_fit_test: false,
            normality_of_residuals: false,
            max_iters: Self::DEFAULT_MAX_ITERS,
            x_range_filter: None,
            y_range_filter: None,
            plot_function_only: false,
            plot_x_min: None,
            plot_x_max: None,
            homoscedasticity_test: false,
            emit_residuals_tab: true,
            emit_covariance_tab: false,
            mv_group_columns: Vec::new(),
            mv_x_columns: Vec::new(),
            mv_y_column: None,
            mv_y_columns: Vec::new(),
            weighting_source: WeightingSource::ObservedY,
            outlier_handling: OutlierHandling::None,
            emit_cleaned_data_tab: false,
            replicate_fit_mode: ReplicateFitMode::IndividualReplicates,
            convergence_strictness: ConvergenceStrictness::Default,
            identifiability_mode: None,
            show_standard_errors: None,
            comparison_question: None,
            comparison_method: None,
            prefer_well_defined_fit: false,
            summary_parameter: None,
            create_summary_graph: false,
            output_significant_digits: None,
            fit_flag_rules: None,
            relational_constraints: Vec::new(),
            plot_distribution: None,
            emit_extra_gof: false,
            parameter_contrasts: None,
        }
    }

    /// Resolve the effective [`IdentifiabilityMode`], honoring explicit `identifiability_mode`
    /// first and falling back to `identify_unstable_parameters` for backwards compatibility.
    #[must_use]
    pub const fn effective_identifiability_mode(&self) -> Option<IdentifiabilityMode> {
        if let Some(mode) = self.identifiability_mode {
            Some(mode)
        } else if self.identify_unstable_parameters {
            Some(IdentifiabilityMode::IdentifyUnstableParameters)
        } else {
            None
        }
    }

    /// Return `true` when the `Std. Error` column should be shown on the parameter table (§2.5.1).
    ///
    /// Defaults to omitting asymptotic SEs under asymmetrical profile-likelihood CIs
    /// (`profile_likelihood_ci == true`) and showing them under symmetrical Wald CIs
    /// (`profile_likelihood_ci == false`), unless overridden by `show_standard_errors`.
    #[must_use]
    pub fn should_show_standard_errors(&self) -> bool {
        self.show_standard_errors.unwrap_or(!self.profile_likelihood_ci)
    }

    /// Resolve the effective `(ModelComparisonMethod, ModelComparisonQuestion)` pair when either
    /// `comparison_question` or legacy `comparison` is configured.
    #[must_use]
    pub fn effective_comparison(&self) -> Option<(ModelComparisonMethod, ModelComparisonQuestion)> {
        if let Some(question) = &self.comparison_question {
            let method = self
                .comparison_method
                .or_else(|| self.comparison.as_ref().map(ModelComparisonSpec::method))
                .unwrap_or(ModelComparisonMethod::ExtraSumOfSquaresF);
            return Some((method, question.clone()));
        }
        self.comparison.as_ref().map(|spec| {
            (spec.method(), ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: spec.alternative_equation_id().to_owned() })
        })
    }

    /// Return `max_iters` clamped into `1..=Self::HARD_MAX_ITERS`.
    #[must_use]
    pub fn clamped_max_iters(&self) -> usize {
        self.max_iters.clamp_or_lo(1, Self::HARD_MAX_ITERS)
    }

    /// Resolve effective `MultipleVariables` response columns, preferring `mv_y_columns` when
    /// non-empty and falling back to legacy singular `mv_y_column`.
    #[must_use]
    pub fn effective_mv_y_columns(&self) -> Vec<usize> {
        if !self.mv_y_columns.is_empty() {
            self.mv_y_columns.clone()
        } else if let Some(yc) = self.mv_y_column {
            vec![yc]
        } else {
            Vec::new()
        }
    }

    /// Resolve effective ROUT outlier handling combining `method` and `outlier_handling`.
    #[must_use]
    pub const fn effective_outlier_handling(&self) -> OutlierHandling {
        match (self.method, self.outlier_handling) {
            (FitMethod::RoutOutlierElimination { .. }, OutlierHandling::IdentifyAndCountOnly) => OutlierHandling::IdentifyAndCountOnly,
            (FitMethod::RoutOutlierElimination { .. }, OutlierHandling::None | OutlierHandling::Eliminate) => OutlierHandling::Eliminate,
            (FitMethod::LeastSquares, OutlierHandling::IdentifyAndCountOnly) => OutlierHandling::IdentifyAndCountOnly,
            (FitMethod::LeastSquares, OutlierHandling::Eliminate) => OutlierHandling::Eliminate,
            _ => OutlierHandling::None,
        }
    }
}

// ============================================================================
// Model-Free Spline & LOWESS Curve Fitting (`docs/implementation/curve-fitting-implementation.md` §6.1)
// ============================================================================

/// Model-free XY curve-fitting algorithm (`docs/implementation/curve-fitting-implementation.md` §6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum SplineLowessMethod {
    /// Natural cubic spline ($C^2$ piecewise cubic through sorted distinct knots with zero endpoint second derivatives; de Boor 1978).
    #[default]
    #[serde(alias = "natural_cubic_spline", alias = "natural_spline", alias = "cubic_spline", alias = "spline")]
    NaturalCubicSpline,
    /// Akima subspline ($C^1$ piecewise cubic using 5-point secant slope weights suppressing overshoot; Akima 1970).
    #[serde(alias = "akima_subspline", alias = "akima", alias = "akima_spline")]
    AkimaSubspline,
    /// Penalized cubic smoothing spline minimizing weighted RSS plus curvature penalty parameterized by knot count or effective degrees of freedom (Reinsch 1967).
    #[serde(alias = "smoothing_spline", alias = "reinsch", alias = "penalized_spline")]
    SmoothingSpline,
    /// Tricube-weighted local linear regression with Tukey bisquare robustness passes (Cleveland 1979).
    #[serde(alias = "lowess", alias = "loess")]
    Lowess,
    /// Dense piecewise-linear curve in data space resampled onto `segment_count` `(X, Y)` vertices (distinct from straight graph-space connectors on log axes).
    #[serde(alias = "point_to_point", alias = "point-to-point", alias = "dense_point_to_point", alias = "piecewise_linear")]
    PointToPoint,
}

impl SplineLowessMethod {
    /// All five model-free XY curve-fitting methods in canonical order.
    pub const ALL: [Self; 5] = [Self::NaturalCubicSpline, Self::AkimaSubspline, Self::SmoothingSpline, Self::Lowess, Self::PointToPoint];

    /// Neutral human-readable label for titles, inspectors, and methods reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NaturalCubicSpline => "Natural cubic spline",
            Self::AkimaSubspline => "Akima subspline",
            Self::SmoothingSpline => "Smoothing spline",
            Self::Lowess => "LOWESS",
            Self::PointToPoint => "Dense point-to-point curve",
        }
    }

    /// Canonical snake-case equation identifier stored on [`crate::FittedCurveOverlay::equation_id`].
    #[must_use]
    pub const fn equation_id(self) -> &'static str {
        match self {
            Self::NaturalCubicSpline => "natural_cubic_spline",
            Self::AkimaSubspline => "akima_subspline",
            Self::SmoothingSpline => "smoothing_spline",
            Self::Lowess => "lowess",
            Self::PointToPoint => "point_to_point",
        }
    }
}

/// Window-span preset for Cleveland (1979) LOWESS smoothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum LowessPreset {
    /// Broad smoothing window (`f = 0.75`).
    #[serde(alias = "coarse")]
    Coarse,
    /// Balanced default smoothing window (`f = 0.50`).
    #[default]
    #[serde(alias = "medium")]
    Medium,
    /// Tight local smoothing window (`f = 0.25`).
    #[serde(alias = "fine")]
    Fine,
}

impl LowessPreset {
    /// All three LOWESS window presets in canonical order.
    pub const ALL: [Self; 3] = [Self::Coarse, Self::Medium, Self::Fine];

    /// Neighborhood span fraction `f` in `(0, 1]` corresponding to this preset.
    #[must_use]
    pub const fn fraction(self) -> f64 {
        match self {
            Self::Coarse => 0.75,
            Self::Medium => 0.50,
            Self::Fine => 0.25,
        }
    }

    /// Neutral human-readable label for UI selectors and methods reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Coarse => "Coarse (f = 0.75)",
            Self::Medium => "Medium (f = 0.50)",
            Self::Fine => "Fine (f = 0.25)",
        }
    }
}

const fn default_spline_segment_count() -> usize {
    SplineLowessSpec::DEFAULT_SEGMENTS
}

pub(super) const fn default_lowess_robustness_iters() -> usize {
    SplineLowessSpec::DEFAULT_LOWESS_ROBUSTNESS_ITERS
}

/// Dedicated XY model-free curve-fitting specification (`Spline / LOWESS`; `docs/implementation/curve-fitting-implementation.md` §6.1).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SplineLowessSpec {
    /// Model-free curve algorithm (`NaturalCubicSpline`, `AkimaSubspline`, `SmoothingSpline`, `Lowess`, or `PointToPoint`).
    pub method: SplineLowessMethod,
    /// Number of polyline vertices sampled along `[x_min, x_max]` (clamped into `2..=Self::MAX_SEGMENTS`; LOWESS enforces `>= 4 * N`).
    #[serde(default = "default_spline_segment_count")]
    pub segment_count: usize,
    /// Optional target knot count (`>= 2`) for [`SplineLowessMethod::SmoothingSpline`]; used when `smoothing_df` is `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smoothing_knots: Option<usize>,
    /// Optional explicit effective degrees of freedom (`df` in `[2, G]`) for [`SplineLowessMethod::SmoothingSpline`] (Reinsch 1967); overrides `smoothing_knots` when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smoothing_df: Option<f64>,
    /// Window-span preset for [`SplineLowessMethod::Lowess`] (`Coarse` = 0.75, `Medium` = 0.50, `Fine` = 0.25) used when `lowess_fraction` is `None`.
    pub lowess_preset: LowessPreset,
    /// Optional custom LOWESS neighborhood fraction `f` in `(0, 1]`; overrides `lowess_preset` when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowess_fraction: Option<f64>,
    /// Number of Tukey bisquare robustness passes for [`SplineLowessMethod::Lowess`] (default `3`, matching Cleveland 1979).
    #[serde(default = "default_lowess_robustness_iters")]
    pub lowess_robustness_iters: usize,
    /// Optional explicit lower *X* coordinate for curve evaluation; `None` uses the observed data minimum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot_x_min: Option<f64>,
    /// Optional explicit upper *X* coordinate for curve evaluation; `None` uses the observed data maximum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot_x_max: Option<f64>,
    /// When `true`, emits a [`crate::ResultTabKind::CurveCoordinates`] tab containing the sampled `(X, Y)` curve table.
    pub emit_curve_coordinates_tab: bool,
    /// When `true`, interpolates unpaired unknown rows (`S(x_unk)` for `(X, blank Y)` and root-finding `S(x) = y_unk` for `(blank X, Y)`).
    pub interpolate_unknowns: bool,
}

impl SplineLowessSpec {
    /// Default polyline vertex count (`200`).
    pub const DEFAULT_SEGMENTS: usize = 200;
    /// Minimum polyline vertex count (`2`).
    pub const MIN_SEGMENTS: usize = 2;
    /// Maximum polyline vertex count (`10_000`).
    pub const MAX_SEGMENTS: usize = 10_000;
    /// Default Tukey bisquare robustness iteration count (`3`).
    pub const DEFAULT_LOWESS_ROBUSTNESS_ITERS: usize = 3;
    /// Hard ceiling on LOWESS robustness iterations (`20`).
    pub const MAX_LOWESS_ROBUSTNESS_ITERS: usize = 20;
    /// Minimum recommended sample size for LOWESS before emitting an assumption warning (`20`).
    pub const LOWESS_MIN_RECOMMENDED_N: usize = 20;

    /// Resolve the active LOWESS neighborhood fraction (`lowess_fraction` override or `lowess_preset.fraction()`).
    #[must_use]
    pub fn effective_lowess_fraction(&self) -> f64 {
        self.lowess_fraction.unwrap_or_else(|| self.lowess_preset.fraction())
    }
}

impl Default for SplineLowessSpec {
    fn default() -> Self {
        Self {
            method: SplineLowessMethod::NaturalCubicSpline,
            segment_count: Self::DEFAULT_SEGMENTS,
            smoothing_knots: None,
            smoothing_df: None,
            lowess_preset: LowessPreset::Medium,
            lowess_fraction: None,
            lowess_robustness_iters: Self::DEFAULT_LOWESS_ROBUSTNESS_ITERS,
            plot_x_min: None,
            plot_x_max: None,
            emit_curve_coordinates_tab: false,
            interpolate_unknowns: false,
        }
    }
}

//! Simple linear regression (OLS, origin-forced, bands, unknown interpolation / calibration,
//! ANCOVA line comparison) and Model II Deming / Orthogonal regression with jackknife CIs.
//!
//! # References
//!
//! Short `Author (Year)` citations on individual items refer to the list below.
//!
//! Reference: Draper, N. R. & Smith, H. (1998). *Applied Regression Analysis*, 3rd ed. Wiley.
//!
//! Reference: Zar, J. H. (2010). *Biostatistical Analysis*, 5th ed. Pearson Prentice Hall.
//!
//! Reference: Fieller, E. C. (1940). The biological standardization of insulin. *Supplement to the Journal of the Royal Statistical Society* 7(1), 1–64. doi:10.2307/2983630
//!
//! Reference: Fieller, E. C. (1954). Some problems in interval estimation. *Journal of the Royal Statistical Society, Series B* 16(2), 175–185.
//!
//! Reference: Dahlberg, G. (1940). *Statistical Methods for Medical and Biological Students*. Interscience Publications.
//!
//! Reference: Bland, J. M. & Altman, D. G. (1996). Measurement error. *BMJ* 313(7059), 744. doi:10.1136/bmj.313.7059.744
//!
//! Reference: Seber, G. A. F. & Lee, A. J. (2003). *Linear Regression Analysis*, 2nd ed. Wiley.
//!
//! Reference: NIST/SEMATECH e-Handbook of Statistical Methods, §4.5.1.1 (Linear Calibration).
//!
//! Reference: Deming, W. E. (1943). *Statistical Adjustment of Data*. Wiley.
//!
//! Reference: Linnet, K. (1990). Estimation of the linear relationship between the measurements of two methods with proportional errors. *Statistics in Medicine* 9(12), 1463–1473. doi:10.1002/sim.4780091210
//!
//! Reference: Linnet, K. (1993). Evaluation of regression procedures for methods comparison studies. *Clinical Chemistry* 39(3), 424–432. doi:10.1093/clinchem/39.3.424
//!
//! Reference: Efron, B. & Tibshirani, R. J. (1993). *An Introduction to the Bootstrap*. Chapman & Hall.

use curvebook_math::SafeClamp;
use std::borrow::Cow;

use curvebook_doc::{CiBound, CurveSamplePoint};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{f_sf, student_t_two_sided_isf};
use curvebook_math::sum::{NeumaierSum, SummaryMoments};

use crate::diagnostics::{LackOfFitResult, RunsTestResult, replicates_lack_of_fit_at_alpha, runs_test_at_alpha};
use crate::error::FitError;
use crate::types::{DataPoint, validated_replicate_moments};

/// Configuration for `simple_linear_regression`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SimpleLinearOptions {
    /// When `true`, constrain intercept to `0.0` (`y = b * x`, 1 free parameter, `df = n - 1`).
    /// Retained for backward compatibility; superseded by [`Self::fixed_point`] when `Some((x0, y0))`.
    pub force_through_origin: bool,
    /// Optional arbitrary fixed-point constraint `(X0, Y0)` forcing `Y - Y0 = slope * (X - X0)` (`df = n - 1`).
    /// Takes precedence over [`Self::force_through_origin`] when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_point: Option<(f64, f64)>,
    /// When `true`, populate [`SimpleLinearResult::standard_addition_concentration`] (`-x_intercept`) and
    /// [`SimpleLinearResult::standard_addition_ci`] (negated, order-swapped Fieller limits `[-U, -L]`).
    #[serde(default)]
    pub standard_addition: bool,
    /// When `true`, extend fitted band/line plotting bounds to include the estimated *X*-intercept when finite
    /// (unless overridden by explicit [`Self::plot_x_range`] endpoints).
    #[serde(default)]
    pub extend_line_to_x_intercept: bool,
    /// Two-sided confidence level used for parameter CIs and pointwise regression bands (default `0.95` / 95%).
    pub confidence_level: ConfidenceLevel,
    /// When `true`, populate pointwise mean-response confidence bands along `[x_min, x_max]`.
    pub compute_bands: bool,
    /// Number of evenly spaced grid points emitted in `SimpleLinearResult::bands` (minimum clamped internally when `compute_bands` is `true`).
    pub band_grid_points: usize,
    /// Inclusive X bounds for the observations used in estimation and inference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_range_filter: Option<(Option<f64>, Option<f64>)>,
    /// Explicit X bounds for band sampling. Missing sides use the filter bounds, then the fitted data extent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot_x_range: Option<(Option<f64>, Option<f64>)>,
    /// Observed `Y` values queued for inverse calibration (`X` from `Y` with Fieller CI).
    pub unknown_y_values: Vec<f64>,
    /// Input `X` values queued for forward prediction (`Y` from `X` with confidence and prediction intervals).
    pub unknown_x_values: Vec<f64>,
}

impl SimpleLinearOptions {
    /// Resolve the active fixed-point constraint `(X0, Y0)`, falling back to `(0.0, 0.0)` when `force_through_origin` is `true`.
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

impl Default for SimpleLinearOptions {
    fn default() -> Self {
        Self {
            force_through_origin: false,
            fixed_point: None,
            standard_addition: false,
            extend_line_to_x_intercept: false,
            confidence_level: ConfidenceLevel::DEFAULT_95,
            compute_bands: true,
            band_grid_points: 101,
            x_range_filter: None,
            plot_x_range: None,
            unknown_y_values: Vec::new(),
            unknown_x_values: Vec::new(),
        }
    }
}

/// Interpolated `X` from `Y` (or `Y` from `X`) with mean-response confidence and
/// prediction / calibration intervals.
///
/// - When predicting `Y` from `X`: `ci_lower..ci_upper` is the pointwise mean-response confidence
///   interval and `pred_lower..pred_upper` is the single-observation (`m = 1`) prediction interval
///   (Draper & Smith 1998).
/// - When calibrating `X` from observed `Y`: `ci_lower..ci_upper` is the Fieller (1954)
///   mean-response inverse confidence interval (`1/m = 0`; the `X` at which `E[Y | X] = y0`),
///   whereas `pred_lower..pred_upper` is the single-observation (`m = 1`) classical calibration /
///   inverse prediction interval (Seber & Lee 2003, §6.1.3; NIST/SEMATECH §4.5.1.1) when
///   finite (`g < 1`), or `None` when unbounded (`g >= 1`) or degenerate.
///   Use [`interpolate_x_from_y`] for `m >= 1` future replicates or full topological set
///   classification ([`InverseIntervalSet`]).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LinearInterpolation {
    /// Input query coordinate (`Y0` when calibrating `X` from `Y`, or `X0` when predicting `Y` from `X`).
    pub input_value: f64,
    /// Point estimate (`(input_value - intercept) / slope` when calibrating `X`, or `intercept + slope * input_value` when predicting `Y`; `NaN` when slope is zero for inverse calibration).
    pub estimate: f64,
    /// Lower bound of the two-sided mean-response confidence interval at configured `ConfidenceLevel` (`CiBound::Open` when unbounded under Fieller `g >= 1` or degenerate fit).
    pub ci_lower: CiBound,
    /// Upper bound of the two-sided mean-response confidence interval at configured `ConfidenceLevel` (`CiBound::Open` when unbounded).
    pub ci_upper: CiBound,
    /// Lower bound of the single-observation (`m = 1`) prediction / calibration interval (`None` when unbounded `g >= 1` or degenerate).
    pub pred_lower: Option<f64>,
    /// Upper bound of the single-observation (`m = 1`) prediction / calibration interval (`None` when unbounded `g >= 1` or degenerate).
    pub pred_upper: Option<f64>,
}

/// Complete topological solution set of the inverse calibration / Fieller quadratic inequality
/// `(y0 - (a + b x))^2 <= t^2 s^2 (k0 + (x - x_c)^2 / S_xx)` (Fieller 1954; Seber & Lee 2003, §6.1.3).
///
/// Here `g = t^2 s^2 / (b^2 S_xx)` tests whether the fitted slope differs significantly from `0`.
/// Depending on `g` and `y0`, the inverse confidence/calibration set can take any of five exact
/// geometric forms:
/// - [`InverseIntervalSet::Bounded`] (`g < 1`, or exact noiseless `s == 0`): closed interval `[lower, upper]`.
/// - [`InverseIntervalSet::HalfLine`] (`g == 1` with `x_hat != x_c`): single ray `[lower, +inf)` or `(-inf, upper]`.
/// - [`InverseIntervalSet::TwoRays`] (`g > 1` and `D' > 0`): exterior of two roots `(-inf, left_upper] U [right_lower, +inf)`.
/// - [`InverseIntervalSet::AllReals`] (`g > 1` and `D' <= 0`, or `g == 1` with `x_hat == x_c`): `(-inf, +inf)`.
/// - [`InverseIntervalSet::Undefined`]: flat line (`slope == 0`) or non-finite / overflowed inputs.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum InverseIntervalSet {
    /// Finite closed interval `[lower, upper]` when `g < 1` (significant non-zero slope) or zero residual error.
    Bounded {
        /// Inclusive lower endpoint in `X` units.
        lower: f64,
        /// Inclusive upper endpoint in `X` units.
        upper: f64,
    },
    /// Semi-infinite boundary ray when `g == 1` and `x_hat != x_c`: `[lower, +inf)` or `(-inf, upper]`.
    HalfLine {
        /// Finite inclusive lower endpoint when the ray extends to `+inf`, else `None`.
        lower: Option<f64>,
        /// Finite inclusive upper endpoint when the ray extends from `-inf`, else `None`.
        upper: Option<f64>,
    },
    /// Exterior complement of two finite roots `(-inf, left_upper] U [right_lower, +inf)` when `g > 1` and discriminant `D' > 0`.
    TwoRays {
        /// Upper endpoint of the left ray `(-inf, left_upper]`.
        left_upper: f64,
        /// Lower endpoint of the right ray `[right_lower, +inf)`.
        right_lower: f64,
    },
    /// Unbounded solution over all real numbers `(-inf, +inf)` when `g > 1` and `D' <= 0`.
    AllReals,
    /// Undefined solution set when fitted slope is `0` or fit quantities are non-finite.
    Undefined,
}

impl InverseIntervalSet {
    /// Return finite closed endpoints `(lower, upper)` when the set is [`Self::Bounded`].
    #[must_use]
    pub const fn finite_bounds(&self) -> Option<(f64, f64)> {
        match *self {
            Self::Bounded { lower, upper } if lower.is_finite() && upper.is_finite() => Some((lower, upper)),
            _ => None,
        }
    }

    /// Project the solution set onto scalar [`CiBound`] lower/upper bounds.
    ///
    /// Note: [`Self::TwoRays`] (`(-inf, u] U [l, +inf)`), [`Self::AllReals`], and
    /// [`Self::Undefined`] have unbounded convex hulls and project to `(CiBound::Open, CiBound::Open)`.
    /// Use `match` on `InverseIntervalSet` directly when distinguishing two exterior rays from `AllReals`.
    #[must_use]
    pub const fn to_ci_bounds(&self) -> (CiBound, CiBound) {
        match *self {
            Self::Bounded { lower, upper } if lower.is_finite() && upper.is_finite() => (CiBound::Finite(lower), CiBound::Finite(upper)),
            Self::HalfLine { lower: Some(lo), upper: None } if lo.is_finite() => (CiBound::Finite(lo), CiBound::Open),
            Self::HalfLine { lower: None, upper: Some(hi) } if hi.is_finite() => (CiBound::Open, CiBound::Finite(hi)),
            _ => (CiBound::Open, CiBound::Open),
        }
    }

    /// Negate and reverse endpoint ordering (`x -> -x`), mapping `[L, U]` to `[-U, -L]`
    /// (used for Standard Addition unknown concentration `-X_intercept`; Fieller 1940).
    #[must_use]
    pub const fn negate(&self) -> Self {
        match *self {
            Self::Bounded { lower, upper } => Self::Bounded { lower: -upper, upper: -lower },
            Self::HalfLine { lower: Some(lo), upper: None } => Self::HalfLine { lower: None, upper: Some(-lo) },
            Self::HalfLine { lower: None, upper: Some(hi) } => Self::HalfLine { lower: Some(-hi), upper: None },
            Self::HalfLine { lower: Some(lo), upper: Some(hi) } => Self::HalfLine { lower: Some(-hi), upper: Some(-lo) },
            Self::HalfLine { lower: None, upper: None } => Self::HalfLine { lower: None, upper: None },
            Self::TwoRays { left_upper, right_lower } => Self::TwoRays { left_upper: -right_lower, right_lower: -left_upper },
            Self::AllReals => Self::AllReals,
            Self::Undefined => Self::Undefined,
        }
    }

    /// Test whether candidate `x` belongs to this solution set.
    #[must_use]
    pub fn contains(&self, x: f64) -> bool {
        if !x.is_finite() {
            return false;
        }
        match *self {
            Self::Bounded { lower, upper } => x >= lower && x <= upper,
            Self::HalfLine { lower, upper } => lower.is_none_or(|lo| x >= lo) && upper.is_none_or(|hi| x <= hi),
            Self::TwoRays { left_upper, right_lower } => x <= left_upper || x >= right_lower,
            Self::AllReals => true,
            Self::Undefined => false,
        }
    }
}

/// Separated mean-response inverse confidence interval and classical calibration
/// (inverse prediction) interval for `unknown_replicates` (`m >= 1`) new observations of `Y`.
///
/// Follows Fieller (1954), Draper & Smith (1998, Ch. 3), Seber & Lee (2003, §6.1.3), and
/// NIST/SEMATECH e-Handbook §4.5.1.1.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InverseCalibrationResult {
    /// Observed query response `y0` being calibrated back to `X`.
    pub input_y: f64,
    /// Point inverse calibration estimate `(y0 - intercept) / slope` in `X` units (`NaN` if slope is `0`).
    pub estimate: f64,
    /// Number of future unknown replicates `m >= 1` assumed for `calibration_pi` / `calibration_set`.
    pub unknown_replicates: usize,
    /// Dimensionless Fieller slope-significance statistic $g = t^2 s^2 / (b^2 S_{xx})$ (`>= 1` yields unbounded calibration sets).
    pub fieller_g: f64,
    /// Mean-response inverse confidence interval (`1/m = 0`; excludes future-observation variance).
    pub mean_response_ci: (CiBound, CiBound),
    /// Exact topological solution set for the mean-response inverse CI (`1/m = 0`).
    pub mean_response_set: InverseIntervalSet,
    /// Classical calibration interval for `m` new replicates (includes `1/m` observation error).
    pub calibration_pi: (CiBound, CiBound),
    /// Exact topological solution set for the classical calibration interval (`1/m` included).
    pub calibration_set: InverseIntervalSet,
}

/// Per-point residual diagnostic record.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LinearResidual {
    /// Predictor coordinate `x_i`.
    pub x: f64,
    /// Observed response `y_i`.
    pub y: f64,
    /// Fitted model prediction `y_hat_i`.
    pub predicted: f64,
    /// Unweighted residual `y_i - y_hat_i` in `Y` units.
    pub residual: f64,
}

const fn default_inverse_interval_undefined() -> InverseIntervalSet {
    InverseIntervalSet::Undefined
}

/// Complete simple linear regression output.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SimpleLinearResult {
    /// Number of observations analyzed, including replicate counts for summarized points.
    pub n: usize,
    /// Number of observations excluded by the inclusive X filter.
    #[serde(default)]
    pub n_excluded_by_range: usize,
    /// Residual degrees of freedom (`n - 1` when constrained through a fixed point or origin, else `n - 2`).
    pub df_residual: usize,
    /// Whether the fit constrained the intercept to zero (`y = slope * x`).
    pub force_through_origin: bool,
    /// Active fixed-point constraint `(X0, Y0)` when constrained (`Some((0.0, 0.0))` when `force_through_origin` is `true` without an explicit `fixed_point`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_point: Option<(f64, f64)>,
    /// Least-squares slope estimate in `Y / X` units.
    pub slope: f64,
    /// Least-squares `Y`-intercept estimate in `Y` units (`0.0` when `force_through_origin`).
    pub intercept: f64,
    /// Standard error of `slope` (`sqrt(s^2 / S_xx)`).
    pub se_slope: f64,
    /// Standard error of `intercept` (`|X0| * se_slope` when fixed at `(X0, Y0)`, `0.0` when `X0 == 0`).
    pub se_intercept: f64,
    /// Two-sided `t(df_residual)` confidence interval `(lower, upper)` for `slope` at configured `ConfidenceLevel`.
    pub ci_slope: (f64, f64),
    /// Two-sided `t(df_residual)` confidence interval `(lower, upper)` for `intercept` (`(Y0, Y0)` when `X0 == 0`).
    pub ci_intercept: (f64, f64),
    /// Coefficient of determination $R^2 \in [0, 1]$ (`1 - rss / ss_total`; computed relative to mean or `Y0` when constrained per Draper & Smith 1998).
    pub r_squared: f64,
    /// Signed Pearson correlation $r = \mathrm{sign}(\text{slope})\sqrt{R^2}$ (`NaN` when constrained or zero total variance).
    pub r: f64,
    /// Residual standard deviation $S_{y.x} = \sqrt{\text{rss} / \text{df\_residual}}$ in `Y` units.
    pub sy_x: f64,
    /// Residual sum of squares $\sum (y_i - \hat{y}_i)^2$ in `Y^2` units.
    pub rss: f64,
    /// Total sum of squares ($\sum (y_i - \bar{y})^2$, or $\sum (y_i - Y_0)^2$ when constrained through `(X0, Y0)`).
    pub ss_total: f64,
    /// Omnibus *F*-statistic $((\text{ss\_total} - \text{rss}) / 1) / (\text{rss} / \text{df\_residual})$ testing zero slope (`f64::INFINITY` on zero residual SS).
    pub f_stat: f64,
    /// Upper-tail $F(1, \text{df\_residual})$ *P* value testing $H_0: \text{slope} = 0$ (`0.0` on exact noiseless non-zero slope).
    pub p_value: f64,
    /// X-intercept `-intercept / slope` where `y = 0` (`None` when forced through origin `(0, 0)` or `slope == 0`).
    pub x_intercept: Option<f64>,
    /// Exact Fieller (1940) confidence set for the *X*-intercept (`InverseIntervalSet::Undefined` when `x_intercept` is `None`).
    #[serde(default = "default_inverse_interval_undefined")]
    pub x_intercept_ci: InverseIntervalSet,
    /// Standard-addition unknown concentration `-x_intercept` when `SimpleLinearOptions::standard_addition` is `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard_addition_concentration: Option<f64>,
    /// Negated, order-swapped Fieller (1940) confidence set `[-U, -L]` for [`Self::standard_addition_concentration`] when `standard_addition` is `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard_addition_ci: Option<InverseIntervalSet>,
    /// Reciprocal slope `1 / slope` (`None` when `slope == 0`).
    pub one_over_slope: Option<f64>,
    /// Wald–Wolfowitz runs test along sorted `X` testing systematic departure from linearity.
    pub runs_test: RunsTestResult,
    /// Optional pure-error vs lack-of-fit *F*-test when replicate `X` values (or summarized `SD, N`) exist; `None` without replicates or enough df.
    pub lack_of_fit: Option<LackOfFitResult>,
    /// Pointwise fitted curve and two-sided confidence/prediction band samples along `X` (empty when `compute_bands` is `false`).
    pub bands: Vec<CurveSamplePoint>,
    /// Inverse calibration outputs (`X` from `Y`) for requested `unknown_y_values`.
    pub interpolated_x_from_y: Vec<LinearInterpolation>,
    /// Forward prediction outputs (`Y` from `X`) for requested `unknown_x_values`.
    pub interpolated_y_from_x: Vec<LinearInterpolation>,
    /// Per-observation residual records in input order.
    pub residuals: Vec<LinearResidual>,
}

/// ANCOVA comparison of slopes and intercepts across multiple linear regression datasets
/// (Zar 2010, Ch. 18; Motulsky & Christopoulos 2004, Ch. 18).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LinearComparisonResult {
    /// Number of regression lines compared ($k \ge 2$).
    pub dataset_count: usize,
    /// Overall *F*-statistic testing equality of all $k$ slopes ($H_0: b_1 = b_2 = \dots = b_k$).
    pub f_slopes: f64,
    /// Numerator and denominator degrees of freedom `(k - 1, sum(n_i) - 2k)` for the slope comparison *F*-test.
    pub df_slopes: (usize, usize),
    /// Upper-tail *F* *P* value testing parallel lines ($H_0: b_1 = \dots = b_k$).
    pub p_slopes: f64,
    /// True when `p_slopes < alpha` (slopes differ at the configured significance level).
    pub slopes_significantly_different: bool,
    /// Common pooled within-group slope $\sum S_{xy, i} / \sum S_{xx, i}$ under the equal-slopes model.
    pub pooled_slope: f64,
    /// ANCOVA *F*-statistic testing equality of line elevations/intercepts assuming equal slopes (`None` when forced through the origin).
    pub f_intercepts: Option<f64>,
    /// Numerator and denominator degrees of freedom `(k - 1, sum(n_i) - k - 1)` for the elevation test (`None` when forced through the origin).
    pub df_intercepts: Option<(usize, usize)>,
    /// Upper-tail *F* *P* value testing equal elevations under common slope (`None` when forced through the origin).
    pub p_intercepts: Option<f64>,
    /// True when `p_intercepts < alpha` under parallel lines (`None` when forced through the origin).
    pub intercepts_significantly_different: Option<bool>,
}

/// Configuration for Model II Deming regression.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DemingOptions {
    /// Variance ratio `lambda = sigma_x^2 / sigma_y^2` (`1.0` for Orthogonal / Major Axis Deming).
    pub variance_ratio_lambda: f64,
    /// Two-sided confidence level for jackknife slope/intercept confidence intervals (default `0.95` / 95%).
    pub confidence_level: ConfidenceLevel,
}

impl Default for DemingOptions {
    fn default() -> Self {
        Self { variance_ratio_lambda: 1.0, confidence_level: ConfidenceLevel::DEFAULT_95 }
    }
}

/// Complete Model II Deming regression output with Leave-One-Out jackknife SEs and CIs
/// (Deming 1943; Linnet 1990 / 1993).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DemingResult {
    /// Number of paired `(x, y)` points included in the Deming fit (`n >= 3`).
    pub n: usize,
    /// Jackknife residual degrees of freedom (`n - 2`).
    pub df: usize,
    /// Applied error variance ratio $\lambda = \sigma_x^2 / \sigma_y^2$.
    pub lambda: f64,
    /// Model II Deming slope estimate in `Y / X` units.
    pub slope: f64,
    /// Model II Deming `Y`-intercept estimate $\bar{y} - b \bar{x}$ in `Y` units.
    pub intercept: f64,
    /// Leave-one-out jackknife standard error of `slope` (`Linnet 1990`).
    pub se_slope: f64,
    /// Leave-one-out jackknife standard error of `intercept` (`Linnet 1990`).
    pub se_intercept: f64,
    /// Two-sided `t(df)` jackknife confidence interval `(lower, upper)` for `slope`.
    pub ci_slope: (f64, f64),
    /// Two-sided `t(df)` jackknife confidence interval `(lower, upper)` for `intercept`.
    pub ci_intercept: (f64, f64),
    /// Weighted Deming residual standard deviation $S_{y.x}$ accounting for errors in both `X` and `Y`.
    pub sy_x: f64,
    /// X-intercept `-intercept / slope` (`None` when `slope == 0`).
    pub x_intercept: Option<f64>,
    /// Per-point Deming vertical residual diagnostics.
    pub residuals: Vec<LinearResidual>,
}

struct WeightedXySeries {
    xs: Vec<f64>,
    ys: Vec<f64>,
    ns: Vec<f64>,
    n_total: usize,
    ss_within: f64,
}

fn extract_linear_series(points: &[DataPoint]) -> Result<WeightedXySeries, FitError> {
    let mut xs = Vec::with_capacity(points.len());
    let mut ys = Vec::with_capacity(points.len());
    let mut ns = Vec::with_capacity(points.len());
    let mut n_total = 0_usize;
    let mut ss_within_acc = NeumaierSum::new();
    for pt in points {
        let x = pt.x0();
        let y = pt.y;
        if !x.is_finite() || !y.is_finite() {
            return Err(FitError::InvalidParameter { name: "xy", reason: String::from("non-finite value") });
        }
        let (n_f, n_u, ss_i) = validated_replicate_moments(pt)?;
        n_total = n_total
            .checked_add(n_u)
            .ok_or_else(|| FitError::InvalidParameter { name: "n", reason: String::from("total replicate count overflowed usize") })?;
        ss_within_acc.add(ss_i);
        xs.push(x);
        ys.push(y);
        ns.push(n_f);
    }
    let ss_within = ss_within_acc.total().max(0.0);
    if !ss_within.is_finite() {
        return Err(FitError::InvalidParameter { name: "sd", reason: String::from("within-replicate SS overflowed f64 range") });
    }
    Ok(WeightedXySeries { xs, ys, ns, n_total, ss_within })
}

struct OlsFitCore {
    series: WeightedXySeries,
    n: usize,
    df_res: usize,
    slope: f64,
    intercept: f64,
    se_slope: f64,
    se_intercept: f64,
    s_xx: f64,
    s_yy: f64,
    s_xy: f64,
    x_mean: f64,
    rss: f64,
    sy_x: f64,
    raw_res: Vec<f64>,
    residuals: Vec<LinearResidual>,
}

fn fit_ols_core(points: &[DataPoint], fixed_point: Option<(f64, f64)>) -> Result<OlsFitCore, FitError> {
    if let Some((x0, y0)) = fixed_point
        && (!x0.is_finite() || !y0.is_finite())
    {
        return Err(FitError::InvalidParameter { name: "fixed_point", reason: String::from("fixed point coordinates (X0, Y0) must be finite") });
    }
    let constrained = fixed_point.is_some();
    let min_n = if constrained { 2 } else { 3 };
    if points.is_empty() {
        return Err(FitError::EmptyInput);
    }
    let series = extract_linear_series(points)?;
    let n = series.n_total;
    if n < min_n {
        return Err(FitError::InsufficientData { required: min_n, actual: n });
    }

    let LinearMoments { slope, intercept, se_slope_factor, se_intercept_factor, s_xx, s_yy, s_xy, x_mean } = if let Some((x0, y0)) = fixed_point {
        fit_through_fixed_point(&series.xs, &series.ys, &series.ns, series.ss_within, x0, y0)?
    } else {
        fit_with_intercept(&series.xs, &series.ys, &series.ns, series.n_total, series.ss_within)?
    };

    let df_res = if constrained { n - 1 } else { n - 2 };
    let mut rss_acc = NeumaierSum::new();
    let mut residuals = Vec::with_capacity(series.xs.len());
    let mut raw_res = Vec::with_capacity(series.xs.len());
    for ((&x, &y), &w) in series.xs.iter().zip(series.ys.iter()).zip(series.ns.iter()) {
        let pred = intercept + slope * x;
        let res = y - pred;
        rss_acc.add(w * res * res);
        raw_res.push(res);
        residuals.push(LinearResidual { x, y, predicted: pred, residual: res });
    }
    rss_acc.add(series.ss_within);
    let rss = rss_acc.total().max(0.0);
    let sy_x = (rss / (df_res as f64)).sqrt();
    let se_slope = sy_x * se_slope_factor;
    let se_intercept = sy_x * se_intercept_factor;
    if ![slope, intercept, s_xx, s_yy, s_xy, rss, sy_x, se_slope, se_intercept].into_iter().all(f64::is_finite) {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("linear regression moments or residuals overflowed f64 range") });
    }

    Ok(OlsFitCore { series, n, df_res, slope, intercept, se_slope, se_intercept, s_xx, s_yy, s_xy, x_mean, rss, sy_x, raw_res, residuals })
}

pub(crate) fn prepare_linear_points(
    points: &[DataPoint],
    (min, max): (Option<f64>, Option<f64>),
    count_replicates: bool,
) -> Result<(Cow<'_, [DataPoint]>, usize), FitError> {
    if min.into_iter().chain(max).any(|x| !x.is_finite()) || matches!((min, max), (Some(a), Some(b)) if a > b) {
        return Err(FitError::InvalidParameter { name: "x_range_filter", reason: "X bounds must be finite and ordered".to_owned() });
    }
    if min.is_none() && max.is_none() {
        return Ok((Cow::Borrowed(points), 0));
    }

    let mut included = Vec::with_capacity(points.len());
    let mut excluded = 0_usize;
    for point in points {
        let x = point.x0();
        if x.is_finite() && (min.is_some_and(|lo| x < lo) || max.is_some_and(|hi| x > hi)) {
            let n = if count_replicates { validated_replicate_moments(point)?.1 } else { 1 };
            excluded = excluded
                .checked_add(n)
                .ok_or_else(|| FitError::InvalidParameter { name: "n", reason: "excluded replicate count overflowed usize".to_owned() })?;
        } else {
            included.push(point.clone());
        }
    }
    Ok((Cow::Owned(included), excluded))
}

pub(crate) fn resolve_linear_grid_bounds(
    xs: impl Iterator<Item = f64> + Clone,
    filter: (Option<f64>, Option<f64>),
    plot: (Option<f64>, Option<f64>),
    extend_x_intercept: Option<f64>,
) -> Result<(f64, f64), FitError> {
    let mut x_min = plot.0.or(filter.0).unwrap_or_else(|| xs.clone().fold(f64::INFINITY, f64::min));
    let mut x_max = plot.1.or(filter.1).unwrap_or_else(|| xs.fold(f64::NEG_INFINITY, f64::max));
    if let Some(x_int) = extend_x_intercept
        && x_int.is_finite()
    {
        if plot.0.is_none() {
            x_min = x_min.min(x_int);
        }
        if plot.1.is_none() {
            x_max = x_max.max(x_int);
        }
    }
    if x_min > x_max || !x_min.is_finite() || !x_max.is_finite() || !(x_max - x_min).is_finite() {
        return Err(FitError::InvalidParameter {
            name: "plot_x_range",
            reason: "plot bounds must be finite, ordered, and have a finite span".to_owned(),
        });
    }
    Ok((x_min, x_max))
}

/// Perform simple OLS linear regression (or origin-forced linear regression) on `(x, y)` pairs.
///
/// Textbook least squares (Draper & Smith 1998; Zar 2010): `b = S_xy / S_xx`, `a = ybar - b xbar`,
/// `s = sqrt(RSS / df)`, `SE(b) = s / sqrt(S_xx)`, `SE(a) = s sqrt(1/n + xbar^2 / S_xx)`, and the
/// regression *F* test on `(1, df)`. Through the origin, raw (uncentred) sums are used with
/// `df = n - 1`; `R^2` there is reported against the uncentred `sum y^2`.
/// Also runs the runs test and replicates lack-of-fit test from [`crate::diagnostics`].
///
/// On `interpolated_x_from_y`, `ci_lower..ci_upper` holds the Fieller (1954) mean-response inverse
/// confidence interval (`1/m = 0`), while `pred_lower..pred_upper` holds the single-observation
/// (`m = 1`) classical calibration / inverse prediction interval (Seber & Lee 2003, §6.1.3) when
/// bounded (`g < 1`). Use [`interpolate_x_from_y`] for `m >= 1` replicates or full
/// [`InverseIntervalSet`] classification.
///
/// An inclusive X filter applies before estimating coefficients, residuals, and uncertainty.
/// Band sampling may independently specify X bounds to display extrapolation.
///
/// # Errors
/// Returns [`FitError::EmptyInput`] when no observations remain, [`FitError::InsufficientData`]
/// when too few remain, or [`FitError::InvalidParameter`] for invalid bounds, non-finite included
/// observations, or zero X variance (all X zero when forced through origin).
pub fn simple_linear_regression(points: &[DataPoint], opts: &SimpleLinearOptions) -> Result<SimpleLinearResult, FitError> {
    let (points, n_excluded_by_range) = prepare_linear_points(points, opts.x_range_filter.unwrap_or_default(), true)?;
    fit_linear_points(&points, opts, n_excluded_by_range)
}

pub(crate) fn fit_linear_points(
    points: &[DataPoint],
    opts: &SimpleLinearOptions,
    n_excluded_by_range: usize,
) -> Result<SimpleLinearResult, FitError> {
    let fixed_point = opts.effective_fixed_point();
    let is_constrained = fixed_point.is_some();
    let fit = fit_ols_core(points, fixed_point)?;
    let t_crit = student_t_two_sided_isf(opts.confidence_level.alpha(), fit.df_res as f64)?;
    let ci_slope = (fit.slope - t_crit * fit.se_slope, fit.slope + t_crit * fit.se_slope);
    let ci_intercept = (fit.intercept - t_crit * fit.se_intercept, fit.intercept + t_crit * fit.se_intercept);

    let r_squared = if fit.s_yy > 0.0 { (1.0 - fit.rss / fit.s_yy).clamp_or_lo(0.0, 1.0) } else { 1.0 };
    let r = if !is_constrained && fit.s_xx > 0.0 && fit.s_yy > 0.0 {
        ((fit.s_xy / fit.s_xx.sqrt()) / fit.s_yy.sqrt()).clamp_or_lo(-1.0, 1.0)
    } else {
        f64::NAN
    };
    let ms_res = fit.rss / (fit.df_res as f64);
    let ss_reg = (fit.s_yy - fit.rss).max(0.0);
    let f_stat = if ms_res > 0.0 {
        ss_reg / ms_res
    } else if ss_reg > 0.0 {
        f64::INFINITY
    } else {
        0.0
    };
    let p_value = if f_stat.is_infinite() { 0.0 } else { f_sf(f_stat, 1.0, fit.df_res as f64).unwrap_or(1.0) };

    // Sort residuals by X for runs test so sign ordering tracks predictor progression.
    let mut ordered_pairs: Vec<(f64, f64)> = fit.series.xs.iter().copied().zip(fit.raw_res.iter().copied()).collect();
    ordered_pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let sorted_res: Vec<f64> = ordered_pairs.into_iter().map(|(_, res)| res).collect();
    let alpha = opts.confidence_level.alpha();
    let runs = runs_test_at_alpha(&sorted_res, alpha);
    let lack_of_fit = replicates_lack_of_fit_at_alpha(points, fit.rss, fit.df_res, alpha);

    let inv_ctx = InverseQuadraticContext::from_fit(&fit, t_crit, is_constrained);
    let (x_intercept, x_intercept_ci) = match fixed_point {
        Some((0.0, 0.0)) => (None, InverseIntervalSet::Undefined),
        Some((x0, 0.0)) => (Some(x0), InverseIntervalSet::Bounded { lower: x0, upper: x0 }),
        Some((x0, y0)) => {
            if fit.slope != 0.0 && fit.slope.is_finite() {
                let xi = x0 - y0 / fit.slope;
                if xi.is_finite() {
                    (Some(xi), solve_inverse_quadratic(&inv_ctx, 0.0, xi, inv_ctx.n_inv))
                } else {
                    (None, InverseIntervalSet::Undefined)
                }
            } else {
                (None, InverseIntervalSet::Undefined)
            }
        }
        None => {
            if fit.slope != 0.0 && fit.slope.is_finite() {
                let xi = -fit.intercept / fit.slope;
                if xi.is_finite() {
                    (Some(xi), solve_inverse_quadratic(&inv_ctx, 0.0, xi, inv_ctx.n_inv))
                } else {
                    (None, InverseIntervalSet::Undefined)
                }
            } else {
                (None, InverseIntervalSet::Undefined)
            }
        }
    };

    let (standard_addition_concentration, standard_addition_ci) =
        if opts.standard_addition { (x_intercept.map(|xi| -xi), Some(x_intercept_ci.negate())) } else { (None, None) };

    let extend_x = if opts.extend_line_to_x_intercept { x_intercept } else { None };
    let bands = if opts.compute_bands {
        build_linear_bands(
            &fit,
            resolve_linear_grid_bounds(
                fit.series.xs.iter().copied(),
                opts.x_range_filter.unwrap_or_default(),
                opts.plot_x_range.unwrap_or_default(),
                extend_x,
            )?,
            t_crit,
            is_constrained,
            opts.band_grid_points,
        )?
    } else {
        Vec::new()
    };

    let interpolated_x_from_y = interpolate_x_list(&opts.unknown_y_values, &inv_ctx);
    let interpolated_y_from_x = interpolate_y_list(&opts.unknown_x_values, &inv_ctx);

    Ok(SimpleLinearResult {
        n: fit.n,
        n_excluded_by_range,
        df_residual: fit.df_res,
        force_through_origin: fixed_point == Some((0.0, 0.0)),
        fixed_point,
        slope: fit.slope,
        intercept: fit.intercept,
        se_slope: fit.se_slope,
        se_intercept: fit.se_intercept,
        ci_slope,
        ci_intercept,
        r_squared,
        r,
        sy_x: fit.sy_x,
        rss: fit.rss,
        ss_total: fit.s_yy,
        f_stat,
        p_value,
        x_intercept,
        x_intercept_ci,
        standard_addition_concentration,
        standard_addition_ci,
        one_over_slope: if fit.slope != 0.0 { Some(1.0 / fit.slope) } else { None },
        runs_test: runs,
        lack_of_fit,
        bands,
        interpolated_x_from_y,
        interpolated_y_from_x,
        residuals: fit.residuals,
    })
}

/// Classical linear inverse calibration (`X` from observed `Y`) separating the mean-response
/// inverse confidence interval (`1/m = 0`) from the calibration / inverse prediction interval for
/// the mean of `unknown_replicates` (`m >= 1`) new observations (Fieller 1954; Draper & Smith 1998;
/// Seber & Lee 2003, §6.1.3; NIST/SEMATECH §4.5.1.1).
///
/// Exact quadratic inequality solutions are reported in [`InverseCalibrationResult::mean_response_set`]
/// and [`InverseCalibrationResult::calibration_set`], preserving [`InverseIntervalSet::Bounded`],
/// [`InverseIntervalSet::HalfLine`] (`g == 1`), [`InverseIntervalSet::TwoRays`] (`g > 1, D' > 0`),
/// and [`InverseIntervalSet::AllReals`] (`g > 1, D' <= 0`).
///
/// # Errors
/// Returns [`FitError::InvalidParameter`] if `unknown_replicates == 0` or predictor `X` is degenerate,
/// or [`FitError::InsufficientData`] if too few observations are supplied.
pub fn interpolate_x_from_y(
    points: &[DataPoint],
    force_through_origin: bool,
    confidence_level: ConfidenceLevel,
    unknown_ys: &[f64],
    unknown_replicates: usize,
) -> Result<Vec<InverseCalibrationResult>, FitError> {
    if unknown_replicates == 0 {
        return Err(FitError::InvalidParameter { name: "unknown_replicates", reason: String::from("must be at least 1") });
    }
    let fit = fit_ols_core(points, force_through_origin.then_some((0.0, 0.0)))?;
    let t_crit = student_t_two_sided_isf(confidence_level.alpha(), fit.df_res as f64)?;
    let ctx = InverseQuadraticContext::from_fit(&fit, t_crit, force_through_origin);
    let inv_m = 1.0 / (unknown_replicates as f64);
    let k_mean = ctx.n_inv;
    let k_cal = ctx.n_inv + inv_m;

    let mut out = Vec::with_capacity(unknown_ys.len());
    for &y0 in unknown_ys {
        let (x_hat, mean_set, cal_set) = if !y0.is_finite() || ctx.slope == 0.0 || !ctx.slope.is_finite() {
            (f64::NAN, InverseIntervalSet::Undefined, InverseIntervalSet::Undefined)
        } else {
            let x_hat = (y0 - ctx.intercept) / ctx.slope;
            if !x_hat.is_finite() {
                (f64::NAN, InverseIntervalSet::Undefined, InverseIntervalSet::Undefined)
            } else {
                let mean_set = solve_inverse_quadratic(&ctx, y0, x_hat, k_mean);
                let cal_set = solve_inverse_quadratic(&ctx, y0, x_hat, k_cal);
                (x_hat, mean_set, cal_set)
            }
        };
        out.push(InverseCalibrationResult {
            input_y: y0,
            estimate: x_hat,
            unknown_replicates,
            fieller_g: ctx.g,
            mean_response_ci: mean_set.to_ci_bounds(),
            mean_response_set: mean_set,
            calibration_pi: cal_set.to_ci_bounds(),
            calibration_set: cal_set,
        });
    }
    Ok(out)
}

/// Sufficient moments and closed-form estimates from simple OLS or fixed-point linear regression.
struct LinearMoments {
    slope: f64,
    intercept: f64,
    se_slope_factor: f64,
    se_intercept_factor: f64,
    s_xx: f64,
    s_yy: f64,
    s_xy: f64,
    x_mean: f64,
}

fn fit_with_intercept(xs: &[f64], ys: &[f64], ns: &[f64], n_total: usize, ss_within: f64) -> Result<LinearMoments, FitError> {
    let nf = n_total as f64;
    let mut sum_x = NeumaierSum::new();
    let mut sum_y = NeumaierSum::new();
    for ((&x, &y), &w) in xs.iter().zip(ys.iter()).zip(ns.iter()) {
        sum_x.add(w * x);
        sum_y.add(w * y);
    }
    let x_mean = sum_x.total() / nf;
    let y_mean = sum_y.total() / nf;

    let mut dx_acc = NeumaierSum::new();
    let mut dy_acc = NeumaierSum::new();
    let mut sxx_acc = NeumaierSum::new();
    let mut syy_acc = NeumaierSum::new();
    let mut xy_acc = NeumaierSum::new();
    for ((&x, &y), &w) in xs.iter().zip(ys.iter()).zip(ns.iter()) {
        let dx = x - x_mean;
        let dy = y - y_mean;
        dx_acc.add(w * dx);
        dy_acc.add(w * dy);
        sxx_acc.add(w * dx * dx);
        syy_acc.add(w * dy * dy);
        let p = w * dx * dy;
        xy_acc.add(p);
        xy_acc.add((w * dx).mul_add(dy, -p));
    }
    let dx_tot = dx_acc.total();
    let dy_tot = dy_acc.total();
    let s_xx = (sxx_acc.total() - (dx_tot * dx_tot) / nf).max(0.0);
    if s_xx <= 0.0 || !s_xx.is_finite() {
        return Err(FitError::InvalidParameter { name: "x", reason: String::from("predictor X has zero variance") });
    }
    let s_yy = (syy_acc.total() - (dy_tot * dy_tot) / nf).max(0.0) + ss_within;
    let s_xy = xy_acc.total() - (dx_tot * dy_tot) / nf;
    let slope = s_xy / s_xx;
    let intercept = y_mean - slope * x_mean;
    let se_slope_factor = (1.0 / s_xx).sqrt();
    let se_intercept_factor = (1.0 / nf + (x_mean * x_mean) / s_xx).sqrt();
    if ![s_yy, s_xy, slope, intercept, se_slope_factor, se_intercept_factor].into_iter().all(f64::is_finite) {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("linear regression moments overflowed f64 range") });
    }
    Ok(LinearMoments { slope, intercept, se_slope_factor, se_intercept_factor, s_xx, s_yy, s_xy, x_mean })
}

fn fit_through_fixed_point(xs: &[f64], ys: &[f64], ns: &[f64], ss_within: f64, x0: f64, y0: f64) -> Result<LinearMoments, FitError> {
    let mut s_xx_acc = NeumaierSum::new();
    let mut s_yy_acc = NeumaierSum::new();
    let mut s_xy_acc = NeumaierSum::new();
    for ((&x, &y), &w) in xs.iter().zip(ys.iter()).zip(ns.iter()) {
        if !x.is_finite() || !y.is_finite() {
            return Err(FitError::InvalidParameter { name: "xy", reason: String::from("non-finite value") });
        }
        let u = x - x0;
        let v = y - y0;
        s_xx_acc.add(w * u * u);
        s_yy_acc.add(w * v * v);
        let p = w * u * v;
        s_xy_acc.add(p);
        s_xy_acc.add((w * u).mul_add(v, -p));
    }
    let s_xx = s_xx_acc.total();
    let s_yy = s_yy_acc.total() + ss_within;
    let s_xy = s_xy_acc.total();
    if s_xx <= 0.0 || !s_xx.is_finite() {
        return Err(FitError::InvalidParameter { name: "x", reason: String::from("sum of (X - X0)^2 must be positive for fixed-point regression") });
    }
    let slope = s_xy / s_xx;
    let intercept = y0 - slope * x0;
    let se_slope_factor = (1.0 / s_xx).sqrt();
    let se_intercept_factor = x0.abs() * se_slope_factor;
    if ![s_yy, s_xy, slope, intercept, se_slope_factor, se_intercept_factor].into_iter().all(f64::is_finite) {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("fixed-point linear regression moments overflowed f64 range") });
    }
    Ok(LinearMoments { slope, intercept, se_slope_factor, se_intercept_factor, s_xx, s_yy, s_xy, x_mean: x0 })
}

pub(crate) fn linear_grid((x_min, x_max): (f64, f64), grid_points: usize) -> impl ExactSizeIterator<Item = f64> {
    let count = grid_points.max(2);
    let span = x_max - x_min;
    (0..count).map(move |i| {
        let frac = (i as f64) / ((count - 1) as f64);
        if i == count - 1 { x_max } else { (x_min + frac * span).clamp_or_lo(x_min, x_max) }
    })
}

/// Pointwise confidence band `yhat +/- t s sqrt(h)` and prediction band
/// `yhat +/- t s sqrt(1 + h)`, with `h = 1/n + (x - xbar)^2 / S_xx` (or `x^2 / S_xx` through the
/// origin) (Draper & Smith 1998). Not simultaneous (Working–Hotelling) bands.
fn build_linear_bands(
    fit: &OlsFitCore,
    bounds: (f64, f64),
    t_crit: f64,
    origin: bool,
    grid_points: usize,
) -> Result<Vec<CurveSamplePoint>, FitError> {
    let n_inv = if origin { 0.0 } else { 1.0 / (fit.n as f64) };
    let grid = linear_grid(bounds, grid_points);
    let mut out = Vec::with_capacity(grid.len());
    for x in grid {
        let y = fit.intercept + fit.slope * x;
        let dx = x - fit.x_mean;
        let h = n_inv + (dx * dx) / fit.s_xx;
        let ci_half = t_crit * fit.sy_x * h.sqrt();
        let pi_half = t_crit * fit.sy_x * (1.0 + h).sqrt();
        let [ci_lower, ci_upper, pred_lower, pred_upper] = [y - ci_half, y + ci_half, y - pi_half, y + pi_half];
        if [y, ci_lower, ci_upper, pred_lower, pred_upper].into_iter().any(|v| !v.is_finite()) {
            return Err(FitError::InvalidParameter {
                name: "plot_x_range",
                reason: "plot range produced a non-finite estimate or band endpoint".to_owned(),
            });
        }
        out.push(CurveSamplePoint {
            x,
            y,
            ci_lower: Some(ci_lower),
            ci_upper: Some(ci_upper),
            pred_lower: Some(pred_lower),
            pred_upper: Some(pred_upper),
        });
    }
    Ok(out)
}

/// Tolerance around Fieller `g = 1` so exact algebraic `g == 1` inputs distorted by a few
/// ULPs during `t_crit` / OLS rounding hit the degenerate linear-inequality half-line branch.
const FIELLER_G_UNITY_EPS: f64 = 1e-13;

struct InverseQuadraticContext {
    slope: f64,
    intercept: f64,
    sy_x: f64,
    t_crit: f64,
    n_inv: f64,
    x_center: f64,
    s_xx: f64,
    sqrt_sxx: f64,
    g: f64,
}

impl InverseQuadraticContext {
    fn from_fit(fit: &OlsFitCore, t_crit: f64, origin: bool) -> Self {
        let sqrt_sxx = if fit.s_xx > 0.0 && fit.s_xx.is_finite() { fit.s_xx.sqrt() } else { 0.0 };
        let g = if fit.slope != 0.0 && fit.slope.is_finite() && sqrt_sxx > 0.0 && fit.sy_x.is_finite() && t_crit.is_finite() {
            let ratio = (t_crit * fit.sy_x) / (fit.slope.abs() * sqrt_sxx);
            ratio * ratio
        } else {
            f64::INFINITY
        };
        Self {
            slope: fit.slope,
            intercept: fit.intercept,
            sy_x: fit.sy_x,
            t_crit,
            n_inv: if origin { 0.0 } else { 1.0 / (fit.n as f64) },
            x_center: fit.x_mean,
            s_xx: fit.s_xx,
            sqrt_sxx,
            g,
        }
    }
}

/// Solve `(y0 - (a + b x))^2 <= t^2 s^2 (k0 + (x - x_c)^2 / S_xx)` over all regimes of `g`
/// (Fieller 1954; Draper & Smith 1998, Ch. 3; Seber & Lee 2003, §6.1.3).
fn solve_inverse_quadratic(ctx: &InverseQuadraticContext, y0: f64, x_hat: f64, k0: f64) -> InverseIntervalSet {
    if !y0.is_finite()
        || !x_hat.is_finite()
        || ctx.slope == 0.0
        || !ctx.slope.is_finite()
        || ctx.s_xx <= 0.0
        || !ctx.sy_x.is_finite()
        || !ctx.t_crit.is_finite()
        || ctx.t_crit < 0.0
    {
        return InverseIntervalSet::Undefined;
    }
    if ctx.sy_x == 0.0 || ctx.t_crit == 0.0 {
        return InverseIntervalSet::Bounded { lower: x_hat, upper: x_hat };
    }
    if !ctx.g.is_finite() {
        return InverseIntervalSet::Undefined;
    }

    let y_at_center = ctx.intercept + ctx.slope * ctx.x_center;
    let d = if y_at_center.is_finite() { (y0 - y_at_center) / ctx.slope } else { x_hat - ctx.x_center };
    if !d.is_finite() {
        return InverseIntervalSet::Undefined;
    }

    if (1.0 - ctx.g).abs() <= FIELLER_G_UNITY_EPS {
        solve_inverse_g_eq_1(ctx, x_hat, d, k0)
    } else if ctx.g < 1.0 {
        solve_inverse_g_lt_1(ctx, d, k0)
    } else {
        solve_inverse_g_gt_1(ctx, d, k0)
    }
}

fn solve_inverse_g_lt_1(ctx: &InverseQuadraticContext, d: f64, k0: f64) -> InverseIntervalSet {
    let one_minus_g = 1.0 - ctx.g;
    let x_mid = ctx.x_center + d / one_minus_g;
    let rad = (one_minus_g * k0).max(0.0).sqrt().hypot(d / ctx.sqrt_sxx);
    let half = ctx.t_crit * ctx.sy_x * rad / (ctx.slope.abs() * one_minus_g);
    let lo = x_mid - half;
    let hi = x_mid + half;
    if lo.is_finite() && hi.is_finite() {
        InverseIntervalSet::Bounded { lower: lo.min(hi), upper: lo.max(hi) }
    } else {
        InverseIntervalSet::Undefined
    }
}

fn solve_inverse_g_eq_1(ctx: &InverseQuadraticContext, x_hat: f64, d: f64, k0: f64) -> InverseIntervalSet {
    // At g == 1 the quadratic term (1 - g) delta^2 drops out: 2 d delta >= d^2 - S_xx k0.
    let zero_tol = 64.0 * f64::EPSILON * (ctx.x_center.abs() + x_hat.abs());
    if d == 0.0 || d.abs() <= zero_tol {
        return InverseIntervalSet::AllReals;
    }
    let bound = ctx.x_center + 0.5 * (d - (ctx.s_xx * k0) / d);
    if !bound.is_finite() {
        return InverseIntervalSet::Undefined;
    }
    if d > 0.0 {
        InverseIntervalSet::HalfLine { lower: Some(bound), upper: None }
    } else {
        InverseIntervalSet::HalfLine { lower: None, upper: Some(bound) }
    }
}

fn solve_inverse_g_gt_1(ctx: &InverseQuadraticContext, d: f64, k0: f64) -> InverseIntervalSet {
    let g_minus_1 = ctx.g - 1.0;
    let abs_d = d.abs();
    let t1 = abs_d / ctx.sqrt_sxx;
    let t2 = (g_minus_1 * k0).max(0.0).sqrt();
    if t1 <= t2 {
        return InverseIntervalSet::AllReals;
    }

    let scale_gsxx = (ctx.t_crit * ctx.sy_x) / ctx.slope.abs();
    let s_root = scale_gsxx * (t1 - t2).sqrt() * (t1 + t2).sqrt();
    let sum_denom = abs_d + s_root;
    if sum_denom <= 0.0 || !sum_denom.is_finite() {
        return InverseIntervalSet::Undefined;
    }

    // Solve (g - 1) delta^2 + 2 d delta + (g S_xx k0 - d^2) >= 0 with cancellation-free Vieta root.
    let far_root = if d >= 0.0 { -sum_denom / g_minus_1 } else { sum_denom / g_minus_1 };
    let r2 = ctx.g * ctx.s_xx * k0;
    let near_root = if abs_d < 1e150 && r2.is_finite() {
        let c_quad = r2 - d * d;
        if d >= 0.0 { -c_quad / sum_denom } else { c_quad / sum_denom }
    } else {
        let q = r2.sqrt();
        let fac = (q - abs_d) * ((q + abs_d) / sum_denom);
        if d >= 0.0 { -fac } else { fac }
    };

    let delta_lo = far_root.min(near_root);
    let delta_hi = far_root.max(near_root);
    let left_upper = ctx.x_center + delta_lo;
    let right_lower = ctx.x_center + delta_hi;
    if left_upper.is_finite() && right_lower.is_finite() {
        InverseIntervalSet::TwoRays { left_upper, right_lower }
    } else {
        InverseIntervalSet::Undefined
    }
}

/// Inverse estimation of `X` from `Y`: populates both the Fieller (1954) mean-response inverse
/// confidence interval (`ci_lower..ci_upper`, `1/m = 0`) and the single-observation (`m = 1`)
/// classical calibration / inverse prediction interval (`pred_lower..pred_upper`, Seber & Lee 2003,
/// §6.1.3) when bounded (`g < 1`).
fn interpolate_x_list(unknown_ys: &[f64], ctx: &InverseQuadraticContext) -> Vec<LinearInterpolation> {
    let mut out = Vec::with_capacity(unknown_ys.len());
    let k_mean = ctx.n_inv;
    let k_cal = ctx.n_inv + 1.0;

    for &y0 in unknown_ys {
        let x_hat = if y0.is_finite() && ctx.slope != 0.0 && ctx.slope.is_finite() { (y0 - ctx.intercept) / ctx.slope } else { f64::NAN };
        if !x_hat.is_finite() {
            out.push(LinearInterpolation {
                input_value: y0,
                estimate: f64::NAN,
                ci_lower: CiBound::Open,
                ci_upper: CiBound::Open,
                pred_lower: None,
                pred_upper: None,
            });
            continue;
        }
        let mean_set = solve_inverse_quadratic(ctx, y0, x_hat, k_mean);
        let cal_set = solve_inverse_quadratic(ctx, y0, x_hat, k_cal);
        let (ci_lower, ci_upper) = mean_set.to_ci_bounds();
        let (pred_lower, pred_upper) = match cal_set.finite_bounds() {
            Some((lo, hi)) => (Some(lo), Some(hi)),
            None => (None, None),
        };
        out.push(LinearInterpolation { input_value: y0, estimate: x_hat, ci_lower, ci_upper, pred_lower, pred_upper });
    }
    out
}

/// Predicted `Y` at each `X` with mean-response confidence and single-observation prediction
/// intervals (Draper & Smith 1998).
fn interpolate_y_list(unknown_xs: &[f64], ctx: &InverseQuadraticContext) -> Vec<LinearInterpolation> {
    let mut out = Vec::with_capacity(unknown_xs.len());
    for &x0 in unknown_xs {
        let y_hat = if x0.is_finite() { ctx.intercept + ctx.slope * x0 } else { f64::NAN };
        if !y_hat.is_finite() || !ctx.sy_x.is_finite() || !ctx.t_crit.is_finite() || ctx.s_xx <= 0.0 {
            out.push(LinearInterpolation {
                input_value: x0,
                estimate: f64::NAN,
                ci_lower: CiBound::Open,
                ci_upper: CiBound::Open,
                pred_lower: None,
                pred_upper: None,
            });
            continue;
        }
        let dx = x0 - ctx.x_center;
        let h = ctx.n_inv + (dx * dx) / ctx.s_xx;
        let ci_half = ctx.t_crit * ctx.sy_x * h.sqrt();
        let pi_half = ctx.t_crit * ctx.sy_x * (1.0 + h).sqrt();
        let (ci_lo, ci_hi) = (y_hat - ci_half, y_hat + ci_half);
        let (ci_lower, ci_upper) =
            if ci_lo.is_finite() && ci_hi.is_finite() { (CiBound::Finite(ci_lo), CiBound::Finite(ci_hi)) } else { (CiBound::Open, CiBound::Open) };
        let (pi_lo, pi_hi) = (y_hat - pi_half, y_hat + pi_half);
        let (pred_lower, pred_upper) = if pi_lo.is_finite() && pi_hi.is_finite() { (Some(pi_lo), Some(pi_hi)) } else { (None, None) };
        out.push(LinearInterpolation { input_value: x0, estimate: y_hat, ci_lower, ci_upper, pred_lower, pred_upper });
    }
    out
}

/// Compare slopes and intercepts (elevations) across `k >= 2` linear regression datasets via ANCOVA.
///
/// Follows the comparison of simple regression lines in Zar (2010): slopes are tested with
/// `F = ((SS_common - SS_separate) / (k - 1)) / (SS_separate / (N - 2k))`, where `SS_common` uses
/// the pooled within-group slope; if slopes are treated as equal, elevations are tested with
/// `F = ((SS_total - SS_common) / (k - 1)) / (SS_common / (N - k - 1))`, where `SS_total` is
/// the residual SS of one line fitted to all points. Through the origin only the slope test is
/// reported (`df = (k - 1, N - k)`). Significance flags use a fixed `0.05`.
///
/// # Errors
/// Returns [`FitError::InsufficientData`] if fewer than 2 datasets or too few points exist.
pub fn compare_linear_lines(datasets: &[&[DataPoint]], force_through_origin: bool) -> Result<LinearComparisonResult, FitError> {
    compare_linear_lines_at_alpha(datasets, force_through_origin, 0.05)
}

/// Compare slopes and intercepts of `k >= 2` linear regression datasets via ANCOVA at significance
/// level `alpha` (Zar 2010, Ch. 18; Motulsky & Christopoulos 2004, Ch. 18).
///
/// Always computes the equal-intercepts ANCOVA test when `!force_through_origin` (even when
/// `p_slopes < alpha`), so callers can report both tests alongside a parallel-lines caution.
///
/// # Errors
/// Returns [`FitError::InsufficientData`] if fewer than 2 datasets or too few points exist,
/// or [`FitError::InvalidParameter`] if `alpha` is outside `(0, 1)` or moments are degenerate.
pub fn compare_linear_lines_at_alpha(datasets: &[&[DataPoint]], force_through_origin: bool, alpha: f64) -> Result<LinearComparisonResult, FitError> {
    if !alpha.is_finite() || alpha <= 0.0 || alpha >= 1.0 {
        return Err(FitError::InvalidParameter { name: "alpha", reason: format!("alpha must lie in (0, 1), got {alpha}") });
    }
    let k = datasets.len();
    if k < 2 {
        return Err(FitError::InsufficientData { required: 2, actual: k });
    }
    let min_per = if force_through_origin { 2 } else { 3 };
    let mut ss_unpooled_acc = NeumaierSum::new();
    let mut n_total = 0_usize;
    let mut ss_within_total = 0.0_f64;
    let mut s_xx_pool = 0.0_f64;
    let mut s_xy_pool = 0.0_f64;
    let mut s_yy_pool = 0.0_f64;
    let mut all_xs = Vec::new();
    let mut all_ys = Vec::new();
    let mut all_ns = Vec::new();
    let mut group_series = Vec::with_capacity(k);

    for &ds in datasets {
        let series = extract_linear_series(ds)?;
        if series.n_total < min_per {
            return Err(FitError::InsufficientData { required: min_per, actual: series.n_total });
        }
        let LinearMoments { slope, intercept, s_xx, s_yy, s_xy, x_mean, .. } = if force_through_origin {
            fit_through_fixed_point(&series.xs, &series.ys, &series.ns, series.ss_within, 0.0, 0.0)?
        } else {
            fit_with_intercept(&series.xs, &series.ys, &series.ns, series.n_total, series.ss_within)?
        };
        let mut rss_j_acc = NeumaierSum::new();
        for ((&x, &y), &w) in series.xs.iter().zip(series.ys.iter()).zip(series.ns.iter()) {
            let r = y - (intercept + slope * x);
            rss_j_acc.add(w * r * r);
        }
        rss_j_acc.add(series.ss_within);
        ss_unpooled_acc.add(rss_j_acc.total().max(0.0));
        n_total = n_total
            .checked_add(series.n_total)
            .ok_or_else(|| FitError::InvalidParameter { name: "n", reason: String::from("total observation count overflowed usize") })?;
        ss_within_total += series.ss_within;
        s_xx_pool += s_xx;
        s_xy_pool += s_xy;
        s_yy_pool += s_yy;
        let y_mean = if force_through_origin {
            0.0
        } else {
            let mut sum_y = NeumaierSum::new();
            for (&y, &w) in series.ys.iter().zip(series.ns.iter()) {
                sum_y.add(w * y);
            }
            sum_y.total() / (series.n_total as f64)
        };
        all_xs.extend_from_slice(&series.xs);
        all_ys.extend_from_slice(&series.ys);
        all_ns.extend_from_slice(&series.ns);
        group_series.push((series, x_mean, y_mean));
    }

    if !s_xx_pool.is_finite() || s_xx_pool <= 0.0 || !s_xy_pool.is_finite() || !s_yy_pool.is_finite() {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("pooled linear moments are degenerate or overflowed") });
    }
    let pooled_slope = s_xy_pool / s_xx_pool;
    if !pooled_slope.is_finite() {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("pooled slope overflowed f64 range") });
    }
    // Compute SS_common directly from squared residuals around the pooled slope to avoid
    // catastrophic cancellation in `s_yy_pool - pooled_slope^2 * s_xx_pool` (`AUD-03-22`).
    let mut ss_common_acc = NeumaierSum::new();
    for (series, x_bar, y_bar) in &group_series {
        for ((&x, &y), &w) in series.xs.iter().zip(series.ys.iter()).zip(series.ns.iter()) {
            let r = if force_through_origin { y - pooled_slope * x } else { (y - *y_bar) - pooled_slope * (x - *x_bar) };
            ss_common_acc.add(w * r * r);
        }
        ss_common_acc.add(series.ss_within);
    }
    let ss_unpooled = ss_unpooled_acc.total().max(0.0);
    let ss_common = ss_common_acc.total().max(0.0);
    if !ss_unpooled.is_finite() || !ss_common.is_finite() {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("ANCOVA sums of squares overflowed f64 range") });
    }

    let df_num_s = k - 1;
    let df_den_s = if force_through_origin { n_total - k } else { n_total - 2 * k };
    if df_den_s == 0 {
        return Err(FitError::InsufficientData { required: n_total + 1, actual: n_total });
    }
    let ss_diff_s = (ss_common - ss_unpooled).max(0.0);
    // Treat sub-ULP^2 rounding noise on exact noiseless parallel lines as zero slope difference.
    let zero_tol_s = 1e-26 * s_yy_pool;
    let effective_diff_s = if ss_unpooled <= zero_tol_s && ss_diff_s <= zero_tol_s { 0.0 } else { ss_diff_s };
    let ms_den_s = ss_unpooled / (df_den_s as f64);
    let ms_num_s = effective_diff_s / (df_num_s as f64);
    let f_slopes = if ms_den_s > 0.0 {
        ms_num_s / ms_den_s
    } else if ms_num_s > 0.0 {
        f64::INFINITY
    } else {
        0.0
    };
    let p_slopes = if f_slopes.is_infinite() { 0.0 } else { f_sf(f_slopes, df_num_s as f64, df_den_s as f64)? };
    let slopes_diff = p_slopes < alpha;

    if force_through_origin {
        return Ok(LinearComparisonResult {
            dataset_count: k,
            f_slopes,
            df_slopes: (df_num_s, df_den_s),
            p_slopes,
            slopes_significantly_different: slopes_diff,
            pooled_slope,
            f_intercepts: None,
            df_intercepts: None,
            p_intercepts: None,
            intercepts_significantly_different: None,
        });
    }

    let LinearMoments { slope: all_slope, intercept: all_int, .. } = fit_with_intercept(&all_xs, &all_ys, &all_ns, n_total, ss_within_total)?;
    let mut ss_total_acc = NeumaierSum::new();
    for ((&x, &y), &w) in all_xs.iter().zip(all_ys.iter()).zip(all_ns.iter()) {
        let r = y - (all_int + all_slope * x);
        ss_total_acc.add(w * r * r);
    }
    ss_total_acc.add(ss_within_total);
    let ss_total_line = ss_total_acc.total().max(0.0);
    let df_den_i = n_total - k - 1;
    let ms_den_i = ss_common / (df_den_i as f64);
    let ss_diff_i = (ss_total_line - ss_common).max(0.0);
    let zero_tol_i = 1e-26 * ss_total_line.max(s_yy_pool);
    let effective_diff_i = if ss_common <= zero_tol_i && ss_diff_i <= zero_tol_i { 0.0 } else { ss_diff_i };
    let ms_num_i = effective_diff_i / (df_num_s as f64);
    let f_int = if ms_den_i > 0.0 {
        ms_num_i / ms_den_i
    } else if ms_num_i > 0.0 {
        f64::INFINITY
    } else {
        0.0
    };
    let p_int = if f_int.is_infinite() { 0.0 } else { f_sf(f_int, df_num_s as f64, df_den_i as f64)? };

    Ok(LinearComparisonResult {
        dataset_count: k,
        f_slopes,
        df_slopes: (df_num_s, df_den_s),
        p_slopes,
        slopes_significantly_different: slopes_diff,
        pooled_slope,
        f_intercepts: Some(f_int),
        df_intercepts: Some((df_num_s, df_den_i)),
        p_intercepts: Some(p_int),
        intercepts_significantly_different: Some(p_int < alpha),
    })
}

/// Compute within-method repeatability standard deviation from `m >= 1` duplicate measurement pairs
/// `(a_j, b_j)` using Dahlberg's formula:
/// `s_err = sqrt(sum_{j=1}^m (a_j - b_j)^2 / (2 m))`
/// (Dahlberg 1940; Linnet 1990; Bland & Altman 1996).
///
/// Suitable for supplying `sd_x` or `sd_y` to [`curvebook_doc::DemingErrorSpec::StandardDeviations`]
/// in Model II Deming regression.
///
/// # Errors
/// Returns [`FitError::EmptyInput`] when `pairs` is empty, or [`FitError::InvalidParameter`] when
/// any observation is non-finite or the pair difference overflows `f64`.
pub fn duplicate_pair_repeatability_sd(pairs: &[(f64, f64)]) -> Result<f64, FitError> {
    if pairs.is_empty() {
        return Err(FitError::EmptyInput);
    }
    let mut max_abs = 0.0_f64;
    for &(a, b) in pairs {
        if !a.is_finite() || !b.is_finite() {
            return Err(FitError::InvalidParameter { name: "pairs", reason: String::from("duplicate pair contains non-finite value") });
        }
        let d = (a - b).abs();
        if !d.is_finite() {
            return Err(FitError::InvalidParameter { name: "pairs", reason: String::from("duplicate pair difference overflowed f64 range") });
        }
        if d > max_abs {
            max_abs = d;
        }
    }
    if max_abs == 0.0 {
        return Ok(0.0);
    }
    let mut sum_sq = NeumaierSum::new();
    for &(a, b) in pairs {
        let scaled = (a - b) / max_abs;
        sum_sq.add(scaled * scaled);
    }
    let sd = max_abs * (sum_sq.total().max(0.0) / (2.0 * (pairs.len() as f64))).sqrt();
    if !sd.is_finite() {
        return Err(FitError::InvalidParameter { name: "pairs", reason: String::from("repeatability SD overflowed f64 range") });
    }
    Ok(sd)
}

/// Model II Deming regression for errors in both `X` and `Y` (`lambda = sigma_x^2 / sigma_y^2`,
/// where `lambda = 1.0` is Orthogonal / Major Axis regression), with Leave-One-Out jackknife SEs and CIs.
///
/// Unweighted Deming (1943) regression with jackknife standard errors and `t_{n-2}` intervals
/// as evaluated for method-comparison studies by Linnet (1993). Intervals are centred on the
/// full-sample estimates, not on the jackknife bias-corrected estimates. Weighted (constant-CV)
/// Deming regression is not implemented here.
///
/// # Errors
/// Returns [`FitError::InsufficientData`] if `points.len() < 3` or [`FitError::InvalidParameter`]
/// if `lambda <= 0` or `X`/`Y` covariance is degenerate.
pub fn deming_regression(points: &[DataPoint], opts: &DemingOptions) -> Result<DemingResult, FitError> {
    if points.is_empty() {
        return Err(FitError::EmptyInput);
    }
    if points.iter().any(|p| p.sd.is_some() || p.n.is_some()) {
        return Err(FitError::RequiresRawReplicates);
    }
    if points.len() < 3 {
        return Err(FitError::InsufficientData { required: 3, actual: points.len() });
    }
    if !opts.variance_ratio_lambda.is_finite() || opts.variance_ratio_lambda <= 0.0 {
        return Err(FitError::InvalidParameter { name: "variance_ratio_lambda", reason: String::from("lambda must be finite and > 0") });
    }

    let xs: Vec<f64> = points.iter().map(DataPoint::x0).collect();
    let ys: Vec<f64> = points.iter().map(|p| p.y).collect();
    if xs.iter().chain(ys.iter()).any(|v| !v.is_finite()) {
        return Err(FitError::InvalidParameter { name: "xy", reason: String::from("non-finite value") });
    }
    let n = points.len();
    let DemingMoments { slope, intercept, sy_x, x_mean: mx_mean, y_mean: my_mean, s_xx: s_xx_full, s_yy: s_yy_full, s_xy: s_xy_full } =
        fit_deming_core_with_moments(&xs, &ys, opts.variance_ratio_lambda)?;

    // Leave-One-Out Jackknife SEs for slope & intercept in O(n) via exact moment downdating
    // (falling back to direct recomputation on the <= 2 high-leverage points where downdating
    // would cancel >90% of S_xx or S_yy, preserving both O(n) scaling and full precision; AUD-03-38).
    let mut jack_slopes = Vec::with_capacity(n);
    let mut jack_ints = Vec::with_capacity(n);
    let mut sub_x = Vec::new();
    let mut sub_y = Vec::new();
    let mut jack_valid = true;
    let nf = n as f64;
    let nm1 = (n - 1) as f64;
    let factor = nf / nm1;
    for skip in 0..n {
        let dx = xs[skip] - mx_mean;
        let dy = ys[skip] - my_mean;
        let dxx = factor * dx * dx;
        let dyy = factor * dy * dy;
        let dxy = factor * dx * dy;
        let high_leverage = n <= 32 || dxx > 0.9 * s_xx_full || dyy > 0.9 * s_yy_full || !dxx.is_finite() || !dyy.is_finite();
        let res = if high_leverage {
            sub_x.clear();
            sub_y.clear();
            sub_x.reserve(n - 1);
            sub_y.reserve(n - 1);
            for i in 0..n {
                if i != skip {
                    sub_x.push(xs[i]);
                    sub_y.push(ys[i]);
                }
            }
            fit_deming_core(&sub_x, &sub_y, opts.variance_ratio_lambda).map(|(js, ji, _)| (js, ji))
        } else {
            let sub_mx = mx_mean - dx / nm1;
            let sub_my = my_mean - dy / nm1;
            let sub_sxx = (s_xx_full - dxx).max(0.0);
            let sub_syy = (s_yy_full - dyy).max(0.0);
            let sub_sxy = s_xy_full - dxy;
            deming_slope_and_intercept(sub_mx, sub_my, sub_sxx, sub_syy, sub_sxy, opts.variance_ratio_lambda)
        };
        if let Ok((js, ji)) = res {
            jack_slopes.push(js);
            jack_ints.push(ji);
        } else {
            jack_valid = false;
            break;
        }
    }

    let df = n - 2;
    let t_crit = student_t_two_sided_isf(opts.confidence_level.alpha(), df as f64)?;
    let (se_slope, se_intercept, ci_slope, ci_intercept) = if jack_valid {
        let se_s = jackknife_se(&jack_slopes);
        let se_i = jackknife_se(&jack_ints);
        (se_s, se_i, (slope - t_crit * se_s, slope + t_crit * se_s), (intercept - t_crit * se_i, intercept + t_crit * se_i))
    } else {
        (f64::NAN, f64::NAN, (f64::NAN, f64::NAN), (f64::NAN, f64::NAN))
    };

    let residuals = xs
        .iter()
        .zip(ys.iter())
        .map(|(&x, &y)| {
            let pred = intercept + slope * x;
            LinearResidual { x, y, predicted: pred, residual: y - pred }
        })
        .collect();

    Ok(DemingResult {
        n,
        df,
        lambda: opts.variance_ratio_lambda,
        slope,
        intercept,
        se_slope,
        se_intercept,
        ci_slope,
        ci_intercept,
        sy_x,
        x_intercept: if slope != 0.0 {
            let xi = -intercept / slope;
            xi.is_finite().then_some(xi)
        } else {
            None
        },
        residuals,
    })
}

fn deming_slope_and_intercept(mx: f64, my: f64, s_xx: f64, s_yy: f64, s_xy: f64, lambda: f64) -> Result<(f64, f64), FitError> {
    if !s_xx.is_finite() || !s_yy.is_finite() || !s_xy.is_finite() {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("centered covariance overflowed f64 range") });
    }
    let slope = if s_xy == 0.0 {
        let vertical_axis = if lambda <= 1.0 { lambda * s_yy >= s_xx } else { s_yy >= s_xx / lambda };
        if vertical_axis {
            return Err(FitError::InvalidParameter { name: "data", reason: String::from("zero X-Y covariance with vertical Deming axis") });
        }
        0.0
    } else if lambda <= 1.0 {
        let u = lambda * s_yy - s_xx;
        let disc = u.hypot(2.0 * lambda.sqrt() * s_xy);
        if u >= 0.0 { (u + disc) / (2.0 * lambda * s_xy) } else { (2.0 * s_xy) / (-u + disc) }
    } else {
        // Reformulate with inv_l = 1/lambda = sigma_y^2 / sigma_x^2 in (0, 1) to avoid lambda * s_yy overflow.
        let inv_l = 1.0 / lambda;
        let u = s_yy - inv_l * s_xx;
        let disc = u.hypot(2.0 * inv_l.sqrt() * s_xy);
        if u >= 0.0 { (u + disc) / (2.0 * s_xy) } else { (2.0 * inv_l * s_xy) / (-u + disc) }
    };
    if !slope.is_finite() {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("Deming slope is non-finite") });
    }
    let intercept = my - slope * mx;
    if !intercept.is_finite() {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("Deming intercept is non-finite") });
    }
    Ok((slope, intercept))
}

/// Closed-form Deming regression (`lambda = sigma_x^2 / sigma_y^2`) minimizing
/// `sum [(y_i - Yhat_i)^2 + (x_i - Xhat_i)^2 / lambda] = sum (y_i - (b0 + b1 x_i))^2 / (1 + lambda b1^2)`
/// (Deming 1943, Ch. 9; Linnet 1990, eq. 2; Linnet 1993):
/// `b1 = ((lambda S_yy - S_xx) + sqrt((lambda S_yy - S_xx)^2 + 4 lambda S_xy^2)) / (2 lambda S_xy)`,
/// evaluated in overflow-safe cancellation-free form for both `lambda <= 1` and `lambda > 1` (via `1/lambda`).
///
/// As `lambda -> 0+` (`X` noiseless), `b1 -> S_xy / S_xx` (OLS of `Y` on `X`);
/// as `lambda -> +inf` (`Y` noiseless), `b1 -> S_yy / S_xy` (OLS of `X` on `Y`, inverted).
/// Residual SD `sy_x = sqrt(sum (y_i - yhat_i)^2 / ((1 + lambda b1^2) (n - 2)))` estimates `sigma_y`
/// and satisfies the swap identity `sy_x' = sqrt(lambda) sy_x` under `(x, y, lambda) <-> (y, x, 1/lambda)`.
/// Sufficient moments and closed-form estimates from Model II Deming regression.
struct DemingMoments {
    slope: f64,
    intercept: f64,
    sy_x: f64,
    x_mean: f64,
    y_mean: f64,
    s_xx: f64,
    s_yy: f64,
    s_xy: f64,
}

fn fit_deming_core(xs: &[f64], ys: &[f64], lambda: f64) -> Result<(f64, f64, f64), FitError> {
    let m = fit_deming_core_with_moments(xs, ys, lambda)?;
    Ok((m.slope, m.intercept, m.sy_x))
}

fn fit_deming_core_with_moments(xs: &[f64], ys: &[f64], lambda: f64) -> Result<DemingMoments, FitError> {
    let mx = SummaryMoments::from_slice(xs)?;
    let my = SummaryMoments::from_slice(ys)?;
    let mut dx_acc = NeumaierSum::new();
    let mut dy_acc = NeumaierSum::new();
    let mut xy_acc = NeumaierSum::new();
    for (&x, &y) in xs.iter().zip(ys.iter()) {
        let dx = x - mx.mean;
        let dy = y - my.mean;
        dx_acc.add(dx);
        dy_acc.add(dy);
        let p = dx * dy;
        xy_acc.add(p);
        xy_acc.add(dx.mul_add(dy, -p));
    }
    let s_xx = mx.css;
    let s_yy = my.css;
    let s_xy = xy_acc.total() - (dx_acc.total() * dy_acc.total()) / (xs.len() as f64);
    let (slope, intercept) = deming_slope_and_intercept(mx.mean, my.mean, s_xx, s_yy, s_xy, lambda)?;

    let sy_x = if xs.len() > 2 {
        let scale = 1.0_f64.hypot(lambda.sqrt() * slope.abs());
        let mut d_ss = NeumaierSum::new();
        for (&x, &y) in xs.iter().zip(ys.iter()) {
            let r = (y - (intercept + slope * x)) / scale;
            d_ss.add(r * r);
        }
        (d_ss.total().max(0.0) / ((xs.len() - 2) as f64)).sqrt()
    } else {
        0.0
    };
    if !sy_x.is_finite() {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("Deming residual SD overflowed f64 range") });
    }
    Ok(DemingMoments { slope, intercept, sy_x, x_mean: mx.mean, y_mean: my.mean, s_xx, s_yy, s_xy })
}

/// Leave-one-out jackknife standard error `sqrt((n - 1)/n * sum (theta_(i) - theta_bar)^2)`
/// (Efron & Tibshirani 1993), equal to the SE of the mean of jackknife pseudo-values.
fn jackknife_se(vals: &[f64]) -> f64 {
    let n = vals.len();
    if n < 2 {
        return 0.0;
    }
    let Ok(m) = SummaryMoments::from_slice(vals) else {
        return f64::NAN;
    };
    let factor = ((n - 1) as f64) / (n as f64);
    (factor * m.css).sqrt()
}

#[cfg(test)]
mod tests {
    use curvebook_doc::CiBound;

    use super::{InverseIntervalSet, InverseQuadraticContext, fit_deming_core, solve_inverse_quadratic};

    #[test]
    fn solve_inverse_quadratic_exact_g_eq_1_and_extreme_regimes() {
        // Exact g = 1.0 rational unit test: a = 0, b = 1, x_c = 0, S_xx = 16, k0 in {0.25, 1.25}, t*s = 4 => g = 16 / 16 = 1.0.
        let ctx = InverseQuadraticContext {
            slope: 1.0,
            intercept: 0.0,
            sy_x: 2.0,
            t_crit: 2.0,
            n_inv: 0.25,
            x_center: 0.0,
            s_xx: 16.0,
            sqrt_sxx: 4.0,
            g: 1.0,
        };
        // d = 5, k_mean = 0.25 -> [0.5*(5 - 4/5), +inf) = [2.1, +inf)
        let s_pos_mean = solve_inverse_quadratic(&ctx, 5.0, 5.0, 0.25);
        assert_eq!(s_pos_mean, InverseIntervalSet::HalfLine { lower: Some(2.1), upper: None });
        assert_eq!(s_pos_mean.to_ci_bounds(), (CiBound::Finite(2.1), CiBound::Open));
        assert!(s_pos_mean.contains(2.1) && s_pos_mean.contains(1e6) && !s_pos_mean.contains(2.0));

        // d = 5, k_cal (m=1) = 1.25 -> [0.5*(5 - 20/5), +inf) = [0.5, +inf)
        let s_pos_cal = solve_inverse_quadratic(&ctx, 5.0, 5.0, 1.25);
        assert_eq!(s_pos_cal, InverseIntervalSet::HalfLine { lower: Some(0.5), upper: None });

        // d = -5, k_cal (m=1) = 1.25 -> (-inf, -0.5]
        let s_neg_cal = solve_inverse_quadratic(&ctx, -5.0, -5.0, 1.25);
        assert_eq!(s_neg_cal, InverseIntervalSet::HalfLine { lower: None, upper: Some(-0.5) });
        assert_eq!(s_neg_cal.to_ci_bounds(), (CiBound::Open, CiBound::Finite(-0.5)));
        assert!(s_neg_cal.contains(-0.5) && s_neg_cal.contains(-1e6) && !s_neg_cal.contains(0.0));

        // d = 0 => AllReals
        assert_eq!(solve_inverse_quadratic(&ctx, 0.0, 0.0, 1.25), InverseIntervalSet::AllReals);

        // Subtle g > 1 regime where (g - 1) S_xx k0 < d^2 < g S_xx k0: both rays sit on the negative side when d > 0!
        // Choose b = 1, a = 0, x_c = 0, S_xx = 16, t*s = 8 => g = 64 / 16 = 4.0, k0 = 1.0:
        // (g - 1)*16*1 = 48, g*16*1 = 64 => pick d = 7.5 (d^2 = 56.25 in (48, 64))!
        // Quadratic: 3 x^2 + 15 x + (64 - 56.25) = 3 x^2 + 15 x + 7.75 >= 0, roots (-15 +- sqrt(225 - 93))/6 = (-15 +- sqrt(132))/6 < 0!
        let ctx_gt = InverseQuadraticContext {
            slope: 1.0,
            intercept: 0.0,
            sy_x: 4.0,
            t_crit: 2.0,
            n_inv: 0.0,
            x_center: 0.0,
            s_xx: 16.0,
            sqrt_sxx: 4.0,
            g: 4.0,
        };
        let two_neg_rays = solve_inverse_quadratic(&ctx_gt, 7.5, 7.5, 1.0);
        let InverseIntervalSet::TwoRays { left_upper, right_lower } = two_neg_rays else {
            panic!("expected TwoRays, got {two_neg_rays:?}");
        };
        let r1 = (-15.0 - 132.0_f64.sqrt()) / 6.0;
        let r2 = (-15.0 + 132.0_f64.sqrt()) / 6.0;
        assert!((left_upper - r1).abs() < 1e-13);
        assert!((right_lower - r2).abs() < 1e-13);
        assert!(left_upper < right_lower && right_lower < 0.0);
        assert!(two_neg_rays.contains(left_upper) && two_neg_rays.contains(right_lower) && !two_neg_rays.contains(-2.0));

        // Overflow-safe extreme y0 = 1e200 for g < 1 and g > 1: must remain finite without NaN/Inf.
        let ctx_lt = InverseQuadraticContext {
            slope: 1.0,
            intercept: 0.0,
            sy_x: 1.0,
            t_crit: 2.0,
            n_inv: 0.25,
            x_center: 0.0,
            s_xx: 16.0,
            sqrt_sxx: 4.0,
            g: 0.25,
        };
        assert!(
            matches!(solve_inverse_quadratic(&ctx_lt, 1e200, 1e200, 1.25), InverseIntervalSet::Bounded { lower, upper } if lower.is_finite() && upper.is_finite())
        );
        assert!(
            matches!(solve_inverse_quadratic(&ctx_gt, 1e200, 1e200, 1.0), InverseIntervalSet::TwoRays { left_upper, right_lower } if left_upper.is_finite() && right_lower.is_finite())
        );

        // Deming extreme lambda = 1e100 / 1e-100: zero overflow/NaN.
        let xs = [1.0, 2.0, 3.0, 4.0];
        let ys = [2.1, 3.9, 6.2, 7.8];
        let (b_lo, _, syx_lo) = fit_deming_core(&xs, &ys, 1e-100).unwrap();
        let (b_hi, _, syx_hi) = fit_deming_core(&xs, &ys, 1e100).unwrap();
        assert!(b_lo.is_finite() && syx_lo.is_finite() && syx_lo > 0.0);
        assert!(b_hi.is_finite() && syx_hi.is_finite() && b_hi > b_lo);
    }
}

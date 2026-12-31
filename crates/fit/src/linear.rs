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
//!
//! Reference: Working, H. & Hotelling, H. (1929). Applications of the theory of error to the interpretation of trends. *Journal of the American Statistical Association* 24(165A), 73–85. doi:10.1080/01621459.1929.10506274

use curvebook_math::SafeClamp;
use std::borrow::Cow;

use curvebook_doc::{CiBound, CurveSamplePoint, ReplicateFitMode};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{f_isf, f_sf, student_t_two_sided_isf};
use curvebook_math::sum::NeumaierSum;

#[cfg(test)]
use crate::linear_deming::fit_deming_core;
pub use crate::linear_deming::{
    DemingDuplicatePairResult, DemingOptions, DemingRepeatabilityEstimate, DemingResult, deming_regression, deming_regression_from_duplicate_pairs,
    deming_repeatability_from_duplicate_pairs, duplicate_pair_repeatability_sd,
};

use crate::diagnostics::{LackOfFitResult, RunsTestResult, replicates_lack_of_fit_at_alpha, runs_test_with_scale_at_alpha};
use curvebook_fit_models::error::FitError;
use curvebook_fit_models::types::{DataPoint, DatasetSeries, collapse_datasets_to_row_means, validated_replicate_moments};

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
    /// When `true`, populate mean-response confidence bands along `[x_min, x_max]`.
    pub compute_bands: bool,
    /// When `true` alongside `compute_bands`, uses Working–Hotelling (1929) simultaneous bands (`sqrt(p * F_{1-alpha; p, df})`) instead of pointwise Student-*t* bands.
    #[serde(default)]
    pub working_hotelling_bands: bool,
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
    /// Whether replicate subcolumns enter individually (`IndividualReplicates`) or collapse to unweighted row means (`RowMeansOnly`).
    #[serde(default, skip_serializing_if = "ReplicateFitMode::is_default")]
    pub replicate_fit_mode: ReplicateFitMode,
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
            working_hotelling_bands: false,
            band_grid_points: 101,
            x_range_filter: None,
            plot_x_range: None,
            unknown_y_values: Vec::new(),
            unknown_x_values: Vec::new(),
            replicate_fit_mode: ReplicateFitMode::IndividualReplicates,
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
    /// Coefficient of determination $R^2 \in [0, 1]$ (`1 - rss / ss_total`; computed relative to mean or `Y0` when constrained per Draper & Smith 1998). `NaN` when `Y` does not vary, because there is no variation to explain.
    pub r_squared: f64,
    /// Signed Pearson correlation $r = \mathrm{sign}(\text{slope})\sqrt{R^2}$ (`NaN` when constrained or zero total variance).
    pub r: f64,
    /// Residual standard deviation $S_{y.x} = \sqrt{\text{rss} / \text{df\_residual}}$ in `Y` units.
    pub sy_x: f64,
    /// Residual sum of squares $\sum (y_i - \hat{y}_i)^2$ in `Y^2` units.
    pub rss: f64,
    /// Total sum of squares ($\sum (y_i - \bar{y})^2$, or $\sum (y_i - Y_0)^2$ when constrained through `(X0, Y0)`).
    pub ss_total: f64,
    /// Omnibus *F*-statistic $((\text{ss\_total} - \text{rss}) / 1) / (\text{rss} / \text{df\_residual})$ testing zero slope (`NaN` on exact zero-residual sloped fits; `0.0` when `Y` is constant).
    pub f_stat: f64,
    /// Upper-tail $F(1, \text{df\_residual})$ *P* value testing $H_0: \text{slope} = 0$ (`NaN` on exact zero-residual sloped fits; `1.0` when `Y` is constant).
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
    /// Fitted curve and two-sided confidence/prediction band samples along `X` (empty when `compute_bands` is `false`).
    pub bands: Vec<CurveSamplePoint>,
    /// Whether `bands` used Working–Hotelling (1929) simultaneous confidence bands instead of pointwise Student-*t* bands.
    #[serde(default)]
    pub working_hotelling_bands: bool,
    /// Critical multiplier applied to `SE(y_hat(x))` for `bands` (`sqrt(2 * F_{1-alpha; 2, df})` when simultaneous unconstrained, or `t_{1-alpha/2; df}` when pointwise/constrained; `None` when `bands` is empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band_critical_multiplier: Option<f64>,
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
    x_scale: f64,
    y_scale: f64,
    s_xx: f64,
    s_yy: f64,
    s_xx_scaled: f64,
    s_yy_scaled: f64,
    s_xy_scaled: f64,
    x_mean: f64,
    rss: f64,
    rss_scaled: f64,
    sy_x: f64,
    raw_res: Vec<f64>,
    residuals: Vec<LinearResidual>,
}

fn tiny_axis_scale(vals: &[f64], extra: f64) -> f64 {
    let max_v = vals.iter().filter(|v| v.is_finite()).map(|v| v.abs()).fold(if extra.is_finite() { extra.abs() } else { 0.0 }, f64::max);
    if max_v > 0.0 && max_v < 1e-100 {
        #[allow(clippy::cast_possible_truncation)]
        let e = (-max_v.log2().floor() as i32).clamp_or_lo(1, 1000);
        2.0_f64.powi(e)
    } else {
        1.0
    }
}

/// Compute `val * (x_scale / y_scale)` without overflowing intermediate products when both axis
/// scales are large (e.g. `2^1000` on subnormal inputs).
fn apply_axis_scale_ratio(val: f64, x_scale: f64, y_scale: f64) -> f64 {
    let ratio = x_scale / y_scale;
    if ratio.is_finite() && ratio > 0.0 {
        let prod = val * ratio;
        if prod.is_finite() || val == 0.0 {
            return prod;
        }
    }
    let by_y = (val / y_scale) * x_scale;
    if by_y.is_finite() { by_y } else { (val * x_scale) / y_scale }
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

    let LinearMoments {
        slope,
        intercept,
        slope_s,
        intercept_s,
        se_slope_scaled_factor,
        se_intercept_factor,
        x_scale,
        y_scale,
        s_xx,
        s_yy,
        s_xx_scaled,
        s_yy_scaled,
        s_xy_scaled,
        x_mean,
    } = if let Some((x0, y0)) = fixed_point {
        fit_through_fixed_point(&series.xs, &series.ys, &series.ns, series.ss_within, x0, y0)?
    } else {
        fit_with_intercept(&series.xs, &series.ys, &series.ns, series.n_total, series.ss_within)?
    };

    let constant_y = match fixed_point {
        None => curvebook_math::varies_only_by_rounding(&series.ys),
        Some((_, y0)) => series.ys.iter().all(|&y| y.is_finite() && (y - y0).abs() <= 16.0 * f64::EPSILON * y.abs().max(y0.abs())),
    };
    let df_res = if constrained { n - 1 } else { n - 2 };
    let mut rss_s_acc = NeumaierSum::new();
    let mut residuals = Vec::with_capacity(series.xs.len());
    let mut raw_res = Vec::with_capacity(series.xs.len());
    let scaled_axes = x_scale != 1.0 || y_scale != 1.0;
    for ((&x, &y), &w) in series.xs.iter().zip(series.ys.iter()).zip(series.ns.iter()) {
        let pred = intercept + slope * x;
        let (res, res_s) = if scaled_axes {
            let y_s = y * y_scale;
            let pred_s = intercept_s + slope_s * (x * x_scale);
            let rs = if constant_y && (y_s - pred_s).abs() <= 16.0 * f64::EPSILON * y_s.abs().max(pred_s.abs()) { 0.0 } else { y_s - pred_s };
            (rs / y_scale, rs)
        } else {
            let r = if constant_y && (y - pred).abs() <= 16.0 * f64::EPSILON * y.abs().max(pred.abs()) { 0.0 } else { y - pred };
            (r, r)
        };
        rss_s_acc.add(w * res_s * res_s);
        raw_res.push(res);
        residuals.push(LinearResidual { x, y, predicted: pred, residual: res });
    }
    rss_s_acc.add((series.ss_within * y_scale) * y_scale);
    let rss_scaled = rss_s_acc.total().max(0.0);
    let rss = (rss_scaled / y_scale) / y_scale;
    let sy_x_scaled = (rss_scaled / (df_res as f64)).sqrt();
    let zero_resid_var = is_linear_rounding_dust(&series, &raw_res, y_scale, rss_scaled);
    let sy_x = if zero_resid_var { 0.0 } else { sy_x_scaled / y_scale };
    let se_slope = if zero_resid_var { f64::NAN } else { apply_axis_scale_ratio(sy_x_scaled * se_slope_scaled_factor, x_scale, y_scale) };
    let se_intercept = if zero_resid_var { f64::NAN } else { (sy_x_scaled * se_intercept_factor) / y_scale };
    if ![slope, intercept, s_xx, s_yy, s_xx_scaled, s_yy_scaled, s_xy_scaled, rss, rss_scaled, sy_x].into_iter().all(f64::is_finite)
        || (!zero_resid_var && (!se_slope.is_finite() || !se_intercept.is_finite()))
    {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("linear regression moments or residuals overflowed f64 range") });
    }

    Ok(OlsFitCore {
        series,
        n,
        df_res,
        slope,
        intercept,
        se_slope,
        se_intercept,
        x_scale,
        y_scale,
        s_xx,
        s_yy,
        s_xx_scaled,
        s_yy_scaled,
        s_xy_scaled,
        x_mean,
        rss,
        rss_scaled,
        sy_x,
        raw_res,
        residuals,
    })
}

fn is_linear_rounding_dust(series: &WeightedXySeries, raw_res: &[f64], y_scale: f64, rss_scaled: f64) -> bool {
    if !rss_scaled.is_finite() {
        return false;
    }
    if rss_scaled <= 0.0 {
        return true;
    }
    if series.ss_within != 0.0 {
        return false;
    }
    let n_f = series.ys.len().max(1) as f64;
    let (res_sc, res_ssq) = curvebook_math::sum::scaled_sum_squares(raw_res.iter().zip(series.ns.iter()).map(|(&r, &w)| w.sqrt() * r * y_scale));
    let (ref_sc, ref_ssq) = curvebook_math::sum::scaled_sum_squares(series.ys.iter().zip(series.ns.iter()).map(|(&y, &w)| w.sqrt() * y * y_scale));
    let res_rms = if res_sc.is_finite() && res_sc > 0.0 { res_sc * (res_ssq / n_f).sqrt() } else { 0.0 };
    let ref_rms = if ref_sc.is_finite() && ref_sc > 0.0 { ref_sc * (ref_ssq / n_f).sqrt() } else { 0.0 };
    ref_rms > 0.0 && res_rms <= 64.0 * f64::EPSILON * ref_rms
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
    let collapsed: Option<Vec<DataPoint>> = if opts.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        let is_pre_summarized = points.iter().any(|p| p.sd.is_some() || p.n.is_some());
        let mut ds = [DatasetSeries {
            data_set_index: 0,
            label: String::new(),
            column_title_value: None,
            points: points.to_vec(),
            is_pre_summarized,
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
        }];
        collapse_datasets_to_row_means(&mut ds);
        ds.into_iter().next().map(|series| series.points)
    } else {
        None
    };
    let active_points = collapsed.as_deref().unwrap_or(points);
    let (points, n_excluded_by_range) = prepare_linear_points(active_points, opts.x_range_filter.unwrap_or_default(), true)?;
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
    let ci_slope = if fit.se_slope.is_finite() && fit.se_slope > 0.0 {
        (fit.slope - t_crit * fit.se_slope, fit.slope + t_crit * fit.se_slope)
    } else {
        (f64::NAN, f64::NAN)
    };
    let ci_intercept = if fit.se_intercept.is_finite() && fit.se_intercept > 0.0 {
        (fit.intercept - t_crit * fit.se_intercept, fit.intercept + t_crit * fit.se_intercept)
    } else {
        (f64::NAN, f64::NAN)
    };

    let r_squared = if fit.s_yy_scaled > 0.0 { (1.0 - fit.rss_scaled / fit.s_yy_scaled).clamp_or_lo(0.0, 1.0) } else { f64::NAN };
    let r = if !is_constrained && fit.s_xx_scaled > 0.0 && fit.s_yy_scaled > 0.0 {
        ((fit.s_xy_scaled / fit.s_xx_scaled.sqrt()) / fit.s_yy_scaled.sqrt()).clamp_or_lo(-1.0, 1.0)
    } else {
        f64::NAN
    };
    let ms_res = fit.rss_scaled / (fit.df_res as f64);
    let ss_reg = (fit.s_yy_scaled - fit.rss_scaled).max(0.0);
    let (f_stat, p_value) = if fit.sy_x == 0.0 && ss_reg > 0.0 {
        (f64::NAN, f64::NAN)
    } else if ms_res > 0.0 {
        let f = ss_reg / ms_res;
        (f, f_sf(f, 1.0, fit.df_res as f64).unwrap_or(1.0))
    } else if ss_reg > 0.0 {
        (f64::NAN, f64::NAN)
    } else {
        (0.0, 1.0)
    };

    // Sort residuals by X for runs test so sign ordering tracks predictor progression.
    let mut ordered_pairs: Vec<(f64, f64)> = fit.series.xs.iter().copied().zip(fit.raw_res.iter().copied()).collect();
    ordered_pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let sorted_res: Vec<f64> = ordered_pairs.into_iter().map(|(_, res)| res).collect();
    let y_scale_mag = fit.residuals.iter().map(|r| r.y.abs().max(r.predicted.abs())).fold(0.0_f64, f64::max);
    let alpha = opts.confidence_level.alpha();
    let runs = runs_test_with_scale_at_alpha(&sorted_res, y_scale_mag, alpha);
    let lack_of_fit = if fit.y_scale != 1.0 {
        let scaled_pts: Vec<DataPoint> = points
            .iter()
            .map(|pt| {
                let mut cp = pt.clone();
                cp.y *= fit.y_scale;
                if let Some(sd) = cp.sd.as_mut() {
                    *sd *= fit.y_scale;
                }
                cp
            })
            .collect();
        replicates_lack_of_fit_at_alpha(&scaled_pts, fit.rss_scaled, fit.df_res, alpha).map(|mut l| {
            l.ss_pure_error = (l.ss_pure_error / fit.y_scale) / fit.y_scale;
            l.ss_lack_of_fit = (l.ss_lack_of_fit / fit.y_scale) / fit.y_scale;
            l
        })
    } else {
        replicates_lack_of_fit_at_alpha(points, fit.rss, fit.df_res, alpha)
    };

    let inv_ctx = InverseQuadraticContext::from_fit(&fit, t_crit, is_constrained);
    let (x_intercept, x_intercept_ci) = match fixed_point {
        Some((0.0, 0.0)) => (None, InverseIntervalSet::Undefined),
        Some((x0, 0.0)) => (Some(x0), InverseIntervalSet::Undefined),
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
    let (bands, band_critical_multiplier) = if opts.compute_bands {
        let ci_crit =
            if opts.working_hotelling_bands { working_hotelling_multiplier(opts.confidence_level, fit.df_res, is_constrained)? } else { t_crit };
        let bounds = resolve_linear_grid_bounds(
            fit.series.xs.iter().copied(),
            opts.x_range_filter.unwrap_or_default(),
            opts.plot_x_range.unwrap_or_default(),
            extend_x,
        )?;
        (build_linear_bands(&fit, bounds, ci_crit, t_crit, is_constrained, opts.band_grid_points)?, Some(ci_crit))
    } else {
        (Vec::new(), None)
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
        working_hotelling_bands: opts.compute_bands && opts.working_hotelling_bands,
        band_critical_multiplier,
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
    slope_s: f64,
    intercept_s: f64,
    se_slope_scaled_factor: f64,
    se_intercept_factor: f64,
    x_scale: f64,
    y_scale: f64,
    s_xx: f64,
    s_yy: f64,
    s_xx_scaled: f64,
    s_yy_scaled: f64,
    s_xy_scaled: f64,
    x_mean: f64,
}

/// Whether `ys` differ by no more than rounding error, so that they hold no variation to explain.
/// Matches [`curvebook_math::varies_only_by_rounding`] without allocating a slice.
pub(crate) fn varies_only_by_rounding(ys: impl Iterator<Item = f64>) -> bool {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut any = false;
    for y in ys {
        if !y.is_finite() {
            return false;
        }
        any = true;
        if y < lo {
            lo = y;
        }
        if y > hi {
            hi = y;
        }
    }
    !any || hi - lo <= 16.0 * f64::EPSILON * lo.abs().max(hi.abs())
}

fn fit_with_intercept(xs: &[f64], ys: &[f64], ns: &[f64], n_total: usize, ss_within: f64) -> Result<LinearMoments, FitError> {
    if curvebook_math::varies_only_by_rounding(xs) {
        return Err(FitError::InvalidParameter { name: "x", reason: String::from("predictor X has zero variance") });
    }
    let nf = n_total as f64;
    let x_scale = tiny_axis_scale(xs, 0.0);
    let y_scale = tiny_axis_scale(ys, ss_within.sqrt());
    let mut sum_x = NeumaierSum::new();
    let mut sum_y = NeumaierSum::new();
    for ((&x, &y), &w) in xs.iter().zip(ys.iter()).zip(ns.iter()) {
        sum_x.add(w * (x * x_scale));
        sum_y.add(w * (y * y_scale));
    }
    let x_mean_s = sum_x.total() / nf;
    // A mean of equal values can round to a neighbour, which would leave false variation behind.
    let constant = curvebook_math::varies_only_by_rounding(ys);
    let y_mean_raw = if constant { ys.first().copied().unwrap_or(f64::NAN) } else { (sum_y.total() / nf) / y_scale };
    let y_mean_s = if constant { y_mean_raw * y_scale } else { sum_y.total() / nf };

    let mut dx_acc = NeumaierSum::new();
    let mut dy_acc = NeumaierSum::new();
    let mut sxx_acc = NeumaierSum::new();
    let mut syy_acc = NeumaierSum::new();
    let mut xy_acc = NeumaierSum::new();
    for ((&x, &y), &w) in xs.iter().zip(ys.iter()).zip(ns.iter()) {
        let dx = x * x_scale - x_mean_s;
        let dy = if constant { 0.0 } else { y * y_scale - y_mean_s };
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
    let s_xx_scaled = (sxx_acc.total() - (dx_tot * dx_tot) / nf).max(0.0);
    if s_xx_scaled <= 0.0 || !s_xx_scaled.is_finite() {
        return Err(FitError::InvalidParameter { name: "x", reason: String::from("predictor X has zero variance") });
    }
    let s_yy_between = if constant { 0.0 } else { (syy_acc.total() - (dy_tot * dy_tot) / nf).max(0.0) };
    let s_yy_scaled = s_yy_between + (ss_within * y_scale) * y_scale;
    let s_xy_scaled = if constant { 0.0 } else { xy_acc.total() - (dx_tot * dy_tot) / nf };
    let slope_s = if constant { 0.0 } else { s_xy_scaled / s_xx_scaled };
    let intercept_s = if constant { y_mean_s } else { y_mean_s - slope_s * x_mean_s };
    let slope = if constant { 0.0 } else { apply_axis_scale_ratio(slope_s, x_scale, y_scale) };
    let intercept = if constant { y_mean_raw } else { intercept_s / y_scale };
    let se_slope_scaled_factor = 1.0 / s_xx_scaled.sqrt();
    let se_intercept_factor = (1.0 / nf + (x_mean_s * x_mean_s) / s_xx_scaled).sqrt();
    let s_xx = (s_xx_scaled / x_scale) / x_scale;
    let s_yy = (s_yy_scaled / y_scale) / y_scale;
    let x_mean = x_mean_s / x_scale;
    if ![s_xx, s_yy, s_xx_scaled, s_yy_scaled, s_xy_scaled, slope, intercept, se_slope_scaled_factor, se_intercept_factor]
        .into_iter()
        .all(f64::is_finite)
    {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("linear regression moments overflowed f64 range") });
    }
    Ok(LinearMoments {
        slope,
        intercept,
        slope_s,
        intercept_s,
        se_slope_scaled_factor,
        se_intercept_factor,
        x_scale,
        y_scale,
        s_xx,
        s_yy,
        s_xx_scaled,
        s_yy_scaled,
        s_xy_scaled,
        x_mean,
    })
}

fn fit_through_fixed_point(xs: &[f64], ys: &[f64], ns: &[f64], ss_within: f64, x0: f64, y0: f64) -> Result<LinearMoments, FitError> {
    if xs.iter().all(|&x| x.is_finite() && (x - x0).abs() <= 16.0 * f64::EPSILON * x.abs().max(x0.abs())) {
        return Err(FitError::InvalidParameter { name: "x", reason: String::from("sum of (X - X0)^2 must be positive for fixed-point regression") });
    }
    let y_const_at_y0 = ys.iter().all(|&y| y.is_finite() && (y - y0).abs() <= 16.0 * f64::EPSILON * y.abs().max(y0.abs()));
    let x_scale = tiny_axis_scale(xs, x0);
    let y_scale = tiny_axis_scale(ys, y0.abs().max(ss_within.sqrt()));
    let x0_s = x0 * x_scale;
    let y0_s = y0 * y_scale;
    let mut s_xx_acc = NeumaierSum::new();
    let mut s_yy_acc = NeumaierSum::new();
    let mut s_xy_acc = NeumaierSum::new();
    for ((&x, &y), &w) in xs.iter().zip(ys.iter()).zip(ns.iter()) {
        if !x.is_finite() || !y.is_finite() {
            return Err(FitError::InvalidParameter { name: "xy", reason: String::from("non-finite value") });
        }
        let u = x * x_scale - x0_s;
        let v = if y_const_at_y0 { 0.0 } else { y * y_scale - y0_s };
        s_xx_acc.add(w * u * u);
        s_yy_acc.add(w * v * v);
        let p = w * u * v;
        s_xy_acc.add(p);
        s_xy_acc.add((w * u).mul_add(v, -p));
    }
    let s_xx_scaled = s_xx_acc.total();
    let s_yy_scaled = s_yy_acc.total() + (ss_within * y_scale) * y_scale;
    let s_xy_scaled = s_xy_acc.total();
    if s_xx_scaled <= 0.0 || !s_xx_scaled.is_finite() {
        return Err(FitError::InvalidParameter { name: "x", reason: String::from("sum of (X - X0)^2 must be positive for fixed-point regression") });
    }
    let slope_s = s_xy_scaled / s_xx_scaled;
    let intercept_s = y0_s - slope_s * x0_s;
    let slope = apply_axis_scale_ratio(slope_s, x_scale, y_scale);
    let intercept = if x_scale != 1.0 || y_scale != 1.0 { intercept_s / y_scale } else { y0 - slope * x0 };
    let se_slope_scaled_factor = 1.0 / s_xx_scaled.sqrt();
    let se_intercept_factor = x0_s.abs() * se_slope_scaled_factor;
    let s_xx = (s_xx_scaled / x_scale) / x_scale;
    let s_yy = (s_yy_scaled / y_scale) / y_scale;
    if ![s_xx, s_yy, s_xx_scaled, s_yy_scaled, s_xy_scaled, slope, intercept, se_slope_scaled_factor, se_intercept_factor]
        .into_iter()
        .all(f64::is_finite)
    {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("fixed-point linear regression moments overflowed f64 range") });
    }
    Ok(LinearMoments {
        slope,
        intercept,
        slope_s,
        intercept_s,
        se_slope_scaled_factor,
        se_intercept_factor,
        x_scale,
        y_scale,
        s_xx,
        s_yy,
        s_xx_scaled,
        s_yy_scaled,
        s_xy_scaled,
        x_mean: x0,
    })
}

pub(crate) fn linear_grid((x_min, x_max): (f64, f64), grid_points: usize) -> impl ExactSizeIterator<Item = f64> {
    let count = grid_points.max(2);
    let span = x_max - x_min;
    (0..count).map(move |i| {
        let frac = (i as f64) / ((count - 1) as f64);
        if i == count - 1 { x_max } else { (x_min + frac * span).clamp_or_lo(x_min, x_max) }
    })
}

/// Working–Hotelling (1929) simultaneous confidence-band multiplier `sqrt(p * F_{1-alpha; p, df})`
/// (`p = 2` for unconstrained simple linear regression; `p = 1` under a fixed-point constraint,
/// reducing identically to `t_{1-alpha/2; df}`).
pub fn working_hotelling_multiplier(confidence_level: ConfidenceLevel, df_residual: usize, constrained: bool) -> Result<f64, FitError> {
    if df_residual == 0 {
        return Err(FitError::InsufficientData { required: 1, actual: 0 });
    }
    let p = if constrained { 1.0 } else { 2.0 };
    let f_crit = f_isf(confidence_level.alpha(), p, df_residual as f64)?;
    let mult = (p * f_crit).sqrt();
    if !mult.is_finite() || mult < 0.0 {
        return Err(FitError::InvalidParameter { name: "confidence_level", reason: String::from("Working-Hotelling multiplier is non-finite") });
    }
    Ok(mult)
}

/// Confidence band `yhat +/- ci_crit * s * sqrt(h)` (pointwise `t` or Working–Hotelling simultaneous)
/// and single-observation prediction band `yhat +/- pi_crit * s * sqrt(1 + h)` (Draper & Smith 1998;
/// Working & Hotelling 1929).
fn build_linear_bands(
    fit: &OlsFitCore,
    bounds: (f64, f64),
    ci_crit: f64,
    pi_crit: f64,
    origin: bool,
    grid_points: usize,
) -> Result<Vec<CurveSamplePoint>, FitError> {
    let n_inv = if origin { 0.0 } else { 1.0 / (fit.n as f64) };
    let omit_bands = fit.rss_scaled == 0.0 || !fit.sy_x.is_finite() || fit.sy_x <= 0.0;
    let grid = linear_grid(bounds, grid_points);
    let mut out = Vec::with_capacity(grid.len());
    for x in grid {
        let y = fit.intercept + fit.slope * x;
        if !y.is_finite() {
            return Err(FitError::InvalidParameter {
                name: "plot_x_range",
                reason: "plot range produced a non-finite estimate or band endpoint".to_owned(),
            });
        }
        if omit_bands {
            out.push(CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None });
            continue;
        }
        let dx_s = (x - fit.x_mean) * fit.x_scale;
        let h = n_inv + (dx_s * dx_s) / fit.s_xx_scaled;
        let ci_half = ci_crit * fit.sy_x * h.sqrt();
        let pi_half = pi_crit * fit.sy_x * (1.0 + h).sqrt();
        let [ci_lower, ci_upper, pred_lower, pred_upper] = [y - ci_half, y + ci_half, y - pi_half, y + pi_half];
        if [ci_lower, ci_upper, pred_lower, pred_upper].into_iter().any(|v| !v.is_finite()) {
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
    x_scale: f64,
    s_xx: f64,
    s_xx_scaled: f64,
    sqrt_sxx: f64,
    g: f64,
}

impl InverseQuadraticContext {
    fn from_fit(fit: &OlsFitCore, t_crit: f64, origin: bool) -> Self {
        let sqrt_sxx = if fit.s_xx_scaled > 0.0 && fit.s_xx_scaled.is_finite() { fit.s_xx_scaled.sqrt() / fit.x_scale } else { 0.0 };
        let g = if fit.slope != 0.0
            && fit.slope.is_finite()
            && fit.s_xx_scaled > 0.0
            && fit.s_xx_scaled.is_finite()
            && fit.sy_x.is_finite()
            && t_crit.is_finite()
        {
            if fit.rss_scaled == 0.0 {
                0.0
            } else if fit.se_slope.is_finite() {
                let ratio = (t_crit * fit.se_slope) / fit.slope.abs();
                ratio * ratio
            } else {
                f64::INFINITY
            }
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
            x_scale: fit.x_scale,
            s_xx: fit.s_xx,
            s_xx_scaled: fit.s_xx_scaled,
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
        || ctx.s_xx_scaled <= 0.0
        || !ctx.s_xx_scaled.is_finite()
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
    let d_over_sqrt_sxx = if ctx.x_scale != 1.0 { (d * ctx.x_scale) / ctx.s_xx_scaled.sqrt() } else { d / ctx.sqrt_sxx };
    let rad = (one_minus_g * k0).max(0.0).sqrt().hypot(d_over_sqrt_sxx);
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
        let q = scale_gsxx * k0.max(0.0).sqrt();
        let fac = (q - abs_d) * (q / sum_denom + abs_d / sum_denom);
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
        if !y0.is_finite() {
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
        let x_hat = if ctx.slope != 0.0 && ctx.slope.is_finite() { (y0 - ctx.intercept) / ctx.slope } else { f64::NAN };
        if !x_hat.is_finite() || !ctx.sy_x.is_finite() || ctx.sy_x <= 0.0 || !ctx.t_crit.is_finite() || ctx.s_xx_scaled <= 0.0 {
            out.push(LinearInterpolation {
                input_value: y0,
                estimate: x_hat,
                ci_lower: CiBound::Unavailable,
                ci_upper: CiBound::Unavailable,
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
        if !x0.is_finite() {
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
        let y_hat = ctx.intercept + ctx.slope * x0;
        if !y_hat.is_finite() || !ctx.sy_x.is_finite() || ctx.sy_x <= 0.0 || !ctx.t_crit.is_finite() || ctx.s_xx_scaled <= 0.0 {
            out.push(LinearInterpolation {
                input_value: x0,
                estimate: y_hat,
                ci_lower: CiBound::Unavailable,
                ci_upper: CiBound::Unavailable,
                pred_lower: None,
                pred_upper: None,
            });
            continue;
        }
        let dx_s = (x0 - ctx.x_center) * ctx.x_scale;
        let h = ctx.n_inv + (dx_s * dx_s) / ctx.s_xx_scaled;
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
    let mut raw_series = Vec::with_capacity(k);
    let mut all_xs_raw = Vec::new();
    let mut all_ys_raw = Vec::new();
    let mut ss_within_total_raw = 0.0_f64;
    for &ds in datasets {
        let series = extract_linear_series(ds)?;
        if series.n_total < min_per {
            return Err(FitError::InsufficientData { required: min_per, actual: series.n_total });
        }
        all_xs_raw.extend_from_slice(&series.xs);
        all_ys_raw.extend_from_slice(&series.ys);
        ss_within_total_raw += series.ss_within;
        raw_series.push(series);
    }
    let x_scale = tiny_axis_scale(&all_xs_raw, 0.0);
    let y_scale = tiny_axis_scale(&all_ys_raw, ss_within_total_raw.sqrt());

    let mut ss_unpooled_acc = NeumaierSum::new();
    let mut n_total = 0_usize;
    let mut ss_within_total_s = 0.0_f64;
    let mut s_xx_pool = 0.0_f64;
    let mut s_xy_pool = 0.0_f64;
    let mut s_yy_pool = 0.0_f64;
    let mut all_xs = Vec::with_capacity(all_xs_raw.len());
    let mut all_ys = Vec::with_capacity(all_ys_raw.len());
    let mut all_ns = Vec::with_capacity(all_xs_raw.len());
    let mut group_series = Vec::with_capacity(k);
    let mut all_groups_const_y = !force_through_origin;

    for mut series in raw_series {
        if x_scale != 1.0 {
            for x in &mut series.xs {
                *x *= x_scale;
            }
        }
        if y_scale != 1.0 {
            for y in &mut series.ys {
                *y *= y_scale;
            }
            series.ss_within = (series.ss_within * y_scale) * y_scale;
        }
        let LinearMoments { slope, intercept, x_scale: xs_j, y_scale: ys_j, s_xx, s_yy, s_xy_scaled, x_mean, .. } = if force_through_origin {
            fit_through_fixed_point(&series.xs, &series.ys, &series.ns, series.ss_within, 0.0, 0.0)?
        } else {
            fit_with_intercept(&series.xs, &series.ys, &series.ns, series.n_total, series.ss_within)?
        };
        let s_xy = (s_xy_scaled / xs_j) / ys_j;
        let y_const_j = !force_through_origin && curvebook_math::varies_only_by_rounding(&series.ys);
        all_groups_const_y &= y_const_j && series.ss_within == 0.0;
        let mut rss_j_acc = NeumaierSum::new();
        if !y_const_j {
            for ((&x, &y), &w) in series.xs.iter().zip(series.ys.iter()).zip(series.ns.iter()) {
                let r = y - (intercept + slope * x);
                rss_j_acc.add(w * r * r);
            }
        }
        rss_j_acc.add(series.ss_within);
        ss_unpooled_acc.add(rss_j_acc.total().max(0.0));
        n_total = n_total
            .checked_add(series.n_total)
            .ok_or_else(|| FitError::InvalidParameter { name: "n", reason: String::from("total observation count overflowed usize") })?;
        ss_within_total_s += series.ss_within;
        s_xx_pool += s_xx;
        s_xy_pool += s_xy;
        s_yy_pool += s_yy;
        let y_mean = if force_through_origin {
            0.0
        } else if y_const_j {
            series.ys.first().copied().unwrap_or(0.0)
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
        group_series.push((series, x_mean, y_mean, y_const_j));
    }

    if !s_xx_pool.is_finite() || s_xx_pool <= 0.0 || !s_xy_pool.is_finite() || !s_yy_pool.is_finite() {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("pooled linear moments are degenerate or overflowed") });
    }
    let pooled_slope_s = s_xy_pool / s_xx_pool;
    let pooled_slope = apply_axis_scale_ratio(pooled_slope_s, x_scale, y_scale);
    if !pooled_slope_s.is_finite() || !pooled_slope.is_finite() {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("pooled slope overflowed f64 range") });
    }
    // Compute SS_common directly from squared residuals around the pooled slope to avoid
    // catastrophic cancellation in `s_yy_pool - pooled_slope^2 * s_xx_pool` (`AUD-03-22`).
    let mut ss_common_acc = NeumaierSum::new();
    for (series, x_bar, y_bar, y_const_j) in &group_series {
        if !(*y_const_j && pooled_slope_s == 0.0) {
            for ((&x, &y), &w) in series.xs.iter().zip(series.ys.iter()).zip(series.ns.iter()) {
                let r = if force_through_origin {
                    y - pooled_slope_s * x
                } else if *y_const_j {
                    -pooled_slope_s * (x - *x_bar)
                } else {
                    (y - *y_bar) - pooled_slope_s * (x - *x_bar)
                };
                ss_common_acc.add(w * r * r);
            }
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

    let all_y_const = curvebook_math::varies_only_by_rounding(&all_ys);
    if all_groups_const_y && ss_common == 0.0 && !all_y_const {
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
    let LinearMoments { slope: all_slope, intercept: all_int, .. } = fit_with_intercept(&all_xs, &all_ys, &all_ns, n_total, ss_within_total_s)?;
    let mut ss_total_acc = NeumaierSum::new();
    if !all_y_const {
        for ((&x, &y), &w) in all_xs.iter().zip(all_ys.iter()).zip(all_ns.iter()) {
            let r = y - (all_int + all_slope * x);
            ss_total_acc.add(w * r * r);
        }
    }
    ss_total_acc.add(ss_within_total_s);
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

#[cfg(test)]
#[path = "linear_tests.rs"]
mod tests;

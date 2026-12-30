//! Model II Deming / Orthogonal regression with leave-one-out jackknife CIs and
//! Dahlberg duplicate-pair repeatability standard deviation estimation.
//!
//! # References
//!
//! Reference: Dahlberg, G. (1940). *Statistical Methods for Medical and Biological Students*. Interscience Publications.
//!
//! Reference: Deming, W. E. (1943). *Statistical Adjustment of Data*. Wiley.
//!
//! Reference: Linnet, K. (1990). Estimation of the linear relationship between the measurements of two methods with proportional errors. *Statistics in Medicine* 9(12), 1463–1473. doi:10.1002/sim.4780091210
//!
//! Reference: Linnet, K. (1993). Evaluation of regression procedures for methods comparison studies. *Clinical Chemistry* 39(3), 424–432. doi:10.1093/clinchem/39.3.424
//!
//! Reference: Efron, B. & Tibshirani, R. J. (1993). *An Introduction to the Bootstrap*. Chapman & Hall.
//!
//! Reference: Bland, J. M. & Altman, D. G. (1996). Measurement error. *BMJ* 313(7059), 744. doi:10.1136/bmj.313.7059.744

use curvebook_math::dist::student_t_two_sided_isf;
use curvebook_math::sum::{NeumaierSum, SummaryMoments, scaled_sum_squares};
use curvebook_math::{ConfidenceLevel, SafeClamp};

use crate::linear::LinearResidual;
use curvebook_fit_models::error::FitError;
use curvebook_fit_models::types::DataPoint;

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

/// Repeatability SDs and Deming error variance ratio derived from duplicate measurement pairs
/// (Dahlberg 1940; Linnet 1990; Bland & Altman 1996).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DemingRepeatabilityEstimate {
    /// Number of complete duplicate pairs used to estimate `sd_x`.
    pub n_x_pairs: usize,
    /// Number of complete duplicate pairs used to estimate `sd_y`.
    pub n_y_pairs: usize,
    /// Within-method repeatability SD of *X* (`sigma_x`).
    pub sd_x: f64,
    /// Within-method repeatability SD of *Y* (`sigma_y`).
    pub sd_y: f64,
    /// Derived Deming variance ratio `lambda = sigma_x^2 / sigma_y^2`.
    pub lambda: f64,
}

/// Combined Model II Deming regression result and Dahlberg duplicate-pair repeatability estimate
/// (Deming 1943; Linnet 1990, 1993).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DemingDuplicatePairResult {
    /// Fitted Deming regression on specimen duplicate means `(mean_X, mean_Y)`.
    pub deming: DemingResult,
    /// Derived repeatability SDs and error variance ratio `lambda = sd_x^2 / sd_y^2`.
    pub repeatability: DemingRepeatabilityEstimate,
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

/// Derive within-method repeatability SDs `sd_x`, `sd_y` and Deming error variance ratio
/// `lambda = sd_x^2 / sd_y^2` from duplicate measurement pairs via [`duplicate_pair_repeatability_sd`]
/// (Dahlberg 1940; Linnet 1990; Bland & Altman 1996).
///
/// # Errors
/// Returns [`FitError::EmptyInput`] if either pair slice is empty, or [`FitError::InvalidParameter`]
/// if any value is non-finite, either method has zero repeatability variance, or `lambda` overflows/underflows.
pub fn deming_repeatability_from_duplicate_pairs(x_pairs: &[(f64, f64)], y_pairs: &[(f64, f64)]) -> Result<DemingRepeatabilityEstimate, FitError> {
    let sd_x = duplicate_pair_repeatability_sd(x_pairs)?;
    let sd_y = duplicate_pair_repeatability_sd(y_pairs)?;
    if !sd_x.is_finite() || sd_x <= 0.0 {
        return Err(FitError::InvalidParameter { name: "x_pairs", reason: String::from("X duplicate pairs have zero repeatability variance") });
    }
    if !sd_y.is_finite() || sd_y <= 0.0 {
        return Err(FitError::InvalidParameter { name: "y_pairs", reason: String::from("Y duplicate pairs have zero repeatability variance") });
    }
    let ratio = sd_x / sd_y;
    let lambda = ratio * ratio;
    if !lambda.is_finite() || lambda <= 0.0 {
        return Err(FitError::InvalidParameter {
            name: "deming_repeatability",
            reason: String::from("derived variance ratio lambda is non-finite or zero"),
        });
    }
    Ok(DemingRepeatabilityEstimate { n_x_pairs: x_pairs.len(), n_y_pairs: y_pairs.len(), sd_x, sd_y, lambda })
}

/// Fit Model II Deming regression on duplicate specimen means `(mean_X, mean_Y)` with error
/// variance ratio `lambda = sd_x^2 / sd_y^2` estimated from duplicate pairs via
/// [`duplicate_pair_repeatability_sd`] (Dahlberg 1940; Deming 1943; Linnet 1990, 1993).
///
/// # Errors
/// Returns [`FitError::InsufficientData`] when fewer than 3 specimen pairs are supplied, or
/// [`FitError::InvalidParameter`] if pair counts differ, values are non-finite, or repeatability
/// variance is zero.
pub fn deming_regression_from_duplicate_pairs(
    x_pairs: &[(f64, f64)],
    y_pairs: &[(f64, f64)],
    confidence_level: ConfidenceLevel,
) -> Result<DemingDuplicatePairResult, FitError> {
    if x_pairs.len() != y_pairs.len() {
        return Err(FitError::InvalidParameter { name: "pairs", reason: String::from("X and Y duplicate pair counts must match") });
    }
    if x_pairs.len() < 3 {
        return Err(FitError::InsufficientData { required: 3, actual: x_pairs.len() });
    }
    let repeatability = deming_repeatability_from_duplicate_pairs(x_pairs, y_pairs)?;
    let points: Vec<DataPoint> =
        x_pairs.iter().zip(y_pairs.iter()).map(|(&(x1, x2), &(y1, y2))| DataPoint::xy(x1 + 0.5 * (x2 - x1), y1 + 0.5 * (y2 - y1))).collect();
    let deming = deming_regression(&points, &DemingOptions { variance_ratio_lambda: repeatability.lambda, confidence_level })?;
    Ok(DemingDuplicatePairResult { deming, repeatability })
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
        return Err(FitError::RequiresRawReplicates { analysis: "Deming (Model II) linear regression" });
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
    for (skip, (&x_skip, &y_skip)) in xs.iter().zip(ys.iter()).enumerate() {
        let dx = x_skip - mx_mean;
        let dy = y_skip - my_mean;
        let dxx = factor * dx * dx;
        let dyy = factor * dy * dy;
        let dxy = factor * dx * dy;
        let high_leverage = n <= 32
            || s_xx_full <= f64::MIN_POSITIVE * 1e6
            || s_yy_full <= f64::MIN_POSITIVE * 1e6
            || dxx > 0.9 * s_xx_full
            || dyy > 0.9 * s_yy_full
            || !dxx.is_finite()
            || !dyy.is_finite();
        let res = if high_leverage {
            sub_x.clear();
            sub_y.clear();
            sub_x.reserve(n - 1);
            sub_y.reserve(n - 1);
            for (i, (&xi, &yi)) in xs.iter().zip(ys.iter()).enumerate() {
                if i != skip {
                    sub_x.push(xi);
                    sub_y.push(yi);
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
    let y_const = curvebook_math::varies_only_by_rounding(&ys);
    let (se_slope, se_intercept, ci_slope, ci_intercept) = if y_const || !jack_valid {
        (f64::NAN, f64::NAN, (f64::NAN, f64::NAN), (f64::NAN, f64::NAN))
    } else {
        let se_s = jackknife_se(&jack_slopes);
        let se_i = jackknife_se(&jack_ints);
        let ci_s = if se_s.is_finite() && se_s > 0.0 { (slope - t_crit * se_s, slope + t_crit * se_s) } else { (f64::NAN, f64::NAN) };
        let ci_i = if se_i.is_finite() && se_i > 0.0 { (intercept - t_crit * se_i, intercept + t_crit * se_i) } else { (f64::NAN, f64::NAN) };
        (se_s, se_i, ci_s, ci_i)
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

pub(crate) fn fit_deming_core(xs: &[f64], ys: &[f64], lambda: f64) -> Result<(f64, f64, f64), FitError> {
    let m = fit_deming_core_with_moments(xs, ys, lambda)?;
    Ok((m.slope, m.intercept, m.sy_x))
}

fn deming_slope_from_norms(mx: f64, my: f64, ax: f64, ay: f64, r_xy: f64, lambda: f64) -> Result<(f64, f64), FitError> {
    if !ax.is_finite() || !ay.is_finite() || !r_xy.is_finite() {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("centered covariance overflowed f64 range") });
    }
    let sqrt_l = lambda.sqrt();
    let py_raw = sqrt_l * ay;
    let slope = if r_xy == 0.0 || ax == 0.0 || ay == 0.0 {
        let vertical_axis = if py_raw.is_finite() { py_raw >= ax } else { ay >= ax / sqrt_l };
        if vertical_axis {
            return Err(FitError::InvalidParameter { name: "data", reason: String::from("zero X-Y covariance with vertical Deming axis") });
        }
        0.0
    } else if !py_raw.is_finite() {
        let inv_scale = (ax / sqrt_l) / ay;
        let u = 1.0 - inv_scale * inv_scale;
        let v = 2.0 * inv_scale * r_xy;
        let disc = u.hypot(v);
        let s_l = if u >= 0.0 { (u + disc) / v } else { v / (-u + disc) };
        s_l / sqrt_l
    } else if py_raw == 0.0 {
        (ay / ax) * r_xy
    } else {
        let m = ax.max(py_raw);
        let px = ax / m;
        let py = py_raw / m;
        let u = py * py - px * px;
        let v = 2.0 * px * py * r_xy;
        let disc = u.hypot(v);
        let s_l = if u >= 0.0 { (u + disc) / v } else { v / (-u + disc) };
        s_l / sqrt_l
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

fn fit_deming_core_with_moments(xs: &[f64], ys: &[f64], lambda: f64) -> Result<DemingMoments, FitError> {
    let x_const = curvebook_math::varies_only_by_rounding(xs);
    let y_const = curvebook_math::varies_only_by_rounding(ys);
    let mx = SummaryMoments::from_slice(xs)?;
    let my = SummaryMoments::from_slice(ys)?;
    let x_mean = if x_const { xs.first().copied().unwrap_or(mx.mean) } else { mx.mean };
    let y_mean = if y_const { ys.first().copied().unwrap_or(my.mean) } else { my.mean };
    let (sx_scale, sx_q) = if x_const { (0.0, 0.0) } else { scaled_sum_squares(xs.iter().map(|&x| x - x_mean)) };
    let (sy_scale, sy_q) = if y_const { (0.0, 0.0) } else { scaled_sum_squares(ys.iter().map(|&y| y - y_mean)) };
    let ax = if sx_scale > 0.0 && sx_q > 0.0 { sx_scale * sx_q.sqrt() } else { 0.0 };
    let ay = if sy_scale > 0.0 && sy_q > 0.0 { sy_scale * sy_q.sqrt() } else { 0.0 };
    let s_xx = if x_const { 0.0 } else { mx.css };
    let s_yy = if y_const { 0.0 } else { my.css };
    let (r_xy, s_xy) = if x_const || y_const || sx_scale <= 0.0 || sy_scale <= 0.0 || sx_q <= 0.0 || sy_q <= 0.0 {
        (0.0, 0.0)
    } else {
        let mut dx_acc = NeumaierSum::new();
        let mut dy_acc = NeumaierSum::new();
        let mut xy_acc = NeumaierSum::new();
        for (&x, &y) in xs.iter().zip(ys.iter()) {
            let ux = (x - x_mean) / sx_scale;
            let uy = (y - y_mean) / sy_scale;
            dx_acc.add(ux);
            dy_acc.add(uy);
            let p = ux * uy;
            xy_acc.add(p);
            xy_acc.add(ux.mul_add(uy, -p));
        }
        let s_xy_norm = xy_acc.total() - (dx_acc.total() * dy_acc.total()) / (xs.len() as f64);
        let r = (s_xy_norm / (sx_q.sqrt() * sy_q.sqrt())).clamp_or_lo(-1.0, 1.0);
        let raw_sxy = (s_xy_norm * sx_scale) * sy_scale;
        (r, if raw_sxy.is_finite() { raw_sxy } else { 0.0 })
    };
    let (slope, intercept) = deming_slope_from_norms(x_mean, y_mean, ax, ay, r_xy, lambda)?;

    let sy_x = if y_const || xs.len() <= 2 {
        0.0
    } else {
        let scale = 1.0_f64.hypot(lambda.sqrt() * slope.abs());
        let (r_scale, r_q) = scaled_sum_squares(xs.iter().zip(ys.iter()).map(|(&x, &y)| (y - (intercept + slope * x)) / scale));
        if !r_scale.is_finite() || !r_q.is_finite() { f64::NAN } else { r_scale * (r_q / ((xs.len() - 2) as f64)).sqrt() }
    };
    if !sy_x.is_finite() {
        return Err(FitError::InvalidParameter { name: "data", reason: String::from("Deming residual SD overflowed f64 range") });
    }
    Ok(DemingMoments { slope, intercept, sy_x, x_mean, y_mean, s_xx, s_yy, s_xy })
}

/// Leave-one-out jackknife standard error `sqrt((n - 1)/n * sum (theta_(i) - theta_bar)^2)`
/// (Efron & Tibshirani 1993), equal to the SE of the mean of jackknife pseudo-values.
fn jackknife_se(vals: &[f64]) -> f64 {
    let n = vals.len();
    if n < 2 {
        return 0.0;
    }
    let mut sum = NeumaierSum::new();
    for &v in vals {
        if !v.is_finite() {
            return f64::NAN;
        }
        sum.add(v);
    }
    let mean = sum.total() / (n as f64);
    let (scale, q) = scaled_sum_squares(vals.iter().map(|&v| v - mean));
    if !scale.is_finite() || !q.is_finite() {
        return f64::NAN;
    }
    let factor = ((n - 1) as f64) / (n as f64);
    scale * (factor * q).sqrt()
}

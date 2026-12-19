//! Gelman & Carlin (2014) design analysis ("retrodesign"): Type S (sign) error rate and
//! exaggeration ratio (Type M error) under the shifted central-*t* sampling model.
//!
//! For an assumed true effect `D` (from outside the study), fixed design standard error `s > 0`,
//! two-sided significance level `alpha in (0, 1)`, and degrees of freedom `df > 0` (including
//! `df = +inf` for the normal limit), the estimator follows
//!
//! `D_hat = D + s * T_df`, rejecting when `|D_hat| > s * t_{1 - alpha/2, df}`.
//!
//! Power and the Type S error rate are evaluated in closed form from the central-*t* survival
//! tails in [`curvebook_math::dist`]. The exaggeration ratio
//! `E[|D_hat| | |D_hat| > s * t_{1 - alpha/2, df}] / |D|` is evaluated deterministically via
//! 1-D adaptive Gauss-Kronrod quadrature ([`curvebook_math::quad::integrate_adaptive`]) over the
//! truncated central-*t* rejection tails—never by Monte Carlo simulation.
//!
//! References:
//! - Gelman, A., & Carlin, J. (2014). Beyond power calculations: Assessing Type S (sign) and
//!   Type M (magnitude) errors. *Perspectives on Psychological Science*, 9(6), 641–651.
//!   doi:10.1177/1745691614551642 (Appendix & Note 2).
//! - Piessens, R., de Doncker-Kapenga, E., Uberhuber, C. W., & Kahaner, D. K. (1983).
//!   *QUADPACK: A Subroutine Package for Automatic Integration*. Springer.

use curvebook_doc::PowerTestFamily;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{norm_pdf, norm_sf, student_t_ln_pdf, student_t_sf, student_t_two_sided_isf};
use serde::{Deserialize, Serialize};

use curvebook_stats_core::error::StatsError;

/// Default number of grid points when sweeping a plausible range `[D_min, D_max]`.
pub const DEFAULT_RANGE_SWEEP_POINTS: usize = 11;

/// Maximum number of grid points permitted in [`retrodesign_range`].
pub const MAX_RANGE_SWEEP_POINTS: usize = 200;

/// Single Gelman & Carlin (2014) design-analysis evaluation at `(D, s, alpha, df)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RetrodesignPoint {
    /// Assumed true effect *D* (from outside this study), in the same units as `standard_error`.
    pub assumed_true_effect: f64,
    /// Fixed design standard error `s > 0` of the estimator `D_hat`.
    pub standard_error: f64,
    /// Two-sided significance level `alpha` in `(0, 1)`.
    pub alpha: f64,
    /// Degrees of freedom `df > 0` (`f64::INFINITY` for the normal limit).
    pub df: f64,
    /// Two-sided critical threshold `t_{1 - alpha/2, df}` (`z_{1 - alpha/2}` for `df = +inf`).
    pub critical_value: f64,
    /// Statistical power `P(|D_hat| > s * t_{1 - alpha/2, df})` in `[alpha, 1]`.
    pub power: f64,
    /// Type S (sign) error rate `P(sign(D_hat) != sign(D) | |D_hat| > s * t_{1 - alpha/2, df})`.
    /// `None` (undefined) when `D == 0` because there is no true non-zero direction.
    pub type_s: Option<f64>,
    /// Exaggeration ratio (Type M error) `E[|D_hat| | |D_hat| > s * t_{1 - alpha/2, df}] / |D|`.
    /// `None` (undefined) when `D == 0` or `df <= 1` (infinite truncated first moment).
    pub exaggeration: Option<f64>,
}

/// One row of the sample-size / power design-analysis curve sweep (Gelman & Carlin 2014, Fig. 2),
/// structured for direct plotting in a companion graph.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DesignCurvePoint {
    /// Primary sample size (`n1` / per group / total `N`).
    pub n: f64,
    /// Total sample size across all groups.
    pub total_n: f64,
    /// Degrees of freedom at this sample size.
    pub df: f64,
    /// Fixed design standard error `s` at this sample size.
    pub standard_error: f64,
    /// Statistical power under the assumed true effect `D`.
    pub power: f64,
    /// Type S (sign) error rate (`None` when `D == 0`).
    pub type_s: Option<f64>,
    /// Exaggeration ratio (`None` when `D == 0` or `df <= 1`).
    pub exaggeration: Option<f64>,
}

/// Complete Gelman & Carlin (2014) design-analysis output attached to a power-analysis result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignAnalysisSummary {
    /// Optional user-entered source/provenance label for the assumed true effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assumed_effect_source: Option<String>,
    /// Single-effect evaluation at the planned design when `assumed_true_effect` is supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub single: Option<RetrodesignPoint>,
    /// Plausible-range sweep at the planned design when `assumed_true_effect_range` is supplied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub range_points: Vec<RetrodesignPoint>,
    /// Sample-size / power curve sweep (Gelman & Carlin 2014, Fig. 2) evaluated at `curve_assumed_effect`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curve_sweep: Vec<DesignCurvePoint>,
    /// The assumed true effect `D` used to evaluate `curve_sweep`.
    pub curve_assumed_effect: f64,
}

/// Outcome of Gelman & Carlin (2014) design analysis for a [`curvebook_doc::PowerAnalysisSpec`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DesignAnalysisOutcome {
    /// Design analysis is not applicable to this test family because a shifted central-*t*
    /// estimate distribution is not defined for it.
    NotApplicable {
        /// The test family requested by the user.
        family: PowerTestFamily,
    },
    /// Design analysis computed for a supported *t*-test or simple linear regression family.
    Computed(DesignAnalysisSummary),
}

/// Return `true` when Gelman & Carlin (2014) shifted central-*t* design analysis is supported
/// for `family` (*t*-test families and simple linear regression slope).
#[must_use]
pub const fn design_analysis_supports_family(family: PowerTestFamily) -> bool {
    matches!(
        family,
        PowerTestFamily::TwoSampleUnpairedT
            | PowerTestFamily::TwoSamplePairedT
            | PowerTestFamily::OneSampleT
            | PowerTestFamily::SimpleLinearRegression
    )
}

/// Evaluate Gelman & Carlin (2014, Appendix & Note 2) power, Type S error rate, and exaggeration
/// ratio under the shifted central-*t* sampling model `D_hat = D + s * T_df` with two-sided
/// rejection threshold `|D_hat| > s * t_{1 - alpha/2, df}`.
///
/// Edge cases (`D1`):
/// - `assumed_true_effect == 0.0`: returns `power = alpha`, `type_s = None`, `exaggeration = None`.
/// - `assumed_true_effect < 0.0`: evaluated by exact symmetry using `|D|` in the denominator.
/// - `df = +inf` (or `df >= 1e12`): converges seamlessly to the normal limit via `curvebook_math::dist`.
/// - `df <= 1.0`: `power` and `type_s` are exact; `exaggeration` is `None` because `E[|T_df|]` diverges.
///
/// # Errors
/// Returns [`StatsError::InvalidParameter`] if `assumed_true_effect` is non-finite, `standard_error`
/// is non-finite or `<= 0`, `alpha` is outside `(0, 1)`, or `df` is `NaN` or `<= 0`.
pub fn retrodesign(assumed_true_effect: f64, standard_error: f64, alpha: f64, df: f64) -> Result<RetrodesignPoint, StatsError> {
    if !assumed_true_effect.is_finite() {
        return Err(StatsError::InvalidParameter { name: "assumed_true_effect", value: assumed_true_effect });
    }
    if !standard_error.is_finite() || standard_error <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "standard_error", value: standard_error });
    }
    if !alpha.is_finite() || alpha <= 0.0 || alpha >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "alpha", value: alpha });
    }
    if df.is_nan() || df <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "df", value: df });
    }

    let z = student_t_two_sided_isf(alpha, df)?;

    if assumed_true_effect == 0.0 {
        let power = (2.0 * student_t_sf(z, df)?).clamp_or_lo(0.0, 1.0);
        return Ok(RetrodesignPoint { assumed_true_effect, standard_error, alpha, df, critical_value: z, power, type_s: None, exaggeration: None });
    }

    let delta = assumed_true_effect.abs() / standard_error;
    if !delta.is_finite() {
        return Ok(RetrodesignPoint {
            assumed_true_effect,
            standard_error,
            alpha,
            df,
            critical_value: z,
            power: 1.0,
            type_s: Some(0.0),
            exaggeration: if df > 1.0 { Some(1.0) } else { None },
        });
    }

    let p_hi = student_t_sf(z - delta, df)?;
    let p_lo = student_t_sf(z + delta, df)?;
    let power = (p_hi + p_lo).clamp_or_lo(0.0, 1.0);
    let type_s = if power > 0.0 { Some((p_lo / power).clamp_or_lo(0.0, 0.5)) } else { None };

    let exaggeration = if df > 1.0 && power > 0.0 {
        let i_hi = integrate_shifted_tail(z - delta, delta, df)?;
        let i_lo = integrate_shifted_tail(z + delta, -delta, df)?;
        let denom = delta * power;
        let ratio = (i_hi + i_lo) / denom;
        if ratio.is_finite() { Some(ratio.max(1.0)) } else { None }
    } else {
        None
    };

    Ok(RetrodesignPoint { assumed_true_effect, standard_error, alpha, df, critical_value: z, power, type_s, exaggeration })
}

/// Evaluate [`retrodesign`] over an evenly spaced grid on `[d_min, d_max]`.
///
/// # Errors
/// Returns [`StatsError::InvalidParameter`] if bounds are non-finite, `d_min > d_max`, or any
/// design parameter is invalid.
pub fn retrodesign_range(
    d_min: f64,
    d_max: f64,
    steps: usize,
    standard_error: f64,
    alpha: f64,
    df: f64,
) -> Result<Vec<RetrodesignPoint>, StatsError> {
    if !d_min.is_finite() {
        return Err(StatsError::InvalidParameter { name: "assumed_true_effect_min", value: d_min });
    }
    if !d_max.is_finite() {
        return Err(StatsError::InvalidParameter { name: "assumed_true_effect_max", value: d_max });
    }
    if d_min > d_max {
        return Err(StatsError::InvalidParameter { name: "assumed_true_effect_range", value: d_min - d_max });
    }
    let count = if (d_max - d_min).abs() == 0.0 { 1 } else { steps.clamp_or_lo(2, MAX_RANGE_SWEEP_POINTS) };
    let mut out = Vec::with_capacity(count);
    for idx in 0..count {
        let d = if count == 1 {
            d_min
        } else if idx + 1 == count {
            d_max
        } else {
            let frac = (idx as f64) / ((count - 1) as f64);
            d_min + frac * (d_max - d_min)
        };
        out.push(retrodesign(d, standard_error, alpha, df)?);
    }
    Ok(out)
}

/// Closed-form shifted-tail first-moment integral `int_b^{+inf} (t + shift) * f_df(t) dt`
/// for `df > 1` (including `df = +inf` normal limit), avoiding quadrature tail truncation when
/// `1 < df < 1.1` (CB-819).
///
/// Uses the exact antiderivative identity
/// `d/dt [ -(df / (df - 1)) * (1 + t^2 / df) * f_df(t) ] = t * f_df(t)`
/// evaluated in log-space via [`student_t_ln_pdf`].
fn integrate_shifted_tail(lower: f64, shift: f64, df: f64) -> Result<f64, StatsError> {
    if df.is_infinite() || df >= 1e12 {
        let t_term = norm_pdf(lower);
        let sf = norm_sf(lower);
        return Ok((t_term + shift * sf).max(0.0));
    }
    let ln_f = student_t_ln_pdf(lower, df)?;
    let q = lower.abs() / df.sqrt();
    let ln_one_plus_q2 = if q > 1e8 { 2.0 * q.ln() } else { (q * q).ln_1p() };
    let ln_t_term = (df / (df - 1.0)).ln() + ln_one_plus_q2 + ln_f;
    let t_term = if ln_t_term.is_finite() { ln_t_term.exp() } else { 0.0 };
    let sf = student_t_sf(lower, df)?;
    Ok((t_term + shift * sf).max(0.0))
}

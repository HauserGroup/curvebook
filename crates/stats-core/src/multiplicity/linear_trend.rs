//! Post-hoc polynomial linear trend test across ordered groups.
//!
//! # References
//!
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum Associates.
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall.

use curvebook_math::SafeClamp;
use curvebook_math::dist::f_sf;
use curvebook_math::sum::NeumaierSum;
use serde::{Deserialize, Serialize};

use super::types::GroupComparisonInput;
use crate::error::StatsError;

/// Post-hoc linear trend test across ordered groups (Maxwell & Delaney 2004).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LinearTrendResult {
    /// Single-degree-of-freedom sum of squares explained by the equally spaced linear contrast across group means.
    pub ss_trend: f64,
    /// Numerator degrees of freedom (`1.0`).
    pub df_trend: f64,
    /// Residual denominator degrees of freedom copied from the omnibus ANOVA error term.
    pub df_error: f64,
    /// Contrast *F*-ratio `ss_trend / mse` on `(1, df_error)` degrees of freedom.
    pub f_statistic: f64,
    /// Upper-tail $F(1, \text{df\_error})$ *P* value testing zero linear slope across ordered group means.
    pub p_value: f64,
    /// Least-squares slope of group means per unit integer group step `L / sum(c_i^2)`.
    pub slope_estimate: f64,
    /// Proportion of total variation explained by the linear trend (`SS_trend / (SS_between + SS_error)`), in `[0, 1]`.
    pub r_squared: f64,
}

/// Compute post-hoc linear trend test across ordered groups using pooled `mse` and `df_error`.
///
/// Single-degree-of-freedom linear contrast with equally spaced, centred coefficients
/// `c_i = i - (k - 1) / 2` (unweighted means approach): `L = sum(c_i * mean_i)`,
/// `SS_trend = L^2 / sum(c_i^2 / n_i)`, `F = SS_trend / MSE` on `(1, df_error)` df, as in the trend
/// analysis of Maxwell & Delaney (2004). `slope_estimate = L / sum(c_i^2)` is the least-squares slope
/// of the group means on group index, and `r_squared = SS_trend / (SS_between + MSE * df_error)`
/// lies in `[0, 1]`. When `mse == 0`, returns `F = +inf, p = 0` for any nonzero linear contrast
/// (`ss_trend > 0`) and `F = 0, p = 1` when `ss_trend == 0`.
pub fn linear_trend_test(groups: &[GroupComparisonInput], mse: f64, df_error: f64) -> Result<LinearTrendResult, StatsError> {
    let k = groups.len();
    if k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "linear trend test", required: 2, actual: k });
    }
    if !mse.is_finite() || mse < 0.0 || !df_error.is_finite() || df_error <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "mse_or_df", value: mse });
    }
    let center = 0.5 * ((k - 1) as f64);
    let mut num = NeumaierSum::new();
    let mut denom_ss = NeumaierSum::new();
    let mut denom_slope = NeumaierSum::new();
    let mut total_n = NeumaierSum::new();
    let mut weighted_mean_sum = NeumaierSum::new();
    for (i, g) in groups.iter().enumerate() {
        if !g.n.is_finite() || g.n <= 0.0 {
            return Err(StatsError::InvalidParameter { name: "group_n", value: g.n });
        }
        if !g.mean.is_finite() {
            return Err(StatsError::InvalidParameter { name: "group_mean", value: g.mean });
        }
        let c = (i as f64) - center;
        num.add(c * g.mean);
        denom_ss.add((c * c) / g.n);
        denom_slope.add(c * c);
        total_n.add(g.n);
        weighted_mean_sum.add(g.n * g.mean);
    }
    let l_val = num.total();
    let d_val = denom_ss.total();
    let ss_trend = if d_val > 0.0 { (l_val * l_val) / d_val } else { 0.0 };
    let grand_mean = if total_n.total() > 0.0 { weighted_mean_sum.total() / total_n.total() } else { 0.0 };
    let mut ss_between_acc = NeumaierSum::new();
    for g in groups {
        let diff = g.mean - grand_mean;
        ss_between_acc.add(g.n * diff * diff);
    }
    let ss_total_implied = ss_between_acc.total() + mse * df_error;
    let r_squared = if ss_total_implied > 0.0 { (ss_trend / ss_total_implied).clamp_or_lo(0.0, 1.0) } else { 0.0 };
    let (f_stat, p_value) = if mse > 0.0 {
        let f = ss_trend / mse;
        (f, f_sf(f, 1.0, df_error)?)
    } else if ss_trend > 0.0 {
        (f64::INFINITY, 0.0)
    } else {
        (0.0, 1.0)
    };
    let slope_estimate = if denom_slope.total() > 0.0 { l_val / denom_slope.total() } else { 0.0 };
    Ok(LinearTrendResult { ss_trend, df_trend: 1.0, df_error, f_statistic: f_stat, p_value, slope_estimate, r_squared })
}

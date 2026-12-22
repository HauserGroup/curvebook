//! Observation records, weighting schemes, box-bound projection, and cooperative abort helpers.
//!
//! References:
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.
//! - Seber, G. A. F. & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.
//! - Carroll, R. J. & Ruppert, D. (1988). *Transformation and Weighting in Regression*. Chapman & Hall.

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{FitMethod, WeightingScheme, WeightingSource};
use curvebook_math::sum::NeumaierSum;

use crate::solver::results::SolverConfig;
use curvebook_fit_models::dsl::{explicit_fit_budget_exceeded, implicit_fit_budget_exceeded, ode_fit_budget_exceeded};
use curvebook_fit_models::error::FitError;
use curvebook_fit_models::types::{DataPoint, DatasetSeries, validated_replicate_moments};

#[derive(Debug, Clone)]
pub(in crate::solver) struct ObsRecord {
    pub(in crate::solver) point: DataPoint,
    pub(in crate::solver) ds_local_idx: usize,
    pub(in crate::solver) sqrt_weight: f64,
    pub(in crate::solver) rep_n: usize,
    pub(in crate::solver) ss_within: f64,
    pub(in crate::solver) raw_ss_within: f64,
}

pub(in crate::solver) fn uses_replicate_summary_moments(config: &SolverConfig) -> bool {
    matches!(config.method, FitMethod::LeastSquares | FitMethod::PoissonDeviance) && config.weighting != WeightingScheme::ObservedSd
}

pub(in crate::solver) fn obs_replicate_count(obs: &[ObsRecord]) -> usize {
    obs.iter().map(|o| o.rep_n).sum()
}

pub(in crate::solver) fn obs_ss_within(obs: &[ObsRecord]) -> f64 {
    let mut acc = NeumaierSum::new();
    for o in obs {
        acc.add(o.ss_within);
    }
    acc.total().max(0.0)
}

pub(in crate::solver) fn clamp_to_bounds(val: f64, lb: Option<f64>, ub: Option<f64>) -> f64 {
    let mut v = if val.is_finite() { val } else { 0.0 };
    if let Some(l) = lb {
        v = v.max(l);
    }
    if let Some(u) = ub {
        v = v.min(u);
    }
    v
}

pub(in crate::solver) fn project_theta(theta: &mut [f64], bounds: &[(Option<f64>, Option<f64>)]) {
    for (v, &(lb, ub)) in theta.iter_mut().zip(bounds.iter()) {
        *v = clamp_to_bounds(*v, lb, ub);
    }
}

/// Observation weight `w_i` for weighted least squares (minimise `sum w_i (y_i - f_i)^2`).
///
/// Relative (`1/Y^2`, `1/|Y|`, `1/|Y|^k`), `1/X`, `1/X^2`, and inverse-variance (`1/SD^2`)
/// weighting follow the schemes described by Motulsky & Christopoulos (2004) and the weighted
/// least-squares framework of Seber & Wild (1989). Weights are computed from the observed
/// `Y` (not the fitted curve), and zero / non-finite denominators are rejected as
/// [`FitError::ImpossibleWeights`] rather than clamped.
pub(in crate::solver) fn compute_point_weight(pt: &DataPoint, scheme: WeightingScheme) -> Result<f64, FitError> {
    if let Some(w_exp) = pt.explicit_weight {
        if !w_exp.is_finite() || w_exp <= 0.0 {
            return Err(FitError::ImpossibleWeights { reason: "Explicit observation weight must be finite and strictly positive".to_owned() });
        }
        return Ok(w_exp);
    }
    let w = match scheme {
        WeightingScheme::None => 1.0,
        WeightingScheme::RelativeSquare => {
            if pt.y == 0.0 || !pt.y.is_finite() {
                return Err(FitError::ImpossibleWeights { reason: "1/Y^2 weighting is undefined where Y == 0".to_owned() });
            }
            1.0 / (pt.y * pt.y)
        }
        WeightingScheme::Relative => {
            if pt.y == 0.0 || !pt.y.is_finite() {
                return Err(FitError::ImpossibleWeights { reason: "1/|Y| weighting is undefined where Y == 0".to_owned() });
            }
            1.0 / pt.y.abs()
        }
        WeightingScheme::GeneralPowerY(k) => {
            if !k.is_finite() {
                return Err(FitError::ImpossibleWeights { reason: format!("General power Y exponent must be finite, got {k}") });
            }
            if !pt.y.is_finite() || (pt.y == 0.0 && k > 0.0) {
                return Err(FitError::ImpossibleWeights { reason: format!("1/|Y|^{k} weighting is undefined where Y == 0 or non-finite") });
            }
            let denom = pt.y.abs().powf(k);
            if !denom.is_finite() || denom <= 0.0 {
                return Err(FitError::ImpossibleWeights { reason: "General power Y weight underflowed or overflowed".to_owned() });
            }
            1.0 / denom
        }
        WeightingScheme::InverseX => {
            let x0 = pt.x0();
            if x0 == 0.0 || !x0.is_finite() {
                return Err(FitError::ImpossibleWeights { reason: "1/|X| weighting is undefined where X == 0".to_owned() });
            }
            1.0 / x0.abs()
        }
        WeightingScheme::InverseX2 => {
            let x0 = pt.x0();
            if x0 == 0.0 || !x0.is_finite() {
                return Err(FitError::ImpossibleWeights { reason: "1/X^2 weighting is undefined where X == 0".to_owned() });
            }
            1.0 / (x0 * x0)
        }
        WeightingScheme::ObservedSd => {
            let Some(sd) = pt.sd else {
                return Err(FitError::ImpossibleWeights { reason: "1/SD^2 weighting requires pre-summarized SD values".to_owned() });
            };
            if !sd.is_finite() || sd <= 0.0 {
                return Err(FitError::ImpossibleWeights { reason: "1/SD^2 weighting is undefined where SD <= 0".to_owned() });
            }
            1.0 / (sd * sd)
        }
    };
    if w.is_finite() && w > 0.0 { Ok(w) } else { Err(FitError::ImpossibleWeights { reason: "Weight overflowed f64 range".to_owned() }) }
}

/// Observation weight `w_i = 1 / |y_hat_i|^k` evaluated from fitted curve height `y_hat_i`
/// (Carroll & Ruppert 1988; Motulsky & Christopoulos 2004).
///
/// Returns `Err(FitError::ImpossibleWeights)` if `y_hat` is zero (for positive powers) or
/// non-finite, or if the resulting weight overflows.
pub(in crate::solver) fn compute_predicted_y_weight(y_hat: f64, scheme: WeightingScheme, explicit_weight: Option<f64>) -> Result<f64, FitError> {
    if let Some(w_exp) = explicit_weight {
        if !w_exp.is_finite() || w_exp <= 0.0 {
            return Err(FitError::ImpossibleWeights { reason: "Explicit observation weight must be finite and strictly positive".to_owned() });
        }
        return Ok(w_exp);
    }
    let w = match scheme {
        WeightingScheme::RelativeSquare => {
            if !y_hat.is_finite() || y_hat == 0.0 {
                return Err(FitError::ImpossibleWeights { reason: "1/Y_curve^2 weighting is undefined where predicted Y_hat == 0".to_owned() });
            }
            1.0 / (y_hat * y_hat)
        }
        WeightingScheme::Relative => {
            if !y_hat.is_finite() || y_hat == 0.0 {
                return Err(FitError::ImpossibleWeights { reason: "1/|Y_curve| weighting is undefined where predicted Y_hat == 0".to_owned() });
            }
            1.0 / y_hat.abs()
        }
        WeightingScheme::GeneralPowerY(k) => {
            if !k.is_finite() {
                return Err(FitError::ImpossibleWeights { reason: format!("General power Y exponent must be finite, got {k}") });
            }
            if !y_hat.is_finite() || (y_hat == 0.0 && k > 0.0) {
                return Err(FitError::ImpossibleWeights { reason: format!("1/|Y_curve|^{k} weighting is undefined where predicted Y_hat == 0") });
            }
            let denom = y_hat.abs().powf(k);
            if !denom.is_finite() || denom <= 0.0 {
                return Err(FitError::ImpossibleWeights { reason: "Curve-predicted power Y weight underflowed or overflowed".to_owned() });
            }
            1.0 / denom
        }
        _ => 1.0,
    };
    if w.is_finite() && w > 0.0 {
        Ok(w)
    } else {
        Err(FitError::ImpossibleWeights { reason: "Curve-predicted weight overflowed f64 range".to_owned() })
    }
}

/// Apply curve-predicted weights `w_i = 1 / |y_hat_i|^k` across `obs` atomically (two-phase:
/// validates every observation before committing any update), preserving `(Mean, SD, n)`
/// sufficient statistics (`sqrt_weight = sqrt(w_i * rep_n)` and `ss_within = w_i * raw_ss_within`).
///
/// Returns `false` if any predicted value yields an impossible weight (e.g., `y_hat == 0` or overflow),
/// leaving `obs` completely unmodified.
pub(in crate::solver) fn apply_predicted_y_weights(obs: &mut [ObsRecord], y_hat: &[f64], scheme: WeightingScheme) -> bool {
    if obs.len() != y_hat.len() {
        return false;
    }
    let mut staged = Vec::with_capacity(obs.len());
    for (rec, &yh) in obs.iter().zip(y_hat.iter()) {
        let Ok(w) = compute_predicted_y_weight(yh, scheme, rec.point.explicit_weight) else {
            return false;
        };
        let weighted_n = w * (rec.rep_n as f64);
        let weighted_ss_i = w * rec.raw_ss_within;
        if !weighted_n.is_finite() || weighted_n <= 0.0 || !weighted_ss_i.is_finite() {
            return false;
        }
        let sw = weighted_n.sqrt();
        if !sw.is_finite() || sw <= 0.0 {
            return false;
        }
        staged.push((sw, weighted_ss_i));
    }
    for (rec, (sw, ss_i)) in obs.iter_mut().zip(staged) {
        rec.sqrt_weight = sw;
        rec.ss_within = ss_i;
    }
    true
}

/// Reset `obs` to unweighted (`w_i = 1`, or explicit weight if set) while preserving replicate
/// summary sufficient statistics (`rep_n` and `raw_ss_within`).
pub(in crate::solver) fn reset_observations_unweighted(obs: &mut [ObsRecord]) -> Result<(), FitError> {
    for rec in obs.iter_mut() {
        let w = if let Some(w_exp) = rec.point.explicit_weight {
            if !w_exp.is_finite() || w_exp <= 0.0 {
                return Err(FitError::ImpossibleWeights { reason: "Explicit observation weight must be finite and strictly positive".to_owned() });
            }
            w_exp
        } else {
            1.0
        };
        rec.sqrt_weight = (w * (rec.rep_n as f64)).sqrt();
        rec.ss_within = w * rec.raw_ss_within;
    }
    Ok(())
}

/// Flatten datasets into active observations with verified square-root weights.
#[cfg(test)]
pub(in crate::solver) fn build_observations(
    datasets: &[DatasetSeries],
    scheme: WeightingScheme,
    honor_rep_moments: bool,
) -> Result<Vec<ObsRecord>, FitError> {
    build_observations_with_source(datasets, scheme, WeightingSource::ObservedY, honor_rep_moments)
}

/// Flatten datasets into active observations with verified square-root weights, honoring
/// [`WeightingSource::PredictedY`] (which starts unweighted and defers `1/|y_hat|^k` to IRLS).
pub(in crate::solver) fn build_observations_with_source(
    datasets: &[DatasetSeries],
    scheme: WeightingScheme,
    weighting_source: WeightingSource,
    honor_rep_moments: bool,
) -> Result<Vec<ObsRecord>, FitError> {
    let defer_predicted_y = matches!(weighting_source, WeightingSource::PredictedY)
        && matches!(scheme, WeightingScheme::RelativeSquare | WeightingScheme::Relative | WeightingScheme::GeneralPowerY(_));
    let effective_scheme = if defer_predicted_y { WeightingScheme::None } else { scheme };
    let mut obs = Vec::new();
    for (ds_local_idx, ds) in datasets.iter().enumerate() {
        let honor_ds_moments = honor_rep_moments && (effective_scheme == WeightingScheme::None || ds.is_pre_summarized);
        for pt in &ds.points {
            let (sqrt_weight, rep_n, ss_within, raw_ss_within) = if honor_ds_moments && pt.explicit_weight.is_none() {
                let w = compute_point_weight(pt, effective_scheme)?;
                let (n_f, n_u, ss_i) = validated_replicate_moments(pt)?;
                let weighted_n = w * n_f;
                let weighted_ss_i = w * ss_i;
                if !weighted_n.is_finite() || weighted_n <= 0.0 || !weighted_ss_i.is_finite() {
                    return Err(FitError::ImpossibleWeights { reason: "Weighted replicate summary moments overflowed f64 range".to_owned() });
                }
                (weighted_n.sqrt(), n_u, weighted_ss_i, ss_i)
            } else {
                let w = compute_point_weight(pt, effective_scheme)?;
                (w.sqrt(), 1, 0.0, 0.0)
            };
            obs.push(ObsRecord { point: pt.clone(), ds_local_idx, sqrt_weight, rep_n, ss_within, raw_ss_within });
        }
    }
    if obs.is_empty() {
        return Err(FitError::EmptyInput);
    }
    Ok(obs)
}

pub(in crate::solver) fn ode_budget_error() -> Option<FitError> {
    ode_fit_budget_exceeded().map(|max_steps| FitError::OdeIntegrationFailed {
        reason: format!("ODE integration step budget exceeded ({max_steps} adaptive RK45 steps per fit)"),
    })
}

pub(in crate::solver) fn implicit_budget_error() -> Option<FitError> {
    implicit_fit_budget_exceeded().map(|max_ops| FitError::ImplicitSolveFailed {
        reason: format!("implicit root-finding VM step budget exceeded ({max_ops} VM steps per fit)"),
    })
}

pub(in crate::solver) fn explicit_budget_error() -> Option<FitError> {
    explicit_fit_budget_exceeded().map(|limit| FitError::ExplicitVmBudgetExceeded { limit })
}

pub(in crate::solver) fn dsl_budget_error() -> Option<FitError> {
    ode_budget_error().or_else(implicit_budget_error).or_else(explicit_budget_error)
}

#[inline]
pub(in crate::solver) fn is_cancelled(cancelled: Option<&AtomicBool>) -> bool {
    cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

#[inline]
pub(in crate::solver) fn check_fit_abort(cancelled: Option<&AtomicBool>) -> Result<(), FitError> {
    if is_cancelled(cancelled) {
        return Err(FitError::Cancelled);
    }
    if let Some(err) = dsl_budget_error() {
        return Err(err);
    }
    Ok(())
}

#[inline]
pub(in crate::solver) fn is_hard_fit_abort(err: &FitError) -> bool {
    matches!(
        err,
        FitError::Cancelled
            | FitError::ExplicitVmBudgetExceeded { .. }
            | FitError::OdeIntegrationFailed { .. }
            | FitError::ImplicitSolveFailed { .. }
    )
}

pub(in crate::solver) fn obs_is_sweep_ordered(obs: &[ObsRecord], slot_ds: Option<usize>) -> bool {
    let mut prev: Option<(usize, f64)> = None;
    for rec in obs {
        if slot_ds.is_some_and(|d| d != rec.ds_local_idx) {
            continue;
        }
        let curr = (rec.ds_local_idx, rec.point.x0());
        if let Some(p) = prev
            && (curr.0 < p.0 || (curr.0 == p.0 && curr.1.total_cmp(&p.1).is_lt()))
        {
            return false;
        }
        prev = Some(curr);
    }
    true
}

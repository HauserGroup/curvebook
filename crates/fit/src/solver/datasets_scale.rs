//! Exact power-of-two weight rescaling helpers for tiny-scale least-squares nonlinear fits.
//!
//! When weighted responses satisfy `0 < max |sqrt(w_i) * y_i| < 1e-100`, multiplying all
//! `sqrt_weight` values by an exact power of two `2^e` shifts `weighted_ss` away from IEEE-754
//! subnormal underflow during LM, profile-CI tracing, covariance, Hougaard skewness, lack-of-fit,
//! WLS goodness-of-fit, and AICc without introducing any mantissa rounding error.

use curvebook_doc::{FitMethod, OutlierHandling};
use curvebook_math::sum::NeumaierSum;

use crate::diagnostics::{InformationCriteria, LackOfFitResult, compute_information_criteria, compute_information_criteria_scaled};
use crate::solver::inference::{information_criteria_from_poisson_ll, is_rounding_dust_residuals, predicted_y_neg_log_weight_sum};
use crate::solver::layout::ObsRecord;
use crate::solver::results::{FittedDatasetResult, SolverConfig};

/// Return an exact power-of-two multiplier `2^e` (`1.0` when not needed) for tiny-scale
/// least-squares observations (`0 < max |sqrt(w) * y| < 1e-100`).
pub(super) fn tiny_ls_weight_scale(obs: &[ObsRecord], config: &SolverConfig) -> f64 {
    if config.method != FitMethod::LeastSquares || config.uses_predicted_y_weighting() || config.effective_outlier_handling() != OutlierHandling::None
    {
        return 1.0;
    }
    let mut max_wy = 0.0_f64;
    let mut max_sw = 0.0_f64;
    for o in obs {
        if !o.sqrt_weight.is_finite() || o.sqrt_weight < 0.0 || !o.point.y.is_finite() || !o.ss_within.is_finite() || o.ss_within < 0.0 {
            return 1.0;
        }
        max_sw = max_sw.max(o.sqrt_weight);
        max_wy = max_wy.max((o.sqrt_weight * o.point.y).abs());
        if o.ss_within > 0.0 {
            max_wy = max_wy.max(o.ss_within.sqrt());
        }
    }
    if !(max_wy > 0.0 && max_wy < 1e-100 && max_sw > 0.0) {
        return 1.0;
    }
    #[allow(clippy::cast_possible_truncation)]
    let e_want = (-max_wy.log2().floor()) as i32;
    #[allow(clippy::cast_possible_truncation)]
    let e_max = (400 - max_sw.log2().ceil() as i32).max(0);
    let e = e_want.min(e_max);
    if e <= 0 { 1.0 } else { 2.0_f64.powi(e) }
}

/// Multiply every observation's `sqrt_weight` by `scale` and `ss_within` by `scale^2`.
pub(super) fn scale_obs_weights(obs: &mut [ObsRecord], scale: f64) {
    if scale != 1.0 {
        for rec in obs {
            rec.sqrt_weight *= scale;
            rec.ss_within = (rec.ss_within * scale) * scale;
        }
    }
}

/// Unscale `ss_pure_error` and `ss_lack_of_fit` back to original units when `weight_scale != 1.0`.
pub(super) fn unscale_lack_of_fit(lof: &mut Option<LackOfFitResult>, weight_scale: f64) {
    if weight_scale != 1.0
        && let Some(l) = lof
    {
        l.ss_pure_error = (l.ss_pure_error / weight_scale) / weight_scale;
        l.ss_lack_of_fit = (l.ss_lack_of_fit / weight_scale) / weight_scale;
    }
}

/// Unscale `weighted_ss` and `weighted_residuals` on dataset results back to original units.
pub(super) fn unscale_dataset_weighted_outputs(ds_results: &mut [FittedDatasetResult], weight_scale: f64) {
    if weight_scale != 1.0 {
        for ds_res in ds_results {
            ds_res.weighted_ss = (ds_res.weighted_ss / weight_scale) / weight_scale;
            for wr in &mut ds_res.weighted_residuals {
                *wr /= weight_scale;
            }
        }
    }
}

/// Recompute pooled weighted SS from already-rescaled `obs` and raw residuals so `fit_independent_datasets`
/// retains full precision for pooled WLS GOF, AICc, and lack-of-fit at tiny scales (`<= 1e-165`).
pub(super) fn recompute_scaled_weighted_ss(obs: &[ObsRecord], raw_residuals: &[f64]) -> f64 {
    let mut acc = NeumaierSum::new();
    for (rec, &r) in obs.iter().zip(raw_residuals.iter()) {
        let wr = r * rec.sqrt_weight;
        acc.add(wr * wr);
        acc.add(rec.ss_within);
    }
    acc.total().max(0.0)
}

pub(super) struct IndependentIcInputs<'a> {
    pub(super) all_obs: &'a [ObsRecord],
    pub(super) weighted_res: &'a [f64],
    pub(super) y_hat: &'a [f64],
    pub(super) weighted_ss: f64,
    pub(super) weight_scale: f64,
    pub(super) n_obs: usize,
    pub(super) k_free: usize,
    pub(super) all_poisson_ll: Option<f64>,
}

pub(super) fn compute_independent_ic(config: &SolverConfig, inputs: &IndependentIcInputs<'_>) -> (Option<f64>, Option<InformationCriteria>) {
    let &IndependentIcInputs { all_obs, weighted_res, y_hat, weighted_ss, weight_scale, n_obs, k_free, all_poisson_ll } = inputs;
    let is_robust = config.method == FitMethod::RobustCauchy;
    let pred_y_nlw = if !is_robust && config.method != FitMethod::PoissonDeviance && config.uses_predicted_y_weighting() {
        predicted_y_neg_log_weight_sum(all_obs)
    } else {
        None
    };
    let ic = if !config.likelihood_criteria_availability().is_available() {
        None
    } else if config.method == FitMethod::PoissonDeviance {
        all_poisson_ll.and_then(|ll| information_criteria_from_poisson_ll(ll, n_obs, k_free))
    } else if is_rounding_dust_residuals(all_obs, weighted_res, y_hat, weighted_ss) {
        None
    } else if weight_scale != 1.0 {
        compute_information_criteria_scaled(weighted_ss, weight_scale, n_obs, k_free).ok()
    } else {
        compute_information_criteria(weighted_ss, n_obs, k_free).ok()
    };
    (pred_y_nlw, ic)
}

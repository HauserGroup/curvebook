//! Parallelism and asymptote compatibility verification for bioassay potency ratios
//! (Finney 1978; Ritz et al. 2015; USP `<1034>`).
//!
//! References:
//! - Finney, D. J. (1978). *Statistical Method in Biological Assay*, 3rd ed. Charles Griffin.
//! - Ritz, C., Baty, F., Streibig, J. C. & Gerhard, D. (2015). Dose-response analysis using R.
//!   *PLoS ONE* 10(12), e0146021. doi:10.1371/journal.pone.0146021
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and
//!   Nonlinear Regression*. Oxford University Press.
//! - United States Pharmacopeia (USP) `<1034>` *Analysis of Biological Assays*.

use std::sync::atomic::AtomicBool;

use curvebook_doc::{FitMethod, ParameterRule, ParameterScope};
use curvebook_math::SafeClamp;
use curvebook_math::dist::{f_sf, norm_sf, student_t_sf};

use super::ParallelismTestSummary;
use crate::solver::datasets::fit_single_or_shared;
use crate::solver::layout::{ObsRecord, ParamBinding, ParameterLayout, find_param_index};
use crate::solver::results::{NonlinearFitResult, SolverConfig};
use curvebook_fit_models::library::ParametricModel;
use curvebook_fit_models::types::{DatasetSeries, HookContext};

pub(super) fn is_hill_slope_parameter(param_name: &str) -> bool {
    let lower = param_name.trim().to_ascii_lowercase();
    lower == "hillslope" || lower == "hill_slope" || lower == "nh" || lower == "nh1" || lower == "nh2"
}

pub(super) fn is_asymptote_parameter(param_name: &str) -> bool {
    let lower = param_name.trim().to_ascii_lowercase();
    lower == "top" || lower == "bottom" || lower == "ymax" || lower == "ymin"
}

/// Returns `true` when the model defines a Hill-slope parameter that is constrained to a single
/// globally shared free slot across all active curves.
pub(super) fn is_slope_shared_by_constraint(model: &dyn ParametricModel, layout: &ParameterLayout) -> bool {
    let param_names = model.param_names();
    let Some(slope_p_idx) = param_names.iter().position(|p| is_hill_slope_parameter(p)) else {
        return false;
    };
    let mut distinct_free_slots = Vec::new();
    let mut all_free = true;
    for ds_row in &layout.bindings {
        match ds_row.get(slope_p_idx) {
            Some(ParamBinding::Free(slot)) => {
                if !distinct_free_slots.contains(slot) {
                    distinct_free_slots.push(*slot);
                }
            }
            _ => {
                all_free = false;
            }
        }
    }
    all_free && distinct_free_slots.len() == 1 && layout.bindings.len() >= 2
}

struct PairwiseWaldCheck<'a> {
    joint_fit: &'a NonlinearFitResult,
    slot_a: usize,
    slot_b: usize,
    val_a: f64,
    val_b: f64,
    alpha: f64,
    is_poisson: bool,
    rel_scale: f64,
}

fn pairwise_wald_differs(chk: &PairwiseWaldCheck<'_>) -> bool {
    let diff = chk.val_b - chk.val_a;
    let cov = &chk.joint_fit.covariance.covariance_matrix;
    let cov_aa = cov.get(chk.slot_a).and_then(|r| r.get(chk.slot_a)).copied().unwrap_or(f64::NAN);
    let cov_bb = cov.get(chk.slot_b).and_then(|r| r.get(chk.slot_b)).copied().unwrap_or(f64::NAN);
    let cov_ab = cov.get(chk.slot_a).and_then(|r| r.get(chk.slot_b)).copied().unwrap_or(f64::NAN);
    let var_d = cov_aa + cov_bb - 2.0 * cov_ab;

    if !chk.joint_fit.is_robust_cauchy() && var_d.is_finite() && var_d > 0.0 && (chk.is_poisson || chk.joint_fit.df > 0) {
        let stat = (diff / var_d.sqrt()).abs();
        let p_val = if chk.is_poisson {
            Some((2.0 * norm_sf(stat)).clamp_or_lo(0.0, 1.0))
        } else {
            student_t_sf(stat, chk.joint_fit.df as f64).ok().map(|p| (2.0 * p).clamp_or_lo(0.0, 1.0))
        };
        p_val.is_some_and(|p| p < chk.alpha)
    } else {
        let denom = chk.rel_scale.max(chk.val_a.abs()).max(chk.val_b.abs());
        denom > 0.0 && (diff.abs() / denom) > 0.15
    }
}

/// Detect statistically significant slope non-parallelism between curves `ds_a` and `ds_b`
/// when `HillSlope` is unshared (`SP6.2`).
pub(super) fn detect_non_parallel_warning(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    joint_fit: &NonlinearFitResult,
    ds_a: usize,
    ds_b: usize,
    alpha: f64,
    is_poisson: bool,
) -> Option<String> {
    let param_names = model.param_names();
    let slope_p_idx = param_names.iter().position(|p| is_hill_slope_parameter(p))?;
    let slot_a = match layout.bindings.get(ds_a).and_then(|r| r.get(slope_p_idx)) {
        Some(ParamBinding::Free(s)) => *s,
        _ => return None,
    };
    let slot_b = match layout.bindings.get(ds_b).and_then(|r| r.get(slope_p_idx)) {
        Some(ParamBinding::Free(s)) => *s,
        _ => return None,
    };
    if slot_a == slot_b {
        return None;
    }
    let ds_a_rec = joint_fit.datasets.get(ds_a)?;
    let ds_b_rec = joint_fit.datasets.get(ds_b)?;
    let h_a = ds_a_rec.params.get(slope_p_idx).copied()?;
    let h_b = ds_b_rec.params.get(slope_p_idx).copied()?;
    if !h_a.is_finite() || !h_b.is_finite() {
        return None;
    }

    if pairwise_wald_differs(&PairwiseWaldCheck { joint_fit, slot_a, slot_b, val_a: h_a, val_b: h_b, alpha, is_poisson, rel_scale: 1e-12 }) {
        let lbl_a = &ds_a_rec.label;
        let lbl_b = &ds_b_rec.label;
        let slope_name = param_names.get(slope_p_idx)?;
        Some(format!(
            "Non-parallel curves ({lbl_a} vs {lbl_b}: {slope_name} = {h_a:.3} vs {h_b:.3}): relative potency depends on response level and is not constant across the curve."
        ))
    } else {
        None
    }
}

/// Detect statistically significant asymptote (`Top` and/or `Bottom`) incompatibility between
/// curves `ds_a` and `ds_b` when asymptotes are unshared (e.g., partial agonist vs full agonist).
pub(super) fn detect_asymptote_mismatch_warning(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    joint_fit: &NonlinearFitResult,
    ds_a: usize,
    ds_b: usize,
    alpha: f64,
    is_poisson: bool,
) -> Option<String> {
    let param_names = model.param_names();
    let ds_a_rec = joint_fit.datasets.get(ds_a)?;
    let ds_b_rec = joint_fit.datasets.get(ds_b)?;

    // Compute curve span scale so small baseline differences near 0 are judged relative to span
    // whenever variance is unavailable (exact zero-residual or robust mode).
    let span_scale = {
        let top_idx = param_names.iter().position(|p| p.eq_ignore_ascii_case("top") || p.eq_ignore_ascii_case("ymax"));
        let bot_idx = param_names.iter().position(|p| p.eq_ignore_ascii_case("bottom") || p.eq_ignore_ascii_case("ymin"));
        match (top_idx, bot_idx) {
            (Some(ti), Some(bi)) => {
                let sa = match (ds_a_rec.params.get(ti), ds_a_rec.params.get(bi)) {
                    (Some(&t), Some(&b)) if t.is_finite() && b.is_finite() => (t - b).abs(),
                    _ => 0.0,
                };
                let sb = match (ds_b_rec.params.get(ti), ds_b_rec.params.get(bi)) {
                    (Some(&t), Some(&b)) if t.is_finite() && b.is_finite() => (t - b).abs(),
                    _ => 0.0,
                };
                sa.max(sb).max(1e-12)
            }
            _ => 1e-12,
        }
    };

    let mut mismatched: Vec<String> = Vec::new();
    for (p_idx, pname) in param_names.iter().enumerate() {
        if !is_asymptote_parameter(pname) {
            continue;
        }
        let Some(ParamBinding::Free(slot_a)) = layout.bindings.get(ds_a).and_then(|r| r.get(p_idx)) else {
            continue;
        };
        let Some(ParamBinding::Free(slot_b)) = layout.bindings.get(ds_b).and_then(|r| r.get(p_idx)) else {
            continue;
        };
        if slot_a == slot_b {
            continue;
        }
        let Some(&v_a) = ds_a_rec.params.get(p_idx).filter(|v| v.is_finite()) else {
            continue;
        };
        let Some(&v_b) = ds_b_rec.params.get(p_idx).filter(|v| v.is_finite()) else {
            continue;
        };
        if pairwise_wald_differs(&PairwiseWaldCheck {
            joint_fit,
            slot_a: *slot_a,
            slot_b: *slot_b,
            val_a: v_a,
            val_b: v_b,
            alpha,
            is_poisson,
            rel_scale: span_scale,
        }) {
            mismatched.push(format!("{pname} = {v_a:.3} vs {v_b:.3}"));
        }
    }

    if mismatched.is_empty() {
        None
    } else {
        let lbl_a = &ds_a_rec.label;
        let lbl_b = &ds_b_rec.label;
        let detail = mismatched.join("; ");
        Some(format!(
            "Mismatched curve asymptotes ({lbl_a} vs {lbl_b}: {detail}): relative EC50 compares half-maximal relative responses at different ceilings/baselines (e.g., partial vs full agonist) rather than a constant potency ratio across response levels."
        ))
    }
}

pub(super) struct ParallelismFTestCtx<'a> {
    pub(super) model: &'a dyn ParametricModel,
    pub(super) active_datasets: &'a [DatasetSeries],
    pub(super) hooks: &'a HookContext<'a>,
    pub(super) joint_cfg: &'a SolverConfig,
    pub(super) layout: &'a ParameterLayout,
    pub(super) obs: &'a [ObsRecord],
    pub(super) joint_fit: &'a NonlinearFitResult,
    pub(super) exact_zero_var: bool,
    pub(super) alpha: f64,
    pub(super) cancelled: Option<&'a AtomicBool>,
}

/// Run the joint nested extra-sum-of-squares *F*-test of common `HillSlope` across curves
/// (shared-slope null fit vs free-slope joint fit; Finney 1978; USP `<1034>`).
///
/// Guarded for strict model nesting (Pitfall #19): requires least-squares (non-Poisson,
/// non-Robust, non-PredictedY IRLS), converged joint fit with `df > 0`, positive non-dust
/// residual variance, identical observation count (same ROUT inlier subset), and
/// `df_shared > df_free`.
pub(super) fn compute_joint_parallelism_f_test(ctx: &ParallelismFTestCtx<'_>) -> Option<ParallelismTestSummary> {
    let ParallelismFTestCtx { model, active_datasets, hooks, joint_cfg, layout, obs, joint_fit, exact_zero_var, alpha, cancelled } = *ctx;

    if joint_fit.is_robust_cauchy()
        || joint_cfg.method == FitMethod::PoissonDeviance
        || joint_cfg.uses_predicted_y_weighting()
        || !joint_fit.status.is_converged_or_ambiguous()
        || joint_fit.df == 0
        || exact_zero_var
        || !joint_fit.weighted_ss.is_finite()
        || joint_fit.weighted_ss <= 0.0
    {
        return None;
    }

    let param_names = model.param_names();
    let slope_p_idx = param_names.iter().position(|p| is_hill_slope_parameter(p))?;
    let slope_name = param_names.get(slope_p_idx)?.clone();

    // Require every active curve to have a free slope binding with at least 2 distinct slots.
    // Mixing `PerDatasetConstant` on one curve with free slopes on others would un-fix the
    // constant curve under `SharedGlobal`, breaking strict model nesting (Pitfall #19).
    let mut distinct_free_slots = Vec::new();
    for ds_row in &layout.bindings {
        match ds_row.get(slope_p_idx) {
            Some(ParamBinding::Free(slot)) => {
                if !distinct_free_slots.contains(slot) {
                    distinct_free_slots.push(*slot);
                }
            }
            _ => return None,
        }
    }
    if distinct_free_slots.len() < 2 {
        return None;
    }

    // Build nested null configuration sharing the slope parameter globally while keeping every
    // other rule, relational constraint, and observation (including ROUT inliers) identical.
    let mut shared_cfg = joint_cfg.clone();
    // Since `obs` is already the post-ROUT inlier subset, disable re-running ROUT inside the
    // nested shared fit so both fits evaluate the exact same observation set (Pitfall #19).
    shared_cfg.method = FitMethod::LeastSquares;
    shared_cfg.outlier_handling = curvebook_doc::OutlierHandling::None;
    if let Some(existing) = shared_cfg.parameter_rules.iter_mut().find(|r| find_param_index(param_names, &r.name) == Some(slope_p_idx)) {
        existing.scope = ParameterScope::SharedGlobal;
    } else {
        shared_cfg.parameter_rules.push(ParameterRule {
            name: slope_name.clone(),
            scope: ParameterScope::SharedGlobal,
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        });
    }

    let shared_layout =
        ParameterLayout::build_with_constraints(model, active_datasets, hooks, &shared_cfg.parameter_rules, &shared_cfg.relational_constraints)
            .ok()?;
    let shared_fit = fit_single_or_shared(model, active_datasets, &shared_cfg, shared_layout, obs.to_vec(), cancelled).ok()?;

    if !shared_fit.status.is_converged_or_ambiguous()
        || shared_fit.n_obs != joint_fit.n_obs
        || shared_fit.df <= joint_fit.df
        || !shared_fit.weighted_ss.is_finite()
    {
        return None;
    }

    let df_num = shared_fit.df - joint_fit.df;
    let df_den = joint_fit.df;
    let ss_shared = shared_fit.weighted_ss;
    let ss_free = joint_fit.weighted_ss;

    let delta_ss = if ss_shared >= ss_free {
        ss_shared - ss_free
    } else if (ss_free - ss_shared) <= 1e-6 * ss_free.max(f64::MIN_POSITIVE) {
        0.0
    } else {
        // Unconstrained fit failed to beat the nested constrained fit (local minimum); withhold
        // F-test rather than emitting a negative F statistic (Pitfall #19).
        return None;
    };

    let f_stat = (delta_ss / (df_num as f64)) / (ss_free / (df_den as f64));
    if !f_stat.is_finite() || f_stat < 0.0 {
        return None;
    }
    let p_value = f_sf(f_stat, df_num as f64, df_den as f64).ok()?.clamp_or_lo(0.0, 1.0);
    Some(ParallelismTestSummary { slope_parameter: slope_name, f_stat, df_num, df_den, p_value, parallel_at_alpha: p_value >= alpha })
}

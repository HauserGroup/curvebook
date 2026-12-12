//! Profile-likelihood confidence intervals by re-fitting with one parameter held fixed.
//!
//! References:
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Seber, G. A. F. & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.

use std::sync::atomic::AtomicBool;

use crate::diagnostics::ProfileStep;
use crate::error::FitStatus;
use crate::library::ParametricModel;
use crate::solver::inference::obs_y_ss;
use crate::solver::irls::{PoissonStepHalvingInput, assign_poisson_irls_weights, poisson_deviance, poisson_deviance_step_halving};
use crate::solver::layout::{ObsRecord, ParameterLayout, is_cancelled, project_theta};
use crate::solver::lm::{
    LmDampWorkspace, LmStepContext, LmSubproblemFactor, TrStepOutcome, compute_jacobian_subset_ordered, compute_sweep_order, eval_residuals,
    eval_residuals_with_domain_ordered, project_tr_trial, quadratic_pred_num, scaled_l2_norm, stalled_lm_status, update_lm_diag_and_projected_grad,
    update_lm_diag_and_projected_grad_with_layout, update_tr_radius_more,
};

pub(in crate::solver) struct ReducedLmState {
    pub(in crate::solver) y_hat: Vec<f64>,
    pub(in crate::solver) ss_curr: f64,
    pub(in crate::solver) converged: bool,
}

#[allow(clippy::too_many_arguments)]
pub(in crate::solver) fn run_reduced_lm_with_domain(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &[ObsRecord],
    work: &mut [f64],
    map_indices: &[usize],
    full_bounds: &[(Option<f64>, Option<f64>)],
    max_iters: usize,
    require_positive_mean: bool,
    cancelled: Option<&AtomicBool>,
) -> Option<ReducedLmState> {
    if is_cancelled(cancelled) {
        return None;
    }
    let sub_k = map_indices.len();
    let use_rel_layout = layout.has_relational && sub_k == layout.k_free() && map_indices.iter().enumerate().all(|(i, &m)| i == m);
    let sub_bounds: Vec<(Option<f64>, Option<f64>)> = map_indices.iter().map(|&i| full_bounds[i]).collect();
    let mut sub_theta: Vec<f64> = map_indices.iter().map(|&i| work[i]).collect();
    if use_rel_layout {
        layout.project_u_feasible(&mut sub_theta);
    } else {
        project_theta(&mut sub_theta, &sub_bounds);
    }

    let ftol = 1e-12_f64;
    let xtol = 1e-12_f64;
    let gtol = 1e-11_f64;
    let stall_gtol = 1e-4_f64;
    let y_norm = obs_y_ss(obs).sqrt();

    let mut diag = vec![0.0_f64; sub_k];
    let mut delta = 0.0_f64;
    let mut iter = 0_usize;
    let mut last_max_g_cos = f64::INFINITY;
    let sweep_order = compute_sweep_order(obs);
    let sweep_ref = sweep_order.as_deref();
    let mut lm_ws = LmDampWorkspace::new(obs.len(), sub_k).ok()?;
    for (&orig, &v) in map_indices.iter().zip(sub_theta.iter()) {
        work[orig] = v;
    }
    let (mut w_res, mut y_hat, mut ss_curr) =
        eval_residuals_with_domain_ordered(model, layout, obs, work, require_positive_mean, sweep_ref, cancelled)?;

    while iter < max_iters {
        if is_cancelled(cancelled) {
            return None;
        }
        for (&orig, &v) in map_indices.iter().zip(sub_theta.iter()) {
            work[orig] = v;
        }
        // Compute only the active nuisance columns without perturbing held-fixed parameters (`AUD-03-10`).
        let j_sub = compute_jacobian_subset_ordered(model, layout, obs, work, &y_hat, full_bounds, map_indices, sweep_ref, cancelled)?;
        if ss_curr == 0.0 {
            return Some(ReducedLmState { y_hat, ss_curr, converged: true });
        }
        let max_g_cos = if use_rel_layout {
            update_lm_diag_and_projected_grad_with_layout(layout, &j_sub, &w_res, &sub_theta, &sub_bounds, ss_curr, &mut diag)
        } else {
            update_lm_diag_and_projected_grad(&j_sub, &w_res, &sub_theta, &sub_bounds, ss_curr, &mut diag)
        };
        last_max_g_cos = max_g_cos;
        if max_g_cos <= gtol {
            return Some(ReducedLmState { y_hat, ss_curr, converged: true });
        }
        if iter == 0 {
            let theta_scale = scaled_l2_norm(&diag, &sub_theta);
            delta = 10.0 * if theta_scale > 0.0 { theta_scale } else { 1.0 };
        }

        let Ok(factor) = LmSubproblemFactor::new(&j_sub, &w_res, &diag) else {
            break;
        };

        let mut accepted = false;
        let mut lam = 0.0_f64;
        for _ in 0..25 {
            if is_cancelled(cancelled) {
                return None;
            }
            let Ok((step, lam_u)) = factor.solve(&diag, delta, lam, &mut lm_ws) else {
                break;
            };
            lam = lam_u;
            let ctx = LmStepContext { j_mat: &j_sub, w_res: &w_res, diag: &diag, theta: &sub_theta };
            let rel_layout = use_rel_layout.then_some(layout);
            let Ok((trial, actual_step, p_norm)) = project_tr_trial(&ctx, rel_layout, &step, &sub_bounds, delta, &mut lam) else {
                break;
            };
            if iter == 0 && p_norm > 0.0 {
                delta = delta.min(p_norm);
            }

            let pred_num = quadratic_pred_num(&j_sub, &w_res, &actual_step).max(0.0);
            let pred_red = if ss_curr > 0.0 { pred_num / ss_curr } else { 0.0 };

            for (&orig, &v) in map_indices.iter().zip(trial.iter()) {
                work[orig] = v;
            }
            let trial_eval = eval_residuals_with_domain_ordered(model, layout, obs, work, require_positive_mean, sweep_ref, cancelled);
            let act_red = match &trial_eval {
                Some((_, _, ss_t)) if *ss_t < ss_curr => 1.0 - *ss_t / ss_curr,
                _ => -1.0,
            };
            let rho = if pred_red > 0.0 && trial_eval.is_some() {
                act_red / pred_red
            } else if act_red > 0.0 {
                1.0
            } else {
                -1.0
            };

            let ss_trial_val = trial_eval.as_ref().map(|(_, _, ss_t)| *ss_t);
            let outcome = TrStepOutcome { actual_step: &actual_step, p_norm, ss_curr, ss_trial: ss_trial_val, rho };
            update_tr_radius_more(&ctx, &outcome, &mut delta, &mut lam);

            if rho >= 1e-4
                && let Some((r_t, y_t, ss_t)) = trial_eval
            {
                sub_theta = trial;
                w_res = r_t;
                y_hat = y_t;
                ss_curr = ss_t;
                iter += 1;
                accepted = true;
                let raw_xnorm = scaled_l2_norm(&diag, &sub_theta);
                let x_norm = if raw_xnorm > 0.0 { raw_xnorm } else { 1.0 };
                if (act_red.abs() <= ftol && pred_red <= ftol && rho <= 2.0) || p_norm <= xtol * x_norm {
                    for (&orig, &v) in map_indices.iter().zip(sub_theta.iter()) {
                        work[orig] = v;
                    }
                    return Some(ReducedLmState { y_hat, ss_curr, converged: true });
                }
                break;
            }

            let raw_xnorm = scaled_l2_norm(&diag, &sub_theta);
            let x_norm = if raw_xnorm > 0.0 { raw_xnorm } else { 1.0 };
            if p_norm <= xtol * x_norm || delta <= 1e-15 * x_norm {
                for (&orig, &v) in map_indices.iter().zip(sub_theta.iter()) {
                    work[orig] = v;
                }
                let converged = stalled_lm_status(max_g_cos, ss_curr, y_norm, stall_gtol) == FitStatus::Converged;
                return Some(ReducedLmState { y_hat, ss_curr, converged });
            }
        }
        if !accepted {
            break;
        }
    }
    for (&orig, &v) in map_indices.iter().zip(sub_theta.iter()) {
        work[orig] = v;
    }
    let converged = iter < max_iters && stalled_lm_status(last_max_g_cos, ss_curr, y_norm, stall_gtol) == FitStatus::Converged;
    Some(ReducedLmState { y_hat, ss_curr, converged })
}

pub(in crate::solver) fn check_profile_fixed_param(
    layout: &ParameterLayout,
    fixed_idx: usize,
    fixed_val: f64,
) -> Option<Vec<(Option<f64>, Option<f64>)>> {
    let k = layout.k_free();
    if k == 0 || fixed_idx >= k || !fixed_val.is_finite() {
        return None;
    }
    let full_bounds = layout.bounds();
    if let Some(lb) = full_bounds[fixed_idx].0
        && fixed_val < lb
    {
        return None;
    }
    if let Some(ub) = full_bounds[fixed_idx].1
        && fixed_val > ub
    {
        return None;
    }
    Some(full_bounds)
}

enum ProfileLayout<'a> {
    Borrowed(&'a ParameterLayout),
    Owned(Box<ParameterLayout>),
}

impl ProfileLayout<'_> {
    fn as_ref(&self) -> &ParameterLayout {
        match self {
            Self::Borrowed(layout) => layout,
            Self::Owned(layout) => layout,
        }
    }
}

/// Unified setup for profile-likelihood subproblems across relational (`fix_slots_for_profile`
/// sub-layout + `u_to_theta` scatter) and non-relational (masked full-layout) parameterizations.
struct ProfileTarget<'a> {
    eval_layout: ProfileLayout<'a>,
    params: Vec<f64>,
    map_indices: Vec<usize>,
    bounds: Vec<(Option<f64>, Option<f64>)>,
    relational_scatter: Option<(Vec<f64>, Vec<usize>)>,
}

impl<'a> ProfileTarget<'a> {
    fn new(layout: &'a ParameterLayout, seed: &[f64], fixed_idx: usize, fixed_val: f64, extra_fixed: &[usize]) -> Option<Self> {
        if layout.has_relational {
            let (sub_layout, new_to_old) = layout.fix_slots_for_profile(fixed_idx, fixed_val, extra_fixed, seed)?;
            let sub_k = sub_layout.k_free();
            let mut out_theta = seed.to_vec();
            out_theta[fixed_idx] = fixed_val;
            let params = if sub_k == 0 { Vec::new() } else { sub_layout.u_init() };
            let bounds = if sub_k == 0 { Vec::new() } else { sub_layout.u_bounds() };
            let map_indices: Vec<usize> = (0..sub_k).collect();
            Some(Self {
                eval_layout: ProfileLayout::Owned(Box::new(sub_layout)),
                params,
                map_indices,
                bounds,
                relational_scatter: Some((out_theta, new_to_old)),
            })
        } else {
            let full_bounds = check_profile_fixed_param(layout, fixed_idx, fixed_val)?;
            let k = layout.k_free();
            let mut work = seed.to_vec();
            work[fixed_idx] = fixed_val;
            let map_indices: Vec<usize> = (0..k).filter(|&i| i != fixed_idx && !extra_fixed.contains(&i)).collect();
            Some(Self { eval_layout: ProfileLayout::Borrowed(layout), params: work, map_indices, bounds: full_bounds, relational_scatter: None })
        }
    }

    fn into_full_theta(self) -> Vec<f64> {
        match self.relational_scatter {
            Some((mut out_theta, new_to_old)) => {
                if !self.params.is_empty() {
                    let sub_theta = self.eval_layout.as_ref().u_to_theta(&self.params);
                    for (&orig_i, &v) in new_to_old.iter().zip(sub_theta.iter()) {
                        out_theta[orig_i] = v;
                    }
                }
                out_theta
            }
            None => self.params,
        }
    }
}

/// Optimize the remaining free nuisance parameters with `theta[fixed_idx] = fixed_val` (and any
/// `extra_fixed` unstable indices from greedy Hessian reduction) held constant.
///
/// Returns the profile sum of squares `S~(theta_k)` of Bates & Watts (1988) along with
/// reduced-LM convergence status via [`run_reduced_lm_with_domain`] (Moré 1978 trust-region
/// gain-ratio step acceptance and `ftol`/`xtol`/`gtol` stopping).
#[allow(clippy::too_many_arguments)]
pub(in crate::solver) fn solve_profile_subproblem(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &[ObsRecord],
    seed: &[f64],
    fixed_idx: usize,
    fixed_val: f64,
    extra_fixed: &[usize],
    ss_within: f64,
    cancelled: Option<&AtomicBool>,
) -> Option<ProfileStep> {
    if is_cancelled(cancelled) {
        return None;
    }
    let mut target = ProfileTarget::new(layout, seed, fixed_idx, fixed_val, extra_fixed)?;
    if target.map_indices.is_empty() {
        let (_, _, ss) = eval_residuals(model, target.eval_layout.as_ref(), obs, &target.params)?;
        return Some(ProfileStep { objective: ss + ss_within, theta: target.into_full_theta(), converged: true });
    }
    let state = run_reduced_lm_with_domain(
        model,
        target.eval_layout.as_ref(),
        obs,
        &mut target.params,
        &target.map_indices,
        &target.bounds,
        200,
        false,
        cancelled,
    )?;
    Some(ProfileStep { objective: state.ss_curr + ss_within, theta: target.into_full_theta(), converged: state.converged })
}

/// Optimize the remaining free nuisance parameters under Poisson deviance with `theta[fixed_idx] = fixed_val`
/// (and any `extra_fixed` unstable indices) held constant via reduced IRLS + deviance monotonicity guard.
#[allow(clippy::too_many_arguments)]
pub(in crate::solver) fn solve_profile_subproblem_poisson(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &[ObsRecord],
    seed: &[f64],
    fixed_idx: usize,
    fixed_val: f64,
    extra_fixed: &[usize],
    cancelled: Option<&AtomicBool>,
) -> Option<ProfileStep> {
    if is_cancelled(cancelled) {
        return None;
    }
    let mut target = ProfileTarget::new(layout, seed, fixed_idx, fixed_val, extra_fixed)?;
    let sweep_order = compute_sweep_order(obs);
    let sweep_ref = sweep_order.as_deref();
    let (_, mut curr_y_hat, _) =
        eval_residuals_with_domain_ordered(model, target.eval_layout.as_ref(), obs, &target.params, true, sweep_ref, cancelled)?;
    if target.map_indices.is_empty() {
        let dev = poisson_deviance(obs, &curr_y_hat)?;
        return Some(ProfileStep { objective: dev, theta: target.into_full_theta(), converged: true });
    }

    let mut work_obs = obs.to_vec();
    let mut curr_dev = poisson_deviance(&work_obs, &curr_y_hat)?;
    let mut irls_converged = false;
    let active_indices = target.relational_scatter.is_none().then_some(target.map_indices.as_slice());

    for _ in 0..20 {
        if is_cancelled(cancelled) {
            return None;
        }
        if assign_poisson_irls_weights(&mut work_obs, &curr_y_hat).is_err() {
            return None;
        }
        let mut trial = target.params.clone();
        let Some(state) = run_reduced_lm_with_domain(
            model,
            target.eval_layout.as_ref(),
            &work_obs,
            &mut trial,
            &target.map_indices,
            &target.bounds,
            80,
            true,
            cancelled,
        ) else {
            irls_converged = false;
            break;
        };
        if let Some(next_dev) = poisson_deviance(&work_obs, &state.y_hat)
            && next_dev <= curr_dev
        {
            let rel_change = (curr_dev - next_dev).abs() / curr_dev.max(1.0);
            target.params = trial;
            curr_y_hat = state.y_hat;
            curr_dev = next_dev;
            if rel_change < 1e-10 && state.converged {
                irls_converged = true;
                break;
            }
            continue;
        }
        // Step-halving line search on IRLS step if linearization briefly overshot deviance.
        let halving_in = PoissonStepHalvingInput {
            model,
            layout: target.eval_layout.as_ref(),
            work_obs: &work_obs,
            curr_theta: &target.params,
            trial_theta: &trial,
            active_indices,
            bounds: &target.bounds,
            curr_dev,
            sweep_order: sweep_ref,
            cancelled,
        };
        if let Some(hit) = poisson_deviance_step_halving(&halving_in) {
            let rel_change = (curr_dev - hit.deviance).abs() / curr_dev.max(1.0);
            target.params = hit.theta;
            curr_y_hat = hit.y_hat;
            curr_dev = hit.deviance;
            if rel_change < 1e-10 && state.converged {
                irls_converged = true;
                break;
            }
            continue;
        }
        // Only declare convergence on unimproved step when the trial step is genuinely stationary
        // (small parameter change), not on a large unimproved deviance overshoot (`AUD-03-25`).
        if state.converged {
            let theta_scale = target.map_indices.iter().map(|&idx| target.params[idx].abs().max(trial[idx].abs())).fold(0.0_f64, f64::max);
            let abs_floor = (1e-8 * theta_scale).max(1e-12);
            let max_step = target
                .map_indices
                .iter()
                .map(|&idx| (trial[idx] - target.params[idx]).abs() / target.params[idx].abs().max(trial[idx].abs()).max(abs_floor))
                .fold(0.0_f64, f64::max);
            if max_step < 1e-8 {
                irls_converged = true;
            }
        }
        break;
    }
    poisson_deviance(&work_obs, &curr_y_hat).map(|dev| ProfileStep { objective: dev, theta: target.into_full_theta(), converged: irls_converged })
}

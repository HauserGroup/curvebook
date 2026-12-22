//! Profile-likelihood confidence intervals by re-fitting with one parameter held fixed.
//!
//! References:
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Seber, G. A. F. & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.

use curvebook_math::linalg::DenseMatrix;

use crate::diagnostics::ProfileStep;
use crate::solver::inference::obs_y_ss;
use crate::solver::irls::{PoissonStepHalvingSpec, assign_poisson_irls_weights, poisson_deviance, poisson_deviance_step_halving_reduced};
use crate::solver::layout::{ObsRecord, ParameterLayout, SolverEvalCtx, is_cancelled, project_theta};
use crate::solver::lm::{
    LmDampWorkspace, LmStepContext, LmSubproblemFactor, TrLoopScratch, TrStepOutcome, compute_jacobian_subset_ordered, compute_sweep_order,
    eval_residuals_into_with_domain_ordered, eval_residuals_with_domain_ordered, project_tr_trial, scaled_l2_norm, stalled_lm_status,
    update_lm_diag_and_projected_grad, update_lm_diag_and_projected_grad_with_layout, update_tr_radius_more,
};
use curvebook_fit_models::error::FitStatus;

pub(in crate::solver) struct ReducedLmState {
    pub(in crate::solver) y_hat: Vec<f64>,
    pub(in crate::solver) ss_curr: f64,
    pub(in crate::solver) converged: bool,
}

/// Whether a reduced subproblem spans every free `u`-coordinate of a relational layout in
/// identity order, so projection and projected-gradient tests must honour the layout's
/// relational inequality constraints rather than plain box bounds.
fn reduced_uses_relational_layout(layout: &ParameterLayout, map_indices: &[usize]) -> bool {
    layout.has_relational && map_indices.len() == layout.k_free() && map_indices.iter().enumerate().all(|(i, &m)| i == m)
}

/// Box-bound projection of reduced coordinates, or relational-feasible projection when
/// `rel_layout` is set (see [`reduced_uses_relational_layout`]).
fn project_reduced(sub_theta: &mut [f64], sub_bounds: &[(Option<f64>, Option<f64>)], rel_layout: Option<&ParameterLayout>) {
    match rel_layout {
        Some(layout) => layout.project_u_feasible(sub_theta),
        None => project_theta(sub_theta, sub_bounds),
    }
}

fn reduced_projected_grad(
    rel_layout: Option<&ParameterLayout>,
    j_sub: &DenseMatrix,
    w_res: &[f64],
    sub_theta: &[f64],
    sub_bounds: &[(Option<f64>, Option<f64>)],
    ss_curr: f64,
    diag: &mut [f64],
) -> f64 {
    match rel_layout {
        Some(layout) => update_lm_diag_and_projected_grad_with_layout(layout, j_sub, w_res, sub_theta, sub_bounds, ss_curr, diag),
        None => update_lm_diag_and_projected_grad(j_sub, w_res, sub_theta, sub_bounds, ss_curr, diag),
    }
}

/// Configuration for a reduced-coordinate trust-region LM solve.
pub(in crate::solver) struct ReducedLmSpec<'a> {
    pub(in crate::solver) init_sub_theta: &'a [f64],
    pub(in crate::solver) sub_bounds: &'a [(Option<f64>, Option<f64>)],
    pub(in crate::solver) max_iters: usize,
    pub(in crate::solver) require_positive_mean: bool,
    pub(in crate::solver) rel_layout: Option<&'a ParameterLayout>,
}

/// Shared Moré (1978) trust-region Levenberg–Marquardt driver for reduced profile and contrast
/// subproblems, parameterized by `scatter` (mapping reduced `sub_theta` into full `work`) and
/// `build_jac` (computing the reduced Jacobian at `(obs, work, y_hat, sweep_ref)`).
///
/// `spec.rel_layout` selects relational-feasible projection (see [`reduced_uses_relational_layout`]);
/// `eval.cancelled` aborts the solve cooperatively, returning `None`.
pub(in crate::solver) fn run_reduced_trust_region_lm<FScatter, FJac>(
    eval: SolverEvalCtx<'_>,
    work: &mut [f64],
    spec: &ReducedLmSpec<'_>,
    mut scatter: FScatter,
    mut build_jac: FJac,
) -> Option<ReducedLmState>
where
    FScatter: FnMut(&[f64], &mut [f64]),
    FJac: FnMut(&[ObsRecord], &[f64], &[f64], Option<&[usize]>) -> Option<DenseMatrix>,
{
    let SolverEvalCtx { model, layout, obs, cancelled } = eval;
    let ReducedLmSpec { init_sub_theta, sub_bounds, max_iters, require_positive_mean, rel_layout } = *spec;
    if is_cancelled(cancelled) {
        return None;
    }
    let sub_k = init_sub_theta.len();
    let mut sub_theta = init_sub_theta.to_vec();
    project_reduced(&mut sub_theta, sub_bounds, rel_layout);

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
    let mut tr_scratch = TrLoopScratch::new(obs.len(), sub_k, layout.n_datasets * layout.p_model);
    let eval_ctx = SolverEvalCtx::new(model, layout, obs, cancelled);

    scatter(&sub_theta, work);
    let (mut w_res, mut y_hat, mut ss_curr) =
        eval_residuals_with_domain_ordered(model, layout, obs, work, require_positive_mean, sweep_ref, cancelled)?;

    while iter < max_iters {
        if is_cancelled(cancelled) {
            return None;
        }
        scatter(&sub_theta, work);
        let j_sub = build_jac(obs, work, &y_hat, sweep_ref)?;
        if ss_curr == 0.0 {
            return Some(ReducedLmState { y_hat, ss_curr, converged: true });
        }
        let max_g_cos = reduced_projected_grad(rel_layout, &j_sub, &w_res, &sub_theta, sub_bounds, ss_curr, &mut diag);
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
            let Ok((p_norm, pred_num_raw, r_dot_jp)) = project_tr_trial(&ctx, rel_layout, &step, sub_bounds, delta, &mut lam, &mut tr_scratch) else {
                break;
            };
            if iter == 0 && p_norm > 0.0 {
                delta = delta.min(p_norm);
            }

            let pred_num = pred_num_raw.max(0.0);
            let pred_red = if ss_curr > 0.0 { pred_num / ss_curr } else { 0.0 };

            scatter(&tr_scratch.trial, work);
            let trial_ss = eval_residuals_into_with_domain_ordered(
                eval_ctx,
                work,
                require_positive_mean,
                sweep_ref,
                &mut tr_scratch.flat_params,
                &mut tr_scratch.trial_y_hat,
                &mut tr_scratch.trial_w_res,
            );
            let act_red = match trial_ss {
                Some(ss_t) if ss_t < ss_curr => 1.0 - ss_t / ss_curr,
                _ => -1.0,
            };
            let rho = if pred_red > 0.0 && trial_ss.is_some() {
                act_red / pred_red
            } else if act_red > 0.0 {
                1.0
            } else {
                -1.0
            };

            let outcome = TrStepOutcome { p_norm, ss_curr, ss_trial: trial_ss, rho, r_dot_jp };
            update_tr_radius_more(&ctx, &outcome, &mut delta, &mut lam);

            if rho >= 1e-4
                && let Some(ss_t) = trial_ss
            {
                sub_theta.copy_from_slice(&tr_scratch.trial);
                std::mem::swap(&mut w_res, &mut tr_scratch.trial_w_res);
                std::mem::swap(&mut y_hat, &mut tr_scratch.trial_y_hat);
                ss_curr = ss_t;
                iter += 1;
                accepted = true;
                let raw_xnorm = scaled_l2_norm(&diag, &sub_theta);
                let x_norm = if raw_xnorm > 0.0 { raw_xnorm } else { 1.0 };
                let ftol_hit = act_red.abs() <= ftol && pred_red <= ftol && rho <= 2.0;
                let xtol_hit = p_norm <= xtol * x_norm;
                if ftol_hit || xtol_hit {
                    scatter(&sub_theta, work);
                    let converged = if xtol_hit && !ftol_hit {
                        // A tiny accepted step caused by trust-region collapse at an implicit
                        // domain wall must verify projected-gradient stationarity before declaring
                        // convergence (matches `lm.rs`).
                        let j_final_opt = build_jac(obs, work, &y_hat, sweep_ref);
                        let j_ref = j_final_opt.as_ref().unwrap_or(&j_sub);
                        let mut diag_final = diag.clone();
                        let g_cos_final = reduced_projected_grad(rel_layout, j_ref, &w_res, &sub_theta, sub_bounds, ss_curr, &mut diag_final);
                        stalled_lm_status(g_cos_final, ss_curr, y_norm, stall_gtol) == FitStatus::Converged
                    } else {
                        true
                    };
                    return Some(ReducedLmState { y_hat, ss_curr, converged });
                }
                break;
            }

            let raw_xnorm = scaled_l2_norm(&diag, &sub_theta);
            let x_norm = if raw_xnorm > 0.0 { raw_xnorm } else { 1.0 };
            if p_norm <= xtol * x_norm || delta <= 1e-15 * x_norm {
                scatter(&sub_theta, work);
                let converged = stalled_lm_status(max_g_cos, ss_curr, y_norm, stall_gtol) == FitStatus::Converged;
                return Some(ReducedLmState { y_hat, ss_curr, converged });
            }
        }
        if !accepted {
            break;
        }
    }
    scatter(&sub_theta, work);
    let converged = iter < max_iters && stalled_lm_status(last_max_g_cos, ss_curr, y_norm, stall_gtol) == FitStatus::Converged;
    Some(ReducedLmState { y_hat, ss_curr, converged })
}

pub(in crate::solver) fn run_reduced_lm_with_domain(
    eval: SolverEvalCtx<'_>,
    work: &mut [f64],
    map_indices: &[usize],
    full_bounds: &[(Option<f64>, Option<f64>)],
    max_iters: usize,
    require_positive_mean: bool,
) -> Option<ReducedLmState> {
    let rel_layout = reduced_uses_relational_layout(eval.layout, map_indices).then_some(eval.layout);
    let sub_bounds: Vec<(Option<f64>, Option<f64>)> = map_indices.iter().map(|&i| full_bounds.get(i).copied()).collect::<Option<_>>()?;
    let init_sub_theta: Vec<f64> = map_indices.iter().map(|&i| work.get(i).copied()).collect::<Option<_>>()?;
    let spec = ReducedLmSpec { init_sub_theta: &init_sub_theta, sub_bounds: &sub_bounds, max_iters, require_positive_mean, rel_layout };
    run_reduced_trust_region_lm(
        eval,
        work,
        &spec,
        |sub, w| {
            for (&orig, &v) in map_indices.iter().zip(sub.iter()) {
                if let Some(slot) = w.get_mut(orig) {
                    *slot = v;
                }
            }
        },
        // Compute only the active nuisance columns without perturbing held-fixed parameters (`AUD-03-10`).
        |cur_obs, w, y_hat, sweep_ref| compute_jacobian_subset_ordered(eval.with_obs(cur_obs), w, y_hat, full_bounds, map_indices, sweep_ref),
    )
}

/// Shared reduced Poisson IRLS driver for profile-likelihood and contrast-profile subproblems.
///
/// `rel_layout` and `eval.cancelled` are forwarded to [`run_reduced_trust_region_lm`] and the
/// reduced step-halving line search.
pub(in crate::solver) fn run_reduced_poisson_irls<FScatter, FJac>(
    eval: SolverEvalCtx<'_>,
    work: &mut Vec<f64>,
    active_indices: &[usize],
    sub_bounds: &[(Option<f64>, Option<f64>)],
    rel_layout: Option<&ParameterLayout>,
    mut scatter: FScatter,
    mut build_jac: FJac,
) -> Option<(f64, bool)>
where
    FScatter: FnMut(&[f64], &mut [f64]),
    FJac: FnMut(&[ObsRecord], &[f64], &[f64], Option<&[usize]>) -> Option<DenseMatrix>,
{
    let SolverEvalCtx { model, layout, obs, cancelled } = eval;
    if is_cancelled(cancelled) {
        return None;
    }
    let sweep_order = compute_sweep_order(obs);
    let sweep_ref = sweep_order.as_deref();
    let (_, mut curr_y_hat, _) = eval_residuals_with_domain_ordered(model, layout, obs, work, true, sweep_ref, cancelled)?;
    if active_indices.is_empty() {
        let dev = poisson_deviance(obs, &curr_y_hat)?;
        return Some((dev, true));
    }

    let mut work_obs = obs.to_vec();
    let mut curr_dev = poisson_deviance(&work_obs, &curr_y_hat)?;
    let mut irls_converged = false;

    for _ in 0..20 {
        if is_cancelled(cancelled) {
            return None;
        }
        if assign_poisson_irls_weights(&mut work_obs, &curr_y_hat).is_err() {
            return None;
        }
        let curr_sub: Vec<f64> = active_indices.iter().map(|&i| work.get(i).copied()).collect::<Option<_>>()?;
        let mut trial = work.clone();
        let work_eval = eval.with_obs(&work_obs);
        let lm_spec = ReducedLmSpec { init_sub_theta: &curr_sub, sub_bounds, max_iters: 80, require_positive_mean: true, rel_layout };
        let Some(state) = run_reduced_trust_region_lm(work_eval, &mut trial, &lm_spec, &mut scatter, &mut build_jac) else {
            irls_converged = false;
            break;
        };
        if let Some(next_dev) = poisson_deviance(&work_obs, &state.y_hat)
            && next_dev <= curr_dev
        {
            let rel_change = (curr_dev - next_dev).abs() / curr_dev.max(1.0);
            *work = trial;
            curr_y_hat = state.y_hat;
            curr_dev = next_dev;
            if rel_change < 1e-10 && state.converged {
                irls_converged = true;
                break;
            }
            continue;
        }
        // Step-halving line search in reduced coordinates if linearization briefly overshot deviance.
        let trial_sub: Vec<f64> = active_indices.iter().map(|&i| trial.get(i).copied()).collect::<Option<_>>()?;
        let step_spec = PoissonStepHalvingSpec {
            curr_theta: work,
            curr_sub: &curr_sub,
            trial_sub: &trial_sub,
            sub_bounds,
            curr_dev,
            sweep_order: sweep_ref,
            rel_layout,
        };
        if let Some(hit) = poisson_deviance_step_halving_reduced(work_eval, &step_spec, &mut scatter) {
            let rel_change = (curr_dev - hit.deviance).abs() / curr_dev.max(1.0);
            *work = hit.theta;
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
            let theta_scale = curr_sub.iter().zip(trial_sub.iter()).map(|(&w, &t)| w.abs().max(t.abs())).fold(0.0_f64, f64::max);
            let abs_floor = (1e-8 * theta_scale).max(1e-12);
            let max_step =
                curr_sub.iter().zip(trial_sub.iter()).map(|(&w, &t)| (t - w).abs() / w.abs().max(t.abs()).max(abs_floor)).fold(0.0_f64, f64::max);
            if max_step < 1e-8 {
                irls_converged = true;
            }
        }
        break;
    }
    poisson_deviance(&work_obs, &curr_y_hat).map(|dev| (dev, irls_converged))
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
    let &(lb_opt, ub_opt) = full_bounds.get(fixed_idx)?;
    if let Some(lb) = lb_opt
        && fixed_val < lb
    {
        return None;
    }
    if let Some(ub) = ub_opt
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
            *out_theta.get_mut(fixed_idx)? = fixed_val;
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
            *work.get_mut(fixed_idx)? = fixed_val;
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
                        if let Some(slot) = out_theta.get_mut(orig_i) {
                            *slot = v;
                        }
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
pub(in crate::solver) fn solve_profile_subproblem(
    eval: SolverEvalCtx<'_>,
    seed: &[f64],
    fixed_idx: usize,
    fixed_val: f64,
    extra_fixed: &[usize],
    ss_within: f64,
) -> Option<ProfileStep> {
    if is_cancelled(eval.cancelled) {
        return None;
    }
    let mut target = ProfileTarget::new(eval.layout, seed, fixed_idx, fixed_val, extra_fixed)?;
    if target.map_indices.is_empty() {
        let sweep_order = compute_sweep_order(eval.obs);
        let (_, _, ss) = eval_residuals_with_domain_ordered(
            eval.model,
            target.eval_layout.as_ref(),
            eval.obs,
            &target.params,
            false,
            sweep_order.as_deref(),
            eval.cancelled,
        )?;
        return Some(ProfileStep { objective: ss + ss_within, theta: target.into_full_theta(), converged: true });
    }
    let state = run_reduced_lm_with_domain(
        eval.with_layout(target.eval_layout.as_ref()),
        &mut target.params,
        &target.map_indices,
        &target.bounds,
        200,
        false,
    )?;
    Some(ProfileStep { objective: state.ss_curr + ss_within, theta: target.into_full_theta(), converged: state.converged })
}

/// Optimize the remaining free nuisance parameters under Poisson deviance with `theta[fixed_idx] = fixed_val`
/// (and any `extra_fixed` unstable indices) held constant via reduced IRLS + deviance monotonicity guard.
pub(in crate::solver) fn solve_profile_subproblem_poisson(
    eval: SolverEvalCtx<'_>,
    seed: &[f64],
    fixed_idx: usize,
    fixed_val: f64,
    extra_fixed: &[usize],
) -> Option<ProfileStep> {
    if is_cancelled(eval.cancelled) {
        return None;
    }
    let mut target = ProfileTarget::new(eval.layout, seed, fixed_idx, fixed_val, extra_fixed)?;
    let sub_bounds: Vec<(Option<f64>, Option<f64>)> = target.map_indices.iter().map(|&i| target.bounds.get(i).copied()).collect::<Option<_>>()?;
    let map_indices = &target.map_indices;
    let full_bounds = &target.bounds;
    let eval_layout = target.eval_layout.as_ref();
    let target_eval = eval.with_layout(eval_layout);
    let rel_layout = reduced_uses_relational_layout(eval_layout, map_indices).then_some(eval_layout);
    let (dev, converged) = run_reduced_poisson_irls(
        target_eval,
        &mut target.params,
        map_indices,
        &sub_bounds,
        rel_layout,
        |sub, w| {
            for (&orig, &v) in map_indices.iter().zip(sub.iter()) {
                if let Some(slot) = w.get_mut(orig) {
                    *slot = v;
                }
            }
        },
        |cur_obs, w, y_hat, sweep_ref| compute_jacobian_subset_ordered(target_eval.with_obs(cur_obs), w, y_hat, full_bounds, map_indices, sweep_ref),
    )?;
    Some(ProfileStep { objective: dev, theta: target.into_full_theta(), converged })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::layout::build_observations;
    use curvebook_doc::WeightingScheme;
    use curvebook_fit_models::library::ParametricModel;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, EquationCategory, HookContext};

    /// Toy 2-parameter model `y = p0 + p1 * x` with an implicit domain wall `p1 > 0.0` (returns
    /// `None` when `p1 <= 0.0`), while the data has a strong negative slope so the unconstrained
    /// optimum lies behind the wall with a large nonzero gradient at `p1 -> 0+`.
    struct ImplicitWallModel;

    impl ParametricModel for ImplicitWallModel {
        fn id(&self) -> &'static str {
            "test_implicit_wall"
        }
        fn name(&self) -> &'static str {
            "Test implicit wall"
        }
        fn category(&self) -> EquationCategory {
            EquationCategory::UserDefined
        }
        fn param_names(&self) -> &[String] {
            static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
            NAMES.get_or_init(|| vec!["a".to_owned(), "b".to_owned()])
        }
        fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
            let x0 = *x.first()?;
            if params.len() < 2 || params[1] <= 1.0 {
                return None;
            }
            Some(params[0] + params[1] * x0)
        }
        fn initial_guess(&self, _points: &[DataPoint]) -> Vec<f64> {
            vec![10.0, 1.5]
        }
    }

    #[test]
    fn reduced_lm_marks_domain_wall_collapse_as_not_converged() {
        let model = ImplicitWallModel;
        let ds = DatasetSeries {
            data_set_index: 0,
            label: "A".to_owned(),
            points: vec![DataPoint::xy(0.0, 10.0), DataPoint::xy(1.0, 10.9), DataPoint::xy(2.0, 11.8), DataPoint::xy(3.0, 12.7)],
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        };
        let datasets = [ds];
        let hooks = HookContext::default();
        let layout = ParameterLayout::build(&model, &datasets, &hooks, &[]).expect("layout");
        let obs = build_observations(&datasets, WeightingScheme::None, false).expect("obs");
        let full_bounds = layout.bounds();
        // Hold `a = 10.0` fixed and optimize `b` starting close to the implicit domain wall `b > 1.0`
        // (true unconstrained slope is 0.9, so the projected gradient is strongly nonzero at `b -> 1+`).
        let mut work = vec![10.0, 1.0 + 1e-4];
        let state = run_reduced_lm_with_domain(SolverEvalCtx::new(&model, &layout, &obs, None), &mut work, &[1], &full_bounds, 50, false)
            .expect("reduced lm state");
        assert!(
            !state.converged,
            "reduced LM collapsing at implicit domain wall with nonzero projected gradient must not report converged=true (work={work:?})"
        );
    }

    #[test]
    fn reduced_uses_relational_layout_checks_relational_flag_length_and_identity_order() {
        use curvebook_doc::{RelationalConstraint, RelationalConstraintOp};

        let model = ImplicitWallModel;
        let datasets = [DatasetSeries {
            data_set_index: 0,
            label: "A".to_owned(),
            points: vec![DataPoint::xy(0.0, 1.0), DataPoint::xy(1.0, 2.0), DataPoint::xy(2.0, 3.0)],
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        }];
        let hooks = HookContext::default();

        let plain = ParameterLayout::build(&model, &datasets, &hooks, &[]).expect("plain layout");
        assert!(!reduced_uses_relational_layout(&plain, &[0, 1]));

        let rel_constraints =
            [RelationalConstraint { lhs_param: "b".to_owned(), rhs_param: "a".to_owned(), op: RelationalConstraintOp::GreaterOrEqual, margin: 1.0 }];
        let rel = ParameterLayout::build_with_constraints(&model, &datasets, &hooks, &[], &rel_constraints).expect("rel layout");
        assert!(reduced_uses_relational_layout(&rel, &[0, 1]));
        assert!(!reduced_uses_relational_layout(&rel, &[0]));
        assert!(!reduced_uses_relational_layout(&rel, &[1, 0]));
    }

    #[test]
    fn project_reduced_enforces_box_bounds_or_relational_feasibility() {
        use curvebook_doc::{ParameterRule, ParameterScope, RelationalConstraint, RelationalConstraintOp};

        let mut box_theta = [-5.0, 20.0];
        let box_bounds = [(Some(0.0), Some(10.0)), (Some(1.0), Some(8.0))];
        project_reduced(&mut box_theta, &box_bounds, None);
        assert_eq!(box_theta, [0.0, 8.0]);

        let model = ImplicitWallModel;
        let datasets = [DatasetSeries {
            data_set_index: 0,
            label: "A".to_owned(),
            points: vec![DataPoint::xy(0.0, 1.0), DataPoint::xy(1.0, 2.0), DataPoint::xy(2.0, 3.0)],
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        }];
        let rules = [
            ParameterRule {
                name: "a".to_owned(),
                scope: ParameterScope::Local,
                initial_override: Some(1.0),
                lower_bound: Some(0.0),
                upper_bound: Some(10.0),
            },
            ParameterRule {
                name: "b".to_owned(),
                scope: ParameterScope::Local,
                initial_override: Some(3.0),
                lower_bound: Some(0.0),
                upper_bound: Some(5.0),
            },
        ];
        let rel_constraints =
            [RelationalConstraint { lhs_param: "b".to_owned(), rhs_param: "a".to_owned(), op: RelationalConstraintOp::GreaterOrEqual, margin: 2.0 }];
        let rel = ParameterLayout::build_with_constraints(&model, &datasets, &HookContext::default(), &rules, &rel_constraints).expect("rel layout");
        let u_bounds = rel.u_bounds();
        // u = [a=4.0, gap=2.0] satisfies u_bounds, but decodes to b = 6.0 > 5.0 (violating upper bound on b).
        let mut rel_u = [4.0, 2.0];
        project_reduced(&mut rel_u, &u_bounds, Some(&rel));
        let orig = rel.u_to_theta(&rel_u);
        assert!(rel.check_orig_bounds(&orig), "decoded orig={orig:?} must satisfy box bounds");
        assert!(orig[1] >= orig[0] + 2.0 - 1e-12, "decoded orig={orig:?} must satisfy relational constraint");
    }
}

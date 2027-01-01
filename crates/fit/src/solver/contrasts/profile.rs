//! Reparameterized profile-likelihood confidence intervals for additive parameter contrasts
//! (`theta_B - theta_A = delta`) from a joint global nonlinear fit.
//!
//! References:
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Seber, G. A. F. & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.
//! - Venzon, D. J. & Moolgavkar, S. H. (1988). A method for computing profile-likelihood-based
//!   confidence intervals. *Applied Statistics* 37(1), 87–94. doi:10.2307/2347496
//! - Brent, R. P. (1973). *Algorithms for Minimization without Derivatives*. Prentice-Hall.
//! - Moré, J. J. (1978). The Levenberg–Marquardt algorithm: implementation and theory. *Lecture
//!   Notes in Mathematics* 630, 105–116. doi:10.1007/BFb0067700

use std::sync::atomic::AtomicBool;

use curvebook_doc::CiBound;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{chi2_isf, chi2_sf, f_sf, norm_sf};
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::roots::{RootOptions, brent_root};

use crate::diagnostics::ProfileStep;
use crate::solver::irls::poisson_deviance;
use crate::solver::layout::{ObsRecord, SolverEvalCtx, is_cancelled, project_theta};
use crate::solver::lm::{compute_jacobian_subset_ordered, eval_residuals, mat_get, mat_set};
use crate::solver::profile::{ReducedLmSpec, ReducedLmState, run_reduced_poisson_irls, run_reduced_trust_region_lm};

pub(super) struct ProfileContrastOutcome {
    pub(super) lo: CiBound,
    pub(super) hi: CiBound,
    pub(super) p_value_profile: Option<f64>,
}

pub(super) struct ContrastProfileRequest<'a> {
    pub(super) theta_hat: &'a [f64],
    pub(super) ss_min: f64,
    pub(super) ss_within_total: f64,
    pub(super) df: usize,
    pub(super) is_poisson: bool,
    pub(super) cov: &'a [Vec<f64>],
    pub(super) slot_a: usize,
    pub(super) slot_b: usize,
    pub(super) delta_hat: f64,
    pub(super) se_diff: f64,
    pub(super) crit: f64,
    pub(super) extra_fixed: &'a [usize],
}

/// Block-separable restriction (`CB-1236`): when there are no shared free slots and no
/// relational constraints, the objective decomposes as `Sum_d obj_d(theta_d)` and any constraint
/// coupling only `slot_a` and `slot_b` depends only on curves `{ds_a, ds_b}`. Holding all other
/// curves' slots fixed at `theta_hat` and adding `Sum_{d not in {ds_a, ds_b}} obj_d(theta_hat)`
/// is mathematically exact.
pub(super) struct CoupledSubproblem {
    pub(super) obs: Vec<ObsRecord>,
    pub(super) extra_fixed: Vec<usize>,
    pub(super) other_obj_const: f64,
}

pub(super) fn build_coupled_subproblem(
    eval: SolverEvalCtx<'_>,
    theta_hat: &[f64],
    slot_a: usize,
    slot_b: usize,
    extra_fixed: &[usize],
    is_poisson: bool,
) -> Option<CoupledSubproblem> {
    if eval.layout.free_slots.iter().any(|s| s.is_shared) || eval.layout.has_relational || eval.layout.bindings.len() <= 2 {
        return None;
    }
    let ds_a = eval.layout.free_slots.get(slot_a).and_then(|s| s.ds_local_idx)?;
    let ds_b = eval.layout.free_slots.get(slot_b).and_then(|s| s.ds_local_idx)?;

    let mut coupled_obs = Vec::new();
    let mut other_obs = Vec::new();
    for rec in eval.obs {
        if rec.ds_local_idx == ds_a || rec.ds_local_idx == ds_b {
            coupled_obs.push(rec.clone());
        } else {
            other_obs.push(rec.clone());
        }
    }
    if coupled_obs.is_empty() {
        return None;
    }
    let other_obj_const = if other_obs.is_empty() {
        Some(0.0)
    } else if is_poisson {
        eval_residuals(eval.model, eval.layout, &other_obs, theta_hat).and_then(|(_, y_hat, _)| poisson_deviance(&other_obs, &y_hat))
    } else {
        eval_residuals(eval.model, eval.layout, &other_obs, theta_hat).map(|(_, _, ss)| ss)
    };
    other_obj_const.filter(|v| v.is_finite()).map(|other_obj_const| {
        let mut coupled_extra_fixed = extra_fixed.to_vec();
        for (slot_idx, slot_info) in eval.layout.free_slots.iter().enumerate() {
            if let Some(d) = slot_info.ds_local_idx
                && d != ds_a
                && d != ds_b
                && !coupled_extra_fixed.contains(&slot_idx)
            {
                coupled_extra_fixed.push(slot_idx);
            }
        }
        CoupledSubproblem { obs: coupled_obs, extra_fixed: coupled_extra_fixed, other_obj_const }
    })
}

pub(super) fn profile_ss_crit(ss_min: f64, df: usize, is_poisson: bool, crit: f64) -> Result<f64, String> {
    if !ss_min.is_finite() || ss_min < 0.0 {
        return Err("Non-finite minimum objective; fell back to joint-covariance Wald CI".to_owned());
    }
    if is_poisson {
        let chi2_c = chi2_isf(2.0 * norm_sf(crit), 1.0).map_err(|_| "Chi-square critical value failed".to_owned())?;
        Ok(ss_min + chi2_c)
    } else {
        if df == 0 {
            return Err("Zero residual degrees of freedom in joint global fit".to_owned());
        }
        let f_crit = crit * crit;
        Ok(ss_min * (1.0 + f_crit / (df as f64)))
    }
}

pub(super) struct ContrastProfileRay<'a> {
    pub(super) dir: f64,
    pub(super) center: f64,
    pub(super) theta_hat: &'a [f64],
    pub(super) ss_min: f64,
    pub(super) ss_crit: f64,
    pub(super) base_step: f64,
    pub(super) cancelled: Option<&'a AtomicBool>,
}

struct ContrastBracket {
    d_neg: f64,
    f_neg: f64,
    w_neg: Vec<f64>,
    d_pos: f64,
    f_pos: f64,
    w_pos: Vec<f64>,
}

/// Generic 1-D profile-likelihood ray tracer + Brent root refinement for a scalar contrast
/// coordinate `c` (either additive `delta = theta_B - theta_A` or log-ratio `u = ln(theta_B / theta_A)`).
pub(super) fn trace_profile_endpoint<F, W, P>(
    ray: &ContrastProfileRay<'_>,
    mut solve_at: F,
    mut first_warm_start: W,
    mut enforce_constraint: P,
) -> CiBound
where
    F: FnMut(f64, &[f64]) -> Option<ProfileStep>,
    W: FnMut(f64) -> Vec<f64>,
    P: FnMut(f64, &mut [f64]),
{
    let target_rise = (ray.ss_crit - ray.ss_min).max(0.0);
    let mono_tol = 1e-4 * target_rise.max(1e-12 * ray.ss_min.max(f64::MIN_POSITIVE));
    let mut prev_d = ray.center;
    let mut prev_diff = ray.ss_min - ray.ss_crit;
    let mut prev_warm = ray.theta_hat.to_vec();
    let min_step = if ray.center != 0.0 { 1e-12 * ray.center.abs() } else { f64::MIN_POSITIVE };
    let mut step = ray.base_step.max(min_step);
    let mut bracket: Option<ContrastBracket> = None;
    let mut last_ss = ray.ss_min;
    let mut flat_streak = 0_usize;

    for iter in 0..24 {
        if is_cancelled(ray.cancelled) {
            return CiBound::Open;
        }
        let cand = ray.center + ray.dir * step;
        if !cand.is_finite() {
            return CiBound::Open;
        }
        let solved = if iter == 0 {
            let tangent = first_warm_start(cand);
            solve_at(cand, &tangent).or_else(|| solve_at(cand, &prev_warm))
        } else {
            solve_at(cand, &prev_warm)
        };
        let Some(step_res) = solved else {
            if step <= 1e-8 * ray.base_step {
                return CiBound::Open;
            }
            step *= 0.5;
            continue;
        };
        if !step_res.objective.is_finite() || !step_res.converged {
            return CiBound::Open;
        }
        let diff = step_res.objective - ray.ss_crit;
        if diff >= 0.0 {
            bracket = Some(ContrastBracket { d_neg: prev_d, f_neg: prev_diff, w_neg: prev_warm, d_pos: cand, f_pos: diff, w_pos: step_res.theta });
            break;
        }
        if (step_res.objective - last_ss).abs() <= mono_tol {
            flat_streak += 1;
            if flat_streak >= 3 {
                return CiBound::Open;
            }
        } else {
            flat_streak = 0;
        }
        last_ss = step_res.objective;
        prev_d = cand;
        prev_diff = diff;
        prev_warm = step_res.theta;
        step *= 1.8;
    }

    let Some(br) = bracket else {
        return CiBound::Open;
    };

    let (a, b) = if br.d_neg <= br.d_pos { (br.d_neg, br.d_pos) } else { (br.d_pos, br.d_neg) };
    let span = br.d_pos - br.d_neg;
    let tol = (1e-7 * ray.base_step).max(f64::MIN_POSITIVE);
    let opts = RootOptions { rel_tol: 1e-7, abs_tol: tol, max_iters: 48 };
    let mut interp_w = Vec::with_capacity(br.w_pos.len());
    let root = brent_root(
        |d| {
            if d == br.d_neg {
                return br.f_neg;
            }
            if d == br.d_pos {
                return br.f_pos;
            }
            let t = if span.abs() > 0.0 { ((d - br.d_neg) / span).clamp_or_lo(0.0, 1.0) } else { 0.5 };
            interp_w.clear();
            for (&wn, &wp) in br.w_neg.iter().zip(br.w_pos.iter()) {
                interp_w.push(wn + t * (wp - wn));
            }
            enforce_constraint(d, &mut interp_w);
            match solve_at(d, &interp_w) {
                Some(s) if s.converged && s.objective.is_finite() => s.objective - ray.ss_crit,
                _ => f64::NAN,
            }
        },
        a,
        b,
        opts,
    );
    match root {
        Ok(r) if r.is_finite() => {
            let Some(verified) = solve_at(r, &br.w_neg) else {
                return CiBound::Open;
            };
            if !verified.converged || !verified.objective.is_finite() {
                return CiBound::Open;
            }
            let scale = target_rise.max(1e-12 * ray.ss_crit.max(f64::MIN_POSITIVE));
            if (verified.objective - ray.ss_crit).abs() > 1e-3 * scale {
                return CiBound::Open;
            }
            CiBound::Finite(r)
        }
        _ => CiBound::Open,
    }
}

pub(super) fn compute_contrast_profile_ci(eval: SolverEvalCtx<'_>, req: &ContrastProfileRequest<'_>) -> Result<ProfileContrastOutcome, String> {
    let ContrastProfileRequest { theta_hat, ss_min, ss_within_total, df, is_poisson, cov, slot_a, slot_b, delta_hat, se_diff, crit, extra_fixed } =
        *req;
    let cancelled = eval.cancelled;
    if is_cancelled(cancelled) {
        return Err("Cancelled".to_owned());
    }
    let ss_crit = profile_ss_crit(ss_min, df, is_poisson, crit)?;

    let coupled = build_coupled_subproblem(eval, theta_hat, slot_a, slot_b, extra_fixed, is_poisson);
    let active_eval = match &coupled {
        Some(sub) => eval.with_obs(&sub.obs),
        None => eval,
    };
    let active_extra_fixed: &[usize] = match &coupled {
        Some(sub) => &sub.extra_fixed,
        None => extra_fixed,
    };
    let other_obj_const = coupled.as_ref().map_or(0.0, |sub| sub.other_obj_const);

    let base_step = (crit * se_diff).max(1e-12 * delta_hat.abs().max(f64::MIN_POSITIVE));
    let var_diff = se_diff * se_diff;
    let mut solve_at = |d: f64, seed: &[f64]| -> Option<ProfileStep> {
        if is_cancelled(cancelled) {
            return None;
        }
        let target = ContrastTarget { slot_a, slot_b, delta: d, extra_fixed: active_extra_fixed };
        if is_poisson {
            solve_contrast_profile_subproblem_poisson(active_eval, seed, &target, other_obj_const)
        } else {
            solve_contrast_profile_subproblem(active_eval, seed, &target, ss_within_total + other_obj_const)
        }
    };

    let lo_ray = ContrastProfileRay { dir: -1.0, center: delta_hat, theta_hat, ss_min, ss_crit, base_step, cancelled };
    let hi_ray = ContrastProfileRay { dir: 1.0, center: delta_hat, theta_hat, ss_min, ss_crit, base_step, cancelled };
    let lo = trace_profile_endpoint(
        &lo_ray,
        &mut solve_at,
        |cand| contrast_tangent_warm_start(theta_hat, cov, slot_a, slot_b, delta_hat, var_diff, cand),
        |d, w| {
            if let Some(&va) = w.get(slot_a)
                && let Some(wb) = w.get_mut(slot_b)
            {
                *wb = va + d;
            }
        },
    );
    let hi = trace_profile_endpoint(
        &hi_ray,
        &mut solve_at,
        |cand| contrast_tangent_warm_start(theta_hat, cov, slot_a, slot_b, delta_hat, var_diff, cand),
        |d, w| {
            if let Some(&va) = w.get(slot_a)
                && let Some(wb) = w.get_mut(slot_b)
            {
                *wb = va + d;
            }
        },
    );

    // Exact profile-likelihood-ratio p-value for H_0: theta_b - theta_a = 0.
    let p_value_profile = {
        let seed0 = contrast_tangent_warm_start(theta_hat, cov, slot_a, slot_b, delta_hat, var_diff, 0.0);
        solve_at(0.0, &seed0).and_then(|step| {
            if !step.converged || !step.objective.is_finite() {
                return None;
            }
            if is_poisson {
                let d_stat = (step.objective - ss_min).max(0.0);
                chi2_sf(d_stat, 1.0).ok().map(|p| p.clamp_or_lo(0.0, 1.0))
            } else if ss_min > 0.0 {
                let f_stat = (df as f64) * ((step.objective - ss_min).max(0.0) / ss_min);
                f_sf(f_stat, 1.0, df as f64).ok().map(|p| p.clamp_or_lo(0.0, 1.0))
            } else {
                None
            }
        })
    };

    Ok(ProfileContrastOutcome { lo, hi, p_value_profile })
}

fn contrast_tangent_warm_start(
    theta_hat: &[f64],
    cov: &[Vec<f64>],
    slot_a: usize,
    slot_b: usize,
    delta_hat: f64,
    var_diff: f64,
    cand_delta: f64,
) -> Vec<f64> {
    let mut warm = theta_hat.to_vec();
    let shift = cand_delta - delta_hat;
    if var_diff > 0.0 && var_diff.is_finite() {
        for (j, (slot, &th_j)) in warm.iter_mut().zip(theta_hat.iter()).enumerate() {
            let cov_jb = cov.get(j).and_then(|r| r.get(slot_b)).copied().unwrap_or(0.0);
            let cov_ja = cov.get(j).and_then(|r| r.get(slot_a)).copied().unwrap_or(0.0);
            let extrapolated = th_j + ((cov_jb - cov_ja) / var_diff) * shift;
            if extrapolated.is_finite() {
                *slot = extrapolated;
            }
        }
    }
    if let Some(&va) = warm.get(slot_a)
        && let Some(wb) = warm.get_mut(slot_b)
    {
        *wb = va + cand_delta;
    }
    warm
}

pub(super) fn induced_contrast_bounds(
    full_bounds: &[(Option<f64>, Option<f64>)],
    reduced_indices: &[usize],
    pos_a: usize,
    slot_a: usize,
    slot_b: usize,
    delta: f64,
) -> Option<Vec<(Option<f64>, Option<f64>)>> {
    let mut sub_bounds: Vec<(Option<f64>, Option<f64>)> = reduced_indices.iter().map(|&i| full_bounds.get(i).copied()).collect::<Option<_>>()?;
    let &(lb_a_raw, ub_a_raw) = full_bounds.get(slot_a)?;
    let &(lb_b_raw, ub_b_raw) = full_bounds.get(slot_b)?;
    let lb_a = match (lb_a_raw, lb_b_raw) {
        (Some(la), Some(lb)) => Some(la.max(lb - delta)),
        (Some(la), None) => Some(la),
        (None, Some(lb)) => Some(lb - delta),
        (None, None) => None,
    };
    let ub_a = match (ub_a_raw, ub_b_raw) {
        (Some(ua), Some(ub)) => Some(ua.min(ub - delta)),
        (Some(ua), None) => Some(ua),
        (None, Some(ub)) => Some(ub - delta),
        (None, None) => None,
    };
    if let (Some(l), Some(u)) = (lb_a, ub_a)
        && l > u
    {
        return None;
    }
    *sub_bounds.get_mut(pos_a)? = (lb_a, ub_a);
    Some(sub_bounds)
}

pub(super) struct ContrastTarget<'a> {
    pub(super) slot_a: usize,
    pub(super) slot_b: usize,
    pub(super) delta: f64,
    pub(super) extra_fixed: &'a [usize],
}

struct ContrastReparam<'a> {
    reduced_indices: &'a [usize],
    pos_a: usize,
    slot_a: usize,
    slot_b: usize,
    delta: f64,
    full_bounds: &'a [(Option<f64>, Option<f64>)],
    sub_bounds: &'a [(Option<f64>, Option<f64>)],
}

fn build_reparameterized_jacobian(
    eval: SolverEvalCtx<'_>,
    work: &[f64],
    y_hat: &[f64],
    reparam: &ContrastReparam<'_>,
    sweep_ref: Option<&[usize]>,
) -> Option<DenseMatrix> {
    let sub_k = reparam.reduced_indices.len();
    let mut eval_indices = Vec::with_capacity(sub_k + 1);
    eval_indices.extend_from_slice(reparam.reduced_indices);
    eval_indices.push(reparam.slot_b);
    let j_eval = compute_jacobian_subset_ordered(
        SolverEvalCtx::new(eval.model, eval.layout, eval.obs, eval.cancelled),
        work,
        y_hat,
        reparam.full_bounds,
        &eval_indices,
        sweep_ref,
    )?;
    let n = eval.obs.len();
    let mut j_sub = DenseMatrix::zeros(n, sub_k).ok()?;
    for r in 0..n {
        for c in 0..sub_k {
            let v = if c == reparam.pos_a { mat_get(&j_eval, r, reparam.pos_a) + mat_get(&j_eval, r, sub_k) } else { mat_get(&j_eval, r, c) };
            mat_set(&mut j_sub, r, c, v);
        }
    }
    Some(j_sub)
}

fn run_contrast_reduced_lm(
    eval: SolverEvalCtx<'_>,
    work: &mut [f64],
    reparam: &ContrastReparam<'_>,
    max_iters: usize,
    require_positive_mean: bool,
) -> Option<ReducedLmState> {
    let init_sub_theta: Vec<f64> = reparam.reduced_indices.iter().map(|&i| work.get(i).copied()).collect::<Option<_>>()?;
    let spec = ReducedLmSpec { init_sub_theta: &init_sub_theta, sub_bounds: reparam.sub_bounds, max_iters, require_positive_mean, rel_layout: None };
    run_reduced_trust_region_lm(
        eval,
        work,
        &spec,
        |sub, w| {
            for (&orig, &v) in reparam.reduced_indices.iter().zip(sub.iter()) {
                if let Some(slot) = w.get_mut(orig) {
                    *slot = v;
                }
            }
            if let Some(&va) = w.get(reparam.slot_a)
                && let Some(wb) = w.get_mut(reparam.slot_b)
            {
                *wb = va + reparam.delta;
            }
        },
        |cur_obs, w, y_hat, sweep_ref| build_reparameterized_jacobian(eval.with_obs(cur_obs), w, y_hat, reparam, sweep_ref),
    )
}

pub(super) fn solve_contrast_profile_subproblem(
    eval: SolverEvalCtx<'_>,
    seed: &[f64],
    target: &ContrastTarget<'_>,
    ss_within: f64,
) -> Option<ProfileStep> {
    if is_cancelled(eval.cancelled) {
        return None;
    }
    let ContrastTarget { slot_a, slot_b, delta, extra_fixed } = *target;
    let k = eval.layout.k_free();
    if k < 2 || slot_a >= k || slot_b >= k || slot_a == slot_b || !delta.is_finite() {
        return None;
    }
    let full_bounds = eval.layout.bounds();
    let reduced_indices: Vec<usize> = (0..k).filter(|&i| i != slot_b && !extra_fixed.contains(&i)).collect();
    let pos_a = reduced_indices.iter().position(|&i| i == slot_a)?;
    let sub_bounds = induced_contrast_bounds(&full_bounds, &reduced_indices, pos_a, slot_a, slot_b, delta)?;

    let mut work = seed.to_vec();
    let va = *work.get(slot_a)?;
    *work.get_mut(slot_b)? = va + delta;
    if reduced_indices.is_empty() {
        let (_, _, ss) = eval_residuals(eval.model, eval.layout, eval.obs, &work)?;
        return Some(ProfileStep { objective: ss + ss_within, theta: work, converged: true });
    }
    let reparam =
        ContrastReparam { reduced_indices: &reduced_indices, pos_a, slot_a, slot_b, delta, full_bounds: &full_bounds, sub_bounds: &sub_bounds };
    let state = run_contrast_reduced_lm(eval, &mut work, &reparam, 200, false)?;
    Some(ProfileStep { objective: state.ss_curr + ss_within, theta: work, converged: state.converged })
}

pub(super) fn solve_contrast_profile_subproblem_poisson(
    eval: SolverEvalCtx<'_>,
    seed: &[f64],
    target: &ContrastTarget<'_>,
    obj_offset: f64,
) -> Option<ProfileStep> {
    if is_cancelled(eval.cancelled) {
        return None;
    }
    let ContrastTarget { slot_a, slot_b, delta, extra_fixed } = *target;
    let k = eval.layout.k_free();
    if k < 2 || slot_a >= k || slot_b >= k || slot_a == slot_b || !delta.is_finite() {
        return None;
    }
    let full_bounds = eval.layout.bounds();
    let reduced_indices: Vec<usize> = (0..k).filter(|&i| i != slot_b && !extra_fixed.contains(&i)).collect();
    let pos_a = reduced_indices.iter().position(|&i| i == slot_a)?;
    let sub_bounds = induced_contrast_bounds(&full_bounds, &reduced_indices, pos_a, slot_a, slot_b, delta)?;

    let mut work = seed.to_vec();
    let mut sub_init: Vec<f64> = reduced_indices.iter().map(|&i| work.get(i).copied()).collect::<Option<_>>()?;
    project_theta(&mut sub_init, &sub_bounds);
    for (&orig, &v) in reduced_indices.iter().zip(sub_init.iter()) {
        if let Some(slot) = work.get_mut(orig) {
            *slot = v;
        }
    }
    let va = *work.get(slot_a)?;
    *work.get_mut(slot_b)? = va + delta;

    let reparam =
        ContrastReparam { reduced_indices: &reduced_indices, pos_a, slot_a, slot_b, delta, full_bounds: &full_bounds, sub_bounds: &sub_bounds };
    let (dev, converged) = run_reduced_poisson_irls(
        eval,
        &mut work,
        &reduced_indices,
        &sub_bounds,
        None,
        |sub, w| {
            for (&orig, &v) in reduced_indices.iter().zip(sub.iter()) {
                if let Some(slot) = w.get_mut(orig) {
                    *slot = v;
                }
            }
            if let Some(&va) = w.get(slot_a)
                && let Some(wb) = w.get_mut(slot_b)
            {
                *wb = va + delta;
            }
        },
        |cur_obs, w, y_hat, sweep_ref| build_reparameterized_jacobian(eval.with_obs(cur_obs), w, y_hat, &reparam, sweep_ref),
    )?;
    Some(ProfileStep { objective: dev + obj_offset, theta: work, converged })
}

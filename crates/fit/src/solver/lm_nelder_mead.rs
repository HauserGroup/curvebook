//! Nelder–Mead simplex warm-start and feasibility rescue helpers (Nelder & Mead 1965; Lagarias et al. 1998).

use std::sync::atomic::AtomicBool;

use super::super::layout::{ObsRecord, ParameterLayout, dsl_budget_error, is_cancelled, project_theta};
use super::{compute_sweep_order, eval_residuals_with_domain_ordered};
use curvebook_fit_models::library::ParametricModel;

/// Nelder–Mead simplex warm-start / local rescue for difficult starts or non-finite initial points.
///
/// Nelder & Mead (1965) with standard coefficients (reflection 1, expansion 2, contraction 0.5,
/// shrink 0.5) and the ordering, greedy-expansion, and outside/inside contraction rules of
/// Lagarias et al. (1998). Box constraints are enforced by projecting vertices before
/// evaluation (a pragmatic extension, not part of either reference). Termination is on the
/// relative spread of objective values or the evaluation budget only.
pub(in crate::solver) fn nelder_mead_optimize<F>(
    layout: &ParameterLayout,
    seed: &[f64],
    max_evals: usize,
    zero_step: f64,
    cancelled: Option<&AtomicBool>,
    mut eval_obj: F,
) -> Option<Vec<f64>>
where
    F: FnMut(&[f64]) -> f64,
{
    if is_cancelled(cancelled) || dsl_budget_error().is_some() {
        return None;
    }
    let k = layout.k_free();
    if k == 0 {
        return Some(Vec::new());
    }
    let bounds = layout.u_bounds();

    let mut simplex: Vec<(Vec<f64>, f64)> = Vec::with_capacity(k + 1);
    let mut v0 = seed.to_vec();
    project_theta(&mut v0, &bounds);
    let f0 = eval_obj(&v0);
    if is_cancelled(cancelled) || dsl_budget_error().is_some() {
        return None;
    }
    simplex.push((v0.clone(), f0));

    for j in 0..k {
        let mut vj = v0.clone();
        let step = if vj[j].abs() > 1e-8 { 0.1 * vj[j] } else { zero_step };
        vj[j] = v0[j] + step;
        project_theta(&mut vj, &bounds);
        if (vj[j] - v0[j]).abs() <= 1e-15 * v0[j].abs().max(1.0) {
            vj[j] = v0[j] - step;
            project_theta(&mut vj, &bounds);
        }
        if (vj[j] - v0[j]).abs() <= 1e-15 * v0[j].abs().max(1.0)
            && let (Some(l), Some(u)) = bounds[j]
            && u > l
        {
            vj[j] = 0.5 * (l + u);
        }
        let fj = eval_obj(&vj);
        if is_cancelled(cancelled) || dsl_budget_error().is_some() {
            return None;
        }
        simplex.push((vj, fj));
    }

    let mut evals = k + 1;
    while evals < max_evals {
        if is_cancelled(cancelled) || dsl_budget_error().is_some() {
            return None;
        }
        simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
        if simplex[0].1.is_finite() && simplex[k].1.is_finite() {
            let spread = (simplex[k].1 - simplex[0].1).abs();
            if spread <= 1e-12 * simplex[0].1.abs().max(1.0) {
                break;
            }
        }

        let mut centroid = vec![0.0_f64; k];
        for (v, _) in &simplex[..k] {
            for (c, &x) in centroid.iter_mut().zip(v.iter()) {
                *c += x;
            }
        }
        for c in &mut centroid {
            *c /= k as f64;
        }

        let worst = &simplex[k].0;
        let mut xr: Vec<f64> = centroid.iter().zip(worst.iter()).map(|(c, w)| c + (c - w)).collect();
        project_theta(&mut xr, &bounds);
        let fr = eval_obj(&xr);
        evals += 1;

        if fr < simplex[0].1 {
            let mut xe: Vec<f64> = centroid.iter().zip(xr.iter()).map(|(c, r)| c + 2.0 * (r - c)).collect();
            project_theta(&mut xe, &bounds);
            let fe = eval_obj(&xe);
            evals += 1;
            simplex[k] = if fe < fr { (xe, fe) } else { (xr, fr) };
        } else if fr < simplex[k - 1].1 {
            simplex[k] = (xr, fr);
        } else {
            let use_outside = fr < simplex[k].1;
            let base = if use_outside { &xr } else { &simplex[k].0 };
            let f_base = if use_outside { fr } else { simplex[k].1 };
            let mut xc: Vec<f64> = centroid.iter().zip(base.iter()).map(|(c, b)| c + 0.5 * (b - c)).collect();
            project_theta(&mut xc, &bounds);
            let fc = eval_obj(&xc);
            evals += 1;
            if fc <= f_base {
                simplex[k] = (xc, fc);
            } else {
                let best = simplex[0].0.clone();
                for vert in simplex.iter_mut().take(k + 1).skip(1) {
                    if is_cancelled(cancelled) || dsl_budget_error().is_some() {
                        return None;
                    }
                    for (vj, &b) in vert.0.iter_mut().zip(best.iter()) {
                        *vj = b + 0.5 * (*vj - b);
                    }
                    project_theta(&mut vert.0, &bounds);
                    vert.1 = eval_obj(&vert.0);
                    evals += 1;
                }
            }
        }
    }

    if is_cancelled(cancelled) || dsl_budget_error().is_some() {
        return None;
    }
    simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
    if simplex[0].1.is_finite() {
        let mut best = simplex[0].0.clone();
        project_theta(&mut best, &bounds);
        Some(best)
    } else {
        None
    }
}

/// Nelder–Mead simplex warm-start / local rescue for difficult starts or non-finite initial points.
///
/// Nelder & Mead (1965) with standard coefficients (reflection 1, expansion 2, contraction 0.5,
/// shrink 0.5) and the ordering, greedy-expansion, and outside/inside contraction rules of
/// Lagarias et al. (1998). Box constraints are enforced by projecting vertices before
/// evaluation (a pragmatic extension, not part of either reference). Termination is on the
/// relative spread of objective values or the evaluation budget only.
pub(in crate::solver) fn nelder_mead_rescue_with_domain(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &[ObsRecord],
    seed: &[f64],
    max_evals: usize,
    require_positive_mean: bool,
    cancelled: Option<&AtomicBool>,
) -> Option<Vec<f64>> {
    let bounds = layout.u_bounds();
    let sweep_order = compute_sweep_order(obs);
    let sweep_ref = sweep_order.as_deref();
    nelder_mead_optimize(layout, seed, max_evals, 0.05, cancelled, |th| {
        if is_cancelled(cancelled) || dsl_budget_error().is_some() {
            return f64::INFINITY;
        }
        let mut clamped = th.to_vec();
        project_theta(&mut clamped, &bounds);
        eval_residuals_with_domain_ordered(model, layout, obs, &clamped, require_positive_mean, sweep_ref, cancelled)
            .map_or(f64::INFINITY, |(_, _, ss)| ss)
    })
}

pub(in crate::solver) fn nelder_mead_poisson_feasibility_rescue(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &[ObsRecord],
    seed: &[f64],
    cancelled: Option<&AtomicBool>,
) -> Option<Vec<f64>> {
    let bounds = layout.u_bounds();
    let sweep_order = compute_sweep_order(obs);
    let sweep_ref = sweep_order.as_deref();
    let y_scale = obs.iter().map(|o| o.point.y.abs()).fold(0.0_f64, f64::max).max(1e-6);
    let eps_pos = 1e-4 * y_scale;
    let cand = nelder_mead_optimize(layout, seed, 400, 1.0, cancelled, |th| {
        if is_cancelled(cancelled) || dsl_budget_error().is_some() {
            return f64::INFINITY;
        }
        let mut clamped = th.to_vec();
        project_theta(&mut clamped, &bounds);
        match eval_residuals_with_domain_ordered(model, layout, obs, &clamped, false, sweep_ref, cancelled) {
            Some((_, y_hat, ss)) => {
                let mut penalty = 0.0_f64;
                let mut all_pos = true;
                for &mu in &y_hat {
                    if mu <= 0.0 {
                        all_pos = false;
                    }
                    if mu < eps_pos {
                        let d = eps_pos - mu;
                        penalty += d * d;
                    }
                }
                if all_pos { ss } else { 1e50 + 1e30 * penalty + ss.min(1e20) }
            }
            None => f64::INFINITY,
        }
    })?;
    eval_residuals_with_domain_ordered(model, layout, obs, &cand, true, sweep_ref, cancelled).map(|_| cand)
}

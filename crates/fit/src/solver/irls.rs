//! Poisson deviance, curve-predicted weighting, and Cauchy robust fitting by iteratively reweighted least squares.
//!
//! References:
//! - Carroll, R. J. & Ruppert, D. (1988). *Transformation and Weighting in Regression*. Chapman & Hall.
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.
//! - Green, P. J. (1984). Iteratively reweighted least squares for maximum likelihood estimation, and some robust and resistant alternatives. *Journal of the Royal Statistical Society B* 46(2), 149–192.
//! - McCullagh, P. & Nelder, J. A. (1989). *Generalized Linear Models*, 2nd ed. Chapman & Hall.
//! - Holland, P. W. & Welsch, R. E. (1977). Robust regression using iteratively reweighted least-squares. *Communications in Statistics – Theory and Methods* 6(9), 813–827.
//! - Motulsky, H. J. & Brown, R. E. (2006). Detecting outliers when fitting data with nonlinear regression – a new method based on robust nonlinear regression and the false discovery rate. *BMC Bioinformatics* 7, 123.

use std::sync::atomic::AtomicBool;

use curvebook_doc::{ConvergenceStrictness, WeightingScheme};
use curvebook_math::SafeClamp;
use curvebook_math::linalg::{DenseMatrix, qr_col_pivoted};
use curvebook_math::special::deviance_bd0;
use curvebook_math::sum::NeumaierSum;

use crate::diagnostics::compute_rsdr;
use crate::solver::layout::{
    ObsRecord, ParameterLayout, SolverEvalCtx, apply_predicted_y_weights, check_fit_abort, dsl_budget_error, is_cancelled, is_hard_fit_abort,
    obs_ss_within, project_theta, reset_observations_unweighted,
};
use crate::solver::lm::{
    LmRunOptions, LmRunOutput, compute_jacobian, compute_sweep_order, eval_residuals_with_domain_ordered, nelder_mead_optimize,
    nelder_mead_poisson_feasibility_rescue, run_trust_region_lm, run_trust_region_lm_with_domain, run_trust_region_lm_with_options,
    solve_with_warm_start, solve_with_warm_start_with_domain,
};
use crate::solver::results::SolverConfig;
use curvebook_fit_models::error::{FitError, FitStatus};
use curvebook_fit_models::library::ParametricModel;

/// Validate strictly positive Poisson fitted means `mu_i > 0` and assign IRLS weights `sqrt(rep_n_i / mu_i)`.
pub(in crate::solver) fn assign_poisson_irls_weights(work_obs: &mut [ObsRecord], y_hat: &[f64]) -> Result<(), FitError> {
    if work_obs.len() != y_hat.len() || y_hat.is_empty() {
        return Err(FitError::ImpossibleWeights {
            reason: "Poisson deviance regression requires non-empty strictly positive fitted means".to_owned(),
        });
    }
    for (rec, &yh) in work_obs.iter_mut().zip(y_hat.iter()) {
        if !yh.is_finite() || yh <= 0.0 {
            return Err(FitError::ImpossibleWeights {
                reason: format!("Poisson deviance regression requires strictly positive fitted means (mu > 0, got {yh})"),
            });
        }
        let w_rep = (rec.rep_n.max(1)) as f64;
        let inv_sqrt = (w_rep / yh).sqrt();
        if !inv_sqrt.is_finite() {
            return Err(FitError::ImpossibleWeights { reason: "Poisson IRLS weight sqrt(n / mu) overflowed f64 range".to_owned() });
        }
        rec.sqrt_weight = inv_sqrt;
    }
    Ok(())
}

/// Inputs for [`poisson_deviance_step_halving`], shared by full Poisson IRLS (`fit_poisson_irls`)
/// and reduced profile-likelihood Poisson IRLS (`solve_profile_subproblem_poisson`).
pub(in crate::solver) struct PoissonStepHalvingInput<'a> {
    pub(in crate::solver) model: &'a dyn ParametricModel,
    pub(in crate::solver) layout: &'a ParameterLayout,
    pub(in crate::solver) work_obs: &'a [ObsRecord],
    pub(in crate::solver) curr_theta: &'a [f64],
    pub(in crate::solver) trial_theta: &'a [f64],
    pub(in crate::solver) active_indices: Option<&'a [usize]>,
    pub(in crate::solver) bounds: &'a [(Option<f64>, Option<f64>)],
    pub(in crate::solver) curr_dev: f64,
    pub(in crate::solver) sweep_order: Option<&'a [usize]>,
    pub(in crate::solver) cancelled: Option<&'a AtomicBool>,
}

/// Accepted step produced by [`poisson_deviance_step_halving`].
pub(in crate::solver) struct PoissonStepHalvingHit {
    pub(in crate::solver) theta: Vec<f64>,
    pub(in crate::solver) weighted_res: Vec<f64>,
    pub(in crate::solver) y_hat: Vec<f64>,
    pub(in crate::solver) weighted_ss: f64,
    pub(in crate::solver) deviance: f64,
}

/// 8-step backtracking line search (`alpha = 0.5, 0.25, ..., 2^-8`) restoring strict Poisson
/// deviance decrease when a linearized IRLS step overshoots or lands outside the `mu > 0` domain.
pub(in crate::solver) fn poisson_deviance_step_halving(input: &PoissonStepHalvingInput<'_>) -> Option<PoissonStepHalvingHit> {
    let mut alpha = 0.5_f64;
    for _ in 0..8 {
        if is_cancelled(input.cancelled) || dsl_budget_error().is_some() {
            return None;
        }
        let mut blended = match input.active_indices {
            Some(indices) => {
                let mut v = input.curr_theta.to_vec();
                for &idx in indices {
                    if let (Some(dst), Some(&curr), Some(&trial)) = (v.get_mut(idx), input.curr_theta.get(idx), input.trial_theta.get(idx)) {
                        *dst = curr + alpha * (trial - curr);
                    }
                }
                v
            }
            None => input.curr_theta.iter().zip(input.trial_theta.iter()).map(|(&a, &b)| a + alpha * (b - a)).collect(),
        };
        if input.active_indices.is_none() {
            input.layout.project_u_feasible(&mut blended);
        } else {
            project_theta(&mut blended, input.bounds);
        }
        if let Some((w_res, y_hat, ss)) =
            eval_residuals_with_domain_ordered(input.model, input.layout, input.work_obs, &blended, true, input.sweep_order, input.cancelled)
            && let Some(deviance) = poisson_deviance(input.work_obs, &y_hat)
            && deviance < input.curr_dev
        {
            return Some(PoissonStepHalvingHit { theta: blended, weighted_res: w_res, y_hat, weighted_ss: ss, deviance });
        }
        alpha *= 0.5;
    }
    None
}

/// Parameters for reduced-coordinate Poisson deviance step-halving line search.
pub(in crate::solver) struct PoissonStepHalvingSpec<'a> {
    pub(in crate::solver) curr_theta: &'a [f64],
    pub(in crate::solver) curr_sub: &'a [f64],
    pub(in crate::solver) trial_sub: &'a [f64],
    pub(in crate::solver) sub_bounds: &'a [(Option<f64>, Option<f64>)],
    pub(in crate::solver) curr_dev: f64,
    pub(in crate::solver) sweep_order: Option<&'a [usize]>,
    pub(in crate::solver) rel_layout: Option<&'a ParameterLayout>,
}

/// 8-step backtracking line search (`alpha = 0.5, 0.25, ..., 2^-8`) in reduced parameter
/// coordinates (`curr_sub -> trial_sub`), projecting onto `sub_bounds` and scattering into full
/// `theta` before residual and deviance evaluation so linear constraints such as
/// `theta[slot_b] = theta[slot_a] + delta` hold during deviance evaluation.
pub(in crate::solver) fn poisson_deviance_step_halving_reduced<FScatter>(
    eval: SolverEvalCtx<'_>,
    spec: &PoissonStepHalvingSpec<'_>,
    mut scatter: FScatter,
) -> Option<PoissonStepHalvingHit>
where
    FScatter: FnMut(&[f64], &mut [f64]),
{
    let SolverEvalCtx { model, layout, obs: work_obs, cancelled } = eval;
    let PoissonStepHalvingSpec { curr_theta, curr_sub, trial_sub, sub_bounds, curr_dev, sweep_order, rel_layout } = *spec;
    let mut alpha = 0.5_f64;
    let mut blended_sub = vec![0.0_f64; curr_sub.len()];
    for _ in 0..8 {
        if is_cancelled(cancelled) || dsl_budget_error().is_some() {
            return None;
        }
        for ((dst, &a), &b) in blended_sub.iter_mut().zip(curr_sub.iter()).zip(trial_sub.iter()) {
            *dst = a + alpha * (b - a);
        }
        match rel_layout {
            Some(rel) => rel.project_u_feasible(&mut blended_sub),
            None => project_theta(&mut blended_sub, sub_bounds),
        }
        let mut blended = curr_theta.to_vec();
        scatter(&blended_sub, &mut blended);
        if let Some((w_res, y_hat, ss)) = eval_residuals_with_domain_ordered(model, layout, work_obs, &blended, true, sweep_order, cancelled)
            && let Some(deviance) = poisson_deviance(work_obs, &y_hat)
            && deviance < curr_dev
        {
            return Some(PoissonStepHalvingHit { theta: blended, weighted_res: w_res, y_hat, weighted_ss: ss, deviance });
        }
        alpha *= 0.5;
    }
    None
}

/// Poisson maximum-likelihood regression by iteratively reweighted least squares
/// (Green 1984; McCullagh & Nelder 1989): weights `w_i = 1 / mu_i` are frozen at the current
/// fitted means and the weighted least-squares problem is re-solved by Levenberg–Marquardt
/// until the deviance stabilises. A fixed point satisfies the Poisson score equations
/// `sum (y_i - mu_i) / mu_i * d mu_i / d theta = 0`. The reported `weighted_ss` is the deviance.
pub(in crate::solver) fn fit_poisson_irls(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &[ObsRecord],
    init_theta: &[f64],
    config: &SolverConfig,
    cancelled: Option<&AtomicBool>,
) -> Result<LmRunOutput, FitError> {
    check_fit_abort(cancelled)?;
    if config.weighting != WeightingScheme::None || obs.iter().any(|rec| rec.point.explicit_weight.is_some()) {
        return Err(FitError::InvalidParameter {
            name: "weighting",
            reason: "Poisson deviance regression defines variance Var(Y) = mu internally and cannot be combined with least-squares weighting schemes or explicit observation weights".to_owned(),
        });
    }
    for rec in obs {
        if rec.point.y < 0.0 || !rec.point.y.is_finite() {
            return Err(FitError::ImpossibleWeights { reason: "Poisson deviance regression requires non-negative counts (Y >= 0)".to_owned() });
        }
    }
    let mut theta = init_theta.to_vec();
    let mut work_obs = obs.to_vec();
    let sweep_order = compute_sweep_order(&work_obs);
    let sweep_ref = sweep_order.as_deref();
    let mut last_out = if eval_residuals_with_domain_ordered(model, layout, &work_obs, &theta, true, sweep_ref, cancelled).is_some() {
        solve_with_warm_start_with_domain(model, layout, &work_obs, &theta, config, true, cancelled)?
    } else {
        check_fit_abort(cancelled)?;
        if layout.k_free() == 0 {
            return Err(FitError::ImpossibleWeights {
                reason: "Poisson deviance regression requires strictly positive fitted means (mu > 0)".to_owned(),
            });
        } else if !config.use_simplex_warm_start {
            if eval_residuals_with_domain_ordered(model, layout, &work_obs, &theta, false, sweep_ref, cancelled).is_some() {
                return Err(FitError::BadInitialValues {
                    reason: "Starting parameters produce non-positive Poisson predicted means (mu <= 0)".to_owned(),
                });
            }
            check_fit_abort(cancelled)?;
            return Err(FitError::BadInitialValues { reason: "Starting parameters evaluate outside model domain".to_owned() });
        } else {
            // When initial parameters give mu <= 0, rescue via unconstrained LS pre-fit and/or a
            // feasibility-barrier Nelder-Mead search inside parameter bounds before rejecting as impossible.
            let mut ls_cand = None;
            if eval_residuals_with_domain_ordered(model, layout, &work_obs, &theta, false, sweep_ref, cancelled).is_some() {
                match solve_with_warm_start_with_domain(model, layout, &work_obs, &theta, config, false, cancelled) {
                    Ok(out) => ls_cand = Some(out),
                    Err(err) if is_hard_fit_abort(&err) => return Err(err),
                    Err(_) => {}
                }
            }
            check_fit_abort(cancelled)?;
            let ls_outcome = ls_cand.map(|out| {
                if eval_residuals_with_domain_ordered(model, layout, &work_obs, &out.theta, true, sweep_ref, cancelled).is_some() {
                    Ok(out)
                } else {
                    Err(out.theta)
                }
            });
            check_fit_abort(cancelled)?;
            match ls_outcome {
                Some(Ok(feasible_ls)) => feasible_ls,
                other => {
                    let ls_seed = other.as_ref().and_then(|res| res.as_ref().err().map(Vec::as_slice));
                    let feasible = nelder_mead_poisson_feasibility_rescue(model, layout, &work_obs, &theta, cancelled)
                        .or_else(|| ls_seed.and_then(|s| nelder_mead_poisson_feasibility_rescue(model, layout, &work_obs, s, cancelled)));
                    if let Some(start_pos) = feasible {
                        solve_with_warm_start_with_domain(model, layout, &work_obs, &start_pos, config, true, cancelled)?
                    } else {
                        check_fit_abort(cancelled)?;
                        return Err(FitError::ImpossibleWeights {
                            reason: "Poisson deviance regression requires strictly positive fitted means (mu > 0)".to_owned(),
                        });
                    }
                }
            }
        }
    };
    let mut prev_dev = poisson_deviance(&work_obs, &last_out.y_hat).ok_or_else(|| FitError::ImpossibleWeights {
        reason: "Poisson deviance regression requires strictly positive fitted means (mu > 0)".to_owned(),
    })?;
    let mut total_iters = last_out.iterations;
    let bounds = layout.u_bounds();
    let k_free = layout.k_free();
    let mut outer_converged = k_free == 0 && last_out.status == FitStatus::Converged;

    if k_free > 0 {
        let max_passes = config.max_iters.clamp_or_lo(1, 60);
        for _ in 0..max_passes {
            check_fit_abort(cancelled)?;
            theta = last_out.theta.clone();
            assign_poisson_irls_weights(&mut work_obs, &last_out.y_hat)?;
            let next =
                run_trust_region_lm_with_domain(SolverEvalCtx::new(model, layout, &work_obs, cancelled), &theta, config.max_iters, 10.0, true)?;
            total_iters = total_iters.saturating_add(next.iterations);
            let y_scale = work_obs.iter().map(|o| (o.point.y * o.sqrt_weight).abs()).fold(0.0_f64, f64::max).max(1e-12);

            if let Some(dev) = poisson_deviance(&work_obs, &next.y_hat)
                && dev <= prev_dev
            {
                let rel_change = (prev_dev - dev).abs() / prev_dev.max(f64::MIN_POSITIVE);
                let max_step = irls_theta_step(&theta, &next.theta, &next.j_mat, y_scale);
                let next_status = next.status;
                last_out = next;
                prev_dev = dev;
                if next_status == FitStatus::Converged && rel_change < 1e-10 {
                    outer_converged = true;
                    break;
                }
                if next_status == FitStatus::Diverged && max_step == 0.0 {
                    break;
                }
                continue;
            }

            // Step-halving line search on IRLS step when linearization overshoots Poisson deviance
            // or lands at non-positive fitted means (shared with `solve_profile_subproblem_poisson`).
            let halving_in = PoissonStepHalvingInput {
                model,
                layout,
                work_obs: &work_obs,
                curr_theta: &theta,
                trial_theta: &next.theta,
                active_indices: None,
                bounds: &bounds,
                curr_dev: prev_dev,
                sweep_order: sweep_ref,
                cancelled,
            };
            let improved = if let Some(hit) = poisson_deviance_step_halving(&halving_in) {
                let rel_change = (prev_dev - hit.deviance).abs() / prev_dev.max(f64::MIN_POSITIVE);
                let j_mat = compute_jacobian(model, layout, &work_obs, &hit.theta, &hit.y_hat, &bounds).unwrap_or_else(|| next.j_mat.clone());
                last_out = LmRunOutput {
                    theta: hit.theta,
                    weighted_res: hit.weighted_res,
                    y_hat: hit.y_hat,
                    weighted_ss: hit.weighted_ss,
                    j_mat,
                    status: next.status,
                    iterations: next.iterations,
                    final_max_g_cos: next.final_max_g_cos,
                };
                prev_dev = hit.deviance;
                if next.status == FitStatus::Converged && rel_change < 1e-10 {
                    outer_converged = true;
                }
                true
            } else {
                check_fit_abort(cancelled)?;
                false
            };
            if outer_converged {
                break;
            }
            if !improved {
                if next.status == FitStatus::Converged && irls_theta_step(&theta, &next.theta, &next.j_mat, y_scale) < 1e-8 {
                    outer_converged = true;
                } else if next.status == FitStatus::Diverged {
                    last_out.status = FitStatus::Diverged;
                }
                break;
            }
        }
    }

    last_out.iterations = total_iters;
    if !outer_converged && last_out.status != FitStatus::Diverged {
        last_out.status = FitStatus::HitMaxIters;
    }
    assign_poisson_irls_weights(&mut work_obs, &last_out.y_hat)?;
    if let (Some((wr, _, _)), Some(jm)) = (
        eval_residuals_with_domain_ordered(model, layout, &work_obs, &last_out.theta, true, sweep_ref, cancelled),
        compute_jacobian(model, layout, &work_obs, &last_out.theta, &last_out.y_hat, &bounds),
    ) {
        last_out.weighted_res = wr;
        last_out.j_mat = jm;
    }
    last_out.weighted_ss = poisson_deviance(&work_obs, &last_out.y_hat).ok_or_else(|| FitError::ImpossibleWeights {
        reason: "Poisson deviance regression requires strictly positive fitted means (mu > 0)".to_owned(),
    })?;
    Ok(last_out)
}

/// Scale-invariant IRLS parameter step norm combining Jacobian-weighted displacement
/// `||D (theta_next - theta_prev)|| / max(||D theta||, y_scale)` (Moré 1978) with a zero-column
/// fallback so optimal parameters at `0.0` converge cleanly without premature termination on
/// small non-zero physical scales (`AUD-03-23`).
fn irls_theta_step(prev: &[f64], next: &[f64], j_mat: &DenseMatrix, y_scale: f64) -> f64 {
    let mut d_theta_sq = NeumaierSum::new();
    let mut d_step_sq = NeumaierSum::new();
    let mut fallback_max = 0.0_f64;
    let theta_max = prev.iter().chain(next.iter()).map(|v| v.abs()).fold(0.0_f64, f64::max);
    let abs_floor = (1e-12 * theta_max).max(f64::MIN_POSITIVE);
    let mut any_col = false;
    for (j, (&p, &n)) in prev.iter().zip(next.iter()).enumerate() {
        let delta = (n - p).abs();
        let cn = if j < j_mat.ncols() { j_mat.col_norm2(j) } else { 0.0 };
        if cn.is_finite() && cn > 0.0 {
            any_col = true;
            let ds = cn * delta;
            let dt = cn * n.abs().max(p.abs());
            d_step_sq.add(ds * ds);
            d_theta_sq.add(dt * dt);
        } else if delta > 0.0 {
            let denom = p.abs().max(n.abs()).max(abs_floor);
            fallback_max = fallback_max.max(delta / denom);
        }
    }
    if any_col {
        let denom = d_theta_sq.total().sqrt().max(y_scale).max(f64::MIN_POSITIVE);
        (d_step_sq.total().sqrt() / denom).max(fallback_max)
    } else {
        fallback_max
    }
}

/// Outer reweighting tolerance for robust Cauchy fits under each convergence preset.
fn cauchy_outer_tol(strictness: ConvergenceStrictness) -> f64 {
    match strictness {
        ConvergenceStrictness::Quick => 1e-4,
        ConvergenceStrictness::Medium => 1e-6,
        ConvergenceStrictness::Default => 1e-8,
        ConvergenceStrictness::Strict => 1e-10,
    }
}

/// Size of one reweighting step for robust fits: the root-mean-square change in fitted values,
/// `||J * d_theta|| / sqrt(n)`, divided by the robust residual scale `scatter` (RSDR; Motulsky &
/// Brown 2006). Measuring the step against the scatter rather than the size of Y makes the stopping
/// rule unchanged when a constant is added to Y and scale-free when Y is multiplied by a constant
/// (Holland & Welsch 1977). Parameters with a zero Jacobian column fall back to relative change.
fn irls_step_vs_scatter(prev: &[f64], next: &[f64], j_mat: &DenseMatrix, n_obs: usize, scatter: f64) -> f64 {
    let mut d_fit_sq = NeumaierSum::new();
    let mut fallback_max = 0.0_f64;
    let theta_max = prev.iter().chain(next.iter()).map(|v| v.abs()).fold(0.0_f64, f64::max);
    let abs_floor = (1e-12 * theta_max).max(f64::MIN_POSITIVE);
    for (j, (&p, &n)) in prev.iter().zip(next.iter()).enumerate() {
        let delta = (n - p).abs();
        let cn = if j < j_mat.ncols() { j_mat.col_norm2(j) } else { 0.0 };
        if cn.is_finite() && cn > 0.0 {
            let ds = cn * delta;
            d_fit_sq.add(ds * ds);
        } else if delta > 0.0 {
            fallback_max = fallback_max.max(delta / p.abs().max(n.abs()).max(abs_floor));
        }
    }
    let rms_change = d_fit_sq.total().sqrt() / (n_obs.max(1) as f64).sqrt();
    (rms_change / scatter.max(f64::MIN_POSITIVE)).max(fallback_max)
}

/// Recompute Cauchy-weighted residuals and weighted SS under curve-predicted base weights so
/// `RobustCauchy` weighted residuals stay consistent between `ObservedY` and `PredictedY` (`AUD-03-35`).
pub(in crate::solver) fn finalize_cauchy_weighted_residuals(obs: &[ObsRecord], out: &mut LmRunOutput, k_free: usize) {
    let w_y_scale = obs.iter().map(|o| (o.point.y * o.sqrt_weight).abs()).fold(0.0_f64, f64::max).max(f64::MIN_POSITIVE);
    let abs_res: Vec<f64> = obs.iter().zip(out.y_hat.iter()).map(|(o, yh)| ((o.point.y - yh) * o.sqrt_weight).abs()).collect();
    let rsdr = compute_rsdr(&abs_res, k_free).max(1e-12 * w_y_scale);
    let mut w_res = Vec::with_capacity(obs.len());
    let mut ss = NeumaierSum::new();
    for ((rec, &yh), &ar) in obs.iter().zip(out.y_hat.iter()).zip(abs_res.iter()) {
        let z = ar / rsdr;
        let cauchy_sqrt_w = (1.0 / (1.0 + z * z)).sqrt();
        let r = (rec.point.y - yh) * rec.sqrt_weight * cauchy_sqrt_w;
        if !r.is_finite() {
            out.status = FitStatus::ImpossibleWeights;
            return;
        }
        w_res.push(r);
        ss.add(r * r);
    }
    let total_ss = ss.total();
    if !total_ss.is_finite() {
        out.status = FitStatus::ImpossibleWeights;
        return;
    }
    out.weighted_res = w_res;
    out.weighted_ss = total_ss;
}

/// Poisson deviance `D = 2 sum n_i [ y_i ln(y_i / mu_i) - (y_i - mu_i) ]` (McCullagh & Nelder 1989),
/// evaluated stably via `deviance_bd0`. Returns `None` if any observed count is negative/non-finite
/// or any fitted mean `mu <= 0`.
pub(in crate::solver) fn poisson_deviance(obs: &[ObsRecord], y_hat: &[f64]) -> Option<f64> {
    if obs.len() != y_hat.len() || obs.is_empty() {
        return None;
    }
    let mut acc = NeumaierSum::new();
    for (rec, &mu) in obs.iter().zip(y_hat.iter()) {
        if !rec.point.y.is_finite() || rec.point.y < 0.0 || !mu.is_finite() || mu <= 0.0 {
            return None;
        }
        let w_rep = (rec.rep_n.max(1)) as f64;
        acc.add(2.0 * w_rep * deviance_bd0(rec.point.y, mu));
    }
    let dev = acc.total();
    dev.is_finite().then_some(dev)
}

/// Robust Cauchy (Lorentzian) fit minimising `sum ln(1 + (r_{w,i} / RSDR)^2)`, the merit function
/// of Motulsky & Brown (2006, *BMC Bioinformatics* 7:123), with `RSDR` re-estimated from the
/// base-weighted residuals `r_{w,i} = (y_i - \hat{y}_i) * sqrt(w_i)` at every iteration so
/// heteroscedastic weighting schemes (`1/Y^2`, `1/|Y|`, etc.) are standardized consistently.
///
/// Deviation: Motulsky & Brown minimise the Lorentzian merit with a modified Marquardt
/// algorithm; this routine instead uses IRLS with Cauchy weights `w_i = 1 / (1 + z_i^2)`,
/// `z_i = |r_{w,i}| / RSDR` (Holland & Welsch 1977), each weighted subproblem solved by
/// Levenberg–Marquardt. For a fixed scale both reach the same stationary point. Standard
/// errors from this fit are not robust-theory SEs and are not used by ROUT.
///
/// Deviation: Motulsky & Brown ("Unequal weighting", Eqs. 19-22) leave the robust fit unweighted
/// and weight only the outlier test and refit. This routine keeps the base weights `w_i`, because
/// an unweighted fit follows the largest responses when Y spans orders of magnitude and then flags
/// good low-Y points (evidence in `docs/implementation/curve-fitting-implementation.md`, 1.4).
pub(in crate::solver) fn cauchy_marginal_nll(obs: &[ObsRecord], y_hat: &[f64], k_free: usize, w_y_scale: f64) -> f64 {
    let abs_res: Vec<f64> = obs.iter().zip(y_hat.iter()).map(|(o, yh)| ((o.point.y - yh) * o.sqrt_weight).abs()).collect();
    let s = compute_rsdr(&abs_res, k_free).max(1e-6 * w_y_scale);
    let penalty: f64 = abs_res
        .iter()
        .map(|&r| {
            let z = r / s;
            (z * z).ln_1p()
        })
        .sum();
    (obs.len() as f64) * s.ln() + penalty
}

pub(in crate::solver) fn run_cauchy_irls_loop(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &[ObsRecord],
    mut last_out: LmRunOutput,
    config: &SolverConfig,
    w_y_scale: f64,
    cancelled: Option<&AtomicBool>,
) -> Result<LmRunOutput, FitError> {
    let k_free = layout.k_free();
    if k_free == 0 {
        return Ok(last_out);
    }
    let mut work_obs = obs.to_vec();
    let mut total_iters = last_out.iterations;
    let mut outer_converged = false;
    let max_passes = config.max_iters.clamp_or_lo(1, 60);
    let tol = cauchy_outer_tol(config.convergence_strictness);
    for _ in 0..max_passes {
        check_fit_abort(cancelled)?;
        let prev_theta = last_out.theta.clone();
        let abs_res: Vec<f64> = obs.iter().zip(last_out.y_hat.iter()).map(|(o, yh)| ((o.point.y - yh) * o.sqrt_weight).abs()).collect();
        let rsdr = compute_rsdr(&abs_res, k_free).max(1e-12 * w_y_scale);
        for ((rec, orig), &ar) in work_obs.iter_mut().zip(obs.iter()).zip(abs_res.iter()) {
            let z = ar / rsdr;
            let cauchy_w = 1.0 / (1.0 + z * z);
            rec.sqrt_weight = orig.sqrt_weight * cauchy_w.sqrt();
        }
        let next = run_trust_region_lm(model, layout, &work_obs, &prev_theta, config.max_iters, 10.0, cancelled)?;
        total_iters = total_iters.saturating_add(next.iterations);
        let max_step = irls_step_vs_scatter(&prev_theta, &next.theta, &next.j_mat, obs.len(), rsdr);
        last_out = next;
        if last_out.status == FitStatus::Diverged {
            break;
        }
        if max_step < tol && last_out.status == FitStatus::Converged {
            outer_converged = true;
            break;
        }
    }
    last_out.iterations = total_iters;
    if !outer_converged && last_out.status != FitStatus::Diverged {
        last_out.status = FitStatus::HitMaxIters;
    }
    Ok(last_out)
}

/// Canonical observation order by `(ds_local_idx, x0, y, sqrt_weight)` so unsorted inputs follow
/// the exact same QR/sum floating-point path as sorted inputs (`CB-320`). Returns `None` when
/// `obs` is already canonically ordered (zero allocation on the common path).
fn canonical_obs_order(obs: &[ObsRecord]) -> Option<Vec<usize>> {
    let cmp_rec = |a: &ObsRecord, b: &ObsRecord| {
        a.ds_local_idx
            .cmp(&b.ds_local_idx)
            .then_with(|| a.point.x0().total_cmp(&b.point.x0()))
            .then_with(|| a.point.y.total_cmp(&b.point.y))
            .then_with(|| a.sqrt_weight.total_cmp(&b.sqrt_weight))
    };
    let already_ordered = obs.windows(2).all(|w| match w {
        [a, b] => cmp_rec(a, b) != std::cmp::Ordering::Greater,
        _ => true,
    });
    if already_ordered {
        return None;
    }
    let mut order: Vec<usize> = (0..obs.len()).collect();
    order.sort_by(|&a, &b| match (obs.get(a), obs.get(b)) {
        (Some(ra), Some(rb)) => cmp_rec(ra, rb),
        _ => a.cmp(&b),
    });
    Some(order)
}

/// Scatter row-indexed fields of `out` (`weighted_res`, `y_hat`, `j_mat`) from canonical order
/// back to the caller's original observation indices.
fn unpermute_lm_output(out: &mut LmRunOutput, order: &[usize]) -> Result<(), FitError> {
    let n = order.len();
    let mut orig_res = vec![0.0_f64; n];
    let mut orig_yhat = vec![0.0_f64; n];
    for (k, &orig) in order.iter().enumerate() {
        if let (Some(dst), Some(&val)) = (orig_res.get_mut(orig), out.weighted_res.get(k)) {
            *dst = val;
        }
        if let (Some(dst), Some(&val)) = (orig_yhat.get_mut(orig), out.y_hat.get(k)) {
            *dst = val;
        }
    }
    let ncols = out.j_mat.ncols();
    let mut orig_j = DenseMatrix::zeros(n, ncols)?;
    for (k, &orig) in order.iter().enumerate() {
        for c in 0..ncols {
            if let (Some(dst), Some(val)) = (orig_j.get_mut(orig, c), out.j_mat.get(k, c)) {
                *dst = val;
            }
        }
    }
    out.weighted_res = orig_res;
    out.y_hat = orig_yhat;
    out.j_mat = orig_j;
    Ok(())
}

pub(in crate::solver) fn fit_cauchy_irls(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &[ObsRecord],
    init_theta: &[f64],
    config: &SolverConfig,
    cancelled: Option<&AtomicBool>,
) -> Result<LmRunOutput, FitError> {
    check_fit_abort(cancelled)?;
    if let Some(order) = canonical_obs_order(obs) {
        let canon_obs: Vec<ObsRecord> = order.iter().filter_map(|&idx| obs.get(idx).cloned()).collect();
        let mut out = fit_cauchy_irls_ordered(model, layout, &canon_obs, init_theta, config, cancelled)?;
        unpermute_lm_output(&mut out, &order)?;
        return Ok(out);
    }
    fit_cauchy_irls_ordered(model, layout, obs, init_theta, config, cancelled)
}

fn fit_cauchy_irls_ordered(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &[ObsRecord],
    init_theta: &[f64],
    config: &SolverConfig,
    cancelled: Option<&AtomicBool>,
) -> Result<LmRunOutput, FitError> {
    check_fit_abort(cancelled)?;
    let k_free = layout.k_free();
    let w_y_scale = obs.iter().map(|o| (o.point.y * o.sqrt_weight).abs()).fold(0.0_f64, f64::max).max(f64::MIN_POSITIVE);
    let ols_seed = solve_with_warm_start(model, layout, obs, init_theta, config, cancelled)?;
    let mut best = run_cauchy_irls_loop(model, layout, obs, ols_seed, config, w_y_scale, cancelled)?;

    // If L2 OLS warm start chased an outlier into an unrepresentative steep step, also launch
    // Cauchy IRLS directly from a Lorentzian-merit simplex search seeded at `init_theta`.
    if k_free > 0 && config.use_simplex_warm_start {
        let sweep_order = compute_sweep_order(obs);
        let sweep_ref = sweep_order.as_deref();
        let nm_seed = nelder_mead_optimize(layout, init_theta, 500, 0.05, cancelled, |th| {
            if is_cancelled(cancelled) || dsl_budget_error().is_some() {
                return f64::INFINITY;
            }
            let mut clamped = th.to_vec();
            layout.project_u_feasible(&mut clamped);
            eval_residuals_with_domain_ordered(model, layout, obs, &clamped, false, sweep_ref, cancelled)
                .map_or(f64::INFINITY, |(_, y_hat, _)| cauchy_marginal_nll(obs, &y_hat, k_free, w_y_scale))
        });
        check_fit_abort(cancelled)?;
        if let Some(seed_th) = nm_seed
            && let Some((w_res, y_hat, ss)) = eval_residuals_with_domain_ordered(model, layout, obs, &seed_th, false, sweep_ref, cancelled)
            && let Ok(j_mat) = DenseMatrix::zeros(obs.len(), k_free)
        {
            let seed_out = LmRunOutput {
                theta: seed_th,
                weighted_res: w_res,
                y_hat,
                weighted_ss: ss,
                j_mat,
                status: FitStatus::Converged,
                iterations: 0,
                final_max_g_cos: f64::INFINITY,
            };
            match run_cauchy_irls_loop(model, layout, obs, seed_out, config, w_y_scale, cancelled) {
                Ok(alt) => {
                    let best_nll = cauchy_marginal_nll(obs, &best.y_hat, k_free, w_y_scale);
                    let alt_nll = cauchy_marginal_nll(obs, &alt.y_hat, k_free, w_y_scale);
                    let prefer_alt_status = alt.status == FitStatus::Converged && best.status != FitStatus::Converged && alt_nll <= best_nll + 1e-6;
                    if alt_nll + 1e-6 < best_nll || prefer_alt_status {
                        best = alt;
                    }
                }
                Err(err) if is_hard_fit_abort(&err) => return Err(err),
                Err(_) => {}
            }
        } else {
            check_fit_abort(cancelled)?;
        }
    }
    Ok(best)
}

/// Robust Cauchy (Lorentzian) regression under curve-predicted heteroscedastic weights
/// (`WeightingSource::PredictedY`, `W4-4`):
/// 1. Run an initial unweighted Cauchy IRLS fit so outliers cannot distort initial predicted heights.
/// 2. Compute predicted-Y base weights `w_i = 1 / |y_hat_i|^k`, then alternate solving the
///    base-weighted Cauchy IRLS subproblem and refreshing `w_i` from the updated robust curve
///    until parameter estimates stabilize.
pub(in crate::solver) fn fit_cauchy_predicted_y_irls(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &mut [ObsRecord],
    init_theta: &[f64],
    config: &SolverConfig,
    cancelled: Option<&AtomicBool>,
) -> Result<LmRunOutput, FitError> {
    check_fit_abort(cancelled)?;
    reset_observations_unweighted(obs)?;
    if let Some(order) = canonical_obs_order(obs) {
        let mut canon_obs: Vec<ObsRecord> = order.iter().filter_map(|&idx| obs.get(idx).cloned()).collect();
        let mut out = fit_cauchy_predicted_y_irls_ordered(model, layout, &mut canon_obs, init_theta, config, cancelled)?;
        for (k, &orig) in order.iter().enumerate() {
            if let (Some(dst), Some(src)) = (obs.get_mut(orig), canon_obs.get(k)) {
                *dst = src.clone();
            }
        }
        unpermute_lm_output(&mut out, &order)?;
        return Ok(out);
    }
    fit_cauchy_predicted_y_irls_ordered(model, layout, obs, init_theta, config, cancelled)
}

fn fit_cauchy_predicted_y_irls_ordered(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &mut [ObsRecord],
    init_theta: &[f64],
    config: &SolverConfig,
    cancelled: Option<&AtomicBool>,
) -> Result<LmRunOutput, FitError> {
    check_fit_abort(cancelled)?;
    let mut last_out = fit_cauchy_irls_ordered(model, layout, obs, init_theta, config, cancelled)?;
    if matches!(last_out.status, FitStatus::Diverged | FitStatus::BadInitialValues) {
        return Ok(last_out);
    }
    if !apply_predicted_y_weights(obs, &last_out.y_hat, config.weighting) {
        last_out.status = FitStatus::ImpossibleWeights;
        return Ok(last_out);
    }
    let k_free = layout.k_free();
    if k_free == 0 {
        finalize_cauchy_weighted_residuals(obs, &mut last_out, 0);
        return Ok(last_out);
    }

    let mut total_iters = last_out.iterations;
    let mut outer_converged = false;
    let max_passes = config.max_iters.clamp_or_lo(1, 25);
    let outer_tol = cauchy_outer_tol(config.convergence_strictness);
    let sweep_order = compute_sweep_order(obs);
    let sweep_ref = sweep_order.as_deref();
    for _ in 0..max_passes {
        check_fit_abort(cancelled)?;
        let prev_theta = last_out.theta.clone();
        let w_y_scale = obs.iter().map(|o| (o.point.y * o.sqrt_weight).abs()).fold(0.0_f64, f64::max).max(f64::MIN_POSITIVE);
        let Some((w_res, y_hat, ss)) = eval_residuals_with_domain_ordered(model, layout, obs, &prev_theta, false, sweep_ref, cancelled) else {
            check_fit_abort(cancelled)?;
            last_out.iterations = total_iters;
            last_out.status = FitStatus::ImpossibleWeights;
            return Ok(last_out);
        };
        let seed_out = LmRunOutput {
            theta: prev_theta.clone(),
            weighted_res: w_res,
            y_hat,
            weighted_ss: ss,
            j_mat: last_out.j_mat.clone(),
            status: FitStatus::Converged,
            iterations: 0,
            final_max_g_cos: f64::INFINITY,
        };
        let next = run_cauchy_irls_loop(model, layout, obs, seed_out, config, w_y_scale, cancelled)?;
        total_iters = total_iters.saturating_add(next.iterations);
        if !apply_predicted_y_weights(obs, &next.y_hat, config.weighting) {
            let mut failed = next;
            failed.iterations = total_iters;
            failed.status = FitStatus::ImpossibleWeights;
            return Ok(failed);
        }
        let next_w_y_scale = obs.iter().map(|o| (o.point.y * o.sqrt_weight).abs()).fold(0.0_f64, f64::max).max(f64::MIN_POSITIVE);
        let abs_res: Vec<f64> = obs.iter().zip(next.y_hat.iter()).map(|(o, yh)| ((o.point.y - yh) * o.sqrt_weight).abs()).collect();
        let scatter = compute_rsdr(&abs_res, k_free).max(1e-12 * next_w_y_scale);
        let max_step = irls_step_vs_scatter(&prev_theta, &next.theta, &next.j_mat, obs.len(), scatter);
        last_out = next;
        if last_out.status == FitStatus::Diverged {
            break;
        }
        // The outer Predicted-Y pass wraps a full Cauchy reweighting loop, so it stops at 10x that loop's tolerance.
        if last_out.status == FitStatus::Converged && max_step < 10.0 * outer_tol {
            outer_converged = true;
            break;
        }
    }

    last_out.iterations = total_iters;
    if !outer_converged && last_out.status != FitStatus::Diverged {
        last_out.status = FitStatus::HitMaxIters;
    }
    finalize_cauchy_weighted_residuals(obs, &mut last_out, k_free);
    Ok(last_out)
}

/// Curve-predicted weighted least squares by iteratively reweighted least squares (IRLS;
/// Carroll & Ruppert 1988; Motulsky & Christopoulos 2004):
/// 1. Run an unweighted (`w_i = 1`) Levenberg–Marquardt fit from `init_theta` so inaccurate
///    starting values do not blow up initial weights.
/// 2. Evaluate `w_i = 1 / |y_hat_i|^k` from the fitted curve height (returning
///    `FitStatus::ImpossibleWeights` if any `y_hat_i == 0`), preserving `(Mean, SD, n)` sufficient
///    statistics (`sqrt_weight = sqrt(w_i * n_i)` and `ss_within = w_i * (n_i - 1) * SD_i^2`).
/// 3. Re-optimize `theta` holding `w_i` fixed during each inner LM pass, then refresh `w_i` from
///    the updated curve until the relative change in weighted SS stabilizes.
pub(in crate::solver) fn fit_predicted_y_irls(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    obs: &mut [ObsRecord],
    init_theta: &[f64],
    config: &SolverConfig,
    cancelled: Option<&AtomicBool>,
) -> Result<LmRunOutput, FitError> {
    check_fit_abort(cancelled)?;
    reset_observations_unweighted(obs)?;
    let mut last_out = solve_with_warm_start(model, layout, obs, init_theta, config, cancelled)?;
    if matches!(last_out.status, FitStatus::Diverged | FitStatus::BadInitialValues) {
        return Ok(last_out);
    }
    if !apply_predicted_y_weights(obs, &last_out.y_hat, config.weighting) {
        last_out.status = FitStatus::ImpossibleWeights;
        return Ok(last_out);
    }
    let bounds = layout.u_bounds();
    let sweep_order = compute_sweep_order(obs);
    let sweep_ref = sweep_order.as_deref();
    if let Some((w_res, y_hat, ss_no_within)) = eval_residuals_with_domain_ordered(model, layout, obs, &last_out.theta, false, sweep_ref, cancelled) {
        last_out.weighted_res = w_res;
        last_out.y_hat = y_hat;
        last_out.weighted_ss = ss_no_within;
    } else {
        check_fit_abort(cancelled)?;
        last_out.status = FitStatus::ImpossibleWeights;
        return Ok(last_out);
    }
    let k_free = layout.k_free();
    if k_free == 0 {
        return Ok(last_out);
    }

    let irls_tol = match config.convergence_strictness {
        ConvergenceStrictness::Quick => 1e-4_f64,
        ConvergenceStrictness::Medium => 1e-6_f64,
        ConvergenceStrictness::Strict | ConvergenceStrictness::Default => 1e-10_f64,
    };
    let mut prev_wss = last_out.weighted_ss + obs_ss_within(obs);
    let mut total_iters = last_out.iterations;
    let mut outer_converged = false;
    let max_passes = config.max_iters.clamp_or_lo(1, 50);

    for _ in 0..max_passes {
        check_fit_abort(cancelled)?;
        let prev_theta = last_out.theta.clone();
        let next = run_trust_region_lm_with_options(
            model,
            layout,
            obs,
            &prev_theta,
            LmRunOptions {
                max_iters: config.max_iters,
                init_factor: 10.0,
                require_positive_mean: false,
                strictness: config.convergence_strictness,
                cancelled,
            },
        )?;
        total_iters = total_iters.saturating_add(next.iterations);
        if !apply_predicted_y_weights(obs, &next.y_hat, config.weighting) {
            let mut failed = next;
            failed.iterations = total_iters;
            failed.status = FitStatus::ImpossibleWeights;
            return Ok(failed);
        }
        let w_y_scale = obs.iter().map(|o| (o.point.y * o.sqrt_weight).abs()).fold(0.0_f64, f64::max).max(f64::MIN_POSITIVE);
        let max_step = irls_theta_step(&prev_theta, &next.theta, &next.j_mat, w_y_scale);
        last_out = next;
        if let Some((w_res, y_hat, ss_no_within)) =
            eval_residuals_with_domain_ordered(model, layout, obs, &last_out.theta, false, sweep_ref, cancelled)
        {
            last_out.weighted_res = w_res;
            last_out.y_hat = y_hat;
            last_out.weighted_ss = ss_no_within;
        } else {
            check_fit_abort(cancelled)?;
            last_out.iterations = total_iters;
            last_out.status = FitStatus::ImpossibleWeights;
            return Ok(last_out);
        }
        let new_wss = last_out.weighted_ss + obs_ss_within(obs);
        let rel_ss_change = (prev_wss - new_wss).abs() / prev_wss.abs().max(f64::MIN_POSITIVE);
        prev_wss = new_wss;

        if last_out.status == FitStatus::Diverged {
            break;
        }
        if last_out.status == FitStatus::Converged && ((rel_ss_change < irls_tol && max_step < irls_tol.max(1e-8)) || max_step < 1e-10) {
            outer_converged = true;
            break;
        }
    }

    last_out.iterations = total_iters;
    if !outer_converged && last_out.status != FitStatus::Diverged {
        last_out.status = FitStatus::HitMaxIters;
    }
    if let Some(jm) = compute_jacobian(model, layout, obs, &last_out.theta, &last_out.y_hat, &bounds) {
        last_out.j_mat = jm;
    }
    Ok(last_out)
}

pub(in crate::solver) fn compute_unscaled_cov(j_mat: &DenseMatrix) -> Option<DenseMatrix> {
    let p = j_mat.ncols();
    let nrows = j_mat.nrows();
    if p == 0 || nrows < p {
        return None;
    }
    let mut col_norms = vec![0.0_f64; p];
    let mut j_scaled = DenseMatrix::zeros(nrows, p).ok()?;
    for (c, cn_slot) in col_norms.iter_mut().enumerate().take(p) {
        let cn = j_mat.col_norm2(c);
        if !cn.is_finite() || cn <= 0.0 {
            return None;
        }
        *cn_slot = cn;
        let inv_cn = 1.0 / cn;
        for r in 0..nrows {
            if let Some(slot) = j_scaled.get_mut(r, c) {
                *slot = j_mat.get(r, c).unwrap_or(0.0) * inv_cn;
            }
        }
    }
    let pqr = qr_col_pivoted(&j_scaled).ok()?;
    if pqr.rank() < p {
        return None;
    }
    let inv_scaled = pqr.xtx_inverse().ok()?;
    let mut inv = DenseMatrix::zeros(p, p).ok()?;
    for (i, &di) in col_norms.iter().enumerate() {
        for (j, &dj) in col_norms.iter().enumerate() {
            if let Some(slot) = inv.get_mut(i, j) {
                *slot = (inv_scaled.get(i, j).unwrap_or(0.0) / di) / dj;
            }
        }
    }
    Some(inv)
}

#[cfg(test)]
#[path = "irls_tests.rs"]
mod tests;

//! Nelder–Mead simplex warm-start and feasibility rescue helpers (Nelder & Mead 1965; Lagarias et al. 1998).

use std::sync::atomic::AtomicBool;

use super::super::layout::{ObsRecord, ParameterLayout, dsl_budget_error, is_cancelled};
use super::{compute_sweep_order, eval_residuals_with_domain_ordered};
use curvebook_fit_models::library::ParametricModel;

fn build_initial_simplex<F>(
    layout: &ParameterLayout,
    seed: &[f64],
    zero_step: f64,
    cancelled: Option<&AtomicBool>,
    eval_obj: &mut F,
) -> Option<Vec<(Vec<f64>, f64)>>
where
    F: FnMut(&[f64]) -> f64,
{
    let k = layout.k_free();
    let bounds = layout.u_bounds();
    let mut simplex: Vec<(Vec<f64>, f64)> = Vec::with_capacity(k + 1);
    let mut v0 = seed.to_vec();
    layout.project_u_feasible(&mut v0);
    let f0 = eval_obj(&v0);
    if is_cancelled(cancelled) || dsl_budget_error().is_some() {
        return None;
    }
    simplex.push((v0.clone(), f0));

    for (j, (&v0_j, &bound_j)) in v0.iter().zip(bounds.iter()).enumerate().take(k) {
        let mut vj = v0.clone();
        let step = if v0_j.abs() > 1e-8 { 0.1 * v0_j } else { zero_step };
        let v_tol = 1e-15 * v0_j.abs().max(f64::MIN_POSITIVE);
        *vj.get_mut(j)? = v0_j + step;
        layout.project_u_feasible(&mut vj);
        if (*vj.get(j)? - v0_j).abs() <= v_tol {
            *vj.get_mut(j)? = v0_j - step;
            layout.project_u_feasible(&mut vj);
        }
        if (*vj.get(j)? - v0_j).abs() <= v_tol
            && let (Some(l), Some(u)) = bound_j
            && u > l
        {
            *vj.get_mut(j)? = 0.5 * l + 0.5 * u;
            layout.project_u_feasible(&mut vj);
        }
        let fj = eval_obj(&vj);
        if is_cancelled(cancelled) || dsl_budget_error().is_some() {
            return None;
        }
        simplex.push((vj, fj));
    }
    Some(simplex)
}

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
    if seed.len() != k {
        return None;
    }
    let mut simplex = build_initial_simplex(layout, seed, zero_step, cancelled, &mut eval_obj)?;

    let mut evals = k + 1;
    while evals < max_evals {
        if is_cancelled(cancelled) || dsl_budget_error().is_some() {
            return None;
        }
        simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
        let (worst_entry, rest) = simplex.split_last()?;
        let best_f = rest.first()?.1;
        let second_worst_f = rest.last()?.1;
        let worst_f = worst_entry.1;
        if best_f.is_finite() && worst_f.is_finite() {
            let spread = (worst_f - best_f).abs();
            if spread <= 1e-12 * best_f.abs().max(f64::MIN_POSITIVE) {
                break;
            }
        }

        let mut centroid = vec![0.0_f64; k];
        for (v, _) in rest {
            for (c, &x) in centroid.iter_mut().zip(v.iter()) {
                *c += x;
            }
        }
        for c in &mut centroid {
            *c /= k as f64;
        }

        let worst_v = &worst_entry.0;
        let mut xr: Vec<f64> = centroid.iter().zip(worst_v.iter()).map(|(c, w)| c + (c - w)).collect();
        layout.project_u_feasible(&mut xr);
        let fr = eval_obj(&xr);
        evals += 1;

        if fr < best_f {
            let mut xe: Vec<f64> = centroid.iter().zip(xr.iter()).map(|(c, r)| c + 2.0 * (r - c)).collect();
            layout.project_u_feasible(&mut xe);
            let fe = eval_obj(&xe);
            evals += 1;
            if let Some(last) = simplex.last_mut() {
                *last = if fe < fr { (xe, fe) } else { (xr, fr) };
            }
        } else if fr < second_worst_f {
            if let Some(last) = simplex.last_mut() {
                *last = (xr, fr);
            }
        } else {
            let use_outside = fr < worst_f;
            let base = if use_outside { xr.as_slice() } else { worst_v.as_slice() };
            let f_base = if use_outside { fr } else { worst_f };
            let mut xc: Vec<f64> = centroid.iter().zip(base.iter()).map(|(c, b)| c + 0.5 * (b - c)).collect();
            layout.project_u_feasible(&mut xc);
            let fc = eval_obj(&xc);
            evals += 1;
            if fc <= f_base {
                if let Some(last) = simplex.last_mut() {
                    *last = (xc, fc);
                }
            } else if let Some((best_entry, tail)) = simplex.split_first_mut() {
                let best = &best_entry.0;
                for vert in tail {
                    if is_cancelled(cancelled) || dsl_budget_error().is_some() {
                        return None;
                    }
                    for (vj, &b) in vert.0.iter_mut().zip(best.iter()) {
                        *vj = b + 0.5 * (*vj - b);
                    }
                    layout.project_u_feasible(&mut vert.0);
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
    if let Some((best_vec, best_f)) = simplex.first()
        && best_f.is_finite()
    {
        let mut best = best_vec.clone();
        layout.project_u_feasible(&mut best);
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
    let sweep_order = compute_sweep_order(obs);
    let sweep_ref = sweep_order.as_deref();
    nelder_mead_optimize(layout, seed, max_evals, 0.05, cancelled, |th| {
        if is_cancelled(cancelled) || dsl_budget_error().is_some() {
            return f64::INFINITY;
        }
        let mut clamped = th.to_vec();
        layout.project_u_feasible(&mut clamped);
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
    let sweep_order = compute_sweep_order(obs);
    let sweep_ref = sweep_order.as_deref();
    let y_scale = obs.iter().map(|o| o.point.y.abs()).fold(0.0_f64, f64::max).max(1e-6);
    let eps_pos = 1e-4 * y_scale;
    let cand = nelder_mead_optimize(layout, seed, 400, 1.0, cancelled, |th| {
        if is_cancelled(cancelled) || dsl_budget_error().is_some() {
            return f64::INFINITY;
        }
        let mut clamped = th.to_vec();
        layout.project_u_feasible(&mut clamped);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::layout::build_observations;
    use crate::types::{DataPoint, DatasetSeries, EquationCategory, HookContext};
    use curvebook_doc::{ParameterRule, ParameterScope, WeightingScheme};

    struct AffineModel;

    impl ParametricModel for AffineModel {
        fn id(&self) -> &'static str {
            "test_affine_poisson"
        }
        fn name(&self) -> &'static str {
            "Test Affine Poisson"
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
            if params.len() < 2 || !x0.is_finite() || !params[0].is_finite() || !params[1].is_finite() {
                return None;
            }
            Some(params[0] + params[1] * x0)
        }
        fn initial_guess(&self, _points: &[DataPoint]) -> Vec<f64> {
            vec![1.0, 1.0]
        }
    }

    fn sample_dataset() -> Vec<DatasetSeries> {
        vec![DatasetSeries {
            data_set_index: 0,
            label: "counts".to_owned(),
            points: vec![DataPoint::xy(0.0, 2.0), DataPoint::xy(1.0, 4.0), DataPoint::xy(2.0, 6.0), DataPoint::xy(3.0, 8.0)],
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        }]
    }

    #[test]
    fn poisson_feasibility_rescue_recovers_strictly_positive_predictions_from_infeasible_seed() {
        let model = AffineModel;
        let datasets = sample_dataset();
        let layout = ParameterLayout::build(&model, &datasets, &HookContext::default(), &[]).expect("layout");
        let obs = build_observations(&datasets, WeightingScheme::None, false).expect("obs");

        let infeasible_seed = [0.0, 0.5];
        assert!(eval_residuals_with_domain_ordered(&model, &layout, &obs, &infeasible_seed, true, None, None).is_none());

        let rescued = nelder_mead_poisson_feasibility_rescue(&model, &layout, &obs, &infeasible_seed, None).expect("rescued theta");
        assert_eq!(rescued.len(), 2);
        let (_, y_hat, ss) =
            eval_residuals_with_domain_ordered(&model, &layout, &obs, &rescued, true, None, None).expect("rescued point must be strictly positive");
        assert!(y_hat.iter().all(|&mu| mu.is_finite() && mu > 0.0));
        assert!(ss < 1e-4, "expected rescue to fit counts closely, got ss={ss}");

        let cancelled = AtomicBool::new(true);
        assert!(nelder_mead_poisson_feasibility_rescue(&model, &layout, &obs, &infeasible_seed, Some(&cancelled)).is_none());
    }

    #[test]
    fn poisson_feasibility_rescue_returns_none_when_bounds_forbid_positive_mean() {
        let model = AffineModel;
        let datasets = sample_dataset();
        let rules = vec![
            ParameterRule {
                name: "a".to_owned(),
                scope: ParameterScope::Local,
                initial_override: Some(-2.0),
                lower_bound: Some(-10.0),
                upper_bound: Some(-1.0),
            },
            ParameterRule {
                name: "b".to_owned(),
                scope: ParameterScope::Local,
                initial_override: Some(-1.0),
                lower_bound: Some(-10.0),
                upper_bound: Some(0.0),
            },
        ];
        let layout = ParameterLayout::build(&model, &datasets, &HookContext::default(), &rules).expect("layout");
        let obs = build_observations(&datasets, WeightingScheme::None, false).expect("obs");
        assert!(nelder_mead_poisson_feasibility_rescue(&model, &layout, &obs, &[-2.0, -1.0], None).is_none());
    }
}

//! Per-dataset result assembly: parameter summaries, statistics, and diagnostics.
//!
//! References:
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.

use curvebook_doc::{CiBound, FitMethod};
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::sum::NeumaierSum;

use crate::diagnostics::{CovarianceDiagnostics, compute_rsdr, runs_test_with_scale_at_alpha};
use crate::solver::curves::{CurveOverlayContext, InterpolateCtx, build_curve_overlay, interpolate_x_from_y, interpolate_y_from_x, inverse_targets};
use crate::solver::inference::{compute_r_squared_scaled, residual_sum_of_squares_scaled, scaled_rms, total_sum_of_squares_scaled};
use crate::solver::irls::poisson_deviance;
use crate::solver::layout::{ObsRecord, ParamBinding, ParameterLayout, dsl_budget_error};
use crate::solver::lm::{LmRunOutput, fd_step_size};
use crate::solver::results::{FittedDatasetResult, FittedParameterSummary, InferenceAvailability, InterpolatedUnknown, SolverConfig};
use curvebook_fit_models::error::{FitError, FitIdentifiability, FitStatus, ParameterNote};
use curvebook_fit_models::library::ParametricModel;
use curvebook_fit_models::types::{DatasetSeries, DerivedScalar};

/// Inputs for building [`FittedParameterSummary`] entries from a finalized covariance/CI pass.
pub(in crate::solver) struct ParamSummaryInputs<'a> {
    pub(in crate::solver) theta: &'a [f64],
    pub(in crate::solver) cov: &'a CovarianceDiagnostics,
    pub(in crate::solver) hougaard: &'a [f64],
    pub(in crate::solver) profile_cis: &'a [(CiBound, CiBound)],
    pub(in crate::solver) unstable: &'a [bool],
    pub(in crate::solver) rel_bound_hits: &'a [bool],
    pub(in crate::solver) inference_availability: InferenceAvailability,
    pub(in crate::solver) report_all: bool,
    pub(in crate::solver) exact_zero_var_slots: &'a [bool],
}

pub(in crate::solver) fn build_fitted_parameter_summaries(layout: &ParameterLayout, inputs: &ParamSummaryInputs<'_>) -> Vec<FittedParameterSummary> {
    let ParamSummaryInputs { theta, cov, hougaard, profile_cis, unstable, rel_bound_hits, inference_availability, report_all, exact_zero_var_slots } =
        *inputs;
    let is_robust = inference_availability.is_not_applicable_in_robust_mode();
    let mut parameters = Vec::with_capacity(layout.k_free());
    for (idx, slot) in layout.free_slots.iter().enumerate() {
        let est = theta.get(idx).copied().unwrap_or(f64::NAN);
        let (ci_lo, ci_hi) = profile_cis.get(idx).copied().unwrap_or((CiBound::Open, CiBound::Open));
        let mut notes = Vec::new();
        if slot.is_shared {
            notes.push(ParameterNote::SharedGlobal);
        }
        if slot.lower.is_some_and(|l| (est - l).abs() <= 1e-9 * est.abs().max(l.abs()).max(f64::MIN_POSITIVE))
            || rel_bound_hits.get(idx).copied().unwrap_or(false)
        {
            notes.push(ParameterNote::HitLowerBound);
        }
        if slot.upper.is_some_and(|u| (u - est).abs() <= 1e-9 * est.abs().max(u.abs()).max(f64::MIN_POSITIVE)) {
            notes.push(ParameterNote::HitUpperBound);
        }
        if !report_all {
            if unstable.get(idx).copied().unwrap_or(false) {
                notes.push(ParameterNote::Unstable);
            } else if !is_robust
                && (cov.dependencies.get(idx).copied().unwrap_or(0.0) > 0.9999
                    || (!exact_zero_var_slots.get(idx).copied().unwrap_or(false)
                        && cov.ambiguous
                        && !cov.standard_errors.get(idx).copied().unwrap_or(f64::NAN).is_finite()))
            {
                notes.push(ParameterNote::Ambiguous);
            }
        }
        if !is_robust && (matches!(ci_lo, CiBound::Open) || matches!(ci_hi, CiBound::Open)) {
            notes.push(ParameterNote::UnboundedCi);
        }

        parameters.push(FittedParameterSummary {
            slot_index: idx,
            name: slot.name.clone(),
            dataset_index: slot.dataset_idx,
            estimate: est,
            se: if is_robust { f64::NAN } else { cov.standard_errors.get(idx).copied().unwrap_or(f64::NAN) },
            ci_lower: if is_robust { CiBound::Open } else { ci_lo },
            ci_upper: if is_robust { CiBound::Open } else { ci_hi },
            symmetric_ci_lower: if is_robust { f64::NAN } else { cov.symmetric_ci_lower.get(idx).copied().unwrap_or(f64::NAN) },
            symmetric_ci_upper: if is_robust { f64::NAN } else { cov.symmetric_ci_upper.get(idx).copied().unwrap_or(f64::NAN) },
            dependency: if is_robust { f64::NAN } else { cov.dependencies.get(idx).copied().unwrap_or(f64::NAN) },
            hougaard_g1: if is_robust { f64::NAN } else { hougaard.get(idx).copied().unwrap_or(f64::NAN) },
            notes,
            inference_availability,
        });
    }
    parameters
}

pub(in crate::solver) struct DatasetAssemblyConfig<'a> {
    pub(in crate::solver) cov_unscaled: Option<&'a DenseMatrix>,
    pub(in crate::solver) cov: &'a CovarianceDiagnostics,
    pub(in crate::solver) parameters: &'a [FittedParameterSummary],
    pub(in crate::solver) sigma_w: f64,
    pub(in crate::solver) weight_scale: f64,
    pub(in crate::solver) t_crit: f64,
    pub(in crate::solver) rsd: f64,
    pub(in crate::solver) ambiguous: bool,
    pub(in crate::solver) curvature: Option<&'a crate::diagnostics::BatesWattsCurvature>,
    pub(in crate::solver) relative_offset_orthogonality: Option<f64>,
    pub(in crate::solver) solver: &'a SolverConfig,
}

/// Propagate standard errors and confidence intervals onto [`DerivedScalar`] transforms:
/// - **1-parameter monotonic transforms** (e.g. `10^LogEC50`, `10^(-pKB)`, `ln(2)/K`, `1/Wavelength`,
///   `2*Width`): delta-method SE `|dg/dtheta| * SE_theta` and exact endpoint transformation of the
///   parameter's active CI, reversing bounds whenever the derivative is negative (and omitting the
///   CI when the interval crosses a domain singularity or non-monotonic extremum).
/// - **Multi-parameter transforms** (e.g. `Span = Top - Bottom`, Logistic/Gompertz `InflectionPoint`,
///   multi-parameter DSL `[Transforms]`): first-order delta-method `SE = sqrt(g^T Cov g)` and
///   two-sided `est +/- t_crit * SE`.
/// - **Robust (Cauchy) mode (`R4.5`)**: suppresses `se`, `ci_lower`, and `ci_upper` (`None`).
fn lookup_finite_scalar(list: &[DerivedScalar], name: &str) -> Option<f64> {
    list.iter().find(|s| s.name == name).map(|s| s.value).filter(|v| v.is_finite())
}

struct DerivedEvalCtx<'a> {
    model: &'a dyn ParametricModel,
    layout: &'a ParameterLayout,
    theta: &'a [f64],
    ds_local_idx: usize,
    model_ds_idx: usize,
}

fn compute_derived_scalar_grads(ctx: &DerivedEvalCtx<'_>, scalars: &[DerivedScalar]) -> (Vec<Vec<f64>>, Vec<bool>) {
    let k = ctx.layout.k_free();
    let n_sc = scalars.len();
    let mut grads = vec![vec![0.0_f64; k]; n_sc];
    let mut grad_valid = vec![true; n_sc];
    let mut work_theta = ctx.theta.to_vec();
    let mut work_params = vec![0.0_f64; ctx.layout.p_model];

    for (slot, (info, &xj)) in ctx.layout.free_slots.iter().zip(ctx.theta.iter()).enumerate().take(k) {
        if let Some(local_d) = info.ds_local_idx
            && local_d != ctx.ds_local_idx
        {
            continue;
        }
        let h_c = fd_step_size(xj, 1e-6, info.lower, info.upper);
        let in_ub = h_c > 0.0 && info.upper.is_none_or(|u| xj + h_c <= u);
        let in_lb = h_c > 0.0 && info.lower.is_none_or(|l| xj - h_c >= l);

        let plus_list = if in_ub {
            if let Some(w) = work_theta.get_mut(slot) {
                *w = xj + h_c;
            }
            ctx.layout.expand_params_into(&work_theta, ctx.ds_local_idx, &mut work_params);
            Some(ctx.model.derived_transforms_for_dataset(&work_params, ctx.model_ds_idx))
        } else {
            None
        };
        let minus_list = if in_lb {
            if let Some(w) = work_theta.get_mut(slot) {
                *w = xj - h_c;
            }
            ctx.layout.expand_params_into(&work_theta, ctx.ds_local_idx, &mut work_params);
            Some(ctx.model.derived_transforms_for_dataset(&work_params, ctx.model_ds_idx))
        } else {
            None
        };
        if let Some(w) = work_theta.get_mut(slot) {
            *w = xj;
        }

        for ((sc, grad_row), valid_slot) in scalars.iter().zip(grads.iter_mut()).zip(grad_valid.iter_mut()) {
            if !sc.value.is_finite() {
                *valid_slot = false;
                continue;
            }
            let vp = plus_list.as_deref().and_then(|l| lookup_finite_scalar(l, &sc.name));
            let vm = minus_list.as_deref().and_then(|l| lookup_finite_scalar(l, &sc.name));
            if let (Some(p), Some(q)) = (vp, vm) {
                let d = (p - q) / (2.0 * h_c);
                if d.is_finite() {
                    if let Some(g_cell) = grad_row.get_mut(slot) {
                        *g_cell = d;
                    }
                    continue;
                }
            }
            // One-sided fallback near bounds or domain boundaries.
            let h_f = fd_step_size(xj, 1.5e-8, info.lower, info.upper);
            let mut found = None;
            for sign in [1.0_f64, -1.0_f64] {
                let xt = xj + sign * h_f;
                if h_f <= 0.0 || info.lower.is_some_and(|l| xt < l) || info.upper.is_some_and(|u| xt > u) {
                    continue;
                }
                if let Some(w) = work_theta.get_mut(slot) {
                    *w = xt;
                }
                ctx.layout.expand_params_into(&work_theta, ctx.ds_local_idx, &mut work_params);
                let trial = ctx.model.derived_transforms_for_dataset(&work_params, ctx.model_ds_idx);
                if let Some(w) = work_theta.get_mut(slot) {
                    *w = xj;
                }
                if let Some(vt) = lookup_finite_scalar(&trial, &sc.name) {
                    let d = (vt - sc.value) / (sign * h_f);
                    if d.is_finite() {
                        found = Some(d);
                        break;
                    }
                }
            }
            if let Some(d) = found {
                if let Some(g_cell) = grad_row.get_mut(slot) {
                    *g_cell = d;
                }
            } else {
                *valid_slot = false;
            }
        }
    }
    (grads, grad_valid)
}

fn open_ray_monotone_direction(param_name: &str, derived_name: &str, p_lo: CiBound, p_hi: CiBound) -> Option<bool> {
    let p_lower = param_name.to_ascii_lowercase();
    let d_lower = derived_name.to_ascii_lowercase();
    let is_log_to_linear = (p_lower == "logki" && d_lower == "ki")
        || (p_lower == "logkihi" && d_lower == "kihi")
        || (p_lower == "logkilo" && d_lower == "kilo")
        || (p_lower == "logec50" && d_lower == "ec50")
        || (p_lower == "logic50" && d_lower == "ic50")
        || (p_lower.starts_with("logec50") && d_lower == p_lower.trim_start_matches("log"))
        || (p_lower.starts_with("logic50") && d_lower == p_lower.trim_start_matches("log"))
        || (p_lower.starts_with("logki") && d_lower.starts_with("logic50"));
    if is_log_to_linear {
        return Some(true);
    }
    if p_lower == "pkb" && d_lower == "kb" {
        return Some(false);
    }
    // Reciprocal decay transforms (HalfLife / Tau = c / K) are strictly decreasing only on the
    // strictly positive ray; open lower rays can cross the K = 0 pole.
    if matches!(p_lower.as_str(), "k" | "koff" | "kfast" | "kslow" | "kobs") && matches!(d_lower.as_str(), "halflife" | "tau") {
        return match (p_lo, p_hi) {
            (CiBound::Finite(lo), CiBound::Open) if lo.is_finite() && lo > 0.0 => Some(false),
            _ => None,
        };
    }
    None
}

fn propagate_single_param_derived_ci(ctx: &DerivedEvalCtx<'_>, sc: &mut DerivedScalar, slot: usize, grad_s: f64, cfg: &DatasetAssemblyConfig<'_>) {
    let se_s = cfg.cov.standard_errors.get(slot).copied().unwrap_or(f64::NAN);
    if se_s.is_finite() && se_s > 0.0 {
        let se = grad_s.abs() * se_s;
        if se.is_finite() && se > 0.0 {
            sc.se = Some(se);
        }
    }
    let Some(param) = cfg.parameters.get(slot) else {
        return;
    };
    let Some(&base_val) = ctx.theta.get(slot) else {
        return;
    };
    let mut work_theta = ctx.theta.to_vec();
    let mut work_params = vec![0.0_f64; ctx.layout.p_model];
    let mut eval_at = |val: f64| -> Option<f64> {
        *work_theta.get_mut(slot)? = val;
        ctx.layout.expand_params_into(&work_theta, ctx.ds_local_idx, &mut work_params);
        let list = ctx.model.derived_transforms_for_dataset(&work_params, ctx.model_ds_idx);
        *work_theta.get_mut(slot)? = base_val;
        lookup_finite_scalar(&list, &sc.name)
    };
    let (p_lo_bound, p_hi_bound) = (param.ci_lower, param.ci_upper);
    match (p_lo_bound, p_hi_bound) {
        (CiBound::Finite(p_lo), CiBound::Finite(p_hi)) if p_lo.is_finite() && p_hi.is_finite() && p_lo <= p_hi => {
            // Verify strict monotonicity across [p_lo, p_hi] so singularities (e.g. K crossing 0) suppress CI.
            let mut sample_xs = [p_lo, p_lo + 0.25 * (p_hi - p_lo), 0.5 * (p_lo + p_hi), p_lo + 0.75 * (p_hi - p_lo), p_hi];
            sample_xs.sort_unstable_by(f64::total_cmp);
            let mut sample_ys = [0.0_f64; 5];
            for (dst, &sx) in sample_ys.iter_mut().zip(sample_xs.iter()) {
                let Some(sy) = eval_at(sx) else {
                    return;
                };
                *dst = sy;
            }
            let [y0, _, _, _, y4] = sample_ys;
            let monotone = if grad_s > 0.0 {
                sample_ys.windows(2).all(|w| matches!(w, [a, b] if b >= a)) && y4 >= y0
            } else {
                sample_ys.windows(2).all(|w| matches!(w, [a, b] if b <= a)) && y0 >= y4
            };
            if monotone {
                let (lo_v, hi_v) = if grad_s > 0.0 { (y0, y4) } else { (y4, y0) };
                if lo_v.is_finite() && hi_v.is_finite() && lo_v <= hi_v {
                    sc.ci_lower = Some(lo_v);
                    sc.ci_upper = Some(hi_v);
                }
            }
        }
        (CiBound::Open, CiBound::Open) => {
            if open_ray_monotone_direction(&param.name, &sc.name, p_lo_bound, p_hi_bound).is_some() {
                sc.ci_lower_open = true;
                sc.ci_upper_open = true;
            }
        }
        (CiBound::Open, CiBound::Finite(p_hi)) if p_hi.is_finite() => {
            let Some(increasing) = open_ray_monotone_direction(&param.name, &sc.name, p_lo_bound, p_hi_bound) else {
                return;
            };
            let Some(base_y) = eval_at(base_val) else {
                return;
            };
            let Some(end_y) = eval_at(p_hi) else {
                return;
            };
            let mid_y = eval_at(0.5 * (base_val + p_hi));
            let order_ok = if increasing {
                end_y >= base_y && mid_y.is_some_and(|m| m >= base_y && end_y >= m)
            } else {
                end_y <= base_y && mid_y.is_some_and(|m| m <= base_y && end_y <= m)
            };
            if !order_ok && base_val <= p_hi {
                return;
            }
            if increasing {
                sc.ci_lower_open = true;
                sc.ci_upper = Some(end_y);
            } else {
                sc.ci_lower = Some(end_y);
                sc.ci_upper_open = true;
            }
        }
        (CiBound::Finite(p_lo), CiBound::Open) if p_lo.is_finite() => {
            let Some(increasing) = open_ray_monotone_direction(&param.name, &sc.name, p_lo_bound, p_hi_bound) else {
                return;
            };
            let Some(base_y) = eval_at(base_val) else {
                return;
            };
            let Some(end_y) = eval_at(p_lo) else {
                return;
            };
            let mid_y = eval_at(0.5 * (p_lo + base_val));
            let order_ok = if increasing {
                end_y <= base_y && mid_y.is_some_and(|m| m >= end_y && base_y >= m)
            } else {
                end_y >= base_y && mid_y.is_some_and(|m| m <= end_y && base_y <= m)
            };
            if !order_ok && p_lo <= base_val {
                return;
            }
            if increasing {
                sc.ci_lower = Some(end_y);
                sc.ci_upper_open = true;
            } else {
                sc.ci_lower_open = true;
                sc.ci_upper = Some(end_y);
            }
        }
        _ => {}
    }
}

fn compute_derived_scalars_with_ci(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    theta: &[f64],
    ds_params: &[f64],
    ds_local_idx: usize,
    model_ds_idx: usize,
    cfg: &DatasetAssemblyConfig<'_>,
) -> Vec<DerivedScalar> {
    let mut scalars = model.derived_transforms_for_dataset(ds_params, model_ds_idx);
    let is_robust = cfg.solver.method == FitMethod::RobustCauchy;
    let k = layout.k_free();
    if scalars.is_empty()
        || is_robust
        || !cfg.t_crit.is_finite()
        || k == 0
        || cfg.cov.standard_errors.len() < k
        || cfg.cov.correlation_matrix.len() < k
        || cfg.parameters.len() < k
    {
        return scalars;
    }

    let ctx = DerivedEvalCtx { model, layout, theta, ds_local_idx, model_ds_idx };
    let (grads, grad_valid) = compute_derived_scalar_grads(&ctx, &scalars);

    for ((sc, g), &valid) in scalars.iter_mut().zip(grads.iter()).zip(grad_valid.iter()) {
        if !valid || !sc.value.is_finite() {
            continue;
        }
        let mut weighted_contrib = vec![0.0_f64; k];
        let mut max_contrib = 0.0_f64;
        for (s, ((&gs_raw, &theta_s), w_slot)) in g.iter().zip(theta.iter()).zip(weighted_contrib.iter_mut()).enumerate().take(k) {
            let gs = gs_raw.abs();
            if !gs.is_finite() || gs == 0.0 {
                continue;
            }
            let se_s = cfg.cov.standard_errors.get(s).copied().unwrap_or(0.0);
            let se_scale = if se_s.is_finite() && se_s > 0.0 { se_s } else { 0.0 };
            let param_scale = se_scale.max(theta_s.abs() * 1e-12).max(f64::MIN_POSITIVE);
            let contrib = gs * param_scale;
            if contrib.is_finite() {
                *w_slot = contrib;
                if contrib > max_contrib {
                    max_contrib = contrib;
                }
            }
        }
        if !max_contrib.is_finite() || max_contrib == 0.0 {
            continue;
        }
        let sig_slots: Vec<usize> = g
            .iter()
            .zip(weighted_contrib.iter())
            .enumerate()
            .take(k)
            .filter(|&(_, (&gs, &wc))| gs != 0.0 && wc > 1e-12 * max_contrib)
            .map(|(s, _)| s)
            .collect();
        if sig_slots.is_empty() {
            continue;
        }
        let slots_well_identified = sig_slots.iter().all(|&s| {
            cfg.parameters.get(s).is_some_and(|p| {
                !p.notes.contains(&ParameterNote::Unstable) && !p.notes.contains(&ParameterNote::Ambiguous) && p.se.is_finite() && p.se > 0.0
            })
        });
        if !slots_well_identified {
            continue;
        }
        let corr_ok = sig_slots.iter().all(|&a| {
            cfg.cov.standard_errors.get(a).is_some_and(|&se_a| se_a.is_finite() && se_a > 0.0)
                && sig_slots.iter().all(|&b| cfg.cov.correlation_matrix.get(a).and_then(|r| r.get(b)).is_some_and(|v| v.is_finite()))
        });
        if !corr_ok {
            continue;
        }

        if let &[s] = sig_slots.as_slice() {
            if let Some(&gs) = g.get(s) {
                propagate_single_param_derived_ci(&ctx, sc, s, gs, cfg);
            }
        } else {
            // Multi-parameter first-order delta method in scale-safe (SE, Corr) coordinates so
            // extreme scales (e.g. 1e-160) never underflow `Cov = SE * Corr * SE`.
            let terms: Vec<(usize, f64)> =
                sig_slots.iter().filter_map(|&a| Some((a, g.get(a).copied()? * cfg.cov.standard_errors.get(a).copied()?))).collect();
            let t_scale = terms.iter().map(|&(_, t)| t.abs()).fold(0.0_f64, f64::max);
            if t_scale.is_finite() && t_scale > 0.0 {
                let mut quad_acc = NeumaierSum::new();
                for &(a, ta) in &terms {
                    let ua = ta / t_scale;
                    for &(b, tb) in &terms {
                        if let Some(&corr_ab) = cfg.cov.correlation_matrix.get(a).and_then(|r| r.get(b)) {
                            quad_acc.add(ua * corr_ab * (tb / t_scale));
                        }
                    }
                }
                let q = quad_acc.total();
                if q.is_finite() && q > 0.0 {
                    let se = t_scale * q.sqrt();
                    if se.is_finite() && se > 0.0 {
                        sc.se = Some(se);
                        let lo = sc.value - cfg.t_crit * se;
                        let hi = sc.value + cfg.t_crit * se;
                        if lo.is_finite() && hi.is_finite() {
                            sc.ci_lower = Some(lo);
                            sc.ci_upper = Some(hi);
                        }
                    }
                }
            }
        }
    }

    scalars
}

pub(in crate::solver) struct AssembledDatasets {
    pub(in crate::solver) ds_results: Vec<FittedDatasetResult>,
    pub(in crate::solver) ds_raw_rss_scaled: Vec<(f64, f64)>,
    pub(in crate::solver) derived_scalars: Vec<Vec<DerivedScalar>>,
    pub(in crate::solver) interpolated_x: Vec<InterpolatedUnknown>,
    pub(in crate::solver) interpolated_y: Vec<InterpolatedUnknown>,
}

fn compute_slot_dataset_counts(layout: &ParameterLayout, obs: &[ObsRecord], n_datasets: usize) -> Vec<usize> {
    let k_free = layout.k_free();
    let mut active_ds = vec![false; n_datasets];
    for rec in obs {
        if let Some(flag) = active_ds.get_mut(rec.ds_local_idx) {
            *flag = true;
        }
    }
    let mut slot_ds_count = vec![0_usize; k_free];
    for (d_idx, row) in layout.bindings.iter().enumerate() {
        if !active_ds.get(d_idx).copied().unwrap_or(false) {
            continue;
        }
        let mut seen = vec![false; k_free];
        for b in row {
            if let ParamBinding::Free(slot) = *b
                && let Some(flag) = seen.get_mut(slot)
                && !*flag
            {
                *flag = true;
                if let Some(count) = slot_ds_count.get_mut(slot) {
                    *count += 1;
                }
            }
        }
    }
    slot_ds_count
}

fn effective_dataset_free_params(layout: &ParameterLayout, ds_local_idx: usize, slot_ds_count: &[usize]) -> f64 {
    let mut k_eff_d = 0.0_f64;
    let mut seen_d = vec![false; layout.k_free()];
    if let Some(row) = layout.bindings.get(ds_local_idx) {
        for b in row {
            if let ParamBinding::Free(slot) = *b
                && let Some(flag) = seen_d.get_mut(slot)
                && !*flag
            {
                *flag = true;
                let share_count = slot_ds_count.get(slot).copied().unwrap_or(1).max(1) as f64;
                k_eff_d += 1.0 / share_count;
            }
        }
    }
    k_eff_d
}

pub(in crate::solver) fn assemble_dataset_results(
    model: &dyn ParametricModel,
    layout: &ParameterLayout,
    datasets: &[DatasetSeries],
    obs: &[ObsRecord],
    lm_out: &LmRunOutput,
    studentized_all: &[f64],
    cfg: &DatasetAssemblyConfig<'_>,
) -> Result<AssembledDatasets, FitError> {
    let slot_ds_count = compute_slot_dataset_counts(layout, obs, datasets.len());
    let mut ds_results = Vec::with_capacity(datasets.len());
    let mut ds_raw_rss_scaled = Vec::with_capacity(datasets.len());
    let mut derived_scalars = Vec::with_capacity(datasets.len());
    let mut interpolated_x = Vec::new();
    let mut interpolated_y = Vec::new();

    for (ds_local_idx, ds) in datasets.iter().enumerate() {
        let ds_params = layout.expand_params(&lm_out.theta, ds_local_idx);
        let model_ds_idx = layout.model_ds_index(ds_local_idx);
        derived_scalars.push(compute_derived_scalars_with_ci(model, layout, &lm_out.theta, &ds_params, ds_local_idx, model_ds_idx, cfg));
        if let Some(err) = dsl_budget_error() {
            return Err(err);
        }

        let mut ds_y_hat = Vec::new();
        let mut ds_x_vals = Vec::new();
        let mut ds_obs_y = Vec::new();
        let mut ds_weights = Vec::new();
        let mut ds_res = Vec::new();
        let mut ds_x_res: Vec<(f64, f64)> = Vec::new();
        let mut ds_base_w_abs_res = Vec::new();
        let mut ds_w_res = Vec::new();
        let mut ds_stud_res = Vec::new();
        let mut ds_rss_vals: Vec<(f64, f64, f64)> = Vec::new();
        let mut ds_y_vals: Vec<(f64, usize, f64)> = Vec::new();
        let mut ds_n = 0_usize;
        let mut scalar_x = true;
        let mut x_min = f64::INFINITY;
        let mut x_max = f64::NEG_INFINITY;
        for (i, ((rec, &yh), &w_res)) in obs.iter().zip(lm_out.y_hat.iter()).zip(lm_out.weighted_res.iter()).enumerate() {
            if rec.ds_local_idx == ds_local_idx {
                match rec.point.x.as_slice() {
                    [x] if x.is_finite() => {
                        x_min = x_min.min(*x);
                        x_max = x_max.max(*x);
                    }
                    _ => scalar_x = false,
                }
                let r = rec.point.y - yh;
                let w_rep = rec.rep_n as f64;
                ds_y_hat.push(yh);
                ds_x_vals.push(scalar_x_or_nan(&rec.point.x));
                ds_obs_y.push(rec.point.y);
                ds_weights.push(effective_weight_from_sqrt(rec.sqrt_weight));
                ds_res.push(r);
                ds_x_res.push((rec.point.x0(), r));
                ds_base_w_abs_res.push((r * rec.sqrt_weight).abs());
                ds_w_res.push(w_res);
                if cfg.solver.method != FitMethod::RobustCauchy {
                    ds_stud_res.push(studentized_all.get(i).copied().unwrap_or(0.0));
                }
                ds_rss_vals.push((r, w_rep, rec.raw_ss_within));
                ds_n += rec.rep_n;
                ds_y_vals.push((rec.point.y, rec.rep_n, rec.raw_ss_within));
            }
        }
        let ds_rss_s = residual_sum_of_squares_scaled(ds_rss_vals.iter().copied());
        ds_raw_rss_scaled.push(ds_rss_s);
        let ds_ss = if ds_rss_s.0.is_finite() && ds_rss_s.1.is_finite() { (ds_rss_s.0 * ds_rss_s.0) * ds_rss_s.1 } else { f64::NAN };
        let dtss_s = total_sum_of_squares_scaled(ds_y_vals.iter().map(|&(y, rep_n, ss_w)| (y, rep_n as f64, ss_w)));
        let ds_r2 = compute_r_squared_scaled(ds_rss_s, dtss_s, ds_n);
        let is_robust = cfg.solver.method == FitMethod::RobustCauchy;
        let inference_availability = if is_robust { InferenceAvailability::NotApplicableInRobustMode } else { InferenceAvailability::Available };
        let k_eff_d = effective_dataset_free_params(layout, ds_local_idx, &slot_ds_count);
        let ds_df = (ds_n as f64) - k_eff_d;
        let ds_sy_x = if is_robust {
            f64::NAN
        } else if ds_df > 1e-9 {
            scaled_rms(ds_rss_s, ds_df)
        } else {
            cfg.rsd
        };
        let ds_rsdr = if is_robust {
            let n_d = ds_base_w_abs_res.len() as f64;
            if n_d > 0.0 {
                let p68 = compute_rsdr(&ds_base_w_abs_res, 0);
                Some(p68 * (n_d / (n_d - k_eff_d).max(1.0)))
            } else {
                Some(0.0)
            }
        } else {
            None
        };

        let converged_or_ambig = lm_out.status.is_converged_or_ambiguous();
        let ds_suppress_bands = cfg.parameters.iter().zip(layout.free_slots.iter()).any(|(p, slot)| {
            slot.ds_local_idx.is_none_or(|local_d| local_d == ds_local_idx)
                && (p.notes.contains(&ParameterNote::HitLowerBound)
                    || p.notes.contains(&ParameterNote::HitUpperBound)
                    || p.notes.contains(&ParameterNote::Unstable)
                    || p.notes.contains(&ParameterNote::Ambiguous))
        });
        let curve_overlay = (cfg.solver.curve_overlay_segments > 0).then(|| {
            if converged_or_ambig {
                build_curve_overlay(&CurveOverlayContext {
                    model,
                    layout,
                    theta: &lm_out.theta,
                    ds_params: &ds_params,
                    ds,
                    ds_local_idx,
                    cov_unscaled: if is_robust || ds_suppress_bands { None } else { cfg.cov_unscaled },
                    sigma: if is_robust { f64::NAN } else { cfg.sigma_w },
                    weight_scale: cfg.weight_scale,
                    t_crit: if is_robust { f64::NAN } else { cfg.t_crit },
                    converged: true,
                    ambiguous: if is_robust { false } else { cfg.ambiguous },
                    solver: cfg.solver,
                })
            } else {
                curvebook_doc::FittedCurveOverlay {
                    data_set_index: ds.data_set_index,
                    equation_id: model.id().to_owned(),
                    converged: false,
                    ambiguous: false,
                    points: Vec::new(),
                }
            }
        });

        if cfg.solver.interpolate_unknowns {
            if converged_or_ambig {
                let interp_cov = if is_robust { None } else { cfg.cov_unscaled };
                let interp_sigma = if is_robust { f64::NAN } else { cfg.sigma_w };
                let interp_t = if is_robust { f64::NAN } else { cfg.t_crit };
                let interp_ctx = InterpolateCtx {
                    model,
                    layout,
                    theta: &lm_out.theta,
                    ds_params: &ds_params,
                    ds,
                    ds_local_idx,
                    cov_unscaled: interp_cov,
                    sigma: interp_sigma,
                    weight_scale: cfg.weight_scale,
                    t_crit: interp_t,
                    inference_availability,
                    solver: cfg.solver,
                };
                for target in inverse_targets(&ds.unknowns_y) {
                    interpolated_x.push(interpolate_x_from_y(&interp_ctx, target));
                }
                for &(row, x_val) in &ds.unknowns_x {
                    interpolated_y.push(interpolate_y_from_x(&interp_ctx, row, x_val));
                }
            } else {
                for target in inverse_targets(&ds.unknowns_y) {
                    let (row, replicate_subcolumn, input_value) = match target.response {
                        curvebook_fit_models::types::UnknownResponse::Single((row, val)) => (row, None, val),
                        curvebook_fit_models::types::UnknownResponse::Replicate { row, subcol, value } => (row, Some(subcol), value),
                    };
                    interpolated_x.push(InterpolatedUnknown {
                        data_set_index: ds.data_set_index,
                        row,
                        replicate_subcolumn,
                        replicate_mean_count: target.replicate_mean_count,
                        input_value,
                        output_estimate: f64::NAN,
                        ci_lower: CiBound::Unavailable,
                        ci_upper: CiBound::Unavailable,
                        pred_lower: CiBound::Unavailable,
                        pred_upper: CiBound::Unavailable,
                        note: Some(String::from("Dataset fit did not converge")),
                        inference_availability,
                    });
                }
                for &(row, x_val) in &ds.unknowns_x {
                    interpolated_y.push(InterpolatedUnknown {
                        data_set_index: ds.data_set_index,
                        row,
                        replicate_subcolumn: None,
                        replicate_mean_count: None,
                        input_value: x_val,
                        output_estimate: f64::NAN,
                        ci_lower: CiBound::Unavailable,
                        ci_upper: CiBound::Unavailable,
                        pred_lower: CiBound::Unavailable,
                        pred_upper: CiBound::Unavailable,
                        note: Some(String::from("Dataset fit did not converge")),
                        inference_availability,
                    });
                }
            }
        }

        let ds_runs_test = if cfg.solver.compute_runs_test {
            ds_x_res.sort_by(|a, b| a.0.total_cmp(&b.0));
            let ordered_ds_res: Vec<f64> = ds_x_res.into_iter().map(|(_, r)| r).collect();
            let ds_y_scale = ds_y_vals.iter().map(|&(y, _, _)| y.abs()).fold(0.0_f64, f64::max);
            Some(runs_test_with_scale_at_alpha(&ordered_ds_res, ds_y_scale, cfg.solver.confidence.alpha()))
        } else {
            None
        };

        let ds_weighted_ss = if cfg.solver.method == FitMethod::PoissonDeviance {
            let mut ds_obs_sub = Vec::new();
            let mut ds_yh_sub = Vec::new();
            for (rec, &yh) in obs.iter().zip(lm_out.y_hat.iter()) {
                if rec.ds_local_idx == ds_local_idx {
                    ds_obs_sub.push(rec.clone());
                    ds_yh_sub.push(yh);
                }
            }
            poisson_deviance(&ds_obs_sub, &ds_yh_sub).unwrap_or(f64::NAN)
        } else {
            let mut ds_w_ss_acc = NeumaierSum::new();
            let mut ds_ss_within = NeumaierSum::new();
            for (rec, &wr) in obs.iter().zip(lm_out.weighted_res.iter()) {
                if rec.ds_local_idx == ds_local_idx {
                    ds_w_ss_acc.add(wr * wr);
                    ds_ss_within.add(rec.ss_within);
                }
            }
            ds_w_ss_acc.total() + ds_ss_within.total()
        };

        ds_results.push(FittedDatasetResult {
            data_set_index: ds.data_set_index,
            label: ds.label.clone(),
            params: ds_params,
            param_names: model.param_names().to_vec(),
            observed_x_range: (scalar_x && x_min.is_finite() && x_max.is_finite()).then_some((x_min, x_max)),
            y_hat: ds_y_hat,
            x_values: ds_x_vals,
            observed_y: ds_obs_y,
            weights: ds_weights,
            residuals: ds_res,
            weighted_residuals: ds_w_res,
            studentized_residuals: ds_stud_res,
            ss_residual: ds_ss,
            r_squared: ds_r2,
            sy_x: ds_sy_x,
            rsdr: ds_rsdr,
            runs_test: ds_runs_test,
            status: lm_out.status,
            failure_reason: None,
            identifiability: FitIdentifiability::NotAssessed,
            ambiguous: cfg.ambiguous || lm_out.status == FitStatus::Ambiguous,
            exact_zero_var: false,
            iterations: lm_out.iterations,
            n_obs: ds_n,
            k_free: k_eff_d.max(0.0).round() as usize,
            df: ds_df.max(0.0).round() as usize,
            effective_k_free: Some(k_eff_d.max(0.0)),
            effective_df: Some(ds_df.max(0.0)),
            weighted_ss: ds_weighted_ss,
            aic_c: None,
            bic: None,
            likelihood_criteria_availability: cfg.solver.likelihood_criteria_availability(),
            normality: None,
            normality_anderson_darling: None,
            normality_lilliefors_ks: None,
            homoscedasticity: None,
            lack_of_fit: None,
            n_outliers: 0,
            predicted_y_neg_log_weight_sum: None,
            poisson_ll: None,
            adj_r_squared: f64::NAN,
            rmse: f64::NAN,
            weighted_r_squared: None,
            weighted_adj_r_squared: None,
            weighted_rmse: None,
            weighted_sy_x: None,
            poisson_gof: None,
            centered_poly_eval: None,
            curvature: (datasets.len() == 1).then(|| cfg.curvature.cloned()).flatten(),
            relative_offset_orthogonality: (datasets.len() == 1).then_some(cfg.relative_offset_orthogonality).flatten(),
            curve_overlay,
        });
    }
    if let Some(err) = dsl_budget_error() {
        return Err(err);
    }

    Ok(AssembledDatasets { ds_results, ds_raw_rss_scaled, derived_scalars, interpolated_x, interpolated_y })
}

fn scalar_x_or_nan(x: &[f64]) -> f64 {
    match x {
        [v] if v.is_finite() => *v,
        _ => f64::NAN,
    }
}

fn effective_weight_from_sqrt(sqrt_w: f64) -> f64 {
    if sqrt_w.is_finite() { sqrt_w * sqrt_w } else { f64::NAN }
}

#[cfg(test)]
mod open_ray_monotone_tests {
    use super::open_ray_monotone_direction;
    use curvebook_doc::CiBound;

    #[test]
    fn open_ray_monotone_direction_allows_global_log_transforms_and_blocks_pole_crossings() {
        assert_eq!(open_ray_monotone_direction("LogKi", "Ki", CiBound::Open, CiBound::Finite(-7.0)), Some(true));
        assert_eq!(open_ray_monotone_direction("LogKiHi", "KiHi", CiBound::Finite(-8.0), CiBound::Open), Some(true));
        assert_eq!(open_ray_monotone_direction("LogKiLo", "KiLo", CiBound::Open, CiBound::Open), Some(true));
        assert_eq!(open_ray_monotone_direction("pKB", "KB", CiBound::Open, CiBound::Finite(9.0)), Some(false));
        assert_eq!(open_ray_monotone_direction("K", "HalfLife", CiBound::Finite(0.1), CiBound::Open), Some(false));
        // Crossing K = 0 pole must NOT propagate CiBound::Open.
        assert_eq!(open_ray_monotone_direction("K", "HalfLife", CiBound::Open, CiBound::Finite(1.0)), None);
        assert_eq!(open_ray_monotone_direction("K", "HalfLife", CiBound::Finite(0.0), CiBound::Open), None);
        assert_eq!(open_ray_monotone_direction("K", "HalfLife", CiBound::Open, CiBound::Open), None);
    }
}

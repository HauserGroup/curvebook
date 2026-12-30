//! Free-parameter layout (global sharing, constraints, bounds, relational reparameterization),
//! observation records, and point weighting.
//!
//! References:
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.
//! - Seber, G. A. F. & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.
//! - Nocedal, J. & Wright, S. J. (2006). *Numerical Optimization*, 2nd ed. Springer.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    ColumnTitleHookError, ColumnTitleNumericHook, ParameterRule, ParameterScope, RelationalConstraint, RelationalConstraintOp,
    parse_column_title_numeric_hook_with_unit, resolve_column_title_hooks,
};
use curvebook_math::linalg::DenseMatrix;

use curvebook_fit_models::dsl::MAX_DSL_PARAMETERS;
use curvebook_fit_models::error::{FitError, ParameterNote};
use curvebook_fit_models::library::ParametricModel;
use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext, per_dataset_parameter_key};

/// Maximum number of parameters permitted on a single [`ParametricModel`].
pub const MAX_MODEL_PARAMETERS: usize = MAX_DSL_PARAMETERS;
/// Maximum total free parameter slots across all fitted datasets in nonlinear regression.
pub const MAX_FIT_FREE_PARAMETERS: usize = 2_048;
/// Maximum total free parameter slots in plot-function-only evaluation mode.
pub const MAX_PLOT_ONLY_FREE_PARAMETERS: usize = 1_024;

/// Shared read-only evaluation context passed through solver prediction, Jacobian,
/// LM/IRLS, profile-CI, and contrast subproblems.
#[derive(Clone, Copy)]
pub(in crate::solver) struct SolverEvalCtx<'a> {
    pub(in crate::solver) model: &'a dyn ParametricModel,
    pub(in crate::solver) layout: &'a ParameterLayout,
    pub(in crate::solver) obs: &'a [ObsRecord],
    pub(in crate::solver) cancelled: Option<&'a AtomicBool>,
}

impl<'a> SolverEvalCtx<'a> {
    #[inline]
    pub(in crate::solver) fn new(
        model: &'a dyn ParametricModel,
        layout: &'a ParameterLayout,
        obs: &'a [ObsRecord],
        cancelled: Option<&'a AtomicBool>,
    ) -> Self {
        Self { model, layout, obs, cancelled }
    }

    #[inline]
    pub(in crate::solver) fn with_obs(self, obs: &'a [ObsRecord]) -> Self {
        Self { obs, ..self }
    }

    #[inline]
    pub(in crate::solver) fn with_layout(self, layout: &'a ParameterLayout) -> Self {
        Self { layout, ..self }
    }
}

pub(crate) fn try_alloc_square_f64_matrix(dim: usize, fill: f64, max_dim: usize, context: &'static str) -> Result<Vec<Vec<f64>>, FitError> {
    if dim > max_dim {
        return Err(FitError::InvalidParameter {
            name: "parameters",
            reason: format!("{context} free parameter count ({dim}) exceeds maximum matrix dimension ({max_dim})"),
        });
    }
    let mut rows: Vec<Vec<f64>> = Vec::new();
    rows.try_reserve_exact(dim).map_err(|err| FitError::InvalidParameter {
        name: "parameters",
        reason: format!("failed to allocate {context} {dim}x{dim} matrix rows ({err})"),
    })?;
    for _ in 0..dim {
        let mut row: Vec<f64> = Vec::new();
        row.try_reserve_exact(dim).map_err(|err| FitError::InvalidParameter {
            name: "parameters",
            reason: format!("failed to allocate {context} {dim}x{dim} matrix row ({err})"),
        })?;
        row.resize(dim, fill);
        rows.push(row);
    }
    Ok(rows)
}

#[derive(Debug, Clone)]
pub(in crate::solver) struct FreeSlot {
    pub(in crate::solver) ds_local_idx: Option<usize>,
    pub(in crate::solver) dataset_idx: Option<usize>,
    pub(in crate::solver) name: String,
    pub(in crate::solver) lower: Option<f64>,
    pub(in crate::solver) upper: Option<f64>,
    pub(in crate::solver) init: f64,
    pub(in crate::solver) is_shared: bool,
}

#[derive(Debug, Clone)]
pub(in crate::solver) enum ParamBinding {
    Free(usize),
    Fixed(f64),
}

/// Normalized directed relational inequality `theta[high] - theta[low] >= min_gap`.
#[derive(Debug, Clone, Copy)]
pub(in crate::solver) struct RelationalEdge {
    pub(in crate::solver) high: usize,
    pub(in crate::solver) low: usize,
    pub(in crate::solver) min_gap: f64,
    pub(in crate::solver) strict: bool,
}

#[inline]
pub(in crate::solver) fn strict_above(x: f64) -> f64 {
    let cand = if x != 0.0 { x + 1e-12 * x.abs() } else { x.next_up() };
    if cand > x && cand.is_finite() { cand } else { x.next_up() }
}

#[inline]
pub(in crate::solver) fn strict_below(x: f64) -> f64 {
    let cand = if x != 0.0 { x - 1e-12 * x.abs() } else { x.next_down() };
    if cand < x && cand.is_finite() { cand } else { x.next_down() }
}

/// Resolve a requested parameter name against a model's canonical parameter list.
///
/// Exact case-sensitive matches always take precedence so equations with case-distinct
/// parameters (such as logistic growth's `K` and `k`) never collide. Falls back to an
/// ASCII case-insensitive match only when it identifies a single unique parameter.
pub(crate) fn find_param_index(param_names: &[String], requested: &str) -> Option<usize> {
    if let Some(pos) = param_names.iter().position(|p| p == requested) {
        return Some(pos);
    }
    let mut ci_match: Option<usize> = None;
    for (idx, p) in param_names.iter().enumerate() {
        if p.eq_ignore_ascii_case(requested) {
            if ci_match.is_some() {
                return None;
            }
            ci_match = Some(idx);
        }
    }
    ci_match
}

/// Find the rule matching canonical parameter `canonical_name` in `rules`, preserving
/// case-sensitive distinctions whenever `param_names` contains case-folding siblings.
pub(crate) fn find_rule_for_param<'a>(rules: &'a [ParameterRule], param_names: &[String], canonical_name: &str) -> Option<&'a ParameterRule> {
    if let Some(exact) = rules.iter().find(|r| r.name == canonical_name) {
        return Some(exact);
    }
    let has_case_sibling = param_names.iter().filter(|p| p.eq_ignore_ascii_case(canonical_name)).count() > 1;
    if has_case_sibling {
        return None;
    }
    rules.iter().find(|r| r.name.eq_ignore_ascii_case(canonical_name))
}

/// Mutable counterpart to [`find_rule_for_param`].
pub(crate) fn find_rule_for_param_mut<'a>(
    rules: &'a mut [ParameterRule],
    param_names: &[String],
    canonical_name: &str,
) -> Option<&'a mut ParameterRule> {
    if let Some(pos) = rules.iter().position(|r| r.name == canonical_name) {
        return rules.get_mut(pos);
    }
    let has_case_sibling = param_names.iter().filter(|p| p.eq_ignore_ascii_case(canonical_name)).count() > 1;
    if has_case_sibling {
        return None;
    }
    rules.iter_mut().find(|r| r.name.eq_ignore_ascii_case(canonical_name))
}

#[inline]
fn edge_req(parent_val: f64, margin: f64, strict: bool) -> f64 {
    let base = parent_val + margin;
    if strict { strict_above(base) } else { base }
}

#[derive(Debug, Clone)]
pub(in crate::solver) struct ParameterLayout {
    pub(in crate::solver) p_model: usize,
    pub(in crate::solver) n_datasets: usize,
    pub(in crate::solver) model_ds_indices: Vec<usize>,
    pub(in crate::solver) bindings: Vec<Vec<ParamBinding>>,
    pub(in crate::solver) free_slots: Vec<FreeSlot>,
    pub(in crate::solver) fixed_constants: Vec<(String, f64, Vec<ParameterNote>)>,
    pub(in crate::solver) rel_edges: Vec<RelationalEdge>,
    pub(in crate::solver) rel_parents: Vec<Vec<(usize, f64, bool)>>,
    pub(in crate::solver) topo_order: Vec<usize>,
    pub(in crate::solver) has_relational: bool,
}

impl ParameterLayout {
    #[inline]
    pub(in crate::solver) fn model_ds_index(&self, ds_local_idx: usize) -> usize {
        self.model_ds_indices.get(ds_local_idx).copied().unwrap_or(ds_local_idx)
    }

    pub(in crate::solver) fn build_with_constraints(
        model: &dyn ParametricModel,
        datasets: &[DatasetSeries],
        hooks: &HookContext,
        rules: &[ParameterRule],
        relational_constraints: &[RelationalConstraint],
    ) -> Result<Self, FitError> {
        Self::build_with_options(model, datasets, hooks, rules, relational_constraints, None)
    }

    pub(in crate::solver) fn build_with_options(
        model: &dyn ParametricModel,
        datasets: &[DatasetSeries],
        hooks: &HookContext,
        rules: &[ParameterRule],
        relational_constraints: &[RelationalConstraint],
        override_column_titles: Option<&[f64]>,
    ) -> Result<Self, FitError> {
        Self::build_with_ordinal_offset(model, datasets, hooks, rules, relational_constraints, override_column_titles, 0)
    }

    pub(in crate::solver) fn build_with_ordinal_offset(
        model: &dyn ParametricModel,
        datasets: &[DatasetSeries],
        hooks: &HookContext,
        rules: &[ParameterRule],
        relational_constraints: &[RelationalConstraint],
        override_column_titles: Option<&[f64]>,
        ds_ordinal_offset: usize,
    ) -> Result<Self, FitError> {
        let param_names = model.param_names();
        if param_names.len() > MAX_MODEL_PARAMETERS {
            return Err(FitError::InvalidParameter {
                name: "parameters",
                reason: format!(
                    "Model `{}` defines {} parameters, exceeding maximum supported model parameter count ({MAX_MODEL_PARAMETERS})",
                    model.id(),
                    param_names.len()
                ),
            });
        }
        validate_rules_and_mandatory_constants(model, param_names, rules)?;

        let p_model = param_names.len();
        let n_datasets = datasets.len();
        let model_ds_indices: Vec<usize> =
            datasets.iter().enumerate().map(|(ds_idx, ds)| model_dataset_index(model, ds_ordinal_offset + ds_idx, ds.data_set_index)).collect();
        let all_points: Vec<DataPoint> = datasets.iter().flat_map(|d| d.points.iter().cloned()).collect();
        let extracted_titles: Vec<f64> = if override_column_titles.is_some() { Vec::new() } else { collect_column_title_values(datasets) };
        let col_titles = override_column_titles.unwrap_or(&extracted_titles);
        let default_init = model.initial_guess_with_column_titles(&all_points, col_titles);
        let default_bounds = model.default_bounds();
        let default_rules = model.default_parameter_rules(&all_points);

        let per_ds_init: Vec<Vec<f64>> = datasets.iter().map(|d| model.initial_guess_with_column_titles(&d.points, col_titles)).collect();

        let mut bindings = vec![vec![ParamBinding::Fixed(0.0); p_model]; n_datasets];
        let mut free_slots = Vec::new();
        let mut fixed_constants = Vec::new();

        for (p_idx, pname) in param_names.iter().enumerate() {
            let explicit_rule = find_rule_for_param(rules, param_names, pname);
            let rule = explicit_rule.or_else(|| find_rule_for_param(&default_rules, param_names, pname));
            let def_b = default_bounds.get(p_idx).copied().unwrap_or((None, None));
            let lb = rule.and_then(|r| r.lower_bound).or(def_b.0);
            let ub = rule.and_then(|r| r.upper_bound).or(def_b.1);
            if lb.is_some_and(|l| !l.is_finite()) || ub.is_some_and(|u| !u.is_finite()) {
                return Err(FitError::InvalidParameter { name: "parameter_rules", reason: format!("Non-finite bound for `{pname}`") });
            }
            if let (Some(l), Some(u)) = (lb, ub)
                && l > u
            {
                return Err(FitError::InvalidParameter {
                    name: "parameter_rules",
                    reason: format!("Lower bound ({l}) > upper bound ({u}) for `{pname}`"),
                });
            }
            let equal_bound = match (lb, ub) {
                (Some(l), Some(u)) if l == u => Some(l),
                _ => None,
            };

            let scope = rule.map(|r| &r.scope);
            match scope {
                Some(ParameterScope::Constant(val)) => {
                    if !val.is_finite() {
                        return Err(FitError::InvalidParameter { name: "parameter_rules", reason: format!("Non-finite constant for `{pname}`") });
                    }
                    for ds_row in &mut bindings {
                        set_binding(ds_row, p_idx, ParamBinding::Fixed(*val));
                    }
                    fixed_constants.push((pname.clone(), *val, vec![ParameterNote::Constant]));
                }
                Some(ParameterScope::HookedConstant(src)) => {
                    let val = hooks.resolve(src)?;
                    for ds_row in &mut bindings {
                        set_binding(ds_row, p_idx, ParamBinding::Fixed(val));
                    }
                    fixed_constants.push((pname.clone(), val, vec![ParameterNote::Hooked]));
                }
                Some(ParameterScope::PerDatasetConstant(pairs)) => {
                    let init_ctx = ParamBindCtx {
                        model,
                        datasets,
                        model_ds_indices: &model_ds_indices,
                        p_idx,
                        pname,
                        rule,
                        lb,
                        ub,
                        equal_bound,
                        per_ds_init: &per_ds_init,
                    };
                    bind_per_dataset_constants(&init_ctx, pairs, &mut bindings, &mut free_slots, &mut fixed_constants)?;
                }
                Some(ParameterScope::ColumnTitleConstant) => {
                    let resolved_vals = if let Some(overrides) = override_column_titles
                        && datasets.len() == 1
                        && let Some(&v) = overrides.get(ds_ordinal_offset)
                        && v.is_finite()
                    {
                        vec![v]
                    } else {
                        resolve_dataset_column_title_constants(datasets, pname)?
                    };
                    for ((ds_row, ds), val) in bindings.iter_mut().zip(datasets.iter()).zip(resolved_vals) {
                        set_binding(ds_row, p_idx, ParamBinding::Fixed(val));
                        let label = if n_datasets > 1 { per_dataset_parameter_key(pname, ds.data_set_index) } else { pname.clone() };
                        fixed_constants.push((label, val, vec![ParameterNote::Hooked]));
                    }
                }
                Some(ParameterScope::SharedGlobal) => {
                    let any_used = model_ds_indices.iter().any(|&eval_ds| model.param_used_in_dataset(p_idx, eval_ds));
                    if !any_used && n_datasets > 0 {
                        let init_v = rule.and_then(|r| r.initial_override).unwrap_or_else(|| default_init.get(p_idx).copied().unwrap_or(1.0));
                        let clamped = clamp_to_bounds(init_v, lb, ub);
                        for ds_row in &mut bindings {
                            set_binding(ds_row, p_idx, ParamBinding::Fixed(clamped));
                        }
                    } else if let Some(eq_val) = equal_bound {
                        for ds_row in &mut bindings {
                            set_binding(ds_row, p_idx, ParamBinding::Fixed(eq_val));
                        }
                        fixed_constants.push((pname.clone(), eq_val, vec![ParameterNote::Constant]));
                    } else {
                        let slot = free_slots.len();
                        let init_v = rule.and_then(|r| r.initial_override).unwrap_or_else(|| default_init.get(p_idx).copied().unwrap_or(1.0));
                        free_slots.push(FreeSlot {
                            ds_local_idx: None,
                            dataset_idx: None,
                            name: pname.clone(),
                            lower: lb,
                            upper: ub,
                            init: clamp_to_bounds(init_v, lb, ub),
                            is_shared: n_datasets > 1,
                        });
                        for ds_row in &mut bindings {
                            set_binding(ds_row, p_idx, ParamBinding::Free(slot));
                        }
                    }
                }
                None | Some(ParameterScope::Local) => {
                    let init_ctx = ParamBindCtx {
                        model,
                        datasets,
                        model_ds_indices: &model_ds_indices,
                        p_idx,
                        pname,
                        rule,
                        lb,
                        ub,
                        equal_bound,
                        per_ds_init: &per_ds_init,
                    };
                    bind_local_parameter(&init_ctx, &default_init, &mut bindings, &mut free_slots, &mut fixed_constants);
                }
            }
        }

        if free_slots.len() > MAX_FIT_FREE_PARAMETERS {
            return Err(FitError::InvalidParameter {
                name: "parameters",
                reason: format!(
                    "Total free parameter count ({}) exceeds maximum supported free parameters ({MAX_FIT_FREE_PARAMETERS})",
                    free_slots.len()
                ),
            });
        }

        // Merge model default relational constraints (e.g. DSL `[Constraints]`) with caller-supplied constraints.
        let mut merged_constraints = model.default_relational_constraints();
        merged_constraints.extend(relational_constraints.iter().cloned());
        let raw_edges = collect_relational_edges(model, &model_ds_indices, param_names, &bindings, &mut free_slots, &merged_constraints)?;

        let (rel_edges, rel_parents, topo_order) = compile_relational_dag(&mut free_slots, raw_edges)?;
        let has_relational = !rel_edges.is_empty();
        Self::validate_positive_constants(model.id(), &fixed_constants)?;

        Ok(Self { p_model, n_datasets, model_ds_indices, bindings, free_slots, fixed_constants, rel_edges, rel_parents, topo_order, has_relational })
    }

    fn validate_positive_constants(eq_id: &str, fixed_constants: &[(String, f64, Vec<ParameterNote>)]) -> Result<(), FitError> {
        let required: &[&str] = match eq_id {
            "one_site_fit_ki" => &["HotConc_nM", "HotKd_nM"],
            "two_sites_fit_ki" => &["HotNM", "HotKdNMHi", "HotKdNMLo"],
            _ => return Ok(()),
        };
        for (name, val, _) in fixed_constants {
            let base = name.split(" [").next().unwrap_or(name.as_str());
            if let Some(&canon) = required.iter().find(|&&r| r == base)
                && (!val.is_finite() || *val <= 0.0)
            {
                return Err(FitError::InvalidConstant { name: canon, reason: format!("must be finite and strictly positive (> 0), got {val}") });
            }
        }
        Ok(())
    }

    pub(in crate::solver) fn k_free(&self) -> usize {
        self.free_slots.len()
    }

    pub(in crate::solver) fn bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        self.free_slots.iter().map(|s| (s.lower, s.upper)).collect()
    }

    /// Optimizer-space box bounds (`u`-space). Equal to [`Self::bounds`] when no relational
    /// constraints are present; otherwise child slots carry non-negative slack `u_j >= 0` above
    /// their parent relational bound.
    pub(in crate::solver) fn u_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        if !self.has_relational {
            return self.bounds();
        }
        let mut out = Vec::with_capacity(self.free_slots.len());
        for (slot, parents) in self.free_slots.iter().zip(self.rel_parents.iter()) {
            match parents.as_slice() {
                [] => out.push((slot.lower, slot.upper)),
                &[(p, margin, strict)] => {
                    let ub = match (slot.upper, self.free_slots.get(p).and_then(|s| s.lower)) {
                        (Some(u_j), Some(l_p)) => Some((u_j - edge_req(l_p, margin, strict)).max(0.0)),
                        _ => None,
                    };
                    out.push((Some(0.0), ub));
                }
                _ => out.push((Some(0.0), None)),
            }
        }
        out
    }

    #[inline]
    fn parent_min_bound(&self, theta: &[f64], j: usize) -> f64 {
        self.rel_parents
            .get(j)
            .into_iter()
            .flatten()
            .filter_map(|&(p, margin, strict)| theta.get(p).map(|&v| edge_req(v, margin, strict)))
            .fold(f64::NEG_INFINITY, f64::max)
    }

    fn dominant_parent(&self, theta_orig: &[f64], j: usize) -> Option<usize> {
        let parents = self.rel_parents.get(j)?;
        match parents.as_slice() {
            [] => None,
            &[(p, _, _)] => Some(p),
            many => {
                let mut best_p = many.first()?.0;
                let mut best_val = f64::NEG_INFINITY;
                for &(p, margin, strict) in many {
                    let Some(&val_p) = theta_orig.get(p) else {
                        continue;
                    };
                    let cand = edge_req(val_p, margin, strict);
                    if cand > best_val {
                        best_val = cand;
                        best_p = p;
                    }
                }
                Some(best_p)
            }
        }
    }

    /// Project optimizer `u`-space vector onto both `u_bounds` and original-space child box bounds
    /// in topological order so LM trial steps can slide smoothly along coupled boundary hyperplanes.
    pub(in crate::solver) fn project_u_feasible(&self, u: &mut [f64]) {
        project_theta(u, &self.u_bounds());
        if !self.has_relational {
            return;
        }
        let mut theta = vec![0.0_f64; u.len()];
        for &j in &self.topo_order {
            let (Some(slot), Some(parents), Some(&u_j)) = (self.free_slots.get(j), self.rel_parents.get(j), u.get(j)) else {
                continue;
            };
            let (th_val, u_val) = if parents.is_empty() {
                let t = clamp_to_bounds(u_j, slot.lower, slot.upper);
                (t, t)
            } else {
                let base = self.parent_min_bound(&theta, j);
                let mut clamped = clamp_to_bounds(base + u_j.max(0.0), slot.lower, slot.upper);
                if clamped < base {
                    clamped = base;
                }
                (clamped, (clamped - base).max(0.0))
            };
            if let Some(t_dst) = theta.get_mut(j) {
                *t_dst = th_val;
            }
            if let Some(u_dst) = u.get_mut(j) {
                *u_dst = u_val;
            }
        }
    }

    /// Feasible initial vector in optimizer `u`-space respecting both box bounds and relational
    /// inequality constraints.
    pub(in crate::solver) fn u_init(&self) -> Vec<f64> {
        let mut theta: Vec<f64> = self.free_slots.iter().map(|s| clamp_to_bounds(s.init, s.lower, s.upper)).collect();
        if !self.has_relational {
            return theta;
        }
        for &j in &self.topo_order {
            if self.rel_parents.get(j).is_none_or(Vec::is_empty) {
                continue;
            }
            let Some(slot) = self.free_slots.get(j) else {
                continue;
            };
            let req_min = self.parent_min_bound(&theta, j);
            if let Some(th_j) = theta.get_mut(j) {
                if *th_j < req_min {
                    let scale = req_min.abs().max(th_j.abs());
                    let bump = if scale >= f64::MIN_POSITIVE {
                        0.05 * scale
                    } else {
                        slot.upper.filter(|&u| u > req_min).map_or(1e-2, |u| 0.5 * (u - req_min))
                    };
                    let target = req_min + bump;
                    *th_j = match slot.upper {
                        Some(u) => target.min(u).max(req_min),
                        None => target,
                    };
                }
                *th_j = clamp_to_bounds(*th_j, slot.lower, slot.upper);
            }
        }
        let mut u = self.theta_to_u(&theta);
        self.project_u_feasible(&mut u);
        u
    }

    /// Map optimizer `u`-space vector to original parameter vector `theta_orig`.
    pub(in crate::solver) fn u_to_theta_into(&self, u: &[f64], theta_out: &mut [f64]) {
        if !self.has_relational {
            theta_out.copy_from_slice(u);
            return;
        }
        for &j in &self.topo_order {
            let (Some(parents), Some(&u_j)) = (self.rel_parents.get(j), u.get(j)) else {
                continue;
            };
            let val = if parents.is_empty() { u_j } else { self.parent_min_bound(theta_out, j) + u_j };
            if let Some(dst) = theta_out.get_mut(j) {
                *dst = val;
            }
        }
    }

    /// Map optimizer `u`-space vector to original parameter vector `theta_orig`.
    pub(in crate::solver) fn u_to_theta(&self, u: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0_f64; u.len()];
        self.u_to_theta_into(u, &mut out);
        out
    }

    /// Map feasible original parameter vector `theta_orig` into optimizer `u`-space.
    pub(in crate::solver) fn theta_to_u(&self, theta: &[f64]) -> Vec<f64> {
        if !self.has_relational {
            return theta.to_vec();
        }
        let mut u = vec![0.0_f64; theta.len()];
        for &j in &self.topo_order {
            let (Some(parents), Some(&th_j)) = (self.rel_parents.get(j), theta.get(j)) else {
                continue;
            };
            let val = if parents.is_empty() { th_j } else { (th_j - self.parent_min_bound(theta, j)).max(0.0) };
            if let Some(dst) = u.get_mut(j) {
                *dst = val;
            }
        }
        u
    }

    /// Verify original-space box bounds for a decoded `theta_orig` vector.
    pub(in crate::solver) fn check_orig_bounds(&self, theta: &[f64]) -> bool {
        for (slot, &val) in self.free_slots.iter().zip(theta.iter()) {
            if !val.is_finite() {
                return false;
            }
            if let Some(l) = slot.lower
                && val < l - 1e-12 * l.abs().max(1.0)
            {
                return false;
            }
            if let Some(u) = slot.upper
                && val > u + 1e-12 * u.abs().max(1.0)
            {
                return false;
            }
        }
        true
    }

    /// Reverse-mode chain rule `g_u = T^T g_orig` mapping original-space parameter gradients to
    /// optimizer `u`-space gradients.
    pub(in crate::solver) fn apply_chain_rule_grad(&self, g_orig: &[f64], g_u: &mut [f64], theta_orig: &[f64]) {
        g_u.copy_from_slice(g_orig);
        if !self.has_relational {
            return;
        }
        for &j in self.topo_order.iter().rev() {
            if let Some(best_p) = self.dominant_parent(theta_orig, j)
                && let Some(&gj) = g_u.get(j)
                && let Some(dst) = g_u.get_mut(best_p)
            {
                *dst += gj;
            }
        }
    }

    /// Exact inverse chain-rule Jacobian transform `J_orig = J_u * T^{-1}` back to original
    /// parameter coordinates so asymptotic covariance `s^2 (J_orig^T J_orig)^{-1}` equals
    /// `T * Cov_u * T^T` without matrix inversion.
    pub(in crate::solver) fn jacobian_u_to_orig(&self, j_u: &DenseMatrix, theta_orig: &[f64]) -> DenseMatrix {
        if !self.has_relational {
            return j_u.clone();
        }
        let n = j_u.nrows();
        let k = j_u.ncols();
        let mut j_orig = j_u.clone();
        for &j in &self.topo_order {
            if j >= k {
                continue;
            }
            let Some(parent) = self.dominant_parent(theta_orig, j) else {
                continue;
            };
            if parent < k {
                for r in 0..n {
                    let v_j = j_u.get(r, j).unwrap_or(0.0);
                    if let Some(cell) = j_orig.get_mut(r, parent) {
                        *cell -= v_j;
                    }
                }
            }
        }
        j_orig
    }

    /// Flag slots whose relational lower-bound gap `u[j] >= min_gap` is active at `u`.
    pub(in crate::solver) fn relational_bound_hits(&self, u: &[f64]) -> Vec<bool> {
        let mut hits = vec![false; self.free_slots.len()];
        if !self.has_relational {
            return hits;
        }
        let ub = self.u_bounds();
        for (((hit, parents), &(lb_opt, _)), &u_j) in hits.iter_mut().zip(self.rel_parents.iter()).zip(ub.iter()).zip(u.iter()) {
            if !parents.is_empty()
                && let Some(lb) = lb_opt
                && (u_j - lb).abs() <= 1e-9 * u_j.abs().max(lb.abs()).max(f64::MIN_POSITIVE)
            {
                *hit = true;
            }
        }
        hits
    }

    /// Build a reduced [`ParameterLayout`] holding `theta_orig[fixed_idx] = fixed_val` (and every
    /// `u in extra_fixed` at `orig_theta[u]`) fixed, turning adjacent relational edges into box
    /// bounds while keeping remaining free-to-free relational edges active.
    pub(in crate::solver) fn fix_slots_for_profile(
        &self,
        fixed_idx: usize,
        fixed_val: f64,
        extra_fixed: &[usize],
        orig_theta: &[f64],
    ) -> Option<(Self, Vec<usize>)> {
        let k = self.free_slots.len();
        if fixed_idx >= k || !fixed_val.is_finite() || orig_theta.len() < k {
            return None;
        }
        let target_slot = self.free_slots.get(fixed_idx)?;
        if target_slot.lower.is_some_and(|l| fixed_val < l) || target_slot.upper.is_some_and(|u| fixed_val > u) {
            return None;
        }

        let mut fixed_val_by_slot: Vec<Option<f64>> = vec![None; k];
        *fixed_val_by_slot.get_mut(fixed_idx)? = Some(fixed_val);
        for &u in extra_fixed {
            if u < k && u != fixed_idx {
                let v = *orig_theta.get(u)?;
                if !v.is_finite() {
                    return None;
                }
                *fixed_val_by_slot.get_mut(u)? = Some(v);
            }
        }

        let mut old_to_new: Vec<Option<usize>> = vec![None; k];
        let mut new_to_old: Vec<usize> = Vec::with_capacity(k);
        let mut sub_slots: Vec<FreeSlot> = Vec::with_capacity(k);
        for (old_idx, ((slot, &fv), o2n)) in self.free_slots.iter().zip(fixed_val_by_slot.iter()).zip(old_to_new.iter_mut()).enumerate() {
            if fv.is_none() {
                let new_idx = sub_slots.len();
                *o2n = Some(new_idx);
                new_to_old.push(old_idx);
                let mut cloned = slot.clone();
                cloned.init = clamp_to_bounds(*orig_theta.get(old_idx)?, cloned.lower, cloned.upper);
                sub_slots.push(cloned);
            }
        }

        let mut sub_bindings = Vec::with_capacity(self.n_datasets);
        for row in &self.bindings {
            let mut sub_row = Vec::with_capacity(self.p_model);
            for b in row {
                let mapped = match *b {
                    ParamBinding::Fixed(v) => ParamBinding::Fixed(v),
                    ParamBinding::Free(old_s) => match *fixed_val_by_slot.get(old_s)? {
                        Some(fv) => ParamBinding::Fixed(fv),
                        None => ParamBinding::Free((*old_to_new.get(old_s)?)?),
                    },
                };
                sub_row.push(mapped);
            }
            sub_bindings.push(sub_row);
        }

        let mut sub_edges: Vec<RelationalEdge> = Vec::new();
        for edge in &self.rel_edges {
            match (*fixed_val_by_slot.get(edge.high)?, *fixed_val_by_slot.get(edge.low)?) {
                (Some(v_hi), Some(v_lo)) => {
                    let ok = if edge.strict { v_hi > v_lo + edge.min_gap } else { v_hi >= v_lo + edge.min_gap };
                    if !ok {
                        return None;
                    }
                }
                (None, Some(v_lo)) => {
                    let nh = (*old_to_new.get(edge.high)?)?;
                    let min_hi = edge_req(v_lo, edge.min_gap, edge.strict);
                    let slot = sub_slots.get_mut(nh)?;
                    slot.lower = Some(slot.lower.map_or(min_hi, |l| l.max(min_hi)));
                    if let (Some(l), Some(u)) = (slot.lower, slot.upper)
                        && l > u
                    {
                        return None;
                    }
                    slot.init = clamp_to_bounds(slot.init, slot.lower, slot.upper);
                }
                (Some(v_hi), None) => {
                    let nl = (*old_to_new.get(edge.low)?)?;
                    let max_lo = if edge.strict { strict_below(v_hi - edge.min_gap) } else { v_hi - edge.min_gap };
                    let slot = sub_slots.get_mut(nl)?;
                    slot.upper = Some(slot.upper.map_or(max_lo, |u| u.min(max_lo)));
                    if let (Some(l), Some(u)) = (slot.lower, slot.upper)
                        && l > u
                    {
                        return None;
                    }
                    slot.init = clamp_to_bounds(slot.init, slot.lower, slot.upper);
                }
                (None, None) => {
                    let nh = (*old_to_new.get(edge.high)?)?;
                    let nl = (*old_to_new.get(edge.low)?)?;
                    sub_edges.push(RelationalEdge { high: nh, low: nl, min_gap: edge.min_gap, strict: edge.strict });
                }
            }
        }

        let (rel_edges, rel_parents, topo_order) = compile_relational_dag(&mut sub_slots, sub_edges).ok()?;
        let has_relational = !rel_edges.is_empty();
        let sub_layout = Self {
            p_model: self.p_model,
            n_datasets: self.n_datasets,
            model_ds_indices: self.model_ds_indices.clone(),
            bindings: sub_bindings,
            free_slots: sub_slots,
            fixed_constants: Vec::new(),
            rel_edges,
            rel_parents,
            topo_order,
            has_relational,
        };
        Some((sub_layout, new_to_old))
    }

    pub(in crate::solver) fn expand_params(&self, theta: &[f64], ds_idx: usize) -> Vec<f64> {
        let mut out = vec![0.0_f64; self.p_model];
        self.expand_params_into(theta, ds_idx, &mut out);
        out
    }

    pub(in crate::solver) fn expand_params_into(&self, theta: &[f64], ds_idx: usize, out: &mut [f64]) {
        let Some(row) = self.bindings.get(ds_idx).or_else(|| self.bindings.last()) else {
            return;
        };
        for (dst, b) in out.iter_mut().zip(row.iter()) {
            *dst = match *b {
                ParamBinding::Free(slot) => theta.get(slot).copied().unwrap_or(f64::NAN),
                ParamBinding::Fixed(v) => v,
            };
        }
    }

    pub(in crate::solver) fn fill_all_params(&self, theta: &[f64], flat_out: &mut [f64]) {
        if self.p_model == 0 {
            return;
        }
        for (ds_idx, chunk) in flat_out.chunks_exact_mut(self.p_model).enumerate().take(self.n_datasets) {
            self.expand_params_into(theta, ds_idx, chunk);
        }
    }

    /// Decode optimizer `u`-space coordinates into original parameter space, validate original
    /// box bounds when relational constraints are active, and fill `flat_out`.
    pub(in crate::solver) fn fill_all_params_u(&self, u: &[f64], flat_out: &mut [f64]) -> bool {
        if !self.has_relational {
            self.fill_all_params(u, flat_out);
            return true;
        }
        let theta = self.u_to_theta(u);
        if !self.check_orig_bounds(&theta) {
            return false;
        }
        self.fill_all_params(&theta, flat_out);
        true
    }
}

type CompiledRelationalDag = (Vec<RelationalEdge>, Vec<Vec<(usize, f64, bool)>>, Vec<usize>);
type FixedConstantEntry = (String, f64, Vec<ParameterNote>);

struct ParamBindCtx<'a> {
    model: &'a dyn ParametricModel,
    datasets: &'a [DatasetSeries],
    model_ds_indices: &'a [usize],
    p_idx: usize,
    pname: &'a str,
    rule: Option<&'a ParameterRule>,
    lb: Option<f64>,
    ub: Option<f64>,
    equal_bound: Option<f64>,
    per_ds_init: &'a [Vec<f64>],
}

fn validate_rules_and_mandatory_constants(model: &dyn ParametricModel, param_names: &[String], rules: &[ParameterRule]) -> Result<(), FitError> {
    let mut seen_param_indices: Vec<usize> = Vec::with_capacity(rules.len());
    for rule in rules {
        let Some(p_idx) = find_param_index(param_names, &rule.name) else {
            return Err(FitError::InvalidParameter {
                name: "parameter_rules",
                reason: format!("Unknown parameter rule `{}` (expected one of: {})", rule.name, param_names.join(", ")),
            });
        };
        if seen_param_indices.contains(&p_idx) {
            return Err(FitError::InvalidParameter { name: "parameter_rules", reason: format!("Duplicate parameter rule for `{}`", rule.name) });
        }
        seen_param_indices.push(p_idx);
    }

    // Validate mandatory constant parameters declared by the model (e.g. DSL `[Constraints]` prompts).
    for req_name in model.mandatory_constant_params() {
        let explicit = find_rule_for_param(rules, param_names, req_name);
        let is_bound_const = explicit.is_some_and(|r| {
            matches!(
                r.scope,
                ParameterScope::Constant(_)
                    | ParameterScope::HookedConstant(_)
                    | ParameterScope::PerDatasetConstant(_)
                    | ParameterScope::ColumnTitleConstant
            ) || matches!((r.lower_bound, r.upper_bound), (Some(l), Some(u)) if l == u)
        });
        if !is_bound_const {
            return Err(FitError::InvalidParameter {
                name: "parameter_rules",
                reason: format!("Parameter `{req_name}` is a mandatory constant and must be fixed to a numeric or hooked value before fitting"),
            });
        }
    }
    Ok(())
}

#[inline]
fn set_binding(row: &mut [ParamBinding], p_idx: usize, binding: ParamBinding) {
    if let Some(slot) = row.get_mut(p_idx) {
        *slot = binding;
    }
}

fn bind_per_dataset_constants(
    ctx: &ParamBindCtx<'_>,
    pairs: &[(usize, f64)],
    bindings: &mut [Vec<ParamBinding>],
    free_slots: &mut Vec<FreeSlot>,
    fixed_constants: &mut Vec<FixedConstantEntry>,
) -> Result<(), FitError> {
    let n_datasets = ctx.datasets.len();
    for &(_, val) in pairs {
        if !val.is_finite() {
            return Err(FitError::InvalidParameter {
                name: "parameter_rules",
                reason: format!("Non-finite per-dataset constant for `{}`", ctx.pname),
            });
        }
    }
    for (ds_idx, ((ds, bind_row), ds_init)) in ctx.datasets.iter().zip(bindings.iter_mut()).zip(ctx.per_ds_init.iter()).enumerate() {
        let eval_ds = ctx.model_ds_indices.get(ds_idx).copied().unwrap_or(ds_idx);
        if let Some(&(_, val)) = pairs.iter().rev().find(|&&(idx, _)| idx == ds.data_set_index) {
            set_binding(bind_row, ctx.p_idx, ParamBinding::Fixed(val));
            let label = if n_datasets > 1 { per_dataset_parameter_key(ctx.pname, ds.data_set_index) } else { ctx.pname.to_owned() };
            fixed_constants.push((label, val, vec![ParameterNote::Constant]));
        } else if !ctx.model.param_used_in_dataset(ctx.p_idx, eval_ds) {
            let init_v = ctx.rule.and_then(|r| r.initial_override).unwrap_or_else(|| ds_init.get(ctx.p_idx).copied().unwrap_or(1.0));
            set_binding(bind_row, ctx.p_idx, ParamBinding::Fixed(clamp_to_bounds(init_v, ctx.lb, ctx.ub)));
        } else if let Some(eq_val) = ctx.equal_bound {
            set_binding(bind_row, ctx.p_idx, ParamBinding::Fixed(eq_val));
            let label = if n_datasets > 1 { per_dataset_parameter_key(ctx.pname, ds.data_set_index) } else { ctx.pname.to_owned() };
            fixed_constants.push((label, eq_val, vec![ParameterNote::Constant]));
        } else {
            let slot = free_slots.len();
            let init_v = ctx.rule.and_then(|r| r.initial_override).unwrap_or_else(|| ds_init.get(ctx.p_idx).copied().unwrap_or(1.0));
            free_slots.push(FreeSlot {
                ds_local_idx: Some(ds_idx),
                dataset_idx: Some(ds.data_set_index),
                name: ctx.pname.to_owned(),
                lower: ctx.lb,
                upper: ctx.ub,
                init: clamp_to_bounds(init_v, ctx.lb, ctx.ub),
                is_shared: false,
            });
            set_binding(bind_row, ctx.p_idx, ParamBinding::Free(slot));
        }
    }
    Ok(())
}

fn bind_local_parameter(
    ctx: &ParamBindCtx<'_>,
    default_init: &[f64],
    bindings: &mut [Vec<ParamBinding>],
    free_slots: &mut Vec<FreeSlot>,
    fixed_constants: &mut Vec<FixedConstantEntry>,
) {
    let n_datasets = ctx.datasets.len();
    if let Some(eq_val) = ctx.equal_bound {
        for ds_row in bindings.iter_mut() {
            set_binding(ds_row, ctx.p_idx, ParamBinding::Fixed(eq_val));
        }
        fixed_constants.push((ctx.pname.to_owned(), eq_val, vec![ParameterNote::Constant]));
    } else if n_datasets <= 1 {
        let eval_ds = ctx.model_ds_indices.first().copied().unwrap_or(0);
        let init_v = ctx.rule.and_then(|r| r.initial_override).unwrap_or_else(|| default_init.get(ctx.p_idx).copied().unwrap_or(1.0));
        if n_datasets == 1 && !ctx.model.param_used_in_dataset(ctx.p_idx, eval_ds) {
            if let Some(ds_row) = bindings.first_mut() {
                set_binding(ds_row, ctx.p_idx, ParamBinding::Fixed(clamp_to_bounds(init_v, ctx.lb, ctx.ub)));
            }
        } else {
            let slot = free_slots.len();
            let ds_ext_idx = ctx.datasets.first().map_or(0, |d| d.data_set_index);
            free_slots.push(FreeSlot {
                ds_local_idx: Some(0),
                dataset_idx: Some(ds_ext_idx),
                name: ctx.pname.to_owned(),
                lower: ctx.lb,
                upper: ctx.ub,
                init: clamp_to_bounds(init_v, ctx.lb, ctx.ub),
                is_shared: false,
            });
            if let Some(ds_row) = bindings.first_mut() {
                set_binding(ds_row, ctx.p_idx, ParamBinding::Free(slot));
            }
        }
    } else {
        for (ds_idx, ((ds, bind_row), ds_init)) in ctx.datasets.iter().zip(bindings.iter_mut()).zip(ctx.per_ds_init.iter()).enumerate() {
            let eval_ds = ctx.model_ds_indices.get(ds_idx).copied().unwrap_or(ds_idx);
            let init_v = ctx.rule.and_then(|r| r.initial_override).unwrap_or_else(|| ds_init.get(ctx.p_idx).copied().unwrap_or(1.0));
            if !ctx.model.param_used_in_dataset(ctx.p_idx, eval_ds) {
                set_binding(bind_row, ctx.p_idx, ParamBinding::Fixed(clamp_to_bounds(init_v, ctx.lb, ctx.ub)));
                continue;
            }
            let slot = free_slots.len();
            free_slots.push(FreeSlot {
                ds_local_idx: Some(ds_idx),
                dataset_idx: Some(ds.data_set_index),
                name: ctx.pname.to_owned(),
                lower: ctx.lb,
                upper: ctx.ub,
                init: clamp_to_bounds(init_v, ctx.lb, ctx.ub),
                is_shared: false,
            });
            set_binding(bind_row, ctx.p_idx, ParamBinding::Free(slot));
        }
    }
}

fn collect_relational_edges(
    model: &dyn ParametricModel,
    model_ds_indices: &[usize],
    param_names: &[String],
    bindings: &[Vec<ParamBinding>],
    free_slots: &mut [FreeSlot],
    merged_constraints: &[RelationalConstraint],
) -> Result<Vec<RelationalEdge>, FitError> {
    let mut raw_edges: Vec<RelationalEdge> = Vec::new();
    for rc in merged_constraints {
        if !rc.margin.is_finite() || rc.margin < 0.0 {
            return Err(FitError::InvalidParameter {
                name: "relational_constraints",
                reason: format!("Relational constraint margin must be finite and >= 0 (got {})", rc.margin),
            });
        }
        let Some(p_lhs) = find_param_index(param_names, &rc.lhs_param) else {
            return Err(FitError::InvalidParameter {
                name: "relational_constraints",
                reason: format!("Unknown parameter `{}` in relational constraint", rc.lhs_param),
            });
        };
        let Some(p_rhs) = find_param_index(param_names, &rc.rhs_param) else {
            return Err(FitError::InvalidParameter {
                name: "relational_constraints",
                reason: format!("Unknown parameter `{}` in relational constraint", rc.rhs_param),
            });
        };
        if p_lhs == p_rhs {
            return Err(FitError::InvalidParameter {
                name: "relational_constraints",
                reason: format!("Relational constraint cannot relate `{}` to itself", rc.lhs_param),
            });
        }
        let (p_hi, p_lo, strict) = match rc.op {
            RelationalConstraintOp::GreaterThan => (p_lhs, p_rhs, true),
            RelationalConstraintOp::GreaterOrEqual => (p_lhs, p_rhs, false),
            RelationalConstraintOp::LessThan => (p_rhs, p_lhs, true),
            RelationalConstraintOp::LessOrEqual => (p_rhs, p_lhs, false),
        };
        let margin = rc.margin;

        for (ds_row, &eval_ds) in bindings.iter().zip(model_ds_indices.iter()) {
            if !model.param_used_in_dataset(p_hi, eval_ds) || !model.param_used_in_dataset(p_lo, eval_ds) {
                continue;
            }
            let (Some(b_hi), Some(b_lo)) = (ds_row.get(p_hi), ds_row.get(p_lo)) else {
                continue;
            };
            match (b_hi, b_lo) {
                (ParamBinding::Fixed(v_hi), ParamBinding::Fixed(v_lo)) => {
                    let ok = if strict { *v_hi > *v_lo + margin } else { *v_hi >= *v_lo + margin };
                    if !ok {
                        let name_hi = param_names.get(p_hi).map_or("", String::as_str);
                        let name_lo = param_names.get(p_lo).map_or("", String::as_str);
                        return Err(FitError::InvalidParameter {
                            name: "relational_constraints",
                            reason: format!(
                                "Fixed constants violate relational constraint `{name_hi}` ({v_hi}) vs `{name_lo}` ({v_lo}) with margin {margin}"
                            ),
                        });
                    }
                }
                (ParamBinding::Free(s_hi), ParamBinding::Fixed(v_lo)) => {
                    let min_hi = edge_req(*v_lo, margin, strict);
                    let Some(slot) = free_slots.get_mut(*s_hi) else {
                        return Err(FitError::InvalidParameter {
                            name: "relational_constraints",
                            reason: "Relational constraint references an invalid parameter slot".to_owned(),
                        });
                    };
                    slot.lower = Some(slot.lower.map_or(min_hi, |l| l.max(min_hi)));
                    if let (Some(l), Some(u)) = (slot.lower, slot.upper)
                        && l > u
                    {
                        return Err(FitError::InvalidParameter {
                            name: "relational_constraints",
                            reason: format!("Relational constraint makes bounds infeasible for `{}` ([{l}, {u}])", slot.name),
                        });
                    }
                    slot.init = clamp_to_bounds(slot.init, slot.lower, slot.upper);
                }
                (ParamBinding::Fixed(v_hi), ParamBinding::Free(s_lo)) => {
                    let max_lo = if strict { strict_below(*v_hi - margin) } else { *v_hi - margin };
                    let Some(slot) = free_slots.get_mut(*s_lo) else {
                        return Err(FitError::InvalidParameter {
                            name: "relational_constraints",
                            reason: "Relational constraint references an invalid parameter slot".to_owned(),
                        });
                    };
                    slot.upper = Some(slot.upper.map_or(max_lo, |u| u.min(max_lo)));
                    if let (Some(l), Some(u)) = (slot.lower, slot.upper)
                        && l > u
                    {
                        return Err(FitError::InvalidParameter {
                            name: "relational_constraints",
                            reason: format!("Relational constraint makes bounds infeasible for `{}` ([{l}, {u}])", slot.name),
                        });
                    }
                    slot.init = clamp_to_bounds(slot.init, slot.lower, slot.upper);
                }
                (ParamBinding::Free(s_hi), ParamBinding::Free(s_lo)) => {
                    if s_hi == s_lo {
                        return Err(FitError::InvalidParameter {
                            name: "relational_constraints",
                            reason: "Relational constraint cannot link a parameter slot to itself".to_owned(),
                        });
                    }
                    raw_edges.push(RelationalEdge { high: *s_hi, low: *s_lo, min_gap: margin, strict });
                }
            }
        }
    }
    Ok(raw_edges)
}

fn compile_relational_dag(free_slots: &mut [FreeSlot], raw_edges: Vec<RelationalEdge>) -> Result<CompiledRelationalDag, FitError> {
    let k = free_slots.len();
    if raw_edges.is_empty() {
        return Ok((Vec::new(), vec![Vec::new(); k], (0..k).collect()));
    }
    // Deduplicate (low, high) pairs, retaining the tightest `(min_gap, strict)`.
    let mut edge_map: BTreeMap<(usize, usize), (f64, bool)> = BTreeMap::new();
    for e in raw_edges {
        edge_map
            .entry((e.low, e.high))
            .and_modify(|(gap, strict)| {
                if e.min_gap > *gap {
                    *gap = e.min_gap;
                    *strict = e.strict;
                } else if (e.min_gap - *gap).abs() == 0.0 {
                    *strict |= e.strict;
                }
            })
            .or_insert((e.min_gap, e.strict));
    }

    let mut edges = Vec::with_capacity(edge_map.len());
    let mut parents: Vec<Vec<(usize, f64, bool)>> = vec![Vec::new(); k];
    let mut children: Vec<Vec<(usize, f64, bool)>> = vec![Vec::new(); k];
    let mut indeg = vec![0_usize; k];

    for ((low, high), (min_gap, strict)) in edge_map {
        edges.push(RelationalEdge { high, low, min_gap, strict });
        if let Some(p_list) = parents.get_mut(high) {
            p_list.push((low, min_gap, strict));
        }
        if let Some(c_list) = children.get_mut(low) {
            c_list.push((high, min_gap, strict));
        }
        if let Some(deg) = indeg.get_mut(high) {
            *deg += 1;
        }
    }

    let mut queue: VecDeque<usize> = indeg.iter().enumerate().filter(|&(_, &d)| d == 0).map(|(i, _)| i).collect();
    let mut topo_order = Vec::with_capacity(k);
    while let Some(u) = queue.pop_front() {
        topo_order.push(u);
        if let Some(c_list) = children.get(u) {
            for &(v, _, _) in c_list {
                if let Some(deg) = indeg.get_mut(v) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        queue.push_back(v);
                    }
                }
            }
        }
    }
    if topo_order.len() != k {
        return Err(FitError::InvalidParameter {
            name: "relational_constraints",
            reason: "Cyclic or contradictory relational inequality constraints detected".to_owned(),
        });
    }

    // Propagate lower bounds forward and upper bounds backward to reject infeasible bound combinations early.
    for &j in &topo_order {
        let mut req_lower: Option<f64> = None;
        if let Some(p_list) = parents.get(j) {
            for &(p, margin, strict) in p_list {
                if let Some(lp) = free_slots.get(p).and_then(|s| s.lower) {
                    let req = edge_req(lp, margin, strict);
                    req_lower = Some(req_lower.map_or(req, |l| l.max(req)));
                }
            }
        }
        if let Some(slot) = free_slots.get_mut(j) {
            if let Some(req) = req_lower {
                slot.lower = Some(slot.lower.map_or(req, |l| l.max(req)));
            }
            if let (Some(l), Some(u)) = (slot.lower, slot.upper)
                && l > u
            {
                return Err(FitError::InvalidParameter {
                    name: "relational_constraints",
                    reason: format!("Relational constraint makes bounds infeasible for `{}` ([{l}, {u}])", slot.name),
                });
            }
        }
    }
    for &j in topo_order.iter().rev() {
        if let Some(uj) = free_slots.get(j).and_then(|s| s.upper)
            && let Some(p_list) = parents.get(j)
        {
            for &(p, margin, strict) in p_list {
                let req = if strict { strict_below(uj - margin) } else { uj - margin };
                if let Some(slot) = free_slots.get_mut(p) {
                    slot.upper = Some(slot.upper.map_or(req, |u| u.min(req)));
                    if let (Some(l), Some(u)) = (slot.lower, slot.upper)
                        && l > u
                    {
                        return Err(FitError::InvalidParameter {
                            name: "relational_constraints",
                            reason: format!("Relational constraint makes bounds infeasible for `{}` ([{l}, {u}])", slot.name),
                        });
                    }
                }
            }
        }
    }

    Ok((edges, parents, topo_order))
}

#[inline]
pub(in crate::solver) fn model_dataset_index(model: &dyn ParametricModel, ds_local_idx: usize, data_set_index: usize) -> usize {
    if model.uses_sheet_dataset_index() { data_set_index } else { ds_local_idx }
}

fn parse_dataset_title_hook(ds: &DatasetSeries) -> Option<ColumnTitleNumericHook> {
    if let Ok(hook) = parse_column_title_numeric_hook_with_unit(&ds.label) {
        if let Some(override_val) = ds.column_title_value
            && override_val.is_finite()
            && (override_val - hook.value).abs() > 1e-12 * hook.value.abs().max(1.0)
        {
            return Some(ColumnTitleNumericHook { value: override_val, unit: None });
        }
        return Some(hook);
    }
    let value = ds.column_title_value.filter(|v| v.is_finite())?;
    // A grouped series is labelled "level | level"; its value comes from one of those parts, which may name a unit.
    let part = ds.label.split(" | ").filter_map(|part| parse_column_title_numeric_hook_with_unit(part).ok()).find(|hook| hook.value == value);
    Some(part.unwrap_or(ColumnTitleNumericHook { value, unit: None }))
}

/// Title values on a common scale, and the unit of that scale when the titles name one.
pub(crate) type TitleValues = (Vec<f64>, Option<String>);

/// The number in every data set title on one common unit scale, with that unit when the titles name one.
/// `Ok(None)` when some title holds no number.
///
/// # Errors
/// Returns [`ColumnTitleHookError`] when the titles use units that cannot be converted into each other.
pub(crate) fn dataset_title_values(datasets: &[&DatasetSeries]) -> Result<Option<TitleValues>, ColumnTitleHookError> {
    let parsed: Option<Vec<(&str, ColumnTitleNumericHook)>> =
        datasets.iter().map(|ds| parse_dataset_title_hook(ds).map(|hook| (ds.label.as_str(), hook))).collect();
    parsed.map(|hooks| resolve_column_title_hooks(&hooks)).transpose()
}

fn resolve_dataset_column_title_constants(datasets: &[DatasetSeries], pname: &str) -> Result<Vec<f64>, FitError> {
    let mut parsed: Vec<(&str, ColumnTitleNumericHook)> = Vec::with_capacity(datasets.len());
    for ds in datasets {
        let Some(hook) = parse_dataset_title_hook(ds) else {
            return Err(FitError::HookResolutionError {
                message: format!("Column title `{}` for `{pname}` has no finite numeric constant", ds.label),
            });
        };
        parsed.push((ds.label.as_str(), hook));
    }
    resolve_column_title_hooks(&parsed)
        .map(|(vals, _)| vals)
        .map_err(|err| FitError::HookResolutionError { message: format!("Column title units for `{pname}`: {err}") })
}

pub(in crate::solver) fn collect_column_title_values(datasets: &[DatasetSeries]) -> Vec<f64> {
    let parsed: Vec<(&str, ColumnTitleNumericHook)> =
        datasets.iter().filter_map(|ds| parse_dataset_title_hook(ds).map(|h| (ds.label.as_str(), h))).collect();
    if let Ok((vals, _)) = resolve_column_title_hooks(&parsed) { vals } else { parsed.into_iter().map(|(_, h)| h.value).collect() }
}

pub(in crate::solver) fn uses_shared_global(rules: &[ParameterRule]) -> bool {
    rules.iter().any(|r| matches!(r.scope, ParameterScope::SharedGlobal))
}

pub(in crate::solver) fn rules_for_dataset(rules: &[ParameterRule], data_set_index: usize) -> Vec<ParameterRule> {
    rules
        .iter()
        .map(|r| match &r.scope {
            ParameterScope::PerDatasetConstant(pairs) => {
                if let Some(&(_, v)) = pairs.iter().rev().find(|&&(d, _)| d == data_set_index) {
                    ParameterRule { scope: ParameterScope::Constant(v), ..r.clone() }
                } else {
                    ParameterRule { scope: ParameterScope::Local, ..r.clone() }
                }
            }
            _ => r.clone(),
        })
        .collect()
}

#[path = "layout_obs.rs"]
mod layout_obs;

#[cfg(test)]
pub(in crate::solver) use layout_obs::build_observations;
pub(in crate::solver) use layout_obs::{
    ObsRecord, apply_predicted_y_weights, build_observations_with_source, check_fit_abort, clamp_to_bounds, dsl_budget_error, is_cancelled,
    is_hard_fit_abort, obs_is_sweep_ordered, obs_replicate_count, obs_ss_within, project_theta, reset_observations_unweighted,
    uses_replicate_summary_moments,
};

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;

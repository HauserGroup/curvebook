//! End-to-end execution of [`AnalysisSpec`] (`LinearRegression` & `NonlinearRegression`) against
//! upstream [`DataSheet`]s, assembling complete multi-tab [`ResultSheet`] artifacts with
//! `FittedCurveOverlay`s, hookable scalars, and plain-language [`curvebook_doc::ChecklistItem`] diagnostics.
//!
//! The statistical routines and their references live in [`crate::solver`],
//! [`crate::diagnostics`], and [`crate::linear`]; this module only formats their output, apart
//! from the normal Q-Q plotting positions and the trapezoidal AUC documented below.
//!
//! Reference: Blom, G. (1958). *Statistical Estimates and Transformed Beta-Variables*. Wiley.
//!
//! Reference: Ratkowsky, D. A. (1990). *Handbook of Nonlinear Regression Models*. Marcel Dekker.
//!
//! Reference: Press, W. H., Teukolsky, S. A., Vetterling, W. T. & Flannery, B. P. (2007). *Numerical Recipes: The Art of Scientific Computing*, 3rd ed. Cambridge University Press.

mod auc;
mod aux_tabs;
mod checklist;
mod contrasts_tab;
mod interp_labels;
mod linear;
mod nonlinear;
mod scale_checks;
mod sebaugh;
mod tabs;
#[cfg(test)]
mod tests;

pub use linear::execute_linear_analysis;
pub use nonlinear::{
    compare_nonlinear_analysis_vs_horizontal_line, execute_nonlinear_analysis, execute_nonlinear_analysis_cancellable, resolve_model_from_spec,
};
pub use scale_checks::{
    RawXScaleWarning, detect_dose_response_x_scale_mismatch, detect_log_x_scale_mismatch, detect_log_x_scale_mismatch_datasets,
    detect_raw_non_log10_x_scale, is_log_x_equation_id, log_x_counterpart_equation_id, non_log_counterpart_equation_id,
    suggested_default_dose_response_equation,
};
pub use sebaugh::{EffectiveDoseDefinition, SEBAUGH_K, deduplicate_active_x_values, effective_dose_definition, sebaugh_relative_4pl_bend_points};

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CiBound, DataSheet, NonlinearFitSpec, ParameterRule, ParameterScope, RelationalConstraintOp, ResultCell, ResultSheet,
};

use curvebook_fit_models::error::{FitError, ParameterNote};
use curvebook_fit_models::library::get_builtin_model;
use curvebook_fit_models::types::HookContext;

use crate::solver::NonlinearFitResult;

/// Reason shown wherever R squared is left blank because the response does not vary.
const UNDEFINED_R_SQUARED_NOTE: &str = "R squared is undefined and left blank when Y does not vary, because there is no variation to explain.";

pub(super) fn ci_bounds_cell(lower: CiBound, upper: CiBound) -> ResultCell {
    let sanitize = |bound: CiBound| match bound {
        CiBound::Finite(v) if v.is_finite() => CiBound::Finite(v),
        CiBound::Open => CiBound::Open,
        CiBound::Finite(_) | CiBound::Unavailable => CiBound::Unavailable,
    };
    ResultCell::ConfidenceInterval { lower: sanitize(lower), upper: sanitize(upper) }
}

pub(super) fn format_percent_label(pct: f64) -> String {
    if !pct.is_finite() {
        return pct.to_string();
    }
    if (pct - pct.round()).abs() < 1e-9 {
        format!("{:.0}", pct.round())
    } else {
        let rounded = (pct * 1e9).round() / 1e9;
        format!("{rounded}")
    }
}

/// Execute either a [`AnalysisKind::LinearRegression`] or [`AnalysisKind::NonlinearRegression`]
/// [`AnalysisSpec`] against a [`DataSheet`] and return a populated [`ResultSheet`].
pub fn execute_analysis(spec: &AnalysisSpec, sheet: &DataSheet, hooks: &HookContext) -> Result<ResultSheet, FitError> {
    execute_analysis_cancellable(spec, sheet, hooks, None)
}

/// Execute a linear or nonlinear regression [`AnalysisSpec`] with cooperative cancellation.
pub fn execute_analysis_cancellable(
    spec: &AnalysisSpec,
    sheet: &DataSheet,
    hooks: &HookContext,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, FitError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(FitError::Cancelled);
    }
    let mut result = match &spec.kind {
        AnalysisKind::LinearRegression(lin) => execute_linear_analysis(spec, lin, sheet)?,
        AnalysisKind::NonlinearRegression(nl) => execute_nonlinear_analysis_cancellable(spec, nl, sheet, hooks, cancelled)?,
        other => {
            return Err(FitError::InvalidParameter {
                name: "analysis.kind",
                reason: format!("Unsupported analysis kind `{}` for curvebook-fit", other.derive_auto_title()),
            });
        }
    };
    result.sort_cell_details();
    Ok(result)
}

pub(super) fn bounded_suffixed_str(base: &str, suffix: &str, max_bytes: usize) -> String {
    if base.len().saturating_add(suffix.len()) <= max_bytes {
        return format!("{base}{suffix}");
    }
    let keep = max_bytes.saturating_sub(suffix.len());
    let mut end = keep.min(base.len());
    while end > 0 && !base.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end.saturating_add(suffix.len()));
    if let Some(prefix) = base.get(..end) {
        out.push_str(prefix);
    }
    if out.len().saturating_add(suffix.len()) <= max_bytes {
        out.push_str(suffix);
    }
    out
}

#[inline]
pub(super) fn canonical_zero(x: f64) -> f64 {
    if x == 0.0 { 0.0 } else { x }
}

/// Format a diagnostic *P*-value for checklist/flag prose without emitting `"p = < 0.0001"`.
pub(super) fn format_p_eq_or_lt(p: f64) -> String {
    let formatted = curvebook_math::format_checklist_p_value(p);
    if formatted.starts_with('<') { format!("p {formatted}") } else { format!("p = {formatted}") }
}

/// Summary of active non-default parameter and relational constraints configured on a
/// [`NonlinearFitSpec`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActiveConstraintSummary {
    /// Total count of active non-default constraints (scope overrides, box bounds, relational constraints).
    pub count: usize,
    /// Ordered plain-language clauses describing each active constraint (e.g. `"Bottom >= 5"`).
    pub clauses: Vec<String>,
}

impl ActiveConstraintSummary {
    /// Return `true` when zero non-default constraints are configured.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Format up to `max_clauses` clauses joined by `", "`, appending `", +{rest} more"` when truncated.
    #[must_use]
    pub fn compact_clause_list(&self, max_clauses: usize) -> String {
        if self.clauses.is_empty() || max_clauses == 0 {
            return String::new();
        }
        if self.clauses.len() <= max_clauses {
            return self.clauses.join(", ");
        }
        let head: Vec<&str> = self.clauses.iter().take(max_clauses).map(String::as_str).collect();
        let rest = self.clauses.len().saturating_sub(max_clauses);
        format!("{}, +{rest} more", head.join(", "))
    }
}

/// Format a finite constraint bound or constant value concisely without trailing fractional zeros.
#[must_use]
pub fn format_constraint_number(value: f64) -> String {
    if !value.is_finite() {
        return format!("{value}");
    }
    if value == 0.0 {
        return String::from("0");
    }
    let abs = value.abs();
    if !(1e-4..1e6).contains(&abs) {
        let raw = format!("{value:.6e}");
        if let Some((mantissa, exp)) = raw.split_once('e') {
            let trimmed_m = mantissa.trim_end_matches('0').trim_end_matches('.');
            format!("{trimmed_m}e{exp}")
        } else {
            raw
        }
    } else {
        let raw = format!("{value:.6}");
        let trimmed = raw.trim_end_matches('0').trim_end_matches('.');
        if trimmed == "-0" || trimmed.is_empty() { String::from("0") } else { trimmed.to_owned() }
    }
}

fn default_rule_for_param(defaults: &[ParameterRule], name: &str) -> ParameterRule {
    defaults.iter().find(|r| r.name == name).cloned().unwrap_or_else(|| ParameterRule {
        name: name.to_owned(),
        scope: ParameterScope::Local,
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    })
}

fn bounds_equal(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.to_bits() == y.to_bits() || (x == 0.0 && y == 0.0),
        _ => false,
    }
}

const fn relational_op_symbol(op: RelationalConstraintOp) -> &'static str {
    match op {
        RelationalConstraintOp::GreaterThan => ">",
        RelationalConstraintOp::GreaterOrEqual => ">=",
        RelationalConstraintOp::LessThan => "<",
        RelationalConstraintOp::LessOrEqual => "<=",
    }
}

/// Collect all active non-default parameter and relational constraints configured on `nl_spec`.
///
/// Model-defined default rules (such as Schild `pA2` `SharedGlobal` or `ColumnTitleConstant`) are
/// treated as defaults rather than user-configured overrides. Initial-value overrides
/// (`ParameterRule::initial_override`) are excluded because they belong to the `Initial Values` tab.
#[must_use]
pub fn summarize_active_constraints(nl_spec: &NonlinearFitSpec) -> ActiveConstraintSummary {
    if nl_spec.parameter_rules.is_empty() && nl_spec.relational_constraints.is_empty() {
        return ActiveConstraintSummary::default();
    }
    let default_rules = if nl_spec.custom_dsl.is_none() && !nl_spec.parameter_rules.is_empty() {
        get_builtin_model(&nl_spec.equation_id).map(|m| m.default_parameter_rules(&[])).unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut clauses = Vec::new();

    for rule in &nl_spec.parameter_rules {
        let def = default_rule_for_param(&default_rules, &rule.name);
        if rule.scope != def.scope {
            let clause = match &rule.scope {
                ParameterScope::Local => format!("{} free", rule.name),
                ParameterScope::SharedGlobal => format!("{} shared", rule.name),
                ParameterScope::Constant(v) => format!("{} = {}", rule.name, format_constraint_number(*v)),
                ParameterScope::HookedConstant(_) => format!("{} linked", rule.name),
                ParameterScope::PerDatasetConstant(_) => format!("{} fixed per dataset", rule.name),
                ParameterScope::ColumnTitleConstant => format!("{} = column title", rule.name),
            };
            clauses.push(clause);
        }
        if !bounds_equal(rule.lower_bound, def.lower_bound)
            && let Some(lo) = rule.lower_bound
        {
            clauses.push(format!("{} >= {}", rule.name, format_constraint_number(lo)));
        }
        if !bounds_equal(rule.upper_bound, def.upper_bound)
            && let Some(hi) = rule.upper_bound
        {
            clauses.push(format!("{} <= {}", rule.name, format_constraint_number(hi)));
        }
    }

    for rc in &nl_spec.relational_constraints {
        let sym = relational_op_symbol(rc.op);
        if rc.margin.is_finite() && rc.margin > 0.0 {
            clauses.push(format!("{} {sym} {} + {}", rc.lhs_param, rc.rhs_param, format_constraint_number(rc.margin)));
        } else {
            clauses.push(format!("{} {sym} {}", rc.lhs_param, rc.rhs_param));
        }
    }

    ActiveConstraintSummary { count: clauses.len(), clauses }
}

/// Fitted parameter that converged onto an active box or relational constraint bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BoundaryHitEntry {
    /// Row label matching `nonlinear_parameters` (e.g. `"Bottom"` or `"Bottom [A]"`).
    pub(super) display_label: String,
    /// Whether the lower bound was reached.
    pub(super) hit_lower: bool,
    /// Whether the upper bound was reached.
    pub(super) hit_upper: bool,
}

impl BoundaryHitEntry {
    pub(super) const fn bound_kind_phrase(&self) -> &'static str {
        match (self.hit_lower, self.hit_upper) {
            (true, true) => "lower and upper bounds",
            (true, false) => "lower bound",
            (false, true) => "upper bound",
            (false, false) => "bound",
        }
    }
}

/// Collect every fitted parameter in `fit` that converged onto a lower or upper constraint bound.
pub(super) fn collect_boundary_hits(fit: &NonlinearFitResult) -> Vec<BoundaryHitEntry> {
    let ds_names = tabs::dataset_display_names(fit);
    let mut hits = Vec::new();
    for p in &fit.parameters {
        let hit_lower = p.notes.contains(&ParameterNote::HitLowerBound);
        let hit_upper = p.notes.contains(&ParameterNote::HitUpperBound);
        if hit_lower || hit_upper {
            hits.push(BoundaryHitEntry {
                display_label: tabs::parameter_display_label(fit, &ds_names, &p.name, p.dataset_index),
                hit_lower,
                hit_upper,
            });
        }
    }
    hits
}

pub(super) fn derived_scalar_ci_cell(d: &curvebook_fit_models::types::DerivedScalar, ci_unavail: bool) -> ResultCell {
    if ci_unavail {
        return ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable);
    }
    let lo = if d.ci_lower_open { CiBound::Open } else { d.ci_lower.filter(|v| v.is_finite()).map_or(CiBound::Unavailable, CiBound::Finite) };
    let hi = if d.ci_upper_open { CiBound::Open } else { d.ci_upper.filter(|v| v.is_finite()).map_or(CiBound::Unavailable, CiBound::Finite) };
    if matches!((lo, hi), (CiBound::Finite(l), CiBound::Finite(u)) if l >= u) {
        ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable)
    } else {
        ci_bounds_cell(lo, hi)
    }
}

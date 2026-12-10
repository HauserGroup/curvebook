//! `CompiledDslModel`: compilation entry point and its `ParametricModel` implementation.
//!
//! References:
//! - Dormand, J. R. & Prince, P. J. (1980). A family of embedded Runge–Kutta formulae. *Journal of Computational and Applied Mathematics* 6(1), 19–26.
//! - Brent, R. P. (1973). *Algorithms for Minimization without Derivatives*. Prentice-Hall.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::Ordering;

use curvebook_doc::{ParameterRule, RelationalConstraint};
use curvebook_math::roots::{RootOptions, brent_root};

use crate::dsl::ast::{CompiledInitRule, CompiledOdeInit, CompiledProgram, DatasetFilter, DslCompileWarning, DslEquationKind, Expr, OpCode};
use crate::dsl::compile::compile_program_from_indices;
use crate::dsl::implicit::{consume_implicit_fit_vm_ops, implicit_fit_budget_exceeded, implicit_newton_fallback, implicit_probes_and_scale};
use crate::dsl::limits::{
    MAX_DSL_PARAMETERS, MAX_DSL_SOURCE_BYTES, MAX_IMPLICIT_VM_OPS_PER_EVAL, MAX_ODE_STEPS, MAX_ODE_VM_OPS_PER_EVAL, MAX_TOTAL_DATASET_INDICES,
    MAX_TOTAL_OPCODES, MAX_VM_STEPS,
};
use crate::dsl::ode::{
    NEXT_ODE_MODEL_ID, OdeRhsSource, Rk45Outcome, consume_ode_fit_rk_step, consume_ode_fit_vm_ops, eval_ode_on_side, lookup_cached_ode_point,
    ode_fit_budget_exceeded, ode_fit_remaining_budget, store_cached_ode_trajectory, take_cached_ode_trajectory,
};
use crate::dsl::statements::{
    DslSection, EqItem, ParsedConstraints, ParsedStatement, ResolvedEquationBody, byte_offset_in_line, collect_free_idents, compile_initial_rules,
    compile_transforms, compute_dataset_stats, is_builtin_constant_or_var, join_continued_lines, parse_constraints_section, parse_dataset_prefix,
    parse_section_header, parse_statement, parse_statement_with_locs, resolve_equation_branches, strip_comment,
};
use crate::dsl::vm::{
    CurveTransformHost, VmInput, consume_explicit_fit_vm_ops, eval_bytecode_counted, eval_bytecode_with_budget, eval_bytecode_with_curve_host,
    eval_bytecode_with_locals, explicit_fit_budget_exceeded, explicit_fit_remaining_budget,
};
use crate::error::FitError;
use crate::library::ParametricModel;
use crate::types::{DataPoint, DerivedScalar, EquationCategory};

/// Compiled custom equation implementing [`ParametricModel`] safely inside a bounded VM.
#[derive(Debug, Clone)]
pub struct CompiledDslModel {
    pub(in crate::dsl) id: String,
    pub(in crate::dsl) model_id: u64,
    pub(in crate::dsl) name: String,
    pub(in crate::dsl) kind: DslEquationKind,
    pub(in crate::dsl) param_names: Vec<String>,
    pub(in crate::dsl) programs: Vec<(DatasetFilter, CompiledProgram)>,
    pub(in crate::dsl) program_by_ds: HashMap<usize, usize>,
    pub(in crate::dsl) default_program_idx: Option<usize>,
    pub(in crate::dsl) ode_inits: Vec<(DatasetFilter, CompiledOdeInit)>,
    pub(in crate::dsl) ode_init_by_ds: HashMap<usize, usize>,
    pub(in crate::dsl) default_ode_init_idx: Option<usize>,
    pub(in crate::dsl) initial_hints: HashMap<String, f64>,
    pub(in crate::dsl) initial_rules: Vec<CompiledInitRule>,
    pub(in crate::dsl) init_local_count: usize,
    pub(in crate::dsl) column_title_values: Vec<f64>,
    pub(in crate::dsl) transforms: Vec<(String, usize, CompiledProgram)>,
    pub(in crate::dsl) transform_local_count: usize,
    pub(in crate::dsl) constraint_rules: Vec<ParameterRule>,
    pub(in crate::dsl) constraint_relations: Vec<RelationalConstraint>,
    pub(in crate::dsl) mandatory_constants: Vec<String>,
    pub(in crate::dsl) warnings: Vec<DslCompileWarning>,
}

impl CompiledDslModel {
    /// Compile a user equation string (explicit `Y=...`, conditional `IF`, `<A>` dataset lines,
    /// implicit `LHS=RHS`, or 1st-order ODE `dY/dX=...` / `D(Y, X)=...`).
    ///
    /// # Operator Precedence (highest to lowest)
    /// 1. Parentheses `( ... )`, literals, variables, and function calls `f(...)`
    /// 2. Exponentiation `^` (right-associative; binds tighter than prefix unary `+`/`-`/`!`,
    ///    so `-X^2` parses as `-(X^2)` and `-2^2 == -4`, while prefix unary operators are
    ///    permitted in the right-hand exponent as in `X^-2` = `X^(-2)`)
    /// 3. Prefix unary `+`, `-`, `!`
    /// 4. Multiplicative `*`, `/`, `%` (left-associative)
    /// 5. Additive `+`, `-` (left-associative)
    /// 6. Relational/equality `==`, `=`, `!=`, `<`, `<=`, `>`, `>=`
    /// 7. Logical `&&` (`AND`), then `||` (`OR`)
    pub fn compile(id: impl Into<String>, source: &str) -> Result<Self, FitError> {
        if source.len() > MAX_DSL_SOURCE_BYTES {
            return Err(FitError::DslCompileError {
                message: format!("Custom equation exceeds maximum source length ({MAX_DSL_SOURCE_BYTES} bytes)"),
                line: 1,
                column: 1,
            });
        }
        let id = id.into();
        let mut section = DslSection::Equation;
        let mut parsed_lines: Vec<(usize, DatasetFilter, ParsedStatement)> = Vec::new();
        let mut raw_init_lines: Vec<(usize, DatasetFilter, String, Expr)> = Vec::new();
        let mut raw_transform_lines: Vec<(usize, String, Expr)> = Vec::new();
        let mut raw_constraint_lines: Vec<(usize, String)> = Vec::new();
        let mut initial_hints = HashMap::new();
        let mut ident_locs: HashMap<String, (usize, usize)> = HashMap::new();
        let mut total_dataset_indices = 0_usize;

        let logical_lines = join_continued_lines(source)?;
        for (line_no, raw_line) in &logical_lines {
            let line_no = *line_no;
            let trimmed = strip_comment(raw_line, line_no, &mut initial_hints)?;
            if trimmed.is_empty() {
                continue;
            }
            if let Some(next_section) = parse_section_header(trimmed, line_no)? {
                section = next_section;
                continue;
            }
            if section == DslSection::Constraints {
                if trimmed.starts_with('<') {
                    return Err(FitError::DslCompileError {
                        message: "Dataset selectors are not supported in [Constraints]".to_owned(),
                        line: line_no,
                        column: 1,
                    });
                }
                raw_constraint_lines.push((line_no, trimmed.to_owned()));
                continue;
            }
            let (filter, rest) = parse_dataset_prefix(trimmed, line_no)?;
            let filter_len = match &filter {
                DatasetFilter::Any => 0,
                DatasetFilter::Include(v) | DatasetFilter::Exclude(v) => v.len(),
            };
            total_dataset_indices = total_dataset_indices.saturating_add(filter_len);
            if total_dataset_indices > MAX_TOTAL_DATASET_INDICES {
                return Err(FitError::DslCompileError {
                    message: format!("Total dataset selector indices exceed global limit ({MAX_TOTAL_DATASET_INDICES})"),
                    line: line_no,
                    column: 1,
                });
            }
            if rest.is_empty() {
                continue;
            }
            let col_offset = byte_offset_in_line(raw_line, rest);
            match section {
                DslSection::Equation => {
                    let stmt = parse_statement_with_locs(rest, line_no, col_offset, Some(&mut ident_locs))?;
                    parsed_lines.push((line_no, filter, stmt));
                }
                DslSection::InitialValues => match parse_statement(rest, line_no)? {
                    ParsedStatement::Assign { name, rhs } | ParsedStatement::OdeInitial { lhs_name: Some(name), rhs, .. } => {
                        if is_builtin_constant_or_var(&name) {
                            return Err(FitError::DslCompileError {
                                message: format!("Cannot assign initial value rule to reserved identifier `{name}`"),
                                line: line_no,
                                column: col_offset + 1,
                            });
                        }
                        raw_init_lines.push((line_no, filter, name, rhs));
                    }
                    _ => {
                        return Err(FitError::DslCompileError {
                            message: "Expected `PARAM = expr` assignment in [InitialValues]".to_owned(),
                            line: line_no,
                            column: 1,
                        });
                    }
                },
                DslSection::Transforms => {
                    if filter != DatasetFilter::Any {
                        return Err(FitError::DslCompileError {
                            message: "Dataset selectors are not supported in [Transforms]".to_owned(),
                            line: line_no,
                            column: 1,
                        });
                    }
                    match parse_statement(rest, line_no)? {
                        ParsedStatement::Assign { name, rhs } | ParsedStatement::OdeInitial { lhs_name: Some(name), rhs, .. } => {
                            if is_builtin_constant_or_var(&name) {
                                return Err(FitError::DslCompileError {
                                    message: format!("Cannot assign derived transform to reserved identifier `{name}`"),
                                    line: line_no,
                                    column: col_offset + 1,
                                });
                            }
                            raw_transform_lines.push((line_no, name, rhs));
                        }
                        _ => {
                            return Err(FitError::DslCompileError {
                                message: "Expected `SCALAR = expr` assignment in [Transforms]".to_owned(),
                                line: line_no,
                                column: 1,
                            });
                        }
                    }
                }
                DslSection::Constraints => {}
            }
        }

        if parsed_lines.is_empty() {
            return Err(FitError::DslCompileError { message: "Empty custom equation".to_owned(), line: 1, column: 1 });
        }

        let ResolvedEquationBody { kind, eq_items, body_stmts, ode_init_branches, warnings } = resolve_equation_branches(parsed_lines, &ident_locs)?;
        if body_stmts.is_empty() {
            return Err(FitError::DslCompileError { message: "No target expression (`Y = ...` or expression) found".to_owned(), line: 1, column: 1 });
        }

        // Collect all free parameter identifiers in deterministic first-appearance order.
        let mut param_order: Vec<String> = Vec::new();
        let mut seen_params: BTreeSet<String> = BTreeSet::new();

        for branch in &body_stmts {
            let mut bound_locals: BTreeSet<String> = BTreeSet::new();
            for &idx in &branch.local_indices {
                if let EqItem::Local { name: lname, rhs, .. } = &eq_items[idx] {
                    collect_free_idents(rhs, &bound_locals, &mut seen_params, &mut param_order);
                    bound_locals.insert(lname.clone());
                }
            }
            if let Some((target, _)) = eq_items[branch.target_idx].target_expr_for_kind(kind) {
                collect_free_idents(target, &bound_locals, &mut seen_params, &mut param_order);
            }
        }
        for init_branch in &ode_init_branches {
            let mut bound_locals: BTreeSet<String> = BTreeSet::new();
            for &idx in &init_branch.local_indices {
                if let EqItem::Local { name: lname, rhs: lrhs, .. } = &eq_items[idx] {
                    collect_free_idents(lrhs, &bound_locals, &mut seen_params, &mut param_order);
                    bound_locals.insert(lname.clone());
                }
            }
            if let EqItem::OdeInit { rhs, .. } = &eq_items[init_branch.init_idx] {
                collect_free_idents(rhs, &bound_locals, &mut seen_params, &mut param_order);
            }
        }
        if kind == DslEquationKind::OdeFirstOrder && ode_init_branches.is_empty() && !seen_params.contains("Y0") {
            param_order.push("Y0".to_owned());
            seen_params.insert("Y0".to_owned());
        }
        if param_order.len() > MAX_DSL_PARAMETERS {
            let (line, column) = param_order.get(MAX_DSL_PARAMETERS).and_then(|name| ident_locs.get(name).copied()).unwrap_or((1, 1));
            return Err(FitError::DslCompileError {
                message: format!(
                    "Equation defines {} free parameters, exceeding maximum supported parameter count ({MAX_DSL_PARAMETERS})",
                    param_order.len()
                ),
                line,
                column,
            });
        }

        let param_map: HashMap<String, usize> = param_order.iter().enumerate().map(|(i, p)| (p.clone(), i)).collect();
        let mut total_opcodes = 0_usize;

        let mut programs = Vec::with_capacity(body_stmts.len());
        let mut program_by_ds = HashMap::new();
        let mut default_program_idx = None;
        for branch in body_stmts {
            let Some((target, subtract_from_y)) = eq_items[branch.target_idx].target_expr_for_kind(kind) else {
                continue;
            };
            let remaining = MAX_TOTAL_OPCODES.saturating_sub(total_opcodes);
            let prog = compile_program_from_indices(&eq_items, &branch.local_indices, target, subtract_from_y, &param_map, remaining)?;
            total_opcodes = total_opcodes.saturating_add(prog.code.len());
            if total_opcodes > MAX_TOTAL_OPCODES {
                return Err(FitError::DslCompileError {
                    message: format!("Compiled equation exceeds total bytecode budget ({MAX_TOTAL_OPCODES} opcodes)"),
                    line: 1,
                    column: 1,
                });
            }
            let prog_idx = programs.len();
            match &branch.filter {
                DatasetFilter::Include(v) => {
                    for &ds in v {
                        program_by_ds.insert(ds, prog_idx);
                    }
                }
                DatasetFilter::Exclude(_) | DatasetFilter::Any => {
                    default_program_idx = Some(prog_idx);
                }
            }
            programs.push((branch.filter, prog));
        }

        let mut ode_inits = Vec::new();
        let mut ode_init_by_ds = HashMap::new();
        let mut default_ode_init_idx = None;
        if kind == DslEquationKind::OdeFirstOrder {
            if ode_init_branches.is_empty() {
                let y0_idx = *param_map.get("Y0").unwrap_or(&0);
                let prog = CompiledProgram { code: vec![OpCode::LoadParam(y0_idx), OpCode::Halt], local_count: 0 };
                total_opcodes = total_opcodes.saturating_add(prog.code.len());
                if total_opcodes > MAX_TOTAL_OPCODES {
                    return Err(FitError::DslCompileError {
                        message: format!("Compiled equation exceeds total bytecode budget ({MAX_TOTAL_OPCODES} opcodes)"),
                        line: 1,
                        column: 1,
                    });
                }
                ode_inits.push((DatasetFilter::Any, CompiledOdeInit { t0: 0.0, prog }));
                default_ode_init_idx = Some(0);
            } else {
                for init_branch in ode_init_branches {
                    let EqItem::OdeInit { rhs: init_expr, .. } = &eq_items[init_branch.init_idx] else {
                        continue;
                    };
                    let remaining = MAX_TOTAL_OPCODES.saturating_sub(total_opcodes);
                    let prog = compile_program_from_indices(&eq_items, &init_branch.local_indices, init_expr, false, &param_map, remaining)?;
                    total_opcodes = total_opcodes.saturating_add(prog.code.len());
                    if total_opcodes > MAX_TOTAL_OPCODES {
                        return Err(FitError::DslCompileError {
                            message: format!("Compiled equation exceeds total bytecode budget ({MAX_TOTAL_OPCODES} opcodes)"),
                            line: 1,
                            column: 1,
                        });
                    }
                    let init_idx = ode_inits.len();
                    match &init_branch.filter {
                        DatasetFilter::Include(v) => {
                            for &ds in v {
                                ode_init_by_ds.insert(ds, init_idx);
                            }
                        }
                        DatasetFilter::Exclude(_) | DatasetFilter::Any => {
                            default_ode_init_idx = Some(init_idx);
                        }
                    }
                    ode_inits.push((init_branch.filter, CompiledOdeInit { t0: init_branch.t0, prog }));
                }
            }
        }

        let (initial_rules, init_local_count) = compile_initial_rules(raw_init_lines, &param_order, &param_map, &mut total_opcodes)?;
        let (transforms, transform_local_count) = compile_transforms(raw_transform_lines, &param_map, &mut total_opcodes)?;
        let ParsedConstraints { parameter_rules: constraint_rules, relational_constraints: constraint_relations, mandatory_constants } =
            parse_constraints_section(&raw_constraint_lines, &param_order)?;

        Ok(Self {
            name: id.clone(),
            id,
            model_id: NEXT_ODE_MODEL_ID.fetch_add(1, Ordering::Relaxed),
            kind,
            param_names: param_order,
            programs,
            program_by_ds,
            default_program_idx,
            ode_inits,
            ode_init_by_ds,
            default_ode_init_idx,
            initial_hints,
            initial_rules,
            init_local_count,
            column_title_values: Vec::new(),
            transforms,
            transform_local_count,
            constraint_rules,
            constraint_relations,
            mandatory_constants,
            warnings,
        })
    }

    /// Attach numeric dataset column-title values used by `MeanColumnTitle` and
    /// `LogMeanColumnTitle` inside `[InitialValues]` rules.
    #[must_use]
    pub fn with_column_title_values(mut self, values: impl Into<Vec<f64>>) -> Self {
        self.column_title_values = values.into();
        self
    }

    /// Update numeric dataset column-title values used by `MeanColumnTitle` and
    /// `LogMeanColumnTitle` inside `[InitialValues]` rules.
    pub fn set_column_title_values(&mut self, values: impl Into<Vec<f64>>) {
        self.column_title_values = values.into();
    }

    /// Evaluate compiled `[InitialValues]` rules against `points` and optional numeric
    /// `column_titles` (used by `MeanColumnTitle` and `LogMeanColumnTitle`).
    #[must_use]
    pub fn initial_guess_with_column_titles(&self, points: &[DataPoint], column_titles: &[f64]) -> Vec<f64> {
        let finite_ys: Vec<f64> = points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite()).map(|p| p.y).collect();
        let mean_y = if finite_ys.is_empty() {
            1.0
        } else {
            let n = finite_ys.len() as f64;
            let avg = finite_ys.iter().map(|&y| y / n).sum::<f64>();
            if avg.is_finite() { avg } else { 1.0 }
        };
        let mut guesses: Vec<f64> = self
            .param_names
            .iter()
            .map(|p| {
                if let Some(&v) = self.initial_hints.get(p) {
                    return v;
                }
                if p.eq_ignore_ascii_case("Y0") || p.eq_ignore_ascii_case("Top") { mean_y.max(0.1) } else { 1.0 }
            })
            .collect();
        if self.initial_rules.is_empty() {
            return guesses;
        }
        let stats = compute_dataset_stats(points, column_titles);
        let same_ds = points.first().map(|p0| p0.data_set_index).filter(|&first| points.iter().all(|p| p.data_set_index == first));
        let eval_ds = same_ds.unwrap_or(0);
        let mut locals = vec![None; self.init_local_count];
        if let Some(ds) = same_ds {
            // Evaluate matching rules in textual order so scoped shadowing is visible to later
            // rules, while preventing a later unscoped `Any` rule from overwriting an earlier
            // dataset-specific rule on the same slot/parameter (specific-overrides-unscoped).
            let mut specific_written = vec![false; self.init_local_count];
            for rule in &self.initial_rules {
                if !rule.filter.matches(ds) {
                    continue;
                }
                let is_specific = rule.filter != DatasetFilter::Any;
                if let Some(val) = eval_bytecode_with_locals(&rule.prog, &[0.0], f64::NAN, &stats, eval_ds, &mut locals)
                    && val.is_finite()
                {
                    let blocked = !is_specific && rule.slot < specific_written.len() && specific_written[rule.slot];
                    if !blocked {
                        if rule.slot < locals.len() {
                            locals[rule.slot] = Some(val);
                            if is_specific {
                                specific_written[rule.slot] = true;
                            }
                        }
                        if let Some(p_idx) = rule.param_idx {
                            guesses[p_idx] = val;
                        }
                    }
                }
            }
            return guesses;
        }
        let mut applied = vec![false; guesses.len()];
        for pass in 0..2 {
            for rule in &self.initial_rules {
                let matches = if pass == 0 { rule.filter == DatasetFilter::Any } else { rule.filter != DatasetFilter::Any && rule.filter.matches(0) };
                if !matches {
                    continue;
                }
                if let Some(val) = eval_bytecode_with_locals(&rule.prog, &[0.0], f64::NAN, &stats, eval_ds, &mut locals)
                    && val.is_finite()
                {
                    if rule.slot < locals.len() {
                        locals[rule.slot] = Some(val);
                    }
                    if let Some(p_idx) = rule.param_idx
                        && !(pass == 1 && applied[p_idx])
                    {
                        guesses[p_idx] = val;
                        applied[p_idx] = true;
                    }
                }
            }
        }
        guesses
    }

    /// Return the structural form (`Explicit`, `Implicit`, or `OdeFirstOrder`) of this compiled equation.
    #[must_use]
    pub fn kind(&self) -> DslEquationKind {
        self.kind
    }

    /// Return non-fatal compile warnings (such as reserved identifier usage) emitted during compilation.
    #[must_use]
    pub fn warnings(&self) -> &[DslCompileWarning] {
        &self.warnings
    }

    pub(in crate::dsl) fn select_program(&self, ds_idx: usize) -> Option<&CompiledProgram> {
        let idx = self.program_by_ds.get(&ds_idx).copied().or(self.default_program_idx)?;
        self.programs.get(idx).filter(|(f, _)| f.matches(ds_idx)).map(|(_, p)| p)
    }

    pub(in crate::dsl) fn select_ode_init(&self, ds_idx: usize) -> Option<&CompiledOdeInit> {
        let idx = self.ode_init_by_ds.get(&ds_idx).copied().or(self.default_ode_init_idx)?;
        self.ode_inits.get(idx).filter(|(f, _)| f.matches(ds_idx)).map(|(_, init)| init)
    }

    /// Solve the implicit equation `F(x, y; theta) = 0` for `y`: test `y = 0`, scan positive and
    /// negative half-lines outward across a multi-decade, scale-augmented probe grid to bracket a
    /// sign change, refine with Brent (1973) at scale-matched tolerances (`abs_tol` scaled to the
    /// bracket, `rel_tol = 1e-13`, with a tight `[0, root]` re-bracket near zero), and validate the
    /// root against poles/discontinuities via `verify_implicit_root` (`|F(root)| <= max(1e-2 *
    /// local_var, 1e-3 * end_min, 1e-12 * end_max)`). If no sign change is bracketed, fall back to
    /// damped Newton iteration (`implicit_newton_fallback`) from the lowest-`|F|` probes using
    /// scale-invariant residual and step tolerances (`|F| <= 1e-12 * ref_f` mid-loop or `<= 1e-11 *
    /// ref_f` on exit). Only one verified root is returned (the first found), so equations with
    /// several real roots in `y` may select a branch that depends on the probe order.
    pub(in crate::dsl) fn eval_implicit(&self, x: &[f64], params: &[f64], ds_idx: usize) -> Option<f64> {
        self.eval_implicit_budgeted(x, params, ds_idx, MAX_IMPLICIT_VM_OPS_PER_EVAL).0
    }

    pub(in crate::dsl) fn eval_implicit_budgeted(&self, x: &[f64], params: &[f64], ds_idx: usize, max_steps: usize) -> (Option<f64>, usize) {
        if max_steps == 0 || implicit_fit_budget_exceeded().is_some() {
            return (None, 1);
        }
        let Some(prog) = self.select_program(ds_idx) else {
            return (None, 1);
        };
        let effective_max = max_steps.min(MAX_IMPLICIT_VM_OPS_PER_EVAL);
        let used = std::cell::Cell::new(0_usize);
        let exhausted = std::cell::Cell::new(false);
        let buffers = std::cell::RefCell::new((vec![None; prog.local_count], Vec::<f64>::with_capacity(32)));
        let f = |y: f64| -> f64 {
            if exhausted.get() {
                return f64::NAN;
            }
            let cur_used = used.get();
            if cur_used >= effective_max {
                exhausted.set(true);
                return f64::NAN;
            }
            let rem = effective_max.saturating_sub(cur_used);
            let (val_opt, ops) = {
                let mut bufs = buffers.borrow_mut();
                let (locals, stack) = &mut *bufs;
                locals.fill(None);
                stack.clear();
                eval_bytecode_with_budget(prog, &VmInput { x, y, params, ds_idx }, locals, stack, rem)
            };
            let step_cost = ops.max(1);
            let next_used = cur_used.saturating_add(step_cost);
            used.set(next_used);
            if !consume_implicit_fit_vm_ops(step_cost) || next_used > effective_max {
                exhausted.set(true);
                return f64::NAN;
            }
            val_opt.unwrap_or(f64::NAN)
        };
        let verify_implicit_root = |root: f64, lo: f64, hi: f64, abs_tol: f64| -> bool {
            if !root.is_finite() || exhausted.get() {
                return false;
            }
            let f_root = f(root);
            if exhausted.get() || !f_root.is_finite() {
                return false;
            }
            if f_root == 0.0 {
                return true;
            }
            let f_lo = f(lo);
            let f_hi = f(hi);
            if exhausted.get() || !f_lo.is_finite() || !f_hi.is_finite() {
                return false;
            }
            let end_min = f_lo.abs().min(f_hi.abs());
            let end_max = f_lo.abs().max(f_hi.abs());
            if end_min > 0.0 && f_root.abs() >= end_min && f_root.abs() > 1e-12 * end_max {
                return false;
            }
            let delta = (root.abs() * 1e-7).max(abs_tol * 16.0).max(f64::MIN_POSITIVE * 1e8);
            let f_p = f(root + delta);
            let f_m = f(root - delta);
            if exhausted.get() {
                return false;
            }
            let local_var = match (f_p.is_finite(), f_m.is_finite()) {
                (true, true) => {
                    if f_root.abs() > 2.0 * f_p.abs().max(f_m.abs()) {
                        return false;
                    }
                    (f_p - f_m).abs()
                }
                (true, false) => {
                    if f_root.abs() > 2.0 * f_p.abs() {
                        return false;
                    }
                    (f_p - f_root).abs()
                }
                (false, true) => {
                    if f_root.abs() > 2.0 * f_m.abs() {
                        return false;
                    }
                    (f_root - f_m).abs()
                }
                (false, false) => return false,
            };
            let allowed = (1e-2 * local_var).max(1e-3 * end_min).max(1e-12 * end_max);
            f_root.abs() <= allowed
        };
        let brent_scaled = |lo: f64, hi: f64| -> Option<f64> {
            if exhausted.get() {
                return None;
            }
            let bracket_scale = lo.abs().max(hi.abs());
            let abs_tol = if bracket_scale > 0.0 { (bracket_scale * 1e-14).max(f64::MIN_POSITIVE * 1e6) } else { 1e-300 };
            let root = brent_root(&f, lo, hi, RootOptions { abs_tol, rel_tol: 1e-13, max_iters: 120 }).ok()?;
            if exhausted.get() || !root.is_finite() {
                return None;
            }
            if root != 0.0 && lo <= 0.0 && hi >= 0.0 && root.abs() < 1e-3 * bracket_scale {
                let (tight_lo, tight_hi) = if root > 0.0 { (0.0, (2.0 * root).min(hi)) } else { ((2.0 * root).max(lo), 0.0) };
                let f_tlo = f(tight_lo);
                let f_thi = f(tight_hi);
                if exhausted.get() {
                    return None;
                }
                if f_tlo.is_finite() && f_thi.is_finite() && (f_tlo == 0.0 || f_thi == 0.0 || (f_tlo > 0.0) != (f_thi > 0.0)) {
                    let tight_tol = (root.abs() * 1e-14).max(f64::MIN_POSITIVE * 1e6);
                    if let Ok(refined) = brent_root(&f, tight_lo, tight_hi, RootOptions { abs_tol: tight_tol, rel_tol: 1e-13, max_iters: 120 })
                        && verify_implicit_root(refined, tight_lo, tight_hi, tight_tol)
                    {
                        return Some(refined);
                    }
                    if exhausted.get() {
                        return None;
                    }
                }
            }
            verify_implicit_root(root, lo, hi, abs_tol).then_some(root)
        };

        let exhausted_cost = || used.get().max(max_steps.saturating_add(1));

        let f0 = f(0.0);
        if exhausted.get() {
            return (None, exhausted_cost());
        }
        if f0 == 0.0 {
            return (Some(0.0), used.get().max(1));
        }

        let (pos_probes, anchor_scale) = implicit_probes_and_scale(x, params);
        let mut best_starts: Vec<(f64, f64)> = Vec::new();
        let mut push_finite = |g: f64, val: f64| {
            if best_starts.len() < 3 {
                best_starts.push((g, val));
            } else if let Some((worst_idx, &(_, worst_val))) = best_starts.iter().enumerate().max_by(|a, b| a.1.1.abs().total_cmp(&b.1.1.abs()))
                && val.abs() < worst_val.abs()
            {
                best_starts[worst_idx] = (g, val);
            }
        };
        if f0.is_finite() {
            push_finite(0.0, f0);
        }

        // Scan positive then negative half-lines outward from 0 so tight scale-matched brackets
        // are tested before large magnitudes and positive physical roots are found first.
        for sign in [1.0_f64, -1.0_f64] {
            let mut prev_y: Option<f64> = if f0.is_finite() { Some(0.0) } else { None };
            let mut prev_val = f0;
            for &m in &pos_probes {
                if exhausted.get() {
                    return (None, exhausted_cost());
                }
                let g = sign * m;
                let val = f(g);
                if exhausted.get() {
                    return (None, exhausted_cost());
                }
                if val.is_finite() {
                    if val == 0.0 {
                        return (Some(g), used.get().max(1));
                    }
                    push_finite(g, val);
                    if let Some(py) = prev_y
                        && (prev_val > 0.0) != (val > 0.0)
                    {
                        if let Some(root) = brent_scaled(py.min(g), py.max(g)) {
                            return (Some(root), used.get().max(1));
                        }
                        if exhausted.get() {
                            return (None, exhausted_cost());
                        }
                    }
                    prev_y = Some(g);
                    prev_val = val;
                }
            }
        }

        if exhausted.get() {
            return (None, exhausted_cost());
        }
        best_starts.sort_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
        let root = implicit_newton_fallback(&f, &brent_scaled, &best_starts, anchor_scale);
        if exhausted.get() {
            return (None, exhausted_cost());
        }
        (root, used.get().max(1))
    }

    /// Integrate ODE `dy/dt = f(t, y; theta)` from `t0` to target `t_end` using adaptive Dormand–Prince RK45
    /// with scale-invariant tolerances, VM-operation budget accounting, and order-independent frontier caching.
    pub(in crate::dsl) fn eval_ode_single(&self, t_end: f64, x_tail: &[f64], params: &[f64], ds_idx: usize) -> Option<f64> {
        self.eval_ode_single_budgeted(t_end, x_tail, params, ds_idx, MAX_ODE_VM_OPS_PER_EVAL).0
    }

    /// Integrate ODE `dy/dt = f(t, y; theta)` from `t0` to `t_end` while capping both VM ops and
    /// adaptive RK45 step counts by `max_steps` (and any active parent `OdeFitBudget`), returning
    /// `(value, work_charged)` where `work_charged` is `(vm_ops_used + rk_steps_used).max(1)`
    /// (`1` on a trajectory cache hit; `max_steps.saturating_add(1)` on budget exhaustion).
    pub(in crate::dsl) fn eval_ode_single_budgeted(
        &self,
        t_end: f64,
        x_tail: &[f64],
        params: &[f64],
        ds_idx: usize,
        max_steps: usize,
    ) -> (Option<f64>, usize) {
        if max_steps == 0 || ode_fit_budget_exceeded().is_some() {
            return (None, max_steps.saturating_add(1));
        }
        let Some(prog) = self.select_program(ds_idx) else {
            return (None, 1);
        };
        let Some(init) = self.select_ode_init(ds_idx) else {
            return (None, 1);
        };
        let t0 = init.t0;
        if !t0.is_finite() || !t_end.is_finite() {
            return (None, 1);
        }

        let dir = if t_end >= t0 { 1.0 } else { -1.0 };
        let target_dist = (t_end - t0) * dir;
        if !target_dist.is_finite() {
            return (None, 1);
        }
        let tol_dist = 4.0 * f64::EPSILON * t_end.abs().max(t0.abs());
        if target_dist > tol_dist
            && let Some(cached) = lookup_cached_ode_point(self.model_id, ds_idx, t0, dir, t_end, params, x_tail)
        {
            return (Some(cached), 1);
        }

        let local_vm_cap = max_steps.min(MAX_ODE_VM_OPS_PER_EVAL);
        let local_rk_cap = max_steps.min(MAX_ODE_STEPS);
        // Allow `+1` over an active parent's remaining step budget so the overflowing step still
        // invokes `consume_ode_fit_rk_step` and latches `exceeded = true` on the parent scope.
        let rk_step_cap = match ode_fit_remaining_budget() {
            Some((rem_steps, _)) => local_rk_cap.min(rem_steps.saturating_add(1)),
            None => local_rk_cap,
        };
        let mut budget = OdeEvalBudget { remaining_ops: local_vm_cap, used_ops: 0, used_rk_steps: 0, exceeded: false, stack: Vec::with_capacity(32) };
        let mut xv = Vec::with_capacity(1 + x_tail.len());
        xv.push(t0);
        xv.extend_from_slice(x_tail);
        let mut init_locals = vec![None; init.prog.local_count];
        let Some(y0) = budget.eval(&init.prog, &xv, 0.0, params, ds_idx, &mut init_locals) else {
            let cost = if budget.is_exceeded() { max_steps.saturating_add(1) } else { budget.total_work().max(1) };
            return (None, cost);
        };
        if !y0.is_finite() {
            return (None, budget.total_work().max(1));
        }

        if target_dist <= tol_dist {
            return (Some(y0), budget.total_work().max(1));
        }

        let mut traj = take_cached_ode_trajectory(self.model_id, ds_idx, t0, y0, params, x_tail);
        let side = if dir > 0.0 { &mut traj.pos } else { &mut traj.neg };

        if let Some(cached) = side.lookup_point(t_end.to_bits()) {
            store_cached_ode_trajectory(traj);
            return (Some(cached), 1);
        }
        if side.failed_beyond_dist.is_some_and(|fail_d| target_dist > fail_d) {
            store_cached_ode_trajectory(traj);
            return (None, budget.total_work().max(1));
        }

        let mut rhs_locals = vec![None; prog.local_count];
        let mut rhs_src = VmOdeRhs { prog, xv: &mut xv, params, ds_idx, rhs_locals: &mut rhs_locals, budget: &mut budget };
        let outcome = eval_ode_on_side(side, t0, t_end, dir, target_dist, rk_step_cap, &mut rhs_src);
        store_cached_ode_trajectory(traj);
        let work = budget.total_work();
        match outcome {
            Rk45Outcome::Reached { y } if !budget.is_exceeded() && work <= max_steps => (Some(y), work.max(1)),
            Rk45Outcome::BudgetExceeded => (None, max_steps.saturating_add(1)),
            Rk45Outcome::Reached { .. } | Rk45Outcome::IntrinsicFailed => {
                if budget.is_exceeded() || work > max_steps {
                    (None, max_steps.saturating_add(1))
                } else {
                    (None, work.max(1))
                }
            }
        }
    }

    /// Evaluate `f(x; params)` for dataset `ds_idx` while metering actual VM/ODE step work against
    /// `max_steps` so nested `[Transforms]` `Y[expr]` / `X[expr]` calls cannot amplify CPU cost.
    fn eval_with_step_budget(&self, x: &[f64], params: &[f64], ds_idx: usize, max_steps: usize) -> (Option<f64>, usize) {
        if max_steps == 0 {
            return (None, 1);
        }
        match self.kind {
            DslEquationKind::Explicit => {
                if explicit_fit_budget_exceeded().is_some() {
                    return (None, max_steps.saturating_add(1));
                }
                let Some(prog) = self.select_program(ds_idx) else {
                    return (None, 1);
                };
                let step_cap = max_steps.min(explicit_fit_remaining_budget().unwrap_or(max_steps));
                let mut locals = vec![None; prog.local_count];
                let mut stack = Vec::with_capacity(32);
                let (val, ops) = eval_bytecode_with_budget(prog, &VmInput { x, y: 0.0, params, ds_idx }, &mut locals, &mut stack, step_cap);
                let charged = ops.max(1);
                if !consume_explicit_fit_vm_ops(charged) {
                    return (None, max_steps.saturating_add(1));
                }
                (val, charged)
            }
            DslEquationKind::Implicit => {
                let (val, ops) = self.eval_implicit_budgeted(x, params, ds_idx, max_steps);
                let charge = if implicit_fit_budget_exceeded().is_some() { max_steps.saturating_add(1) } else { ops.max(1) };
                (val, charge)
            }
            DslEquationKind::OdeFirstOrder => {
                let Some(t) = x.first().copied() else {
                    return (None, 1);
                };
                let tail = if x.len() > 1 { &x[1..] } else { &[] };
                let (val, work) = self.eval_ode_single_budgeted(t, tail, params, ds_idx, max_steps);
                let charge = if ode_fit_budget_exceeded().is_some() { max_steps.saturating_add(1) } else { work.max(1) };
                (val, charge)
            }
        }
    }

    /// Invert `Y(x; params) = y_target` for `x` on dataset `ds_idx` via outward multi-scale bracket
    /// scanning followed by Brent's method (1973), charging every probe and Brent evaluation against
    /// `max_steps`. Used by `X[expr]` inside `[Transforms]`.
    pub(in crate::dsl) fn solve_curve_x_budgeted(&self, y_target: f64, params: &[f64], ds_idx: usize, max_steps: usize) -> (Option<f64>, usize) {
        if !y_target.is_finite() || max_steps == 0 {
            return (None, 1);
        }
        let used = std::cell::Cell::new(0_usize);
        let exhausted = std::cell::Cell::new(false);
        let g = |x: f64| -> f64 {
            if exhausted.get()
                || ode_fit_budget_exceeded().is_some()
                || implicit_fit_budget_exceeded().is_some()
                || explicit_fit_budget_exceeded().is_some()
            {
                exhausted.set(true);
                return f64::NAN;
            }
            let cur_used = used.get();
            if cur_used >= max_steps {
                exhausted.set(true);
                return f64::NAN;
            }
            let rem = max_steps.saturating_sub(cur_used);
            let (val_opt, ops) = self.eval_with_step_budget(&[x], params, ds_idx, rem);
            let next_used = cur_used.saturating_add(ops);
            used.set(next_used);
            if next_used > max_steps {
                exhausted.set(true);
                return f64::NAN;
            }
            val_opt.map_or(f64::NAN, |y| y - y_target)
        };
        let g0 = g(0.0);
        if exhausted.get() {
            return (None, used.get().max(max_steps.saturating_add(1)));
        }
        if g0 == 0.0 {
            return (Some(0.0), used.get().max(1));
        }
        let mut pos_probes: Vec<f64> = Vec::with_capacity(160);
        for k in 1..=20 {
            pos_probes.push(0.25 * (k as f64));
        }
        for k in 6..=40 {
            pos_probes.push(k as f64);
        }
        for exp in -6..=6_i32 {
            let base = 10.0_f64.powi(exp);
            for mult in [1.0, 2.0, 5.0] {
                pos_probes.push(base * mult);
            }
        }
        for &p in params {
            if p.is_finite() && p != 0.0 {
                let ap = p.abs();
                for mult in [0.25, 0.5, 1.0, 2.0, 4.0] {
                    let cand = ap * mult;
                    if cand.is_finite() && cand > 0.0 {
                        pos_probes.push(cand);
                    }
                }
            }
        }
        pos_probes.sort_by(f64::total_cmp);
        pos_probes.dedup_by(|a, b| (*a - *b).abs() <= 1e-12 * a.abs().max(b.abs()).max(1.0));

        let refine = |lo: f64, hi: f64| -> Option<f64> {
            let scale = lo.abs().max(hi.abs()).max(1.0);
            let root = brent_root(&g, lo, hi, RootOptions { abs_tol: 1e-13 * scale, rel_tol: 1e-12, max_iters: 120 }).ok()?;
            if !root.is_finite() || exhausted.get() {
                return None;
            }
            let r_val = g(root);
            let f_lo = g(lo);
            let f_hi = g(hi);
            if !r_val.is_finite() || !f_lo.is_finite() || !f_hi.is_finite() {
                return None;
            }
            let ref_mag = f_lo.abs().max(f_hi.abs()).max(y_target.abs()).max(1.0);
            (r_val.abs() <= 1e-6 * ref_mag).then_some(root)
        };

        for sign in [1.0_f64, -1.0_f64] {
            let mut prev_x: Option<f64> = g0.is_finite().then_some(0.0);
            let mut prev_g = g0;
            for &m in &pos_probes {
                if exhausted.get() {
                    return (None, used.get().max(max_steps.saturating_add(1)));
                }
                let x = sign * m;
                let gx = g(x);
                if exhausted.get() {
                    return (None, used.get().max(max_steps.saturating_add(1)));
                }
                if gx.is_finite() {
                    if gx == 0.0 {
                        return (Some(x), used.get().max(1));
                    }
                    if let Some(px) = prev_x
                        && (prev_g > 0.0) != (gx > 0.0)
                        && let Some(root) = refine(px.min(x), px.max(x))
                    {
                        return (Some(root), used.get().max(1));
                    }
                    prev_x = Some(x);
                    prev_g = gx;
                }
            }
        }
        (None, used.get().max(1))
    }
}

/// Maximum number of `X[expr]` curve inversions allowed within a single `[Transforms]` pass.
const MAX_CURVE_INVERSIONS_PER_EVAL: usize = 16;

struct DslCurveHost<'a> {
    model: &'a CompiledDslModel,
    params: &'a [f64],
    ds_idx: usize,
    inversions_used: usize,
}

impl CurveTransformHost for DslCurveHost<'_> {
    fn eval_curve_y(&mut self, x: f64, max_steps: usize) -> (Option<f64>, usize) {
        if ode_fit_budget_exceeded().is_some() || implicit_fit_budget_exceeded().is_some() || explicit_fit_budget_exceeded().is_some() {
            return (None, max_steps.saturating_add(1));
        }
        self.model.eval_with_step_budget(&[x], self.params, self.ds_idx, max_steps)
    }

    fn solve_curve_x(&mut self, y_target: f64, max_steps: usize) -> (Option<f64>, usize) {
        if ode_fit_budget_exceeded().is_some() || implicit_fit_budget_exceeded().is_some() || explicit_fit_budget_exceeded().is_some() {
            return (None, max_steps.saturating_add(1));
        }
        self.inversions_used = self.inversions_used.saturating_add(1);
        if self.inversions_used > MAX_CURVE_INVERSIONS_PER_EVAL {
            return (None, max_steps.saturating_add(1));
        }
        self.model.solve_curve_x_budgeted(y_target, self.params, self.ds_idx, max_steps)
    }
}

struct OdeEvalBudget {
    remaining_ops: usize,
    used_ops: usize,
    used_rk_steps: usize,
    exceeded: bool,
    stack: Vec<f64>,
}

impl OdeEvalBudget {
    fn is_exceeded(&self) -> bool {
        self.exceeded || ode_fit_budget_exceeded().is_some()
    }

    fn total_work(&self) -> usize {
        self.used_ops.saturating_add(self.used_rk_steps)
    }

    fn eval(&mut self, prog: &CompiledProgram, x: &[f64], y: f64, params: &[f64], ds_idx: usize, locals: &mut [Option<f64>]) -> Option<f64> {
        if self.is_exceeded() || self.remaining_ops == 0 {
            self.exceeded = true;
            return None;
        }
        self.stack.clear();
        let parent_vm_cap = ode_fit_remaining_budget().map_or(usize::MAX, |(_, rem_vm)| rem_vm);
        let max_steps = self.remaining_ops.min(MAX_VM_STEPS).min(parent_vm_cap);
        let (res, ops) = eval_bytecode_with_budget(prog, &VmInput { x, y, params, ds_idx }, locals, &mut self.stack, max_steps);
        self.used_ops = self.used_ops.saturating_add(ops);
        if ops > self.remaining_ops {
            self.remaining_ops = 0;
            self.exceeded = true;
            let _ = consume_ode_fit_vm_ops(ops);
            return None;
        }
        self.remaining_ops -= ops;
        if !consume_ode_fit_vm_ops(ops) {
            self.exceeded = true;
            return None;
        }
        res
    }
}

struct VmOdeRhs<'a> {
    prog: &'a CompiledProgram,
    xv: &'a mut [f64],
    params: &'a [f64],
    ds_idx: usize,
    rhs_locals: &'a mut [Option<f64>],
    budget: &'a mut OdeEvalBudget,
}

impl OdeRhsSource for VmOdeRhs<'_> {
    fn eval_rhs(&mut self, t: f64, y: f64) -> Option<f64> {
        self.xv[0] = t;
        self.rhs_locals.fill(None);
        self.budget.eval(self.prog, self.xv, y, self.params, self.ds_idx, self.rhs_locals)
    }
    fn budget_exceeded(&self) -> bool {
        self.budget.is_exceeded()
    }
    fn charge_fit_step(&mut self) -> bool {
        if self.budget.is_exceeded() || self.budget.remaining_ops == 0 {
            self.budget.exceeded = true;
            return false;
        }
        self.budget.used_rk_steps = self.budget.used_rk_steps.saturating_add(1);
        self.budget.remaining_ops -= 1;
        if !consume_ode_fit_rk_step() {
            self.budget.exceeded = true;
            return false;
        }
        true
    }
}

impl ParametricModel for CompiledDslModel {
    fn id(&self) -> &str {
        &self.id
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn category(&self) -> EquationCategory {
        EquationCategory::UserDefined
    }
    fn param_names(&self) -> &[String] {
        &self.param_names
    }
    fn eval(&self, x: &[f64], params: &[f64], dataset_index: usize) -> Option<f64> {
        match self.kind {
            DslEquationKind::Explicit => {
                if explicit_fit_budget_exceeded().is_some() {
                    return None;
                }
                let prog = self.select_program(dataset_index)?;
                let step_cap = MAX_VM_STEPS.min(explicit_fit_remaining_budget().unwrap_or(MAX_VM_STEPS));
                let (val, steps_used) = eval_bytecode_counted(prog, x, 0.0, params, dataset_index, step_cap);
                if !consume_explicit_fit_vm_ops(steps_used.max(1)) {
                    return None;
                }
                val
            }
            DslEquationKind::Implicit => self.eval_implicit(x, params, dataset_index),
            DslEquationKind::OdeFirstOrder => {
                let t = x.first().copied()?;
                let tail = if x.len() > 1 { &x[1..] } else { &[] };
                self.eval_ode_single(t, tail, params, dataset_index)
            }
        }
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        self.initial_guess_with_column_titles(points, &self.column_title_values)
    }

    fn initial_guess_with_column_titles(&self, points: &[DataPoint], column_titles: &[f64]) -> Vec<f64> {
        let titles = if column_titles.is_empty() { &self.column_title_values } else { column_titles };
        Self::initial_guess_with_column_titles(self, points, titles)
    }

    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        self.constraint_rules.clone()
    }

    fn default_relational_constraints(&self) -> Vec<RelationalConstraint> {
        self.constraint_relations.clone()
    }

    fn mandatory_constant_params(&self) -> &[String] {
        &self.mandatory_constants
    }

    fn uses_sheet_dataset_index(&self) -> bool {
        true
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        self.derived_transforms_for_dataset(params, 0)
    }

    fn derived_transforms_for_dataset(&self, params: &[f64], dataset_index: usize) -> Vec<DerivedScalar> {
        let mut out = Vec::with_capacity(self.transforms.len());
        let mut locals = vec![None; self.transform_local_count];
        let mut host = DslCurveHost { model: self, params, ds_idx: dataset_index, inversions_used: 0 };
        for (name, slot, prog) in &self.transforms {
            if let Some(val) = eval_bytecode_with_curve_host(prog, &[0.0], f64::NAN, params, dataset_index, &mut locals, &mut host)
                && val.is_finite()
            {
                if *slot < locals.len() {
                    locals[*slot] = Some(val);
                }
                out.push(DerivedScalar::new(name.clone(), val, None));
            } else if *slot < locals.len() {
                locals[*slot] = None;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::ode::enter_ode_fit_budget;

    #[test]
    fn ode_eval_with_step_budget_enforces_max_steps_charges_real_work_and_uses_cache_cost_one() {
        let model = CompiledDslModel::compile("ode_osc", "Y0 = A0\ndY/dX = -k * Y + amp * sin(15 * X)").expect("valid oscillatory ODE");
        // Unique parameters avoid cross-test trajectory cache hits.
        let params = [0.23_f64, 1.37_f64, 42.19_f64];

        // 1. Tight `max_steps` fails cleanly with `(None, max_steps + 1)` without poisoning cache.
        let tight = 80_usize;
        let (tight_val, tight_cost) = model.eval_with_step_budget(&[6.0], &params, 0, tight);
        assert_eq!(tight_val, None, "tight step budget must abort oscillatory ODE");
        assert_eq!(tight_cost, tight + 1, "budget exhaustion must charge max_steps + 1");

        // 2. Generous `max_steps` succeeds on the exact same trajectory (not poisoned by tight failure)
        //    and charges real `(vm_ops + rk_steps)` strictly greater than legacy flat `64`.
        let (ok_val, real_cost) = model.eval_with_step_budget(&[6.0], &params, 0, 50_000);
        assert!(ok_val.is_some_and(f64::is_finite), "generous budget must succeed after tight abort");
        assert!(real_cost > 64, "real ODE integration cost must exceed flat 64, got {real_cost}");
        assert!(real_cost <= 50_000);

        // 3. Re-evaluating the cached point charges exactly `1` without re-integrating.
        let (cached_val, cached_cost) = model.eval_with_step_budget(&[6.0], &params, 0, 50_000);
        assert_eq!(cached_val, ok_val);
        assert_eq!(cached_cost, 1, "trajectory cache hit must charge 1");

        // 4. `solve_curve_x_budgeted` enforces `max_steps` on ODE inversion and succeeds with sufficient budget.
        let decay = CompiledDslModel::compile("ode_decay_inv", "Y0 = A0\ndY/dX = -k * Y").expect("valid decay ODE");
        let d_params = [0.5_f64, 100.0_f64];
        let (inv_tight, inv_tight_cost) = decay.solve_curve_x_budgeted(50.0, &d_params, 0, 120);
        assert_eq!(inv_tight, None, "tight inversion budget must abort before converging");
        assert!(inv_tight_cost > 120, "aborted inversion must report exceeded cost: {inv_tight_cost}");

        let (inv_ok, inv_ok_cost) = decay.solve_curve_x_budgeted(50.0, &d_params, 0, 50_000);
        let root = inv_ok.expect("generous ODE inversion should find half-life");
        assert!((root - 2.0_f64.ln() / 0.5).abs() < 1e-5, "half-life root={root}");
        assert!(inv_ok_cost > 64 && inv_ok_cost <= 50_000, "unexpected inversion cost {inv_ok_cost}");

        // 5. Active parent `OdeFitBudget` caps `eval_ode_single_budgeted` and latches parent exceedance.
        let fresh_params = [0.29_f64, 1.41_f64, 37.13_f64];
        let _parent = enter_ode_fit_budget(2);
        let (parent_val, parent_cost) = model.eval_with_step_budget(&[6.0], &fresh_params, 0, 50_000);
        assert_eq!(parent_val, None);
        assert_eq!(parent_cost, 50_001);
        assert_eq!(ode_fit_budget_exceeded(), Some(2));
    }
}

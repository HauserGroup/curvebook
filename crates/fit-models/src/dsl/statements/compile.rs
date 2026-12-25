//! DSL `[Constraints]` section parsing, box-bound extraction, and relational-constraint cycle checks.
//!
//! References:
//! - Aho, A. V., Lam, M. S., Sethi, R. & Ullman, J. D. (2006). *Compilers: Principles, Techniques, and
//!   Tools*, 2nd ed. Addison-Wesley.

use std::collections::HashMap;

use curvebook_doc::{ParameterRule, ParameterScope, RelationalConstraint, RelationalConstraintOp};

use crate::dsl::compile::compile_target_resolved;
use crate::dsl::limits::MAX_TOTAL_OPCODES;
use crate::dsl::parser::{LocalResolver, parse_expr_collecting_locs};
use crate::error::FitError;

use super::filters::{is_valid_ident, split_top_level_assignment};
use super::init_stats::ensure_no_data_vars;

pub(in crate::dsl) struct ParsedConstraints {
    pub(in crate::dsl) parameter_rules: Vec<ParameterRule>,
    pub(in crate::dsl) relational_constraints: Vec<RelationalConstraint>,
    pub(in crate::dsl) mandatory_constants: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RelCmpOp {
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Default)]
struct ParamConstraintAccum {
    scope: Option<ParameterScope>,
    lower: Option<(f64, bool)>,
    upper: Option<(f64, bool)>,
    mandatory_constant: bool,
}

fn resolve_constraint_param<'a>(raw: &str, param_names: &'a [String], line_no: usize) -> Result<&'a str, FitError> {
    let trimmed = raw.trim();
    if let Some(exact) = param_names.iter().find(|p| p.as_str() == trimmed) {
        return Ok(exact.as_str());
    }
    let mut ci = param_names.iter().filter(|p| p.eq_ignore_ascii_case(trimmed));
    if let Some(first) = ci.next()
        && ci.next().is_none()
    {
        return Ok(first.as_str());
    }
    Err(FitError::DslCompileError { message: format!("Unknown parameter `{trimmed}` in [Constraints]"), line: line_no, column: 1 })
}

fn strip_ascii_prefix_preserve_case<'a>(orig: &'a str, lower: &str, prefix: &str) -> Option<&'a str> {
    if lower.starts_with(prefix) { orig.get(prefix.len()..) } else { None }
}

const MAX_CONSTRAINT_LINES: usize = 256;
const MAX_CONSTRAINT_COMPILE_VM_STEPS: usize = crate::dsl::limits::MAX_VM_STEPS * 4;

fn eval_constant_constraint_number(raw: &str, line_no: usize, remaining_vm_steps: &mut usize) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(v) = s.parse::<f64>() {
        return v.is_finite().then_some(v);
    }
    if *remaining_vm_steps == 0 {
        return None;
    }
    let expr = parse_expr_collecting_locs(s, line_no, 0, None).ok()?;
    let empty_locals = HashMap::new();
    let empty_params = HashMap::new();
    let prog = compile_target_resolved(&expr, &LocalResolver::Flat(&empty_locals), &empty_params, MAX_TOTAL_OPCODES).ok()?;
    if ensure_no_data_vars(&prog, "[Constraints]", line_no).is_err() {
        return None;
    }
    let max_steps = (*remaining_vm_steps).min(crate::dsl::limits::MAX_VM_STEPS);
    let mut locals = vec![None; prog.local_count];
    let mut stack = Vec::with_capacity(32);
    let (val, used) = crate::dsl::vm::eval_bytecode_with_budget(
        &prog,
        &crate::dsl::vm::VmInput { x: &[0.0], y: f64::NAN, params: &[], ds_idx: 0 },
        &mut locals,
        &mut stack,
        max_steps,
    );
    *remaining_vm_steps = remaining_vm_steps.saturating_sub(used);
    val.filter(|v| v.is_finite())
}

fn find_top_level_cmp_ops(s: &str) -> Vec<(usize, usize, RelCmpOp)> {
    let bytes = s.as_bytes();
    let mut depth = 0_i32;
    let mut ops = Vec::new();
    let mut i = 0_usize;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'<' if depth == 0 => {
                if bytes.get(i + 1) == Some(&b'=') {
                    ops.push((i, i + 2, RelCmpOp::Le));
                    i += 2;
                    continue;
                }
                ops.push((i, i + 1, RelCmpOp::Lt));
            }
            b'>' if depth == 0 => {
                if bytes.get(i + 1) == Some(&b'=') {
                    ops.push((i, i + 2, RelCmpOp::Ge));
                    i += 2;
                    continue;
                }
                ops.push((i, i + 1, RelCmpOp::Gt));
            }
            _ => {}
        }
        i += 1;
    }
    ops
}

fn parse_param_plus_offset<'a>(raw: &str, param_names: &'a [String], line_no: usize, remaining_vm_steps: &mut usize) -> Option<(&'a str, f64)> {
    let s = raw.trim();
    if is_valid_ident(s)
        && let Ok(p) = resolve_constraint_param(s, param_names, line_no)
    {
        return Some((p, 0.0));
    }
    // Look for top-level `+` or `-` after the first character separating `<param>` and `<signed offset>`.
    let bytes = s.as_bytes();
    let mut depth = 0_i32;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'+' | b'-' if depth == 0 && i > 0 => {
                let (lhs_raw, rhs_raw) = s.split_at_checked(i)?;
                let lhs = lhs_raw.trim();
                // Keep leading `-` attached to the suffix so `- 2 - 3` evaluates to `-5` and
                // `- 2 + 5` evaluates to `+3` rather than negating the entire RHS (`FT-5`).
                let signed_rhs = if b == b'+' { rhs_raw.get(1..)?.trim() } else { rhs_raw.trim() };
                if is_valid_ident(lhs)
                    && let Ok(p) = resolve_constraint_param(lhs, param_names, line_no)
                    && let Some(val) = eval_constant_constraint_number(signed_rhs, line_no, remaining_vm_steps)
                {
                    return Some((p, val));
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_param_minus_param<'a>(raw: &str, param_names: &'a [String], line_no: usize) -> Option<(&'a str, &'a str)> {
    let s = raw.trim();
    let bytes = s.as_bytes();
    let mut depth = 0_i32;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'-' if depth == 0 && i > 0 => {
                let (lhs_raw, rhs_raw) = s.split_at_checked(i)?;
                let lhs = lhs_raw.trim();
                let rhs = rhs_raw.get(1..)?.trim();
                if is_valid_ident(lhs)
                    && is_valid_ident(rhs)
                    && let (Ok(p1), Ok(p2)) =
                        (resolve_constraint_param(lhs, param_names, line_no), resolve_constraint_param(rhs, param_names, line_no))
                {
                    return Some((p1, p2));
                }
            }
            _ => {}
        }
    }
    None
}

fn apply_lower_bound(acc: &mut ParamConstraintAccum, bound: f64, strict: bool) {
    acc.lower = Some(match acc.lower {
        Some((prev, prev_strict)) if prev > bound => (prev, prev_strict),
        Some((prev, prev_strict)) if (prev - bound).abs() == 0.0 => (bound, prev_strict || strict),
        _ => (bound, strict),
    });
}

fn apply_upper_bound(acc: &mut ParamConstraintAccum, bound: f64, strict: bool) {
    acc.upper = Some(match acc.upper {
        Some((prev, prev_strict)) if prev < bound => (prev, prev_strict),
        Some((prev, prev_strict)) if (prev - bound).abs() == 0.0 => (bound, prev_strict || strict),
        _ => (bound, strict),
    });
}

fn set_constraint_scope(acc: &mut ParamConstraintAccum, scope: ParameterScope, param: &str, line_no: usize) -> Result<(), FitError> {
    if let Some(prev) = &acc.scope
        && prev != &scope
    {
        return Err(FitError::DslCompileError {
            message: format!("Conflicting constraints on parameter `{param}` in [Constraints]"),
            line: line_no,
            column: 1,
        });
    }
    acc.scope = Some(scope);
    Ok(())
}

fn parse_prose_constraint(
    trimmed: &str,
    param_names: &[String],
    line_no: usize,
    accum: &mut HashMap<String, ParamConstraintAccum>,
    relations: &mut Vec<RelationalConstraint>,
    remaining_vm_steps: &mut usize,
) -> Result<bool, FitError> {
    let mut words = trimmed.split_whitespace();
    let Some(first) = words.next() else {
        return Ok(false);
    };
    let rest_words: Vec<&str> = words.collect();
    if rest_words.is_empty() {
        return Ok(false);
    }

    // `Share K` / `Shared K`
    if (first.eq_ignore_ascii_case("share") || first.eq_ignore_ascii_case("shared")) && rest_words.len() == 1 {
        let param = resolve_constraint_param(rest_words[0], param_names, line_no)?;
        let entry = accum.entry(param.to_owned()).or_default();
        set_constraint_scope(entry, ParameterScope::SharedGlobal, param, line_no)?;
        return Ok(true);
    }

    if !is_valid_ident(first) {
        return Ok(false);
    }
    let rest_orig = rest_words.join(" ");
    let rest_lower = rest_orig.to_ascii_lowercase();

    // `<P> shared` / `<P> shared value for all data sets` / `<P> is shared`
    if rest_lower == "shared"
        || rest_lower == "share"
        || rest_lower == "is shared"
        || rest_lower.starts_with("shared value")
        || rest_lower.starts_with("shared across")
    {
        let param = resolve_constraint_param(first, param_names, line_no)?;
        let entry = accum.entry(param.to_owned()).or_default();
        set_constraint_scope(entry, ParameterScope::SharedGlobal, param, line_no)?;
        return Ok(true);
    }

    // `<P> constant equal to ...` / `<P> must be constant`
    if rest_lower == "constant equal to" || rest_lower == "constant equal to ?" || rest_lower == "must be constant" || rest_lower == "constant" {
        let param = resolve_constraint_param(first, param_names, line_no)?;
        accum.entry(param.to_owned()).or_default().mandatory_constant = true;
        return Ok(true);
    }
    if let Some(val_str) = rest_lower.strip_prefix("constant equal to ").or_else(|| rest_lower.strip_prefix("constant = ")) {
        let param = resolve_constraint_param(first, param_names, line_no)?;
        let val_trim = val_str.trim();
        if val_trim == "?" || val_trim.is_empty() {
            accum.entry(param.to_owned()).or_default().mandatory_constant = true;
            return Ok(true);
        }
        let val = eval_constant_constraint_number(val_trim, line_no, remaining_vm_steps).ok_or_else(|| FitError::DslCompileError {
            message: format!("Invalid constant value `{val_trim}` for `{param}` in [Constraints]"),
            line: line_no,
            column: 1,
        })?;
        let entry = accum.entry(param.to_owned()).or_default();
        set_constraint_scope(entry, ParameterScope::Constant(val), param, line_no)?;
        return Ok(true);
    }

    // `<P> must be between A and B` / `<P> between A and B`
    if let Some(span_str) = rest_lower.strip_prefix("must be between ").or_else(|| rest_lower.strip_prefix("between "))
        && let Some((lo_s, hi_s)) = span_str.split_once(" and ")
    {
        let param = resolve_constraint_param(first, param_names, line_no)?;
        let lo = eval_constant_constraint_number(lo_s, line_no, remaining_vm_steps).ok_or_else(|| FitError::DslCompileError {
            message: format!("Invalid lower bound `{lo_s}` for `{param}` in [Constraints]"),
            line: line_no,
            column: 1,
        })?;
        let hi = eval_constant_constraint_number(hi_s, line_no, remaining_vm_steps).ok_or_else(|| FitError::DslCompileError {
            message: format!("Invalid upper bound `{hi_s}` for `{param}` in [Constraints]"),
            line: line_no,
            column: 1,
        })?;
        let entry = accum.entry(param.to_owned()).or_default();
        apply_lower_bound(entry, lo, false);
        apply_upper_bound(entry, hi, false);
        return Ok(true);
    }

    // `<P> must be greater than [or equal to] <val|Q>` / `<P> must be >|>=|<|<= <val|Q>` (`FT-11`).
    let prose_cmp = strip_ascii_prefix_preserve_case(&rest_orig, &rest_lower, "must be greater than or equal to ")
        .map(|rhs| (RelCmpOp::Ge, rhs))
        .or_else(|| strip_ascii_prefix_preserve_case(&rest_orig, &rest_lower, "must be greater than ").map(|rhs| (RelCmpOp::Gt, rhs)))
        .or_else(|| strip_ascii_prefix_preserve_case(&rest_orig, &rest_lower, "must be less than or equal to ").map(|rhs| (RelCmpOp::Le, rhs)))
        .or_else(|| strip_ascii_prefix_preserve_case(&rest_orig, &rest_lower, "must be less than ").map(|rhs| (RelCmpOp::Lt, rhs)))
        .or_else(|| strip_ascii_prefix_preserve_case(&rest_orig, &rest_lower, "must be >=").map(|rhs| (RelCmpOp::Ge, rhs)))
        .or_else(|| strip_ascii_prefix_preserve_case(&rest_orig, &rest_lower, "must be >").map(|rhs| (RelCmpOp::Gt, rhs)))
        .or_else(|| strip_ascii_prefix_preserve_case(&rest_orig, &rest_lower, "must be <=").map(|rhs| (RelCmpOp::Le, rhs)))
        .or_else(|| strip_ascii_prefix_preserve_case(&rest_orig, &rest_lower, "must be <").map(|rhs| (RelCmpOp::Lt, rhs)));
    if let Some((op, rhs_orig)) = prose_cmp {
        let param = resolve_constraint_param(first, param_names, line_no)?;
        let rhs_trim = rhs_orig.trim();
        if let Some(val) = eval_constant_constraint_number(rhs_trim, line_no, remaining_vm_steps) {
            let entry = accum.entry(param.to_owned()).or_default();
            match op {
                RelCmpOp::Gt => apply_lower_bound(entry, val, true),
                RelCmpOp::Ge => apply_lower_bound(entry, val, false),
                RelCmpOp::Lt => apply_upper_bound(entry, val, true),
                RelCmpOp::Le => apply_upper_bound(entry, val, false),
            }
            return Ok(true);
        }
        if let Some((rhs_param, offset)) = parse_param_plus_offset(rhs_trim, param_names, line_no, remaining_vm_steps) {
            push_relational_constraint(param, op, rhs_param, offset, line_no, relations)?;
            return Ok(true);
        }
        return Err(FitError::DslCompileError {
            message: format!("Invalid bound `{rhs_trim}` for `{param}` in [Constraints]"),
            line: line_no,
            column: 1,
        });
    }

    Ok(false)
}

fn push_relational_constraint(
    lhs_param: &str,
    op: RelCmpOp,
    rhs_param: &str,
    offset: f64,
    line_no: usize,
    relations: &mut Vec<RelationalConstraint>,
) -> Result<(), FitError> {
    if lhs_param == rhs_param {
        return Err(FitError::DslCompileError {
            message: format!("Self-referential relational constraint on `{lhs_param}` in [Constraints]"),
            line: line_no,
            column: 1,
        });
    }
    let (hi_p, lo_p, rel_op, margin) = match op {
        RelCmpOp::Gt => (lhs_param, rhs_param, RelationalConstraintOp::GreaterThan, offset),
        RelCmpOp::Ge => (lhs_param, rhs_param, RelationalConstraintOp::GreaterOrEqual, offset),
        RelCmpOp::Lt => (rhs_param, lhs_param, RelationalConstraintOp::GreaterThan, -offset),
        RelCmpOp::Le => (rhs_param, lhs_param, RelationalConstraintOp::GreaterOrEqual, -offset),
    };
    if !margin.is_finite() || margin < 0.0 {
        return Err(FitError::DslCompileError {
            message: format!("Relational constraint `{hi_p} >= {lo_p} + {margin}` requires a non-negative finite separation margin"),
            line: line_no,
            column: 1,
        });
    }
    relations.push(RelationalConstraint { lhs_param: hi_p.to_owned(), op: rel_op, rhs_param: lo_p.to_owned(), margin });
    Ok(())
}

fn check_relational_cycles(relations: &[RelationalConstraint], line_no: usize) -> Result<(), FitError> {
    if relations.is_empty() {
        return Ok(());
    }
    let mut nodes: Vec<&str> = Vec::new();
    let mut id_map: HashMap<&str, usize> = HashMap::new();
    for r in relations {
        for name in [r.lhs_param.as_str(), r.rhs_param.as_str()] {
            if !id_map.contains_key(name) {
                id_map.insert(name, nodes.len());
                nodes.push(name);
            }
        }
    }
    let n = nodes.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut indeg: Vec<usize> = vec![0; n];
    for r in relations {
        let lo = id_map[r.rhs_param.as_str()];
        let hi = id_map[r.lhs_param.as_str()];
        adj[lo].push(hi);
        indeg[hi] += 1;
    }
    let mut queue: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    let mut visited = 0_usize;
    while let Some(u) = queue.pop() {
        visited += 1;
        for &v in &adj[u] {
            indeg[v] -= 1;
            if indeg[v] == 0 {
                queue.push(v);
            }
        }
    }
    if visited != n {
        return Err(FitError::DslCompileError {
            message: "Cyclic relational constraints detected in [Constraints]".to_owned(),
            line: line_no,
            column: 1,
        });
    }
    Ok(())
}

fn nudge_strict_lower(v: f64) -> f64 {
    let eps = if v == 0.0 { 1e-300 } else { 1e-12 * v.abs() };
    let cand = v + eps;
    if cand > v && cand.is_finite() { cand } else { v.next_up() }
}

fn nudge_strict_upper(v: f64) -> f64 {
    let eps = if v == 0.0 { 1e-300 } else { 1e-12 * v.abs() };
    let cand = v - eps;
    if cand < v && cand.is_finite() { cand } else { v.next_down() }
}

fn effective_box_bounds(lower: Option<(f64, bool)>, upper: Option<(f64, bool)>) -> (Option<f64>, Option<f64>) {
    let mut lo_eff = lower.map(|(v, strict)| if strict { nudge_strict_lower(v) } else { v });
    let mut hi_eff = upper.map(|(v, strict)| if strict { nudge_strict_upper(v) } else { v });
    // If an open interval `(lo, hi)` is narrower than the strict nudge (e.g. `0 < K < 1e-305`),
    // fall back to minimal IEEE-754 inward nudges so the valid open interval stays feasible.
    if let (Some((lo_raw, lo_s)), Some((hi_raw, hi_s)), Some(l), Some(u)) = (lower, upper, lo_eff, hi_eff)
        && l > u
    {
        let nl = if lo_s { lo_raw.next_up() } else { lo_raw };
        let nu = if hi_s { hi_raw.next_down() } else { hi_raw };
        if nl <= nu {
            lo_eff = Some(nl);
            hi_eff = Some(nu);
        } else {
            let mid = 0.5 * lo_raw + 0.5 * hi_raw;
            lo_eff = Some(mid);
            hi_eff = Some(mid);
        }
    }
    (lo_eff, hi_eff)
}

pub(in crate::dsl) fn parse_constraints_section(raw_lines: &[(usize, String)], param_names: &[String]) -> Result<ParsedConstraints, FitError> {
    if raw_lines.is_empty() {
        return Ok(ParsedConstraints { parameter_rules: Vec::new(), relational_constraints: Vec::new(), mandatory_constants: Vec::new() });
    }
    if raw_lines.len() > MAX_CONSTRAINT_LINES {
        return Err(FitError::DslCompileError {
            message: format!("[Constraints] exceeds maximum allowed line count ({MAX_CONSTRAINT_LINES})"),
            line: raw_lines[MAX_CONSTRAINT_LINES].0,
            column: 1,
        });
    }
    let mut accum: HashMap<String, ParamConstraintAccum> = HashMap::new();
    let mut relations: Vec<RelationalConstraint> = Vec::new();
    let mut last_rel_line = 1_usize;
    let mut remaining_vm_steps = MAX_CONSTRAINT_COMPILE_VM_STEPS;

    for (line_no, raw) in raw_lines {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        // 1. Check prose / keyword forms (`Share K`, `K Constant equal to 1.5`, `K must be > 0`, ...).
        if parse_prose_constraint(trimmed, param_names, *line_no, &mut accum, &mut relations, &mut remaining_vm_steps)? {
            continue;
        }
        // 2. Check top-level comparison operators (`<`, `<=`, `>`, `>=`) — 1-sided or chained 2-sided.
        let cmp_ops = find_top_level_cmp_ops(trimmed);
        if cmp_ops.len() == 2 {
            let (s1, e1, op1) = cmp_ops[0];
            let (s2, e2, op2) = cmp_ops[1];
            let left_s = trimmed.get(..s1).unwrap_or("").trim();
            let mid_s = trimmed.get(e1..s2).unwrap_or("").trim();
            let right_s = trimmed.get(e2..).unwrap_or("").trim();
            let param = resolve_constraint_param(mid_s, param_names, *line_no)?;
            let left_val = eval_constant_constraint_number(left_s, *line_no, &mut remaining_vm_steps).ok_or_else(|| FitError::DslCompileError {
                message: format!("Expected numeric lower/upper bound `{left_s}` in chained constraint"),
                line: *line_no,
                column: 1,
            })?;
            let right_val = eval_constant_constraint_number(right_s, *line_no, &mut remaining_vm_steps).ok_or_else(|| FitError::DslCompileError {
                message: format!("Expected numeric lower/upper bound `{right_s}` in chained constraint"),
                line: *line_no,
                column: 1,
            })?;
            let entry = accum.entry(param.to_owned()).or_default();
            match (op1, op2) {
                (RelCmpOp::Lt | RelCmpOp::Le, RelCmpOp::Lt | RelCmpOp::Le) => {
                    apply_lower_bound(entry, left_val, op1 == RelCmpOp::Lt);
                    apply_upper_bound(entry, right_val, op2 == RelCmpOp::Lt);
                }
                (RelCmpOp::Gt | RelCmpOp::Ge, RelCmpOp::Gt | RelCmpOp::Ge) => {
                    apply_upper_bound(entry, left_val, op1 == RelCmpOp::Gt);
                    apply_lower_bound(entry, right_val, op2 == RelCmpOp::Gt);
                }
                _ => {
                    return Err(FitError::DslCompileError {
                        message: format!("Inconsistent inequality direction in `{trimmed}`"),
                        line: *line_no,
                        column: 1,
                    });
                }
            }
            continue;
        }
        if cmp_ops.len() == 1 {
            let (s1, e1, op) = cmp_ops[0];
            let lhs_s = trimmed.get(..s1).unwrap_or("").trim();
            let rhs_s = trimmed.get(e1..).unwrap_or("").trim();
            // Case A: `<P> - <Q> >= <num>` / `<P> - <Q> <= <num>`
            if let Some((p1, p2)) = parse_param_minus_param(lhs_s, param_names, *line_no)
                && let Some(val) = eval_constant_constraint_number(rhs_s, *line_no, &mut remaining_vm_steps)
            {
                last_rel_line = *line_no;
                push_relational_constraint(p1, op, p2, val, *line_no, &mut relations)?;
                continue;
            }
            // Case B: `<P> <op> <num>` or `<P> <op> <Q> [+/- num]`
            if is_valid_ident(lhs_s) {
                let param = resolve_constraint_param(lhs_s, param_names, *line_no)?;
                if let Some(val) = eval_constant_constraint_number(rhs_s, *line_no, &mut remaining_vm_steps) {
                    let entry = accum.entry(param.to_owned()).or_default();
                    match op {
                        RelCmpOp::Gt => apply_lower_bound(entry, val, true),
                        RelCmpOp::Ge => apply_lower_bound(entry, val, false),
                        RelCmpOp::Lt => apply_upper_bound(entry, val, true),
                        RelCmpOp::Le => apply_upper_bound(entry, val, false),
                    }
                    continue;
                }
                if let Some((rhs_param, offset)) = parse_param_plus_offset(rhs_s, param_names, *line_no, &mut remaining_vm_steps) {
                    last_rel_line = *line_no;
                    push_relational_constraint(param, op, rhs_param, offset, *line_no, &mut relations)?;
                    continue;
                }
                return Err(FitError::DslCompileError {
                    message: format!("Invalid right-hand side `{rhs_s}` in constraint `{trimmed}`"),
                    line: *line_no,
                    column: 1,
                });
            }
            // Case C: `<num> <op> <P>`
            if is_valid_ident(rhs_s)
                && let Some(val) = eval_constant_constraint_number(lhs_s, *line_no, &mut remaining_vm_steps)
            {
                let param = resolve_constraint_param(rhs_s, param_names, *line_no)?;
                let entry = accum.entry(param.to_owned()).or_default();
                match op {
                    RelCmpOp::Lt => apply_lower_bound(entry, val, true),
                    RelCmpOp::Le => apply_lower_bound(entry, val, false),
                    RelCmpOp::Gt => apply_upper_bound(entry, val, true),
                    RelCmpOp::Ge => apply_upper_bound(entry, val, false),
                }
                continue;
            }
            return Err(FitError::DslCompileError {
                message: format!("Unsupported inequality constraint `{trimmed}` in [Constraints]"),
                line: *line_no,
                column: 1,
            });
        }
        // 3. Top-level equality assignment: `<P> = <val | Shared | ? | CONSTANT>`
        if let Some((lhs_raw, rhs_raw)) = split_top_level_assignment(trimmed) {
            let lhs_s = lhs_raw.trim();
            let rhs_s = rhs_raw.trim();
            if !is_valid_ident(lhs_s) {
                return Err(FitError::DslCompileError {
                    message: format!("Expected parameter name on left-hand side of `{trimmed}` in [Constraints]"),
                    line: *line_no,
                    column: 1,
                });
            }
            let param = resolve_constraint_param(lhs_s, param_names, *line_no)?;
            let rhs_lower = rhs_s.to_ascii_lowercase();
            let entry = accum.entry(param.to_owned()).or_default();
            if rhs_lower == "shared" || rhs_lower == "share" {
                set_constraint_scope(entry, ParameterScope::SharedGlobal, param, *line_no)?;
            } else if rhs_s == "?" || rhs_lower == "constant" || rhs_lower == "mandatory" {
                entry.mandatory_constant = true;
            } else {
                let rhs_num_str = rhs_s
                    .strip_prefix("Constant ")
                    .or_else(|| rhs_s.strip_prefix("constant "))
                    .or_else(|| rhs_s.strip_prefix("CONSTANT "))
                    .unwrap_or(rhs_s);
                let val =
                    eval_constant_constraint_number(rhs_num_str, *line_no, &mut remaining_vm_steps).ok_or_else(|| FitError::DslCompileError {
                        message: format!("Invalid constant value `{rhs_s}` for `{param}` in [Constraints]"),
                        line: *line_no,
                        column: 1,
                    })?;
                set_constraint_scope(entry, ParameterScope::Constant(val), param, *line_no)?;
            }
            continue;
        }
        return Err(FitError::DslCompileError {
            message: format!("Invalid constraint syntax `{trimmed}` in [Constraints]"),
            line: *line_no,
            column: 1,
        });
    }

    check_relational_cycles(&relations, last_rel_line)?;

    // Build deterministic rules in parameter declaration order and validate consistency.
    let mut parameter_rules = Vec::new();
    let mut mandatory_constants = Vec::new();
    for pname in param_names {
        let Some(acc) = accum.remove(pname) else {
            continue;
        };
        if acc.mandatory_constant && acc.scope.is_some() {
            return Err(FitError::DslCompileError {
                message: format!("Conflicting mandatory-constant prompt and explicit scope on `{pname}` in [Constraints]"),
                line: 1,
                column: 1,
            });
        }
        if let (Some((lo, lo_strict)), Some((hi, hi_strict))) = (acc.lower, acc.upper)
            && (lo > hi || ((lo - hi).abs() == 0.0 && (lo_strict || hi_strict)))
        {
            return Err(FitError::DslCompileError {
                message: format!("Infeasible bounds on `{pname}` in [Constraints]: lower ({lo}) exceeds upper ({hi})"),
                line: 1,
                column: 1,
            });
        }
        if let Some(ParameterScope::Constant(val)) = acc.scope {
            if let Some((lo, lo_strict)) = acc.lower
                && (val < lo || (lo_strict && val <= lo))
            {
                return Err(FitError::DslCompileError {
                    message: format!("Constant value {val} for `{pname}` violates lower bound {lo} in [Constraints]"),
                    line: 1,
                    column: 1,
                });
            }
            if let Some((hi, hi_strict)) = acc.upper
                && (val > hi || (hi_strict && val >= hi))
            {
                return Err(FitError::DslCompileError {
                    message: format!("Constant value {val} for `{pname}` violates upper bound {hi} in [Constraints]"),
                    line: 1,
                    column: 1,
                });
            }
        }
        if acc.mandatory_constant {
            mandatory_constants.push(pname.clone());
        }
        if acc.scope.is_some() || acc.lower.is_some() || acc.upper.is_some() {
            let (lower_bound, upper_bound) =
                if matches!(acc.scope, Some(ParameterScope::Constant(_))) { (None, None) } else { effective_box_bounds(acc.lower, acc.upper) };
            parameter_rules.push(ParameterRule {
                name: pname.clone(),
                scope: acc.scope.unwrap_or(ParameterScope::Local),
                initial_override: None,
                lower_bound,
                upper_bound,
            });
        }
    }

    Ok(ParsedConstraints { parameter_rules, relational_constraints: relations, mandatory_constants })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_param_minus_param_extracts_valid_pairs_and_rejects_invalid() {
        let params = vec!["Top".to_owned(), "Bottom".to_owned(), "LogEC50".to_owned()];
        assert_eq!(parse_param_minus_param("Top - Bottom", &params, 1), Some(("Top", "Bottom")));
        assert_eq!(parse_param_minus_param("top - bottom", &params, 1), Some(("Top", "Bottom")));
        assert_eq!(parse_param_minus_param("Top + Bottom", &params, 1), None);
        assert_eq!(parse_param_minus_param("Top - Unknown", &params, 1), None);
        assert_eq!(parse_param_minus_param("-Top", &params, 1), None);

        let parsed = parse_constraints_section(&[(1, "Top - Bottom >= 5".to_owned())], &params).expect("valid difference constraint");
        assert_eq!(parsed.relational_constraints.len(), 1);
        assert_eq!(parsed.relational_constraints[0].lhs_param, "Top");
        assert_eq!(parsed.relational_constraints[0].rhs_param, "Bottom");
        assert!((parsed.relational_constraints[0].margin - 5.0).abs() < 1e-12);
    }

    #[test]
    fn set_constraint_scope_sets_allows_identical_and_rejects_conflict() {
        let mut acc = ParamConstraintAccum::default();
        assert!(set_constraint_scope(&mut acc, ParameterScope::SharedGlobal, "K", 3).is_ok());
        assert_eq!(acc.scope, Some(ParameterScope::SharedGlobal));

        assert!(set_constraint_scope(&mut acc, ParameterScope::SharedGlobal, "K", 4).is_ok());
        let err = set_constraint_scope(&mut acc, ParameterScope::Constant(1.5), "K", 5).unwrap_err();
        assert!(matches!(err, FitError::DslCompileError { line: 5, .. }));
    }

    #[test]
    fn nudge_strict_upper_moves_strictly_below_bound() {
        for v in [10.0_f64, 0.0, -5.0, 1e-12, 1e100] {
            let nudged = nudge_strict_upper(v);
            assert!(nudged.is_finite(), "nudged({v}) must be finite");
            assert!(nudged < v, "nudged({v})={nudged} must be strictly less than {v}");
            assert!(v - nudged <= (1e-11 * v.abs()).max(1e-14), "nudge too large for {v}: {nudged}");
        }
    }

    #[test]
    fn strict_zero_bounds_allow_femtomolar_params_and_omit_box_bounds_for_constants() {
        let params = vec!["Kd".to_owned(), "K".to_owned(), "Neg".to_owned()];
        let lines = vec![(1, "Kd > 0".to_owned()), (2, "K > 0".to_owned()), (3, "K = 1e-18".to_owned()), (4, "Neg < 0".to_owned())];
        let parsed = parse_constraints_section(&lines, &params).expect("femtomolar constant with K > 0 must compile");

        let kd_rule = parsed.parameter_rules.iter().find(|r| r.name == "Kd").expect("Kd rule");
        let kd_lo = kd_rule.lower_bound.expect("Kd lower bound");
        assert!(kd_lo > 0.0 && kd_lo < 1e-18, "Kd > 0 lower bound must admit femtomolar values: {kd_lo:e}");

        let k_rule = parsed.parameter_rules.iter().find(|r| r.name == "K").expect("K rule");
        assert_eq!(k_rule.scope, ParameterScope::Constant(1e-18));
        assert_eq!(k_rule.lower_bound, None, "Constant rule must not emit contradictory lower_bound");
        assert_eq!(k_rule.upper_bound, None, "Constant rule must not emit contradictory upper_bound");

        let neg_rule = parsed.parameter_rules.iter().find(|r| r.name == "Neg").expect("Neg rule");
        let neg_hi = neg_rule.upper_bound.expect("Neg upper bound");
        assert!(neg_hi < 0.0 && neg_hi > -1e-18, "Neg < 0 upper bound must admit -femtomolar values: {neg_hi:e}");

        // Constant genuinely violating a strict lower bound must still fail compile validation.
        let bad = parse_constraints_section(&[(1, "K > 0".to_owned()), (2, "K = 0".to_owned())], &params);
        assert!(matches!(bad, Err(FitError::DslCompileError { .. })));
    }
}

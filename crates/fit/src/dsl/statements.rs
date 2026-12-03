//! Line and section parsing: dataset prefixes, statements, equation branches, initial-value rules, and transforms.
//!
//! References:
//! - Aho, A. V., Lam, M. S., Sethi, R. & Ullman, J. D. (2006). *Compilers: Principles, Techniques, and
//!   Tools*, 2nd ed. Addison-Wesley.

use std::collections::{BTreeSet, HashMap, HashSet};

use curvebook_doc::{ParameterRule, ParameterScope, RelationalConstraint, RelationalConstraintOp};

use crate::dsl::ast::{BinaryOp, CompiledInitRule, CompiledProgram, DatasetFilter, DslCompileWarning, DslEquationKind, DslWarningKind, Expr, OpCode};
use crate::dsl::compile::{compile_target_resolved, compile_transform_target_resolved};
use crate::dsl::limits::{MAX_DATASET_CLASSES, MAX_DATASET_EXPANSION, MAX_DSL_LINES, MAX_FILTER_CLASS_MATCHES, MAX_TOTAL_OPCODES};
use crate::dsl::parser::{LocalResolver, parse_expr_collecting_locs};
use crate::error::FitError;
use crate::library::estimate_x_at_ymid;
use crate::types::DataPoint;

/// Join physical DSL source lines ending with a backslash (`\`) continuation marker into logical
/// lines, preserving the 1-based starting line number of each logical statement and enforcing
/// [`MAX_DSL_LINES`].
pub(crate) fn join_continued_lines(source: &str) -> Result<Vec<(usize, String)>, FitError> {
    let mut logical: Vec<(usize, String)> = Vec::new();
    let mut pending: Option<(usize, String)> = None;
    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        if line_no > MAX_DSL_LINES {
            return Err(FitError::DslCompileError {
                message: format!("Custom equation exceeds maximum line limit ({MAX_DSL_LINES})"),
                line: line_no,
                column: 1,
            });
        }
        let trimmed_end = raw_line.trim_end();
        let is_cont = trimmed_end.strip_suffix('\\').filter(|prefix| !prefix.contains('#') && !prefix.contains(';'));
        if let Some(code_prefix) = is_cont {
            if let Some((_, ref mut buf)) = pending {
                buf.push(' ');
                buf.push_str(code_prefix.trim());
            } else {
                pending = Some((line_no, code_prefix.trim_end().to_owned()));
            }
        } else if let Some((start_line, mut buf)) = pending.take() {
            buf.push(' ');
            buf.push_str(raw_line.trim_start());
            logical.push((start_line, buf));
        } else {
            logical.push((line_no, raw_line.to_owned()));
        }
    }
    if let Some((start_line, buf)) = pending.take() {
        logical.push((start_line, buf));
    }
    Ok(logical)
}

pub(in crate::dsl) enum ParsedStatement {
    OdeDerivative { rhs: Expr, uses_t_axis: bool },
    OdeInitial { lhs_name: Option<String>, t0: Option<f64>, rhs: Expr },
    Assign { name: String, rhs: Expr },
    ImplicitEquation { lhs: Expr, rhs: Expr },
    BareExpr(Expr),
}

pub(in crate::dsl) fn byte_offset_in_line(raw_line: &str, slice: &str) -> usize {
    let base = raw_line.as_ptr() as usize;
    let sub = slice.as_ptr() as usize;
    if sub >= base && sub <= base.saturating_add(raw_line.len()) { sub - base } else { 0 }
}

pub(in crate::dsl) fn strip_comment<'a>(line: &'a str, line_no: usize, hints: &mut HashMap<String, f64>) -> Result<&'a str, FitError> {
    let trimmed = line.trim();
    if let Some((before, after)) = trimmed.split_once('#').into_iter().chain(trimmed.split_once(';')).min_by_key(|(before, _)| before.len()) {
        let comment = after.trim();
        if let Some(rest) = comment.strip_prefix("initial:") {
            for pair in rest.split(',') {
                if let Some((k, v)) = pair.split_once('=') {
                    let key = k.trim();
                    if !key.is_empty() && is_builtin_constant_or_var(key) {
                        return Err(FitError::DslCompileError {
                            message: format!("Cannot assign `# initial:` hint to reserved identifier `{key}`"),
                            line: line_no,
                            column: 1,
                        });
                    }
                    if let Ok(num) = v.trim().parse::<f64>()
                        && num.is_finite()
                    {
                        hints.insert(key.to_owned(), num);
                    }
                }
            }
        }
        return Ok(before.trim());
    }
    Ok(trimmed)
}

pub(crate) fn parse_dataset_prefix(line: &str, line_no: usize) -> Result<(DatasetFilter, &str), FitError> {
    let Some(after_open) = line.strip_prefix('<') else {
        return Ok((DatasetFilter::Any, line));
    };
    let Some((inside_raw, rest_raw)) = after_open.split_once('>') else {
        return Err(FitError::DslCompileError { message: "Unclosed `<...>` dataset prefix".to_owned(), line: line_no, column: 1 });
    };
    let inside = inside_raw.trim();
    let rest = rest_raw.trim();
    let (negated, body) = if let Some(s) = inside.strip_prefix('~') { (true, s.trim()) } else { (false, inside) };
    let parts: Vec<&str> = body.split(',').collect();
    let mut indices = Vec::new();
    let mut pi = 0_usize;
    while pi < parts.len() {
        let p = parts[pi].trim();
        if p.contains(':') {
            let segs: Vec<&str> = p.split(':').collect();
            let (start_s, end_s, step) = if segs.len() == 2 {
                let s_raw = segs[0].trim();
                let e_raw = segs[1].trim();
                let alpha_range = !s_raw.is_empty()
                    && !e_raw.is_empty()
                    && s_raw.bytes().all(|b| b.is_ascii_alphabetic())
                    && e_raw.bytes().all(|b| b.is_ascii_alphabetic());
                let next_step = if alpha_range
                    && let Some(next_raw) = parts.get(pi + 1).map(|s| s.trim())
                    && !next_raw.is_empty()
                    && next_raw.bytes().all(|b| b.is_ascii_digit())
                {
                    let parsed_step = next_raw.parse::<usize>().map_err(|_| FitError::DslCompileError {
                        message: format!("Invalid dataset range step `{next_raw}`"),
                        line: line_no,
                        column: 1,
                    })?;
                    if parsed_step == 0 {
                        return Err(FitError::DslCompileError {
                            message: "Dataset range step must be at least 1".to_owned(),
                            line: line_no,
                            column: 1,
                        });
                    }
                    pi += 1;
                    parsed_step
                } else {
                    1
                };
                (s_raw, e_raw, next_step)
            } else if segs.len() == 3 {
                let s_raw = segs[0].trim();
                let e_raw = segs[1].trim();
                let step_raw = segs[2].trim();
                let parsed_step = step_raw.parse::<usize>().map_err(|_| FitError::DslCompileError {
                    message: format!("Invalid dataset range step `{step_raw}`"),
                    line: line_no,
                    column: 1,
                })?;
                if parsed_step == 0 {
                    return Err(FitError::DslCompileError { message: "Dataset range step must be at least 1".to_owned(), line: line_no, column: 1 });
                }
                (s_raw, e_raw, parsed_step)
            } else {
                return Err(FitError::DslCompileError { message: format!("Invalid dataset range `{p}`"), line: line_no, column: 1 });
            };
            let s_idx = parse_ds_token(start_s, line_no)?;
            let e_idx = parse_ds_token(end_s, line_no)?;
            if s_idx > e_idx {
                return Err(FitError::DslCompileError {
                    message: format!("Reversed dataset range `{p}`: start index ({s_idx}) exceeds end index ({e_idx})"),
                    line: line_no,
                    column: 1,
                });
            }
            let count = e_idx.checked_sub(s_idx).map(|d| d / step).and_then(|q| q.checked_add(1));
            if count.is_none_or(|c| c > MAX_DATASET_EXPANSION || indices.len().saturating_add(c) > MAX_DATASET_EXPANSION) {
                return Err(FitError::DslCompileError {
                    message: format!("Dataset range `{p}` exceeds maximum expansion limit ({MAX_DATASET_EXPANSION})"),
                    line: line_no,
                    column: 1,
                });
            }
            let mut cur = s_idx;
            loop {
                indices.push(cur);
                let Some(next_cur) = cur.checked_add(step) else {
                    break;
                };
                if next_cur > e_idx {
                    break;
                }
                cur = next_cur;
            }
        } else if !p.is_empty() {
            if indices.len() >= MAX_DATASET_EXPANSION {
                return Err(FitError::DslCompileError {
                    message: format!("Dataset selector exceeds maximum limit ({MAX_DATASET_EXPANSION})"),
                    line: line_no,
                    column: 1,
                });
            }
            indices.push(parse_ds_token(p, line_no)?);
        }
        pi += 1;
    }
    indices.sort_unstable();
    indices.dedup();
    let filter = if negated { DatasetFilter::Exclude(indices) } else { DatasetFilter::Include(indices) };
    Ok((filter, rest))
}

pub(in crate::dsl) fn parse_ds_token(tok: &str, line_no: usize) -> Result<usize, FitError> {
    if let Ok(idx) = tok.parse::<usize>() {
        return Ok(idx);
    }
    if !tok.is_empty() && tok.bytes().all(|b| b.is_ascii_alphabetic()) {
        // Excel-style bijective base-26 column label (`A=0..Z=25`, `AA=26`, `AB=27`, ...).
        let mut acc: usize = 0;
        for b in tok.bytes() {
            let digit = usize::from(b.to_ascii_uppercase() - b'A') + 1;
            acc = acc.checked_mul(26).and_then(|v| v.checked_add(digit)).ok_or_else(|| FitError::DslCompileError {
                message: format!("Dataset selector `{tok}` overflows column index"),
                line: line_no,
                column: 1,
            })?;
        }
        return Ok(acc - 1);
    }
    Err(FitError::DslCompileError { message: format!("Invalid dataset selector `{tok}`"), line: line_no, column: 1 })
}

pub(in crate::dsl) fn parse_statement(rest: &str, line_no: usize) -> Result<ParsedStatement, FitError> {
    parse_statement_with_locs(rest, line_no, 0, None)
}

pub(in crate::dsl) fn parse_statement_with_locs(
    rest: &str,
    line_no: usize,
    col_offset: usize,
    mut ident_locs: Option<&mut HashMap<String, (usize, usize)>>,
) -> Result<ParsedStatement, FitError> {
    // Detect `LHS = RHS` (without `==`) cleanly at top level.
    if let Some((lhs_s, rhs_s)) = split_top_level_assignment(rest) {
        let lhs_trim = lhs_s.trim();
        let lhs_compact: String = lhs_trim.chars().filter(|c| !c.is_whitespace()).collect();
        let lhs_upper = lhs_compact.to_ascii_uppercase();
        let rhs_offset = col_offset + byte_offset_in_line(rest, rhs_s);
        if matches!(lhs_upper.as_str(), "DY/DX" | "DY/DT" | "D(Y,X)" | "D(Y,T)" | "Y'" | "Y'(X)" | "Y'(T)") {
            let rhs = parse_expr_collecting_locs(rhs_s, line_no, rhs_offset, ident_locs.as_deref_mut())?;
            let uses_t_axis = matches!(lhs_upper.as_str(), "DY/DT" | "D(Y,T)" | "Y'(T)");
            return Ok(ParsedStatement::OdeDerivative { rhs, uses_t_axis });
        }
        if lhs_upper == "Y0" {
            let rhs = parse_expr_collecting_locs(rhs_s, line_no, rhs_offset, ident_locs.as_deref_mut())?;
            return Ok(ParsedStatement::OdeInitial { lhs_name: Some(lhs_trim.to_owned()), t0: Some(0.0), rhs });
        }
        if lhs_upper == "Y(0)" || lhs_upper == "Y[0]" {
            let rhs = parse_expr_collecting_locs(rhs_s, line_no, rhs_offset, ident_locs.as_deref_mut())?;
            return Ok(ParsedStatement::OdeInitial { lhs_name: None, t0: Some(0.0), rhs });
        }
        let ode_t0_inner =
            lhs_upper.strip_prefix("Y(").and_then(|s| s.strip_suffix(')')).or_else(|| lhs_upper.strip_prefix("Y[").and_then(|s| s.strip_suffix(']')));
        if let Some(inner) = ode_t0_inner
            && let Ok(t0_val) = inner.parse::<f64>()
        {
            if !t0_val.is_finite() {
                return Err(FitError::DslCompileError {
                    message: "ODE initial time `Y(...)` / `Y[...]` must be finite".to_owned(),
                    line: line_no,
                    column: col_offset + 1,
                });
            }
            let rhs = parse_expr_collecting_locs(rhs_s, line_no, rhs_offset, ident_locs.as_deref_mut())?;
            return Ok(ParsedStatement::OdeInitial { lhs_name: None, t0: Some(t0_val), rhs });
        }
        if is_valid_ident(lhs_trim) {
            let rhs = parse_expr_collecting_locs(rhs_s, line_no, rhs_offset, ident_locs.as_deref_mut())?;
            return Ok(ParsedStatement::Assign { name: lhs_trim.to_owned(), rhs });
        }
        let lhs_offset = col_offset + byte_offset_in_line(rest, lhs_trim);
        let lhs = parse_expr_collecting_locs(lhs_trim, line_no, lhs_offset, ident_locs.as_deref_mut())?;
        let rhs = parse_expr_collecting_locs(rhs_s, line_no, rhs_offset, ident_locs)?;
        return Ok(ParsedStatement::ImplicitEquation { lhs, rhs });
    }
    Ok(ParsedStatement::BareExpr(parse_expr_collecting_locs(rest, line_no, col_offset, ident_locs)?))
}

pub(crate) fn split_top_level_assignment(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut depth = 0_i32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { 0 };
                let next = bytes.get(i + 1).copied().unwrap_or(0);
                if prev != b'!'
                    && prev != b'<'
                    && prev != b'>'
                    && prev != b'='
                    && next != b'='
                    && let Some((lhs, after_eq)) = s.split_at_checked(i)
                    && let Some(rhs) = after_eq.strip_prefix('=')
                {
                    return Some((lhs, rhs));
                }
                if next == b'=' {
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

pub(crate) fn is_valid_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DslSection {
    Equation,
    InitialValues,
    Transforms,
    Constraints,
}

pub(in crate::dsl) const INIT_STAT_NAMES: [&str; 21] = [
    "YMIN",
    "YMAX",
    "XMIN",
    "XMAX",
    "XMID",
    "YMID",
    "XATYMIN",
    "XATYMAX",
    "XATY50",
    "XATYMID",
    "YATXMIN",
    "YATXMID",
    "YATXMAX",
    "SPAN",
    "SIGN",
    "INITIALVALUE",
    "MEANCOLUMNTITLE",
    "LOGMEANCOLUMNTITLE",
    "SLOPEATXMIN",
    "SLOPEATXMID",
    "SLOPEATXMAX",
];

pub(in crate::dsl) struct OutputBranchSpec {
    pub(in crate::dsl) filter: DatasetFilter,
    pub(in crate::dsl) local_indices: Vec<usize>,
    pub(in crate::dsl) target_idx: usize,
}

pub(in crate::dsl) struct OdeInitBranchSpec {
    pub(in crate::dsl) filter: DatasetFilter,
    pub(in crate::dsl) t0: f64,
    pub(in crate::dsl) local_indices: Vec<usize>,
    pub(in crate::dsl) init_idx: usize,
}

pub(in crate::dsl) fn expr_ast_nodes(expr: &Expr) -> usize {
    let mut count = 0_usize;
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        count = count.saturating_add(1);
        match node {
            Expr::Num(_) | Expr::Ident(_) => {}
            Expr::Unary { rhs, .. } => stack.push(rhs),
            Expr::Binary { lhs, rhs, .. } => {
                stack.push(rhs);
                stack.push(lhs);
            }
            Expr::Call { args, .. } => stack.extend(args.iter()),
            Expr::If { cond, then_br, else_br } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
        }
    }
    count
}

pub(in crate::dsl) enum EqItem {
    Local { filter: DatasetFilter, name: String, rhs: Expr, line_no: usize },
    TargetExplicit { filter: DatasetFilter, expr: Expr, line_no: usize },
    TargetImplicitDiff { filter: DatasetFilter, diff: Expr, line_no: usize },
    TargetBare { filter: DatasetFilter, expr: Expr, line_no: usize },
    TargetOde { filter: DatasetFilter, rhs: Expr, line_no: usize },
    OdeInit { filter: DatasetFilter, t0: f64, rhs: Expr, line_no: usize },
}

impl EqItem {
    pub(in crate::dsl) fn filter(&self) -> &DatasetFilter {
        match self {
            Self::Local { filter, .. }
            | Self::TargetExplicit { filter, .. }
            | Self::TargetImplicitDiff { filter, .. }
            | Self::TargetBare { filter, .. }
            | Self::TargetOde { filter, .. }
            | Self::OdeInit { filter, .. } => filter,
        }
    }

    pub(in crate::dsl) fn line_no(&self) -> usize {
        match self {
            Self::Local { line_no, .. }
            | Self::TargetExplicit { line_no, .. }
            | Self::TargetImplicitDiff { line_no, .. }
            | Self::TargetBare { line_no, .. }
            | Self::TargetOde { line_no, .. }
            | Self::OdeInit { line_no, .. } => *line_no,
        }
    }

    pub(in crate::dsl) fn ast_node_count(&self) -> usize {
        match self {
            Self::Local { rhs, .. } | Self::TargetOde { rhs, .. } | Self::OdeInit { rhs, .. } => expr_ast_nodes(rhs),
            Self::TargetExplicit { expr, .. } | Self::TargetBare { expr, .. } => expr_ast_nodes(expr),
            Self::TargetImplicitDiff { diff, .. } => expr_ast_nodes(diff),
        }
    }

    pub(in crate::dsl) fn is_target_for_mode(&self, has_ode: bool) -> bool {
        if has_ode {
            matches!(self, Self::TargetOde { .. })
        } else {
            matches!(self, Self::TargetExplicit { .. } | Self::TargetImplicitDiff { .. } | Self::TargetBare { .. })
        }
    }

    pub(in crate::dsl) fn target_raw_expr(&self, has_ode: bool) -> Option<&Expr> {
        match (has_ode, self) {
            (true, Self::TargetOde { rhs, .. }) => Some(rhs),
            (false, Self::TargetExplicit { expr, .. } | Self::TargetBare { expr, .. }) => Some(expr),
            (false, Self::TargetImplicitDiff { diff, .. }) => Some(diff),
            _ => None,
        }
    }

    /// Return `(target_expr, subtract_from_y)` for the resolved equation kind without cloning `Expr`.
    pub(in crate::dsl) fn target_expr_for_kind(&self, kind: DslEquationKind) -> Option<(&Expr, bool)> {
        match (kind, self) {
            (DslEquationKind::OdeFirstOrder, Self::TargetOde { rhs, .. }) => Some((rhs, false)),
            (DslEquationKind::Implicit, Self::TargetImplicitDiff { diff, .. }) => Some((diff, false)),
            (DslEquationKind::Implicit, Self::TargetExplicit { expr, .. }) => Some((expr, true)),
            (DslEquationKind::Implicit | DslEquationKind::Explicit, Self::TargetBare { expr, .. }) => Some((expr, false)),
            (DslEquationKind::Explicit, Self::TargetExplicit { expr, .. }) => Some((expr, false)),
            _ => None,
        }
    }
}

pub(crate) fn parse_section_header(trimmed: &str, line_no: usize) -> Result<Option<DslSection>, FitError> {
    let Some(stripped) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Ok(None);
    };
    let inner: String = stripped.chars().filter(|c| !c.is_ascii_whitespace() && *c != '_' && *c != '-').flat_map(char::to_lowercase).collect();
    match inner.as_str() {
        "equation" | "equations" | "body" | "model" => Ok(Some(DslSection::Equation)),
        "initialvalues" | "initialvalue" | "initials" | "init" => Ok(Some(DslSection::InitialValues)),
        "transforms" | "transform" | "derived" | "derivedscalars" => Ok(Some(DslSection::Transforms)),
        "constraints" | "constraint" => Ok(Some(DslSection::Constraints)),
        _ => Err(FitError::DslCompileError { message: format!("Unknown DSL section `{trimmed}`"), line: line_no, column: 1 }),
    }
}

pub(in crate::dsl) struct BuiltEqItems {
    pub(in crate::dsl) has_ode: bool,
    pub(in crate::dsl) uses_t_axis: bool,
    pub(in crate::dsl) has_ode_init: bool,
    pub(in crate::dsl) items: Vec<EqItem>,
}

pub(in crate::dsl) fn build_eq_items(parsed_lines: Vec<(usize, DatasetFilter, ParsedStatement)>) -> Result<BuiltEqItems, FitError> {
    let has_ode = parsed_lines.iter().any(|(_, _, s)| matches!(s, ParsedStatement::OdeDerivative { .. }));
    let uses_t_axis = parsed_lines.iter().any(|(_, _, s)| matches!(s, ParsedStatement::OdeDerivative { uses_t_axis: true, .. }));
    let mut has_ode_init = false;
    let mut items = Vec::with_capacity(parsed_lines.len());
    for (line_no, filter, stmt) in parsed_lines {
        match stmt {
            ParsedStatement::OdeDerivative { rhs, .. } => {
                items.push(EqItem::TargetOde { filter, rhs, line_no });
            }
            ParsedStatement::OdeInitial { lhs_name, t0, rhs } => {
                if has_ode {
                    has_ode_init = true;
                    items.push(EqItem::OdeInit { filter, t0: t0.unwrap_or(0.0), rhs, line_no });
                } else if let Some(name) = lhs_name {
                    // Non-ODE `Y0 = expr` is an ordinary local assignment rather than a hidden/discarded ODE IC.
                    items.push(EqItem::Local { filter, name, rhs, line_no });
                } else {
                    return Err(FitError::DslCompileError {
                        message: "ODE initial condition `Y(t0) = ...` requires an ODE derivative equation (`dY/dX = ...`)".to_owned(),
                        line: line_no,
                        column: 1,
                    });
                }
            }
            ParsedStatement::Assign { name, rhs } => {
                if name.eq_ignore_ascii_case("Y") {
                    items.push(EqItem::TargetExplicit { filter, expr: rhs, line_no });
                } else if is_builtin_constant_or_var(&name) && name != "t" {
                    // Uppercase `T` and all other built-in symbols (`X`, `E`, `PI`, `DS`, `INF`, `NAN`, ...)
                    // cannot be assigned as locals, whereas lowercase `t` may act as an explicit `[Equation]` temporary.
                    return Err(FitError::DslCompileError {
                        message: format!("Cannot assign to reserved built-in identifier `{name}`"),
                        line: line_no,
                        column: 1,
                    });
                } else {
                    items.push(EqItem::Local { filter, name, rhs, line_no });
                }
            }
            ParsedStatement::ImplicitEquation { lhs, rhs } => {
                let diff = Expr::Binary { op: BinaryOp::Sub, lhs: Box::new(lhs), rhs: Box::new(rhs) };
                items.push(EqItem::TargetImplicitDiff { filter, diff, line_no });
            }
            ParsedStatement::BareExpr(expr) => {
                items.push(EqItem::TargetBare { filter, expr, line_no });
            }
        }
    }
    Ok(BuiltEqItems { has_ode, uses_t_axis, has_ode_init, items })
}

pub(in crate::dsl) struct FilterClassPartition<'a> {
    pub(in crate::dsl) explicit_classes: Vec<DatasetFilter>,
    pub(in crate::dsl) outside_filter: DatasetFilter,
    pub(in crate::dsl) filter_ids: HashMap<&'a DatasetFilter, usize>,
    pub(in crate::dsl) matching_classes: Vec<Vec<usize>>,
}

pub(in crate::dsl) fn collect_filter_classes(eq_items: &[EqItem]) -> Result<FilterClassPartition<'_>, FitError> {
    let mut unique_filters: Vec<&DatasetFilter> = Vec::new();
    let mut filter_ids: HashMap<&DatasetFilter, usize> = HashMap::new();
    for item in eq_items {
        let f = item.filter();
        if *f != DatasetFilter::Any && !filter_ids.contains_key(f) {
            let fi = unique_filters.len();
            unique_filters.push(f);
            filter_ids.insert(f, fi);
        }
    }

    let mut events_by_ds: HashMap<usize, Vec<i32>> = HashMap::new();
    for (fi, &f) in unique_filters.iter().enumerate() {
        let tag = i32::try_from(fi + 1).map_err(|_| FitError::DslCompileError {
            message: "Too many distinct dataset filters".to_owned(),
            line: 1,
            column: 1,
        })?;
        match f {
            DatasetFilter::Any => {}
            DatasetFilter::Include(v) => {
                for &ds in v {
                    events_by_ds.entry(ds).or_default().push(tag);
                }
            }
            DatasetFilter::Exclude(v) => {
                for &ds in v {
                    events_by_ds.entry(ds).or_default().push(-tag);
                }
            }
        }
    }

    let mut mentioned: Vec<usize> = events_by_ds.keys().copied().collect();
    mentioned.sort_unstable();
    let outside_filter = if mentioned.is_empty() { DatasetFilter::Any } else { DatasetFilter::Exclude(mentioned) };

    let mut groups: HashMap<Vec<i32>, Vec<usize>> = HashMap::new();
    for (ds, ev) in events_by_ds {
        groups.entry(ev).or_default().push(ds);
    }
    let mut explicit_classes: Vec<(usize, DatasetFilter)> = groups
        .into_values()
        .map(|mut indices| {
            indices.sort_unstable();
            let rep = indices[0];
            (rep, DatasetFilter::Include(indices))
        })
        .collect();
    explicit_classes.sort_by_key(|(rep, _)| *rep);
    if explicit_classes.len() > MAX_DATASET_CLASSES {
        return Err(FitError::DslCompileError {
            message: format!("Distinct dataset equivalence classes exceed limit ({MAX_DATASET_CLASSES})"),
            line: 1,
            column: 1,
        });
    }

    let explicit_filters: Vec<DatasetFilter> = explicit_classes.into_iter().map(|(_, f)| f).collect();
    let num_explicit = explicit_filters.len();
    let total_classes = num_explicit + 1;

    let mut ds_to_class = HashMap::new();
    for (c_idx, f) in explicit_filters.iter().enumerate() {
        if let DatasetFilter::Include(v) = f {
            for &ds in v {
                ds_to_class.insert(ds, c_idx);
            }
        }
    }

    let mut matching_classes = vec![Vec::new(); unique_filters.len()];
    let mut stamp = vec![usize::MAX; total_classes];
    let mut total_matches = 0_usize;
    for (fi, &f) in unique_filters.iter().enumerate() {
        match f {
            DatasetFilter::Any => {}
            DatasetFilter::Include(v) => {
                for &ds in v {
                    if let Some(&c_idx) = ds_to_class.get(&ds)
                        && stamp[c_idx] != fi
                    {
                        stamp[c_idx] = fi;
                        total_matches = total_matches.saturating_add(1);
                        if total_matches > MAX_FILTER_CLASS_MATCHES {
                            return Err(FitError::DslCompileError {
                                message: format!("Dataset filter class expansion exceeds budget ({MAX_FILTER_CLASS_MATCHES})"),
                                line: 1,
                                column: 1,
                            });
                        }
                        matching_classes[fi].push(c_idx);
                    }
                }
            }
            DatasetFilter::Exclude(v) => {
                for &ds in v {
                    if let Some(&c_idx) = ds_to_class.get(&ds) {
                        stamp[c_idx] = fi;
                    }
                }
                for (c_idx, st) in stamp.iter().enumerate().take(total_classes) {
                    if *st != fi {
                        total_matches = total_matches.saturating_add(1);
                        if total_matches > MAX_FILTER_CLASS_MATCHES {
                            return Err(FitError::DslCompileError {
                                message: format!("Dataset filter class expansion exceeds budget ({MAX_FILTER_CLASS_MATCHES})"),
                                line: 1,
                                column: 1,
                            });
                        }
                        matching_classes[fi].push(c_idx);
                    }
                }
            }
        }
    }

    Ok(FilterClassPartition { explicit_classes: explicit_filters, outside_filter, filter_ids, matching_classes })
}

fn expr_depends_on_y_or_locals(expr: &Expr, y_locals: &HashSet<&str>) -> bool {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Num(_) => {}
            Expr::Ident(n) => {
                if n.eq_ignore_ascii_case("Y") || y_locals.contains(n.as_str()) {
                    return true;
                }
            }
            Expr::Unary { rhs, .. } => stack.push(rhs),
            Expr::Binary { lhs, rhs, .. } => {
                stack.push(rhs);
                stack.push(lhs);
            }
            Expr::Call { args, .. } => stack.extend(args.iter()),
            Expr::If { cond, then_br, else_br } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
        }
    }
    false
}

/// Returns `true` when `target_expr` references `Y` directly or transitively through `local_indices` (#44).
fn branch_target_depends_on_y(eq_items: &[EqItem], local_indices: &[usize], target_expr: &Expr) -> bool {
    let mut y_locals: HashSet<&str> = HashSet::new();
    for &idx in local_indices {
        if let EqItem::Local { name, rhs, .. } = &eq_items[idx] {
            if expr_depends_on_y_or_locals(rhs, &y_locals) {
                y_locals.insert(name.as_str());
            } else {
                y_locals.remove(name.as_str());
            }
        }
    }
    expr_depends_on_y_or_locals(target_expr, &y_locals)
}

fn expr_uses_unbound_scoped_at(expr: &Expr, first_bound_pos: &HashMap<&str, usize>, loc_len: usize, scoped_names: &HashSet<String>) -> bool {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Num(_) => {}
            Expr::Ident(name) => {
                if scoped_names.contains(name) && !first_bound_pos.get(name.as_str()).is_some_and(|&pos| pos < loc_len) {
                    return true;
                }
            }
            Expr::Unary { rhs, .. } => stack.push(rhs),
            Expr::Binary { lhs, rhs, .. } => {
                stack.push(rhs);
                stack.push(lhs);
            }
            Expr::Call { args, .. } => stack.extend(args.iter()),
            Expr::If { cond, then_br, else_br } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
        }
    }
    false
}

fn collect_all_expr_idents<'a>(expr: &'a Expr, out: &mut HashSet<&'a str>) {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Num(_) => {}
            Expr::Ident(n) => {
                out.insert(n.as_str());
            }
            Expr::Unary { rhs, .. } => stack.push(rhs),
            Expr::Binary { lhs, rhs, .. } => {
                stack.push(rhs);
                stack.push(lhs);
            }
            Expr::Call { args, .. } => stack.extend(args.iter()),
            Expr::If { cond, then_br, else_br } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
        }
    }
}

/// Keep only the minimal backward-live prefix of `local_indices` needed to evaluate `rhs`,
/// preserving assignment order and shadowing semantics without cloning `Expr` trees.
fn needed_local_indices_for_expr(eq_items: &[EqItem], local_indices: &[usize], rhs: &Expr) -> Vec<usize> {
    let mut needed: HashSet<&str> = HashSet::new();
    collect_all_expr_idents(rhs, &mut needed);
    let mut keep = vec![false; local_indices.len()];
    for (pos, &idx) in local_indices.iter().enumerate().rev() {
        if let EqItem::Local { name, rhs: lrhs, .. } = &eq_items[idx]
            && needed.contains(name.as_str())
        {
            keep[pos] = true;
            needed.remove(name.as_str());
            collect_all_expr_idents(lrhs, &mut needed);
        }
    }
    local_indices.iter().zip(keep).filter_map(|(&idx, k)| k.then_some(idx)).collect()
}

struct BranchValidationCtx<'a> {
    eq_items: &'a [EqItem],
    has_ode: bool,
    scoped_names: &'a HashSet<String>,
    last_any_target_idx: Option<usize>,
}

fn validate_branch_locals_and_trailing(
    ctx: &BranchValidationCtx<'_>,
    all_class_locals: &[usize],
    loc_len: usize,
    target_idx: usize,
    skip_scoped_check: bool,
    target_is_specific: bool,
) -> Result<Vec<usize>, FitError> {
    let eq_items = ctx.eq_items;
    let is_overridden_any_local = |pos: usize, idx: usize| -> bool {
        pos >= loc_len
            && target_is_specific
            && *eq_items[idx].filter() == DatasetFilter::Any
            && ctx.last_any_target_idx.is_some_and(|t_idx| idx < t_idx)
    };

    if let Some(trailing_slice) = all_class_locals.get(loc_len..) {
        for (offset, &idx) in trailing_slice.iter().enumerate() {
            if !is_overridden_any_local(loc_len + offset, idx)
                && let EqItem::Local { name, line_no, .. } = &eq_items[idx]
            {
                return Err(FitError::DslCompileError {
                    message: format!("Local variable `{name}` assigned after equation target; move local assignments above the equation line"),
                    line: *line_no,
                    column: 1,
                });
            }
        }
    }

    let branch_local_names: HashSet<&str> = all_class_locals
        .iter()
        .enumerate()
        .filter_map(|(pos, &idx)| {
            if is_overridden_any_local(pos, idx) {
                return None;
            }
            match &eq_items[idx] {
                EqItem::Local { name, .. } => Some(name.as_str()),
                _ => None,
            }
        })
        .collect();
    let mut declared_locals = branch_local_names.clone();
    if !skip_scoped_check {
        declared_locals.extend(ctx.scoped_names.iter().map(String::as_str));
    }

    let mut bound = BTreeSet::new();
    let mut validated_indices = Vec::with_capacity(loc_len);
    for &idx in &all_class_locals[..loc_len] {
        if let EqItem::Local { name, rhs, line_no, .. } = &eq_items[idx] {
            let mut free = Vec::new();
            let mut seen = BTreeSet::new();
            collect_free_idents_with_declared_locals(rhs, &bound, &declared_locals, &mut seen, &mut free);
            for ident in &free {
                if branch_local_names.contains(ident.as_str()) {
                    return Err(FitError::DslCompileError {
                        message: format!("Local variable `{ident}` referenced before assignment; assign `{ident}` before using it"),
                        line: *line_no,
                        column: 1,
                    });
                }
                if !skip_scoped_check && ctx.scoped_names.contains(ident) {
                    return Err(FitError::DslCompileError {
                        message: format!("Local variable `{ident}` is out of scope for this dataset branch"),
                        line: *line_no,
                        column: 1,
                    });
                }
            }
            bound.insert(name.clone());
            validated_indices.push(idx);
        }
    }

    if let Some(target_expr) = eq_items[target_idx].target_raw_expr(ctx.has_ode) {
        let target_line = eq_items[target_idx].line_no();
        let mut free = Vec::new();
        let mut seen = BTreeSet::new();
        collect_free_idents_with_declared_locals(target_expr, &bound, &declared_locals, &mut seen, &mut free);
        for ident in &free {
            if branch_local_names.contains(ident.as_str()) {
                return Err(FitError::DslCompileError {
                    message: format!("Local variable `{ident}` referenced before assignment; assign `{ident}` before using it"),
                    line: target_line,
                    column: 1,
                });
            }
            if !skip_scoped_check && ctx.scoped_names.contains(ident) {
                return Err(FitError::DslCompileError {
                    message: format!("Local variable `{ident}` is out of scope for this dataset branch"),
                    line: target_line,
                    column: 1,
                });
            }
        }
    }

    Ok(validated_indices)
}

fn resolve_ode_init_for_class(
    eq_items: &[EqItem],
    preceding_local_indices: &[usize],
    init_item_idx: usize,
    all_local_names: &HashSet<&str>,
) -> Result<(f64, Vec<usize>, usize), FitError> {
    let EqItem::OdeInit { t0, rhs, line_no, .. } = &eq_items[init_item_idx] else {
        return Err(FitError::DslCompileError { message: "Invalid ODE initial condition item".to_owned(), line: 1, column: 1 });
    };
    let live_local_indices = needed_local_indices_for_expr(eq_items, preceding_local_indices, rhs);

    let mut bound = BTreeSet::new();
    for &idx in &live_local_indices {
        if let EqItem::Local { name, rhs: lrhs, .. } = &eq_items[idx] {
            if expr_references_y(lrhs) {
                return Err(FitError::DslCompileError {
                    message: format!("ODE initial condition cannot depend on `Y` (transitively via `{name}`)"),
                    line: *line_no,
                    column: 1,
                });
            }
            let mut free = Vec::new();
            let mut seen = BTreeSet::new();
            collect_free_idents_with_declared_locals(lrhs, &bound, all_local_names, &mut seen, &mut free);
            for ident in &free {
                if all_local_names.contains(ident.as_str()) {
                    return Err(FitError::DslCompileError {
                        message: format!(
                            "ODE initial condition references out-of-scope or later-defined local `{ident}`; assign `{ident}` before the initial condition in this dataset scope"
                        ),
                        line: *line_no,
                        column: 1,
                    });
                }
            }
            bound.insert(name.clone());
        }
    }
    if expr_references_y(rhs) {
        return Err(FitError::DslCompileError { message: "ODE initial condition cannot depend on `Y`".to_owned(), line: *line_no, column: 1 });
    }
    let mut free = Vec::new();
    let mut seen = BTreeSet::new();
    collect_free_idents_with_declared_locals(rhs, &bound, all_local_names, &mut seen, &mut free);
    for ident in &free {
        if all_local_names.contains(ident.as_str()) {
            return Err(FitError::DslCompileError {
                message: format!(
                    "ODE initial condition references out-of-scope or later-defined local `{ident}`; assign `{ident}` before the initial condition in this dataset scope"
                ),
                line: *line_no,
                column: 1,
            });
        }
    }

    Ok((*t0, live_local_indices, init_item_idx))
}

fn reserved_ident_info(raw: &str) -> Option<(String, &'static str)> {
    let upper = raw.to_ascii_uppercase();
    let desc = match upper.as_str() {
        "PI" => "built-in constant pi",
        "E" => "built-in constant e",
        "LN2" => "built-in constant ln(2)",
        "LN10" => "built-in constant ln(10)",
        "SQRT2" => "built-in constant sqrt(2)",
        "INF" => "IEEE-754 +Infinity",
        "NAN" => "IEEE-754 NaN",
        "T" => "predictor variable X (x[0] alias)",
        "DS" | "DATASET" => "0-based dataset index",
        _ if parse_predictor_index(&upper).is_some() => "predictor column X_k",
        _ => return None,
    };
    Some((upper, desc))
}

fn collect_dsl_warnings(ident_locs: &HashMap<String, (usize, usize)>, local_names: &HashSet<&str>, uses_t_axis: bool) -> Vec<DslCompileWarning> {
    let uses_x_predictor = ident_locs.keys().any(|k| k.eq_ignore_ascii_case("X"));
    let mut warnings = Vec::new();
    for (raw, &(line, column)) in ident_locs {
        if local_names.contains(raw.as_str()) || raw.eq_ignore_ascii_case("X") || raw.eq_ignore_ascii_case("Y") {
            continue;
        }
        let Some((upper, resolves_to)) = reserved_ident_info(raw) else {
            continue;
        };
        if upper == "T" && uses_t_axis && !uses_x_predictor {
            continue;
        }
        let (kind, message) = if upper == "T" && uses_x_predictor {
            (
                DslWarningKind::AliasTWithPredictorX,
                format!(
                    "Identifier `{raw}` is a reserved alias for predictor `X` (x[0]) alongside `X`; use a different parameter name if not meant as `X`"
                ),
            )
        } else if raw != &upper {
            (
                DslWarningKind::NonCanonicalReservedCase,
                format!("Identifier `{raw}` resolves case-insensitively to reserved symbol `{upper}` ({resolves_to}), not a fitted parameter"),
            )
        } else {
            (
                DslWarningKind::ReservedIdentifierUsed,
                format!("Identifier `{raw}` is reserved ({resolves_to}) and will not be treated as a fitted parameter"),
            )
        };
        warnings.push(DslCompileWarning { kind, identifier: raw.clone(), resolves_to, line, column, message });
    }
    warnings.sort_by(|a, b| (a.line, a.column, a.identifier.as_str()).cmp(&(b.line, b.column, b.identifier.as_str())));
    warnings
}

struct PendingBranch {
    class_idx: usize,
    filter: DatasetFilter,
    local_indices: Vec<usize>,
    item_idx: usize,
    init_sel: Option<(usize, usize)>,
    target_was_any: bool,
}

fn validate_ode_branch_inits(eq_items: &[EqItem], pending_branches: &[PendingBranch], outside_class: usize) -> Result<(), FitError> {
    let missing_ic_line = pending_branches.iter().find_map(|b| {
        if b.init_sel.is_some() {
            return None;
        }
        if b.class_idx != outside_class || !b.target_was_any {
            return Some(eq_items[b.item_idx].line_no());
        }
        let shared_with_init_branch = pending_branches.iter().any(|other| other.init_sel.is_some() && other.item_idx == b.item_idx);
        (!shared_with_init_branch).then(|| eq_items[b.item_idx].line_no())
    });
    if let Some(line) = missing_ic_line {
        return Err(FitError::DslCompileError {
            message: "ODE branch is missing a matching initial condition (`Y0 = ...` or `Y(t0) = ...`)".to_owned(),
            line,
            column: 1,
        });
    }
    Ok(())
}

fn update_specific_slot(slot: &mut Option<(usize, usize, bool)>, loc_len: usize, item_idx: usize, is_specific: bool) {
    let prev_specific = slot.is_some_and(|(_, _, s)| s);
    if is_specific || !prev_specific {
        *slot = Some((loc_len, item_idx, is_specific));
    }
}

fn infer_final_equation_kind(eq_items: &[EqItem], pending_branches: &[PendingBranch], has_ode: bool) -> DslEquationKind {
    if has_ode {
        return DslEquationKind::OdeFirstOrder;
    }
    let is_implicit = pending_branches.iter().any(|b| {
        let item = &eq_items[b.item_idx];
        matches!(item, EqItem::TargetImplicitDiff { .. })
            || item.target_raw_expr(false).is_some_and(|expr| branch_target_depends_on_y(eq_items, &b.local_indices, expr))
    });
    if is_implicit { DslEquationKind::Implicit } else { DslEquationKind::Explicit }
}

fn select_outside_branch(
    val_ctx: &BranchValidationCtx<'_>,
    outside_class: usize,
    outside_filter: DatasetFilter,
    outside_locals: &[usize],
    outside_outputs: &[(usize, usize, bool)],
    outside_inits: &[(usize, usize, bool)],
    any_explicit_branch: bool,
) -> Result<Option<PendingBranch>, FitError> {
    // Precompute in one linear O(total_nodes) pass over `outside_locals` both the earliest
    // prefix length `first_unbound_len` where a local references an unbound scoped variable
    // and the first position where each local name is bound (`AUD-03-01`).
    let mut first_bound_pos: HashMap<&str, usize> = HashMap::new();
    let mut first_unbound_len = usize::MAX;
    if any_explicit_branch && !val_ctx.scoped_names.is_empty() {
        for (pos, &idx) in outside_locals.iter().enumerate() {
            if let EqItem::Local { name, rhs, .. } = &val_ctx.eq_items[idx] {
                if expr_uses_unbound_scoped_at(rhs, &first_bound_pos, pos, val_ctx.scoped_names) {
                    first_unbound_len = pos + 1;
                    break;
                }
                first_bound_pos.entry(name.as_str()).or_insert(pos);
            }
        }
    }

    let outside_candidates = outside_outputs
        .iter()
        .copied()
        .rev()
        .filter(|&(_, _, was_any)| !was_any)
        .chain(outside_outputs.iter().copied().rev().filter(|&(_, _, was_any)| was_any));
    for (loc_len, item_idx, was_any) in outside_candidates {
        if any_explicit_branch
            && was_any
            && !val_ctx.scoped_names.is_empty()
            && let Some(target) = val_ctx.eq_items[item_idx].target_raw_expr(val_ctx.has_ode)
            && (loc_len >= first_unbound_len || expr_uses_unbound_scoped_at(target, &first_bound_pos, loc_len, val_ctx.scoped_names))
        {
            continue;
        }
        let local_indices =
            validate_branch_locals_and_trailing(val_ctx, outside_locals, loc_len, item_idx, any_explicit_branch && was_any, !was_any)?;
        let selected_outside_init =
            outside_inits.iter().rev().find(|&&(_, _, spec)| spec).or_else(|| outside_inits.last()).map(|&(i_loc, i_idx, _)| (i_loc, i_idx));
        return Ok(Some(PendingBranch {
            class_idx: outside_class,
            filter: outside_filter,
            local_indices,
            item_idx,
            init_sel: selected_outside_init,
            target_was_any: was_any,
        }));
    }
    Ok(None)
}

pub(in crate::dsl) struct ResolvedEquationBody {
    pub(in crate::dsl) kind: DslEquationKind,
    pub(in crate::dsl) eq_items: Vec<EqItem>,
    pub(in crate::dsl) body_stmts: Vec<OutputBranchSpec>,
    pub(in crate::dsl) ode_init_branches: Vec<OdeInitBranchSpec>,
    pub(in crate::dsl) warnings: Vec<DslCompileWarning>,
}

pub(in crate::dsl) fn resolve_equation_branches(
    parsed_lines: Vec<(usize, DatasetFilter, ParsedStatement)>,
    ident_locs: &HashMap<String, (usize, usize)>,
) -> Result<ResolvedEquationBody, FitError> {
    let BuiltEqItems { has_ode, uses_t_axis, has_ode_init, items: eq_items } = build_eq_items(parsed_lines)?;
    if has_ode && !eq_items.iter().any(|it| matches!(it, EqItem::TargetOde { .. })) {
        return Err(FitError::DslCompileError { message: "Missing ODE derivative expression".to_owned(), line: 1, column: 1 });
    }

    let scoped_local_names: HashSet<String> = eq_items
        .iter()
        .filter_map(|it| match it {
            EqItem::Local { filter, name, .. } if *filter != DatasetFilter::Any => Some(name.clone()),
            _ => None,
        })
        .collect();
    let all_local_names: HashSet<&str> = eq_items
        .iter()
        .filter_map(|it| match it {
            EqItem::Local { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();

    let partition = collect_filter_classes(&eq_items)?;
    let num_explicit = partition.explicit_classes.len();
    let outside_class = num_explicit;
    let total_classes = num_explicit + 1;

    let mut class_locals: Vec<Vec<usize>> = vec![Vec::new(); total_classes];
    let mut explicit_outputs: Vec<Option<(usize, usize, bool)>> = vec![None; num_explicit];
    let mut outside_outputs: Vec<(usize, usize, bool)> = Vec::new();
    let mut explicit_inits: Vec<Option<(usize, usize, bool)>> = vec![None; num_explicit];
    let mut outside_inits: Vec<(usize, usize, bool)> = Vec::new();
    let mut total_branch_refs = 0_usize;
    let mut amplified_branch_nodes = 0_usize;
    let mut last_any_target_idx: Option<usize> = None;

    for (item_idx, item) in eq_items.iter().enumerate() {
        let is_local = matches!(item, EqItem::Local { .. });
        let is_ode_init = matches!(item, EqItem::OdeInit { .. });
        let is_target = item.is_target_for_mode(has_ode);
        if !is_local && !is_ode_init && !is_target {
            continue;
        }
        let f = item.filter();
        let was_any = *f == DatasetFilter::Any;
        if is_target && was_any {
            last_any_target_idx = Some(item_idx);
        }
        let classes_slice: &[usize] = if was_any {
            &[]
        } else if let Some(&fi) = partition.filter_ids.get(f) {
            &partition.matching_classes[fi]
        } else {
            &[]
        };

        let count_matched = if was_any { total_classes } else { classes_slice.len() };
        total_branch_refs = total_branch_refs.saturating_add(count_matched);
        if total_branch_refs > MAX_TOTAL_OPCODES {
            return Err(FitError::DslCompileError {
                message: format!("Compiled equation exceeds branch-expansion budget ({MAX_TOTAL_OPCODES})"),
                line: item.line_no(),
                column: 1,
            });
        }
        // Only amplified statements (`count_matched > 1`) multiply AST size across branches;
        // single-branch (`count_matched == 1`) statements are stored by index without cloning
        // and bounded during bytecode emission so per-branch remaining-budget diagnostics fire.
        if count_matched > 1 {
            let stmt_nodes = item.ast_node_count().max(1);
            amplified_branch_nodes = amplified_branch_nodes.saturating_add(stmt_nodes.saturating_mul(count_matched));
            if amplified_branch_nodes > MAX_TOTAL_OPCODES {
                return Err(FitError::DslCompileError {
                    message: format!("Compiled equation exceeds branch-expansion budget ({MAX_TOTAL_OPCODES})"),
                    line: item.line_no(),
                    column: 1,
                });
            }
        }

        let target_classes: Box<dyn Iterator<Item = usize>> =
            if was_any { Box::new(0..total_classes) } else { Box::new(classes_slice.iter().copied()) };
        for c_idx in target_classes {
            if is_local {
                class_locals[c_idx].push(item_idx);
            } else if is_ode_init {
                let is_specific = !was_any;
                if c_idx == outside_class {
                    outside_inits.push((class_locals[outside_class].len(), item_idx, is_specific));
                } else {
                    update_specific_slot(&mut explicit_inits[c_idx], class_locals[c_idx].len(), item_idx, is_specific);
                }
            } else if c_idx == outside_class {
                outside_outputs.push((class_locals[outside_class].len(), item_idx, was_any));
            } else {
                update_specific_slot(&mut explicit_outputs[c_idx], class_locals[c_idx].len(), item_idx, !was_any);
            }
        }
    }

    let val_ctx = BranchValidationCtx { eq_items: &eq_items, has_ode, scoped_names: &scoped_local_names, last_any_target_idx };
    let mut pending_branches: Vec<PendingBranch> = Vec::new();
    for (c_idx, class_filter) in partition.explicit_classes.into_iter().enumerate() {
        if let Some((loc_len, item_idx, is_specific)) = explicit_outputs[c_idx] {
            let local_indices = validate_branch_locals_and_trailing(&val_ctx, &class_locals[c_idx], loc_len, item_idx, false, is_specific)?;
            let init_sel = explicit_inits[c_idx].map(|(i_loc, i_idx, _)| (i_loc, i_idx));
            pending_branches.push(PendingBranch {
                class_idx: c_idx,
                filter: class_filter,
                local_indices,
                item_idx,
                init_sel,
                target_was_any: !is_specific,
            });
        }
    }

    if let Some(outside_branch) = select_outside_branch(
        &val_ctx,
        outside_class,
        partition.outside_filter,
        &class_locals[outside_class],
        &outside_outputs,
        &outside_inits,
        !pending_branches.is_empty(),
    )? {
        pending_branches.push(outside_branch);
    }

    if has_ode && has_ode_init {
        validate_ode_branch_inits(&eq_items, &pending_branches, outside_class)?;
    }

    let final_kind = infer_final_equation_kind(&eq_items, &pending_branches, has_ode);

    let mut body_stmts = Vec::with_capacity(pending_branches.len());
    let mut ode_init_branches = Vec::new();
    for b in pending_branches {
        if eq_items[b.item_idx].target_expr_for_kind(final_kind).is_some() {
            if has_ode && let Some((init_loc_len, init_idx)) = b.init_sel {
                let (t0, init_local_indices, resolved_init_idx) =
                    resolve_ode_init_for_class(&eq_items, &class_locals[b.class_idx][..init_loc_len], init_idx, &all_local_names)?;
                ode_init_branches.push(OdeInitBranchSpec {
                    filter: b.filter.clone(),
                    t0,
                    local_indices: init_local_indices,
                    init_idx: resolved_init_idx,
                });
            }
            body_stmts.push(OutputBranchSpec { filter: b.filter, local_indices: b.local_indices, target_idx: b.item_idx });
        }
    }
    if has_ode && has_ode_init && ode_init_branches.is_empty() {
        return Err(FitError::DslCompileError {
            message: "No dataset scope pairs an ODE derivative (`dY/dX = ...`) with a matching initial condition (`Y0 = ...` or `Y(t0) = ...`)"
                .to_owned(),
            line: 1,
            column: 1,
        });
    }
    let warnings = collect_dsl_warnings(ident_locs, &all_local_names, uses_t_axis);
    drop(all_local_names);
    drop(partition.filter_ids);
    Ok(ResolvedEquationBody { kind: final_kind, eq_items, body_stmts, ode_init_branches, warnings })
}

fn ols_slope(pts: &[(f64, f64)]) -> f64 {
    if pts.len() < 2 {
        return f64::NAN;
    }
    if pts.len() == 2 {
        let (Some(&(x0, y0)), Some(&(x1, y1))) = (pts.first(), pts.get(1)) else {
            return f64::NAN;
        };
        let dx = x1 - x0;
        if dx == 0.0 || !dx.is_finite() {
            return f64::NAN;
        }
        let slope = (y1 - y0) / dx;
        return if slope.is_finite() { slope } else { f64::NAN };
    }
    let nf = pts.len() as f64;
    let mx = pts.iter().map(|&(x, _)| x).sum::<f64>() / nf;
    let my = pts.iter().map(|&(_, y)| y).sum::<f64>() / nf;
    let mut sxx = 0.0_f64;
    let mut sxy = 0.0_f64;
    for &(x, y) in pts {
        let dx = x - mx;
        sxx += dx * dx;
        sxy += dx * (y - my);
    }
    if sxx > 0.0 && sxx.is_finite() && sxy.is_finite() { sxy / sxx } else { f64::NAN }
}

fn collapse_replicate_knots(sorted_pts: &[(f64, f64)], eps: f64) -> Vec<(f64, f64)> {
    let mut knots: Vec<(f64, f64)> = Vec::new();
    let mut i = 0_usize;
    while i < sorted_pts.len() {
        let Some(&(x_base, _)) = sorted_pts.get(i) else {
            break;
        };
        let mut sum_x = 0.0_f64;
        let mut sum_y = 0.0_f64;
        let mut count = 0_usize;
        while let Some(&(x, y)) = sorted_pts.get(i) {
            if (x - x_base).abs() <= eps {
                sum_x += x;
                sum_y += y;
                count += 1;
                i += 1;
            } else {
                break;
            }
        }
        if count > 0 {
            knots.push((sum_x / count as f64, sum_y / count as f64));
        }
    }
    knots
}

fn interpolate_y_at_x_knots(knots: &[(f64, f64)], x_target: f64) -> f64 {
    let Some(&(first_x, first_y)) = knots.first() else {
        return f64::NAN;
    };
    if knots.len() == 1 || x_target <= first_x {
        return first_y;
    }
    for pair in knots.windows(2) {
        let (Some(&(x0, y0)), Some(&(x1, y1))) = (pair.first(), pair.get(1)) else {
            continue;
        };
        if x0 <= x_target && x_target <= x1 {
            let dx = x1 - x0;
            if dx.abs() <= 1e-15 {
                return 0.5 * (y0 + y1);
            }
            return y0 + (y1 - y0) * ((x_target - x0) / dx);
        }
    }
    knots.last().map_or(first_y, |&(_, y)| y)
}

fn compute_empirical_slopes(sorted_pts: &[(f64, f64)]) -> (f64, f64, f64) {
    let n = sorted_pts.len();
    if n < 2 {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    if n >= 30 {
        let k = n / 10;
        let mid_start = (n - k) / 2;
        let s_min = sorted_pts.get(..k).map_or(f64::NAN, ols_slope);
        let s_mid = sorted_pts.get(mid_start..mid_start + k).map_or(f64::NAN, ols_slope);
        let s_max = sorted_pts.get(n - k..).map_or(f64::NAN, ols_slope);
        (s_min, s_mid, s_max)
    } else {
        let s_min = sorted_pts.get(..2).map_or(f64::NAN, ols_slope);
        let s_max = sorted_pts.get(n - 2..).map_or(f64::NAN, ols_slope);
        let m = n / 2;
        let mid_slice = if n.is_multiple_of(2) { sorted_pts.get(m - 1..m + 1) } else { sorted_pts.get(m - 1..m + 2) };
        let s_mid = mid_slice.map_or(f64::NAN, ols_slope);
        (s_min, s_mid, s_max)
    }
}

pub(in crate::dsl) fn compute_dataset_stats(points: &[DataPoint], column_titles: &[f64]) -> [f64; 21] {
    let mut title_sum = 0.0_f64;
    let mut title_count = 0_usize;
    for &v in column_titles {
        if v.is_finite() {
            title_sum += v;
            title_count += 1;
        }
    }
    let mean_col_title = if title_count > 0 { title_sum / title_count as f64 } else { f64::NAN };
    let log_mean_col_title = if mean_col_title.is_finite() && mean_col_title > 0.0 { mean_col_title.log10() } else { f64::NAN };

    let mut finite_pts: Vec<(f64, f64)> = points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite()).map(|p| (p.x0(), p.y)).collect();
    if finite_pts.is_empty() {
        return [
            0.0,
            1.0,
            0.0,
            1.0,
            0.5,
            0.5,
            0.0,
            1.0,
            0.5,
            0.5,
            0.0,
            0.5,
            1.0,
            1.0,
            1.0,
            1.0,
            mean_col_title,
            log_mean_col_title,
            f64::NAN,
            f64::NAN,
            f64::NAN,
        ];
    }
    finite_pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let xmin = finite_pts[0].0;
    let xmax = finite_pts[finite_pts.len() - 1].0;
    let mut ymin = finite_pts[0].1;
    let mut ymax = finite_pts[0].1;
    let mut x_at_ymin = finite_pts[0].0;
    let mut x_at_ymax = finite_pts[0].0;
    for &(x, y) in &finite_pts {
        if y < ymin {
            ymin = y;
            x_at_ymin = x;
        }
        if y > ymax {
            ymax = y;
            x_at_ymax = x;
        }
    }
    let eps = 1e-12 * (xmax - xmin).max(1e-12);
    let knots = collapse_replicate_knots(&finite_pts, eps);
    let left_vals: Vec<f64> = finite_pts.iter().filter(|&&(x, _)| (x - xmin).abs() <= eps).map(|&(_, y)| y).collect();
    let right_vals: Vec<f64> = finite_pts.iter().filter(|&&(x, _)| (xmax - x).abs() <= eps).map(|&(_, y)| y).collect();
    let y_at_xmin = if left_vals.is_empty() { finite_pts[0].1 } else { left_vals.iter().sum::<f64>() / left_vals.len() as f64 };
    let y_at_xmax = if right_vals.is_empty() { finite_pts[finite_pts.len() - 1].1 } else { right_vals.iter().sum::<f64>() / right_vals.len() as f64 };
    let xmid = 0.5 * (xmin + xmax);
    let ymid = 0.5 * (ymin + ymax);
    let y_at_xmid = interpolate_y_at_x_knots(&knots, xmid);
    let span = ymax - ymin;
    let sign = if y_at_xmax >= y_at_xmin { 1.0 } else { -1.0 };
    let est_50 = estimate_x_at_ymid(points);
    let x_at_ymid = if est_50.is_finite() { est_50 } else { xmid };
    let (slope_at_xmin, slope_at_xmid, slope_at_xmax) = compute_empirical_slopes(&knots);
    [
        ymin,
        ymax,
        xmin,
        xmax,
        xmid,
        ymid,
        x_at_ymin,
        x_at_ymax,
        x_at_ymid,
        x_at_ymid,
        y_at_xmin,
        y_at_xmid,
        y_at_xmax,
        span,
        sign,
        1.0,
        mean_col_title,
        log_mean_col_title,
        slope_at_xmin,
        slope_at_xmid,
        slope_at_xmax,
    ]
}

pub(in crate::dsl) fn canonicalize_init_expr(
    expr: &mut Expr,
    any_slots: &HashMap<String, (usize, usize)>,
    specific_slots: Option<&HashMap<String, (usize, usize)>>,
) {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Num(_) => {}
            Expr::Ident(name) => {
                let is_shadowed = any_slots.contains_key(name.as_str()) || specific_slots.is_some_and(|m| m.contains_key(name.as_str()));
                if !is_shadowed && let Some(&canon) = INIT_STAT_NAMES.iter().find(|&&s| s.eq_ignore_ascii_case(name)) {
                    *name = canon.to_owned();
                }
            }
            Expr::Unary { rhs, .. } => stack.push(rhs.as_mut()),
            Expr::Binary { lhs, rhs, .. } => {
                stack.push(lhs.as_mut());
                stack.push(rhs.as_mut());
            }
            Expr::Call { args, .. } => {
                for arg in args {
                    stack.push(arg);
                }
            }
            Expr::If { cond, then_br, else_br } => {
                stack.push(cond.as_mut());
                stack.push(then_br.as_mut());
                stack.push(else_br.as_mut());
            }
        }
    }
}

pub(in crate::dsl) fn with_line(mut err: FitError, line_no: usize) -> FitError {
    if let FitError::DslCompileError { line, .. } = &mut err
        && *line <= 1
    {
        *line = line_no;
    }
    err
}

pub(in crate::dsl) fn ensure_no_data_vars(prog: &CompiledProgram, section_name: &str, line_no: usize) -> Result<(), FitError> {
    if prog.code.iter().any(|op| matches!(op, OpCode::LoadPredictor(_) | OpCode::LoadY)) {
        return Err(FitError::DslCompileError { message: format!("{section_name} cannot reference X or Y"), line: line_no, column: 1 });
    }
    Ok(())
}

/// Return `true` when every dataset matching `target` is guaranteed to be matched by at least
/// one filter in `providers` (exact finite/cofinite set coverage over `DatasetFilter`).
fn filter_is_covered_by(target: &DatasetFilter, providers: &[DatasetFilter]) -> bool {
    if providers.contains(&DatasetFilter::Any) {
        return true;
    }
    let mut excludes = providers.iter().filter_map(|p| match p {
        DatasetFilter::Exclude(v) => Some(v.as_slice()),
        _ => None,
    });
    if let Some(first_excl) = excludes.next() {
        let mut missed: Vec<usize> = first_excl.to_vec();
        for excl in excludes {
            missed.retain(|ds| excl.contains(ds));
        }
        for p in providers {
            if let DatasetFilter::Include(inc) = p {
                missed.retain(|ds| !inc.contains(ds));
            }
        }
        return match target {
            DatasetFilter::Any => missed.is_empty(),
            DatasetFilter::Exclude(t) => missed.iter().all(|ds| t.contains(ds)),
            DatasetFilter::Include(t) => t.iter().all(|ds| !missed.contains(ds)),
        };
    }
    let DatasetFilter::Include(target_ids) = target else {
        return false;
    };
    target_ids.iter().all(|ds| providers.iter().any(|p| p.matches(*ds)))
}

struct InitSlotTable {
    any_slots: HashMap<String, (usize, usize)>,
    scoped_slots: HashMap<String, (usize, usize)>,
    slot_filters: Vec<Vec<DatasetFilter>>,
    slot_names: Vec<Vec<String>>,
}

impl InitSlotTable {
    fn new() -> Self {
        Self { any_slots: HashMap::new(), scoped_slots: HashMap::new(), slot_filters: Vec::new(), slot_names: Vec::new() }
    }

    fn lookup_slot(&self, name: &str) -> Option<usize> {
        self.any_slots.get(name).or_else(|| self.scoped_slots.get(name)).map(|&(slot, _)| slot)
    }

    fn covered_specific(&self, filter: &DatasetFilter) -> Option<HashMap<String, (usize, usize)>> {
        if self.scoped_slots.is_empty() {
            return None;
        }
        let mut out = HashMap::new();
        for (name, &(slot, ord)) in &self.scoped_slots {
            if filter_is_covered_by(filter, &self.slot_filters[slot]) {
                out.insert(name.clone(), (slot, ord));
            }
        }
        (!out.is_empty()).then_some(out)
    }

    fn register(&mut self, name: String, canon_param: Option<&str>, filter: &DatasetFilter, rule_idx: usize) -> usize {
        let slot = self.lookup_slot(&name).or_else(|| canon_param.and_then(|c| self.lookup_slot(c))).unwrap_or_else(|| {
            let s = self.slot_filters.len();
            self.slot_filters.push(Vec::new());
            self.slot_names.push(Vec::new());
            s
        });
        if !self.slot_names[slot].iter().any(|existing| existing == &name) {
            self.slot_names[slot].push(name);
        }
        if let Some(canon) = canon_param
            && !self.slot_names[slot].iter().any(|existing| existing == canon)
        {
            self.slot_names[slot].push(canon.to_owned());
        }
        let filters = &mut self.slot_filters[slot];
        if *filter == DatasetFilter::Any {
            filters.clear();
            filters.push(DatasetFilter::Any);
        } else if !filters.contains(&DatasetFilter::Any) && !filters.contains(filter) {
            filters.push(filter.clone());
        }
        let covers_any = filter_is_covered_by(&DatasetFilter::Any, &self.slot_filters[slot]);
        for spelling in &self.slot_names[slot] {
            if covers_any {
                self.scoped_slots.remove(spelling.as_str());
                self.any_slots.insert(spelling.clone(), (slot, rule_idx));
            } else {
                self.scoped_slots.insert(spelling.clone(), (slot, rule_idx));
            }
        }
        slot
    }

    fn slot_count(&self) -> usize {
        self.slot_filters.len()
    }
}

pub(in crate::dsl) fn compile_initial_rules(
    raw_init_lines: Vec<(usize, DatasetFilter, String, Expr)>,
    param_names: &[String],
    param_map: &HashMap<String, usize>,
    total_opcodes: &mut usize,
) -> Result<(Vec<CompiledInitRule>, usize), FitError> {
    if raw_init_lines.is_empty() {
        return Ok((Vec::new(), 0));
    }
    let stat_map: HashMap<String, usize> = INIT_STAT_NAMES.iter().enumerate().map(|(i, &n)| (n.to_owned(), i)).collect();
    let mut slots = InitSlotTable::new();
    let mut compiled = Vec::with_capacity(raw_init_lines.len());

    for (rule_idx, (line_no, filter, name, mut rhs)) in raw_init_lines.into_iter().enumerate() {
        let covered_scoped = slots.covered_specific(&filter);
        let specific = covered_scoped.as_ref();
        canonicalize_init_expr(&mut rhs, &slots.any_slots, specific);
        let resolver = LocalResolver::Scoped { any: &slots.any_slots, specific };
        let remaining = MAX_TOTAL_OPCODES.saturating_sub(*total_opcodes);
        let prog = compile_target_resolved(&rhs, &resolver, &stat_map, remaining).map_err(|e| with_line(e, line_no))?;
        *total_opcodes = total_opcodes.saturating_add(prog.code.len());
        if *total_opcodes > MAX_TOTAL_OPCODES {
            return Err(FitError::DslCompileError {
                message: format!("[InitialValues] exceeds total bytecode budget ({MAX_TOTAL_OPCODES} opcodes)"),
                line: line_no,
                column: 1,
            });
        }
        ensure_no_data_vars(&prog, "[InitialValues]", line_no)?;
        let param_idx = param_map.get(&name).copied().or_else(|| param_names.iter().position(|p| p.eq_ignore_ascii_case(&name)));
        let canon_param = param_idx.and_then(|idx| param_names.get(idx)).map(String::as_str);
        let slot = slots.register(name, canon_param, &filter, rule_idx);
        compiled.push(CompiledInitRule { filter, slot, param_idx, prog });
    }
    Ok((compiled, slots.slot_count()))
}

pub(in crate::dsl) type CompiledTransforms = Vec<(String, usize, CompiledProgram)>;

pub(in crate::dsl) fn compile_transforms(
    raw_transform_lines: Vec<(usize, String, Expr)>,
    param_map: &HashMap<String, usize>,
    total_opcodes: &mut usize,
) -> Result<(CompiledTransforms, usize), FitError> {
    if raw_transform_lines.is_empty() {
        return Ok((Vec::new(), 0));
    }
    let mut local_map: HashMap<String, usize> = HashMap::new();
    let mut compiled = Vec::with_capacity(raw_transform_lines.len());
    for (line_no, name, rhs) in raw_transform_lines {
        let resolver = LocalResolver::Flat(&local_map);
        let remaining = MAX_TOTAL_OPCODES.saturating_sub(*total_opcodes);
        let prog = compile_transform_target_resolved(&rhs, &resolver, param_map, remaining).map_err(|e| with_line(e, line_no))?;
        *total_opcodes = total_opcodes.saturating_add(prog.code.len());
        if *total_opcodes > MAX_TOTAL_OPCODES {
            return Err(FitError::DslCompileError {
                message: format!("[Transforms] exceeds total bytecode budget ({MAX_TOTAL_OPCODES} opcodes)"),
                line: line_no,
                column: 1,
            });
        }
        ensure_no_data_vars(&prog, "[Transforms]", line_no)?;
        let slot = if let Some(&s) = local_map.get(&name) {
            s
        } else {
            let s = local_map.len();
            local_map.insert(name.clone(), s);
            s
        };
        compiled.push((name, slot, prog));
    }
    Ok((compiled, local_map.len()))
}

pub(in crate::dsl) fn expr_references_y(expr: &Expr) -> bool {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Num(_) => {}
            Expr::Ident(n) => {
                if n.eq_ignore_ascii_case("Y") {
                    return true;
                }
            }
            Expr::Unary { rhs, .. } => stack.push(rhs),
            Expr::Binary { lhs, rhs, .. } => {
                stack.push(rhs);
                stack.push(lhs);
            }
            Expr::Call { args, .. } => {
                for a in args {
                    stack.push(a);
                }
            }
            Expr::If { cond, then_br, else_br } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
        }
    }
    false
}

/// Parse a 1-based multi-column predictor identifier (`X1`, `X2`, ..., `x2`) into its
/// zero-based predictor index (`0`, `1`, ...). Returns `None` for `"X"`, `"X0"`, `"X00"`,
/// non-digit suffixes, or integer overflow.
pub(in crate::dsl) fn parse_predictor_index(name: &str) -> Option<usize> {
    let rest = name.strip_prefix(['X', 'x'])?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rest.parse::<usize>().ok()?.checked_sub(1)
}

pub(in crate::dsl) fn is_builtin_constant_or_var(name: &str) -> bool {
    if parse_predictor_index(name).is_some() {
        return true;
    }
    let u = name.to_ascii_uppercase();
    matches!(u.as_str(), "X" | "T" | "Y" | "DS" | "DATASET" | "PI" | "E" | "LN2" | "LN10" | "SQRT2" | "INF" | "NAN")
}

fn collect_free_idents_with_declared_locals(
    expr: &Expr,
    bound_locals: &BTreeSet<String>,
    declared_locals: &HashSet<&str>,
    seen: &mut BTreeSet<String>,
    order: &mut Vec<String>,
) {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Num(_) => {}
            Expr::Ident(name) => {
                if !bound_locals.contains(name)
                    && (!is_builtin_constant_or_var(name) || declared_locals.contains(name.as_str()))
                    && !seen.contains(name)
                {
                    seen.insert(name.clone());
                    order.push(name.clone());
                }
            }
            Expr::Unary { rhs, .. } => stack.push(rhs),
            Expr::Binary { lhs, rhs, .. } => {
                stack.push(rhs);
                stack.push(lhs);
            }
            Expr::Call { args, .. } => {
                for a in args.iter().rev() {
                    stack.push(a);
                }
            }
            Expr::If { cond, then_br, else_br } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
        }
    }
}

pub(in crate::dsl) fn collect_free_idents(expr: &Expr, bound_locals: &BTreeSet<String>, seen: &mut BTreeSet<String>, order: &mut Vec<String>) {
    let empty_declared = HashSet::new();
    collect_free_idents_with_declared_locals(expr, bound_locals, &empty_declared, seen, order);
}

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
    if let Some(ci) = param_names.iter().find(|p| p.eq_ignore_ascii_case(trimmed)) {
        return Ok(ci.as_str());
    }
    Err(FitError::DslCompileError { message: format!("Unknown parameter `{trimmed}` in [Constraints]"), line: line_no, column: 1 })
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
    let rest_lower = rest_words.join(" ").to_ascii_lowercase();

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
    let prose_cmp = rest_lower
        .strip_prefix("must be greater than or equal to ")
        .map(|rhs| (RelCmpOp::Ge, rhs))
        .or_else(|| rest_lower.strip_prefix("must be greater than ").map(|rhs| (RelCmpOp::Gt, rhs)))
        .or_else(|| rest_lower.strip_prefix("must be less than or equal to ").map(|rhs| (RelCmpOp::Le, rhs)))
        .or_else(|| rest_lower.strip_prefix("must be less than ").map(|rhs| (RelCmpOp::Lt, rhs)))
        .or_else(|| rest_lower.strip_prefix("must be >=").map(|rhs| (RelCmpOp::Ge, rhs)))
        .or_else(|| rest_lower.strip_prefix("must be >").map(|rhs| (RelCmpOp::Gt, rhs)))
        .or_else(|| rest_lower.strip_prefix("must be <=").map(|rhs| (RelCmpOp::Le, rhs)))
        .or_else(|| rest_lower.strip_prefix("must be <").map(|rhs| (RelCmpOp::Lt, rhs)));
    if let Some((op, rhs_lower)) = prose_cmp {
        let param = resolve_constraint_param(first, param_names, line_no)?;
        let rhs_trim = rhs_lower.trim();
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
    let eps = (1e-12 * v.abs()).max(1e-15);
    let cand = v + eps;
    if cand > v && cand.is_finite() { cand } else { v.next_up() }
}

fn nudge_strict_upper(v: f64) -> f64 {
    let eps = (1e-12 * v.abs()).max(1e-15);
    let cand = v - eps;
    if cand < v && cand.is_finite() { cand } else { v.next_down() }
}

fn effective_box_bounds(lower: Option<(f64, bool)>, upper: Option<(f64, bool)>) -> (Option<f64>, Option<f64>) {
    let mut lo_eff = lower.map(|(v, strict)| if strict { nudge_strict_lower(v) } else { v });
    let mut hi_eff = upper.map(|(v, strict)| if strict { nudge_strict_upper(v) } else { v });
    // If an open interval `(lo, hi)` is narrower than `1e-15` (e.g. `0 < K < 1e-16`), fall back
    // to minimal IEEE-754 inward nudges so the valid open interval stays feasible.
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
            let (lower_bound, upper_bound) = effective_box_bounds(acc.lower, acc.upper);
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

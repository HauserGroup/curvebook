//! DSL line continuation, dataset prefix filters, statement parsing, and branch resolution.
//!
//! References:
//! - Aho, A. V., Lam, M. S., Sethi, R. & Ullman, J. D. (2006). *Compilers: Principles, Techniques, and
//!   Tools*, 2nd ed. Addison-Wesley.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::dsl::ast::{BinaryOp, DatasetFilter, DslCompileWarning, DslEquationKind, DslWarningKind, Expr};
use crate::dsl::limits::{
    MAX_DATASET_CLASSES, MAX_DATASET_EXPANSION, MAX_DSL_LINES, MAX_FILTER_CLASS_MATCHES, MAX_TOTAL_DATASET_INDICES, MAX_TOTAL_OPCODES,
};
use crate::dsl::parser::parse_expr_collecting_locs;
use crate::error::FitError;

use super::init_stats::{collect_free_idents_with_declared_locals, expr_references_y, is_builtin_constant_or_var, parse_predictor_index};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OdeDerivativeLhs {
    DyDx,
    DyDt,
    YPrime { uses_t_axis: bool },
}

impl OdeDerivativeLhs {
    pub(in crate::dsl) const fn uses_t_axis(self) -> bool {
        matches!(self, Self::DyDt | Self::YPrime { uses_t_axis: true })
    }
}

pub(crate) fn classify_ode_derivative_lhs(lhs_upper: &str) -> Option<OdeDerivativeLhs> {
    match lhs_upper {
        "DY/DX" | "D(Y,X)" => Some(OdeDerivativeLhs::DyDx),
        "DY/DT" | "D(Y,T)" => Some(OdeDerivativeLhs::DyDt),
        "Y'" | "Y'(X)" => Some(OdeDerivativeLhs::YPrime { uses_t_axis: false }),
        "Y'(T)" => Some(OdeDerivativeLhs::YPrime { uses_t_axis: true }),
        _ => None,
    }
}

pub(crate) struct PreprocessedDslLine {
    pub(crate) line_no: usize,
    pub(crate) section: DslSection,
    pub(crate) filter: DatasetFilter,
    pub(crate) body: String,
    pub(crate) col_offset: usize,
}

/// Shared DSL line-continuation, comment-stripping (`#` / `;`), section-header, and dataset-prefix
/// pre-pass used by both `CompiledDslModel::compile` (`strict = true`) and TeX formatting (`strict = false`).
pub(crate) fn preprocess_dsl_source(
    source: &str,
    mut initial_hints: Option<&mut HashMap<String, f64>>,
    strict: bool,
) -> Result<Vec<PreprocessedDslLine>, FitError> {
    let logical_lines = join_continued_lines(source)?;
    let mut section = DslSection::Equation;
    let mut in_unknown_section = false;
    let mut total_dataset_indices = 0_usize;
    let mut out = Vec::new();
    for (line_no, raw_line) in &logical_lines {
        let line_no = *line_no;
        let trimmed = strip_comment_opt(raw_line, line_no, initial_hints.as_deref_mut())?;
        if trimmed.is_empty() {
            continue;
        }
        if strict {
            if let Some(next_section) = parse_section_header(trimmed, line_no)? {
                section = next_section;
                continue;
            }
        } else if trimmed.starts_with('[') && trimmed.ends_with(']') {
            match parse_section_header(trimmed, line_no) {
                Ok(Some(next_section)) => {
                    section = next_section;
                    in_unknown_section = false;
                }
                _ => {
                    in_unknown_section = true;
                }
            }
            continue;
        }
        if in_unknown_section {
            continue;
        }
        if section == DslSection::Constraints {
            if strict && trimmed.starts_with('<') {
                return Err(FitError::DslCompileError {
                    message: "Dataset selectors are not supported in [Constraints]".to_owned(),
                    line: line_no,
                    column: 1,
                });
            }
            let col_offset = byte_offset_in_line(raw_line, trimmed);
            out.push(PreprocessedDslLine { line_no, section, filter: DatasetFilter::Any, body: trimmed.to_owned(), col_offset });
            continue;
        }
        let (filter, rest) = if strict {
            parse_dataset_prefix(trimmed, line_no)?
        } else {
            parse_dataset_prefix(trimmed, line_no).unwrap_or((DatasetFilter::Any, trimmed))
        };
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
        let body = rest.trim();
        if body.is_empty() {
            continue;
        }
        let col_offset = byte_offset_in_line(raw_line, body);
        out.push(PreprocessedDslLine { line_no, section, filter, body: body.to_owned(), col_offset });
    }
    Ok(out)
}

fn strip_comment_opt<'a>(line: &'a str, line_no: usize, hints: Option<&mut HashMap<String, f64>>) -> Result<&'a str, FitError> {
    let trimmed = line.trim();
    if let Some((before, after)) = trimmed.split_once('#').into_iter().chain(trimmed.split_once(';')).min_by_key(|(before, _)| before.len()) {
        if let Some(hints) = hints {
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

fn parse_ds_token(tok: &str, line_no: usize) -> Result<usize, FitError> {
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
        if let Some(ode_lhs) = classify_ode_derivative_lhs(&lhs_upper) {
            let rhs = parse_expr_collecting_locs(rhs_s, line_no, rhs_offset, ident_locs.as_deref_mut())?;
            return Ok(ParsedStatement::OdeDerivative { rhs, uses_t_axis: ode_lhs.uses_t_axis() });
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

fn expr_ast_nodes(expr: &Expr) -> usize {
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
    pub(in crate::dsl) fn target_expr_for_kind(&self, kind: DslEquationKind, eq_items: &[Self], local_indices: &[usize]) -> Option<(&Expr, bool)> {
        match (kind, self) {
            (DslEquationKind::OdeFirstOrder, Self::TargetOde { rhs, .. }) => Some((rhs, false)),
            (DslEquationKind::Implicit, Self::TargetImplicitDiff { diff, .. }) => Some((diff, false)),
            (DslEquationKind::Implicit, Self::TargetExplicit { expr, .. }) => Some((expr, true)),
            (DslEquationKind::Implicit, Self::TargetBare { expr, .. }) => Some((expr, !branch_target_depends_on_y(eq_items, local_indices, expr))),
            (DslEquationKind::Explicit, Self::TargetBare { expr, .. } | Self::TargetExplicit { expr, .. }) => Some((expr, false)),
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
        if eq_items[b.item_idx].target_expr_for_kind(final_kind, &eq_items, &b.local_indices).is_some() {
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

#[cfg(test)]
#[path = "filters_tests.rs"]
mod filters_tests;

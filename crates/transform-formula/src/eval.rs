//! Vectorized and scalar formula evaluation over `DataSheet`, `MultipleVariablesTable`, and
//! `InfoSheet` constants (`docs/implementation/data-tables-and-transforms.md` §4.1).

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use curvebook_doc::{DataSheet, InfoSheet};

use super::agg::try_eval_aggregate_call;
use super::builtins::{apply_binary, apply_unary, eval_scalar_call, math_constant, reserved_literal, try_eval_special_call};
pub(crate) use super::builtins::{is_builtin_constant, is_math_constant};
use super::context::IndexedTableEvalContext;
pub(crate) use super::context::{ColumnTitleIndex, resolve_ident_mv_titles, resolve_mv_titles};
pub use super::context::{
    FORMULA_CANCEL_CHECK_INTERVAL, FormulaContext, FormulaEvalBudget, FormulaValue, MAX_FORMULA_ROW_OPS, MAX_MATERIALIZED_TEXT_BYTES,
    MultipleVariablesContext, ScalarEnv, TableEvalContext,
};
use super::window::try_eval_window_call;
use curvebook_transform_core::TransformError;

use crate::parser::{BinaryOp, Expr, FrameBound, UnaryOp, VarRef, WindowSpec, parse_formula};

pub(super) fn broadcast_formula_value(
    val: FormulaValue,
    n: usize,
    charge_broadcast_ops: bool,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    if let FormulaValue::Text(ref s) = val {
        let total_bytes = s.len().saturating_mul(n);
        if total_bytes > 0 {
            let remaining_bytes = rt.remaining_text_bytes();
            if total_bytes > remaining_bytes {
                return Err(TransformError::InvalidSpec {
                    message: format!(
                        "formula text broadcast ({} bytes across {n} rows = {total_bytes} bytes) exceeds remaining text memory budget ({remaining_bytes} of {} bytes)",
                        s.len(),
                        rt.max_text_bytes()
                    ),
                });
            }
            rt.charge_text_bytes(total_bytes)?;
        }
    }
    if charge_broadcast_ops && n > 1 {
        rt.charge_ops(n)?;
    }
    Ok(vec![val; n])
}

/// Typed runtime value produced by evaluating a formula expression.
/// Parse and evaluate a formula string against a [`DataSheet`] (and optional [`InfoSheet`]).
pub fn evaluate_formula_for_sheet(formula: &str, sheet: &DataSheet, info_sheet: Option<&InfoSheet>) -> Result<Vec<FormulaValue>, TransformError> {
    let expr = parse_formula(formula)?;
    let ctx = IndexedTableEvalContext::new(sheet, info_sheet);
    eval_column_expr(&expr, &ctx)
}

/// Evaluate a parsed [`Expr`] in a scalar (`row_count = 1`) environment.
pub fn eval_scalar_expr(expr: &Expr, ctx: &dyn FormulaContext) -> Result<FormulaValue, TransformError> {
    let vals = eval_column_expr(expr, ctx)?;
    Ok(vals.into_iter().next().unwrap_or(FormulaValue::Missing))
}

/// Evaluate a parsed [`Expr`] in a scalar (`row_count = 1`) environment while threading a
/// persistent `rng_counter` so repeated per-cell `gauss()` / `rnd()` calls draw independent values
/// (`CB-1231`) without paying the full `estimate_formula_row_ops` AST walk per cell (`CB-1229`).
pub fn eval_scalar_expr_with_rng(expr: &Expr, ctx: &dyn FormulaContext, rng_counter: &mut u64) -> Result<FormulaValue, TransformError> {
    ctx.validate_context()?;
    let mut budget = FormulaEvalBudget::default();
    let rc = {
        let mut rt = EvalRuntime::new_with_rng(None, &mut budget, *rng_counter);
        let rc = eval_column_expr_shared_with_runtime(expr, ctx, &mut rt)?;
        *rng_counter = rt.rng_counter;
        rc
    };
    let val = match Rc::try_unwrap(rc) {
        Ok(vals) => vals.into_iter().next().unwrap_or(FormulaValue::Missing),
        Err(shared) => shared.first().cloned().unwrap_or(FormulaValue::Missing),
    };
    Ok(val)
}

fn normalize_col_len(mut vals: Vec<FormulaValue>, n: usize) -> Vec<FormulaValue> {
    vals.resize(n, FormulaValue::Missing);
    vals
}

/// Conservatively estimate aggregate row-level operations for evaluating `expr` over `row_count` rows.
///
/// Counts every column-producing or column-consuming AST operation (`Unary`, `Binary`, `Call`,
/// `WindowCall`, and non-scalar `Var` references) iteratively, multiplies by `row_count`, and adds
/// `O(N * ceil(log2(N)))` sort work for 1-argument `rank`/`dense_rank` calls and
/// `O(N * ceil(log2(N)) * K)` key-comparison work for every `WindowCall` carrying `K` `ORDER BY`
/// keys using saturating arithmetic so oversized formulas can be rejected before allocation.
#[must_use]
pub fn estimate_formula_row_ops(expr: &Expr, row_count: usize) -> usize {
    if row_count == 0 {
        return 0;
    }
    let mut op_nodes = 0_usize;
    let mut extra_ops = 0_usize;
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Number(_) | Expr::Text(_) => {}
            Expr::Var(vref) => {
                let is_non_scalar = match vref {
                    VarRef::InfoConstant(_) => false,
                    VarRef::Ident(name) => !is_builtin_constant(name),
                    VarRef::RowOneBased | VarRef::IndexZeroBased | VarRef::ColumnByIndex(_) | VarRef::ColumnByName(_) | VarRef::Bracketed(_) => true,
                };
                if is_non_scalar {
                    op_nodes = op_nodes.saturating_add(1);
                }
            }
            Expr::Unary { expr: inner, .. } => {
                op_nodes = op_nodes.saturating_add(1);
                stack.push(inner);
            }
            Expr::Binary { left, right, .. } => {
                op_nodes = op_nodes.saturating_add(1);
                stack.push(left);
                stack.push(right);
            }
            Expr::Call { name, args } => {
                op_nodes = op_nodes.saturating_add(1);
                if args.len() == 1 && row_count > 1 && (name.eq_ignore_ascii_case("rank") || name.eq_ignore_ascii_case("dense_rank")) {
                    let log2_ceil = (usize::BITS - (row_count - 1).leading_zeros()) as usize;
                    extra_ops = extra_ops.saturating_add(row_count.saturating_mul(log2_ceil));
                }
                for arg in args {
                    stack.push(arg);
                }
            }
            Expr::WindowCall { name, args, filter, window } => {
                op_nodes = op_nodes.saturating_add(1);
                if args.len() == 1 && row_count > 1 && (name.eq_ignore_ascii_case("rank") || name.eq_ignore_ascii_case("dense_rank")) {
                    let log2_ceil = (usize::BITS - (row_count - 1).leading_zeros()) as usize;
                    extra_ops = extra_ops.saturating_add(row_count.saturating_mul(log2_ceil));
                }
                for arg in args {
                    stack.push(arg);
                }
                if let Some(f) = filter {
                    stack.push(f);
                }
                if let Some(w) = window {
                    if !w.order_by.is_empty() && row_count > 1 {
                        let log2_ceil = (usize::BITS - (row_count - 1).leading_zeros()) as usize;
                        let sort_ops = row_count.saturating_mul(log2_ceil).saturating_mul(w.order_by.len());
                        extra_ops = extra_ops.saturating_add(sort_ops);
                    }
                    for p in &w.partition_by {
                        stack.push(p);
                    }
                    for o in &w.order_by {
                        stack.push(&o.expr);
                    }
                    if let Some(frame) = &w.frame {
                        if let FrameBound::Preceding(e) | FrameBound::Following(e) = &frame.start {
                            stack.push(e);
                        }
                        if let FrameBound::Preceding(e) | FrameBound::Following(e) = &frame.end {
                            stack.push(e);
                        }
                    }
                }
            }
        }
    }
    op_nodes.saturating_mul(row_count).saturating_add(extra_ops)
}

/// Evaluate a parsed [`Expr`] across every row `0..ctx.row_count()` in `O(N)` vectorized passes.
pub fn eval_column_expr(expr: &Expr, ctx: &dyn FormulaContext) -> Result<Vec<FormulaValue>, TransformError> {
    eval_column_expr_cancellable(expr, ctx, None)
}

/// Evaluate a parsed [`Expr`] across every row `0..ctx.row_count()` with aggregate work-budget
/// enforcement, per-evaluation source-column caching, and cooperative cancellation polling.
pub fn eval_column_expr_cancellable(
    expr: &Expr,
    ctx: &dyn FormulaContext,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let mut budget = FormulaEvalBudget::default();
    eval_column_expr_with_budget(expr, ctx, cancelled, &mut budget)
}

#[cfg(test)]
fn eval_column_expr_with_limit(
    expr: &Expr,
    ctx: &dyn FormulaContext,
    max_ops: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let mut budget = FormulaEvalBudget::new(max_ops, MAX_MATERIALIZED_TEXT_BYTES);
    eval_column_expr_with_budget(expr, ctx, cancelled, &mut budget)
}

/// Evaluate a parsed [`Expr`] across every row `0..ctx.row_count()` against a shared
/// [`FormulaEvalBudget`], enforcing cumulative row-operation and retained text-byte limits
/// alongside cooperative cancellation polling.
pub fn eval_column_expr_with_budget(
    expr: &Expr,
    ctx: &dyn FormulaContext,
    cancelled: Option<&AtomicBool>,
    budget: &mut FormulaEvalBudget,
) -> Result<Vec<FormulaValue>, TransformError> {
    let mut rng_counter = 0_u64;
    eval_column_expr_with_rng(expr, ctx, cancelled, budget, &mut rng_counter)
}

/// Evaluate a parsed [`Expr`] across every row `0..ctx.row_count()`, threading a persistent
/// `rng_counter` across columns so multi-column `gauss()` / `rnd()` evaluations advance one
/// deterministic stream (`CB-1229`, `CB-1231`).
pub fn eval_column_expr_with_rng(
    expr: &Expr,
    ctx: &dyn FormulaContext,
    cancelled: Option<&AtomicBool>,
    budget: &mut FormulaEvalBudget,
    rng_counter: &mut u64,
) -> Result<Vec<FormulaValue>, TransformError> {
    ctx.validate_context()?;
    if cancelled.is_some_and(|flag| flag.load(AtomicOrdering::Relaxed)) {
        return Err(TransformError::Cancelled);
    }
    let estimated = estimate_formula_row_ops(expr, ctx.row_count());
    let projected_ops = budget.ops_used().saturating_add(estimated);
    if projected_ops > budget.max_row_ops {
        return Err(TransformError::FormulaWorkLimitExceeded { ops: projected_ops, limit: budget.max_row_ops });
    }
    let (rc, expr_charged_text_bytes) = {
        let mut rt = EvalRuntime::new_with_rng(cancelled, budget, *rng_counter);
        rt.check_cancelled()?;
        let rc = eval_column_expr_shared_with_runtime(expr, ctx, &mut rt)?;
        *rng_counter = rt.rng_counter;
        let charged = rt.expr_charged_text_bytes;
        (rc, charged)
    };
    let values = Rc::try_unwrap(rc).unwrap_or_else(|shared| (*shared).clone());
    let retained_text_bytes = values.iter().fold(0usize, |acc, v| match v {
        FormulaValue::Text(s) => acc.saturating_add(s.len()),
        _ => acc,
    });
    budget.charge_text_bytes(retained_text_bytes.saturating_sub(expr_charged_text_bytes))?;
    Ok(values)
}

pub(super) type SharedValues = Rc<Vec<FormulaValue>>;

pub(super) struct EvalRuntime<'a> {
    pub(super) rng_counter: u64,
    col_cache: HashMap<usize, SharedValues>,
    x_col_cache: Option<SharedValues>,
    pub(super) budget: &'a mut FormulaEvalBudget,
    expr_charged_text_bytes: usize,
    cancelled: Option<&'a AtomicBool>,
}

impl<'a> EvalRuntime<'a> {
    fn new_with_rng(cancelled: Option<&'a AtomicBool>, budget: &'a mut FormulaEvalBudget, rng_counter: u64) -> Self {
        Self { rng_counter, col_cache: HashMap::new(), x_col_cache: None, budget, expr_charged_text_bytes: 0, cancelled }
    }

    #[cfg(test)]
    pub(super) fn new_for_test(budget: &'a mut FormulaEvalBudget) -> Self {
        Self::new_with_rng(None, budget, 0)
    }

    pub(super) fn remaining_ops(&self) -> usize {
        self.budget.remaining_ops()
    }

    pub(super) fn check_cancelled(&self) -> Result<(), TransformError> {
        curvebook_transform_core::check_cancelled(self.cancelled)
    }

    pub(super) fn check_cancelled_periodic(&self, idx: usize) -> Result<(), TransformError> {
        if idx.is_multiple_of(FORMULA_CANCEL_CHECK_INTERVAL) {
            self.check_cancelled()?;
        }
        Ok(())
    }

    pub(super) fn charge_ops(&mut self, ops: usize) -> Result<(), TransformError> {
        self.check_cancelled()?;
        self.budget.charge_ops(ops)
    }

    pub(super) fn charge_text_bytes(&mut self, bytes: usize) -> Result<(), TransformError> {
        if bytes == 0 {
            return Ok(());
        }
        self.budget.charge_text_bytes(bytes)?;
        self.expr_charged_text_bytes = self.expr_charged_text_bytes.saturating_add(bytes);
        Ok(())
    }

    pub(super) fn remaining_text_bytes(&self) -> usize {
        self.budget.max_text_bytes.saturating_sub(self.budget.text_bytes_used())
    }

    pub(super) fn max_text_bytes(&self) -> usize {
        self.budget.max_text_bytes
    }

    fn load_column(&mut self, col_idx: usize, n: usize, ctx: &dyn FormulaContext) -> Result<Option<Rc<Vec<FormulaValue>>>, TransformError> {
        if let Some(cached) = self.col_cache.get(&col_idx) {
            return Ok(Some(Rc::clone(cached)));
        }
        self.charge_ops(n)?;
        let Some(vals) = ctx.column_values(col_idx) else {
            return Ok(None);
        };
        let rc = Rc::new(normalize_col_len(vals, n));
        self.col_cache.insert(col_idx, Rc::clone(&rc));
        Ok(Some(rc))
    }

    fn load_x_column(&mut self, n: usize, ctx: &dyn FormulaContext) -> Result<Option<Rc<Vec<FormulaValue>>>, TransformError> {
        if let Some(cached) = &self.x_col_cache
            && cached.len() == n
        {
            return Ok(Some(Rc::clone(cached)));
        }
        let Some(xs) = ctx.resolve_x_column_checked()? else {
            return Ok(None);
        };
        self.charge_ops(n)?;
        let rc = Rc::new(normalize_col_len(xs, n));
        self.x_col_cache = Some(Rc::clone(&rc));
        Ok(Some(rc))
    }
}

pub(super) enum EvalSlot {
    Scalar(FormulaValue),
    Column(Vec<FormulaValue>),
    SharedColumn(Rc<Vec<FormulaValue>>),
}

impl EvalSlot {
    fn into_shared_column(self, n: usize, rt: &mut EvalRuntime<'_>) -> Result<Rc<Vec<FormulaValue>>, TransformError> {
        match self {
            Self::SharedColumn(rc) if rc.len() == n => Ok(rc),
            Self::SharedColumn(rc) => Ok(Rc::new(normalize_col_len((*rc).clone(), n))),
            Self::Column(col) => Ok(Rc::new(normalize_col_len(col, n))),
            Self::Scalar(v) => Ok(Rc::new(broadcast_formula_value(v, n, true, rt)?)),
        }
    }
}

enum EvalStep<'a> {
    Visit(&'a Expr),
    ApplyUnary(UnaryOp),
    ApplyBinary(BinaryOp),
}

pub(super) fn eval_column_expr_shared_with_runtime(
    expr: &Expr,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Rc<Vec<FormulaValue>>, TransformError> {
    let n = ctx.row_count();
    eval_expr_slot_with_runtime(expr, ctx, rt)?.into_shared_column(n, rt)
}

pub(super) fn eval_expr_slot_with_runtime(expr: &Expr, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<EvalSlot, TransformError> {
    let n = ctx.row_count();
    let mut steps = vec![EvalStep::Visit(expr)];
    let mut stack: Vec<EvalSlot> = Vec::new();
    while let Some(step) = steps.pop() {
        rt.check_cancelled()?;
        match step {
            EvalStep::Visit(node) => match node {
                Expr::Number(v) => stack.push(EvalSlot::Scalar(FormulaValue::from_f64(*v))),
                Expr::Text(s) => stack.push(EvalSlot::Scalar(FormulaValue::Text(s.clone()))),
                Expr::Var(vref) => stack.push(eval_var_ref(vref, ctx, rt)?),
                Expr::Unary { op, expr: inner } => {
                    steps.push(EvalStep::ApplyUnary(*op));
                    steps.push(EvalStep::Visit(inner));
                }
                Expr::Binary { op, left, right } => {
                    steps.push(EvalStep::ApplyBinary(*op));
                    steps.push(EvalStep::Visit(right));
                    steps.push(EvalStep::Visit(left));
                }
                Expr::Call { name, args } => stack.push(EvalSlot::Column(eval_windowed_call(name, args, None, None, ctx, rt)?)),
                Expr::WindowCall { name, args, filter, window } => {
                    stack.push(EvalSlot::Column(eval_windowed_call(name, args, filter.as_deref(), window.as_ref(), ctx, rt)?));
                }
            },
            EvalStep::ApplyUnary(op) => {
                let slot = stack.pop().ok_or_else(|| TransformError::InvalidSpec { message: String::from("formula evaluation stack underflow") })?;
                match slot {
                    EvalSlot::Scalar(v) => {
                        rt.charge_ops(1)?;
                        stack.push(EvalSlot::Scalar(apply_unary(op, &v)));
                    }
                    EvalSlot::Column(mut col) => {
                        col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, v) in col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            *v = apply_unary(op, v);
                        }
                        stack.push(EvalSlot::Column(col));
                    }
                    EvalSlot::SharedColumn(rc) => {
                        rt.charge_ops(n)?;
                        let mut out = Vec::with_capacity(n);
                        for r in 0..n {
                            rt.check_cancelled_periodic(r)?;
                            let v = rc.get(r).unwrap_or(&FormulaValue::Missing);
                            out.push(apply_unary(op, v));
                        }
                        stack.push(EvalSlot::Column(out));
                    }
                }
            }
            EvalStep::ApplyBinary(op) => {
                let rhs = stack.pop().ok_or_else(|| TransformError::InvalidSpec { message: String::from("formula evaluation stack underflow") })?;
                let lhs = stack.pop().ok_or_else(|| TransformError::InvalidSpec { message: String::from("formula evaluation stack underflow") })?;
                let out = match (lhs, rhs) {
                    (EvalSlot::Scalar(a), EvalSlot::Scalar(b)) => {
                        rt.charge_ops(1)?;
                        EvalSlot::Scalar(apply_binary(op, &a, &b))
                    }
                    (EvalSlot::Column(mut col), EvalSlot::Scalar(b)) => {
                        col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, a) in col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            *a = apply_binary(op, a, &b);
                        }
                        EvalSlot::Column(col)
                    }
                    (EvalSlot::SharedColumn(rc), EvalSlot::Scalar(b)) => {
                        rt.charge_ops(n)?;
                        let mut out = Vec::with_capacity(n);
                        for r in 0..n {
                            rt.check_cancelled_periodic(r)?;
                            let a = rc.get(r).unwrap_or(&FormulaValue::Missing);
                            out.push(apply_binary(op, a, &b));
                        }
                        EvalSlot::Column(out)
                    }
                    (EvalSlot::Scalar(a), EvalSlot::Column(mut col)) => {
                        col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, b) in col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            *b = apply_binary(op, &a, b);
                        }
                        EvalSlot::Column(col)
                    }
                    (EvalSlot::Scalar(a), EvalSlot::SharedColumn(rc)) => {
                        rt.charge_ops(n)?;
                        let mut out = Vec::with_capacity(n);
                        for r in 0..n {
                            rt.check_cancelled_periodic(r)?;
                            let b = rc.get(r).unwrap_or(&FormulaValue::Missing);
                            out.push(apply_binary(op, &a, b));
                        }
                        EvalSlot::Column(out)
                    }
                    (EvalSlot::Column(mut lhs_col), EvalSlot::Column(rhs_col)) => {
                        lhs_col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, a) in lhs_col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            let b = rhs_col.get(r).unwrap_or(&FormulaValue::Missing);
                            *a = apply_binary(op, a, b);
                        }
                        EvalSlot::Column(lhs_col)
                    }
                    (EvalSlot::Column(mut lhs_col), EvalSlot::SharedColumn(rhs_rc)) => {
                        lhs_col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, a) in lhs_col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            let b = rhs_rc.get(r).unwrap_or(&FormulaValue::Missing);
                            *a = apply_binary(op, a, b);
                        }
                        EvalSlot::Column(lhs_col)
                    }
                    (EvalSlot::SharedColumn(lhs_rc), EvalSlot::Column(mut rhs_col)) => {
                        rhs_col.resize(n, FormulaValue::Missing);
                        rt.charge_ops(n)?;
                        for (r, b) in rhs_col.iter_mut().enumerate() {
                            rt.check_cancelled_periodic(r)?;
                            let a = lhs_rc.get(r).unwrap_or(&FormulaValue::Missing);
                            *b = apply_binary(op, a, b);
                        }
                        EvalSlot::Column(rhs_col)
                    }
                    (EvalSlot::SharedColumn(lhs_rc), EvalSlot::SharedColumn(rhs_rc)) => {
                        rt.charge_ops(n)?;
                        let mut out = Vec::with_capacity(n);
                        for r in 0..n {
                            rt.check_cancelled_periodic(r)?;
                            let a = lhs_rc.get(r).unwrap_or(&FormulaValue::Missing);
                            let b = rhs_rc.get(r).unwrap_or(&FormulaValue::Missing);
                            out.push(apply_binary(op, a, b));
                        }
                        EvalSlot::Column(out)
                    }
                };
                stack.push(out);
            }
        }
    }
    stack.pop().ok_or_else(|| TransformError::InvalidSpec { message: String::from("formula evaluation produced no result") })
}

fn eval_var_ref(vref: &VarRef, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<EvalSlot, TransformError> {
    let n = ctx.row_count();
    match vref {
        VarRef::RowOneBased => {
            if n == 1
                && let Some(v) = ctx.resolve_scalar("$row")
            {
                return Ok(EvalSlot::Scalar(v));
            }
            rt.charge_ops(n)?;
            let mut out = Vec::with_capacity(n);
            for r in 1..=n {
                rt.check_cancelled_periodic(r)?;
                #[allow(clippy::cast_precision_loss)]
                out.push(FormulaValue::Number(r as f64));
            }
            Ok(EvalSlot::Column(out))
        }
        VarRef::IndexZeroBased => {
            if n == 1
                && let Some(v) = ctx.resolve_scalar("$index")
            {
                return Ok(EvalSlot::Scalar(v));
            }
            rt.charge_ops(n)?;
            let mut out = Vec::with_capacity(n);
            for r in 0..n {
                rt.check_cancelled_periodic(r)?;
                #[allow(clippy::cast_precision_loss)]
                out.push(FormulaValue::Number(r as f64));
            }
            Ok(EvalSlot::Column(out))
        }
        VarRef::ColumnByIndex(idx) => {
            rt.load_column(*idx, n, ctx)?.map(EvalSlot::SharedColumn).ok_or_else(|| TransformError::UnknownVariable { name: format!("col({idx})") })
        }
        VarRef::ColumnByName(name) => {
            if name.trim().eq_ignore_ascii_case("x")
                && let Some(xs) = rt.load_x_column(n, ctx)?
            {
                return Ok(EvalSlot::SharedColumn(xs));
            }
            if let Some(idx) = ctx.resolve_column_index(name)
                && let Some(vals) = rt.load_column(idx, n, ctx)?
            {
                return Ok(EvalSlot::SharedColumn(vals));
            }
            Err(TransformError::UnknownVariable { name: name.clone() })
        }
        VarRef::InfoConstant(key) => {
            let v = ctx.resolve_info_constant(key).ok_or_else(|| TransformError::UnknownVariable { name: format!("Info(\"{key}\")") })?;
            Ok(EvalSlot::Scalar(v))
        }
        VarRef::Bracketed(name) => {
            if let Some(idx) = ctx.resolve_column_index(name)
                && let Some(vals) = rt.load_column(idx, n, ctx)?
            {
                return Ok(EvalSlot::SharedColumn(vals));
            }
            if name.trim().eq_ignore_ascii_case("x")
                && let Some(xs) = rt.load_x_column(n, ctx)?
            {
                return Ok(EvalSlot::SharedColumn(xs));
            }
            if let Some(v) = ctx.resolve_info_constant(name) {
                return Ok(EvalSlot::Scalar(v));
            }
            if let Some(v) = ctx.resolve_scalar(name) {
                return Ok(EvalSlot::Scalar(v));
            }
            Err(TransformError::UnknownVariable { name: name.clone() })
        }
        VarRef::Ident(name) => resolve_ident_var(name, ctx, rt),
    }
}

fn resolve_ident_var(name: &str, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<EvalSlot, TransformError> {
    let n = ctx.row_count();
    let trimmed = name.trim();
    if let Some(v) = ctx.resolve_scalar(trimmed) {
        return Ok(EvalSlot::Scalar(v));
    }
    if let Some(c) = reserved_literal(trimmed) {
        return Ok(EvalSlot::Scalar(c));
    }
    if trimmed.eq_ignore_ascii_case("null") {
        if let Some(idx) = ctx.resolve_column_index_exact(trimmed)
            && let Some(vals) = rt.load_column(idx, n, ctx)?
        {
            return Ok(EvalSlot::SharedColumn(vals));
        }
        return Ok(EvalSlot::Scalar(FormulaValue::Missing));
    }
    if is_math_constant(trimmed) {
        if let Some(idx) = ctx.resolve_column_index_exact(trimmed)
            && let Some(vals) = rt.load_column(idx, n, ctx)?
        {
            return Ok(EvalSlot::SharedColumn(vals));
        }
        if let Some(c) = math_constant(trimmed) {
            return Ok(EvalSlot::Scalar(c));
        }
        if let Some(v) = ctx.resolve_info_constant(trimmed) {
            return Ok(EvalSlot::Scalar(v));
        }
        return Err(TransformError::UnknownVariable { name: name.to_owned() });
    }
    if trimmed.eq_ignore_ascii_case("x")
        && let Some(xs) = rt.load_x_column(n, ctx)?
    {
        return Ok(EvalSlot::SharedColumn(xs));
    }
    if let Some(idx) = ctx.resolve_column_index(trimmed)
        && let Some(vals) = rt.load_column(idx, n, ctx)?
    {
        return Ok(EvalSlot::SharedColumn(vals));
    }
    if let Some(v) = ctx.resolve_info_constant(trimmed) {
        return Ok(EvalSlot::Scalar(v));
    }
    Err(TransformError::UnknownVariable { name: name.to_owned() })
}

fn eval_windowed_call(
    name: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    rt.check_cancelled()?;
    let lower = name.to_ascii_lowercase();
    let has_clauses = filter.is_some() || window.is_some();

    if !has_clauses && let Some(res) = try_eval_special_call(&lower, args, ctx, rt)? {
        return Ok(res);
    }
    if let Some(res) = try_eval_aggregate_call(&lower, args, filter, window, ctx, rt)? {
        return Ok(res);
    }
    if let Some(res) = try_eval_window_call(&lower, args, filter, window, ctx, rt)? {
        return Ok(res);
    }
    if has_clauses {
        return Err(TransformError::InvalidSpec { message: format!("function `{lower}` does not support `OVER` or `WHERE`/`FILTER` clauses") });
    }
    eval_scalar_call(&lower, args, ctx, rt)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use curvebook_doc::{Cell, DataSheet};

    use super::{
        FormulaContext, FormulaValue, ScalarEnv, TableEvalContext, eval_column_expr, eval_column_expr_with_limit, eval_scalar_expr,
        evaluate_formula_for_sheet,
    };
    use crate::parser::parse_formula;
    use curvebook_transform_core::TransformError;

    mod th {
        use curvebook_doc::{Cell, DataSheet, MultipleVariablesTable, TableArchetype, VariableRole};

        pub(super) fn nums(vs: &[f64]) -> Vec<Cell> {
            vs.iter().copied().map(Cell::number).collect()
        }
        pub(super) fn texts(vs: &[&str]) -> Vec<Cell> {
            vs.iter().copied().map(Cell::text).collect()
        }
        pub(super) fn mv_sheet(id: &str, cols: &[(&str, Option<VariableRole>, Vec<Cell>)]) -> DataSheet {
            let rows = cols.first().map_or(0, |(_, _, c)| c.len());
            let mut mv = MultipleVariablesTable::new(cols.len(), rows).unwrap();
            for (i, (title, role, cells)) in cols.iter().enumerate() {
                mv.variables[i].title = (*title).to_owned();
                if let Some(r) = role {
                    mv.variables[i].lock_role(*r);
                }
                mv.variables[i].cells = cells.clone().into();
            }
            DataSheet::new(id, id, TableArchetype::MultipleVariables(mv)).unwrap()
        }
        pub(super) fn assert_close(actual: f64, expected: f64, tol: f64) {
            assert!((actual - expected).abs() < tol, "expected {expected} ± {tol}, got {actual}");
        }
    }

    fn eval_s(expr: &str, s: &DataSheet) -> Vec<FormulaValue> {
        evaluate_formula_for_sheet(expr, s, None).unwrap()
    }

    fn eval_sc(expr: &str) -> Result<FormulaValue, TransformError> {
        eval_scalar_expr(&parse_formula(expr).unwrap(), &ScalarEnv::default())
    }

    #[test]
    fn ternary_clamp_returns_nan_for_inverted_or_nan_bounds_without_panicking() {
        use super::super::builtins::eval_ternary_math;
        assert_eq!(eval_ternary_math("clamp", 15.0, 0.0, 10.0), 10.0);
        assert_eq!(eval_ternary_math("clamp", -2.0, 0.0, 10.0), 0.0);
        assert!(eval_ternary_math("clamp", f64::NAN, 0.0, 10.0).is_nan());
        // `f64::clamp` panicked on each of these; the formula surface reports `NaN` instead.
        assert!(eval_ternary_math("clamp", 5.0, 10.0, 0.0).is_nan());
        assert!(eval_ternary_math("clamp", 5.0, f64::NAN, 10.0).is_nan());
        assert!(eval_ternary_math("clamp", 5.0, 0.0, f64::NAN).is_nan());
        assert!(eval_ternary_math("clamp", 5.0, f64::NAN, f64::NAN).is_nan());
    }

    #[test]
    fn aud_04_07_two_arg_log_rejects_invalid_base_and_nonpositive_input() {
        for bad in ["log(100, 0)", "log(100, 1)", "log(100, -2)", "log(0, 10)", "log(-5, 10)"] {
            assert_eq!(eval_sc(bad).unwrap(), FormulaValue::Missing, "{bad}");
        }
        for (expr, exp) in [("log(100, 10)", 2.0), ("log(8, 2)", 3.0)] {
            th::assert_close(eval_sc(expr).unwrap().as_finite_f64().unwrap(), exp, 1e-12);
        }
    }

    #[test]
    fn aud_04_20_arity_before_eval_streaming_variadics_text_budget_and_fast_windows() {
        assert!(matches!(eval_sc("bogus(NoSuchCol, 1, 2)"), Err(TransformError::UnknownFunction { .. })));
        assert!(matches!(eval_sc("sqrt(NoSuchCol, 2)"), Err(TransformError::ArityMismatch { .. })));

        let s = th::mv_sheet("eval-test", &[("A", None, vec![Cell::number(1e308), Cell::empty()]), ("B", None, th::nums(&[1e308, 5.0]))]);
        let mv = eval_s("mean(A, B)", &s);
        assert!((mv[0].as_finite_f64().unwrap() - 1e308).abs() <= 1e295 && mv[1] == FormulaValue::Number(5.0));

        struct VirtualRowsContext(usize);
        impl FormulaContext for VirtualRowsContext {
            fn row_count(&self) -> usize {
                self.0
            }
            fn resolve_column_index(&self, _: &str) -> Option<usize> {
                None
            }
            fn column_count(&self) -> usize {
                0
            }
            fn column_values(&self, _: usize) -> Option<Vec<FormulaValue>> {
                None
            }
            fn resolve_info_constant(&self, _: &str) -> Option<FormulaValue> {
                None
            }
        }
        let ast = parse_formula(&format!("\"{}\"", "x".repeat(4_000))).unwrap();
        assert!(matches!(eval_column_expr(&ast, &VirtualRowsContext(50_000)), Err(TransformError::InvalidSpec { .. })));

        let n = 20_000_usize;
        let big = th::mv_sheet("eval-big", &[("X", None, (1..=n).map(|i| Cell::number(i as f64)).collect())]);
        for (expr, exp, tol) in [
            ("sum(X) OVER (ORDER BY X ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)", ((n * (n + 1)) as f64) * 0.5, 1e-3),
            ("median(X) OVER (ORDER BY X ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)", ((n + 1) as f64) * 0.5, 1e-12),
            ("rolling_mean(X, 500)", (n as f64) - 249.5, 1e-9),
        ] {
            th::assert_close(eval_s(expr, &big)[n - 1].as_finite_f64().unwrap(), exp, tol);
        }
    }

    #[test]
    fn aud_04_27_rank_multikey_desc_text_keys_and_deep_expr_equality() {
        let cols = [
            ("Grp", None, th::texts(&["G1", "G1", "G1", "G1"])),
            ("Score", None, vec![Cell::number(10.0), Cell::number(20.0), Cell::number(30.0), Cell::empty()]),
            ("Id", None, th::nums(&[1.0, 2.0, 3.0, 4.0])),
            ("Label", None, th::texts(&["B", "A", "A", "C"])),
        ];
        let s = th::mv_sheet("eval-rank", &cols);
        let fv = FormulaValue::Number;
        for (expr, exp) in [
            ("rank(Score) OVER (PARTITION BY Grp ORDER BY Score DESC, Id ASC)", vec![fv(3.0), fv(2.0), fv(1.0), FormulaValue::Missing]),
            ("rank(Label)", vec![fv(3.0), fv(1.5), fv(1.5), fv(4.0)]),
            ("dense_rank(Label) OVER (ORDER BY Label DESC, Id ASC)", vec![fv(2.0), fv(3.0), fv(3.0), fv(1.0)]),
        ] {
            assert_eq!(eval_s(expr, &s), exp, "{expr}");
        }
        let deep = vec!["1"; 4_000].join("+");
        let formula = format!("rank({deep}) OVER (ORDER BY {deep} DESC)");
        let res = std::thread::Builder::new().stack_size(1024 * 1024).spawn(move || eval_s(&formula, &s)).unwrap().join().unwrap();
        assert_eq!(res.len(), 4);
    }

    #[test]
    fn aud_04_28_explicit_rows_frames_and_rolling_aggregate_over_missing_current_row_and_large_mean() {
        let y = vec![Cell::number(10.0), Cell::number(20.0), Cell::empty(), Cell::number(40.0)];
        let big = vec![Cell::number(1e308), Cell::number(1e308), Cell::empty(), Cell::number(1e308)];
        let s = th::mv_sheet("eval-rows", &[("Y", None, y), ("Big", None, big)]);
        for (expr, exp) in [
            ("rolling_mean(Y) OVER (ROWS BETWEEN 1 PRECEDING AND 1 FOLLOWING)", 30.0),
            ("cumsum(Y) OVER (ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)", 30.0),
            ("cummean(Y) OVER (ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)", 15.0),
            ("rolling_mean(Y, 3)", 15.0),
        ] {
            assert_eq!(eval_s(expr, &s)[2], FormulaValue::Number(exp), "{expr}");
        }
        for expr in ["rolling_mean(Big, 2)", "rolling_mean(Big) OVER (ROWS BETWEEN 1 PRECEDING AND CURRENT ROW)"] {
            assert!((eval_s(expr, &s)[1].as_finite_f64().unwrap() - 1e308).abs() <= 1e295, "{expr}");
        }
    }

    #[test]
    fn aud_04_20_moments_agg_tiny_scale_sd_sem_and_zscore_do_not_underflow() {
        let s = th::mv_sheet("eval-tiny", &[("Tiny", None, th::nums(&[1e-200, 2e-200])), ("Const", None, th::nums(&[5.0, 5.0]))]);
        let frame = "OVER (ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING)";
        for (fn_name, exp) in [("sd", std::f64::consts::FRAC_1_SQRT_2 * 1e-200), ("sem", 0.5e-200)] {
            let v = eval_s(&format!("{fn_name}(Tiny) {frame}"), &s)[0].as_finite_f64().unwrap();
            assert!((v - exp).abs() <= 1e-214, "{fn_name}: expected {exp:e}, got {v:e}");
        }
        let z = eval_s(&format!("zscore(Tiny) {frame}"), &s);
        th::assert_close(z[0].as_finite_f64().unwrap(), -std::f64::consts::FRAC_1_SQRT_2, 1e-12);
        th::assert_close(z[1].as_finite_f64().unwrap(), std::f64::consts::FRAC_1_SQRT_2, 1e-12);
        assert_eq!(eval_s(&format!("sd(Const) {frame}"), &s)[0], FormulaValue::Number(0.0));
    }

    #[test]
    fn formula_bessel_caps_extreme_orders_without_hanging() {
        let s = th::mv_sheet("eval-bessel-cap", &[("X", None, th::nums(&[15.0, 60.0]))]);
        for expr in [
            "bessely(1000000000, 1e10)",
            "bessely(-1000000000, 1e10)",
            "besselk(1000000000, 1e10)",
            "besselk(-1000000000, 1e10)",
            "besselj(1001, 100.0)",
            "besseli(1001, 10.0)",
            "bessely(1001, 100.0)",
            "besselk(1001, 100.0)",
        ] {
            assert_eq!(eval_s(expr, &s)[0], FormulaValue::Missing, "{expr} should be rejected by order cap");
        }
        // Valid orders within cap remain accurate.
        th::assert_close(eval_s("besselj(10, X)", &s)[0].as_finite_f64().unwrap(), curvebook_math::special::bessel_j(10, 15.0).unwrap(), 1e-14);
        th::assert_close(eval_s("bessely(10, X)", &s)[0].as_finite_f64().unwrap(), curvebook_math::special::bessel_y(10, 15.0).unwrap(), 1e-14);
        th::assert_close(eval_s("besseli(10, 5.0)", &s)[0].as_finite_f64().unwrap(), curvebook_math::special::bessel_i(10, 5.0).unwrap(), 1e-12);
        th::assert_close(eval_s("besselk(10, X)", &s)[0].as_finite_f64().unwrap(), curvebook_math::special::bessel_k(10, 15.0).unwrap(), 1e-14);
    }

    #[test]
    fn iterative_special_functions_enforce_metered_work_budget_and_boundary_accuracy() {
        let rows = 20_usize;
        let xs_beta: Vec<f64> = (0..rows).map(|i| 0.45 + 0.005 * (i as f64)).collect();
        let xs_gamma: Vec<f64> = (0..rows).map(|i| 480.0 + 2.0 * (i as f64)).collect();
        let xs_hyp1f1: Vec<f64> = (0..rows).map(|i| 25.0 + (i as f64)).collect();
        let xs_hyp2f1: Vec<f64> = (0..rows).map(|i| 0.70 + 0.01 * (i as f64)).collect();
        let xs_bessel: Vec<f64> = (0..rows).map(|i| 90.0 + (i as f64)).collect();

        type FormulaBudgetCase<'a> = (&'static str, &'a [f64], fn(f64) -> f64);
        let cases: &[FormulaBudgetCase<'_>] = &[
            ("ibeta(500, 500, X)", &xs_beta, |x| curvebook_math::special::ibeta(x, 500.0, 500.0).unwrap()),
            ("igamma(500, X)", &xs_gamma, |x| curvebook_math::special::igamma(500.0, x).unwrap()),
            ("igammac(500, X)", &xs_gamma, |x| curvebook_math::special::igammac(500.0, x).unwrap()),
            ("hyp1f1(10, 20, X)", &xs_hyp1f1, |x| curvebook_math::special::hyp1f1(10.0, 20.0, x).unwrap()),
            ("hyp2f1(5, 5, 10, X)", &xs_hyp2f1, |x| curvebook_math::special::hyp2f1(5.0, 5.0, 10.0, x).unwrap()),
            ("besselj(100, X)", &xs_bessel, |x| curvebook_math::special::bessel_j(100, x).unwrap()),
        ];

        for &(formula, xs, reference_fn) in cases {
            let sheet = th::mv_sheet("special-budget", &[("X", None, th::nums(xs))]);
            let ctx = TableEvalContext::new(&sheet, None);
            let expr = parse_formula(formula).unwrap();

            // Tight budget (200 ops = 10x row count): flat 1 op/row would pass, metered work must reject.
            let tight = eval_column_expr_with_limit(&expr, &ctx, 200, None);
            assert!(
                matches!(tight, Err(TransformError::FormulaWorkLimitExceeded { limit: 200, .. })),
                "{formula} must exceed tight 200-op budget, got {tight:?}"
            );

            // Measure exact special-function work across all 20 rows + ops for evaluating arguments
            // (each scalar argument broadcast and column load charges `rows` ops under FormulaEvalBudget).
            let arg_count = match &expr {
                super::Expr::Call { args, .. } => args.len(),
                _ => 1,
            };
            let mut exact_work = arg_count * rows;
            let mut expected = Vec::with_capacity(rows);
            for &x in xs {
                let (val, work, exceeded) = curvebook_math::special::with_math_work_budget(100_000, || reference_fn(x));
                assert!(!exceeded);
                exact_work += work.max(1);
                expected.push(val);
            }

            // One op below the exact metered total must still fail.
            let just_under = eval_column_expr_with_limit(&expr, &ctx, exact_work - 1, None);
            assert!(
                matches!(just_under, Err(TransformError::FormulaWorkLimitExceeded { .. })),
                "{formula} must fail at exact_work - 1 ({}), got {just_under:?}",
                exact_work - 1
            );

            // At the exact metered total, evaluation succeeds and matches the unbudgeted reference to 1e-12.
            let actual = eval_column_expr_with_limit(&expr, &ctx, exact_work, None).unwrap();
            assert_eq!(actual.len(), rows);
            for (row, (got, exp)) in actual.iter().zip(&expected).enumerate() {
                let got_v = got.as_finite_f64().unwrap();
                let scale = exp.abs().max(1.0);
                assert!((got_v - exp).abs() <= 1e-12 * scale, "{formula} row {row}: got {got_v} vs expected {exp}");
            }
        }
    }

    #[test]
    fn iterative_special_functions_poll_cancellation_on_every_row() {
        struct CancelOnColumnLoad<'a> {
            xs: Vec<FormulaValue>,
            ys: Vec<FormulaValue>,
            cancel_on_col: usize,
            cancelled: &'a AtomicBool,
        }

        impl FormulaContext for CancelOnColumnLoad<'_> {
            fn row_count(&self) -> usize {
                self.xs.len()
            }
            fn resolve_column_index(&self, name: &str) -> Option<usize> {
                match name.trim() {
                    "X" | "x" => Some(0),
                    "Y" | "y" => Some(1),
                    _ => None,
                }
            }
            fn column_count(&self) -> usize {
                2
            }
            fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
                if col_idx == self.cancel_on_col {
                    self.cancelled.store(true, Ordering::Relaxed);
                }
                match col_idx {
                    0 => Some(self.xs.clone()),
                    1 => Some(self.ys.clone()),
                    _ => None,
                }
            }
            fn resolve_info_constant(&self, _: &str) -> Option<FormulaValue> {
                None
            }
        }

        // Flip cancellation immediately after loading column X (well below FORMULA_CANCEL_CHECK_INTERVAL = 4096)
        // with a tight max_ops = 20 (3 args * 5 rows = 15 ops for arg evaluation, leaving 5 ops, which would
        // otherwise trip FormulaWorkLimitExceeded on row 0's ibeta call).
        // Because iterative special functions check cancellation on every row before running the kernel,
        // row 0 must abort with TransformError::Cancelled rather than executing ibeta.
        let cancelled = AtomicBool::new(false);
        let ctx = CancelOnColumnLoad {
            xs: vec![FormulaValue::Number(0.5); 5],
            ys: vec![FormulaValue::Number(0.5); 5],
            cancel_on_col: 0,
            cancelled: &cancelled,
        };
        let expr = parse_formula("ibeta(500, 500, X)").unwrap();
        let res = eval_column_expr_with_limit(&expr, &ctx, 20, Some(&cancelled));
        assert!(matches!(res, Err(TransformError::Cancelled)), "expected immediate row-level cancellation, got {res:?}");

        // Also verify mid-formula cancellation: first ibeta(500, 500, X) finishes all 4 rows,
        // loading Y flips the flag, and the second ibeta aborts immediately on row 0.
        let cancelled2 = AtomicBool::new(false);
        let ctx2 = CancelOnColumnLoad {
            xs: vec![FormulaValue::Number(0.5); 4],
            ys: vec![FormulaValue::Number(0.5); 4],
            cancel_on_col: 1,
            cancelled: &cancelled2,
        };
        let expr2 = parse_formula("ibeta(500, 500, X) + ibeta(500, 500, Y)").unwrap();
        let res2 = eval_column_expr_with_limit(&expr2, &ctx2, 50_000, Some(&cancelled2));
        assert!(matches!(res2, Err(TransformError::Cancelled)), "expected mid-formula cancellation, got {res2:?}");
    }

    #[test]
    fn unframed_center_standardize_zscore_are_linear_and_accurate() {
        let n = 100_000_usize;
        let x_cells: Vec<Cell> = (1..=n).map(|i| Cell::number(i as f64)).collect();
        let g_cells: Vec<Cell> = (0..n).map(|i| Cell::text(if i < n / 2 { "A" } else { "B" })).collect();
        let big = th::mv_sheet("eval-std-linear", &[("X", None, x_cells), ("G", None, g_cells)]);

        let mean = ((n + 1) as f64) * 0.5;
        let sd = (((n as f64) * ((n + 1) as f64)) / 12.0).sqrt();

        let centered = eval_s("center(X)", &big);
        let standardized = eval_s("standardize(X)", &big);
        let zscored = eval_s("zscore(X)", &big);

        for idx in [0, n / 2 - 1, n / 2, n - 1] {
            let x = (idx + 1) as f64;
            th::assert_close(centered[idx].as_finite_f64().unwrap(), x - mean, 1e-12);
            th::assert_close(standardized[idx].as_finite_f64().unwrap(), (x - mean) / sd, 1e-12);
            th::assert_close(zscored[idx].as_finite_f64().unwrap(), (x - mean) / sd, 1e-12);
        }

        // Partitioned unframed variant: two equal halves [1..=50_000] and [50_001..=100_000].
        let half = n / 2;
        let half_sd = (((half as f64) * ((half + 1) as f64)) / 12.0).sqrt();
        let mean_a = ((half + 1) as f64) * 0.5;
        let mean_b = (half as f64) + mean_a;
        let part_c = eval_s("center(X) OVER (PARTITION BY G)", &big);
        let part_z = eval_s("standardize(X) OVER (PARTITION BY G)", &big);
        th::assert_close(part_c[0].as_finite_f64().unwrap(), 1.0 - mean_a, 1e-12);
        th::assert_close(part_z[0].as_finite_f64().unwrap(), (1.0 - mean_a) / half_sd, 1e-12);
        th::assert_close(part_c[half].as_finite_f64().unwrap(), ((half + 1) as f64) - mean_b, 1e-12);
        th::assert_close(part_z[half].as_finite_f64().unwrap(), (((half + 1) as f64) - mean_b) / half_sd, 1e-12);

        // Edge cases: constant column, single-element partition, and missing values.
        let edge = th::mv_sheet(
            "eval-std-edge",
            &[
                ("Const", None, th::nums(&[5.0, 5.0, 5.0, 5.0])),
                ("Val", None, vec![Cell::number(10.0), Cell::number(20.0), Cell::empty(), Cell::number(42.0)]),
                ("Grp", None, th::texts(&["A", "A", "A", "Solo"])),
            ],
        );
        assert_eq!(eval_s("center(Const)", &edge), vec![FormulaValue::Number(0.0); 4]);
        assert_eq!(eval_s("standardize(Const)", &edge), vec![FormulaValue::Missing; 4]);
        assert_eq!(eval_s("zscore(Const)", &edge), vec![FormulaValue::Missing; 4]);

        let c_edge = eval_s("center(Val) OVER (PARTITION BY Grp)", &edge);
        th::assert_close(c_edge[0].as_finite_f64().unwrap(), -5.0, 1e-12);
        th::assert_close(c_edge[1].as_finite_f64().unwrap(), 5.0, 1e-12);
        assert_eq!(c_edge[2], FormulaValue::Missing);
        th::assert_close(c_edge[3].as_finite_f64().unwrap(), 0.0, 1e-12);

        let z_edge = eval_s("standardize(Val) OVER (PARTITION BY Grp)", &edge);
        let sd_a = 50.0_f64.sqrt();
        th::assert_close(z_edge[0].as_finite_f64().unwrap(), -5.0 / sd_a, 1e-12);
        th::assert_close(z_edge[1].as_finite_f64().unwrap(), 5.0 / sd_a, 1e-12);
        assert_eq!(z_edge[2], FormulaValue::Missing);
        assert_eq!(z_edge[3], FormulaValue::Missing);
    }

    #[test]
    fn unframed_standardize_and_center_cancel_promptly() {
        use std::sync::atomic::AtomicBool;

        use super::{TableEvalContext, eval_column_expr_cancellable};

        let n = 100_000_usize;
        let big = th::mv_sheet("eval-std-cancel", &[("X", None, (1..=n).map(|i| Cell::number(i as f64)).collect())]);
        let ctx = TableEvalContext::new(&big, None);
        let cancelled = AtomicBool::new(true);

        for expr in ["standardize(X)", "center(X)", "zscore(X)"] {
            let ast = parse_formula(expr).unwrap();
            let err = eval_column_expr_cancellable(&ast, &ctx, Some(&cancelled));
            assert!(matches!(err, Err(TransformError::Cancelled)), "{expr}: expected Cancelled, got {err:?}");
        }
    }

    #[test]
    fn check_cancelled_periodic_fires_on_interval_boundaries() {
        use std::sync::atomic::AtomicBool;

        use super::{EvalRuntime, FORMULA_CANCEL_CHECK_INTERVAL, FormulaEvalBudget};

        let cancelled = AtomicBool::new(true);
        let mut budget = FormulaEvalBudget::default();
        let rt = EvalRuntime::new_with_rng(Some(&cancelled), &mut budget, 0);

        assert!(matches!(rt.check_cancelled_periodic(0), Err(TransformError::Cancelled)));
        assert!(rt.check_cancelled_periodic(1).is_ok());
        assert!(matches!(rt.check_cancelled_periodic(FORMULA_CANCEL_CHECK_INTERVAL), Err(TransformError::Cancelled)));
    }
}

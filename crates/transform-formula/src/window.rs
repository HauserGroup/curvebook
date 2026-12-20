//! Window partitioning, metered merge-sort ordering, frame resolution, and window/series functions.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use curvebook_math::{normalize_zero, sum};

use super::agg::{MomentsAgg, SwagWindow};
use super::builtins::{check_arity, cmp_text_case_insensitive, take_or_clone_slot_value};
use super::context::{FormulaContext, FormulaValue, MAX_WINDOW_KEY_BYTES, SORT_OP_CHARGE_BATCH, ScalarOnlyContext, ensure_scalar_only_expr};
use super::eval::{EvalRuntime, eval_column_expr_shared_with_runtime, eval_expr_slot_with_runtime};
use curvebook_transform_core::TransformError;

use crate::parser::{Expr, FrameBound, NullsOrder, OrderByExpr, SortDirection, VarRef, WindowFrame, WindowSpec};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum PartitionKeyPart {
    Number(u64),
    Text(String),
}

impl PartitionKeyPart {
    fn from_value(v: &FormulaValue) -> Option<Self> {
        match v {
            FormulaValue::Number(x) if x.is_finite() => {
                let norm = normalize_zero(*x);
                Some(Self::Number(norm.to_bits()))
            }
            FormulaValue::Text(s) if !s.trim().is_empty() => Some(Self::Text(s.to_lowercase())),
            _ => None,
        }
    }
}

struct OrderKeyColumn {
    values: Rc<Vec<FormulaValue>>,
    direction: SortDirection,
    nulls: NullsOrder,
}

#[derive(Default)]
struct WindowKeyBudget {
    // Hold `Rc` clones for the duration of key materialization so temporary key buffers cannot be
    // freed and have their heap addresses reused before deduplication finishes.
    seen: HashMap<usize, Rc<Vec<FormulaValue>>>,
    retained_bytes: usize,
}

impl WindowKeyBudget {
    fn record(&mut self, rc: &Rc<Vec<FormulaValue>>, rt: &EvalRuntime<'_>) -> Result<(), TransformError> {
        self.retained_bytes = self.retained_bytes.saturating_add(std::mem::size_of::<Rc<Vec<FormulaValue>>>());
        let ptr = Rc::as_ptr(rc) as usize;
        if let std::collections::hash_map::Entry::Vacant(entry) = self.seen.entry(ptr) {
            let elem_bytes = rc.len().saturating_mul(std::mem::size_of::<FormulaValue>());
            let mut text_bytes = 0_usize;
            for (r, v) in rc.iter().enumerate() {
                if r > 0 {
                    rt.check_cancelled_periodic(r)?;
                }
                if let FormulaValue::Text(s) = v {
                    text_bytes = text_bytes.saturating_add(s.len());
                }
            }
            self.retained_bytes = self.retained_bytes.saturating_add(elem_bytes).saturating_add(text_bytes);
            entry.insert(Rc::clone(rc));
        }
        if self.retained_bytes > MAX_WINDOW_KEY_BYTES {
            return Err(TransformError::InvalidSpec {
                message: format!("window key columns ({} bytes) exceed maximum memory budget ({MAX_WINDOW_KEY_BYTES} bytes)", self.retained_bytes),
            });
        }
        Ok(())
    }
}

pub(super) fn eval_where_mask(
    filter: Option<&Expr>,
    n: usize,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Option<Vec<bool>>, TransformError> {
    let Some(fexpr) = filter else {
        return Ok(None);
    };
    let vals = eval_column_expr_shared_with_runtime(fexpr, ctx, rt)?;
    let mut mask = Vec::with_capacity(n);
    for r in 0..n {
        rt.check_cancelled_periodic(r)?;
        mask.push(vals.get(r).and_then(FormulaValue::as_bool) == Some(true));
    }
    Ok(Some(mask))
}

fn eval_window_key_column(expr: &Expr, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Rc<Vec<FormulaValue>>, TransformError> {
    eval_column_expr_shared_with_runtime(expr, ctx, rt).map_err(|err| match err {
        TransformError::InvalidSpec { message } if message.contains("text memory budget") => {
            TransformError::InvalidSpec { message: format!("window key columns: {message}") }
        }
        other => other,
    })
}

fn build_partitions(
    partition_by: &[Expr],
    where_mask: Option<&[bool]>,
    n: usize,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
    key_budget: &mut WindowKeyBudget,
) -> Result<Vec<Vec<usize>>, TransformError> {
    if partition_by.is_empty() {
        let rows: Vec<usize> = match where_mask {
            Some(mask) => (0..n).filter(|&r| mask.get(r).copied().unwrap_or(false)).collect(),
            None => (0..n).collect(),
        };
        return Ok(if rows.is_empty() && n == 0 { Vec::new() } else { vec![rows] });
    }

    let mut key_cols: Vec<Rc<Vec<FormulaValue>>> = Vec::with_capacity(partition_by.len());
    for expr in partition_by {
        let col = eval_window_key_column(expr, ctx, rt)?;
        key_budget.record(&col, rt)?;
        key_cols.push(col);
    }

    let mut groups: Vec<Vec<usize>> = Vec::new();
    if let [col0] = key_cols.as_slice() {
        let mut index_by_key: HashMap<PartitionKeyPart, usize> = HashMap::new();
        for r in 0..n {
            rt.check_cancelled_periodic(r)?;
            if let Some(mask) = where_mask
                && !mask.get(r).copied().unwrap_or(false)
            {
                continue;
            }
            let Some(key) = PartitionKeyPart::from_value(col0.get(r).unwrap_or(&FormulaValue::Missing)) else {
                continue;
            };
            if let Some(&gid) = index_by_key.get(&key) {
                if let Some(grp) = groups.get_mut(gid) {
                    grp.push(r);
                }
            } else {
                let gid = groups.len();
                index_by_key.insert(key, gid);
                groups.push(vec![r]);
            }
        }
    } else {
        let mut index_by_key: HashMap<Vec<PartitionKeyPart>, usize> = HashMap::new();
        for r in 0..n {
            rt.check_cancelled_periodic(r)?;
            if let Some(mask) = where_mask
                && !mask.get(r).copied().unwrap_or(false)
            {
                continue;
            }
            let Some(key): Option<Vec<PartitionKeyPart>> =
                key_cols.iter().map(|col| PartitionKeyPart::from_value(col.get(r).unwrap_or(&FormulaValue::Missing))).collect()
            else {
                continue;
            };
            if let Some(&gid) = index_by_key.get(&key) {
                if let Some(grp) = groups.get_mut(gid) {
                    grp.push(r);
                }
            } else {
                let gid = groups.len();
                index_by_key.insert(key, gid);
                groups.push(vec![r]);
            }
        }
    }
    Ok(groups)
}

fn eval_order_columns(
    order_by: &[OrderByExpr],
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
    key_budget: &mut WindowKeyBudget,
) -> Result<Vec<OrderKeyColumn>, TransformError> {
    let mut cols = Vec::with_capacity(order_by.len());
    for o in order_by {
        let values = eval_window_key_column(&o.expr, ctx, rt)?;
        key_budget.record(&values, rt)?;
        cols.push(OrderKeyColumn { values, direction: o.direction, nulls: o.nulls });
    }
    Ok(cols)
}

fn is_missing_for_order(v: &FormulaValue) -> bool {
    !v.is_valid()
}

fn cmp_formula_value_for_order(a: &FormulaValue, b: &FormulaValue, dir: SortDirection, nulls: NullsOrder) -> Ordering {
    let a_missing = is_missing_for_order(a);
    let b_missing = is_missing_for_order(b);
    match (a_missing, b_missing) {
        (true, true) => return Ordering::Equal,
        (true, false) => return if nulls == NullsOrder::First { Ordering::Less } else { Ordering::Greater },
        (false, true) => return if nulls == NullsOrder::First { Ordering::Greater } else { Ordering::Less },
        (false, false) => {}
    }
    let base = match (a, b) {
        (FormulaValue::Number(x), FormulaValue::Number(y)) => {
            let xn = if *x == 0.0 { 0.0 } else { *x };
            let yn = if *y == 0.0 { 0.0 } else { *y };
            xn.total_cmp(&yn)
        }
        (FormulaValue::Text(x), FormulaValue::Text(y)) => cmp_text_case_insensitive(x, y),
        (FormulaValue::Number(_), FormulaValue::Text(_)) => Ordering::Less,
        (FormulaValue::Text(_), FormulaValue::Number(_)) => Ordering::Greater,
        _ => Ordering::Equal,
    };
    match dir {
        SortDirection::Asc => base,
        SortDirection::Desc => base.reverse(),
    }
}

fn cmp_row_order_metered(
    r_a: usize,
    r_b: usize,
    order_cols: &[OrderKeyColumn],
    pending_ops: &mut usize,
    rt: &mut EvalRuntime<'_>,
) -> Result<Ordering, TransformError> {
    for col in order_cols {
        *pending_ops = pending_ops.saturating_add(1);
        if *pending_ops >= SORT_OP_CHARGE_BATCH {
            let charge = *pending_ops;
            *pending_ops = 0;
            rt.charge_ops(charge)?;
        }
        let va = col.values.get(r_a).unwrap_or(&FormulaValue::Missing);
        let vb = col.values.get(r_b).unwrap_or(&FormulaValue::Missing);
        let ord = cmp_formula_value_for_order(va, vb, col.direction, col.nulls);
        if ord != Ordering::Equal {
            return Ok(ord);
        }
    }
    Ok(Ordering::Equal)
}

fn merge_pass(
    src: &[usize],
    dst: &mut [usize],
    width: usize,
    order_cols: &[OrderKeyColumn],
    pending_ops: &mut usize,
    rt: &mut EvalRuntime<'_>,
) -> Result<(), TransformError> {
    let m = src.len();
    let mut left = 0_usize;
    while left < m {
        let mid = left.saturating_add(width).min(m);
        let right = mid.saturating_add(width).min(m);
        if mid >= right {
            if let (Some(s_tail), Some(d_tail)) = (src.get(left..right), dst.get_mut(left..right)) {
                d_tail.copy_from_slice(s_tail);
            }
            left = right;
            continue;
        }
        let (mut i, mut j, mut out_idx) = (left, mid, left);
        while i < mid && j < right {
            let (&r_a, &r_b) = match (src.get(i), src.get(j)) {
                (Some(a), Some(b)) => (a, b),
                _ => break,
            };
            let cmp = cmp_row_order_metered(r_a, r_b, order_cols, pending_ops, rt)?;
            if cmp != Ordering::Greater {
                if let Some(slot) = dst.get_mut(out_idx) {
                    *slot = r_a;
                }
                i += 1;
            } else {
                if let Some(slot) = dst.get_mut(out_idx) {
                    *slot = r_b;
                }
                j += 1;
            }
            out_idx += 1;
        }
        if i < mid
            && let (Some(s_rem), Some(d_rem)) = (src.get(i..mid), dst.get_mut(out_idx..right))
        {
            d_rem.copy_from_slice(s_rem);
        } else if j < right
            && let (Some(s_rem), Some(d_rem)) = (src.get(j..right), dst.get_mut(out_idx..right))
        {
            d_rem.copy_from_slice(s_rem);
        }
        left = right;
    }
    Ok(())
}

/// Stably sort each window partition in place by `order_cols` using an iterative bottom-up
/// two-way merge sort with per-key comparison metering and cooperative cancellation polling.
///
/// # Reference
/// Knuth, D. E. (1998), *The Art of Computer Programming*, Vol. 3: *Sorting and Searching*,
/// 2nd ed., Addison-Wesley, §5.2.4 (*Sorting by Merging*).
fn sort_partitions(partitions: &mut [Vec<usize>], order_cols: &[OrderKeyColumn], rt: &mut EvalRuntime<'_>) -> Result<(), TransformError> {
    if order_cols.is_empty() {
        return Ok(());
    }
    let max_len = partitions.iter().map(Vec::len).max().unwrap_or(0);
    if max_len < 2 {
        rt.check_cancelled()?;
        return Ok(());
    }
    let mut scratch = vec![0_usize; max_len];
    for part in partitions {
        let m = part.len();
        if m < 2 {
            rt.check_cancelled()?;
            continue;
        }
        let Some(buf) = scratch.get_mut(..m) else {
            continue;
        };
        let mut pending_ops = 0_usize;
        let mut width = 1_usize;
        let mut in_scratch = false;
        while width < m {
            if in_scratch {
                merge_pass(buf, part.as_mut_slice(), width, order_cols, &mut pending_ops, rt)?;
            } else {
                merge_pass(part.as_slice(), buf, width, order_cols, &mut pending_ops, rt)?;
            }
            in_scratch = !in_scratch;
            width = width.saturating_mul(2);
        }
        if in_scratch {
            part.as_mut_slice().copy_from_slice(buf);
        }
        if pending_ops > 0 {
            rt.charge_ops(pending_ops)?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub(super) enum ResolvedBound {
    UnboundedPreceding,
    Preceding(usize),
    CurrentRow,
    Following(usize),
    UnboundedFollowing,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ResolvedFrame {
    pub(super) start: ResolvedBound,
    pub(super) end: ResolvedBound,
}

impl ResolvedFrame {
    pub(super) fn resolve(frame: &WindowFrame, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Self, TransformError> {
        let start = resolve_bound(&frame.start, ctx, rt)?;
        let end = resolve_bound(&frame.end, ctx, rt)?;
        validate_resolved_frame(start, end)?;
        Ok(Self { start, end })
    }

    pub(super) fn bounds_for(self, pos: usize, part_len: usize) -> Option<(usize, usize)> {
        if part_len == 0 || pos >= part_len {
            return None;
        }
        let max_idx = (part_len - 1) as isize;
        let p = pos as isize;
        let lo_raw = match self.start {
            ResolvedBound::UnboundedPreceding => 0,
            ResolvedBound::Preceding(k) => p.saturating_sub(isize::try_from(k).unwrap_or(isize::MAX)),
            ResolvedBound::CurrentRow => p,
            ResolvedBound::Following(k) => p.saturating_add(isize::try_from(k).unwrap_or(isize::MAX)),
            ResolvedBound::UnboundedFollowing => max_idx,
        };
        let hi_raw = match self.end {
            ResolvedBound::UnboundedPreceding => 0,
            ResolvedBound::Preceding(k) => p.saturating_sub(isize::try_from(k).unwrap_or(isize::MAX)),
            ResolvedBound::CurrentRow => p,
            ResolvedBound::Following(k) => p.saturating_add(isize::try_from(k).unwrap_or(isize::MAX)),
            ResolvedBound::UnboundedFollowing => max_idx,
        };
        if hi_raw < 0 || lo_raw > max_idx || lo_raw > hi_raw {
            return None;
        }
        #[allow(clippy::cast_sign_loss)]
        let lo = lo_raw.max(0) as usize;
        #[allow(clippy::cast_sign_loss)]
        let hi = hi_raw.min(max_idx) as usize;
        (lo <= hi).then_some((lo, hi))
    }
}

pub(super) fn resolve_bound(bound: &FrameBound, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<ResolvedBound, TransformError> {
    match bound {
        FrameBound::UnboundedPreceding => Ok(ResolvedBound::UnboundedPreceding),
        FrameBound::CurrentRow => Ok(ResolvedBound::CurrentRow),
        FrameBound::UnboundedFollowing => Ok(ResolvedBound::UnboundedFollowing),
        FrameBound::Preceding(expr) => Ok(ResolvedBound::Preceding(eval_nonneg_int_arg(expr, ctx, "ROWS PRECEDING", rt)?)),
        FrameBound::Following(expr) => Ok(ResolvedBound::Following(eval_nonneg_int_arg(expr, ctx, "ROWS FOLLOWING", rt)?)),
    }
}

pub(super) fn validate_resolved_frame(start: ResolvedBound, end: ResolvedBound) -> Result<(), TransformError> {
    match (start, end) {
        (ResolvedBound::UnboundedFollowing, _) => {
            Err(TransformError::InvalidSpec { message: String::from("`UNBOUNDED FOLLOWING` cannot be used as `ROWS` frame start") })
        }
        (_, ResolvedBound::UnboundedPreceding) => {
            Err(TransformError::InvalidSpec { message: String::from("`UNBOUNDED PRECEDING` cannot be used as `ROWS` frame end") })
        }
        (ResolvedBound::CurrentRow, ResolvedBound::Preceding(_)) => {
            Err(TransformError::InvalidSpec { message: String::from("`ROWS` frame start `CURRENT ROW` cannot follow `PRECEDING`") })
        }
        (ResolvedBound::Following(_), ResolvedBound::Preceding(_) | ResolvedBound::CurrentRow) => {
            Err(TransformError::InvalidSpec { message: String::from("`ROWS` frame start `FOLLOWING` cannot precede `PRECEDING` or `CURRENT ROW`") })
        }
        (ResolvedBound::Preceding(a), ResolvedBound::Preceding(b)) if a < b => {
            Err(TransformError::InvalidSpec { message: format!("invalid `ROWS` frame: `{a} PRECEDING` cannot follow `{b} PRECEDING`") })
        }
        (ResolvedBound::Following(a), ResolvedBound::Following(b)) if a > b => {
            Err(TransformError::InvalidSpec { message: format!("invalid `ROWS` frame: `{a} FOLLOWING` cannot precede `{b} FOLLOWING`") })
        }
        _ => Ok(()),
    }
}

pub(super) fn eval_scalar_const_arg(expr: &Expr, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<f64, TransformError> {
    ensure_scalar_only_expr(expr, ctx)?;
    let scalar_ctx = ScalarOnlyContext { inner: ctx };
    let vals = eval_column_expr_shared_with_runtime(expr, &scalar_ctx, rt)?;
    vals.first()
        .and_then(FormulaValue::as_finite_f64)
        .ok_or_else(|| TransformError::EvalError { message: String::from("expected finite numeric parameter") })
}

fn eval_nonneg_int_arg(expr: &Expr, ctx: &dyn FormulaContext, fn_name: &str, rt: &mut EvalRuntime<'_>) -> Result<usize, TransformError> {
    let v = eval_scalar_const_arg(expr, ctx, rt)?;
    #[allow(clippy::cast_precision_loss)]
    if v < 0.0 || v.fract() != 0.0 || v >= (usize::MAX as f64) {
        return Err(TransformError::InvalidSpec { message: format!("`{fn_name}` requires a non-negative integer argument, got {v}") });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(v as usize)
}

fn var_ref_name(v: &VarRef) -> Option<&str> {
    match v {
        VarRef::Ident(s) | VarRef::Bracketed(s) | VarRef::ColumnByName(s) => Some(s.trim()),
        _ => None,
    }
}

fn expr_matches_primary_order(expr: &Expr, order_by: &[OrderByExpr]) -> Option<SortDirection> {
    let ord = order_by.first()?;
    if &ord.expr == expr {
        return Some(ord.direction);
    }
    if let (Expr::Var(va), Expr::Var(vb)) = (expr, &ord.expr)
        && let (Some(na), Some(nb)) = (var_ref_name(va), var_ref_name(vb))
        && na.eq_ignore_ascii_case(nb)
    {
        return Some(ord.direction);
    }
    None
}

pub(super) struct PreparedPartitions {
    pub(super) partitions: Vec<Vec<usize>>,
    order_cols: Vec<OrderKeyColumn>,
}

pub(super) fn prepare_partitions_and_order(
    partition_by: &[Expr],
    order_by: &[OrderByExpr],
    partition_mask: Option<&[bool]>,
    n: usize,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<PreparedPartitions, TransformError> {
    let mut key_budget = WindowKeyBudget::default();
    let mut partitions = build_partitions(partition_by, partition_mask, n, ctx, rt, &mut key_budget)?;
    let order_cols = eval_order_columns(order_by, ctx, rt, &mut key_budget)?;
    drop(key_budget);
    sort_partitions(&mut partitions, &order_cols, rt)?;
    Ok(PreparedPartitions { partitions, order_cols })
}

pub(super) fn prepare_filtered_partitions(
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    n: usize,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<PreparedPartitions, TransformError> {
    let where_mask = eval_where_mask(filter, n, ctx, rt)?;
    let partition_by = window.map_or(&[][..], |w| w.partition_by.as_slice());
    let order_by = window.map_or(&[][..], |w| w.order_by.as_slice());
    prepare_partitions_and_order(partition_by, order_by, where_mask.as_deref(), n, ctx, rt)
}

pub(super) fn try_eval_window_call(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Option<Vec<FormulaValue>>, TransformError> {
    match lower {
        "row_number" => eval_window_row_number(args, filter, window, ctx, rt).map(Some),
        "rank" | "dense_rank" => eval_window_rank(lower, args, filter, window, ctx, rt).map(Some),
        "center" | "standardize" | "zscore" => eval_window_standardize(lower, args, filter, window, ctx, rt).map(Some),
        "cumsum" | "cumprod" | "cummean" => eval_window_cumulative(lower, args, filter, window, ctx, rt).map(Some),
        "lag" | "lead" => eval_window_shift(lower, args, filter, window, ctx, rt).map(Some),
        "diff" => eval_window_diff(args, filter, window, ctx, rt).map(Some),
        "rolling_mean" | "moving_avg" | "rolling_sum" => eval_window_rolling(lower, args, filter, window, ctx, rt).map(Some),
        _ => Ok(None),
    }
}

fn eval_window_row_number(
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    check_arity("row_number", args, 0)?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let mut out = vec![FormulaValue::Missing; n];
    for part in &prep.partitions {
        for (pos, &r) in part.iter().enumerate() {
            rt.check_cancelled_periodic(pos)?;
            if let Some(slot) = out.get_mut(r) {
                #[allow(clippy::cast_precision_loss)]
                {
                    *slot = FormulaValue::Number((pos + 1) as f64);
                }
            }
        }
    }
    Ok(out)
}

/// Evaluate `rank(...)` and `dense_rank(...)` in both statistical 1-argument and SQL 0-argument modes:
///
/// - **1-argument `rank(expr)` / `dense_rank(expr)`**: ranks all non-missing values (both numeric
///   and text) within each partition, honoring the primary `ORDER BY` key direction when `order_by.first()`
///   matches `expr` (even when secondary tie-breaker keys follow). `rank(expr)` assigns statistical
///   average midranks (`1.5, 1.5, 3`) and `dense_rank(expr)` assigns consecutive dense ranks (`1, 1, 2`);
///   `Missing` inputs propagate as `FormulaValue::Missing`.
/// - **0-argument `rank() OVER (ORDER BY ...)` / `dense_rank() OVER (ORDER BY ...)`**: evaluates
///   standard SQL competition ranking (`1, 1, 3`) / dense ranking (`1, 1, 2`) across the full
///   `ORDER BY` tuple, honoring explicit `NULLS FIRST` / `NULLS LAST` ordering on every key.
fn eval_window_rank(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let dense = lower == "dense_rank";
    if args.len() > 1 {
        return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("0 or 1"), actual: args.len() });
    }
    let order_by_slice = window.map_or(&[][..], |w| w.order_by.as_slice());
    if args.is_empty() && order_by_slice.is_empty() {
        return Err(TransformError::InvalidSpec { message: format!("`{lower}()` with 0 arguments requires an `OVER (... ORDER BY ...)` clause") });
    }
    let vals = if let Some(arg0) = args.first() { Some(eval_column_expr_shared_with_runtime(arg0, ctx, rt)?) } else { None };
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let mut prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let mut out = vec![FormulaValue::Missing; n];
    if let (Some(val_rc), Some(arg0)) = (vals, args.first()) {
        let dir =
            if expr_matches_primary_order(arg0, order_by_slice) == Some(SortDirection::Desc) { SortDirection::Desc } else { SortDirection::Asc };
        for part in &mut prep.partitions {
            let mut filtered = Vec::with_capacity(part.len());
            for (read, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(read)?;
                if val_rc.get(r).is_some_and(FormulaValue::is_valid) {
                    filtered.push(r);
                }
            }
            *part = filtered;
        }
        let rank_key = [OrderKeyColumn { values: val_rc, direction: dir, nulls: NullsOrder::Last }];
        sort_partitions(&mut prep.partitions, &rank_key, rt)?;
        for part in &prep.partitions {
            rt.check_cancelled()?;
            eval_order_rank_into(part, &rank_key, dense, true, &mut out, rt)?;
        }
    } else {
        for part in &prep.partitions {
            rt.check_cancelled()?;
            eval_order_rank_into(part, &prep.order_cols, dense, false, &mut out, rt)?;
        }
    }
    Ok(out)
}

fn eval_window_standardize(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let [arg0] = args else {
        check_arity(lower, args, 1)?;
        return Ok(Vec::new());
    };
    let standardize = lower != "center";
    let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let resolved_frame = window.and_then(|w| w.frame.as_ref()).map(|f| ResolvedFrame::resolve(f, ctx, rt)).transpose()?;
    let mut out = vec![FormulaValue::Missing; n];

    for part in &prep.partitions {
        rt.check_cancelled()?;
        if let Some(frame) = resolved_frame {
            let mut swag = SwagWindow::new(MomentsAgg::combine);
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let Some((lo, hi)) = frame.bounds_for(pos, part.len()) else {
                    continue;
                };
                swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| {
                    part.get(i).and_then(|&idx| vals.get(idx)).and_then(FormulaValue::as_finite_f64).map_or(MomentsAgg::empty(), MomentsAgg::single)
                });
                let Some(x) = vals.get(r).and_then(FormulaValue::as_finite_f64) else {
                    continue;
                };
                let agg = swag.query().unwrap_or_else(MomentsAgg::empty);
                if let Some(slot) = out.get_mut(r) {
                    *slot = compute_center_or_z_from_agg(x, agg, standardize);
                }
            }
        } else {
            let mut nums = Vec::with_capacity(part.len());
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                if let Some(x) = vals.get(r).and_then(FormulaValue::as_finite_f64) {
                    nums.push(x);
                }
            }
            let Ok(moments) = sum::SummaryMoments::from_slice(&nums) else {
                continue;
            };
            let sd = if standardize {
                let Ok(s) = moments.sample_sd() else {
                    continue;
                };
                if s == 0.0 || !s.is_finite() {
                    continue;
                }
                Some(s)
            } else {
                None
            };
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                if let Some(x) = vals.get(r).and_then(FormulaValue::as_finite_f64)
                    && let Some(slot) = out.get_mut(r)
                {
                    *slot = match sd {
                        Some(s) => FormulaValue::from_f64((x - moments.mean) / s),
                        None => FormulaValue::from_f64(x - moments.mean),
                    };
                }
            }
        }
    }
    Ok(out)
}

fn eval_window_cumulative(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let [arg0] = args else {
        check_arity(lower, args, 1)?;
        return Ok(Vec::new());
    };
    let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let resolved_frame = window.and_then(|w| w.frame.as_ref()).map(|f| ResolvedFrame::resolve(f, ctx, rt)).transpose()?;
    let mut out = vec![FormulaValue::Missing; n];

    for part in &prep.partitions {
        rt.check_cancelled()?;
        if let Some(frame) = resolved_frame {
            eval_framed_cumulative_partition(lower, part, frame, &vals, &mut out, rt)?;
        } else {
            eval_cum_partition(lower, part, &vals, &mut out, rt)?;
        }
    }
    Ok(out)
}

#[derive(Clone, Copy)]
struct CumProdAgg {
    count: usize,
    has_zero: bool,
    sign: i8,
    log_abs: sum::NeumaierSum,
    direct: Option<f64>,
}

impl CumProdAgg {
    const fn empty() -> Self {
        Self { count: 0, has_zero: false, sign: 1, log_abs: sum::NeumaierSum::new(), direct: Some(1.0) }
    }

    fn single(x: f64) -> Self {
        if x == 0.0 {
            Self { count: 1, has_zero: true, sign: 1, log_abs: sum::NeumaierSum::new(), direct: None }
        } else {
            let mut log_abs = sum::NeumaierSum::new();
            log_abs.add(x.abs().ln());
            Self { count: 1, has_zero: false, sign: if x < 0.0 { -1 } else { 1 }, log_abs, direct: x.is_normal().then_some(x) }
        }
    }

    fn combine(a: Self, b: Self) -> Self {
        if a.count == 0 {
            return b;
        }
        if b.count == 0 {
            return a;
        }
        let count = a.count + b.count;
        if a.has_zero || b.has_zero {
            return Self { count, has_zero: true, sign: 1, log_abs: sum::NeumaierSum::new(), direct: None };
        }
        let mut log_abs = a.log_abs;
        log_abs.merge(b.log_abs);
        let direct = a.direct.zip(b.direct).map(|(x, y)| x * y).filter(|p| p.is_normal());
        Self { count, has_zero: false, sign: a.sign * b.sign, log_abs, direct }
    }

    fn finish(self) -> FormulaValue {
        if self.count == 0 {
            return FormulaValue::Missing;
        }
        if self.has_zero {
            return FormulaValue::Number(0.0);
        }
        if let Some(p) = self.direct {
            return FormulaValue::from_f64(p);
        }
        FormulaValue::from_f64(f64::from(self.sign) * self.log_abs.total().exp())
    }
}

fn eval_framed_cumulative_partition(
    lower: &str,
    part: &[usize],
    frame: ResolvedFrame,
    vals: &[FormulaValue],
    out: &mut [FormulaValue],
    rt: &EvalRuntime<'_>,
) -> Result<(), TransformError> {
    if lower == "cumprod" {
        let mut swag = SwagWindow::new(CumProdAgg::combine);
        let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
        for (pos, &r) in part.iter().enumerate() {
            rt.check_cancelled_periodic(pos)?;
            let Some((lo, hi)) = frame.bounds_for(pos, part.len()) else {
                continue;
            };
            swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| {
                part.get(i).and_then(|&idx| vals.get(idx)).and_then(FormulaValue::as_finite_f64).map_or(CumProdAgg::empty(), CumProdAgg::single)
            });
            let agg = swag.query().unwrap_or_else(CumProdAgg::empty);
            if agg.count > 0
                && let Some(slot) = out.get_mut(r)
            {
                *slot = agg.finish();
            }
        }
        return Ok(());
    }

    let as_mean = lower == "cummean";
    let mut swag = SwagWindow::new(MomentsAgg::combine);
    let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
    for (pos, &r) in part.iter().enumerate() {
        rt.check_cancelled_periodic(pos)?;
        let Some((lo, hi)) = frame.bounds_for(pos, part.len()) else {
            continue;
        };
        swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| {
            part.get(i).and_then(|&idx| vals.get(idx)).and_then(FormulaValue::as_finite_f64).map_or(MomentsAgg::empty(), MomentsAgg::single)
        });
        let agg = swag.query().unwrap_or_else(MomentsAgg::empty);
        if agg.count > 0
            && let Some(slot) = out.get_mut(r)
        {
            *slot = if as_mean { agg.mean_val() } else { agg.sum_val(false) };
        }
    }
    Ok(())
}

fn eval_shift_or_diff_k(
    args: &[Expr],
    ctx: &dyn FormulaContext,
    fn_name: &str,
    max_args: usize,
    rt: &mut EvalRuntime<'_>,
) -> Result<usize, TransformError> {
    if args.is_empty() || args.len() > max_args {
        let expected = if max_args == 3 { "1, 2, or 3" } else { "1 or 2" };
        return Err(TransformError::ArityMismatch { function: fn_name.to_owned(), expected: expected.to_owned(), actual: args.len() });
    }
    if let Some(arg1) = args.get(1) { eval_nonneg_int_arg(arg1, ctx, fn_name, rt) } else { Ok(1) }
}

fn eval_window_shift(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let k = eval_shift_or_diff_k(args, ctx, lower, 3, rt)?;
    let Some(arg0) = args.first() else {
        return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("1..=3"), actual: 0 });
    };
    let mut vals = eval_expr_slot_with_runtime(arg0, ctx, rt)?;
    let mut default_vals = args.get(2).map(|arg2| eval_expr_slot_with_runtime(arg2, ctx, rt)).transpose()?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let mut out = vec![FormulaValue::Missing; n];
    let is_lag = lower == "lag";
    let mut text_bytes = 0_usize;
    for part in &prep.partitions {
        let m = part.len();
        for (pos, &r) in part.iter().enumerate() {
            rt.check_cancelled_periodic(pos)?;
            let src_pos = if is_lag { pos.checked_sub(k) } else { pos.checked_add(k).filter(|&idx| idx < m) };
            let val = match src_pos.and_then(|sp| part.get(sp)).copied() {
                Some(sr) => take_or_clone_slot_value(&mut vals, sr, lower, n, &mut text_bytes, rt)?,
                None => match default_vals.as_mut() {
                    Some(dv) => take_or_clone_slot_value(dv, r, lower, n, &mut text_bytes, rt)?,
                    None => FormulaValue::Missing,
                },
            };
            if let Some(slot) = out.get_mut(r) {
                *slot = val;
            }
        }
    }
    rt.charge_text_bytes(text_bytes)?;
    Ok(out)
}

fn eval_window_diff(
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let k = eval_shift_or_diff_k(args, ctx, "diff", 2, rt)?;
    let Some(arg0) = args.first() else {
        return Err(TransformError::ArityMismatch { function: String::from("diff"), expected: String::from("1..=2"), actual: 0 });
    };
    let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let mut out = vec![FormulaValue::Missing; n];
    for part in &prep.partitions {
        for (pos, &r) in part.iter().enumerate() {
            rt.check_cancelled_periodic(pos)?;
            let Some(prev_r) = pos.checked_sub(k).and_then(|pp| part.get(pp)).copied() else {
                continue;
            };
            if let (Some(cur), Some(prev)) =
                (vals.get(r).and_then(FormulaValue::as_finite_f64), vals.get(prev_r).and_then(FormulaValue::as_finite_f64))
                && let Some(slot) = out.get_mut(r)
            {
                *slot = FormulaValue::from_f64(cur - prev);
            }
        }
    }
    Ok(out)
}

fn eval_window_rolling(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let resolved_frame = window.and_then(|w| w.frame.as_ref()).map(|f| ResolvedFrame::resolve(f, ctx, rt)).transpose()?;
    let as_mean = lower != "rolling_sum";
    let (arg0, w) = match args {
        [_, _] if resolved_frame.is_some() => {
            return Err(TransformError::InvalidSpec {
                message: format!("`{lower}` cannot specify both a width argument and an explicit window frame"),
            });
        }
        [a0, a1] => {
            let width = eval_nonneg_int_arg(a1, ctx, lower, rt)?;
            if width == 0 {
                return Err(TransformError::InvalidSpec { message: format!("`{lower}` window width must be >= 1") });
            }
            (a0, Some(width))
        }
        [a0] if resolved_frame.is_some() => (a0, None),
        _ => {
            return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("2"), actual: args.len() });
        }
    };
    let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
    let n = ctx.row_count();
    rt.charge_ops(n)?;
    let prep = prepare_filtered_partitions(filter, window, n, ctx, rt)?;
    let mut out = vec![FormulaValue::Missing; n];

    for part in &prep.partitions {
        rt.check_cancelled()?;
        if let Some(frame) = resolved_frame {
            let mut swag = SwagWindow::new(MomentsAgg::combine);
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let Some((lo, hi)) = frame.bounds_for(pos, part.len()) else {
                    continue;
                };
                swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| {
                    part.get(i).and_then(|&idx| vals.get(idx)).and_then(FormulaValue::as_finite_f64).map_or(MomentsAgg::empty(), MomentsAgg::single)
                });
                let agg = swag.query().unwrap_or_else(MomentsAgg::empty);
                if agg.count > 0
                    && let Some(slot) = out.get_mut(r)
                {
                    *slot = if as_mean { agg.mean_val() } else { agg.sum_val(false) };
                }
            }
        } else if let Some(width) = w {
            eval_rolling_partition(part, &vals, width, as_mean, &mut out, rt)?;
        }
    }
    Ok(out)
}

fn compute_center_or_z_from_agg(x: f64, agg: MomentsAgg, standardize: bool) -> FormulaValue {
    if agg.count == 0 || !agg.mean.is_finite() {
        return FormulaValue::Missing;
    }
    if !standardize {
        return FormulaValue::from_f64(x - agg.mean);
    }
    let Some(sd) = agg.sd_val().as_finite_f64() else {
        return FormulaValue::Missing;
    };
    if sd == 0.0 { FormulaValue::Missing } else { FormulaValue::from_f64((x - agg.mean) / sd) }
}

fn eval_cum_partition(
    lower: &str,
    part: &[usize],
    vals: &[FormulaValue],
    out: &mut [FormulaValue],
    rt: &EvalRuntime<'_>,
) -> Result<(), TransformError> {
    let mut acc = sum::NeumaierSum::new();
    let mut mean_est = 0.0_f64;
    let mut prod = CumProdAgg::empty();
    let mut count = 0_usize;
    for (pos, &r) in part.iter().enumerate() {
        rt.check_cancelled_periodic(pos)?;
        let Some(x) = vals.get(r).and_then(FormulaValue::as_finite_f64) else {
            continue;
        };
        let res = match lower {
            "cumsum" => {
                acc.add(x);
                FormulaValue::from_f64(acc.total())
            }
            "cumprod" => {
                prod = CumProdAgg::combine(prod, CumProdAgg::single(x));
                prod.finish()
            }
            _ => {
                acc.add(x);
                count += 1;
                #[allow(clippy::cast_precision_loss)]
                let c = count as f64;
                mean_est += (x / c) - (mean_est / c);
                let total = acc.total();
                FormulaValue::from_f64(if total.is_finite() { total / c } else { mean_est })
            }
        };
        if let Some(slot) = out.get_mut(r) {
            *slot = res;
        }
    }
    Ok(())
}

fn eval_order_rank_into(
    part: &[usize],
    order_cols: &[OrderKeyColumn],
    dense: bool,
    midrank: bool,
    out: &mut [FormulaValue],
    rt: &mut EvalRuntime<'_>,
) -> Result<(), TransformError> {
    let mut pos = 0;
    let mut dense_level = 1_usize;
    let mut pending_ops = 0_usize;
    while let Some(&pos_row) = part.get(pos) {
        rt.check_cancelled_periodic(pos)?;
        let mut end = pos + 1;
        while let Some(&end_row) = part.get(end)
            && cmp_row_order_metered(pos_row, end_row, order_cols, &mut pending_ops, rt)? == Ordering::Equal
        {
            end += 1;
        }
        #[allow(clippy::cast_precision_loss)]
        let rank_val = if dense {
            dense_level as f64
        } else if midrank {
            ((pos + 1 + end) as f64) * 0.5
        } else {
            (pos + 1) as f64
        };
        if let Some(group) = part.get(pos..end) {
            for (offset, &r) in group.iter().enumerate() {
                rt.check_cancelled_periodic(pos + offset)?;
                if let Some(slot) = out.get_mut(r) {
                    *slot = FormulaValue::Number(rank_val);
                }
            }
        }
        pos = end;
        dense_level += 1;
    }
    if pending_ops > 0 {
        rt.charge_ops(pending_ops)?;
    }
    Ok(())
}

fn eval_rolling_partition(
    part: &[usize],
    vals: &[FormulaValue],
    window: usize,
    as_mean: bool,
    out: &mut [FormulaValue],
    rt: &EvalRuntime<'_>,
) -> Result<(), TransformError> {
    let mut swag = SwagWindow::new(MomentsAgg::combine);
    let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
    for (pos, &r) in part.iter().enumerate() {
        rt.check_cancelled_periodic(pos)?;
        if pos + 1 < window {
            continue;
        }
        let start = pos + 1 - window;
        swag.advance_to(&mut cur_lo, &mut cur_hi, start, pos + 1, |idx| {
            part.get(idx).and_then(|&row| vals.get(row)).and_then(FormulaValue::as_finite_f64).map_or(MomentsAgg::empty(), MomentsAgg::single)
        });
        let agg = swag.query().unwrap_or_else(MomentsAgg::empty);
        if agg.count > 0
            && let Some(slot) = out.get_mut(r)
        {
            *slot = if as_mean { agg.mean_val() } else { agg.sum_val(false) };
        }
    }
    Ok(())
}

#[cfg(test)]
mod guard_tests {
    use std::rc::Rc;

    use super::{MAX_WINDOW_KEY_BYTES, ResolvedBound, WindowKeyBudget, validate_resolved_frame};
    use crate::context::{FormulaEvalBudget, FormulaValue};
    use crate::eval::EvalRuntime;
    use curvebook_transform_core::TransformError;

    #[test]
    fn window_key_budget_record_rejects_over_limit() {
        let mut eval_budget = FormulaEvalBudget::default();
        let rt = EvalRuntime::new_for_test(&mut eval_budget);
        let mut budget = WindowKeyBudget { retained_bytes: MAX_WINDOW_KEY_BYTES, ..WindowKeyBudget::default() };
        let rc = Rc::new(vec![FormulaValue::Number(1.0)]);
        assert!(matches!(budget.record(&rc, &rt), Err(TransformError::InvalidSpec { .. })));
    }

    #[test]
    fn validate_resolved_frame_rejects_inverted_and_invalid_bounds() {
        let invalid = [
            (ResolvedBound::UnboundedFollowing, ResolvedBound::UnboundedFollowing),
            (ResolvedBound::UnboundedPreceding, ResolvedBound::UnboundedPreceding),
            (ResolvedBound::CurrentRow, ResolvedBound::Preceding(1)),
            (ResolvedBound::Following(1), ResolvedBound::Preceding(1)),
            (ResolvedBound::Following(1), ResolvedBound::CurrentRow),
            (ResolvedBound::Preceding(1), ResolvedBound::Preceding(3)),
            (ResolvedBound::Following(3), ResolvedBound::Following(1)),
        ];
        for (start, end) in invalid {
            assert!(matches!(validate_resolved_frame(start, end), Err(TransformError::InvalidSpec { .. })), "({start:?}, {end:?})");
        }
        assert!(validate_resolved_frame(ResolvedBound::UnboundedPreceding, ResolvedBound::CurrentRow).is_ok());
        assert!(validate_resolved_frame(ResolvedBound::Preceding(3), ResolvedBound::Preceding(1)).is_ok());
        assert!(validate_resolved_frame(ResolvedBound::Following(1), ResolvedBound::Following(3)).is_ok());
    }
}

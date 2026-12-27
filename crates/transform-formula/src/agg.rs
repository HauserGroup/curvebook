//! Aggregate functions, streaming SWAG/moment/order-statistic windows, and framed partition aggregation.

use std::rc::Rc;

use curvebook_math::{SafeClamp, sum};

use super::builtins::{eq_text_case_insensitive, is_non_empty_value};
use super::context::{FormulaContext, FormulaValue};
use super::eval::{EvalRuntime, SharedValues, broadcast_formula_value, eval_column_expr_shared_with_runtime};
use super::window::{ResolvedFrame, eval_scalar_const_arg, eval_where_mask, prepare_partitions_and_order};
use curvebook_transform_core::TransformError;

use crate::parser::{BinaryOp, Expr, UnaryOp, VarRef, WindowSpec};

pub(crate) fn is_condition_ast(expr: &Expr) -> bool {
    match expr {
        Expr::Binary { op, .. } => {
            matches!(op, BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge | BinaryOp::And | BinaryOp::Or)
        }
        Expr::Unary { op: UnaryOp::Not, .. } => true,
        Expr::Var(VarRef::Ident(name)) => {
            let t = name.trim();
            t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("false")
        }
        Expr::Call { name, .. } | Expr::WindowCall { name, .. } => {
            let lower = name.to_ascii_lowercase();
            matches!(lower.as_str(), "not" | "and" | "or" | "isnan" | "isvalid" | "is_defined")
        }
        _ => false,
    }
}

/// Resolve a 2-argument conditional aggregate `(arg0, arg1)` into `(condition_values, value_column)`.
///
/// Enforces the documented canonical `(values, condition)` order regardless of evaluated cell
/// contents, while preserving backwards compatibility only when `arg0` is syntactically an explicit
/// boolean/comparison expression and `arg1` is not (legacy `(condition, values)` syntax).
fn resolve_cond_val_pair(
    arg0: &Expr,
    arg1: &Expr,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<(SharedValues, SharedValues), TransformError> {
    let v0 = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
    let v1 = eval_column_expr_shared_with_runtime(arg1, ctx, rt)?;
    let a0_cond = is_condition_ast(arg0);
    let a1_cond = is_condition_ast(arg1);
    if a0_cond && !a1_cond { Ok((v0, v1)) } else { Ok((v1, v0)) }
}

#[derive(Clone, Copy)]
enum QuantileMethod {
    Type6,
    Type7,
}

enum AggOp {
    Sum,
    Count,
    CountA,
    Mean,
    Sd,
    Sem,
    Var,
    Median,
    Iqr(QuantileMethod),
    MinCol,
    MaxCol,
    GeoMean,
    Percentile { p_pct: f64, method: QuantileMethod },
    CountIf { has_value_expr: bool },
    CountAIf,
    SumIf,
    MeanIf,
    MinIf,
    MaxIf,
    SdIf,
    SemIf,
}

impl AggOp {
    fn empty_frame_value(&self) -> FormulaValue {
        match self {
            Self::Count | Self::CountA | Self::CountIf { .. } | Self::CountAIf => FormulaValue::Number(0.0),
            _ => FormulaValue::Missing,
        }
    }
}

fn eval_quantile_method_arg(arg: &Expr, ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<QuantileMethod, TransformError> {
    let raw = eval_scalar_const_arg(arg, ctx, rt)?;
    if raw == 6.0 {
        Ok(QuantileMethod::Type6)
    } else if raw == 7.0 {
        Ok(QuantileMethod::Type7)
    } else {
        Err(TransformError::InvalidSpec { message: format!("quantile method must be 6 or 7, got {raw}") })
    }
}

fn formula_percentile(sorted: &[f64], p_percent: f64, method: QuantileMethod) -> FormulaValue {
    if !p_percent.is_finite() || !(0.0..=100.0).contains(&p_percent) {
        return FormulaValue::Missing;
    }
    let p = p_percent / 100.0;
    let res = match method {
        QuantileMethod::Type6 => curvebook_math::quantile_type6_sorted(sorted, p),
        QuantileMethod::Type7 => curvebook_math::quantile_type7_sorted(sorted, p),
    };
    res.map_or(FormulaValue::Missing, FormulaValue::from_f64)
}

fn compute_agg_over_rows(
    op: &AggOp,
    rows: &[usize],
    where_mask: Option<&[bool]>,
    vals: &[FormulaValue],
    conds: Option<&[FormulaValue]>,
) -> FormulaValue {
    let row_active = |r: usize| -> bool { where_mask.is_none_or(|m| m.get(r).copied().unwrap_or(false)) };
    match op {
        AggOp::Count => {
            let cnt = rows.iter().filter(|&&r| row_active(r) && vals.get(r).and_then(FormulaValue::as_finite_f64).is_some()).count();
            #[allow(clippy::cast_precision_loss)]
            FormulaValue::Number(cnt as f64)
        }
        AggOp::CountA => {
            let cnt = rows.iter().filter(|&&r| row_active(r) && vals.get(r).is_some_and(is_non_empty_value)).count();
            #[allow(clippy::cast_precision_loss)]
            FormulaValue::Number(cnt as f64)
        }
        AggOp::CountIf { has_value_expr } => {
            let cnt = rows
                .iter()
                .filter(|&&r| {
                    row_active(r)
                        && conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) == Some(true)
                        && (!has_value_expr || vals.get(r).and_then(FormulaValue::as_finite_f64).is_some())
                })
                .count();
            #[allow(clippy::cast_precision_loss)]
            FormulaValue::Number(cnt as f64)
        }
        AggOp::CountAIf => {
            let cnt = rows
                .iter()
                .filter(|&&r| {
                    row_active(r)
                        && conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) == Some(true)
                        && vals.get(r).is_some_and(is_non_empty_value)
                })
                .count();
            #[allow(clippy::cast_precision_loss)]
            FormulaValue::Number(cnt as f64)
        }
        _ => {
            let is_cond = matches!(op, AggOp::SumIf | AggOp::MeanIf | AggOp::MinIf | AggOp::MaxIf | AggOp::SdIf | AggOp::SemIf);
            let mut nums: Vec<f64> = Vec::new();
            for &r in rows {
                if !row_active(r) {
                    continue;
                }
                if is_cond && conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) != Some(true) {
                    continue;
                }
                if let Some(x) = vals.get(r).and_then(FormulaValue::as_finite_f64) {
                    nums.push(x);
                }
            }
            match op {
                AggOp::Sum | AggOp::SumIf => FormulaValue::from_f64(sum::sum(&nums)),
                AggOp::Mean | AggOp::MeanIf => sum::mean(&nums).map_or(FormulaValue::Missing, FormulaValue::from_f64),
                AggOp::Sd | AggOp::SdIf => sum::sample_sd(&nums).map_or(FormulaValue::Missing, FormulaValue::from_f64),
                AggOp::Sem | AggOp::SemIf => {
                    sum::SummaryMoments::from_slice(&nums).and_then(|m| m.sem()).map_or(FormulaValue::Missing, FormulaValue::from_f64)
                }
                AggOp::Var => sum::sample_variance(&nums).map_or(FormulaValue::Missing, FormulaValue::from_f64),
                AggOp::MinCol | AggOp::MinIf => nums.into_iter().reduce(f64::min).map_or(FormulaValue::Missing, FormulaValue::from_f64),
                AggOp::MaxCol | AggOp::MaxIf => nums.into_iter().reduce(f64::max).map_or(FormulaValue::Missing, FormulaValue::from_f64),
                AggOp::GeoMean => {
                    if nums.is_empty() || nums.iter().any(|&v| v <= 0.0) {
                        FormulaValue::Missing
                    } else {
                        let mut log_acc = sum::NeumaierSum::new();
                        for &v in &nums {
                            log_acc.add(v.ln());
                        }
                        #[allow(clippy::cast_precision_loss)]
                        FormulaValue::from_f64((log_acc.total() / (nums.len() as f64)).exp())
                    }
                }
                AggOp::Median => {
                    nums.sort_unstable_by(f64::total_cmp);
                    formula_percentile(&nums, 50.0, QuantileMethod::Type6)
                }
                AggOp::Iqr(method) => {
                    nums.sort_unstable_by(f64::total_cmp);
                    match (formula_percentile(&nums, 75.0, *method).as_finite_f64(), formula_percentile(&nums, 25.0, *method).as_finite_f64()) {
                        (Some(q3), Some(q1)) => FormulaValue::from_f64(q3 - q1),
                        _ => FormulaValue::Missing,
                    }
                }
                AggOp::Percentile { p_pct, method } => {
                    nums.sort_unstable_by(f64::total_cmp);
                    formula_percentile(&nums, *p_pct, *method)
                }
                AggOp::Count | AggOp::CountA | AggOp::CountIf { .. } | AggOp::CountAIf => FormulaValue::Missing,
            }
        }
    }
}

fn single_arg<'a>(lower: &str, args: &'a [Expr]) -> Result<&'a Expr, TransformError> {
    let [arg0] = args else {
        return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("1"), actual: args.len() });
    };
    Ok(arg0)
}

fn pair_args<'a>(lower: &str, args: &'a [Expr]) -> Result<(&'a Expr, &'a Expr), TransformError> {
    let [arg0, arg1] = args else {
        return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("2"), actual: args.len() });
    };
    Ok((arg0, arg1))
}

pub(super) fn try_eval_aggregate_call(
    lower: &str,
    args: &[Expr],
    filter: Option<&Expr>,
    window: Option<&WindowSpec>,
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Option<Vec<FormulaValue>>, TransformError> {
    let n = ctx.row_count();
    let has_clauses = filter.is_some() || window.is_some();

    let (op, vals, conds): (AggOp, Option<SharedValues>, Option<SharedValues>) = match lower {
        "sum" | "mean" | "min" | "max" => {
            let [arg0] = args else {
                if has_clauses {
                    return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("1"), actual: args.len() });
                }
                return Ok(None);
            };
            let op = match lower {
                "sum" => AggOp::Sum,
                "mean" => AggOp::Mean,
                "min" => AggOp::MinCol,
                _ => AggOp::MaxCol,
            };
            (op, Some(eval_column_expr_shared_with_runtime(arg0, ctx, rt)?), None)
        }
        "count" | "counta" | "sd" | "stdev" | "sem" | "stderr" | "var" | "median" | "min_col" | "col_min" | "max_col" | "col_max" | "geo_mean" => {
            let arg0 = single_arg(lower, args)?;
            let op = match lower {
                "count" => AggOp::Count,
                "counta" => AggOp::CountA,
                "sd" | "stdev" => AggOp::Sd,
                "sem" | "stderr" => AggOp::Sem,
                "var" => AggOp::Var,
                "median" => AggOp::Median,
                "min_col" | "col_min" => AggOp::MinCol,
                "max_col" | "col_max" => AggOp::MaxCol,
                _ => AggOp::GeoMean,
            };
            (op, Some(eval_column_expr_shared_with_runtime(arg0, ctx, rt)?), None)
        }
        "iqr" => {
            let (arg0, arg1) = match args {
                [a0] => (a0, None),
                [a0, a1] => (a0, Some(a1)),
                _ => {
                    return Err(TransformError::ArityMismatch {
                        function: String::from("iqr"),
                        expected: String::from("1 or 2"),
                        actual: args.len(),
                    });
                }
            };
            let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
            let method = if let Some(arg1) = arg1 { eval_quantile_method_arg(arg1, ctx, rt)? } else { QuantileMethod::Type6 };
            (AggOp::Iqr(method), Some(vals), None)
        }
        "percentile" | "quantile" => {
            let (arg0, arg1, arg2) = match args {
                [a0, a1] => (a0, a1, None),
                [a0, a1, a2] => (a0, a1, Some(a2)),
                _ => {
                    return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("2 or 3"), actual: args.len() });
                }
            };
            let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
            let p_val = eval_scalar_const_arg(arg1, ctx, rt)?;
            let p_pct = if lower == "quantile" { p_val * 100.0 } else { p_val };
            let method = if let Some(arg2) = arg2 { eval_quantile_method_arg(arg2, ctx, rt)? } else { QuantileMethod::Type6 };
            (AggOp::Percentile { p_pct, method }, Some(vals), None)
        }
        "countif" => match args {
            [arg0] => {
                let cond_vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
                (AggOp::CountIf { has_value_expr: false }, None, Some(cond_vals))
            }
            [arg0, arg1] => {
                if let Expr::Text(lit) = arg1
                    && !is_condition_ast(arg0)
                {
                    let val_col = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
                    let cond_vals: Vec<FormulaValue> = val_col
                        .iter()
                        .map(|v| match v {
                            FormulaValue::Text(s) => FormulaValue::Number(if eq_text_case_insensitive(s, lit) { 1.0 } else { 0.0 }),
                            _ => FormulaValue::Number(0.0),
                        })
                        .collect();
                    (AggOp::CountIf { has_value_expr: false }, None, Some(Rc::new(cond_vals)))
                } else {
                    let (cond_vals, val_col) = resolve_cond_val_pair(arg0, arg1, ctx, rt)?;
                    (AggOp::CountIf { has_value_expr: true }, Some(val_col), Some(cond_vals))
                }
            }
            _ => {
                return Err(TransformError::ArityMismatch {
                    function: String::from("countif"),
                    expected: String::from("1 or 2"),
                    actual: args.len(),
                });
            }
        },
        "countaif" | "sumif" | "meanif" | "minif" | "maxif" | "stdevif" | "sdif" | "stderrif" | "semif" => {
            let (arg0, arg1) = pair_args(lower, args)?;
            let (cond_vals, val_col) = resolve_cond_val_pair(arg0, arg1, ctx, rt)?;
            let op = match lower {
                "countaif" => AggOp::CountAIf,
                "sumif" => AggOp::SumIf,
                "meanif" => AggOp::MeanIf,
                "minif" => AggOp::MinIf,
                "maxif" => AggOp::MaxIf,
                "stdevif" | "sdif" => AggOp::SdIf,
                _ => AggOp::SemIf,
            };
            (op, Some(val_col), Some(cond_vals))
        }
        _ => return Ok(None),
    };

    let vals_slice = vals.as_deref().map_or(&[][..], Vec::as_slice);
    let conds_slice = conds.as_deref().map(Vec::as_slice);
    rt.charge_ops(n)?;
    let where_mask = eval_where_mask(filter, n, ctx, rt)?;
    let Some(wspec) = window else {
        let all_rows: Vec<usize> = (0..n).collect();
        let val = compute_agg_over_rows(&op, &all_rows, where_mask.as_deref(), vals_slice, conds_slice);
        return Ok(Some(broadcast_formula_value(val, n, false, rt)?));
    };

    let resolved_frame = wspec.frame.as_ref().map(|f| ResolvedFrame::resolve(f, ctx, rt)).transpose()?;
    // Under explicit `ROWS` framing, `WHERE`/`FILTER` excludes non-matching rows before sorting and
    // framing so excluded rows evaluate to `Missing` rather than participating in positional offsets.
    // Without `ROWS`, `WHERE` remains non-destructive and broadcasts the filtered partition aggregate.
    let partition_mask = if resolved_frame.is_some() { where_mask.as_deref() } else { None };
    let prep = prepare_partitions_and_order(&wspec.partition_by, &wspec.order_by, partition_mask, n, ctx, rt)?;

    let mut out = vec![FormulaValue::Missing; n];
    for part in &prep.partitions {
        rt.check_cancelled()?;
        let Some(frame) = resolved_frame else {
            // `ORDER BY` without an explicit `ROWS` clause evaluates over the full partition.
            let agg_val = compute_agg_over_rows(&op, part, where_mask.as_deref(), vals_slice, conds_slice);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val.clone();
                }
            }
            continue;
        };
        eval_framed_agg_partition(
            &FramedAggSpec { op: &op, resolved_frame: frame, where_mask: where_mask.as_deref(), vals: vals_slice, conds: conds_slice },
            part,
            &mut out,
            rt,
        )?;
    }
    Ok(Some(out))
}

/// Amortized `O(1)`-per-step two-stack sliding-window aggregator for any associative semigroup.
///
/// Maintains monotonic window ranges `[lo, hi_excl)` without subtraction, avoiding catastrophic
/// cancellation and `Inf - Inf` overflow while bounding total work to `<= 3 * m` combines (`O(m)`).
pub(super) struct SwagWindow<T: Copy, F: Fn(T, T) -> T> {
    front: Vec<(T, T)>,
    back: Vec<(T, T)>,
    combine: F,
}

impl<T: Copy, F: Fn(T, T) -> T> SwagWindow<T, F> {
    pub(super) fn new(combine: F) -> Self {
        Self { front: Vec::new(), back: Vec::new(), combine }
    }

    fn clear(&mut self) {
        self.front.clear();
        self.back.clear();
    }

    pub(super) fn push(&mut self, val: T) {
        let agg = match self.back.last() {
            Some(&(_, prev)) => (self.combine)(prev, val),
            None => val,
        };
        self.back.push((val, agg));
    }

    pub(super) fn pop(&mut self) {
        if self.front.is_empty() {
            while let Some((v, _)) = self.back.pop() {
                let agg = match self.front.last() {
                    Some(&(_, prev)) => (self.combine)(v, prev),
                    None => v,
                };
                self.front.push((v, agg));
            }
        }
        let _ = self.front.pop();
    }

    pub(super) fn query(&self) -> Option<T> {
        match (self.front.last(), self.back.last()) {
            (Some(&(_, f)), Some(&(_, b))) => Some((self.combine)(f, b)),
            (Some(&(_, f)), None) => Some(f),
            (None, Some(&(_, b))) => Some(b),
            (None, None) => None,
        }
    }

    pub(super) fn advance_to<G: Fn(usize) -> T>(&mut self, cur_lo: &mut usize, cur_hi: &mut usize, lo: usize, hi_excl: usize, elem: G) {
        if *cur_hi <= lo {
            self.clear();
            *cur_lo = lo;
            *cur_hi = lo;
        }
        while *cur_hi < hi_excl {
            self.push(elem(*cur_hi));
            *cur_hi += 1;
        }
        while *cur_lo < lo {
            self.pop();
            *cur_lo += 1;
        }
    }
}

/// Associative parallel summary moments (Chan, Golub, & LeVeque 1979) with Neumaier sum
/// and exact power-of-two `M2` rescaling so neither `mean([1e308, 1e308])` nor `sd([-1e160, 1e160])` overflows.
#[derive(Clone, Copy)]
pub(super) struct MomentsAgg {
    pub(super) count: usize,
    sum: sum::NeumaierSum,
    pub(super) mean: f64,
    min: f64,
    max: f64,
    scale: f64,
    m2_scaled: f64,
}

impl MomentsAgg {
    pub(super) const fn empty() -> Self {
        Self { count: 0, sum: sum::NeumaierSum::new(), mean: 0.0, min: f64::INFINITY, max: f64::NEG_INFINITY, scale: 0.0, m2_scaled: 0.0 }
    }

    pub(super) fn single(x: f64) -> Self {
        let mut s = sum::NeumaierSum::new();
        s.add(x);
        Self { count: 1, sum: s, mean: x, min: x, max: x, scale: 0.0, m2_scaled: 0.0 }
    }

    pub(super) fn combine(a: Self, b: Self) -> Self {
        if a.count == 0 {
            return b;
        }
        if b.count == 0 {
            return a;
        }
        let count = a.count + b.count;
        let mut s = a.sum;
        s.merge(b.sum);
        let min = a.min.min(b.min);
        let max = a.max.max(b.max);
        if min == max {
            return Self { count, sum: s, mean: min, min, max, scale: 0.0, m2_scaled: 0.0 };
        }
        #[allow(clippy::cast_precision_loss)]
        let na = a.count as f64;
        #[allow(clippy::cast_precision_loss)]
        let nb = b.count as f64;
        #[allow(clippy::cast_precision_loss)]
        let n_f = count as f64;
        let total = s.total();
        let mean = if total.is_finite() { total / n_f } else { (na / n_f) * a.mean + (nb / n_f) * b.mean };

        let raw_delta = b.mean - a.mean;
        let ref_mag = a.scale.max(b.scale).max(if raw_delta.is_finite() { raw_delta.abs() } else { a.mean.abs().max(b.mean.abs()) });
        if ref_mag == 0.0 {
            return Self { count, sum: s, mean, min, max, scale: 0.0, m2_scaled: 0.0 };
        }
        let new_scale = if ref_mag > 1e130 || ref_mag < 1e-140 {
            #[allow(clippy::cast_possible_truncation)]
            let shift = (ref_mag.log2().floor() as i32).clamp_or_lo(-1000, 1000);
            2.0_f64.powi(shift)
        } else {
            a.scale.max(b.scale).max(1.0)
        };
        let fa = a.scale / new_scale;
        let fb = b.scale / new_scale;
        let delta_s = if raw_delta.is_finite() { raw_delta / new_scale } else { (b.mean / new_scale) - (a.mean / new_scale) };
        let weight = na * (nb / n_f);
        let m2_scaled = a.m2_scaled * (fa * fa) + b.m2_scaled * (fb * fb) + delta_s * delta_s * weight;
        Self { count, sum: s, mean, min, max, scale: new_scale, m2_scaled }
    }

    pub(super) fn sum_val(self, empty_as_zero: bool) -> FormulaValue {
        if self.count == 0 {
            return if empty_as_zero { FormulaValue::Number(0.0) } else { FormulaValue::Missing };
        }
        FormulaValue::from_f64(self.sum.total())
    }

    pub(super) fn mean_val(self) -> FormulaValue {
        if self.count == 0 { FormulaValue::Missing } else { FormulaValue::from_f64(self.mean) }
    }

    pub(super) fn sd_val(self) -> FormulaValue {
        if self.count < 2 {
            return FormulaValue::Missing;
        }
        #[allow(clippy::cast_precision_loss)]
        let denom = (self.count - 1) as f64;
        FormulaValue::from_f64(self.scale * (self.m2_scaled / denom).max(0.0).sqrt())
    }

    fn sem_val(self) -> FormulaValue {
        if self.count < 2 {
            return FormulaValue::Missing;
        }
        #[allow(clippy::cast_precision_loss)]
        let denom = ((self.count - 1) as f64) * (self.count as f64);
        FormulaValue::from_f64(self.scale * (self.m2_scaled / denom).max(0.0).sqrt())
    }

    fn var_val(self) -> FormulaValue {
        if self.count < 2 {
            return FormulaValue::Missing;
        }
        #[allow(clippy::cast_precision_loss)]
        let denom = (self.count - 1) as f64;
        let v = (self.m2_scaled / denom).max(0.0);
        FormulaValue::from_f64((v * self.scale) * self.scale)
    }
}

#[derive(Clone, Copy)]
struct GeoMeanAgg {
    count: usize,
    has_non_pos: bool,
    log_sum: sum::NeumaierSum,
}

impl GeoMeanAgg {
    const fn empty() -> Self {
        Self { count: 0, has_non_pos: false, log_sum: sum::NeumaierSum::new() }
    }

    fn single(x: f64) -> Self {
        if x <= 0.0 {
            Self { count: 1, has_non_pos: true, log_sum: sum::NeumaierSum::new() }
        } else {
            let mut s = sum::NeumaierSum::new();
            s.add(x.ln());
            Self { count: 1, has_non_pos: false, log_sum: s }
        }
    }

    fn combine(a: Self, b: Self) -> Self {
        let mut s = a.log_sum;
        s.merge(b.log_sum);
        Self { count: a.count + b.count, has_non_pos: a.has_non_pos || b.has_non_pos, log_sum: s }
    }

    fn finish(self) -> FormulaValue {
        if self.count == 0 || self.has_non_pos {
            return FormulaValue::Missing;
        }
        #[allow(clippy::cast_precision_loss)]
        let mean_ln = self.log_sum.total() / (self.count as f64);
        FormulaValue::from_f64(mean_ln.exp())
    }
}

/// Coordinate-compressed Fenwick tree supporting `O(log m)` multiset insert/remove and Type-7
/// quantile queries (`Median`, `Iqr`, `Percentile`) over sliding/cumulative window frames.
struct OrderStatWindow {
    unique: Vec<f64>,
    bit: Vec<usize>,
    count: usize,
    highest_pow2: usize,
}

impl OrderStatWindow {
    fn from_values(active: &[Option<f64>]) -> (Self, Vec<Option<usize>>) {
        let mut unique: Vec<f64> = active.iter().copied().flatten().collect();
        unique.sort_unstable_by(f64::total_cmp);
        unique.dedup();
        let ranks: Vec<Option<usize>> = active.iter().map(|opt| opt.map(|x| unique.partition_point(|&v| v < x))).collect();
        let len = unique.len();
        let highest_pow2 = if len == 0 { 0 } else { 1_usize << (usize::BITS - 1 - len.leading_zeros()) };
        let bit = vec![0_usize; len + 1];
        (Self { unique, bit, count: 0, highest_pow2 }, ranks)
    }

    fn insert(&mut self, rank: usize) {
        self.count += 1;
        let mut i = rank + 1;
        while let Some(slot) = self.bit.get_mut(i) {
            *slot += 1;
            i += i.isolate_lowest_one();
        }
    }

    fn remove(&mut self, rank: usize) {
        self.count = self.count.saturating_sub(1);
        let mut i = rank + 1;
        while let Some(slot) = self.bit.get_mut(i) {
            *slot = slot.saturating_sub(1);
            i += i.isolate_lowest_one();
        }
    }

    fn kth(&self, k: usize) -> Option<f64> {
        if k >= self.count || self.unique.is_empty() {
            return None;
        }
        let mut idx = 0_usize;
        let mut rem = k;
        let mut step = self.highest_pow2;
        while step > 0 {
            let next = idx + step;
            if let Some(&cnt) = self.bit.get(next)
                && cnt <= rem
            {
                rem -= cnt;
                idx = next;
            }
            step >>= 1;
        }
        self.unique.get(idx).copied()
    }

    fn percentile(&self, p_percent: f64, method: QuantileMethod) -> FormulaValue {
        if self.count == 0 || !p_percent.is_finite() || !(0.0..=100.0).contains(&p_percent) {
            return FormulaValue::Missing;
        }
        if self.count == 1 {
            return self.kth(0).map_or(FormulaValue::Missing, FormulaValue::from_f64);
        }
        let pc = (p_percent / 100.0).clamp_or_lo(0.0, 1.0);
        #[allow(clippy::cast_precision_loss)]
        let idx = match method {
            QuantileMethod::Type6 => (pc * ((self.count + 1) as f64) - 1.0).clamp_or_lo(0.0, (self.count - 1) as f64),
            QuantileMethod::Type7 => pc * ((self.count - 1) as f64),
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let lo = (idx.floor() as usize).min(self.count - 1);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let hi = (idx.ceil() as usize).min(self.count - 1);
        let Some(lo_v) = self.kth(lo) else {
            return FormulaValue::Missing;
        };
        if lo == hi {
            return FormulaValue::from_f64(lo_v);
        }
        let Some(hi_v) = self.kth(hi) else {
            return FormulaValue::Missing;
        };
        #[allow(clippy::cast_precision_loss)]
        let frac = idx - (lo as f64);
        let diff = hi_v - lo_v;
        let out = if diff.is_finite() { lo_v + frac * diff } else { (1.0 - frac) * lo_v + frac * hi_v };
        FormulaValue::from_f64(out)
    }
}

fn active_numeric_for_agg(
    op: &AggOp,
    part: &[usize],
    where_mask: Option<&[bool]>,
    vals: &[FormulaValue],
    conds: Option<&[FormulaValue]>,
) -> Vec<Option<f64>> {
    let is_cond = matches!(op, AggOp::SumIf | AggOp::MeanIf | AggOp::MinIf | AggOp::MaxIf | AggOp::SdIf | AggOp::SemIf);
    part.iter()
        .map(|&r| {
            if where_mask.is_some_and(|m| !m.get(r).copied().unwrap_or(false)) {
                return None;
            }
            if is_cond && conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) != Some(true) {
                return None;
            }
            vals.get(r).and_then(FormulaValue::as_finite_f64)
        })
        .collect()
}

fn active_count_flags(op: &AggOp, part: &[usize], where_mask: Option<&[bool]>, vals: &[FormulaValue], conds: Option<&[FormulaValue]>) -> Vec<usize> {
    part.iter()
        .map(|&r| {
            if where_mask.is_some_and(|m| !m.get(r).copied().unwrap_or(false)) {
                return 0;
            }
            let keep = match op {
                AggOp::Count => vals.get(r).and_then(FormulaValue::as_finite_f64).is_some(),
                AggOp::CountA => vals.get(r).is_some_and(is_non_empty_value),
                AggOp::CountIf { has_value_expr } => {
                    conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) == Some(true)
                        && (!has_value_expr || vals.get(r).and_then(FormulaValue::as_finite_f64).is_some())
                }
                AggOp::CountAIf => {
                    conds.and_then(|c| c.get(r)).and_then(FormulaValue::as_bool) == Some(true) && vals.get(r).is_some_and(is_non_empty_value)
                }
                _ => false,
            };
            usize::from(keep)
        })
        .collect()
}

struct FramedAggSpec<'a> {
    op: &'a AggOp,
    resolved_frame: ResolvedFrame,
    where_mask: Option<&'a [bool]>,
    vals: &'a [FormulaValue],
    conds: Option<&'a [FormulaValue]>,
}

fn eval_framed_agg_partition(spec: &FramedAggSpec<'_>, part: &[usize], out: &mut [FormulaValue], rt: &EvalRuntime<'_>) -> Result<(), TransformError> {
    let &FramedAggSpec { op, resolved_frame, where_mask, vals, conds } = spec;
    let m = part.len();
    if m == 0 {
        return Ok(());
    }
    match op {
        AggOp::Count | AggOp::CountA | AggOp::CountIf { .. } | AggOp::CountAIf => {
            let flags = active_count_flags(op, part, where_mask, vals, conds);
            let mut prefix = Vec::with_capacity(m + 1);
            prefix.push(0_usize);
            let mut acc = 0_usize;
            for f in flags {
                acc += f;
                prefix.push(acc);
            }
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let agg_val = match resolved_frame.bounds_for(pos, m) {
                    Some((lo, hi)) => {
                        let diff = prefix.get(hi + 1).copied().unwrap_or(0).saturating_sub(prefix.get(lo).copied().unwrap_or(0));
                        #[allow(clippy::cast_precision_loss)]
                        FormulaValue::Number(diff as f64)
                    }
                    None => op.empty_frame_value(),
                };
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val;
                }
            }
        }
        AggOp::MinCol | AggOp::MinIf | AggOp::MaxCol | AggOp::MaxIf => {
            let is_min = matches!(op, AggOp::MinCol | AggOp::MinIf);
            let active = active_numeric_for_agg(op, part, where_mask, vals, conds);
            let mut swag = SwagWindow::new(|a: Option<f64>, b: Option<f64>| match (a, b) {
                (Some(x), Some(y)) => Some(if is_min { x.min(y) } else { x.max(y) }),
                (Some(x), None) | (None, Some(x)) => Some(x),
                (None, None) => None,
            });
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let agg_val = match resolved_frame.bounds_for(pos, m) {
                    Some((lo, hi)) => {
                        swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| active.get(i).copied().flatten());
                        swag.query().flatten().map_or(FormulaValue::Missing, FormulaValue::from_f64)
                    }
                    None => op.empty_frame_value(),
                };
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val;
                }
            }
        }
        AggOp::GeoMean => {
            let active = active_numeric_for_agg(op, part, where_mask, vals, conds);
            let mut swag = SwagWindow::new(GeoMeanAgg::combine);
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let agg_val = match resolved_frame.bounds_for(pos, m) {
                    Some((lo, hi)) => {
                        swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| {
                            active.get(i).copied().flatten().map_or(GeoMeanAgg::empty(), GeoMeanAgg::single)
                        });
                        swag.query().map_or(FormulaValue::Missing, GeoMeanAgg::finish)
                    }
                    None => op.empty_frame_value(),
                };
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val;
                }
            }
        }
        AggOp::Median | AggOp::Iqr(_) | AggOp::Percentile { .. } => {
            let active = active_numeric_for_agg(op, part, where_mask, vals, conds);
            let (mut tree, ranks) = OrderStatWindow::from_values(&active);
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let agg_val = match resolved_frame.bounds_for(pos, m) {
                    Some((lo, hi)) => {
                        let hi_excl = hi + 1;
                        if cur_hi <= lo {
                            for rk in ranks.get(cur_lo..cur_hi).unwrap_or_default().iter().flatten() {
                                tree.remove(*rk);
                            }
                            cur_lo = lo;
                            cur_hi = lo;
                        }
                        while cur_hi < hi_excl {
                            if let Some(rk) = ranks.get(cur_hi).copied().flatten() {
                                tree.insert(rk);
                            }
                            cur_hi += 1;
                        }
                        while cur_lo < lo {
                            if let Some(rk) = ranks.get(cur_lo).copied().flatten() {
                                tree.remove(rk);
                            }
                            cur_lo += 1;
                        }
                        match op {
                            AggOp::Median => tree.percentile(50.0, QuantileMethod::Type6),
                            AggOp::Percentile { p_pct, method } => tree.percentile(*p_pct, *method),
                            AggOp::Iqr(method) => {
                                match (tree.percentile(75.0, *method).as_finite_f64(), tree.percentile(25.0, *method).as_finite_f64()) {
                                    (Some(q3), Some(q1)) => FormulaValue::from_f64(q3 - q1),
                                    _ => FormulaValue::Missing,
                                }
                            }
                            _ => FormulaValue::Missing,
                        }
                    }
                    None => op.empty_frame_value(),
                };
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val;
                }
            }
        }
        AggOp::Sum | AggOp::SumIf | AggOp::Mean | AggOp::MeanIf | AggOp::Sd | AggOp::SdIf | AggOp::Sem | AggOp::SemIf | AggOp::Var => {
            let active = active_numeric_for_agg(op, part, where_mask, vals, conds);
            let mut swag = SwagWindow::new(MomentsAgg::combine);
            let (mut cur_lo, mut cur_hi) = (0_usize, 0_usize);
            for (pos, &r) in part.iter().enumerate() {
                rt.check_cancelled_periodic(pos)?;
                let agg_val = match resolved_frame.bounds_for(pos, m) {
                    Some((lo, hi)) => {
                        swag.advance_to(&mut cur_lo, &mut cur_hi, lo, hi + 1, |i| {
                            active.get(i).copied().flatten().map_or(MomentsAgg::empty(), MomentsAgg::single)
                        });
                        let agg = swag.query().unwrap_or_else(MomentsAgg::empty);
                        match op {
                            AggOp::Sum | AggOp::SumIf => agg.sum_val(true),
                            AggOp::Mean | AggOp::MeanIf => agg.mean_val(),
                            AggOp::Sd | AggOp::SdIf => agg.sd_val(),
                            AggOp::Sem | AggOp::SemIf => agg.sem_val(),
                            AggOp::Var => agg.var_val(),
                            _ => FormulaValue::Missing,
                        }
                    }
                    None => op.empty_frame_value(),
                };
                if let Some(slot) = out.get_mut(r) {
                    *slot = agg_val;
                }
            }
        }
    }
    Ok(())
}

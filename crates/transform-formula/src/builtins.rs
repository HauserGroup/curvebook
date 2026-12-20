//! Scalar built-in functions, operators, constants, RNG/concat helpers, and streaming reductions.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::rc::Rc;

use curvebook_math::{DeterministicRng, SafeClamp, dist, normalize_zero, special, sum};

use super::context::{DEFAULT_FORMULA_RNG_SEED, FormulaContext, FormulaValue};
use super::eval::{EvalRuntime, EvalSlot, SharedValues, eval_column_expr_shared_with_runtime, eval_expr_slot_with_runtime};
use super::window::eval_scalar_const_arg;
use curvebook_transform_core::TransformError;

use crate::parser::{BinaryOp, Expr, UnaryOp};

pub(super) fn eq_text_case_insensitive(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() { a.eq_ignore_ascii_case(b) } else { a.to_lowercase() == b.to_lowercase() }
}

pub(super) fn cmp_text_case_insensitive(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        a.bytes().map(|c| c.to_ascii_lowercase()).cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
    } else {
        a.to_lowercase().cmp(&b.to_lowercase())
    }
}

pub(super) fn is_non_empty_value(v: &FormulaValue) -> bool {
    v.is_valid()
}

fn seed_from_f64(v: f64) -> u64 {
    let norm = normalize_zero(v);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    if norm >= 0.0 && norm.fract() == 0.0 && norm < (u64::MAX as f64) { norm as u64 } else { norm.to_bits() }
}

fn next_rng_seed(base_seed: u64, counter: &mut u64) -> u64 {
    let idx = *counter;
    *counter = counter.wrapping_add(1);
    if idx == 0 { base_seed } else { base_seed ^ idx.wrapping_mul(0x9E37_79B9_7F4A_7C15) }
}

/// Returns `true` only for reserved non-column keyword literals (`true`, `false`, `nan`)
/// so static dependency extraction never skips column names such as `Null`, `E`, `e`, `pi`, or `tau`.
pub(crate) fn is_builtin_constant(name: &str) -> bool {
    reserved_literal(name.trim()).is_some()
}

pub(crate) fn is_math_constant(name: &str) -> bool {
    math_constant(name).is_some()
}

pub(super) fn reserved_literal(name: &str) -> Option<FormulaValue> {
    if name.eq_ignore_ascii_case("true") {
        Some(FormulaValue::Number(1.0))
    } else if name.eq_ignore_ascii_case("false") {
        Some(FormulaValue::Number(0.0))
    } else if name.eq_ignore_ascii_case("nan") {
        Some(FormulaValue::Missing)
    } else {
        None
    }
}

pub(super) fn math_constant(name: &str) -> Option<FormulaValue> {
    if name.eq_ignore_ascii_case("pi") {
        Some(FormulaValue::Number(std::f64::consts::PI))
    } else if name.eq_ignore_ascii_case("e") {
        Some(FormulaValue::Number(std::f64::consts::E))
    } else if name.eq_ignore_ascii_case("tau") {
        Some(FormulaValue::Number(std::f64::consts::TAU))
    } else {
        None
    }
}

pub(super) fn apply_unary(op: UnaryOp, val: &FormulaValue) -> FormulaValue {
    match op {
        UnaryOp::Pos => val.as_finite_f64().map_or(FormulaValue::Missing, FormulaValue::from_f64),
        UnaryOp::Neg => val.as_finite_f64().map_or(FormulaValue::Missing, |x| FormulaValue::from_f64(-x)),
        UnaryOp::Not => val.as_bool().map_or(FormulaValue::Missing, |b| FormulaValue::Number(if b { 0.0 } else { 1.0 })),
    }
}

pub(super) fn apply_binary(op: BinaryOp, lhs: &FormulaValue, rhs: &FormulaValue) -> FormulaValue {
    match op {
        // Strong Kleene three-valued logic (Kleene, *Introduction to Metamathematics*, 1952, §64):
        // `false and Missing -> false`, `true or Missing -> true`, otherwise `Missing`.
        BinaryOp::And => match (lhs.as_bool(), rhs.as_bool()) {
            (Some(false), _) | (_, Some(false)) => FormulaValue::Number(0.0),
            (Some(true), Some(true)) => FormulaValue::Number(1.0),
            _ => FormulaValue::Missing,
        },
        BinaryOp::Or => match (lhs.as_bool(), rhs.as_bool()) {
            (Some(true), _) | (_, Some(true)) => FormulaValue::Number(1.0),
            (Some(false), Some(false)) => FormulaValue::Number(0.0),
            _ => FormulaValue::Missing,
        },
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => apply_comparison(op, lhs, rhs),
        _ => {
            let (Some(a), Some(b)) = (lhs.as_finite_f64(), rhs.as_finite_f64()) else {
                return FormulaValue::Missing;
            };
            let out = match op {
                BinaryOp::Add => a + b,
                BinaryOp::Sub => a - b,
                BinaryOp::Mul => a * b,
                BinaryOp::Div => a / b,
                BinaryOp::Mod => {
                    if b == 0.0 {
                        f64::NAN
                    } else {
                        normalize_zero(a % b)
                    }
                }
                BinaryOp::Pow => a.powf(b),
                BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge | BinaryOp::And | BinaryOp::Or => f64::NAN,
            };
            FormulaValue::from_f64(out)
        }
    }
}

fn apply_comparison(op: BinaryOp, lhs: &FormulaValue, rhs: &FormulaValue) -> FormulaValue {
    match (lhs, rhs) {
        (FormulaValue::Number(a), FormulaValue::Number(b)) if a.is_finite() && b.is_finite() => {
            let Some(ordering) = a.partial_cmp(b) else {
                return FormulaValue::Missing;
            };
            FormulaValue::Number(if cmp_ordering_matches(op, ordering) { 1.0 } else { 0.0 })
        }
        (FormulaValue::Text(a), FormulaValue::Text(b)) => {
            let flag = match op {
                BinaryOp::Eq => eq_text_case_insensitive(a, b),
                BinaryOp::Ne => !eq_text_case_insensitive(a, b),
                _ => cmp_ordering_matches(op, cmp_text_case_insensitive(a, b)),
            };
            FormulaValue::Number(if flag { 1.0 } else { 0.0 })
        }
        _ => FormulaValue::Missing,
    }
}

fn cmp_ordering_matches(op: BinaryOp, ordering: Ordering) -> bool {
    match op {
        BinaryOp::Eq => ordering == Ordering::Equal,
        BinaryOp::Ne => ordering != Ordering::Equal,
        BinaryOp::Lt => ordering == Ordering::Less,
        BinaryOp::Le => ordering != Ordering::Greater,
        BinaryOp::Gt => ordering == Ordering::Greater,
        BinaryOp::Ge => ordering != Ordering::Less,
        _ => false,
    }
}

pub(super) fn check_arity(name: &str, args: &[Expr], expected: usize) -> Result<(), TransformError> {
    if args.len() != expected {
        return Err(TransformError::ArityMismatch { function: name.to_owned(), expected: expected.to_string(), actual: args.len() });
    }
    Ok(())
}

pub(super) fn check_min_arity(name: &str, args: &[Expr], min: usize) -> Result<(), TransformError> {
    if args.len() < min {
        return Err(TransformError::ArityMismatch { function: name.to_owned(), expected: format!("at least {min}"), actual: args.len() });
    }
    Ok(())
}

pub(super) fn take_or_clone_slot_value(
    slot: &mut EvalSlot,
    row: usize,
    fn_name: &str,
    n: usize,
    charged_so_far: &mut usize,
    rt: &EvalRuntime<'_>,
) -> Result<FormulaValue, TransformError> {
    match slot {
        EvalSlot::Column(col) => Ok(col.get_mut(row).map_or(FormulaValue::Missing, |v| std::mem::replace(v, FormulaValue::Missing))),
        EvalSlot::Scalar(val) => {
            if let FormulaValue::Text(s) = val {
                *charged_so_far = charged_so_far.saturating_add(s.len());
                let remaining_bytes = rt.remaining_text_bytes();
                if *charged_so_far > remaining_bytes {
                    return Err(TransformError::InvalidSpec {
                        message: format!(
                            "`{fn_name}` text output ({charged_so_far} bytes across {n} rows) exceeds remaining text memory budget ({remaining_bytes} of {} bytes)",
                            rt.max_text_bytes()
                        ),
                    });
                }
            }
            Ok(val.clone())
        }
        EvalSlot::SharedColumn(rc) => {
            let Some(val) = rc.get(row) else {
                return Ok(FormulaValue::Missing);
            };
            if let FormulaValue::Text(s) = val {
                *charged_so_far = charged_so_far.saturating_add(s.len());
                let remaining_bytes = rt.remaining_text_bytes();
                if *charged_so_far > remaining_bytes {
                    return Err(TransformError::InvalidSpec {
                        message: format!(
                            "`{fn_name}` text output ({charged_so_far} bytes across {n} rows) exceeds remaining text memory budget ({remaining_bytes} of {} bytes)",
                            rt.max_text_bytes()
                        ),
                    });
                }
            }
            Ok(val.clone())
        }
    }
}

fn eval_if_call(args: &[Expr], ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Vec<FormulaValue>, TransformError> {
    let [cond_expr, t_expr, f_expr] = args else {
        return Err(TransformError::ArityMismatch { function: String::from("if"), expected: String::from("3"), actual: args.len() });
    };
    let n = ctx.row_count();
    let cond = eval_column_expr_shared_with_runtime(cond_expr, ctx, rt)?;
    let mut bools = Vec::with_capacity(n);
    for r in 0..n {
        rt.check_cancelled_periodic(r)?;
        bools.push(cond.get(r).and_then(FormulaValue::as_bool));
    }
    let mut t_slot = if bools.contains(&Some(true)) { Some(eval_expr_slot_with_runtime(t_expr, ctx, rt)?) } else { None };
    let mut f_slot = if bools.contains(&Some(false)) { Some(eval_expr_slot_with_runtime(f_expr, ctx, rt)?) } else { None };
    rt.charge_ops(n)?;
    let mut out = Vec::with_capacity(n);
    let mut text_bytes = 0_usize;
    for (r, b) in bools.into_iter().enumerate() {
        rt.check_cancelled_periodic(r)?;
        let val = match b {
            Some(true) => match t_slot.as_mut() {
                Some(slot) => take_or_clone_slot_value(slot, r, "if", n, &mut text_bytes, rt)?,
                None => FormulaValue::Missing,
            },
            Some(false) => match f_slot.as_mut() {
                Some(slot) => take_or_clone_slot_value(slot, r, "if", n, &mut text_bytes, rt)?,
                None => FormulaValue::Missing,
            },
            None => FormulaValue::Missing,
        };
        out.push(val);
    }
    rt.charge_text_bytes(text_bytes)?;
    Ok(out)
}

fn eval_coalesce_call(args: &[Expr], ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Vec<FormulaValue>, TransformError> {
    check_min_arity("coalesce", args, 1)?;
    let n = ctx.row_count();
    let mut out = vec![FormulaValue::Missing; n];
    let mut remaining_missing = n;
    for arg in args {
        if remaining_missing == 0 {
            break;
        }
        let mut slot = eval_expr_slot_with_runtime(arg, ctx, rt)?;
        rt.charge_ops(n)?;
        let mut text_bytes = 0_usize;
        for (r, out_val) in out.iter_mut().enumerate() {
            rt.check_cancelled_periodic(r)?;
            if out_val.is_valid() {
                continue;
            }
            let is_valid = match &slot {
                EvalSlot::Scalar(v) => v.is_valid(),
                EvalSlot::Column(c) => c.get(r).is_some_and(FormulaValue::is_valid),
                EvalSlot::SharedColumn(rc) => rc.get(r).is_some_and(FormulaValue::is_valid),
            };
            if is_valid {
                *out_val = take_or_clone_slot_value(&mut slot, r, "coalesce", n, &mut text_bytes, rt)?;
                remaining_missing = remaining_missing.saturating_sub(1);
            }
        }
        rt.charge_text_bytes(text_bytes)?;
    }
    Ok(out)
}

pub(super) fn try_eval_special_call(
    lower: &str,
    args: &[Expr],
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Option<Vec<FormulaValue>>, TransformError> {
    match lower {
        "if" => eval_if_call(args, ctx, rt).map(Some),
        "isnan" => {
            let [arg0] = args else {
                return Err(TransformError::ArityMismatch { function: String::from("isnan"), expected: String::from("1"), actual: args.len() });
            };
            let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
            rt.charge_ops(vals.len())?;
            let mut out = Vec::with_capacity(vals.len());
            for (r, v) in vals.iter().enumerate() {
                rt.check_cancelled_periodic(r)?;
                out.push(FormulaValue::Number(if v.as_finite_f64().is_none() { 1.0 } else { 0.0 }));
            }
            Ok(Some(out))
        }
        "isvalid" | "is_defined" => {
            let [arg0] = args else {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("1"), actual: args.len() });
            };
            let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
            rt.charge_ops(vals.len())?;
            let mut out = Vec::with_capacity(vals.len());
            for (r, v) in vals.iter().enumerate() {
                rt.check_cancelled_periodic(r)?;
                out.push(FormulaValue::Number(if v.is_valid() { 1.0 } else { 0.0 }));
            }
            Ok(Some(out))
        }
        "coalesce" => eval_coalesce_call(args, ctx, rt).map(Some),
        "pi" => eval_pi_call(args, ctx, rt).map(Some),
        "concatenate" | "concat" => eval_concatenate_call(lower, args, ctx, rt).map(Some),
        "gauss" => eval_gauss_call(args, ctx, rt).map(Some),
        "rnd" => eval_rnd_call(args, ctx, rt).map(Some),
        _ => Ok(None),
    }
}

fn eval_pi_call(args: &[Expr], ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Vec<FormulaValue>, TransformError> {
    let n = ctx.row_count();
    match args {
        [] => {
            rt.charge_ops(n)?;
            Ok(vec![FormulaValue::Number(std::f64::consts::PI); n])
        }
        [arg0] => {
            let vals = eval_column_expr_shared_with_runtime(arg0, ctx, rt)?;
            rt.charge_ops(vals.len())?;
            let mut out = Vec::with_capacity(vals.len());
            for (r, v) in vals.iter().enumerate() {
                rt.check_cancelled_periodic(r)?;
                out.push(v.as_finite_f64().map_or(FormulaValue::Missing, |x| FormulaValue::from_f64(x * std::f64::consts::PI)));
            }
            Ok(out)
        }
        _ => Err(TransformError::ArityMismatch { function: String::from("pi"), expected: String::from("0 or 1"), actual: args.len() }),
    }
}

fn format_concat_piece(val: &FormulaValue) -> Option<Cow<'_, str>> {
    match val {
        FormulaValue::Number(v) if v.is_finite() => Some(Cow::Owned(normalize_zero(*v).to_string())),
        FormulaValue::Text(s) => Some(Cow::Borrowed(s.as_str())),
        FormulaValue::Number(_) | FormulaValue::Missing => None,
    }
}

struct ConcatByteMeter<'a> {
    lower: &'a str,
    n: usize,
    total_bytes: &'a mut usize,
    arg_bytes: usize,
    rt: &'a EvalRuntime<'a>,
}

impl ConcatByteMeter<'_> {
    fn append(&mut self, buf: &mut String, has_any: &mut bool, val: &FormulaValue) -> Result<(), TransformError> {
        if let Some(s) = format_concat_piece(val) {
            *has_any = true;
            *self.total_bytes = self.total_bytes.saturating_add(s.len());
            self.arg_bytes = self.arg_bytes.saturating_add(s.len());
            let remaining_bytes = self.rt.remaining_text_bytes();
            if self.arg_bytes > remaining_bytes {
                return Err(TransformError::InvalidSpec {
                    message: format!(
                        "`{}` output ({} bytes across {} rows) exceeds remaining text memory budget ({remaining_bytes} of {} bytes)",
                        self.lower,
                        self.total_bytes,
                        self.n,
                        self.rt.max_text_bytes()
                    ),
                });
            }
            buf.push_str(&s);
        }
        Ok(())
    }
}

fn stream_concat_arg(
    lower: &str,
    arg_idx: usize,
    slot: EvalSlot,
    bufs: &mut [String],
    has_any: &mut [bool],
    total_bytes: &mut usize,
    rt: &mut EvalRuntime<'_>,
) -> Result<(), TransformError> {
    let n = bufs.len();
    match slot {
        EvalSlot::Scalar(val) => {
            if let Some(s) = format_concat_piece(&val) {
                let added = s.len().saturating_mul(n);
                *total_bytes = total_bytes.saturating_add(added);
                let remaining_bytes = rt.remaining_text_bytes();
                if added > remaining_bytes {
                    return Err(TransformError::InvalidSpec {
                        message: format!(
                            "`{lower}` output ({total_bytes} bytes across {n} rows) exceeds remaining text memory budget ({remaining_bytes} of {} bytes)",
                            rt.max_text_bytes()
                        ),
                    });
                }
                rt.charge_text_bytes(added)?;
                for (r, (buf, has)) in bufs.iter_mut().zip(has_any.iter_mut()).take(n).enumerate() {
                    rt.check_cancelled_periodic(r)?;
                    *has = true;
                    buf.push_str(&s);
                }
            }
        }
        EvalSlot::Column(col) if arg_idx == 0 => {
            let arg_bytes = {
                let mut meter = ConcatByteMeter { lower, n, total_bytes, arg_bytes: 0, rt };
                for (r, (val, (buf, has))) in col.into_iter().zip(bufs.iter_mut().zip(has_any.iter_mut())).take(n).enumerate() {
                    meter.rt.check_cancelled_periodic(r)?;
                    match val {
                        FormulaValue::Text(s) => {
                            *has = true;
                            *meter.total_bytes = meter.total_bytes.saturating_add(s.len());
                            *buf = s;
                        }
                        other => meter.append(buf, has, &other)?,
                    }
                }
                meter.arg_bytes
            };
            rt.charge_text_bytes(arg_bytes)?;
        }
        EvalSlot::Column(col) => {
            let arg_bytes = {
                let mut meter = ConcatByteMeter { lower, n, total_bytes, arg_bytes: 0, rt };
                for (r, (buf, has)) in bufs.iter_mut().zip(has_any.iter_mut()).take(n).enumerate() {
                    meter.rt.check_cancelled_periodic(r)?;
                    let val = col.get(r).unwrap_or(&FormulaValue::Missing);
                    meter.append(buf, has, val)?;
                }
                meter.arg_bytes
            };
            rt.charge_text_bytes(arg_bytes)?;
        }
        EvalSlot::SharedColumn(rc) => {
            let arg_bytes = {
                let mut meter = ConcatByteMeter { lower, n, total_bytes, arg_bytes: 0, rt };
                for (r, (buf, has)) in bufs.iter_mut().zip(has_any.iter_mut()).take(n).enumerate() {
                    meter.rt.check_cancelled_periodic(r)?;
                    let val = rc.get(r).unwrap_or(&FormulaValue::Missing);
                    meter.append(buf, has, val)?;
                }
                meter.arg_bytes
            };
            rt.charge_text_bytes(arg_bytes)?;
        }
    }
    Ok(())
}

fn eval_concatenate_call(
    lower: &str,
    args: &[Expr],
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    check_min_arity(lower, args, 1)?;
    let n = ctx.row_count();
    if n == 0 {
        for arg in args {
            let _ = eval_expr_slot_with_runtime(arg, ctx, rt)?;
        }
        return Ok(Vec::new());
    }
    let mut bufs: Vec<String> = vec![String::new(); n];
    let mut has_any: Vec<bool> = vec![false; n];
    let mut total_bytes = 0_usize;
    for (arg_idx, arg) in args.iter().enumerate() {
        let slot = eval_expr_slot_with_runtime(arg, ctx, rt)?;
        rt.charge_ops(n)?;
        stream_concat_arg(lower, arg_idx, slot, &mut bufs, &mut has_any, &mut total_bytes, rt)?;
    }
    Ok(bufs.into_iter().zip(has_any).map(|(buf, any)| if any { FormulaValue::Text(buf) } else { FormulaValue::Missing }).collect())
}

fn eval_gauss_call(args: &[Expr], ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Vec<FormulaValue>, TransformError> {
    let n = ctx.row_count();
    let (means, sds, base_seed): (Option<SharedValues>, Option<SharedValues>, u64) = match args {
        [] => (None, None, DEFAULT_FORMULA_RNG_SEED),
        [mean_e, sd_e] => (
            Some(eval_column_expr_shared_with_runtime(mean_e, ctx, rt)?),
            Some(eval_column_expr_shared_with_runtime(sd_e, ctx, rt)?),
            DEFAULT_FORMULA_RNG_SEED,
        ),
        [mean_e, sd_e, seed_e] => {
            let means = eval_column_expr_shared_with_runtime(mean_e, ctx, rt)?;
            let sds = eval_column_expr_shared_with_runtime(sd_e, ctx, rt)?;
            let seed_val = eval_scalar_const_arg(seed_e, ctx, rt)?;
            (Some(means), Some(sds), seed_from_f64(seed_val))
        }
        _ => return Err(TransformError::ArityMismatch { function: String::from("gauss"), expected: String::from("0, 2, or 3"), actual: args.len() }),
    };
    rt.charge_ops(n)?;
    let mut rng = DeterministicRng::from_seed(next_rng_seed(base_seed, &mut rt.rng_counter));
    let mut out = Vec::with_capacity(n);
    for r in 0..n {
        rt.check_cancelled_periodic(r)?;
        let mu = means.as_ref().map_or(Some(0.0), |c| c.get(r).and_then(FormulaValue::as_finite_f64));
        let sd = sds.as_ref().map_or(Some(1.0), |c| c.get(r).and_then(FormulaValue::as_finite_f64));
        let val = match (mu, sd) {
            (Some(mu), Some(sd)) if sd > 0.0 => rng.normal(mu, sd).map_or(FormulaValue::Missing, FormulaValue::from_f64),
            (Some(mu), Some(0.0)) => FormulaValue::from_f64(mu),
            _ => FormulaValue::Missing,
        };
        out.push(val);
    }
    Ok(out)
}

fn eval_rnd_call(args: &[Expr], ctx: &dyn FormulaContext, rt: &mut EvalRuntime<'_>) -> Result<Vec<FormulaValue>, TransformError> {
    let n = ctx.row_count();
    let (lows, highs, base_seed): (Option<SharedValues>, Option<SharedValues>, u64) = match args {
        [] => (None, None, DEFAULT_FORMULA_RNG_SEED),
        [hi_e] => (None, Some(eval_column_expr_shared_with_runtime(hi_e, ctx, rt)?), DEFAULT_FORMULA_RNG_SEED),
        [lo_e, hi_e] => (
            Some(eval_column_expr_shared_with_runtime(lo_e, ctx, rt)?),
            Some(eval_column_expr_shared_with_runtime(hi_e, ctx, rt)?),
            DEFAULT_FORMULA_RNG_SEED,
        ),
        [lo_e, hi_e, seed_e] => {
            let lows = eval_column_expr_shared_with_runtime(lo_e, ctx, rt)?;
            let highs = eval_column_expr_shared_with_runtime(hi_e, ctx, rt)?;
            let seed_val = eval_scalar_const_arg(seed_e, ctx, rt)?;
            (Some(lows), Some(highs), seed_from_f64(seed_val))
        }
        _ => {
            return Err(TransformError::ArityMismatch { function: String::from("rnd"), expected: String::from("0, 1, 2, or 3"), actual: args.len() });
        }
    };
    rt.charge_ops(n)?;
    let mut rng = DeterministicRng::from_seed(next_rng_seed(base_seed, &mut rt.rng_counter));
    let mut out = Vec::with_capacity(n);
    for r in 0..n {
        rt.check_cancelled_periodic(r)?;
        let lo = lows.as_ref().map_or(Some(0.0), |c| c.get(r).and_then(FormulaValue::as_finite_f64));
        let hi = highs.as_ref().map_or(Some(1.0), |c| c.get(r).and_then(FormulaValue::as_finite_f64));
        let val = match (lo, hi) {
            (Some(lo), Some(hi)) if lo < hi => {
                let u = rng.next_f64();
                let span = hi - lo;
                let drawn = if span.is_finite() { lo + u * span } else { lo * (1.0 - u) + hi * u };
                FormulaValue::from_f64(drawn)
            }
            (Some(lo), Some(hi)) if lo == hi => FormulaValue::from_f64(lo),
            _ => FormulaValue::Missing,
        };
        out.push(val);
    }
    Ok(out)
}

fn is_iterative_special_fn(lower: &str) -> bool {
    matches!(
        lower,
        "ibeta"
            | "igamma"
            | "igammac"
            | "besselj"
            | "bessely"
            | "besseli"
            | "besselk"
            | "hypgeometricm"
            | "hyp1f1"
            | "hypgeometricu"
            | "confluent_u"
            | "hypgeometricf"
            | "hyp2f1"
    )
}

pub(super) fn eval_scalar_call(
    lower: &str,
    args: &[Expr],
    ctx: &dyn FormulaContext,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    validate_scalar_call_arity(lower, args.len())?;
    match lower {
        "min" | "max" => return eval_streaming_minmax(args, ctx, lower == "min", rt),
        "sum" | "mean" => return eval_streaming_sum_or_mean(args, ctx, lower == "mean", rt),
        "and" | "or" => return eval_streaming_logic(args, ctx, lower == "and", rt),
        _ => {}
    }

    let n = ctx.row_count();
    let evaled: Vec<Rc<Vec<FormulaValue>>> = args.iter().map(|a| eval_column_expr_shared_with_runtime(a, ctx, rt)).collect::<Result<_, _>>()?;
    if is_iterative_special_fn(lower) {
        let mut out = Vec::with_capacity(n);
        for row in 0..n {
            rt.check_cancelled()?;
            let remaining = rt.remaining_ops();
            if remaining == 0 {
                return Err(TransformError::FormulaWorkLimitExceeded { ops: rt.budget.ops_used().saturating_add(1), limit: rt.budget.max_row_ops });
            }
            let (val_res, work, exceeded) = special::with_math_work_budget(remaining, || eval_scalar_row(lower, &evaled, row));
            let charged = if exceeded { remaining.saturating_add(1) } else { work.max(1) };
            rt.charge_ops(charged)?;
            out.push(val_res?);
        }
        return Ok(out);
    }
    rt.charge_ops(n)?;
    let mut out = Vec::with_capacity(n);
    for row in 0..n {
        rt.check_cancelled_periodic(row)?;
        let val = eval_scalar_row(lower, &evaled, row)?;
        out.push(val);
    }
    Ok(out)
}

fn eval_streaming_minmax(
    args: &[Expr],
    ctx: &dyn FormulaContext,
    is_min: bool,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let n = ctx.row_count();
    let mut acc: Vec<Option<f64>> = vec![None; n];
    for arg in args {
        let col = eval_column_expr_shared_with_runtime(arg, ctx, rt)?;
        rt.charge_ops(n)?;
        for (r, (slot, val)) in acc.iter_mut().zip(col.iter()).enumerate() {
            rt.check_cancelled_periodic(r)?;
            if let Some(v) = val.as_finite_f64() {
                *slot = Some(match *slot {
                    None => v,
                    Some(cur) if is_min => cur.min(v),
                    Some(cur) => cur.max(v),
                });
            }
        }
    }
    Ok(acc.into_iter().map(|opt| opt.map_or(FormulaValue::Missing, FormulaValue::from_f64)).collect())
}

#[derive(Clone, Copy)]
struct StreamingMean {
    sum: sum::NeumaierSum,
    mean_est: f64,
    count: usize,
}

impl StreamingMean {
    const fn new() -> Self {
        Self { sum: sum::NeumaierSum::new(), mean_est: 0.0, count: 0 }
    }

    fn add(&mut self, v: f64) {
        self.count += 1;
        self.sum.add(v);
        #[allow(clippy::cast_precision_loss)]
        let c = self.count as f64;
        self.mean_est += (v / c) - (self.mean_est / c);
    }

    fn finish(self, is_mean: bool) -> FormulaValue {
        if self.count == 0 {
            return FormulaValue::Missing;
        }
        let total = self.sum.total();
        if !is_mean {
            return FormulaValue::from_f64(total);
        }
        #[allow(clippy::cast_precision_loss)]
        let c = self.count as f64;
        FormulaValue::from_f64(if total.is_finite() { total / c } else { self.mean_est })
    }
}

fn eval_streaming_sum_or_mean(
    args: &[Expr],
    ctx: &dyn FormulaContext,
    is_mean: bool,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    let n = ctx.row_count();
    let mut accs = vec![StreamingMean::new(); n];
    for arg in args {
        let col = eval_column_expr_shared_with_runtime(arg, ctx, rt)?;
        rt.charge_ops(n)?;
        for (r, (acc, val)) in accs.iter_mut().zip(col.iter()).enumerate() {
            rt.check_cancelled_periodic(r)?;
            if let Some(v) = val.as_finite_f64() {
                acc.add(v);
            }
        }
    }
    Ok(accs.into_iter().map(|acc| acc.finish(is_mean)).collect())
}

fn eval_streaming_logic(
    args: &[Expr],
    ctx: &dyn FormulaContext,
    is_and: bool,
    rt: &mut EvalRuntime<'_>,
) -> Result<Vec<FormulaValue>, TransformError> {
    // 0 = neutral (true for AND, false for OR), 1 = saw Missing, 2 = absorbing (false for AND, true for OR)
    let n = ctx.row_count();
    let mut states = vec![0_u8; n];
    for arg in args {
        let col = eval_column_expr_shared_with_runtime(arg, ctx, rt)?;
        rt.charge_ops(n)?;
        for (r, (state, val)) in states.iter_mut().zip(col.iter()).enumerate() {
            rt.check_cancelled_periodic(r)?;
            if *state == 2 {
                continue;
            }
            match val.as_bool() {
                Some(false) if is_and => *state = 2,
                Some(true) if !is_and => *state = 2,
                Some(_) => {}
                None => *state = 1,
            }
        }
    }
    Ok(states
        .into_iter()
        .map(|s| match s {
            1 => FormulaValue::Missing,
            2 => FormulaValue::Number(if is_and { 0.0 } else { 1.0 }),
            _ => FormulaValue::Number(if is_and { 1.0 } else { 0.0 }),
        })
        .collect())
}

fn validate_scalar_call_arity(lower: &str, argc: usize) -> Result<(), TransformError> {
    match lower {
        "abs" | "sqrt" | "cbrt" | "sqr" | "ln" | "log10" | "log2" | "exp" | "exp10" | "sin" | "cos" | "tan" | "asin" | "arcsin" | "acos"
        | "arccos" | "atan" | "arctan" | "sinh" | "cosh" | "tanh" | "asinh" | "arcsinh" | "acosh" | "arccosh" | "atanh" | "arctanh" | "rad"
        | "deg" | "perc" | "fact" | "floor" | "ceil" | "trunc" | "int" | "sign" | "sgn" | "erf" | "erfc" | "gamma" | "lgamma" | "gammaln"
        | "lngamma" | "psi" | "digamma" | "logit" | "probit" | "norm_ppf" | "norm_inv" | "qnorm" | "inv_norm" | "arcsin_sqrt" | "not" => {
            if argc != 1 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("1"), actual: argc });
            }
        }
        "log" | "round" => {
            if argc != 1 && argc != 2 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("1 or 2"), actual: argc });
            }
        }
        "pow" | "mod" | "atan2" | "arctan2" | "igamma" | "igammac" | "beta" | "besselj" | "bessely" | "besseli" | "besselk" => {
            if argc != 2 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("2"), actual: argc });
            }
        }
        "clamp" | "ibeta" | "hypgeometricm" | "hyp1f1" | "hypgeometricu" | "confluent_u" => {
            if argc != 3 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("3"), actual: argc });
            }
        }
        "hypgeometricf" | "hyp2f1" => {
            if argc != 4 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("4"), actual: argc });
            }
        }
        "min" | "max" | "sum" | "mean" | "and" | "or" => {
            if argc == 0 {
                return Err(TransformError::ArityMismatch { function: lower.to_owned(), expected: String::from("at least 1"), actual: argc });
            }
        }
        _ => return Err(TransformError::UnknownFunction { name: lower.to_owned() }),
    }
    Ok(())
}

fn eval_scalar_row(lower: &str, cols: &[Rc<Vec<FormulaValue>>], row: usize) -> Result<FormulaValue, TransformError> {
    if lower == "not" {
        let b = cols.first().and_then(|c| c.get(row)).and_then(FormulaValue::as_bool);
        return Ok(b.map_or(FormulaValue::Missing, |flag| FormulaValue::Number(if flag { 0.0 } else { 1.0 })));
    }

    let Some(x) = cols.first().and_then(|c| c.get(row)).and_then(FormulaValue::as_finite_f64) else {
        return Ok(FormulaValue::Missing);
    };
    if cols.len() == 1 {
        return Ok(FormulaValue::from_f64(eval_unary_math(lower, x)));
    }
    let Some(y) = cols.get(1).and_then(|c| c.get(row)).and_then(FormulaValue::as_finite_f64) else {
        return Ok(FormulaValue::Missing);
    };
    if cols.len() == 2 {
        return Ok(FormulaValue::from_f64(eval_binary_math(lower, x, y)));
    }
    let Some(z) = cols.get(2).and_then(|c| c.get(row)).and_then(FormulaValue::as_finite_f64) else {
        return Ok(FormulaValue::Missing);
    };
    if cols.len() == 3 {
        return Ok(FormulaValue::from_f64(eval_ternary_math(lower, x, y, z)));
    }
    let Some(w) = cols.get(3).and_then(|c| c.get(row)).and_then(FormulaValue::as_finite_f64) else {
        return Ok(FormulaValue::Missing);
    };
    if cols.len() == 4 {
        return Ok(FormulaValue::from_f64(eval_quaternary_math(lower, x, y, z, w)));
    }
    Ok(FormulaValue::Missing)
}

fn as_exact_i32(x: f64) -> Option<i32> {
    if !x.is_finite() || x.fract() != 0.0 || x < f64::from(i32::MIN) || x > f64::from(i32::MAX) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(x as i32)
}

fn eval_factorial(x: f64) -> f64 {
    if !x.is_finite() || x < 0.0 || x.fract() != 0.0 || x > 170.0 {
        return f64::NAN;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = x as u32;
    let mut acc = 1.0_f64;
    for k in 2..=n {
        acc *= f64::from(k);
    }
    acc
}

/// Maximum absolute Bessel order `|n|` accepted by Formula Studio `BESSEL{J,Y,I,K}` functions
/// so per-row recurrence cost remains strictly bounded across multi-thousand-row tables.
const MAX_FORMULA_BESSEL_ORDER: u32 = 1_000;

fn as_exact_bessel_order(x: f64) -> Option<i32> {
    as_exact_i32(x).filter(|n| n.unsigned_abs() <= MAX_FORMULA_BESSEL_ORDER)
}

fn eval_binary_math(lower: &str, x: f64, y: f64) -> f64 {
    match lower {
        "pow" => x.powf(y),
        "mod" => {
            if y == 0.0 {
                f64::NAN
            } else {
                normalize_zero(x % y)
            }
        }
        "log" => {
            if x > 0.0 && y > 0.0 && y != 1.0 {
                x.ln() / y.ln()
            } else {
                f64::NAN
            }
        }
        "round" => eval_round_digits(x, y),
        "atan2" | "arctan2" => x.atan2(y),
        "igamma" => special::igamma(x, y).unwrap_or(f64::NAN),
        "igammac" => special::igammac(x, y).unwrap_or(f64::NAN),
        "beta" => special::beta(x, y).unwrap_or(f64::NAN),
        "besselj" => as_exact_bessel_order(x).and_then(|n| special::bessel_j(n, y).ok()).unwrap_or(f64::NAN),
        "bessely" => as_exact_bessel_order(x).and_then(|n| special::bessel_y(n, y).ok()).unwrap_or(f64::NAN),
        "besseli" => as_exact_bessel_order(x).and_then(|n| special::bessel_i(n, y).ok()).unwrap_or(f64::NAN),
        "besselk" => as_exact_bessel_order(x).and_then(|n| special::bessel_k(n, y).ok()).unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

pub(super) fn eval_ternary_math(lower: &str, x: f64, y: f64, z: f64) -> f64 {
    match lower {
        "clamp" => {
            if y.is_nan() || z.is_nan() || y > z {
                f64::NAN
            } else {
                x.clamp_or_lo(y, z)
            }
        }
        // Formula order is `ibeta(a, b, x)` = I_x(a, b); `curvebook_math::special::ibeta` takes `(x, a, b)`.
        "ibeta" => special::ibeta(z, x, y).unwrap_or(f64::NAN),
        "hypgeometricm" | "hyp1f1" => special::hyp1f1(x, y, z).unwrap_or(f64::NAN),
        "hypgeometricu" | "confluent_u" => special::confluent_u(x, y, z).unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

fn eval_quaternary_math(lower: &str, a: f64, b: f64, c: f64, x: f64) -> f64 {
    match lower {
        "hypgeometricf" | "hyp2f1" => special::hyp2f1(a, b, c, x).unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

fn eval_round_digits(x: f64, digits: f64) -> f64 {
    if !x.is_finite() || !digits.is_finite() {
        return f64::NAN;
    }
    let d = digits.trunc();
    if !(-308.0..=308.0).contains(&d) {
        return if d > 0.0 { x } else { 0.0 };
    }
    #[allow(clippy::cast_possible_truncation)]
    let d_i32 = d as i32;
    if d_i32 == 0 {
        return x.round();
    }
    if d_i32 > 0 {
        let factor = 10.0_f64.powi(d_i32);
        let scaled = x * factor;
        if scaled.is_finite() && factor.is_finite() { scaled.round() / factor } else { x }
    } else {
        let factor = 10.0_f64.powi(-d_i32);
        if factor.is_finite() { (x / factor).round() * factor } else { 0.0 }
    }
}

fn eval_unary_math(lower: &str, x: f64) -> f64 {
    match lower {
        "abs" => x.abs(),
        "sqrt" => x.sqrt(),
        "cbrt" => x.cbrt(),
        "sqr" => x * x,
        "ln" => x.ln(),
        "log" | "log10" => x.log10(),
        "log2" => x.log2(),
        "exp" => x.exp(),
        "exp10" => 10.0_f64.powf(x),
        "sin" => x.sin(),
        "cos" => x.cos(),
        "tan" => x.tan(),
        "asin" | "arcsin" => x.asin(),
        "acos" | "arccos" => x.acos(),
        "atan" | "arctan" => x.atan(),
        "sinh" => x.sinh(),
        "cosh" => x.cosh(),
        "tanh" => x.tanh(),
        "asinh" | "arcsinh" => x.asinh(),
        "acosh" | "arccosh" => {
            if x >= 1.0 {
                x.acosh()
            } else {
                f64::NAN
            }
        }
        "atanh" | "arctanh" => {
            if x > -1.0 && x < 1.0 {
                x.atanh()
            } else {
                f64::NAN
            }
        }
        "rad" => x.to_radians(),
        "deg" => x.to_degrees(),
        "perc" => x / 100.0,
        "fact" => eval_factorial(x),
        "floor" => x.floor(),
        "ceil" => x.ceil(),
        "round" => x.round(),
        "trunc" | "int" => normalize_zero(x.trunc()),
        "sign" | "sgn" => {
            if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            }
        }
        "erf" => special::erf(x),
        "erfc" => special::erfc(x),
        "gamma" => special::gamma(x).unwrap_or(f64::NAN),
        "lgamma" | "gammaln" | "lngamma" => special::ln_gamma(x).unwrap_or(f64::NAN),
        "psi" | "digamma" => special::digamma(x).unwrap_or(f64::NAN),
        "logit" => {
            if x > 0.0 && x < 1.0 {
                x.ln() - (-x).ln_1p()
            } else {
                f64::NAN
            }
        }
        "probit" => {
            if x > 0.0 && x < 1.0 {
                dist::norm_ppf(x).map_or(f64::NAN, |z| 5.0 + z)
            } else {
                f64::NAN
            }
        }
        "norm_ppf" | "norm_inv" | "qnorm" | "inv_norm" => {
            if x > 0.0 && x < 1.0 {
                dist::norm_ppf(x).unwrap_or(f64::NAN)
            } else {
                f64::NAN
            }
        }
        "arcsin_sqrt" => {
            if (0.0..=1.0).contains(&x) {
                x.sqrt().asin()
            } else {
                f64::NAN
            }
        }
        _ => f64::NAN,
    }
}

#[cfg(test)]
mod arity_tests {
    use super::{Expr, check_arity, check_min_arity};
    use curvebook_transform_core::TransformError;

    #[test]
    fn check_arity_and_check_min_arity_enforce_bounds() {
        let one = [Expr::Number(1.0)];
        let two = [Expr::Number(1.0), Expr::Number(2.0)];

        assert!(check_arity("abs", &one, 1).is_ok());
        assert!(matches!(
            check_arity("abs", &[], 1),
            Err(TransformError::ArityMismatch { ref function, actual: 0, .. }) if function == "abs"
        ));
        assert!(matches!(
            check_arity("abs", &two, 1),
            Err(TransformError::ArityMismatch { ref function, actual: 2, .. }) if function == "abs"
        ));

        assert!(check_min_arity("min", &one, 1).is_ok());
        assert!(check_min_arity("min", &two, 1).is_ok());
        assert!(matches!(
            check_min_arity("min", &[], 1),
            Err(TransformError::ArityMismatch { ref function, actual: 0, .. }) if function == "min"
        ));
        assert!(matches!(
            check_min_arity("coalesce", &one, 2),
            Err(TransformError::ArityMismatch { ref function, actual: 1, .. }) if function == "coalesce"
        ));
    }
}

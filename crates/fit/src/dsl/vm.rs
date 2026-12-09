//! Bounded stack VM that evaluates compiled bytecode and built-in functions.
//!
//! References:
//! - Abramowitz, M. & Stegun, I. A. (eds.) (1964). *Handbook of Mathematical Functions with Formulas, Graphs, and Mathematical Tables*. National Bureau of Standards.
//! - Olver, F. W. J. et al. (eds.) (2010). *NIST Handbook of Mathematical Functions* (NIST Digital Library of Mathematical Functions, <https://dlmf.nist.gov/>). Cambridge University Press.

use std::cell::RefCell;

use curvebook_math::SafeClamp;
use curvebook_math::dist::{
    chi2_cdf, chi2_isf, chi2_sf, f_isf, f_pdf, f_sf, norm_cdf, norm_pdf, norm_ppf, student_t_pdf, student_t_sf, student_t_two_sided_isf,
};
use curvebook_math::special::{beta, digamma, erf, erfc, gamma, reg_beta, reg_gamma_p, reg_gamma_q, with_math_work_budget};

use crate::dsl::ast::{BinaryKind, BuiltinFn, CompiledProgram, OpCode, UnaryKind};
use crate::dsl::limits::MAX_VM_STEPS;
use crate::dsl::special::{
    bessel_i0_counted, bessel_i1_counted, bessel_in_counted, bessel_j0, bessel_j1, bessel_jn_counted, bessel_k0, bessel_k1, bessel_kn_counted,
    bessel_y0, bessel_y1, bessel_yn_counted, binomial_upper_tail, confluent_u_counted, factorial_f64, hyp1f1_counted, hyp2f1_counted, ln_gamma_abs,
    parse_bessel_order,
};

pub(in crate::dsl) trait CurveTransformHost {
    fn eval_curve_y(&mut self, x: f64, max_steps: usize) -> (Option<f64>, usize);
    fn solve_curve_x(&mut self, y_target: f64, max_steps: usize) -> (Option<f64>, usize);
}

pub(in crate::dsl) struct VmInput<'a> {
    pub(in crate::dsl) x: &'a [f64],
    pub(in crate::dsl) y: f64,
    pub(in crate::dsl) params: &'a [f64],
    pub(in crate::dsl) ds_idx: usize,
}

struct VmScratch {
    locals: Vec<Option<f64>>,
    stack: Vec<f64>,
}

#[derive(Debug, Clone, Copy)]
struct ExplicitFitBudgetState {
    used_vm_ops: usize,
    max_vm_ops: usize,
    report_max_vm_ops: usize,
    exceeded: bool,
}

thread_local! {
    static VM_SCRATCH: RefCell<VmScratch> = RefCell::new(VmScratch {
        locals: Vec::with_capacity(16),
        stack: Vec::with_capacity(32),
    });
    static ACTIVE_EXPLICIT_BUDGET: RefCell<Option<ExplicitFitBudgetState>> = const { RefCell::new(None) };
    static EXPLICIT_BUDGET_CAP_OVERRIDE: RefCell<Option<usize>> = const { RefCell::new(None) };
}

/// RAII scope bounding total explicit DSL VM operations across a single nonlinear fit execution.
pub(crate) struct ExplicitFitBudgetGuard {
    prev: Option<ExplicitFitBudgetState>,
    clamped_to_parent: bool,
}

impl Drop for ExplicitFitBudgetGuard {
    fn drop(&mut self) {
        let _ = ACTIVE_EXPLICIT_BUDGET.try_with(|slot| {
            if let Ok(mut cell) = slot.try_borrow_mut() {
                let child = *cell;
                *cell = match (self.prev, child) {
                    (Some(mut parent), Some(c)) => {
                        parent.used_vm_ops = parent.used_vm_ops.saturating_add(c.used_vm_ops);
                        let child_exceeded_parent = c.exceeded && self.clamped_to_parent;
                        if parent.exceeded || child_exceeded_parent || parent.used_vm_ops > parent.max_vm_ops {
                            parent.exceeded = true;
                        }
                        Some(parent)
                    }
                    (prev, _) => prev,
                };
            }
        });
    }
}

/// RAII test hook capping the per-fit explicit DSL VM budget on the current thread.
#[doc(hidden)]
pub struct ExplicitFitBudgetOverrideGuard {
    prev: Option<usize>,
}

impl Drop for ExplicitFitBudgetOverrideGuard {
    fn drop(&mut self) {
        let _ = EXPLICIT_BUDGET_CAP_OVERRIDE.try_with(|slot| {
            if let Ok(mut cell) = slot.try_borrow_mut() {
                *cell = self.prev;
            }
        });
    }
}

/// Temporarily cap the fit-wide explicit DSL VM budget on the current thread (intended for tests).
#[doc(hidden)]
pub fn enter_explicit_fit_budget_override(limit: usize) -> ExplicitFitBudgetOverrideGuard {
    let mut prev = None;
    let _ = EXPLICIT_BUDGET_CAP_OVERRIDE.try_with(|slot| {
        if let Ok(mut cell) = slot.try_borrow_mut() {
            prev = cell.replace(limit);
        }
    });
    ExplicitFitBudgetOverrideGuard { prev }
}

pub(crate) fn enter_explicit_fit_budget(limit: usize) -> ExplicitFitBudgetGuard {
    let mut effective_limit = limit;
    let _ = EXPLICIT_BUDGET_CAP_OVERRIDE.try_with(|slot| {
        if let Ok(cell) = slot.try_borrow()
            && let Some(cap) = *cell
        {
            effective_limit = effective_limit.min(cap);
        }
    });
    let mut prev = None;
    let mut clamped_to_parent = false;
    let _ = ACTIVE_EXPLICIT_BUDGET.try_with(|slot| {
        if let Ok(mut cell) = slot.try_borrow_mut() {
            prev = *cell;
            let (max_vm_ops, report_max_vm_ops, exceeded) = if let Some(parent) = prev {
                let parent_remaining = if parent.exceeded { 0 } else { parent.max_vm_ops.saturating_sub(parent.used_vm_ops) };
                if parent.exceeded || effective_limit >= parent_remaining {
                    clamped_to_parent = true;
                    (parent_remaining, parent.report_max_vm_ops, parent.exceeded)
                } else {
                    (effective_limit, effective_limit, false)
                }
            } else {
                (effective_limit, effective_limit, false)
            };
            *cell = Some(ExplicitFitBudgetState { used_vm_ops: 0, max_vm_ops, report_max_vm_ops, exceeded });
        }
    });
    ExplicitFitBudgetGuard { prev, clamped_to_parent }
}

pub(crate) fn explicit_fit_budget_exceeded() -> Option<usize> {
    let mut out = None;
    let _ = ACTIVE_EXPLICIT_BUDGET.try_with(|slot| {
        if let Ok(cell) = slot.try_borrow()
            && let Some(state) = *cell
            && state.exceeded
        {
            out = Some(state.report_max_vm_ops);
        }
    });
    out
}

pub(in crate::dsl) fn explicit_fit_remaining_budget() -> Option<usize> {
    let mut out = None;
    let _ = ACTIVE_EXPLICIT_BUDGET.try_with(|slot| {
        if let Ok(cell) = slot.try_borrow()
            && let Some(state) = *cell
        {
            out = Some(if state.exceeded { 0 } else { state.max_vm_ops.saturating_sub(state.used_vm_ops) });
        }
    });
    out
}

pub(in crate::dsl) fn consume_explicit_fit_vm_ops(ops: usize) -> bool {
    let mut allowed = true;
    let _ = ACTIVE_EXPLICIT_BUDGET.try_with(|slot| {
        if let Ok(mut cell) = slot.try_borrow_mut()
            && let Some(state) = cell.as_mut()
        {
            if state.exceeded {
                allowed = false;
            } else {
                let next_vm_ops = state.used_vm_ops.saturating_add(ops);
                state.used_vm_ops = next_vm_ops;
                if next_vm_ops > state.max_vm_ops {
                    state.exceeded = true;
                    allowed = false;
                }
            }
        }
    });
    allowed
}

pub(in crate::dsl) fn eval_bytecode_counted(
    prog: &CompiledProgram,
    x: &[f64],
    y: f64,
    params: &[f64],
    ds_idx: usize,
    max_steps: usize,
) -> (Option<f64>, usize) {
    let input = VmInput { x, y, params, ds_idx };
    VM_SCRATCH.with(|cell| {
        if let Ok(mut scratch) = cell.try_borrow_mut() {
            let scratch = &mut *scratch;
            scratch.locals.clear();
            scratch.locals.resize(prog.local_count, None);
            eval_bytecode_with_budget(prog, &input, &mut scratch.locals, &mut scratch.stack, max_steps)
        } else {
            let mut locals = vec![None; prog.local_count];
            let mut stack = Vec::with_capacity(32);
            eval_bytecode_with_budget(prog, &input, &mut locals, &mut stack, max_steps)
        }
    })
}

pub(in crate::dsl) fn eval_bytecode_with_locals(
    prog: &CompiledProgram,
    x: &[f64],
    y: f64,
    params: &[f64],
    ds_idx: usize,
    locals: &mut [Option<f64>],
) -> Option<f64> {
    VM_SCRATCH.with(|cell| {
        if let Ok(mut scratch) = cell.try_borrow_mut() {
            eval_bytecode_with_bufs(prog, x, y, params, ds_idx, locals, &mut scratch.stack)
        } else {
            let mut stack: Vec<f64> = Vec::with_capacity(32);
            eval_bytecode_with_bufs(prog, x, y, params, ds_idx, locals, &mut stack)
        }
    })
}

pub(in crate::dsl) fn eval_bytecode_with_curve_host(
    prog: &CompiledProgram,
    x: &[f64],
    y: f64,
    params: &[f64],
    ds_idx: usize,
    locals: &mut [Option<f64>],
    host: &mut dyn CurveTransformHost,
) -> Option<f64> {
    let mut stack: Vec<f64> = Vec::with_capacity(32);
    eval_bytecode_with_budget_and_host(prog, &VmInput { x, y, params, ds_idx }, locals, &mut stack, MAX_VM_STEPS, Some(host)).0
}

pub(in crate::dsl) fn eval_bytecode_with_bufs(
    prog: &CompiledProgram,
    x: &[f64],
    y: f64,
    params: &[f64],
    ds_idx: usize,
    locals: &mut [Option<f64>],
    stack: &mut Vec<f64>,
) -> Option<f64> {
    eval_bytecode_with_budget_and_host(prog, &VmInput { x, y, params, ds_idx }, locals, stack, MAX_VM_STEPS, None).0
}

fn catch_defined_fault(try_scopes: &mut Vec<(usize, usize)>, stack: &mut Vec<f64>, ip: &mut usize) -> bool {
    if let Some((saved_depth, target)) = try_scopes.pop() {
        stack.truncate(saved_depth);
        stack.push(0.0);
        *ip = target;
        true
    } else {
        false
    }
}

pub(in crate::dsl) fn eval_bytecode_with_budget(
    prog: &CompiledProgram,
    input: &VmInput<'_>,
    locals: &mut [Option<f64>],
    stack: &mut Vec<f64>,
    max_steps: usize,
) -> (Option<f64>, usize) {
    eval_bytecode_with_budget_and_host(prog, input, locals, stack, max_steps, None)
}

fn eval_bytecode_with_budget_and_host(
    prog: &CompiledProgram,
    input: &VmInput<'_>,
    locals: &mut [Option<f64>],
    stack: &mut Vec<f64>,
    max_steps: usize,
    mut curve_host: Option<&mut dyn CurveTransformHost>,
) -> (Option<f64>, usize) {
    stack.clear();
    let mut try_scopes: Vec<(usize, usize)> = Vec::new();
    let mut ip = 0_usize;
    let mut steps = 0_usize;

    while ip < prog.code.len() {
        steps += 1;
        if steps > max_steps {
            return (None, steps);
        }
        match prog.code[ip] {
            OpCode::PushConst(v) => stack.push(v),
            OpCode::LoadPredictor(idx) => {
                let Some(&val) = input.x.get(idx) else {
                    if catch_defined_fault(&mut try_scopes, stack, &mut ip) {
                        continue;
                    }
                    return (None, steps);
                };
                stack.push(val);
            }
            OpCode::LoadY => stack.push(input.y),
            OpCode::LoadDatasetIndex => stack.push(input.ds_idx as f64),
            OpCode::LoadParam(idx) => {
                let Some(&val) = input.params.get(idx) else {
                    return (None, steps);
                };
                stack.push(val);
            }
            OpCode::LoadLocal(slot) => {
                let Some(val) = locals.get(slot).copied().flatten() else {
                    if catch_defined_fault(&mut try_scopes, stack, &mut ip) {
                        continue;
                    }
                    return (None, steps);
                };
                stack.push(val);
            }
            OpCode::StoreLocal(slot) => {
                let (Some(v), Some(dst)) = (stack.pop(), locals.get_mut(slot)) else {
                    return (None, steps);
                };
                *dst = Some(v);
            }
            OpCode::Unary(kind) => {
                let Some(v) = stack.pop() else {
                    return (None, steps);
                };
                if v.is_nan() {
                    if catch_defined_fault(&mut try_scopes, stack, &mut ip) {
                        continue;
                    }
                    return (None, steps);
                }
                let out = match kind {
                    UnaryKind::Neg => -v,
                    UnaryKind::Not => {
                        if v == 0.0 {
                            1.0
                        } else {
                            0.0
                        }
                    }
                };
                stack.push(out);
            }
            OpCode::Binary(kind) => {
                let (Some(b), Some(a)) = (stack.pop(), stack.pop()) else {
                    return (None, steps);
                };
                let Some(v) = eval_binary_op(kind, a, b) else {
                    if catch_defined_fault(&mut try_scopes, stack, &mut ip) {
                        continue;
                    }
                    return (None, steps);
                };
                stack.push(v);
            }
            OpCode::CallBuiltin(bf, arity) => {
                if stack.len() < arity {
                    return (None, steps);
                }
                let base = stack.len() - arity;
                let max_work = max_steps.saturating_sub(steps).saturating_add(1);
                let (res_opt, work) = eval_builtin_counted(bf, &stack[base..], max_work);
                steps = steps.saturating_add(work.saturating_sub(1));
                if steps > max_steps {
                    return (None, steps);
                }
                let Some(res) = res_opt else {
                    if catch_defined_fault(&mut try_scopes, stack, &mut ip) {
                        continue;
                    }
                    return (None, steps);
                };
                stack.truncate(base);
                stack.push(res);
            }
            OpCode::Jump(target) => {
                ip = target;
                continue;
            }
            OpCode::JumpIfZero(target) => {
                let Some(cond) = stack.pop() else {
                    return (None, steps);
                };
                if cond.is_nan() {
                    if catch_defined_fault(&mut try_scopes, stack, &mut ip) {
                        continue;
                    }
                    return (None, steps);
                }
                if cond == 0.0 {
                    ip = target;
                    continue;
                }
            }
            OpCode::Pop => {
                if stack.pop().is_none() {
                    return (None, steps);
                }
            }
            OpCode::EnterDefinedScope(target) => try_scopes.push((stack.len(), target)),
            OpCode::ExitDefinedScope => {
                let _ = try_scopes.pop();
            }
            OpCode::EvalCurveY => {
                let Some(x_val) = stack.pop() else {
                    return (None, steps);
                };
                let max_work = max_steps.saturating_sub(steps).saturating_add(1);
                let (res_opt, work) =
                    if x_val.is_finite() { curve_host.as_deref_mut().map_or((None, 1), |h| h.eval_curve_y(x_val, max_work)) } else { (None, 1) };
                steps = steps.saturating_add(work.saturating_sub(1));
                if steps > max_steps {
                    return (None, steps);
                }
                let Some(res) = res_opt.filter(|v| v.is_finite()) else {
                    if catch_defined_fault(&mut try_scopes, stack, &mut ip) {
                        continue;
                    }
                    return (None, steps);
                };
                stack.push(res);
            }
            OpCode::SolveCurveX => {
                let Some(y_target) = stack.pop() else {
                    return (None, steps);
                };
                let max_work = max_steps.saturating_sub(steps).saturating_add(1);
                let (res_opt, work) = if y_target.is_finite() {
                    curve_host.as_deref_mut().map_or((None, 1), |h| h.solve_curve_x(y_target, max_work))
                } else {
                    (None, 1)
                };
                steps = steps.saturating_add(work.saturating_sub(1));
                if steps > max_steps {
                    return (None, steps);
                }
                let Some(res) = res_opt.filter(|v| v.is_finite()) else {
                    if catch_defined_fault(&mut try_scopes, stack, &mut ip) {
                        continue;
                    }
                    return (None, steps);
                };
                stack.push(res);
            }
            OpCode::Halt => break,
        }
        ip += 1;
    }
    let Some(out) = stack.pop() else {
        return (None, steps);
    };
    let final_val = if out.is_finite() { Some(out) } else { None };
    (final_val, steps)
}

pub(in crate::dsl) fn eval_binary_op(kind: BinaryKind, a: f64, b: f64) -> Option<f64> {
    if a.is_nan() || b.is_nan() {
        return None;
    }
    let v = match kind {
        BinaryKind::Add => a + b,
        BinaryKind::Sub => a - b,
        BinaryKind::Mul => a * b,
        BinaryKind::Div => {
            if b == 0.0 {
                return None;
            }
            a / b
        }
        BinaryKind::Rem => {
            if b == 0.0 {
                return None;
            }
            a % b
        }
        BinaryKind::Pow => a.powf(b),
        BinaryKind::Eq => f64::from(a == b),
        BinaryKind::Ne => f64::from(a != b),
        BinaryKind::Lt => f64::from(a < b),
        BinaryKind::Le => f64::from(a <= b),
        BinaryKind::Gt => f64::from(a > b),
        BinaryKind::Ge => f64::from(a >= b),
    };
    if v.is_nan() { None } else { Some(v) }
}

pub(in crate::dsl) fn eval_builtin_counted(bf: BuiltinFn, a: &[f64], max_work: usize) -> (Option<f64>, usize) {
    if matches!(bf, BuiltinFn::IsDefined) {
        return (Some(if a.first().is_some_and(|v| v.is_finite()) { 1.0 } else { 0.0 }), 1);
    }
    if a.iter().any(|v| v.is_nan()) {
        return (None, 1);
    }
    let allow_inf = matches!(
        bf,
        BuiltinFn::Abs
            | BuiltinFn::Sqrt
            | BuiltinFn::Sqr
            | BuiltinFn::Cbrt
            | BuiltinFn::Exp
            | BuiltinFn::Exp10
            | BuiltinFn::Sinh
            | BuiltinFn::Cosh
            | BuiltinFn::Floor
            | BuiltinFn::Ceil
            | BuiltinFn::Round
            | BuiltinFn::Trunc
            | BuiltinFn::Sign
            | BuiltinFn::Min
            | BuiltinFn::Max
            | BuiltinFn::Clamp
            | BuiltinFn::Hypot
            | BuiltinFn::PowFn
            | BuiltinFn::Atan
            | BuiltinFn::Tanh
            | BuiltinFn::Erf
            | BuiltinFn::Erfc
            | BuiltinFn::NormCdf
            | BuiltinFn::NormPdf
            | BuiltinFn::NormDist3
            | BuiltinFn::NormPdf3
    );
    let mut work = 1_usize;
    let val = match bf {
        BuiltinFn::Abs => a[0].abs(),
        BuiltinFn::Sqrt => {
            if a[0] < 0.0 {
                return (None, 1);
            }
            a[0].sqrt()
        }
        BuiltinFn::Sqr => a[0] * a[0],
        BuiltinFn::Cbrt => a[0].cbrt(),
        BuiltinFn::Exp => a[0].exp(),
        BuiltinFn::Exp10 => 10.0_f64.powf(a[0]),
        BuiltinFn::Ln => {
            if a[0] <= 0.0 || !a[0].is_finite() {
                return (None, 1);
            }
            a[0].ln()
        }
        BuiltinFn::Log10 => {
            if a[0] <= 0.0 || !a[0].is_finite() {
                return (None, 1);
            }
            a[0].log10()
        }
        BuiltinFn::Log2 => {
            if a[0] <= 0.0 || !a[0].is_finite() {
                return (None, 1);
            }
            a[0].log2()
        }
        BuiltinFn::Sin => a[0].sin(),
        BuiltinFn::Cos => a[0].cos(),
        BuiltinFn::Tan => a[0].tan(),
        BuiltinFn::Asin => a[0].asin(),
        BuiltinFn::Acos => a[0].acos(),
        BuiltinFn::Atan => a[0].atan(),
        BuiltinFn::Atan2 => a[0].atan2(a[1]),
        BuiltinFn::Sinh => a[0].sinh(),
        BuiltinFn::Cosh => a[0].cosh(),
        BuiltinFn::Tanh => a[0].tanh(),
        BuiltinFn::Asinh => a[0].asinh(),
        BuiltinFn::Acosh => a[0].acosh(),
        BuiltinFn::Atanh => a[0].atanh(),
        BuiltinFn::Floor => a[0].floor(),
        BuiltinFn::Ceil => a[0].ceil(),
        BuiltinFn::Round => {
            if a.len() == 1 {
                a[0].round()
            } else {
                let x = a[0];
                let digits = a[1];
                if !digits.is_finite() {
                    return (None, 1);
                }
                let d = digits.trunc();
                if d == 0.0 || !x.is_finite() {
                    x.round()
                } else if d > 300.0 {
                    x
                } else if d < -300.0 {
                    0.0
                } else {
                    let scale = 10.0_f64.powf(d);
                    if scale.is_finite() && scale > 0.0 {
                        let scaled = x * scale;
                        if scaled.is_finite() { scaled.round() / scale } else { x }
                    } else {
                        return (None, 1);
                    }
                }
            }
        }
        BuiltinFn::Trunc => a[0].trunc(),
        BuiltinFn::Sign => {
            if a[0] > 0.0 {
                1.0
            } else if a[0] < 0.0 {
                -1.0
            } else {
                0.0
            }
        }
        BuiltinFn::Mod => {
            if a[1] == 0.0 {
                return (None, 1);
            }
            a[0] % a[1]
        }
        BuiltinFn::Min => a.iter().copied().reduce(f64::min).unwrap_or(f64::NAN),
        BuiltinFn::Max => a.iter().copied().reduce(f64::max).unwrap_or(f64::NAN),
        BuiltinFn::Clamp => {
            let lo = a[1].min(a[2]);
            let hi = a[1].max(a[2]);
            if lo <= hi { a[0].clamp_or_lo(lo, hi) } else { return (None, 1) }
        }
        BuiltinFn::Hypot => a[0].hypot(a[1]),
        BuiltinFn::PowFn => a[0].powf(a[1]),
        BuiltinFn::Perc => a[0] / 100.0,
        BuiltinFn::Deg => a[0].to_degrees(),
        BuiltinFn::Rad => a[0].to_radians(),
        BuiltinFn::IsDefined => unreachable_is_defined(a[0]),
        other => {
            let (opt, w) = eval_special_or_dist_builtin(other, a, max_work);
            work = w;
            let Some(v) = opt else {
                return (None, work);
            };
            v
        }
    };
    if val.is_nan() {
        return (None, work);
    }
    let out = if allow_inf || val.is_finite() { Some(val) } else { None };
    (out, work)
}

fn eval_special_or_dist_builtin(bf: BuiltinFn, a: &[f64], max_work: usize) -> (Option<f64>, usize) {
    match bf {
        BuiltinFn::BesselJn => {
            let Some(n) = parse_bessel_order(a[0]) else {
                return (None, 1);
            };
            bessel_jn_counted(n, a[1], max_work)
        }
        BuiltinFn::BesselYn => {
            let Some(n) = parse_bessel_order(a[0]) else {
                return (None, 1);
            };
            bessel_yn_counted(n, a[1], max_work)
        }
        BuiltinFn::BesselI0 => bessel_i0_counted(a[0], max_work),
        BuiltinFn::BesselI1 => bessel_i1_counted(a[0], max_work),
        BuiltinFn::BesselIn => {
            let Some(n) = parse_bessel_order(a[0]) else {
                return (None, 1);
            };
            bessel_in_counted(n, a[1], max_work)
        }
        BuiltinFn::BesselKn => {
            let Some(n) = parse_bessel_order(a[0]) else {
                return (None, 1);
            };
            bessel_kn_counted(n, a[1], max_work)
        }
        BuiltinFn::Hyp1F1 => hyp1f1_counted(a[0], a[1], a[2], max_work),
        BuiltinFn::Hyp2F1 => hyp2f1_counted(a[0], a[1], a[2], a[3], max_work),
        BuiltinFn::ConfluentU => confluent_u_counted(a[0], a[1], a[2], max_work),
        other => {
            let (res, work, exceeded) = with_math_work_budget(max_work, || eval_simple_special_or_dist(other, a));
            if exceeded { (None, max_work.saturating_add(1)) } else { (res, work.max(1)) }
        }
    }
}

fn eval_simple_special_or_dist(bf: BuiltinFn, a: &[f64]) -> Option<f64> {
    let val = match bf {
        BuiltinFn::Fact => factorial_f64(a[0])?,
        BuiltinFn::Logit => {
            if !(a[0] > 0.0 && a[0] < 1.0) {
                return None;
            }
            a[0].ln() - (-a[0]).ln_1p()
        }
        BuiltinFn::Probit => 5.0 + norm_ppf(a[0]).ok()?,
        BuiltinFn::Erf => erf(a[0]),
        BuiltinFn::Erfc => erfc(a[0]),
        BuiltinFn::IBeta => reg_beta(a[2], a[0], a[1]).ok()?,
        BuiltinFn::IGamma => reg_gamma_p(a[0], a[1]).ok()?,
        BuiltinFn::IGammaC => reg_gamma_q(a[0], a[1]).ok()?,
        BuiltinFn::NormCdf => norm_cdf(a[0]),
        BuiltinFn::NormPdf => norm_pdf(a[0]),
        BuiltinFn::NormInv => norm_ppf(a[0]).ok()?,
        BuiltinFn::NormDist3 => {
            if !a[1].is_finite() || !a[2].is_finite() || a[2] <= 0.0 {
                return None;
            }
            norm_cdf((a[0] - a[1]) / a[2])
        }
        BuiltinFn::NormInv3 => {
            if !a[1].is_finite() || !a[2].is_finite() || a[2] <= 0.0 {
                return None;
            }
            a[1] + a[2] * norm_ppf(a[0]).ok()?
        }
        BuiltinFn::NormPdf3 => {
            if !a[1].is_finite() || !a[2].is_finite() || a[2] <= 0.0 {
                return None;
            }
            norm_pdf((a[0] - a[1]) / a[2]) / a[2]
        }
        BuiltinFn::TDist => student_t_sf(a[0], a[1]).ok()?,
        BuiltinFn::TInv => student_t_two_sided_isf(a[0], a[1]).ok()?,
        BuiltinFn::TPdf => student_t_pdf(a[0], a[1]).ok()?,
        BuiltinFn::FDist => f_sf(a[0], a[1], a[2]).ok()?,
        BuiltinFn::FInv => f_isf(a[0], a[1], a[2]).ok()?,
        BuiltinFn::FPdf => f_pdf(a[0], a[1], a[2]).ok()?,
        BuiltinFn::ChiDist => chi2_sf(a[0], a[1]).ok()?,
        BuiltinFn::ChiSqC => chi2_cdf(a[0], a[1]).ok()?,
        BuiltinFn::ChiInv => chi2_isf(a[0], a[1]).ok()?,
        BuiltinFn::Binomial => binomial_upper_tail(a[0], a[1], a[2])?,
        BuiltinFn::Gamma => gamma(a[0]).ok()?,
        BuiltinFn::LnGamma => ln_gamma_abs(a[0])?,
        BuiltinFn::Beta => beta(a[0], a[1]).ok()?,
        BuiltinFn::Digamma => digamma(a[0]).ok()?,
        BuiltinFn::BesselJ0 => bessel_j0(a[0]),
        BuiltinFn::BesselJ1 => bessel_j1(a[0]),
        BuiltinFn::BesselY0 => bessel_y0(a[0])?,
        BuiltinFn::BesselY1 => bessel_y1(a[0])?,
        BuiltinFn::BesselK0 => bessel_k0(a[0])?,
        BuiltinFn::BesselK1 => bessel_k1(a[0])?,
        _ => return None,
    };
    Some(val)
}

fn unreachable_is_defined(x: f64) -> f64 {
    if x.is_finite() { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_explicit_fit_budget_guards_propagate_usage_without_resetting() {
        let _outer = enter_explicit_fit_budget(100);
        assert_eq!(explicit_fit_remaining_budget(), Some(100));

        {
            let _child1 = enter_explicit_fit_budget(1_000);
            assert_eq!(explicit_fit_remaining_budget(), Some(100));
            assert!(consume_explicit_fit_vm_ops(45));
            assert_eq!(explicit_fit_remaining_budget(), Some(55));
        }
        assert_eq!(explicit_fit_remaining_budget(), Some(55));
        assert_eq!(explicit_fit_budget_exceeded(), None);

        {
            let _tight_child = enter_explicit_fit_budget(20);
            assert_eq!(explicit_fit_remaining_budget(), Some(20));
            assert!(!consume_explicit_fit_vm_ops(25));
            assert_eq!(explicit_fit_budget_exceeded(), Some(20));
        }
        assert_eq!(explicit_fit_remaining_budget(), Some(30));
        assert_eq!(explicit_fit_budget_exceeded(), None);

        {
            let _child3 = enter_explicit_fit_budget(1_000);
            assert_eq!(explicit_fit_remaining_budget(), Some(30));
            assert!(!consume_explicit_fit_vm_ops(35));
            assert_eq!(explicit_fit_budget_exceeded(), Some(100));
        }
        assert_eq!(explicit_fit_remaining_budget(), Some(0));
        assert_eq!(explicit_fit_budget_exceeded(), Some(100));

        {
            let _child4 = enter_explicit_fit_budget(1_000);
            assert_eq!(explicit_fit_remaining_budget(), Some(0));
            assert_eq!(explicit_fit_budget_exceeded(), Some(100));
            assert!(!consume_explicit_fit_vm_ops(1));
        }
    }
}

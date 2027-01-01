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
use crate::dsl::budget::{BudgetOverrideGuard, BudgetState, ScopedBudget, ScopedBudgetGuard};
use crate::dsl::limits::MAX_VM_STEPS;
use crate::dsl::special::{
    binomial_upper_tail, dsl_bessel_i, dsl_bessel_i_nu, dsl_bessel_i_nu_scaled, dsl_bessel_j, dsl_bessel_j_nu, dsl_bessel_k, dsl_bessel_k_nu,
    dsl_bessel_k_nu_scaled, dsl_bessel_y, dsl_bessel_y_nu, dsl_chebyshev_t, dsl_chebyshev_u, dsl_clenshaw_chebyshev, dsl_confluent_u,
    dsl_cosine_integral, dsl_dawson, dsl_erf_inv, dsl_erfc_inv, dsl_erfcx, dsl_erfi, dsl_expint_e1, dsl_expint_e1_scaled, dsl_expint_ei,
    dsl_expint_en, dsl_expint_en_scaled, dsl_faddeeva_im, dsl_faddeeva_re, dsl_hermite_h, dsl_hermite_he, dsl_hyp1f1, dsl_hyp2f1, dsl_laguerre_l,
    dsl_lambert_w0, dsl_lambert_w0_offset, dsl_lambert_wm1, dsl_lambert_wm1_offset, dsl_legendre_p, dsl_legendre_p_deriv, dsl_ln_beta, dsl_ln_choose,
    dsl_ln_factorial, dsl_pochhammer, dsl_polygamma, dsl_sine_integral, dsl_sph_bessel_i, dsl_sph_bessel_j, dsl_sph_bessel_k, dsl_sph_bessel_y,
    dsl_trigamma, dsl_voigt, factorial_f64, ln_gamma_abs,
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

thread_local! {
    static VM_SCRATCH: RefCell<VmScratch> = RefCell::new(VmScratch {
        locals: Vec::with_capacity(16),
        stack: Vec::with_capacity(32),
    });
    static ACTIVE_EXPLICIT_BUDGET: RefCell<Option<BudgetState<1>>> = const { RefCell::new(None) };
    static EXPLICIT_BUDGET_CAP_OVERRIDE: RefCell<Option<usize>> = const { RefCell::new(None) };
}

const EXPLICIT_BUDGET: ScopedBudget<1> = ScopedBudget::new(&ACTIVE_EXPLICIT_BUDGET, &EXPLICIT_BUDGET_CAP_OVERRIDE);

/// RAII scope bounding total explicit DSL VM operations across a single nonlinear fit execution.
pub(crate) struct ExplicitFitBudgetGuard {
    _inner: ScopedBudgetGuard<1>,
}

/// RAII test hook capping the per-fit explicit DSL VM budget on the current thread.
#[doc(hidden)]
pub struct ExplicitFitBudgetOverrideGuard {
    _inner: BudgetOverrideGuard,
}

/// Temporarily cap the fit-wide explicit DSL VM budget on the current thread (intended for tests).
#[doc(hidden)]
pub fn enter_explicit_fit_budget_override(limit: usize) -> ExplicitFitBudgetOverrideGuard {
    ExplicitFitBudgetOverrideGuard { _inner: EXPLICIT_BUDGET.enter_override(limit) }
}

pub(crate) fn enter_explicit_fit_budget(limit: usize) -> ExplicitFitBudgetGuard {
    ExplicitFitBudgetGuard { _inner: EXPLICIT_BUDGET.enter(limit) }
}

/// Return the configured explicit VM step budget if exceeded on the current thread.
#[doc(hidden)]
pub fn explicit_fit_budget_exceeded() -> Option<usize> {
    EXPLICIT_BUDGET.exceeded()
}

pub(in crate::dsl) fn explicit_fit_remaining_budget() -> Option<usize> {
    EXPLICIT_BUDGET.remaining().map(|[rem]| rem)
}

pub(in crate::dsl) fn consume_explicit_fit_vm_ops(ops: usize) -> bool {
    EXPLICIT_BUDGET.consume([ops])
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
    let (res, work, exceeded) = with_math_work_budget(max_work, || eval_simple_special_or_dist(bf, a));
    if exceeded { (None, max_work.saturating_add(1)) } else { (res, work.max(1)) }
}

fn eval_bessel_or_hypergeom(bf: BuiltinFn, a: &[f64]) -> Option<f64> {
    match bf {
        BuiltinFn::BesselJ0 => dsl_bessel_j(0, a[0]),
        BuiltinFn::BesselJ1 => dsl_bessel_j(1, a[0]),
        BuiltinFn::BesselJn => dsl_bessel_j_nu(a[0], a[1]),
        BuiltinFn::BesselY0 => dsl_bessel_y(0, a[0]),
        BuiltinFn::BesselY1 => dsl_bessel_y(1, a[0]),
        BuiltinFn::BesselYn => dsl_bessel_y_nu(a[0], a[1]),
        BuiltinFn::BesselI0 => dsl_bessel_i(0, a[0]),
        BuiltinFn::BesselI1 => dsl_bessel_i(1, a[0]),
        BuiltinFn::BesselIn => dsl_bessel_i_nu(a[0], a[1]),
        BuiltinFn::BesselK0 => dsl_bessel_k(0, a[0]),
        BuiltinFn::BesselK1 => dsl_bessel_k(1, a[0]),
        BuiltinFn::BesselKn => dsl_bessel_k_nu(a[0], a[1]),
        BuiltinFn::BesselIScaled => dsl_bessel_i_nu_scaled(a[0], a[1]),
        BuiltinFn::BesselKScaled => dsl_bessel_k_nu_scaled(a[0], a[1]),
        BuiltinFn::SphBesselJ => dsl_sph_bessel_j(a[0], a[1]),
        BuiltinFn::SphBesselY => dsl_sph_bessel_y(a[0], a[1]),
        BuiltinFn::SphBesselI => dsl_sph_bessel_i(a[0], a[1]),
        BuiltinFn::SphBesselK => dsl_sph_bessel_k(a[0], a[1]),
        BuiltinFn::LegendreP => dsl_legendre_p(a[0], a[1]),
        BuiltinFn::LegendrePDeriv => dsl_legendre_p_deriv(a[0], a[1]),
        BuiltinFn::ChebyshevT => dsl_chebyshev_t(a[0], a[1]),
        BuiltinFn::ChebyshevU => dsl_chebyshev_u(a[0], a[1]),
        BuiltinFn::ClenshawChebyshev => dsl_clenshaw_chebyshev(a),
        BuiltinFn::LaguerreL => dsl_laguerre_l(a),
        BuiltinFn::HermiteH => dsl_hermite_h(a[0], a[1]),
        BuiltinFn::HermiteHe => dsl_hermite_he(a[0], a[1]),
        BuiltinFn::Hyp1F1 => dsl_hyp1f1(a[0], a[1], a[2]),
        BuiltinFn::Hyp2F1 => dsl_hyp2f1(a[0], a[1], a[2], a[3]),
        BuiltinFn::ConfluentU => dsl_confluent_u(a[0], a[1], a[2]),
        _ => None,
    }
}

fn eval_dlmf_special(bf: BuiltinFn, a: &[f64]) -> Option<f64> {
    match bf {
        BuiltinFn::Trigamma => dsl_trigamma(a[0]),
        BuiltinFn::Polygamma => dsl_polygamma(a[0], a[1]),
        BuiltinFn::Pochhammer => dsl_pochhammer(a[0], a[1]),
        BuiltinFn::LnBeta => dsl_ln_beta(a[0], a[1]),
        BuiltinFn::LnFact => dsl_ln_factorial(a[0]),
        BuiltinFn::LnChoose => dsl_ln_choose(a[0], a[1]),
        BuiltinFn::Erfcx => dsl_erfcx(a[0]),
        BuiltinFn::ErfInv => dsl_erf_inv(a[0]),
        BuiltinFn::ErfcInv => dsl_erfc_inv(a[0]),
        BuiltinFn::Erfi => dsl_erfi(a[0]),
        BuiltinFn::Dawson => dsl_dawson(a[0]),
        BuiltinFn::Voigt => dsl_voigt(a[0], a[1], a[2]),
        BuiltinFn::FaddeevaRe => dsl_faddeeva_re(a[0], a[1]),
        BuiltinFn::FaddeevaIm => dsl_faddeeva_im(a[0], a[1]),
        BuiltinFn::LambertW0 => dsl_lambert_w0(a[0]),
        BuiltinFn::LambertWm1 => dsl_lambert_wm1(a[0]),
        BuiltinFn::LambertW0Offset => dsl_lambert_w0_offset(a[0]),
        BuiltinFn::LambertWm1Offset => dsl_lambert_wm1_offset(a[0]),
        BuiltinFn::ExpIntE1 => dsl_expint_e1(a[0]),
        BuiltinFn::ExpIntE1Scaled => dsl_expint_e1_scaled(a[0]),
        BuiltinFn::ExpIntEi => dsl_expint_ei(a[0]),
        BuiltinFn::ExpIntEn => dsl_expint_en(a[0], a[1]),
        BuiltinFn::ExpIntEnScaled => dsl_expint_en_scaled(a[0], a[1]),
        BuiltinFn::SineIntegral => dsl_sine_integral(a[0]),
        BuiltinFn::CosineIntegral => dsl_cosine_integral(a[0]),
        other => eval_bessel_or_hypergeom(other, a),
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
        other => eval_dlmf_special(other, a)?,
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
    fn explicit_fit_remaining_budget_tracks_active_scope() {
        assert_eq!(explicit_fit_remaining_budget(), None);
        {
            let _guard = enter_explicit_fit_budget(50);
            assert_eq!(explicit_fit_remaining_budget(), Some(50));
            assert!(consume_explicit_fit_vm_ops(12));
            assert_eq!(explicit_fit_remaining_budget(), Some(38));
        }
        assert_eq!(explicit_fit_remaining_budget(), None);
    }
}

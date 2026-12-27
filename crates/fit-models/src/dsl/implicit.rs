//! Root-finding fallback and per-fit VM budget for implicit equations: bracket scan with Brent, then damped Newton.
//!
//! References:
//! - Brent, R. P. (1973). *Algorithms for Minimization without Derivatives*. Prentice-Hall.
//! - Nocedal, J. & Wright, S. J. (2006). *Numerical Optimization*, 2nd ed. Springer.

use std::cell::RefCell;

use crate::dsl::budget::{BudgetOverrideGuard, BudgetState, ScopedBudget, ScopedBudgetGuard};

std::thread_local! {
    static ACTIVE_IMPLICIT_BUDGET: RefCell<Option<BudgetState<1>>> = const { RefCell::new(None) };
    static IMPLICIT_BUDGET_CAP_OVERRIDE: RefCell<Option<usize>> = const { RefCell::new(None) };
    static IMPLICIT_PROBES_SCRATCH: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
}

const IMPLICIT_BUDGET: ScopedBudget<1> = ScopedBudget::new(&ACTIVE_IMPLICIT_BUDGET, &IMPLICIT_BUDGET_CAP_OVERRIDE);

/// RAII scope bounding total implicit root-finding VM operations across a single nonlinear fit execution.
pub(crate) struct ImplicitFitBudgetGuard {
    _inner: ScopedBudgetGuard<1>,
}

/// RAII test hook capping the per-fit implicit DSL VM budget on the current thread.
#[doc(hidden)]
pub struct ImplicitFitBudgetOverrideGuard {
    _inner: BudgetOverrideGuard,
}

/// Temporarily cap the fit-wide implicit DSL VM budget on the current thread (intended for tests).
#[doc(hidden)]
pub fn enter_implicit_fit_budget_override(limit: usize) -> ImplicitFitBudgetOverrideGuard {
    ImplicitFitBudgetOverrideGuard { _inner: IMPLICIT_BUDGET.enter_override(limit) }
}

pub(crate) fn enter_implicit_fit_budget(max_vm_ops: usize) -> ImplicitFitBudgetGuard {
    ImplicitFitBudgetGuard { _inner: IMPLICIT_BUDGET.enter(max_vm_ops) }
}

/// Return the configured implicit VM step budget if exceeded on the current thread.
#[doc(hidden)]
pub fn implicit_fit_budget_exceeded() -> Option<usize> {
    IMPLICIT_BUDGET.exceeded()
}

pub(in crate::dsl) fn consume_implicit_fit_vm_ops(ops: usize) -> bool {
    IMPLICIT_BUDGET.consume([ops])
}

fn fill_implicit_probes_and_scale(x: &[f64], params: &[f64], pos_probes: &mut Vec<f64>) -> f64 {
    const MAGS: [f64; 34] = [
        1e-30, 1e-24, 1e-18, 1e-15, 1e-14, 1e-13, 1e-12, 1e-11, 1e-10, 1e-9, 1e-8, 1e-7, 1e-6, 1e-5, 1e-4, 1e-3, 1e-2, 0.05, 0.1, 0.25, 0.5, 1.0,
        2.0, 5.0, 10.0, 100.0, 1e3, 1e4, 1e6, 1e9, 1e15, 1e18, 1e24, 1e30,
    ];
    pos_probes.clear();
    pos_probes.extend_from_slice(&MAGS);
    let mut max_data_scale = 0.0_f64;
    for &v in x.iter().chain(params.iter()) {
        let av = v.abs();
        if v.is_finite() && av > 0.0 {
            max_data_scale = max_data_scale.max(av);
            for factor in [0.1, 0.5, 1.0, 2.0, 10.0] {
                let scaled = av * factor;
                if scaled.is_finite() && scaled > 0.0 {
                    pos_probes.push(scaled);
                }
            }
        }
    }
    pos_probes.sort_by(f64::total_cmp);
    pos_probes.dedup_by(|a, b| (*a - *b).abs() <= 1e-12 * a.abs().max(b.abs()));
    max_data_scale.max(1e-12)
}

pub(in crate::dsl) fn with_implicit_probes_and_scale<R>(x: &[f64], params: &[f64], f: impl FnOnce(&[f64], f64) -> R) -> R {
    IMPLICIT_PROBES_SCRATCH.with(|cell| {
        if let Ok(mut buf) = cell.try_borrow_mut() {
            let scale = fill_implicit_probes_and_scale(x, params, &mut buf);
            f(&buf, scale)
        } else {
            let mut buf = Vec::with_capacity(64);
            let scale = fill_implicit_probes_and_scale(x, params, &mut buf);
            f(&buf, scale)
        }
    })
}

pub(in crate::dsl) fn implicit_newton_fallback<F, B>(f: &F, brent_scaled: &B, best_starts: &[(f64, f64)], anchor_scale: f64) -> Option<f64>
where
    F: Fn(f64) -> f64,
    B: Fn(f64, f64) -> Option<f64>,
{
    for &(start_y, start_fy) in best_starts {
        let mut y = start_y;
        let mut fy = start_fy;
        let init_f_abs = fy.abs();
        for _ in 0..48 {
            if !fy.is_finite() {
                break;
            }
            if fy == 0.0 {
                return Some(y);
            }
            let h = 1e-6 * if y != 0.0 { y.abs() } else { anchor_scale };
            let fp = f(y + h);
            let fm = f(y - h);
            let df = if fp.is_finite() && fm.is_finite() {
                (fp - fm) / (2.0 * h)
            } else if fp.is_finite() {
                (fp - fy) / h
            } else if fm.is_finite() {
                (fy - fm) / h
            } else {
                break;
            };
            if !df.is_finite() || df == 0.0 {
                break;
            }
            let delta = fy / df;
            if !delta.is_finite() {
                break;
            }
            let y_tol = 1e-11 * y.abs().max(anchor_scale * 1e-6);
            let ref_f = init_f_abs.max(df.abs() * y.abs().max(anchor_scale * 1e-6)).max(f64::MIN_POSITIVE);
            if fy.abs() <= 1e-12 * ref_f && delta.abs() <= y_tol {
                return Some(y);
            }
            let mut alpha = 1.0_f64;
            let mut accepted = false;
            for _ in 0..16 {
                let cand = y - alpha * delta;
                if cand.is_finite() {
                    let f_cand = f(cand);
                    if f_cand.is_finite() {
                        if f_cand == 0.0 {
                            return Some(cand);
                        }
                        if (f_cand > 0.0) != (fy > 0.0)
                            && let Some(root) = brent_scaled(y.min(cand), y.max(cand))
                        {
                            return Some(root);
                        }
                        if f_cand.abs() < fy.abs() {
                            y = cand;
                            fy = f_cand;
                            accepted = true;
                            break;
                        }
                    }
                }
                alpha *= 0.5;
            }
            if !accepted {
                break;
            }
        }
        let h_end = 1e-6 * if y != 0.0 { y.abs() } else { anchor_scale };
        let df_end = ((f(y + h_end) - f(y - h_end)) / (2.0 * h_end)).abs();
        let ref_f = init_f_abs.max(if df_end.is_finite() { df_end * y.abs().max(anchor_scale * 1e-6) } else { 0.0 }).max(f64::MIN_POSITIVE);
        if fy.is_finite()
            && df_end.is_finite()
            && df_end > 0.0
            && fy.abs() <= 1e-11 * ref_f
            && (fy / df_end).abs() <= 1e-10 * y.abs().max(anchor_scale * 1e-6)
        {
            return Some(y);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implicit_newton_fallback_converges_and_rejects_rootless_functions() {
        // Pure Newton convergence without sign change: f(y) = y^2 - 4 starting at y = 5.
        let f = |y: f64| y * y - 4.0;
        let root = implicit_newton_fallback(&f, &|_, _| None, &[(5.0, f(5.0))], 1.0).expect("Newton fallback must converge");
        assert!((root - 2.0).abs() < 1e-10, "expected root 2.0, got {root}");

        // Exact root at starting guess.
        let exact = implicit_newton_fallback(&f, &|_, _| None, &[(2.0, 0.0)], 1.0);
        assert_eq!(exact, Some(2.0));

        // Sign-change bracket handoff to brent_scaled.
        let g = |y: f64| y.atan() - 0.5;
        let expected_g_root = 0.5_f64.tan();
        let handoff = implicit_newton_fallback(
            &g,
            &|lo, hi| {
                assert!(lo < expected_g_root && hi > expected_g_root);
                Some(expected_g_root)
            },
            &[(2.0, g(2.0))],
            1.0,
        );
        assert!(handoff.is_some_and(|r| (r - expected_g_root).abs() < 1e-10));

        // Strictly positive function has no root.
        let no_root = |y: f64| y * y + 1.0;
        assert_eq!(implicit_newton_fallback(&no_root, &|_, _| None, &[(1.0, no_root(1.0))], 1.0), None);
    }
}

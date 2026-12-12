//! Scoped, thread-local iteration work meter for iterative special-function kernels
//! (`inc_beta`, `inc_gamma`, `bessel`, `hypergeom`, and the distribution tails/quantiles built atop them).
//!
//! When no work budget is active (all normal statistical and numerical callers), each
//! `charge_math_work_step` call performs a single `Cell::get()` returning `None` and leaves
//! outputs 100% bit-identical. Inside [`with_math_work_budget`], every iterative series,
//! continued-fraction, bisection, or Halley/Newton refinement step increments the scoped counter
//! and aborts with [`MathError::NotConverged`] the instant `used > max_work`, preventing
//! untrusted custom-DSL expressions from hiding thousands of special-function iterations behind
//! a single VM opcode.
//!
//! References:
//! - Olver, F. W. J. et al. (eds.) (2010). *NIST Handbook of Mathematical Functions* (NIST Digital
//!   Library of Mathematical Functions, <https://dlmf.nist.gov/>), §8.7, §8.9, §8.17.
//! - DiDonato, A. R., & Morris, A. H. (1986). Computation of the incomplete gamma function ratios
//!   and their inverse. *ACM TOMS*, 12(4), 377-393.
//! - DiDonato, A. R., & Morris, A. H. (1992). Algorithm 708: Significant digit computation of the
//!   incomplete beta function ratios. *ACM TOMS*, 18(3), 360-373.

use std::cell::Cell;

use crate::error::MathError;

/// Canonical [`MathError::NotConverged::algorithm`] tag emitted when a scoped math work budget
/// is exhausted, allowing internal callers to distinguish budget aborts from mathematical
/// non-convergence fallbacks.
pub(crate) const WORK_BUDGET_ALGORITHM: &str = "special function work budget exceeded";

#[derive(Debug, Clone, Copy)]
struct WorkBudgetState {
    used: usize,
    max_work: usize,
    exceeded: bool,
}

thread_local! {
    static ACTIVE_WORK_BUDGET: Cell<Option<WorkBudgetState>> = const { Cell::new(None) };
}

struct WorkBudgetGuard {
    prev: Option<WorkBudgetState>,
}

impl WorkBudgetGuard {
    fn install(max_work: usize) -> Self {
        let mut prev = None;
        let _ = ACTIVE_WORK_BUDGET.try_with(|slot| {
            prev = slot.get();
            slot.set(Some(WorkBudgetState { used: 0, max_work, exceeded: false }));
        });
        Self { prev }
    }

    fn finish(self) -> (usize, bool) {
        let mut current = WorkBudgetState { used: 0, max_work: 0, exceeded: false };
        let _ = ACTIVE_WORK_BUDGET.try_with(|slot| {
            if let Some(state) = slot.get() {
                current = state;
            }
        });
        drop(self);
        (current.used, current.exceeded)
    }
}

impl Drop for WorkBudgetGuard {
    fn drop(&mut self) {
        let _ = ACTIVE_WORK_BUDGET.try_with(|slot| {
            let current = slot.get();
            let restored = match (self.prev, current) {
                (Some(mut outer), Some(inner)) => {
                    outer.used = outer.used.saturating_add(inner.used);
                    if inner.exceeded || outer.used > outer.max_work {
                        outer.exceeded = true;
                    }
                    Some(outer)
                }
                (prev, _) => prev,
            };
            slot.set(restored);
        });
    }
}

/// Run `f` under a thread-local special-function iteration work budget capped at `max_work` steps.
///
/// Returns `(output, used.max(1), exceeded)`:
/// - `output` is the value returned by `f()`.
/// - `used.max(1)` is the number of metered special-function iteration steps charged during `f()`
///   (floored at `1` so closed-form fast paths still charge at least one unit of work).
/// - `exceeded` is `true` if any metered kernel hit `used > max_work` and aborted early.
///
/// Nested scopes save and restore the enclosing budget on exit (even on unwind) and propagate the
/// inner scope's charged `used` count and `exceeded` flag into the enclosing scope.
pub fn with_math_work_budget<T>(max_work: usize, f: impl FnOnce() -> T) -> (T, usize, bool) {
    let guard = WorkBudgetGuard::install(max_work);
    let output = f();
    let (used, exceeded) = guard.finish();
    (output, used.max(1), exceeded)
}

/// Charge one iterative step against the active thread-local math work budget, if any.
///
/// Fast path when no budget is active: returns `Ok(())` immediately without mutating state.
/// When active, increments `used` and returns `Err(MathError::NotConverged { .. })` as soon as
/// `used > max_work` so the enclosing loop aborts immediately.
#[inline]
pub(crate) fn charge_math_work_step() -> Result<(), MathError> {
    let mut exceeded_limit = None;
    let _ = ACTIVE_WORK_BUDGET.try_with(|slot| {
        let Some(mut state) = slot.get() else {
            return;
        };
        let next_used = state.used.saturating_add(1);
        state.used = next_used;
        if state.exceeded || next_used > state.max_work {
            state.exceeded = true;
            exceeded_limit = Some(state.max_work);
        }
        slot.set(Some(state));
    });
    if let Some(iterations) = exceeded_limit { Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, iterations }) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::{WORK_BUDGET_ALGORITHM, with_math_work_budget};
    use crate::error::MathError;
    use crate::special::{bessel_j, bessel_k, confluent_u, hyp1f1, hyp2f1, reg_beta, reg_beta_inv, reg_gamma_p, reg_gamma_q_inv};

    #[test]
    fn meters_nontrivial_special_functions_aborts_when_tight_and_is_bit_identical_when_sufficient() {
        // oracle: analytical (unmetered reference vs metered evaluation must be bit-identical)
        let ref_beta = reg_beta(0.49, 250.0, 260.0).unwrap();
        let ref_gamma = reg_gamma_p(500.0, 480.0).unwrap();
        let ref_beta_inv = reg_beta_inv(120.0, 130.0, 0.35).unwrap();
        let ref_gamma_inv = reg_gamma_q_inv(250.0, 0.2).unwrap();

        let (b_ok, b_work, b_exc) = with_math_work_budget(10_000, || reg_beta(0.49, 250.0, 260.0));
        assert!(!b_exc);
        assert!(b_work > 10, "expected reg_beta to charge > 10 steps, got {b_work}");
        // oracle: analytical (exact bit-identity between unmetered and budgeted special evaluation)
        assert_eq!(b_ok.unwrap().to_bits(), ref_beta.to_bits());

        let (g_ok, g_work, g_exc) = with_math_work_budget(10_000, || reg_gamma_p(500.0, 480.0));
        assert!(!g_exc);
        assert!(g_work > 10, "expected reg_gamma_p to charge > 10 steps, got {g_work}");
        assert_eq!(g_ok.unwrap().to_bits(), ref_gamma.to_bits());

        let (bi_ok, bi_work, bi_exc) = with_math_work_budget(10_000, || reg_beta_inv(120.0, 130.0, 0.35));
        assert!(!bi_exc);
        assert!(bi_work > 10, "expected reg_beta_inv to charge > 10 steps, got {bi_work}");
        assert_eq!(bi_ok.unwrap().to_bits(), ref_beta_inv.to_bits());

        let (gi_ok, gi_work, gi_exc) = with_math_work_budget(10_000, || reg_gamma_q_inv(250.0, 0.2));
        assert!(!gi_exc);
        assert!(gi_work > 10, "expected reg_gamma_q_inv to charge > 10 steps, got {gi_work}");
        assert_eq!(gi_ok.unwrap().to_bits(), ref_gamma_inv.to_bits());

        // Tight budgets strictly below measured work must abort with exceeded == true.
        let (b_err, _, b_hit) = with_math_work_budget(b_work - 1, || reg_beta(0.49, 250.0, 260.0));
        assert!(b_hit);
        assert_eq!(b_err, Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, iterations: b_work - 1 }));

        let (g_err, _, g_hit) = with_math_work_budget(g_work - 1, || reg_gamma_p(500.0, 480.0));
        assert!(g_hit);
        assert_eq!(g_err, Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, iterations: g_work - 1 }));

        let (bi_err, _, bi_hit) = with_math_work_budget(bi_work - 1, || reg_beta_inv(120.0, 130.0, 0.35));
        assert!(bi_hit);
        assert!(matches!(bi_err, Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, .. })));

        let (gi_err, _, gi_hit) = with_math_work_budget(gi_work - 1, || reg_gamma_q_inv(250.0, 0.2));
        assert!(gi_hit);
        assert!(matches!(gi_err, Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, .. })));
    }

    #[test]
    fn work_budget_abort_is_not_masked_by_distribution_fallbacks() {
        use crate::dist::{chi2_isf, chi2_ppf, f_isf, f_ppf, student_t_two_sided_isf};
        // Budget of 1 step: any metered kernel aborts; the typed budget error must reach the caller
        // instead of a closed-form tail fallback or a rewritten NotConverged.
        let results = [
            ("chi2_ppf", with_math_work_budget(1, || chi2_ppf(1e-300, 0.01))),
            ("chi2_isf", with_math_work_budget(1, || chi2_isf(1.0 - 1e-16, 0.01))),
            ("f_ppf", with_math_work_budget(1, || f_ppf(1e-300, 0.5, 0.5))),
            ("f_isf", with_math_work_budget(1, || f_isf(1e-300, 0.5, 0.5))),
            ("t2_isf", with_math_work_budget(1, || student_t_two_sided_isf(1e-300, 0.5))),
        ];
        for (name, (res, _, hit)) in results {
            if hit {
                assert!(matches!(res, Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, .. })), "{name}: {res:?}");
            }
        }
    }

    #[test]
    fn nested_budgets_propagate_work_and_exceeded_flag() {
        // oracle: analytical (additive work conservation across nested scopes)
        let ((inner_work, inner_exc), outer_work, outer_exc) = with_math_work_budget(10_000, || {
            let (r1, w1, e1) = with_math_work_budget(5_000, || reg_gamma_p(500.0, 480.0));
            assert!(r1.is_ok());
            assert!(!e1);
            let r2 = reg_beta(0.49, 250.0, 260.0);
            assert!(r2.is_ok());
            (w1, e1)
        });
        assert!(!inner_exc);
        assert!(!outer_exc);
        assert!(outer_work > inner_work, "outer_work ({outer_work}) must include inner_work ({inner_work}) plus outer beta steps");

        // Inner exceedance must propagate to outer scope.
        let (_, _, outer_hit) = with_math_work_budget(10_000, || {
            let (_, _, inner_hit) = with_math_work_budget(2, || reg_gamma_p(500.0, 480.0));
            assert!(inner_hit);
        });
        assert!(outer_hit);
    }

    #[test]
    fn meters_bessel_and_hypergeom_aborts_when_tight_and_is_bit_identical_when_sufficient() {
        // oracle: analytical (exact bit-identity between unmetered and budgeted special evaluation)
        type SpecialCase = (&'static str, fn() -> Result<f64, MathError>);
        let cases: &[SpecialCase] = &[
            ("bessel_j(100, 95.0)", || bessel_j(100, 95.0)),
            ("bessel_k(40, 5.0)", || bessel_k(40, 5.0)),
            ("hyp1f1(10.0, 20.0, 30.0)", || hyp1f1(10.0, 20.0, 30.0)),
            ("confluent_u(1.5, 2.0, 1.0)", || confluent_u(1.5, 2.0, 1.0)),
            ("hyp2f1(5.0, 5.0, 10.0, 0.8)", || hyp2f1(5.0, 5.0, 10.0, 0.8)),
            ("hyp2f1(5.0, 5.0, 10.0, 0.9)", || hyp2f1(5.0, 5.0, 10.0, 0.9)),
        ];

        for &(label, f) in cases {
            let reference = f().unwrap();
            let (budgeted, work, exceeded) = with_math_work_budget(50_000, f);
            assert!(!exceeded, "{label} should fit within 50_000 steps");
            assert!(work > 10, "expected {label} to charge > 10 steps, got {work}");
            assert_eq!(budgeted.unwrap().to_bits(), reference.to_bits(), "{label} must be bit-identical when budget is sufficient");

            let (aborted, _, hit) = with_math_work_budget(work - 1, f);
            assert!(hit, "{label} must set exceeded when budget is {} (< {work})", work - 1);
            assert!(
                matches!(aborted, Err(MathError::NotConverged { algorithm: WORK_BUDGET_ALGORITHM, .. })),
                "{label} must abort with WORK_BUDGET_ALGORITHM, got {aborted:?}"
            );
        }
    }
}

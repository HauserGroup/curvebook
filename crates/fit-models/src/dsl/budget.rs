//! Shared thread-local nested budget guard for DSL evaluators (`CB-357`).
//!
//! Parameterized over `N` independent counters (`N = 1` for explicit and implicit VM op budgets;
//! `N = 2` for ODE adaptive RK45 step + VM op budgets) so parent clamping, `Drop` accounting,
//! exceedance propagation, `remaining()` queries, and test override hooks live in one place.

use std::cell::RefCell;
use std::thread::LocalKey;

/// Snapshot of an active thread-local budget scope with `N` monotonic counters.
#[derive(Debug, Clone, Copy)]
pub(in crate::dsl) struct BudgetState<const N: usize> {
    used: [usize; N],
    max: [usize; N],
    report_max: [usize; N],
    exceeded: bool,
    exceeded_report: usize,
}

/// Handle binding an active thread-local stack slot and an optional test-override cap slot.
pub(in crate::dsl) struct ScopedBudget<const N: usize> {
    active: &'static LocalKey<RefCell<Option<BudgetState<N>>>>,
    override_cap: &'static LocalKey<RefCell<Option<usize>>>,
}

/// RAII scope guard that restores the enclosing budget on drop and propagates child usage/exceedance.
pub(in crate::dsl) struct ScopedBudgetGuard<const N: usize> {
    active: &'static LocalKey<RefCell<Option<BudgetState<N>>>>,
    prev: Option<BudgetState<N>>,
    clamped: [bool; N],
}

impl<const N: usize> Drop for ScopedBudgetGuard<N> {
    fn drop(&mut self) {
        let _ = self.active.try_with(|slot| {
            if let Ok(mut cell) = slot.try_borrow_mut() {
                let child = *cell;
                *cell = match (self.prev, child) {
                    (Some(mut parent), Some(c)) => {
                        for i in 0..N {
                            parent.used[i] = parent.used[i].saturating_add(c.used[i]);
                        }
                        if !parent.exceeded {
                            for i in 0..N {
                                let child_exceeded_i = c.exceeded && self.clamped[i] && c.used[i] > c.max[i];
                                if child_exceeded_i || parent.used[i] > parent.max[i] {
                                    parent.exceeded = true;
                                    parent.exceeded_report = parent.report_max[i];
                                    break;
                                }
                            }
                        }
                        Some(parent)
                    }
                    (prev, _) => prev,
                };
            }
        });
    }
}

/// RAII guard restoring a thread-local test cap override on drop.
pub(in crate::dsl) struct BudgetOverrideGuard {
    override_cap: &'static LocalKey<RefCell<Option<usize>>>,
    prev: Option<usize>,
}

impl Drop for BudgetOverrideGuard {
    fn drop(&mut self) {
        let _ = self.override_cap.try_with(|slot| {
            if let Ok(mut cell) = slot.try_borrow_mut() {
                *cell = self.prev;
            }
        });
    }
}

impl<const N: usize> ScopedBudget<N> {
    /// Construct a `const` handle referencing one active-state slot and one override-cap slot.
    pub(in crate::dsl) const fn new(
        active: &'static LocalKey<RefCell<Option<BudgetState<N>>>>,
        override_cap: &'static LocalKey<RefCell<Option<usize>>>,
    ) -> Self {
        Self { active, override_cap }
    }

    /// Install a temporary upper cap on the current thread for tests.
    pub(in crate::dsl) fn enter_override(&self, limit: usize) -> BudgetOverrideGuard {
        let mut prev = None;
        let _ = self.override_cap.try_with(|slot| {
            if let Ok(mut cell) = slot.try_borrow_mut() {
                prev = cell.replace(limit);
            }
        });
        BudgetOverrideGuard { override_cap: self.override_cap, prev }
    }

    /// Clamp a requested primary limit against any active test override cap on the current thread.
    pub(in crate::dsl) fn effective_limit(&self, limit: usize) -> usize {
        let mut effective = limit;
        let _ = self.override_cap.try_with(|slot| {
            if let Ok(cell) = slot.try_borrow()
                && let Some(cap) = *cell
            {
                effective = effective.min(cap);
            }
        });
        effective
    }

    /// Enter a nested budget scope with explicit per-counter `limits` and caller-facing `report_limit`.
    pub(in crate::dsl) fn enter_with_limits(&self, limits: [usize; N], report_limit: usize) -> ScopedBudgetGuard<N> {
        let mut prev = None;
        let mut clamped = [false; N];
        let _ = self.active.try_with(|slot| {
            if let Ok(mut cell) = slot.try_borrow_mut() {
                prev = *cell;
                let state = if let Some(parent) = prev {
                    let mut max = [0_usize; N];
                    let mut report_max = [report_limit; N];
                    for i in 0..N {
                        let parent_rem = if parent.exceeded { 0 } else { parent.max[i].saturating_sub(parent.used[i]) };
                        clamped[i] = parent.exceeded || limits[i] >= parent_rem;
                        max[i] = limits[i].min(parent_rem);
                        report_max[i] = if clamped[i] { parent.report_max[i] } else { report_limit };
                    }
                    let exceeded_report = if parent.exceeded { parent.exceeded_report } else { report_max.first().copied().unwrap_or(report_limit) };
                    BudgetState { used: [0; N], max, report_max, exceeded: parent.exceeded, exceeded_report }
                } else {
                    BudgetState { used: [0; N], max: limits, report_max: [report_limit; N], exceeded: false, exceeded_report: report_limit }
                };
                *cell = Some(state);
            }
        });
        ScopedBudgetGuard { active: self.active, prev, clamped }
    }

    /// Return the reported cap if the active budget scope has been exceeded.
    pub(in crate::dsl) fn exceeded(&self) -> Option<usize> {
        let mut out = None;
        let _ = self.active.try_with(|slot| {
            if let Ok(cell) = slot.try_borrow()
                && let Some(state) = *cell
                && state.exceeded
            {
                out = Some(state.exceeded_report);
            }
        });
        out
    }

    /// Return remaining allowance for each counter in the active scope, or `None` if unscoped.
    pub(in crate::dsl) fn remaining(&self) -> Option<[usize; N]> {
        let mut out = None;
        let _ = self.active.try_with(|slot| {
            if let Ok(cell) = slot.try_borrow()
                && let Some(state) = *cell
            {
                let mut rem = [0_usize; N];
                if !state.exceeded {
                    for i in 0..N {
                        rem[i] = state.max[i].saturating_sub(state.used[i]);
                    }
                }
                out = Some(rem);
            }
        });
        out
    }

    /// Charge `deltas` against each counter; returns `false` and latches `exceeded` when any active cap is breached.
    pub(in crate::dsl) fn consume(&self, deltas: [usize; N]) -> bool {
        let mut allowed = true;
        let _ = self.active.try_with(|slot| {
            if let Ok(mut cell) = slot.try_borrow_mut()
                && let Some(state) = cell.as_mut()
            {
                if state.exceeded {
                    allowed = false;
                } else {
                    for i in 0..N {
                        state.used[i] = state.used[i].saturating_add(deltas[i]);
                    }
                    for i in 0..N {
                        if deltas[i] > 0 && state.used[i] > state.max[i] {
                            state.exceeded = true;
                            state.exceeded_report = state.report_max[i];
                            allowed = false;
                            break;
                        }
                    }
                }
            }
        });
        allowed
    }
}

impl ScopedBudget<1> {
    /// Enter a nested 1-counter budget scope applying any active override cap.
    pub(in crate::dsl) fn enter(&self, limit: usize) -> ScopedBudgetGuard<1> {
        let effective = self.effective_limit(limit);
        self.enter_with_limits([effective], effective)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    std::thread_local! {
        static TEST_ONE_ACTIVE: RefCell<Option<BudgetState<1>>> = const { RefCell::new(None) };
        static TEST_ONE_OVERRIDE: RefCell<Option<usize>> = const { RefCell::new(None) };
        static TEST_TWO_ACTIVE: RefCell<Option<BudgetState<2>>> = const { RefCell::new(None) };
        static TEST_TWO_OVERRIDE: RefCell<Option<usize>> = const { RefCell::new(None) };
    }

    const TEST_ONE: ScopedBudget<1> = ScopedBudget::new(&TEST_ONE_ACTIVE, &TEST_ONE_OVERRIDE);
    const TEST_TWO: ScopedBudget<2> = ScopedBudget::new(&TEST_TWO_ACTIVE, &TEST_TWO_OVERRIDE);

    #[test]
    fn scoped_single_counter_budget_clamps_propagates_and_honors_overrides() {
        assert_eq!(TEST_ONE.remaining(), None);
        assert_eq!(TEST_ONE.exceeded(), None);

        {
            let _override = TEST_ONE.enter_override(60);
            let _capped = TEST_ONE.enter(1_000);
            assert_eq!(TEST_ONE.remaining(), Some([60]));
        }
        assert_eq!(TEST_ONE.remaining(), None);

        let _outer = TEST_ONE.enter(100);
        assert_eq!(TEST_ONE.remaining(), Some([100]));

        {
            let _child1 = TEST_ONE.enter(1_000);
            assert_eq!(TEST_ONE.remaining(), Some([100]));
            assert!(TEST_ONE.consume([45]));
            assert_eq!(TEST_ONE.remaining(), Some([55]));
            assert_eq!(TEST_ONE.exceeded(), None);
        }
        assert_eq!(TEST_ONE.remaining(), Some([55]));
        assert_eq!(TEST_ONE.exceeded(), None);

        {
            let _tight_child = TEST_ONE.enter(20);
            assert_eq!(TEST_ONE.remaining(), Some([20]));
            assert!(!TEST_ONE.consume([25]));
            assert_eq!(TEST_ONE.exceeded(), Some(20));
        }
        // Tight child's exceedance must not latch on parent while parent still has remaining budget.
        assert_eq!(TEST_ONE.remaining(), Some([30]));
        assert_eq!(TEST_ONE.exceeded(), None);

        {
            let _child3 = TEST_ONE.enter(1_000);
            assert_eq!(TEST_ONE.remaining(), Some([30]));
            assert!(!TEST_ONE.consume([35]));
            assert_eq!(TEST_ONE.exceeded(), Some(100));
        }
        assert_eq!(TEST_ONE.remaining(), Some([0]));
        assert_eq!(TEST_ONE.exceeded(), Some(100));

        {
            let _child4 = TEST_ONE.enter(1_000);
            assert_eq!(TEST_ONE.remaining(), Some([0]));
            assert_eq!(TEST_ONE.exceeded(), Some(100));
            assert!(!TEST_ONE.consume([1]));
        }
    }

    #[test]
    fn scoped_dual_counter_budget_clamps_independently_and_propagates_without_resetting() {
        let _outer = TEST_TWO.enter_with_limits([10, 500], 10);
        assert_eq!(TEST_TWO.remaining(), Some([10, 500]));

        {
            let _child1 = TEST_TWO.enter_with_limits([1_000, 50_000], 1_000);
            assert_eq!(TEST_TWO.remaining(), Some([10, 500]));
            for _ in 0..4 {
                assert!(TEST_TWO.consume([1, 0]));
                assert!(TEST_TWO.consume([0, 20]));
            }
            assert_eq!(TEST_TWO.remaining(), Some([6, 420]));
            assert_eq!(TEST_TWO.exceeded(), None);
        }
        assert_eq!(TEST_TWO.remaining(), Some([6, 420]));
        assert_eq!(TEST_TWO.exceeded(), None);

        {
            // Tight child on steps (2 < 6) and VM ops (100 < 420): child breaches steps only.
            let _tight_child = TEST_TWO.enter_with_limits([2, 100], 2);
            assert!(TEST_TWO.consume([1, 0]));
            assert!(TEST_TWO.consume([1, 0]));
            assert!(!TEST_TWO.consume([1, 0]));
            assert_eq!(TEST_TWO.exceeded(), Some(2));
        }
        // Outer consumed 4 + 3 = 7 of 10 steps, 80 of 500 VM ops.
        assert_eq!(TEST_TWO.remaining(), Some([3, 420]));
        assert_eq!(TEST_TWO.exceeded(), None);

        {
            // Mixed clamp: child has tighter step limit (2 < 3) but looser VM limit (1_000 >= 420).
            // Breaching child's tight step limit must NOT falsely blame parent's VM clamp.
            let _mixed_child = TEST_TWO.enter_with_limits([2, 1_000], 2);
            assert_eq!(TEST_TWO.remaining(), Some([2, 420]));
            assert!(TEST_TWO.consume([1, 10]));
            assert!(!TEST_TWO.consume([2, 0]));
            assert_eq!(TEST_TWO.exceeded(), Some(2));
        }
        // Outer now at 7 + 3 = 10 of 10 steps (exact cap, not exceeded), 90 of 500 VM ops.
        assert_eq!(TEST_TWO.remaining(), Some([0, 410]));
        assert_eq!(TEST_TWO.exceeded(), None);

        {
            let _child3 = TEST_TWO.enter_with_limits([1_000, 50_000], 1_000);
            assert!(!TEST_TWO.consume([1, 0]));
            assert_eq!(TEST_TWO.exceeded(), Some(10));
        }
        assert_eq!(TEST_TWO.remaining(), Some([0, 0]));
        assert_eq!(TEST_TWO.exceeded(), Some(10));

        {
            let _child4 = TEST_TWO.enter_with_limits([1_000, 50_000], 1_000);
            assert_eq!(TEST_TWO.exceeded(), Some(10));
            assert!(!TEST_TWO.consume([1, 0]));
        }
    }
}

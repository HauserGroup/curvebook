//! Custom Equation Bytecode Compiler, Stack VM, Implicit Solver, and Dormand–Prince RK45 ODE Solver.
//!
//! Supports:
//! - Standard algebraic formulas (`Y = ...` or bare expressions), multiline local variables
//! - Short-circuit `IF(cond, then, else)` conditional piecewise models and `AND`/`OR`/`NOT`
//! - Dataset-indexed line prefixes (`<A>`, `<B>`, `<~A>`, `<A:C>`) for global multi-curve models
//! - Implicit equations (`LHS = RHS` involving `Y`, solved via bracket scan + `brent_root`)
//! - First-order ODE models (`dY/dX = ...` / `dY/dt = ...` / `D(Y, X) = ...`) integrated with
//!   adaptive Dormand–Prince RK45 (`rtol`, `atol`, step rejection, bounded steps)
//! - Rich scalar math + statistical/special functions (Bessel J/Y/I/K, Kummer 1F1, Gauss 2F1,
//!   `erf`, `gamma`, `normcdf`, etc.) executed in a bounded, WASM-safe stack VM.
//!
//! # References
//!
//! Short `Author (Year)` citations on individual items refer to the list below.
//!
//! Reference: Dormand, J. R. & Prince, P. J. (1980). A family of embedded Runge–Kutta formulae. *Journal of Computational and Applied Mathematics* 6(1), 19–26. doi:10.1016/0771-050X(80)90013-3
//!
//! Reference: Hairer, E., Nørsett, S. P. & Wanner, G. (1993). *Solving Ordinary Differential Equations I: Nonstiff Problems*, 2nd rev. ed. Springer Series in Computational Mathematics 8. Springer.
//!
//! Reference: Brent, R. P. (1973). *Algorithms for Minimization without Derivatives*. Prentice-Hall.
//!
//! Reference: Abramowitz, M. & Stegun, I. A. (eds.) (1964). *Handbook of Mathematical Functions with Formulas, Graphs, and Mathematical Tables*. National Bureau of Standards Applied Mathematics Series 55. U.S. Government Printing Office.
//!
//! Reference: Olver, F. W. J., Olde Daalhuis, A. B., Lozier, D. W., Schneider, B. I., Boisvert, R. F., Clark, C. W., Miller, B. R., Saunders, B. V., Cohl, H. S. & McClain, M. A. (eds.). *NIST Digital Library of Mathematical Functions* (DLMF), Ch. 10 (Bessel Functions), Ch. 13 (Confluent Hypergeometric Functions), Ch. 15 (Hypergeometric Function).
//!
//! Reference: Thompson, I. J. & Barnett, A. R. (1986). Coulomb and Bessel functions of complex arguments and order. *Journal of Computational Physics* 64(2), 490–509.
//!
//! Module layout: resource limits (`limits`), scoped thread-local budgets (`budget`), syntax and
//! bytecode types (`ast`), ODE integration and budgets (`ode`), the compiled model (`model`), the
//! implicit-equation solver (`implicit`), statement and section parsing (`statements`), the
//! tokenizer (`lexer`), the expression parser (`parser`), bytecode compilation (`compile`), the
//! stack VM (`vm`), and special functions (`special`). Every public item is re-exported here.

mod ast;
mod budget;
mod compile;
mod implicit;
mod lexer;
mod limits;
mod model;
mod ode;
mod parser;
mod special;
mod statements;
#[cfg(test)]
mod tests;
mod vm;

pub use crate::error::{DslDiagnostic, DslSpan};
pub use ast::{BinaryKind, BuiltinFn, DatasetFilter, DslCompileWarning, DslEquationKind, DslWarningKind, OpCode, UnaryKind};
pub(crate) use ast::{BinaryOp, Expr, UnaryOp};
pub use compile::{check_duplicate_definitions, diagnose_expression};
pub(crate) use implicit::enter_implicit_fit_budget;
#[doc(hidden)]
pub use implicit::{ImplicitFitBudgetOverrideGuard, enter_implicit_fit_budget_override, implicit_fit_budget_exceeded};
pub use limits::MAX_DSL_PARAMETERS;
pub(crate) use limits::{
    DEFAULT_MAX_EXPLICIT_VM_OPS_PER_FIT, DEFAULT_MAX_IMPLICIT_VM_OPS_PER_FIT, DEFAULT_MAX_ODE_STEPS_PER_FIT, MAX_DSL_SOURCE_BYTES,
};
pub use model::CompiledDslModel;
pub(crate) use ode::enter_ode_fit_budget;
pub use ode::integrate_rk45;
#[doc(hidden)]
pub use ode::{OdeFitBudgetOverrideGuard, enter_ode_fit_budget_override, ode_fit_budget_exceeded};
pub(crate) use parser::parse_expr_collecting_locs;
pub(crate) use statements::{
    DslSection, OdeDerivativeLhs, classify_ode_derivative_lhs, expr_references_y, is_valid_ident, preprocess_dsl_source, split_top_level_assignment,
};
pub(crate) use vm::enter_explicit_fit_budget;
#[doc(hidden)]
pub use vm::{ExplicitFitBudgetOverrideGuard, enter_explicit_fit_budget_override, explicit_fit_budget_exceeded};

use crate::error::FitError;

/// Unscaled fit-wide DSL evaluation budget shared across all datasets and solver stages of one fit.
#[doc(hidden)]
pub struct SharedFitBudget {
    _ode: ode::OdeFitBudgetGuard,
    _implicit: implicit::ImplicitFitBudgetGuard,
    _explicit: vm::ExplicitFitBudgetGuard,
}

impl SharedFitBudget {
    /// Enter one fit-wide scope for ODE, implicit, and explicit DSL budgets invariant to dataset count.
    #[doc(hidden)]
    pub fn enter_default() -> Self {
        Self {
            _ode: enter_ode_fit_budget(DEFAULT_MAX_ODE_STEPS_PER_FIT),
            _implicit: enter_implicit_fit_budget(DEFAULT_MAX_IMPLICIT_VM_OPS_PER_FIT),
            _explicit: enter_explicit_fit_budget(DEFAULT_MAX_EXPLICIT_VM_OPS_PER_FIT),
        }
    }

    /// Return the structured [`FitError`] immediately if any fit-wide DSL evaluation budget was exhausted.
    #[doc(hidden)]
    pub fn check_exceeded(&self) -> Result<(), FitError> {
        if let Some(max_steps) = ode_fit_budget_exceeded() {
            return Err(FitError::OdeIntegrationFailed {
                reason: format!("ODE integration step budget exceeded ({max_steps} adaptive RK45 steps per fit)"),
            });
        }
        if let Some(max_ops) = implicit_fit_budget_exceeded() {
            return Err(FitError::ImplicitSolveFailed {
                reason: format!("implicit root-finding VM step budget exceeded ({max_ops} VM steps per fit)"),
            });
        }
        if let Some(limit) = explicit_fit_budget_exceeded() {
            return Err(FitError::ExplicitVmBudgetExceeded { limit });
        }
        Ok(())
    }
}

#[cfg(test)]
mod budget_guard_tests {
    use super::*;

    #[test]
    fn shared_fit_budget_check_exceeded_reports_each_exhausted_budget() {
        {
            let budget = SharedFitBudget::enter_default();
            assert!(budget.check_exceeded().is_ok());
        }
        {
            let _cap = enter_ode_fit_budget_override(1);
            let budget = SharedFitBudget::enter_default();
            assert!(ode::consume_ode_fit_step());
            assert!(budget.check_exceeded().is_ok());
            assert!(!ode::consume_ode_fit_step());
            assert!(matches!(budget.check_exceeded(), Err(FitError::OdeIntegrationFailed { .. })));
        }
        {
            let _cap = enter_implicit_fit_budget_override(1);
            let budget = SharedFitBudget::enter_default();
            assert!(implicit::consume_implicit_fit_vm_ops(1));
            assert!(budget.check_exceeded().is_ok());
            assert!(!implicit::consume_implicit_fit_vm_ops(1));
            assert!(matches!(budget.check_exceeded(), Err(FitError::ImplicitSolveFailed { .. })));
        }
        {
            let _cap = enter_explicit_fit_budget_override(1);
            let budget = SharedFitBudget::enter_default();
            assert!(vm::consume_explicit_fit_vm_ops(1));
            assert!(budget.check_exceeded().is_ok());
            assert!(!vm::consume_explicit_fit_vm_ops(1));
            assert!(matches!(budget.check_exceeded(), Err(FitError::ExplicitVmBudgetExceeded { limit: 1 })));
        }
    }
}

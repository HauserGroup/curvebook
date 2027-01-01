//! Calculated-variable formula parser, AST, vectorized evaluator, and topological DAG solver.
//!
//! Layer L2 domain crate. Governing spec: `docs/implementation/data-tables-and-transforms.md` (§4).
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]
#![deny(missing_docs)]

mod agg;
mod builtins;
mod builtins_special;
mod context;
pub mod dag;
pub mod eval;
pub mod parser;
mod window;

pub use context::expr_uses_column_or_window_ops;
pub use curvebook_transform_core::TransformError;
pub use dag::{
    DependencyTarget, evaluate_calculated_variables, evaluate_calculated_variables_cancellable, evaluate_calculated_variables_with_budget,
    evaluate_data_sheet_calculated_variables, evaluate_data_sheet_calculated_variables_cancellable,
    evaluate_data_sheet_calculated_variables_with_budget, extract_dependencies, unlink_calculated_variable, validate_no_formula_cycle,
};
pub use eval::{
    FORMULA_CANCEL_CHECK_INTERVAL, FormulaContext, FormulaEvalBudget, FormulaValue, MAX_FORMULA_ROW_OPS, MAX_MATERIALIZED_TEXT_BYTES, ScalarEnv,
    TableEvalContext, estimate_formula_row_ops, eval_column_expr, eval_column_expr_cancellable, eval_column_expr_with_budget,
    eval_column_expr_with_rng, eval_scalar_expr, eval_scalar_expr_with_rng, evaluate_formula_for_sheet,
};
pub use parser::{
    BinaryOp, Expr, FrameBound, NullsOrder, OrderByExpr, SortDirection, UnaryOp, VarRef, WindowFrame, WindowSpec, parse_formula,
    rewrite_formula_column_refs, rewrite_formula_on_mv_insert_column, rewrite_formula_recoded_level_literals,
};

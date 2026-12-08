//! Calculated-variable formula parser, AST, vectorized evaluator, and topological DAG solver.
//!
//! Governing spec: `docs/implementation/data-tables-and-transforms.md` (§4).

pub mod dag;
pub mod eval;
pub mod parser;

pub use dag::{
    DependencyTarget, evaluate_calculated_variables, evaluate_calculated_variables_cancellable, evaluate_data_sheet_calculated_variables,
    evaluate_data_sheet_calculated_variables_cancellable, extract_dependencies, unlink_calculated_variable, validate_no_formula_cycle,
};
pub use eval::{
    FORMULA_CANCEL_CHECK_INTERVAL, FormulaContext, FormulaValue, MAX_FORMULA_ROW_OPS, ScalarEnv, TableEvalContext, estimate_formula_row_ops,
    eval_column_expr, eval_column_expr_cancellable, eval_scalar_expr, evaluate_formula_for_sheet,
};
pub use parser::{
    BinaryOp, Expr, FrameBound, NullsOrder, OrderByExpr, SortDirection, UnaryOp, VarRef, WindowFrame, WindowSpec, parse_formula,
    rewrite_formula_column_refs, rewrite_formula_on_mv_insert_column, rewrite_formula_recoded_level_literals,
};

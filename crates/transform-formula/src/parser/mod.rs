//! Lexer and Pratt recursive-descent parser for CurveBook formulas (`docs/implementation/data-tables-and-transforms.md` §4.1).

mod ast;
mod lexer;
mod parse;
mod rewrite;

pub(super) const MAX_PARSE_DEPTH: usize = 128;
pub(super) const MAX_TOKENS: usize = 16_384;
/// Maximum UTF-8 byte length permitted for a single formula string (`64 KiB`).
pub const MAX_FORMULA_BYTES: usize = 64 * 1024;
/// Maximum UTF-8 byte length permitted for a single quoted string literal inside a formula (`4 KiB`).
pub const MAX_STRING_LITERAL_BYTES: usize = 4 * 1024;

pub use ast::{BinaryOp, Expr, FrameBound, NullsOrder, OrderByExpr, SortDirection, UnaryOp, VarRef, WindowFrame, WindowSpec};
pub use parse::parse_formula;
pub use rewrite::{rewrite_formula_column_refs, rewrite_formula_on_mv_insert_column, rewrite_formula_recoded_level_literals};

#[cfg(test)]
#[path = "../parser_tests.rs"]
mod rewrite_tests;

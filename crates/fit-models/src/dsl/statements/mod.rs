//! Line and section parsing: dataset prefixes, statements, equation branches, initial-value rules, and transforms.
//!
//! References:
//! - Aho, A. V., Lam, M. S., Sethi, R. & Ullman, J. D. (2006). *Compilers: Principles, Techniques, and
//!   Tools*, 2nd ed. Addison-Wesley.

mod compile;
mod filters;
mod init_stats;

pub(in crate::dsl) use compile::{ParsedConstraints, parse_constraints_section};
pub(crate) use filters::{
    DslSection, OdeDerivativeLhs, PreprocessedDslLine, classify_ode_derivative_lhs, is_valid_ident, preprocess_dsl_source, split_top_level_assignment,
};
pub(in crate::dsl) use filters::{
    EqItem, ParsedStatement, ResolvedEquationBody, parse_statement, parse_statement_with_locs, resolve_equation_branches,
};
#[cfg(test)]
pub(in crate::dsl) use filters::{parse_dataset_prefix, parse_section_header};
pub(crate) use init_stats::expr_references_y;
pub(in crate::dsl) use init_stats::{
    collect_free_idents, compile_initial_rules, compile_transforms, compute_dataset_stats, is_builtin_constant_or_var, parse_predictor_index,
};

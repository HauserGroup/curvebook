//! Line and section parsing: dataset prefixes, statements, equation branches, initial-value rules, and transforms.
//!
//! References:
//! - Aho, A. V., Lam, M. S., Sethi, R. & Ullman, J. D. (2006). *Compilers: Principles, Techniques, and
//!   Tools*, 2nd ed. Addison-Wesley.

mod compile;
mod filters;
mod init_stats;

#[allow(unused_imports)]
pub(in crate::dsl) use compile::{ParsedConstraints, parse_constraints_section};
#[allow(unused_imports)]
pub(in crate::dsl) use filters::{
    BuiltEqItems, EqItem, FilterClassPartition, OdeInitBranchSpec, OutputBranchSpec, ParsedStatement, ResolvedEquationBody, build_eq_items,
    byte_offset_in_line, collect_filter_classes, expr_ast_nodes, parse_ds_token, parse_statement, parse_statement_with_locs,
    resolve_equation_branches, strip_comment,
};
#[allow(unused_imports)]
pub(crate) use filters::{DslSection, is_valid_ident, join_continued_lines, parse_dataset_prefix, parse_section_header, split_top_level_assignment};
#[allow(unused_imports)]
pub(crate) use init_stats::expr_references_y;
#[allow(unused_imports)]
pub(in crate::dsl) use init_stats::{
    CompiledTransforms, INIT_STAT_NAMES, canonicalize_init_expr, collect_free_idents, compile_initial_rules, compile_transforms,
    compute_dataset_stats, ensure_no_data_vars, is_builtin_constant_or_var, parse_predictor_index, with_line,
};

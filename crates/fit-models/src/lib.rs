//! CurveBook curve-fitting core types, structured errors, custom bytecode/ODE equation DSL,
//! built-in parametric equation library, and TeX equation formatting (`Layer L2`).

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![allow(clippy::indexing_slicing)]
// Legacy dense/DSL indexing (FA-SEC23-03); string_slice remains denied across the workspace.
#![deny(missing_docs)]

pub mod dsl;
pub mod error;
pub mod library;
pub mod tex_format;
pub mod types;

pub use dsl::{CompiledDslModel, DslEquationKind, MAX_DSL_PARAMETERS, check_duplicate_definitions, diagnose_expression, integrate_rk45};
pub use error::{DslDiagnostic, DslSpan, FitError, FitIdentifiability, FitStatus, ParameterNote};
pub use library::{
    BuiltinEquationFormula, EquationCatalogEntry, NESTED_EQUATION_EDGES, NestedEquationEdge, NestingRelation, ParametricModel,
    builtin_equation_formula, builtin_nesting_relation, canonical_builtin_equation_id, get_builtin_model, list_builtin_equations,
    nested_builtin_partners,
};
pub use tex_format::{
    format_linear_regression_equation_tex, format_model_equation_tex, format_model_equation_tex_for_dataset, format_number_sig_figs,
    format_polynomial_equation_tex,
};
pub use types::{
    DataPoint, DatasetSeries, DerivedScalar, EquationCategory, HookContext, MultivarExtractionSpec, UnknownResponse, collapse_datasets_to_row_means,
    enforce_summary_mode_matrix, extract_datasets_from_sheet, extract_datasets_from_sheet_multi, extract_datasets_from_sheet_with_options,
    filter_datasets_by_range,
};

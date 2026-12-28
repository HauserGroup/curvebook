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

/// Extract raw `(response_slot, group_level_tokens)` curve keys for a `MultipleVariables` fit in
/// exact curve-index order without joining level names into a delimited label.
pub fn extract_mv_curve_keys(
    sheet: &curvebook_doc::DataSheet,
    group_columns: &[usize],
    x_columns: &[usize],
    y_columns: &[usize],
) -> Result<Vec<(usize, Vec<String>)>, FitError> {
    let curvebook_doc::TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
        return Err(FitError::IncompatibleTable { kind: sheet.archetype.kind() });
    };
    if mv.variables.len() < 2 {
        return Err(FitError::InsufficientNumericColumns {
            required: 2,
            actual: mv.variables.iter().filter(|v| types::is_mv_numeric_role(v)).count(),
        });
    }
    let types::MvResolvedColumns { x_cols, y_cols, group_cols } = types::resolve_mv_columns_multi(mv, &[], group_columns, x_columns, y_columns)?;
    let mut acc = curvebook_doc::ObservationAccounting::new(curvebook_doc::ObservationAccountingKind::Regression, 0);
    let entries = types::collect_sorted_mv_group_entries(mv, &x_cols, &y_cols, &group_cols, false, &mut acc);
    if entries.is_empty() {
        return Err(FitError::EmptyInput);
    }
    Ok(entries.into_iter().map(|e| (y_cols.iter().position(|&c| c == e.y_col).unwrap_or(0), e.tokens)).collect())
}

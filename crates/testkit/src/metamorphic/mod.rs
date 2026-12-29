//! Sub-method metamorphic relations, universal `ResultSheet` internal-coherence checks,
//! exhaustiveness-guarded applicability table, and strict `xfail` ledger (`R28.17`).
//!
//! All assertions operate on typed [`curvebook_doc::ResultSheet`] values (`ResultSheet::lookup_scalar`,
//! [`curvebook_doc::ResultCell`], [`curvebook_doc::ResultStatus`], [`curvebook_doc::RuntimePValueMethod`]) rather than display strings.

mod applicability;
mod methods_honesty;
mod runner;
#[cfg(test)]
mod tests;

pub use crate::xfail::{XfailEntry, XfailLedger, XfailOutcome};
pub use applicability::{
    ALL_CONTINGENCY_METHODS, ALL_CORRELATION_METHODS, ALL_ONE_WAY_METHODS, ALL_TWO_GROUP_METHODS, APPLICABILITY_TABLE, Applicability,
    ApplicabilityRow, KEY_NONLINEAR_EQUATIONS, RelationKind, STRESS_SHIFT_X, STRESS_SHIFT_Y, ScaleTier, ScenarioKey, TAME_SCALE_Y, TAME_SHIFT_X,
    TAME_SHIFT_Y, contingency_sub_method_key, correlation_sub_method_key, lookup_applicability, one_way_sub_method_key, stress_scale_y_factors,
    two_group_sub_method_key, verify_applicability_table_exhaustiveness,
};
pub use methods_honesty::check_result_sheet_label_honesty;
pub use runner::{
    CoherenceViolation, ScalarCheck, ScalarExpectation, assert_result_sheet_coherent, build_column_sheet, build_mv_numeric_sheet,
    build_survival_sheet, check_failed_error_classification, check_methods_report_honesty, check_result_sheet_coherence, check_scalar_relation,
    raw_replicates_to_mean_sd_n, spec_kind_id, transform_insert_empty_interior_ar1_timepoint, transform_insert_empty_rows, transform_permute_rows,
    transform_scale_y, transform_shift_x, transform_shift_y, transform_swap_groups,
};

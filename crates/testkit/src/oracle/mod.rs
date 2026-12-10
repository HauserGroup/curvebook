//! Typed oracle case-file loader and assertion helpers (`R28.4`).
//!
//! Oracle case files live under `crates/<crate>/tests/oracles/<module>.json` and are loaded at
//! compile time via `include_str!` through [`CaseFile::from_json_str`]. Each case pairs a
//! provenance [`Kind`] and non-empty `source` with shared `inputs`/`settings` and one or more
//! named [`Assertion`]s, each carrying an [`ExpectedValue`] and an explicit [`Comparator`].
//!
//! All numeric assertions delegate directly to [`crate::metrics`] (`assert_close`,
//! `assert_rel_close`, `assert_approx_eq`, `assert_lre_at_least`, `assert_ulp_le`) so every
//! comparator preserves its exact semantics and reports the file, case ID, and assertion name
//! on failure.

mod assert;
mod schema;
#[cfg(test)]
mod tests;
mod validate;

pub use assert::{
    ActualValue, assert_assertion, assert_case, assert_exact_bool, assert_exact_i64, assert_exact_str, assert_exact_u64, assert_matrix,
    assert_non_finite, assert_scalar, assert_vector,
};
pub use schema::{Assertion, Case, Comparator, ExpectedValue, FloatElement, Kind, NonFiniteKind, ORACLE_SCHEMA_VERSION, OracleError};
pub use validate::CaseFile;

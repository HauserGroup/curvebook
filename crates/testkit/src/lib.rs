//! Test-only numerical tolerance assertions, 106-bit `DoubleDouble` reference oracles, SHA-256
//! corpus verification, and NIST Statistical Reference Datasets (StRD) harness for CurveBook.
//!
//! May only be depended on as a `[dev-dependencies]` entry (enforced by `cargo xtask layers`).
//! Governing spec: `docs/development.md` (§Tests & numerical verification, §Verified NIST StRD corpus).
//!
//! # Example
//!
//! ```
//! use curvebook_testkit::{assert_lre_at_least, oracle_univariate_f64, sha256_hex};
//! use curvebook_testkit::nist_strd::numacc4;
//!
//! let ds = numacc4();
//! let (mean, sd, r1) = oracle_univariate_f64(&ds.values);
//! assert_lre_at_least(mean, ds.certified_mean, 15.0, "NumAcc4 mean");
//! // Decimal 10_000_000.2 rounds in IEEE-754 f64 (~8.43 digits vs decimal 0.1).
//! assert_lre_at_least(sd, ds.certified_sd, 8.0, "NumAcc4 sd");
//! assert_lre_at_least(r1, ds.certified_r1, 14.5, "NumAcc4 r1");
//! assert_eq!(sha256_hex(b"abc").len(), 64);
//! ```
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![allow(clippy::indexing_slicing)] // Dev-only test helper crate (FA-SEC23-03); string_slice remains denied.

pub mod dd;
pub mod harness;
pub mod metamorphic;
pub mod metrics;
pub mod nist_strd;
pub mod null_oracle;
pub mod oracle;
pub mod relations;
pub mod render_parity;
pub mod sfnt;
pub mod sha256;
pub mod skip;
pub mod stats_fixtures;
pub mod wf_datasets;
pub mod wf_extended_datasets;
pub mod xfail;

pub use dd::{DoubleDouble, oracle_univariate_f64};
pub use harness::{
    TempDirGuard, column_sheet, column_sheet_opts, column_sheet_with_hint, find_tool_on_path, paired_omission_column_sheet,
    rm_three_group_column_sheet, three_group_column_sheet, two_dataset_4pl_xy_sheet, xy_4pl_sheet, xy_replicates_sheet, xy_sheet,
};
pub use metrics::{
    MAX_F64_LRE_DIGITS, approx_eq, assert_approx_eq, assert_close, assert_lre_at_least, assert_rel_close, assert_ulp_le, log_relative_error,
    ulp_distance,
};
pub use null_oracle::{
    DirectionalPolarity, NullCalibrationSummary, assert_exact_paired_swap_null_calibrated, assert_exact_sign_flip_null_calibrated,
    assert_exact_two_group_null_calibrated, assert_monte_carlo_null_calibrated_within, assert_monte_carlo_null_rate_le,
    assert_one_sample_additive_reflection_symmetry, assert_one_sample_multiplicative_reflection_symmetry, assert_two_group_directional_polarity,
    assert_two_group_directional_swap_symmetry, exact_paired_swap_null, exact_sign_flip_null, exact_two_group_permutation_null,
    monte_carlo_null_calibration,
};
pub use oracle::{
    ActualValue, Assertion, Case, CaseFile, Comparator, ExpectedValue, FloatElement, Kind, NonFiniteKind, OracleError, assert_assertion, assert_case,
};
pub use relations::{
    NoncentralTBoundarySpec, assert_ci_pvalue_duality, assert_empirical_coverage_within, assert_equivalence_ci_pvalue_duality,
    assert_noncentral_t_equivalence_boundary_fpr, assert_permutation_invariant, assert_scale_invariant, assert_shift_invariant,
};
pub use render_parity::{RenderParityReport, RenderParityTolerance, compare_rgba8_renders, delta_e2000, srgb_u8_to_lab};
pub use sha256::{CorpusError, CorpusManifestEntry, load_verified_corpus_file, sha256_bytes, sha256_hex, verify_blob};
pub use skip::{Requirement, record_skip, running_in_ci};
pub use stats_fixtures::{
    FORBIDDEN_RECOMMENDATION_PHRASES, assert_all_sheet_numbers_finite, assert_diagnostics_only, assert_p_stars_ns, cell_bool, cell_ci_finite,
    cell_num, cell_p, cell_p_stars, cell_text, col_sheet, col_sheet_cells, col_sheet_hint, col_sheet_opts, contingency_sheet, grouped_sheet,
    grouped_sheet_entries, grouped_sheet_fill, has_checklist, has_ignored_text_warn, has_listwise_info, mv_cells_sheet, mv_num_sheet, mv_opt_sheet,
    nested_sheet, nested_table, obs, parts_multi_sheet, parts_sheet, presum_col_sheet, row_cell, row_idx, scalar, scalar_ds, scalar_opt, spec_conf,
    spec_for, spec_sel, survival_sheet, tab_by_id, tab_by_kind, xy_multi_sheet, xy_rep_sheet,
};
pub use xfail::{XfailEntry, XfailLedger, XfailOutcome, assert_strict_xfail, evaluate_strict_xfail, is_valid_ledger_id};

/// Canonical IEEE-754 scale regimes spanning subnormal (`5e-324`, `1e-315`), small (`1e-8`),
/// unit (`1.0`), and near-square-overflow (`1e160`) magnitudes for extreme-regime smoke tests.
pub const EXTREME_SCALE_REGIMES: &[f64] = &[5e-324, 1e-315, 1e-8, 1.0, 1e160];

/// Build a symmetric opposite-sign 5-point sample `[-2s, -s, 0, s, 2s]` at magnitude `scale`,
/// exercising both subnormal division (`1.0 / scale == +Inf`) and opposite-sign cancellation/span
/// behavior without overflowing `2.0 * scale` for any regime in [`EXTREME_SCALE_REGIMES`].
#[must_use]
pub fn extreme_span_samples(scale: f64) -> [f64; 5] {
    [-2.0 * scale, -scale, 0.0, scale, 2.0 * scale]
}

/// Scale every observation in `base` by `scale`, returning a new finite-regime sample vector.
#[must_use]
pub fn scale_sample(base: &[f64], scale: f64) -> Vec<f64> {
    base.iter().map(|&x| x * scale).collect()
}

#[cfg(test)]
mod tests {
    use super::{approx_eq, log_relative_error, ulp_distance};

    #[test]
    fn approx_eq_and_lre_handle_finite_zero_and_nan() {
        assert!(approx_eq(1.000_000_1, 1.0, 1e-9, 1e-6));
        assert!(!approx_eq(f64::NAN, 1.0, 1e-3, 1e-3));
        assert_eq!(ulp_distance(0.0, -0.0), Some(0));
        assert_eq!(ulp_distance(1.0, 1.0 + f64::EPSILON), Some(1));
        assert!((log_relative_error(1.000_001, 1.0) - 6.0).abs() < 1e-3);
        assert_eq!(log_relative_error(f64::NAN, 1.0), 0.0);
    }
}

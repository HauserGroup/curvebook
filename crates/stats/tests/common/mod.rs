//! Shared fixture builders, spec constructors, and result assertion helpers for
//! `curvebook-stats` integration test suites (`core_suite`).
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{AnalysisKind, DataSheet, ResultSheet};
use curvebook_stats::multiplicity::GroupComparisonInput;
use curvebook_stats::{StatsError, run_analysis};

pub use curvebook_testkit::assert_close;
pub use curvebook_testkit::stats_fixtures::*;

/// Verifies every analysis kind rejects out-of-bounds and duplicate `selected_data_sets`.
pub fn assert_bad_selections(sheet: &DataSheet, kinds: &[AnalysisKind], oob: &[usize], dup: &[usize]) {
    for kind in kinds {
        let oob_err = run_kind_sel(sheet, kind.clone(), oob.to_vec()).unwrap_err();
        assert!(matches!(oob_err, StatsError::MissingColumn { .. }), "kind={kind:?} oob={oob:?} expected MissingColumn, got {oob_err:?}");
        let dup_err = run_kind_sel(sheet, kind.clone(), dup.to_vec()).unwrap_err();
        assert!(
            matches!(dup_err, StatsError::InvalidParameter { name: "selected_data_sets", .. }),
            "kind={kind:?} dup={dup:?} expected duplicate InvalidParameter, got {dup_err:?}"
        );
    }
}

pub fn group_input(index: usize, label: &str, n: f64, mean: f64, sd: f64) -> GroupComparisonInput {
    GroupComparisonInput { index, label: label.to_owned(), n, mean, sd }
}

pub fn group_input_slice(index: usize, label: &str, data: &[f64]) -> GroupComparisonInput {
    let n = data.len() as f64;
    let mean = data.iter().sum::<f64>() / n;
    let var = data.iter().map(|&x| (x - mean) * (x - mean)).sum::<f64>() / (n - 1.0);
    GroupComparisonInput { index, label: label.to_owned(), n, mean, sd: var.sqrt() }
}

pub fn run_kind(sheet: &DataSheet, kind: AnalysisKind) -> Result<ResultSheet, StatsError> {
    run_analysis(sheet, &spec_for("res", sheet.id.as_str(), kind))
}

pub fn run_kind_sel(sheet: &DataSheet, kind: AnalysisKind, sel: Vec<usize>) -> Result<ResultSheet, StatsError> {
    run_analysis(sheet, &spec_sel(sheet.id.as_str(), kind, sel))
}

pub fn run_kind_conf(sheet: &DataSheet, kind: AnalysisKind, pct: f64) -> Result<ResultSheet, StatsError> {
    run_analysis(sheet, &spec_conf(sheet.id.as_str(), kind, pct))
}

pub fn run_kind_stars(sheet: &DataSheet, kind: AnalysisKind) -> Result<ResultSheet, StatsError> {
    let mut spec = spec_for("res", sheet.id.as_str(), kind);
    spec.show_significance_stars = true;
    run_analysis(sheet, &spec)
}

pub fn run_kind_conf_stars(sheet: &DataSheet, kind: AnalysisKind, pct: f64) -> Result<ResultSheet, StatsError> {
    let mut spec = spec_conf(sheet.id.as_str(), kind, pct);
    spec.show_significance_stars = true;
    run_analysis(sheet, &spec)
}

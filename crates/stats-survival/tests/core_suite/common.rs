//! Shared fixture builders, spec constructors, and result assertion helpers for
//! `curvebook-stats-survival` integration tests.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{AnalysisKind, DataSheet, ResultSheet};
use curvebook_stats_survival::{StatsError, run_survival_and_cif_analysis};

pub use curvebook_testkit::assert_close;
pub use curvebook_testkit::stats_fixtures::*;

pub fn run_kind(sheet: &DataSheet, kind: AnalysisKind) -> Result<ResultSheet, StatsError> {
    run_survival_and_cif_analysis(sheet, &spec_for("res", sheet.id.as_str(), kind))
}

pub fn run_kind_sel(sheet: &DataSheet, kind: AnalysisKind, sel: Vec<usize>) -> Result<ResultSheet, StatsError> {
    run_survival_and_cif_analysis(sheet, &spec_sel(sheet.id.as_str(), kind, sel))
}

pub fn run_kind_conf(sheet: &DataSheet, kind: AnalysisKind, pct: f64) -> Result<ResultSheet, StatsError> {
    run_survival_and_cif_analysis(sheet, &spec_conf(sheet.id.as_str(), kind, pct))
}
